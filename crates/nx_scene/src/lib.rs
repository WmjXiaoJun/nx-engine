//! Text-first scene model with structural validation.
//!
//! The scene is the single source of truth stored as JSON in the project
//! repository. It has no hidden editor state: everything the runtime renders
//! is described here, with stable string ids and semantic metadata so both
//! humans and LLM tools can read and edit it.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod strict;

/// Current scene schema version.
pub const SCENE_SCHEMA_VERSION: u32 = 1;

/// Maximum scene resolution accepted by validation.
pub const MAX_IMAGE_DIMENSION: u32 = 8192;

/// Maximum sampling rate of the baked runtime preview (frames per second).
pub const RUNTIME_MAX_FPS: u32 = 12;
/// Minimum runtime preview duration in seconds.
pub const RUNTIME_MIN_DURATION_S: f32 = 1.0;
/// Maximum runtime preview duration in seconds.
pub const RUNTIME_MAX_DURATION_S: f32 = 4.0;
/// Default preview sampling rate when a scene has no `runtime` block.
pub const RUNTIME_DEFAULT_FPS: u32 = 8;
/// Default preview duration when a scene has no `runtime` block.
pub const RUNTIME_DEFAULT_DURATION_S: f32 = 2.0;
/// Upper bound for angular speeds in `motion` (degrees per second).
pub const MOTION_MAX_ANGULAR_SPEED_DEG_PER_S: f32 = 3600.0;
/// Maximum length in bytes of a `model.path` asset path (RFC-0009).
pub const MAX_MODEL_PATH_BYTES: usize = 240;
/// Maximum length in bytes of a material texture asset path (RFC-0011).
pub const MAX_TEXTURE_PATH_BYTES: usize = 240;
/// Maximum length in bytes of a telemetry channel `unit` (RFC-0012).
pub const MAX_TELEMETRY_UNIT_BYTES: usize = 32;
/// Maximum number of samples in one telemetry channel (RFC-0012).
pub const MAX_TELEMETRY_SAMPLES: usize = 4096;

fn default_version() -> u32 {
    SCENE_SCHEMA_VERSION
}

fn default_width() -> u32 {
    1280
}

fn default_height() -> u32 {
    720
}

fn default_clear_color() -> [f32; 3] {
    [0.02, 0.02, 0.03]
}

fn default_fov_deg() -> f32 {
    60.0
}

fn default_near() -> f32 {
    0.1
}

fn default_far() -> f32 {
    1000.0
}

fn default_true() -> bool {
    true
}

fn default_base_color() -> [f32; 4] {
    [0.8, 0.8, 0.8, 1.0]
}

fn default_roughness() -> f32 {
    0.5
}

fn default_scale() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_runtime_fps() -> u32 {
    RUNTIME_DEFAULT_FPS
}

fn default_runtime_duration_s() -> f32 {
    RUNTIME_DEFAULT_DURATION_S
}

fn default_orbit_speed() -> f32 {
    30.0
}

fn is_zero() -> f32 {
    0.0
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_true(value: &bool) -> bool {
    *value
}

/// A complete scene document.
///
/// Parsing is strict (see [`Scene::from_json_str`]): JSON arrays are only
/// accepted in real array fields, and duplicate object keys are rejected.
/// `Deserialize` is implemented manually via the private `strict` module;
/// `Serialize` is derived as usual.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Scene {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub settings: RenderSettings,
    /// Optional runtime preview configuration (baked motion preview).
    ///
    /// Presence of `runtime`, of any entity `motion`, or of any entity
    /// `animator` enables the Studio "runtime preview" (Play/Pause/Step/scrub
    /// over pre-rendered frames). It does not change the static render, which
    /// always draws the authored transforms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimeSettings>,
    /// Optional property-animation clips, addressed by id from entity
    /// `animator` blocks. Empty by default and omitted when empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub animations: BTreeMap<String, AnimationClip>,
    /// Optional telemetry channels (RFC-0012), addressed by id from
    /// `bindings`. Empty by default and omitted when empty. Telemetry only
    /// affects runtime/preview frames, never static renders.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub telemetry: BTreeMap<String, TelemetryChannel>,
    /// Optional telemetry-driven material bindings (RFC-0012), addressed by
    /// binding id. Empty by default and omitted when empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, TelemetryBinding>,
    /// Optional render-time text overlays driven by telemetry channels
    /// (RFC-0015): drawn onto the rendered PNG by the renderer, so HUD numbers
    /// can change per runtime frame without regenerating art textures.
    /// Empty by default and omitted when empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overlays: BTreeMap<String, TextOverlay>,
    /// Optional camera-shot bookmarks (RFC-0040): pose snapshots + duration
    /// used by the Studio Sequencer's 相机镜头 timeline. Empty by default and
    /// omitted when empty. The renderer ignores shots; `camera_id` is not
    /// required to exist (a snapshot may outlive a deleted camera).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<CameraShot>,
    #[serde(default)]
    pub entities: BTreeMap<String, Entity>,
    #[serde(default)]
    pub materials: BTreeMap<String, Material>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            version: SCENE_SCHEMA_VERSION,
            revision: 0,
            settings: RenderSettings::default(),
            runtime: None,
            animations: BTreeMap::new(),
            telemetry: BTreeMap::new(),
            bindings: BTreeMap::new(),
            overlays: BTreeMap::new(),
            shots: Vec::new(),
            entities: BTreeMap::new(),
            materials: BTreeMap::new(),
        }
    }
}

/// Mirror of [`Scene`]'s fields for the strict decoder. The destructuring in
/// `From<SceneMirror> for Scene` makes the compiler complain if `Scene` and the
/// mirror drift apart.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneMirror {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    revision: u64,
    #[serde(default)]
    settings: RenderSettings,
    #[serde(default)]
    runtime: Option<RuntimeSettings>,
    #[serde(default)]
    animations: BTreeMap<String, AnimationClip>,
    #[serde(default)]
    telemetry: BTreeMap<String, TelemetryChannel>,
    #[serde(default)]
    bindings: BTreeMap<String, TelemetryBinding>,
    #[serde(default)]
    overlays: BTreeMap<String, TextOverlay>,
    #[serde(default)]
    shots: Vec<CameraShot>,
    #[serde(default)]
    entities: BTreeMap<String, Entity>,
    #[serde(default)]
    materials: BTreeMap<String, Material>,
}

impl From<SceneMirror> for Scene {
    fn from(mirror: SceneMirror) -> Self {
        let SceneMirror {
            version,
            revision,
            settings,
            runtime,
            animations,
            telemetry,
            bindings,
            overlays,
            shots,
            entities,
            materials,
        } = mirror;
        Self {
            version,
            revision,
            settings,
            runtime,
            animations,
            telemetry,
            bindings,
            overlays,
            shots,
            entities,
            materials,
        }
    }
}

/// One camera-shot bookmark stored in the scene (RFC-0040): a snapshot of the
/// active camera's world pose plus the wait duration used by sequential
/// playback. `id` is unique within the scene's `shots`; `camera_id` names the
/// camera entity the pose came from (informational / re-activation hint).
/// `fade_s` (RFC-0060, P2-48) is the optional per-shot transition override in
/// seconds used when the Studio sequence enters this shot; `None` follows the
/// browser's global crossfade preference, and `0.0` means a hard cut for this
/// shot. Omitted from JSON while `None`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CameraShot {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub camera_id: String,
    #[serde(default)]
    pub translation: [f32; 3],
    #[serde(default)]
    pub rotation_euler_deg: [f32; 3],
    #[serde(default = "default_shot_duration_s")]
    pub duration_s: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_s: Option<f32>,
}

fn default_shot_duration_s() -> f32 {
    1.5
}

/// Hint for arrays used where a telemetry/bindings object is required.
const TELEMETRY_ARRAY_HINT: &str = "serialize maps and structs as JSON objects; JSON arrays are only valid for real array fields such as telemetry samples, binding input, from and to";

fn array_in_object_position(path: &str, map: bool) -> strict::StrictIssue {
    strict::StrictIssue {
        path: path.to_string(),
        message: if map {
            "expected a JSON object (map), found an array; JSON arrays are only valid for real array fields".to_string()
        } else {
            "expected a JSON object, found an array; positional struct filling is not allowed (JSON arrays are only valid for real array fields)".to_string()
        },
        hint: TELEMETRY_ARRAY_HINT,
    }
}

/// Strict shape checks for the RFC-0012 `telemetry` and `bindings` maps.
///
/// Duplicate keys are already rejected by `strict::check_scene`; this
/// complements its schema walk (which predates these two map fields) so JSON
/// arrays at map/struct positions — e.g. `telemetry: []`,
/// `telemetry.temp: [...]`, `telemetry.temp.samples: [[...]]` or
/// `bindings.b: [...]` — are `E000` parse errors with their exact JSON path
/// instead of being positionally filled into the derived structs.
fn check_telemetry_shapes(raw: &strict::Raw) -> Result<(), strict::StrictIssue> {
    let strict::Raw::Object(entries) = raw else {
        return Ok(());
    };
    for (key, value) in entries {
        match key.as_str() {
            "telemetry" => check_telemetry_map(value, "telemetry")?,
            "bindings" => check_bindings_map(value, "bindings")?,
            _ => {}
        }
    }
    Ok(())
}

fn check_telemetry_map(raw: &strict::Raw, path: &str) -> Result<(), strict::StrictIssue> {
    let strict::Raw::Object(channels) = raw else {
        return match raw {
            strict::Raw::Array(_) => Err(array_in_object_position(path, true)),
            _ => Ok(()),
        };
    };
    for (channel_id, channel) in channels {
        let channel_path = format!("{path}.{channel_id}");
        match channel {
            strict::Raw::Array(_) => {
                return Err(array_in_object_position(&channel_path, false));
            }
            strict::Raw::Object(fields) => {
                if let Some((_, strict::Raw::Array(samples))) =
                    fields.iter().find(|(field, _)| field == "samples")
                {
                    for (index, sample) in samples.iter().enumerate() {
                        if matches!(sample, strict::Raw::Array(_)) {
                            return Err(array_in_object_position(
                                &format!("{channel_path}.samples[{index}]"),
                                false,
                            ));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_bindings_map(raw: &strict::Raw, path: &str) -> Result<(), strict::StrictIssue> {
    let strict::Raw::Object(bindings) = raw else {
        return match raw {
            strict::Raw::Array(_) => Err(array_in_object_position(path, true)),
            _ => Ok(()),
        };
    };
    for (binding_id, binding) in bindings {
        if matches!(binding, strict::Raw::Array(_)) {
            return Err(array_in_object_position(
                &format!("{path}.{binding_id}"),
                false,
            ));
        }
    }
    Ok(())
}

impl<'de> Deserialize<'de> for Scene {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        // Strict pass first: `Raw` buffers the value while preserving duplicate
        // object keys, so duplicate keys and arrays at struct/map positions are
        // rejected before serde's positional struct filling / last-wins maps
        // could accept them. The typed decode below still enforces unknown
        // fields, value types and enum variants.
        let raw = strict::Raw::deserialize(deserializer)?;
        if let Err(issue) = strict::check_scene(&raw) {
            return Err(<D::Error as de::Error>::custom(issue.render()));
        }
        if let Err(issue) = check_telemetry_shapes(&raw) {
            return Err(<D::Error as de::Error>::custom(issue.render()));
        }
        let mirror: SceneMirror = serde_json::from_value(raw.into_value()).map_err(|error| {
            <D::Error as de::Error>::custom(error.to_string().replace("SceneMirror", "Scene"))
        })?;
        Ok(mirror.into())
    }
}

fn parse_error(message: String, path: String, hint: &str) -> SceneErrors {
    let mut errors = SceneErrors::new();
    errors.push(
        SceneError::new(error_code::PARSE, message)
            .with_path(path)
            .with_hint(hint),
    );
    errors
}

impl Scene {
    /// Parses and validates a scene JSON document.
    ///
    /// Parsing is **strict**:
    ///
    /// * JSON arrays may only appear in real array fields. Using an array where
    ///   an object/struct/map is expected (`[]` for the scene root,
    ///   `{"settings": []}`, `{"entities": {"hero": []}}`,
    ///   `{"entities": {"hero": {"transform": []}}}`, `{"runtime": []}`,
    ///   `{"materials": {"m": {"pattern": []}}}`, ...) is an `E000` parse error
    ///   with the offending JSON path (`$`, `settings`, `entities.hero`,
    ///   `entities.hero.transform`, `runtime`, `materials.m.pattern`, ...)
    ///   instead of serde's positional struct filling / silent default reset.
    /// * Duplicate object keys — entity/material ids, struct fields or any
    ///   other object key — are `E000` parse errors with the duplicated path
    ///   (`entities.hero`, `materials.steel`, `settings.width`, ...) instead of
    ///   the last value silently winning.
    /// * Ordinary JSON syntax errors, unknown fields, wrong value types and
    ///   unknown enum variants keep their `serde_json` message and
    ///   `line X, column Y` location.
    ///
    /// Structural/semantic validation (`E001`..`E009`) runs after a successful
    /// strict decode.
    pub fn from_json_str(input: &str) -> Result<Self, SceneErrors> {
        // 1. Parse into a duplicate-preserving AST. Syntax errors keep
        //    serde_json's message and line/column location.
        let raw = match strict::parse(input) {
            Ok(raw) => raw,
            Err(error) => {
                let location = format!("line {}, column {}", error.line(), error.column());
                return Err(parse_error(
                    format!("scene JSON does not match schema: {error}"),
                    location,
                    "check for unknown fields, missing required fields, wrong types, or trailing data",
                ));
            }
        };
        // 2. Strict checks with exact JSON paths: duplicate keys anywhere, and
        //    arrays where objects/structs/maps are expected.
        if let Err(issue) = strict::check_scene(&raw) {
            return Err(parse_error(
                format!("scene JSON does not match schema: {}", issue.message),
                issue.path,
                issue.hint,
            ));
        }
        if let Err(issue) = check_telemetry_shapes(&raw) {
            return Err(parse_error(
                format!("scene JSON does not match schema: {}", issue.message),
                issue.path,
                issue.hint,
            ));
        }
        // 3. Typed decode from the original text for the remaining errors
        //    (unknown fields, wrong types, unknown variants, missing required
        //    nested fields): keeps serde_json's line/column locations.
        let mirror: SceneMirror = match serde_json::from_str(input) {
            Ok(mirror) => mirror,
            Err(error) => {
                let location = format!("line {}, column {}", error.line(), error.column());
                let message = error.to_string().replace("SceneMirror", "Scene");
                return Err(parse_error(
                    format!("scene JSON does not match schema: {message}"),
                    location,
                    "check for unknown fields, missing required fields, wrong types, or trailing data",
                ));
            }
        };
        let scene: Scene = mirror.into();
        let errors = scene.validate();
        if errors.is_empty() {
            Ok(scene)
        } else {
            Err(SceneErrors(errors))
        }
    }

    /// Canonical pretty JSON (deterministic key/entity order).
    pub fn to_json_string_pretty(&self) -> String {
        serde_json::to_string_pretty(self).expect("scene serialization cannot fail")
    }

    /// Validates all structural invariants and returns every issue found.
    pub fn validate(&self) -> Vec<SceneError> {
        let mut errors = Vec::new();

        if self.version != SCENE_SCHEMA_VERSION {
            errors.push(
                SceneError::new(
                    error_code::SCHEMA_VERSION,
                    format!(
                        "unsupported scene schema version {}; expected {}",
                        self.version, SCENE_SCHEMA_VERSION
                    ),
                )
                .with_path("version"),
            );
        }

        let mut seen_shot_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for (index, shot) in self.shots.iter().enumerate() {
            let base = format!("shots[{index}]");
            if shot.id.trim().is_empty() {
                errors.push(
                    SceneError::new(error_code::VALUE, "camera shot id must not be empty")
                        .with_path(format!("{base}.id")),
                );
            } else if !seen_shot_ids.insert(shot.id.as_str()) {
                errors.push(
                    SceneError::new(error_code::VALUE, "camera shot id must be unique")
                        .with_path(format!("{base}.id")),
                );
            }
            if shot.name.trim().is_empty() {
                errors.push(
                    SceneError::new(error_code::VALUE, "camera shot name must not be empty")
                        .with_path(format!("{base}.name")),
                );
            }
            for (axis, value) in shot.translation.iter().enumerate() {
                if !value.is_finite() {
                    errors.push(
                        SceneError::new(error_code::VALUE, "camera shot translation must be finite")
                            .with_path(format!("{base}.translation[{axis}]")),
                    );
                }
            }
            for (axis, value) in shot.rotation_euler_deg.iter().enumerate() {
                if !value.is_finite() {
                    errors.push(
                        SceneError::new(
                            error_code::VALUE,
                            "camera shot rotation_euler_deg must be finite",
                        )
                        .with_path(format!("{base}.rotation_euler_deg[{axis}]")),
                    );
                }
            }
            if !(shot.duration_s.is_finite() && (0.2..=20.0).contains(&shot.duration_s)) {
                errors.push(
                    SceneError::new(
                        error_code::VALUE,
                        "camera shot duration_s must be in 0.2..=20",
                    )
                    .with_path(format!("{base}.duration_s")),
                );
            }
            if let Some(fade_s) = shot.fade_s {
                if !(fade_s.is_finite() && (0.0..=2.0).contains(&fade_s)) {
                    errors.push(
                        SceneError::new(
                            error_code::VALUE,
                            "camera shot fade_s must be in 0..=2",
                        )
                        .with_path(format!("{base}.fade_s")),
                    );
                }
            }
        }

        let settings = &self.settings;
        if settings.width == 0 || settings.width > MAX_IMAGE_DIMENSION {
            errors.push(
                SceneError::new(
                    error_code::SETTINGS,
                    format!(
                        "settings.width must be in 1..={MAX_IMAGE_DIMENSION}, got {}",
                        settings.width
                    ),
                )
                .with_path("settings.width"),
            );
        }
        if settings.height == 0 || settings.height > MAX_IMAGE_DIMENSION {
            errors.push(
                SceneError::new(
                    error_code::SETTINGS,
                    format!(
                        "settings.height must be in 1..={MAX_IMAGE_DIMENSION}, got {}",
                        settings.height
                    ),
                )
                .with_path("settings.height"),
            );
        }
        for (index, component) in settings.clear_color.iter().enumerate() {
            if !component.is_finite() || *component < 0.0 {
                errors.push(
                    SceneError::new(
                        error_code::SETTINGS,
                        "clear_color components must be finite and non-negative",
                    )
                    .with_path(format!("settings.clear_color[{index}]")),
                );
            }
        }
        if let Some(active_camera) = &settings.active_camera {
            match self.entities.get(active_camera) {
                None => errors.push(
                    SceneError::new(
                        error_code::CAMERA,
                        format!("settings.active_camera references unknown entity '{active_camera}'"),
                    )
                    .with_path("settings.active_camera"),
                ),
                Some(entity) if entity.camera.is_none() => errors.push(
                    SceneError::new(
                        error_code::CAMERA,
                        format!(
                            "settings.active_camera references entity '{active_camera}' which has no camera component"
                        ),
                    )
                    .with_path("settings.active_camera"),
                ),
                _ => {}
            }
        }

        if let Some(runtime) = &self.runtime {
            if !(1..=RUNTIME_MAX_FPS).contains(&runtime.fps) {
                errors.push(
                    SceneError::new(
                        error_code::VALUE,
                        format!(
                            "runtime.fps must be in 1..={RUNTIME_MAX_FPS}, got {}",
                            runtime.fps
                        ),
                    )
                    .with_path("runtime.fps"),
                );
            }
            if !runtime.duration_s.is_finite()
                || runtime.duration_s < RUNTIME_MIN_DURATION_S
                || runtime.duration_s > RUNTIME_MAX_DURATION_S
            {
                errors.push(
                    SceneError::new(
                        error_code::VALUE,
                        format!(
                            "runtime.duration_s must be finite and in {RUNTIME_MIN_DURATION_S}..={RUNTIME_MAX_DURATION_S}, got {}",
                            runtime.duration_s
                        ),
                    )
                    .with_path("runtime.duration_s"),
                );
            }
        }

        for (id, entity) in &self.entities {
            if !is_valid_id(id) {
                errors.push(
                    SceneError::new(
                        error_code::ID,
                        format!(
                            "invalid entity id '{id}': ids must match [A-Za-z_][A-Za-z0-9_-]{{0,63}}"
                        ),
                    )
                    .with_path(format!("entities.{id}")),
                );
            }
            if let Some(name) = &entity.name {
                if name.trim().is_empty() {
                    errors.push(
                        SceneError::new(error_code::ENTITY, "entity name must not be empty")
                            .with_path(format!("entities.{id}.name")),
                    );
                }
            }
            for (tag_index, tag) in entity.tags.iter().enumerate() {
                if tag.trim().is_empty() {
                    errors.push(
                        SceneError::new(error_code::ENTITY, "entity tags must not be empty")
                            .with_path(format!("entities.{id}.tags[{tag_index}]")),
                    );
                }
            }

            validate_vec3(
                &entity.transform.translation,
                true,
                false,
                &format!("entities.{id}.transform.translation"),
                &mut errors,
            );
            validate_vec3(
                &entity.transform.rotation_euler_deg,
                true,
                false,
                &format!("entities.{id}.transform.rotation_euler_deg"),
                &mut errors,
            );
            validate_vec3(
                &entity.transform.scale,
                true,
                false,
                &format!("entities.{id}.transform.scale"),
                &mut errors,
            );
            if entity
                .transform
                .scale
                .iter()
                .any(|component| component.is_finite() && *component == 0.0)
            {
                errors.push(
                    SceneError::new(
                        error_code::VALUE,
                        "transform.scale components must be non-zero",
                    )
                    .with_path(format!("entities.{id}.transform.scale")),
                );
            }

            if let Some(motion) = &entity.motion {
                let path = format!("entities.{id}.motion");
                validate_vec3(
                    &motion.spin_deg_per_s,
                    true,
                    false,
                    &format!("{path}.spin_deg_per_s"),
                    &mut errors,
                );
                for (index, speed) in motion.spin_deg_per_s.iter().enumerate() {
                    if speed.is_finite() && speed.abs() > MOTION_MAX_ANGULAR_SPEED_DEG_PER_S {
                        errors.push(
                            SceneError::new(
                                error_code::VALUE,
                                format!(
                                    "motion.spin_deg_per_s component must be within ±{MOTION_MAX_ANGULAR_SPEED_DEG_PER_S} deg/s"
                                ),
                            )
                            .with_path(format!("{path}.spin_deg_per_s[{index}]")),
                        );
                    }
                }
                if let Some(orbit) = &motion.orbit {
                    validate_vec3(
                        &orbit.center,
                        true,
                        false,
                        &format!("{path}.orbit.center"),
                        &mut errors,
                    );
                    if !orbit.speed_deg_per_s.is_finite()
                        || orbit.speed_deg_per_s.abs() > MOTION_MAX_ANGULAR_SPEED_DEG_PER_S
                    {
                        errors.push(
                            SceneError::new(
                                error_code::VALUE,
                                format!(
                                    "motion.orbit.speed_deg_per_s must be finite and within ±{MOTION_MAX_ANGULAR_SPEED_DEG_PER_S} deg/s"
                                ),
                            )
                            .with_path(format!("{path}.orbit.speed_deg_per_s")),
                        );
                    }
                }
            }

            if let Some(camera) = &entity.camera {
                let path = format!("entities.{id}.camera");
                if !camera.fov_deg.is_finite() || camera.fov_deg <= 0.0 || camera.fov_deg >= 180.0 {
                    errors.push(
                        SceneError::new(
                            error_code::CAMERA,
                            format!(
                                "camera.fov_deg must be finite and in (0, 180), got {}",
                                camera.fov_deg
                            ),
                        )
                        .with_path(format!("{path}.fov_deg")),
                    );
                }
                if !camera.near.is_finite() || camera.near <= 0.0 {
                    errors.push(
                        SceneError::new(error_code::CAMERA, "camera.near must be finite and > 0")
                            .with_path(format!("{path}.near")),
                    );
                }
                if !camera.far.is_finite() || camera.far <= camera.near {
                    errors.push(
                        SceneError::new(error_code::CAMERA, "camera.far must be finite and > near")
                            .with_path(format!("{path}.far")),
                    );
                }
                if let Some(aspect) = camera.aspect {
                    if !aspect.is_finite() || aspect <= 0.0 {
                        errors.push(
                            SceneError::new(
                                error_code::CAMERA,
                                "camera.aspect must be finite and > 0",
                            )
                            .with_path(format!("{path}.aspect")),
                        );
                    }
                }
            }

            if let Some(light) = &entity.light {
                let path = format!("entities.{id}.light");
                let (color, intensity) = match light {
                    Light::Directional { color, intensity } => (color, intensity),
                    Light::Point {
                        color,
                        intensity,
                        range: _,
                    } => (color, intensity),
                };
                validate_vec3(color, false, true, &format!("{path}.color"), &mut errors);
                if !intensity.is_finite() || *intensity < 0.0 {
                    errors.push(
                        SceneError::new(
                            error_code::LIGHT,
                            "light.intensity must be finite and >= 0",
                        )
                        .with_path(format!("{path}.intensity")),
                    );
                }
                if let Light::Point { range, .. } = light {
                    if let Some(range) = range {
                        if !range.is_finite() || *range <= 0.0 {
                            errors.push(
                                SceneError::new(
                                    error_code::LIGHT,
                                    "point light range must be finite and > 0",
                                )
                                .with_path(format!("{path}.range")),
                            );
                        }
                    }
                }
            }

            if let Some(mesh) = &entity.mesh {
                if !self.materials.contains_key(&mesh.material) {
                    errors.push(
                        SceneError::new(
                            error_code::MATERIAL_REF,
                            format!(
                                "entity '{id}' references unknown material '{}'",
                                mesh.material
                            ),
                        )
                        .with_path(format!("entities.{id}.mesh.material"))
                        .with_hint(format!(
                            "add materials.{} or point mesh.material at an existing material",
                            mesh.material
                        )),
                    );
                }
            }

            if let Some(model) = &entity.model {
                let path = format!("entities.{id}.model");
                if !is_valid_model_path(&model.path) {
                    errors.push(
                        SceneError::new(
                            error_code::ASSET,
                            format!(
                                "entity '{id}' has invalid model.path '{}': expected a project-relative asset path under assets/ ending in .glb or .gltf",
                                model.path
                            ),
                        )
                        .with_path(format!("{path}.path"))
                        .with_hint(
                            "use a path like assets/models/nx/name.glb: forward slashes only, no leading slash, no ':' or '..' segments, no empty segments, at most 240 bytes, and a .glb/.gltf extension",
                        ),
                    );
                }
                if let Some(material) = &model.material {
                    if !self.materials.contains_key(material) {
                        errors.push(
                            SceneError::new(
                                error_code::MATERIAL_REF,
                                format!(
                                    "entity '{id}' model references unknown material '{material}'"
                                ),
                            )
                            .with_path(format!("{path}.material"))
                            .with_hint(format!(
                                "add materials.{material} or point model.material at an existing material"
                            )),
                        );
                    }
                }
            }

            if let Some(animator) = &entity.animator {
                let path = format!("entities.{id}.animator");
                if !self.animations.contains_key(&animator.clip) {
                    errors.push(
                        SceneError::new(
                            error_code::ANIMATION,
                            format!(
                                "entity '{id}' animator references unknown animation clip '{}'",
                                animator.clip
                            ),
                        )
                        .with_path(format!("{path}.clip"))
                        .with_hint("add animations.<clip> or point animator.clip at an existing clip"),
                    );
                }
                if !animator.speed.is_finite()
                    || animator.speed < ANIMATION_MIN_SPEED
                    || animator.speed > ANIMATION_MAX_SPEED
                {
                    errors.push(
                        SceneError::new(
                            error_code::ANIMATION,
                            format!(
                                "animator.speed must be finite and in {ANIMATION_MIN_SPEED}..={ANIMATION_MAX_SPEED}, got {}",
                                animator.speed
                            ),
                        )
                        .with_path(format!("{path}.speed")),
                    );
                }
            }
        }

        for (clip_id, clip) in &self.animations {
            let path = format!("animations.{clip_id}");
            if !is_valid_id(clip_id) {
                errors.push(
                    SceneError::new(
                        error_code::ANIMATION,
                        format!(
                            "invalid animation id '{clip_id}': ids must match [A-Za-z_][A-Za-z0-9_-]{{0,63}}"
                        ),
                    )
                    .with_path(path.clone()),
                );
            }
            let duration_ok = clip.duration_s.is_finite()
                && (ANIMATION_MIN_DURATION_S..=ANIMATION_MAX_DURATION_S).contains(&clip.duration_s);
            if !duration_ok {
                errors.push(
                    SceneError::new(
                        error_code::ANIMATION,
                        format!(
                            "animation duration_s must be finite and in {ANIMATION_MIN_DURATION_S}..={ANIMATION_MAX_DURATION_S}, got {}",
                            clip.duration_s
                        ),
                    )
                    .with_path(format!("{path}.duration_s")),
                );
            }
            let mut seen_tracks: Vec<(&str, AnimProperty)> = Vec::new();
            for (track_index, track) in clip.tracks.iter().enumerate() {
                let track_path = format!("{path}.tracks[{track_index}]");
                if !self.entities.contains_key(&track.target) {
                    errors.push(
                        SceneError::new(
                            error_code::ANIMATION,
                            format!(
                                "animation '{clip_id}' track references unknown entity '{}'",
                                track.target
                            ),
                        )
                        .with_path(format!("{track_path}.target")),
                    );
                }
                if seen_tracks
                    .iter()
                    .any(|(target, property)| *target == track.target && *property == track.property)
                {
                    errors.push(
                        SceneError::new(
                            error_code::ANIMATION,
                            format!(
                                "animation '{clip_id}' has duplicate track for '{}' / {}",
                                track.target,
                                anim_property_name(track.property)
                            ),
                        )
                        .with_path(track_path.clone()),
                    );
                } else {
                    seen_tracks.push((track.target.as_str(), track.property));
                }
                if track.keys.is_empty() {
                    errors.push(
                        SceneError::new(
                            error_code::ANIMATION,
                            format!(
                                "animation '{clip_id}' track for '{}' must have at least one key",
                                track.target
                            ),
                        )
                        .with_path(format!("{track_path}.keys")),
                    );
                    continue;
                }
                let mut previous_at: Option<f32> = None;
                for (key_index, key) in track.keys.iter().enumerate() {
                    let key_path = format!("{track_path}.keys[{key_index}]");
                    let at_ok = key.at.is_finite() && key.at >= 0.0 && key.at <= clip.duration_s;
                    if !at_ok {
                        errors.push(
                            SceneError::new(
                                error_code::ANIMATION,
                                format!(
                                    "key.at must be finite and in 0..=duration_s ({}), got {}",
                                    clip.duration_s, key.at
                                ),
                            )
                            .with_path(format!("{key_path}.at")),
                        );
                    }
                    if let Some(previous) = previous_at {
                        if key.at.is_finite() && key.at <= previous {
                            errors.push(
                                SceneError::new(
                                    error_code::ANIMATION,
                                    format!(
                                        "key.at must be strictly increasing (previous key at {previous}, got {})",
                                        key.at
                                    ),
                                )
                                .with_path(format!("{key_path}.at")),
                            );
                        }
                    }
                    previous_at = Some(key.at);
                    for (component_index, component) in key.value.iter().enumerate() {
                        if !component.is_finite() {
                            errors.push(
                                SceneError::new(
                                    error_code::ANIMATION,
                                    "key.value components must be finite",
                                )
                                .with_path(format!("{key_path}.value[{component_index}]")),
                            );
                        }
                    }
                }
            }
        }

        for (channel_id, channel) in &self.telemetry {
            let path = format!("telemetry.{channel_id}");
            if let Some(unit) = &channel.unit {
                if unit.len() > MAX_TELEMETRY_UNIT_BYTES {
                    errors.push(
                        SceneError::new(
                            error_code::TELEMETRY,
                            format!(
                                "telemetry unit must be at most {MAX_TELEMETRY_UNIT_BYTES} bytes, got {}",
                                unit.len()
                            ),
                        )
                        .with_path(format!("{path}.unit")),
                    );
                }
            }
            if channel.samples.is_empty() {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        format!("telemetry channel '{channel_id}' must have at least one sample"),
                    )
                    .with_path(format!("{path}.samples")),
                );
            } else if channel.samples.len() > MAX_TELEMETRY_SAMPLES {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        format!(
                            "telemetry channel '{channel_id}' must have at most {MAX_TELEMETRY_SAMPLES} samples, got {}",
                            channel.samples.len()
                        ),
                    )
                    .with_path(format!("{path}.samples")),
                );
            }
            let mut previous_t: Option<f32> = None;
            for (sample_index, sample) in channel.samples.iter().enumerate() {
                let sample_path = format!("{path}.samples[{sample_index}]");
                if !sample.t.is_finite() || sample.t < 0.0 {
                    errors.push(
                        SceneError::new(
                            error_code::TELEMETRY,
                            format!(
                                "telemetry sample t must be finite and >= 0, got {}",
                                sample.t
                            ),
                        )
                        .with_path(format!("{sample_path}.t")),
                    );
                }
                if let Some(previous) = previous_t {
                    if sample.t.is_finite() && sample.t <= previous {
                        errors.push(
                            SceneError::new(
                                error_code::TELEMETRY,
                                format!(
                                    "telemetry sample t must be strictly increasing (previous sample at {previous}, got {})",
                                    sample.t
                                ),
                            )
                            .with_path(format!("{sample_path}.t")),
                        );
                    }
                }
                previous_t = Some(sample.t);
                if !sample.v.is_finite() {
                    errors.push(
                        SceneError::new(
                            error_code::TELEMETRY,
                            "telemetry sample v must be finite",
                        )
                        .with_path(format!("{sample_path}.v")),
                    );
                }
            }
        }

        for (binding_id, binding) in &self.bindings {
            let path = format!("bindings.{binding_id}");
            if !self.telemetry.contains_key(&binding.channel) {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        format!(
                            "binding '{binding_id}' references unknown telemetry channel '{}'",
                            binding.channel
                        ),
                    )
                    .with_path(format!("{path}.channel"))
                    .with_hint(format!(
                        "add telemetry.{} or point bindings.{binding_id}.channel at an existing channel",
                        binding.channel
                    )),
                );
            }
            if !self.materials.contains_key(&binding.material) {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        format!(
                            "binding '{binding_id}' references unknown material '{}'",
                            binding.material
                        ),
                    )
                    .with_path(format!("{path}.material"))
                    .with_hint(format!(
                        "add materials.{} or point bindings.{binding_id}.material at an existing material",
                        binding.material
                    )),
                );
            }
            if !binding.input[0].is_finite()
                || !binding.input[1].is_finite()
                || binding.input[0] >= binding.input[1]
            {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        format!(
                            "binding input must be [min, max] with finite values and min < max, got [{}, {}]",
                            binding.input[0], binding.input[1]
                        ),
                    )
                    .with_path(format!("{path}.input")),
                );
            }
            let arity = binding.target.arity();
            for (field, values) in [("from", &binding.from), ("to", &binding.to)] {
                let field_path = format!("{path}.{field}");
                if values.len() != arity {
                    errors.push(
                        SceneError::new(
                            error_code::TELEMETRY,
                            format!(
                                "{field} must have {arity} component(s) for target {}, got {}",
                                binding.target.as_str(),
                                values.len()
                            ),
                        )
                        .with_path(field_path),
                    );
                    continue;
                }
                for (component_index, value) in values.iter().enumerate() {
                    let valid = value.is_finite()
                        && match binding.target {
                            TelemetryTarget::MaterialBaseColor => (0.0..=1.0).contains(value),
                            TelemetryTarget::MaterialEmissive => *value >= 0.0,
                            TelemetryTarget::MaterialMetallic => (0.0..=1.0).contains(value),
                            TelemetryTarget::MaterialRoughness => {
                                *value > 0.0 && *value <= 1.0
                            }
                        };
                    if !valid {
                        let range = match binding.target {
                            TelemetryTarget::MaterialBaseColor => {
                                "finite and in [0, 1] (base_color range)"
                            }
                            TelemetryTarget::MaterialEmissive => {
                                "finite and >= 0 (emissive range)"
                            }
                            TelemetryTarget::MaterialMetallic => {
                                "finite and in [0, 1] (metallic range)"
                            }
                            TelemetryTarget::MaterialRoughness => {
                                "finite and in (0, 1] (roughness range)"
                            }
                        };
                        errors.push(
                            SceneError::new(
                                error_code::TELEMETRY,
                                format!(
                                    "{field}[{component_index}] must be {range}, got {value}"
                                ),
                            )
                            .with_path(field_path.clone()),
                        );
                    }
                }
            }
        }

        for (overlay_id, overlay) in &self.overlays {
            let path = format!("overlays.{overlay_id}");
            if !is_valid_id(overlay_id) {
                errors.push(
                    SceneError::new(
                        error_code::ID,
                        format!("invalid overlay id '{overlay_id}'"),
                    )
                    .with_path(path.clone()),
                );
            }
            if !self.telemetry.contains_key(&overlay.channel) {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        format!(
                            "overlay '{overlay_id}' references unknown telemetry channel '{}'",
                            overlay.channel
                        ),
                    )
                    .with_path(format!("{path}.channel"))
                    .with_hint(format!(
                        "add telemetry.{} or point overlays.{overlay_id}.channel at an existing channel",
                        overlay.channel
                    )),
                );
            }
            if !overlay.format.contains("{value") {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        format!(
                            "overlay '{overlay_id}' format must contain a {{value}} or {{value:.N}} placeholder"
                        ),
                    )
                    .with_path(format!("{path}.format")),
                );
            }
            if !overlay.world_height.is_finite()
                || overlay.world_height <= 0.0
                || overlay.world_height > 10.0
            {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        "overlay world_height must be finite and in (0, 10]",
                    )
                    .with_path(format!("{path}.world_height")),
                );
            }
            if overlay.position.iter().any(|value| !value.is_finite()) {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        "overlay position components must be finite",
                    )
                    .with_path(format!("{path}.position")),
                );
            }
            if overlay
                .rotation_euler_deg
                .iter()
                .any(|value| !value.is_finite())
            {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        "overlay rotation_euler_deg components must be finite",
                    )
                    .with_path(format!("{path}.rotation_euler_deg")),
                );
            }
            if overlay
                .color
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0 || *value > 1.0)
            {
                errors.push(
                    SceneError::new(
                        error_code::TELEMETRY,
                        "overlay color components must be finite and in [0, 1]",
                    )
                    .with_path(format!("{path}.color")),
                );
            }
            if let Some(color) = overlay.alert_color {
                if color
                    .iter()
                    .any(|value| !value.is_finite() || *value < 0.0 || *value > 1.0)
                {
                    errors.push(
                        SceneError::new(
                            error_code::TELEMETRY,
                            "overlay alert_color components must be finite and in [0, 1]",
                        )
                        .with_path(format!("{path}.alert_color")),
                    );
                }
            }
            if let Some(value) = overlay.alert_above {
                if !value.is_finite() {
                    errors.push(
                        SceneError::new(
                            error_code::TELEMETRY,
                            "overlay alert_above must be finite",
                        )
                        .with_path(format!("{path}.alert_above")),
                    );
                }
            }
            if let Some(erase) = overlay.erase {
                if erase
                    .iter()
                    .any(|value| !value.is_finite() || *value <= 0.0)
                {
                    errors.push(
                        SceneError::new(
                            error_code::TELEMETRY,
                            "overlay erase must be two positive finite widths [width, height]",
                        )
                        .with_path(format!("{path}.erase")),
                    );
                }
            }
            if let Some(background) = overlay.background {
                if background
                    .iter()
                    .any(|value| !value.is_finite() || *value < 0.0 || *value > 1.0)
                {
                    errors.push(
                        SceneError::new(
                            error_code::TELEMETRY,
                            "overlay background components must be finite and in [0, 1]",
                        )
                        .with_path(format!("{path}.background")),
                    );
                }
            }
        }

        for (material_id, material) in &self.materials {
            if !is_valid_id(material_id) {
                errors.push(
                    SceneError::new(
                        error_code::ID,
                        format!("invalid material id '{material_id}'"),
                    )
                    .with_path(format!("materials.{material_id}")),
                );
            }
            let path = format!("materials.{material_id}");
            for (index, component) in material.base_color.iter().enumerate() {
                if !component.is_finite() || *component < 0.0 || *component > 1.0 {
                    errors.push(
                        SceneError::new(
                            error_code::MATERIAL,
                            "base_color components must be finite and in [0, 1]",
                        )
                        .with_path(format!("{path}.base_color[{index}]")),
                    );
                }
            }
            if !material.metallic.is_finite() || material.metallic < 0.0 || material.metallic > 1.0
            {
                errors.push(
                    SceneError::new(
                        error_code::MATERIAL,
                        "metallic must be finite and in [0, 1]",
                    )
                    .with_path(format!("{path}.metallic")),
                );
            }
            if !material.roughness.is_finite() || material.roughness <= 0.0 || material.roughness > 1.0
            {
                errors.push(
                    SceneError::new(
                        error_code::MATERIAL,
                        "roughness must be finite and in (0, 1]",
                    )
                    .with_path(format!("{path}.roughness")),
                );
            }
            validate_vec3(
                &material.emissive,
                false,
                true,
                &format!("{path}.emissive"),
                &mut errors,
            );
            if let Some(pattern) = &material.pattern {
                for (name, color) in [
                    ("color_a", &pattern.color_a),
                    ("color_b", &pattern.color_b),
                ] {
                    for (index, component) in color.iter().enumerate() {
                        if !component.is_finite() || *component < 0.0 || *component > 1.0 {
                            errors.push(
                                SceneError::new(
                                    error_code::MATERIAL,
                                    format!(
                                        "pattern.{name} components must be finite and in [0, 1]"
                                    ),
                                )
                                .with_path(format!("{path}.pattern.{name}[{index}]")),
                            );
                        }
                    }
                }
                if !(2..=64).contains(&pattern.scale) {
                    errors.push(
                        SceneError::new(
                            error_code::MATERIAL,
                            format!(
                                "pattern.scale must be in 2..=64, got {}",
                                pattern.scale
                            ),
                        )
                        .with_path(format!("{path}.pattern.scale")),
                    );
                }
            }
            for (field, texture_path) in [
                ("base_color_texture", &material.base_color_texture),
                (
                    "metallic_roughness_texture",
                    &material.metallic_roughness_texture,
                ),
                ("normal_texture", &material.normal_texture),
                ("occlusion_texture", &material.occlusion_texture),
                ("emissive_texture", &material.emissive_texture),
            ] {
                if let Some(texture_path) = texture_path {
                    if !is_valid_texture_path(texture_path) {
                        errors.push(
                            SceneError::new(
                                error_code::ASSET,
                                format!(
                                    "material '{material_id}' has invalid {field} '{texture_path}': expected a project-relative asset path under assets/ ending in .png, .jpg or .jpeg"
                                ),
                            )
                            .with_path(format!("{path}.{field}"))
                            .with_hint(
                                "use a path like assets/textures/nx/name.png: forward slashes only, no leading slash, no ':' or '..' segments, no empty segments, at most 240 bytes, and a .png/.jpg/.jpeg extension",
                            ),
                        );
                    }
                }
            }
            if material.pattern.is_some() && material.base_color_texture.is_some() {
                errors.push(
                    SceneError::new(
                        error_code::MATERIAL,
                        format!(
                            "material '{material_id}' sets both pattern and base_color_texture; they are mutually exclusive because both fill the base-colour texture slot"
                        ),
                    )
                    .with_path(format!("{path}.base_color_texture"))
                    .with_hint(
                        "remove either `pattern` or `base_color_texture`; set one of them to null to clear it",
                    ),
                );
            }
        }

        errors
    }

    /// Resolves the camera used for rendering.
    ///
    /// If `settings.active_camera` is set it must name an entity with a camera
    /// component (validated elsewhere). Otherwise the first camera entity (by
    /// id order) whose `camera.active` flag is set is used.
    pub fn active_camera(&self) -> Option<(&str, &Entity)> {
        if let Some(active) = &self.settings.active_camera {
            return self
                .entities
                .get(active)
                .filter(|entity| entity.camera.is_some())
                .map(|entity| (active.as_str(), entity));
        }
        self.entities
            .iter()
            .find(|(_, entity)| {
                entity
                    .camera
                    .as_ref()
                    .map(|camera| camera.active)
                    .unwrap_or(false)
            })
            .map(|(id, entity)| (id.as_str(), entity))
    }

    /// Runtime preview settings, or the defaults (8 fps, 2 s, loop) when the
    /// scene has no `runtime` block. This does not validate the values; call
    /// [`Scene::validate`] first for untrusted input.
    pub fn runtime_settings(&self) -> RuntimeSettings {
        self.runtime.clone().unwrap_or_default()
    }

    /// Preview sample times (`k / fps`, `k = 0..frame_count`) from the scene's
    /// runtime block (or defaults). At `t = 0` the authored scene is unchanged.
    pub fn preview_times(&self) -> Vec<f32> {
        self.runtime_settings().sample_times()
    }

    /// True when at least one entity carries a `motion` block.
    pub fn has_motion(&self) -> bool {
        self.entities.values().any(|entity| entity.motion.is_some())
    }

    /// True when at least one entity is bound to an animation clip via
    /// `animator`.
    pub fn has_animation(&self) -> bool {
        self.entities.values().any(|entity| entity.animator.is_some())
    }

    /// True when the scene carries telemetry data (RFC-0012): at least one
    /// channel or one material binding.
    pub fn has_telemetry(&self) -> bool {
        !self.telemetry.is_empty() || !self.bindings.is_empty()
    }

    /// True when a runtime preview is meaningful: a `runtime` block exists, or
    /// some entity has `motion`, or some entity has an `animator`, or the scene
    /// has telemetry channels/bindings.
    pub fn supports_runtime_preview(&self) -> bool {
        self.runtime.is_some()
            || self.has_motion()
            || self.has_animation()
            || self.has_telemetry()
    }

    /// Telemetry-driven material updates at preview time `time_s` (RFC-0012).
    ///
    /// Returns `(material_id, target, values)` for every binding whose channel
    /// and material exist, in binding-id (`BTreeMap`) order. Mapping is
    /// `k = clamp((v - input[0]) / (input[1] - input[0]), 0, 1)` and
    /// `value = from + (to - from) * k` component-wise. Entries are emitted in
    /// order, so when applied in order **later bindings for the same
    /// material + property win**. Bindings on an unvalidated scene whose
    /// channel/material is missing, whose `from`/`to` arity does not match the
    /// target or whose `input` is not `min < max` are skipped defensively.
    pub fn telemetry_material_updates_at(
        &self,
        time_s: f32,
    ) -> Vec<(String, TelemetryTarget, Vec<f32>)> {
        let mut updates = Vec::new();
        for binding in self.bindings.values() {
            let Some(channel) = self.telemetry.get(&binding.channel) else {
                continue;
            };
            let Some(value) = channel.value_at(time_s) else {
                continue;
            };
            if !value.is_finite() || !self.materials.contains_key(&binding.material) {
                continue;
            }
            let arity = binding.target.arity();
            if binding.from.len() != arity || binding.to.len() != arity {
                continue;
            }
            let [input_min, input_max] = binding.input;
            if !input_min.is_finite() || !input_max.is_finite() || input_min >= input_max {
                continue;
            }
            let k = ((value - input_min) / (input_max - input_min)).clamp(0.0, 1.0);
            let values = binding
                .from
                .iter()
                .zip(binding.to.iter())
                .map(|(from, to)| from + (to - from) * k)
                .collect();
            updates.push((binding.material.clone(), binding.target, values));
        }
        updates
    }

    /// Transform of entity `id` at `time_s` seconds of preview time, with its
    /// `motion` applied on top of the authored transform, then its `animator`
    /// clip (if any) replacing the channels it tracks. Returns `None` for an
    /// unknown id.
    ///
    /// Without an `animator`, `time_s == 0` returns the authored transform
    /// unchanged. With an `animator`, `time_s == 0` is the clip evaluated at
    /// its first key(s), which may differ from the authored transform (static
    /// renders still draw the authored values). Unknown motion/animation values
    /// should have been rejected by [`Scene::validate`].
    pub fn entity_transform_at(&self, id: &str, time_s: f32) -> Option<Transform> {
        let entity = self.entities.get(id)?;
        let mut transform = match &entity.motion {
            Some(motion) => motion.transform_at(&entity.transform, time_s),
            None => entity.transform.clone(),
        };
        if let Some(animator) = &entity.animator {
            if let Some(clip) = self.animations.get(&animator.clip) {
                transform = clip.transform_at(&transform, animator, time_s);
            }
        }
        Some(transform)
    }

    /// Computes a semantic, deterministic diff between two scenes.
    pub fn diff(&self, other: &Scene) -> SceneDiff {
        let mut diff = SceneDiff::default();
        diff.revision_before = self.revision;
        diff.revision_after = other.revision;
        diff.version_changed = self.version != other.version;
        diff.settings_changed = self.settings != other.settings;
        diff.runtime_changed = self.runtime != other.runtime;
        diff.animations_changed = self.animations != other.animations;
        diff.telemetry_changed = self.telemetry != other.telemetry;
        diff.bindings_changed = self.bindings != other.bindings;
        diff.shots_changed = self.shots != other.shots;

        for id in self.entities.keys() {
            match other.entities.get(id) {
                None => diff.removed_entities.push(id.clone()),
                Some(entity) if entity != &self.entities[id] => {
                    diff.changed_entities.push(id.clone())
                }
                _ => {}
            }
        }
        for id in other.entities.keys() {
            if !self.entities.contains_key(id) {
                diff.added_entities.push(id.clone());
            }
        }

        for id in self.materials.keys() {
            match other.materials.get(id) {
                None => diff.removed_materials.push(id.clone()),
                Some(material) if material != &self.materials[id] => {
                    diff.changed_materials.push(id.clone())
                }
                _ => {}
            }
        }
        for id in other.materials.keys() {
            if !self.materials.contains_key(id) {
                diff.added_materials.push(id.clone());
            }
        }

        diff
    }
}

fn validate_vec3(
    values: &[f32; 3],
    allow_any_finite: bool,
    must_be_non_negative: bool,
    path: &str,
    errors: &mut Vec<SceneError>,
) {
    for (index, value) in values.iter().enumerate() {
        let valid = value.is_finite()
            && if allow_any_finite {
                true
            } else if must_be_non_negative {
                *value >= 0.0
            } else {
                *value >= 0.0
            };
        if !valid {
            let message = if must_be_non_negative {
                "value must be finite and non-negative"
            } else {
                "value must be finite"
            };
            errors.push(
                SceneError::new(error_code::VALUE, message)
                    .with_path(format!("{path}[{index}]")),
            );
        }
    }
}

/// Validates stable ids: `[A-Za-z_][A-Za-z0-9_-]{0,63}`.
///
/// Dots are deliberately forbidden so dot-separated command paths stay
/// unambiguous.
pub fn is_valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    if id.len() > 64 {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Validates a project-relative glTF/GLB asset path for `entity.model.path`
/// (RFC-0009):
///
/// * non-empty and at most [`MAX_MODEL_PATH_BYTES`] bytes;
/// * forward slashes only: no backslash, no `:` (so no drive prefix), no
///   leading slash;
/// * starts with `assets/` and has no empty, `.` or `..` path segments;
/// * ends with `.glb` or `.gltf`, case-insensitive.
///
/// File existence and parsing are checked by the renderer at load time, not
/// here.
pub fn is_valid_model_path(path: &str) -> bool {
    if path.is_empty() || path.len() > MAX_MODEL_PATH_BYTES {
        return false;
    }
    if path.contains('\\') || path.contains(':') || path.starts_with('/') {
        return false;
    }
    if !path.starts_with("assets/") {
        return false;
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".glb") || lower.ends_with(".gltf")
}

/// Validates a project-relative image asset path for a material texture field
/// (RFC-0011):
///
/// * non-empty and at most [`MAX_TEXTURE_PATH_BYTES`] bytes;
/// * forward slashes only: no backslash, no `:` (so no drive prefix), no
///   leading slash;
/// * starts with `assets/` and has no empty, `.` or `..` path segments;
/// * ends with `.png`, `.jpg` or `.jpeg`, case-insensitive.
///
/// File existence and decodability are checked by the renderer before
/// building the app, not here.
pub fn is_valid_texture_path(path: &str) -> bool {
    if path.is_empty() || path.len() > MAX_TEXTURE_PATH_BYTES {
        return false;
    }
    if path.contains('\\') || path.contains(':') || path.starts_with('/') {
        return false;
    }
    if !path.starts_with("assets/") {
        return false;
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg")
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RenderSettings {
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default = "default_clear_color")]
    pub clear_color: [f32; 3],
    /// Entity id of the camera to render from. When absent, the first active
    /// camera entity is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_camera: Option<String>,
    /// Optional HDR + bloom post-process for bright emissive surfaces (HUDs,
    /// windows, signal lamps). Default false; old scenes render unchanged.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bloom: bool,
    /// Opt-in cinematic/photo stack: deferred screen-space reflections, SSAO,
    /// procedural image-based lighting, volumetric fog, FXAA and the HDR/Bloom
    /// path. Default false; old scenes keep the forward/Linear path.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cinematic: bool,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            width: default_width(),
            height: default_height(),
                clear_color: default_clear_color(),
                active_camera: None,
                bloom: false,
                cinematic: false,
            }
        }
    }

/// Runtime preview configuration (baked frames sampled at `fps` for
/// `duration_s` seconds, looping when `loop` is true).
///
/// This is a preview/sampling contract, not a fixed-step game simulation:
/// time values are `t = k / fps` for `k = 0..frame_count`, where
/// `frame_count = ceil(duration_s * fps)` clamped to at least 2. At `t = 0`
/// the scene is identical to its static authored state.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RuntimeSettings {
    /// Frames sampled per second of preview time, in `1..=RUNTIME_MAX_FPS`.
    #[serde(default = "default_runtime_fps")]
    pub fps: u32,
    /// Preview length in seconds, in `RUNTIME_MIN_DURATION_S..=RUNTIME_MAX_DURATION_S`.
    #[serde(default = "default_runtime_duration_s")]
    pub duration_s: f32,
    /// Whether preview playback should loop.
    #[serde(default = "default_true", rename = "loop")]
    pub looping: bool,
}

impl Default for RuntimeSettings {
    fn default() -> Self {
        Self {
            fps: default_runtime_fps(),
            duration_s: default_runtime_duration_s(),
            looping: true,
        }
    }
}

impl RuntimeSettings {
    /// Number of frames sampled for this preview: `ceil(duration_s * fps)`,
    /// clamped to at least 2. (Bounds are validated separately.)
    pub fn frame_count(&self) -> u32 {
        let frames = (self.duration_s.max(0.0) * self.fps as f32).ceil() as u32;
        frames.max(2)
    }

    /// Sample times in seconds: `k / fps` for `k = 0..frame_count`.
    pub fn sample_times(&self) -> Vec<f32> {
        let fps = self.fps.max(1) as f32;
        (0..self.frame_count())
            .map(|k| k as f32 / fps)
            .collect()
    }
}

/// Deterministic motion applied on top of an entity's authored transform.
///
/// * `spin_deg_per_s` adds `spin * t` to `transform.rotation_euler_deg`
///   (same YXZ Euler convention as the renderer).
/// * `orbit` rotates the entity's authored XZ position around `orbit.center`
///   by `orbit.speed_deg_per_s * t` degrees (Y is unchanged).
///
/// At `t = 0` both terms are zero, so `entity_transform_at(id, 0.0)` is
/// exactly the authored transform.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    /// Added angular velocity in degrees per second, per Euler axis (X, Y, Z).
    #[serde(default, skip_serializing_if = "is_zero_vec")]
    pub spin_deg_per_s: [f32; 3],
    /// Optional circular orbit in the world XZ plane around a center.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orbit: Option<Orbit>,
}

/// Circular orbit around a vertical (Y) axis through `center` in world XZ.
///
/// The radius is implicit: the distance between the entity's authored
/// translation and `center` in the XZ plane. At `t = 0` the entity is at its
/// authored position; with positive `speed_deg_per_s`, a point on +X moves
/// toward +Z as time grows (for +90°, +X maps to +Z).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Orbit {
    /// World-space XZ center (Y is used only for its value; the orbit keeps the
    /// entity's authored Y).
    #[serde(default)]
    pub center: [f32; 3],
    /// Angular speed around the world Y axis, in degrees per second; default 30.
    #[serde(default = "default_orbit_speed")]
    pub speed_deg_per_s: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0, 0.0],
            speed_deg_per_s: default_orbit_speed(),
        }
    }
}

impl Motion {
    /// Evaluate this motion on `base` at `time_s` seconds. At `time_s == 0`
    /// the authored transform is returned unchanged.
    pub fn transform_at(&self, base: &Transform, time_s: f32) -> Transform {
        let mut out = base.clone();
        for (index, axis) in self.spin_deg_per_s.iter().enumerate() {
            out.rotation_euler_deg[index] += axis * time_s;
        }
        if let Some(orbit) = &self.orbit {
            let [x, y, z] = base.translation;
            let [cx, _cy, cz] = orbit.center;
            let angle = orbit.speed_deg_per_s.to_radians() * time_s;
            let (sin, cos) = angle.sin_cos();
            let dx = x - cx;
            let dz = z - cz;
            out.translation = [cx + dx * cos - dz * sin, y, cz + dx * sin + dz * cos];
        }
        out
    }
}

/// Property animation clip: keyframed transform channels for one or more
/// entities, evaluated deterministically at preview time.
///
/// Keys are absolute channel values in the same units as `Transform`
/// (translation in world units, rotation in YXZ Euler degrees, scale as a
/// multiplier). Each key's `easing` applies to the segment from that key to the
/// next key: `linear` (default), `step` (hold this key until the next), or
/// `smooth` (smoothstep `3u² - 2u³`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AnimationClip {
    /// Clip length in seconds, in `ANIMATION_MIN_DURATION_S..=ANIMATION_MAX_DURATION_S`.
    pub duration_s: f32,
    /// Clip-level loop preference (default true). Effective looping is
    /// `clip.loop && animator.loop`.
    #[serde(default = "default_true", rename = "loop")]
    pub looping: bool,
    #[serde(default)]
    pub tracks: Vec<AnimationTrack>,
}

/// One animated channel of one entity.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AnimationTrack {
    /// Existing entity id.
    pub target: String,
    pub property: AnimProperty,
    /// At least one key, strictly increasing `at`; the first must be >= 0 and
    /// the last <= clip.duration_s.
    pub keys: Vec<AnimKey>,
}

/// Transform channel targeted by an [`AnimationTrack`].
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum AnimProperty {
    #[serde(rename = "transform.translation")]
    Translation,
    #[serde(rename = "transform.rotation_euler_deg")]
    RotationEulerDeg,
    #[serde(rename = "transform.scale")]
    Scale,
}

/// One keyframe: absolute channel `value` at `at` seconds from the clip start.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AnimKey {
    #[serde(default)]
    pub at: f32,
    pub value: [f32; 3],
    /// Easing of the segment that starts at this key (irrelevant for the last key).
    #[serde(default, skip_serializing_if = "AnimEasing::is_linear")]
    pub easing: AnimEasing,
}

/// Interpolation mode for a keyframe segment.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AnimEasing {
    #[default]
    Linear,
    Step,
    Smooth,
}

impl AnimEasing {
    fn is_linear(&self) -> bool {
        matches!(self, AnimEasing::Linear)
    }
}

impl AnimProperty {
    /// JSON wire name, e.g. `transform.rotation_euler_deg`.
    pub const fn as_str(self) -> &'static str {
        match self {
            AnimProperty::Translation => "transform.translation",
            AnimProperty::RotationEulerDeg => "transform.rotation_euler_deg",
            AnimProperty::Scale => "transform.scale",
        }
    }
}

fn anim_property_name(property: AnimProperty) -> &'static str {
    property.as_str()
}

/// Per-entity animation playback binding.
///
/// An entity with an `animator` samples `animations[clip]` at preview time.
/// The clip's transform channels replace the same channels after `motion` has
/// been applied; untouched channels keep the motion/authored value.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Animator {
    /// Id of an existing `animations` clip.
    pub clip: String,
    /// Playback speed multiplier, in `0.01..=20.0` (default 1.0).
    #[serde(default = "default_animator_speed")]
    pub speed: f32,
    /// Per-entity loop preference (default true).
    #[serde(default = "default_true", rename = "loop")]
    pub looping: bool,
}

fn default_animator_speed() -> f32 {
    1.0
}

impl Default for Animator {
    fn default() -> Self {
        Self {
            clip: String::new(),
            speed: 1.0,
            looping: true,
        }
    }
}

/// Clip duration bounds in seconds.
pub const ANIMATION_MIN_DURATION_S: f32 = 0.1;
pub const ANIMATION_MAX_DURATION_S: f32 = 600.0;
/// Animator speed bounds.
pub const ANIMATION_MIN_SPEED: f32 = 0.01;
pub const ANIMATION_MAX_SPEED: f32 = 20.0;

impl AnimationTrack {
    /// Sample this track at clip-local time `t` (seconds, already wrapped or
    /// clamped by the caller). Before the first / after the last key the value
    /// is held; positions are interpolated with the starting key's easing.
    pub fn sample(&self, t: f32) -> [f32; 3] {
        let Some(first) = self.keys.first() else {
            return [0.0; 3];
        };
        if !t.is_finite() || t <= first.at {
            return first.value;
        }
        for pair in self.keys.windows(2) {
            let (from, to) = (&pair[0], &pair[1]);
            if t < to.at {
                let span = to.at - from.at;
                if span <= 0.0 {
                    return to.value;
                }
                let raw = ((t - from.at) / span).clamp(0.0, 1.0);
                let u = match from.easing {
                    AnimEasing::Linear => raw,
                    AnimEasing::Step => 0.0,
                    AnimEasing::Smooth => raw * raw * (3.0 - 2.0 * raw),
                };
                let mut out = [0.0; 3];
                for index in 0..3 {
                    out[index] = from.value[index] + (to.value[index] - from.value[index]) * u;
                }
                return out;
            }
        }
        self.keys.last().map(|key| key.value).unwrap_or([0.0; 3])
    }
}

impl AnimationClip {
    /// Map global preview time to clip-local time for `animator`.
    ///
    /// `t * speed` is wrapped modulo `duration_s` when both the clip and the
    /// animator loop; otherwise it is clamped to `duration_s`. Negative or
    /// non-finite times clamp to the clip start.
    pub fn local_time_at(&self, animator: &Animator, time_s: f32) -> f32 {
        let duration = self.duration_s.max(0.0);
        if duration <= 0.0 {
            return 0.0;
        }
        let scaled = time_s * animator.speed;
        if !scaled.is_finite() || scaled <= 0.0 {
            return 0.0;
        }
        if self.looping && animator.looping {
            scaled.rem_euclid(duration)
        } else {
            scaled.min(duration)
        }
    }

    /// Evaluate all tracks of this clip on `base` at `time_s` using `animator`.
    pub fn transform_at(&self, base: &Transform, animator: &Animator, time_s: f32) -> Transform {
        let local = self.local_time_at(animator, time_s);
        let mut out = base.clone();
        for track in &self.tracks {
            let value = track.sample(local);
            match track.property {
                AnimProperty::Translation => out.translation = value,
                AnimProperty::RotationEulerDeg => out.rotation_euler_deg = value,
                AnimProperty::Scale => out.scale = value,
            }
        }
        out
    }
}

/// One telemetry channel: a time-series of scalar values addressed by id from
/// [`TelemetryBinding`]s (RFC-0012).
///
/// `samples` must be non-empty (at most [`MAX_TELEMETRY_SAMPLES`]), with finite
/// `t >= 0` strictly increasing and finite `v`. Values clamp to the first/last
/// sample outside the sample span: `t` may start later than 0. At preview time
/// `t = 0` the channel clamps to its first value when the samples start later.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TelemetryChannel {
    /// Optional unit label such as `"C"` or `"bool"`, at most
    /// [`MAX_TELEMETRY_UNIT_BYTES`] bytes. Omitted when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// How values between two samples are interpolated (default `linear`,
    /// omitted from JSON while linear).
    #[serde(default, skip_serializing_if = "TelemetryInterpolation::is_linear")]
    pub interpolation: TelemetryInterpolation,
    /// At least one sample, strictly increasing `t`.
    pub samples: Vec<TelemetrySample>,
}

/// One telemetry sample: scalar value `v` at time `t` seconds.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TelemetrySample {
    /// Sample time in seconds: finite and `>= 0`; samples are strictly increasing.
    pub t: f32,
    /// Sample value: finite (arbitrary units, mapped by binding `input`).
    pub v: f32,
}

/// Interpolation between two telemetry samples.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TelemetryInterpolation {
    /// Linear interpolation between the surrounding samples.
    #[default]
    Linear,
    /// Hold the previous sample's value until the next sample time.
    Step,
}

impl TelemetryInterpolation {
    fn is_linear(&self) -> bool {
        matches!(self, TelemetryInterpolation::Linear)
    }
}

impl TelemetryChannel {
    /// Deterministic value of this channel at preview time `t`.
    ///
    /// * An empty channel (only possible on an unvalidated scene) -> `None`.
    /// * Before the first sample, or for a non-finite `t` -> first value.
    /// * After the last sample -> last value.
    /// * `linear`: linear interpolation inside the surrounding sample segment;
    ///   at an exact sample time the sample's value is returned.
    /// * `step`: the previous sample's value holds until the next sample time
    ///   (at an exact sample time the new sample's value is returned).
    pub fn value_at(&self, t: f32) -> Option<f32> {
        let first = self.samples.first()?;
        if !t.is_finite() || t <= first.t {
            return Some(first.v);
        }
        let last = self.samples.last().expect("non-empty channel");
        if t >= last.t {
            return Some(last.v);
        }
        let mut previous = first;
        for sample in &self.samples[1..] {
            if t < sample.t {
                return Some(match self.interpolation {
                    TelemetryInterpolation::Linear => {
                        let span = sample.t - previous.t;
                        if span <= 0.0 {
                            sample.v
                        } else {
                            let u = ((t - previous.t) / span).clamp(0.0, 1.0);
                            previous.v + (sample.v - previous.v) * u
                        }
                    }
                    TelemetryInterpolation::Step => previous.v,
                });
            }
            previous = sample;
        }
        Some(last.v)
    }
}

/// Material property driven by a telemetry binding (RFC-0012).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum TelemetryTarget {
    /// `materials.<id>.base_color` (4 components, each `0..=1`).
    #[serde(rename = "material.base_color")]
    MaterialBaseColor,
    /// `materials.<id>.emissive` (3 components, each `>= 0`).
    #[serde(rename = "material.emissive")]
    MaterialEmissive,
    /// `materials.<id>.metallic` (1 component, `0..=1`).
    #[serde(rename = "material.metallic")]
    MaterialMetallic,
    /// `materials.<id>.roughness` (1 component, in `(0, 1]`).
    #[serde(rename = "material.roughness")]
    MaterialRoughness,
}

impl TelemetryTarget {
    /// JSON wire name, e.g. `material.base_color`.
    pub const fn as_str(self) -> &'static str {
        match self {
            TelemetryTarget::MaterialBaseColor => "material.base_color",
            TelemetryTarget::MaterialEmissive => "material.emissive",
            TelemetryTarget::MaterialMetallic => "material.metallic",
            TelemetryTarget::MaterialRoughness => "material.roughness",
        }
    }

    /// Number of components in `from` / `to`: baseColor 4, emissive 3,
    /// metallic 1, roughness 1.
    pub const fn arity(self) -> usize {
        match self {
            TelemetryTarget::MaterialBaseColor => 4,
            TelemetryTarget::MaterialEmissive => 3,
            TelemetryTarget::MaterialMetallic => 1,
            TelemetryTarget::MaterialRoughness => 1,
        }
    }
}

/// Maps a telemetry channel to one material property (RFC-0012).
///
/// At preview time the channel is sampled to `v`; with
/// `k = clamp((v - input[0]) / (input[1] - input[0]), 0, 1)` the target value
/// is `from + (to - from) * k` component-wise. `from`/`to` must have the
/// target's [`arity`](TelemetryTarget::arity) and stay inside the same ranges
/// as the authored [`Material`] fields (baseColor `0..=1`, emissive `>= 0`,
/// metallic `0..=1`, roughness `(0, 1]`). Static renders ignore bindings.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TelemetryBinding {
    /// Id of an existing `telemetry` channel.
    pub channel: String,
    /// Material property to drive.
    pub target: TelemetryTarget,
    /// Id of an existing `materials` entry.
    pub material: String,
    /// Input range `[min, max]`, finite with `min < max`.
    pub input: [f32; 2],
    /// Value at `input[0]` (clamped below); length equals the target arity.
    pub from: Vec<f32>,
    /// Value at `input[1]` (clamped above); length equals the target arity.
    pub to: Vec<f32>,
}

fn default_overlay_world_height() -> f32 {
    0.1
}

fn default_overlay_color() -> [f32; 3] {
    [0.86, 0.96, 1.0]
}

/// A world-anchored text label drawn by the renderer from a telemetry channel
/// (RFC-0015).
///
/// `format` contains a `{value}` or `{value:.N}` placeholder, e.g.
/// `"{value:.0} C"`. `position` is the label centre in world space, with the
/// plane rotated by `rotation_euler_deg` (YXZ, like entity transforms); in the
/// pump-hall demo this matches the facing direction of each HUD card.
/// `world_height` is the glyph height in world metres. When `erase` is set,
/// the rectangle (width, height in world metres, centred on `position`) is
/// filled with `background` first so a new value can replace painted art on a
/// HUD texture. `alert_color` is used when the sampled channel value is at or
/// above `alert_above` (if both are set).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TextOverlay {
    /// Id of an existing `telemetry` channel.
    pub channel: String,
    /// Template containing `{value}` or `{value:.N}`.
    pub format: String,
    #[serde(default)]
    pub position: [f32; 3],
    #[serde(default)]
    pub rotation_euler_deg: [f32; 3],
    #[serde(default = "default_overlay_world_height")]
    pub world_height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub erase: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<[f32; 3]>,
    #[serde(default = "default_overlay_color")]
    pub color: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert_color: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert_above: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Free-form semantic description shown to humans and LLM tools.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<Camera>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<Light>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<MeshRenderer>,
    /// Optional glTF 2.0 / GLB model asset reference (RFC-0009).
    ///
    /// An entity may carry both `mesh` and `model`; both render. `model.path`
    /// is validated here (`E013`); file existence/parse errors are reported by
    /// the renderer at load time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelRenderer>,
    /// Optional deterministic motion for the baked runtime preview.
    ///
    /// At t = 0 the transform equals the authored `transform`; values describe
    /// what happens as time advances. See [`Motion`] / [`Scene::entity_transform_at`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<Motion>,
    /// Optional animation binding; when present, the referenced clip's tracks
    /// override the matching transform channels at preview time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animator: Option<Animator>,
    #[serde(default)]
    pub hidden: bool,
}

impl Default for Entity {
    fn default() -> Self {
        Self {
            name: None,
            description: None,
            tags: Vec::new(),
            transform: Transform::default(),
            camera: None,
            light: None,
            mesh: None,
            model: None,
            motion: None,
            animator: None,
            hidden: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    #[serde(default)]
    pub translation: [f32; 3],
    /// Euler angles in degrees, applied in YXZ order by the renderer (subject
    /// to the engine's rotation convention; documented for tools).
    #[serde(default, skip_serializing_if = "is_zero_vec")]
    pub rotation_euler_deg: [f32; 3],
    #[serde(default = "default_scale")]
    pub scale: [f32; 3],
}

fn is_zero_vec(values: &[f32; 3]) -> bool {
    values.iter().all(|value| *value == 0.0)
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            translation: [0.0, 0.0, 0.0],
            rotation_euler_deg: [0.0, 0.0, 0.0],
            scale: default_scale(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    #[serde(default = "default_fov_deg")]
    pub fov_deg: f32,
    #[serde(default = "default_near")]
    pub near: f32,
    #[serde(default = "default_far")]
    pub far: f32,
    /// Explicit aspect ratio; renderer falls back to output aspect when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect: Option<f32>,
    #[serde(default = "default_true")]
    pub active: bool,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            fov_deg: default_fov_deg(),
            near: default_near(),
            far: default_far(),
            aspect: None,
            active: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Light {
    Directional {
        color: [f32; 3],
        intensity: f32,
    },
    Point {
        color: [f32; 3],
        intensity: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<f32>,
    },
}

impl Light {
    pub fn color(&self) -> [f32; 3] {
        match self {
            Light::Directional { color, .. } | Light::Point { color, .. } => *color,
        }
    }

    pub fn intensity(&self) -> f32 {
        match self {
            Light::Directional { intensity, .. } | Light::Point { intensity, .. } => *intensity,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Primitive {
    Cube,
    Sphere,
    Plane,
    /// Upright cylinder: diameter 1, height 1 (entity scale applies).
    Cylinder,
    /// Upright cone: base diameter 1, height 1.
    Cone,
    /// Torus lying in the XZ plane, about 1 unit across.
    Torus,
    /// Capsule along the Y axis, about 1 unit tall including caps.
    Capsule,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MeshRenderer {
    pub primitive: Primitive,
    pub material: String,
    #[serde(default = "default_true")]
    pub cast_shadow: bool,
}

/// Reference to a glTF 2.0 / binary GLB model asset (RFC-0009).
///
/// `path` is a project-relative asset path (`assets/...`, ending in `.glb` or
/// `.gltf`) validated by [`Scene::validate`] as `E013`. `material` is an
/// optional scene-material override: when present it must name an existing
/// `materials.<id>` (`E004` otherwise) and is serialized only when set. When
/// absent, each glTF primitive uses its glTF PBR factors.
///
/// `cast_shadow` defaults to `true` and is omitted from serialized JSON when
/// true (it is serialized as `false` when disabled).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ModelRenderer {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(skip_serializing_if = "is_true")]
    pub cast_shadow: bool,
}

/// Mirror of [`ModelRenderer`] for deserialization. `path` is required; the
/// manual `Deserialize` below accepts only a JSON object (never a positional
/// array) so `model: []` stays an `E000` parse / `C_DESERIALIZE` error.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelRendererMirror {
    path: String,
    #[serde(default)]
    material: Option<String>,
    #[serde(default = "default_true")]
    cast_shadow: bool,
}

impl<'de> Deserialize<'de> for ModelRenderer {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ModelRendererVisitor;

        impl<'de> Visitor<'de> for ModelRendererVisitor {
            type Value = ModelRenderer;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(
                    "a model object with a required `path` string, optional `material` string and `cast_shadow` boolean",
                )
            }

            fn visit_map<A>(self, map: A) -> Result<ModelRenderer, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mirror =
                    ModelRendererMirror::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(ModelRenderer {
                    path: mirror.path,
                    material: mirror.material,
                    cast_shadow: mirror.cast_shadow,
                })
            }
        }

        deserializer.deserialize_map(ModelRendererVisitor)
    }
}

impl Default for ModelRenderer {
    /// Empty path (invalid until a real path is assigned), no material
    /// override and `cast_shadow: true`. Used when a `set` sub-path
    /// materializes a missing `model` block.
    fn default() -> Self {
        Self {
            path: String::new(),
            material: None,
            cast_shadow: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Material {
    #[serde(default = "default_base_color")]
    pub base_color: [f32; 4],
    #[serde(default = "is_zero")]
    pub metallic: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default)]
    pub emissive: [f32; 3],
    /// Optional procedural colour pattern (checker / stripes / grid / dots),
    /// rendered as a texture generated by the engine — no asset files needed.
    /// The pattern texture is multiplied by `base_color`, as usual in PBR.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<Pattern>,
    /// Render without lighting (`StandardMaterial::unlit`). Useful for UI-like
    /// shapes, emissive signs and flat graphic looks.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unlit: bool,
    /// Optional PBR base-colour image asset (sRGB, multiplied by `base_color`).
    /// Project-relative path under `assets/`, validated as `E013`; mutually
    /// exclusive with `pattern` (`E008` at this path when both are set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_color_texture: Option<String>,
    /// Optional metallic/roughness image asset (linear; B=metallic,
    /// G=roughness, or R=roughness/G=metallic for two-channel images).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic_roughness_texture: Option<String>,
    /// Optional tangent-space normal map asset (linear; needs mesh tangents).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_texture: Option<String>,
    /// Optional ambient-occlusion image asset (linear; R = occlusion).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion_texture: Option<String>,
    /// Optional emissive image asset (sRGB, multiplied by `emissive`; a zero
    /// `emissive` factor emits no light).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_texture: Option<String>,
    /// Optional alpha mode: `opaque` (default) or `blend`. With `blend`,
    /// `base_color[3]` and the base-colour texture alpha act as coverage;
    /// transparent surfaces render in the forward pass after opaque geometry
    /// (RFC-0015). Useful for glass, holograms and veils.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha_mode: Option<AlphaModeSetting>,
}

/// Scene-material alpha mode (RFC-0015); deliberately small: opaque or blend.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AlphaModeSetting {
    Opaque,
    Blend,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            base_color: default_base_color(),
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0, 0.0, 0.0],
            pattern: None,
            unlit: false,
            base_color_texture: None,
            metallic_roughness_texture: None,
            normal_texture: None,
            occlusion_texture: None,
            emissive_texture: None,
            alpha_mode: None,
        }
    }
}

/// Procedural pattern kind for [`Pattern`].
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PatternKind {
    /// Alternating squares (`color_a` / `color_b`).
    Checker,
    /// Vertical alternating bands.
    Stripes,
    /// Thin lines (`color_b`) on a `color_a` field.
    Grid,
    /// Circular `color_b` dots on a `color_a` field.
    Dots,
}

/// Procedural colour pattern generated in-engine (no external texture files).
///
/// `scale` is the number of pattern cells across the 0..1 UV axis (default 8);
/// colours are finite RGBA in `[0, 1]`. The generated texture is multiplied by
/// the material's `base_color`; use `base_color: [1,1,1,1]` for exact pattern
/// colours. Pattern UVs follow the mesh UVs.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    pub kind: PatternKind,
    #[serde(default = "default_pattern_color_a")]
    pub color_a: [f32; 4],
    #[serde(default = "default_pattern_color_b")]
    pub color_b: [f32; 4],
    #[serde(default = "default_pattern_scale")]
    pub scale: u32,
}

fn default_pattern_color_a() -> [f32; 4] {
    [0.92, 0.9, 0.82, 1.0]
}

fn default_pattern_color_b() -> [f32; 4] {
    [0.08, 0.09, 0.12, 1.0]
}

fn default_pattern_scale() -> u32 {
    8
}

impl Default for Pattern {
    fn default() -> Self {
        Self {
            kind: PatternKind::Checker,
            color_a: default_pattern_color_a(),
            color_b: default_pattern_color_b(),
            scale: default_pattern_scale(),
        }
    }
}

/// Semantic change summary between two scenes.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SceneDiff {
    pub revision_before: u64,
    pub revision_after: u64,
    pub version_changed: bool,
    pub settings_changed: bool,
    /// True when the optional `runtime` preview block changed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub runtime_changed: bool,
    /// True when the optional `animations` clip map changed (entity `animator`
    /// changes show up in `changed_entities`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub animations_changed: bool,
    /// True when the optional `telemetry` channel map changed (RFC-0012).
    #[serde(default, skip_serializing_if = "is_false")]
    pub telemetry_changed: bool,
    /// True when the optional `bindings` material-binding map changed
    /// (RFC-0012).
    #[serde(default, skip_serializing_if = "is_false")]
    pub bindings_changed: bool,
    /// True when the optional camera-shot list changed (RFC-0040).
    #[serde(default, skip_serializing_if = "is_false")]
    pub shots_changed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_entities: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_entities: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_entities: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_materials: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_materials: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_materials: Vec<String>,
}

/// Stable error code constants for scene validation.
pub mod error_code {
    pub const PARSE: &str = "E000";
    pub const SCHEMA_VERSION: &str = "E001";
    pub const ID: &str = "E002";
    pub const ENTITY: &str = "E003";
    pub const MATERIAL_REF: &str = "E004";
    pub const VALUE: &str = "E005";
    pub const CAMERA: &str = "E006";
    pub const SETTINGS: &str = "E007";
    pub const MATERIAL: &str = "E008";
    pub const LIGHT: &str = "E009";
    /// Animation clip / animator validation (clip duration, track targets,
    /// keys, easing inputs, animator clip reference & speed).
    pub const ANIMATION: &str = "E012";
    /// Model asset reference validation (invalid `entity.model.path`; an
    /// unknown `model.material` uses [`MATERIAL_REF`]).
    pub const ASSET: &str = "E013";
    /// Telemetry channels / material bindings validation (RFC-0012): channel
    /// sample rules, unit length, channel/material references, and binding
    /// target arity/range rules.
    pub const TELEMETRY: &str = "E014";
}

/// A single validation issue with machine-readable location and hint.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SceneError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl SceneError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            path: None,
            hint: None,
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
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)?;
        if let Some(path) = &self.path {
            write!(f, " at {path}")?;
        }
        if let Some(hint) = &self.hint {
            write!(f, " (hint: {hint})")?;
        }
        Ok(())
    }
}

/// All validation errors for one scene.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SceneErrors(pub Vec<SceneError>);

impl SceneErrors {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn push(&mut self, error: SceneError) {
        self.0.push(error);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &SceneError> {
        self.0.iter()
    }

    pub fn first(&self) -> Option<&SceneError> {
        self.0.first()
    }

    pub fn to_json_value(&self) -> Value {
        serde_json::to_value(self).expect("scene errors serialize")
    }
}

impl fmt::Display for SceneErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, error) in self.0.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for SceneErrors {}
