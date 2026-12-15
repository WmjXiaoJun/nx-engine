//! Transactional command batches over the scene model.
//!
//! Every mutation of the world goes through [`CommandBatch`]: it carries an
//! optional expected revision (compare-and-swap), runs all operations against
//! a private copy, validates the resulting scene, and only then commits. On
//! any error nothing is changed and the previous state remains available for
//! undo. This is the same command path used by the editor/Studio, by external
//! agents through tools, and by in-engine LLM agents.

use nx_scene::{Entity, Light, Material, Scene, SceneDiff, SceneError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Stable command error codes.
pub mod code {
    pub const REVISION: &str = "C_REVISION";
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
    /// `entities.hero.transform.translation.1`. The path must already exist;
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
            .with_hint("expected {\"expected_revision\": <n?>, \"dry_run\": <bool?>, \"ops\": [{\"op\": \"...\", ...}]}")
        })
    }
}

/// Result of a successful [`CommandBatch`] application.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ApplyOutcome {
    /// Revision after the batch would be / has been applied.
    pub revision: u64,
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

fn path_not_found(path: &str) -> CommandError {
    CommandError::new(
        code::PATH_NOT_FOUND,
        format!("path '{path}' does not exist in the scene"),
    )
    .with_path(path)
    .with_hint("paths address existing fields, e.g. entities.hero.transform.translation.1; use spawn/material commands to create new entries")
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
        let (last, parents) = segments.split_last().expect("non-empty path");
        let mut current = &mut root;
        for segment in parents {
            current = match current {
                Value::Object(map) => map.get_mut(*segment).ok_or_else(|| path_not_found(path))?,
                Value::Array(array) => {
                    let index = parse_index(segment, path)?;
                    array.get_mut(index).ok_or_else(|| path_not_found(path))?
                }
                _ => return Err(path_not_found(path)),
            };
        }
        match current {
            Value::Object(map) => {
                if !map.contains_key(*last) {
                    return Err(path_not_found(path));
                }
                map.insert((*last).to_string(), value);
            }
            Value::Array(array) => {
                let index = parse_index(last, path)?;
                let slot = array.get_mut(index).ok_or_else(|| path_not_found(path))?;
                *slot = value;
            }
            _ => return Err(path_not_found(path)),
        }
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
                .with_hint("spawn a light entity or use set on an existing field"));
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
        } => {
            if base_color.is_none() && metallic.is_none() && roughness.is_none() && emissive.is_none()
            {
                return Err(CommandError::new(
                    code::NO_CHANGES,
                    "set_material requires at least one of base_color, metallic, roughness, emissive",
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
}

impl Default for SceneStore {
    fn default() -> Self {
        Self::new(Scene::default())
    }
}

impl SceneStore {
    pub fn new(scene: Scene) -> Self {
        Self {
            current: scene,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            undo_limit: 128,
        }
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

        let mut working = self.current.clone();
        for (index, command) in batch.ops.iter().enumerate() {
            apply_op(&mut working, command).map_err(|error| error.with_op_index(index))?;
        }
        working.version = nx_scene::SCENE_SCHEMA_VERSION;
        working.revision = self.current.revision.saturating_add(1);

        let errors = working.validate();
        if !errors.is_empty() {
            return Err(CommandError::from_scene_errors(&errors));
        }

        let changed = self.current.diff(&working);
        let outcome = ApplyOutcome {
            revision: working.revision,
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
        }
        Ok(outcome)
    }

    /// Reverts the last committed batch. Nothing is pushed to undo if empty.
    pub fn undo(&mut self) -> Result<SceneDiff, CommandError> {
        let Some(previous) = self.undo_stack.pop() else {
            return Err(CommandError::new(code::NO_UNDO, "nothing to undo"));
        };
        let diff = self.current.diff(&previous);
        self.redo_stack.push(std::mem::replace(&mut self.current, previous));
        Ok(diff)
    }

    /// Re-applies the last undone batch.
    pub fn redo(&mut self) -> Result<SceneDiff, CommandError> {
        let Some(next) = self.redo_stack.pop() else {
            return Err(CommandError::new(code::NO_REDO, "nothing to redo"));
        };
        let diff = self.current.diff(&next);
        self.undo_stack.push(std::mem::replace(&mut self.current, next));
        Ok(diff)
    }

    /// Replaces the current scene with a validated snapshot (e.g. from a
    /// checkpoint restore), recording the previous state on the undo stack.
    pub fn restore(&mut self, snapshot: Scene) -> Result<(), CommandError> {
        let errors = snapshot.validate();
        if !errors.is_empty() {
            return Err(CommandError::from_scene_errors(&errors));
        }
        let previous = std::mem::replace(&mut self.current, snapshot);
        self.undo_stack.push(previous);
        while self.undo_stack.len() > self.undo_limit {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        Ok(())
    }
}
