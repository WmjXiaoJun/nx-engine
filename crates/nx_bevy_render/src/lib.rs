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
//! P2-2 presentation features live here too: the `cylinder`, `cone`, `torus`
//! and `capsule` primitives are built in-engine with UVs; `Material.pattern`
//! becomes an in-memory procedural texture (checker / stripes / grid / dots —
//! see [`pattern_rgba`]); and `Material.unlit` maps to
//! `StandardMaterial::unlit`. Existing cube / sphere / plane geometry and
//! plain material output are unchanged.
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
    anti_alias::fxaa::Fxaa,
    app::SubApps,
    asset::RenderAssetUsages,
    camera::{Hdr, RenderTarget},
    core_pipeline::tonemapping::Tonemapping,
    image::{Image, ImageSampler},
    light::{EnvironmentMapLight, FogVolume, VolumetricFog, VolumetricLight},
    pbr::{
        DefaultOpaqueRendererMethod, ScreenSpaceAmbientOcclusion, ScreenSpaceReflections,
    },
    post_process::{
        bloom::Bloom,
        dof::{DepthOfField, DepthOfFieldMode},
        effect_stack::{ChromaticAberration, Vignette},
    },
    prelude::*,
    render::{
        mesh::{Indices, PrimitiveTopology, UvChannel},
        render_resource::{Extent3d, PollType, TextureDimension, TextureFormat},
        renderer::RenderDevice,
        view::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured},
        RenderPlugin,
    },
    window::{ExitCondition, WindowPlugin},
};
use nx_scene::{
    AlphaModeSetting, Entity as NxEntity, Light as NxLight, Material as NxMaterial, Pattern,
    PatternKind, Primitive, Scene, TelemetryTarget, Transform as NxTransform,
};

mod hud_overlay;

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

/// Handles for every scene material, inserted by the startup spawner so the
/// sequence loop can apply telemetry bindings to `Assets<StandardMaterial>`
/// before each frame.
#[derive(Resource, Clone)]
struct NxMaterialHandles(HashMap<String, Handle<StandardMaterial>>);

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
    hud_overlay::apply_telemetry_text_overlays(scene, 0.0, &out_path)?;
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
    let material_handles = sub_apps
        .main
        .world()
        .resource::<NxMaterialHandles>()
        .0
        .clone();

    let mut written: Vec<PathBuf> = Vec::with_capacity(frame_paths.len());
    for (index, (&time_s, path)) in times.iter().zip(frame_paths.iter()).enumerate() {
        if let Err(error) = capture_sequence_frame(
            scene,
            &mut sub_apps,
            &target_image,
            &targets,
            &material_handles,
            time_s,
            path,
        ) {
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
    validate_model_assets(scene)?;
    validate_material_textures(scene)?;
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
    if scene.settings.cinematic {
        // Deferred rendering is required for screen-space reflections. The
        // resource has to be inserted before PbrPlugin's init_resource so the
        // default opaque method from `OpaqueRendererMethod::Auto` is deferred.
        app.insert_resource(DefaultOpaqueRendererMethod::deferred());
    }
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

struct GltfAsset {
    document: gltf::Document,
    buffers: Vec<gltf::buffer::Data>,
    images: Vec<gltf::image::Data>,
}

struct LoadedGltfPrimitive {
    transform: Transform,
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

/// Resolves an `assets/...` scene path relative to the process cwd (the CLI /
/// Studio contract). During `cargo test -p nx_bevy_render` the cwd is the crate
/// directory, so also accept the workspace root as a development-only fallback.
fn resolve_asset_path(path: &str) -> PathBuf {
    let direct = PathBuf::from(path);
    if direct.is_file() {
        direct
    } else {
        let workspace_relative = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path);
        if workspace_relative.is_file() {
            workspace_relative
        } else {
            direct
        }
    }
}

/// Opens a glTF/GLB asset, imports its buffer views (external `.bin` files for
/// `.gltf`, the embedded BIN chunk for `.glb`), decodes referenced images and
/// requires a renderable scene.
fn load_gltf_asset(path: &str) -> Result<GltfAsset, String> {
    let resolved = resolve_asset_path(path);
    let gltf::Gltf { document, blob } =
        gltf::Gltf::open(&resolved).map_err(|error| error.to_string())?;
    let buffers = gltf::import_buffers(&document, resolved.parent(), blob)
        .map_err(|error| error.to_string())?;
    let images = gltf::import_images(&document, resolved.parent(), &buffers)
        .map_err(|error| format!("failed to decode glTF images: {error}"))?;
    if document
        .default_scene()
        .or_else(|| document.scenes().next())
        .is_none()
    {
        return Err("glTF document has no scene".to_string());
    }
    Ok(GltfAsset {
        document,
        buffers,
        images,
    })
}

/// Preflight before the headless app is built: any missing or malformed model
/// is a render error with the owning nx entity and asset path. Path *syntax* is
/// already validated by `nx_scene`; file existence/parse is a renderer concern.
fn validate_model_assets(scene: &Scene) -> Result<(), String> {
    let mut checked = BTreeSet::new();
    for (id, entity) in &scene.entities {
        if entity.hidden {
            continue;
        }
        let Some(model) = &entity.model else {
            continue;
        };
        if !checked.insert(model.path.as_str()) {
            continue;
        }
        load_gltf_asset(&model.path).map_err(|error| {
            format!(
                "entity `{id}` failed to load model asset `{}`: {error}",
                model.path
            )
        })?;
    }
    Ok(())
}

fn material_texture_slots(material: &NxMaterial) -> [(&'static str, Option<&str>); 5] {
    [
        ("base_color_texture", material.base_color_texture.as_deref()),
        (
            "metallic_roughness_texture",
            material.metallic_roughness_texture.as_deref(),
        ),
        ("normal_texture", material.normal_texture.as_deref()),
        ("occlusion_texture", material.occlusion_texture.as_deref()),
        ("emissive_texture", material.emissive_texture.as_deref()),
    ]
}

/// Preflight standalone scene-material textures: missing/corrupt image files are
/// render errors naming the material, field and path (path syntax is checked by
/// `nx_scene`). Mirrors the glTF model preflight.
fn validate_material_textures(scene: &Scene) -> Result<(), String> {
    for (id, material) in &scene.materials {
        for (field, path) in material_texture_slots(material) {
            let Some(path) = path else {
                continue;
            };
            let resolved = resolve_asset_path(path);
            image::open(&resolved).map_err(|error| {
                format!("material `{id}` failed to load {field} `{path}`: {error}")
            })?;
        }
    }
    Ok(())
}

/// Decodes a standalone scene texture into a Bevy `Image` (sRGB for base-colour /
/// emissive maps, linear for the data maps). Preflight has already verified the
/// file; on an unexpected race/error the texture is skipped and a factor-only
/// material remains.
fn load_scene_texture(path: &str, srgb: bool, images: &mut Assets<Image>) -> Option<Handle<Image>> {
    let resolved = resolve_asset_path(path);
    let decoded = match image::open(&resolved) {
        Ok(image) => image.to_rgba8(),
        Err(error) => {
            error!("failed to decode scene texture `{path}`: {error}");
            return None;
        }
    };
    let (width, height) = decoded.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let mut image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        decoded.into_raw(),
        if srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        },
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::linear();
    Some(images.add(image))
}

/// Converts decoded glTF image data (common 8-bit and 16-bit channel formats)
/// into an RGBA8 buffer. Float image formats are not supported by this simple
/// adapter; callers skip the texture and keep the factor values.
fn gltf_rgba8_pixels(data: &gltf::image::Data) -> Option<Vec<u8>> {
    use gltf::image::Format;
    let count = (data.width as usize).checked_mul(data.height as usize)?;
    if count == 0 || data.width == 0 || data.height == 0 {
        return None;
    }
    let pixels = &data.pixels;
    let channels = match data.format {
        Format::R8 | Format::R16 => 1,
        Format::R8G8 | Format::R16G16 => 2,
        Format::R8G8B8 | Format::R16G16B16 | Format::R32G32B32FLOAT => 3,
        Format::R8G8B8A8 | Format::R16G16B16A16 | Format::R32G32B32A32FLOAT => 4,
    };
    let bytes_per_channel = match data.format {
        Format::R8 | Format::R8G8 | Format::R8G8B8 | Format::R8G8B8A8 => 1,
        Format::R16
        | Format::R16G16
        | Format::R16G16B16
        | Format::R16G16B16A16 => 2,
        Format::R32G32B32FLOAT | Format::R32G32B32A32FLOAT => 4,
    };
    if pixels.len() < count * channels * bytes_per_channel {
        return None;
    }
    let mut out = Vec::with_capacity(count * 4);
    for index in 0..count {
        let base = index * channels * bytes_per_channel;
        let sample = |channel: usize| -> u8 {
            match data.format {
                Format::R8 | Format::R8G8 | Format::R8G8B8 | Format::R8G8B8A8 => {
                    pixels[base + channel]
                }
                // Little-endian 16-bit: the high byte is the 8-bit approximation.
                Format::R16
                | Format::R16G16
                | Format::R16G16B16
                | Format::R16G16B16A16 => pixels[base + channel * 2 + 1],
                _ => 0,
            }
        };
        if matches!(
            data.format,
            Format::R32G32B32FLOAT | Format::R32G32B32A32FLOAT
        ) {
            return None;
        }
        let r = sample(0);
        let g = if channels >= 2 { sample(1) } else { r };
        let b = if channels >= 3 { sample(2) } else { r };
        let a = if channels == 4 { sample(3) } else { 255 };
        out.extend_from_slice(&[r, g, b, a]);
    }
    Some(out)
}

fn gltf_image_to_bevy(data: &gltf::image::Data, srgb: bool) -> Option<Image> {
    if data.width == 0 || data.height == 0 {
        return None;
    }
    let pixels = gltf_rgba8_pixels(data)?;
    let mut image = Image::new(
        Extent3d {
            width: data.width,
            height: data.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        if srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        },
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::linear();
    Some(image)
}

fn gltf_texture_handle(
    image_index: usize,
    srgb: bool,
    image_data: &[gltf::image::Data],
    images: &mut Assets<Image>,
    cache: &mut HashMap<(usize, bool), Handle<Image>>,
) -> Option<Handle<Image>> {
    if let Some(handle) = cache.get(&(image_index, srgb)) {
        return Some(handle.clone());
    }
    let image = gltf_image_to_bevy(image_data.get(image_index)?, srgb)?;
    let handle = images.add(image);
    cache.insert((image_index, srgb), handle.clone());
    Some(handle)
}

fn gltf_uv_channel(tex_coord: u32) -> UvChannel {
    if tex_coord == 1 {
        UvChannel::Uv1
    } else {
        UvChannel::Uv0
    }
}

/// Converts a glTF PBR material (factors plus base-colour / metallic-roughness /
/// normal / occlusion / emissive maps) into a Bevy `StandardMaterial`.
/// Required maps are decoded once and cached by `(image_index, srgb)`.
fn gltf_material_to_standard(
    material: &gltf::Material<'_>,
    image_data: &[gltf::image::Data],
    images: &mut Assets<Image>,
    texture_cache: &mut HashMap<(usize, bool), Handle<Image>>,
) -> StandardMaterial {
    let pbr = material.pbr_metallic_roughness();
    let [r, g, b, a] = pbr.base_color_factor();
    let [er, eg, eb] = material.emissive_factor();
    let mut standard = StandardMaterial {
        base_color: Color::linear_rgba(r, g, b, a),
        metallic: pbr.metallic_factor(),
        perceptual_roughness: pbr.roughness_factor().max(0.04),
        emissive: LinearRgba::rgb(er, eg, eb),
        unlit: material.unlit(),
        double_sided: material.double_sided(),
        ..default()
    };

    if let Some(info) = pbr.base_color_texture() {
        if let Some(handle) = gltf_texture_handle(
            info.texture().source().index(),
            true,
            image_data,
            images,
            texture_cache,
        ) {
            standard.base_color_texture = Some(handle);
            standard.base_color_channel = gltf_uv_channel(info.tex_coord());
        }
    }
    if let Some(info) = pbr.metallic_roughness_texture() {
        if let Some(handle) = gltf_texture_handle(
            info.texture().source().index(),
            false,
            image_data,
            images,
            texture_cache,
        ) {
            standard.metallic_roughness_texture = Some(handle);
            standard.metallic_roughness_channel = gltf_uv_channel(info.tex_coord());
        }
    }
    if let Some(info) = material.normal_texture() {
        if let Some(handle) = gltf_texture_handle(
            info.texture().source().index(),
            false,
            image_data,
            images,
            texture_cache,
        ) {
            standard.normal_map_texture = Some(handle);
            standard.normal_map_channel = gltf_uv_channel(info.tex_coord());
        }
    }
    if let Some(info) = material.occlusion_texture() {
        if let Some(handle) = gltf_texture_handle(
            info.texture().source().index(),
            false,
            image_data,
            images,
            texture_cache,
        ) {
            standard.occlusion_texture = Some(handle);
            standard.occlusion_channel = gltf_uv_channel(info.tex_coord());
        }
    }
    if let Some(info) = material.emissive_texture() {
        if let Some(handle) = gltf_texture_handle(
            info.texture().source().index(),
            true,
            image_data,
            images,
            texture_cache,
        ) {
            standard.emissive_texture = Some(handle);
            standard.emissive_channel = gltf_uv_channel(info.tex_coord());
        }
    }
    standard
}

/// Flattens a glTF node tree into renderable primitive children with world
/// transforms relative to the owning nx entity. This keeps the nx entity as the
/// single scene-level transform (and motion/animation parent) while preserving
/// node hierarchy transforms inside the asset.
#[allow(clippy::too_many_arguments)]
fn collect_gltf_node_primitives(
    node: gltf::Node<'_>,
    parent: Mat4,
    buffers: &[gltf::buffer::Data],
    image_data: &[gltf::image::Data],
    override_material: Option<&Handle<StandardMaterial>>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    texture_cache: &mut HashMap<(usize, bool), Handle<Image>>,
    out: &mut Vec<LoadedGltfPrimitive>,
) {
    let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    if let Some(mesh) = node.mesh() {
        for primitive in mesh.primitives() {
            if primitive.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = primitive.reader(|buffer| Some(buffers[buffer.index()].0.as_slice()));
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let positions: Vec<[f32; 3]> = positions.collect();
            let vertex_count = positions.len();
            if vertex_count < 3 {
                continue;
            }
            let normals = reader
                .read_normals()
                .map(|values| values.collect::<Vec<[f32; 3]>>());
            let uvs = reader
                .read_tex_coords(0)
                .map(|values| values.into_f32().collect::<Vec<[f32; 2]>>());
            let uvs1 = reader
                .read_tex_coords(1)
                .map(|values| values.into_f32().collect::<Vec<[f32; 2]>>());
            let tangents = reader
                .read_tangents()
                .map(|values| values.collect::<Vec<[f32; 4]>>());
            let indices = reader
                .read_indices()
                .map(|values| values.into_u32().collect::<Vec<u32>>());
            if indices.is_none() && vertex_count % 3 != 0 {
                continue;
            }

            let mut bevy_mesh =
                Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
            bevy_mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
            let has_normals = normals
                .as_ref()
                .is_some_and(|values| values.len() == vertex_count);
            let has_uvs = uvs
                .as_ref()
                .is_some_and(|values| values.len() == vertex_count);
            let has_tangents = tangents
                .as_ref()
                .is_some_and(|values| values.len() == vertex_count);
            if let Some(normals) = normals.filter(|values| values.len() == vertex_count) {
                bevy_mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
            }
            if let Some(uvs) = uvs.filter(|values| values.len() == vertex_count) {
                bevy_mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
            }
            if let Some(uvs1) = uvs1.filter(|values| values.len() == vertex_count) {
                bevy_mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uvs1);
            }
            if let Some(tangents) = tangents.filter(|values| values.len() == vertex_count) {
                bevy_mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
            }
            if let Some(indices) = indices {
                bevy_mesh.insert_indices(Indices::U32(indices));
            }
            if !has_normals {
                bevy_mesh.compute_normals();
            }
            // Normal maps need tangents. Many exported glTFs omit TANGENT:
            // generate them from normals + UV0 when the material uses a normal map.
            if primitive.material().normal_texture().is_some()
                && !has_tangents
                && has_normals
                && has_uvs
            {
                let _ = bevy_mesh.generate_tangents();
            }

            let material = match override_material {
                Some(handle) => handle.clone(),
                None => materials.add(gltf_material_to_standard(
                    &primitive.material(),
                    image_data,
                    images,
                    texture_cache,
                )),
            };
            out.push(LoadedGltfPrimitive {
                transform: Transform::from_matrix(world),
                mesh: meshes.add(bevy_mesh),
                material,
            });
        }
    }
    for child in node.children() {
        collect_gltf_node_primitives(
            child,
            world,
            buffers,
            image_data,
            override_material,
            meshes,
            materials,
            images,
            texture_cache,
            out,
        );
    }
}

/// Writes telemetry-bound material states for `time_s` into the scene material
/// assets. Bindings are ordered by binding id; later bindings on the same
/// material + property win. Only scene `materials.<id>` handles are targeted
/// (glTF-embedded materials are not bindable). Values were validated by
/// `nx_scene`, so invalid lengths are skipped defensively here.
fn apply_telemetry_material_updates(
    scene: &Scene,
    time_s: f32,
    material_handles: &HashMap<String, Handle<StandardMaterial>>,
    materials: &mut Assets<StandardMaterial>,
) {
    for (material_id, target, values) in scene.telemetry_material_updates_at(time_s) {
        let Some(handle) = material_handles.get(&material_id) else {
            continue;
        };
        let Some(mut material) = materials.get_mut(handle) else {
            continue;
        };
        match target {
            TelemetryTarget::MaterialBaseColor if values.len() >= 4 => {
                material.base_color = Color::srgba(values[0], values[1], values[2], values[3]);
            }
            TelemetryTarget::MaterialEmissive if values.len() >= 3 => {
                material.emissive = LinearRgba::rgb(values[0], values[1], values[2]);
            }
            TelemetryTarget::MaterialMetallic if !values.is_empty() => {
                material.metallic = values[0];
            }
            TelemetryTarget::MaterialRoughness if !values.is_empty() => {
                material.perceptual_roughness = values[0].max(0.04);
            }
            _ => {}
        }
    }
}

/// Poses the entities at `time_s`, renders one frame, captures it to `path`
/// with a fresh screenshot observer, and waits for that capture to finish.
fn capture_sequence_frame(
    scene: &Scene,
    sub_apps: &mut SubApps,
    target_image: &Handle<Image>,
    targets: &[(Entity, String)],
    material_handles: &HashMap<String, Handle<StandardMaterial>>,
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

    // 2. Apply telemetry-driven material states for this sample time (RFC-0012).
    //    Static renders never call this; scenes without bindings are untouched.
    {
        let mut material_assets = sub_apps
            .main
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>();
        apply_telemetry_material_updates(scene, time_s, material_handles, &mut material_assets);
    }

    // 3. Pump one frame so transform propagation and the camera render pick up
    //    the new pose before the screenshot request is extracted.
    pump(sub_apps);

    // 4. Fresh observer per frame. Never leave a previous file around that the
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

    validate_png_file(path)?;
    hud_overlay::apply_telemetry_text_overlays(scene, time_s, path)?;
    Ok(())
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
    mut images: ResMut<Assets<Image>>,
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
        material_handles.insert(
            id.clone(),
            materials.add(nx_material_to_bevy(material, &mut images)),
        );
    }
    commands.insert_resource(NxMaterialHandles(material_handles.clone()));
    let default_material = materials.add(Color::WHITE);
    let mut gltf_texture_cache: HashMap<(usize, bool), Handle<Image>> = HashMap::new();

    // Unit-sized primitives; entity transforms scale them. Cube / sphere /
    // plane are unchanged from P0/P1; the P2-2 primitives are normalized to
    // about 1 unit as documented on `nx_scene::Primitive` and all carry UVs so
    // procedural patterns map onto them.
    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let sphere = meshes.add(Sphere::new(0.5).mesh().uv(32, 18));
    let plane = meshes.add(Cuboid::new(1.0, 0.02, 1.0));
    // Upright cylinder: diameter 1, height 1 (the Bevy default).
    let cylinder = meshes.add(Cylinder::new(0.5, 1.0).mesh().resolution(32));
    // Upright cone: base diameter 1, height 1 (the Bevy default).
    let cone = meshes.add(Cone::new(0.5, 1.0).mesh().resolution(32));
    // Ring torus in the XZ plane: outer diameter 1, tube diameter 0.25.
    let torus = meshes.add(
        Torus::new(0.25, 0.5)
            .mesh()
            .minor_resolution(24)
            .major_resolution(48),
    );
    // Capsule along Y, 1 unit tall including the caps: 2 * 0.25 + 0.5 = 1.0.
    let capsule = meshes.add(
        Capsule3d::new(0.25, 0.5)
            .mesh()
            .longitudes(32)
            .latitudes(24),
    );
    // Normal maps on built-in primitives need tangents too. Generate them once
    // (best effort) when any scene material references a normal_texture.
    if scene
        .materials
        .values()
        .any(|material| material.normal_texture.is_some())
    {
        for handle in [&cube, &sphere, &plane, &cylinder, &cone, &torus, &capsule] {
            if let Some(mut mesh) = meshes.get_mut(handle) {
                if !mesh.contains_attribute(Mesh::ATTRIBUTE_TANGENT) {
                    let _ = mesh.generate_tangents();
                }
            }
        }
    }

    for (id, nx_entity) in &scene.entities {
        if nx_entity.hidden {
            continue;
        }
        let transform = nx_transform(nx_entity);
        let mut entity_commands = commands.spawn((
            Name::new(id.clone()),
            transform,
            GlobalTransform::default(),
            Visibility::default(),
            InheritedVisibility::default(),
            ViewVisibility::default(),
        ));

        if let Some(mesh) = &nx_entity.mesh {
            let mesh_handle = match mesh.primitive {
                Primitive::Cube => cube.clone(),
                Primitive::Sphere => sphere.clone(),
                Primitive::Plane => plane.clone(),
                Primitive::Cylinder => cylinder.clone(),
                Primitive::Cone => cone.clone(),
                Primitive::Torus => torus.clone(),
                Primitive::Capsule => capsule.clone(),
            };
            let material = material_handles
                .get(&mesh.material)
                .cloned()
                .unwrap_or_else(|| default_material.clone());
            entity_commands.insert((Mesh3d(mesh_handle), MeshMaterial3d(material)));
        }

        if let Some(model) = &nx_entity.model {
            let override_material = model
                .material
                .as_ref()
                .and_then(|material_id| material_handles.get(material_id))
                .cloned();
            match load_gltf_asset(&model.path) {
                Ok(asset) => {
                    if let Some(scene) = asset
                        .document
                        .default_scene()
                        .or_else(|| asset.document.scenes().next())
                    {
                        let mut children = Vec::new();
                        for node in scene.nodes() {
                            collect_gltf_node_primitives(
                                node,
                                Mat4::IDENTITY,
                                &asset.buffers,
                                &asset.images,
                                override_material.as_ref(),
                                &mut meshes,
                                &mut materials,
                                &mut images,
                                &mut gltf_texture_cache,
                                &mut children,
                            );
                        }
                        if !children.is_empty() {
                            entity_commands.with_children(|parent| {
                                for child in children {
                                    parent.spawn((
                                        Mesh3d(child.mesh),
                                        MeshMaterial3d(child.material),
                                        child.transform,
                                        GlobalTransform::default(),
                                    ));
                                }
                            });
                        }
                    }
                }
                Err(error) => {
                    error!(
                        "entity `{id}` failed to load model asset `{}`: {error}",
                        model.path
                    );
                }
            }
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
                    if scene.settings.cinematic {
                        // Only directional lights cast volumetric shafts; the
                        // hall key light gets a shadow map, so it can drive the
                        // volumetric froxel pass.
                        entity_commands.insert(VolumetricLight);
                    }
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
                let hdr_post = scene.settings.bloom || scene.settings.cinematic;
                let tonemapping = if hdr_post {
                    Tonemapping::TonyMcMapface
                } else {
                    Tonemapping::Linear
                };
                entity_commands.insert((
                    Camera3d::default(),
                    target.0.clone(),
                    tonemapping,
                    Projection::Perspective(PerspectiveProjection {
                        fov: camera.fov_deg.to_radians(),
                        near: camera.near,
                        far: camera.far,
                        aspect_ratio: aspect,
                        ..default()
                    }),
                ));
                if hdr_post {
                    // HDR + bloom is opt-in per scene (`settings.bloom: true`);
                    // old scenes keep the exact P0/P1 linear camera path.
                    entity_commands.insert((
                        Hdr,
                        Bloom {
                            intensity: 0.32,
                            low_frequency_boost: 0.72,
                            ..Bloom::NATURAL
                        },
                    ));
                }
                if scene.settings.cinematic {
                    // Opt-in cinematic stack (P2-4): deferred SSR, SSAO,
                    // procedural IBL and volumetric fog + FXAA. The environment
                    // map is generated in-engine (cool window-lit top, dark
                    // floor); no external HDRI asset is needed.
                    let environment = EnvironmentMapLight::hemispherical_gradient(
                        &mut images,
                        Color::srgb(0.42, 0.58, 0.95),
                        Color::srgb(0.11, 0.18, 0.32),
                        Color::srgb(0.018, 0.022, 0.032),
                    )
                    .with_intensity(1800.0);
                    entity_commands.insert((
                        // Deferred rendering requires MSAA off.
                        Msaa::Off,
                        Fxaa::default(),
                        ScreenSpaceAmbientOcclusion {
                            radius: 0.62,
                            constant_object_thickness: 0.36,
                            ..default()
                        },
                        ScreenSpaceReflections {
                            linear_steps: 64,
                            bisection_steps: 8,
                            thickness: 0.55,
                            linear_march_exponent: 1.5,
                            max_perceptual_roughness: 0.3..0.42,
                            ..default()
                        },
                        environment,
                        VolumetricFog {
                            ambient_color: Color::srgb(0.34, 0.46, 0.68),
                            ambient_intensity: 0.22,
                            step_count: 48,
                            jitter: 0.5,
                        },
                        DepthOfField {
                            mode: DepthOfFieldMode::Bokeh,
                            focal_distance: 12.5,
                            aperture_f_stops: 11.0,
                            max_circle_of_confusion_diameter: 12.0,
                            ..default()
                        },
                        ChromaticAberration {
                            intensity: 0.0007,
                            max_samples: 6,
                            ..default()
                        },
                        Vignette {
                            intensity: 0.32,
                            radius: 0.62,
                            smoothness: 6.0,
                            ..default()
                        },
                    ));
                }
            }
        }
    }

    if scene.settings.cinematic {
        // A hall-sized participating medium for volumetric light shafts. The
        // FogVolume is an ordinary ECS entity with a GlobalTransform; it does
        // not render a mesh and is not part of scene JSON.
        commands.spawn((
            Name::new("NxCinematicFogVolume"),
            Transform::from_xyz(0.0, 4.1, -1.0).with_scale(Vec3::new(24.5, 8.0, 23.0)),
            FogVolume {
                density_factor: 0.012,
                scattering: 0.34,
                absorption: 0.24,
                scattering_asymmetry: 0.62,
                light_tint: Color::srgb(0.55, 0.72, 1.0),
                light_intensity: 1.0,
                fog_color: Color::srgb(0.2, 0.3, 0.46),
                ..default()
            },
        ));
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

/// Side length, in pixels, of the procedural pattern textures generated for
/// `StandardMaterial::base_color_texture`.
///
/// 256 keeps even the maximum `pattern.scale` (64) at 4 px per cell; textures
/// are generated in memory as `Rgba8UnormSrgb` images (no external assets).
pub const PATTERN_TEXTURE_RESOLUTION: u32 = 256;

/// Minimum half-width (in pattern-cell units) of a grid line: 4 % of a cell on
/// each side, i.e. an ~8 % wide line. High scales widen it to at least ~1.4 px
/// so the lines stay visible.
const GRID_LINE_HALF_WIDTH: f32 = 0.04;

/// Radius of a dot, in pattern-cell units (0.3 → a disc 60 % as wide as a
/// cell).
const DOT_RADIUS: f32 = 0.30;

/// Generates the RGBA8 pixel data for a procedural [`Pattern`].
///
/// Returns `resolution * resolution * 4` bytes in row-major order, first row
/// at the top of the image (`v` near 0) and columns along `u`. Pixel `(x, y)`
/// is evaluated at the UV centre `((x + 0.5) / resolution,
/// (y + 0.5) / resolution)` in `0..1`. `pattern.scale` is the number of pattern
/// cells across each UV axis:
///
/// * [`PatternKind::Checker`] — alternating `color_a` / `color_b` squares; the
///   cell at `(u, v) ≈ (0, 0)` is `color_a`. (With an odd `scale`, a checker
///   has a parity seam on UV-wrapping surfaces such as cylinders and tori.)
/// * [`PatternKind::Stripes`] — vertical bands along U, `color_a` first,
///   constant along V.
/// * [`PatternKind::Grid`] — `color_a` field with thin `color_b` lines on the
///   cell boundaries of both axes; anti-aliased over the pixel footprint.
/// * [`PatternKind::Dots`] — `color_a` field with a `color_b` disc centred in
///   every cell; anti-aliased over the pixel footprint.
///
/// Components are written as 8-bit sRGB bytes (`round(clamp(c) * 255)`); alpha
/// is preserved (`color_a[3]` / `color_b[3]`, blended for anti-aliased
/// patterns). The material uses the texture as an `Rgba8UnormSrgb` base-colour
/// texture, matching `StandardMaterial::base_color`'s sRGB interpretation, and
/// Bevy multiplies it by `base_color`. Inputs are expected to have passed
/// [`nx_scene::Scene::validate`] (`0..=1` colours, `scale` 2..=64); this
/// function clamps defensively and treats `resolution == 0` as an empty image.
pub fn pattern_rgba(pattern: &Pattern, resolution: u32) -> Vec<u8> {
    if resolution == 0 {
        return Vec::new();
    }
    let res = resolution as f32;
    let scale = pattern.scale.max(1) as f32;
    let cells_per_pixel = scale / res;
    let mut pixels = Vec::with_capacity(resolution as usize * resolution as usize * 4);
    for y in 0..resolution {
        let v = (y as f32 + 0.5) / res;
        for x in 0..resolution {
            let u = (x as f32 + 0.5) / res;
            let color = match pattern.kind {
                PatternKind::Checker => {
                    let cell = (u * scale).floor() as i64 + (v * scale).floor() as i64;
                    if cell % 2 == 0 {
                        pattern.color_a
                    } else {
                        pattern.color_b
                    }
                }
                PatternKind::Stripes => {
                    if (u * scale).floor() as i64 % 2 == 0 {
                        pattern.color_a
                    } else {
                        pattern.color_b
                    }
                }
                PatternKind::Grid => {
                    let half_width = GRID_LINE_HALF_WIDTH.max(0.7 * cells_per_pixel);
                    let du = distance_to_cell_boundary(u * scale);
                    let dv = distance_to_cell_boundary(v * scale);
                    let coverage_u = line_coverage(du, half_width, cells_per_pixel);
                    let coverage_v = line_coverage(dv, half_width, cells_per_pixel);
                    blend_rgba(pattern.color_a, pattern.color_b, coverage_u.max(coverage_v))
                }
                PatternKind::Dots => {
                    let fu = (u * scale).fract() - 0.5;
                    let fv = (v * scale).fract() - 0.5;
                    let distance = (fu * fu + fv * fv).sqrt();
                    let coverage =
                        ((DOT_RADIUS - distance) / cells_per_pixel + 0.5).clamp(0.0, 1.0);
                    blend_rgba(pattern.color_a, pattern.color_b, coverage)
                }
            };
            pixels.extend_from_slice(&rgba8(color));
        }
    }
    pixels
}

/// Distance (in cell units) from fractional cell coordinate `coord` to the
/// nearest cell boundary (an integer).
fn distance_to_cell_boundary(coord: f32) -> f32 {
    (coord - coord.round()).abs()
}

/// Anti-aliased coverage of a line with half-width `half_width` (cell units) at
/// distance `distance` from its centre, with a one-pixel transition of `pixel`
/// cell units.
fn line_coverage(distance: f32, half_width: f32, pixel: f32) -> f32 {
    ((half_width + 0.5 * pixel - distance) / pixel).clamp(0.0, 1.0)
}

/// Linear blend of two RGBA colours (`t = 0` → `a`, `t = 1` → `b`).
fn blend_rgba(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    let mut out = [0.0; 4];
    for (index, channel) in out.iter_mut().enumerate() {
        *channel = a[index] + (b[index] - a[index]) * t;
    }
    out
}

/// Converts an RGBA colour in `0..=1` to 8-bit sRGB bytes.
fn rgba8(color: [f32; 4]) -> [u8; 4] {
    [
        (color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

/// Builds the in-memory `Image` asset for a pattern: `Rgba8UnormSrgb`,
/// [`PATTERN_TEXTURE_RESOLUTION`]² pixels, with a bilinear (`linear`) sampler.
///
/// Linear filtering keeps the anti-aliased grid/dot edges smooth when the
/// texture is magnified; the pattern is generated crisply enough at 256 px that
/// checker/stripe edges stay sharp. No mipmaps are generated (single mip
/// level) — a limitation for strongly minified checkerboards.
fn pattern_texture(pattern: &Pattern) -> Image {
    let resolution = PATTERN_TEXTURE_RESOLUTION;
    let data = pattern_rgba(pattern, resolution);
    let mut image = Image::new(
        Extent3d {
            width: resolution,
            height: resolution,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::linear();
    image
}

/// Converts an nx material to a Bevy `StandardMaterial` without any pattern
/// texture (pure mapping of colour / metallic / roughness / emissive / unlit).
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
        unlit: material.unlit,
        alpha_mode: match material.alpha_mode {
            Some(AlphaModeSetting::Blend) => AlphaMode::Blend,
            _ => AlphaMode::Opaque,
        },
        ..default()
    }
}

/// Builds the Bevy `StandardMaterial` for an nx material: optional standalone
/// scene image textures (RFC-0011) and/or the procedural `pattern` texture fill
/// `base_color_texture` (Bevy multiplies it by `base_color`); `unlit` maps
/// directly to `StandardMaterial::unlit`.
fn nx_material_to_bevy(material: &NxMaterial, images: &mut Assets<Image>) -> StandardMaterial {
    let mut standard = nx_material_to_standard(material);
    if let Some(path) = &material.base_color_texture {
        if let Some(handle) = load_scene_texture(path, true, images) {
            standard.base_color_texture = Some(handle);
        }
    } else if let Some(pattern) = &material.pattern {
        standard.base_color_texture = Some(images.add(pattern_texture(pattern)));
    }
    if let Some(path) = &material.metallic_roughness_texture {
        standard.metallic_roughness_texture = load_scene_texture(path, false, images);
    }
    if let Some(path) = &material.normal_texture {
        standard.normal_map_texture = load_scene_texture(path, false, images);
    }
    if let Some(path) = &material.occlusion_texture {
        standard.occlusion_texture = load_scene_texture(path, false, images);
    }
    if let Some(path) = &material.emissive_texture {
        standard.emissive_texture = load_scene_texture(path, true, images);
    }
    standard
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

    fn gallery_scene() -> Scene {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/scenes/pattern-gallery.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        Scene::from_json_str(&text).expect("pattern-gallery demo validates")
    }

    fn test_pattern(
        kind: PatternKind,
        color_a: [f32; 4],
        color_b: [f32; 4],
        scale: u32,
    ) -> Pattern {
        Pattern {
            kind,
            color_a,
            color_b,
            scale,
        }
    }

    /// RGBA of pixel `(x, y)` in row-major `pattern_rgba` output.
    fn pixel(data: &[u8], resolution: u32, x: u32, y: u32) -> [u8; 4] {
        let index = ((y * resolution + x) * 4) as usize;
        [
            data[index],
            data[index + 1],
            data[index + 2],
            data[index + 3],
        ]
    }

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    const RED8: [u8; 4] = [255, 0, 0, 255];
    const BLUE8: [u8; 4] = [0, 0, 255, 255];

    /// Number of pixels in `pattern_rgba` output that are exactly `expected`.
    fn count_rgba(data: &[u8], expected: [u8; 4]) -> usize {
        data.chunks_exact(4).filter(|p| **p == expected).count()
    }

    /// True when the texture has at least one pixel that is neither `a` nor `b`
    /// (i.e. an anti-aliased transition pixel).
    fn has_blended_pixels(data: &[u8], a: [u8; 4], b: [u8; 4]) -> bool {
        data.chunks_exact(4)
            .any(|p| p != a.as_slice() && p != b.as_slice())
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

    // ---- P2-2: procedural pattern texture (pure CPU, no GPU needed) ----

    #[test]
    fn pattern_rgba_writes_rgba8_pixels_and_preserves_alpha() {
        // Binary-exact components so the byte expectations are unambiguous.
        let color_a = [0.25, 0.5, 0.75, 0.5];
        let color_b = [1.0, 0.0, 0.25, 0.25];
        let pattern = test_pattern(PatternKind::Checker, color_a, color_b, 2);
        let resolution = 8;
        let data = pattern_rgba(&pattern, resolution);
        assert_eq!(
            data.len(),
            resolution as usize * resolution as usize * 4,
            "resolution^2 * 4 bytes"
        );

        let expected_a = [64, 128, 191, 128];
        let expected_b = [255, 0, 64, 64];
        let mut seen = std::collections::BTreeSet::new();
        for chunk in data.chunks_exact(4) {
            seen.insert(chunk.to_vec());
        }
        assert_eq!(
            seen.len(),
            2,
            "a 2-colour checker has exactly two RGBA values"
        );
        assert!(
            seen.contains(&expected_a.to_vec()),
            "color_a bytes incl. alpha"
        );
        assert!(
            seen.contains(&expected_b.to_vec()),
            "color_b bytes incl. alpha"
        );

        assert_eq!(pixel(&data, resolution, 0, 0), expected_a);
        assert_eq!(pixel(&data, resolution, 4, 0), expected_b);
        assert_eq!(pixel(&data, resolution, 0, 4), expected_b);
        assert_eq!(pixel(&data, resolution, 4, 4), expected_a);

        assert_eq!(pattern_rgba(&pattern, 0), Vec::<u8>::new());
        assert_eq!(pattern_rgba(&pattern, 1).len(), 4);
    }

    #[test]
    fn checker_alternates_per_cell_and_scale_changes_cell_size() {
        // 8 px resolution, scale 2 → 4 px cells.
        let pattern = test_pattern(PatternKind::Checker, RED, BLUE, 2);
        let resolution = 8;
        let data = pattern_rgba(&pattern, resolution);
        assert_eq!(pixel(&data, resolution, 0, 0), RED8);
        assert_eq!(pixel(&data, resolution, 3, 3), RED8);
        assert_eq!(pixel(&data, resolution, 4, 0), BLUE8);
        assert_eq!(pixel(&data, resolution, 0, 4), BLUE8);
        assert_eq!(pixel(&data, resolution, 4, 4), RED8);
        assert_eq!(pixel(&data, resolution, 7, 7), RED8);
        assert_eq!(
            count_rgba(&data, RED8),
            32,
            "half the pixels are color_a and half color_b"
        );

        // Doubling scale doubles the number of cells: pixel (2, 0) is still in
        // cell 0 at scale 2 but in cell 1 at scale 4.
        let coarse = pattern_rgba(&test_pattern(PatternKind::Checker, RED, BLUE, 2), 8);
        let fine = pattern_rgba(&test_pattern(PatternKind::Checker, RED, BLUE, 4), 8);
        assert_eq!(pixel(&coarse, 8, 2, 0), RED8);
        assert_eq!(pixel(&fine, 8, 2, 0), BLUE8);
        assert_eq!(pixel(&fine, 8, 4, 0), RED8);
    }

    #[test]
    fn stripes_are_vertical_bands_along_u() {
        let pattern = test_pattern(PatternKind::Stripes, RED, BLUE, 4);
        let resolution = 16; // 4 px wide bands
        let data = pattern_rgba(&pattern, resolution);
        for x in 0..resolution {
            let expected = if (x / 4) % 2 == 0 { RED8 } else { BLUE8 };
            for y in 0..resolution {
                assert_eq!(
                    pixel(&data, resolution, x, y),
                    expected,
                    "stripes are constant along v at x={x}, y={y}"
                );
            }
        }
        assert_eq!(pixel(&data, resolution, 0, 0), RED8);
        assert_eq!(pixel(&data, resolution, 4, 0), BLUE8);
        assert_eq!(pixel(&data, resolution, 8, 0), RED8);
        assert_eq!(pixel(&data, resolution, 12, 0), BLUE8);
        let row_bytes = resolution as usize * 4;
        assert_eq!(
            &data[..row_bytes],
            &data[(resolution as usize - 1) * row_bytes..]
        );

        // Scale changes the band width too.
        let coarse = pattern_rgba(&test_pattern(PatternKind::Stripes, RED, BLUE, 2), 8);
        let fine = pattern_rgba(&test_pattern(PatternKind::Stripes, RED, BLUE, 4), 8);
        assert_eq!(pixel(&coarse, 8, 2, 0), RED8);
        assert_eq!(pixel(&fine, 8, 2, 0), BLUE8);
    }

    #[test]
    fn grid_is_a_color_a_field_with_thin_antialiased_lines() {
        let pattern = test_pattern(PatternKind::Grid, RED, BLUE, 4);
        let resolution = PATTERN_TEXTURE_RESOLUTION; // 256 px → 64 px cells
        let data = pattern_rgba(&pattern, resolution);

        // Cell interior / centre is the color_a field.
        assert_eq!(pixel(&data, resolution, 32, 32), RED8);
        assert_eq!(pixel(&data, resolution, 92, 92), RED8);
        // Vertical lines at u = 0 and u = 1/4, horizontal lines at v = 0.
        assert_eq!(pixel(&data, resolution, 0, 32), BLUE8);
        assert_eq!(pixel(&data, resolution, 64, 32), BLUE8);
        assert_eq!(pixel(&data, resolution, 32, 0), BLUE8);

        let total = (resolution * resolution) as usize;
        let pure_blue = count_rgba(&data, BLUE8);
        let not_red = data.chunks_exact(4).filter(|p| **p != RED8).count();
        assert!(
            pure_blue > 100,
            "line pixels reach full color_b ({pure_blue})"
        );
        assert!(
            not_red * 100 > total * 3 && not_red * 100 < total * 35,
            "lines cover a thin, non-zero share of the texture ({not_red}/{total})"
        );
        assert!(
            has_blended_pixels(&data, RED8, BLUE8),
            "anti-aliased pixels exist between field and line"
        );
    }

    #[test]
    fn dots_are_centered_discs_and_scale_changes_period() {
        let pattern = test_pattern(PatternKind::Dots, RED, BLUE, 4);
        let resolution = PATTERN_TEXTURE_RESOLUTION; // 64 px cells
        let data = pattern_rgba(&pattern, resolution);

        // Disc centre → color_b; cell corner and edge midpoint → color_a.
        assert_eq!(pixel(&data, resolution, 32, 32), BLUE8);
        assert_eq!(pixel(&data, resolution, 16, 16), RED8);
        assert_eq!(pixel(&data, resolution, 32, 0), RED8);
        assert_eq!(pixel(&data, resolution, 96, 96), BLUE8);

        let total = (resolution * resolution) as usize;
        let pure_blue = count_rgba(&data, BLUE8);
        let pure_red = count_rgba(&data, RED8);
        let share = pure_blue as f64 / total as f64;
        assert!(
            (0.15..0.40).contains(&share),
            "dots cover about π * 0.3² ≈ 28 % of each cell (got {share:.3})"
        );
        assert!(pure_red > 0 && pure_blue > 0);
        assert!(
            has_blended_pixels(&data, RED8, BLUE8),
            "dots have anti-aliased edges"
        );

        // scale 8 halves the cell size: the old centre pixel (8, 8) is a disc
        // centre at scale 4 but a corner between dots at scale 8.
        let coarse = pattern_rgba(&test_pattern(PatternKind::Dots, RED, BLUE, 4), 64);
        let fine = pattern_rgba(&test_pattern(PatternKind::Dots, RED, BLUE, 8), 64);
        assert_eq!(pixel(&coarse, 64, 8, 8), BLUE8);
        assert_eq!(pixel(&fine, 64, 8, 8), RED8);
        assert_eq!(pixel(&fine, 64, 4, 4), BLUE8);
    }

    #[test]
    fn pattern_textures_are_srgb_rgba_and_materials_wire_pattern_and_unlit() {
        let scene = gallery_scene();

        // `unlit` maps straight through; old / plain materials keep no texture.
        let neon = nx_material_to_standard(&scene.materials["neon_sign"]);
        assert!(neon.unlit, "neon_sign is unlit");
        assert!(neon.base_color_texture.is_none());
        let chrome = nx_material_to_standard(&scene.materials["chrome"]);
        assert!(!chrome.unlit);
        assert!(chrome.base_color_texture.is_none());

        // A patterned material gets a generated image and a linear sampler.
        let stripes = &scene.materials["stripes_coral"];
        let mut images = Assets::<Image>::default();
        let material = nx_material_to_bevy(stripes, &mut images);
        assert!(!material.unlit);
        let handle = material
            .base_color_texture
            .expect("patterned material has a base_color_texture");
        let image = images.get(&handle).expect("pattern image is registered");
        assert_eq!(
            image.texture_descriptor.size.width,
            PATTERN_TEXTURE_RESOLUTION
        );
        assert_eq!(
            image.texture_descriptor.size.height,
            PATTERN_TEXTURE_RESOLUTION
        );
        assert_eq!(image.texture_descriptor.size.depth_or_array_layers, 1);
        assert_eq!(image.texture_descriptor.dimension, TextureDimension::D2);
        assert_eq!(
            image.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb
        );
        assert!(
            matches!(image.sampler, ImageSampler::Descriptor(_)),
            "pattern textures use an explicit (linear) sampler"
        );
        let data = image
            .data
            .as_ref()
            .expect("pattern image is CPU-initialised");
        assert_eq!(
            data.len(),
            (PATTERN_TEXTURE_RESOLUTION * PATTERN_TEXTURE_RESOLUTION * 4) as usize
        );

        // A plain material does not allocate any texture.
        let mut plain_images = Assets::<Image>::default();
        let plain = nx_material_to_bevy(&scene.materials["chrome"], &mut plain_images);
        assert!(plain.base_color_texture.is_none());
    }

    #[test]
    fn pattern_gallery_covers_new_primitives_patterns_and_unlit() {
        let scene = gallery_scene();
        assert!(scene.validate().is_empty());

        let primitives: Vec<Primitive> = scene
            .entities
            .values()
            .filter_map(|entity| entity.mesh.as_ref().map(|mesh| mesh.primitive))
            .collect();
        for expected in [
            Primitive::Cube,
            Primitive::Sphere,
            Primitive::Plane,
            Primitive::Cylinder,
            Primitive::Cone,
            Primitive::Torus,
            Primitive::Capsule,
        ] {
            assert!(
                primitives.contains(&expected),
                "pattern-gallery exercises {expected:?}"
            );
        }

        let patterned: Vec<(&String, &Pattern)> = scene
            .materials
            .iter()
            .filter_map(|(id, material)| material.pattern.as_ref().map(|pattern| (id, pattern)))
            .collect();
        assert_eq!(
            patterned.len(),
            5,
            "five patterned materials in the gallery"
        );
        for kind in [
            PatternKind::Checker,
            PatternKind::Stripes,
            PatternKind::Grid,
            PatternKind::Dots,
        ] {
            assert!(
                patterned.iter().any(|(_, pattern)| pattern.kind == kind),
                "gallery covers {kind:?}"
            );
        }
        assert!(scene.materials["neon_sign"].unlit);
        assert!(scene.materials["neon_sign"].pattern.is_some());
        assert!(scene.materials["chrome"].pattern.is_none());

        // Every patterned material yields a non-uniform texture (no solid colour).
        for (id, pattern) in &patterned {
            assert!((2..=64).contains(&pattern.scale), "{id}: scale in range");
            let pixels = pattern_rgba(pattern, 64);
            let mut unique = std::collections::BTreeSet::new();
            for chunk in pixels.chunks_exact(4) {
                unique.insert(chunk.to_vec());
            }
            assert!(unique.len() > 1, "pattern `{id}` is not a solid colour");
        }
    }

    // ---- P2-2 scene material image textures (RFC-0011, pure CPU) ----

    #[test]
    fn scene_material_textures_load_and_wire_all_five_pbr_slots() {
        let doc = serde_json::json!({
            "version": 1,
            "revision": 0,
            "materials": {
                "textured": {
                    "base_color": [1.0, 1.0, 1.0, 1.0],
                    "metallic": 1.0,
                    "roughness": 1.0,
                    "emissive": [1.0, 1.0, 1.0],
                    "base_color_texture": "assets/textures/nx/twin_deck_albedo.png",
                    "metallic_roughness_texture": "assets/textures/nx/twin_deck_mr.png",
                    "normal_texture": "assets/textures/nx/twin_deck_normal.png",
                    "occlusion_texture": "assets/textures/nx/twin_deck_ao.png",
                    "emissive_texture": "assets/textures/nx/twin_telemetry_screen.png"
                }
            },
            "entities": {
                "camera": {"camera": {"active": true}},
                "body": {"mesh": {"primitive": "cube", "material": "textured"}}
            }
        });
        let scene = Scene::from_json_str(&doc.to_string()).expect("textured material scene is valid");
        assert!(scene.validate().is_empty(), "{:?}", scene.validate());
        validate_material_textures(&scene).expect("all referenced texture files exist and decode");

        let mut images = Assets::<Image>::default();
        let material = nx_material_to_bevy(&scene.materials["textured"], &mut images);
        let base = material.base_color_texture.expect("baseColor wired");
        let mr = material.metallic_roughness_texture.expect("metallicRoughness wired");
        let normal = material.normal_map_texture.expect("normal wired");
        let occlusion = material.occlusion_texture.expect("occlusion wired");
        let emissive = material.emissive_texture.expect("emissive wired");
        let check = |handle: &Handle<Image>, width: u32, height: u32, srgb: bool| {
            let image = images.get(handle).expect("texture registered in Assets<Image>");
            assert_eq!(image.texture_descriptor.size.width, width);
            assert_eq!(image.texture_descriptor.size.height, height);
            assert_eq!(
                image.texture_descriptor.format,
                if srgb {
                    TextureFormat::Rgba8UnormSrgb
                } else {
                    TextureFormat::Rgba8Unorm
                }
            );
        };
        check(&base, 512, 288, true);
        check(&mr, 512, 288, false);
        check(&normal, 512, 288, false);
        check(&occlusion, 512, 288, false);
        check(&emissive, 128, 128, true);
        assert!(!material.unlit, "textured scene materials still use the regular PBR path");
    }

    #[test]
    fn missing_material_texture_is_reported_by_render_preflight_with_material_field_path() {
        let doc = serde_json::json!({
            "version": 1,
            "revision": 0,
            "materials": {
                "bad_texture": {
                    "base_color_texture": "assets/textures/nx/definitely_missing.png"
                }
            },
            "entities": {
                "camera": {"camera": {"active": true}}
            }
        });
        let scene = Scene::from_json_str(&doc.to_string()).expect("path syntax is valid");
        assert!(scene.validate().is_empty(), "{:?}", scene.validate());
        let error = validate_material_textures(&scene).expect_err("missing texture must fail preflight");
        assert!(error.contains("material `bad_texture`"), "{error}");
        assert!(error.contains("base_color_texture"), "{error}");
        assert!(error.contains("assets/textures/nx/definitely_missing.png"), "{error}");
    }

    // ---- P2-2 telemetry material bindings (RFC-0012, pure CPU) ----

    #[test]
    fn telemetry_bindings_apply_linear_and_step_values_to_standard_materials() {
        let doc = serde_json::json!({
            "version": 1,
            "revision": 0,
            "runtime": {"fps": 4, "duration_s": 2.0, "loop": true},
            "materials": {
                "pulse": {
                    "base_color": [0.1, 0.2, 0.3, 1.0],
                    "metallic": 0.2,
                    "roughness": 0.5,
                    "emissive": [0.0, 0.0, 0.0]
                },
                "state_mat": {
                    "base_color": [0.5, 0.5, 0.5, 1.0],
                    "metallic": 0.1,
                    "roughness": 0.5
                }
            },
            "telemetry": {
                "temp": {"samples": [{"t": 0.0, "v": 0.0}, {"t": 1.0, "v": 100.0}, {"t": 2.0, "v": 0.0}]},
                "state": {
                    "interpolation": "step",
                    "samples": [{"t": 0.0, "v": 0.0}, {"t": 1.0, "v": 1.0}, {"t": 2.0, "v": 0.0}]
                }
            },
            "bindings": {
                "a_base": {
                    "channel": "temp", "target": "material.base_color", "material": "pulse",
                    "input": [0.0, 100.0],
                    "from": [0.1, 0.2, 0.3, 1.0], "to": [1.0, 0.6, 0.5, 1.0]
                },
                "b_emissive": {
                    "channel": "temp", "target": "material.emissive", "material": "pulse",
                    "input": [0.0, 100.0], "from": [0.0, 0.0, 0.0], "to": [2.0, 0.5, 0.0]
                },
                "c_metallic": {
                    "channel": "temp", "target": "material.metallic", "material": "pulse",
                    "input": [0.0, 100.0], "from": [0.2], "to": [0.8]
                },
                "d_roughness": {
                    "channel": "temp", "target": "material.roughness", "material": "pulse",
                    "input": [0.0, 100.0], "from": [0.5], "to": [1.0]
                },
                "e_state": {
                    "channel": "state", "target": "material.metallic", "material": "state_mat",
                    "input": [0.0, 1.0], "from": [0.1], "to": [0.9]
                }
            },
            "entities": {"camera": {"camera": {"active": true}}}
        });
        let scene = Scene::from_json_str(&doc.to_string()).expect("telemetry scene is valid");
        assert!(scene.validate().is_empty(), "{:?}", scene.validate());
        assert!(scene.supports_runtime_preview());
        assert!(scene.has_telemetry());

        let mut images = Assets::<Image>::default();
        let mut material_assets = Assets::<StandardMaterial>::default();
        let pulse_handle = material_assets.add(nx_material_to_bevy(&scene.materials["pulse"], &mut images));
        let state_handle = material_assets.add(nx_material_to_bevy(&scene.materials["state_mat"], &mut images));
        let handles: HashMap<String, Handle<StandardMaterial>> = [
            ("pulse".to_string(), pulse_handle.clone()),
            ("state_mat".to_string(), state_handle.clone()),
        ]
        .into_iter()
        .collect();

        // Half-way up the linear ramp: all four pulse properties interpolate.
        apply_telemetry_material_updates(&scene, 0.5, &handles, &mut material_assets);
        let pulse = material_assets.get(&pulse_handle).unwrap();
        let base = pulse.base_color.to_srgba();
        assert!((base.red - 0.55).abs() < 1e-5, "{base:?}");
        assert!((base.green - 0.4).abs() < 1e-5, "{base:?}");
        assert!((base.blue - 0.4).abs() < 1e-5, "{base:?}");
        assert!((pulse.emissive.red - 1.0).abs() < 1e-5, "{:?}", pulse.emissive);
        assert!((pulse.emissive.green - 0.25).abs() < 1e-5);
        assert!((pulse.metallic - 0.5).abs() < 1e-5);
        assert!((pulse.perceptual_roughness - 0.75).abs() < 1e-5);
        let state = material_assets.get(&state_handle).unwrap();
        assert!((state.metallic - 0.1).abs() < 1e-5, "step holds the previous sample: {}", state.metallic);

        // Peak: pulse reaches its `to` endpoints; the step channel switches at 1.0.
        apply_telemetry_material_updates(&scene, 1.0, &handles, &mut material_assets);
        let pulse = material_assets.get(&pulse_handle).unwrap();
        assert_eq!(pulse.base_color.to_srgba().red.round(), 1.0);
        assert!((pulse.emissive.red - 2.0).abs() < 1e-5);
        assert!((pulse.metallic - 0.8).abs() < 1e-5);
        assert!((pulse.perceptual_roughness - 1.0).abs() < 1e-5);
        let state = material_assets.get(&state_handle).unwrap();
        assert!((state.metallic - 0.9).abs() < 1e-5, "step switches to the new sample: {}", state.metallic);

        // After the last sample both channels clamp to their final values.
        apply_telemetry_material_updates(&scene, 5.0, &handles, &mut material_assets);
        let pulse = material_assets.get(&pulse_handle).unwrap();
        assert!((pulse.metallic - 0.2).abs() < 1e-5);
        let state = material_assets.get(&state_handle).unwrap();
        assert!((state.metallic - 0.1).abs() < 1e-5);
    }

    // ---- P2-2 model assets: glTF / GLB loading (pure CPU, no GPU needed) ----

    #[test]
    fn gltf_model_assets_load_and_flatten_into_renderable_primitives() {
        // Both existing Bevy assets (external .gltf buffer and embedded .glb)
        // and the generated digital-twin GLB must load through the same path.
        for path in [
            "assets/models/cube/cube.gltf",
            "assets/models/GltfPrimitives/gltf_primitives.glb",
            "assets/models/nx/twin_pump_station.glb",
            "assets/models/FlightHelmetLowPoly/FlightHelmetLowPoly.gltf",
        ] {
            let asset =
                load_gltf_asset(path).unwrap_or_else(|error| panic!("{path} should load: {error}"));
            assert!(
                asset.document.default_scene().is_some(),
                "{path} has a default scene"
            );
            assert!(!asset.buffers.is_empty(), "{path} carries buffer data");
        }

        let scene = Scene::from_json_str(include_str!(
            "../../../demos/scenes/digital-twin-showcase.json"
        ))
        .expect("digital-twin-showcase validates");
        assert!(scene.validate().is_empty(), "{:?}", scene.validate());
        validate_model_assets(&scene).expect("twin model preflight succeeds");
        assert_eq!(
            scene.entities["pump_station"]
                .model
                .as_ref()
                .expect("pump_station has a model")
                .path,
            "assets/models/nx/twin_pump_station.glb"
        );

        let mut meshes = Assets::<Mesh>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut images = Assets::<Image>::default();
        let mut texture_cache = HashMap::new();
        let asset = load_gltf_asset("assets/models/nx/twin_pump_station.glb")
            .expect("generated twin GLB loads");
        let scene_node = asset.document.default_scene().expect("default scene");
        let mut primitives = Vec::new();
        for node in scene_node.nodes() {
            collect_gltf_node_primitives(
                node,
                Mat4::IDENTITY,
                &asset.buffers,
                &asset.images,
                None,
                &mut meshes,
                &mut materials,
                &mut images,
                &mut texture_cache,
                &mut primitives,
            );
        }
        assert_eq!(
            primitives.len(),
            22,
            "the twin GLB has 22 primitive-bearing nodes"
        );
        assert!(
            primitives
                .iter()
                .any(|p| p.transform.translation.length() > 0.5),
            "nested glTF node translations survive flattening"
        );
        assert!(
            primitives
                .iter()
                .any(|p| (p.transform.rotation * Vec3::Y).distance(Vec3::Y) > 0.1),
            "nested glTF rotations survive flattening"
        );

        // A scene material override must replace every imported primitive
        // material (the scene materials are built before the model children).
        let override_handle = materials.add(StandardMaterial::default());
        let mut override_meshes = Assets::<Mesh>::default();
        let mut override_materials = Assets::<StandardMaterial>::default();
        let mut override_images = Assets::<Image>::default();
        let mut override_texture_cache = HashMap::new();
        let mut overridden = Vec::new();
        for node in scene_node.nodes() {
            collect_gltf_node_primitives(
                node,
                Mat4::IDENTITY,
                &asset.buffers,
                &asset.images,
                Some(&override_handle),
                &mut override_meshes,
                &mut override_materials,
                &mut override_images,
                &mut override_texture_cache,
                &mut overridden,
            );
        }
        assert!(!overridden.is_empty());
        assert!(
            overridden
                .iter()
                .all(|p| p.material == override_handle),
            "override material applies to every primitive"
        );
    }

    #[test]
    fn gltf_textures_decode_and_wire_base_normal_orm_and_emissive_slots() {
        let asset = load_gltf_asset("assets/models/FlightHelmetLowPoly/FlightHelmetLowPoly.gltf")
            .expect("textured glTF loads");
        assert_eq!(asset.images.len(), 15, "all FlightHelmet images decode");
        let scene = asset.document.default_scene().expect("default scene");
        let mut meshes = Assets::<Mesh>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut images = Assets::<Image>::default();
        let mut texture_cache = HashMap::new();
        let mut primitives = Vec::new();
        for node in scene.nodes() {
            collect_gltf_node_primitives(
                node,
                Mat4::IDENTITY,
                &asset.buffers,
                &asset.images,
                None,
                &mut meshes,
                &mut materials,
                &mut images,
                &mut texture_cache,
                &mut primitives,
            );
        }
        let (mut base, mut normal, mut metallic_roughness, mut occlusion) = (0, 0, 0, 0);
        for primitive in &primitives {
            let material = materials
                .get(&primitive.material)
                .expect("material handle is registered");
            if let Some(handle) = &material.base_color_texture {
                base += 1;
                assert_eq!(
                    images.get(handle).expect("image exists").texture_descriptor.format,
                    TextureFormat::Rgba8UnormSrgb,
                    "baseColor is sRGB"
                );
            }
            if let Some(handle) = &material.normal_map_texture {
                normal += 1;
                assert_eq!(
                    images.get(handle).expect("image exists").texture_descriptor.format,
                    TextureFormat::Rgba8Unorm,
                    "normal map is linear"
                );
            }
            if let Some(handle) = &material.metallic_roughness_texture {
                metallic_roughness += 1;
                assert_eq!(
                    images.get(handle).expect("image exists").texture_descriptor.format,
                    TextureFormat::Rgba8Unorm
                );
            }
            if let Some(handle) = &material.occlusion_texture {
                occlusion += 1;
                assert_eq!(
                    images.get(handle).expect("image exists").texture_descriptor.format,
                    TextureFormat::Rgba8Unorm
                );
            }
        }
        assert!(
            base > 0 && normal > 0 && metallic_roughness > 0 && occlusion > 0,
            "FlightHelmet materials should wire all four PBR texture slots: \
             base={base} normal={normal} metallic_roughness={metallic_roughness} occlusion={occlusion}"
        );
        assert!(
            texture_cache.len() >= 4,
            "decoded textures are cached per (image,color-space): {}",
            texture_cache.len()
        );

        // A model with an emissive map (PalmTree) exercises the fifth slot.
        let emissive_asset =
            load_gltf_asset("assets/models/PalmTree/PalmTree.gltf").expect("PalmTree loads");
        let emissive_scene = emissive_asset
            .document
            .default_scene()
            .or_else(|| emissive_asset.document.scenes().next())
            .expect("PalmTree scene");
        let mut emissive_meshes = Assets::<Mesh>::default();
        let mut emissive_materials = Assets::<StandardMaterial>::default();
        let mut emissive_images = Assets::<Image>::default();
        let mut emissive_cache = HashMap::new();
        let mut emissive_primitives = Vec::new();
        for node in emissive_scene.nodes() {
            collect_gltf_node_primitives(
                node,
                Mat4::IDENTITY,
                &emissive_asset.buffers,
                &emissive_asset.images,
                None,
                &mut emissive_meshes,
                &mut emissive_materials,
                &mut emissive_images,
                &mut emissive_cache,
                &mut emissive_primitives,
            );
        }
        assert!(
            emissive_primitives.iter().any(|primitive| {
                emissive_materials
                    .get(&primitive.material)
                    .is_some_and(|material| material.emissive_texture.is_some())
            }),
            "PalmTree should wire at least one emissive texture"
        );
    }

    #[test]
    fn missing_model_asset_is_reported_by_render_preflight_with_entity_path() {
        let doc = serde_json::json!({
            "version": 1,
            "revision": 0,
            "settings": {"width": 64, "height": 36, "active_camera": "camera"},
            "materials": {},
            "entities": {
                "camera": {
                    "camera": {"active": true},
                    "transform": {"translation": [0.0, 1.0, 4.0]}
                },
                "missing_asset": {
                    "model": {"path": "assets/models/nx/definitely_not_here.glb"}
                }
            }
        });
        let scene =
            Scene::from_json_str(&doc.to_string()).expect("valid path syntax / scene schema");
        assert!(scene.validate().is_empty(), "{:?}", scene.validate());
        let error = validate_model_assets(&scene).expect_err("missing file must fail preflight");
        assert!(error.contains("missing_asset"), "{error}");
        assert!(error.contains("assets/models/nx/definitely_not_here.glb"), "{error}");
    }
}
