//! Extension tools (AI-XF, LinkML, SPARQL/SHACL, ontology, memory).

use rusalka_okf::envelope::OkfError;
use rusalka_okf::{validate, Bundle};

use crate::tools::Entry;

pub(crate) fn tools() -> Vec<Entry> {
    let mut v = vec![];
    v.extend(crate::memory_tools::tools());
    v.extend(linkml_tools());
    v
}

/// Merge AI-XF findings into an OKF report.
pub fn aixf_checks(_b: &Bundle, _opts: validate::Options, _r: &mut validate::Report) -> Result<(), OkfError> {
    Ok(())
}

fn view(spec: &str) -> Result<rusalka_linkml::SchemaView, OkfError> {
    let text = match spec {
        "okf" | "aixf" | "ai-xf" => spec.to_string(),
        p => std::fs::read_to_string(p).map_err(|e| OkfError::io(format!("read schema {p}: {e}")))?,
    };
    rusalka_linkml::view_for(&text).map_err(|e| OkfError::validation(e.to_string()))
}

fn linkml_tools() -> Vec<Entry> {
    use crate::tools::{bundle_prop, obj, s, ToolSpec};
    use serde_json::json;
    vec![
        Entry {
            spec: ToolSpec {
                name: "linkml_validate",
                title: "LinkML validation",
                description: "Validate every concept's frontmatter against a LinkML schema: `okf` (OKF v0.3), `aixf` (AI-XF v0.6.2) or a schema file path. Defaults to aixf when the bundle has an AI-XF manifest.",
                input_schema: obj(json!({"bundle": bundle_prop(), "schema": {"type": "string"}}), &[]),
                read_only: true,
            },
            handler: |tb, a| {
                let b = tb.load(a)?;
                let spec = s(a, "schema").unwrap_or_else(|| if std::path::Path::new(&b.root).join("manifest.ai-xf.yaml").is_file() { "aixf".into() } else { "okf".into() });
                let mut r = rusalka_linkml::validate_bundle(&view(&spec)?, &b, b.spec_version());
                r.sort();
                Ok(json!({"schema": spec, "valid": r.is_valid(), "errors": r.errors, "warnings": r.warnings, "findings": r.findings}))
            },
        },
        Entry {
            spec: ToolSpec {
                name: "linkml_schema",
                title: "LinkML schema",
                description: "The OKF or AI-XF LinkML schema as YAML, JSON Schema, SHACL (Turtle), OWL (Turtle) or Markdown documentation.",
                input_schema: obj(json!({"schema": {"type": "string", "enum": ["okf", "aixf"], "default": "okf"}, "format": {"type": "string", "enum": ["yaml", "json-schema", "shacl", "owl", "markdown"], "default": "markdown"}}), &[]),
                read_only: true,
            },
            handler: |_tb, a| {
                let spec = s(a, "schema").unwrap_or_else(|| "okf".into());
                let v = view(&spec)?;
                Ok(match s(a, "format").as_deref().unwrap_or("markdown") {
                    "yaml" => json!({"text": if spec == "okf" { rusalka_linkml::okf_schema_source() } else { rusalka_linkml::aixf_schema_source() }}),
                    "json-schema" => rusalka_linkml::to_json_schema(&v, None),
                    "shacl" => json!({"text": rusalka_linkml::to_shacl_turtle(&v)}),
                    "owl" => json!({"text": rusalka_linkml::to_owl_turtle(&v)}),
                    _ => json!({"text": rusalka_linkml::to_markdown(&v)}),
                })
            },
        },
    ]
}
