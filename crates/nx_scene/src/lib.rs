//! Text-first scene model with structural validation.
//!
//! The scene is the single source of truth stored as JSON in the project
//! repository. It has no hidden editor state: everything the runtime renders
//! is described here, with stable string ids and semantic metadata so both
//! humans and LLM tools can read and edit it.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Current scene schema version.
pub const SCENE_SCHEMA_VERSION: u32 = 1;

/// Maximum scene resolution accepted by validation.
pub const MAX_IMAGE_DIMENSION: u32 = 8192;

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

fn is_zero() -> f32 {
    0.0
}

/// A complete scene document.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub settings: RenderSettings,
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
            entities: BTreeMap::new(),
            materials: BTreeMap::new(),
        }
    }
}

impl Scene {
    /// Parses and validates a scene JSON document.
    pub fn from_json_str(input: &str) -> Result<Self, SceneErrors> {
        let scene: Scene = match serde_json::from_str(input) {
            Ok(scene) => scene,
            Err(error) => {
                let mut errors = SceneErrors::new();
                let location = format!("line {}, column {}", error.line(), error.column());
                errors.push(
                    SceneError::new(
                        error_code::PARSE,
                        format!("scene JSON does not match schema: {error}"),
                    )
                    .with_path(location)
                    .with_hint(
                        "check for unknown fields, missing required fields, wrong types, or trailing data",
                    ),
                );
                return Err(errors);
            }
        };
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

    /// Computes a semantic, deterministic diff between two scenes.
    pub fn diff(&self, other: &Scene) -> SceneDiff {
        let mut diff = SceneDiff::default();
        diff.revision_before = self.revision;
        diff.revision_after = other.revision;
        diff.version_changed = self.version != other.version;
        diff.settings_changed = self.settings != other.settings;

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
}

impl Default for Material {
    fn default() -> Self {
        Self {
            base_color: default_base_color(),
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0, 0.0, 0.0],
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
