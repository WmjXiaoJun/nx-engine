//! Text-first scene model with structural validation.
//!
//! The scene is the single source of truth stored as JSON in the project
//! repository. It has no hidden editor state: everything the runtime renders
//! is described here, with stable string ids and semantic metadata so both
//! humans and LLM tools can read and edit it.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, Deserializer};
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
    /// Presence of `runtime` or of any entity `motion` enables the Studio
    /// "runtime preview" (Play/Pause/Step over pre-rendered frames). It does
    /// not change the static render: at t = 0 every entity is exactly at its
    /// authored transform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimeSettings>,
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
            entities,
            materials,
        } = mirror;
        Self {
            version,
            revision,
            settings,
            runtime,
            entities,
            materials,
        }
    }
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

    /// True when a runtime preview is meaningful: a `runtime` block exists or
    /// some entity has `motion`.
    pub fn supports_runtime_preview(&self) -> bool {
        self.runtime.is_some() || self.has_motion()
    }

    /// Transform of entity `id` at `time_s` seconds of preview time, with its
    /// `motion` applied on top of the authored transform. Returns `None` for an
    /// unknown id.
    ///
    /// At `time_s == 0` the authored transform is returned unchanged. Unknown
    /// motion values should have been rejected by [`Scene::validate`].
    pub fn entity_transform_at(&self, id: &str, time_s: f32) -> Option<Transform> {
        let entity = self.entities.get(id)?;
        Some(match &entity.motion {
            Some(motion) => motion.transform_at(&entity.transform, time_s),
            None => entity.transform.clone(),
        })
    }

    /// Computes a semantic, deterministic diff between two scenes.
    pub fn diff(&self, other: &Scene) -> SceneDiff {
        let mut diff = SceneDiff::default();
        diff.revision_before = self.revision;
        diff.revision_after = other.revision;
        diff.version_changed = self.version != other.version;
        diff.settings_changed = self.settings != other.settings;
        diff.runtime_changed = self.runtime != other.runtime;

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
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            width: default_width(),
            height: default_height(),
            clear_color: default_clear_color(),
            active_camera: None,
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
    /// Optional deterministic motion for the baked runtime preview.
    ///
    /// At t = 0 the transform equals the authored `transform`; values describe
    /// what happens as time advances. See [`Motion`] / [`Scene::entity_transform_at`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<Motion>,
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
            motion: None,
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
