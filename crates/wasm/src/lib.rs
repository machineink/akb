// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! # akb-wasm
//!
//! WebAssembly bindings for the OKF parser and validator. Build with
//! `wasm-pack build crates/wasm --target web` (or `--target nodejs`).
//!
//! Bundles are passed in as plain objects mapping bundle-relative paths to
//! file text (`{"tables/orders.md": "---\ntype: Table\n---\n"}`); assets may
//! map to `null`, or as an akb OCI bundle layer (`Bundle.fromLayer`). Nothing
//! touches a filesystem or the system clock: the
//! current time comes from `Date.now()` unless `nowMillis` is given.

use akb_okf::{
    Bundle, Instant, SpecVersion, authoring, bundle::InputFile, graph, index, rules, search,
    validate,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use wasm_bindgen::prelude::*;

mod ext;
mod layer;
mod neighborhood;
mod type_hierarchy;
pub use ext::*;

pub(crate) fn to_js<T: Serialize>(v: &T) -> Result<JsValue, JsError> {
    v.serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| JsError::new(&e.to_string()))
}

pub(crate) fn from_js<T: serde::de::DeserializeOwned>(v: JsValue) -> Result<T, JsError> {
    serde_wasm_bindgen::from_value(v).map_err(|e| JsError::new(&e.to_string()))
}

pub(crate) fn now_from(ms: Option<f64>) -> Instant {
    Instant::from_millis(ms.unwrap_or_else(js_sys::Date::now) as i64)
}

/// Options accepted by `validate`.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ValidateOpts {
    now_millis: Option<f64>,
    #[serde(default)]
    strict_citations: bool,
    okf_version: Option<String>,
}

/// The OKF version implemented.
#[wasm_bindgen(js_name = okfVersion)]
pub fn okf_version() -> String {
    akb_okf::bundle::LATEST_VERSION.to_string()
}

/// Parse YAML (1.2 core schema) into a JS value.
#[wasm_bindgen(js_name = parseYaml)]
pub fn parse_yaml(text: &str) -> Result<JsValue, JsError> {
    let v = akb_okf::yaml::parse_value(text).map_err(|e| JsError::new(&e.to_string()))?;
    to_js(&v)
}

/// Parse one concept document. Returns `{id, path, type, frontmatter, body, trustTier, status}`
/// or throws when the file is not a concept (no frontmatter, no type, invalid YAML).
#[wasm_bindgen(js_name = parseConcept)]
pub fn parse_concept(path: &str, text: &str) -> Result<JsValue, JsError> {
    let c = akb_okf::bundle::parse_concept(path, text).map_err(|e| {
        JsError::new(&format!(
            "not a concept: {}",
            serde_json::to_string(&e).unwrap_or_default()
        ))
    })?;
    to_js(&concept_json(&c))
}

pub(crate) fn concept_json(c: &akb_okf::Concept) -> Value {
    let fm = &c.frontmatter;
    json!({
        "id": c.id, "path": c.path, "type": c.type_name(), "title": c.display_title(),
        "frontmatter": Value::Object(fm.raw.clone()), "body": c.body,
        "status": fm.effective_status(), "trustTier": fm.trust_tier(), "trust": fm.trust(),
        "tags": fm.tags(),
    })
}

/// A JS template for a concept type.
#[wasm_bindgen]
pub fn template(type_name: &str) -> Result<String, JsError> {
    authoring::template(type_name).map_err(|e| JsError::new(&e.to_string()))
}

/// OKF authoring conventions.
#[wasm_bindgen(js_name = conceptSchema)]
pub fn concept_schema() -> Result<JsValue, JsError> {
    to_js(&authoring::concept_schema())
}

/// The rule catalog.
#[wasm_bindgen]
pub fn rules(okf_version: Option<String>) -> Result<JsValue, JsError> {
    let v = okf_version
        .as_deref()
        .and_then(SpecVersion::parse)
        .unwrap_or(SpecVersion::V03);
    to_js(&rules::catalog(v))
}

/// An in-memory bundle.
#[wasm_bindgen(js_name = Bundle)]
pub struct WasmBundle {
    pub(crate) inner: Bundle,
    pub(crate) files: Vec<(String, Option<String>)>,
}

impl WasmBundle {
    /// Build from `(path, text)` pairs; `None` text marks an asset.
    pub(crate) fn from_pairs(files: Vec<(String, Option<String>)>, root: Option<String>) -> Self {
        let inputs = files.iter().map(|(p, t)| match t {
            Some(t) => InputFile::text(p.clone(), t.clone()),
            None => InputFile::asset(p.clone()),
        });
        WasmBundle {
            inner: Bundle::from_files(root.unwrap_or_else(|| "bundle".into()), inputs),
            files,
        }
    }
}

#[wasm_bindgen(js_class = Bundle)]
impl WasmBundle {
    /// Build from `{path: text | null}`.
    #[wasm_bindgen(constructor)]
    pub fn new(files: JsValue, root: Option<String>) -> Result<WasmBundle, JsError> {
        let map: Map<String, Value> = from_js(files)?;
        let files: Vec<(String, Option<String>)> = map
            .into_iter()
            .map(|(k, v)| (k, v.as_str().map(str::to_string)))
            .collect();
        Ok(WasmBundle::from_pairs(files, root))
    }

    /// Bundle metadata from the root index.md.
    pub fn metadata(&self) -> Result<JsValue, JsError> {
        to_js(&self.inner.metadata)
    }

    /// Every concept.
    pub fn concepts(&self) -> Result<JsValue, JsError> {
        to_js(
            &self
                .inner
                .concepts
                .iter()
                .map(concept_json)
                .collect::<Vec<_>>(),
        )
    }

    /// Paths of `.md` files that are not concepts, with the reason.
    #[wasm_bindgen(js_name = nonConcepts)]
    pub fn non_concepts(&self) -> Result<JsValue, JsError> {
        to_js(
            &self
                .inner
                .non_concepts
                .iter()
                .map(|n| json!({"path": n.path, "reason": n.reason}))
                .collect::<Vec<_>>(),
        )
    }

    /// One concept by ID, or `undefined`.
    pub fn get(&self, id: &str) -> Result<JsValue, JsError> {
        match self.inner.get(id) {
            Some(c) => to_js(&concept_json(c)),
            None => Ok(JsValue::UNDEFINED),
        }
    }

    /// Validate. Options: `{nowMillis?, strictCitations?, okfVersion?: "0.2"|"0.3"}`.
    pub fn validate(&self, opts: JsValue) -> Result<JsValue, JsError> {
        let o: ValidateOpts = if opts.is_undefined() || opts.is_null() {
            ValidateOpts::default()
        } else {
            from_js(opts)?
        };
        let r = validate::validate(
            &self.inner,
            validate::Options {
                now: now_from(o.now_millis),
                strict_citations: o.strict_citations,
                spec_version: o.okf_version.as_deref().and_then(SpecVersion::parse),
            },
        );
        to_js(
            &json!({"valid": r.is_valid(), "errors": r.errors, "warnings": r.warnings, "infos": r.infos, "specVersion": r.spec_version, "findings": r.findings}),
        )
    }

    /// The bundle graph with statistics.
    pub fn graph(&self) -> Result<JsValue, JsError> {
        let g = graph::build(&self.inner);
        to_js(&json!({"nodes": g.nodes, "edges": g.edges, "stats": g.stats()}))
    }

    /// Concepts linking to `id`.
    pub fn backlinks(&self, id: &str) -> Result<JsValue, JsError> {
        to_js(&graph::backlinks(&self.inner, id).unwrap_or_default())
    }

    /// Filter concepts: `{tag?, type?, text?, status?, stale?, min_trust?, current?, prefix?}`.
    pub fn search(&self, filters: JsValue, now_millis: Option<f64>) -> Result<JsValue, JsError> {
        let f: search::Filters = if filters.is_undefined() || filters.is_null() {
            Default::default()
        } else {
            from_js(filters)?
        };
        to_js(
            &search::search(&self.inner, &f, now_from(now_millis))
                .into_iter()
                .map(|c| c.id.clone())
                .collect::<Vec<_>>(),
        )
    }

    /// Ranked full-text search.
    pub fn rank(
        &self,
        query: &str,
        limit: Option<usize>,
        now_millis: Option<f64>,
    ) -> Result<JsValue, JsError> {
        to_js(&search::rank(
            &self.inner,
            query,
            &Default::default(),
            now_from(now_millis),
            limit.unwrap_or(20),
        ))
    }

    /// Counts by type, tag, status and trust tier.
    pub fn describe(&self) -> Result<JsValue, JsError> {
        to_js(&authoring::describe(&self.inner))
    }

    /// Planned index.md files: `[{path, action, contents}]`.
    #[wasm_bindgen(js_name = indexPlan)]
    pub fn index_plan(&self) -> Result<JsValue, JsError> {
        to_js(
            &index::plan(&self.inner)
                .into_iter()
                .map(|w| json!({"path": w.path, "action": w.action, "contents": w.contents}))
                .collect::<Vec<_>>(),
        )
    }
}
