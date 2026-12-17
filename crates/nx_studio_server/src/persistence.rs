//! Project-state persistence (P2-1, state file v1) and persistence diagnostics.
//!
//! The persisted file is a **memory snapshot for the studio workspace**, not a
//! replay log:
//!
//! * **persisted**: the current scene (full `nx_scene` JSON, including its
//!   `revision`), checkpoints (id / label / revision / generation / snapshot
//!   scene), the audit log (last [`LOG_LIMIT`] entries), the usage counters,
//!   the selected model id, `saved_at` and `state_version` (1);
//! * **NOT persisted**: the undo/redo stacks and the store's `generation`
//!   counter. After a resume the store is rebuilt from the persisted scene
//!   (revision is kept), `generation` starts at 0 and the history stacks are
//!   empty. A pending review batch from before the restart is therefore stale
//!   (`C_GENERATION`) even though its `expected_revision` still matches.
//!
//! Writes are atomic (`.<name>.tmp-<pid>-<seq>` + rename in the same directory)
//! and are triggered by `StudioState` after successful mutating operations and
//! on startup. A failed save never fails the already-committed request: the
//! error is recorded on the persistence summary, an audit entry
//! `persistence.save_failed` is appended and later saves are retried.
//!
//! Loading is strict (version, scene validation, unique checkpoint ids, valid
//! snapshots). Any read/parse/validation error returns `Err(reason)` so the
//! caller can log `persistence.load_failed`, fall back to `--scene` and
//! continue (the next startup save overwrites the corrupt file).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nx_scene::Scene;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::{Config, CHECKPOINT_LIMIT, LOG_LIMIT};
use crate::state::LogEntry;
use crate::usage::UsageTotals;

/// Version of the persisted project-state file format (v1, P2-1a).
pub const STATE_VERSION: u32 = 1;
/// Default file name under the engine root's `out/studio/`.
pub const STATE_FILE_NAME: &str = "project_state.json";

/// One checkpoint inside the persisted state: metadata + its snapshot scene.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedCheckpoint {
    /// Original id (`cp-N`); restored as-is and new ids continue after the max N.
    pub id: String,
    /// Display label (empty labels are replaced by `rev R · gen G` on load).
    pub label: String,
    /// Store revision at snapshot time (historical; restore advances from the
    /// current revision, not from this value).
    pub revision: u64,
    /// Store generation at snapshot time (historical, diagnostic only).
    pub generation: u64,
    /// Full snapshot scene JSON.
    pub scene: Scene,
}

/// The state-v1 project file (`out/studio/project_state.json`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedState {
    /// Format version; only [`STATE_VERSION`] is accepted.
    pub state_version: u32,
    /// ISO 8601 UTC time of the save that produced this file.
    pub saved_at: String,
    /// Server version that wrote the file (informational).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_version: Option<String>,
    /// API version that wrote the file (informational).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_version: Option<u32>,
    /// Currently selected model catalog id (restored only when still `ready`).
    pub model_id: String,
    /// Current scene, including its `revision`.
    pub scene: Scene,
    /// Checkpoints, oldest -> newest.
    #[serde(default)]
    pub checkpoints: Vec<PersistedCheckpoint>,
    /// Audit log (trimmed to the last [`LOG_LIMIT`] entries).
    #[serde(default)]
    pub log: Vec<LogEntry>,
    /// Session usage counters (cumulative; `mock` counts requests with 0 tokens).
    #[serde(default)]
    pub usage: UsageTotals,
}

impl PersistedState {
    /// Trims over-long lists and validates the whole file.
    ///
    /// * `state_version` must equal [`STATE_VERSION`];
    /// * `saved_at` and `model_id` must be non-empty;
    /// * the scene and every checkpoint snapshot must pass `Scene::validate()`;
    /// * checkpoint ids must be non-empty and unique.
    ///
    /// Log entries older than the last [`LOG_LIMIT`] and checkpoints beyond the
    /// last [`CHECKPOINT_LIMIT`] are dropped (newest kept) rather than being
    /// treated as corruption. Returns a short human-readable reason on error
    /// (never contains secrets — the format stores none).
    pub fn normalize_and_validate(&mut self) -> Result<(), String> {
        if self.state_version != STATE_VERSION {
            return Err(format!(
                "不支持的 state_version {}（仅支持 {STATE_VERSION}）",
                self.state_version
            ));
        }
        if self.saved_at.trim().is_empty() {
            return Err("saved_at 为空".to_string());
        }
        if self.model_id.trim().is_empty() {
            return Err("model_id 为空".to_string());
        }
        let scene_errors = self.scene.validate();
        if !scene_errors.is_empty() {
            return Err(format!("scene 校验失败：{}", summarize_scene_errors(&scene_errors)));
        }
        if self.log.len() > LOG_LIMIT {
            let overflow = self.log.len() - LOG_LIMIT;
            self.log.drain(0..overflow);
        }
        for entry in &self.log {
            if entry.event.trim().is_empty() {
                return Err("日志条目缺少 event".to_string());
            }
        }
        if self.checkpoints.len() > CHECKPOINT_LIMIT {
            let overflow = self.checkpoints.len() - CHECKPOINT_LIMIT;
            self.checkpoints.drain(0..overflow);
        }
        let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for checkpoint in &mut self.checkpoints {
            let id = checkpoint.id.trim().to_string();
            if id.is_empty() {
                return Err("检查点缺少 id".to_string());
            }
            if !seen.insert(id.clone()) {
                return Err(format!("检查点 id 重复：{id}"));
            }
            checkpoint.id = id;
            if checkpoint.label.trim().is_empty() {
                checkpoint.label = format!("rev {} · gen {}", checkpoint.revision, checkpoint.generation);
            }
            let errors = checkpoint.scene.validate();
            if !errors.is_empty() {
                return Err(format!(
                    "检查点 {} 的 snapshot 校验失败：{}",
                    checkpoint.id,
                    summarize_scene_errors(&errors)
                ));
            }
        }
        Ok(())
    }

    /// Next checkpoint sequence number derived from the restored ids: the max
    /// numeric suffix of `cp-N` ids (0 when there is none). `StudioState` still
    /// skips any id that already exists, so hand-edited files cannot collide.
    pub fn checkpoint_seq_hint(&self) -> u64 {
        self.checkpoints
            .iter()
            .filter_map(|checkpoint| checkpoint.id.strip_prefix("cp-").and_then(|n| n.parse::<u64>().ok()))
            .max()
            .unwrap_or(0)
    }
}

fn summarize_scene_errors(errors: &[nx_scene::SceneError]) -> String {
    let mut parts: Vec<String> = errors.iter().take(3).map(|error| error.to_string()).collect();
    if errors.len() > 3 {
        parts.push(format!("… 共 {} 条", errors.len()));
    }
    parts.join("; ")
}

/// Reads, parses and validates a state file. Returns a short reason on error.
pub fn load_state(path: &Path) -> Result<PersistedState, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("读取失败：{error}"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if text.trim().is_empty() {
        return Err("文件为空".to_string());
    }
    let mut state: PersistedState =
        serde_json::from_str(text).map_err(|error| format!("JSON 解析失败：{error}"))?;
    state.normalize_and_validate()?;
    Ok(state)
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_path_for(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| STATE_FILE_NAME.to_string());
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.tmp-{}-{seq}", std::process::id()))
}

/// Writes `state` atomically: temp file in the same directory, `sync_all`,
/// then rename over the target. Parent directories are created as needed.
/// On any error the temp file is removed and a short reason is returned; the
/// previous state file (if any) is left untouched.
pub fn save_state_atomic(path: &Path, state: &PersistedState) -> Result<(), String> {
    let text = serde_json::to_string_pretty(state)
        .map_err(|error| format!("序列化失败：{error}"))?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| {
                format!("无法创建 state 文件目录 `{}`：{error}", parent.display())
            })?;
        }
    }
    let tmp = temp_path_for(path);
    let written = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
        let _ = file.sync_all();
        Ok(())
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&tmp);
        return Err(format!("写入临时文件失败：{error}"));
    }
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            Err(format!("原子替换 `{}` 失败：{error}", path.display()))
        }
    }
}

/// Persistence bookkeeping shown by `/api/persistence`, `/api/state.persistence`
/// and `/api/diagnostics`.
///
/// `/api/state.persistence` must stay the **exact** five-field summary
/// `{enabled, path, resumed_on_start, saved_at, note}` (the v2 frontend reads
/// it); `/api/persistence` adds `exists` and a few diagnostic extras.
#[derive(Clone, Debug)]
pub struct PersistenceInfo {
    /// Auto-save/read is active (`false` with `--no-persist`).
    pub enabled: bool,
    /// Absolute path of the state file (never served to clients; only the
    /// `path_label` is exposed).
    pub path: PathBuf,
    /// Display path: engine-relative when inside the checkout, else absolute.
    pub path_label: String,
    /// True iff this process loaded the state file at startup.
    pub resumed_on_start: bool,
    /// Time of the last successful save (or the loaded file's `saved_at` if no
    /// save has happened yet); `null` with `--no-persist` / before first save.
    pub saved_at: Option<String>,
    /// Format version written by this server.
    pub state_version: u32,
    /// Number of successful saves in this process (startup save included).
    pub save_count: u64,
    /// Last auto-save failure (cleared by the next successful save).
    pub last_save_error: Option<String>,
    /// Why the state file could not be resumed at startup (if it existed but
    /// was unreadable/invalid). `None` when there was nothing to load.
    pub last_load_error: Option<String>,
    /// Base description of the persistence mode/outcome; `note()` appends the
    /// last save error (if any).
    pub base_note: String,
}

impl PersistenceInfo {
    /// Builds the initial (pre-startup) info from the configuration.
    pub fn new(config: &Config) -> Self {
        let base_note = if config.persist {
            "已启用自动保存（state v1）；等待启动时检查 state 文件。".to_string()
        } else {
            "持久化已禁用（--no-persist）：不读取、不写入 state 文件；generation 与 undo/redo 栈始终不持久化。".to_string()
        };
        Self {
            enabled: config.persist,
            path: config.state_file.clone(),
            path_label: config.state_file_label.clone(),
            resumed_on_start: false,
            saved_at: None,
            state_version: STATE_VERSION,
            save_count: 0,
            last_save_error: None,
            last_load_error: None,
            base_note,
        }
    }

    /// The human note for the summary: base description + last save error.
    pub fn note(&self) -> String {
        match &self.last_save_error {
            Some(error) => format!("{}；最近一次自动保存失败：{error}", self.base_note),
            None => self.base_note.clone(),
        }
    }

    /// Sets the base note (called after startup/resume/fresh decisions).
    pub fn set_base_note(&mut self, note: impl Into<String>) {
        self.base_note = note.into();
    }

    /// Whether the state file currently exists on disk.
    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    /// The **exact** `/api/state.persistence` shape (5 fields):
    /// `{enabled, path, resumed_on_start, saved_at, note}`.
    pub fn summary_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "path": self.path_label,
            "resumed_on_start": self.resumed_on_start,
            "saved_at": self.saved_at,
            "note": self.note(),
        })
    }

    /// `GET /api/persistence`: the summary + `exists` + diagnostic extras.
    pub fn detail_json(&self) -> Value {
        let mut value = self.summary_json();
        if let Value::Object(map) = &mut value {
            map.insert("exists".to_string(), json!(self.exists()));
            map.insert("state_version".to_string(), json!(self.state_version));
            map.insert("save_count".to_string(), json!(self.save_count));
            map.insert("last_save_error".to_string(), json!(self.last_save_error));
            map.insert("last_load_error".to_string(), json!(self.last_load_error));
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{engine_root, parse_cli, CliParse, EnvInputs};
    use nx_scene::Scene;

    const MINIMAL_SCENE_JSON: &str = include_str!("../../../examples/nx/minimal_scene.json");

    fn minimal_scene() -> Scene {
        Scene::from_json_str(MINIMAL_SCENE_JSON).expect("embedded minimal scene")
    }

    /// Self-cleaning scratch directory under `out/studio/_unit_tests`.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let path = engine_root()
                .join("out")
                .join("studio")
                .join("_unit_tests")
                .join(format!(
                    "persist_{tag}_{}_{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0)
                ));
            fs::create_dir_all(&path).expect("create scratch dir");
            Self(path)
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample_state() -> PersistedState {
        let scene = minimal_scene();
        let checkpoint_scene = scene.clone();
        PersistedState {
            state_version: STATE_VERSION,
            saved_at: "2026-12-17T12:00:00.000Z".to_string(),
            server_version: Some("0.1.0".to_string()),
            api_version: Some(2),
            model_id: "mock".to_string(),
            scene,
            checkpoints: vec![PersistedCheckpoint {
                id: "cp-1".to_string(),
                label: "starter".to_string(),
                revision: 0,
                generation: 0,
                scene: checkpoint_scene,
            }],
            log: vec![LogEntry::new("info", "studio.start", "started")
                .with_revision(0)
                .with_generation(0)],
            usage: UsageTotals {
                requests: 3,
                attempts: 3,
                prompt_tokens: 2874,
                completion_tokens: 341,
                reasoning_tokens: 173,
                cached_tokens: 0,
            },
        }
    }

    #[test]
    fn persisted_state_roundtrips_through_atomic_save_and_load() {
        let scratch = Scratch::new("roundtrip");
        let path = scratch.file("project_state.json");
        let mut original = sample_state();
        original.log[0].seq = 7;
        save_state_atomic(&path, &original).expect("save");

        // No temp files left behind; the file is pretty JSON starting with state_version.
        let names: Vec<String> = fs::read_dir(&scratch.0)
            .expect("list scratch")
            .map(|entry| entry.expect("entry").file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["project_state.json".to_string()]);
        let text = fs::read_to_string(&path).expect("read state");
        let json: Value = serde_json::from_str(&text).expect("valid json");
        assert_eq!(json["state_version"], 1);
        assert_eq!(json["saved_at"], "2026-12-17T12:00:00.000Z");
        assert_eq!(json["model_id"], "mock");
        assert_eq!(json["scene"]["revision"], 0);
        assert_eq!(json["checkpoints"][0]["id"], "cp-1");
        assert_eq!(json["checkpoints"][0]["label"], "starter");
        assert_eq!(json["checkpoints"][0]["scene"]["entities"]["hero_cube"]["name"], "Hero Cube");
        assert_eq!(json["usage"]["requests"], 3);
        assert_eq!(json["log"][0]["event"], "studio.start");
        assert!(!text.contains("sk-"), "state must never contain a key");

        let loaded = load_state(&path).expect("load");
        assert_eq!(loaded.state_version, 1);
        assert_eq!(loaded.model_id, "mock");
        assert_eq!(loaded.scene.revision, original.scene.revision);
        assert_eq!(loaded.scene.to_json_string_pretty(), original.scene.to_json_string_pretty());
        assert_eq!(loaded.checkpoints.len(), 1);
        assert_eq!(loaded.checkpoint_seq_hint(), 1);
        assert_eq!(loaded.usage, original.usage);
        assert_eq!(loaded.log.len(), 1);
        assert_eq!(loaded.log[0].seq, 7);
        assert_eq!(loaded.log[0].message, "started");
        assert_eq!(loaded.log[0].revision, Some(0));
    }

    #[test]
    fn atomic_save_replaces_existing_file_and_creates_parent_dirs() {
        let scratch = Scratch::new("replace");
        let path = scratch.file("nested").join("deeper").join("project_state.json");
        let mut state = sample_state();
        save_state_atomic(&path, &state).expect("first save");
        state.model_id = "deepseek/deepseek-v4-pro".to_string();
        state.usage.requests = 42;
        save_state_atomic(&path, &state).expect("second save");
        let loaded = load_state(&path).expect("load");
        assert_eq!(loaded.model_id, "deepseek/deepseek-v4-pro");
        assert_eq!(loaded.usage.requests, 42);
        let names: Vec<String> = fs::read_dir(path.parent().expect("parent"))
            .expect("list")
            .map(|entry| entry.expect("entry").file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["project_state.json".to_string()]);
    }

    #[test]
    fn failed_atomic_save_returns_error_and_leaves_no_temp_file() {
        let scratch = Scratch::new("fail");
        // The target path is a directory: rename over it must fail cleanly.
        let target = scratch.file("state_is_a_directory");
        fs::create_dir_all(&target).expect("dir");
        let error = save_state_atomic(&target, &sample_state()).expect_err("must fail");
        assert!(error.contains("原子替换") || error.contains("写入"), "unexpected error: {error}");
        let names: Vec<String> = fs::read_dir(&scratch.0)
            .expect("list")
            .map(|entry| entry.expect("entry").file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["state_is_a_directory".to_string()], "temp file must be cleaned up");
    }

    #[test]
    fn load_rejects_missing_empty_corrupt_truncated_and_wrong_version_files() {
        let scratch = Scratch::new("corrupt");
        let path = scratch.file("project_state.json");
        let missing = load_state(&path).expect_err("missing file");
        assert!(missing.contains("读取失败"), "{missing}");

        for (name, content, needle) in [
            ("empty", "   \n".to_string(), "文件为空"),
            ("garbage", "{ this is not json".to_string(), "JSON 解析失败"),
            ("array", "[1,2,3]".to_string(), "JSON 解析失败"),
        ] {
            fs::write(&path, &content).expect("write");
            let error = load_state(&path).expect_err(name);
            assert!(error.contains(needle), "{name}: {error}");
        }

        // Truncated valid file (the exact failure mode of a torn write without atomic rename).
        let valid = serde_json::to_string_pretty(&sample_state()).expect("serialize");
        fs::write(&path, &valid[..valid.len() / 2]).expect("write truncated");
        let error = load_state(&path).expect_err("truncated");
        assert!(error.contains("JSON 解析失败"), "{error}");

        // Unknown future state_version must not be silently accepted.
        let mut wrong_version = sample_state();
        wrong_version.state_version = 99;
        fs::write(&path, serde_json::to_string_pretty(&wrong_version).expect("serialize")).expect("write");
        let error = load_state(&path).expect_err("wrong version");
        assert!(error.contains("state_version 99"), "{error}");

        // Missing required field.
        fs::write(&path, r#"{"state_version":1,"saved_at":"x"}"#).expect("write");
        let error = load_state(&path).expect_err("missing fields");
        assert!(error.contains("JSON 解析失败"), "{error}");
    }

    #[test]
    fn load_validates_scene_checkpoints_and_trims_oversized_lists() {
        let scratch = Scratch::new("validate");
        let path = scratch.file("project_state.json");

        // Invalid scene (width 0) is rejected, not accepted as a "resume".
        let mut bad_scene = sample_state();
        bad_scene.scene.settings.width = 0;
        fs::write(&path, serde_json::to_string_pretty(&bad_scene).expect("serialize")).expect("write");
        let error = load_state(&path).expect_err("bad scene");
        assert!(error.contains("scene 校验失败"), "{error}");

        // Duplicate checkpoint ids are rejected.
        let mut duplicate = sample_state();
        let mut second = duplicate.checkpoints[0].clone();
        second.label = "second".to_string();
        duplicate.checkpoints.push(second);
        fs::write(&path, serde_json::to_string_pretty(&duplicate).expect("serialize")).expect("write");
        let error = load_state(&path).expect_err("duplicate ids");
        assert!(error.contains("检查点 id 重复") && error.contains("cp-1"), "{error}");

        // Invalid checkpoint snapshot is rejected.
        let mut bad_snapshot = sample_state();
        bad_snapshot.checkpoints[0].scene.settings.width = 0;
        fs::write(&path, serde_json::to_string_pretty(&bad_snapshot).expect("serialize")).expect("write");
        let error = load_state(&path).expect_err("bad snapshot");
        assert!(error.contains("snapshot 校验失败") && error.contains("cp-1"), "{error}");

        // Oversized lists are normalized: only the newest 200 log entries / 64 checkpoints survive.
        let mut oversized = sample_state();
        oversized.log = (1..=230u64)
            .map(|seq| LogEntry::new("info", "test", format!("entry {seq}")))
            .collect();
        oversized.checkpoints = (1..=70u64)
            .map(|index| PersistedCheckpoint {
                id: format!("cp-{index}"),
                label: format!("cp {index}"),
                revision: index,
                generation: index,
                scene: minimal_scene(),
            })
            .collect();
        fs::write(&path, serde_json::to_string_pretty(&oversized).expect("serialize")).expect("write");
        let loaded = load_state(&path).expect("load oversized");
        assert_eq!(loaded.log.len(), LOG_LIMIT);
        assert_eq!(loaded.log.first().expect("first").message, "entry 31");
        assert_eq!(loaded.log.last().expect("last").message, "entry 230");
        assert_eq!(loaded.checkpoints.len(), CHECKPOINT_LIMIT);
        assert_eq!(loaded.checkpoints.first().expect("first").id, "cp-7");
        assert_eq!(loaded.checkpoints.last().expect("last").id, "cp-70");
        assert_eq!(loaded.checkpoint_seq_hint(), 70);

        // Empty labels are normalized; non-cp ids still yield a usable hint.
        let mut odd = sample_state();
        odd.checkpoints[0].label = "   ".to_string();
        odd.checkpoints.push(PersistedCheckpoint {
            id: "custom".to_string(),
            label: "custom".to_string(),
            revision: 0,
            generation: 0,
            scene: minimal_scene(),
        });
        fs::write(&path, serde_json::to_string_pretty(&odd).expect("serialize")).expect("write");
        let loaded = load_state(&path).expect("load odd");
        assert_eq!(loaded.checkpoints[0].label, "rev 0 · gen 0");
        assert_eq!(loaded.checkpoint_seq_hint(), 1);
    }

    #[test]
    fn persistence_info_summary_is_exact_five_fields_and_detail_adds_exists() {
        let args = vec![
            "--state-file".to_string(),
            "out/studio/_unit_tests/example_state.json".to_string(),
        ];
        let config = match parse_cli(&args, &EnvInputs::default()).expect("config") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        };
        let mut info = PersistenceInfo::new(&config);
        assert!(info.enabled);
        assert_eq!(info.saved_at, None);
        assert_eq!(info.summary_json().as_object().expect("object").len(), 5);
        for key in ["enabled", "path", "resumed_on_start", "saved_at", "note"] {
            assert!(info.summary_json().get(key).is_some(), "missing {key}");
        }
        assert!(info.summary_json()["path"].as_str().expect("path").ends_with("example_state.json"));
        assert_eq!(info.summary_json()["saved_at"], Value::Null);
        assert!(info.summary_json()["note"].as_str().expect("note").contains("自动保存"));
        let detail = info.detail_json();
        for key in ["enabled", "path", "exists", "resumed_on_start", "saved_at", "note", "state_version", "save_count", "last_save_error", "last_load_error"] {
            assert!(detail.get(key).is_some(), "detail missing {key}");
        }
        assert_eq!(detail["exists"], false);
        assert_eq!(detail["state_version"], 1);
        assert_eq!(detail["save_count"], 0);

        info.last_save_error = Some("disk full".to_string());
        assert!(info.note().contains("disk full"));
        assert!(info.summary_json()["note"].as_str().expect("note").contains("disk full"));
        info.last_save_error = None;
        assert!(!info.note().contains("disk full"));

        // --no-persist: disabled note, no saved_at.
        let args = vec!["--no-persist".to_string()];
        let config = match parse_cli(&args, &EnvInputs::default()).expect("config") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        };
        let info = PersistenceInfo::new(&config);
        assert!(!info.enabled);
        assert!(info.note().contains("--no-persist"));
        assert_eq!(info.summary_json().as_object().expect("object").len(), 5);
    }
}
