//! `nx-studio-server` — real-engine backend for NX Studio (v2).
//!
//! ```text
//! cargo run -p nx_studio_server --bin nx-studio-server -- [options]
//! ```
//!
//! Defaults: `127.0.0.1:4180`, scene `examples/nx/minimal_scene.json`,
//! static `apps/studio`, artifacts `out/studio/`. A non-empty
//! `DEEPSEEK_API_KEY` at startup marks the DeepSeek models ready and selects
//! `deepseek/<model>` (default `deepseek-flash`) as the current model; unset
//! uses the offline streaming mock. `POST /api/model` can switch between ready
//! models at runtime. Hidden child mode `--render-only <scene.json> <out.png>`
//! renders one scene with `nx_bevy_render` and exits (one Bevy `App` per
//! process).
//!
//! P2-1: the studio workspace is persisted to `--state-file` (default
//! `out/studio/project_state.json`) and resumed on the next start. Persisted:
//! scene (incl. revision), checkpoints, the last 200 audit entries, usage and
//! the selected model id. NOT persisted: the undo/redo stacks and `generation`
//! (reset to 0 on resume). `--fresh` ignores the file, `--no-persist` disables
//! reading and writing. A corrupt file logs `persistence.load_failed` and falls
//! back to `--scene`.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use nx_commands::SceneStore;
use nx_scene::Scene;
use nx_studio_server::config::{parse_cli, CliParse, Config, EnvInputs, USAGE};
use nx_studio_server::server::{self, Shared};
use nx_studio_server::state::StudioState;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Hidden child modes used by the parent for before/after/undo renders and
    // for runtime-preview frame sequences (one Bevy `App` per child process).
    if args.first().map(String::as_str) == Some("--render-only") {
        return render_only(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("--render-sequence-only") {
        return render_sequence_only(&args[1..]);
    }

    let env = EnvInputs::from_process();
    let config = match parse_cli(&args, &env) {
        Ok(CliParse::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(CliParse::Run(config)) => config,
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    let scene = match load_scene(&config) {
        Ok(scene) => scene,
        Err(message) => {
            eprintln!("[studio] {message}");
            return ExitCode::from(2);
        }
    };

    // Bind before the (possibly slow) initial render so a port conflict fails fast.
    let listener = match server::bind(&config) {
        Ok(listener) => listener,
        Err(message) => {
            eprintln!("[studio] {message}");
            return ExitCode::from(1);
        }
    };

    let config = Arc::new(config);
    let mut state = StudioState::new(config.clone(), SceneStore::new(scene));
    // P2-1 project-state persistence: resume from --state-file when valid, or
    // fall back to --scene; honour --fresh / --no-persist. This only loads state
    // and appends audit entries — it never renders or saves.
    state.init_persistence();
    if let Err(message) = state.bootstrap() {
        eprintln!("[studio] 警告：初始渲染失败：{message}");
        eprintln!("[studio] 服务器仍会启动：/api/state 可用；/files/* 返回 404 JSON，直到某次 apply/restore/undo/redo 渲染成功。");
    }
    // Startup save: writes the initial (scene/fresh) or resumed state, creates
    // the state file if absent and repairs/overwrites a corrupt or --fresh-ignored
    // file. A failed save is only logged (persistence.save_failed) — the server
    // keeps running and later saves retry.
    state.persist_now("startup");
    let shared = Arc::new(Shared {
        config,
        state: Mutex::new(state),
    });

    match server::serve(shared, listener) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("[studio] server error: {error}");
            ExitCode::from(1)
        }
    }
}

/// Strips a UTF-8 BOM, which Windows editors and `PowerShell Set-Content
/// -Encoding UTF8` prepend to JSON files (the strict scene parser rejects it).
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

fn load_scene(config: &Config) -> Result<Scene, String> {
    let text = std::fs::read_to_string(&config.scene_path)
        .map_err(|error| format!("读取场景 `{}` 失败：{error}", config.scene_label))?;
    Scene::from_json_str(strip_bom(&text)).map_err(|errors| {
        format!("场景 `{}` 校验失败：\n{errors}", config.scene_label)
    })
}

/// `--render-sequence-only <scene.json> <out_dir>`: headless runtime-preview
/// frame sequence render in a child process. Calls the frozen renderer API
/// `nx_bevy_render::render_scene_sequence` (one Bevy `App`, sampling
/// `Scene::preview_times()` with per-entity `motion` + attribute-animation
/// (`animator`/`animations`) transforms) and writes
/// `frame-000.png` … into `<out_dir>`. Used only by the server itself (the
/// parent clears old frames, enforces the timeout and removes the key env).
fn render_sequence_only(args: &[String]) -> ExitCode {
    if args.len() != 2 {
        eprintln!("usage: nx-studio-server --render-sequence-only <scene.json> <out_dir>");
        return ExitCode::from(2);
    }
    let (scene_path, out_dir) = (&args[0], &args[1]);
    let text = match std::fs::read_to_string(scene_path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("failed to read `{scene_path}`: {error}");
            return ExitCode::from(2);
        }
    };
    let scene = match Scene::from_json_str(strip_bom(&text)) {
        Ok(scene) => scene,
        Err(errors) => {
            eprintln!("scene validation failed for `{scene_path}`:\n{errors}");
            return ExitCode::from(3);
        }
    };
    match nx_bevy_render::render_scene_sequence(&scene, out_dir) {
        Ok(frames) => {
            println!(
                "rendered {} preview frames -> {out_dir}",
                frames.len()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("sequence render failed for `{scene_path}`: {error}");
            ExitCode::from(4)
        }
    }
}

/// `--render-only <scene.json> <out.png>`: headless Bevy render in a child
/// process (mirrors the exit codes of `nx_demo`'s helper).
fn render_only(args: &[String]) -> ExitCode {
    if args.len() != 2 {
        eprintln!("usage: nx-studio-server --render-only <scene.json> <out.png>");
        return ExitCode::from(2);
    }
    let (scene_path, png_path) = (&args[0], &args[1]);
    let text = match std::fs::read_to_string(scene_path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("failed to read `{scene_path}`: {error}");
            return ExitCode::from(2);
        }
    };
    let scene = match Scene::from_json_str(strip_bom(&text)) {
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
