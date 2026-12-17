//! GPU-backed smoke test for the baked runtime-preview sequence.
//!
//! A working wgpu adapter (no window needed) is required, so this test is
//! `#[ignore]`d in the default `cargo test` run. Run it explicitly:
//!
//! ```text
//! cargo test -p nx_bevy_render --test sequence_gpu -- --ignored --nocapture
//! ```
//!
//! It renders `demos/scenes/orbit-showcase.json` twice into a scratch directory
//! under `engine/out/runtime_preview_test/` (one sequence, one static frame)
//! and checks: 16 frames at 640x360, strict 3-digit names, stale `frame-*.png`
//! cleanup, frame 000 ≈ the static render of the authored scene, and frames
//! 0/4/8/15 differ from each other.

use std::path::{Path, PathBuf};

use nx_bevy_render::{render_scene_sequence, render_scene_to_png};
use nx_scene::Scene;

fn engine_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn orbit_showcase() -> Scene {
    let path = engine_root().join("demos/scenes/orbit-showcase.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    Scene::from_json_str(&text).expect("orbit-showcase demo validates")
}

/// Reads width/height straight from the PNG IHDR chunk (no image dependency).
fn png_dimensions(path: &Path) -> (u32, u32) {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    assert!(
        bytes.len() > 24,
        "{} is too short to be a PNG",
        path.display()
    );
    assert_eq!(
        &bytes[..8],
        b"\x89PNG\r\n\x1a\n",
        "{} has a PNG signature",
        path.display()
    );
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    (width, height)
}

fn pixel_diff(left: &Path, right: &Path) -> nx_image_diff::ImageDiff {
    // Same default threshold as the nx_image_diff CLI (8 per channel).
    nx_image_diff::diff_png_files(left, right, 8, None).unwrap_or_else(|e| {
        panic!(
            "diff {} vs {} failed: {e:?}",
            left.display(),
            right.display()
        )
    })
}

#[test]
#[ignore = "requires a GPU / wgpu adapter; run manually with --ignored --nocapture"]
fn orbit_showcase_sequence_is_complete_moving_and_matches_static_at_frame_zero() {
    let engine_root = engine_root();
    let out_dir = engine_root.join("out/runtime_preview_test");
    std::fs::create_dir_all(&out_dir).unwrap();

    // Seed stale frame files from a "previous longer run" plus an unrelated
    // file that the sequence cleanup must leave alone.
    std::fs::write(out_dir.join("frame-099.png"), b"stale").unwrap();
    std::fs::write(out_dir.join("keep.txt"), b"unrelated").unwrap();

    let scene = orbit_showcase();
    let frames = render_scene_sequence(&scene, &out_dir).expect("sequence renders");

    assert_eq!(frames.len(), 16, "orbit-showcase: 8 fps x 2 s = 16 frames");
    assert_eq!(frames.len(), scene.preview_times().len());
    assert!(
        !out_dir.join("frame-099.png").exists(),
        "stale frame-099.png from an older run must be removed"
    );
    assert!(
        out_dir.join("keep.txt").exists(),
        "unrelated files in out_dir must be left alone"
    );

    for (index, frame) in frames.iter().enumerate() {
        let expected = format!("frame-{index:03}.png");
        assert_eq!(
            frame.file_name().and_then(|name| name.to_str()),
            Some(expected.as_str()),
            "frame paths are ordered with strict 3-digit names"
        );
        assert_eq!(
            png_dimensions(frame),
            (640, 360),
            "frame {index} has the scene dimensions"
        );
    }

    // frame-000.png must reproduce the static render of the authored scene.
    let static_png = out_dir.join("static_frame.png");
    let static_frames = render_scene_to_png(&scene, &static_png).expect("static render works");
    eprintln!("static render pumped {static_frames} frames");
    let zero_vs_static = pixel_diff(&frames[0], &static_png);
    eprintln!(
        "frame-000 vs static: changed_pixels={} changed_ratio={:.6} mean_abs_error={:.4} max_abs_error={}",
        zero_vs_static.changed_pixels,
        zero_vs_static.changed_ratio,
        zero_vs_static.mean_abs_error,
        zero_vs_static.max_abs_error
    );
    assert_eq!(
        zero_vs_static.changed_pixels, 0,
        "frame-000.png should match the static render of the authored scene (threshold 8): {zero_vs_static:?}"
    );

    // Sampled frames must differ (motion really happened, no frozen/duplicate frames).
    let samples = [0usize, 4, 8, 15];
    for pair in samples.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let diff = pixel_diff(&frames[a], &frames[b]);
        eprintln!(
            "frames {a} vs {b}: changed_pixels={} changed_ratio={:.4} mean_abs_error={:.3} max_abs_error={}",
            diff.changed_pixels, diff.changed_ratio, diff.mean_abs_error, diff.max_abs_error
        );
        assert!(
            diff.changed_pixels > 1_000 && diff.changed_ratio > 0.005,
            "frames {a} and {b} should differ visibly: {diff:?}"
        );
    }

    // Also compare the two ends explicitly (0 vs 15): an orbit of 180 degrees
    // can look similar, so accept any real pixel change rather than a ratio.
    let ends = pixel_diff(&frames[0], &frames[15]);
    eprintln!(
        "frames 0 vs 15: changed_pixels={} changed_ratio={:.4} mean_abs_error={:.3}",
        ends.changed_pixels, ends.changed_ratio, ends.mean_abs_error
    );
    assert!(
        ends.changed_pixels > 1_000,
        "frames 0 and 15 should differ: {ends:?}"
    );

    // No capture observers/entities may leak across samples: a second bake of
    // the same scene must reproduce the same frame count and frame 000.
    let frames_again = render_scene_sequence(&scene, &out_dir).expect("second bake renders");
    assert_eq!(frames_again.len(), 16);
    let repeat_diff = pixel_diff(&frames[0], &frames_again[0]);
    assert_eq!(
        repeat_diff.changed_pixels, 0,
        "frame-000.png should be reproducible across runs: {repeat_diff:?}"
    );
}
