//! `nx_render_scene <scene.json> <out.png>` — headless render of an nx scene.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(scene_path), Some(out_path)) = (args.next(), args.next()) else {
        eprintln!("usage: nx_render_scene <scene.json> <out.png>");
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
    match nx_bevy_render::render_scene_to_png(&scene, &out_path) {
        Ok(frames) => {
            println!(
                "rendered {}x{} scene in {frames} frames -> {out_path}",
                scene.settings.width, scene.settings.height
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("render failed: {error}");
            ExitCode::from(4)
        }
    }
}
