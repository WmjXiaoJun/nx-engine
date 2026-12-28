//! CLI / environment configuration for `nx-studio-server`.
//!
//! Defaults are resolved against the engine checkout the binary was built in
//! (`CARGO_MANIFEST_DIR/../..`), so `cargo run -p nx_studio_server --bin
//! nx-studio-server` works from any working directory. Explicit relative
//! `--scene` / `--static-dir` / `--out-dir` values resolve against the current
//! directory first and fall back to the engine root.
//!
//! The DeepSeek API key is read from `DEEPSEEK_API_KEY` only (at startup). It
//! is kept in a [`SensitiveKey`] whose `Debug` output is redacted, never
//! written to disk and never printed. The key's presence at startup decides
//! whether the DeepSeek model entries are `ready` or `not_configured` in the
//! v2 model catalog (`GET /api/models`); a running server does not re-read the
//! environment.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// Loopback host the server binds to (fixed; there is no auth).
pub const DEFAULT_HOST: &str = "127.0.0.1";
/// Default TCP port. Deliberately not 4173: that port is used by an unrelated
/// local service on the development machine (see `apps/studio/README.md` §8).
pub const DEFAULT_PORT: u16 = 4180;
/// Default scene fixture, relative to the engine root.
pub const DEFAULT_SCENE_REL: &str = "examples/nx/minimal_scene.json";

/// Default project-state file, relative to the engine root (`out/studio/project_state.json`).
pub const DEFAULT_STATE_FILE_REL: &str = "out/studio/project_state.json";
/// Default model for the real DeepSeek provider (`NX_DEEPSEEK_MODEL` overrides).
pub const DEFAULT_MODEL: &str = "deepseek-flash";
/// Human label of the offline mock batch fixture.
pub const WARM_BATCH_LABEL: &str = "examples/nx/warm_light_batch.json";
/// Contract version reported in `GET /api/state` → `server.contract` (kept
/// from P1 for compatibility; `server.api_version` is 2).
pub const CONTRACT: &str = "studio-v0";
/// Studio API version reported in `GET /api/state` → `server.api_version`.
pub const API_VERSION: u32 = 2;
/// Crate/server version reported in state and the startup banner.
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Request body limit (matches the mock contract).
pub const MAX_BODY_BYTES: usize = 64 * 1024;
/// Request head limit accepted by the minimal HTTP parser.
pub const MAX_HEADER_BYTES: usize = 16 * 1024;
/// Maximum prompt length in characters (after trimming).
pub const MAX_PROMPT_CHARS: usize = 2000;
/// Maximum number of ops accepted in one batch.
pub const MAX_OPS: usize = 256;
/// Maximum provider calls for one `/api/prompt` (1 initial + 2 retries).
pub const MAX_ATTEMPTS: usize = 3;
/// Per-channel pixel delta threshold used by `nx_image_diff`.
pub const DIFF_THRESHOLD: u8 = 8;
/// In-memory audit log length.
pub const LOG_LIMIT: usize = 200;
/// Undo stack limit configured on the `SceneStore` (matches its default).
pub const UNDO_LIMIT: usize = 128;
/// In-memory checkpoint capacity (`POST /api/checkpoint`); FIFO eviction.
pub const CHECKPOINT_LIMIT: usize = 64;
/// Maximum checkpoint label length in characters.
pub const MAX_CHECKPOINT_LABEL_CHARS: usize = 120;
/// Maximum id length accepted by `/api/restore` and `/api/model`.
pub const MAX_MODEL_ID_CHARS: usize = 128;

/// Returns the engine checkout root (`<manifest>/../..`).
pub fn engine_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.join("..").join("..");
    root.canonicalize().unwrap_or(root)
}

/// A secret string that never renders its contents in `Debug` output.
#[derive(Clone)]
pub struct SensitiveKey(String);

impl SensitiveKey {
    /// Wraps a raw API key.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Exposes the raw key to the provider constructor only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SensitiveKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SensitiveKey(<redacted>)")
    }
}

/// Which planner provider a prompt uses.
#[derive(Clone, Debug)]
pub enum ProviderMode {
    /// Offline streaming mock.
    Mock,
    /// Real DeepSeek endpoint through `OpenAiCompatProvider::deepseek`.
    DeepSeek {
        /// The API key; redacted in `Debug`.
        api_key: SensitiveKey,
    },
}

/// Model/provider facts surfaced in `GET /api/state` → `model` and prompt responses.
#[derive(Clone, Debug, Serialize)]
pub struct ModelInfo {
    /// Current catalog id (`mock` or `deepseek/<model>`).
    pub id: String,
    /// Provider id (`mock`, `deepseek`, `local-wgpu`).
    pub provider: String,
    /// Model id sent in `ChatRequest::model` (or the mock id).
    pub model: String,
    /// `mock`, `live`, or `interface_only`.
    pub mode: String,
    /// Human-facing provider label.
    pub label: String,
    /// One-line explanation shown in the status zone.
    pub note: String,
}

/// Resolved server configuration.
#[derive(Clone, Debug)]
pub struct Config {
    /// Loopback host (always `127.0.0.1`).
    pub host: String,
    /// TCP port (default 4180; `--port` overrides `PORT`).
    pub port: u16,
    /// Absolute path of the initial scene JSON.
    pub scene_path: PathBuf,
    /// Scene path as displayed to the UI / audit log (relative to engine root when possible).
    pub scene_label: String,
    /// Absolute directory served for `/`, `/index.html`, `/style.css`, `/app.js`.
    pub static_dir: PathBuf,
    /// Absolute directory for `before.png`, `after.png`, `diff.png`, `scene_after.json`.
    pub out_dir: PathBuf,
    /// Engine checkout root.
    pub engine_root: PathBuf,
    /// Absolute path of the persisted project state (`--state-file`; default
    /// `engine/out/studio/project_state.json`, independent of `--out-dir`).
    pub state_file: PathBuf,
    /// State file path shown in `/api/persistence`, `/api/state.persistence`
    /// and logs (engine-relative when inside the checkout, else absolute).
    pub state_file_label: String,
    /// Auto-save/read project state (`--no-persist` disables both read and write).
    pub persist: bool,
    /// `--fresh`: ignore an existing state file and start from `--scene`
    /// (the startup save overwrites the old state file unless `--no-persist`).
    pub fresh: bool,
    /// Default model id when the real provider is active (`--model` / `NX_DEEPSEEK_MODEL`).
    pub model: String,
    /// Startup provider mode (key is redacted in `Debug`); drives DeepSeek readiness.
    pub provider: ProviderMode,
}

impl Config {
    /// `mock` or `deepseek` for the startup provider.
    pub fn provider_label(&self) -> &'static str {
        match self.provider {
            ProviderMode::Mock => "mock",
            ProviderMode::DeepSeek { .. } => "deepseek",
        }
    }

    /// Whether a DeepSeek key was configured at startup.
    pub fn is_live(&self) -> bool {
        matches!(self.provider, ProviderMode::DeepSeek { .. })
    }

    /// The DeepSeek API key when configured at startup (never logged).
    pub fn deepseek_key(&self) -> Option<&str> {
        match &self.provider {
            ProviderMode::DeepSeek { api_key } => Some(api_key.expose()),
            ProviderMode::Mock => None,
        }
    }

    /// Default model selection id: `deepseek/<model>` when a key was configured
    /// at startup (prefers `deepseek-flash`), otherwise `mock`.
    pub fn default_model_id(&self) -> String {
        if self.is_live() {
            format!("deepseek/{}", self.model.trim())
        } else {
            crate::models::MOCK_ID.to_string()
        }
    }

    /// Same-origin media URLs required by the frontend (`files` in state).
    pub fn files_info() -> serde_json::Value {
        serde_json::json!({
            "before": "/files/before.png",
            "after": "/files/after.png",
            "diff": "/files/diff.png",
        })
    }

    /// Absolute path of an artifact inside the output directory.
    pub fn out_path(&self, name: &str) -> PathBuf {
        self.out_dir.join(name)
    }

    /// Path relative to the engine root with forward slashes (or the absolute
    /// path when it is outside the engine checkout) for logs and headers.
    pub fn engine_relative(&self, path: &Path) -> String {
        match path.strip_prefix(&self.engine_root) {
            Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
            Err(_) => path.to_string_lossy().replace('\\', "/"),
        }
    }
}

/// Environment inputs, collected once in `main` (kept injectable for tests).
#[derive(Clone, Debug, Default)]
pub struct EnvInputs {
    /// `PORT`
    pub port: Option<String>,
    /// `DEEPSEEK_API_KEY` (never logged)
    pub deepseek_api_key: Option<String>,
    /// `NX_DEEPSEEK_MODEL`
    pub nx_deepseek_model: Option<String>,
}

impl EnvInputs {
    /// Reads the supported environment variables from the current process.
    pub fn from_process() -> Self {
        Self {
            port: std::env::var("PORT").ok(),
            deepseek_api_key: std::env::var("DEEPSEEK_API_KEY").ok(),
            nx_deepseek_model: std::env::var("NX_DEEPSEEK_MODEL").ok(),
        }
    }
}

/// Result of parsing the CLI arguments.
#[derive(Debug)]
pub enum CliParse {
    /// Run the server with this configuration.
    Run(Config),
    /// Print usage and exit 0.
    Help,
}

/// Usage text printed for `--help` and on argument errors.
pub const USAGE: &str = "\
usage: nx-studio-server [options]

Real-engine backend for NX Studio v2 (apps/studio four-zone shell).

options:
  --port <1-65535>       TCP port on 127.0.0.1 (default: $PORT or 4180; 4173 is reserved by an unrelated local service)
  --scene <path>         initial scene JSON, also the fallback if the state file is invalid (default: examples/nx/minimal_scene.json)
  --static-dir <dir>     directory with index.html/style.css/app.js (default: engine/apps/studio)
  --out-dir <dir>        render/artifact directory (default: engine/out/studio)
  --state-file <path>    project state JSON for auto-save + resume (default: engine/out/studio/project_state.json;
                         independent of --out-dir; relative paths resolve against cwd then the engine root)
  --fresh                ignore an existing state file, start from --scene and overwrite it on startup
  --no-persist           disable project-state persistence entirely: do NOT read/resume and do NOT write the state file
  --model <id>           default DeepSeek model id when DEEPSEEK_API_KEY is set (default: $NX_DEEPSEEK_MODEL or deepseek-flash)
  -h, --help             print this help

project state (state file v1, default on):
  On startup the server resumes from --state-file when it exists and is valid: current scene (with revision),
  checkpoints (id/label/revision/generation/snapshot), audit log (last 200 entries), usage counters and the
  selected model id. NOT persisted: the undo/redo stacks and the generation counter -- after a resume the
  history is empty and generation restarts at 0; persisted model ids are restored only when still ready,
  otherwise the default model is used (logged). A corrupt/incompatible state file is logged and ignored
  (fallback to --scene; the startup save overwrites it). Auto-save (atomic temp+rename) runs after successful
  apply/undo/redo/restore/checkpoint/model-switch/prompt and at startup; a failed save never fails the request.

environment:
  DEEPSEEK_API_KEY       non-empty at startup -> DeepSeek models ready (default model deepseek/<--model>); unset/empty -> mock
  NX_DEEPSEEK_MODEL      default DeepSeek model id (default: deepseek-flash)
  PORT                   default port when --port is not given

HTTP API (v2 + P2-1 runtime preview, loopback only):
  GET  /api/state  GET /api/scene  GET /api/models  GET /api/usage
  GET  /api/persistence  GET /api/diagnostics
  GET  /api/runtime  POST /api/runtime/preview   runtime preview descriptor / bake frame sequence
  POST /api/prompt  POST /api/apply  POST /api/undo  POST /api/redo
  POST /api/checkpoint  POST /api/checkpoint-rename  POST /api/checkpoint-delete  POST /api/restore  POST /api/model
  GET  /files/{before,after,diff}.png   GET /files/preview/frame-NNN.png   GET / (studio static files)

runtime preview (P2-1 runtime; in-memory, NOT persisted):
  GET /api/runtime reports available/dirty/rendered/frames/fps/duration_s/loop/frame_count for the
  current scene (a `runtime` block, or any entity `motion` or `animator` enables it; animations are
  sampled by the same fps/duration timeline via entity_transform_at, motion first then clip channels).
  POST /api/runtime/preview bakes
  frame-000.png.. into <out-dir>/preview/ (one child process, 180 s timeout, no LLM key in its env)
  without changing scene/revision/generation/undo/checkpoints. Every scene change or restart
  invalidates the frames (dirty=true, frames=[]) and removes them; only the POST re-enables them.
  Scenes without runtime/motion/animator: GET reports available=false; POST returns 422 E_NO_RUNTIME.
  E012 marks invalid animation data (unknown clip reference, bad keys/easing/speed, ...).

hidden child modes (used by the server itself):
  nx-studio-server --render-only <scene.json> <out.png>   render one scene with nx_bevy_render and exit
  nx-studio-server --render-sequence-only <scene.json> <out_dir>   render the runtime preview frame sequence
";

fn take_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("{flag} requires a value"))
}

/// Resolves a user-supplied path: absolute as-is; relative against the current
/// directory when it exists there, otherwise against the engine root. Existing
/// paths are canonicalised so `strip_prefix(engine_root)` works consistently on
/// Windows (where `canonicalize` yields a `\\?\` prefix).
fn resolve_input_path(raw: &str, engine_root: &Path) -> PathBuf {
    let path = Path::new(raw);
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        let from_cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join(path);
        if from_cwd.exists() {
            from_cwd
        } else {
            engine_root.join(path)
        }
    };
    candidate.canonicalize().unwrap_or(candidate)
}

fn parse_port(raw: &str, source: &str) -> Result<u16, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{source} 不能为空；应为 1–65535 的整数"));
    }
    let port: u16 = trimmed
        .parse()
        .map_err(|_| format!("无效的端口 {trimmed:?}（来自 {source}）；应为 1–65535 的整数"))?;
    if port == 0 {
        return Err(format!("无效的端口 0（来自 {source}）；应为 1–65535 的整数"));
    }
    Ok(port)
}

/// Parses CLI arguments + environment inputs into a [`Config`].
///
/// The DeepSeek key/model are only inspected (never logged). A non-empty
/// `DEEPSEEK_API_KEY` at startup marks the DeepSeek catalog entries `ready`
/// and selects `deepseek/<model>` as the default; otherwise the default is
/// `mock`.
pub fn parse_cli(args: &[String], env: &EnvInputs) -> Result<CliParse, String> {
    let mut port_flag: Option<String> = None;
    let mut scene_flag: Option<String> = None;
    let mut static_flag: Option<String> = None;
    let mut out_flag: Option<String> = None;
    let mut model_flag: Option<String> = None;
    let mut state_file_flag: Option<String> = None;
    let mut fresh_flag = false;
    let mut no_persist_flag = false;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--port" => port_flag = Some(take_value(args, &mut index, "--port")?),
            "--scene" => scene_flag = Some(take_value(args, &mut index, "--scene")?),
            "--static-dir" => static_flag = Some(take_value(args, &mut index, "--static-dir")?),
            "--out-dir" => out_flag = Some(take_value(args, &mut index, "--out-dir")?),
            "--state-file" => state_file_flag = Some(take_value(args, &mut index, "--state-file")?),
            "--fresh" => fresh_flag = true,
            "--no-persist" => no_persist_flag = true,
            "--model" => model_flag = Some(take_value(args, &mut index, "--model")?),
            "-h" | "--help" => return Ok(CliParse::Help),
            other => return Err(format!("unknown argument `{other}`")),
        }
        index += 1;
    }
    if let Some(raw) = &state_file_flag {
        if raw.trim().is_empty() {
            return Err("--state-file requires a non-empty path".to_string());
        }
    }

    let engine_root = engine_root();

    // Port: --port > PORT > 4180.
    let port = match port_flag.as_deref().or(env.port.as_deref()) {
        Some(raw) => parse_port(raw, if port_flag.is_some() { "--port" } else { "PORT" })?,
        None => DEFAULT_PORT,
    };

    // Scene: default engine fixture; relative values resolve against cwd then engine root.
    let raw_scene = scene_flag
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_SCENE_REL);
    let scene_path = resolve_input_path(raw_scene, &engine_root);
    if !scene_path.is_file() {
        return Err(format!(
            "scene file not found: `{}` (resolved to `{}`); use --scene <path>",
            raw_scene,
            scene_path.display()
        ));
    }
    let scene_label = match scene_path.strip_prefix(&engine_root) {
        Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
        Err(_) => scene_path.to_string_lossy().replace('\\', "/"),
    };

    // Static dir: default engine/apps/studio.
    let static_dir = match static_flag.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
        Some(raw) => {
            let resolved = resolve_input_path(raw, &engine_root);
            if !resolved.is_dir() {
                return Err(format!(
                    "--static-dir is not a directory: `{}` (resolved to `{}`)",
                    raw,
                    resolved.display()
                ));
            }
            resolved
        }
        None => engine_root.join("apps").join("studio"),
    };

    // Out dir: default engine/out/studio.
    let out_dir = match out_flag.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
        Some(raw) => resolve_input_path(raw, &engine_root),
        None => engine_root.join("out").join("studio"),
    };

    // Project state file: default engine/out/studio/project_state.json (fixed,
    // independent of --out-dir so the workspace survives render-dir overrides).
    let state_file = match state_file_flag.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
        Some(raw) => resolve_input_path(raw, &engine_root),
        None => engine_root.join("out").join("studio").join(crate::persistence::STATE_FILE_NAME),
    };
    let state_file_label = match state_file.strip_prefix(&engine_root) {
        Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
        Err(_) => state_file.to_string_lossy().replace('\\', "/"),
    };
    let persist = !no_persist_flag;
    let fresh = fresh_flag;

    // Model: --model > NX_DEEPSEEK_MODEL > deepseek-flash.
    let model = model_flag
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| env.nx_deepseek_model.as_deref().map(str::trim).filter(|value| !value.is_empty()))
        .unwrap_or(DEFAULT_MODEL)
        .to_string();

    // Provider: non-empty key -> DeepSeek, otherwise offline mock.
    let provider = match env
        .deepseek_api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(key) => ProviderMode::DeepSeek {
            api_key: SensitiveKey::new(key),
        },
        None => ProviderMode::Mock,
    };

    Ok(CliParse::Run(Config {
        host: DEFAULT_HOST.to_string(),
        port,
        scene_path,
        scene_label,
        static_dir,
        out_dir,
        engine_root,
        state_file,
        state_file_label,
        persist,
        fresh,
        model,
        provider,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    fn run(items: &[&str], env: &EnvInputs) -> Config {
        match parse_cli(&argv(items), env).expect("args parse") {
            CliParse::Run(config) => config,
            CliParse::Help => panic!("unexpected help"),
        }
    }

    #[test]
    fn defaults_use_port_4180_mock_provider_and_engine_paths() {
        let config = run(&[], &EnvInputs::default());
        assert_eq!(config.host, "127.0.0.1");
        assert_eq!(config.port, 4180);
        assert_eq!(config.scene_label, "examples/nx/minimal_scene.json");
        assert!(config.scene_path.is_file());
        assert!(config.static_dir.ends_with("apps/studio"));
        assert!(config.out_dir.ends_with("out/studio"));
        assert_eq!(config.provider_label(), "mock");
        assert!(!config.is_live());
        assert_eq!(config.model, "deepseek-flash");
        assert_eq!(config.deepseek_key(), None);
        assert_eq!(config.default_model_id(), "mock");
        let info = crate::models::model_info(&config, &config.default_model_id());
        assert_eq!(info.provider, "mock");
        assert_eq!(info.mode, "mock");
    }

    #[test]
    fn port_precedence_and_validation() {
        let env = EnvInputs {
            port: Some("4190".to_string()),
            ..Default::default()
        };
        assert_eq!(run(&[], &env).port, 4190);
        assert_eq!(run(&["--port", "4191"], &env).port, 4191);
        let error = parse_cli(&argv(&["--port", "0"]), &EnvInputs::default()).unwrap_err();
        assert!(error.contains("无效的端口"));
        let error = parse_cli(&argv(&["--port", "nope"]), &EnvInputs::default()).unwrap_err();
        assert!(error.contains("无效的端口"));
        let error = parse_cli(&argv(&["--port"]), &EnvInputs::default()).unwrap_err();
        assert!(error.contains("requires a value"));
        assert!(parse_cli(&argv(&["--bogus"]), &EnvInputs::default()).is_err());
    }

    #[test]
    fn help_and_unknown_flags() {
        assert!(matches!(
            parse_cli(&argv(&["--help"]), &EnvInputs::default()),
            Ok(CliParse::Help)
        ));
        assert!(matches!(
            parse_cli(&argv(&["-h"]), &EnvInputs::default()),
            Ok(CliParse::Help)
        ));
        assert!(parse_cli(&argv(&["--scene"]), &EnvInputs::default()).is_err());
        let error = parse_cli(&argv(&["--scene", "does/not/exist.json"]), &EnvInputs::default()).unwrap_err();
        assert!(error.contains("scene file not found"));
        // The v2 endpoints are documented in the usage text.
        for endpoint in ["/api/scene", "/api/redo", "/api/checkpoint", "/api/checkpoint-rename", "/api/checkpoint-delete", "/api/restore", "/api/models", "/api/model", "/api/usage"] {
            assert!(USAGE.contains(endpoint), "usage is missing {endpoint}");
        }
        // P2-1 runtime preview endpoints + hidden sequence child mode.
        for needle in ["/api/runtime", "/api/runtime/preview", "/files/preview/frame-NNN.png", "--render-sequence-only", "E_NO_RUNTIME"] {
            assert!(USAGE.contains(needle), "usage is missing {needle}");
        }
    }

    #[test]
    fn non_empty_key_selects_deepseek_and_model_override_wins() {
        let env = EnvInputs {
            deepseek_api_key: Some("sk-test-only".to_string()),
            nx_deepseek_model: Some("deepseek-v4-pro".to_string()),
            ..Default::default()
        };
        let config = run(&[], &env);
        assert_eq!(config.provider_label(), "deepseek");
        assert!(config.is_live());
        assert_eq!(config.model, "deepseek-v4-pro");
        assert_eq!(config.deepseek_key(), Some("sk-test-only"));
        assert_eq!(config.default_model_id(), "deepseek/deepseek-v4-pro");
        let info = crate::models::model_info(&config, &config.default_model_id());
        assert_eq!(info.provider, "deepseek");
        assert_eq!(info.mode, "live");
        assert_eq!(info.model, "deepseek-v4-pro");
        assert_eq!(run(&["--model", "deepseek-flash"], &env).model, "deepseek-flash");

        let blank = EnvInputs {
            deepseek_api_key: Some("   ".to_string()),
            ..Default::default()
        };
        let config = run(&[], &blank);
        assert_eq!(config.provider_label(), "mock");
        assert_eq!(config.default_model_id(), "mock");
    }

    #[test]
    fn secret_never_appears_in_debug_output() {
        let env = EnvInputs {
            deepseek_api_key: Some("sk-super-secret-value".to_string()),
            ..Default::default()
        };
        let config = run(&[], &env);
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("sk-super-secret-value"), "Debug leaked the key: {rendered}");
        assert!(rendered.contains("<redacted>"));
        let key = SensitiveKey::new("sk-super-secret-value");
        assert!(!format!("{key:?}").contains("sk-super-secret-value"));
        assert_eq!(key.expose(), "sk-super-secret-value");
        let info = crate::models::model_info(&config, &config.default_model_id());
        assert!(!format!("{info:?}").contains("sk-super-secret-value"));
    }

    #[test]
    fn explicit_out_dir_and_static_dir_resolve() {
        let config = run(&["--out-dir", "out/studio", "--static-dir", "apps/studio"], &EnvInputs::default());
        assert!(config.out_dir.ends_with("out/studio"));
        assert!(config.static_dir.ends_with("apps/studio"));
        let error = parse_cli(&argv(&["--static-dir", "does/not/exist"]), &EnvInputs::default()).unwrap_err();
        assert!(error.contains("--static-dir is not a directory"));
    }

    #[test]
    fn persistence_defaults_and_flags() {
        // Default: enabled, resume-capable, default state file under engine/out/studio.
        let config = run(&[], &EnvInputs::default());
        assert!(config.persist);
        assert!(!config.fresh);
        assert_eq!(config.state_file, config.engine_root.join("out/studio/project_state.json"));
        assert_eq!(config.state_file_label, "out/studio/project_state.json");
        assert_eq!(config.state_file.file_name().expect("file name"), "project_state.json");

        // --fresh only ignores the existing file; persistence stays enabled.
        let config = run(&["--fresh"], &EnvInputs::default());
        assert!(config.persist);
        assert!(config.fresh);

        // --no-persist disables persistence; --fresh may be combined with it.
        let config = run(&["--no-persist"], &EnvInputs::default());
        assert!(!config.persist);
        assert!(!config.fresh);
        let config = run(&["--fresh", "--no-persist"], &EnvInputs::default());
        assert!(!config.persist);
        assert!(config.fresh);

        // --state-file resolves relative paths against the engine root when the
        // file does not exist yet (fresh/isolated runs) and labels it relatively.
        let config = run(
            &["--state-file", "out/studio/_unit_tests/custom_state.json"],
            &EnvInputs::default(),
        );
        assert_eq!(config.state_file, config.engine_root.join("out/studio/_unit_tests/custom_state.json"));
        assert_eq!(config.state_file_label, "out/studio/_unit_tests/custom_state.json");

        // An absolute state file outside the engine root keeps its absolute label.
        let outside = std::env::temp_dir().join("nx_studio_state_test_never_created.json");
        let config = run(&["--state-file", &outside.to_string_lossy()], &EnvInputs::default());
        assert_eq!(config.state_file, outside);
        assert_eq!(config.state_file_label, outside.to_string_lossy().replace('\\', "/"));

        // --state-file needs a value; an empty value is rejected.
        assert!(parse_cli(&argv(&["--state-file"]), &EnvInputs::default()).is_err());
        let error = parse_cli(&argv(&["--state-file", "  "]), &EnvInputs::default()).unwrap_err();
        assert!(error.contains("--state-file requires a non-empty path"));

        // The usage text documents the new options and endpoints.
        for needle in ["--state-file", "--fresh", "--no-persist", "/api/persistence", "/api/diagnostics", "state file v1"] {
            assert!(USAGE.contains(needle), "usage is missing {needle}");
        }
    }
}
