//! Live Studio v2 state: real `SceneStore` (revision + generation + undo/redo),
//! in-memory checkpoints, audit log, usage counters, model selection and the
//! apply/undo/redo/checkpoint/restore orchestration.
//!
//! Transaction/render ordering for `/api/apply` (and `/api/restore`):
//! 1. validate the request on the real store (dry-run apply / probe restore):
//!    CAS on revision + generation, op execution, final scene validation —
//!    never mutating;
//! 2. render the preview/restored scene and diff it against the current
//!    `after.png` — all *before* committing, so render/diff failures leave the
//!    scene, revision, generation, undo/redo, checkpoints, log and artifacts
//!    untouched;
//! 3. commit through `SceneStore::apply` / `SceneStore::restore` (real revision
//!    + generation advance, undo entry, redo cleared);
//! 4. swap `before.png` / `after.png` / `diff.png` and write `scene_after.json`.
//!
//! Resolution changes: if the batch changes `settings.width` / `settings.height`
//! (or a restore target has different dimensions), the *current* scene is
//! rendered at the **new** resolution for `before.png`, so `before.png` and
//! `after.png` share dimensions and `nx_image_diff` works. That costs one extra
//! render for such batches (documented in the README).
//!
//! `/api/undo` and `/api/redo` probe the history step on a clone, render the
//! restored/re-applied scene, then commit the real history navigation. After
//! undo/redo, `before.png` == `after.png` == the current scene and `diff.png`
//! is the empty highlight; the semantic diff and (when dimensions match) the
//! visual delta are returned in `outcome`.
//!
//! `/api/checkpoint` only snapshots the scene in memory (capacity
//! [`CHECKPOINT_LIMIT`], FIFO) — revision/generation/undo/redo are untouched.
//! `/api/restore` commits the snapshot through `SceneStore::restore`: the
//! snapshot content is adopted with `revision = current + 1`, generation
//! advances, redo is cleared and the previous state is undoable.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nx_commands::{code, SceneStore};
use nx_image_diff::ImageDiff;
use nx_scene::{Light, Scene, SceneDiff};
use serde_json::{json, Value};

use crate::body::{ApplyRequest, CheckpointRequest};
use crate::config::{
    Config, API_VERSION, CHECKPOINT_LIMIT, CONTRACT, LOG_LIMIT, SERVER_VERSION, UNDO_LIMIT,
    WARM_BATCH_LABEL,
};
use crate::error::StudioError;
use crate::media;
use crate::models::{self, ModelInfo};
use crate::prompt::{diff_brief, short_op_label, truncate_chars};
use crate::usage::UsageTotals;

// ── time helpers ─────────────────────────────────────────────────────────────

/// Rounds a duration to milliseconds with 2 decimals (matches the mock's `roundMs`).
pub fn round_ms(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 1000.0 * 100.0).round() / 100.0
}

/// Current UTC time as ISO 8601 (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
pub fn iso8601_now() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    iso8601_from_duration(now)
}

/// Formats a duration since the Unix epoch as ISO 8601 UTC.
pub fn iso8601_from_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    let millis = duration.subsec_millis();
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (hour, minute, second) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Howard Hinnant's `civil_from_days`: days since 1970-01-01 → (year, month, day).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

// ── audit log ────────────────────────────────────────────────────────────────

/// One audit-log entry (`GET /api/state` → `log`, time-ascending).
#[derive(Clone, Debug, serde::Serialize)]
pub struct LogEntry {
    /// Monotonic sequence number (starts at 1).
    pub seq: u64,
    /// ISO 8601 UTC timestamp.
    pub at: String,
    /// `info` | `success` | `warn` | `error`.
    pub level: String,
    /// Stable event name (e.g. `apply`, `undo`, `redo`, `restore`, `checkpoint`, `model.switch`).
    pub event: String,
    /// Human-readable message.
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ops: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision_before: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision_after: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_before: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_after: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apply_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redo_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restore_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo_depth: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempts: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_diff: Option<ImageDiff>,
}

impl LogEntry {
    /// Creates an entry; `seq`/`at` are filled in by [`StudioState::add_log`].
    pub fn new(level: &str, event: &str, message: impl Into<String>) -> Self {
        Self {
            seq: 0,
            at: String::new(),
            level: level.to_string(),
            event: event.to_string(),
            message: message.into(),
            revision: None,
            generation: None,
            ops: None,
            revision_before: None,
            revision_after: None,
            generation_before: None,
            generation_after: None,
            apply_ms: None,
            undo_ms: None,
            redo_ms: None,
            restore_ms: None,
            undo_depth: None,
            prompt: None,
            provider: None,
            model: None,
            checkpoint: None,
            attempts: None,
            render_ms: None,
            image_diff: None,
        }
    }

    /// Attaches the current revision.
    pub fn with_revision(mut self, revision: u64) -> Self {
        self.revision = Some(revision);
        self
    }

    /// Attaches the current generation.
    pub fn with_generation(mut self, generation: u64) -> Self {
        self.generation = Some(generation);
        self
    }

    /// Attaches the op count.
    pub fn with_ops(mut self, ops: usize) -> Self {
        self.ops = Some(ops);
        self
    }

    /// Attaches revision before/after.
    pub fn with_revisions(mut self, before: u64, after: u64) -> Self {
        self.revision_before = Some(before);
        self.revision_after = Some(after);
        self
    }

    /// Attaches generation before/after.
    pub fn with_generations(mut self, before: u64, after: u64) -> Self {
        self.generation_before = Some(before);
        self.generation_after = Some(after);
        self
    }

    /// Attaches the total apply time.
    pub fn with_apply_ms(mut self, ms: f64) -> Self {
        self.apply_ms = Some(ms);
        self
    }

    /// Attaches the undo time.
    pub fn with_undo_ms(mut self, ms: f64) -> Self {
        self.undo_ms = Some(ms);
        self
    }

    /// Attaches the redo time.
    pub fn with_redo_ms(mut self, ms: f64) -> Self {
        self.redo_ms = Some(ms);
        self
    }

    /// Attaches the restore time.
    pub fn with_restore_ms(mut self, ms: f64) -> Self {
        self.restore_ms = Some(ms);
        self
    }

    /// Attaches the remaining undo depth.
    pub fn with_undo_depth(mut self, depth: usize) -> Self {
        self.undo_depth = Some(depth);
        self
    }

    /// Attaches the source prompt (already truncated).
    pub fn with_prompt(mut self, prompt: &str) -> Self {
        self.prompt = Some(prompt.to_string());
        self
    }

    /// Attaches provider/model facts.
    pub fn with_provider(mut self, provider: &str, model: &str) -> Self {
        self.provider = Some(provider.to_string());
        self.model = Some(model.to_string());
        self
    }

    /// Attaches the checkpoint id involved in this entry.
    pub fn with_checkpoint(mut self, checkpoint: &str) -> Self {
        self.checkpoint = Some(checkpoint.to_string());
        self
    }

    /// Attaches the provider attempt count.
    pub fn with_attempts(mut self, attempts: usize) -> Self {
        self.attempts = Some(attempts);
        self
    }

    /// Attaches the render/diff duration.
    pub fn with_render_ms(mut self, ms: f64) -> Self {
        self.render_ms = Some(ms);
        self
    }

    /// Attaches the image-diff metrics.
    pub fn with_image_diff(mut self, diff: &ImageDiff) -> Self {
        self.image_diff = Some(diff.clone());
        self
    }
}

// ── checkpoints ──────────────────────────────────────────────────────────────

/// One in-memory checkpoint (`POST /api/checkpoint`).
#[derive(Clone, Debug)]
pub struct Checkpoint {
    /// `cp-<n>` id (monotonic per process, never reused).
    pub id: String,
    /// Human label (user-provided or default `rev R · gen G`).
    pub label: String,
    /// Revision at snapshot time.
    pub revision: u64,
    /// Store generation at snapshot time.
    pub generation: u64,
    /// Full scene snapshot (content only; `restore` re-stamps the revision).
    pub scene: Scene,
}

impl Checkpoint {
    /// The four-field summary used in `GET /api/scene` → `checkpoints` and responses.
    pub fn summary_json(&self) -> Value {
        json!({
            "id": self.id,
            "label": self.label,
            "revision": self.revision,
            "generation": self.generation,
        })
    }
}

// ── scene summary / artifacts ────────────────────────────────────────────────

fn light_type(light: &Light) -> &'static str {
    match light {
        Light::Directional { .. } => "directional",
        Light::Point { .. } => "point",
    }
}

/// Rounds an `f32` scene value to 6 decimals for JSON output, so `0.93f32`
/// surfaces as `0.93` instead of `0.9300000071525574` (and matches the mock's
/// human-readable state values).
fn clean_f32(value: f32) -> f64 {
    let rounded = (value as f64 * 1_000_000.0).round() / 1_000_000.0;
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

/// Derives a human title from the scene file name (`minimal_scene` → `Minimal Scene`).
fn scene_title(scene_label: &str) -> String {
    let stem = Path::new(scene_label)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("scene");
    let words: Vec<String> = stem
        .split(['_', '-', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        "NX Scene".to_string()
    } else {
        words.join(" ")
    }
}

/// Builds the `scene_summary` object of `GET /api/state` from the real scene.
pub fn scene_summary(scene: &Scene, revision: u64, scene_label: &str) -> Value {
    let entity_ids: Vec<String> = scene.entities.keys().cloned().collect();
    let material_ids: Vec<String> = scene.materials.keys().cloned().collect();
    let hero = entity_ids
        .iter()
        .find(|id| {
            scene
                .entities
                .get(*id)
                .map(|entity| entity.tags.iter().any(|tag| tag == "hero"))
                .unwrap_or(false)
        })
        .cloned()
        .or_else(|| entity_ids.iter().find(|id| id.as_str() == "hero_cube").cloned());
    let light = entity_ids.iter().find_map(|id| {
        scene.entities.get(id).and_then(|entity| entity.light.as_ref()).map(|light| {
            json!({
                "id": id,
                "type": light_type(light),
                "color": light.color().map(clean_f32),
                "intensity": clean_f32(light.intensity()),
            })
        })
    });
    let active_camera = scene
        .settings
        .active_camera
        .clone()
        .or_else(|| scene.active_camera().map(|(id, _)| id.to_string()));
    json!({
        "id": scene_label,
        "title": scene_title(scene_label),
        "revision": revision,
        "entities": entity_ids.len(),
        "materials": material_ids.len(),
        "entity_ids": entity_ids,
        "material_ids": material_ids,
        "hero": hero,
        "light": light,
        "active_camera": active_camera,
        "resolution": {"width": scene.settings.width, "height": scene.settings.height},
    })
}

/// Relative paths of the render/audit artifacts (for `outcome.artifacts`).
fn artifacts_json(config: &Config) -> Value {
    let rel = |name: &str| config.engine_relative(&config.out_path(name));
    json!({
        "before": rel("before.png"),
        "after": rel("after.png"),
        "diff": rel("diff.png"),
        "scene_after": rel("scene_after.json"),
    })
}

/// Removes every `_pending*` scratch file (temp scene JSONs, pending renders).
fn cleanup_pending(config: &Config) {
    for name in [
        "_pending_scene.json",
        "_pending_after.png",
        "_pending_diff.png",
        "_pending_before.png",
        "_pending_before_scene.json",
        "_pending_after.scene.json",
        "_pending_before.scene.json",
    ] {
        let _ = std::fs::remove_file(config.out_path(name));
    }
}

fn swap_commit_artifacts(
    config: &Config,
    before_source: &Path,
    pending_after: &Path,
    pending_diff: &Path,
) -> Result<(), String> {
    // before.png ← the before source (previous render, or current scene rendered
    // at the new resolution); after.png ← the rendered preview/restored scene;
    // diff.png ← the two-way diff. Copying keeps this Windows-friendly.
    media::copy_file(before_source, &config.out_path("before.png"))?;
    media::copy_file(pending_after, &config.out_path("after.png"))?;
    media::copy_file(pending_diff, &config.out_path("diff.png"))?;
    cleanup_pending(config);
    Ok(())
}

fn swap_history_artifacts(config: &Config, pending_after: &Path, pending_diff: &Path) -> Result<(), String> {
    // After undo/redo the restored/re-applied scene is the current scene:
    // before == after == current, diff is the empty highlight.
    media::copy_file(pending_after, &config.out_path("before.png"))?;
    media::copy_file(pending_after, &config.out_path("after.png"))?;
    media::copy_file(pending_diff, &config.out_path("diff.png"))?;
    cleanup_pending(config);
    Ok(())
}

// ── history navigation kind ──────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryKind {
    Undo,
    Redo,
}

impl HistoryKind {
    fn outcome_kind(self) -> &'static str {
        match self {
            HistoryKind::Undo => "undo",
            HistoryKind::Redo => "redo",
        }
    }

    fn empty_code(self) -> &'static str {
        match self {
            HistoryKind::Undo => code::NO_UNDO,
            HistoryKind::Redo => code::NO_REDO,
        }
    }

    fn empty_message(self) -> &'static str {
        match self {
            HistoryKind::Undo => "nothing to undo",
            HistoryKind::Redo => "nothing to redo",
        }
    }

    fn empty_hint(self) -> &'static str {
        match self {
            HistoryKind::Undo => "先接受一个变更批，再执行撤销。",
            HistoryKind::Redo => "先撤销一个变更（undo），再执行重做。",
        }
    }

    fn duration_field(self) -> &'static str {
        match self {
            HistoryKind::Undo => "undo_ms",
            HistoryKind::Redo => "redo_ms",
        }
    }
}

// ── StudioState ──────────────────────────────────────────────────────────────

/// Everything behind one `Mutex` in the HTTP server: the real store plus
/// in-memory audit/metrics/usage/checkpoint/model-selection state.
pub struct StudioState {
    /// Real transactional scene store (`nx_commands::SceneStore`).
    pub store: SceneStore,
    /// Audit log, time-ascending, capped at [`LOG_LIMIT`].
    pub log: Vec<LogEntry>,
    /// Monotonic log sequence counter.
    pub log_seq: u64,
    /// Number of committed applies since start.
    pub applies: u64,
    /// Number of undos since start.
    pub undos: u64,
    /// Number of redos since start.
    pub redos: u64,
    /// Number of checkpoint restores since start.
    pub restores: u64,
    /// Duration of the last apply (transaction + render + diff + swap).
    pub last_apply_ms: Option<f64>,
    /// Duration of the last undo.
    pub last_undo_ms: Option<f64>,
    /// Duration of the last redo.
    pub last_redo_ms: Option<f64>,
    /// Duration of the last restore.
    pub last_restore_ms: Option<f64>,
    /// Duration of the last render stage.
    pub last_render_ms: Option<f64>,
    /// Server start instant (for `metrics.uptime_s`).
    pub started_at: Instant,
    /// Server start time as ISO 8601 UTC.
    pub started_at_iso: String,
    /// Resolved server configuration.
    pub config: Arc<Config>,
    /// Currently selected model catalog id (`mock` or `deepseek/<model>`).
    pub selected_model_id: String,
    /// In-memory checkpoints, oldest → newest (FIFO eviction at capacity).
    pub checkpoints: Vec<Checkpoint>,
    /// Monotonic checkpoint id counter.
    pub checkpoint_seq: u64,
    /// Session usage counters (`/api/usage`).
    pub usage: UsageTotals,
}

impl StudioState {
    /// Creates the state around a validated store and records startup audit entries.
    pub fn new(config: Arc<Config>, mut store: SceneStore) -> Self {
        store.set_undo_limit(UNDO_LIMIT);
        let started_at_iso = iso8601_now();
        let selected_model_id = config.default_model_id();
        let mut state = Self {
            store,
            log: Vec::new(),
            log_seq: 0,
            applies: 0,
            undos: 0,
            redos: 0,
            restores: 0,
            last_apply_ms: None,
            last_undo_ms: None,
            last_redo_ms: None,
            last_restore_ms: None,
            last_render_ms: None,
            started_at: Instant::now(),
            started_at_iso,
            config,
            selected_model_id,
            checkpoints: Vec::new(),
            checkpoint_seq: 0,
            usage: UsageTotals::default(),
        };
        let revision = state.store.revision();
        let generation = state.store.generation();
        let entities = state.store.scene().entities.len();
        let materials = state.store.scene().materials.len();
        state.add_log(
            LogEntry::new(
                "info",
                "studio.start",
                format!(
                    "NX Studio engine server (v2) 启动：已加载 {}（revision {revision} · generation {generation}，{entities} 实体 / {materials} 材质）。",
                    state.config.scene_label
                ),
            )
            .with_revision(revision)
            .with_generation(generation),
        );

        let model = state.current_model_info();
        let mode_message = if model.provider == "deepseek" {
            format!(
                "运行模式：live — 当前模型 {}（provider deepseek / model {}）；DEEPSEEK_API_KEY 已设置，密钥只在进程内存中用于请求，不落盘、不打印。",
                model.id, model.model
            )
        } else {
            format!(
                "运行模式：mock — 当前模型 mock（{}）；未设置 DEEPSEEK_API_KEY，/api/prompt 走离线 mock 规划器；提示不会驱动真实 LLM。",
                crate::mock_provider::MOCK_MODEL_ID
            )
        };
        state.add_log(
            LogEntry::new(
                "info",
                "studio.mode",
                format!(
                    "{mode_message} 事务/校验/undo/redo/restore 由 nx_commands::SceneStore 提供（revision + generation CAS）；渲染走 nx_bevy_render 子进程，差异图由 nx_image_diff 生成。"
                ),
            )
            .with_revision(revision)
            .with_generation(generation)
            .with_provider(&model.provider, &model.model),
        );

        let entries = models::catalog(&state.config);
        let ids_with = |status: &str| -> String {
            let ids: Vec<&str> = entries
                .iter()
                .filter(|entry| entry.status == status)
                .map(|entry| entry.id.as_str())
                .collect();
            if ids.is_empty() {
                "—".to_string()
            } else {
                ids.join(", ")
            }
        };
        state.add_log(
            LogEntry::new(
                "info",
                "studio.models",
                format!(
                    "模型目录：ready=[{}]；not_configured=[{}]；interface_only=[{}]；当前 {}。本地 local/* 仅接口占位（未实现/未测试），DeepSeek 模型按启动时 DEEPSEEK_API_KEY 标 ready/not_configured；用 GET /api/models 查看、POST /api/model 切换。",
                    ids_with(models::STATUS_READY),
                    ids_with(models::STATUS_NOT_CONFIGURED),
                    ids_with(models::STATUS_INTERFACE_ONLY),
                    state.selected_model_id
                ),
            )
            .with_revision(revision)
            .with_generation(generation),
        );
        state
    }

    /// Appends an audit entry (assigning `seq` and `at`) and trims to [`LOG_LIMIT`].
    pub fn add_log(&mut self, mut entry: LogEntry) {
        self.log_seq += 1;
        entry.seq = self.log_seq;
        entry.at = iso8601_now();
        self.log.push(entry);
        if self.log.len() > LOG_LIMIT {
            let overflow = self.log.len() - LOG_LIMIT;
            self.log.drain(0..overflow);
        }
    }

    /// Model facts for the currently selected model.
    pub fn current_model_info(&self) -> ModelInfo {
        models::model_info(&self.config, &self.selected_model_id)
    }

    /// Provider mode + model id for the current selection (validated catalog entry).
    pub fn provider_selection(&self) -> Result<(crate::config::ProviderMode, String), StudioError> {
        models::selection_for(&self.config, &self.selected_model_id)
    }

    /// `GET /api/models` response for the current selection (static catalog, no network).
    pub fn models_json(&self) -> Value {
        models::response(&self.config, &self.selected_model_id)
    }

    /// `GET /api/usage` response (six counters).
    pub fn usage_json(&self) -> Value {
        self.usage.to_json()
    }

    /// Records one `/api/prompt` request against the usage counters.
    pub fn record_prompt_usage(&mut self, attempts: usize, tokens: &UsageTotals) {
        self.usage.record_request(attempts, tokens);
    }

    /// Builds `GET /api/state` from the live store and in-memory state.
    pub fn state_json(&self) -> Value {
        let revision = self.store.revision();
        let generation = self.store.generation();
        let scene = self.store.scene();
        json!({
            "revision": revision,
            "generation": generation,
            "scene_summary": scene_summary(scene, revision, &self.config.scene_label),
            "files": Config::files_info(),
            "log": &self.log,
            "model": self.current_model_info(),
            "can_undo": self.store.can_undo(),
            "can_redo": self.store.can_redo(),
            "undo_depth": self.store.undo_depth(),
            "undo_limit": UNDO_LIMIT,
            "checkpoints": self.checkpoints.iter().map(Checkpoint::summary_json).collect::<Vec<_>>(),
            "checkpoint_limit": CHECKPOINT_LIMIT,
            "usage": self.usage.to_json(),
            "metrics": {
                "applies": self.applies,
                "undos": self.undos,
                "redos": self.redos,
                "restores": self.restores,
                "last_apply_ms": self.last_apply_ms,
                "last_undo_ms": self.last_undo_ms,
                "last_redo_ms": self.last_redo_ms,
                "last_restore_ms": self.last_restore_ms,
                "undo_depth": self.store.undo_depth(),
                "uptime_s": self.started_at.elapsed().as_secs(),
                "started_at": self.started_at_iso,
                "last_render_ms": self.last_render_ms,
            },
            "fixtures": {
                "scene": self.config.scene_label,
                "provider": self.current_model_info().provider,
                "warm_batch": WARM_BATCH_LABEL,
            },
            "server": {
                "mode": "engine",
                "api_version": API_VERSION,
                "version": SERVER_VERSION,
                "contract": CONTRACT,
                "host": self.config.host,
                "port": self.config.port,
                "engine_root": "engine/",
                "render": "nx_bevy_render (child process) + nx_image_diff",
                "out_dir": self.config.engine_relative(&self.config.out_dir),
                "static_dir": self.config.engine_relative(&self.config.static_dir),
            },
        })
    }

    /// Builds `GET /api/scene`: full nx_scene JSON + history + checkpoints.
    pub fn scene_json(&self) -> Value {
        let revision = self.store.revision();
        let generation = self.store.generation();
        // Serialize through the string serializer so f32 fields keep their short
        // `f32` display (`0.8`), matching `scene_after.json` (serde_json's
        // `to_value` path widens f32 to f64 and would emit `0.800000011920929`).
        let scene_value = serde_json::from_str::<Value>(&self.store.scene().to_json_string_pretty())
            .unwrap_or(Value::Null);
        json!({
            "revision": revision,
            "generation": generation,
            "scene": scene_value,
            "history": {
                "can_undo": self.store.can_undo(),
                "can_redo": self.store.can_redo(),
                "undo_depth": self.store.undo_depth(),
            },
            "checkpoints": self.checkpoints.iter().map(Checkpoint::summary_json).collect::<Vec<_>>(),
            "undo_limit": UNDO_LIMIT,
            "checkpoint_limit": CHECKPOINT_LIMIT,
        })
    }

    /// Prepares the output directory, clears stale artifacts and renders the
    /// initial `before.png` / `after.png` / `diff.png` pair for the loaded scene.
    ///
    /// A render failure is logged as `render.initial_failed` and returned as an
    /// error; the server still starts (static/API requests work, `/files/*`
    /// returns 404 JSON until a render succeeds, and apply/restore/undo/redo
    /// retry the render).
    pub fn bootstrap(&mut self) -> Result<(), String> {
        let config = self.config.clone();
        if let Err(error) = std::fs::create_dir_all(&config.out_dir) {
            let message = format!("无法创建输出目录 `{}`：{error}", config.out_dir.display());
            self.add_log(
                LogEntry::new(
                    "error",
                    "render.initial_failed",
                    format!("{message}；/files/* 暂返回 404，apply 时会再次尝试渲染。"),
                )
                .with_revision(self.store.revision())
                .with_generation(self.store.generation()),
            );
            return Err(message);
        }
        // Never serve artifacts left over from a previous run/process for a
        // freshly loaded scene: clear them before rendering the initial pair.
        for name in ["before.png", "after.png", "diff.png", "scene_after.json"] {
            let _ = std::fs::remove_file(config.out_path(name));
        }
        cleanup_pending(&config);
        let revision = self.store.revision();
        let generation = self.store.generation();
        match self.render_initial(&config) {
            Ok(render_ms) => {
                self.last_render_ms = Some(render_ms);
                self.add_log(
                    LogEntry::new(
                        "info",
                        "render.initial",
                        format!(
                            "初始画面已生成：before/after/diff = revision {revision} · generation {generation}，{render_ms} ms（nx_bevy_render 子进程 + nx_image_diff）。"
                        ),
                    )
                    .with_revision(revision)
                    .with_generation(generation)
                    .with_render_ms(render_ms),
                );
                Ok(())
            }
            Err(message) => {
                self.add_log(
                    LogEntry::new(
                        "warn",
                        "render.initial_failed",
                        format!(
                            "初始渲染失败：{message}；/files/* 在渲染成功前返回 404，apply/restore/undo/redo 时会再次尝试渲染。"
                        ),
                    )
                    .with_revision(revision)
                    .with_generation(generation),
                );
                Err(message)
            }
        }
    }

    fn render_initial(&self, config: &Config) -> Result<f64, String> {
        let started = Instant::now();
        let scene_after = config.out_path("scene_after.json");
        media::write_scene_json(self.store.scene(), &scene_after)?;
        let after = config.out_path("after.png");
        media::render_via_subprocess(&scene_after, &after)?;
        let before = config.out_path("before.png");
        media::copy_file(&after, &before)?;
        let diff = config.out_path("diff.png");
        // No pending change at startup: before == after, so the highlight is empty.
        media::diff_png_files(&after, &after, Some(&diff))?;
        Ok(round_ms(started.elapsed()))
    }

    /// Renders `scene` to `png_path` through a temp scene JSON in the out dir.
    fn render_to_temp(&self, scene: &Scene, png_path: &Path) -> Result<(), StudioError> {
        let scene_tmp = png_path.with_extension("scene.json");
        media::write_scene_json(scene, &scene_tmp).map_err(StudioError::render_failed)?;
        let result = media::render_via_subprocess(&scene_tmp, png_path);
        let _ = std::fs::remove_file(&scene_tmp);
        result.map_err(StudioError::render_failed)
    }

    /// Chooses/renders the `before` source for a commit-style operation whose
    /// `after` scene has `target_width × target_height`.
    ///
    /// * same dimensions + current `after.png` exists → reuse it (no render);
    /// * dimensions changed (or `after.png` missing) → render the **current**
    ///   scene at the target resolution so before/after share dimensions and
    ///   `nx_image_diff` works.
    fn prepare_before_source(
        &self,
        config: &Config,
        current_scene: &Scene,
        target_width: u32,
        target_height: u32,
    ) -> Result<(PathBuf, bool), StudioError> {
        let after_path = config.out_path("after.png");
        let dims_equal = current_scene.settings.width == target_width
            && current_scene.settings.height == target_height;
        if dims_equal && media::file_exists_nonempty(&after_path) {
            return Ok((after_path, false));
        }
        let mut before_scene = current_scene.clone();
        before_scene.settings.width = target_width;
        before_scene.settings.height = target_height;
        let pending_before = config.out_path("_pending_before.png");
        self.render_to_temp(&before_scene, &pending_before)?;
        Ok((pending_before, true))
    }

    /// Handles `POST /api/apply`: validate + render first, then commit.
    pub fn apply_batch(&mut self, request: ApplyRequest) -> Result<Value, StudioError> {
        let config = self.config.clone();
        let result = self.apply_batch_inner(request, &config);
        if result.is_err() {
            cleanup_pending(&config);
        }
        result
    }

    fn apply_batch_inner(&mut self, request: ApplyRequest, config: &Config) -> Result<Value, StudioError> {
        let started = Instant::now();
        let revision_before = self.store.revision();
        let generation_before = self.store.generation();
        let batch = request.batch;
        let prompt = request.prompt;

        // 1. Pre-flight on the real store: revision + generation CAS, ops,
        //    validation, dry-run only (never mutates). Cloning the parsed batch
        //    and flipping `dry_run` keeps this working with new CommandBatch fields.
        let mut dry_batch = batch.clone();
        dry_batch.dry_run = true;
        let dry = self
            .store
            .apply(&dry_batch)
            .map_err(|error| StudioError::from_command(&error, revision_before, generation_before))?;
        let preview_scene = dry
            .preview
            .clone()
            .ok_or_else(|| StudioError::internal("dry-run 未返回预览场景"))?;
        let diff: SceneDiff = dry.changed.clone();
        let tx_ms = round_ms(started.elapsed());

        // 2. Render the preview scene and diff it against the current scene
        //    render *before* committing. Resolution changes re-render the current
        //    scene at the new size so before/after stay comparable.
        let current_scene = self.store.scene().clone();
        let resolution_changed = current_scene.settings.width != preview_scene.settings.width
            || current_scene.settings.height != preview_scene.settings.height;
        let render_started = Instant::now();
        let pending_after = config.out_path("_pending_after.png");
        self.render_to_temp(&preview_scene, &pending_after)?;
        let (before_source, before_rendered) = self.prepare_before_source(
            config,
            &current_scene,
            preview_scene.settings.width,
            preview_scene.settings.height,
        )?;
        let pending_diff = config.out_path("_pending_diff.png");
        let image_diff = media::diff_png_files(&before_source, &pending_after, Some(&pending_diff))
            .map_err(StudioError::image_diff_failed)?;
        let render_ms = round_ms(render_started.elapsed());

        // 3. Commit through the real transaction (CAS re-checked, revision + 1,
        //    generation + 1, undo entry, redo cleared). The locked state is
        //    unchanged since the dry run.
        let mut commit_batch = batch.clone();
        commit_batch.dry_run = false;
        let outcome = self
            .store
            .apply(&commit_batch)
            .map_err(|error| StudioError::from_command(&error, revision_before, generation_before))?;
        let revision_after = outcome.revision;
        let generation_after = outcome.generation;

        // 4. Swap artifacts. The scene is committed at this point; a file error
        //    is surfaced as E_INTERNAL with a hint, never as "nothing changed".
        if let Err(message) = swap_commit_artifacts(config, &before_source, &pending_after, &pending_diff) {
            let message = format!("场景已提交到 revision {revision_after} · generation {generation_after}，但渲染产物写入失败：{message}");
            self.add_log(
                LogEntry::new(
                    "error",
                    "artifacts.write_failed",
                    format!("{message}；可再次执行 apply/undo 触发重渲染。"),
                )
                .with_revision(revision_after)
                .with_generation(generation_after)
                .with_revisions(revision_before, revision_after)
                .with_generations(generation_before, generation_after),
            );
            return Err(StudioError::internal(message)
                .hint("可再次执行 apply/undo 触发重渲染；/api/state 已是提交后的状态。"));
        }
        let _ = media::write_scene_json(self.store.scene(), &config.out_path("scene_after.json"));

        // 5. Counters, audit log and response (state + outcome + nested state).
        let apply_ms = round_ms(started.elapsed());
        self.applies += 1;
        self.last_apply_ms = Some(apply_ms);
        self.last_render_ms = Some(render_ms);
        let labels: Vec<String> = batch.ops.iter().map(short_op_label).collect();
        let ops_part = if labels.is_empty() {
            String::new()
        } else {
            format!("（{}）", labels.join(" · "))
        };
        let resolution_part = if resolution_changed {
            format!(
                "；分辨率 {}×{} → {}×{}（before 按新分辨率重渲染，保证 diff 同尺寸）",
                current_scene.settings.width,
                current_scene.settings.height,
                preview_scene.settings.width,
                preview_scene.settings.height
            )
        } else {
            String::new()
        };
        let mut entry = LogEntry::new(
            "success",
            "apply",
            format!(
                "已应用 {} 个操作{ops_part}；revision {revision_before} → {revision_after}，generation {generation_before} → {generation_after}；事务 {tx_ms} ms，渲染与差异 {render_ms} ms，视觉差异 {}/{} 像素（{:.3}%）{resolution_part}。",
                batch.ops.len(),
                image_diff.changed_pixels,
                image_diff.total_pixels,
                image_diff.changed_ratio * 100.0
            ),
        )
        .with_revision(revision_after)
        .with_generation(generation_after)
        .with_ops(batch.ops.len())
        .with_revisions(revision_before, revision_after)
        .with_generations(generation_before, generation_after)
        .with_apply_ms(apply_ms)
        .with_render_ms(render_ms)
        .with_image_diff(&image_diff);
        if let Some(prompt) = &prompt {
            entry = entry.with_prompt(&truncate_chars(prompt, 160));
        }
        self.add_log(entry);

        let state_only = self.state_json();
        let mut response = state_only.clone();
        if let Value::Object(map) = &mut response {
            map.insert(
                "outcome".to_string(),
                json!({
                    "kind": "apply",
                    "dry_run": false,
                    "applied_ops": batch.ops.len(),
                    "revision_before": revision_before,
                    "revision_after": revision_after,
                    "generation_before": generation_before,
                    "generation_after": generation_after,
                    "diff": diff,
                    "resolution_changed": resolution_changed,
                    "before_rendered": before_rendered,
                    "apply_ms": apply_ms,
                    "tx_ms": tx_ms,
                    "render_ms": render_ms,
                    "image_diff": image_diff,
                    "artifacts": artifacts_json(config),
                }),
            );
            map.insert("state".to_string(), state_only);
        }
        Ok(response)
    }

    /// Handles `POST /api/undo` (see [`Self::navigate_history`]).
    pub fn undo(&mut self) -> Result<Value, StudioError> {
        let config = self.config.clone();
        let result = self.navigate_history(HistoryKind::Undo, &config);
        if result.is_err() {
            cleanup_pending(&config);
        }
        result
    }

    /// Handles `POST /api/redo` (same response shape as undo; `store.redo()`).
    pub fn redo(&mut self) -> Result<Value, StudioError> {
        let config = self.config.clone();
        let result = self.navigate_history(HistoryKind::Redo, &config);
        if result.is_err() {
            cleanup_pending(&config);
        }
        result
    }

    fn navigate_history(&mut self, kind: HistoryKind, config: &Config) -> Result<Value, StudioError> {
        let started = Instant::now();
        let revision_before = self.store.revision();
        let generation_before = self.store.generation();
        let available = match kind {
            HistoryKind::Undo => self.store.can_undo(),
            HistoryKind::Redo => self.store.can_redo(),
        };
        if !available {
            let mut error = StudioError::new(409, kind.empty_code(), kind.empty_message()).hint(kind.empty_hint());
            error.extra.push(("current_revision".to_string(), json!(revision_before)));
            error.extra.push(("current_generation".to_string(), json!(generation_before)));
            return Err(error);
        }

        // Probe on a clone so a render failure leaves the real store intact.
        let mut probe = self.store.clone();
        let probe_result = match kind {
            HistoryKind::Undo => probe.undo(),
            HistoryKind::Redo => probe.redo(),
        };
        probe_result.map_err(|error| StudioError::from_command(&error, revision_before, generation_before))?;
        let restored = probe.scene().clone();

        let render_started = Instant::now();
        let pending_after = config.out_path("_pending_after.png");
        self.render_to_temp(&restored, &pending_after)?;
        let pending_diff = config.out_path("_pending_diff.png");
        media::diff_png_files(&pending_after, &pending_after, Some(&pending_diff))
            .map_err(StudioError::image_diff_failed)?;
        // Optional stat: the visual delta of this history step (old after →
        // restored scene). Omitted when the resolution differs.
        let old_after = config.out_path("after.png");
        let visual_delta = if media::file_exists_nonempty(&old_after) {
            media::diff_png_files(&old_after, &pending_after, None).ok()
        } else {
            None
        };
        let render_ms = round_ms(render_started.elapsed());

        // Commit the real history navigation (same locked state the probe saw).
        let diff = match kind {
            HistoryKind::Undo => self.store.undo(),
            HistoryKind::Redo => self.store.redo(),
        }
        .map_err(|error| StudioError::from_command(&error, self.store.revision(), self.store.generation()))?;
        let revision_after = self.store.revision();
        let generation_after = self.store.generation();

        // Artifacts: before == after == restored scene; diff = empty highlight.
        if let Err(message) = swap_history_artifacts(config, &pending_after, &pending_diff) {
            let message = format!("场景已{}到 revision {revision_after} · generation {generation_after}，但渲染产物写入失败：{message}", kind.outcome_kind());
            self.add_log(
                LogEntry::new(
                    "error",
                    "artifacts.write_failed",
                    format!("{message}；可再次执行 undo/redo/apply 触发重渲染。"),
                )
                .with_revision(revision_after)
                .with_generation(generation_after)
                .with_revisions(revision_before, revision_after)
                .with_generations(generation_before, generation_after),
            );
            return Err(StudioError::internal(message)
                .hint("可再次执行 undo/redo/apply 触发重渲染；/api/state 已是操作后的状态。"));
        }
        let _ = media::write_scene_json(self.store.scene(), &config.out_path("scene_after.json"));

        let duration_ms = round_ms(started.elapsed());
        let undo_depth = self.store.undo_depth();
        let can_redo = self.store.can_redo();
        match kind {
            HistoryKind::Undo => {
                self.undos += 1;
                self.last_undo_ms = Some(duration_ms);
                self.last_render_ms = Some(render_ms);
                self.add_log(
                    LogEntry::new(
                        "warn",
                        "undo",
                        format!(
                            "已撤销上一变更：revision {revision_before} → {revision_after}，generation {generation_before} → {generation_after}；剩余撤销快照 {undo_depth}，可重做 {can_redo}；渲染与差异 {render_ms} ms。"
                        ),
                    )
                    .with_revision(revision_after)
                    .with_generation(generation_after)
                    .with_revisions(revision_before, revision_after)
                    .with_generations(generation_before, generation_after)
                    .with_undo_ms(duration_ms)
                    .with_undo_depth(undo_depth)
                    .with_render_ms(render_ms),
                );
            }
            HistoryKind::Redo => {
                self.redos += 1;
                self.last_redo_ms = Some(duration_ms);
                self.last_render_ms = Some(render_ms);
                self.add_log(
                    LogEntry::new(
                        "info",
                        "redo",
                        format!(
                            "已重做上一撤销：revision {revision_before} → {revision_after}，generation {generation_before} → {generation_after}；撤销深度 {undo_depth}，可重做 {can_redo}；渲染与差异 {render_ms} ms。"
                        ),
                    )
                    .with_revision(revision_after)
                    .with_generation(generation_after)
                    .with_revisions(revision_before, revision_after)
                    .with_generations(generation_before, generation_after)
                    .with_redo_ms(duration_ms)
                    .with_undo_depth(undo_depth)
                    .with_render_ms(render_ms),
                );
            }
        }

        let state_only = self.state_json();
        let mut response = state_only.clone();
        if let Value::Object(map) = &mut response {
            let mut outcome = json!({
                "kind": kind.outcome_kind(),
                "revision_before": revision_before,
                "revision_after": revision_after,
                "generation_before": generation_before,
                "generation_after": generation_after,
                "diff": diff,
                "render_ms": render_ms,
                "undo_depth": undo_depth,
                "can_redo": can_redo,
                "artifacts": artifacts_json(config),
            });
            outcome[kind.duration_field()] = json!(duration_ms);
            if let Some(image_diff) = visual_delta {
                outcome["image_diff"] = json!(image_diff);
            }
            map.insert("outcome".to_string(), outcome);
            map.insert("state".to_string(), state_only);
        }
        Ok(response)
    }

    /// Handles `POST /api/checkpoint`: snapshot the current scene in memory.
    ///
    /// Does not change the scene, revision, generation, undo/redo stacks or the
    /// currently selected model; only the audit log gains a `checkpoint` entry.
    /// Capacity is [`CHECKPOINT_LIMIT`] with FIFO eviction of the oldest entry.
    pub fn create_checkpoint(&mut self, request: CheckpointRequest) -> Value {
        let revision = self.store.revision();
        let generation = self.store.generation();
        self.checkpoint_seq += 1;
        let id = format!("cp-{}", self.checkpoint_seq);
        let label = request
            .label
            .unwrap_or_else(|| format!("rev {revision} · gen {generation}"));
        let evicted = if self.checkpoints.len() >= CHECKPOINT_LIMIT {
            self.checkpoints.first().map(|checkpoint| checkpoint.id.clone())
        } else {
            None
        };
        let checkpoint = Checkpoint {
            id: id.clone(),
            label: label.clone(),
            revision,
            generation,
            scene: self.store.scene().clone(),
        };
        self.checkpoints.push(checkpoint);
        while self.checkpoints.len() > CHECKPOINT_LIMIT {
            self.checkpoints.remove(0);
        }
        let eviction_note = evicted
            .map(|id| format!("；容量 {CHECKPOINT_LIMIT} 已满，最早检查点 {id} 被 FIFO 淘汰"))
            .unwrap_or_default();
        self.add_log(
            LogEntry::new(
                "info",
                "checkpoint",
                format!(
                    "已创建检查点 {id}（{label}）：revision {revision} · generation {generation}；内存快照（容量 {CHECKPOINT_LIMIT}，FIFO），不改变 revision/generation/undo/redo{eviction_note}。"
                ),
            )
            .with_revision(revision)
            .with_generation(generation)
            .with_checkpoint(&id),
        );

        let state_only = self.state_json();
        let mut response = state_only.clone();
        if let Value::Object(map) = &mut response {
            map.insert(
                "checkpoint".to_string(),
                json!({"id": id, "label": label, "revision": revision, "generation": generation}),
            );
            map.insert("state".to_string(), state_only);
        }
        response
    }

    /// Handles `POST /api/restore`: commit a checkpoint snapshot through
    /// `SceneStore::restore` (revision = current + 1, generation + 1, redo
    /// cleared, previous state undoable) and refresh the render artifacts.
    pub fn restore(&mut self, checkpoint_id: &str) -> Result<Value, StudioError> {
        let config = self.config.clone();
        let result = self.restore_inner(checkpoint_id, &config);
        if result.is_err() {
            cleanup_pending(&config);
        }
        result
    }

    fn restore_inner(&mut self, checkpoint_id: &str, config: &Config) -> Result<Value, StudioError> {
        let started = Instant::now();
        let revision_before = self.store.revision();
        let generation_before = self.store.generation();
        let Some(checkpoint) = self.checkpoints.iter().find(|checkpoint| checkpoint.id == checkpoint_id).cloned() else {
            let mut error = StudioError::checkpoint_not_found(checkpoint_id);
            error.extra.push(("current_revision".to_string(), json!(revision_before)));
            error.extra.push(("current_generation".to_string(), json!(generation_before)));
            return Err(error);
        };

        let current_scene = self.store.scene().clone();
        // Probe the restore on a clone: validation, the new revision/generation
        // and the rendered scene are all known before the real store changes.
        let mut probe = self.store.clone();
        probe
            .restore(checkpoint.scene.clone())
            .map_err(|error| StudioError::from_command(&error, revision_before, generation_before))?;
        let restored_scene = probe.scene().clone();
        let diff = current_scene.diff(&restored_scene);
        let resolution_changed = current_scene.settings.width != restored_scene.settings.width
            || current_scene.settings.height != restored_scene.settings.height;
        let tx_ms = round_ms(started.elapsed());

        let render_started = Instant::now();
        let pending_after = config.out_path("_pending_after.png");
        self.render_to_temp(&restored_scene, &pending_after)?;
        let (before_source, before_rendered) = self.prepare_before_source(
            config,
            &current_scene,
            restored_scene.settings.width,
            restored_scene.settings.height,
        )?;
        let pending_diff = config.out_path("_pending_diff.png");
        let image_diff = media::diff_png_files(&before_source, &pending_after, Some(&pending_diff))
            .map_err(StudioError::image_diff_failed)?;
        let render_ms = round_ms(render_started.elapsed());

        // Commit the real restore: content adopted, revision = current + 1,
        // generation + 1, redo cleared, previous state pushed on the undo stack.
        self.store
            .restore(checkpoint.scene.clone())
            .map_err(|error| StudioError::from_command(&error, revision_before, generation_before))?;
        let revision_after = self.store.revision();
        let generation_after = self.store.generation();

        if let Err(message) = swap_commit_artifacts(config, &before_source, &pending_after, &pending_diff) {
            let message = format!("检查点已恢复（revision {revision_after} · generation {generation_after}），但渲染产物写入失败：{message}");
            self.add_log(
                LogEntry::new(
                    "error",
                    "artifacts.write_failed",
                    format!("{message}；可再次执行 restore/undo/apply 触发重渲染。"),
                )
                .with_revision(revision_after)
                .with_generation(generation_after)
                .with_revisions(revision_before, revision_after)
                .with_generations(generation_before, generation_after)
                .with_checkpoint(&checkpoint.id),
            );
            return Err(StudioError::internal(message)
                .hint("可再次执行 restore/undo/apply 触发重渲染；/api/state 已是恢复后的状态。"));
        }
        let _ = media::write_scene_json(self.store.scene(), &config.out_path("scene_after.json"));

        let duration_ms = round_ms(started.elapsed());
        self.restores += 1;
        self.last_restore_ms = Some(duration_ms);
        self.last_render_ms = Some(render_ms);
        let resolution_part = if resolution_changed {
            format!(
                "；分辨率 {}×{} → {}×{}（before 按恢复目标分辨率重渲染）",
                current_scene.settings.width,
                current_scene.settings.height,
                restored_scene.settings.width,
                restored_scene.settings.height
            )
        } else {
            String::new()
        };
        self.add_log(
            LogEntry::new(
                "success",
                "restore",
                format!(
                    "已恢复检查点 {}（{}）：revision {revision_before} → {revision_after}，generation {generation_before} → {generation_after}（revision 前进，可 undo）；事务 {tx_ms} ms，渲染与差异 {render_ms} ms，视觉差异 {}/{} 像素（{:.3}%）{resolution_part}。",
                    checkpoint.id,
                    checkpoint.label,
                    image_diff.changed_pixels,
                    image_diff.total_pixels,
                    image_diff.changed_ratio * 100.0
                ),
            )
            .with_revision(revision_after)
            .with_generation(generation_after)
            .with_revisions(revision_before, revision_after)
            .with_generations(generation_before, generation_after)
            .with_restore_ms(duration_ms)
            .with_render_ms(render_ms)
            .with_image_diff(&image_diff)
            .with_checkpoint(&checkpoint.id),
        );

        let state_only = self.state_json();
        let mut response = state_only.clone();
        if let Value::Object(map) = &mut response {
            map.insert(
                "outcome".to_string(),
                json!({
                    "kind": "restore",
                    "checkpoint": checkpoint.summary_json(),
                    // Convenience alias read by the v2 frontend (`outcome.checkpoint_label ?? id`).
                    "checkpoint_label": checkpoint.label,
                    "revision_before": revision_before,
                    "revision_after": revision_after,
                    "generation_before": generation_before,
                    "generation_after": generation_after,
                    "diff": diff,
                    "resolution_changed": resolution_changed,
                    "before_rendered": before_rendered,
                    "restore_ms": duration_ms,
                    "tx_ms": tx_ms,
                    "render_ms": render_ms,
                    "image_diff": image_diff,
                    "artifacts": artifacts_json(config),
                }),
            );
            map.insert("state".to_string(), state_only);
        }
        Ok(response)
    }

    /// Validates and switches the model used by subsequent `/api/prompt` calls.
    ///
    /// Only `status == "ready"` catalog entries are accepted. Switching never
    /// changes the scene, revision, generation, undo/redo or checkpoints; a
    /// successful switch appends a `model.switch` audit entry.
    pub fn switch_model(&mut self, id: &str) -> Result<Value, StudioError> {
        // Validate first: unknown → 404 E_MODEL_NOT_FOUND; not ready → 409 E_MODEL_NOT_READY.
        let _selection = models::selection_for(&self.config, id)?;
        let old = self.selected_model_id.clone();
        if old != id {
            self.selected_model_id = id.to_string();
            let info = self.current_model_info();
            let revision = self.store.revision();
            let generation = self.store.generation();
            self.add_log(
                LogEntry::new(
                    "info",
                    "model.switch",
                    format!(
                        "已切换模型：{old} → {}（provider={}，model={}）；之后 /api/prompt 使用新模型；scene/revision/generation/undo/checkpoint 不变。",
                        info.id, info.provider, info.model
                    ),
                )
                .with_revision(revision)
                .with_generation(generation)
                .with_provider(&info.provider, &info.model),
            );
        }
        Ok(self.models_json())
    }
}

/// Truncated audit prompt helper.
pub fn audit_prompt(prompt: &str) -> String {
    truncate_chars(prompt, 160)
}

/// Brief, stable description of the semantic diff.
pub fn diff_summary(diff: &SceneDiff) -> String {
    diff_brief(diff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{parse_cli, CliParse, EnvInputs, ProviderMode};
    use nx_commands::CommandBatch;
    use nx_scene::Scene;

    const MINIMAL_SCENE_JSON: &str = include_str!("../../../examples/nx/minimal_scene.json");

    fn minimal_scene() -> Scene {
        Scene::from_json_str(MINIMAL_SCENE_JSON).expect("embedded minimal scene")
    }

    fn config_for(env: EnvInputs, args: &[&str]) -> Config {
        let args: Vec<String> = args.iter().map(|item| item.to_string()).collect();
        match parse_cli(&args, &env).expect("default config") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        }
    }

    fn state_for_tests() -> StudioState {
        StudioState::new(Arc::new(config_for(EnvInputs::default(), &[])), SceneStore::new(minimal_scene()))
    }

    fn live_state_for_tests() -> StudioState {
        let env = EnvInputs {
            deepseek_api_key: Some("sk-test-only".to_string()),
            ..Default::default()
        };
        StudioState::new(Arc::new(config_for(env, &[])), SceneStore::new(minimal_scene()))
    }

    /// State whose out-dir is an empty scratch directory (so "nothing was
    /// rendered" assertions are not affected by real server artifacts).
    fn state_with_scratch_out(tag: &str) -> StudioState {
        let out = crate::config::engine_root()
            .join("out")
            .join("studio")
            .join("_unit_tests")
            .join(format!(
                "{tag}_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
        let args = vec!["--out-dir".to_string(), out.to_string_lossy().to_string()];
        let config = match parse_cli(&args, &EnvInputs::default()).expect("config parses") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        };
        StudioState::new(Arc::new(config), SceneStore::new(minimal_scene()))
    }

    fn apply_request(batch_json: &str, prompt: Option<&str>) -> ApplyRequest {
        ApplyRequest {
            batch: CommandBatch::parse(batch_json).expect("test batch parses"),
            prompt: prompt.map(str::to_string),
        }
    }

    #[test]
    fn iso8601_formats_known_instants() {
        assert_eq!(iso8601_from_duration(Duration::from_secs(0)), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            iso8601_from_duration(Duration::from_secs(10_957 * 86_400)),
            "2000-01-01T00:00:00.000Z"
        );
        assert_eq!(
            iso8601_from_duration(Duration::from_secs(1_700_000_000)),
            "2023-11-14T22:13:20.000Z"
        );
        assert_eq!(
            iso8601_from_duration(Duration::from_millis(1_700_000_000_123)),
            "2023-11-14T22:13:20.123Z"
        );
        let now = iso8601_now();
        assert_eq!(now.len(), 24, "unexpected timestamp: {now}");
        assert!(now.ends_with('Z'));
        assert_eq!(&now[4..5], "-");
        assert_eq!(&now[10..11], "T");
    }

    #[test]
    fn round_ms_keeps_two_decimals() {
        assert_eq!(round_ms(Duration::from_micros(280)), 0.28);
        assert_eq!(round_ms(Duration::from_micros(0)), 0.0);
        assert_eq!(round_ms(Duration::from_millis(1234)), 1234.0);
    }

    #[test]
    fn scene_summary_reflects_the_real_scene() {
        let scene = minimal_scene();
        let summary = scene_summary(&scene, 0, "examples/nx/minimal_scene.json");
        assert_eq!(summary["id"], "examples/nx/minimal_scene.json");
        assert_eq!(summary["title"], "Minimal Scene");
        assert_eq!(summary["revision"], 0);
        assert_eq!(summary["entities"], 5);
        assert_eq!(summary["materials"], 3);
        assert_eq!(summary["entity_ids"], json!(["camera", "ground", "hero_cube", "steel_sphere", "sun"]));
        assert_eq!(summary["material_ids"], json!(["ground", "red_metal", "steel"]));
        assert_eq!(summary["hero"], "hero_cube");
        assert_eq!(summary["light"]["id"], "sun");
        assert_eq!(summary["light"]["type"], "directional");
        assert_eq!(summary["light"]["color"], json!([1.0, 0.93, 0.84]));
        assert_eq!(summary["light"]["intensity"], 10000.0);
        assert_eq!(summary["active_camera"], "camera");
        assert_eq!(summary["resolution"], json!({"width": 640, "height": 360}));
    }

    #[test]
    fn scene_title_is_derived_from_the_file_stem() {
        assert_eq!(scene_title("examples/nx/minimal_scene.json"), "Minimal Scene");
        assert_eq!(scene_title("out/studio/scene_after.json"), "Scene After");
        assert_eq!(scene_title("warm-scene.json"), "Warm Scene");
    }

    #[test]
    fn new_state_logs_startup_and_renders_contract_fields() {
        let state = state_for_tests();
        assert_eq!(state.store.revision(), 0);
        assert_eq!(state.store.generation(), 0);
        assert_eq!(state.log.len(), 3);
        assert_eq!(state.log[0].event, "studio.start");
        assert_eq!(state.log[0].seq, 1);
        assert_eq!(state.log[1].event, "studio.mode");
        assert_eq!(state.log[2].event, "studio.models");
        assert_eq!(state.selected_model_id, "mock");
        assert!(state.log[0].at.ends_with('Z'));

        let payload = state.state_json();
        assert_eq!(payload["revision"], 0);
        assert_eq!(payload["generation"], 0);
        assert_eq!(payload["files"]["before"], "/files/before.png");
        assert_eq!(payload["files"]["after"], "/files/after.png");
        assert_eq!(payload["files"]["diff"], "/files/diff.png");
        assert_eq!(payload["can_undo"], false);
        assert_eq!(payload["can_redo"], false);
        assert_eq!(payload["undo_depth"], 0);
        assert_eq!(payload["undo_limit"], UNDO_LIMIT);
        assert_eq!(payload["model"]["id"], "mock");
        assert_eq!(payload["model"]["provider"], "mock");
        assert_eq!(payload["model"]["mode"], "mock");
        assert_eq!(payload["checkpoints"], json!([]));
        assert_eq!(payload["checkpoint_limit"], CHECKPOINT_LIMIT);
        assert_eq!(payload["usage"]["requests"], 0);
        assert_eq!(payload["usage"]["attempts"], 0);
        assert_eq!(payload["server"]["api_version"], 2);
        assert_eq!(payload["server"]["contract"], "studio-v0");
        assert_eq!(payload["server"]["host"], "127.0.0.1");
        assert_eq!(payload["metrics"]["applies"], 0);
        assert_eq!(payload["metrics"]["undos"], 0);
        assert_eq!(payload["metrics"]["redos"], 0);
        assert_eq!(payload["metrics"]["restores"], 0);
        assert!(payload["log"].as_array().map(|log| log.len()) == Some(3));
        // `media` is deliberately omitted: the frontend falls back to `files`.
        assert!(payload.get("media").is_none());
    }

    #[test]
    fn scene_json_contains_full_scene_history_and_checkpoints() {
        let mut state = state_for_tests();
        let scene = state.scene_json();
        assert_eq!(scene["revision"], 0);
        assert_eq!(scene["generation"], 0);
        assert_eq!(scene["scene"]["entities"].as_object().map(|map| map.len()), Some(5));
        assert_eq!(scene["scene"]["settings"]["width"], 640);
        assert_eq!(scene["scene"]["entities"]["hero_cube"]["name"], "Hero Cube");
        assert_eq!(scene["history"], json!({"can_undo": false, "can_redo": false, "undo_depth": 0}));
        assert_eq!(scene["checkpoints"], json!([]));
        assert_eq!(scene["undo_limit"], UNDO_LIMIT);
        assert_eq!(scene["checkpoint_limit"], CHECKPOINT_LIMIT);

        let _ = state.create_checkpoint(CheckpointRequest::default());
        let scene = state.scene_json();
        assert_eq!(scene["checkpoints"].as_array().map(Vec::len), Some(1));
        assert_eq!(scene["checkpoints"][0]["id"], "cp-1");
        assert_eq!(scene["checkpoints"][0]["revision"], 0);
        assert_eq!(scene["checkpoints"][0]["generation"], 0);
        assert_eq!(scene["revision"], 0, "checkpoint does not move revision");
        assert_eq!(scene["generation"], 0, "checkpoint does not move generation");
    }

    #[test]
    fn log_is_capped_and_keeps_monotonic_sequence_numbers() {
        let mut state = state_for_tests();
        for index in 0..(LOG_LIMIT + 10) {
            state.add_log(LogEntry::new("info", "test", format!("entry {index}")));
        }
        assert_eq!(state.log.len(), LOG_LIMIT);
        assert_eq!(state.log_seq as usize, 3 + LOG_LIMIT + 10);
        assert_eq!(state.log.first().map(|entry| entry.seq), Some(14));
        assert_eq!(state.log.last().map(|entry| entry.seq), Some(state.log_seq));
        let payload = state.state_json();
        assert_eq!(payload["log"].as_array().map(Vec::len), Some(LOG_LIMIT));
    }

    #[test]
    fn log_entry_optional_fields_are_omitted_when_unset() {
        let entry = LogEntry::new("info", "evt", "msg");
        let value = serde_json::to_value(&entry).expect("serialize entry");
        let object = value.as_object().expect("object");
        for key in [
            "revision", "generation", "ops", "apply_ms", "prompt", "image_diff", "provider",
            "render_ms", "redo_ms", "restore_ms", "checkpoint", "undo_ms",
        ] {
            assert!(!object.contains_key(key), "{key} should be omitted");
        }
        let entry = LogEntry::new("success", "apply", "msg")
            .with_revision(1)
            .with_generation(2)
            .with_ops(3)
            .with_revisions(0, 1)
            .with_generations(1, 2)
            .with_apply_ms(12.5)
            .with_redo_ms(2.0)
            .with_restore_ms(3.0)
            .with_checkpoint("cp-1")
            .with_prompt("warm");
        let value = serde_json::to_value(&entry).expect("serialize entry");
        assert_eq!(value["revision"], 1);
        assert_eq!(value["generation"], 2);
        assert_eq!(value["ops"], 3);
        assert_eq!(value["revision_before"], 0);
        assert_eq!(value["revision_after"], 1);
        assert_eq!(value["generation_before"], 1);
        assert_eq!(value["generation_after"], 2);
        assert_eq!(value["apply_ms"], 12.5);
        assert_eq!(value["redo_ms"], 2.0);
        assert_eq!(value["restore_ms"], 3.0);
        assert_eq!(value["checkpoint"], "cp-1");
        assert_eq!(value["prompt"], "warm");
        assert!(value.get("undo_ms").is_none());
        assert!(value.get("undo_depth").is_none());
    }

    #[test]
    fn audit_prompt_truncates_to_160_chars() {
        let long = "暖".repeat(300);
        let short = audit_prompt(&long);
        assert_eq!(short.chars().count(), 160);
        assert!(short.ends_with('…'));
        assert_eq!(audit_prompt("warm"), "warm");
    }

    #[test]
    fn checkpoints_are_memory_snapshots_with_default_label_and_fifo_capacity() {
        let mut state = state_for_tests();
        let before = state.state_json();

        // Default label when the body is empty.
        let response = state.create_checkpoint(CheckpointRequest::default());
        assert_eq!(response["checkpoint"]["id"], "cp-1");
        assert_eq!(response["checkpoint"]["revision"], 0);
        assert_eq!(response["checkpoint"]["generation"], 0);
        assert_eq!(response["checkpoint"]["label"], "rev 0 · gen 0");
        assert_eq!(response["state"]["checkpoints"].as_array().map(Vec::len), Some(1));
        assert_eq!(response["revision"], before["revision"]);
        assert_eq!(response["generation"], before["generation"]);
        assert_eq!(response["can_undo"], before["can_undo"]);
        assert_eq!(response["can_redo"], before["can_redo"]);
        assert_eq!(response["log"].as_array().map(Vec::len), Some(4));
        assert_eq!(response["log"][3]["event"], "checkpoint");
        assert_eq!(response["log"][3]["checkpoint"], "cp-1");

        // Custom label.
        let response = state.create_checkpoint(CheckpointRequest {
            label: Some("before edit".to_string()),
        });
        assert_eq!(response["checkpoint"]["id"], "cp-2");
        assert_eq!(response["checkpoint"]["label"], "before edit");

        // Fill past capacity: oldest entries are evicted FIFO; ids are monotonic.
        for index in 0..(CHECKPOINT_LIMIT + 5) {
            let response = state.create_checkpoint(CheckpointRequest {
                label: Some(format!("fill {index}")),
            });
            assert_eq!(response["checkpoint"]["id"], format!("cp-{}", index + 3));
        }
        assert_eq!(state.checkpoints.len(), CHECKPOINT_LIMIT);
        assert_eq!(state.checkpoints.first().map(|cp| cp.id.as_str()), Some("cp-8"));
        assert_eq!(
            state.checkpoints.last().map(|cp| cp.id.as_str()),
            Some(format!("cp-{}", 2 + CHECKPOINT_LIMIT + 5).as_str())
        );
        assert_eq!(state.store.revision(), 0);
        assert_eq!(state.store.generation(), 0);
        let scene = state.scene_json();
        assert_eq!(scene["checkpoints"].as_array().map(Vec::len), Some(CHECKPOINT_LIMIT));
    }

    #[test]
    fn restore_of_unknown_checkpoint_is_a_404_without_touching_state() {
        let mut state = state_for_tests();
        let before = state.state_json();
        let error = state.restore("cp-999").unwrap_err();
        assert_eq!(error.status, 404);
        assert_eq!(error.code, "E_CHECKPOINT_NOT_FOUND");
        let body = error.to_json();
        assert_eq!(body["checkpoint"], "cp-999");
        assert_eq!(body["current_revision"], 0);
        assert_eq!(body["current_generation"], 0);
        assert_eq!(state.state_json(), before);
        assert_eq!(state.store.revision(), 0);
        assert_eq!(state.store.generation(), 0);
    }

    #[test]
    fn empty_history_and_redo_stacks_return_structured_409s() {
        let mut state = state_for_tests();
        let before = state.state_json();

        let error = state.undo().unwrap_err();
        assert_eq!(error.status, 409);
        assert_eq!(error.code, "C_NO_UNDO");
        let body = error.to_json();
        assert_eq!(body["current_revision"], 0);
        assert_eq!(body["current_generation"], 0);
        assert!(body["hint"].as_str().unwrap_or("").contains("撤销"));

        let error = state.redo().unwrap_err();
        assert_eq!(error.status, 409);
        assert_eq!(error.code, "C_NO_REDO");
        let body = error.to_json();
        assert_eq!(body["current_revision"], 0);
        assert_eq!(body["current_generation"], 0);
        assert!(body["hint"].as_str().unwrap_or("").contains("撤销"));

        assert_eq!(state.state_json(), before);
    }

    #[test]
    fn apply_cas_failures_happen_before_any_render_and_leave_state_untouched() {
        let mut state = state_with_scratch_out("cas");
        let before = state.state_json();

        // Stale generation: revision matches (0), generation does not (99 != 0).
        let request = apply_request(
            r#"{"expected_revision": 0, "expected_generation": 99, "dry_run": false, "ops": [{"op": "rename", "id": "hero_cube", "name": "Nope"}]}"#,
            Some("stale generation"),
        );
        let error = state.apply_batch(request).unwrap_err();
        assert_eq!(error.status, 409);
        assert_eq!(error.code, "C_GENERATION");
        let body = error.to_json();
        assert_eq!(body["path"], "expected_generation");
        assert_eq!(body["current_revision"], 0);
        assert_eq!(body["current_generation"], 0);
        assert_eq!(state.state_json(), before);

        // Stale revision: revision is checked before generation.
        let request = apply_request(
            r#"{"expected_revision": 5, "expected_generation": 0, "dry_run": false, "ops": [{"op": "rename", "id": "hero_cube", "name": "Nope"}]}"#,
            None,
        );
        let error = state.apply_batch(request).unwrap_err();
        assert_eq!(error.status, 409);
        assert_eq!(error.code, "C_REVISION");
        assert_eq!(error.to_json()["path"], "expected_revision");
        assert_eq!(state.state_json(), before);

        // Invalid op fails validation before any render too.
        let request = apply_request(
            r#"{"expected_revision": 0, "expected_generation": 0, "ops": [{"op": "delete", "id": "ghost"}]}"#,
            None,
        );
        let error = state.apply_batch(request).unwrap_err();
        assert_eq!(error.status, 422);
        assert_eq!(error.code, "C_MISSING");
        assert_eq!(error.to_json()["op_index"], 0);
        assert_eq!(state.state_json(), before);

        // Nothing was rendered or written to the out dir by these failures.
        assert!(!state.config.out_path("before.png").exists());
    }

    #[test]
    fn model_switch_validates_readiness_and_never_touches_scene_or_history() {
        let mut state = state_for_tests();
        let before = state.state_json();

        // No-op switch to the current mock: succeeds and adds no log entry.
        let models = state.switch_model("mock").expect("mock ready");
        assert_eq!(models["current"]["id"], "mock");
        assert_eq!(models["current"]["provider"], "mock");
        assert_eq!(models["current"]["status"], "ready");
        assert_eq!(state.state_json(), before);

        // DeepSeek is not configured in mock mode -> 409, no changes.
        let error = state.switch_model("deepseek/deepseek-flash").unwrap_err();
        assert_eq!(error.status, 409);
        assert_eq!(error.code, "E_MODEL_NOT_READY");
        let body = error.to_json();
        assert_eq!(body["status"], "not_configured");
        assert!(body["reason"].as_str().unwrap_or("").contains("DEEPSEEK_API_KEY"));
        assert_eq!(state.selected_model_id, "mock");
        assert_eq!(state.state_json(), before);

        // Local placeholders are interface_only -> 409, never selectable.
        let error = state.switch_model("local/qwen2.5-0.5b-instruct").unwrap_err();
        assert_eq!(error.status, 409);
        assert_eq!(error.to_json()["status"], "interface_only");
        assert_eq!(state.selected_model_id, "mock");

        // Unknown id -> 404.
        let error = state.switch_model("nope/x").unwrap_err();
        assert_eq!(error.status, 404);
        assert_eq!(error.code, "E_MODEL_NOT_FOUND");
        assert_eq!(state.selected_model_id, "mock");

        // No scene/revision/generation/undo/log changes from the failed switches.
        assert_eq!(state.state_json(), before);
        assert_eq!(state.store.revision(), 0);
        assert_eq!(state.store.generation(), 0);
    }

    #[test]
    fn live_state_can_switch_between_deepseek_and_mock() {
        let mut state = live_state_for_tests();
        assert_eq!(state.selected_model_id, "deepseek/deepseek-flash");
        assert_eq!(state.current_model_info().provider, "deepseek");
        assert_eq!(state.current_model_info().id, "deepseek/deepseek-flash");

        let models = state.models_json();
        assert_eq!(models["current"]["id"], "deepseek/deepseek-flash");
        let flash = models["models"]
            .as_array()
            .expect("models array")
            .iter()
            .find(|entry| entry["id"] == "deepseek/deepseek-flash")
            .expect("flash entry");
        assert_eq!(flash["status"], "ready");

        // Switch to deepseek-v4-pro: log gains one model.switch entry, nothing else moves.
        let revision_before = state.store.revision();
        let generation_before = state.store.generation();
        let log_before = state.log.len();
        let models = state.switch_model("deepseek/deepseek-v4-pro").expect("v4-pro ready");
        assert_eq!(models["current"]["id"], "deepseek/deepseek-v4-pro");
        assert_eq!(models["current"]["model"], "deepseek-v4-pro");
        assert_eq!(state.selected_model_id, "deepseek/deepseek-v4-pro");
        assert_eq!(state.current_model_info().model, "deepseek-v4-pro");
        assert_eq!(state.log.len(), log_before + 1);
        assert_eq!(state.log.last().map(|entry| entry.event.as_str()), Some("model.switch"));
        assert_eq!(state.log.last().map(|entry| entry.provider.as_deref()), Some(Some("deepseek")));
        assert_eq!(state.store.revision(), revision_before);
        assert_eq!(state.store.generation(), generation_before);
        assert_eq!(state.state_json()["model"]["id"], "deepseek/deepseek-v4-pro");

        // Switch to mock: provider selection becomes Mock.
        let models = state.switch_model("mock").expect("mock ready in live mode");
        assert_eq!(models["current"]["id"], "mock");
        assert_eq!(state.selected_model_id, "mock");
        let (mode, model) = state.provider_selection().expect("mock selection");
        assert!(matches!(mode, ProviderMode::Mock));
        assert_eq!(model, crate::mock_provider::MOCK_MODEL_ID);
        assert_eq!(state.current_model_info().provider, "mock");

        // Switch back to DeepSeek: provider selection is DeepSeek with a key.
        let _ = state.switch_model("deepseek/deepseek-flash").expect("flash ready");
        let (mode, model) = state.provider_selection().expect("deepseek selection");
        assert!(matches!(mode, ProviderMode::DeepSeek { .. }));
        assert_eq!(model, "deepseek-flash");
        assert_eq!(state.current_model_info().mode, "live");
        // Provider facts never leak the key.
        let rendered = format!("{:?}", state.current_model_info());
        assert!(!rendered.contains("sk-test-only"));
    }

    #[test]
    fn usage_counters_are_recorded_and_exposed() {
        let mut state = state_for_tests();
        let mut tokens = UsageTotals::default();
        tokens.record_usage(&nx_llm_api::Usage {
            input_tokens: Some(40),
            output_tokens: Some(9),
            reasoning_tokens: Some(3),
            cached_input_tokens: Some(7),
        });
        state.record_prompt_usage(2, &tokens);
        let usage = state.usage_json();
        assert_eq!(usage["requests"], 1);
        assert_eq!(usage["attempts"], 2);
        assert_eq!(usage["prompt_tokens"], 40);
        assert_eq!(usage["completion_tokens"], 9);
        assert_eq!(usage["reasoning_tokens"], 3);
        assert_eq!(usage["cached_tokens"], 7);
        assert_eq!(state.state_json()["usage"], usage);

        // Mock-style requests: counted, zero tokens.
        state.record_prompt_usage(1, &UsageTotals::default());
        let usage = state.usage_json();
        assert_eq!(usage["requests"], 2);
        assert_eq!(usage["attempts"], 3);
        assert_eq!(usage["prompt_tokens"], 40);

        // Usage accounting does not touch scene/revision/generation/log.
        assert_eq!(state.store.revision(), 0);
        assert_eq!(state.store.generation(), 0);
        assert_eq!(state.log.len(), 3);
    }

    #[test]
    fn models_json_and_selection_keep_mock_default_in_mock_mode() {
        let state = state_for_tests();
        let models = state.models_json();
        assert_eq!(models["current"]["id"], "mock");
        assert_eq!(models["current"]["provider"], "mock");
        assert_eq!(models["current"]["status"], "ready");
        let entries = models["models"].as_array().expect("models array");
        let ids: Vec<&str> = entries.iter().filter_map(|entry| entry["id"].as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "mock",
                "deepseek/deepseek-flash",
                "deepseek/deepseek-v4-pro",
                "local/qwen2.5-0.5b-instruct",
                "local/deepseek-r1-distill-qwen-1.5b",
            ]
        );
        let (mode, model) = state.provider_selection().expect("mock selection");
        assert!(matches!(mode, ProviderMode::Mock));
        assert_eq!(model, crate::mock_provider::MOCK_MODEL_ID);
    }
}
