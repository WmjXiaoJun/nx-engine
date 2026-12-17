//! `nx_render_sequence <scene.json> <out_dir>` — bake a runtime preview.
//!
//! Loads + validates the scene, renders `frame-000.png`, `frame-001.png`, …
//! into `<out_dir>` (one headless Bevy app for the whole sequence) and prints a
//! single JSON object on stdout:
//!
//! ```json
//! {"frames":16,"fps":8,"duration_s":2.0,"loop":true,"out_dir":"out/runtime_preview_check"}
//! ```
//!
//! Bevy's own log output goes to stderr; stdout carries only the JSON line.
//! Exit codes: 2 = usage / unreadable file, 3 = scene validation failed,
//! 4 = render failed.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(scene_path), Some(out_dir)) = (args.next(), args.next()) else {
        eprintln!("usage: nx_render_sequence <scene.json> <out_dir>");
        return ExitCode::from(2);
    };
    let text = match std::fs::read_to_string(&scene_path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("failed to read {scene_path}: {error}");
            return ExitCode::from(2);
        }
    };
    let scene = match nx_scene::Scene::from_json_str(&text) {
        Ok(scene) => scene,
        Err(errors) => {
            eprintln!("scene validation failed:\n{errors}");
            return ExitCode::from(3);
        }
    };
    match nx_bevy_render::render_scene_sequence(&scene, &out_dir) {
        Ok(frames) => {
            let runtime = scene.runtime_settings();
            let report = serde_json::json!({
                "frames": frames.len(),
                "fps": runtime.fps,
                "duration_s": runtime.duration_s,
                "loop": runtime.looping,
                "out_dir": out_dir,
            });
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("sequence render failed: {error}");
            ExitCode::from(4)
        }
    }
}

#[cfg(test)]
mod tests {
    use nx_scene::Scene;

    #[test]
    fn report_json_has_the_frozen_shape() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../demos/scenes/orbit-showcase.json");
        let text = std::fs::read_to_string(path).unwrap();
        let scene = Scene::from_json_str(&text).unwrap();
        let runtime = scene.runtime_settings();
        let report = serde_json::json!({
            "frames": scene.preview_times().len(),
            "fps": runtime.fps,
            "duration_s": runtime.duration_s,
            "loop": runtime.looping,
            "out_dir": "out/runtime_preview_check",
        });
        let value: serde_json::Value = serde_json::from_str(&report.to_string()).unwrap();
        let object = value.as_object().unwrap();
        assert_eq!(object.len(), 5, "exactly five report keys");
        assert_eq!(value["frames"], 16);
        assert_eq!(value["fps"], 8);
        assert_eq!(value["duration_s"], 2.0);
        assert_eq!(value["loop"], true);
        assert_eq!(value["out_dir"], "out/runtime_preview_check");
    }
}
