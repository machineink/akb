// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! [`SchemaView`]: a schema merged with its imports, with inheritance,
//! induced slots, range resolution and URI expansion.

use std::collections::{HashMap, HashSet};

use regex::Regex;

use crate::LinkmlError;
use crate::load::{ImportResolver, builtin_types};
use crate::model::{
    ClassDefinition, EnumDefinition, NamedMap, PermissibleValue, SchemaDefinition, SlotDefinition,
    TypeDefinition,
};

/// Namespaces that are always known to [`SchemaView::expand_curie`], after the schema prefixes.
pub const WELL_KNOWN_PREFIXES: &[(&str, &str)] = &[
    ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
    ("owl", "http://www.w3.org/2002/07/owl#"),
    ("sh", "http://www.w3.org/ns/shacl#"),
    ("skos", "http://www.w3.org/2004/02/skos/core#"),
    ("dcterms", "http://purl.org/dc/terms/"),
    ("prov", "http://www.w3.org/ns/prov#"),
    ("linkml", "https://w3id.org/linkml/"),
    ("shex", "http://www.w3.org/ns/shex#"),
];

/// The built-in LinkML type a type ultimately derives from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BaseType {
    /// `string`
    String,
    /// `integer`
    Integer,
    /// `boolean`
    Boolean,
    /// `float`
    Float,
    /// `double`
    Double,
    /// `decimal`
    Decimal,
    /// `time`
    Time,
    /// `date`
    Date,
    /// `datetime`
    Datetime,
    /// `date_or_datetime`
    DateOrDatetime,
    /// `uriorcurie`
    Uriorcurie,
    /// `curie`
    Curie,
    /// `uri`
    Uri,
    /// `ncname`
    Ncname,
    /// `objectidentifier`
    Objectidentifier,
    /// `nodeidentifier`
    Nodeidentifier,
    /// `jsonpointer`
    Jsonpointer,
    /// `jsonpath`
    Jsonpath,
    /// `sparqlpath`
    Sparqlpath,
}

impl BaseType {
    /// The built-in type named `name`, if any.
    pub fn from_builtin_name(name: &str) -> Option<Self> {
        Some(match name {
            "string" => Self::String,
            "integer" => Self::Integer,
            "boolean" => Self::Boolean,
            "float" => Self::Float,
            "double" => Self::Double,
            "decimal" => Self::Decimal,
            "time" => Self::Time,
            "date" => Self::Date,
            "datetime" => Self::Datetime,
            "date_or_datetime" => Self::DateOrDatetime,
            "uriorcurie" => Self::Uriorcurie,
            "curie" => Self::Curie,
            "uri" => Self::Uri,
            "ncname" => Self::Ncname,
            "objectidentifier" => Self::Objectidentifier,
            "nodeidentifier" => Self::Nodeidentifier,
            "jsonpointer" => Self::Jsonpointer,
            "jsonpath" => Self::Jsonpath,
            "sparqlpath" => Self::Sparqlpath,
            _ => return None,
        })
    }

    /// The built-in type name.
    pub fn name(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
            Self::Float => "float",
            Self::Double => "double",
            Self::Decimal => "decimal",
            Self::Time => "time",
            Self::Date => "date",
            Self::Datetime => "datetime",
            Self::DateOrDatetime => "date_or_datetime",
            Self::Uriorcurie => "uriorcurie",
            Self::Curie => "curie",
            Self::Uri => "uri",
            Self::Ncname => "ncname",
            Self::Objectidentifier => "objectidentifier",
            Self::Nodeidentifier => "nodeidentifier",
            Self::Jsonpointer => "jsonpointer",
            Self::Jsonpath => "jsonpath",
            Self::Sparqlpath => "sparqlpath",
        }
    }

    /// Whether values are JSON numbers (`integer`, `float`, `double`, `decimal`).
    pub fn is_numeric(self) -> bool {
        matches!(
            self,
            Self::Integer | Self::Float | Self::Double | Self::Decimal
        )
    }

    /// The datatype IRI of the RDF literals that [`crate::rdf::project_instance`]
    /// emits and [`crate::gen_shacl`] requires: `xsd:integer`, `xsd:double`
    /// (all non-integer numbers), `xsd:boolean`, and `xsd:string` for every
    /// other type. Dates and timestamps stay strings, as OKF keeps them
    /// (AI-XF v0.6.2 Appendix D.1); their form is checked with `sh:pattern`.
    pub fn rdf_datatype(self) -> &'static str {
        match self {
            Self::Integer => crate::rdf::XSD_INTEGER,
            Self::Float | Self::Double | Self::Decimal => crate::rdf::XSD_DOUBLE,
            Self::Boolean => crate::rdf::XSD_BOOLEAN,
            _ => crate::rdf::XSD_STRING,
        }
    }
}

/// What a range name refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RangeKind {
    /// A built-in or custom type, with the built-in type it derives from.
    Type {
        /// The type name as written in the range.
        name: String,
        /// The built-in base type.
        base: BaseType,
    },
    /// An enum.
    Enum(String),
    /// A class.
    Class(String),
    /// A name that resolves to no element.
    Unknown(String),
}

/// The enum of typed-link `rel` values in the AI-XF schema.
pub const REL_ENUM: &str = "RelationshipType";

/// A schema merged with its (transitive) imports.
///
/// Elements of an importing schema replace same-named imported elements.
/// Element order follows the schemas in load order (imports first).
#[derive(Debug, Clone)]
pub struct SchemaView {
    schema: SchemaDefinition,
    imported: Vec<SchemaDefinition>,
    classes: NamedMap<ClassDefinition>,
    slots: NamedMap<SlotDefinition>,
    enums: NamedMap<EnumDefinition>,
    types: NamedMap<TypeDefinition>,
    prefixes: NamedMap<String>,
    namespaces: NamedMap<String>,
    default_ranges: NamedMap<String>,
    regexes: HashMap<String, Regex>,
}

impl SchemaView {
    /// Build a view of `schema`, resolving its imports (transitively) with `resolver`.
    ///
    /// Fails when an import cannot be resolved or parsed, when a class, slot,
    /// range or parent does not resolve, or when a pattern is not a valid
    /// regular expression.
    pub fn new(
        schema: SchemaDefinition,
        resolver: &dyn ImportResolver,
    ) -> Result<Self, LinkmlError> {
        let mut imported = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        seen.insert(schema.name.clone());
        seen.insert(schema.id.clone());
        let mut stack = vec![schema.name.clone()];
        load_imports(&schema, resolver, &mut seen, &mut stack, &mut imported)?;

        let mut view = SchemaView {
            schema,
            imported,
            classes: NamedMap::new(),
            slots: NamedMap::new(),
            enums: NamedMap::new(),
            types: NamedMap::new(),
            prefixes: NamedMap::new(),
            namespaces: NamedMap::new(),
            default_ranges: NamedMap::new(),
            regexes: HashMap::new(),
        };
        for t in builtin_types() {
            view.types.insert(t.name.clone(), t);
        }
        let all: Vec<SchemaDefinition> = view
            .imported
            .iter()
            .chain(std::iter::once(&view.schema))
            .cloned()
            .collect();
        for s in &all {
            for (k, v) in s.prefixes.iter() {
                view.prefixes.insert(k, v.clone());
            }
        }
        for s in &all {
            let ns = view.schema_namespace(s);
            view.namespaces.insert(s.name.clone(), ns);
            if let Some(r) = &s.default_range {
                view.default_ranges.insert(s.name.clone(), r.clone());
            }
            for (k, v) in s.classes.iter() {
                view.classes.insert(k, v.clone());
            }
            for (k, v) in s.slots.iter() {
                view.slots.insert(k, v.clone());
            }
            for (k, v) in s.enums.iter() {
                view.enums.insert(k, v.clone());
            }
            for (k, v) in s.types.iter() {
                view.types.insert(k, v.clone());
            }
        }
        view.check_references()?;
        view.compile_patterns()?;
        Ok(view)
    }

    fn schema_namespace(&self, s: &SchemaDefinition) -> String {
        if let Some(dp) = &s.default_prefix {
            if dp.contains("://") {
                return dp.clone();
            }
            if let Some(ns) = s.prefixes.get(dp).or_else(|| self.prefixes.get(dp)) {
                return ns.clone();
            }
        }
        if s.id.ends_with('/') || s.id.ends_with('#') {
            s.id.clone()
        } else {
            format!("{}/", s.id)
        }
    }

    fn check_references(&self) -> Result<(), LinkmlError> {
        let unresolved = |what: String| Err(LinkmlError::Unresolved(what));
        for c in self.classes.values() {
            for parent in c.is_a.iter().chain(c.mixins.iter()) {
                if !self.classes.contains_key(parent) {
                    return unresolved(format!("class `{}` has unknown parent `{parent}`", c.name));
                }
            }
            for s in &c.slots {
                if !self.slots.contains_key(s) {
                    return unresolved(format!("class `{}` uses unknown slot `{s}`", c.name));
                }
            }
        }
        // Detect inheritance cycles before computing induced slots.
        for c in self.classes.values() {
            let mut cur = c.is_a.clone();
            let mut steps = 0usize;
            while let Some(p) = cur {
                steps += 1;
                if p == c.name || steps > self.classes.len() {
                    return Err(LinkmlError::Unresolved(format!(
                        "class `{}` has an is_a cycle",
                        c.name
                    )));
                }
                cur = self.classes.get(&p).and_then(|pc| pc.is_a.clone());
            }
        }
        for t in self.types.values() {
            if let Some(parent) = &t.typeof_
                && !self.types.contains_key(parent)
            {
                return unresolved(format!("type `{}` has unknown typeof `{parent}`", t.name));
            }
            if self.type_base(&t.name).is_none() {
                return unresolved(format!(
                    "type `{}` does not derive from a built-in type",
                    t.name
                ));
            }
        }
        let check_range = |owner: &str, slot: &str, range: &str| -> Result<(), LinkmlError> {
            match self.range_kind(range) {
                RangeKind::Unknown(r) => Err(LinkmlError::Unresolved(format!(
                    "slot `{owner}.{slot}` has unknown range `{r}`"
                ))),
                _ => Ok(()),
            }
        };
        for s in self.slots.values() {
            for r in s
                .range
                .iter()
                .chain(s.any_of.iter().filter_map(|a| a.range.as_ref()))
            {
                check_range("", &s.name, r)?;
            }
        }
        for c in self.classes.values() {
            for s in self.induced_slots(&c.name) {
                for r in s
                    .range
                    .iter()
                    .chain(s.any_of.iter().filter_map(|a| a.range.as_ref()))
                {
                    check_range(&c.name, &s.name, r)?;
                }
            }
        }
        Ok(())
    }

    fn compile_patterns(&mut self) -> Result<(), LinkmlError> {
        let mut patterns: Vec<String> = Vec::new();
        for t in self.types.values() {
            patterns.extend(t.pattern.clone());
        }
        let mut slot_defs: Vec<&SlotDefinition> = self.slots.values().collect();
        for c in self.classes.values() {
            slot_defs.extend(c.attributes.values());
            slot_defs.extend(c.slot_usage.values());
        }
        for s in slot_defs {
            patterns.extend(s.pattern.clone());
            patterns.extend(s.any_of.iter().filter_map(|a| a.pattern.clone()));
        }
        for p in patterns {
            if self.regexes.contains_key(&p) {
                continue;
            }
            let re = Regex::new(&p).map_err(|e| LinkmlError::InvalidPattern {
                pattern: p.clone(),
                message: e.to_string(),
            })?;
            self.regexes.insert(p, re);
        }
        Ok(())
    }

    /// The root schema (as loaded, without imports merged).
    pub fn schema(&self) -> &SchemaDefinition {
        &self.schema
    }

    /// The imported schemas, in load order (transitive imports first).
    pub fn imported_schemas(&self) -> &[SchemaDefinition] {
        &self.imported
    }

    /// All merged prefixes (prefix → namespace IRI).
    pub fn prefixes(&self) -> &NamedMap<String> {
        &self.prefixes
    }

    /// The namespace IRI used for elements of schema `schema_name` without an explicit URI.
    pub fn schema_default_namespace(&self, schema_name: &str) -> Option<&str> {
        self.namespaces.get(schema_name).map(String::as_str)
    }

    /// All classes, in schema order.
    pub fn all_classes(&self) -> impl Iterator<Item = &ClassDefinition> {
        self.classes.values()
    }

    /// All global slots, in schema order.
    pub fn all_slots(&self) -> impl Iterator<Item = &SlotDefinition> {
        self.slots.values()
    }

    /// All enums, in schema order.
    pub fn all_enums(&self) -> impl Iterator<Item = &EnumDefinition> {
        self.enums.values()
    }

    /// All types (built-in first), in schema order.
    pub fn all_types(&self) -> impl Iterator<Item = &TypeDefinition> {
        self.types.values()
    }

    /// The class named `name`.
    pub fn class(&self, name: &str) -> Option<&ClassDefinition> {
        self.classes.get(name)
    }

    /// The global slot named `name`.
    pub fn slot(&self, name: &str) -> Option<&SlotDefinition> {
        self.slots.get(name)
    }

    /// The enum named `name`.
    pub fn get_enum(&self, name: &str) -> Option<&EnumDefinition> {
        self.enums.get(name)
    }

    /// The type named `name`.
    pub fn get_type(&self, name: &str) -> Option<&TypeDefinition> {
        self.types.get(name)
    }

    /// The ancestors of class `name` through `is_a` and `mixins`,
    /// breadth-first, self first (each parent's `is_a` before its mixins).
    /// Empty for an unknown class.
    pub fn class_ancestors(&self, name: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut queue = std::collections::VecDeque::new();
        if self.classes.contains_key(name) {
            queue.push_back(name.to_string());
        }
        while let Some(c) = queue.pop_front() {
            if out.contains(&c) {
                continue;
            }
            if let Some(def) = self.classes.get(&c) {
                queue.extend(def.is_a.iter().cloned());
                queue.extend(def.mixins.iter().cloned());
            }
            out.push(c);
        }
        out
    }

    /// Class `name` and its `is_a` chain only (no mixins), self first. These
    /// are the classes an instance is typed with in RDF.
    pub fn class_is_a_chain(&self, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = self.classes.get(name);
        while let Some(c) = cur {
            if out.contains(&c.name) {
                break;
            }
            out.push(c.name.clone());
            cur = c.is_a.as_deref().and_then(|p| self.classes.get(p));
        }
        out
    }

    /// Whether `class` is `ancestor` or inherits from it (`is_a` or `mixins`).
    pub fn is_descendant_of(&self, class: &str, ancestor: &str) -> bool {
        self.class_ancestors(class).iter().any(|a| a == ancestor)
    }

    /// Names of the slots of `class` (own and inherited slots and
    /// attributes), most general first: the `is_a` parent's slots, then the
    /// class's own, then its mixins'.
    pub fn class_slot_names(&self, class: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut visiting = Vec::new();
        self.collect_slot_names(class, &mut out, &mut visiting);
        out
    }

    fn collect_slot_names(&self, class: &str, out: &mut Vec<String>, visiting: &mut Vec<String>) {
        if visiting.iter().any(|v| v == class) {
            return;
        }
        visiting.push(class.to_string());
        let Some(c) = self.classes.get(class) else {
            return;
        };
        if let Some(p) = &c.is_a {
            self.collect_slot_names(p, out, visiting);
        }
        for s in c
            .slots
            .iter()
            .map(String::as_str)
            .chain(c.attributes.keys())
        {
            if !out.iter().any(|o| o == s) {
                out.push(s.to_string());
            }
        }
        for m in &c.mixins {
            self.collect_slot_names(m, out, visiting);
        }
    }

    /// The induced slot `slot` of `class`: the `slot_usage` refinements and
    /// attributes of the class and its ancestors (most specific first) layered
    /// over the global slot definition. The result has `name` set, `range`
    /// defaulted to the schema's `default_range` (unless `any_of` is used) and
    /// `slot_uri` expanded to a full IRI.
    pub fn induced_slot(&self, class: &str, slot: &str) -> Option<SlotDefinition> {
        if !self.class_slot_names(class).iter().any(|s| s == slot) {
            return None;
        }
        let mut induced = SlotDefinition {
            name: slot.to_string(),
            ..Default::default()
        };
        let mut from_attribute = false;
        for anc in self.class_ancestors(class) {
            let Some(c) = self.classes.get(&anc) else {
                continue;
            };
            if let Some(usage) = c.slot_usage.get(slot) {
                induced.fill_unset_from(usage);
            }
            if !from_attribute && let Some(attr) = c.attributes.get(slot) {
                induced.fill_unset_from(attr);
                from_attribute = true;
            }
        }
        if !from_attribute && let Some(global) = self.slots.get(slot) {
            induced.fill_unset_from(global);
        }
        if induced.range.is_none() && induced.any_of.is_empty() {
            induced.range = Some(self.default_range_for(induced.from_schema.as_deref()));
        }
        induced.slot_uri = Some(match &induced.slot_uri {
            Some(uri) => self.expand_curie(uri),
            None => format!(
                "{}{}",
                self.namespace_for(induced.from_schema.as_deref()),
                slot
            ),
        });
        if !induced.domain_of.iter().any(|d| d == class) {
            induced.domain_of.push(class.to_string());
        }
        Some(induced)
    }

    /// All induced slots of `class`, in [`Self::class_slot_names`] order.
    /// Empty for an unknown class.
    pub fn induced_slots(&self, class: &str) -> Vec<SlotDefinition> {
        self.class_slot_names(class)
            .iter()
            .filter_map(|s| self.induced_slot(class, s))
            .collect()
    }

    fn default_range_for(&self, schema: Option<&str>) -> String {
        schema
            .and_then(|s| self.default_ranges.get(s))
            .or_else(|| self.default_ranges.get(&self.schema.name))
            .cloned()
            .unwrap_or_else(|| "string".to_string())
    }

    fn namespace_for(&self, schema: Option<&str>) -> String {
        schema
            .and_then(|s| self.namespaces.get(s))
            .or_else(|| self.namespaces.get(&self.schema.name))
            .cloned()
            .unwrap_or_default()
    }

    /// What `range` names: a type (with its built-in base), an enum or a class.
    pub fn range_kind(&self, range: &str) -> RangeKind {
        if self.classes.contains_key(range) {
            RangeKind::Class(range.to_string())
        } else if self.enums.contains_key(range) {
            RangeKind::Enum(range.to_string())
        } else if let Some(base) = self.type_base(range) {
            RangeKind::Type {
                name: range.to_string(),
                base,
            }
        } else {
            RangeKind::Unknown(range.to_string())
        }
    }

    /// The range kind of a (typically induced) slot. A slot without a range
    /// uses the root schema's default range.
    pub fn slot_range_kind(&self, slot: &SlotDefinition) -> RangeKind {
        match &slot.range {
            Some(r) => self.range_kind(r),
            None => self.range_kind(&self.default_range_for(slot.from_schema.as_deref())),
        }
    }

    /// The built-in type that type `name` derives from through `typeof`.
    pub fn type_base(&self, name: &str) -> Option<BaseType> {
        let mut cur = name.to_string();
        for _ in 0..=self.types.len() {
            match self.types.get(&cur).and_then(|t| t.typeof_.clone()) {
                Some(parent) => cur = parent,
                None => return BaseType::from_builtin_name(&cur),
            }
        }
        None
    }

    /// The `typeof` chain of type `name`, self first (only types that exist).
    pub fn type_chain(&self, name: &str) -> Vec<&TypeDefinition> {
        let mut out: Vec<&TypeDefinition> = Vec::new();
        let mut cur = self.types.get(name);
        while let Some(t) = cur {
            if out.iter().any(|o| o.name == t.name) {
                break;
            }
            out.push(t);
            cur = t.typeof_.as_deref().and_then(|p| self.types.get(p));
        }
        out
    }

    /// The patterns values of type `name` must match (its own and inherited).
    pub fn type_patterns(&self, name: &str) -> Vec<String> {
        self.type_chain(name)
            .iter()
            .filter_map(|t| t.pattern.clone())
            .collect()
    }

    /// A compiled regular expression for `pattern` (every pattern in the
    /// schema is compiled when the view is built).
    pub fn regex(&self, pattern: &str) -> Option<&Regex> {
        self.regexes.get(pattern)
    }

    /// The expanded IRI of class `name` (`class_uri`, or the defining
    /// schema's default namespace + the class name).
    pub fn class_uri(&self, name: &str) -> Option<String> {
        let c = self.classes.get(name)?;
        Some(match &c.class_uri {
            Some(u) => self.expand_curie(u),
            None => format!("{}{}", self.namespace_for(c.from_schema.as_deref()), c.name),
        })
    }

    /// The expanded IRI of global slot `name`. For attributes and refined
    /// slots use the `slot_uri` of [`Self::induced_slot`].
    pub fn slot_uri(&self, name: &str) -> Option<String> {
        let s = self.slots.get(name)?;
        Some(match &s.slot_uri {
            Some(u) => self.expand_curie(u),
            None => format!("{}{}", self.namespace_for(s.from_schema.as_deref()), s.name),
        })
    }

    /// The expanded IRI of enum `name`.
    pub fn enum_uri(&self, name: &str) -> Option<String> {
        let e = self.enums.get(name)?;
        Some(match &e.enum_uri {
            Some(u) => self.expand_curie(u),
            None => format!("{}{}", self.namespace_for(e.from_schema.as_deref()), e.name),
        })
    }

    /// The expanded IRI of type `name` (its `uri`, or the nearest in its `typeof` chain).
    pub fn type_uri(&self, name: &str) -> Option<String> {
        self.type_chain(name)
            .iter()
            .find_map(|t| t.uri.as_deref())
            .map(|u| self.expand_curie(u))
    }

    /// Expand a CURIE with the schema prefixes (then [`WELL_KNOWN_PREFIXES`]).
    /// Absolute IRIs, `<iri>` forms and unknown prefixes are returned as is.
    pub fn expand_curie(&self, curie: &str) -> String {
        let s = curie.trim();
        if let Some(inner) = s.strip_prefix('<').and_then(|r| r.strip_suffix('>')) {
            return inner.to_string();
        }
        if s.contains("://") {
            return s.to_string();
        }
        if let Some((prefix, local)) = s.split_once(':') {
            if let Some(ns) = self.prefixes.get(prefix) {
                return format!("{ns}{local}");
            }
            if let Some((_, ns)) = WELL_KNOWN_PREFIXES.iter().find(|(p, _)| *p == prefix) {
                return format!("{ns}{local}");
            }
        }
        s.to_string()
    }

    /// The permissible value texts of enum `name` (empty for an unknown enum).
    pub fn permissible_values(&self, name: &str) -> Vec<&str> {
        self.enums
            .get(name)
            .map(|e| e.permissible_values.keys().collect())
            .unwrap_or_default()
    }

    /// The permissible value `text` of enum `name`.
    pub fn permissible_value(&self, name: &str, text: &str) -> Option<&PermissibleValue> {
        self.enums.get(name)?.permissible_values.get(text)
    }

    /// Add `rels` (a bundle's own `vocabularies.rels`, AI-XF §9.3) to the known values of
    /// [`REL_ENUM`], so that validation and generated shapes do not warn about them. Does
    /// nothing when the schema has no such enum or does not mark it `open_vocabulary`: a
    /// bundle cannot widen a closed list.
    pub fn add_declared_rels(&mut self, rels: impl IntoIterator<Item = impl Into<String>>) {
        let Some(e) = self.enums.get_mut(REL_ENUM) else {
            return;
        };
        if !e.is_open_vocabulary() {
            return;
        }
        for rel in rels {
            let rel = rel.into();
            if !e.permissible_values.contains_key(&rel) {
                e.permissible_values
                    .insert(rel, PermissibleValue::default());
            }
        }
    }

    /// Whether values outside the enum of `slot` produce warnings rather than
    /// errors: annotation `open_vocabulary: true` on the slot or on its enum.
    pub fn is_open_vocabulary(&self, slot: &SlotDefinition) -> bool {
        slot.is_open_vocabulary()
            || slot
                .range
                .as_deref()
                .and_then(|r| self.enums.get(r))
                .is_some_and(EnumDefinition::is_open_vocabulary)
    }

    /// The class that validates frontmatter with `type: <type_value>`.
    ///
    /// Classes declare the `type` values they validate with annotation
    /// `okf_type` (a string or a list). Exact matches win over the wildcard
    /// `"*"`; among several matches the most specific class (most ancestors)
    /// wins, then the one defined last (the importing schema). Without any
    /// match, the [`Self::tree_root`] class is returned. Abstract classes and
    /// mixins never match.
    pub fn class_for_okf_type(&self, type_value: &str) -> Option<String> {
        let mut exact: Vec<&ClassDefinition> = Vec::new();
        let mut wildcard: Vec<&ClassDefinition> = Vec::new();
        for c in self
            .classes
            .values()
            .filter(|c| !c.is_abstract() && !c.is_mixin())
        {
            for v in c.annotation_strings("okf_type") {
                if v == "*" {
                    wildcard.push(c);
                } else if v == type_value {
                    exact.push(c);
                }
            }
        }
        let pick = |cands: &[&ClassDefinition]| {
            cands
                .iter()
                .max_by_key(|c| self.class_ancestors(&c.name).len())
                .map(|c| c.name.clone())
        };
        pick(&exact)
            .or_else(|| pick(&wildcard))
            .or_else(|| self.tree_root())
    }

    /// The tree-root class: one declared by the root schema if any, else the
    /// most specific imported tree root.
    pub fn tree_root(&self) -> Option<String> {
        let roots: Vec<&ClassDefinition> =
            self.classes.values().filter(|c| c.is_tree_root()).collect();
        let own: Vec<&ClassDefinition> = roots
            .iter()
            .copied()
            .filter(|c| c.from_schema.as_deref() == Some(self.schema.name.as_str()))
            .collect();
        let cands = if own.is_empty() { roots } else { own };
        cands
            .iter()
            .max_by_key(|c| self.class_ancestors(&c.name).len())
            .map(|c| c.name.clone())
    }
}

fn load_imports(
    schema: &SchemaDefinition,
    resolver: &dyn ImportResolver,
    seen: &mut HashSet<String>,
    stack: &mut Vec<String>,
    out: &mut Vec<SchemaDefinition>,
) -> Result<(), LinkmlError> {
    for import in &schema.imports {
        if seen.contains(import) {
            continue;
        }
        let text = resolver
            .resolve(import)
            .ok_or_else(|| LinkmlError::UnresolvedImport(import.clone()))?;
        let imported = SchemaDefinition::from_yaml_str(&text)?;
        seen.insert(import.clone());
        if stack.contains(&imported.name)
            || seen.contains(&imported.name)
            || seen.contains(&imported.id)
        {
            continue;
        }
        seen.insert(imported.name.clone());
        seen.insert(imported.id.clone());
        stack.push(imported.name.clone());
        load_imports(&imported, resolver, seen, stack, out)?;
        stack.pop();
        out.push(imported);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::DefaultImportResolver;

    fn view(src: &str) -> Result<SchemaView, LinkmlError> {
        SchemaView::new(
            SchemaDefinition::from_yaml_str(src)?,
            &DefaultImportResolver,
        )
    }

    #[test]
    fn unknown_range_is_rejected() {
        let err =
            view("id: https://x\nname: x\nslots:\n  a:\n    range: Nope\n").expect_err("must fail");
        assert!(matches!(err, LinkmlError::Unresolved(_)), "{err}");
    }

    #[test]
    fn invalid_pattern_is_rejected() {
        let err = view("id: https://x\nname: x\nslots:\n  a:\n    pattern: \"(\"\n")
            .expect_err("must fail");
        assert!(matches!(err, LinkmlError::InvalidPattern { .. }), "{err}");
    }

    #[test]
    fn unresolved_import_is_rejected() {
        let err = view("id: https://x\nname: x\nimports: [elsewhere]\n").expect_err("must fail");
        assert!(matches!(err, LinkmlError::UnresolvedImport(_)), "{err}");
    }

    #[test]
    fn default_namespace_from_id() {
        let v = view("id: https://ex.org/s\nname: s\nclasses:\n  A: {}\n").expect("view");
        assert_eq!(v.class_uri("A").as_deref(), Some("https://ex.org/s/A"));
    }
}
