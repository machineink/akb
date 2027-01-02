// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Markdown documentation of a [`SchemaView`].

use crate::model::SlotDefinition;
use crate::view::SchemaView;

/// Render human-readable Markdown documentation of the classes (with their
/// induced slots), enums and types of `view`.
pub fn to_markdown(view: &SchemaView) -> String {
    let schema = view.schema();
    let mut out = String::new();
    out.push_str(&format!(
        "# {}\n\n",
        schema.title.as_deref().unwrap_or(&schema.name)
    ));
    out.push_str(&format!("- Schema: `{}` (`{}`)\n", schema.name, schema.id));
    if let Some(v) = &schema.version {
        out.push_str(&format!("- Version: {v}\n"));
    }
    if !view.imported_schemas().is_empty() {
        let names: Vec<String> = view
            .imported_schemas()
            .iter()
            .map(|s| format!("`{}`", s.name))
            .collect();
        out.push_str(&format!("- Imports: {}\n", names.join(", ")));
    }
    out.push('\n');
    if let Some(d) = &schema.description {
        out.push_str(d.trim());
        out.push_str("\n\n");
    }

    out.push_str("## Prefixes\n\n| Prefix | Namespace |\n| --- | --- |\n");
    for (p, ns) in view.prefixes().iter() {
        out.push_str(&format!("| `{p}` | <{ns}> |\n"));
    }
    out.push('\n');

    out.push_str("## Classes\n\n");
    for class in view.all_classes() {
        out.push_str(&format!("### {}\n\n", class.name));
        let mut facts = Vec::new();
        if let Some(uri) = view.class_uri(&class.name) {
            facts.push(format!("URI: <{uri}>"));
        }
        if let Some(p) = &class.is_a {
            facts.push(format!("is_a: [{p}](#{})", anchor(p)));
        }
        if !class.mixins.is_empty() {
            let m: Vec<String> = class
                .mixins
                .iter()
                .map(|m| format!("[{m}](#{})", anchor(m)))
                .collect();
            facts.push(format!("mixins: {}", m.join(", ")));
        }
        let okf_types = class.annotation_strings("okf_type");
        if !okf_types.is_empty() {
            facts.push(format!(
                "validates `type`: {}",
                okf_types
                    .iter()
                    .map(|t| format!("`{t}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        for (flag, on) in [
            ("tree root", class.is_tree_root()),
            ("abstract", class.is_abstract()),
            ("mixin", class.is_mixin()),
            ("closed", class.is_closed()),
        ] {
            if on {
                facts.push(flag.to_string());
            }
        }
        for f in facts {
            out.push_str(&format!("- {f}\n"));
        }
        out.push('\n');
        if let Some(d) = &class.description {
            out.push_str(d.trim());
            out.push_str("\n\n");
        }
        let slots = view.induced_slots(&class.name);
        if !slots.is_empty() {
            out.push_str(
                "| Key | Range | Cardinality | Description |\n| --- | --- | --- | --- |\n",
            );
            for s in &slots {
                out.push_str(&format!(
                    "| `{}` | {} | {} | {} |\n",
                    s.key(),
                    range_text(view, s),
                    cardinality(s),
                    table_cell(s.description.as_deref().unwrap_or(""))
                ));
            }
            out.push('\n');
        }
    }

    let enums: Vec<_> = view.all_enums().collect();
    if !enums.is_empty() {
        out.push_str("## Enums\n\n");
        for e in enums {
            out.push_str(&format!("### {}\n\n", e.name));
            if e.is_open_vocabulary() {
                out.push_str("- Open vocabulary: other values are kept and produce a warning.\n\n");
            }
            if let Some(d) = &e.description {
                out.push_str(d.trim());
                out.push_str("\n\n");
            }
            out.push_str("| Value | Description |\n| --- | --- |\n");
            for (text, pv) in e.permissible_values.iter() {
                let mut desc = pv.description.clone().unwrap_or_default();
                let notes: Vec<String> = pv
                    .annotations
                    .iter()
                    .map(|(k, v)| {
                        format!(
                            "{k}: {}",
                            v.as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| v.to_string())
                        )
                    })
                    .collect();
                if !notes.is_empty() {
                    desc.push_str(&format!(" ({})", notes.join("; ")));
                }
                out.push_str(&format!("| `{text}` | {} |\n", table_cell(desc.trim())));
            }
            out.push('\n');
        }
    }

    let types: Vec<_> = view
        .all_types()
        .filter(|t| t.from_schema.as_deref() != Some("types"))
        .collect();
    if !types.is_empty() {
        out.push_str(
            "## Types\n\n| Type | Base | Pattern | Description |\n| --- | --- | --- | --- |\n",
        );
        for t in types {
            out.push_str(&format!(
                "| `{}` | {} | {} | {} |\n",
                t.name,
                t.typeof_.as_deref().unwrap_or(""),
                t.pattern
                    .as_deref()
                    .map(|p| format!("`{}`", p.replace('|', "\\|")))
                    .unwrap_or_default(),
                table_cell(t.description.as_deref().unwrap_or(""))
            ));
        }
        out.push('\n');
    }
    out
}

fn anchor(name: &str) -> String {
    name.to_lowercase()
}

fn table_cell(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('|', "\\|")
}

fn range_text(view: &SchemaView, slot: &SlotDefinition) -> String {
    let link = |r: &str| {
        if view.class(r).is_some() || view.get_enum(r).is_some() {
            format!("[{r}](#{})", anchor(r))
        } else {
            r.to_string()
        }
    };
    if slot.any_of.is_empty() {
        slot.range.as_deref().map(link).unwrap_or_default()
    } else {
        slot.any_of
            .iter()
            .filter_map(|a| a.range.as_deref())
            .map(link)
            .collect::<Vec<_>>()
            .join(" or ")
    }
}

fn cardinality(slot: &SlotDefinition) -> String {
    let min = if slot.is_required() { "1" } else { "0" };
    let max = if slot.is_multivalued() { "*" } else { "1" };
    let mut s = format!("{min}..{max}");
    if slot.is_recommended() {
        s.push_str(" (recommended)");
    }
    if slot.deprecated.is_some() {
        s.push_str(" (deprecated)");
    }
    s
}
