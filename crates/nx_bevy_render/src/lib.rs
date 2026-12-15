//! Headless Bevy renderer for `nx` scenes.
//!
//! This is the P0 vertical slice of the rendering feedback loop: it takes a
//! validated [`nx_scene::Scene`] (JSON-authored, LLM-editable), builds the
//! equivalent Bevy world, renders it offscreen, and writes a PNG. The app is
//! driven manually via [`SubApps`] so it can be embedded in CLI/tooling
//! without a window or winit event loop.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
        view::screenshot::{save_to_disk, Screenshot},
        RenderPlugin,
    },
    window::{ExitCondition, WindowPlugin},
};
use nx_scene::{Entity as NxEntity, Light as NxLight, Material as NxMaterial, Primitive, Scene};

#[derive(Resource)]
struct NxScene(Scene);

#[derive(Resource)]
struct NxRenderTarget(RenderTarget);

#[derive(Resource)]
struct NxBounds {
    width: u32,
    height: u32,
}

/// Renders `scene` offscreen and writes a PNG to `out_path`.
///
/// Fails if the scene is invalid, has no active camera, or the screenshot does
/// not appear within the timeout. Returns the number of frames rendered.
pub fn render_scene_to_png(scene: &Scene, out_path: impl AsRef<Path>) -> Result<u32, String> {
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
        return Err("scene has no active camera; add a camera entity or set settings.active_camera".to_string());
    };
    let camera_id = camera_id.to_string();
    let width = scene.settings.width;
    let height = scene.settings.height;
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
    app.finish();
    app.cleanup();

    let mut sub_apps = std::mem::take(app.sub_apps_mut());

    // Offscreen render target managed by Bevy's asset system.
    let target_image: Handle<Image> = {
        let mut target = Image::new_target_texture(width, height, TextureFormat::Rgba8UnormSrgb, None);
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
        .insert_resource(NxRenderTarget(RenderTarget::Image(target_image.clone().into())));

    // Warm up: let asset preparation, pipelines and lighting settle.
    let warmup_frames = 24;
    for _ in 0..warmup_frames {
        pump(&mut sub_apps);
    }

    let path_string = out_path.to_string_lossy().to_string();
    sub_apps
        .main
        .world_mut()
        .spawn(Screenshot::image(target_image))
        .observe(save_to_disk(path_string));

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut extra_frames = 0u32;
    while !out_path.exists() && Instant::now() < deadline {
        pump(&mut sub_apps);
        extra_frames += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    if !out_path.exists() {
        return Err(format!(
            "screenshot was not written within 20s (waited {extra_frames} extra frames): {}",
            out_path.display()
        ));
    }
    Ok(warmup_frames + extra_frames)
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

#[derive(Resource)]
struct NxCameraId(String);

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
    let [rx, ry, rz] = entity.transform.rotation_euler_deg;
    // Documented convention: Euler angles in degrees, YXZ order.
    let rotation = Quat::from_euler(
        EulerRot::YXZ,
        ry.to_radians(),
        rx.to_radians(),
        rz.to_radians(),
    );
    Transform {
        translation: Vec3::from_array(entity.transform.translation),
        rotation,
        scale: Vec3::from_array(entity.transform.scale),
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
