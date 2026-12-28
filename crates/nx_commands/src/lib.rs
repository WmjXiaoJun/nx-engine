//! Transactional command batches over the scene model.
//!
//! Every mutation of the world goes through [`CommandBatch`]: it carries an
//! optional expected revision and generation (compare-and-swap), runs all
//! operations against a private copy, validates the resulting scene, and only
//! then commits. On any error nothing is changed and the previous state remains
//! available for undo. This is the same command path used by the editor/Studio,
//! by external agents through tools, and by in-engine LLM agents.
//!
//! # Revision, generation and history
//!
//! * `revision` is stored in the scene document. Every committed [`apply`]
//!   advances it by exactly one. [`SceneStore::restore`] also advances it by
//!   one: restoring a checkpoint is a new commit of the snapshot's content and
//!   never moves the revision backwards or reuses the revision the snapshot
//!   carried.
//! * [`SceneStore::undo`] and [`SceneStore::redo`] are explicit history
//!   navigation. They restore the recorded state (including its revision) of
//!   the target snapshot, so the numeric revision *can* move backwards there
//!   (this is what lets `undo` return to the exact state that existed before a
//!   batch).
//! * `generation` is a store-local, monotonically increasing counter that is
//!   **not** persisted in the scene JSON. It increases by one on every
//!   state-changing store operation: a committed `apply`, `restore`, `undo`
//!   and `redo`. It never decreases and is never reused, so
//!   [`CommandBatch::expected_generation`] is a strict CAS guard even when
//!   `undo`/`redo`/`restore` make a numeric revision valid again.
//! * A dry run validates and reports the would-be revision/generation without
//!   mutating the store.
//!
//! # Validation and op attribution
//!
//! Only the final state of a batch is validated, so intermediate states may be
//! transiently invalid (for example deleting the active camera and clearing
//! `settings.active_camera` in one batch is valid). When final validation
//! fails, the surfaced error (the first error in deterministic scene order) is
//! attributed to the op that most recently introduced its failing state by
//! replaying op prefixes. This never rejects an intermediate state; it only
//! explains a failure that is already present in the final state. `op_index`
//! is `None` for errors that already existed before the batch (for example on
//! a store constructed through the unchecked [`SceneStore::new`]) or when the
//! failing state cannot be attributed safely.
//!
//! [`apply`]: SceneStore::apply

use nx_scene::{
    Animator, Entity, Light, Material, ModelRenderer, Motion, Orbit, Pattern, RuntimeSettings,
    Scene, SceneDiff, SceneError,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Stable command error codes.
pub mod code {
    pub const REVISION: &str = "C_REVISION";
    /// The revision (or the monotonic generation) is at `u64::MAX` and cannot
    /// advance without overflowing.
    pub const REVISION_OVERFLOW: &str = "C_REVISION_OVERFLOW";
    /// `expected_generation` did not match the store's monotonic generation.
    pub const GENERATION: &str = "C_GENERATION";
    pub const EXISTS: &str = "C_EXISTS";
    pub const MISSING: &str = "C_MISSING";
    pub const ID: &str = "C_ID";
    pub const FORBIDDEN_PATH: &str = "C_FORBIDDEN_PATH";
    pub const PATH_NOT_FOUND: &str = "C_PATH_NOT_FOUND";
    pub const DESERIALIZE: &str = "C_DESERIALIZE";
    pub const VALIDATION: &str = "C_VALIDATION";
    pub const NO_COMPONENT: &str = "C_NO_COMPONENT";
    pub const NO_CHANGES: &str = "C_NO_CHANGES";
    pub const PARSE: &str = "C_PARSE";
    pub const NO_UNDO: &str = "C_NO_UNDO";
    pub const NO_REDO: &str = "C_NO_REDO";
}

/// One atomic scene operation. JSON representation uses `"op"` as the tag,
/// e.g. `{"op":"set_transform","id":"hero","translation":[0,1,0]}`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    /// Create a new entity. Fails if the id already exists or is invalid.
    Spawn { id: String, entity: Entity },
    /// Delete an entity. Fails if the id does not exist.
    Delete { id: String },
    /// Set any JSON value at a dot path, e.g.
    /// `entities.hero.transform.translation` or
    /// `entities.hero.transform.translation.1`.
    ///
    /// Path resolution is schema-aware: existing fields can be replaced, and
    /// optional/defaulted fields that are omitted from the serialized scene
    /// (`transform.rotation_euler_deg`, `entities.<id>.name/description`, the
    /// `camera`/`light`/`mesh`/`motion` components, `materials.<id>.pattern`,
    /// `camera.aspect`, point-light `range`, `settings.active_camera`, the
    /// optional `runtime` block and `motion.orbit`) can be created. `null`
    /// clears optional fields (including whole components), and they can be
    /// created again later. Sub-paths of a missing `runtime`, `motion`,
    /// `motion.orbit`, `materials.<id>.pattern` or
    /// `transform.rotation_euler_deg` materialize that block's defaults first
    /// (e.g. `runtime.fps`, `entities.<id>.motion.spin_deg_per_s.0`,
    /// `entities.<id>.motion.orbit.center.1`, `materials.steel.pattern.scale`).
    /// `materials.<id>.unlit` is omitted from the wire format while false and
    /// can be set directly.
    ///
    /// Material image textures (RFC-0011):
    /// * `materials.<id>.base_color_texture`, `.metallic_roughness_texture`,
    ///   `.normal_texture`, `.occlusion_texture` and `.emissive_texture` are
    ///   optional `assets/...` paths (`.png`/`.jpg`/`.jpeg`, at most 240
    ///   bytes, forward slashes only, no empty/`.`/`..` segments). They are
    ///   omitted from the wire format when absent and can be created directly;
    ///   `null` clears them. Invalid paths fail final validation with `E013`
    ///   at `materials.<id>.<field>`; `pattern` + `base_color_texture` fail
    ///   with `E008` at `materials.<id>.base_color_texture`.
    ///
    /// Model assets (RFC-0009):
    /// * `entities.<id>.model` is the optional glTF/GLB reference: a whole
    ///   object `{path, material?, cast_shadow?}` or `null` to remove it
    ///   (the key is omitted from the serialized scene when absent). Sub-paths
    ///   `path`, `material` (value or `null` to clear) and `cast_shadow` are
    ///   addressable; when `model` is absent, a sub-path materializes
    ///   `ModelRenderer::default()` first (`path: ""`, `cast_shadow: true`),
    ///   which final validation rejects with `E013` at `.path` until a valid
    ///   `assets/...glb|gltf` path is assigned. `spawn` accepts `model`
    ///   through the Entity schema.
    ///
    /// Animation data:
    /// * `animations` is the whole clip map: `set animations = {...}` replaces
    ///   (and can add) clips, `set animations = {}` clears it (the key is
    ///   omitted from the wire format when empty). Existing clips are editable
    ///   through `animations.<clip>` (whole clip object) and its fields:
    ///   `duration_s`, `loop`, `tracks` (whole array), `tracks.N`,
    ///   `tracks.N.target` / `.property` / `.keys` (whole array),
    ///   `tracks.N.keys.M`, `.keys.M.at` / `.value` / `.value.K` / `.easing`.
    ///   Adding a new clip entry through `set animations.<new>` is **not**
    ///   allowed (`C_PATH_NOT_FOUND`): replace the whole `animations` map.
    /// * `entities.<id>.animator` is the optional playback binding: whole
    ///   object or `null`, or sub-paths `clip`, `speed`, `loop` (a missing
    ///   animator materializes `Animator::default()` first, i.e. `clip: ""`
    ///   which final validation rejects until a real clip is assigned).
    ///
    /// Telemetry data (RFC-0012):
    /// * `telemetry` is the whole channel map: `set telemetry = {...}`
    ///   replaces (and can add/remove) channels, `set telemetry = {}` clears it
    ///   and `set telemetry = null` also clears it. Existing channels are
    ///   editable through `telemetry.<channel>` (whole channel object) and its
    ///   fields: `unit` (string or `null` to clear), `interpolation`
    ///   (`linear`/`step`, omitted while linear), `samples` (whole array),
    ///   `samples.N`, `samples.N.t` / `.v`. Adding a channel through
    ///   `set telemetry.<new>` is **not** allowed (`C_PATH_NOT_FOUND`): replace
    ///   the whole `telemetry` map. A missing top-level `telemetry` field is
    ///   materialized as `{}` for whole-map set.
    /// * `bindings` is the whole material-binding map: `set bindings = {...}`
    ///   replaces it, `{}` or `null` clears it. Existing bindings are editable
    ///   through `bindings.<binding>` (whole object) and its fields: `channel`,
    ///   `target`, `material`, `input` (whole `[min, max]`), `input.0` /
    ///   `input.1`, `from` (whole array), `from.N`, `to` (whole array),
    ///   `to.N`. New bindings only via replacing the whole `bindings` map
    ///   (`C_PATH_NOT_FOUND` otherwise). Invalid telemetry/bindings state is
    ///   rejected atomically by final validation with `E014`.
    ///
    /// New map entries (`entities.<new>`, `materials.<new>`,
    /// `animations.<new>`, `telemetry.<new>`, `bindings.<new>`) are not created
    /// by `set`; use `spawn` or replace the whole map.
    /// `revision`/`version` cannot be set directly.
    Set { path: String, value: Value },
    /// Update one or more transform fields of an existing entity.
    SetTransform {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        translation: Option<[f32; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotation_euler_deg: Option<[f32; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<[f32; 3]>,
    },
    /// Update color/intensity of an entity that has a light component.
    SetLight {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<[f32; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        intensity: Option<f32>,
    },
    /// Update fields of an existing material.
    ///
    /// `pattern` replaces the whole procedural pattern (omit it to leave the
    /// current pattern unchanged; clear it with
    /// `set materials.<id>.pattern = null`). `unlit` toggles unlit rendering.
    SetMaterial {
        material: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_color: Option<[f32; 4]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metallic: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roughness: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emissive: Option<[f32; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pattern: Option<Pattern>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unlit: Option<bool>,
    },
    /// Set (or replace) the human-readable name of an entity.
    Rename { id: String, name: String },
}

/// A batch of commands applied atomically.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CommandBatch {
    /// Compare-and-swap guard: if set, the current scene revision must match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<u64>,
    /// Strict compare-and-swap guard against the store-local monotonic
    /// generation. Unlike `expected_revision`, the generation never moves
    /// backwards, so this also rejects stale clients after `undo`/`redo` or
    /// `restore` (which can make a numeric revision valid again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_generation: Option<u64>,
    /// When true, validate and report the outcome without mutating the store.
    #[serde(default)]
    pub dry_run: bool,
    pub ops: Vec<Command>,
}

impl CommandBatch {
    pub fn parse(input: &str) -> Result<Self, CommandError> {
        serde_json::from_str(input).map_err(|error| {
            CommandError::new(
                code::PARSE,
                format!("command batch JSON is invalid: {error}"),
            )
            .with_path(format!("line {}, column {}", error.line(), error.column()))
            .with_hint("expected {\"expected_revision\": <n?>, \"expected_generation\": <n?>, \"dry_run\": <bool?>, \"ops\": [{\"op\": \"...\", ...}]}")
        })
    }
}

/// Result of a successful [`CommandBatch`] application.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ApplyOutcome {
    /// Revision after the batch would be / has been applied.
    pub revision: u64,
    /// Store generation after the batch would be / has been applied. For a
    /// `dry_run` this is the would-be value and the store is not mutated.
    #[serde(default)]
    pub generation: u64,
    pub dry_run: bool,
    pub applied_ops: usize,
    pub changed: SceneDiff,
    /// Populated for dry runs only: the would-be resulting scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Scene>,
}

/// Machine-readable command failure.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CommandError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Index of the batch op that caused this error, when known.
    ///
    /// Op errors set it directly. Validation errors set it for the surfaced
    /// (first) scene error when prefix replay can attribute the failing state
    /// to an op; it is `None` for errors that already existed before the batch
    /// (e.g. an invalid scene handed to the unchecked [`SceneStore::new`]) or
    /// when the failing state cannot be attributed safely. `details` still
    /// holds every scene error in deterministic scene order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl CommandError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            path: None,
            hint: None,
            op_index: None,
            details: None,
        }
    }

    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_op_index(mut self, index: usize) -> Self {
        if self.op_index.is_none() {
            self.op_index = Some(index);
        }
        self
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn from_scene_errors(errors: &[SceneError]) -> Self {
        let first = errors.first();
        let message = first
            .map(|error| error.to_string())
            .unwrap_or_else(|| "scene validation failed".to_string());
        let mut command_error = Self::new(code::VALIDATION, message);
        if let Some(first) = first {
            if let Some(path) = &first.path {
                command_error = command_error.with_path(path.clone());
            }
            if let Some(hint) = &first.hint {
                command_error = command_error.with_hint(hint.clone());
            }
        }
        command_error = command_error.with_details(
            serde_json::to_value(errors).unwrap_or_else(|_| Value::Array(Vec::new())),
        );
        command_error
    }
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)?;
        if let Some(index) = self.op_index {
            write!(f, " (op index {index})")?;
        }
        if let Some(path) = &self.path {
            write!(f, " at {path}")?;
        }
        if let Some(hint) = &self.hint {
            write!(f, " (hint: {hint})")?;
        }
        Ok(())
    }
}

impl std::error::Error for CommandError {}

/// Hint shown for paths that `set` cannot resolve. `set` understands the scene
/// schema, so optional/defaulted fields omitted from the serialized JSON are
/// addressable; typos still fail.
const SET_PATH_HINT: &str = "check the field name; `set` can create optional/defaulted schema fields \
(runtime{fps,duration_s,loop}, entities.<id>.motion{spin_deg_per_s,orbit{center,speed_deg_per_s}}, \
materials.<id>.pattern{kind,color_a,color_b,scale}/unlit/{base_color_texture,metallic_roughness_texture,normal_texture,occlusion_texture,emissive_texture}, transform.rotation_euler_deg, \
entities.<id>.name/description/camera/light/mesh/model{path,material,cast_shadow}, camera.aspect, point-light range, \
settings.active_camera, entities.<id>.animator{clip,speed,loop}, \
animations.<clip>{duration_s,loop,tracks[N]{target,property,keys[M]{at,value,easing}}}, \
telemetry.<channel>{unit,interpolation,samples[N]{t,v}}, bindings.<binding>{channel,target,material,input[0..1],from[N],to[N]}) and \
clear optional fields with null, but it cannot create new map entries; use `spawn` for new \
entities or replace the whole `materials`/`animations`/`telemetry`/`bindings` map";

fn path_not_found(path: &str) -> CommandError {
    CommandError::new(
        code::PATH_NOT_FOUND,
        format!("path '{path}' does not exist in the scene"),
    )
    .with_path(path)
    .with_hint(SET_PATH_HINT)
}

fn entity_missing(id: &str) -> CommandError {
    CommandError::new(code::MISSING, format!("entity '{id}' does not exist"))
        .with_path(format!("entities.{id}"))
}

fn parse_index(segment: &str, path: &str) -> Result<usize, CommandError> {
    segment.parse::<usize>().map_err(|_| {
        CommandError::new(
            code::PATH_NOT_FOUND,
            format!("path segment '{segment}' is not a valid array index"),
        )
        .with_path(path)
    })
}

fn revision_overflow_error(counter: &str, current: u64, hint: &str) -> CommandError {
    CommandError::new(
        code::REVISION_OVERFLOW,
        format!(
            "{counter} is at the maximum u64 value {current} and cannot advance without overflowing"
        ),
    )
    .with_path(counter)
    .with_hint(hint)
}

// ---------------------------------------------------------------------------
// Schema-aware `set` path resolution
// ---------------------------------------------------------------------------

/// Schema shape of the JSON value currently addressed while resolving a `set`
/// path. It mirrors the serialized scene types in `nx_scene`; the only fields
/// that need special handling are the ones that may be absent from the
/// serialized JSON (`skip_serializing_if` / `Option` / defaulted `Transform`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SchemaNode {
    Root,
    Settings,
    Runtime,
    Entities,
    Entity,
    Transform,
    Camera,
    Light,
    Mesh,
    Model,
    Motion,
    Orbit,
    Materials,
    Material,
    Pattern,
    Animations,
    AnimationClip,
    AnimationTrack,
    AnimKey,
    /// `Vec<CameraShot>` (`shots`, RFC-0040).
    Shots,
    /// One camera shot (`shots[N]`): id/name/camera_id/translation/
    /// rotation_euler_deg/duration_s/fade_s.
    CameraShot,
    Animator,
    Telemetry,
    TelemetryChannel,
    TelemetrySample,
    Bindings,
    TelemetryBinding,
    /// Numeric `[f32; 3]` array (`translation`, `scale`, `clear_color`,
    /// `emissive`, light `color`, `motion.spin_deg_per_s`,
    /// `motion.orbit.center`).
    Vec3,
    /// Numeric `[f32; 4]` array (`base_color`).
    Vec4,
    /// `Vec<String>` (`tags`).
    Tags,
    /// `Vec<AnimationTrack>` (`animations.<clip>.tracks`).
    Tracks,
    /// `Vec<AnimKey>` (`animations.<clip>.tracks[N].keys`).
    Keys,
    /// `Vec<TelemetrySample>` (`telemetry.<id>.samples`).
    Samples,
    /// Numeric `[f32; 2]` array (binding `input`).
    Vec2,
    /// Numeric `Vec<f32>` array (binding `from` / `to`).
    FloatList,
    Scalar,
}

/// How a schema field behaves when it is missing from the serialized scene.
#[derive(Clone, Copy, Debug)]
enum MissingField {
    /// Always serialized; its absence means the path is invalid.
    NotAllowed,
    /// Optional scalar: may be created only as the final path segment.
    OptionalScalar,
    /// Optional component object: may be created only as the final path
    /// segment; children require the component to exist first.
    OptionalComponent,
    /// Optional/defaulted field: may be created as the final segment, and its
    /// default value is materialized when a child path continues into it
    /// (e.g. `transform.rotation_euler_deg.0`, `runtime.fps`,
    /// `entities.<id>.motion.orbit.center.0`). The function builds the default
    /// JSON from the corresponding `nx_scene` type's `Default`/serde defaults
    /// so it can never drift from the schema.
    Defaulted(fn() -> Value),
}

fn default_zero_vec3() -> Value {
    serde_json::json!([0.0, 0.0, 0.0])
}

fn default_runtime() -> Value {
    serde_json::to_value(RuntimeSettings::default()).expect("runtime defaults serialize")
}

fn default_motion() -> Value {
    serde_json::to_value(Motion::default()).expect("motion defaults serialize")
}

fn default_orbit() -> Value {
    serde_json::to_value(Orbit::default()).expect("orbit defaults serialize")
}

fn default_pattern() -> Value {
    serde_json::to_value(Pattern::default()).expect("pattern defaults serialize")
}

fn default_animations() -> Value {
    Value::Object(serde_json::Map::new())
}

fn default_animator() -> Value {
    serde_json::to_value(Animator::default()).expect("animator defaults serialize")
}

fn default_empty_map() -> Value {
    Value::Object(serde_json::Map::new())
}

fn default_telemetry() -> Value {
    default_empty_map()
}

fn default_bindings() -> Value {
    default_empty_map()
}

fn default_shots() -> Value {
    Value::Array(Vec::new())
}

fn default_model() -> Value {
    serde_json::to_value(ModelRenderer::default()).expect("model defaults serialize")
}

#[derive(Clone, Copy, Debug)]
struct FieldSpec {
    node: SchemaNode,
    missing: MissingField,
}

/// Schema description of one field of `node`.
///
/// `light_is_point` selects the active `Light` variant (`range` only exists on
/// point lights). Keep this in sync with the serde definitions in `nx_scene`.
fn field_spec(node: SchemaNode, field: &str, light_is_point: bool) -> Option<FieldSpec> {
    use MissingField::*;
    use SchemaNode::*;
    let spec = |node, missing| Some(FieldSpec { node, missing });
    match node {
        Root => match field {
            "settings" => spec(Settings, NotAllowed),
            // `runtime` is optional; its sub-paths materialize the defaults
            // (8 fps, 2 s, loop) so `set runtime.fps = 12` works on a scene
            // without a runtime block.
            "runtime" => spec(Runtime, Defaulted(default_runtime)),
            // `animations` is omitted while empty. `set animations = {...}`
            // creates/replaces the map; a child path materializes `{}` and then
            // reports the missing clip with a "replace whole animations" hint.
            "animations" => spec(Animations, Defaulted(default_animations)),
            // `telemetry` / `bindings` are omitted while empty. Whole-map set
            // (including `null`, normalized to `{}` in `assign`) creates or
            // clears the map; a child path materializes `{}` and reports the
            // missing channel/binding with a map-specific hint.
            "telemetry" => spec(Telemetry, Defaulted(default_telemetry)),
            "bindings" => spec(Bindings, Defaulted(default_bindings)),
            // P2-28 / RFC-0040: optional camera-shot list, omitted while empty.
            // `set shots = [...]` creates/replaces the whole list; child paths
            // materialize `[]` and then report the missing index.
            "shots" => spec(Shots, Defaulted(default_shots)),
            "entities" => spec(Entities, NotAllowed),
            "materials" => spec(Materials, NotAllowed),
            _ => None,
        },
        Settings => match field {
            "width" | "height" => spec(Scalar, NotAllowed),
            "clear_color" => spec(Vec3, NotAllowed),
            "active_camera" => spec(Scalar, OptionalScalar),
            "bloom" => spec(Scalar, OptionalScalar),
            "cinematic" => spec(Scalar, OptionalScalar),
            _ => None,
        },
        Runtime => match field {
            "fps" | "duration_s" | "loop" => spec(Scalar, NotAllowed),
            _ => None,
        },
        Entity => match field {
            "name" | "description" => spec(Scalar, OptionalScalar),
            "tags" => spec(Tags, NotAllowed),
            "transform" => spec(Transform, NotAllowed),
            "camera" => spec(Camera, OptionalComponent),
            "light" => spec(Light, OptionalComponent),
            "mesh" => spec(Mesh, OptionalComponent),
            // ModelRenderer::default() has an empty `path`, which validation
            // rejects (E013) until a valid asset path is assigned.
            "model" => spec(Model, Defaulted(default_model)),
            // Motion/Orbit have full `Default` values, so a child path can
            // materialize them before writing (unlike camera/light/mesh, whose
            // required fields make an implicit default ambiguous).
            "motion" => spec(Motion, Defaulted(default_motion)),
            // Animator::default() has `clip: ""`, which validation rejects
            // until a real clip is assigned (documented in the Set doc).
            "animator" => spec(Animator, Defaulted(default_animator)),
            "hidden" => spec(Scalar, NotAllowed),
            _ => None,
        },
        Transform => match field {
            "translation" => spec(Vec3, NotAllowed),
            "rotation_euler_deg" => spec(Vec3, Defaulted(default_zero_vec3)),
            "scale" => spec(Vec3, NotAllowed),
            _ => None,
        },
        Camera => match field {
            "fov_deg" | "near" | "far" | "active" => spec(Scalar, NotAllowed),
            "aspect" => spec(Scalar, OptionalScalar),
            _ => None,
        },
        Light => match field {
            "type" | "intensity" => spec(Scalar, NotAllowed),
            "color" => spec(Vec3, NotAllowed),
            "range" if light_is_point => spec(Scalar, OptionalScalar),
            _ => None,
        },
        Mesh => match field {
            "primitive" | "material" | "cast_shadow" => spec(Scalar, NotAllowed),
            _ => None,
        },
        Model => match field {
            // `path` is required and always serialized. `material` is omitted
            // while None (set to null to clear); `cast_shadow` is omitted
            // while true and can be created directly (false).
            "path" => spec(Scalar, NotAllowed),
            "material" | "cast_shadow" => spec(Scalar, OptionalScalar),
            _ => None,
        },
        Motion => match field {
            // Both fields are omitted at their defaults: spin zero is skipped,
            // orbit is Option. Materialize on child access.
            "spin_deg_per_s" => spec(Vec3, Defaulted(default_zero_vec3)),
            "orbit" => spec(Orbit, Defaulted(default_orbit)),
            _ => None,
        },
        Orbit => match field {
            "center" => spec(Vec3, NotAllowed),
            "speed_deg_per_s" => spec(Scalar, NotAllowed),
            _ => None,
        },
        Material => match field {
            "base_color" => spec(Vec4, NotAllowed),
            "metallic" | "roughness" => spec(Scalar, NotAllowed),
            "emissive" => spec(Vec3, NotAllowed),
            // Pattern has a full `Default` (checker, default colours, scale 8),
            // so a child path can materialize it before writing.
            "pattern" => spec(Pattern, Defaulted(default_pattern)),
            // `unlit` is omitted from the wire format while false.
            "unlit" => spec(Scalar, OptionalScalar),
            // Optional image asset paths (RFC-0011): omitted while None, so
            // an absent field can be created directly and null clears it.
            "base_color_texture"
            | "metallic_roughness_texture"
            | "normal_texture"
            | "occlusion_texture"
            | "emissive_texture" => spec(Scalar, OptionalScalar),
            "alpha_mode" => spec(Scalar, OptionalScalar),
            _ => None,
        },
        Pattern => match field {
            "kind" | "scale" => spec(Scalar, NotAllowed),
            "color_a" => spec(Vec4, NotAllowed),
            "color_b" => spec(Vec4, NotAllowed),
            _ => None,
        },
        AnimationClip => match field {
            "duration_s" | "loop" => spec(Scalar, NotAllowed),
            "tracks" => spec(Tracks, NotAllowed),
            _ => None,
        },
        AnimationTrack => match field {
            "target" | "property" => spec(Scalar, NotAllowed),
            "keys" => spec(Keys, NotAllowed),
            _ => None,
        },
        AnimKey => match field {
            // `at` (default 0) and `value` are always serialized; `easing` is
            // omitted while linear (the default) and can be created on write.
            "at" => spec(Scalar, NotAllowed),
            "value" => spec(Vec3, NotAllowed),
            "easing" => spec(Scalar, OptionalScalar),
            _ => None,
        },
        CameraShot => match field {
            "id" | "name" | "camera_id" => spec(Scalar, NotAllowed),
            "translation" | "rotation_euler_deg" => spec(Vec3, NotAllowed),
            "duration_s" => spec(Scalar, NotAllowed),
            "fade_s" => spec(Scalar, OptionalScalar),
            _ => None,
        },
        Animator => match field {
            "clip" | "speed" | "loop" => spec(Scalar, NotAllowed),
            _ => None,
        },
        TelemetryChannel => match field {
            // `unit` is omitted while None and `interpolation` is omitted while
            // linear (default), so both may be created directly; `null` clears
            // `unit` and is rejected for `interpolation` (enum) by deserialize.
            "unit" | "interpolation" => spec(Scalar, OptionalScalar),
            "samples" => spec(Samples, NotAllowed),
            _ => None,
        },
        TelemetrySample => match field {
            "t" | "v" => spec(Scalar, NotAllowed),
            _ => None,
        },
        TelemetryBinding => match field {
            "channel" | "target" | "material" => spec(Scalar, NotAllowed),
            "input" => spec(Vec2, NotAllowed),
            "from" | "to" => spec(FloatList, NotAllowed),
            _ => None,
        },
        // Maps, arrays and scalars have no named fields.
        Entities
        | Materials
        | Animations
        | Telemetry
        | Bindings
        | Vec3
        | Vec4
        | Vec2
        | Tags
        | Tracks
        | Keys
        | Shots
        | Samples
        | FloatList
        | Scalar => None,
    }
}

fn light_is_point(current: &Value) -> bool {
    current.get("type").and_then(Value::as_str) == Some("point")
}

/// Error for a field that is not part of the schema of the current node.
fn unknown_field_error(node: SchemaNode, field: &str, point_light: bool, path: &str) -> CommandError {
    let mut error = path_not_found(path);
    if node == SchemaNode::Light && field == "range" && !point_light {
        error = error.with_hint(
            "`range` only exists on point lights; replace the whole light with \
             {\"type\":\"point\",\"color\":[...],\"intensity\":...} via set entities.<id>.light to switch variants",
        );
    } else if node == SchemaNode::Root {
        error = error.with_hint(
            "root fields are `settings`, `runtime`, `animations`, `telemetry`, `bindings`, `shots`, `entities` and `materials`; `revision`/`version` are managed by the transaction system",
        );
    }
    error
}

/// Error for a missing map entry (`entities.<new>`, `materials.<new>`).
fn map_key_not_found_error(kind: SchemaNode, key: &str, path: &str) -> CommandError {
    match kind {
        SchemaNode::Entities => CommandError::new(
            code::PATH_NOT_FOUND,
            format!("path '{path}' does not exist in the scene"),
        )
        .with_path(path)
        .with_hint(format!(
            "entity '{key}' does not exist; use the `spawn` op to create a new entity (set cannot create new map entries)"
        )),
        SchemaNode::Materials => CommandError::new(
            code::PATH_NOT_FOUND,
            format!("path '{path}' does not exist in the scene"),
        )
        .with_path(path)
        .with_hint(format!(
            "material '{key}' does not exist; set cannot create new map entries, so add it by replacing the whole `materials` object (or reference an existing material)"
        )),
        SchemaNode::Animations => CommandError::new(
            code::PATH_NOT_FOUND,
            format!("path '{path}' does not exist in the scene"),
        )
        .with_path(path)
        .with_hint(format!(
            "animation clip '{key}' does not exist; set cannot create new map entries, so add it by replacing the whole `animations` object (set path `animations` to the complete clip map)"
        )),
        SchemaNode::Telemetry => CommandError::new(
            code::PATH_NOT_FOUND,
            format!("path '{path}' does not exist in the scene"),
        )
        .with_path(path)
        .with_hint(format!(
            "telemetry channel '{key}' does not exist; set cannot create new map entries, so add it by replacing the whole `telemetry` object (set path `telemetry` to the complete channel map)"
        )),
        SchemaNode::Bindings => CommandError::new(
            code::PATH_NOT_FOUND,
            format!("path '{path}' does not exist in the scene"),
        )
        .with_path(path)
        .with_hint(format!(
            "binding '{key}' does not exist; set cannot create new map entries, so add it by replacing the whole `bindings` object (set path `bindings` to the complete binding map)"
        )),
        _ => path_not_found(path),
    }
}

/// Error when a child path descends into an optional component that is absent.
fn optional_component_absent_error(component_path: &str, path: &str) -> CommandError {
    CommandError::new(
        code::PATH_NOT_FOUND,
        format!(
            "path '{path}' does not exist in the scene: optional component '{component_path}' is absent"
        ),
    )
    .with_path(path)
    .with_hint(format!(
        "create the whole component first, e.g. {{\"op\":\"set\",\"path\":\"{component_path}\",\"value\":{{...}}}}"
    ))
}

/// Descends one non-final path segment, materializing defaulted fields
/// (`transform.rotation_euler_deg`, `runtime`, `motion`, `motion.orbit`) when
/// needed. Returns the child value and its schema node.
fn descend<'a>(
    current: &'a mut Value,
    node: SchemaNode,
    segment: &str,
    segments: &[&str],
    index: usize,
    path: &str,
) -> Result<(&'a mut Value, SchemaNode), CommandError> {
    match node {
        SchemaNode::Root
        | SchemaNode::Settings
        | SchemaNode::Runtime
        | SchemaNode::Entity
        | SchemaNode::Transform
        | SchemaNode::Camera
        | SchemaNode::Light
        | SchemaNode::Mesh
        | SchemaNode::Model
        | SchemaNode::Motion
        | SchemaNode::Orbit
        | SchemaNode::Material
        | SchemaNode::Pattern
        | SchemaNode::AnimationClip
        | SchemaNode::AnimationTrack
        | SchemaNode::AnimKey
        | SchemaNode::CameraShot
        | SchemaNode::Animator
        | SchemaNode::TelemetryChannel
        | SchemaNode::TelemetrySample
        | SchemaNode::TelemetryBinding => {
            let point_light = node == SchemaNode::Light && light_is_point(current);
            let Some(spec) = field_spec(node, segment, point_light) else {
                return Err(unknown_field_error(node, segment, point_light, path));
            };
            let map = match current {
                Value::Object(map) => map,
                _ => return Err(path_not_found(path)),
            };
            if !map.contains_key(segment) {
                match spec.missing {
                    MissingField::NotAllowed | MissingField::OptionalScalar => {
                        return Err(path_not_found(path));
                    }
                    MissingField::OptionalComponent => {
                        let component_path = segments[..=index].join(".");
                        return Err(optional_component_absent_error(&component_path, path));
                    }
                    MissingField::Defaulted(default) => {
                        map.insert(segment.to_string(), default());
                    }
                }
            }
            let slot = map.get_mut(segment).expect("field exists after materialization");
            Ok((slot, spec.node))
        }
        SchemaNode::Entities
        | SchemaNode::Materials
        | SchemaNode::Animations
        | SchemaNode::Telemetry
        | SchemaNode::Bindings => {
            let child = match node {
                SchemaNode::Entities => SchemaNode::Entity,
                SchemaNode::Materials => SchemaNode::Material,
                SchemaNode::Animations => SchemaNode::AnimationClip,
                SchemaNode::Telemetry => SchemaNode::TelemetryChannel,
                SchemaNode::Bindings => SchemaNode::TelemetryBinding,
                _ => unreachable!("map nodes are enumerated above"),
            };
            let map = match current {
                Value::Object(map) => map,
                _ => return Err(path_not_found(path)),
            };
            match map.get_mut(segment) {
                Some(slot) => Ok((slot, child)),
                None => Err(map_key_not_found_error(node, segment, path)),
            }
        }
        SchemaNode::Vec3
        | SchemaNode::Vec4
        | SchemaNode::Vec2
        | SchemaNode::Tags
        | SchemaNode::Tracks
        | SchemaNode::Keys
        | SchemaNode::Shots
        | SchemaNode::Samples
        | SchemaNode::FloatList => {
            // Elements of numeric/string arrays are scalars; `tracks` and
            // `keys` hold objects whose fields can be addressed by child paths.
            let element_node = match node {
                SchemaNode::Tracks => SchemaNode::AnimationTrack,
                SchemaNode::Keys => SchemaNode::AnimKey,
                SchemaNode::Shots => SchemaNode::CameraShot,
                SchemaNode::Samples => SchemaNode::TelemetrySample,
                _ => SchemaNode::Scalar,
            };
            let array = match current {
                Value::Array(array) => array,
                _ => return Err(path_not_found(path)),
            };
            let array_index = parse_index(segment, path)?;
            match array.get_mut(array_index) {
                Some(slot) => Ok((slot, element_node)),
                None => Err(path_not_found(path)),
            }
        }
        SchemaNode::Scalar => Err(path_not_found(path)),
    }
}

/// Assigns the final path segment on the resolved container node.
fn assign(
    current: &mut Value,
    node: SchemaNode,
    segment: &str,
    path: &str,
    value: Value,
) -> Result<(), CommandError> {
    // RFC-0012: `null` for a whole `telemetry` / `bindings` map clears it
    // (unlike `animations`, whose whole map rejects null). Normalize to `{}`
    // before assigning so the defaulted empty map semantics apply.
    let value = if node == SchemaNode::Root
        && matches!(segment, "telemetry" | "bindings")
        && value.is_null()
    {
        Value::Object(serde_json::Map::new())
    } else {
        value
    };
    match node {
        SchemaNode::Root
        | SchemaNode::Settings
        | SchemaNode::Runtime
        | SchemaNode::Entity
        | SchemaNode::Transform
        | SchemaNode::Camera
        | SchemaNode::Light
        | SchemaNode::Mesh
        | SchemaNode::Model
        | SchemaNode::Motion
        | SchemaNode::Orbit
        | SchemaNode::Material
        | SchemaNode::Pattern
        | SchemaNode::AnimationClip
        | SchemaNode::AnimationTrack
        | SchemaNode::AnimKey
        | SchemaNode::CameraShot
        | SchemaNode::Animator
        | SchemaNode::TelemetryChannel
        | SchemaNode::TelemetrySample
        | SchemaNode::TelemetryBinding => {
            let point_light = node == SchemaNode::Light && light_is_point(current);
            let Some(spec) = field_spec(node, segment, point_light) else {
                return Err(unknown_field_error(node, segment, point_light, path));
            };
            let map = match current {
                Value::Object(map) => map,
                _ => return Err(path_not_found(path)),
            };
            if map.contains_key(segment) {
                let slot = map.get_mut(segment).expect("present");
                *slot = value;
                return Ok(());
            }
            match spec.missing {
                MissingField::NotAllowed => Err(path_not_found(path)),
                MissingField::OptionalScalar
                | MissingField::OptionalComponent
                | MissingField::Defaulted(_) => {
                    map.insert(segment.to_string(), value);
                    Ok(())
                }
            }
        }
        SchemaNode::Entities
        | SchemaNode::Materials
        | SchemaNode::Animations
        | SchemaNode::Telemetry
        | SchemaNode::Bindings => {
            let map = match current {
                Value::Object(map) => map,
                _ => return Err(path_not_found(path)),
            };
            match map.get_mut(segment) {
                Some(slot) => {
                    *slot = value;
                    Ok(())
                }
                None => Err(map_key_not_found_error(node, segment, path)),
            }
        }
        SchemaNode::Vec3
        | SchemaNode::Vec4
        | SchemaNode::Vec2
        | SchemaNode::Tags
        | SchemaNode::Tracks
        | SchemaNode::Keys
        | SchemaNode::Shots
        | SchemaNode::Samples
        | SchemaNode::FloatList => {
            let array = match current {
                Value::Array(array) => array,
                _ => return Err(path_not_found(path)),
            };
            let array_index = parse_index(segment, path)?;
            match array.get_mut(array_index) {
                Some(slot) => {
                    *slot = value;
                    Ok(())
                }
                None => Err(path_not_found(path)),
            }
        }
        SchemaNode::Scalar => Err(path_not_found(path)),
    }
}

fn apply_set(scene: &mut Scene, path: &str, value: Value) -> Result<(), CommandError> {
    if path.is_empty() {
        return Err(path_not_found(path));
    }
    let segments: Vec<&str> = path.split('.').collect();
    let root_key = segments[0];
    if matches!(root_key, "revision" | "version") {
        return Err(CommandError::new(
            code::FORBIDDEN_PATH,
            format!("path '{path}' is managed by the transaction system"),
        )
        .with_path(path)
        .with_hint("use expected_revision on the batch to guard concurrent edits; revision advances on apply"));
    }
    let mut root = serde_json::to_value(&*scene)
        .map_err(|error| CommandError::new(code::DESERIALIZE, error.to_string()))?;
    {
        let mut current: &mut Value = &mut root;
        let mut node = SchemaNode::Root;
        let last_index = segments.len() - 1;
        for (index, segment) in segments[..last_index].iter().enumerate() {
            let (next, next_node) = descend(current, node, segment, &segments, index, path)?;
            current = next;
            node = next_node;
        }
        assign(current, node, segments[last_index], path, value)?;
    }
    let updated: Scene = serde_json::from_value(root).map_err(|error| {
        CommandError::new(
            code::DESERIALIZE,
            format!("the value at '{path}' does not fit the scene schema: {error}"),
        )
        .with_path(path)
        .with_hint("check the JSON type/shape of the value")
    })?;
    *scene = updated;
    Ok(())
}

// ---------------------------------------------------------------------------
// Validation-error attribution
// ---------------------------------------------------------------------------

/// One segment of a [`SceneError::path`] such as
/// `entities.hero.transform.translation[0]`.
enum ErrorPathSegment {
    Key(String),
    Index(usize),
}

fn parse_error_path(path: &str) -> Option<Vec<ErrorPathSegment>> {
    let mut segments = Vec::new();
    for part in path.split('.') {
        if part.is_empty() {
            return None;
        }
        let key_end = part.find('[').unwrap_or(part.len());
        if key_end > 0 {
            segments.push(ErrorPathSegment::Key(part[..key_end].to_string()));
        }
        let mut rest = &part[key_end..];
        while !rest.is_empty() {
            if !rest.starts_with('[') {
                return None;
            }
            let close = rest.find(']')?;
            let index = rest[1..close].parse::<usize>().ok()?;
            segments.push(ErrorPathSegment::Index(index));
            rest = &rest[close + 1..];
        }
    }
    if segments.is_empty() {
        None
    } else {
        Some(segments)
    }
}

/// Resolves a scene-error path (which uses `[i]` for numeric arrays) against a
/// serialized scene value. Returns `None` when the path cannot be resolved
/// (e.g. an entity id containing a dot from an invalid hand-written scene).
fn value_at_path<'a>(root: &'a Value, path: Option<&str>) -> Option<&'a Value> {
    let path = path?;
    let mut current = root;
    for segment in parse_error_path(path)? {
        current = match (current, segment) {
            (Value::Object(map), ErrorPathSegment::Key(key)) => map.get(&key)?,
            (Value::Array(array), ErrorPathSegment::Index(index)) => array.get(index)?,
            _ => return None,
        };
    }
    Some(current)
}

fn scene_value(scene: &Scene) -> Value {
    serde_json::to_value(scene).unwrap_or(Value::Null)
}

/// Whether the validation-relevant state behind `error` changed between two
/// prefix scenes. This is used to attribute an error that was already present
/// in the previous prefix (e.g. an op rewrote the failing field with another
/// invalid value, or removed the material/entity a dangling reference points
/// at).
fn relevant_state_changed(error: &SceneError, before: &Value, after: &Value) -> bool {
    let path = error.path.as_deref();
    let before_value = value_at_path(before, path);
    let after_value = value_at_path(after, path);
    if before_value != after_value {
        return true;
    }
    match error.code.as_str() {
        nx_scene::error_code::MATERIAL_REF => {
            // A dangling material reference can also be introduced or removed
            // by changing the materials map while the referencing field stays
            // the same.
            let Some(Value::String(material)) = after_value else {
                return false;
            };
            let before_has = before
                .get("materials")
                .and_then(|materials| materials.get(material.as_str()))
                .is_some();
            let after_has = after
                .get("materials")
                .and_then(|materials| materials.get(material.as_str()))
                .is_some();
            before_has != after_has
        }
        nx_scene::error_code::CAMERA => {
            // `settings.active_camera` can become dangling because its target
            // entity was deleted or lost its camera component, even though the
            // reference string itself did not change.
            if path != Some("settings.active_camera") {
                return false;
            }
            let Some(Value::String(entity_id)) = after_value else {
                return false;
            };
            let before_entity = before
                .get("entities")
                .and_then(|entities| entities.get(entity_id.as_str()));
            let after_entity = after
                .get("entities")
                .and_then(|entities| entities.get(entity_id.as_str()));
            match (before_entity, after_entity) {
                (None, None) => false,
                (Some(before_entity), Some(after_entity)) => before_entity != after_entity,
                _ => true,
            }
        }
        nx_scene::error_code::TELEMETRY => {
            // Telemetry references and binding arities depend on other parts
            // of the scene, not only the value stored at the error path:
            // * `bindings.<id>.channel` becomes dangling when the whole
            //   `telemetry` map (replaced in one op) drops that channel;
            // * `bindings.<id>.material` becomes dangling when the whole
            //   `materials` map drops that material;
            // * `bindings.<id>.from` / `.to` arity and ranges depend on the
            //   binding's `target`.
            let Some(segments) = path.and_then(parse_error_path) else {
                return false;
            };
            let [ErrorPathSegment::Key(root), ErrorPathSegment::Key(binding_id), ErrorPathSegment::Key(field), ..] =
                segments.as_slice()
            else {
                return false;
            };
            if root != "bindings" {
                return false;
            }
            let before_binding = before
                .get("bindings")
                .and_then(|bindings| bindings.get(binding_id.as_str()));
            let after_binding = after
                .get("bindings")
                .and_then(|bindings| bindings.get(binding_id.as_str()));
            match field.as_str() {
                "channel" => {
                    let Some(Value::String(channel)) = after_binding.and_then(|b| b.get("channel"))
                    else {
                        return false;
                    };
                    let before_has = before
                        .get("telemetry")
                        .and_then(|telemetry| telemetry.get(channel.as_str()))
                        .is_some();
                    let after_has = after
                        .get("telemetry")
                        .and_then(|telemetry| telemetry.get(channel.as_str()))
                        .is_some();
                    before_has != after_has
                }
                "material" => {
                    let Some(Value::String(material)) = after_binding.and_then(|b| b.get("material"))
                    else {
                        return false;
                    };
                    let before_has = before
                        .get("materials")
                        .and_then(|materials| materials.get(material.as_str()))
                        .is_some();
                    let after_has = after
                        .get("materials")
                        .and_then(|materials| materials.get(material.as_str()))
                        .is_some();
                    before_has != after_has
                }
                "from" | "to" | "input" => {
                    before_binding.and_then(|b| b.get("target"))
                        != after_binding.and_then(|b| b.get("target"))
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// Attributes each final validation error to the op that most recently
/// introduced its failing state, by replaying op prefixes.
///
/// This does not change the "validate the final state only" rule: intermediate
/// states are never rejected; they are only inspected after a final-state
/// failure to explain it. A failing state that is already present before the
/// batch (or that cannot be resolved by path) yields `None`, so attribution
/// never guesses.
fn attribute_validation_errors(
    current: &Scene,
    ops: &[Command],
    final_errors: &[SceneError],
) -> Vec<Option<usize>> {
    if ops.is_empty() || final_errors.is_empty() {
        return vec![None; final_errors.len()];
    }
    let mut prefix_errors: Vec<Vec<SceneError>> = Vec::with_capacity(ops.len() + 1);
    let mut prefix_values: Vec<Value> = Vec::with_capacity(ops.len() + 1);
    let mut prefix = current.clone();
    prefix_errors.push(prefix.validate());
    prefix_values.push(scene_value(&prefix));
    for command in ops {
        if apply_op(&mut prefix, command).is_err() {
            // The same ops already succeeded on the working copy. If replay
            // somehow fails, attribution is unavailable rather than misleading.
            return vec![None; final_errors.len()];
        }
        prefix_errors.push(prefix.validate());
        prefix_values.push(scene_value(&prefix));
    }
    final_errors
        .iter()
        .map(|error| {
            for index in (1..=ops.len()).rev() {
                if !prefix_errors[index].contains(error) {
                    continue;
                }
                let introduced = !prefix_errors[index - 1].contains(error);
                if introduced
                    || relevant_state_changed(
                        error,
                        &prefix_values[index - 1],
                        &prefix_values[index],
                    )
                {
                    return Some(index - 1);
                }
            }
            None
        })
        .collect()
}

fn apply_op(scene: &mut Scene, command: &Command) -> Result<(), CommandError> {
    match command {
        Command::Spawn { id, entity } => {
            if !nx_scene::is_valid_id(id) {
                return Err(CommandError::new(
                    code::ID,
                    format!("invalid entity id '{id}'"),
                )
                .with_path("id")
                .with_hint("ids must match [A-Za-z_][A-Za-z0-9_-]{0,63}"));
            }
            if scene.entities.contains_key(id) {
                return Err(
                    CommandError::new(code::EXISTS, format!("entity '{id}' already exists"))
                        .with_path(format!("entities.{id}"))
                        .with_hint("choose another id or use a set command to modify the existing entity"),
                );
            }
            scene.entities.insert(id.clone(), entity.clone());
            Ok(())
        }
        Command::Delete { id } => {
            if scene.entities.remove(id).is_none() {
                return Err(entity_missing(id));
            }
            Ok(())
        }
        Command::Set { path, value } => apply_set(scene, path, value.clone()),
        Command::SetTransform {
            id,
            translation,
            rotation_euler_deg,
            scale,
        } => {
            if translation.is_none() && rotation_euler_deg.is_none() && scale.is_none() {
                return Err(CommandError::new(
                    code::NO_CHANGES,
                    "set_transform requires at least one of translation, rotation_euler_deg, scale",
                )
                .with_path(format!("entities.{id}.transform")));
            }
            let entity = scene
                .entities
                .get_mut(id)
                .ok_or_else(|| entity_missing(id))?;
            if let Some(value) = translation {
                entity.transform.translation = *value;
            }
            if let Some(value) = rotation_euler_deg {
                entity.transform.rotation_euler_deg = *value;
            }
            if let Some(value) = scale {
                entity.transform.scale = *value;
            }
            Ok(())
        }
        Command::SetLight {
            id,
            color,
            intensity,
        } => {
            if color.is_none() && intensity.is_none() {
                return Err(
                    CommandError::new(code::NO_CHANGES, "set_light requires color and/or intensity")
                        .with_path(format!("entities.{id}.light")),
                );
            }
            let entity = scene
                .entities
                .get_mut(id)
                .ok_or_else(|| entity_missing(id))?;
            let Some(light) = entity.light.as_mut() else {
                return Err(CommandError::new(
                    code::NO_COMPONENT,
                    format!("entity '{id}' has no light component"),
                )
                .with_path(format!("entities.{id}.light"))
                .with_hint(format!(
                    "add a light component with {{\"op\":\"set\",\"path\":\"entities.{id}.light\",\"value\":{{...}}}} or spawn a light entity"
                )));
            };
            match light {
                Light::Directional {
                    color: current_color,
                    intensity: current_intensity,
                }
                | Light::Point {
                    color: current_color,
                    intensity: current_intensity,
                    ..
                } => {
                    if let Some(value) = color {
                        *current_color = *value;
                    }
                    if let Some(value) = intensity {
                        *current_intensity = *value;
                    }
                }
            }
            Ok(())
        }
        Command::SetMaterial {
            material,
            base_color,
            metallic,
            roughness,
            emissive,
            pattern,
            unlit,
        } => {
            if base_color.is_none()
                && metallic.is_none()
                && roughness.is_none()
                && emissive.is_none()
                && pattern.is_none()
                && unlit.is_none()
            {
                return Err(CommandError::new(
                    code::NO_CHANGES,
                    "set_material requires at least one of base_color, metallic, roughness, emissive, pattern, unlit",
                )
                .with_path(format!("materials.{material}")));
            }
            let material: &mut Material = scene.materials.get_mut(material).ok_or_else(|| {
                CommandError::new(code::MISSING, format!("material '{material}' does not exist"))
                    .with_path(format!("materials.{material}"))
            })?;
            if let Some(value) = base_color {
                material.base_color = *value;
            }
            if let Some(value) = metallic {
                material.metallic = *value;
            }
            if let Some(value) = roughness {
                material.roughness = *value;
            }
            if let Some(value) = emissive {
                material.emissive = *value;
            }
            if let Some(value) = pattern {
                material.pattern = Some(value.clone());
            }
            if let Some(value) = unlit {
                material.unlit = *value;
            }
            Ok(())
        }
        Command::Rename { id, name } => {
            let entity = scene
                .entities
                .get_mut(id)
                .ok_or_else(|| entity_missing(id))?;
            entity.name = Some(name.clone());
            Ok(())
        }
    }
}

/// Applies a command batch to a working copy, validates the result and commits
/// through the store's undo stack.
#[derive(Clone, Debug)]
pub struct SceneStore {
    current: Scene,
    undo_stack: Vec<Scene>,
    redo_stack: Vec<Scene>,
    undo_limit: usize,
    /// Store-local monotonic counter; see the module docs.
    generation: u64,
}

impl Default for SceneStore {
    fn default() -> Self {
        Self::new(Scene::default())
    }
}

impl SceneStore {
    /// Creates a store around an already-validated scene without re-validating
    /// it.
    ///
    /// `new` is the unchecked constructor used on trusted paths (for example a
    /// scene that was just parsed by [`Scene::from_json_str`]). It does not
    /// silently repair an invalid scene: `apply` validates the working state
    /// and `restore` validates the snapshot, failing with [`code::VALIDATION`]
    /// instead. A store created from an invalid scene therefore cannot commit
    /// through `apply` until it is replaced (e.g. by `restore` with a valid
    /// snapshot or by a new store). Use
    /// [`SceneStore::try_new`] when the scene may be invalid.
    pub fn new(scene: Scene) -> Self {
        Self {
            current: scene,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            undo_limit: 128,
            generation: 0,
        }
    }

    /// Creates a store after validating the scene. Returns
    /// [`code::VALIDATION`] when the scene is invalid.
    pub fn try_new(scene: Scene) -> Result<Self, CommandError> {
        let errors = scene.validate();
        if !errors.is_empty() {
            return Err(CommandError::from_scene_errors(&errors));
        }
        Ok(Self::new(scene))
    }

    pub fn from_json_str(input: &str) -> Result<Self, CommandError> {
        let scene = Scene::from_json_str(input).map_err(|errors| {
            let list: Vec<SceneError> = errors.0.clone();
            let mut error = CommandError::from_scene_errors(&list);
            // Malformed JSON (E000) is a parse error, not a scene validation error.
            if list.len() == 1 && list[0].code == nx_scene::error_code::PARSE {
                error.code = code::PARSE.to_string();
            }
            error
        })?;
        Ok(Self::new(scene))
    }

    pub fn scene(&self) -> &Scene {
        &self.current
    }

    pub fn revision(&self) -> u64 {
        self.current.revision
    }

    /// Store-local monotonic generation. Increases on every committed `apply`,
    /// `restore`, `undo` and `redo`; never decreases and is never reused.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn set_undo_limit(&mut self, limit: usize) {
        self.undo_limit = limit.max(1);
        while self.undo_stack.len() > self.undo_limit {
            self.undo_stack.remove(0);
        }
    }

    /// Applies a batch atomically. On any failure the store is unchanged.
    ///
    /// Checks run in this order:
    /// 1. `expected_revision` (CAS) → [`code::REVISION`]
    /// 2. `expected_generation` (strict CAS) → [`code::GENERATION`]
    /// 3. revision/generation overflow (`u64::MAX`) → [`code::REVISION_OVERFLOW`]
    /// 4. ops (first failing op sets `op_index`)
    /// 5. final-state scene validation → [`code::VALIDATION`], attributed to
    ///    the op that introduced the failing state when possible
    ///
    /// A successful `apply` is a commit even when it changes no content
    /// (empty `ops` or a no-op batch): the revision advances by one, a new undo
    /// entry is recorded and redo is cleared. `changed` then reports only the
    /// revision move. Use `dry_run` to validate without committing.
    pub fn apply(&mut self, batch: &CommandBatch) -> Result<ApplyOutcome, CommandError> {
        if let Some(expected) = batch.expected_revision {
            if expected != self.current.revision {
                return Err(CommandError::new(
                    code::REVISION,
                    format!(
                        "expected revision {expected}, but the scene is at revision {}",
                        self.current.revision
                    ),
                )
                .with_path("expected_revision")
                .with_hint("re-read the scene, re-plan the change, and retry with the current revision"));
            }
        }
        if let Some(expected) = batch.expected_generation {
            if expected != self.generation {
                return Err(CommandError::new(
                    code::GENERATION,
                    format!(
                        "expected generation {expected}, but the store is at generation {}",
                        self.generation
                    ),
                )
                .with_path("expected_generation")
                .with_hint(
                    "re-read the store state (the generation advances on apply, restore, undo and redo) and retry with the current generation",
                ));
            }
        }
        let next_revision = self.current.revision.checked_add(1).ok_or_else(|| {
            revision_overflow_error(
                "revision",
                self.current.revision,
                "the scene revision cannot advance past u64::MAX; start from a scene with a lower revision and retry",
            )
        })?;
        let next_generation = self.generation.checked_add(1).ok_or_else(|| {
            revision_overflow_error(
                "generation",
                self.generation,
                "the store generation counter cannot advance past u64::MAX; recreate the store and retry",
            )
        })?;

        let mut working = self.current.clone();
        for (index, command) in batch.ops.iter().enumerate() {
            apply_op(&mut working, command).map_err(|error| error.with_op_index(index))?;
        }
        // The revision is owned by the transaction system; `version` is not
        // touched (it is validated as part of the final state).
        working.revision = next_revision;

        let errors = working.validate();
        if !errors.is_empty() {
            let attribution = attribute_validation_errors(&self.current, &batch.ops, &errors);
            let mut error = CommandError::from_scene_errors(&errors);
            if let Some(Some(index)) = attribution.first() {
                error = error.with_op_index(*index);
            }
            return Err(error);
        }

        let changed = self.current.diff(&working);
        let outcome = ApplyOutcome {
            revision: next_revision,
            generation: next_generation,
            dry_run: batch.dry_run,
            applied_ops: batch.ops.len(),
            changed,
            preview: batch.dry_run.then_some(working.clone()),
        };
        if !batch.dry_run {
            let previous = std::mem::replace(&mut self.current, working);
            self.undo_stack.push(previous);
            while self.undo_stack.len() > self.undo_limit {
                self.undo_stack.remove(0);
            }
            self.redo_stack.clear();
            self.generation = next_generation;
        }
        Ok(outcome)
    }

    /// Reverts the last committed batch. Nothing is pushed to undo if empty.
    ///
    /// Undo is explicit history navigation: it restores the previous snapshot,
    /// including the revision number that snapshot recorded. The generation
    /// still advances, so a client holding a pre-undo generation is rejected by
    /// `expected_generation`.
    pub fn undo(&mut self) -> Result<SceneDiff, CommandError> {
        if self.undo_stack.is_empty() {
            return Err(CommandError::new(code::NO_UNDO, "nothing to undo"));
        }
        let next_generation = self.generation.checked_add(1).ok_or_else(|| {
            revision_overflow_error(
                "generation",
                self.generation,
                "the store generation counter cannot advance past u64::MAX; recreate the store and retry",
            )
        })?;
        let previous = self.undo_stack.pop().expect("checked non-empty");
        let diff = self.current.diff(&previous);
        self.redo_stack.push(std::mem::replace(&mut self.current, previous));
        self.generation = next_generation;
        Ok(diff)
    }

    /// Re-applies the last undone batch.
    ///
    /// Redo restores the snapshot that was undone, including its revision
    /// number; the generation advances (never reused).
    pub fn redo(&mut self) -> Result<SceneDiff, CommandError> {
        if self.redo_stack.is_empty() {
            return Err(CommandError::new(code::NO_REDO, "nothing to redo"));
        }
        let next_generation = self.generation.checked_add(1).ok_or_else(|| {
            revision_overflow_error(
                "generation",
                self.generation,
                "the store generation counter cannot advance past u64::MAX; recreate the store and retry",
            )
        })?;
        let next = self.redo_stack.pop().expect("checked non-empty");
        let diff = self.current.diff(&next);
        self.undo_stack.push(std::mem::replace(&mut self.current, next));
        self.generation = next_generation;
        Ok(diff)
    }

    /// Replaces the current scene with a validated snapshot (e.g. from a
    /// checkpoint restore), recording the previous state on the undo stack.
    ///
    /// The snapshot's content is adopted, but its revision is **not**: the
    /// restored scene gets `current.revision + 1`, so a restore never moves the
    /// revision backwards or reuses a revision number. The generation advances
    /// and the redo branch is cleared. On failure nothing changes (including
    /// the redo branch).
    pub fn restore(&mut self, snapshot: Scene) -> Result<(), CommandError> {
        let errors = snapshot.validate();
        if !errors.is_empty() {
            return Err(CommandError::from_scene_errors(&errors));
        }
        let next_revision = self.current.revision.checked_add(1).ok_or_else(|| {
            revision_overflow_error(
                "revision",
                self.current.revision,
                "the scene revision cannot advance past u64::MAX; start from a scene with a lower revision and retry",
            )
        })?;
        let next_generation = self.generation.checked_add(1).ok_or_else(|| {
            revision_overflow_error(
                "generation",
                self.generation,
                "the store generation counter cannot advance past u64::MAX; recreate the store and retry",
            )
        })?;
        let mut restored = snapshot;
        restored.revision = next_revision;
        let previous = std::mem::replace(&mut self.current, restored);
        self.undo_stack.push(previous);
        while self.undo_stack.len() > self.undo_limit {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.generation = next_generation;
        Ok(())
    }
}
