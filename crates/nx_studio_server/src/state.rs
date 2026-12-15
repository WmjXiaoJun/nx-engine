//! Live Studio state: real `SceneStore`, audit log, metrics and the
//! apply/undo orchestration (transaction + render + image diff + artifacts).
//!
//! Transaction/render ordering for `/api/apply`:
//! 1. dry-run the batch on the real store (CAS + op execution + scene
//!    validation; never mutates) → preview scene + semantic diff;
//! 2. render the preview scene in a child process and diff it against the
//!    current `after.png` — all *before* committing, so render/diff failures
//!    leave the scene, revision, undo stack, log and artifacts untouched;
//! 3. commit through `SceneStore::apply` (real revision + 1, undo entry);
//! 4. swap `before.png` / `after.png` / `diff.png` and write `scene_after.json`.
//!
//! `/api/undo` probes `SceneStore::clone().undo()` first, renders the restored
//! scene before committing, then performs the real `undo()` and swaps
//! artifacts. After undo, `before.png` == `after.png` == the restored scene and
//! `diff.png` is the empty highlight; the semantic reverted diff and the visual
//! delta of the undo are returned in `outcome`.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nx_commands::{code, SceneStore};
use nx_image_diff::ImageDiff;
use nx_scene::{Light, Scene, SceneDiff};
use serde_json::{json, Value};

use crate::body::ApplyRequest;
use crate::config::{
    Config, CONTRACT, LOG_LIMIT, SERVER_VERSION, UNDO_LIMIT, WARM_BATCH_LABEL,
};
use crate::error::StudioError;
use crate::media;
use crate::prompt::{diff_brief, short_op_label, truncate_chars};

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
    /// Stable event name (e.g. `apply`, `undo`, `render.initial`).
    pub event: String,
    /// Human-readable message.
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ops: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision_before: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision_after: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apply_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo_depth: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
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
            ops: None,
            revision_before: None,
            revision_after: None,
            apply_ms: None,
            undo_ms: None,
            undo_depth: None,
            prompt: None,
            provider: None,
            model: None,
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

fn swap_apply_artifacts(
    config: &Config,
    before_source: &Path,
    pending_after: &Path,
    pending_diff: &Path,
) -> Result<(), String> {
    // before.png ← the previous current render; after.png ← the rendered preview;
    // diff.png ← the two-way diff. Copying (not renaming) keeps this simple and
    // Windows-friendly; the pending files are removed afterwards.
    media::copy_file(before_source, &config.out_path("before.png"))?;
    media::copy_file(pending_after, &config.out_path("after.png"))?;
    media::copy_file(pending_diff, &config.out_path("diff.png"))?;
    let _ = std::fs::remove_file(pending_after);
    let _ = std::fs::remove_file(pending_diff);
    let _ = std::fs::remove_file(config.out_path("_pending_before.png"));
    let _ = std::fs::remove_file(config.out_path("_pending_before_scene.json"));
    let _ = std::fs::remove_file(config.out_path("_pending_scene.json"));
    Ok(())
}

// ── StudioState ──────────────────────────────────────────────────────────────

/// Everything behind one `Mutex` in the HTTP server: the real store plus
/// in-memory audit/metrics state.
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
    /// Duration of the last apply (transaction + render + diff + swap).
    pub last_apply_ms: Option<f64>,
    /// Duration of the last undo (render + diff + swap + transaction).
    pub last_undo_ms: Option<f64>,
    /// Duration of the last render stage.
    pub last_render_ms: Option<f64>,
    /// Server start instant (for `metrics.uptime_s`).
    pub started_at: Instant,
    /// Server start time as ISO 8601 UTC.
    pub started_at_iso: String,
    /// Resolved server configuration.
    pub config: Arc<Config>,
}

impl StudioState {
    /// Creates the state around a validated store and records startup audit entries.
    pub fn new(config: Arc<Config>, mut store: SceneStore) -> Self {
        store.set_undo_limit(UNDO_LIMIT);
        let started_at_iso = iso8601_now();
        let mut state = Self {
            store,
            log: Vec::new(),
            log_seq: 0,
            applies: 0,
            undos: 0,
            last_apply_ms: None,
            last_undo_ms: None,
            last_render_ms: None,
            started_at: Instant::now(),
            started_at_iso,
            config,
        };
        let revision = state.store.revision();
        let entities = state.store.scene().entities.len();
        let materials = state.store.scene().materials.len();
        state.add_log(
            LogEntry::new(
                "info",
                "studio.start",
                format!(
                    "NX Studio engine server 启动：已加载 {}（revision {revision}，{entities} 实体 / {materials} 材质）。",
                    state.config.scene_label
                ),
            )
            .with_revision(revision),
        );
        let mode_message = if state.config.is_live() {
            format!(
                "运行模式：live — DEEPSEEK_API_KEY 已设置，/api/prompt 走 OpenAiCompatProvider::deepseek，模型 {}；密钥只在进程内存中用于请求，不落盘、不打印。",
                state.config.model
            )
        } else {
            format!(
                "运行模式：mock — 未设置 DEEPSEEK_API_KEY，/api/prompt 走离线 mock 规划器（{}）；提示不会驱动真实 LLM。",
                crate::mock_provider::MOCK_MODEL_ID
            )
        };
        let provider_label = state.config.provider_label();
        let model_id = state.config.model_info().model;
        state.add_log(
            LogEntry::new(
                "info",
                "studio.mode",
                format!(
                    "{mode_message} 事务/校验/undo 由 nx_commands::SceneStore 提供；渲染走 nx_bevy_render 子进程，差异图由 nx_image_diff 生成。"
                ),
            )
            .with_revision(revision)
            .with_provider(provider_label, &model_id),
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

    /// Builds `GET /api/state` from the live store and in-memory state.
    pub fn state_json(&self) -> Value {
        let revision = self.store.revision();
        let scene = self.store.scene();
        json!({
            "revision": revision,
            "scene_summary": scene_summary(scene, revision, &self.config.scene_label),
            "files": Config::files_info(),
            "log": &self.log,
            "model": self.config.model_info(),
            "can_undo": self.store.can_undo(),
            "undo_depth": self.store.undo_depth(),
            "undo_limit": UNDO_LIMIT,
            "metrics": {
                "applies": self.applies,
                "undos": self.undos,
                "last_apply_ms": self.last_apply_ms,
                "last_undo_ms": self.last_undo_ms,
                "undo_depth": self.store.undo_depth(),
                "uptime_s": self.started_at.elapsed().as_secs(),
                "started_at": self.started_at_iso,
                "last_render_ms": self.last_render_ms,
            },
            "fixtures": {
                "scene": self.config.scene_label,
                "provider": self.config.provider_label(),
                "warm_batch": WARM_BATCH_LABEL,
            },
            "server": {
                "mode": "engine",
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

    /// Prepares the output directory, clears stale artifacts and renders the
    /// initial `before.png` / `after.png` / `diff.png` pair for the loaded scene.
    ///
    /// A render failure is logged as `render.initial_failed` and returned as an
    /// error; the server still starts (static/API requests work, `/files/*`
    /// returns 404 JSON until a render succeeds, and `apply` retries the render).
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
                .with_revision(self.store.revision()),
            );
            return Err(message);
        }
        // Never serve artifacts left over from a previous run/process for a
        // freshly loaded scene: clear them before rendering the initial pair.
        for name in [
            "before.png",
            "after.png",
            "diff.png",
            "scene_after.json",
            "_pending_scene.json",
            "_pending_after.png",
            "_pending_diff.png",
            "_pending_before.png",
            "_pending_before_scene.json",
        ] {
            let _ = std::fs::remove_file(config.out_path(name));
        }
        let revision = self.store.revision();
        match self.render_initial(&config) {
            Ok(render_ms) => {
                self.last_render_ms = Some(render_ms);
                self.add_log(
                    LogEntry::new(
                        "info",
                        "render.initial",
                        format!(
                            "初始画面已生成：before/after/diff = revision {revision}，{render_ms} ms（nx_bevy_render 子进程 + nx_image_diff）。"
                        ),
                    )
                    .with_revision(revision)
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
                            "初始渲染失败：{message}；/files/* 在渲染成功前返回 404，apply 时会再次尝试渲染。"
                        ),
                    )
                    .with_revision(revision),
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

    /// Handles `POST /api/apply`: validate + render first, then commit.
    pub fn apply_batch(&mut self, request: ApplyRequest) -> Result<Value, StudioError> {
        let started = Instant::now();
        let config = self.config.clone();
        let revision_before = self.store.revision();
        let batch = request.batch;
        let prompt = request.prompt;

        // 1. Pre-flight on the real store: CAS + ops + validation, dry-run only.
        //    Cloning the parsed batch and flipping `dry_run` keeps this working
        //    with new fields added to `CommandBatch` elsewhere.
        let mut dry_batch = batch.clone();
        dry_batch.dry_run = true;
        let dry = self
            .store
            .apply(&dry_batch)
            .map_err(|error| StudioError::from_command(&error, revision_before))?;
        let preview_scene = dry
            .preview
            .clone()
            .ok_or_else(|| StudioError::internal("dry-run 未返回预览场景"))?;
        let diff: SceneDiff = dry.changed.clone();
        let tx_ms = round_ms(started.elapsed());

        // 2. Render the preview scene and diff it against the current after.png
        //    *before* committing. Render/diff failures leave everything untouched.
        let render_started = Instant::now();
        let pending_scene = config.out_path("_pending_scene.json");
        media::write_scene_json(&preview_scene, &pending_scene).map_err(StudioError::render_failed)?;
        let pending_after = config.out_path("_pending_after.png");
        media::render_via_subprocess(&pending_scene, &pending_after).map_err(StudioError::render_failed)?;

        let after_path = config.out_path("after.png");
        let pending_before = config.out_path("_pending_before.png");
        let before_source = if media::file_exists_nonempty(&after_path) {
            after_path.clone()
        } else {
            // No current render (initial render failed or after.png was deleted
            // externally): render the *current store scene* so before/after
            // still belong to the same revision pair.
            let before_scene = config.out_path("_pending_before_scene.json");
            media::write_scene_json(self.store.scene(), &before_scene).map_err(StudioError::render_failed)?;
            media::render_via_subprocess(&before_scene, &pending_before)
                .map_err(StudioError::render_failed)?;
            let _ = std::fs::remove_file(&before_scene);
            pending_before.clone()
        };
        let pending_diff = config.out_path("_pending_diff.png");
        let image_diff = media::diff_png_files(&before_source, &pending_after, Some(&pending_diff))
            .map_err(StudioError::image_diff_failed)?;
        let render_ms = round_ms(render_started.elapsed());

        // 3. Commit through the real transaction (CAS re-checked, revision + 1,
        //    undo entry). The locked state is unchanged since the dry run.
        let mut commit_batch = batch.clone();
        commit_batch.dry_run = false;
        let outcome = self
            .store
            .apply(&commit_batch)
            .map_err(|error| StudioError::from_command(&error, self.store.revision()))?;
        let revision_after = outcome.revision;
        let _ = outcome.changed;

        // 4. Swap artifacts. The scene is committed at this point; a file error
        //    is surfaced as E_INTERNAL with a hint, never as "nothing changed".
        if let Err(message) = swap_apply_artifacts(&config, &before_source, &pending_after, &pending_diff) {
            let message = format!("场景已提交到 revision {revision_after}，但渲染产物写入失败：{message}");
            self.add_log(
                LogEntry::new(
                    "error",
                    "artifacts.write_failed",
                    format!("{message}；可再次执行 apply/undo 触发重渲染。"),
                )
                .with_revision(revision_after)
                .with_revisions(revision_before, revision_after),
            );
            return Err(StudioError::internal(message)
                .hint("可再次执行 apply/undo 触发重渲染；/api/state 已是提交后的状态。"));
        }
        let _ = media::write_scene_json(self.store.scene(), &config.out_path("scene_after.json"));

        // 5. Counters, audit log and response (state + outcome).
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
        let mut entry = LogEntry::new(
            "success",
            "apply",
            format!(
                "已应用 {} 个操作{ops_part}；revision {revision_before} → {revision_after}；事务 {tx_ms} ms，渲染与差异 {render_ms} ms，视觉差异 {}/{} 像素（{:.3}%）。",
                batch.ops.len(),
                image_diff.changed_pixels,
                image_diff.total_pixels,
                image_diff.changed_ratio * 100.0
            ),
        )
        .with_revision(revision_after)
        .with_ops(batch.ops.len())
        .with_revisions(revision_before, revision_after)
        .with_apply_ms(apply_ms)
        .with_render_ms(render_ms)
        .with_image_diff(&image_diff);
        if let Some(prompt) = &prompt {
            entry = entry.with_prompt(&truncate_chars(prompt, 160));
        }
        self.add_log(entry);

        let mut response = self.state_json();
        if let Value::Object(map) = &mut response {
            map.insert(
                "outcome".to_string(),
                json!({
                    "kind": "apply",
                    "dry_run": false,
                    "applied_ops": batch.ops.len(),
                    "revision_before": revision_before,
                    "revision_after": revision_after,
                    "diff": diff,
                    "apply_ms": apply_ms,
                    "tx_ms": tx_ms,
                    "render_ms": render_ms,
                    "image_diff": image_diff,
                    "artifacts": artifacts_json(&config),
                }),
            );
        }
        Ok(response)
    }

    /// Handles `POST /api/undo`: probe + render the restored scene first, then
    /// commit `SceneStore::undo()` and swap artifacts.
    pub fn undo(&mut self) -> Result<Value, StudioError> {
        let started = Instant::now();
        let config = self.config.clone();
        let revision_before = self.store.revision();
        if !self.store.can_undo() {
            return Err(StudioError::new(409, code::NO_UNDO, "nothing to undo")
                .hint("先接受一个变更批，再执行撤销。")
                .with_extra("current_revision", json!(revision_before)));
        }

        // Probe undo on a clone so a render failure leaves the real store intact.
        let mut probe = self.store.clone();
        probe
            .undo()
            .map_err(|error| StudioError::from_command(&error, revision_before))?;
        let restored = probe.scene().clone();

        let render_started = Instant::now();
        let pending_scene = config.out_path("_pending_scene.json");
        media::write_scene_json(&restored, &pending_scene).map_err(StudioError::render_failed)?;
        let pending_after = config.out_path("_pending_after.png");
        media::render_via_subprocess(&pending_scene, &pending_after).map_err(StudioError::render_failed)?;
        let pending_diff = config.out_path("_pending_diff.png");
        media::diff_png_files(&pending_after, &pending_after, Some(&pending_diff))
            .map_err(StudioError::image_diff_failed)?;
        // Optional stat: the visual delta the undo reverted (old after → restored).
        let old_after = config.out_path("after.png");
        let reverted_image_diff = if media::file_exists_nonempty(&old_after) {
            media::diff_png_files(&old_after, &pending_after, None).ok()
        } else {
            None
        };
        let render_ms = round_ms(render_started.elapsed());

        // Commit the real undo (same locked state the probe saw).
        let diff = self
            .store
            .undo()
            .map_err(|error| StudioError::from_command(&error, revision_before))?;
        let revision_after = self.store.revision();

        let before_path = config.out_path("before.png");
        let after_path = config.out_path("after.png");
        let diff_path = config.out_path("diff.png");
        let swap = media::copy_file(&pending_after, &before_path)
            .and_then(|()| media::copy_file(&pending_after, &after_path))
            .and_then(|()| media::copy_file(&pending_diff, &diff_path));
        let _ = std::fs::remove_file(&pending_after);
        let _ = std::fs::remove_file(&pending_diff);
        let _ = std::fs::remove_file(&pending_scene);
        if let Err(message) = swap {
            let message = format!("场景已撤销到 revision {revision_after}，但渲染产物写入失败：{message}");
            self.add_log(
                LogEntry::new(
                    "error",
                    "artifacts.write_failed",
                    format!("{message}；可再次执行 undo/apply 触发重渲染。"),
                )
                .with_revision(revision_after)
                .with_revisions(revision_before, revision_after),
            );
            return Err(StudioError::internal(message)
                .hint("可再次执行 undo/apply 触发重渲染；/api/state 已是撤销后的状态。"));
        }
        let _ = media::write_scene_json(self.store.scene(), &config.out_path("scene_after.json"));

        let undo_ms = round_ms(started.elapsed());
        self.undos += 1;
        self.last_undo_ms = Some(undo_ms);
        self.last_render_ms = Some(render_ms);
        let undo_depth = self.store.undo_depth();
        self.add_log(
            LogEntry::new(
                "warn",
                "undo",
                format!(
                    "已撤销上一变更：revision {revision_before} → {revision_after}；剩余撤销快照 {undo_depth}；渲染与差异 {render_ms} ms。"
                ),
            )
            .with_revision(revision_after)
            .with_revisions(revision_before, revision_after)
            .with_undo_ms(undo_ms)
            .with_undo_depth(undo_depth)
            .with_render_ms(render_ms),
        );

        let mut response = self.state_json();
        if let Value::Object(map) = &mut response {
            let mut outcome = json!({
                "kind": "undo",
                "revision_before": revision_before,
                "revision_after": revision_after,
                "diff": diff,
                "undo_ms": undo_ms,
                "render_ms": render_ms,
                "artifacts": artifacts_json(&config),
            });
            if let Some(image_diff) = reverted_image_diff {
                outcome["image_diff"] = json!(image_diff);
            }
            map.insert("outcome".to_string(), outcome);
        }
        Ok(response)
    }
}

/// Truncated audit prompt helper used by tests and callers.
pub fn audit_prompt(prompt: &str) -> String {
    truncate_chars(prompt, 160)
}

/// Brief, stable description of the semantic diff (re-exported for convenience).
pub fn diff_summary(diff: &SceneDiff) -> String {
    diff_brief(diff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{parse_cli, CliParse, EnvInputs};
    use nx_scene::Scene;

    const MINIMAL_SCENE_JSON: &str = include_str!("../../../examples/nx/minimal_scene.json");

    fn minimal_scene() -> Scene {
        Scene::from_json_str(MINIMAL_SCENE_JSON).expect("embedded minimal scene")
    }

    fn state_for_tests() -> StudioState {
        let config = match parse_cli(&[], &EnvInputs::default()).expect("default config") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        };
        StudioState::new(Arc::new(config), SceneStore::new(minimal_scene()))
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
        assert_eq!(state.log.len(), 2);
        assert_eq!(state.log[0].event, "studio.start");
        assert_eq!(state.log[0].seq, 1);
        assert_eq!(state.log[1].event, "studio.mode");
        assert_eq!(state.log[1].seq, 2);
        assert!(state.log[0].at.ends_with('Z'));

        let payload = state.state_json();
        assert_eq!(payload["revision"], 0);
        assert_eq!(payload["files"]["before"], "/files/before.png");
        assert_eq!(payload["files"]["after"], "/files/after.png");
        assert_eq!(payload["files"]["diff"], "/files/diff.png");
        assert_eq!(payload["can_undo"], false);
        assert_eq!(payload["undo_depth"], 0);
        assert_eq!(payload["undo_limit"], UNDO_LIMIT);
        assert_eq!(payload["model"]["provider"], "mock");
        assert_eq!(payload["model"]["mode"], "mock");
        assert_eq!(payload["server"]["contract"], "studio-v0");
        assert_eq!(payload["server"]["host"], "127.0.0.1");
        assert_eq!(payload["metrics"]["applies"], 0);
        assert_eq!(payload["metrics"]["undos"], 0);
        assert!(payload["log"].as_array().map(|log| log.len()) == Some(2));
        // `media` is deliberately omitted: the frontend falls back to `files`.
        assert!(payload.get("media").is_none());
    }

    #[test]
    fn log_is_capped_and_keeps_monotonic_sequence_numbers() {
        let mut state = state_for_tests();
        for index in 0..(LOG_LIMIT + 10) {
            state.add_log(LogEntry::new("info", "test", format!("entry {index}")));
        }
        assert_eq!(state.log.len(), LOG_LIMIT);
        assert_eq!(state.log_seq as usize, 2 + LOG_LIMIT + 10);
        assert_eq!(state.log.first().map(|entry| entry.seq), Some(13));
        assert_eq!(state.log.last().map(|entry| entry.seq), Some(state.log_seq));
        let payload = state.state_json();
        assert_eq!(payload["log"].as_array().map(Vec::len), Some(LOG_LIMIT));
    }

    #[test]
    fn log_entry_optional_fields_are_omitted_when_unset() {
        let entry = LogEntry::new("info", "evt", "msg");
        let value = serde_json::to_value(&entry).expect("serialize entry");
        let object = value.as_object().expect("object");
        for key in ["revision", "ops", "apply_ms", "prompt", "image_diff", "provider", "render_ms"] {
            assert!(!object.contains_key(key), "{key} should be omitted");
        }
        let entry = LogEntry::new("success", "apply", "msg")
            .with_revision(1)
            .with_ops(3)
            .with_revisions(0, 1)
            .with_apply_ms(12.5)
            .with_prompt("warm");
        let value = serde_json::to_value(&entry).expect("serialize entry");
        assert_eq!(value["revision"], 1);
        assert_eq!(value["ops"], 3);
        assert_eq!(value["revision_before"], 0);
        assert_eq!(value["revision_after"], 1);
        assert_eq!(value["apply_ms"], 12.5);
        assert_eq!(value["prompt"], "warm");
    }

    #[test]
    fn audit_prompt_truncates_to_160_chars() {
        let long = "暖".repeat(300);
        let short = audit_prompt(&long);
        assert_eq!(short.chars().count(), 160);
        assert!(short.ends_with('…'));
        assert_eq!(audit_prompt("warm"), "warm");
    }
}
