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

use crate::body::{ApplyRequest, CheckpointRequest, RuntimeControlAction};
use crate::config::{
    Config, API_VERSION, CHECKPOINT_LIMIT, CONTRACT, LOG_LIMIT, SERVER_VERSION, UNDO_LIMIT,
    WARM_BATCH_LABEL,
};
use crate::error::StudioError;
use crate::media;
use crate::models::{self, ModelInfo};
use crate::persistence::{self, PersistedCheckpoint, PersistedState, PersistenceInfo, STATE_VERSION};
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
///
/// `Deserialize` is derived so the last [`LOG_LIMIT`] entries can be persisted
/// in the project state file and restored on startup; all optional fields are
/// skipped when `None` and default to `None` when missing from older files.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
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
pub(crate) fn scene_title(scene_label: &str) -> String {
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

// ── runtime preview (P2-1 runtime) ───────────────────────────────────────────

/// Reason string used when the current scene cannot be previewed at runtime:
/// it has no `runtime` block, no entity `motion` and no entity `animator`
/// (P2-2 animation also makes a scene previewable).
pub const RUNTIME_UNAVAILABLE_REASON: &str =
    "scene has no runtime, motion, animation or telemetry";

/// In-memory runtime-preview bookkeeping (P2-1 runtime).
///
/// Frames live in `<out-dir>/preview/frame-NNN.png` and are **never persisted**:
/// a restart starts with `active=false` and clears the preview directory. A
/// preview is valid only for the exact `(rendered_revision, rendered_generation)`
/// it was rendered for; every committed scene change advances generation and
/// explicitly invalidates + removes the frames (`dirty=true, frames=[]`).
#[derive(Clone, Debug, Default)]
pub struct RuntimePreview {
    /// Frames were rendered for exactly the stored rendered_revision/generation
    /// and have not been invalidated since.
    pub active: bool,
    /// Number of frames of the last successful preview (0 when invalid).
    pub frame_count: u32,
    /// Last successful preview's scene revision (kept as "last rendered" info
    /// even after invalidation; `runtime_json` hides it when unavailable).
    pub rendered_revision: Option<u64>,
    /// Last successful preview's scene generation.
    pub rendered_generation: Option<u64>,
    /// ISO 8601 UTC time of the last successful preview.
    pub rendered_at: Option<String>,
    /// Wall-clock duration of the last successful preview render.
    pub preview_ms: Option<f64>,
}

/// Default fixed simulation rate for the play/tick/query clock (Hz).
pub const RUNTIME_TICK_RATE_HZ: u32 = 60;

/// In-memory **fixed-step simulation clock** for `/api/runtime/{control,query,measure}`
/// (P2-5). This is deliberately separate from the baked preview frames: the
/// clock advances in exact 1/60 s steps and exposes telemetry + animated
/// transforms; the preview rasterises frames at its own `runtime.fps`.
///
/// `tick` is monotonic since reset; `sim_time_s = tick / 60`; `time_s` is the
/// wrapped/clamped playback time inside `[0, duration_s]`. While `playing`,
/// wall-clock time determines how many whole 60 Hz ticks elapsed (no fractional
/// ticks); pausing, stepping and seeking are exact and deterministic.
/// Never persisted; reset by scene mutations and startup.
#[derive(Clone, Debug)]
pub struct RuntimeClock {
    pub playing: bool,
    pub tick: u64,
    pub tick_rate_hz: u32,
    pub sim_time_s: f64,
    pub time_s: f64,
    last_wall: Option<Instant>,
}

impl Default for RuntimeClock {
    fn default() -> Self {
        Self {
            playing: false,
            tick: 0,
            tick_rate_hz: RUNTIME_TICK_RATE_HZ,
            sim_time_s: 0.0,
            time_s: 0.0,
            last_wall: None,
        }
    }
}

impl RuntimeClock {
    fn advance_ticks(&mut self, ticks: u64, duration_s: f64, looping: bool) {
        self.tick = self.tick.saturating_add(ticks);
        self.sim_time_s = self.tick as f64 / self.tick_rate_hz.max(1) as f64;
        let duration = duration_s.max(0.001);
        self.time_s = if looping {
            self.sim_time_s.rem_euclid(duration)
        } else {
            self.sim_time_s.min(duration)
        };
        if !looping && self.sim_time_s >= duration {
            self.playing = false;
            self.last_wall = None;
        }
    }

    fn advance_wall(&mut self, now: Instant, duration_s: f64, looping: bool) {
        if !self.playing {
            return;
        }
        let Some(last) = self.last_wall else {
            self.last_wall = Some(now);
            return;
        };
        if now <= last {
            return;
        }
        let elapsed_s = now.duration_since(last).as_secs_f64();
        let steps = (elapsed_s * self.tick_rate_hz.max(1) as f64).floor() as u64;
        if steps == 0 {
            return;
        }
        self.advance_ticks(steps, duration_s, looping);
        if self.playing {
            self.last_wall = Some(
                last + Duration::from_secs_f64(steps as f64 / self.tick_rate_hz.max(1) as f64),
            );
        }
    }

    fn play(&mut self, now: Instant) {
        if !self.playing {
            self.playing = true;
            self.last_wall = Some(now);
        }
    }

    fn pause(&mut self, now: Instant, duration_s: f64, looping: bool) {
        self.advance_wall(now, duration_s, looping);
        self.playing = false;
        self.last_wall = None;
    }

    fn reset(&mut self) {
        let rate = self.tick_rate_hz;
        *self = Self {
            tick_rate_hz: rate,
            ..Self::default()
        };
    }

    fn seek(&mut self, time_s: f64, now: Instant, duration_s: f64, looping: bool) {
        let duration = duration_s.max(0.001);
        let clamped = if looping {
            time_s.rem_euclid(duration)
        } else {
            time_s.clamp(0.0, duration)
        };
        let rate = self.tick_rate_hz.max(1) as f64;
        self.tick = (clamped * rate).round() as u64;
        self.sim_time_s = self.tick as f64 / rate;
        self.time_s = if looping {
            self.sim_time_s.rem_euclid(duration)
        } else {
            self.sim_time_s.min(duration)
        };
        self.last_wall = if self.playing { Some(now) } else { None };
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
    /// Number of redo steps currently available. `SceneStore` has no public
    /// redo-depth getter, so it is tracked alongside the real history calls:
    /// +1 per undo, -1 per redo, reset to 0 by apply/restore/resume.
    pub redo_depth: usize,
    /// Project-state persistence bookkeeping (`/api/persistence`,
    /// `/api/state.persistence`, `/api/diagnostics`).
    pub persistence: PersistenceInfo,
    /// Error responses returned since start (diagnostics only, not persisted).
    pub errors_total: u64,
    /// Summary of the most recent error response (diagnostics only).
    pub last_error: Option<Value>,
    /// Runtime-preview (baked frame sequence) state — in memory only, never
    /// persisted; invalidated by every committed scene change and at startup.
    pub runtime_preview: RuntimePreview,
    /// Fixed-step 60 Hz play/tick/query clock (P2-5); in memory only.
    pub runtime_clock: RuntimeClock,
}

impl StudioState {
    /// Creates the state around a validated store and records startup audit entries.
    pub fn new(config: Arc<Config>, mut store: SceneStore) -> Self {
        store.set_undo_limit(UNDO_LIMIT);
        let started_at_iso = iso8601_now();
        let selected_model_id = config.default_model_id();
        let persistence = PersistenceInfo::new(&config);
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
            redo_depth: 0,
            persistence,
            errors_total: 0,
            last_error: None,
            runtime_preview: RuntimePreview::default(),
            runtime_clock: RuntimeClock::default(),
        };
        let source = format!("已加载 {}", state.config.scene_label);
        state.log_startup(&source);
        state
    }

    /// Appends the three startup audit entries (`studio.start`, `studio.mode`,
    /// `studio.models`) describing the current store / model selection.
    ///
    /// `source` says where the initial state came from: `已加载 <scene>` for a
    /// scene start, or `已从状态文件恢复（<path>）` after a successful resume.
    fn log_startup(&mut self, source: &str) {
        let revision = self.store.revision();
        let generation = self.store.generation();
        let entities = self.store.scene().entities.len();
        let materials = self.store.scene().materials.len();
        self.add_log(
            LogEntry::new(
                "info",
                "studio.start",
                format!(
                    "NX Studio engine server (v2) 启动：{source}（revision {revision} · generation {generation}，{entities} 实体 / {materials} 材质）。"
                ),
            )
            .with_revision(revision)
            .with_generation(generation),
        );

        let model = self.current_model_info();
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
        self.add_log(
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

        let entries = models::catalog(&self.config);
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
        self.add_log(
            LogEntry::new(
                "info",
                "studio.models",
                format!(
                    "模型目录：ready=[{}]；not_configured=[{}]；interface_only=[{}]；当前 {}。本地 local/* 仅接口占位（未实现/未测试），DeepSeek 模型按启动时 DEEPSEEK_API_KEY 标 ready/not_configured；用 GET /api/models 查看、POST /api/model 切换。",
                    ids_with(models::STATUS_READY),
                    ids_with(models::STATUS_NOT_CONFIGURED),
                    ids_with(models::STATUS_INTERFACE_ONLY),
                    self.selected_model_id
                ),
            )
            .with_revision(revision)
            .with_generation(generation),
        );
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

    // ── project-state persistence (P2-1: state file v1) ──────────────────────

    /// Applies the startup persistence policy. Call **once** at startup, after
    /// `StudioState::new` and before [`Self::bootstrap`]; the caller then does
    /// one startup save (`persist_now("startup")`).
    ///
    /// * `--no-persist`: nothing is read or written; logs `persistence.disabled`.
    /// * `--fresh`: the existing file is ignored; logs `persistence.fresh`; the
    ///   startup save overwrites it.
    /// * file missing: start from `--scene`; logs `persistence.start`.
    /// * file valid: [`Self::apply_persisted`] (scene → store with revision
    ///   kept, checkpoints, last-200 log, usage, model id when still ready;
    ///   generation resets to 0 and undo/redo stay empty) + `persistence.resumed`.
    /// * file unreadable/invalid: logs `persistence.load_failed` (warn) with the
    ///   reason, keeps the `--scene` store; the startup save overwrites it.
    pub fn init_persistence(&mut self) {
        let config = self.config.clone();
        // Runtime preview frames are never persisted/resumed: a restart always
        // starts with no valid preview (dirty=true for previewable scenes).
        self.runtime_preview = RuntimePreview::default();
        self.persistence.enabled = config.persist;
        self.persistence.path = config.state_file.clone();
        self.persistence.path_label = config.state_file_label.clone();
        self.persistence.last_load_error = None;
        if !config.persist {
            self.persistence.resumed_on_start = false;
            self.persistence.saved_at = None;
            self.persistence
                .set_base_note("持久化已禁用（--no-persist）：不读取、不写入 state 文件；generation 与 undo/redo 栈始终不持久化。");
            let path_label = self.persistence.path_label.clone();
            self.add_log(LogEntry::new(
                "info",
                "persistence.disabled",
                format!(
                    "持久化已禁用（--no-persist）：不读取、不写入 state 文件（{path_label}）；本次从 --scene 开始，退出后不保留更改。"
                ),
            ));
            return;
        }
        if config.fresh {
            self.persistence.resumed_on_start = false;
            self.persistence
                .set_base_note("已启用自动保存；--fresh：忽略已有状态并从 --scene 开始、启动时覆盖 state 文件；不恢复 generation 与 undo/redo 栈（generation 从 0、历史清空）。");
            let path_label = self.persistence.path_label.clone();
            self.add_log(LogEntry::new(
                "info",
                "persistence.fresh",
                format!(
                    "已按 --fresh 忽略已有 state 文件（{path_label}），从 --scene 开始；启动保存会覆盖旧状态（若 --no-persist 则不写）。未恢复 generation 与 undo/redo 栈（generation 从 0、历史清空）。"
                ),
            ));
            return;
        }
        if !self.persistence.exists() {
            self.persistence.resumed_on_start = false;
            self.persistence
                .set_base_note("已启用自动保存；未找到 state 文件，从 --scene 开始并在启动时写入；不恢复 generation 与 undo/redo 栈（generation 从 0、历史清空）。");
            let path_label = self.persistence.path_label.clone();
            self.add_log(LogEntry::new(
                "info",
                "persistence.start",
                format!(
                    "未找到 state 文件（{path_label}）；从 --scene 开始，并将在启动时写入初始状态（自动保存已启用；generation 与 undo/redo 栈不持久化）。"
                ),
            ));
            return;
        }
        match persistence::load_state(&config.state_file) {
            Ok(persisted) => self.apply_persisted(persisted),
            Err(reason) => {
                let short = truncate_chars(&reason, 240);
                let path_label = self.persistence.path_label.clone();
                let revision = self.store.revision();
                let generation = self.store.generation();
                self.persistence.resumed_on_start = false;
                self.persistence.last_load_error = Some(short.clone());
                self.persistence
                    .set_base_note("已启用自动保存；state 文件无法恢复，已回退到 --scene（启动保存会覆盖旧文件）；不恢复 generation 与 undo/redo 栈（generation 从 0、历史清空）。");
                self.add_log(
                    LogEntry::new(
                        "warn",
                        "persistence.load_failed",
                        format!(
                            "state 文件（{path_label}）无法恢复：{short}；已回退到 --scene（revision {revision}）继续启动。自动保存已启用时，下一次启动保存会覆盖损坏的旧文件；未恢复 generation 与 undo/redo 栈。"
                        ),
                    )
                    .with_revision(revision)
                    .with_generation(generation),
                );
            }
        }
    }

    /// Replaces the in-memory state with a validated persisted snapshot:
    /// store rebuilt from the persisted scene (its `revision` kept, `generation`
    /// = 0, undo/redo empty), checkpoints with their original ids, the trimmed
    /// audit log, usage, and the model id when it is still a `ready` catalog
    /// entry (else the default model + a `persistence.model_fallback` warning).
    fn apply_persisted(&mut self, persisted: PersistedState) {
        let path_label = self.persistence.path_label.clone();
        let revision = persisted.scene.revision;
        // `normalize_and_validate` already validated the scene; rebuild the
        // store from it: revision preserved, generation starts at 0, history empty.
        let mut store = SceneStore::new(persisted.scene);
        store.set_undo_limit(UNDO_LIMIT);
        self.store = store;
        self.redo_depth = 0;
        self.usage = persisted.usage;
        self.log = persisted.log; // already trimmed to the last LOG_LIMIT entries
        self.log_seq = self
            .log
            .iter()
            .map(|entry| entry.seq)
            .max()
            .unwrap_or(0)
            .max(self.log.len() as u64);
        let restored_log_len = self.log.len();
        self.checkpoints = persisted
            .checkpoints
            .into_iter()
            .map(|checkpoint| Checkpoint {
                id: checkpoint.id,
                label: checkpoint.label,
                revision: checkpoint.revision,
                generation: checkpoint.generation,
                scene: checkpoint.scene,
            })
            .collect();
        while self.checkpoints.len() > CHECKPOINT_LIMIT {
            self.checkpoints.remove(0);
        }
        self.checkpoint_seq = self
            .checkpoints
            .iter()
            .filter_map(|checkpoint| {
                checkpoint
                    .id
                    .strip_prefix("cp-")
                    .and_then(|number| number.parse::<u64>().ok())
            })
            .max()
            .unwrap_or(0);
        let checkpoint_count = self.checkpoints.len();
        let usage_requests = self.usage.requests;

        // Model id: restore only when the catalog entry is still ready.
        let persisted_model_id = persisted.model_id;
        let entries = models::catalog(&self.config);
        let fallback_reason = match models::find(&entries, &persisted_model_id) {
            Some(entry) if entry.status == models::STATUS_READY => None,
            Some(entry) => Some(format!("status={}", entry.status)),
            None => Some("不在当前模型目录中".to_string()),
        };
        let fallback = if fallback_reason.is_some() {
            let default_id = self.config.default_model_id();
            Some((persisted_model_id.clone(), default_id))
        } else {
            None
        };
        self.selected_model_id = match &fallback {
            Some((_, default_id)) => default_id.clone(),
            None => persisted_model_id.clone(),
        };
        self.persistence.resumed_on_start = true;
        self.persistence.saved_at = Some(persisted.saved_at);
        self.persistence.last_load_error = None;

        self.log_startup(&format!("已从状态文件恢复（{path_label}）"));
        self.add_log(
            LogEntry::new(
                "info",
                "persistence.resumed",
                format!(
                    "已从 state 文件 {path_label} 恢复：scene revision {revision}（generation 重置为 0）、checkpoints {checkpoint_count} 个（原 id 保留）、审计日志 {restored_log_len} 条（保留最近 ≤{LOG_LIMIT} 条）、usage.requests {usage_requests}、模型 {}；未恢复 undo/redo 栈与 generation（历史清空）。",
                    self.selected_model_id
                ),
            )
            .with_revision(revision)
            .with_generation(0),
        );
        if let Some((old_id, default_id)) = fallback {
            self.persistence.set_base_note(format!(
                "已启用自动保存；启动时从 state 文件恢复场景（含 revision）、检查点、审计日志、usage；未恢复 generation 与 undo/redo 栈（generation 从 0、历史清空）；持久化模型 `{old_id}` 不可用，已回退到默认模型 `{default_id}`。"
            ));
            let reason = fallback_reason.unwrap_or_else(|| "not ready".to_string());
            let provider = self.current_model_info().provider;
            self.add_log(
                LogEntry::new(
                    "warn",
                    "persistence.model_fallback",
                    format!(
                        "持久化模型 `{old_id}` 当前不可用（{reason}）；已回退到默认模型 `{default_id}`（provider {provider}）。"
                    ),
                )
                .with_revision(revision)
                .with_generation(0),
            );
        } else {
            self.persistence.set_base_note(
                "已启用自动保存；启动时从 state 文件恢复场景（含 revision）、检查点、审计日志（最近 200 条）、usage 与模型选择；不恢复 generation 与 undo/redo 栈（generation 从 0、历史清空）。",
            );
        }
    }

    /// Serializes the persistable state and writes it atomically (temp file +
    /// rename). Best effort: never panics and a failed save does **not** undo a
    /// committed request. On failure the error is recorded on the persistence
    /// summary (`last_save_error`, reflected in the note) and a
    /// `persistence.save_failed` audit entry is appended; the next successful
    /// save clears the error. Returns whether the save succeeded; no-op (false)
    /// with `--no-persist`.
    pub fn persist_now(&mut self, trigger: &str) -> bool {
        if !self.persistence.enabled {
            return false;
        }
        let saved_at = iso8601_now();
        let state = PersistedState {
            state_version: STATE_VERSION,
            saved_at: saved_at.clone(),
            server_version: Some(SERVER_VERSION.to_string()),
            api_version: Some(API_VERSION),
            model_id: self.selected_model_id.clone(),
            scene: self.store.scene().clone(),
            checkpoints: self
                .checkpoints
                .iter()
                .map(|checkpoint| PersistedCheckpoint {
                    id: checkpoint.id.clone(),
                    label: checkpoint.label.clone(),
                    revision: checkpoint.revision,
                    generation: checkpoint.generation,
                    scene: checkpoint.scene.clone(),
                })
                .collect(),
            log: self.log.clone(),
            usage: self.usage.clone(),
        };
        match persistence::save_state_atomic(&self.persistence.path, &state) {
            Ok(()) => {
                self.persistence.saved_at = Some(saved_at);
                self.persistence.save_count += 1;
                self.persistence.last_save_error = None;
                true
            }
            Err(error) => {
                let short = truncate_chars(&error, 240);
                let path_label = self.persistence.path_label.clone();
                let revision = self.store.revision();
                let generation = self.store.generation();
                self.persistence.last_save_error = Some(short.clone());
                self.add_log(
                    LogEntry::new(
                        "error",
                        "persistence.save_failed",
                        format!(
                            "自动保存失败（触发：{trigger} → {path_label}）：{short}；已成功的内存状态不受影响，后续操作会重试保存。"
                        ),
                    )
                    .with_revision(revision)
                    .with_generation(generation),
                );
                false
            }
        }
    }

    /// `GET /api/persistence` response: the state summary + `exists` + diagnostic extras.
    pub fn persistence_json(&self) -> Value {
        self.persistence.detail_json()
    }

    /// `GET /api/diagnostics` response: minimal, secret-free runtime diagnostics.
    pub fn diagnostics_json(&self) -> Value {
        let model = self.current_model_info();
        let entries = models::catalog(&self.config);
        let model_status = models::find(&entries, &self.selected_model_id)
            .map(|entry| entry.status.clone())
            .unwrap_or_else(|| "unknown".to_string());
        let scene = self.store.scene();
        let uptime_ms = (self.started_at.elapsed().as_secs_f64() * 1000.0).round() as u64;
        json!({
            "server_version": SERVER_VERSION,
            "api_version": API_VERSION,
            "contract": CONTRACT,
            "pid": std::process::id(),
            "uptime_ms": uptime_ms,
            "started_at": self.started_at_iso,
            "build": {
                "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
                "debug_assertions": cfg!(debug_assertions),
            },
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "scene": {
                "path": self.config.scene_label,
                "revision": self.store.revision(),
                "generation": self.store.generation(),
                "entities": scene.entities.len(),
                "materials": scene.materials.len(),
                "resolution": {"width": scene.settings.width, "height": scene.settings.height},
            },
            "state_file": {
                "path": self.persistence.path_label,
                "enabled": self.persistence.enabled,
                "exists": self.persistence.exists(),
                "resumed_on_start": self.persistence.resumed_on_start,
                "saved_at": self.persistence.saved_at,
                "save_count": self.persistence.save_count,
                "last_save_error": self.persistence.last_save_error,
                "last_load_error": self.persistence.last_load_error,
            },
            "resumed_on_start": self.persistence.resumed_on_start,
            "persistence": self.persistence.detail_json(),
            "runtime": self.runtime_summary_json(),
            "model": {
                "id": model.id,
                "provider": model.provider,
                "model": model.model,
                "mode": model.mode,
                "status": model_status,
                "ready": model_status == models::STATUS_READY,
            },
            "history": {
                "can_undo": self.store.can_undo(),
                "can_redo": self.store.can_redo(),
                "undo_depth": self.store.undo_depth(),
                "redo_depth": self.redo_depth,
                "undo_limit": UNDO_LIMIT,
            },
            "checkpoint_count": self.checkpoints.len(),
            "checkpoint_limit": CHECKPOINT_LIMIT,
            "usage": self.usage.to_json(),
            "timings": {
                "last_apply_ms": self.last_apply_ms,
                "last_undo_ms": self.last_undo_ms,
                "last_redo_ms": self.last_redo_ms,
                "last_restore_ms": self.last_restore_ms,
                "last_render_ms": self.last_render_ms,
                "applies": self.applies,
                "undos": self.undos,
                "redos": self.redos,
                "restores": self.restores,
            },
            "errors": {
                "total": self.errors_total,
                "last": self.last_error,
            },
            "paths": {
                "out_dir": self.config.engine_relative(&self.config.out_dir),
                "static_dir": self.config.engine_relative(&self.config.static_dir),
                "engine_root": "engine/",
            },
            "notes": [
                "generation 与 undo/redo 栈不持久化：重启后 generation 从 0、历史栈为空。",
                "持久化内容：scene（含 revision）、checkpoints（id/label/revision/generation/snapshot）、审计日志最近 200 条、usage、选中的模型 id、saved_at、state_version=1。",
                "模型 id 只在对应条目 ready 时恢复，否则回退默认模型并记 persistence.model_fallback 日志。",
                "检查点恢复原 id；新检查点从最大 cp-N 继续且跳过已占用 id。",
            ],
        })
    }

    /// Records one error response for `/api/diagnostics` (in-memory only; never
    /// appended to the audit log and never persisted).
    pub fn record_error(&mut self, status: u16, code: &str, message: &str, path: Option<&str>) {
        self.errors_total += 1;
        self.last_error = Some(json!({
            "at": iso8601_now(),
            "status": status,
            "code": code,
            "message": truncate_chars(message, 200),
            "path": path,
        }));
    }

    // ── runtime preview (P2-1 runtime) ───────────────────────────────────────

    /// Whether the in-memory preview frames are valid for the *current* scene
    /// state: the scene supports runtime preview, the preview is active, and it
    /// was rendered for the exact current revision + generation.
    fn runtime_preview_matches(&self) -> bool {
        let preview = &self.runtime_preview;
        preview.active
            && preview.frame_count > 0
            && self.store.scene().supports_runtime_preview()
            && preview.rendered_revision == Some(self.store.revision())
            && preview.rendered_generation == Some(self.store.generation())
    }

    /// `(valid, frame_count)` for the `/files/preview/frame-NNN.png` whitelist.
    pub fn runtime_frame_state(&self) -> (bool, u32) {
        if self.runtime_preview_matches() {
            (true, self.runtime_preview.frame_count)
        } else {
            (false, 0)
        }
    }

    /// Drops the current preview: invalidates the descriptor (`rendered=false`,
    /// `dirty=true`, `frames=[]`) and removes the frame files. The "last
    /// rendered" metadata (`rendered_revision/generation/rendered_at/preview_ms`)
    /// is kept for diagnostics. Called after every committed scene change and
    /// around startup/restore.
    pub fn invalidate_runtime_preview(&mut self) {
        self.runtime_preview.active = false;
        self.runtime_preview.frame_count = 0;
        // P2-5: a scene change (or a fresh preview bake) resets the fixed-step
        // simulation clock; it is never carried across different scene states.
        self.runtime_clock.reset();
        media::clear_preview_frames(&self.config.out_path("preview"));
    }

    /// `GET /api/runtime`: the frozen runtime-preview descriptor.
    ///
    /// * `available` is `scene.supports_runtime_preview()` (a `runtime` block, any
    ///   entity with `motion`, an `animator` bound to an animation clip, or
    ///   telemetry channels / bindings);
    ///   `reason` is `null` when available, otherwise
    ///   [`RUNTIME_UNAVAILABLE_REASON`];
    /// * `fps` / `duration_s` / `loop` / `frame_count` always come from
    ///   `scene.runtime_settings()` (defaults 8 / 2.0 / true / 16);
    /// * `frames` lists `/files/preview/frame-NNN.png` only while `rendered`;
    /// * `rendered` = the frames are valid for the current revision+generation;
    ///   `dirty` = available but not rendered for the current state;
    /// * `rendered_revision` / `rendered_generation` / `rendered_at` /
    ///   `preview_ms` are the last successful preview's metadata in this
    ///   process (may be stale while `dirty`; all null when unavailable or
    ///   never previewed). They are **not persisted**.
    pub fn runtime_json(&self) -> Value {
        let scene = self.store.scene();
        let revision = self.store.revision();
        let generation = self.store.generation();
        let available = scene.supports_runtime_preview();
        let settings = scene.runtime_settings();
        let valid = self.runtime_preview_matches();
        let frames: Vec<String> = if valid {
            (0..self.runtime_preview.frame_count)
                .map(|index| format!("/files/preview/frame-{index:03}.png"))
                .collect()
        } else {
            Vec::new()
        };
        let (rendered_revision, rendered_generation, rendered_at, preview_ms) = if available {
            (
                self.runtime_preview.rendered_revision,
                self.runtime_preview.rendered_generation,
                self.runtime_preview.rendered_at.clone(),
                self.runtime_preview.preview_ms,
            )
        } else {
            (None, None, None, None)
        };
        json!({
            "available": available,
            "reason": if available { Value::Null } else { json!(RUNTIME_UNAVAILABLE_REASON) },
            "scene_revision": revision,
            "scene_generation": generation,
            "fps": settings.fps,
            "duration_s": json_f32(settings.duration_s),
            "loop": settings.looping,
            "frame_count": settings.frame_count(),
            "frames": frames,
            "rendered": valid,
            "dirty": available && !valid,
            "rendered_revision": rendered_revision,
            "rendered_generation": rendered_generation,
            "rendered_at": rendered_at,
            "preview_ms": preview_ms,
        })
    }

    // ── P2-5 fixed-step simulation clock / play-query ───────────────────────

    fn advance_runtime_clock(&mut self) {
        let settings = self.store.scene().runtime_settings();
        self.runtime_clock.advance_wall(
            Instant::now(),
            settings.duration_s as f64,
            settings.looping,
        );
    }

    /// `POST /api/runtime/control`: apply one fixed-step action, then return
    /// the same shape as `GET /api/runtime/query` plus `ok: true`. No scene,
    /// revision, generation, preview frames or persistence are changed.
    pub fn runtime_control(&mut self, action: RuntimeControlAction) -> Value {
        let settings = self.store.scene().runtime_settings();
        let duration = settings.duration_s as f64;
        let now = Instant::now();
        match action {
            RuntimeControlAction::Play => self.runtime_clock.play(now),
            RuntimeControlAction::Pause => {
                self.runtime_clock.pause(now, duration, settings.looping)
            }
            RuntimeControlAction::Step { ticks } => {
                // Stepping first settles any time accumulated while playing,
                // then pauses and advances exact whole 60 Hz ticks.
                self.runtime_clock
                    .advance_wall(now, duration, settings.looping);
                self.runtime_clock.playing = false;
                self.runtime_clock.last_wall = None;
                self.runtime_clock
                    .advance_ticks(ticks as u64, duration, settings.looping);
            }
            RuntimeControlAction::Reset => self.runtime_clock.reset(),
            RuntimeControlAction::Seek { time_s } => {
                self.runtime_clock
                    .seek(time_s, now, duration, settings.looping)
            }
        }
        let mut payload = self.runtime_query();
        if let Value::Object(map) = &mut payload {
            map.insert("ok".to_string(), json!(true));
        }
        payload
    }

    /// `GET /api/runtime/query`: current fixed-step clock state, telemetry
    /// channel values at `time_s`, and transforms of entities that have
    /// `motion` or an `animator` at `time_s`. Preview frame URL is included
    /// only when the current baked preview is valid.
    pub fn runtime_query(&mut self) -> Value {
        self.advance_runtime_clock();
        let scene = self.store.scene();
        let settings = scene.runtime_settings();
        let clock = &self.runtime_clock;
        let descriptor = self.runtime_json();
        let frame_count = descriptor["frame_count"].as_u64().unwrap_or(1).max(1);
        let fps = settings.fps.max(1) as f64;
        let raw_frame = (clock.time_s * fps).floor() as u64;
        let frame = if settings.looping {
            raw_frame % frame_count
        } else {
            raw_frame.min(frame_count.saturating_sub(1))
        };
        let rendered = descriptor["rendered"].as_bool().unwrap_or(false);
        let mut channels = serde_json::Map::new();
        for (id, channel) in &scene.telemetry {
            channels.insert(
                id.clone(),
                json!({
                    "value": channel.value_at(clock.time_s as f32).unwrap_or(0.0),
                    "unit": &channel.unit,
                }),
            );
        }
        let mut animated = serde_json::Map::new();
        for (id, entity) in &scene.entities {
            if entity.motion.is_none() && entity.animator.is_none() {
                continue;
            }
            if let Some(transform) = scene.entity_transform_at(id, clock.time_s as f32) {
                animated.insert(
                    id.clone(),
                    json!({
                        "translation": transform.translation,
                        "rotation_euler_deg": transform.rotation_euler_deg,
                        "scale": transform.scale,
                    }),
                );
            }
        }
        let round6 = |value: f64| (value * 1_000_000.0).round() / 1_000_000.0;
        json!({
            "available": scene.supports_runtime_preview(),
            "playing": clock.playing,
            "tick": clock.tick,
            "tick_rate_hz": clock.tick_rate_hz,
            "sim_time_s": round6(clock.sim_time_s),
            "time_s": round6(clock.time_s),
            "duration_s": json_f32(settings.duration_s),
            "loop": settings.looping,
            "fps": settings.fps,
            "frame": frame,
            "frame_count": settings.frame_count(),
            "preview_rendered": rendered,
            "frame_url": if rendered {
                json!(format!("/files/preview/frame-{frame:03}.png"))
            } else {
                Value::Null
            },
            "channels": channels,
            "animated_entities": animated,
            "entity_count": scene.entities.len(),
            "note": "fixed-step 60 Hz simulation clock; preview rasterisation is separate (POST /api/runtime/preview) and is not a real-time 60 fps renderer",
        })
    }

    /// `GET /api/runtime/measure`: P2-5 measurement payload. `preview_ms` is
    /// the wall-clock time to bake the last preview (all frames), not a live
    /// per-frame 60 fps cost. Also returns recent scene transaction timings.
    pub fn runtime_measure(&mut self) -> Value {
        self.advance_runtime_clock();
        let scene = self.store.scene();
        let settings = scene.runtime_settings();
        let descriptor = self.runtime_json();
        let frame_count = settings.frame_count().max(1);
        let preview_ms = descriptor["preview_ms"].as_f64();
        let avg_preview_ms = preview_ms.map(|ms| ms / frame_count as f64);
        json!({
            "tick_rate_hz": self.runtime_clock.tick_rate_hz,
            "tick_budget_ms": (1000.0 / self.runtime_clock.tick_rate_hz.max(1) as f64 * 1000.0).round() / 1000.0,
            "tick": self.runtime_clock.tick,
            "time_s": (self.runtime_clock.time_s * 1_000_000.0).round() / 1_000_000.0,
            "playing": self.runtime_clock.playing,
            "render": {
                "width": scene.settings.width,
                "height": scene.settings.height,
                "preview_fps": settings.fps,
                "preview_frame_count": frame_count,
                "preview_ms": preview_ms,
                "avg_ms_per_preview_frame": avg_preview_ms,
                "preview_rendered": descriptor["rendered"],
                "dirty": descriptor["dirty"],
                "rendered_revision": descriptor["rendered_revision"],
                "rendered_generation": descriptor["rendered_generation"],
                "rendered_at": descriptor["rendered_at"],
            },
            "timings": {
                "last_apply_ms": self.last_apply_ms,
                "last_render_ms": self.last_render_ms,
                "last_undo_ms": self.last_undo_ms,
                "last_redo_ms": self.last_redo_ms,
                "last_restore_ms": self.last_restore_ms,
            },
            "note": "tick_budget_ms is 1000/60 (simulation budget). preview_ms / avg_ms_per_preview_frame describe the last baked preview, not a live 60 fps renderer.",
        })
    }

    /// Compact runtime-preview summary embedded in `/api/diagnostics`.
    pub fn runtime_summary_json(&self) -> Value {
        let descriptor = self.runtime_json();
        json!({
            "available": descriptor["available"],
            "reason": descriptor["reason"],
            "dirty": descriptor["dirty"],
            "rendered": descriptor["rendered"],
            "frame_count": descriptor["frame_count"],
            "frame_urls": descriptor["frames"].as_array().map(Vec::len).unwrap_or(0),
            "scene_revision": descriptor["scene_revision"],
            "scene_generation": descriptor["scene_generation"],
            "rendered_revision": descriptor["rendered_revision"],
            "rendered_generation": descriptor["rendered_generation"],
            "rendered_at": descriptor["rendered_at"],
            "preview_ms": descriptor["preview_ms"],
        })
    }

    /// `POST /api/runtime/preview`: bake the frame sequence for the current
    /// scene into `<out-dir>/preview/` and return the descriptor.
    ///
    /// Holds the state lock for the whole render (serialised with
    /// apply/undo/redo/restore). It never changes the scene, revision,
    /// generation, undo/redo stacks, checkpoints or usage — only the preview
    /// state, the preview files, and the audit log (`runtime.preview`, or
    /// `runtime.preview_failed` on error) change.
    ///
    /// * Unsupported scene → `422 E_NO_RUNTIME` (no render is attempted and no
    ///   audit entry is written);
    /// * child/spawn/timeout failure or an incomplete frame set → the previous
    ///   preview is invalidated first (old frames removed), then
    ///   `500 E_RUNTIME_RENDER` is returned with a trimmed error summary.
    pub fn runtime_preview(&mut self) -> Result<Value, StudioError> {
        let config = self.config.clone();
        let temp_scene = config.out_path("_pending_sequence.scene.json");
        let result = self.runtime_preview_with(&config, move |scene, out_dir| {
            media::render_sequence_via_subprocess(scene, &temp_scene, out_dir)
        });
        if result.is_err() {
            let _ = std::fs::remove_file(config.out_path("_pending_sequence.scene.json"));
        }
        result
    }

    /// Core of `runtime_preview` with an injectable render step (unit tests use
    /// a fake renderer that writes frame files without a GPU; the real one is
    /// [`Self::runtime_preview`]).
    fn runtime_preview_with<F>(&mut self, config: &Config, render: F) -> Result<Value, StudioError>
    where
        F: FnOnce(&Scene, &Path) -> Result<(), String>,
    {
        let scene = self.store.scene().clone();
        if !scene.supports_runtime_preview() {
            return Err(StudioError::runtime_unavailable(RUNTIME_UNAVAILABLE_REASON));
        }
        let settings = scene.runtime_settings();
        let expected_frames = settings.frame_count().max(2);
        let preview_dir = config.out_path("preview");
        let revision = self.store.revision();
        let generation = self.store.generation();
        // Any previous frames are invalid for this attempt: clear them first so
        // a failure leaves no stale frames behind (dirty=true, frames=[]).
        self.invalidate_runtime_preview();
        let started = Instant::now();
        let mut failure = match render(&scene, &preview_dir) {
            Ok(()) => None,
            Err(message) => Some(message),
        };
        if failure.is_none() {
            failure = first_missing_preview_frame(&preview_dir, expected_frames);
        }
        let preview_ms = round_ms(started.elapsed());
        match failure {
            None => {
                self.runtime_preview.active = true;
                self.runtime_preview.frame_count = expected_frames;
                self.runtime_preview.rendered_revision = Some(revision);
                self.runtime_preview.rendered_generation = Some(generation);
                self.runtime_preview.rendered_at = Some(iso8601_now());
                self.runtime_preview.preview_ms = Some(preview_ms);
                self.add_log(
                    LogEntry::new(
                        "info",
                        "runtime.preview",
                        format!(
                            "运行时预览已渲染：{expected_frames} 帧（{}×{}，fps {}，duration {} s，loop {}），耗时 {:.2} ms；scene revision {revision} · generation {generation}。烘焙帧不持久化：场景变更/重启后需重新 POST /api/runtime/preview。",
                            scene.settings.width,
                            scene.settings.height,
                            settings.fps,
                            settings.duration_s,
                            settings.looping,
                            preview_ms
                        ),
                    )
                    .with_revision(revision)
                    .with_generation(generation)
                    .with_render_ms(preview_ms),
                );
                Ok(self.runtime_json())
            }
            Some(reason) => {
                // Never leave a partial/old frame set behind on failure: the
                // descriptor stays dirty=true / frames=[] and /files/preview/* 404.
                media::clear_preview_frames(&preview_dir);
                let summary = truncate_chars(&reason, 300);
                let detail = truncate_chars(&reason, 900);
                self.add_log(
                    LogEntry::new(
                        "warn",
                        "runtime.preview_failed",
                        format!(
                            "运行时预览渲染失败：{summary}；旧预览帧已清除（dirty=true）；scene/revision/generation/undo/checkpoint 未变；修复后可重试 POST /api/runtime/preview。"
                        ),
                    )
                    .with_revision(revision)
                    .with_generation(generation),
                );
                Err(StudioError::runtime_render_failed(&summary, &detail))
            }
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

    /// Records one `/api/prompt` request against the usage counters and
    /// auto-saves the state so usage survives a restart.
    ///
    /// A successful save adds no audit entry: `/api/prompt` still never changes
    /// the scene, revision, generation, log, undo/redo or checkpoints. Only a
    /// failed save appends `persistence.save_failed` (and never fails the prompt).
    pub fn record_prompt_usage(&mut self, attempts: usize, tokens: &UsageTotals) {
        self.usage.record_request(attempts, tokens);
        self.persist_now("prompt");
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
            "persistence": self.persistence.summary_json(),
            "runtime": self.runtime_json(),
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
            "links": {
                "persistence": "/api/persistence",
                "diagnostics": "/api/diagnostics",
                "runtime": "/api/runtime",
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

    /// P2-9: opens one of the built-in demo scenes (`demos/scenes/*.json`) as a
    /// fresh Studio session: validates/parses the scene, renders the initial
    /// before/after/diff pair through the normal subprocess, replaces the state
    /// (revision 0, empty history/checkpoints, cleared preview frames), writes
    /// the new scene into persistence and returns a small summary. The old
    /// state stays untouched if validation or the initial render fails.
    pub fn open_scene_file(&mut self, relative: &str) -> Result<Value, StudioError> {
        self.open_scene_in_dir(relative, "demos/scenes")
    }

    /// P2-16: open a saved project (`projects/<name>.json`) as a new Studio
    /// session, reusing the built-in scene open path (validation, fresh
    /// revision 0, new bootstrap renders, cleared history/preview frames).
    pub fn open_project_file(&mut self, name: &str) -> Result<Value, StudioError> {
        let relative = format!("projects/{name}.json");
        self.open_scene_in_dir(&relative, "projects")
    }

    /// P2-16: Save As — write the current scene (pretty JSON) to
    /// `projects/<name>.json`. Does not change the live revision/history; the
    /// file is an independent copy that can be reopened as a new session.
    pub fn save_project_file(&mut self, name: &str) -> Result<Value, StudioError> {
        let dir = self.config.engine_root.join("projects");
        std::fs::create_dir_all(&dir).map_err(|error| {
            StudioError::bad_request(format!("无法创建项目目录 projects/：{error}"))
        })?;
        let relative = format!("projects/{name}.json");
        let path = dir.join(format!("{name}.json"));
        let (text, entities, materials) = {
            let scene = self.store.scene();
            let text = serde_json::to_string_pretty(scene).map_err(|error| {
                StudioError::bad_request(format!("序列化当前场景失败：{error}"))
            })?;
            (format!("{text}\n"), scene.entities.len(), scene.materials.len())
        };
        let tmp = dir.join(format!(".{name}.saving.tmp"));
        std::fs::write(&tmp, text.as_bytes()).map_err(|error| {
            StudioError::bad_request(format!("写入项目临时文件失败：{error}"))
        })?;
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
        std::fs::rename(&tmp, &path).map_err(|error| {
            let _ = std::fs::remove_file(&tmp);
            StudioError::bad_request(format!("写入项目文件失败：{error}"))
        })?;
        // P2-46: project thumbnail = current after.png render snapshot. Store
        // alongside the JSON as `projects/<name>.thumb.png`; missing/empty
        // renders simply clear any stale thumbnail (save still succeeds).
        let thumb_src = self.config.out_path("after.png");
        let thumb_path = dir.join(format!("{name}.thumb.png"));
        let has_thumbnail = match std::fs::metadata(&thumb_src) {
            Ok(meta) if meta.len() > 0 => std::fs::copy(&thumb_src, &thumb_path).map(|_| true).unwrap_or(false),
            _ => {
                let _ = std::fs::remove_file(&thumb_path);
                false
            }
        };
        let bytes = text.len();
        self.add_log(
            LogEntry::new(
                "info",
                "project.save",
                format!(
                    "已另存为项目 {relative}：{entities} 实体 / {materials} 材质 / {bytes} 字节（不改变当前 revision/历史）。"
                ),
            )
            .with_revision(self.store.revision())
            .with_generation(self.store.generation()),
        );
        self.persist_now("project.save");
        Ok(json!({
            "ok": true,
            "name": name,
            "path": relative,
            "title": scene_title(&relative),
            "entities": entities,
            "materials": materials,
            "bytes": bytes,
            "has_thumbnail": has_thumbnail,
        }))
    }

    /// P2-19: rename `projects/<name>.json` → `projects/<new_name>.json`.
    /// If the renamed project is the currently open one, update
    /// `config.scene_label` (and therefore the title / summary id) without
    /// touching the scene revision or history. Never overwrites another project.
    pub fn rename_project_file(&mut self, name: &str, new_name: &str) -> Result<Value, StudioError> {
        let dir = self.config.engine_root.join("projects");
        let from = dir.join(format!("{name}.json"));
        let to = dir.join(format!("{new_name}.json"));
        if !from.is_file() {
            return Err(StudioError::bad_request(format!("项目不存在：{name}"))
                .hint("GET /api/projects 列出已保存项目"));
        }
        if to.exists() {
            return Err(StudioError::bad_request(format!("目标项目已存在：{new_name}"))
                .hint("请换一个项目名（不会覆盖已有项目）"));
        }
        std::fs::rename(&from, &to).map_err(|error| {
            StudioError::bad_request(format!("重命名项目失败：{error}"))
        })?;
        let old_thumb = dir.join(format!("{name}.thumb.png"));
        let new_thumb = dir.join(format!("{new_name}.thumb.png"));
        if old_thumb.is_file() {
            let _ = std::fs::remove_file(&new_thumb);
            let _ = std::fs::rename(&old_thumb, &new_thumb);
        }
        let old_relative = format!("projects/{name}.json");
        let new_relative = format!("projects/{new_name}.json");
        let current = self.config.scene_label == old_relative;
        if current {
            let mut config = (*self.config).clone();
            config.scene_label = new_relative.clone();
            self.config = Arc::new(config);
        }
        self.add_log(
            LogEntry::new(
                "info",
                "project.rename",
                format!(
                    "已重命名项目 {old_relative} → {new_relative}{}",
                    if current { "（当前打开的项目；revision/历史不变）" } else { "" }
                ),
            )
            .with_revision(self.store.revision())
            .with_generation(self.store.generation()),
        );
        self.persist_now("project.rename");
        Ok(json!({
            "ok": true,
            "name": name,
            "newName": new_name,
            "path": new_relative,
            "title": scene_title(&new_relative),
            "current": current,
        }))
    }

    /// P2-24: move `projects/<name>.json` into `projects/.trash/<name>.json`
    /// (recoverable; a same-name older trash entry is replaced). The currently
    /// open project is still protected; missing files are 400s.
    pub fn delete_project_file(&mut self, name: &str) -> Result<Value, StudioError> {
        let relative = format!("projects/{name}.json");
        if self.config.scene_label == relative {
            return Err(StudioError::bad_request("不能删除当前打开的项目")
                .hint("先打开其他场景或项目，再删除它"));
        }
        let path = self.config.engine_root.join(&relative);
        if !path.is_file() {
            return Err(StudioError::bad_request(format!("项目不存在：{name}"))
                .hint("GET /api/projects 列出已保存项目"));
        }
        let trash_dir = self.config.engine_root.join("projects").join(".trash");
        std::fs::create_dir_all(&trash_dir).map_err(|error| {
            StudioError::bad_request(format!("无法创建回收站目录：{error}"))
        })?;
        let trash_relative = format!("projects/.trash/{name}.json");
        let trash_path = trash_dir.join(format!("{name}.json"));
        if trash_path.exists() {
            std::fs::remove_file(&trash_path).map_err(|error| {
                StudioError::bad_request(format!("无法替换回收站中的同名项目：{error}"))
            })?;
        }
        std::fs::rename(&path, &trash_path).map_err(|error| {
            StudioError::bad_request(format!("移入回收站失败：{error}"))
        })?;
        let live_thumb = self.config.engine_root.join("projects").join(format!("{name}.thumb.png"));
        let trash_thumb = trash_dir.join(format!("{name}.thumb.png"));
        if live_thumb.is_file() {
            let _ = std::fs::remove_file(&trash_thumb);
            let _ = std::fs::rename(&live_thumb, &trash_thumb);
        }
        self.add_log(
            LogEntry::new(
                "info",
                "project.trash",
                format!("已将项目 {relative} 移入回收站 {trash_relative}（可恢复；不影响当前会话）"),
            )
            .with_revision(self.store.revision())
            .with_generation(self.store.generation()),
        );
        self.persist_now("project.trash");
        Ok(json!({
            "ok": true,
            "name": name,
            "path": relative,
            "trashPath": trash_relative,
            "trashed": true,
        }))
    }

    /// P2-24: restore `projects/.trash/<name>.json` → `projects/<name>.json`.
    /// Never overwrites an existing live project; missing trash entries are 400s.
    pub fn restore_project_file(&mut self, name: &str) -> Result<Value, StudioError> {
        let relative = format!("projects/{name}.json");
        let target = self.config.engine_root.join(&relative);
        if target.exists() {
            return Err(StudioError::bad_request(format!("目标项目已存在：{name}"))
                .hint("先重命名或删除现有同名项目，再恢复回收站项目"));
        }
        let trash_path = self.config.engine_root.join("projects").join(".trash").join(format!("{name}.json"));
        if !trash_path.is_file() {
            return Err(StudioError::bad_request(format!("回收站没有项目：{name}"))
                .hint("GET /api/trash-projects 列出回收站项目"));
        }
        std::fs::rename(&trash_path, &target).map_err(|error| {
            StudioError::bad_request(format!("恢复项目失败：{error}"))
        })?;
        let trash_thumb = self.config.engine_root.join("projects").join(".trash").join(format!("{name}.thumb.png"));
        let live_thumb = self.config.engine_root.join("projects").join(format!("{name}.thumb.png"));
        if trash_thumb.is_file() {
            let _ = std::fs::remove_file(&live_thumb);
            let _ = std::fs::rename(&trash_thumb, &live_thumb);
        }
        let trash_relative = format!("projects/.trash/{name}.json");
        self.add_log(
            LogEntry::new(
                "info",
                "project.restore",
                format!("已从回收站恢复 {trash_relative} → {relative}（不影响当前会话）"),
            )
            .with_revision(self.store.revision())
            .with_generation(self.store.generation()),
        );
        self.persist_now("project.restore");
        Ok(json!({
            "ok": true,
            "name": name,
            "path": relative,
            "title": scene_title(&relative),
        }))
    }

    /// P2-26: permanently delete one trashed project
    /// (`projects/.trash/<name>.json`). Irreversible; missing entries are 400s.
    pub fn purge_project_file(&mut self, name: &str) -> Result<Value, StudioError> {
        let trash_relative = format!("projects/.trash/{name}.json");
        let trash_path = self.config.engine_root.join("projects").join(".trash").join(format!("{name}.json"));
        if !trash_path.is_file() {
            return Err(StudioError::bad_request(format!("回收站没有项目：{name}"))
                .hint("GET /api/trash-projects 列出回收站项目"));
        }
        std::fs::remove_file(&trash_path).map_err(|error| {
            StudioError::bad_request(format!("彻底删除项目失败：{error}"))
        })?;
        let trash_thumb = self.config.engine_root.join("projects").join(".trash").join(format!("{name}.thumb.png"));
        if trash_thumb.is_file() {
            let _ = std::fs::remove_file(&trash_thumb);
        }
        self.add_log(
            LogEntry::new(
                "info",
                "project.purge",
                format!("已彻底删除回收站项目 {trash_relative}（不可恢复；不影响当前会话）"),
            )
            .with_revision(self.store.revision())
            .with_generation(self.store.generation()),
        );
        self.persist_now("project.purge");
        Ok(json!({
            "ok": true,
            "name": name,
            "trashPath": trash_relative,
            "purged": true,
        }))
    }

    /// P2-26: permanently delete every trash project. Returns the removed names.
    pub fn empty_project_trash(&mut self) -> Result<Value, StudioError> {
        let trash_dir = self.config.engine_root.join("projects").join(".trash");
        let mut removed: Vec<String> = Vec::new();
        if trash_dir.is_dir() {
            let entries = std::fs::read_dir(&trash_dir).map_err(|error| {
                StudioError::bad_request(format!("无法读取回收站：{error}"))
            })?;
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                std::fs::remove_file(&path).map_err(|error| {
                    StudioError::bad_request(format!("清空回收站失败（{stem}）：{error}"))
                })?;
                removed.push(stem.to_string());
            }
            if let Ok(entries) = std::fs::read_dir(&trash_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .map(|name| name.ends_with(".thumb.png"))
                        .unwrap_or(false)
                    {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
            let _ = std::fs::remove_dir(&trash_dir);
        }
        removed.sort();
        self.add_log(
            LogEntry::new(
                "info",
                "project.trash.empty",
                format!("已清空回收站（{} 个项目：{}；不可恢复）", removed.len(), removed.join(", ")),
            )
            .with_revision(self.store.revision())
            .with_generation(self.store.generation()),
        );
        self.persist_now("project.trash.empty");
        Ok(json!({
            "ok": true,
            "removed": removed,
            "count": removed.len(),
        }))
    }

    /// P2-24: create a new project from `examples/nx/blank_scene.json`
    /// (camera + sun + ground, revision 0) and write `projects/<name>.json`.
    /// Never overwrites an existing project; the caller can then open it.
    pub fn new_project_file(&mut self, name: &str) -> Result<Value, StudioError> {
        let relative = format!("projects/{name}.json");
        let target = self.config.engine_root.join(&relative);
        if target.exists() {
            return Err(StudioError::bad_request(format!("项目已存在：{name}"))
                .hint("换一个项目名，或先打开 / 删除已有项目"));
        }
        let template_path = self.config.engine_root.join("examples").join("nx").join("blank_scene.json");
        let text = std::fs::read_to_string(&template_path).map_err(|error| {
            StudioError::bad_request(format!("无法读取空白场景模板：{error}"))
                .hint("需要 examples/nx/blank_scene.json")
        })?;
        let scene = Scene::from_json_str(&text).map_err(|error| {
            StudioError::bad_request(format!("空白场景模板校验失败：{error}"))
        })?;
        let pretty = serde_json::to_string_pretty(&scene).map_err(|error| {
            StudioError::bad_request(format!("无法序列化空白场景：{error}"))
        })?;
        std::fs::create_dir_all(self.config.engine_root.join("projects")).map_err(|error| {
            StudioError::bad_request(format!("无法创建 projects 目录：{error}"))
        })?;
        std::fs::write(&target, format!("{pretty}\n")).map_err(|error| {
            StudioError::bad_request(format!("写入新项目失败：{error}"))
        })?;
        let entities = scene.entities.len();
        let materials = scene.materials.len();
        self.add_log(
            LogEntry::new(
                "info",
                "project.new",
                format!("已新建空白项目 {relative}（camera + sun + ground，revision 0；模板 examples/nx/blank_scene.json）"),
            )
            .with_revision(self.store.revision())
            .with_generation(self.store.generation()),
        );
        self.persist_now("project.new");
        Ok(json!({
            "ok": true,
            "name": name,
            "path": relative,
            "title": scene_title(&relative),
            "entities": entities,
            "materials": materials,
        }))
    }

    fn open_scene_in_dir(&mut self, relative: &str, dir: &str) -> Result<Value, StudioError> {
        let scenes_root = std::fs::canonicalize(self.config.engine_root.join(dir))
            .map_err(|error| {
                StudioError::bad_request(format!("无法读取场景目录：{error}"))
            })?;
        let full = std::fs::canonicalize(self.config.engine_root.join(relative)).map_err(|_| {
            StudioError::bad_request(format!("场景不存在：{relative}"))
                .hint("GET /api/scenes 列出可打开的场景")
        })?;
        if full.parent() != Some(scenes_root.as_path()) {
            return Err(StudioError::bad_request("只能打开场景目录下的 JSON 场景")
                .hint("GET /api/scenes 列出可打开的场景"));
        }
        let text = std::fs::read_to_string(&full).map_err(|error| {
            StudioError::bad_request(format!("无法读取场景：{error}"))
        })?;
        let mut scene = Scene::from_json_str(&text).map_err(|error| {
            StudioError::bad_request(format!("场景校验失败：{error}"))
        })?;
        // P2-28: opening a scene/project always starts a fresh session at
        // revision 0 (history/checkpoints/previews are discarded). The file's
        // stored revision is an artifact of the save, not of the new session.
        scene.revision = 0;
        let entities = scene.entities.len();
        let materials = scene.materials.len();
        let mut config = (*self.config).clone();
        config.scene_label = relative.to_string();
        let config = Arc::new(config);
        let mut next = StudioState::new(config, SceneStore::new(scene));
        next.bootstrap().map_err(StudioError::render_failed)?;
        next.add_log(
            LogEntry::new(
                "info",
                "scene.open",
                format!(
                    "已打开场景 {relative}：{entities} 实体 / {materials} 材质；新会话 revision 0，历史/检查点已清空。"
                ),
            )
            .with_revision(0)
            .with_generation(0),
        );
        next.persist_now("scene.open");
        let payload = json!({
            "ok": true,
            "path": relative,
            "title": scene_title(relative),
            "entities": entities,
            "materials": materials,
        });
        *self = next;
        Ok(payload)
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
        // Runtime preview frames are never resumed: drop any frames from a
        // previous run and start invalid (dirty=true when the scene supports it).
        self.runtime_preview = RuntimePreview::default();
        media::clear_preview_frames(&config.out_path("preview"));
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
    ///
    /// A committed apply clears the redo stack and is auto-saved. The save also
    /// runs on the "committed but artifact swap failed" error path (state moved
    /// even though the request returned an error); validation/CAS/render errors
    /// leave the store untouched and do not save.
    pub fn apply_batch(&mut self, request: ApplyRequest) -> Result<Value, StudioError> {
        let config = self.config.clone();
        let revision_before = self.store.revision();
        let generation_before = self.store.generation();
        let result = self.apply_batch_inner(request, &config);
        if result.is_err() {
            cleanup_pending(&config);
        }
        if self.store.revision() != revision_before || self.store.generation() != generation_before {
            self.redo_depth = 0;
            // A committed scene change makes any baked runtime preview stale:
            // remove its frames and expose dirty=true / frames=[] (never persisted).
            self.invalidate_runtime_preview();
            self.persist_now("apply");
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
        self.history_wrapper(HistoryKind::Undo)
    }

    /// Handles `POST /api/redo` (same response shape as undo; `store.redo()`).
    pub fn redo(&mut self) -> Result<Value, StudioError> {
        self.history_wrapper(HistoryKind::Redo)
    }

    /// Runs a history step and, when it committed, tracks the redo depth and
    /// auto-saves the state (including the "committed but artifact swap failed"
    /// error path; empty-stack/render errors leave the state untouched).
    fn history_wrapper(&mut self, kind: HistoryKind) -> Result<Value, StudioError> {
        let config = self.config.clone();
        let is_undo = matches!(kind, HistoryKind::Undo);
        let revision_before = self.store.revision();
        let generation_before = self.store.generation();
        let result = self.navigate_history(kind, &config);
        if result.is_err() {
            cleanup_pending(&config);
        }
        if self.store.revision() != revision_before || self.store.generation() != generation_before {
            if is_undo {
                self.redo_depth += 1;
            } else {
                self.redo_depth = self.redo_depth.saturating_sub(1);
            }
            // undo/redo restore an earlier scene state: a baked preview belongs
            // to the old scene/generation and is invalidated.
            self.invalidate_runtime_preview();
            self.persist_now(if is_undo { "undo" } else { "redo" });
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
        // Continue after the highest restored `cp-N`, skipping any occupied id.
        let id = loop {
            self.checkpoint_seq += 1;
            let candidate = format!("cp-{}", self.checkpoint_seq);
            if !self.checkpoints.iter().any(|checkpoint| checkpoint.id == candidate) {
                break candidate;
            }
        };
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
        // A checkpoint is persisted immediately so it survives a restart.
        self.persist_now("checkpoint");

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

    /// Handles `POST /api/checkpoint-rename` (P2-49): rename one checkpoint in
    /// place. The snapshot bytes, order, revision, generation and undo/redo
    /// stacks are untouched; only the label changes (persisted immediately).
    pub fn rename_checkpoint(&mut self, id: &str, label: String) -> Result<Value, StudioError> {
        let revision = self.store.revision();
        let generation = self.store.generation();
        let previous;
        let summary;
        {
            let Some(checkpoint) = self.checkpoints.iter_mut().find(|checkpoint| checkpoint.id == id) else {
                return Err(StudioError::checkpoint_not_found(id));
            };
            previous = std::mem::replace(&mut checkpoint.label, label.clone());
            summary = checkpoint.summary_json();
        }
        self.add_log(
            LogEntry::new(
                "info",
                "checkpoint.rename",
                format!(
                    "已重命名检查点 {id}：「{previous}」→「{label}」（快照内容/顺序/revision/generation/undo/redo 不变；已持久化）"
                ),
            )
            .with_revision(revision)
            .with_generation(generation)
            .with_checkpoint(id),
        );
        self.persist_now("checkpoint.rename");
        let state_only = self.state_json();
        let mut response = state_only.clone();
        if let Value::Object(map) = &mut response {
            map.insert("checkpoint".to_string(), summary);
            map.insert("state".to_string(), state_only);
        }
        Ok(response)
    }

    /// Handles `POST /api/checkpoint-delete` (P2-49): remove one checkpoint.
    /// The removed snapshot cannot be restored; the scene, revision,
    /// generation, undo/redo stacks and remaining checkpoint order are
    /// untouched. Persisted immediately.
    pub fn delete_checkpoint(&mut self, id: &str) -> Result<Value, StudioError> {
        let revision = self.store.revision();
        let generation = self.store.generation();
        let Some(index) = self.checkpoints.iter().position(|checkpoint| checkpoint.id == id) else {
            return Err(StudioError::checkpoint_not_found(id));
        };
        let removed = self.checkpoints.remove(index);
        let label = removed.label.clone();
        let summary = removed.summary_json();
        self.add_log(
            LogEntry::new(
                "info",
                "checkpoint.delete",
                format!(
                    "已删除检查点 {id}（{label}）：移除内存快照（不可恢复；不改场景/revision/generation/undo/redo；剩余 {} 个，容量 {CHECKPOINT_LIMIT}）",
                    self.checkpoints.len()
                ),
            )
            .with_revision(revision)
            .with_generation(generation)
            .with_checkpoint(id),
        );
        self.persist_now("checkpoint.delete");
        let state_only = self.state_json();
        let mut response = state_only.clone();
        if let Value::Object(map) = &mut response {
            map.insert("deleted".to_string(), summary);
            map.insert("state".to_string(), state_only);
        }
        Ok(response)
    }

    /// Handles `POST /api/restore`: commit a checkpoint snapshot through
    /// `SceneStore::restore` (revision = current + 1, generation + 1, redo
    /// cleared, previous state undoable) and refresh the render artifacts.
    ///
    /// A committed restore clears the redo stack and is auto-saved (also on
    /// the committed-but-artifact-swap-failed error path).
    pub fn restore(&mut self, checkpoint_id: &str) -> Result<Value, StudioError> {
        let config = self.config.clone();
        let revision_before = self.store.revision();
        let generation_before = self.store.generation();
        let result = self.restore_inner(checkpoint_id, &config);
        if result.is_err() {
            cleanup_pending(&config);
        }
        if self.store.revision() != revision_before || self.store.generation() != generation_before {
            self.redo_depth = 0;
            // A restored scene is a new revision+generation: invalidate the preview.
            self.invalidate_runtime_preview();
            self.persist_now("restore");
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
            // Persist the selected model id (restored on resume only if still ready).
            self.persist_now("model.switch");
        }
        Ok(self.models_json())
    }
}

/// Formats an `f32` as a JSON number using its short `f32` representation
/// (`2.0` → 2, `1.3` → 1.3) instead of the widened f64 noise
/// (`1.2999999523162842`). Used for `duration_s` in the runtime descriptor.
fn json_f32(value: f32) -> Value {
    serde_json::from_str::<Value>(&value.to_string()).unwrap_or(Value::Null)
}

/// Returns a human-readable error when any expected `frame-NNN.png` is missing
/// or empty after a sequence render (the renderer is expected to write exactly
/// `frame-000.png` … `frame-{count-1:03}.png`).
fn first_missing_preview_frame(preview_dir: &Path, count: u32) -> Option<String> {
    for index in 0..count {
        let path = preview_dir.join(format!("frame-{index:03}.png"));
        if !media::file_exists_nonempty(&path) {
            return Some(format!(
                "序列帧不完整：缺少或为空 `{}`（期望 {count} 帧：frame-000.png…frame-{:03}.png）",
                path.display(),
                count.saturating_sub(1)
            ));
        }
    }
    None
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
        // --no-persist: unit tests must never read/write the workspace state file.
        StudioState::new(
            Arc::new(config_for(EnvInputs::default(), &["--no-persist"])),
            SceneStore::new(minimal_scene()),
        )
    }

    fn live_state_for_tests() -> StudioState {
        let env = EnvInputs {
            deepseek_api_key: Some("sk-test-only".to_string()),
            ..Default::default()
        };
        StudioState::new(
            Arc::new(config_for(env, &["--no-persist"])),
            SceneStore::new(minimal_scene()),
        )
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
        let args = vec![
            "--out-dir".to_string(),
            out.to_string_lossy().to_string(),
            "--no-persist".to_string(),
        ];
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

    // ── P2-1 project-state persistence tests ─────────────────────────────────

    /// Self-cleaning scratch directory under `out/studio/_unit_tests`.
    struct PersistScratch(PathBuf);

    impl PersistScratch {
        fn new(tag: &str) -> Self {
            let dir = crate::config::engine_root()
                .join("out")
                .join("studio")
                .join("_unit_tests")
                .join(format!(
                    "persist_state_{tag}_{}_{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0)
                ));
            std::fs::create_dir_all(&dir).expect("create persistence scratch dir");
            Self(dir)
        }

        fn state_file(&self) -> PathBuf {
            self.0.join("project_state.json")
        }

        fn out_dir(&self) -> PathBuf {
            self.0.join("out")
        }
    }

    impl Drop for PersistScratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn persistence_args(scratch: &PersistScratch, extra: &[&str]) -> Vec<String> {
        let mut args = vec![
            "--out-dir".to_string(),
            scratch.out_dir().to_string_lossy().to_string(),
            "--state-file".to_string(),
            scratch.state_file().to_string_lossy().to_string(),
        ];
        for arg in extra {
            args.push((*arg).to_string());
        }
        args
    }

    fn persistence_state(scratch: &PersistScratch, env: EnvInputs, extra: &[&str]) -> StudioState {
        let args = persistence_args(scratch, extra);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        StudioState::new(Arc::new(config_for(env, &args)), SceneStore::new(minimal_scene()))
    }

    /// A persisted snapshot with a changed scene/revision, two checkpoints
    /// (`cp-1`, `cp-5`), three old log entries, non-zero usage and model `mock`.
    fn persisted_fixture() -> PersistedState {
        let mut scene = minimal_scene();
        scene.revision = 7;
        if let Some(hero) = scene.entities.get_mut("hero_cube") {
            hero.name = Some("Persisted Hero".to_string());
        }
        let mut first_snapshot = minimal_scene();
        first_snapshot.revision = 3;
        let second_snapshot = scene.clone();
        let mut log = Vec::new();
        for (offset, event) in ["studio.start", "apply", "checkpoint"].iter().enumerate() {
            let mut entry = LogEntry::new("info", event, format!("old {event}"));
            entry.seq = 10 + offset as u64;
            entry.at = "2026-12-16T08:00:00.000Z".to_string();
            log.push(entry);
        }
        PersistedState {
            state_version: STATE_VERSION,
            saved_at: "2026-12-17T10:00:00.000Z".to_string(),
            server_version: Some("0.1.0".to_string()),
            api_version: Some(2),
            model_id: "mock".to_string(),
            scene,
            checkpoints: vec![
                PersistedCheckpoint {
                    id: "cp-1".to_string(),
                    label: "first".to_string(),
                    revision: 3,
                    generation: 2,
                    scene: first_snapshot,
                },
                PersistedCheckpoint {
                    id: "cp-5".to_string(),
                    label: "later".to_string(),
                    revision: 7,
                    generation: 4,
                    scene: second_snapshot,
                },
            ],
            log,
            usage: UsageTotals {
                requests: 3,
                attempts: 4,
                prompt_tokens: 300,
                completion_tokens: 40,
                reasoning_tokens: 3,
                cached_tokens: 2,
            },
        }
    }

    fn write_fixture(path: &Path, fixture: &PersistedState) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create fixture dir");
        }
        persistence::save_state_atomic(path, fixture).expect("write fixture state");
    }

    #[test]
    fn resume_restores_scene_revision_checkpoints_usage_model_and_log_but_resets_generation_and_history() {
        let scratch = PersistScratch::new("resume");
        let fixture = persisted_fixture();
        write_fixture(&scratch.state_file(), &fixture);
        let expected_usage = fixture.usage.clone();

        let mut state = persistence_state(&scratch, EnvInputs::default(), &[]);
        state.init_persistence();

        // Resumed flag / persistence summary.
        assert!(state.persistence.enabled);
        assert!(state.persistence.resumed_on_start);
        assert_eq!(state.persistence.saved_at.as_deref(), Some("2026-12-17T10:00:00.000Z"));
        assert_eq!(state.persistence.last_load_error, None);
        assert!(state.persistence.note().contains("从 state 文件恢复"));
        assert!(state.persistence.note().contains("不恢复 generation"));
        let persistence = state.state_json()["persistence"].clone();
        assert_eq!(persistence.as_object().expect("object").len(), 5);
        assert_eq!(persistence["enabled"], true);
        assert_eq!(persistence["resumed_on_start"], true);
        assert_eq!(persistence["saved_at"], "2026-12-17T10:00:00.000Z");
        assert!(persistence["path"].as_str().expect("path").ends_with("project_state.json"));

        // Scene with its revision; generation reset; history stacks empty.
        assert_eq!(state.store.revision(), 7);
        assert_eq!(state.store.scene().revision, 7);
        assert_eq!(state.store.generation(), 0, "generation is never persisted");
        assert_eq!(
            state.store.scene().entities["hero_cube"].name.as_deref(),
            Some("Persisted Hero")
        );
        assert!(!state.store.can_undo());
        assert!(!state.store.can_redo());
        assert_eq!(state.store.undo_depth(), 0);
        assert_eq!(state.redo_depth, 0);

        // Checkpoints with their original ids/labels/snapshots; sequence continues after cp-5.
        let ids: Vec<&str> = state.checkpoints.iter().map(|cp| cp.id.as_str()).collect();
        assert_eq!(ids, vec!["cp-1", "cp-5"]);
        assert_eq!(state.checkpoints[0].label, "first");
        assert_eq!(state.checkpoints[0].revision, 3);
        assert_eq!(state.checkpoints[0].generation, 2);
        assert_eq!(state.checkpoints[0].scene.revision, 3);
        assert_eq!(state.checkpoints[1].label, "later");
        assert_eq!(state.checkpoints[1].scene.revision, 7);
        assert_eq!(state.checkpoint_seq, 5);

        // Usage / model / log restored; startup entries appended after the old log.
        assert_eq!(state.usage, expected_usage);
        assert_eq!(state.selected_model_id, "mock");
        assert_eq!(state.log.len(), 3 + 4);
        assert_eq!(state.log[0].seq, 10);
        assert_eq!(state.log[0].event, "studio.start");
        assert_eq!(state.log[3].event, "studio.start");
        assert!(state.log[3].message.contains("已从状态文件恢复"));
        assert_eq!(state.log[4].event, "studio.mode");
        assert_eq!(state.log[5].event, "studio.models");
        assert_eq!(state.log[6].event, "persistence.resumed");
        assert!(state.log[6].message.contains("revision 7"));
        assert!(state.log[6].message.contains("generation 重置为 0"));
        assert_eq!(state.log_seq, 16);
        assert!(!state.log.iter().any(|entry| entry.event == "persistence.load_failed"));
        assert!(!state.log.iter().any(|entry| entry.event == "persistence.model_fallback"));

        // The next checkpoint continues after the restored max id and is auto-saved.
        let response = state.create_checkpoint(CheckpointRequest {
            label: Some("after-resume".to_string()),
        });
        assert_eq!(response["checkpoint"]["id"], "cp-6");
        assert_eq!(response["checkpoint"]["label"], "after-resume");
        assert_eq!(response["state"]["checkpoints"].as_array().expect("array").len(), 3);
        assert_eq!(state.persistence.save_count, 1);
        assert!(state.persistence.saved_at.is_some());
        assert!(state.persistence.saved_at.as_deref() != Some("2026-12-17T10:00:00.000Z"));
        let saved = persistence::load_state(&scratch.state_file()).expect("state file saved by checkpoint");
        assert_eq!(saved.state_version, 1);
        assert_eq!(saved.scene.revision, 7);
        assert_eq!(saved.model_id, "mock");
        assert_eq!(saved.usage, expected_usage);
        let saved_ids: Vec<&str> = saved.checkpoints.iter().map(|cp| cp.id.as_str()).collect();
        assert_eq!(saved_ids, vec!["cp-1", "cp-5", "cp-6"]);
        assert_eq!(saved.checkpoints[2].label, "after-resume");
        assert_eq!(saved.log.last().expect("last log").event, "checkpoint");
        assert_eq!(saved.log.last().expect("last log").seq, 17);
    }

    #[test]
    fn resume_trims_restored_log_to_last_200_and_keeps_sequence_monotonic() {
        let scratch = PersistScratch::new("resume_logcap");
        let mut fixture = persisted_fixture();
        fixture.log = (1..=250u64)
            .map(|seq| {
                let mut entry = LogEntry::new("info", "old.apply", format!("old {seq}"));
                entry.seq = seq;
                entry.at = "2026-12-16T08:00:00.000Z".to_string();
                entry
            })
            .collect();
        write_fixture(&scratch.state_file(), &fixture);

        let mut state = persistence_state(&scratch, EnvInputs::default(), &[]);
        state.init_persistence();
        assert_eq!(state.log.len(), LOG_LIMIT);
        // Last 200 restored (51..=250) + 4 startup entries, trimmed back to 200: 55..=250 + new 4.
        assert_eq!(state.log[0].seq, 55);
        assert_eq!(state.log.last().expect("last").event, "persistence.resumed");
        let resumed = state.log.iter().find(|entry| entry.event == "persistence.resumed").expect("resume log");
        assert_eq!(resumed.seq, 254);
        assert_eq!(state.log_seq, 254);
        let events: Vec<&str> = state.log.iter().map(|entry| entry.event.as_str()).collect();
        assert!(events.contains(&"studio.start"));
    }

    #[test]
    fn resume_restores_model_id_only_when_ready_and_logs_fallback() {
        // Mock mode + persisted DeepSeek model (not_configured) -> fallback to mock + warning.
        let scratch = PersistScratch::new("resume_model");
        let mut fixture = persisted_fixture();
        fixture.model_id = "deepseek/deepseek-v4-pro".to_string();
        write_fixture(&scratch.state_file(), &fixture);
        let mut state = persistence_state(&scratch, EnvInputs::default(), &[]);
        state.init_persistence();
        assert_eq!(state.selected_model_id, "mock");
        assert_eq!(state.state_json()["model"]["id"], "mock");
        assert!(state.persistence.resumed_on_start);
        let fallback = state
            .log
            .iter()
            .find(|entry| entry.event == "persistence.model_fallback")
            .expect("fallback log");
        assert_eq!(fallback.level, "warn");
        assert!(fallback.message.contains("deepseek/deepseek-v4-pro"));
        assert!(fallback.message.contains("mock"));
        assert!(state.persistence.note().contains("deepseek/deepseek-v4-pro"));
        assert!(state.persistence.note().contains("回退"));

        // Live mode + persisted v4-pro (ready) -> restored as-is, no fallback warning.
        let live_env = EnvInputs {
            deepseek_api_key: Some("sk-test-only".to_string()),
            ..Default::default()
        };
        let mut state = persistence_state(&scratch, live_env.clone(), &[]);
        state.init_persistence();
        assert_eq!(state.selected_model_id, "deepseek/deepseek-v4-pro");
        assert_eq!(state.state_json()["model"]["id"], "deepseek/deepseek-v4-pro");
        assert_eq!(state.state_json()["model"]["provider"], "deepseek");
        assert!(!state.log.iter().any(|entry| entry.event == "persistence.model_fallback"));
        assert!(!state.persistence.note().contains("回退"));

        // Live mode + persisted mock (ready) -> restores mock, not the deepseek default.
        let mut fixture = persisted_fixture();
        fixture.model_id = "mock".to_string();
        write_fixture(&scratch.state_file(), &fixture);
        let mut state = persistence_state(&scratch, live_env.clone(), &[]);
        state.init_persistence();
        assert_eq!(state.selected_model_id, "mock");
        assert!(!state.log.iter().any(|entry| entry.event == "persistence.model_fallback"));

        // Unknown persisted id -> default model + warning.
        let mut fixture = persisted_fixture();
        fixture.model_id = "nope/unknown".to_string();
        write_fixture(&scratch.state_file(), &fixture);
        let mut state = persistence_state(&scratch, live_env.clone(), &[]);
        state.init_persistence();
        assert_eq!(state.selected_model_id, "deepseek/deepseek-flash");
        let fallback = state
            .log
            .iter()
            .find(|entry| entry.event == "persistence.model_fallback")
            .expect("fallback log");
        assert!(fallback.message.contains("nope/unknown"));
        assert!(fallback.message.contains("deepseek/deepseek-flash"));
    }

    #[test]
    fn fresh_ignores_and_then_overwrites_resumed_state() {
        let scratch = PersistScratch::new("fresh");
        // Populate a state file: startup save + checkpoint + usage (each auto-saves).
        let mut first = persistence_state(&scratch, EnvInputs::default(), &[]);
        first.init_persistence();
        assert!(first.log.iter().any(|entry| entry.event == "persistence.start"));
        assert!(first.persist_now("startup"));
        let _ = first.create_checkpoint(CheckpointRequest { label: Some("old-cp".to_string()) });
        first.record_prompt_usage(1, &UsageTotals::default());
        let before = persistence::load_state(&scratch.state_file()).expect("state before --fresh");
        assert_eq!(before.checkpoints.len(), 1);
        assert_eq!(before.usage.requests, 1);
        let before_saved_at = before.saved_at.clone();

        // --fresh: ignore the file, start from --scene, keep persistence on.
        let mut fresh = persistence_state(&scratch, EnvInputs::default(), &["--fresh"]);
        fresh.init_persistence();
        assert!(!fresh.persistence.resumed_on_start);
        assert_eq!(fresh.persistence.last_load_error, None);
        assert!(fresh.persistence.note().contains("--fresh"));
        assert_eq!(fresh.store.revision(), 0);
        assert_eq!(fresh.store.generation(), 0);
        assert!(fresh.checkpoints.is_empty());
        assert_eq!(fresh.usage, UsageTotals::default());
        assert!(fresh.log.iter().any(|entry| entry.event == "persistence.fresh"));
        assert!(!fresh.log.iter().any(|entry| entry.event == "persistence.load_failed"));
        assert!(!fresh.log.iter().any(|entry| entry.event == "checkpoint"));
        assert!(!fresh.log.iter().any(|entry| entry.event == "persistence.resumed"));
        assert_eq!(fresh.selected_model_id, "mock");

        // Startup save overwrites the old file with the fresh state.
        assert!(fresh.persist_now("startup"));
        let after = persistence::load_state(&scratch.state_file()).expect("state after --fresh startup save");
        assert_eq!(after.checkpoints.len(), 0);
        assert_eq!(after.usage.requests, 0);
        assert_eq!(after.scene.revision, 0);
        assert_ne!(after.saved_at, before_saved_at);
        let events: Vec<&str> = after.log.iter().map(|entry| entry.event.as_str()).collect();
        assert!(events.contains(&"persistence.fresh"));
        assert!(events.contains(&"studio.start"));
        assert!(!events.contains(&"checkpoint"));
        assert!(!events.contains(&"apply"));

        // --fresh also ignores a corrupt file (no load_failed warning) and repairs it.
        std::fs::write(scratch.state_file(), "{ corrupt on purpose").expect("write corrupt");
        let mut fresh = persistence_state(&scratch, EnvInputs::default(), &["--fresh"]);
        fresh.init_persistence();
        assert!(!fresh.persistence.resumed_on_start);
        assert_eq!(fresh.persistence.last_load_error, None);
        assert!(!fresh.log.iter().any(|entry| entry.event == "persistence.load_failed"));
        assert!(fresh.log.iter().any(|entry| entry.event == "persistence.fresh"));
        assert!(fresh.persist_now("startup"));
        let repaired = persistence::load_state(&scratch.state_file()).expect("fresh startup save repairs corrupt file");
        assert_eq!(repaired.scene.revision, 0);
    }

    #[test]
    fn corrupt_or_incompatible_state_file_falls_back_to_scene_and_is_repaired() {
        let scratch = PersistScratch::new("corrupt");
        std::fs::write(scratch.state_file(), "{ not valid json").expect("write corrupt");
        let mut state = persistence_state(&scratch, EnvInputs::default(), &[]);
        state.init_persistence();
        assert!(!state.persistence.resumed_on_start);
        assert!(state.persistence.last_load_error.is_some());
        assert!(state.persistence.note().contains("无法恢复"));
        assert!(state.persistence.note().contains("回退到 --scene"));
        assert_eq!(state.store.revision(), 0);
        assert_eq!(state.store.generation(), 0);
        assert!(state.checkpoints.is_empty());
        assert_eq!(state.usage, UsageTotals::default());
        assert_eq!(state.selected_model_id, "mock");
        assert_eq!(state.log.len(), 4, "3 startup entries + persistence.load_failed");
        let failed = state.log.last().expect("last log");
        assert_eq!(failed.event, "persistence.load_failed");
        assert_eq!(failed.level, "warn");
        assert!(failed.message.contains("state 文件"));
        assert!(failed.message.contains("回退到 --scene"));
        assert_eq!(state.state_json()["persistence"]["resumed_on_start"], false);
        assert_eq!(state.state_json()["persistence"]["enabled"], true);
        // Startup save overwrites the corrupt file with a valid initial state.
        assert!(state.persist_now("startup"));
        let repaired = persistence::load_state(&scratch.state_file()).expect("corrupt file repaired by startup save");
        assert_eq!(repaired.scene.revision, 0);
        assert_eq!(repaired.checkpoints.len(), 0);
        assert!(repaired.log.iter().any(|entry| entry.event == "persistence.load_failed"));
        assert!(state.persistence.last_load_error.is_some(), "load error kept for diagnostics");
        assert_eq!(state.persistence.last_save_error, None);
        assert!(state.persistence.saved_at.is_some());

        // Valid JSON but invalid scene -> fallback, not a crash or silent resume.
        let mut bad_scene = persisted_fixture();
        bad_scene.scene.settings.width = 0;
        write_fixture(&scratch.state_file(), &bad_scene);
        let mut state = persistence_state(&scratch, EnvInputs::default(), &[]);
        state.init_persistence();
        assert!(!state.persistence.resumed_on_start);
        assert!(state.persistence.last_load_error.as_deref().expect("reason").contains("scene 校验失败"));
        assert_eq!(state.store.revision(), 0);
        assert!(state.checkpoints.is_empty());
        assert!(state.log.iter().any(|entry| entry.event == "persistence.load_failed" && entry.message.contains("scene 校验失败")));

        // Unsupported state_version -> fallback with a clear reason.
        let mut bad_version = persisted_fixture();
        bad_version.state_version = 2;
        write_fixture(&scratch.state_file(), &bad_version);
        let mut state = persistence_state(&scratch, EnvInputs::default(), &[]);
        state.init_persistence();
        assert!(!state.persistence.resumed_on_start);
        assert!(state.persistence.last_load_error.as_deref().expect("reason").contains("state_version 2"));
        assert_eq!(state.store.revision(), 0);
        assert!(state.checkpoints.is_empty());
        assert_eq!(state.usage, UsageTotals::default());
    }

    #[test]
    fn no_persist_never_reads_or_writes_the_state_file() {
        let scratch = PersistScratch::new("nopersist");
        let fixture = persisted_fixture();
        write_fixture(&scratch.state_file(), &fixture);
        let bytes_before = std::fs::read(scratch.state_file()).expect("read state before");

        let mut state = persistence_state(&scratch, EnvInputs::default(), &["--no-persist"]);
        state.init_persistence();
        assert!(!state.persistence.enabled);
        assert!(!state.persistence.resumed_on_start);
        assert_eq!(state.persistence.saved_at, None);
        assert_eq!(state.persistence.last_load_error, None);
        assert!(state.persistence.note().contains("--no-persist"));
        assert_eq!(state.store.revision(), 0);
        assert_eq!(state.store.generation(), 0);
        assert!(state.checkpoints.is_empty());
        assert_eq!(state.usage, UsageTotals::default());
        assert!(state.log.iter().any(|entry| entry.event == "persistence.disabled"));
        assert!(!state.log.iter().any(|entry| entry.event == "persistence.resumed"));
        assert_eq!(state.state_json()["persistence"]["enabled"], false);

        assert!(!state.persist_now("startup"));
        state.record_prompt_usage(1, &UsageTotals::default());
        let response = state.create_checkpoint(CheckpointRequest { label: Some("ephemeral".to_string()) });
        assert_eq!(response["checkpoint"]["id"], "cp-1");
        assert!(!state.persist_now("apply"));
        assert_eq!(state.persistence.saved_at, None);
        assert_eq!(state.persistence.save_count, 0);
        assert_eq!(state.persistence.last_save_error, None);

        // The state file on disk was neither resumed nor touched.
        let bytes_after = std::fs::read(scratch.state_file()).expect("read state after");
        assert_eq!(bytes_before, bytes_after);
        let untouched = persistence::load_state(&scratch.state_file()).expect("state file still valid");
        assert_eq!(untouched.model_id, fixture.model_id);
        assert_eq!(untouched.checkpoints.len(), 2);
        assert_eq!(untouched.scene.revision, 7);
        assert_eq!(state.log.iter().filter(|entry| entry.event == "persistence.save_failed").count(), 0);
    }

    #[test]
    fn startup_save_writes_v1_state_and_a_failed_save_is_non_fatal_and_recovers() {
        let scratch = PersistScratch::new("startup_save");
        let mut state = persistence_state(&scratch, EnvInputs::default(), &[]);
        state.init_persistence();
        assert!(!state.persistence.exists());
        assert!(state.persist_now("startup"));
        assert_eq!(state.persistence.save_count, 1);
        assert_eq!(state.persistence.last_save_error, None);
        let saved = persistence::load_state(&scratch.state_file()).expect("startup-saved state");
        assert_eq!(saved.state_version, 1);
        assert_eq!(saved.saved_at, state.persistence.saved_at.clone().expect("saved_at"));
        assert_eq!(saved.model_id, "mock");
        assert_eq!(saved.scene.revision, 0);
        assert!(saved.checkpoints.is_empty());
        assert_eq!(saved.usage, UsageTotals::default());
        assert_eq!(saved.log.len(), 4);
        assert_eq!(saved.log.last().expect("last").event, "persistence.start");
        let state_json = state.state_json();
        assert_eq!(state_json["persistence"]["saved_at"], saved.saved_at);
        assert_eq!(state_json["persistence"]["resumed_on_start"], false);

        // A failing state-file path (a directory) must not break the server or
        // already-successful operations: the failure is recorded, logged and
        // later saves retry.
        let blocked = scratch.0.join("blocked_state_dir");
        std::fs::create_dir_all(&blocked).expect("blocked dir");
        let args = vec![
            "--out-dir".to_string(),
            scratch.out_dir().to_string_lossy().to_string(),
            "--state-file".to_string(),
            blocked.to_string_lossy().to_string(),
        ];
        let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
        let config = config_for(EnvInputs::default(), &args_ref);
        let mut failing = StudioState::new(Arc::new(config), SceneStore::new(minimal_scene()));
        failing.init_persistence();
        assert!(failing.persistence.enabled);
        assert!(!failing.persistence.exists(), "a directory is not a state file");
        assert!(!failing.persist_now("startup"));
        assert!(failing.persistence.last_save_error.is_some());
        assert!(failing.persistence.note().contains("最近一次自动保存失败"));
        assert_eq!(failing.persistence.saved_at, None);
        assert_eq!(failing.persistence.save_count, 0);
        assert_eq!(failing.log.last().expect("last").event, "persistence.save_failed");
        assert_eq!(failing.log.last().expect("last").level, "error");

        // A committed checkpoint still succeeds while saves fail (in-memory state intact).
        let response = failing.create_checkpoint(CheckpointRequest { label: Some("still-works".to_string()) });
        assert_eq!(response["checkpoint"]["id"], "cp-1");
        assert_eq!(response["checkpoint"]["label"], "still-works");
        assert_eq!(response["revision"], 0);
        assert_eq!(status_check_ok(&failing), true);
        assert_eq!(failing.log.last().expect("last").event, "persistence.save_failed");
        assert_eq!(failing.persistence.last_save_error.as_deref().is_some(), true);
        assert_eq!(failing.persistence.saved_at, None);

        // Recover by pointing the state file at a writable path: the next save
        // succeeds, clears the error and persists the in-memory checkpoint/log.
        failing.persistence.path = scratch.state_file();
        failing.persistence.path_label = "out/studio/_unit_tests/recovered.json".to_string();
        assert!(failing.persist_now("after-recover"));
        assert_eq!(failing.persistence.last_save_error, None);
        assert!(!failing.persistence.note().contains("最近一次自动保存失败"));
        assert_eq!(failing.persistence.save_count, 1);
        assert!(failing.persistence.saved_at.is_some());
        let recovered = persistence::load_state(&scratch.state_file()).expect("recovered state");
        assert_eq!(recovered.checkpoints.len(), 1);
        assert_eq!(recovered.checkpoints[0].id, "cp-1");
        assert_eq!(recovered.checkpoints[0].label, "still-works");
        assert!(recovered.log.iter().any(|entry| entry.event == "persistence.save_failed"));
        assert!(recovered.log.iter().any(|entry| entry.event == "checkpoint"));
    }

    /// Small readability helper for the failing-save test: the store/history
    /// state stayed usable after the failed saves.
    fn status_check_ok(state: &StudioState) -> bool {
        state.store.revision() == 0
            && state.store.generation() == 0
            && state.checkpoints.len() == 1
            && state.selected_model_id == "mock"
    }

    #[test]
    fn diagnostics_json_exposes_minimal_runtime_facts_error_counters_and_persistence_summary() {
        let mut state = state_for_tests(); // --no-persist
        let diag = state.diagnostics_json();
        assert_eq!(diag["server_version"], SERVER_VERSION);
        assert_eq!(diag["api_version"], API_VERSION);
        assert_eq!(diag["contract"], CONTRACT);
        assert_eq!(diag["pid"], std::process::id());
        assert!(diag["uptime_ms"].as_u64().is_some());
        assert!(diag["build"]["debug_assertions"].as_bool().is_some());
        assert_eq!(diag["build"]["debug_assertions"], cfg!(debug_assertions));
        assert_eq!(diag["scene"]["path"], "examples/nx/minimal_scene.json");
        assert_eq!(diag["scene"]["revision"], 0);
        assert_eq!(diag["scene"]["generation"], 0);
        assert_eq!(diag["scene"]["entities"], 5);
        assert_eq!(diag["scene"]["resolution"]["width"], 640);
        assert_eq!(diag["resumed_on_start"], false);
        assert_eq!(diag["state_file"]["enabled"], false);
        assert_eq!(diag["state_file"]["resumed_on_start"], false);
        assert_eq!(diag["state_file"]["saved_at"], Value::Null);
        assert_eq!(diag["model"]["id"], "mock");
        assert_eq!(diag["model"]["provider"], "mock");
        assert_eq!(diag["model"]["status"], "ready");
        assert_eq!(diag["model"]["ready"], true);
        assert_eq!(diag["history"]["can_undo"], false);
        assert_eq!(diag["history"]["can_redo"], false);
        assert_eq!(diag["history"]["undo_depth"], 0);
        assert_eq!(diag["history"]["redo_depth"], 0);
        assert_eq!(diag["history"]["undo_limit"], UNDO_LIMIT);
        assert_eq!(diag["checkpoint_count"], 0);
        assert_eq!(diag["checkpoint_limit"], CHECKPOINT_LIMIT);
        assert_eq!(diag["usage"]["requests"], 0);
        for key in ["last_apply_ms", "last_undo_ms", "last_redo_ms", "last_restore_ms", "last_render_ms", "applies", "undos", "redos", "restores"] {
            assert!(diag["timings"].get(key).is_some(), "timings missing {key}");
        }
        assert_eq!(diag["errors"]["total"], 0);
        assert_eq!(diag["errors"]["last"], Value::Null);
        assert_eq!(diag["persistence"]["enabled"], false);
        assert!(diag["notes"].as_array().expect("notes array").len() >= 3);
        assert!(!diag.to_string().contains("sk-test"));

        // record_error updates only the diagnostics counters (not the audit log).
        let log_len = state.log.len();
        state.record_error(409, "C_NO_UNDO", "nothing to undo", Some("undo"));
        state.record_error(404, "E_NOT_FOUND", "nope", None);
        let diag = state.diagnostics_json();
        assert_eq!(diag["errors"]["total"], 2);
        assert_eq!(diag["errors"]["last"]["code"], "E_NOT_FOUND");
        assert_eq!(diag["errors"]["last"]["status"], 404);
        assert_eq!(diag["errors"]["last"]["message"], "nope");
        assert_eq!(state.log.len(), log_len);
        assert_eq!(diag["checkpoint_count"], 0);

        // /api/state carries the exact 5-field persistence summary + endpoint links.
        let state_json = state.state_json();
        assert_eq!(state_json["persistence"].as_object().expect("object").len(), 5);
        for key in ["enabled", "path", "resumed_on_start", "saved_at", "note"] {
            assert!(state_json["persistence"].get(key).is_some(), "persistence missing {key}");
        }
        assert_eq!(state_json["links"]["persistence"], "/api/persistence");
        assert_eq!(state_json["links"]["diagnostics"], "/api/diagnostics");
        assert!(state_json["persistence"]["note"].as_str().expect("note").contains("--no-persist"));
    }

    // ── P2-1 runtime preview tests ───────────────────────────────────────────

    fn orbit_scene() -> Scene {
        Scene::from_json_str(include_str!("../../../demos/scenes/orbit-showcase.json"))
            .expect("embedded orbit-showcase scene")
    }

    /// A state around `scene` with a self-cleaning scratch out-dir and
    /// `--no-persist` (unit tests never touch the workspace state file).
    fn runtime_state(scratch: &PersistScratch, scene: Scene) -> StudioState {
        let args = persistence_args(scratch, &["--no-persist"]);
        let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
        StudioState::new(
            Arc::new(config_for(EnvInputs::default(), &args_ref)),
            SceneStore::new(scene),
        )
    }

    #[test]
    fn runtime_descriptor_for_scene_without_runtime_is_unavailable_with_frozen_shape() {
        let state = state_for_tests(); // minimal_scene: no runtime block, no motion
        let descriptor = state.runtime_json();
        let mut keys: Vec<&str> = descriptor
            .as_object()
            .expect("descriptor object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "available",
                "dirty",
                "duration_s",
                "fps",
                "frame_count",
                "frames",
                "loop",
                "preview_ms",
                "reason",
                "rendered",
                "rendered_at",
                "rendered_generation",
                "rendered_revision",
                "scene_generation",
                "scene_revision",
            ]
        );
        assert_eq!(descriptor["available"], false);
        assert_eq!(
            descriptor["reason"],
            "scene has no runtime, motion, animation or telemetry"
        );
        assert_eq!(descriptor["frames"].as_array().expect("frames array").len(), 0);
        assert_eq!(descriptor["rendered"], false);
        assert_eq!(descriptor["dirty"], false);
        assert_eq!(descriptor["rendered_revision"], Value::Null);
        assert_eq!(descriptor["rendered_generation"], Value::Null);
        assert_eq!(descriptor["rendered_at"], Value::Null);
        assert_eq!(descriptor["preview_ms"], Value::Null);
        // fps / duration / loop / frame_count still come from runtime_settings() (defaults).
        assert_eq!(descriptor["fps"], 8);
        assert_eq!(descriptor["duration_s"].as_f64(), Some(2.0));
        assert_eq!(descriptor["loop"], true);
        assert_eq!(descriptor["frame_count"], 16);
        assert_eq!(descriptor["scene_revision"], 0);
        assert_eq!(descriptor["scene_generation"], 0);

        // /api/state embeds the same descriptor + a link; diagnostics has a summary.
        let state_json = state.state_json();
        assert_eq!(state_json["runtime"], descriptor);
        assert_eq!(state_json["links"]["runtime"], "/api/runtime");
        let diagnostics = state.diagnostics_json();
        assert_eq!(diagnostics["runtime"]["available"], false);
        assert_eq!(diagnostics["runtime"]["dirty"], false);
        assert_eq!(diagnostics["runtime"]["frame_count"], 16);
        assert_eq!(diagnostics["runtime"]["frame_urls"], 0);
        assert_eq!(diagnostics["runtime"]["rendered"], false);
        assert_eq!(state.runtime_frame_state(), (false, 0));

        // No preview possible → 422 E_NO_RUNTIME, no render attempted, no log/state change.
        let mut state = state;
        let log_len = state.log.len();
        let before = (state.store.revision(), state.store.generation(), state.store.undo_depth());
        let config = state.config.clone();
        let called = std::cell::Cell::new(false);
        let error = state
            .runtime_preview_with(&config, |_scene, _out_dir| {
                called.set(true);
                Ok(())
            })
            .expect_err("minimal scene has no runtime preview");
        assert!(!called.get(), "render must not be invoked for an unsupported scene");
        assert_eq!(error.status, 422);
        assert_eq!(error.code, "E_NO_RUNTIME");
        assert!(error.message.contains("scene has no runtime, motion, animation or telemetry"));
        assert!(error.extra.iter().any(|(key, value)| key == "reason" && value == "scene has no runtime, motion, animation or telemetry"));
        assert_eq!(state.log.len(), log_len, "422 E_NO_RUNTIME does not write an audit entry");
        assert_eq!(
            (state.store.revision(), state.store.generation(), state.store.undo_depth()),
            before
        );
        assert_eq!(state.state_json()["runtime"]["available"], false);
    }

    #[test]
    fn runtime_descriptor_for_orbit_scene_tracks_dirty_frames_and_last_render_metadata() {
        let scratch = PersistScratch::new("runtime_orbit");
        let mut state = runtime_state(&scratch, orbit_scene());

        // Freshly loaded previewable scene: available, dirty, no frames yet.
        let d = state.runtime_json();
        assert_eq!(d["available"], true);
        assert_eq!(d["reason"], Value::Null);
        assert_eq!(d["fps"], 8);
        assert_eq!(d["duration_s"].as_f64(), Some(2.0));
        assert_eq!(d["loop"], true);
        assert_eq!(d["frame_count"], 16);
        assert_eq!(d["frames"].as_array().expect("frames").len(), 0);
        assert_eq!(d["rendered"], false);
        assert_eq!(d["dirty"], true);
        assert_eq!(d["rendered_revision"], Value::Null);
        assert_eq!(d["rendered_generation"], Value::Null);
        assert_eq!(d["rendered_at"], Value::Null);
        assert_eq!(d["preview_ms"], Value::Null);
        assert_eq!(d["scene_revision"], 0);
        assert_eq!(d["scene_generation"], 0);

        // Simulate a successful preview for the current revision/generation.
        state.runtime_preview.active = true;
        state.runtime_preview.frame_count = 16;
        state.runtime_preview.rendered_revision = Some(0);
        state.runtime_preview.rendered_generation = Some(0);
        state.runtime_preview.rendered_at = Some("2026-12-17T14:00:00.000Z".to_string());
        state.runtime_preview.preview_ms = Some(123.5);
        let d = state.runtime_json();
        assert_eq!(d["rendered"], true);
        assert_eq!(d["dirty"], false);
        let frames: Vec<&str> = d["frames"]
            .as_array()
            .expect("frames")
            .iter()
            .map(|frame| frame.as_str().expect("frame url"))
            .collect();
        assert_eq!(frames.len(), 16);
        assert_eq!(frames[0], "/files/preview/frame-000.png");
        assert_eq!(frames[8], "/files/preview/frame-008.png");
        assert_eq!(frames[15], "/files/preview/frame-015.png");
        assert_eq!(d["rendered_revision"], 0);
        assert_eq!(d["rendered_generation"], 0);
        assert_eq!(d["rendered_at"], "2026-12-17T14:00:00.000Z");
        assert_eq!(d["preview_ms"], 123.5);
        assert_eq!(state.runtime_frame_state(), (true, 16));

        // A generation mismatch alone makes the preview stale (safety net even
        // before/without explicit invalidation): rendered=false, dirty=true, no frames.
        state.runtime_preview.rendered_generation = Some(1);
        let d = state.runtime_json();
        assert_eq!(d["rendered"], false);
        assert_eq!(d["dirty"], true);
        assert_eq!(d["frames"].as_array().expect("frames").len(), 0);
        assert_eq!(d["rendered_revision"], 0);
        assert_eq!(d["rendered_generation"], 1);
        assert_eq!(state.runtime_frame_state(), (false, 0));

        // Explicit invalidation (what apply/undo/redo/restore call): active off,
        // frames empty, last-render metadata kept for diagnostics.
        state.runtime_preview.rendered_generation = Some(0);
        assert_eq!(state.runtime_frame_state(), (true, 16));
        state.invalidate_runtime_preview();
        assert!(!state.runtime_preview.active);
        assert_eq!(state.runtime_preview.frame_count, 0);
        let d = state.runtime_json();
        assert_eq!(d["rendered"], false);
        assert_eq!(d["dirty"], true);
        assert_eq!(d["frames"].as_array().expect("frames").len(), 0);
        assert_eq!(d["rendered_revision"], 0);
        assert_eq!(d["rendered_generation"], 0);
        assert_eq!(d["rendered_at"], "2026-12-17T14:00:00.000Z");
        assert_eq!(d["preview_ms"], 123.5);
        assert_eq!(state.runtime_frame_state(), (false, 0));

        // Available via motion alone (no runtime block) → runtime_settings() defaults.
        let mut motion_only = orbit_scene();
        motion_only.runtime = None;
        assert!(motion_only.has_motion());
        assert!(motion_only.supports_runtime_preview());
        let state = runtime_state(&PersistScratch::new("runtime_motion_only"), motion_only);
        let d = state.runtime_json();
        assert_eq!(d["available"], true);
        assert_eq!(d["reason"], Value::Null);
        assert_eq!(d["fps"], 8);
        assert_eq!(d["duration_s"].as_f64(), Some(2.0));
        assert_eq!(d["loop"], true);
        assert_eq!(d["frame_count"], 16);
        assert_eq!(d["dirty"], true);

        // Runtime block alone (no motion) with custom fps/duration/loop → frame_count 6.
        let mut runtime_only = minimal_scene();
        runtime_only.runtime = Some(nx_scene::RuntimeSettings {
            fps: 4,
            duration_s: 1.5,
            looping: false,
        });
        assert!(runtime_only.supports_runtime_preview());
        assert!(!runtime_only.has_motion());
        let state = runtime_state(&PersistScratch::new("runtime_block_only"), runtime_only);
        let d = state.runtime_json();
        assert_eq!(d["available"], true);
        assert_eq!(d["fps"], 4);
        assert_eq!(d["duration_s"].as_f64(), Some(1.5));
        assert_eq!(d["loop"], false);
        assert_eq!(d["frame_count"], 6);
        assert_eq!(d["dirty"], true);
    }

    #[test]
    fn runtime_animator_only_scene_is_available_and_preview_passes_the_e_no_runtime_gate() {
        // Animation showcase with its `runtime` block removed: the animators are
        // the only thing that makes the scene previewable (no runtime, no motion).
        let mut scene = Scene::from_json_str(include_str!("../../../demos/scenes/animation-showcase.json"))
            .expect("animation-showcase scene");
        scene.runtime = None;
        assert!(scene.has_animation());
        assert!(!scene.has_motion());
        assert!(scene.supports_runtime_preview(), "an animator alone enables runtime preview");
        let scratch = PersistScratch::new("runtime_animator_only");
        let mut state = runtime_state(&scratch, scene);
        let config = state.config.clone();

        // Defaults apply without a `runtime` block: 8 fps, 2.0 s, loop, 16 frames.
        let d = state.runtime_json();
        assert_eq!(d["available"], true);
        assert_eq!(d["reason"], Value::Null);
        assert_eq!(d["fps"], 8);
        assert_eq!(d["duration_s"].as_f64(), Some(2.0));
        assert_eq!(d["loop"], true);
        assert_eq!(d["frame_count"], 16);
        assert_eq!(d["frames"], json!([]));
        assert_eq!(d["rendered"], false);
        assert_eq!(d["dirty"], true);

        // The preview path no longer rejects with E_NO_RUNTIME: the (fake)
        // renderer is invoked for the animator-only scene and bakes all frames.
        let called = std::cell::Cell::new(false);
        let preview = state
            .runtime_preview_with(&config, |scene, out_dir| {
                called.set(true);
                let count = scene.runtime_settings().frame_count();
                std::fs::create_dir_all(out_dir).map_err(|error| error.to_string())?;
                for index in 0..count {
                    std::fs::write(
                        out_dir.join(format!("frame-{index:03}.png")),
                        format!("fake-animator-frame-{index}"),
                    )
                    .map_err(|error| error.to_string())?;
                }
                Ok(())
            })
            .expect("animator-only scene must pass the E_NO_RUNTIME gate");
        assert!(called.get(), "renderer must be invoked for an animator-only scene");
        assert_eq!(preview["available"], true);
        assert_eq!(preview["reason"], Value::Null);
        assert_eq!(preview["rendered"], true);
        assert_eq!(preview["dirty"], false);
        assert_eq!(preview["frame_count"], 16);
        assert_eq!(preview["frames"].as_array().expect("frames").len(), 16);
        assert_eq!(state.runtime_frame_state(), (true, 16));
        assert_eq!(state.log.last().expect("audit entry").event, "runtime.preview");
        // Previewing an animator-only scene leaves the scene/revision/generation alone.
        assert_eq!(state.store.revision(), 0);
        assert_eq!(state.store.generation(), 0);
    }

    #[test]
    fn runtime_telemetry_only_scene_is_available_with_default_frames() {
        // Telemetry channels / bindings alone (no runtime block, motion or
        // animation) make the baked preview meaningful.
        let scene = Scene::from_json_str(
            r#"{
              "version": 1,
              "revision": 0,
              "settings": {"width": 64, "height": 36, "active_camera": "cam"},
              "materials": {"pulse": {"base_color": [0.1, 0.2, 0.3, 1.0]}},
              "telemetry": {
                "temp": {"samples": [{"t": 0.0, "v": 0.0}, {"t": 1.0, "v": 10.0}]}
              },
              "bindings": {
                "warm": {
                  "channel": "temp", "target": "material.base_color", "material": "pulse",
                  "input": [0.0, 10.0],
                  "from": [0.1, 0.2, 0.3, 1.0], "to": [1.0, 0.2, 0.3, 1.0]
                }
              },
              "entities": {"cam": {"camera": {"active": true}}}
            }"#,
        )
        .expect("telemetry-only scene parses");
        assert!(scene.validate().is_empty(), "{:?}", scene.validate());
        assert!(scene.has_telemetry());
        assert!(!scene.has_motion());
        assert!(!scene.has_animation());
        assert!(scene.runtime.is_none());
        assert!(
            scene.supports_runtime_preview(),
            "telemetry channels/bindings alone enable runtime preview"
        );

        let scratch = PersistScratch::new("runtime_telemetry_only");
        let state = runtime_state(&scratch, scene);
        let d = state.runtime_json();
        assert_eq!(d["available"], true);
        assert_eq!(d["reason"], Value::Null);
        assert_eq!(d["fps"], 8);
        assert_eq!(d["duration_s"].as_f64(), Some(2.0));
        assert_eq!(d["loop"], true);
        assert_eq!(d["frame_count"], 16);
        assert_eq!(d["frames"], json!([]));
        assert_eq!(d["rendered"], false);
        assert_eq!(d["dirty"], true);
    }

    #[test]
    fn runtime_preview_with_fake_renderer_success_failure_incomplete_and_state_invariance() {
        let scratch = PersistScratch::new("runtime_fake");
        let mut state = runtime_state(&scratch, orbit_scene());
        let config = state.config.clone();
        let preview_dir = scratch.out_dir().join("preview");
        let before_revision = state.store.revision();
        let before_generation = state.store.generation();
        let before_log_len = state.log.len();
        let before_usage = state.usage.clone();

        // ---- success: fake renderer writes all expected frames (no GPU needed)
        let preview = state
            .runtime_preview_with(&config, |scene, out_dir| {
                let count = scene.runtime_settings().frame_count();
                std::fs::create_dir_all(out_dir).map_err(|error| error.to_string())?;
                for index in 0..count {
                    std::fs::write(
                        out_dir.join(format!("frame-{index:03}.png")),
                        format!("fake-frame-{index}"),
                    )
                    .map_err(|error| error.to_string())?;
                }
                Ok(())
            })
            .expect("fake preview succeeds");
        assert_eq!(preview["available"], true);
        assert_eq!(preview["rendered"], true);
        assert_eq!(preview["dirty"], false);
        assert_eq!(preview["frame_count"], 16);
        assert_eq!(preview["frames"].as_array().expect("frames").len(), 16);
        assert_eq!(preview["frames"][0], "/files/preview/frame-000.png");
        assert_eq!(preview["frames"][15], "/files/preview/frame-015.png");
        assert_eq!(preview["scene_revision"], before_revision);
        assert_eq!(preview["scene_generation"], before_generation);
        assert_eq!(preview["rendered_revision"], before_revision);
        assert_eq!(preview["rendered_generation"], before_generation);
        assert!(preview["rendered_at"].as_str().expect("rendered_at").ends_with('Z'));
        assert!(preview["preview_ms"].as_f64().expect("preview_ms") >= 0.0);
        assert!(preview_dir.join("frame-000.png").is_file());
        assert!(preview_dir.join("frame-015.png").is_file());
        assert_eq!(state.runtime_frame_state(), (true, 16));

        // Preview never changes the scene, revision, generation, undo/redo,
        // checkpoints or usage; only one `runtime.preview` audit entry is added.
        assert_eq!(state.store.revision(), before_revision);
        assert_eq!(state.store.generation(), before_generation);
        assert_eq!(state.store.undo_depth(), 0);
        assert!(!state.store.can_undo());
        assert!(!state.store.can_redo());
        assert_eq!(state.usage, before_usage);
        assert!(state.checkpoints.is_empty());
        assert_eq!(state.log.len(), before_log_len + 1);
        let entry = state.log.last().expect("audit entry");
        assert_eq!(entry.event, "runtime.preview");
        assert_eq!(entry.level, "info");
        assert_eq!(entry.revision, Some(before_revision));
        assert_eq!(entry.generation, Some(before_generation));
        assert!(entry.render_ms.is_some());
        assert!(entry.message.contains("16"));
        assert_eq!(state.state_json()["runtime"]["rendered"], true);
        assert_eq!(state.state_json()["runtime"]["frames"].as_array().expect("frames").len(), 16);
        let diagnostics = state.diagnostics_json();
        assert_eq!(diagnostics["runtime"]["rendered"], true);
        assert_eq!(diagnostics["runtime"]["dirty"], false);
        assert_eq!(diagnostics["runtime"]["frame_urls"], 16);
        assert_eq!(diagnostics["runtime"]["preview_ms"], preview["preview_ms"]);

        // ---- failure: old frames are cleared, E_RUNTIME_RENDER, state unchanged
        let log_len_before_failure = state.log.len();
        let error = state
            .runtime_preview_with(&config, |_scene, _out_dir| {
                Err("simulated renderer failure (GPU lost)".to_string())
            })
            .expect_err("fake failure must surface as E_RUNTIME_RENDER");
        assert_eq!(error.status, 500);
        assert_eq!(error.code, "E_RUNTIME_RENDER");
        assert!(error.message.contains("simulated renderer failure"));
        assert!(error
            .extra
            .iter()
            .any(|(key, value)| key == "detail" && value.as_str().unwrap_or("").contains("simulated renderer failure")));
        assert!(!preview_dir.join("frame-000.png").exists(), "old frames must be cleared before/after a failed bake");
        let d = state.runtime_json();
        assert_eq!(d["rendered"], false);
        assert_eq!(d["dirty"], true);
        assert_eq!(d["frames"].as_array().expect("frames").len(), 0);
        assert_eq!(d["rendered_revision"], before_revision, "last successful render metadata is kept");
        assert_eq!(d["rendered_generation"], before_generation);
        assert!(d["preview_ms"].as_f64().is_some());
        assert_eq!(state.runtime_frame_state(), (false, 0));
        assert_eq!(state.log.len(), log_len_before_failure + 1);
        let entry = state.log.last().expect("failure audit entry");
        assert_eq!(entry.event, "runtime.preview_failed");
        assert_eq!(entry.level, "warn");
        assert!(entry.message.contains("simulated renderer failure"));
        assert_eq!(state.store.revision(), before_revision);
        assert_eq!(state.store.generation(), before_generation);
        assert_eq!(state.store.undo_depth(), 0);
        assert_eq!(state.usage, before_usage);

        // ---- incomplete frame set (renderer "succeeds" but writes too few frames)
        let error = state
            .runtime_preview_with(&config, |_scene, out_dir| {
                std::fs::create_dir_all(out_dir).map_err(|error| error.to_string())?;
                for index in 0..3u32 {
                    std::fs::write(out_dir.join(format!("frame-{index:03}.png")), b"x")
                        .map_err(|error| error.to_string())?;
                }
                Ok(())
            })
            .expect_err("incomplete frame set must fail");
        assert_eq!(error.code, "E_RUNTIME_RENDER");
        assert!(error.message.contains("frame-003.png"), "message should name the missing frame: {}", error.message);
        assert_eq!(state.runtime_json()["dirty"], true);
        assert!(!preview_dir.join("frame-000.png").exists(), "partial frames must be cleaned up on failure");
        assert_eq!(state.log.last().expect("last").event, "runtime.preview_failed");

        // ---- unsupported scene never invokes the renderer and never logs
        let mut minimal = runtime_state(&PersistScratch::new("runtime_fake_minimal"), minimal_scene());
        let minimal_config = minimal.config.clone();
        let minimal_log_len = minimal.log.len();
        let called = std::cell::Cell::new(false);
        let error = minimal
            .runtime_preview_with(&minimal_config, |_scene, _out_dir| {
                called.set(true);
                Ok(())
            })
            .expect_err("minimal scene has no runtime preview");
        assert_eq!(error.status, 422);
        assert_eq!(error.code, "E_NO_RUNTIME");
        assert!(!called.get());
        assert_eq!(minimal.log.len(), minimal_log_len);
    }

    #[test]
    fn runtime_preview_frames_are_not_persisted_and_resume_starts_dirty() {
        let scratch = PersistScratch::new("runtime_persist");
        // Persistence enabled (no --no-persist) against the scratch state file.
        let args = persistence_args(&scratch, &[]);
        let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut state = StudioState::new(
            Arc::new(config_for(EnvInputs::default(), &args_ref)),
            SceneStore::new(orbit_scene()),
        );
        state.init_persistence();
        assert!(state.persist_now("startup"));

        // Fake preview success, then persist: the state file must contain the
        // audit log but no preview metadata / frame URLs / preview dir.
        let config = state.config.clone();
        state
            .runtime_preview_with(&config, |scene, out_dir| {
                std::fs::create_dir_all(out_dir).map_err(|error| error.to_string())?;
                for index in 0..scene.runtime_settings().frame_count() {
                    std::fs::write(out_dir.join(format!("frame-{index:03}.png")), b"fake")
                        .map_err(|error| error.to_string())?;
                }
                Ok(())
            })
            .expect("fake preview");
        assert_eq!(state.runtime_json()["rendered"], true);
        assert!(state.persist_now("test"));

        let text = std::fs::read_to_string(scratch.state_file()).expect("read state file");
        assert!(text.contains("runtime.preview"), "audit log may persist the runtime.preview entry");
        assert!(!text.contains("rendered_revision"), "preview metadata must not be persisted: {text}");
        assert!(!text.contains("preview_ms"));
        assert!(!text.contains("frame-000.png"), "frame URLs must not be persisted: {text}");
        assert!(!text.contains("/files/preview/"));
        let saved = persistence::load_state(&scratch.state_file()).expect("persisted state loads");
        assert_eq!(saved.scene.revision, 0);
        assert_eq!(saved.usage.requests, 0);

        // Resume with the same state file: scene is restored, the preview is
        // NOT (new process → dirty=true, frames=[], no last-render metadata).
        let mut resumed = StudioState::new(
            Arc::new(config_for(EnvInputs::default(), &args_ref)),
            SceneStore::new(minimal_scene()),
        );
        // Fake old frames left on disk from the previous process: they must not
        // count as a valid preview after resume (frame validity is in-memory).
        let _ = std::fs::create_dir_all(scratch.out_dir().join("preview"));
        let _ = std::fs::write(scratch.out_dir().join("preview").join("frame-000.png"), b"stale");
        resumed.init_persistence();
        assert!(resumed.persistence.resumed_on_start);
        assert_eq!(resumed.store.revision(), 0);
        assert_eq!(resumed.store.generation(), 0);
        let d = resumed.runtime_json();
        assert_eq!(d["available"], true, "orbit scene has runtime/motion after resume");
        assert_eq!(d["rendered"], false);
        assert_eq!(d["dirty"], true);
        assert_eq!(d["frames"].as_array().expect("frames").len(), 0);
        assert_eq!(d["rendered_revision"], Value::Null);
        assert_eq!(d["rendered_generation"], Value::Null);
        assert_eq!(d["rendered_at"], Value::Null);
        assert_eq!(d["preview_ms"], Value::Null);
        assert_eq!(resumed.runtime_frame_state(), (false, 0));
        // The audit log was restored (including the old runtime.preview entry),
        // but that never implies valid frames.
        assert!(resumed.log.iter().any(|entry| entry.event == "runtime.preview"));
    }

    fn runtime_state_for_tests() -> StudioState {
        let text = include_str!("../../../demos/scenes/digital-twin-showcase.json");
        let scene = Scene::from_json_str(text).expect("digital twin showcase validates");
        StudioState::new(
            Arc::new(config_for(EnvInputs::default(), &["--no-persist"])),
            SceneStore::new(scene),
        )
    }

    #[test]
    fn runtime_clock_steps_seeks_loops_and_queries_telemetry() {
        let mut state = runtime_state_for_tests();
        let q = state.runtime_query();
        assert_eq!(q["available"], true);
        assert_eq!(q["playing"], false);
        assert_eq!(q["tick"], 0);
        assert_eq!(q["tick_rate_hz"], 60);
        assert_eq!(q["time_s"], 0.0);
        assert_eq!(q["frame"], 0);
        assert_eq!(q["frame_count"], 20);
        assert_eq!(q["preview_rendered"], false);
        assert_eq!(q["frame_url"], Value::Null);
        assert_eq!(q["channels"]["bearing_temp"]["value"], 40.0);
        assert_eq!(q["channels"]["valve_state"]["value"], 0.0);
        assert!(q["animated_entities"].get("scanner_ring").is_some());

        // Exactly one second of simulation time = 60 fixed ticks.
        let q = state.runtime_control(RuntimeControlAction::Step { ticks: 60 });
        assert_eq!(q["ok"], true);
        assert_eq!(q["tick"], 60);
        assert_eq!(q["sim_time_s"], 1.0);
        assert_eq!(q["time_s"], 1.0);
        assert_eq!(q["frame"], 10);
        assert_eq!(q["channels"]["valve_state"]["value"], 1.0);
        assert_eq!(q["channels"]["bearing_temp"]["value"], 94.0);
        assert!(q["animated_entities"].get("scanner_ring").is_some());

        // Loop: 3.0 s simulation wraps to 1.0 s inside a 2.0 s loop.
        let q = state.runtime_control(RuntimeControlAction::Step { ticks: 120 });
        assert_eq!(q["tick"], 180);
        assert_eq!(q["sim_time_s"], 3.0);
        assert_eq!(q["time_s"], 1.0);
        assert_eq!(q["frame"], 10);

        let q = state.runtime_control(RuntimeControlAction::Seek { time_s: 0.5 });
        assert_eq!(q["tick"], 30);
        assert_eq!(q["time_s"], 0.5);
        assert_eq!(q["frame"], 5);

        let q = state.runtime_control(RuntimeControlAction::Reset);
        assert_eq!(q["tick"], 0);
        assert_eq!(q["time_s"], 0.0);
        assert_eq!(q["playing"], false);
        assert_eq!(q["frame"], 0);

        let measure = state.runtime_measure();
        assert_eq!(measure["tick_rate_hz"], 60);
        assert_eq!(measure["tick_budget_ms"], 16.667);
        assert_eq!(measure["render"]["preview_frame_count"], 20);
        assert_eq!(measure["render"]["preview_rendered"], false);
        assert!(measure["note"].as_str().unwrap().contains("not a live 60 fps"));
    }

    #[test]
    fn runtime_clock_plays_on_wall_time_pauses_and_resets_on_scene_change() {
        let mut state = runtime_state_for_tests();
        let q = state.runtime_control(RuntimeControlAction::Play);
        assert_eq!(q["playing"], true);
        std::thread::sleep(Duration::from_millis(80));
        let q = state.runtime_query();
        assert_eq!(q["playing"], true);
        assert!(
            q["tick"].as_u64().unwrap() >= 1,
            "wall-clock play should advance whole 60 Hz ticks: {q}"
        );
        let q = state.runtime_control(RuntimeControlAction::Pause);
        assert_eq!(q["playing"], false);
        let paused_tick = q["tick"].as_u64().unwrap();
        std::thread::sleep(Duration::from_millis(30));
        let q = state.runtime_query();
        assert_eq!(q["tick"].as_u64().unwrap(), paused_tick);

        // Every committed scene change (and preview invalidation) resets the
        // non-persisted simulation clock.
        state.invalidate_runtime_preview();
        let q = state.runtime_query();
        assert_eq!(q["tick"], 0);
        assert_eq!(q["time_s"], 0.0);
        assert_eq!(q["playing"], false);
    }

    #[test]
    fn open_scene_rejects_bad_paths_without_mutating_state() {
        let mut state = state_for_tests();
        let revision = state.store.revision();
        let title = scene_summary(
            state.store.scene(),
            state.store.revision(),
            &state.config.scene_label,
        )["title"]
            .clone();
        for path in [
            "demos/scenes/__does_not_exist__.json",
            "demos/scenes/../state.json",
            "examples/nx/minimal_scene.json",
            "demos/scenes/not json.json",
        ] {
            let error = state.open_scene_file(path).unwrap_err();
            assert_eq!(error.status, 400, "path: {path}");
            assert_eq!(state.store.revision(), revision, "path: {path}");
            let current_title = scene_summary(
                state.store.scene(),
                state.store.revision(),
                &state.config.scene_label,
            )["title"]
                .clone();
            assert_eq!(current_title, title, "path: {path}");
        }
    }
}
