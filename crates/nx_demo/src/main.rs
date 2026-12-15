//! `nx_llm_loop_demo` — minimal LLM tool loop over the nx engine.
//!
//! Default flow (mock provider when `DEEPSEEK_API_KEY` is unset):
//!
//! ```text
//! scene.json
//!   -> system prompt + `apply` tool
//!   -> provider (MockProvider | OpenAiCompatProvider::deepseek) --stream--> collect_chat
//!   -> CommandBatch::parse -> SceneStore::apply (CAS, validation, undo history)
//!      (parse/validation/apply errors are fed back to the model; up to 3 attempts)
//!   -> out/demo/scene_after.json
//!   -> child process render: before.png (original scene), after.png (scene_after.json)
//!   -> nx_image_diff -> out/demo/diff.png + metrics
//!   -> JSON summary on stdout
//!   -> SceneStore::undo() -> restored revision on stdout
//! ```
//!
//! Hidden child mode: `nx_llm_loop_demo --render-only <scene.json> <out.png>`
//! calls `nx_bevy_render::render_scene_to_png` and exits. The parent invokes
//! itself through `std::env::current_exe()` because creating two Bevy `App`s in
//! one process is unsafe (global renderer state).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use nx_commands::SceneStore;
use nx_demo::{
    execute_tool_loop, resolve_provider, LoopError, LoopSuccess, DEFAULT_REQUEST, DIFF_THRESHOLD,
    MAX_ATTEMPTS,
};
use nx_scene::Scene;
use serde_json::{json, Value};

const DEFAULT_SCENE_PATH: &str = "examples/nx/minimal_scene.json";
const DEFAULT_OUT_DIR: &str = "out/demo";

const USAGE: &str = "\
usage: nx_llm_loop_demo [--scene <scene.json>] [--request <text>] [--out-dir <dir>]

Minimal LLM tool loop over the nx engine:
  1. build a system prompt from the scene and expose one tool, `apply` (a transactional command batch)
  2. ask the provider for a tool call (real DeepSeek when DEEPSEEK_API_KEY is set, otherwise the offline MockProvider)
  3. parse + apply the batch through nx_commands (up to 3 attempts, structured tool errors fed back to the model)
  4. write scene_after.json, render before/after in child processes, and measure the change with nx_image_diff
  5. print a JSON summary, then demonstrate store.undo() and print the restored revision

defaults: --scene examples/nx/minimal_scene.json, --out-dir out/demo
env:      DEEPSEEK_API_KEY (enables the real provider; unset/empty -> MockProvider)
NX_DEEPSEEK_MODEL (default: deepseek-flash; list current models with GET /models)";

struct Cli {
    scene: String,
    request: String,
    out_dir: PathBuf,
}

enum CliParse {
    Run(Cli),
    Help,
}

fn parse_cli(args: &[String]) -> Result<CliParse, String> {
    let mut cli = Cli {
        scene: DEFAULT_SCENE_PATH.to_string(),
        request: DEFAULT_REQUEST.to_string(),
        out_dir: PathBuf::from(DEFAULT_OUT_DIR),
    };
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--scene" => cli.scene = take_value(args, &mut index, "--scene")?,
            "--request" => cli.request = take_value(args, &mut index, "--request")?,
            "--out-dir" => cli.out_dir = PathBuf::from(take_value(args, &mut index, "--out-dir")?),
            "-h" | "--help" => return Ok(CliParse::Help),
            other => return Err(format!("unknown argument `{other}`")),
        }
        index += 1;
    }
    if cli.request.trim().is_empty() {
        return Err("--request must not be empty".to_string());
    }
    Ok(CliParse::Run(cli))
}

fn take_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("{flag} requires a value"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Hidden child mode used by the parent for before/after renders.
    if args.first().map(String::as_str) == Some("--render-only") {
        return render_only(&args[1..]);
    }
    let cli = match parse_cli(&args) {
        Ok(CliParse::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(CliParse::Run(cli)) => cli,
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run_demo(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("[nx_demo] demo failed: {error}");
            println!("{:#}", error.to_json());
            ExitCode::from(1)
        }
    }
}

/// `--render-only <scene.json> <out.png>`: headless render in a child process,
/// mirroring the exit codes of `nx_render_scene`.
fn render_only(args: &[String]) -> ExitCode {
    if args.len() != 2 {
        eprintln!("usage: nx_llm_loop_demo --render-only <scene.json> <out.png>");
        return ExitCode::from(2);
    }
    let (scene_path, png_path) = (&args[0], &args[1]);
    let text = match fs::read_to_string(scene_path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("failed to read `{scene_path}`: {error}");
            return ExitCode::from(2);
        }
    };
    let scene = match Scene::from_json_str(&text) {
        Ok(scene) => scene,
        Err(errors) => {
            eprintln!("scene validation failed for `{scene_path}`:\n{errors}");
            return ExitCode::from(3);
        }
    };
    match nx_bevy_render::render_scene_to_png(&scene, png_path) {
        Ok(frames) => {
            println!(
                "rendered {}x{} scene in {frames} frames -> {png_path}",
                scene.settings.width, scene.settings.height
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("render failed for `{scene_path}`: {error}");
            ExitCode::from(4)
        }
    }
}

#[derive(Debug)]
enum DemoError {
    Io {
        context: String,
        message: String,
    },
    Scene(String),
    Provider(String),
    Loop(LoopError),
    Render(String),
    Diff(String),
    Undo(String),
}

impl DemoError {
    fn kind(&self) -> &'static str {
        match self {
            DemoError::Io { .. } => "io_error",
            DemoError::Scene(_) => "invalid_scene",
            DemoError::Provider(_) => "provider_setup_error",
            DemoError::Loop(_) => "loop_error",
            DemoError::Render(_) => "render_error",
            DemoError::Diff(_) => "image_diff_error",
            DemoError::Undo(_) => "undo_error",
        }
    }

    fn to_json(&self) -> Value {
        match self {
            DemoError::Loop(LoopError::Provider(error)) => {
                json!({"ok": false, "error": {"kind": "provider_error", "error": error}})
            }
            DemoError::Loop(LoopError::Exhausted {
                attempts,
                last_error,
            }) => {
                let last_tool_result = serde_json::from_str::<Value>(last_error)
                    .unwrap_or_else(|_| json!(last_error));
                json!({
                    "ok": false,
                    "error": {
                        "kind": "max_attempts_exceeded",
                        "message": format!("the model produced no committable `apply` batch within {attempts} attempt(s)"),
                        "attempts": attempts,
                        "last_tool_result": last_tool_result,
                    }
                })
            }
            other => json!({"ok": false, "error": {"kind": other.kind(), "message": other.to_string()}}),
        }
    }
}

impl fmt::Display for DemoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DemoError::Io { context, message } => write!(f, "{context}: {message}"),
            DemoError::Scene(message) => write!(f, "scene is invalid: {message}"),
            DemoError::Provider(message) => write!(f, "{message}"),
            DemoError::Loop(error) => write!(f, "{error}"),
            DemoError::Render(message) => write!(f, "render failed: {message}"),
            DemoError::Diff(message) => write!(f, "image diff failed: {message}"),
            DemoError::Undo(message) => write!(f, "undo failed: {message}"),
        }
    }
}

fn run_demo(cli: &Cli) -> Result<(), DemoError> {
    let scene_text = fs::read_to_string(&cli.scene).map_err(|error| DemoError::Io {
        context: format!("read scene `{}`", cli.scene),
        message: error.to_string(),
    })?;
    let scene = Scene::from_json_str(&scene_text).map_err(|errors| DemoError::Scene(errors.to_string()))?;
    let initial_revision = scene.revision;
    fs::create_dir_all(&cli.out_dir).map_err(|error| DemoError::Io {
        context: format!("create out-dir `{}`", cli.out_dir.display()),
        message: error.to_string(),
    })?;

    // Single-threaded Tokio runtime: the provider is async, everything else is
    // deterministic host work. (The real DeepSeek adapter uses reqwest, which
    // needs the I/O + time drivers enabled here.)
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| DemoError::Io {
            context: "build the current_thread Tokio runtime".to_string(),
            message: error.to_string(),
        })?;
    let provider = runtime
        .block_on(async {
            resolve_provider(
                std::env::var("DEEPSEEK_API_KEY").ok(),
                std::env::var("NX_DEEPSEEK_MODEL").ok(),
            )
        })
        .map_err(DemoError::Provider)?;
    let provider_label = provider.label.clone();
    let provider_model = provider.model.clone();
    eprintln!(
        "[nx_demo] provider={provider_label} model={provider_model} scene={} revision={initial_revision}",
        cli.scene
    );

    let mut store = SceneStore::new(scene.clone());
    let loop_result = runtime.block_on(execute_tool_loop(
        provider.adapter.as_ref(),
        &provider.model,
        &mut store,
        &cli.request,
        MAX_ATTEMPTS,
    ));
    drop(provider);
    drop(runtime);
    let success = loop_result.map_err(DemoError::Loop)?;
    let LoopSuccess {
        outcome,
        attempts,
        tool_call_id,
        assistant_text,
        transcript: _,
    } = success;

    let applied_revision = store.revision();
    if applied_revision != outcome.revision {
        return Err(DemoError::Undo(format!(
            "store revision {applied_revision} does not match the applied batch revision {}",
            outcome.revision
        )));
    }
    eprintln!(
        "[nx_demo] `apply` committed after {attempts} attempt(s): revision {initial_revision} -> {applied_revision}"
    );

    // Persist the committed scene so it can be rendered by a child process.
    let scene_after_path = cli.out_dir.join("scene_after.json");
    fs::write(&scene_after_path, store.scene().to_json_string_pretty()).map_err(|error| {
        DemoError::Io {
            context: format!("write `{}`", scene_after_path.display()),
            message: error.to_string(),
        }
    })?;
    eprintln!("[nx_demo] wrote {}", scene_after_path.display());

    // Render before (original scene) and after (committed scene) in separate
    // child processes: one Bevy App per process.
    let before_path = cli.out_dir.join("before.png");
    let after_path = cli.out_dir.join("after.png");
    let diff_path = cli.out_dir.join("diff.png");
    render_via_subprocess(Path::new(&cli.scene), &before_path).map_err(DemoError::Render)?;
    render_via_subprocess(&scene_after_path, &after_path).map_err(DemoError::Render)?;
    let image_diff =
        nx_image_diff::diff_png_files(&before_path, &after_path, DIFF_THRESHOLD, Some(&diff_path))
            .map_err(|error| DemoError::Diff(error.to_string()))?;
    let visual_change = image_diff.changed_pixels > 0;
    if visual_change {
        eprintln!(
            "[nx_demo] visual change confirmed: {} / {} pixels changed ({:.3}%), mean abs error {:.4}, max abs error {}, bbox {:?}",
            image_diff.changed_pixels,
            image_diff.total_pixels,
            image_diff.changed_ratio * 100.0,
            image_diff.mean_abs_error,
            image_diff.max_abs_error,
            image_diff.bbox
        );
    } else {
        eprintln!(
            "[nx_demo] warning: before/after renders are identical at threshold {DIFF_THRESHOLD}; the committed edit is not visible in the render (e.g. rename only)"
        );
    }
    eprintln!(
        "[nx_demo] wrote {} and {}; diff highlight: {}",
        before_path.display(),
        after_path.display(),
        diff_path.display()
    );

    // JSON summary on stdout (progress / child render output go to stderr).
    let summary = json!({
        "ok": true,
        "provider": provider_label,
        "model": provider_model,
        "request": &cli.request,
        "scene": &cli.scene,
        "out_dir": cli.out_dir.display().to_string(),
        "attempts": attempts,
        "tool_call_id": tool_call_id,
        "assistant_text": assistant_text,
        "applied_revision": applied_revision,
        "changed": outcome.changed,
        "image_diff": image_diff,
        "visual_change": visual_change,
        "artifacts": {
            "scene_after": scene_after_path.display().to_string(),
            "before": before_path.display().to_string(),
            "after": after_path.display().to_string(),
            "diff": diff_path.display().to_string(),
        }
    });
    println!("{summary:#}");

    // Demonstrate the transaction history: revert the committed batch and
    // verify the store is exactly the original scene at the original revision.
    let revision_before_undo = store.revision();
    let undo_diff = store.undo().map_err(|error| DemoError::Undo(error.to_string()))?;
    let restored_revision = store.revision();
    let scene_equal = *store.scene() == scene;
    let restored_original_scene = scene_equal && restored_revision == initial_revision;
    if !restored_original_scene {
        return Err(DemoError::Undo(format!(
            "undo did not restore the original scene: revision {restored_revision} (expected {initial_revision}), scene_equal={scene_equal}"
        )));
    }
    let undo_summary = json!({
        "undo": {
            "revision_before_undo": revision_before_undo,
            "restored_revision": restored_revision,
            "restored_original_scene": restored_original_scene,
            "undo_depth": store.undo_depth(),
            "changed": undo_diff,
        }
    });
    println!("{undo_summary:#}");
    eprintln!(
        "[nx_demo] store.undo() restored revision {restored_revision} (original scene restored: {restored_original_scene})"
    );
    Ok(())
}

/// Renders `scene_path` to `png_path` by re-executing this binary with the
/// hidden `--render-only` mode, capturing the child's output.
fn render_via_subprocess(scene_path: &Path, png_path: &Path) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("cannot locate the current executable for the render helper: {error}"))?;
    eprintln!(
        "[nx_demo] rendering `{}` -> `{}` in a child process",
        scene_path.display(),
        png_path.display()
    );
    let output = Command::new(&exe)
        .arg("--render-only")
        .arg(scene_path)
        .arg(png_path)
        .output()
        .map_err(|error| format!("failed to spawn render helper `{}`: {error}", exe.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        for line in stdout.lines().map(str::trim).filter(|line| !line.is_empty()) {
            eprintln!("[render] {line}");
        }
        if !png_path.exists() {
            return Err(format!(
                "render helper reported success but `{}` was not created",
                png_path.display()
            ));
        }
        Ok(())
    } else {
        Err(format!(
            "render helper exited with {} for `{}` (stdout: `{}`, stderr: `{}`)",
            output.status,
            scene_path.display(),
            stdout.trim(),
            stderr.trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn cli_defaults_match_the_documented_values() {
        let cli = match parse_cli(&args(&[])).expect("defaults parse") {
            CliParse::Run(cli) => cli,
            CliParse::Help => panic!("no help requested"),
        };
        assert_eq!(cli.scene, "examples/nx/minimal_scene.json");
        assert_eq!(cli.out_dir, PathBuf::from("out/demo"));
        assert_eq!(cli.request, DEFAULT_REQUEST);
        assert!(cli.request.contains("warm"));
    }

    #[test]
    fn cli_accepts_scene_request_and_out_dir_overrides() {
        let cli = match parse_cli(&args(&[
            "--scene",
            "other/scene.json",
            "--request",
            "add a blue sphere",
            "--out-dir",
            "out/other",
        ]))
        .expect("overrides parse")
        {
            CliParse::Run(cli) => cli,
            CliParse::Help => panic!("no help requested"),
        };
        assert_eq!(cli.scene, "other/scene.json");
        assert_eq!(cli.request, "add a blue sphere");
        assert_eq!(cli.out_dir, PathBuf::from("out/other"));
    }

    #[test]
    fn cli_reports_help_unknown_flags_and_missing_values() {
        assert!(matches!(parse_cli(&args(&["--help"])), Ok(CliParse::Help)));
        assert!(matches!(parse_cli(&args(&["-h"])), Ok(CliParse::Help)));
        assert!(parse_cli(&args(&["--bogus"])).is_err());
        assert!(parse_cli(&args(&["--scene"])).is_err());
        assert!(parse_cli(&args(&["--request"])).is_err());
        assert!(parse_cli(&args(&["--out-dir"])).is_err());
        let empty_request = parse_cli(&args(&["--request", "   "]));
        assert!(empty_request.is_err());
    }

    #[test]
    fn error_json_is_structured_for_loop_failures() {
        let exhausted = DemoError::Loop(LoopError::Exhausted {
            attempts: 3,
            last_error:
                r#"{"ok":false,"tool":"apply","error":{"code":"C_PARSE","message":"bad json"}}"#
                    .to_string(),
        });
        let value = exhausted.to_json();
        assert_eq!(value["ok"], false);
        assert_eq!(value["error"]["kind"], "max_attempts_exceeded");
        assert_eq!(value["error"]["attempts"], 3);
        assert_eq!(value["error"]["last_tool_result"]["error"]["code"], "C_PARSE");
        assert_eq!(exhausted.kind(), "loop_error");

        let io = DemoError::Io {
            context: "read scene".to_string(),
            message: "not found".to_string(),
        };
        assert_eq!(io.kind(), "io_error");
        assert!(io.to_string().contains("read scene: not found"));
    }
}
