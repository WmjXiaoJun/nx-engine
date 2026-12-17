//! Render/diff/artifact helpers for the Studio server.
//!
//! Rendering runs in a child process (`nx-studio-server --render-only <scene>
//! <png>`) because creating more than one Bevy `App` in one process is unsafe
//! (global renderer state) — the same approach as `nx_demo`. The child inherits
//! the environment except `DEEPSEEK_API_KEY`, which it never needs.
//!
//! Artifact invariants maintained by [`crate::state::StudioState`]:
//! * `after.png` — render of the current scene at the current revision;
//! * `before.png` — after an apply: the previous scene (the old `after.png`);
//!   after startup/undo: the current scene (same as `after.png`, no pending
//!   change);
//! * `diff.png` — `nx_image_diff` highlight of `before.png` vs `after.png`
//!   (all-dim when both are the current scene);
//! * `scene_after.json` — the current scene at the current revision.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nx_image_diff::ImageDiff;
use nx_scene::Scene;

use crate::config::DIFF_THRESHOLD;

/// Upper bound for one runtime-preview frame-sequence render (child process,
/// one Bevy app, up to 48 frames). On timeout the child is killed and the
/// preview request fails with `E_RUNTIME_RENDER` (scene state is unchanged).
pub const SEQUENCE_RENDER_TIMEOUT_SECONDS: u64 = 180;

/// Renders `scene_path` to `png_path` by re-executing this binary with the
/// hidden `--render-only` mode. On success the PNG exists and is non-empty.
pub fn render_via_subprocess(scene_path: &Path, png_path: &Path) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("cannot locate the current executable for the render helper: {error}"))?;
    if let Some(parent) = png_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("failed to create `{}`: {error}", parent.display()))?;
        }
    }
    let output = Command::new(&exe)
        .arg("--render-only")
        .arg(scene_path)
        .arg(png_path)
        // The render child never talks to the LLM; keep the key out of its env.
        .env_remove("DEEPSEEK_API_KEY")
        .output()
        .map_err(|error| format!("failed to spawn render helper `{}`: {error}", exe.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        if file_exists_nonempty(png_path) {
            return Ok(());
        }
        return Err(format!(
            "render helper reported success but `{}` was not created (stdout: `{}`)",
            png_path.display(),
            tail(&stdout, 300).trim()
        ));
    }
    Err(format!(
        "render helper exited with {} for `{}`: {}",
        output.status,
        scene_path.display(),
        tail(&stderr, 700).trim()
    ))
}

/// Renders the runtime-preview frame sequence for `scene` into `out_dir` by
/// re-executing this binary with the hidden `--render-sequence-only` mode.
///
/// The child calls `nx_bevy_render::render_scene_sequence` (one Bevy `App`,
/// `frame-000.png`, `frame-001.png`, …). This helper:
/// * writes the scene to `scene_tmp` (removed again afterwards);
/// * removes `DEEPSEEK_API_KEY` from the child environment;
/// * drains stdout/stderr on worker threads and enforces a wall-clock timeout
///   ([`SEQUENCE_RENDER_TIMEOUT_SECONDS`]) — the child is killed on timeout;
/// * returns a concise error (stderr tail capped) on non-success; on success
///   the caller still verifies that every expected frame file exists.
///
/// The caller is responsible for clearing old `frame-*.png` files before the
/// spawn (see [`clear_preview_frames`]).
pub fn render_sequence_via_subprocess(scene: &Scene, scene_tmp: &Path, out_dir: &Path) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("cannot locate the current executable for the sequence render helper: {error}"))?;
    std::fs::create_dir_all(out_dir)
        .map_err(|error| format!("failed to create preview directory `{}`: {error}", out_dir.display()))?;
    write_scene_json(scene, scene_tmp)?;

    let result = (|| -> Result<(), String> {
        let mut child = Command::new(&exe)
            .arg("--render-sequence-only")
            .arg(scene_tmp)
            .arg(out_dir)
            // The render child never talks to the LLM; keep the key out of its env.
            .env_remove("DEEPSEEK_API_KEY")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("failed to spawn sequence render helper `{}`: {error}", exe.display()))?;

        // Drain both pipes concurrently so the child can never block on a full
        // pipe buffer while we poll for exit/timeout.
        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let stdout_handle = thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = stdout_pipe {
                let _ = pipe.read_to_string(&mut text);
            }
            text
        });
        let stderr_handle = thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = stderr_pipe {
                let _ = pipe.read_to_string(&mut text);
            }
            text
        });

        let started = Instant::now();
        let timeout = Duration::from_secs(SEQUENCE_RENDER_TIMEOUT_SECONDS);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {
                    if started.elapsed() >= timeout {
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("failed to wait for sequence render helper: {error}"));
                }
            }
        };
        let _stdout = stdout_handle.join().unwrap_or_default();
        let stderr = stderr_handle.join().unwrap_or_default();
        match status {
            None => Err(format!(
                "序列帧渲染超时（{} s，已终止子进程）；stderr: {}",
                SEQUENCE_RENDER_TIMEOUT_SECONDS,
                tail(&stderr, 400).trim()
            )),
            Some(status) if status.success() => Ok(()),
            Some(status) => Err(format!(
                "序列帧渲染子进程退出 {}（{} s）：{}",
                status,
                round_seconds(started.elapsed()),
                tail(&stderr, 700).trim()
            )),
        }
    })();

    // Always remove the temporary scene JSON (also on spawn/timeout errors).
    let _ = std::fs::remove_file(scene_tmp);
    result
}

fn round_seconds(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 10.0).round() / 10.0
}

/// Removes `frame-*.png` (and any other regular files) from the preview
/// directory, creating nothing. Best-effort: a missing directory is fine and
/// individual removal errors are ignored (frame serving additionally checks
/// the in-memory preview validity).
pub fn clear_preview_frames(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Writes a validated scene as canonical pretty JSON.
pub fn write_scene_json(scene: &Scene, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("failed to create `{}`: {error}", parent.display()))?;
        }
    }
    std::fs::write(path, scene.to_json_string_pretty())
        .map_err(|error| format!("failed to write `{}`: {error}", path.display()))
}

/// Copies `from` to `to` (overwriting), creating the destination directory.
pub fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("failed to create `{}`: {error}", parent.display()))?;
        }
    }
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|error| format!("failed to copy `{}` -> `{}`: {error}", from.display(), to.display()))
}

/// Compares two PNGs with `nx_image_diff` (threshold [`DIFF_THRESHOLD`]),
/// optionally writing a highlight image.
pub fn diff_png_files(left: &Path, right: &Path, diff_out: Option<&Path>) -> Result<ImageDiff, String> {
    nx_image_diff::diff_png_files(left, right, DIFF_THRESHOLD, diff_out).map_err(|error| error.to_string())
}

/// Whether `path` exists as a non-empty regular file.
pub fn file_exists_nonempty(path: &Path) -> bool {
    std::fs::metadata(path).map(|meta| meta.is_file() && meta.len() > 0).unwrap_or(false)
}

/// Keeps at most the last `max_chars` characters of a (possibly multi-line)
/// process output, for compact error messages.
pub fn tail(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    text.chars().skip(count - max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Scratch directory under the allowed `out/studio/` area (the system temp
    /// dir can be locked down on Windows).
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = crate::config::engine_root()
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
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn write_scene_json_roundtrips_through_scene_parser() {
        let scene = Scene::from_json_str(include_str!("../../../examples/nx/minimal_scene.json"))
            .expect("minimal scene");
        let dir = temp_dir("scene");
        let path = dir.join("nested").join("scene.json");
        write_scene_json(&scene, &path).expect("write scene");
        let written = std::fs::read_to_string(&path).expect("read scene");
        let parsed = Scene::from_json_str(&written).expect("roundtrip parses");
        assert_eq!(parsed, scene);
        assert!(written.contains("\"hero_cube\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_and_nonempty_helpers_work() {
        let dir = temp_dir("copy");
        let source = dir.join("a.txt");
        let target = dir.join("nested").join("b.txt");
        std::fs::write(&source, b"hello").expect("write source");
        assert!(file_exists_nonempty(&source));
        assert!(!file_exists_nonempty(&dir.join("missing.txt")));
        copy_file(&source, &target).expect("copy");
        assert_eq!(std::fs::read(&target).expect("read target"), b"hello");
        std::fs::write(&source, b"").expect("write empty");
        assert!(!file_exists_nonempty(&source));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tail_keeps_the_end_of_output() {
        assert_eq!(tail("short", 10), "short");
        assert_eq!(tail("abcdefgh", 3), "fgh");
        assert_eq!(tail("暖光暖光暖光", 3), "光暖光");
        assert_eq!(tail("", 5), "");
    }
}
