//! Strict JSON pre-validation for scene documents.
//!
//! Two serde leniencies are dangerous for a hand-edited / generated scene
//! document:
//!
//! * derived struct visitors accept a JSON **array** as a positional struct
//!   value, so `"settings": []` would silently reset the block to defaults;
//! * `serde_json` lets the **last duplicate object key** win, so a repeated
//!   entity/material id would silently drop the earlier content.
//!
//! `Scene::from_json_str` and the custom `Deserialize` for `Scene` run this
//! strict pass first:
//!
//! * duplicate object keys are rejected everywhere with a JSON path
//!   (`entities.hero`, `materials.steel`, `settings.width`, ...);
//! * JSON arrays are rejected wherever the scene schema expects an object
//!   (structs and maps), so positional struct filling can never happen.
//!
//! Real array fields (`transform.translation`, `clear_color`, `tags`,
//! `pattern.color_a`, `motion.spin_deg_per_s`, ...) are unaffected. Type
//! errors, unknown fields and unknown enum variants are still reported by the
//! typed serde decode, so they keep their line/column locations.

use std::collections::BTreeSet;
use std::fmt;

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

/// JSON AST that preserves duplicate object entries and their order.
pub(crate) enum Raw {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<Raw>),
    Object(Vec<(String, Raw)>),
}

impl<'de> Deserialize<'de> for Raw {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct RawVisitor;

        impl<'de> Visitor<'de> for RawVisitor {
            type Value = Raw;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("any JSON value")
            }

            fn visit_bool<E>(self, value: bool) -> Result<Raw, E> {
                Ok(Raw::Bool(value))
            }

            fn visit_i64<E>(self, value: i64) -> Result<Raw, E> {
                Ok(Raw::Number(value.into()))
            }

            fn visit_u64<E>(self, value: u64) -> Result<Raw, E> {
                Ok(Raw::Number(value.into()))
            }

            fn visit_f64<E>(self, value: f64) -> Result<Raw, E>
            where
                E: de::Error,
            {
                match serde_json::Number::from_f64(value) {
                    Some(number) => Ok(Raw::Number(number)),
                    None => Err(E::custom("JSON number is not finite")),
                }
            }

            fn visit_str<E>(self, value: &str) -> Result<Raw, E> {
                Ok(Raw::String(value.to_string()))
            }

            fn visit_string<E>(self, value: String) -> Result<Raw, E> {
                Ok(Raw::String(value))
            }

            fn visit_unit<E>(self) -> Result<Raw, E> {
                Ok(Raw::Null)
            }

            fn visit_none<E>(self) -> Result<Raw, E> {
                Ok(Raw::Null)
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Raw, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element::<Raw>()? {
                    items.push(item);
                }
                Ok(Raw::Array(items))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Raw, A::Error>
            where
                A: MapAccess<'de>,
            {
                // Entries are kept in order *including* duplicate keys so the
                // duplicate check can report the exact JSON path afterwards.
                let mut entries = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    let value = map.next_value::<Raw>()?;
                    entries.push((key, value));
                }
                Ok(Raw::Object(entries))
            }
        }

        deserializer.deserialize_any(RawVisitor)
    }
}

/// Parses `input` into the duplicate-preserving AST. Syntax errors are
/// `serde_json` errors (message + line/column) exactly as before.
pub(crate) fn parse(input: &str) -> Result<Raw, serde_json::Error> {
    serde_json::from_str::<Raw>(input)
}

impl Raw {
    /// Converts to a regular `serde_json::Value`. Only call this after
    /// [`check_scene`] succeeded (duplicate keys are rejected there; if a
    /// duplicate slipped through, the later value would win in the map).
    pub(crate) fn into_value(self) -> Value {
        match self {
            Raw::Null => Value::Null,
            Raw::Bool(value) => Value::Bool(value),
            Raw::Number(number) => Value::Number(number),
            Raw::String(value) => Value::String(value),
            Raw::Array(items) => Value::Array(items.into_iter().map(Raw::into_value).collect()),
            Raw::Object(entries) => {
                let mut map = serde_json::Map::new();
                for (key, value) in entries {
                    map.insert(key, value.into_value());
                }
                Value::Object(map)
            }
        }
    }
}

/// A rejected strict-JSON shape/duplication issue with a JSON path.
pub(crate) struct StrictIssue {
    /// JSON path of the offending value, e.g. `entities.hero`,
    /// `materials.steel.pattern`, `settings.width`, or `$` for the root.
    pub path: String,
    /// Human-readable explanation without the path.
    pub message: String,
    /// Repair hint for the `SceneError`.
    pub hint: &'static str,
}

impl StrictIssue {
    fn new(path: impl Into<String>, message: impl Into<String>, hint: &'static str) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
            hint,
        }
    }

    /// Message used where only a `serde::de::Error` string is available
    /// (the custom `Deserialize` used by `set`/`from_value`).
    pub(crate) fn render(&self) -> String {
        format!("{} at `{}`", self.message, self.path)
    }
}

const DUPLICATE_HINT: &str = "remove the duplicate key; each JSON object key (entity/material id and struct field) must be unique";
const ARRAY_HINT: &str = "serialize structs/objects as JSON objects; JSON arrays are only valid for real array fields such as translation, clear_color, tags, color_a or spin_deg_per_s";

fn child_path(parent: &str, key: &str) -> String {
    if parent.is_empty() || parent == "$" {
        key.to_string()
    } else {
        format!("{parent}.{key}")
    }
}

fn index_path(parent: &str, index: usize) -> String {
    if parent.is_empty() {
        format!("[{index}]")
    } else {
        format!("{parent}[{index}]")
    }
}

/// Rejects duplicate keys in *every* object of the document (known fields,
/// entity/material maps, unknown extras and objects nested in arrays).
fn find_duplicate(raw: &Raw, parent: &str) -> Option<StrictIssue> {
    match raw {
        Raw::Object(entries) => {
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            for (key, value) in entries {
                let child = child_path(parent, key);
                if !seen.insert(key.as_str()) {
                    return Some(StrictIssue::new(
                        child,
                        format!("duplicate object key `{key}`; duplicate keys would silently overwrite earlier data"),
                        DUPLICATE_HINT,
                    ));
                }
                if let Some(issue) = find_duplicate(value, &child) {
                    return Some(issue);
                }
            }
            None
        }
        Raw::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                if let Some(issue) = find_duplicate(item, &index_path(parent, index)) {
                    return Some(issue);
                }
            }
            None
        }
        _ => None,
    }
}

/// Schema shape of a scene JSON node, used only to tell objects/structs/maps
/// apart from real array fields. Keep in sync with the serde definitions in
/// `nx_scene`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Root,
    Settings,
    Runtime,
    Entities,
    Materials,
    Entity,
    Transform,
    Camera,
    Light,
    Mesh,
    Motion,
    Orbit,
    Material,
    Pattern,
    Animations,
    AnimationClip,
    AnimationTrack,
    AnimKey,
    Animator,
    Tracks,
    Keys,
    Vec3,
    Vec4,
    Tags,
    Scalar,
}

fn is_object_node(node: Node) -> bool {
    matches!(
        node,
        Node::Root
            | Node::Settings
            | Node::Runtime
            | Node::Entities
            | Node::Materials
            | Node::Entity
            | Node::Transform
            | Node::Camera
            | Node::Light
            | Node::Mesh
            | Node::Motion
            | Node::Orbit
            | Node::Material
            | Node::Pattern
            | Node::Animations
            | Node::AnimationClip
            | Node::AnimationTrack
            | Node::AnimKey
            | Node::Animator
    )
}

fn is_map_node(node: Node) -> bool {
    matches!(node, Node::Entities | Node::Materials | Node::Animations)
}

/// Expected shape of one named field of a struct node. Only object/map/array
/// classification matters here; scalar types are checked by typed serde.
fn field_node(node: Node, key: &str) -> Option<Node> {
    use Node::*;
    match node {
        Root => match key {
            "settings" => Some(Settings),
            "runtime" => Some(Runtime),
            "animations" => Some(Animations),
            "entities" => Some(Entities),
            "materials" => Some(Materials),
            _ => None,
        },
        Settings => match key {
            "width" | "height" => Some(Scalar),
            "clear_color" => Some(Vec3),
            "active_camera" => Some(Scalar),
            _ => None,
        },
        Runtime => match key {
            "fps" | "duration_s" | "loop" => Some(Scalar),
            _ => None,
        },
        Entity => match key {
            "name" | "description" => Some(Scalar),
            "tags" => Some(Tags),
            "transform" => Some(Transform),
            "camera" => Some(Camera),
            "light" => Some(Light),
            "mesh" => Some(Mesh),
            "motion" => Some(Motion),
            "animator" => Some(Animator),
            "hidden" => Some(Scalar),
            _ => None,
        },
        Transform => match key {
            "translation" | "rotation_euler_deg" | "scale" => Some(Vec3),
            _ => None,
        },
        Camera => match key {
            "fov_deg" | "near" | "far" | "aspect" | "active" => Some(Scalar),
            _ => None,
        },
        Light => match key {
            "type" | "intensity" | "range" => Some(Scalar),
            "color" => Some(Vec3),
            _ => None,
        },
        Mesh => match key {
            "primitive" | "material" | "cast_shadow" => Some(Scalar),
            _ => None,
        },
        Motion => match key {
            "spin_deg_per_s" => Some(Vec3),
            "orbit" => Some(Orbit),
            _ => None,
        },
        Orbit => match key {
            "center" => Some(Vec3),
            "speed_deg_per_s" => Some(Scalar),
            _ => None,
        },
        Material => match key {
            "base_color" => Some(Vec4),
            "metallic" | "roughness" => Some(Scalar),
            "emissive" => Some(Vec3),
            "pattern" => Some(Pattern),
            "unlit" => Some(Scalar),
            _ => None,
        },
        Pattern => match key {
            "kind" | "scale" => Some(Scalar),
            "color_a" | "color_b" => Some(Vec4),
            _ => None,
        },
        AnimationClip => match key {
            "duration_s" | "loop" => Some(Scalar),
            "tracks" => Some(Tracks),
            _ => None,
        },
        AnimationTrack => match key {
            "target" | "property" => Some(Scalar),
            "keys" => Some(Keys),
            _ => None,
        },
        AnimKey => match key {
            "at" | "easing" => Some(Scalar),
            "value" => Some(Vec3),
            _ => None,
        },
        Animator => match key {
            "clip" | "speed" | "loop" => Some(Scalar),
            _ => None,
        },
        // Map values are handled by their map node; arrays/scalars have no
        // named fields.
        Entities | Materials | Animations | Vec3 | Vec4 | Tags | Scalar | Tracks | Keys => None,
    }
}

/// Rejects JSON arrays where an object/struct/map is expected. Scalar type
/// mistakes and objects where arrays are expected are left to typed serde so
/// they keep line/column details.
fn check_shape(raw: &Raw, node: Node, path: &str) -> Result<(), StrictIssue> {
    if let Raw::Array(elements) = raw {
        if is_object_node(node) {
            let message = if is_map_node(node) {
                "expected a JSON object (map), found an array; JSON arrays are only valid for real array fields"
            } else {
                "expected a JSON object, found an array; positional struct filling is not allowed (JSON arrays are only valid for real array fields)"
            };
            return Err(StrictIssue::new(path, message, ARRAY_HINT));
        }
        // Arrays of structs are real arrays whose *elements* are objects. Walk
        // them so positional filling inside an array element is rejected too.
        if let Some(child) = match node {
            Node::Tracks => Some(Node::AnimationTrack),
            Node::Keys => Some(Node::AnimKey),
            _ => None,
        } {
            for (index, element) in elements.iter().enumerate() {
                check_shape(element, child, &format!("{path}[{index}]"))?;
            }
        }
        return Ok(());
    }
    let Raw::Object(entries) = raw else {
        return Ok(());
    };
    if is_map_node(node) {
        let child = match node {
            Node::Entities => Node::Entity,
            Node::Materials => Node::Material,
            Node::Animations => Node::AnimationClip,
            _ => unreachable!("map nodes are enumerated above"),
        };
        for (key, value) in entries {
            check_shape(value, child, &child_path(path, key))?;
        }
        return Ok(());
    }
    if is_object_node(node) {
        for (key, value) in entries {
            if let Some(child) = field_node(node, key) {
                check_shape(value, child, &child_path(path, key))?;
            }
        }
    }
    Ok(())
}

/// Strict validation of a scene document AST.
///
/// Returns the first duplicate key (anywhere in the document) or the first
/// object-position array with an exact JSON path. JSON syntax, scalar types,
/// unknown fields and enum variants are intentionally left to the typed
/// decode. On success, the AST is known to be duplicate-free and object-only
/// at struct/map positions, so [`Raw::into_value`] is lossless and serde's
/// struct visitors can no longer be tricked by arrays.
pub(crate) fn check_scene(raw: &Raw) -> Result<(), StrictIssue> {
    if let Some(issue) = find_duplicate(raw, "") {
        return Err(issue);
    }
    check_shape(raw, Node::Root, "$")
}
