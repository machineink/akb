//! Built-in ontologies.
//!
//! `skos`, `dcterms`, `dcat`, `prov` and `schema` are small curated Turtle
//! documents with the core terms of each vocabulary (official IRIs, labels and
//! definitions). `okf` and `aixf` are generated at runtime from the embedded
//! LinkML schemas with [`rusalka_linkml::to_owl_turtle`].

use crate::Result;

/// A built-in ontology.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    /// Name accepted by `import` (also the default prefix).
    pub name: &'static str,
    /// Namespace IRI.
    pub namespace: &'static str,
    /// Title.
    pub title: &'static str,
}

/// Every built-in ontology.
pub const BUILTINS: [Builtin; 7] = [
    Builtin {
        name: "skos",
        namespace: "http://www.w3.org/2004/02/skos/core#",
        title: "SKOS Vocabulary (core)",
    },
    Builtin {
        name: "dcterms",
        namespace: "http://purl.org/dc/terms/",
        title: "DCMI Metadata Terms (core)",
    },
    Builtin {
        name: "dcat",
        namespace: "http://www.w3.org/ns/dcat#",
        title: "Data Catalog Vocabulary (DCAT) 3 (core)",
    },
    Builtin {
        name: "prov",
        namespace: "http://www.w3.org/ns/prov#",
        title: "PROV-O (core)",
    },
    Builtin {
        name: "schema",
        namespace: "https://schema.org/",
        title: "Schema.org (curated subset)",
    },
    Builtin {
        name: "okf",
        namespace: "https://w3id.org/okf/ns#",
        title: "Open Knowledge Format (OKF) v0.3",
    },
    Builtin {
        name: "aixf",
        namespace: "https://w3id.org/ai-xf/ns#",
        title: "AI eXchange Format (AI-XF) v0.6.2",
    },
];

/// Look up a built-in by name (case-insensitive).
pub fn builtin(name: &str) -> Option<Builtin> {
    BUILTINS
        .iter()
        .copied()
        .find(|b| b.name.eq_ignore_ascii_case(name.trim()))
}

/// The Turtle text of a built-in ontology; `None` for an unknown name.
pub fn builtin_turtle(name: &str) -> Result<Option<String>> {
    let Some(b) = builtin(name) else {
        return Ok(None);
    };
    Ok(Some(match b.name {
        "skos" => include_str!("../builtin/skos.ttl").to_string(),
        "dcterms" => include_str!("../builtin/dcterms.ttl").to_string(),
        "dcat" => include_str!("../builtin/dcat.ttl").to_string(),
        "prov" => include_str!("../builtin/prov.ttl").to_string(),
        "schema" => include_str!("../builtin/schema.ttl").to_string(),
        "okf" => rusalka_linkml::to_owl_turtle(&rusalka_linkml::okf_view()?),
        _ => rusalka_linkml::to_owl_turtle(&rusalka_linkml::aixf_view()?),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{OntologyFormat, parse_ontology};

    #[test]
    fn every_builtin_parses_and_matches_its_namespace() {
        for b in BUILTINS {
            let text = builtin_turtle(b.name).expect("generate").expect("known");
            let info = parse_ontology(&text, OntologyFormat::Turtle)
                .unwrap_or_else(|e| panic!("{}: {e}", b.name));
            let classes = info.classes().count();
            assert!(classes >= 4, "{}: {classes} classes", b.name);
            assert!(
                info.terms
                    .keys()
                    .filter(|k| k.starts_with(b.namespace))
                    .count()
                    * 2
                    > info.terms.len(),
                "{}",
                b.name
            );
            if !matches!(b.name, "okf" | "aixf") {
                assert_eq!(
                    info.detected_namespace().as_deref(),
                    Some(b.namespace),
                    "{}",
                    b.name
                );
                assert!(
                    info.terms.len() >= 30,
                    "{}: {} terms",
                    b.name,
                    info.terms.len()
                );
            }
        }
        assert!(builtin("nope").is_none());
    }
}
