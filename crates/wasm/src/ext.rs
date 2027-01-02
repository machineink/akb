// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Extension bindings: LinkML (and AI-XF when available).

use akb_okf::SpecVersion;
use serde_json::json;
use wasm_bindgen::prelude::*;

use crate::{WasmBundle, from_js, to_js};

fn view(schema: Option<String>) -> Result<akb_linkml::SchemaView, JsError> {
    akb_linkml::view_for(schema.as_deref().unwrap_or("okf"))
        .map_err(|e| JsError::new(&e.to_string()))
}

/// Validate one frontmatter object against `okf` (default), `aixf`, or LinkML YAML text.
/// Returns `{class, issues}`.
#[wasm_bindgen(js_name = linkmlValidateFrontmatter)]
pub fn linkml_validate_frontmatter(
    frontmatter: JsValue,
    schema: Option<String>,
) -> Result<JsValue, JsError> {
    let fm: serde_json::Map<String, serde_json::Value> = from_js(frontmatter)?;
    let (class, issues) = akb_linkml::validate_okf_frontmatter(&view(schema)?, &fm);
    to_js(&json!({"class": class, "issues": issues}))
}

/// Generate an artifact from a schema: `json-schema`, `shacl`, `owl`, `markdown` or `yaml`.
#[wasm_bindgen(js_name = linkmlGenerate)]
pub fn linkml_generate(format: &str, schema: Option<String>) -> Result<JsValue, JsError> {
    let name = schema.clone().unwrap_or_else(|| "okf".into());
    let v = view(schema)?;
    match format {
        "json-schema" => to_js(&akb_linkml::to_json_schema(&v, None)),
        "shacl" => Ok(JsValue::from_str(&akb_linkml::to_shacl_turtle(&v))),
        "owl" => Ok(JsValue::from_str(&akb_linkml::to_owl_turtle(&v))),
        "markdown" => Ok(JsValue::from_str(&akb_linkml::to_markdown(&v))),
        "yaml" => Ok(JsValue::from_str(match name.as_str() {
            "aixf" | "ai-xf" => akb_linkml::aixf_schema_source(),
            _ => akb_linkml::okf_schema_source(),
        })),
        other => Err(JsError::new(&format!("unknown format {other}"))),
    }
}

#[wasm_bindgen(js_class = Bundle)]
impl WasmBundle {
    /// Validate every concept against a LinkML schema (`okf` default, `aixf`, or YAML text).
    #[wasm_bindgen(js_name = linkmlValidate)]
    pub fn linkml_validate(&self, schema: Option<String>) -> Result<JsValue, JsError> {
        let mut view = view(schema)?;
        view.add_declared_rels(aixf_of(self).declared_rels);
        let r = akb_linkml::validate_bundle(&view, &self.inner, self.inner.spec_version());
        let _ = SpecVersion::V03;
        to_js(
            &json!({"valid": r.is_valid(), "errors": r.errors, "warnings": r.warnings, "findings": r.findings}),
        )
    }
}

pub(crate) fn aixf_of(b: &WasmBundle) -> akb_aixf::identity::AixfBundle {
    let files = b.files.iter().map(|(p, t)| match t {
        Some(t) => akb_okf::InputFile::text(p.clone(), t.clone()),
        None => akb_okf::InputFile::asset(p.clone()),
    });
    akb_aixf::identity::AixfBundle::from_files(b.inner.root.clone(), files)
}

/// AI-XF conformance level of a bundle: `{level, unmet}`.
#[wasm_bindgen(js_name = aixfLevel)]
pub fn aixf_level(b: &WasmBundle) -> Result<JsValue, JsError> {
    to_js(&akb_aixf::conformance::conformance_level(&aixf_of(b)))
}

/// Canonical serialisation (AI-XF Appendix D) of a concept document.
#[wasm_bindgen(js_name = aixfCanonicalize)]
pub fn aixf_canonicalize(text: &str) -> Result<String, JsError> {
    akb_aixf::canonical::canonicalize_text(text).map_err(|e| JsError::new(&e.to_string()))
}

/// Content hash (`sha256:…`) of a concept document's canonical form.
#[wasm_bindgen(js_name = aixfContentHash)]
pub fn aixf_content_hash(text: &str) -> Result<String, JsError> {
    akb_aixf::canonical::content_hash_text(text).map_err(|e| JsError::new(&e.to_string()))
}

#[wasm_bindgen(js_class = Bundle)]
impl WasmBundle {
    /// AI-XF findings (`aixf/...` rules) merged with OKF findings.
    #[wasm_bindgen(js_name = aixfValidate)]
    pub fn aixf_validate(&self, now_millis: Option<f64>) -> Result<JsValue, JsError> {
        let opts = akb_okf::validate::Options::at(crate::now_from(now_millis));
        let mut r = akb_okf::validate::validate(&self.inner, opts);
        r.extend(akb_aixf::validate::validate(&aixf_of(self), opts));
        r.sort();
        to_js(
            &json!({"valid": r.is_valid(), "errors": r.errors, "warnings": r.warnings, "findings": r.findings}),
        )
    }

    /// AI-XF typed edges.
    #[wasm_bindgen(js_name = typedGraph)]
    pub fn typed_graph(&self) -> Result<JsValue, JsError> {
        to_js(&akb_aixf::links::typed_graph(&aixf_of(self)))
    }
}
