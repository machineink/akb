// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! SPARQL over a projection with Oxigraph or Grafeo.
//!
//! [`query`] loads the projection (and any extra Turtle documents, e.g. ontologies)
//! into a fresh in-memory store of the chosen [`Engine`] and runs one query.
//! Results serialise like the SPARQL 1.1 JSON results format: SELECT gives
//! `{"head": {"vars": [...]}, "results": {"bindings": [...]}}`, ASK gives
//! `{"boolean": b}`, CONSTRUCT / DESCRIBE give `{"triples": "<N-Triples>"}`
//! (sorted lines).
//!
//! The prefixes of [`crate::vocab::PREFIXES`] are declared automatically when the
//! query does not declare them itself, including `okfx:` for frontmatter
//! extension keys (`SELECT ?o WHERE { ?c okfx:x-acme-owner ?o }`).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::project::{Projection, to_ntriples};
use crate::vocab::{self, XSD_STRING};
use crate::{RdfError, Result};

/// The SPARQL backend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Engine {
    /// Oxigraph in-memory store (feature `oxigraph`).
    #[default]
    Oxigraph,
    /// Grafeo in-memory database (feature `grafeo`).
    Grafeo,
}

impl Engine {
    /// Wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Engine::Oxigraph => "oxigraph",
            Engine::Grafeo => "grafeo",
        }
    }
}

/// One bound value, SPARQL-JSON style.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BindingValue {
    /// `uri`, `literal` or `bnode`.
    #[serde(rename = "type")]
    pub kind: String,
    /// IRI, lexical form or blank node label.
    pub value: String,
    /// Datatype IRI of a typed literal (absent for plain and language-tagged strings).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub datatype: Option<String>,
    /// Language tag.
    #[serde(rename = "xml:lang", skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
}

impl BindingValue {
    /// An IRI.
    pub fn uri(v: impl Into<String>) -> Self {
        Self {
            kind: "uri".into(),
            value: v.into(),
            datatype: None,
            lang: None,
        }
    }
    /// A blank node.
    pub fn bnode(v: impl Into<String>) -> Self {
        Self {
            kind: "bnode".into(),
            value: v.into(),
            datatype: None,
            lang: None,
        }
    }
    /// A literal; `xsd:string` datatypes are dropped, and so is the datatype of a language-tagged literal.
    pub fn literal(v: impl Into<String>, datatype: Option<&str>, lang: Option<&str>) -> Self {
        let lang = lang.filter(|l| !l.is_empty()).map(str::to_string);
        let datatype = if lang.is_some() {
            None
        } else {
            datatype.filter(|d| *d != XSD_STRING).map(str::to_string)
        };
        Self {
            kind: "literal".into(),
            value: v.into(),
            datatype,
            lang,
        }
    }
}

/// `head` of SELECT results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Head {
    /// Projected variables.
    pub vars: Vec<String>,
}

/// `results` of SELECT results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bindings {
    /// One map per solution; unbound variables are absent.
    pub bindings: Vec<BTreeMap<String, BindingValue>>,
}

/// SELECT results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectResults {
    /// Variables.
    pub head: Head,
    /// Solutions.
    pub results: Bindings,
}

/// The result of [`query`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum QueryOutput {
    /// SELECT.
    Select(SelectResults),
    /// ASK.
    Boolean {
        /// The answer.
        boolean: bool,
    },
    /// CONSTRUCT / DESCRIBE.
    Graph {
        /// N-Triples, one sorted line per triple.
        triples: String,
    },
}

/// The form of a SPARQL query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryForm {
    /// SELECT.
    Select,
    /// ASK.
    Ask,
    /// CONSTRUCT.
    Construct,
    /// DESCRIBE.
    Describe,
}

/// Detect the query form by skipping comments and `PREFIX` / `BASE` declarations.
pub fn query_form(query: &str) -> Result<QueryForm> {
    let mut rest = query;
    loop {
        rest = rest.trim_start();
        if let Some(r) = rest.strip_prefix('#') {
            rest = r.split_once('\n').map(|(_, r)| r).unwrap_or("");
            continue;
        }
        let word_len = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let word = rest[..word_len].to_ascii_uppercase();
        rest = &rest[word_len..];
        match word.as_str() {
            "PREFIX" => {
                // `name:` then `<iri>`.
                let Some(close) = rest.find('>') else {
                    return Err(RdfError::Query("unterminated PREFIX declaration".into()));
                };
                rest = &rest[close + 1..];
            }
            "BASE" => {
                let Some(close) = rest.find('>') else {
                    return Err(RdfError::Query("unterminated BASE declaration".into()));
                };
                rest = &rest[close + 1..];
            }
            "SELECT" => return Ok(QueryForm::Select),
            "ASK" => return Ok(QueryForm::Ask),
            "CONSTRUCT" => return Ok(QueryForm::Construct),
            "DESCRIBE" => return Ok(QueryForm::Describe),
            "" => {
                return Err(RdfError::Query(
                    "empty query or no SELECT/ASK/CONSTRUCT/DESCRIBE".into(),
                ));
            }
            other => {
                return Err(RdfError::Query(format!(
                    "unsupported query form `{other}` (expected SELECT, ASK, CONSTRUCT or DESCRIBE)"
                )));
            }
        }
    }
}

fn declared_prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\bPREFIX\s+([A-Za-z][A-Za-z0-9_.-]*)?\s*:").expect("static regex is valid")
    })
}

/// Prepend `PREFIX` declarations for the well-known prefixes the query does not declare.
pub fn with_default_prefixes(query: &str) -> String {
    with_prefixes(query, vocab::PREFIXES.iter().copied())
}

fn with_prefixes<'a>(query: &str, prefixes: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let declared: Vec<String> = declared_prefix_re()
        .captures_iter(query)
        .map(|c| c.get(1).map(|m| m.as_str().to_string()).unwrap_or_default())
        .collect();
    let mut out = String::new();
    for (p, ns) in prefixes {
        if !declared.iter().any(|d| d == p) {
            out.push_str(&format!("PREFIX {p}: <{ns}>\n"));
        }
    }
    out.push_str(query);
    out
}

/// Run `query` over the projection plus `extra_turtle` documents with `engine`. The prefixes
/// of a custom schema that projected the data are declared like the well-known ones, which
/// win when a name clashes.
pub fn query(
    engine: Engine,
    projection: &Projection,
    extra_turtle: &[String],
    query: &str,
) -> Result<QueryOutput> {
    let form = query_form(query)?;
    let known = vocab::PREFIXES.iter().copied();
    let custom = projection.custom_schema.iter().flat_map(|c| {
        c.view()
            .prefixes()
            .iter()
            .map(|(p, ns)| (p, ns.as_str()))
            .filter(|(p, _)| !vocab::PREFIXES.iter().any(|(q, _)| q == p))
    });
    let q = with_prefixes(query, known.chain(custom));
    let data = to_ntriples(projection);
    match engine {
        Engine::Oxigraph => run_oxigraph(&data, extra_turtle, &q, form),
        Engine::Grafeo => run_grafeo(&data, extra_turtle, &q, form),
    }
}

fn graph_output(mut lines: Vec<String>) -> QueryOutput {
    lines.sort();
    lines.dedup();
    let mut triples = String::new();
    for l in lines {
        triples.push_str(&l);
        triples.push_str(" .\n");
    }
    QueryOutput::Graph { triples }
}

#[cfg(feature = "oxigraph")]
fn run_oxigraph(data: &str, extra: &[String], q: &str, _form: QueryForm) -> Result<QueryOutput> {
    use oxigraph::io::RdfFormat;
    use oxigraph::sparql::{QueryResults, SparqlEvaluator};
    use oxigraph::store::Store;
    let err = |e: &dyn std::fmt::Display| RdfError::Engine {
        engine: "oxigraph",
        message: e.to_string(),
    };
    let store = Store::new().map_err(|e| err(&e))?;
    store
        .load_from_slice(RdfFormat::NTriples, data.as_bytes())
        .map_err(|e| err(&e))?;
    for t in extra {
        store
            .load_from_slice(RdfFormat::Turtle, t.as_bytes())
            .map_err(|e| RdfError::Parse(e.to_string()))?;
    }
    let prepared = SparqlEvaluator::new()
        .parse_query(q)
        .map_err(|e| RdfError::Query(e.to_string()))?;
    match prepared.on_store(&store).execute().map_err(|e| err(&e))? {
        QueryResults::Boolean(b) => Ok(QueryOutput::Boolean { boolean: b }),
        QueryResults::Graph(triples) => {
            let mut lines = Vec::new();
            for t in triples {
                lines.push(t.map_err(|e| err(&e))?.to_string());
            }
            Ok(graph_output(lines))
        }
        QueryResults::Solutions(solutions) => {
            let vars: Vec<String> = solutions
                .variables()
                .iter()
                .map(|v| v.as_str().to_string())
                .collect();
            let mut bindings = Vec::new();
            for s in solutions {
                let s = s.map_err(|e| err(&e))?;
                let mut row = BTreeMap::new();
                for (v, t) in s.iter() {
                    if let Some(b) = oxrdf_binding(t) {
                        row.insert(v.as_str().to_string(), b);
                    }
                }
                bindings.push(row);
            }
            Ok(QueryOutput::Select(SelectResults {
                head: Head { vars },
                results: Bindings { bindings },
            }))
        }
    }
}

#[cfg(feature = "oxigraph")]
#[allow(unreachable_patterns)]
fn oxrdf_binding(t: &oxrdf::Term) -> Option<BindingValue> {
    match t {
        oxrdf::Term::NamedNode(n) => Some(BindingValue::uri(n.as_str())),
        oxrdf::Term::BlankNode(b) => Some(BindingValue::bnode(b.as_str())),
        oxrdf::Term::Literal(l) => Some(BindingValue::literal(
            l.value(),
            Some(l.datatype().as_str()),
            l.language(),
        )),
        _ => None,
    }
}

#[cfg(not(feature = "oxigraph"))]
fn run_oxigraph(_: &str, _: &[String], _: &str, _: QueryForm) -> Result<QueryOutput> {
    Err(RdfError::Engine {
        engine: "oxigraph",
        message: "this build does not include the oxigraph feature".into(),
    })
}

#[cfg(feature = "grafeo")]
fn run_grafeo(data: &str, extra: &[String], q: &str, form: QueryForm) -> Result<QueryOutput> {
    use grafeo::{GrafeoDB, RdfFormat};
    let err = |e: &dyn std::fmt::Display| RdfError::Engine {
        engine: "grafeo",
        message: e.to_string(),
    };
    let db = GrafeoDB::new_in_memory();
    db.load_rdf_text(data, RdfFormat::NTriples, None)
        .map_err(|e| err(&e))?;
    for t in extra {
        db.load_rdf_text(t, RdfFormat::Turtle, None)
            .map_err(|e| RdfError::Parse(e.to_string()))?;
    }
    let r = db.execute_sparql(q).map_err(|e| err(&e))?;
    match form {
        QueryForm::Ask => {
            let b = r.rows().iter().flatten().any(|v| {
                matches!(v, grafeo::Value::Bool(true))
                    || grafeo_binding(v).is_some_and(|b| b.value == "true")
            });
            Ok(QueryOutput::Boolean { boolean: b })
        }
        QueryForm::Construct | QueryForm::Describe => {
            let mut lines = Vec::new();
            for row in r.rows() {
                if let [s, p, o] = row.as_slice() {
                    let terms: Vec<String> = [s, p, o]
                        .iter()
                        .filter_map(|v| grafeo_ntriples(v))
                        .collect();
                    if terms.len() == 3 {
                        lines.push(terms.join(" "));
                    }
                }
            }
            Ok(graph_output(lines))
        }
        QueryForm::Select => {
            let vars = r.columns.clone();
            let mut bindings = Vec::new();
            for row in r.rows() {
                let mut m = BTreeMap::new();
                for (var, v) in vars.iter().zip(row.iter()) {
                    if let Some(b) = grafeo_binding(v) {
                        m.insert(var.clone(), b);
                    }
                }
                bindings.push(m);
            }
            Ok(QueryOutput::Select(SelectResults {
                head: Head { vars },
                results: Bindings { bindings },
            }))
        }
    }
}

#[cfg(feature = "grafeo")]
fn grafeo_term_binding(t: &grafeo::rdf::Term) -> BindingValue {
    use grafeo::rdf::Term;
    match t {
        Term::Iri(i) => BindingValue::uri(i.as_str()),
        Term::BlankNode(b) => BindingValue::bnode(b.id()),
        Term::Literal(l) => BindingValue::literal(l.value(), Some(l.datatype()), l.language()),
        other => BindingValue::literal(other.to_ntriples(), None, None),
    }
}

/// A grafeo result cell as a binding (`None` for unbound).
#[cfg(feature = "grafeo")]
fn grafeo_binding(v: &grafeo::Value) -> Option<BindingValue> {
    use grafeo::Value;
    match v {
        Value::Null => None,
        Value::RdfTerm(t) => Some(grafeo_term_binding(t)),
        Value::Bool(b) => Some(BindingValue::literal(
            b.to_string(),
            Some(vocab::XSD_BOOLEAN),
            None,
        )),
        Value::Int64(i) => Some(BindingValue::literal(
            i.to_string(),
            Some("http://www.w3.org/2001/XMLSchema#integer"),
            None,
        )),
        Value::Float64(f) => Some(BindingValue::literal(
            f.to_string(),
            Some("http://www.w3.org/2001/XMLSchema#double"),
            None,
        )),
        Value::String(s) => Some(BindingValue::literal(s.to_string(), None, None)),
        other => Some(BindingValue::literal(other.to_string(), None, None)),
    }
}

#[cfg(feature = "grafeo")]
fn grafeo_ntriples(v: &grafeo::Value) -> Option<String> {
    match v {
        grafeo::Value::RdfTerm(t) => Some(t.to_ntriples()),
        _ => None,
    }
}

#[cfg(not(feature = "grafeo"))]
fn run_grafeo(_: &str, _: &[String], _: &str, _: QueryForm) -> Result<QueryOutput> {
    Err(RdfError::Engine {
        engine: "grafeo",
        message: "this build does not include the grafeo feature".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_and_prefixes() {
        assert_eq!(
            query_form("# c\nPREFIX ex: <http://ex.org/#x>\nselect * {}").ok(),
            Some(QueryForm::Select)
        );
        assert_eq!(
            query_form("BASE <http://x/> ASK {}").ok(),
            Some(QueryForm::Ask)
        );
        assert!(query_form("INSERT DATA {}").is_err());
        let q = with_default_prefixes("PREFIX okf: <urn:x#>\nSELECT * {}");
        assert!(!q.contains("PREFIX okf: <https"));
        assert!(q.contains("PREFIX skos: <"));
        assert!(q.contains("PREFIX okfx: <https://w3id.org/okf/ext#>"));
    }
}
