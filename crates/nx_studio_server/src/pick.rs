//! P2-6 CPU viewport picking (`POST /api/pick`).
//!
//! Talos's viewport click selects what is under the pointer using an ID buffer.
//! NX's editor viewport is a PNG, so this module provides a CPU ray cast through
//! the active scene camera against:
//!
//! * built-in primitive bounds (`mesh.primitive`), transformed by the entity's
//!   translation/rotation(YXZ)/scale;
//! * model assets: the world-space AABB of the glTF/GLB scene, computed from
//!   POSITION accessor min/max and node transforms and cached per path.
//!
//! It is intentionally a **bounds** picker (AABB per entity/asset), not a
//! triangle-exact or per-submesh picker: the pump-hall GLB is one entity and
//! picks as a whole. Camera/light-only entities are not pickable (they are not
//! drawn), matching an ID-buffer viewport click.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use glam::{EulerRot, Mat4, Quat, Vec3};
use nx_scene::{Primitive, Scene};

fn quat_from_euler_deg(degrees: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        degrees[1].to_radians(),
        degrees[0].to_radians(),
        degrees[2].to_radians(),
    )
}

fn primitive_bounds(primitive: Primitive) -> (Vec3, Vec3) {
    match primitive {
        Primitive::Cube => (Vec3::splat(-0.5), Vec3::splat(0.5)),
        Primitive::Sphere => (Vec3::splat(-0.5), Vec3::splat(0.5)),
        Primitive::Plane => (
            Vec3::new(-0.5, -0.01, -0.5),
            Vec3::new(0.5, 0.01, 0.5),
        ),
        Primitive::Cylinder | Primitive::Cone => (
            Vec3::new(-0.5, -0.5, -0.5),
            Vec3::new(0.5, 0.5, 0.5),
        ),
        Primitive::Torus => (
            Vec3::new(-0.5, -0.15, -0.5),
            Vec3::new(0.5, 0.15, 0.5),
        ),
        Primitive::Capsule => (
            Vec3::new(-0.25, -0.5, -0.25),
            Vec3::new(0.25, 0.5, 0.25),
        ),
    }
}

/// P2-35: world-space AABB per drawable entity (mesh primitive or model asset),
/// used by the Studio's AABB-centre pivot. Values are rounded to 4 decimals.
/// AABB is an axis-aligned bound transformed via the 8 corners, matching the
/// pick / pick-box clipping math. `time_s` supports animated transforms.
pub fn scene_bounds_json(scene: &Scene, engine_root: &Path, time_s: f32) -> serde_json::Value {
    let round4 = |value: Vec3| {
        [
            (value.x * 10000.0).round() / 10000.0,
            (value.y * 10000.0).round() / 10000.0,
            (value.z * 10000.0).round() / 10000.0,
        ]
    };
    let mut items = Vec::new();
    for (id, entity) in &scene.entities {
        let local_bounds = if let Some(mesh) = &entity.mesh {
            Some(("mesh", primitive_bounds(mesh.primitive)))
        } else if let Some(model) = &entity.model {
            model_bounds(&model.path, engine_root).map(|value| ("model", value))
        } else {
            None
        };
        let Some((kind, (local_min, local_max))) = local_bounds else {
            continue;
        };
        let Some(transform) = scene.entity_transform_at(id, time_s) else {
            continue;
        };
        let translation = Vec3::from_array(transform.translation);
        let rotation = quat_from_euler_deg(transform.rotation_euler_deg);
        let scale = Vec3::from_array(transform.scale);
        let mut world_min = Vec3::splat(f32::INFINITY);
        let mut world_max = Vec3::splat(f32::NEG_INFINITY);
        for corner in [
            Vec3::new(local_min.x, local_min.y, local_min.z),
            Vec3::new(local_min.x, local_min.y, local_max.z),
            Vec3::new(local_min.x, local_max.y, local_min.z),
            Vec3::new(local_min.x, local_max.y, local_max.z),
            Vec3::new(local_max.x, local_min.y, local_min.z),
            Vec3::new(local_max.x, local_min.y, local_max.z),
            Vec3::new(local_max.x, local_max.y, local_min.z),
            Vec3::new(local_max.x, local_max.y, local_max.z),
        ] {
            let world = translation + rotation * (scale * corner);
            world_min = world_min.min(world);
            world_max = world_max.max(world);
        }
        if !world_min.is_finite() || !world_max.is_finite() {
            continue;
        }
        let center = (world_min + world_max) * 0.5;
        items.push(serde_json::json!({
            "id": id,
            "kind": kind,
            "min": round4(world_min),
            "max": round4(world_max),
            "center": round4(center),
        }));
    }
    serde_json::json!({
        "bounds": items,
        "count": items.len(),
        "time_s": time_s,
    })
}

fn ray_aabb(origin: Vec3, direction: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let mut t_min = f32::NEG_INFINITY;
    let mut t_max = f32::INFINITY;
    for axis in 0..3 {
        let o = origin[axis];
        let d = direction[axis];
        if d.abs() < 1e-8 {
            if o < min[axis] || o > max[axis] {
                return None;
            }
            continue;
        }
        let mut t1 = (min[axis] - o) / d;
        let mut t2 = (max[axis] - o) / d;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        t_min = t_min.max(t1);
        t_max = t_max.min(t2);
        if t_min > t_max {
            return None;
        }
    }
    if t_max < 0.0 {
        return None;
    }
    let t = if t_min > 0.0 { t_min } else { t_max };
    (t > 0.0).then_some(t)
}

fn model_bounds(path: &str, engine_root: &Path) -> Option<(Vec3, Vec3)> {
    type Bounds = Option<([f32; 3], [f32; 3])>;
    static CACHE: OnceLock<Mutex<HashMap<String, Bounds>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(cached) = guard.get(path) {
            return cached.map(|(min, max)| (Vec3::from_array(min), Vec3::from_array(max)));
        }
    }
    let computed = load_model_bounds(&engine_root.join(path));
    if let Ok(mut guard) = cache.lock() {
        guard.insert(path.to_string(), computed.map(|(min, max)| (min.to_array(), max.to_array())));
    }
    computed
}

fn load_model_bounds(full_path: &Path) -> Option<(Vec3, Vec3)> {
    let gltf = gltf::Gltf::open(full_path).ok()?;
    let document = gltf.document;
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next())?;
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut any = false;
    for node in scene.nodes() {
        walk_node(&node, Mat4::IDENTITY, &mut min, &mut max, &mut any);
    }
    any.then_some((min, max))
}

fn walk_node(
    node: &gltf::Node,
    parent: Mat4,
    min: &mut Vec3,
    max: &mut Vec3,
    any: &mut bool,
) {
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    let world = parent * local;
    if let Some(mesh) = node.mesh() {
        for primitive in mesh.primitives() {
            if let Some(accessor) = primitive.get(&gltf::Semantic::Positions) {
                let Some(lo) = accessor
                    .min()
                    .and_then(|value| serde_json::from_value::<[f32; 3]>(value).ok())
                else {
                    continue;
                };
                let Some(hi) = accessor
                    .max()
                    .and_then(|value| serde_json::from_value::<[f32; 3]>(value).ok())
                else {
                    continue;
                };
                let lo = Vec3::from_array(lo);
                let hi = Vec3::from_array(hi);
                for corner in [
                    Vec3::new(lo.x, lo.y, lo.z),
                    Vec3::new(lo.x, lo.y, hi.z),
                    Vec3::new(lo.x, hi.y, lo.z),
                    Vec3::new(lo.x, hi.y, hi.z),
                    Vec3::new(hi.x, lo.y, lo.z),
                    Vec3::new(hi.x, lo.y, hi.z),
                    Vec3::new(hi.x, hi.y, lo.z),
                    Vec3::new(hi.x, hi.y, hi.z),
                ] {
                    let point = world.transform_point3(corner);
                    *min = min.min(point);
                    *max = max.max(point);
                    *any = true;
                }
            }
        }
    }
    for child in node.children() {
        walk_node(&child, world, min, max, any);
    }
}

/// Cast a ray from the active camera through normalized image coordinates
/// (`x` right, `y` down, both in `0..=1`) and return the nearest drawn entity.
pub fn pick_scene(scene: &Scene, x: f32, y: f32, time_s: f32, engine_root: &Path) -> serde_json::Value {
    pick_scene_excluding(scene, x, y, time_s, engine_root, &[])
}

/// P2-15: same as `pick_scene` but skips entity ids in `exclude` (surface
/// snapping drags a selection without letting it snap onto itself) and also
/// returns the world-space hit `point` (for snapping) alongside `distance`.
pub fn pick_scene_excluding(
    scene: &Scene,
    x: f32,
    y: f32,
    time_s: f32,
    engine_root: &Path,
    exclude: &[String],
) -> serde_json::Value {
    let Some((camera_id, camera_entity)) = scene.active_camera() else {
        return serde_json::json!({"hit": null, "reason": "scene has no active camera", "tested": 0});
    };
    let Some(camera) = camera_entity.camera.as_ref() else {
        return serde_json::json!({"hit": null, "reason": "active camera has no camera component", "tested": 0});
    };
    let Some(camera_transform) = scene.entity_transform_at(camera_id, time_s) else {
        return serde_json::json!({"hit": null, "reason": "active camera has no transform", "tested": 0});
    };
    let camera_position = Vec3::from_array(camera_transform.translation);
    let camera_rotation = quat_from_euler_deg(camera_transform.rotation_euler_deg);
    let aspect = camera
        .aspect
        .unwrap_or(scene.settings.width as f32 / scene.settings.height.max(1) as f32)
        .max(0.01);
    let tan_half = (camera.fov_deg.to_radians() * 0.5).tan();
    let ndc_x = x * 2.0 - 1.0;
    let ndc_y = 1.0 - y * 2.0;
    let direction = (camera_rotation
        * Vec3::new(ndc_x * tan_half * aspect, ndc_y * tan_half, -1.0))
    .normalize();

    let mut best: Option<(f32, String, &'static str)> = None;
    let mut tested = 0usize;
    for (id, entity) in &scene.entities {
        if entity.hidden {
            continue;
        }
        if exclude.iter().any(|excluded| excluded == id) {
            continue;
        }
        let Some(bounds) = (|| {
            if let Some(mesh) = &entity.mesh {
                return Some(("mesh", primitive_bounds(mesh.primitive)));
            }
            if let Some(model) = &entity.model {
                return model_bounds(&model.path, engine_root).map(|value| ("model", value));
            }
            None
        })() else {
            continue;
        };
        let Some(transform) = scene.entity_transform_at(id, time_s) else {
            continue;
        };
        let translation = Vec3::from_array(transform.translation);
        let rotation = quat_from_euler_deg(transform.rotation_euler_deg);
        let scale = Vec3::from_array(transform.scale);
        // Avoid division by zero; a zero-scale axis is collapsed and cannot be
        // hit except in the degenerate plane.
        let safe_scale = Vec3::new(
            if scale.x.abs() < 1e-6 { 1e-6 } else { scale.x },
            if scale.y.abs() < 1e-6 { 1e-6 } else { scale.y },
            if scale.z.abs() < 1e-6 { 1e-6 } else { scale.z },
        );
        let inv_rotation = rotation.inverse();
        let local_origin = inv_rotation * (camera_position - translation) / safe_scale;
        let local_direction = inv_rotation * direction / safe_scale;
        tested += 1;
        if let Some(t) = ray_aabb(local_origin, local_direction, bounds.1.0, bounds.1.1) {
            if t > 0.0001 && best.as_ref().is_none_or(|(best_t, _, _)| t < *best_t) {
                best = Some((t, id.clone(), bounds.0));
            }
        }
    }

    match best {
        Some((distance, id, kind)) => {
            let name = scene
                .entities
                .get(&id)
                .and_then(|entity| entity.name.clone())
                .unwrap_or_else(|| id.clone());
            let point = camera_position + direction * distance;
            serde_json::json!({
                "hit": id,
                "name": name,
                "kind": kind,
                "distance": (distance * 1000.0).round() / 1000.0,
                "point": [
                    (point.x * 10000.0).round() / 10000.0,
                    (point.y * 10000.0).round() / 10000.0,
                    (point.z * 10000.0).round() / 10000.0,
                ],
                "tested": tested,
                "time_s": time_s,
                "x": x,
                "y": y,
            })
        }
        None => serde_json::json!({
            "hit": null,
            "reason": null,
            "tested": tested,
            "time_s": time_s,
            "x": x,
            "y": y,
        }),
    }
}

/// Screen-rectangle selection (`POST /api/pick-box`): projects each drawn
/// entity's world-space AABB (primitive bounds or glTF asset bounds transformed
/// by the entity) through the active camera. An entity matches when its projected
/// AABB **centre** is inside the normalized image rectangle and its projected box
/// does not cover more than 55% of the view — the latter keeps huge ground planes
/// from being caught by every marquee. Bounds-based like `pick_scene` (occluded
/// entities whose bounds centre is inside the box are included).
pub fn pick_box_scene(
    scene: &Scene,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    time_s: f32,
    engine_root: &Path,
) -> serde_json::Value {
    let (min_x, max_x) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
    let (min_y, max_y) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
    let Some((camera_id, camera_entity)) = scene.active_camera() else {
        return serde_json::json!({"hits": [], "reason": "scene has no active camera", "tested": 0});
    };
    let Some(camera) = camera_entity.camera.as_ref() else {
        return serde_json::json!({"hits": [], "reason": "active camera has no camera component", "tested": 0});
    };
    let Some(camera_transform) = scene.entity_transform_at(camera_id, time_s) else {
        return serde_json::json!({"hits": [], "reason": "active camera has no transform", "tested": 0});
    };
    let camera_position = Vec3::from_array(camera_transform.translation);
    let camera_rotation = quat_from_euler_deg(camera_transform.rotation_euler_deg);
    let inv_camera_rotation = camera_rotation.inverse();
    let aspect = camera
        .aspect
        .unwrap_or(scene.settings.width as f32 / scene.settings.height.max(1) as f32)
        .max(0.01);
    let tan_half = (camera.fov_deg.to_radians() * 0.5).tan();
    let mut hits = Vec::new();
    let mut tested = 0usize;
    for (id, entity) in &scene.entities {
        if entity.hidden {
            continue;
        }
        let local_bounds = if let Some(mesh) = &entity.mesh {
            Some(primitive_bounds(mesh.primitive))
        } else if let Some(model) = &entity.model {
            model_bounds(&model.path, engine_root)
        } else {
            None
        };
        let Some((local_min, local_max)) = local_bounds else {
            continue;
        };
        let Some(transform) = scene.entity_transform_at(id, time_s) else {
            continue;
        };
        let translation = Vec3::from_array(transform.translation);
        let rotation = quat_from_euler_deg(transform.rotation_euler_deg);
        let scale = Vec3::from_array(transform.scale);
        tested += 1;
        let mut box_min_x = f32::INFINITY;
        let mut box_max_x = f32::NEG_INFINITY;
        let mut box_min_y = f32::INFINITY;
        let mut box_max_y = f32::NEG_INFINITY;
        let mut behind = false;
        for corner in [
            Vec3::new(local_min.x, local_min.y, local_min.z),
            Vec3::new(local_min.x, local_min.y, local_max.z),
            Vec3::new(local_min.x, local_max.y, local_min.z),
            Vec3::new(local_min.x, local_max.y, local_max.z),
            Vec3::new(local_max.x, local_min.y, local_min.z),
            Vec3::new(local_max.x, local_min.y, local_max.z),
            Vec3::new(local_max.x, local_max.y, local_min.z),
            Vec3::new(local_max.x, local_max.y, local_max.z),
        ] {
            let world = translation + rotation * (scale * corner);
            let view = inv_camera_rotation * (world - camera_position);
            if view.z >= -0.05 {
                behind = true;
                break;
            }
            let ndc_x = view.x / (-view.z) / (tan_half * aspect);
            let ndc_y = view.y / (-view.z) / tan_half;
            let sx = ndc_x * 0.5 + 0.5;
            let sy = 0.5 - ndc_y * 0.5;
            box_min_x = box_min_x.min(sx);
            box_max_x = box_max_x.max(sx);
            box_min_y = box_min_y.min(sy);
            box_max_y = box_max_y.max(sy);
        }
        if behind {
            continue;
        }
        let center_x = (box_min_x + box_max_x) * 0.5;
        let center_y = (box_min_y + box_max_y) * 0.5;
        let area = (box_max_x - box_min_x) * (box_max_y - box_min_y);
        let center_inside =
            center_x >= min_x && center_x <= max_x && center_y >= min_y && center_y <= max_y;
        if center_inside && area <= 0.55 {
            hits.push(id.clone());
        }
    }
    hits.sort();
    serde_json::json!({
        "hits": hits,
        "tested": tested,
        "x0": min_x,
        "y0": min_y,
        "x1": max_x,
        "y1": max_y,
        "time_s": time_s,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene_with_two_cubes() -> Scene {
        Scene::from_json_str(
            r#"{
              "version": 1,
              "revision": 0,
              "settings": { "width": 640, "height": 360, "clear_color": [0.01, 0.01, 0.02] },
              "materials": { "m": { "base_color": [1, 1, 1, 1], "roughness": 0.5 } },
              "entities": {
                "camera": { "camera": { "fov_deg": 60.0, "near": 0.1, "far": 100.0 }, "transform": { "translation": [0, 0, 5] } },
                "hero": { "mesh": { "primitive": "cube", "material": "m" }, "transform": { "translation": [0, 0, 0], "scale": [1, 1, 1] } },
                "back_cube": { "mesh": { "primitive": "cube", "material": "m" }, "transform": { "translation": [0, 0, -2], "scale": [1, 1, 1] } }
              }
            }"#,
        )
        .expect("pick test scene")
    }

    #[test]
    fn center_ray_hits_nearest_cube_and_edge_misses() {
        let scene = scene_with_two_cubes();
        let root = Path::new(".");
        let hit = pick_scene(&scene, 0.5, 0.5, 0.0, root);
        assert_eq!(hit["hit"], "hero", "{hit}");
        assert_eq!(hit["kind"], "mesh");
        assert_eq!(hit["tested"], 2);
        let miss = pick_scene(&scene, 0.005, 0.005, 0.0, root);
        assert_eq!(miss["hit"], serde_json::Value::Null, "{miss}");
    }

    #[test]
    fn scaled_and_moved_cube_tracks_the_entity_transform() {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../../../examples/nx/minimal_scene.json")).unwrap();
        // Use a clean camera + one cube at x=+1, scaled 2x, so the screen center misses
        // but a ray aimed right of center hits it.
        value["entities"] = serde_json::json!({
            "camera": { "camera": { "fov_deg": 60.0, "near": 0.1, "far": 100.0 }, "transform": { "translation": [0, 0, 5] } },
            "target": { "mesh": { "primitive": "cube", "material": "ground" }, "transform": { "translation": [1.5, 0, 0], "scale": [2, 2, 2] } }
        });
        let mut scene = Scene::from_json_str(&value.to_string()).expect("scene valid");
        scene.materials.clear();
        scene.materials.insert(
            "ground".to_string(),
            serde_json::from_value(serde_json::json!({"base_color": [1, 1, 1, 1]})).unwrap(),
        );
        let root = Path::new(".");
        let center = pick_scene(&scene, 0.5, 0.5, 0.0, root);
        assert_eq!(center["hit"], serde_json::Value::Null, "{center}");
        // x=1.5 at z=0 from camera z=5; ndc x = 1.5 / (5*tan30*aspect) ≈ 0.292 → x≈0.646
        let right = pick_scene(&scene, 0.65, 0.5, 0.0, root);
        assert_eq!(right["hit"], "target", "{right}");
    }

    #[test]
    fn pick_excluding_skips_ids_and_reports_world_hit_point() {
        let scene = scene_with_two_cubes();
        let root = Path::new(".");
        let front = pick_scene(&scene, 0.5, 0.5, 0.0, root);
        assert_eq!(front["hit"], "hero", "{front}");
        let point = front["point"].as_array().expect("point array");
        assert_eq!(point.len(), 3);
        assert!((point[2].as_f64().unwrap() - 0.5).abs() < 1e-3, "{front}");
        let back = pick_scene_excluding(&scene, 0.5, 0.5, 0.0, root, &["hero".to_string()]);
        assert_eq!(back["hit"], "back_cube", "{back}");
        assert!((back["point"][2].as_f64().unwrap() - (-1.5)).abs() < 1e-3, "{back}");
        let none = pick_scene_excluding(
            &scene,
            0.5,
            0.5,
            0.0,
            root,
            &["hero".to_string(), "back_cube".to_string()],
        );
        assert_eq!(none["hit"], serde_json::Value::Null, "{none}");
        assert_eq!(none["tested"], 0, "{none}");
    }

    #[test]
    fn box_selection_returns_overlapping_drawn_entities_and_skips_hidden() {
        let mut scene = scene_with_two_cubes();
        let root = Path::new(".");
        let center = pick_box_scene(&scene, 0.45, 0.45, 0.55, 0.55, 0.0, root);
        let hits: Vec<&str> = center["hits"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|value| value.as_str())
            .collect();
        assert_eq!(hits, vec!["back_cube", "hero"], "{center}");
        assert_eq!(center["tested"], 2);
        let empty = pick_box_scene(&scene, 0.0, 0.0, 0.08, 0.08, 0.0, root);
        assert_eq!(empty["hits"].as_array().unwrap().len(), 0, "{empty}");
        // Hidden entities are never box-selected.
        scene.entities.get_mut("hero").unwrap().hidden = true;
        let hidden = pick_box_scene(&scene, 0.45, 0.45, 0.55, 0.55, 0.0, root);
        let hits: Vec<&str> = hidden["hits"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|value| value.as_str())
            .collect();
        assert_eq!(hits, vec!["back_cube"], "{hidden}");
        assert_eq!(hidden["tested"], 1);
    }

    #[test]
    fn model_glb_bounds_are_finite_for_the_hall_asset() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (min, max) = model_bounds(
            "assets/models/nx/facility/north_booster_hall.glb",
            &root,
        )
        .expect("hall glTF POSITION bounds");
        assert!(min.is_finite() && max.is_finite(), "min={min:?} max={max:?}");
        assert!(max.x > min.x && max.y > min.y && max.z > min.z, "min={min:?} max={max:?}");
        // The 24.5m hall should span many metres in at least X and Z.
        assert!((max.x - min.x) > 3.0 && (max.z - min.z) > 3.0, "min={min:?} max={max:?}");
    }
}
