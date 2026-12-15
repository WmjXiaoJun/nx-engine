//! `nx` — text/tool-first CLI for the scene and command layer.
//!
//! Commands:
//!   nx validate <scene.json> [--json]
//!   nx apply <scene.json> --batch <ops.json> [--dry-run] [--write] [--json]
//!   nx diff <a.json> <b.json> [--json]

use std::process::ExitCode;

use nx_commands::{ApplyOutcome, CommandBatch, SceneStore};
use nx_scene::Scene;

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  nx validate <scene.json> [--json]\n  nx apply <scene.json> --batch <ops.json> [--dry-run] [--write] [--json]\n  nx diff <a.json> <b.json> [--json]"
    );
    ExitCode::from(2)
}

fn read_scene(path: &str) -> Result<Scene, ExitCode> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        eprintln!("failed to read {path}: {error}");
        ExitCode::from(2)
    })?;
    Scene::from_json_str(&text).map_err(|errors| {
        eprintln!("{errors}");
        ExitCode::from(3)
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        return usage();
    };
    let json_mode = args.iter().any(|arg| arg == "--json");
    match command {
        "validate" => {
            let Some(path) = args.get(1).filter(|arg| !arg.starts_with("--")) else {
                return usage();
            };
            let text = match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(error) => {
                    eprintln!("failed to read {path}: {error}");
                    return ExitCode::from(2);
                }
            };
            match Scene::from_json_str(&text) {
                Ok(scene) => {
                    if json_mode {
                        println!(
                            "{}",
                            serde_json::json!({
                                "ok": true,
                                "revision": scene.revision,
                                "entities": scene.entities.len(),
                                "materials": scene.materials.len(),
                                "warnings": [],
                            })
                        );
                    } else {
                        println!(
                            "ok: revision {}, {} entities, {} materials",
                            scene.revision,
                            scene.entities.len(),
                            scene.materials.len()
                        );
                    }
                    ExitCode::SUCCESS
                }
                Err(errors) => {
                    if json_mode {
                        println!(
                            "{}",
                            serde_json::json!({"ok": false, "errors": errors.0})
                        );
                    } else {
                        eprintln!("{errors}");
                    }
                    ExitCode::from(3)
                }
            }
        }
        "apply" => {
            let Some(scene_path) = args.get(1).filter(|arg| !arg.starts_with("--")) else {
                return usage();
            };
            let mut batch_path: Option<String> = None;
            let mut dry_run = false;
            let mut write = false;
            let mut index = 2;
            while index < args.len() {
                match args[index].as_str() {
                    "--batch" => {
                        index += 1;
                        batch_path = args.get(index).cloned();
                    }
                    "--dry-run" => dry_run = true,
                    "--write" => write = true,
                    "--json" => {}
                    other => {
                        eprintln!("unknown argument: {other}");
                        return usage();
                    }
                }
                index += 1;
            }
            let Some(batch_path) = batch_path else {
                eprintln!("missing --batch <ops.json>");
                return usage();
            };
            let text = match std::fs::read_to_string(scene_path) {
                Ok(text) => text,
                Err(error) => {
                    eprintln!("failed to read {scene_path}: {error}");
                    return ExitCode::from(2);
                }
            };
            let mut store = match SceneStore::from_json_str(&text) {
                Ok(store) => store,
                Err(error) => {
                    eprintln!("{error}");
                    return ExitCode::from(3);
                }
            };
            let batch_text = match std::fs::read_to_string(&batch_path) {
                Ok(text) => text,
                Err(error) => {
                    eprintln!("failed to read {batch_path}: {error}");
                    return ExitCode::from(2);
                }
            };
            let mut batch = match CommandBatch::parse(&batch_text) {
                Ok(batch) => batch,
                Err(error) => {
                    if json_mode {
                        println!("{}", serde_json::json!({"ok": false, "error": error}));
                    } else {
                        eprintln!("{error}");
                    }
                    return ExitCode::from(3);
                }
            };
            if dry_run {
                batch.dry_run = true;
            }
            match store.apply(&batch) {
                Ok(outcome) => {
                    if write && !batch.dry_run {
                        if let Err(error) =
                            std::fs::write(scene_path, store.scene().to_json_string_pretty())
                        {
                            eprintln!("failed to write {scene_path}: {error}");
                            return ExitCode::from(2);
                        }
                    }
                    print_outcome(&outcome, json_mode);
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    if json_mode {
                        println!("{}", serde_json::json!({"ok": false, "error": error}));
                    } else {
                        eprintln!("{error}");
                    }
                    ExitCode::from(3)
                }
            }
        }
        "diff" => {
            let Some(a_path) = args.get(1).filter(|arg| !arg.starts_with("--")) else {
                return usage();
            };
            let Some(b_path) = args.get(2).filter(|arg| !arg.starts_with("--")) else {
                return usage();
            };
            let a = match read_scene(a_path) {
                Ok(scene) => scene,
                Err(code) => return code,
            };
            let b = match read_scene(b_path) {
                Ok(scene) => scene,
                Err(code) => return code,
            };
            let diff = a.diff(&b);
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&diff).unwrap());
            } else {
                println!(
                    "revision {} -> {}",
                    diff.revision_before, diff.revision_after
                );
                println!("settings changed: {}", diff.settings_changed);
                for (label, list) in [
                    ("added entities", &diff.added_entities),
                    ("removed entities", &diff.removed_entities),
                    ("changed entities", &diff.changed_entities),
                    ("added materials", &diff.added_materials),
                    ("removed materials", &diff.removed_materials),
                    ("changed materials", &diff.changed_materials),
                ] {
                    if !list.is_empty() {
                        println!("{label}: {}", list.join(", "));
                    }
                }
            }
            ExitCode::SUCCESS
        }
        "-h" | "--help" | "help" => usage(),
        other => {
            eprintln!("unknown command: {other}");
            usage()
        }
    }
}

fn print_outcome(outcome: &ApplyOutcome, json_mode: bool) {
    if json_mode {
        println!("{}", serde_json::to_string_pretty(outcome).unwrap());
    } else {
        println!(
            "{}: revision {}, {} ops, added entities [{}], changed entities [{}]",
            if outcome.dry_run { "dry-run outcome" } else { "applied" },
            outcome.revision,
            outcome.applied_ops,
            outcome.changed.added_entities.join(", "),
            outcome.changed.changed_entities.join(", "),
        );
        if let Some(preview) = &outcome.preview {
            // Human-readable dry run: keep the preview compact.
            println!(
                "preview: {} entities, {} materials",
                preview.entities.len(),
                preview.materials.len()
            );
        }
    }
}
