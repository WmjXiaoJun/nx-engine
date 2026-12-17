//! Headless Bevy renderer for `nx` scenes.
//!
//! Two entry points:
//!
//! * [`render_scene_to_png`] — one static PNG of the authored scene (the P0
//!   render/verify slice).
//! * [`render_scene_sequence`] — bakes a runtime preview: one `frame-NNN.png`
//!   per [`nx_scene::Scene::preview_times`] sample, with every entity's
//!   transform taken from [`nx_scene::Scene::entity_transform_at`]. A single
//!   headless Bevy app renders the whole sequence (it is never rebuilt per
//!   frame).
//!
//! Both drive the app manually via [`SubApps`] so they can be embedded in
//! CLI/tooling without a window or winit event loop.
//!
//! The sequence path is a **baked preview, not a real-time viewport**: each
//! frame is a synchronous headless screenshot + PNG encode, so cost scales
//! linearly with the frame count. There is no physics, animation playback head,
//! input or gameplay — only the deterministic transform motion described by
//! `nx_scene` (`spin` / `orbit`).

use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::{
    app::SubApps,
    asset::RenderAssetUsages,
    camera::RenderTarget,
    core_pipeline::tonemapping::Tonemapping,
    image::Image,
    prelude::*,
    render::{
        render_resource::{PollType, TextureFormat},
        renderer::RenderDevice,
        view::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured},
        RenderPlugin,
    },
    window::{ExitCondition, WindowPlugin},
};
use nx_scene::{
    Entity as NxEntity, Light as NxLight, Material as NxMaterial, Primitive, Scene,
    Transform as NxTransform,
};

/// Number of frames pumped before the first screenshot to let asset upload,
/// pipeline compilation and lighting/shadows settle.
const WARMUP_FRAMES: u32 = 24;

/// Maximum time one static screenshot may take before [`render_scene_to_png`]
/// gives up.
const STATIC_SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(20);

/// Maximum time one sequence frame (pose → render → screenshot → PNG write)
/// may take before [`render_scene_sequence`] gives up. Debug builds on a busy
/// machine are slow, so this is deliberately generous.
const SEQUENCE_FRAME_TIMEOUT: Duration = Duration::from_secs(60);

/// Magic bytes at the start of every PNG file (used to reject partial/foreign
/// files before they are accepted as a captured frame).
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Resource)]
struct NxScene(Scene);

#[derive(Resource)]
struct NxRenderTarget(RenderTarget);

#[derive(Resource)]
struct NxBounds {
    width: u32,
    height: u32,
}

#[derive(Resource)]
struct NxCameraId(String);

/// A finished headless app ready to be pumped, plus the offscreen image target
/// every camera renders into and every screenshot reads back from.
struct HeadlessApp {
    sub_apps: SubApps,
    target_image: Handle<Image>,
}

/// Renders `scene` offscreen and writes a PNG to `out_path`.
///
/// Fails if the scene is invalid, has no active camera, or the screenshot does
/// not appear within the timeout. Returns the number of frames rendered.
///
/// This renders the **authored** scene exactly as written (motion is ignored);
/// it is unchanged by the runtime-preview feature. Use
/// [`render_scene_sequence`] for the baked preview.
pub fn render_scene_to_png(scene: &Scene, out_path: impl AsRef<Path>) -> Result<u32, String> {
    let (camera_id, width, height) = validate_scene_for_render(scene)?;
    let out_path: PathBuf = out_path.as_ref().to_path_buf();
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create output directory: {e}"))?;
        }
    }
    if out_path.exists() {
        std::fs::remove_file(&out_path).ok();
    }

    let HeadlessApp {
        mut sub_apps,
        target_image,
    } = build_headless_app(scene, width, height, camera_id, false);

    for _ in 0..WARMUP_FRAMES {
        pump(&mut sub_apps);
    }

    let path_string = out_path.to_string_lossy().to_string();
    sub_apps
        .main
        .world_mut()
        .spawn(Screenshot::image(target_image))
        .observe(save_to_disk(path_string));

    let deadline = Instant::now() + STATIC_SCREENSHOT_TIMEOUT;
    let mut extra_frames = 0u32;
    while !out_path.exists() && Instant::now() < deadline {
        pump(&mut sub_apps);
        extra_frames += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    if !out_path.exists() {
        return Err(format!(
            "screenshot was not written within {}s (waited {extra_frames} extra frames): {}",
            STATIC_SCREENSHOT_TIMEOUT.as_secs(),
            out_path.display()
        ));
    }
    Ok(WARMUP_FRAMES + extra_frames)
}

/// Bakes a runtime-preview frame sequence under `out_dir` using one headless
/// Bevy app.
///
/// For every sample time `t` of [`Scene::preview_times`] (in order, `t = k /
/// fps`) this writes `out_dir/frame-NNN.png` with `NNN` a zero-padded
/// three-digit index starting at `000`. The number of files equals
/// `preview_times().len()` (16 by default; at most 48) and each image has
/// `scene.settings.width × height` pixels. A scene without a `runtime` block or
/// `motion` still produces the default sample count; all frames then show the
/// authored static scene.
///
/// For each sample every rendered entity's Bevy `Transform` is replaced by
/// [`Scene::entity_transform_at`]`(id, t)` — matched through the entity id
/// stored in its `Name` component — including cameras, lights and meshes. At
/// `t = 0` the authored transform is evaluated unchanged, so `frame-000.png`
/// matches [`render_scene_to_png`] of the same scene.
///
/// # How it works
///
/// * One headless Bevy `App`/`SubApps` is built for the whole call (never one
///   app per frame), warmed up for [`WARMUP_FRAMES`] frames, and reused.
/// * The sequence app adds one small main-schedule system
///   (`keep_lights_in_extract_query`) that marks every light component as
///   changed each frame. That is a minimal workaround for a Bevy 0.20.1
///   retained-shadow-view bug which otherwise panics the render thread once
///   the camera moves while a point light is out of view; it does not change
///   light values or pixels and is not installed on the static path. See the
///   crate README for the reproduction and upgrade note.
/// * Per frame: transforms are written, one frame is pumped so transform
///   propagation and the camera render settle on the new pose, then a fresh
///   `Screenshot::image` observer captures the target. The call waits until
///   **that** observer has run and the PNG is on disk (or a per-frame timeout
///   of [`SEQUENCE_FRAME_TIMEOUT`] fires) before starting the next sample. A
///   frame therefore never contains a previous sample's image, and no two
///   captures are in flight at once.
/// * Old `frame-NNN.png` files from earlier runs are removed before rendering
///   (only strict three-digit frame names — unrelated files in `out_dir` are
///   left alone). The old frame file for a sample is also removed immediately
///   before its new capture. If any frame fails, frames written by this call
///   are deleted and `Err` is returned.
/// * `out_dir` is created when missing. Each frame is validated to be a
///   non-empty PNG before it is accepted.
///
/// # Limitations
///
/// This is a **baked preview**, not a real-time 60 fps viewport: every frame is
/// a synchronous headless screenshot plus PNG encode, so the cost scales with
/// the frame count (roughly a few hundred ms to a few seconds per frame in a
/// debug build). It is also not a game loop: there is no physics, animation
/// playback head, skinning, input or audio — only the deterministic spin /
/// orbit motion of `nx_scene`, sampled at `k / fps`. The scene JSON is never
/// modified; transforms are evaluated per sample.
pub fn render_scene_sequence(
    scene: &Scene,
    out_dir: impl AsRef<Path>,
) -> Result<Vec<PathBuf>, String> {
    let (camera_id, width, height) = validate_scene_for_render(scene)?;
    let out_dir: PathBuf = out_dir.as_ref().to_path_buf();
    std::fs::create_dir_all(&out_dir).map_err(|e| {
        format!(
            "failed to create output directory {}: {e}",
            out_dir.display()
        )
    })?;

    let times = scene.preview_times();
    let frame_paths = frame_paths_for(&out_dir, times.len());
    // Drop stale frames from earlier (possibly longer) runs first, so an
    // incomplete or failed bake can never be mistaken for a full sequence.
    remove_old_frames(&out_dir)?;

    let HeadlessApp {
        mut sub_apps,
        target_image,
    } = build_headless_app(scene, width, height, camera_id, true);
    for _ in 0..WARMUP_FRAMES {
        pump(&mut sub_apps);
    }

    let targets = named_transform_targets(scene, &mut sub_apps)?;

    let mut written: Vec<PathBuf> = Vec::with_capacity(frame_paths.len());
    for (index, (&time_s, path)) in times.iter().zip(frame_paths.iter()).enumerate() {
        if let Err(error) =
            capture_sequence_frame(scene, &mut sub_apps, &target_image, &targets, time_s, path)
        {
            // Do not leave a partial sequence behind that looks renderable.
            for frame in &written {
                let _ = std::fs::remove_file(frame);
            }
            let _ = std::fs::remove_file(path);
            return Err(format!(
                "failed to render frame {index} (t={time_s}s, {}): {error}",
                path.display()
            ));
        }
        written.push(path.clone());
    }
    Ok(written)
}

/// Validates the scene and resolves the active camera / output dimensions.
/// Error strings are kept identical to the original static-render messages.
fn validate_scene_for_render(scene: &Scene) -> Result<(String, u32, u32), String> {
    let errors = scene.validate();
    if !errors.is_empty() {
        let message = errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        return Err(format!("scene is invalid:\n{message}"));
    }
    let Some((camera_id, _)) = scene.active_camera() else {
        return Err(
            "scene has no active camera; add a camera entity or set settings.active_camera"
                .to_string(),
        );
    };
    Ok((
        camera_id.to_string(),
        scene.settings.width,
        scene.settings.height,
    ))
}

/// Builds the windowless Bevy app that renders `scene` into an offscreen
/// `Rgba8UnormSrgb` image target.
///
/// `keep_lights_in_extract` is only enabled for the multi-frame sequence app;
/// see [`keep_lights_in_extract_query`].
fn build_headless_app(
    scene: &Scene,
    width: u32,
    height: u32,
    camera_id: String,
    keep_lights_in_extract: bool,
) -> HeadlessApp {
    let window_plugin = WindowPlugin {
        primary_window: None,
        exit_condition: ExitCondition::DontExit,
        ..default()
    };
    let render_plugin = RenderPlugin {
        synchronous_pipeline_compilation: true,
        ..default()
    };

    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(window_plugin).set(render_plugin))
        .insert_resource(NxScene(scene.clone()))
        .insert_resource(NxBounds { width, height })
        .insert_resource(NxCameraId(camera_id))
        .add_systems(Startup, spawn_nx_scene);
    if keep_lights_in_extract {
        app.add_systems(Update, keep_lights_in_extract_query);
    }
    app.finish();
    app.cleanup();

    let mut sub_apps = std::mem::take(app.sub_apps_mut());

    // Offscreen render target managed by Bevy's asset system.
    let target_image: Handle<Image> = {
        let mut target =
            Image::new_target_texture(width, height, TextureFormat::Rgba8UnormSrgb, None);
        target.asset_usage = RenderAssetUsages::RENDER_WORLD;
        sub_apps
            .main
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .add(target)
    };
    sub_apps
        .main
        .world_mut()
        .insert_resource(NxRenderTarget(RenderTarget::Image(
            target_image.clone().into(),
        )));

    HeadlessApp {
        sub_apps,
        target_image,
    }
}

/// Maps each visible nx entity id (stored as the Bevy `Name`) to its spawned
/// Bevy entity, and verifies the mapping is complete.
fn named_transform_targets(
    scene: &Scene,
    sub_apps: &mut SubApps,
) -> Result<Vec<(Entity, String)>, String> {
    let expected: BTreeSet<&str> = scene
        .entities
        .iter()
        .filter(|(_, entity)| !entity.hidden)
        .map(|(id, _)| id.as_str())
        .collect();

    let world = sub_apps.main.world_mut();
    let mut query = world.query_filtered::<(Entity, &Name), With<Transform>>();
    let mut targets: Vec<(Entity, String)> = query
        .iter(world)
        .filter(|(_, name)| expected.contains(name.as_str()))
        .map(|(entity, name)| (entity, name.as_str().to_owned()))
        .collect();
    targets.sort_by(|a, b| a.1.cmp(&b.1));

    for id in &expected {
        if !targets.iter().any(|(_, name)| name == id) {
            return Err(format!(
                "internal error: visible entity `{id}` has no Bevy transform to animate"
            ));
        }
    }
    Ok(targets)
}

/// Marks every light component as changed, in the main schedule, on every
/// frame. See [`render_scene_sequence`] / the crate README for why the
/// sequence app needs this workaround.
///
/// Bevy 0.20.1's `bevy_pbr::extract_lights` is change-filtered: only lights
/// whose components changed this frame are re-extracted, and its cleanup pass
/// removes `RenderShadowMapVisibleEntities` from lights that were *not*
/// re-extracted. When the camera moves, the (retained) point-light shadow
/// views are still re-specialized, and `specialize_shadows` then panics with
/// `Failed to get point light visible entities: QueryDoesNotMatch(..)`,
/// killing the render thread so later screenshots never arrive. (Observed at
/// the third sample of `orbit-showcase` once the camera moved and the point
/// light was culled from the camera view.)
///
/// Marking the light components changed from a normal system keeps every light
/// in the extract query on every frame, so the shadow visible-entity lists are
/// never dropped from under the retained shadow views. The light *values* are
/// unchanged, so pixels are identical; only the re-extraction happens more
/// often. This is a renderer-side workaround for an engine bug — it does not
/// change `nx_scene` motion semantics, and the static single-image path (which
/// does not add this system) is untouched.
fn keep_lights_in_extract_query(
    mut point_lights: Query<&mut PointLight>,
    mut spot_lights: Query<&mut SpotLight>,
    mut directional_lights: Query<&mut DirectionalLight>,
) {
    for mut light in &mut point_lights {
        light.set_changed();
    }
    for mut light in &mut spot_lights {
        light.set_changed();
    }
    for mut light in &mut directional_lights {
        light.set_changed();
    }
}

/// Poses the entities at `time_s`, renders one frame, captures it to `path`
/// with a fresh screenshot observer, and waits for that capture to finish.
fn capture_sequence_frame(
    scene: &Scene,
    sub_apps: &mut SubApps,
    target_image: &Handle<Image>,
    targets: &[(Entity, String)],
    time_s: f32,
    path: &Path,
) -> Result<(), String> {
    // 1. Pose every rendered entity (cameras, lights and meshes alike) at the
    //    sample time. `t = 0` gives back the authored transform unchanged.
    {
        let world = sub_apps.main.world_mut();
        for (entity, id) in targets {
            let nx_transform = scene
                .entity_transform_at(id, time_s)
                .ok_or_else(|| format!("scene has no entity `{id}`"))?;
            let mut transform = world
                .get_mut::<Transform>(*entity)
                .ok_or_else(|| format!("Bevy entity for `{id}` has no Transform component"))?;
            *transform = bevy_transform_from(&nx_transform);
        }
    }

    // 2. Pump one frame so transform propagation and the camera render pick up
    //    the new pose before the screenshot request is extracted.
    pump(sub_apps);

    // 3. Fresh observer per frame. Never leave a previous file around that the
    //    wait loop could mistake for this capture.
    if path.exists() {
        std::fs::remove_file(path)
            .map_err(|e| format!("failed to remove stale frame file {}: {e}", path.display()))?;
    }
    let written = Arc::new(AtomicBool::new(false));
    let written_by_observer = Arc::clone(&written);
    let mut save = save_to_disk(path.to_string_lossy().to_string());
    let screenshot_entity = sub_apps
        .main
        .world_mut()
        .spawn(Screenshot::image(target_image.clone()))
        .observe(move |captured: On<ScreenshotCaptured>| {
            save(captured);
            written_by_observer.store(true, Ordering::SeqCst);
        })
        .id();

    let deadline = Instant::now() + SEQUENCE_FRAME_TIMEOUT;
    loop {
        if written.load(Ordering::SeqCst) {
            break;
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "screenshot was not written within {}s: {}",
                SEQUENCE_FRAME_TIMEOUT.as_secs(),
                path.display()
            ));
        }
        pump(sub_apps);
        // A screenshot entity that disappears without its observer running was
        // dropped by the screenshot extract (e.g. unknown/duplicate target);
        // fail fast instead of waiting for the timeout.
        if !written.load(Ordering::SeqCst)
            && sub_apps
                .main
                .world()
                .get::<Screenshot>(screenshot_entity)
                .is_none()
        {
            return Err(format!(
                "screenshot entity was removed before its capture was written: {}",
                path.display()
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    validate_png_file(path)
}

/// `frame-000.png`, `frame-001.png`, … for `frame_count` samples.
fn frame_paths_for(out_dir: &Path, frame_count: usize) -> Vec<PathBuf> {
    (0..frame_count)
        .map(|index| out_dir.join(format!("frame-{index:03}.png")))
        .collect()
}

/// True only for the strict `frame-NNN.png` names this module owns (exactly
/// three ASCII digits). Anything else in `out_dir` is never touched.
fn is_frame_file_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("frame-") else {
        return false;
    };
    let Some(digits) = rest.strip_suffix(".png") else {
        return false;
    };
    digits.len() == 3 && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Removes old `frame-NNN.png` files directly inside `dir`, leaving other
/// files/subdirectories untouched. Returns the number of files removed.
fn remove_old_frames(dir: &Path) -> Result<usize, String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("failed to read output directory {}: {e}", dir.display()))?;
    let mut removed = 0usize;
    for entry in entries {
        let entry =
            entry.map_err(|e| format!("failed to read an entry in {}: {e}", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_frame_file_name(name) {
            continue;
        }
        let file_type = entry.file_type().map_err(|e| {
            format!(
                "failed to inspect {} while cleaning old frames: {e}",
                entry.path().display()
            )
        })?;
        if !file_type.is_file() {
            continue;
        }
        std::fs::remove_file(entry.path()).map_err(|e| {
            format!(
                "failed to remove old frame file {}: {e}",
                entry.path().display()
            )
        })?;
        removed += 1;
    }
    Ok(removed)
}

/// Checks that a captured frame is a non-empty file starting with the PNG
/// signature (guards against a silently failed or truncated write).
fn validate_png_file(path: &Path) -> Result<(), String> {
    let metadata = std::fs::metadata(path).map_err(|e| {
        format!(
            "screenshot observer finished but {} is missing: {e}",
            path.display()
        )
    })?;
    if !metadata.is_file() || metadata.len() < PNG_SIGNATURE.len() as u64 {
        return Err(format!(
            "screenshot file {} is empty or not a regular file",
            path.display()
        ));
    }
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("failed to open screenshot {}: {e}", path.display()))?;
    let mut signature = [0u8; 8];
    file.read_exact(&mut signature)
        .map_err(|e| format!("failed to read screenshot {}: {e}", path.display()))?;
    if &signature != PNG_SIGNATURE {
        return Err(format!(
            "screenshot file {} is not a PNG (bad signature)",
            path.display()
        ));
    }
    Ok(())
}

fn pump(sub_apps: &mut SubApps) {
    sub_apps.update();
    let poll = sub_apps
        .main
        .world()
        .get_resource::<RenderDevice>()
        .map(|device| {
            device.wgpu_device().poll(PollType::Wait {
                submission_index: None,
                timeout: None,
            })
        });
    if let Some(result) = poll {
        let _ = result;
    }
}

fn spawn_nx_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    scene: Res<NxScene>,
    bounds: Res<NxBounds>,
    camera_id: Res<NxCameraId>,
    target: Option<Res<NxRenderTarget>>,
) {
    let Some(target) = target else {
        error!("NxRenderTarget resource is missing; cannot render scene");
        return;
    };
    let scene = &scene.0;
    let clear = scene.settings.clear_color;
    commands.insert_resource(ClearColor(Color::srgb(clear[0], clear[1], clear[2])));
    commands.insert_resource(GlobalAmbientLight {
        color: Color::WHITE,
        brightness: 120.0,
        ..default()
    });

    let mut material_handles: HashMap<String, Handle<StandardMaterial>> = HashMap::new();
    for (id, material) in &scene.materials {
        material_handles.insert(id.clone(), materials.add(nx_material_to_standard(material)));
    }
    let default_material = materials.add(Color::WHITE);

    // Unit-sized primitives; entity transforms scale them.
    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let sphere = meshes.add(Sphere::new(0.5).mesh().uv(32, 18));
    let plane = meshes.add(Cuboid::new(1.0, 0.02, 1.0));

    for (id, nx_entity) in &scene.entities {
        if nx_entity.hidden {
            continue;
        }
        let transform = nx_transform(nx_entity);
        let mut entity_commands = commands.spawn((Name::new(id.clone()), transform));

        if let Some(mesh) = &nx_entity.mesh {
            let mesh_handle = match mesh.primitive {
                Primitive::Cube => cube.clone(),
                Primitive::Sphere => sphere.clone(),
                Primitive::Plane => plane.clone(),
            };
            let material = material_handles
                .get(&mesh.material)
                .cloned()
                .unwrap_or_else(|| default_material.clone());
            entity_commands.insert((Mesh3d(mesh_handle), MeshMaterial3d(material)));
        }

        if let Some(light) = &nx_entity.light {
            match light {
                NxLight::Directional { color, intensity } => {
                    entity_commands.insert(DirectionalLight {
                        color: Color::srgb(color[0], color[1], color[2]),
                        illuminance: *intensity,
                        shadow_maps_enabled: true,
                        ..default()
                    });
                }
                NxLight::Point {
                    color,
                    intensity,
                    range,
                } => {
                    entity_commands.insert(PointLight {
                        color: Color::srgb(color[0], color[1], color[2]),
                        intensity: *intensity,
                        range: range.unwrap_or(20.0),
                        shadow_maps_enabled: true,
                        ..default()
                    });
                }
            }
        }

        if let Some(camera) = &nx_entity.camera {
            if id == &camera_id.0 {
                let aspect = camera
                    .aspect
                    .unwrap_or(bounds.width as f32 / bounds.height.max(1) as f32);
                entity_commands.insert((
                    Camera3d::default(),
                    target.0.clone(),
                    Tonemapping::Linear,
                    Projection::Perspective(PerspectiveProjection {
                        fov: camera.fov_deg.to_radians(),
                        near: camera.near,
                        far: camera.far,
                        aspect_ratio: aspect,
                        ..default()
                    }),
                ));
            }
        }
    }
}

fn nx_transform(entity: &NxEntity) -> Transform {
    bevy_transform_from(&entity.transform)
}

/// Converts an authored / evaluated nx transform (translation, YXZ Euler
/// degrees, scale) into a Bevy `Transform`. Shared by the static path, the
/// scene spawner and the per-sample sequence pose writes so all three use the
/// exact same rotation convention.
fn bevy_transform_from(transform: &NxTransform) -> Transform {
    let [rx, ry, rz] = transform.rotation_euler_deg;
    // Documented convention: Euler angles in degrees, YXZ order.
    let rotation = Quat::from_euler(
        EulerRot::YXZ,
        ry.to_radians(),
        rx.to_radians(),
        rz.to_radians(),
    );
    Transform {
        translation: Vec3::from_array(transform.translation),
        rotation,
        scale: Vec3::from_array(transform.scale),
    }
}

fn nx_material_to_standard(material: &NxMaterial) -> StandardMaterial {
    let [r, g, b, a] = material.base_color;
    StandardMaterial {
        base_color: Color::srgba(r, g, b, a),
        metallic: material.metallic,
        perceptual_roughness: material.roughness.max(0.04),
        emissive: LinearRgba::rgb(
            material.emissive[0],
            material.emissive[1],
            material.emissive[2],
        ),
        ..default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_scene() -> Scene {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/scenes/orbit-showcase.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        Scene::from_json_str(&text).expect("orbit-showcase demo validates")
    }

    #[test]
    fn frame_names_are_three_digits_and_match_preview_times() {
        let scene = demo_scene();
        let times = scene.preview_times();
        assert_eq!(times.len(), 16, "orbit-showcase is an 8 fps / 2 s preview");

        let paths = frame_paths_for(Path::new("out/runtime_preview_check"), times.len());
        assert_eq!(paths.len(), times.len());
        assert_eq!(
            paths[0],
            PathBuf::from("out/runtime_preview_check/frame-000.png")
        );
        assert_eq!(
            paths[15],
            PathBuf::from("out/runtime_preview_check/frame-015.png")
        );
        for (index, path) in paths.iter().enumerate() {
            let name = path.file_name().and_then(|name| name.to_str()).unwrap();
            assert_eq!(name, format!("frame-{index:03}.png"));
            assert!(is_frame_file_name(name));
        }
    }

    #[test]
    fn frame_file_name_filter_is_strict() {
        for name in ["frame-000.png", "frame-015.png", "frame-999.png"] {
            assert!(is_frame_file_name(name), "{name} should be a frame file");
        }
        for name in [
            "frame-0.png",
            "frame-0000.png",
            "frame-abc.png",
            "frame-00a.png",
            "frame-000.PNG",
            "frame-000.png.bak",
            "xframe-000.png",
            "other.png",
            "frame-000.png.tmp",
        ] {
            assert!(!is_frame_file_name(name), "{name} is not a frame file");
        }
    }

    #[test]
    fn old_frames_are_removed_but_unrelated_files_are_kept() {
        let unique = format!(
            "nx_bevy_render_old_frames_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        // Keep scratch data under engine/out (same writable area the renderer
        // writes to); `std::env::temp_dir()` is not reliably writable here.
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/test_tmp");
        let dir = scratch.join(unique);
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        for name in [
            "frame-000.png",
            "frame-015.png",
            "frame-999.png",
            "keep.png",
            "notes.txt",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        std::fs::write(dir.join("nested").join("frame-001.png"), b"nested").unwrap();

        let removed = remove_old_frames(&dir).expect("cleanup succeeds");
        assert_eq!(removed, 3);
        for name in ["frame-000.png", "frame-015.png", "frame-999.png"] {
            assert!(!dir.join(name).exists(), "{name} should have been removed");
        }
        for name in ["keep.png", "notes.txt", "nested/frame-001.png"] {
            assert!(dir.join(name).exists(), "{name} must be left alone");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sequence_pose_at_zero_equals_authored_transform() {
        let scene = demo_scene();
        for (id, entity) in &scene.entities {
            let at_zero = scene.entity_transform_at(id, 0.0).expect("known entity");
            assert_eq!(at_zero, entity.transform, "{id} at t=0 is authored");
            // The sequence bridge and the spawner must agree at t = 0.
            assert_eq!(bevy_transform_from(&at_zero), nx_transform(entity));
        }

        // A later sample must actually move at least one entity, otherwise the
        // sequence would just repeat frame 0.
        let moved = scene.entities.keys().any(|id| {
            let later = scene.entity_transform_at(id, 0.5).expect("known entity");
            bevy_transform_from(&later) != nx_transform(&scene.entities[id])
        });
        assert!(moved, "orbit-showcase has motion after t = 0");
    }
}
