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
//!
//! It also renders `demos/scenes/pattern-gallery.json` (P2-2: new primitives,
//! procedural patterns, unlit) to `out/visual_check/pattern-gallery-gpu-test.png`
//! and checks 960x540 plus non-black / non-solid / multi-colour pixel stats.

use std::path::{Path, PathBuf};

use nx_bevy_render::{render_scene_sequence, render_scene_to_png};
use nx_scene::{RuntimeSettings, Scene};

fn engine_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn orbit_showcase() -> Scene {
    let path = engine_root().join("demos/scenes/orbit-showcase.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    Scene::from_json_str(&text).expect("orbit-showcase demo validates")
}

fn pattern_gallery() -> Scene {
    let path = engine_root().join("demos/scenes/pattern-gallery.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    Scene::from_json_str(&text).expect("pattern-gallery demo validates")
}

fn digital_twin_showcase() -> Scene {
    let path = engine_root().join("demos/scenes/digital-twin-showcase.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    Scene::from_json_str(&text).expect("digital-twin-showcase demo validates")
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

/// P2-2: the pattern gallery must actually render content (not black / not a
/// solid colour) with the new primitives, patterned materials and the unlit
/// neon sign. Exact pixels are device dependent; the assertions use robust
/// whole-image statistics.
#[test]
#[ignore = "requires a GPU / wgpu adapter; run manually with --ignored --nocapture"]
fn pattern_gallery_renders_new_primitives_patterns_and_unlit() {
    let out_dir = engine_root().join("out/visual_check");
    std::fs::create_dir_all(&out_dir).unwrap();
    let out = out_dir.join("pattern-gallery-gpu-test.png");

    let scene = pattern_gallery();
    let frames = render_scene_to_png(&scene, &out).expect("pattern-gallery renders");
    eprintln!(
        "pattern-gallery static render pumped {frames} frames -> {}",
        out.display()
    );
    assert!(
        frames >= 25,
        "24 warm-up frames plus at least one screenshot pump, got {frames}"
    );
    assert_eq!(png_dimensions(&out), (960, 540), "scene output size");

    let image = image::open(&out).expect("rendered PNG decodes").to_rgb8();
    assert_eq!(image.dimensions(), (960, 540));

    let total = image.pixels().count() as u64;
    let mut unique = std::collections::HashSet::new();
    let mut counts = std::collections::HashMap::new();
    let mut brightness_sum = 0u64;
    let mut colourful = 0u64;
    for pixel in image.pixels() {
        let [r, g, b] = pixel.0;
        unique.insert([r, g, b]);
        *counts.entry([r, g, b]).or_insert(0u64) += 1;
        brightness_sum += r as u64 + g as u64 + b as u64;
        if r.max(g).max(b).saturating_sub(r.min(g).min(b)) >= 60 {
            colourful += 1;
        }
    }
    let mean_brightness = brightness_sum as f64 / (total as f64 * 3.0);
    let dominant_share = counts.values().copied().max().unwrap_or(0) as f64 / total as f64;
    let colourful_share = colourful as f64 / total as f64;
    eprintln!(
        "pattern-gallery: 960x540, unique_colours={} mean_brightness={mean_brightness:.2} \
         dominant_colour_share={dominant_share:.3} colourful_share={colourful_share:.3}",
        unique.len()
    );

    assert!(
        unique.len() > 200,
        "pattern gallery should have many colours, got {}",
        unique.len()
    );
    assert!(
        mean_brightness > 10.0,
        "pattern gallery should not be all black (mean brightness {mean_brightness:.2})"
    );
    assert!(
        (0.2..0.8).contains(&dominant_share),
        "pattern gallery should be neither solid nor mostly empty background \
         (dominant colour share {dominant_share:.3})"
    );
    assert!(
        colourful_share > 0.015,
        "patterned / unlit objects should contribute saturated colours \
         (colourful share {colourful_share:.3})"
    );
}

/// P2-2: the digital-twin showcase must render its imported GLB through the
/// real renderer, and removing the model must visibly change the screenshot.
#[test]
#[ignore = "requires a GPU / wgpu adapter; run manually with --ignored --nocapture"]
fn digital_twin_showcase_renders_imported_glb_model() {
    let out_dir = engine_root().join("out/visual_check");
    std::fs::create_dir_all(&out_dir).unwrap();
    let out = out_dir.join("digital-twin-gpu-test.png");
    let without_model_out = out_dir.join("digital-twin-gpu-test-without-model.png");

    let scene = digital_twin_showcase();
    let frames = render_scene_to_png(&scene, &out).expect("digital-twin showcase renders");
    eprintln!(
        "digital-twin static render pumped {frames} frames -> {}",
        out.display()
    );
    assert!(frames >= 25);
    assert_eq!(png_dimensions(&out), (960, 540));

    let image = image::open(&out).expect("digital-twin PNG decodes").to_rgb8();
    let total = image.pixels().count() as u64;
    let mut unique = std::collections::HashSet::new();
    let mut counts = std::collections::HashMap::new();
    let mut brightness_sum = 0u64;
    let mut colourful = 0u64;
    for pixel in image.pixels() {
        let [r, g, b] = pixel.0;
        unique.insert([r, g, b]);
        *counts.entry([r, g, b]).or_insert(0u64) += 1;
        brightness_sum += r as u64 + g as u64 + b as u64;
        if r.max(g).max(b).saturating_sub(r.min(g).min(b)) >= 60 {
            colourful += 1;
        }
    }
    let mean_brightness = brightness_sum as f64 / (total as f64 * 3.0);
    let dominant_share = counts.values().copied().max().unwrap_or(0) as f64 / total as f64;
    let colourful_share = colourful as f64 / total as f64;
    eprintln!(
        "digital-twin: 960x540, unique_colours={} mean_brightness={mean_brightness:.2} \
         dominant_colour_share={dominant_share:.3} colourful_share={colourful_share:.3}",
        unique.len()
    );
    assert!(unique.len() > 200, "scene should have many colours");
    assert!(mean_brightness > 8.0, "scene should not be black");
    assert!(
        dominant_share < 0.8,
        "scene should not be mostly one flat background colour \
         (dominant share {dominant_share:.3})"
    );
    assert!(colourful_share > 0.01, "the twin station should add colour");

    // Removing only the imported model must change a large portion of pixels.
    let mut without_model = scene.clone();
    without_model
        .entities
        .get_mut("pump_station")
        .expect("pump_station entity")
        .model = None;
    render_scene_to_png(&without_model, &without_model_out)
        .expect("digital-twin scene without its model still renders");
    let diff = pixel_diff(&out, &without_model_out);
    eprintln!(
        "digital-twin without imported GLB: changed_pixels={} ratio={:.4} MAE={:.2}",
        diff.changed_pixels, diff.changed_ratio, diff.mean_abs_error
    );
    assert!(
        diff.changed_pixels > 2_000,
        "the imported GLB must visibly contribute to the render: {diff:?}"
    );
}

/// P2-2 telemetry (RFC-0012): the runtime sequence must sample telemetry
/// bindings per frame. A 2-frame bake (fps 1 x 1 s -> t=0 and t=1.0) is rendered
/// with bindings and again with the same motion but no bindings; the t=1.0
/// difference isolates the telemetry-driven material state. Frame 0 matches
/// the authored static scene because binding `from` values equal the authored
/// material fields.
#[test]
#[ignore = "requires a GPU / wgpu adapter; run manually with --ignored --nocapture"]
fn digital_twin_telemetry_bindings_change_preview_frames() {
    let out_dir = engine_root().join("out/telemetry_gpu_check");
    let baseline_dir = engine_root().join("out/telemetry_gpu_check_without");
    let static_png = engine_root().join("out/visual_check/digital-twin-telemetry-static.png");
    let scene = digital_twin_showcase();
    assert!(scene.has_telemetry(), "demo carries telemetry channels/bindings");
    assert_eq!(scene.telemetry.len(), 2);
    assert_eq!(scene.bindings.len(), 3);

    // 1 fps x 1 s clamps to at least 2 samples: t = 0.0 and t = 1.0 (the
    // bearing-temperature peak). Motion is identical in both bakes.
    let mut short = scene.clone();
    short.runtime = Some(RuntimeSettings {
        fps: 1,
        duration_s: 1.0,
        looping: true,
    });
    assert_eq!(short.preview_times(), vec![0.0, 1.0]);

    render_scene_to_png(&short, &static_png).expect("telemetry demo static render");
    let frames = render_scene_sequence(&short, &out_dir).expect("telemetry demo sequence renders");
    assert_eq!(frames.len(), 2);

    let zero_diff = pixel_diff(&frames[0], &static_png);
    eprintln!(
        "telemetry frame 0 vs static: changed_pixels={} MAE={:.3}",
        zero_diff.changed_pixels, zero_diff.mean_abs_error
    );
    assert_eq!(
        zero_diff.changed_pixels, 0,
        "frame 0 must match the authored static scene when binding.from == authored values: {zero_diff:?}"
    );

    // Same t=1.0 and same motion, but without bindings. Only telemetry-driven
    // material states differ between these two images.
    let mut no_bindings = short.clone();
    no_bindings.bindings.clear();
    let baseline = render_scene_sequence(&no_bindings, &baseline_dir)
        .expect("telemetry demo sequence without bindings renders");
    assert_eq!(baseline.len(), 2);
    let telemetry_diff = pixel_diff(&frames[1], &baseline[1]);
    eprintln!(
        "telemetry t=1.0 with vs without bindings: changed_pixels={} ratio={:.4} MAE={:.2}",
        telemetry_diff.changed_pixels,
        telemetry_diff.changed_ratio,
        telemetry_diff.mean_abs_error
    );
    assert!(
        telemetry_diff.changed_pixels > 500,
        "telemetry bindings must visibly change material colours at t=1.0: {telemetry_diff:?}"
    );
}
