// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! Serde model of the LinkML metamodel subset used by the OKF and AI-XF schemas.
//!
//! The structs tolerate unknown metamodel keys (no `deny_unknown_fields`), so
//! schemas written for the full LinkML metamodel 1.9.x load and the keys this
//! crate does not interpret are ignored. Lenient forms are accepted where
//! LinkML YAML commonly varies: prefixes as `prefix: iri` or
//! `{prefix_prefix, prefix_reference}`, annotations as `key: value` or
//! `key: {tag, value}`, permissible values as `text:` (null) or a mapping.

use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, DeserializeOwned, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// An insertion-ordered map from element names to definitions.
///
/// Schema element order is kept so that generated documents, shapes and
/// ontologies follow the order of the schema source.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedMap<V> {
    entries: Vec<(String, V)>,
}

impl<V> Default for NamedMap<V> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<V> NamedMap<V> {
    /// An empty map.
    pub fn new() -> Self {
        Self::default()
    }

    /// The value stored under `key`.
    pub fn get(&self, key: &str) -> Option<&V> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// The mutable value stored under `key`.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.entries
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    /// Whether `key` is present.
    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Insert `value` under `key`, replacing an existing value in place
    /// (keeping its position) or appending a new entry.
    pub fn insert(&mut self, key: impl Into<String>, value: V) {
        let key = key.into();
        match self.get_mut(&key) {
            Some(slot) => *slot = value,
            None => self.entries.push((key, value)),
        }
    }

    /// Entries in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &V)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Mutable entries in insertion order.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut V)> {
        self.entries.iter_mut().map(|(k, v)| (k.as_str(), v))
    }

    /// Keys in insertion order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(k, _)| k.as_str())
    }

    /// Values in insertion order.
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|(_, v)| v)
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the map is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<V: Serialize> Serialize for NamedMap<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.entries.len()))?;
        for (k, v) in &self.entries {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

/// Deserializes a mapping; a null value for a key becomes `V::default()`, and
/// a null map becomes an empty map.
impl<'de, V: DeserializeOwned + Default> Deserialize<'de> for NamedMap<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MapVisitor<V>(PhantomData<V>);
        impl<'de, V: DeserializeOwned + Default> Visitor<'de> for MapVisitor<V> {
            type Value = NamedMap<V>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a mapping of names to definitions")
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(NamedMap::new())
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(NamedMap::new())
            }
            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut out = NamedMap::new();
                while let Some((key, value)) = access.next_entry::<String, Option<V>>()? {
                    out.insert(key, value.unwrap_or_default());
                }
                Ok(out)
            }
        }
        deserializer.deserialize_any(MapVisitor(PhantomData))
    }
}

/// Annotations: tag → value. Both `tag: value` and `tag: {tag, value}` (and a
/// list of `{tag, value}`) are accepted; values are normalised to the plain
/// value.
pub type Annotations = NamedMap<Value>;

/// A LinkML schema (`SchemaDefinition`), restricted to the metaslots this crate uses.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SchemaDefinition {
    /// The schema IRI (`id`).
    pub id: String,
    /// The schema name, used to refer to it in imports.
    pub name: String,
    /// Human-readable title.
    #[serde(deserialize_with = "de_opt_string")]
    pub title: Option<String>,
    /// Description.
    #[serde(deserialize_with = "de_opt_string")]
    pub description: Option<String>,
    /// Schema version.
    #[serde(deserialize_with = "de_opt_string")]
    pub version: Option<String>,
    /// License of the schema.
    #[serde(deserialize_with = "de_opt_string")]
    pub license: Option<String>,
    /// Prefix name → namespace IRI.
    #[serde(deserialize_with = "de_prefixes")]
    pub prefixes: NamedMap<String>,
    /// Prefix used for elements without an explicit URI.
    #[serde(deserialize_with = "de_opt_string")]
    pub default_prefix: Option<String>,
    /// Range for slots that declare none.
    #[serde(deserialize_with = "de_opt_string")]
    pub default_range: Option<String>,
    /// Imported schemas (`linkml:types`, schema names or IRIs).
    #[serde(deserialize_with = "de_string_list")]
    pub imports: Vec<String>,
    /// Classes by name.
    pub classes: NamedMap<ClassDefinition>,
    /// Slots by name.
    pub slots: NamedMap<SlotDefinition>,
    /// Enums by name.
    pub enums: NamedMap<EnumDefinition>,
    /// Types by name.
    pub types: NamedMap<TypeDefinition>,
    /// Subsets by name (kept as raw values).
    pub subsets: NamedMap<Value>,
    /// Schema-level annotations.
    #[serde(deserialize_with = "de_annotations")]
    pub annotations: Annotations,
}

impl SchemaDefinition {
    /// Fill the `name` and `from_schema` fields of every element from its map
    /// key and this schema's name. Called by the loader.
    pub fn fill_element_names(&mut self) {
        let schema = self.name.clone();
        for (name, class) in self.classes.iter_mut() {
            class.name = name.to_string();
            class.from_schema = Some(schema.clone());
            for (attr_name, attr) in class.attributes.iter_mut() {
                attr.name = attr_name.to_string();
                attr.from_schema = Some(schema.clone());
            }
            for (usage_name, usage) in class.slot_usage.iter_mut() {
                usage.name = usage_name.to_string();
            }
        }
        for (name, slot) in self.slots.iter_mut() {
            slot.name = name.to_string();
            slot.from_schema = Some(schema.clone());
        }
        for (name, e) in self.enums.iter_mut() {
            e.name = name.to_string();
            e.from_schema = Some(schema.clone());
        }
        for (name, t) in self.types.iter_mut() {
            t.name = name.to_string();
            t.from_schema = Some(schema.clone());
        }
    }
}

/// A LinkML class (`ClassDefinition`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClassDefinition {
    /// Class name (filled from the map key).
    #[serde(skip)]
    pub name: String,
    /// Name of the schema that defines the class (filled by the loader).
    #[serde(skip)]
    pub from_schema: Option<String>,
    /// Description.
    #[serde(deserialize_with = "de_opt_string")]
    pub description: Option<String>,
    /// Parent class.
    #[serde(deserialize_with = "de_opt_string")]
    pub is_a: Option<String>,
    /// Mixin classes.
    #[serde(deserialize_with = "de_string_list")]
    pub mixins: Vec<String>,
    /// Abstract classes have no direct instances.
    #[serde(rename = "abstract", deserialize_with = "de_opt_bool")]
    pub abstract_: Option<bool>,
    /// Mixin classes only contribute slots to other classes.
    #[serde(deserialize_with = "de_opt_bool")]
    pub mixin: Option<bool>,
    /// Names of the (global) slots the class uses.
    #[serde(deserialize_with = "de_string_list")]
    pub slots: Vec<String>,
    /// Slots defined inline on the class.
    pub attributes: NamedMap<SlotDefinition>,
    /// Refinements of inherited or own slots for this class and its descendants.
    pub slot_usage: NamedMap<SlotDefinition>,
    /// Class IRI or CURIE.
    #[serde(deserialize_with = "de_opt_string")]
    pub class_uri: Option<String>,
    /// Whether this is the root class of a document.
    #[serde(deserialize_with = "de_opt_bool")]
    pub tree_root: Option<bool>,
    /// Annotations (`okf_type`, `closed`, …).
    #[serde(deserialize_with = "de_annotations")]
    pub annotations: Annotations,
    /// Deprecation note.
    #[serde(deserialize_with = "de_opt_string")]
    pub deprecated: Option<String>,
}

impl ClassDefinition {
    /// Whether the class is abstract.
    pub fn is_abstract(&self) -> bool {
        self.abstract_.unwrap_or(false)
    }

    /// Whether the class is a mixin.
    pub fn is_mixin(&self) -> bool {
        self.mixin.unwrap_or(false)
    }

    /// Whether the class is a tree root.
    pub fn is_tree_root(&self) -> bool {
        self.tree_root.unwrap_or(false)
    }

    /// Whether the class carries annotation `closed: true` (unknown keys are
    /// then reported as warnings).
    pub fn is_closed(&self) -> bool {
        annotation_is_true(&self.annotations, "closed")
    }

    /// The string value(s) of an annotation (a string, or a list of strings).
    pub fn annotation_strings(&self, tag: &str) -> Vec<String> {
        annotation_strings(&self.annotations, tag)
    }
}

/// One alternative of a slot's `any_of` (an anonymous slot expression).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnonymousSlotExpression {
    /// Range of this alternative.
    #[serde(deserialize_with = "de_opt_string")]
    pub range: Option<String>,
    /// Pattern of this alternative.
    #[serde(deserialize_with = "de_opt_string")]
    pub pattern: Option<String>,
    /// Exact string value of this alternative.
    #[serde(deserialize_with = "de_opt_string")]
    pub equals_string: Option<String>,
    /// Inclusive minimum of this alternative.
    #[serde(deserialize_with = "de_opt_f64")]
    pub minimum_value: Option<f64>,
    /// Inclusive maximum of this alternative.
    #[serde(deserialize_with = "de_opt_f64")]
    pub maximum_value: Option<f64>,
}

/// A LinkML slot (`SlotDefinition`). Also used for attributes, `slot_usage`
/// refinements and induced slots. Every metaslot is optional so refinements
/// can be layered: an unset value inherits.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlotDefinition {
    /// Slot name (filled from the map key).
    #[serde(skip)]
    pub name: String,
    /// Name of the schema that defines the slot (filled by the loader).
    #[serde(skip)]
    pub from_schema: Option<String>,
    /// Description.
    #[serde(deserialize_with = "de_opt_string")]
    pub description: Option<String>,
    /// Range: a type, enum or class name.
    #[serde(deserialize_with = "de_opt_string")]
    pub range: Option<String>,
    /// A value is required (missing ⇒ error).
    #[serde(deserialize_with = "de_opt_bool")]
    pub required: Option<bool>,
    /// A value is recommended (missing ⇒ warning).
    #[serde(deserialize_with = "de_opt_bool")]
    pub recommended: Option<bool>,
    /// The slot holds a list.
    #[serde(deserialize_with = "de_opt_bool")]
    pub multivalued: Option<bool>,
    /// The slot is the identifier of its class.
    #[serde(deserialize_with = "de_opt_bool")]
    pub identifier: Option<bool>,
    /// The slot is a key of its class.
    #[serde(deserialize_with = "de_opt_bool")]
    pub key: Option<bool>,
    /// Regular expression a string value must match.
    #[serde(deserialize_with = "de_opt_string")]
    pub pattern: Option<String>,
    /// Inclusive numeric minimum.
    #[serde(deserialize_with = "de_opt_f64")]
    pub minimum_value: Option<f64>,
    /// Inclusive numeric maximum.
    #[serde(deserialize_with = "de_opt_f64")]
    pub maximum_value: Option<f64>,
    /// Predicate IRI or CURIE. Induced slots carry the expanded IRI.
    #[serde(deserialize_with = "de_opt_string")]
    pub slot_uri: Option<String>,
    /// The instance key, when it differs from the slot name (for example `ai-xf`).
    #[serde(deserialize_with = "de_opt_string")]
    pub alias: Option<String>,
    /// Class-ranged values are inlined objects.
    #[serde(deserialize_with = "de_opt_bool")]
    pub inlined: Option<bool>,
    /// Inlined class-ranged values are written as a list.
    #[serde(deserialize_with = "de_opt_bool")]
    pub inlined_as_list: Option<bool>,
    /// Alternative ranges; a value is valid when it satisfies one of them.
    pub any_of: Vec<AnonymousSlotExpression>,
    /// Exact string value.
    #[serde(deserialize_with = "de_opt_string")]
    pub equals_string: Option<String>,
    /// Default value expression when absent (informational).
    #[serde(deserialize_with = "de_opt_string")]
    pub ifabsent: Option<String>,
    /// Deprecation note; a present deprecated key produces a warning.
    #[serde(deserialize_with = "de_opt_string")]
    pub deprecated: Option<String>,
    /// Annotations (`open_vocabulary`, …).
    #[serde(deserialize_with = "de_annotations")]
    pub annotations: Annotations,
    /// Classes that use the slot.
    #[serde(deserialize_with = "de_string_list")]
    pub domain_of: Vec<String>,
}

impl SlotDefinition {
    /// The instance key: the `alias` if set, else the slot name.
    pub fn key(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }

    /// Whether the slot is required.
    pub fn is_required(&self) -> bool {
        self.required.unwrap_or(false)
    }

    /// Whether the slot is recommended.
    pub fn is_recommended(&self) -> bool {
        self.recommended.unwrap_or(false)
    }

    /// Whether the slot is multivalued.
    pub fn is_multivalued(&self) -> bool {
        self.multivalued.unwrap_or(false)
    }

    /// Whether the slot carries annotation `open_vocabulary: true`.
    pub fn is_open_vocabulary(&self) -> bool {
        annotation_is_true(&self.annotations, "open_vocabulary")
    }

    /// Fill every metaslot that is unset in `self` from `other`
    /// (LinkML induced-slot semantics: the more specific definition wins).
    pub fn fill_unset_from(&mut self, other: &SlotDefinition) {
        macro_rules! fill {
            ($($f:ident),*) => { $( if self.$f.is_none() { self.$f = other.$f.clone(); } )* };
        }
        fill!(
            description,
            range,
            required,
            recommended,
            multivalued,
            identifier,
            key,
            pattern,
            minimum_value,
            maximum_value,
            slot_uri,
            alias,
            inlined,
            inlined_as_list,
            equals_string,
            ifabsent,
            deprecated
        );
        if self.from_schema.is_none() {
            self.from_schema = other.from_schema.clone();
        }
        if self.any_of.is_empty() {
            self.any_of = other.any_of.clone();
        }
        for (k, v) in other.annotations.iter() {
            if !self.annotations.contains_key(k) {
                self.annotations.insert(k, v.clone());
            }
        }
        for d in &other.domain_of {
            if !self.domain_of.contains(d) {
                self.domain_of.push(d.clone());
            }
        }
    }
}

/// A permissible value of an enum.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PermissibleValue {
    /// Description.
    #[serde(deserialize_with = "de_opt_string")]
    pub description: Option<String>,
    /// IRI or CURIE of the meaning.
    #[serde(deserialize_with = "de_opt_string")]
    pub meaning: Option<String>,
    /// Annotations (`inverse`, `symmetric`, …).
    #[serde(deserialize_with = "de_annotations")]
    pub annotations: Annotations,
}

/// A LinkML enum (`EnumDefinition`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnumDefinition {
    /// Enum name (filled from the map key).
    #[serde(skip)]
    pub name: String,
    /// Name of the schema that defines the enum (filled by the loader).
    #[serde(skip)]
    pub from_schema: Option<String>,
    /// Description.
    #[serde(deserialize_with = "de_opt_string")]
    pub description: Option<String>,
    /// Text → permissible value.
    #[serde(deserialize_with = "de_permissible_values")]
    pub permissible_values: NamedMap<PermissibleValue>,
    /// Enum IRI or CURIE.
    #[serde(deserialize_with = "de_opt_string")]
    pub enum_uri: Option<String>,
    /// Annotations (`open_vocabulary`, …).
    #[serde(deserialize_with = "de_annotations")]
    pub annotations: Annotations,
}

impl EnumDefinition {
    /// Whether the enum carries annotation `open_vocabulary: true`: values
    /// outside the permissible values produce warnings, not errors.
    pub fn is_open_vocabulary(&self) -> bool {
        annotation_is_true(&self.annotations, "open_vocabulary")
    }
}

/// A LinkML type (`TypeDefinition`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TypeDefinition {
    /// Type name (filled from the map key).
    #[serde(skip)]
    pub name: String,
    /// Name of the schema that defines the type (filled by the loader).
    #[serde(skip)]
    pub from_schema: Option<String>,
    /// Parent type.
    #[serde(rename = "typeof", deserialize_with = "de_opt_string")]
    pub typeof_: Option<String>,
    /// Datatype IRI or CURIE.
    #[serde(deserialize_with = "de_opt_string")]
    pub uri: Option<String>,
    /// Python base type (informational).
    #[serde(deserialize_with = "de_opt_string")]
    pub base: Option<String>,
    /// Regular expression values of this type must match.
    #[serde(deserialize_with = "de_opt_string")]
    pub pattern: Option<String>,
    /// Inclusive numeric minimum.
    #[serde(deserialize_with = "de_opt_f64")]
    pub minimum_value: Option<f64>,
    /// Inclusive numeric maximum.
    #[serde(deserialize_with = "de_opt_f64")]
    pub maximum_value: Option<f64>,
    /// Description.
    #[serde(deserialize_with = "de_opt_string")]
    pub description: Option<String>,
}

/// Whether annotation `tag` is `true` (boolean or the string `"true"`).
pub fn annotation_is_true(annotations: &Annotations, tag: &str) -> bool {
    match annotations.get(tag) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

/// The string value(s) of annotation `tag`: a scalar becomes one string, a
/// list of scalars becomes several.
pub fn annotation_strings(annotations: &Annotations, tag: &str) -> Vec<String> {
    match annotations.get(tag) {
        Some(Value::Array(items)) => items.iter().filter_map(scalar_to_string).collect(),
        Some(v) => scalar_to_string(v).into_iter().collect(),
        None => Vec::new(),
    }
}

/// The string form of a scalar JSON value (`None` for null, arrays and objects).
pub(crate) fn scalar_to_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Lenient deserializers. All go through `serde_json::Value`, which is what the
// loader feeds in anyway.

fn de_opt_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let v = Value::deserialize(d)?;
    match v {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s)),
        Value::Bool(b) => Ok(Some(b.to_string())),
        Value::Number(n) => Ok(Some(n.to_string())),
        other => Err(de::Error::custom(format!(
            "expected a string, found {other}"
        ))),
    }
}

fn de_opt_bool<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    let v = Value::deserialize(d)?;
    match v {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(b)),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Ok(Some(true)),
        Value::String(s) if s.eq_ignore_ascii_case("false") => Ok(Some(false)),
        other => Err(de::Error::custom(format!(
            "expected a boolean, found {other}"
        ))),
    }
}

fn de_opt_f64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    let v = Value::deserialize(d)?;
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => Ok(n.as_f64()),
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .map(Some)
            .map_err(|_| de::Error::custom(format!("expected a number, found {s:?}"))),
        other => Err(de::Error::custom(format!(
            "expected a number, found {other}"
        ))),
    }
}

fn de_string_list<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let v = Value::deserialize(d)?;
    match v {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items
            .iter()
            .map(|i| {
                scalar_to_string(i).ok_or_else(|| {
                    de::Error::custom(format!("expected a string list item, found {i}"))
                })
            })
            .collect(),
        other => scalar_to_string(&other)
            .map(|s| vec![s])
            .ok_or_else(|| de::Error::custom(format!("expected a list of strings, found {other}"))),
    }
}

fn de_prefixes<'de, D: Deserializer<'de>>(d: D) -> Result<NamedMap<String>, D::Error> {
    let v = Value::deserialize(d)?;
    let mut out = NamedMap::new();
    let expanded = |entry: &Value| -> Option<(String, String)> {
        let p = entry.get("prefix_prefix")?.as_str()?;
        let r = entry.get("prefix_reference")?.as_str()?;
        Some((p.to_string(), r.to_string()))
    };
    match v {
        Value::Null => {}
        Value::Object(map) => {
            for (k, val) in map {
                match &val {
                    Value::String(iri) => out.insert(k, iri.clone()),
                    Value::Object(_) => {
                        let iri = val
                            .get("prefix_reference")
                            .and_then(Value::as_str)
                            .ok_or_else(|| {
                                de::Error::custom(format!("prefix {k:?} has no prefix_reference"))
                            })?;
                        out.insert(k, iri.to_string());
                    }
                    other => {
                        return Err(de::Error::custom(format!(
                            "prefix {k:?}: unexpected value {other}"
                        )));
                    }
                }
            }
        }
        Value::Array(items) => {
            for item in &items {
                let (p, r) = expanded(item).ok_or_else(|| {
                    de::Error::custom("prefix list entries need prefix_prefix and prefix_reference")
                })?;
                out.insert(p, r);
            }
        }
        other => {
            return Err(de::Error::custom(format!(
                "prefixes: unexpected value {other}"
            )));
        }
    }
    Ok(out)
}

fn normalize_annotation(v: Value) -> Value {
    match v {
        Value::Object(mut m)
            if m.contains_key("value") && m.keys().all(|k| k == "tag" || k == "value") =>
        {
            m.remove("value").unwrap_or(Value::Null)
        }
        other => other,
    }
}

fn de_annotations<'de, D: Deserializer<'de>>(d: D) -> Result<Annotations, D::Error> {
    let v = Value::deserialize(d)?;
    let mut out = NamedMap::new();
    match v {
        Value::Null => {}
        Value::Object(map) => {
            for (k, val) in map {
                out.insert(k, normalize_annotation(val));
            }
        }
        Value::Array(items) => {
            for item in items {
                let tag = item
                    .get("tag")
                    .and_then(scalar_to_string)
                    .ok_or_else(|| de::Error::custom("annotation list entries need a tag"))?;
                out.insert(tag, normalize_annotation(item));
            }
        }
        other => {
            return Err(de::Error::custom(format!(
                "annotations: unexpected value {other}"
            )));
        }
    }
    Ok(out)
}

fn de_permissible_values<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<NamedMap<PermissibleValue>, D::Error> {
    let v = Value::deserialize(d)?;
    let mut out = NamedMap::new();
    let parse_pv = |val: Value| -> Result<PermissibleValue, D::Error> {
        match val {
            Value::Null => Ok(PermissibleValue::default()),
            Value::String(s) => Ok(PermissibleValue {
                description: Some(s),
                ..Default::default()
            }),
            obj @ Value::Object(_) => serde_json::from_value(obj).map_err(de::Error::custom),
            other => Err(de::Error::custom(format!(
                "permissible value: unexpected {other}"
            ))),
        }
    };
    match v {
        Value::Null => {}
        Value::Object(map) => {
            for (k, val) in map {
                out.insert(k, parse_pv(val)?);
            }
        }
        Value::Array(items) => {
            for item in items {
                match item {
                    Value::Object(ref m) if m.contains_key("text") => {
                        let text = m.get("text").and_then(scalar_to_string).ok_or_else(|| {
                            de::Error::custom("permissible value text must be a scalar")
                        })?;
                        out.insert(text, parse_pv(item)?);
                    }
                    other => {
                        let text = scalar_to_string(&other).ok_or_else(|| {
                            de::Error::custom(format!("permissible value: unexpected {other}"))
                        })?;
                        out.insert(text, PermissibleValue::default());
                    }
                }
            }
        }
        other => {
            return Err(de::Error::custom(format!(
                "permissible_values: unexpected {other}"
            )));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prefixes_accept_both_forms() {
        let s: SchemaDefinition = serde_json::from_value(json!({
            "id": "x", "name": "x",
            "prefixes": { "a": "https://a/", "b": { "prefix_prefix": "b", "prefix_reference": "https://b/" } }
        }))
        .expect("schema");
        assert_eq!(s.prefixes.get("a").map(String::as_str), Some("https://a/"));
        assert_eq!(s.prefixes.get("b").map(String::as_str), Some("https://b/"));
    }

    #[test]
    fn annotations_accept_both_forms() {
        let c: ClassDefinition = serde_json::from_value(json!({
            "annotations": { "okf_type": "Metric", "closed": { "tag": "closed", "value": true } },
            "unknown_metaslot": [1, 2]
        }))
        .expect("class");
        assert_eq!(c.annotation_strings("okf_type"), vec!["Metric".to_string()]);
        assert!(c.is_closed());
    }

    #[test]
    fn permissible_values_accept_null_and_list() {
        let e: EnumDefinition = serde_json::from_value(
            json!({ "permissible_values": { "a": null, "b": { "description": "B" } } }),
        )
        .expect("enum");
        assert_eq!(
            e.permissible_values.keys().collect::<Vec<_>>(),
            vec!["a", "b"]
        );
        let e: EnumDefinition =
            serde_json::from_value(json!({ "permissible_values": ["x", "y"] })).expect("enum");
        assert_eq!(e.permissible_values.len(), 2);
    }
}
