//! Telemetry-driven text overlays (RFC-0015).
//!
//! Painted HUD art has fixed numbers. This module lets a scene declare
//! world-anchored text labels whose `{value}` placeholder is filled from a
//! telemetry channel for each rendered image. The overlay is drawn into the
//! captured PNG after the 3D pass (with an optional erase patch + glow + alert
//! colour), so it works for the static image, the baked sequence and Studio's
//! runtime preview without regenerating any texture asset.
//!
//! It deliberately uses a tiny built-in 5×7 pixel font rather than enabling a
//! full text/UI stack in the headless renderer. Metrics: glyphs are 5×7 cells
//! with a one-cell gap; `world_height` is the height of one glyph in metres.

use bevy::math::{EulerRot, Quat, Vec2, Vec3};
use nx_scene::{Scene, TextOverlay};
use std::path::Path;

/// Apply every scene overlay for `time_s` to the PNG at `path`.
/// No-op when the scene has no overlays (old scenes stay byte-identical).
pub(crate) fn apply_telemetry_text_overlays(
    scene: &Scene,
    time_s: f32,
    path: &Path,
) -> Result<(), String> {
    if scene.overlays.is_empty() {
        return Ok(());
    }
    let Some((camera_id, camera_entity)) = scene.active_camera() else {
        return Err("overlay pass: scene has no active camera".to_string());
    };
    let Some(camera) = camera_entity.camera.as_ref() else {
        return Err("overlay pass: active camera entity has no camera component".to_string());
    };
    let Some(camera_transform) = scene.entity_transform_at(camera_id, time_s) else {
        return Err(format!("overlay pass: camera `{camera_id}` has no transform"));
    };
    let camera_position = Vec3::from_array(camera_transform.translation);
    let camera_rotation = quat_from_euler(camera_transform.rotation_euler_deg);
    let mut image = image::open(path)
        .map_err(|error| format!("overlay pass: cannot read {}: {error}", path.display()))?
        .to_rgba8();
    let (width, height) = image.dimensions();
    let aspect = camera
        .aspect
        .unwrap_or(width as f32 / height.max(1) as f32)
        .max(0.01);

    let mut ordered: Vec<(&String, &TextOverlay)> = scene.overlays.iter().collect();
    ordered.sort_by_key(|(id, _)| id.as_str());
    for (_id, overlay) in ordered {
        let Some(value) = scene
            .telemetry
            .get(&overlay.channel)
            .and_then(|channel| channel.value_at(time_s))
        else {
            continue;
        };
        draw_overlay(
            image.as_mut(),
            width,
            height,
            camera_position,
            camera_rotation,
            camera.fov_deg,
            aspect,
            overlay,
            value,
        );
    }
    image
        .save_with_format(path, image::ImageFormat::Png)
        .map_err(|error| format!("overlay pass: cannot save {}: {error}", path.display()))
}

fn quat_from_euler(degrees: [f32; 3]) -> Quat {
    // Same YXZ convention as `bevy_transform_from` in the renderer.
    Quat::from_euler(
        EulerRot::YXZ,
        degrees[1].to_radians(),
        degrees[0].to_radians(),
        degrees[2].to_radians(),
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_overlay(
    data: &mut [u8],
    width: u32,
    height: u32,
    camera_position: Vec3,
    camera_rotation: Quat,
    fov_deg: f32,
    aspect: f32,
    overlay: &TextOverlay,
    value: f32,
) {
    let rotation = quat_from_euler(overlay.rotation_euler_deg);
    let right = rotation * Vec3::X;
    let up = rotation * Vec3::Y;
    let center_world = Vec3::from_array(overlay.position);
    let Some(center) = project(
        camera_position,
        camera_rotation,
        fov_deg,
        aspect,
        width,
        height,
        center_world,
    ) else {
        return;
    };
    let center = Vec2::new(center.0, center.1);
    let Some(right_pt) = project(
        camera_position,
        camera_rotation,
        fov_deg,
        aspect,
        width,
        height,
        center_world + right,
    ) else {
        return;
    };
    let right_pt = Vec2::new(right_pt.0, right_pt.1);
    let Some(up_pt) = project(
        camera_position,
        camera_rotation,
        fov_deg,
        aspect,
        width,
        height,
        center_world + up,
    ) else {
        return;
    };
    let up_pt = Vec2::new(up_pt.0, up_pt.1);
    let unit_right = right_pt - center;
    let unit_up = up_pt - center;
    // Screen-space derivatives of the unit world right/up vectors.
    let jacobian = |world_right: f32, world_up: f32| -> (f32, f32) {
        (
            unit_right.x * world_right + unit_up.x * world_up,
            unit_right.y * world_right + unit_up.y * world_up,
        )
    };
    let pixels_per_world_x = unit_right.length();
    let pixels_per_world_y = unit_up.length();
    if pixels_per_world_x < 0.01 || pixels_per_world_y < 0.01 {
        return;
    }

    let alert = match (overlay.alert_color, overlay.alert_above) {
        (Some(color), Some(threshold)) if value >= threshold => color,
        _ => overlay.color,
    };

    // 1. Optional erase patch covering the painted (old) value.
    if let (Some([erase_w, erase_h]), Some(background)) = (overlay.erase, overlay.background) {
        let (rx, ry) = jacobian(erase_w * 0.5, 0.0);
        let (ux, uy) = jacobian(0.0, erase_h * 0.5);
        fill_parallelogram(
            data,
            width,
            height,
            center.x,
            center.y,
            rx,
            ry,
            ux,
            uy,
            background,
            0.965,
        );
    }

    // 2. Text mask in the overlay plane.
    let text = format_overlay(&overlay.format, value);
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return;
    }
    let total_cols = chars.len() * 6 - 1;
    let world_width = total_cols as f32 * (overlay.world_height / 7.0);
    let world_height = overlay.world_height;
    let (rx, ry) = jacobian(world_width * 0.5, 0.0);
    let (ux, uy) = jacobian(0.0, world_height * 0.5);
    let det = rx * uy - ry * ux;
    if det.abs() < 1e-6 {
        return;
    }
    let min_x = (center.x - rx.abs() - ux.abs() - 2.0).floor().max(0.0) as i32;
    let max_x = (center.x + rx.abs() + ux.abs() + 2.0).ceil().min((width - 1) as f32) as i32;
    let min_y = (center.y - ry.abs() - uy.abs() - 2.0).floor().max(0.0) as i32;
    let max_y = (center.y + ry.abs() + uy.abs() + 2.0).ceil().min((height - 1) as f32) as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let qx = x as f32 + 0.5 - center.x;
            let qy = y as f32 + 0.5 - center.y;
            let u = (qx * uy - qy * ux) / det; // -1..1 left -> right
            let v = (rx * qy - ry * qx) / det; // -1..1 bottom -> top
            if !(-1.0..=1.0).contains(&u) || !(-1.0..=1.0).contains(&v) {
                continue;
            }
            let col = (((u * 0.5 + 0.5) * total_cols as f32).floor() as i32)
                .clamp(0, total_cols as i32 - 1);
            let row = (((0.5 - v * 0.5) * 7.0).floor() as i32).clamp(0, 6);
            let char_index = (col / 6) as usize;
            let glyph_col = (col % 6) as usize;
            let Some(ch) = chars.get(char_index) else {
                continue;
            };
            if glyph_col == 5 {
                continue;
            }
            let lit = glyph_bit(*ch, row as usize, glyph_col);
            if lit {
                blend_pixel(data, width, height, x, y, alert, 0.965);
            } else if glyph_col > 0
                && (glyph_bit(*ch, row as usize, glyph_col - 1)
                    || (glyph_col + 1 < 5 && glyph_bit(*ch, row as usize, glyph_col + 1))
                    || (row > 0 && glyph_bit(*ch, row as usize - 1, glyph_col))
                    || (row < 6 && glyph_bit(*ch, row as usize + 1, glyph_col)))
            {
                // Cheap one-cell halo; enough to keep the live value readable
                // without needing a separate blur pass.
                blend_pixel(data, width, height, x, y, alert, 0.2);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_parallelogram(
    data: &mut [u8],
    width: u32,
    height: u32,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    ux: f32,
    uy: f32,
    color: [f32; 3],
    alpha: f32,
) {
    let det = rx * uy - ry * ux;
    if det.abs() < 1e-6 {
        return;
    }
    let min_x = (cx - rx.abs() - ux.abs() - 1.0).floor().max(0.0) as i32;
    let max_x = (cx + rx.abs() + ux.abs() + 1.0).ceil().min((width - 1) as f32) as i32;
    let min_y = (cy - ry.abs() - uy.abs() - 1.0).floor().max(0.0) as i32;
    let max_y = (cy + ry.abs() + uy.abs() + 1.0).ceil().min((height - 1) as f32) as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let qx = x as f32 + 0.5 - cx;
            let qy = y as f32 + 0.5 - cy;
            let u = (qx * uy - qy * ux) / det;
            let v = (rx * qy - ry * qx) / det;
            if (-1.0..=1.0).contains(&u) && (-1.0..=1.0).contains(&v) {
                blend_pixel(data, width, height, x, y, color, alpha);
            }
        }
    }
}

fn project(
    camera_position: Vec3,
    camera_rotation: Quat,
    fov_deg: f32,
    aspect: f32,
    width: u32,
    height: u32,
    point: Vec3,
) -> Option<(f32, f32)> {
    let view = camera_rotation.inverse() * (point - camera_position);
    if view.z >= -0.05 {
        return None;
    }
    let tan_half = (fov_deg.to_radians() * 0.5).tan();
    let ndc_x = view.x / (-view.z) / (tan_half * aspect);
    let ndc_y = view.y / (-view.z) / tan_half;
    Some((
        (ndc_x * 0.5 + 0.5) * width as f32,
        (0.5 - ndc_y * 0.5) * height as f32,
    ))
}

fn blend_pixel(
    data: &mut [u8],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    color: [f32; 3],
    alpha: f32,
) {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return;
    }
    let index = ((y as u32 * width + x as u32) * 4) as usize;
    let a = alpha.clamp(0.0, 1.0);
    for channel in 0..3 {
        let src = (color[channel].clamp(0.0, 1.0) * 255.0).round();
        let dst = data[index + channel] as f32;
        data[index + channel] = (dst * (1.0 - a) + src * a).round() as u8;
    }
    data[index + 3] = 255;
}

/// Replace `{value}` / `{value:.N}` placeholders. Unknown placeholders pass
/// through literally; bad precision falls back to two decimals.
fn format_overlay(template: &str, value: f32) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let spec = &after[..close];
        if let Some(precision_spec) = spec.strip_prefix("value") {
            if precision_spec.is_empty() {
                out.push_str(&format!("{value}"));
            } else if let Some(digits) = precision_spec.strip_prefix(":.") {
                let decimals = digits.parse::<usize>().unwrap_or(2).min(6);
                out.push_str(&format!("{value:.decimals$}"));
            } else {
                out.push_str(&rest[open..open + close + 2]);
            }
        } else {
            out.push_str(&rest[open..open + close + 2]);
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

fn glyph_bit(ch: char, row: usize, col: usize) -> bool {
    if col >= 5 {
        return false;
    }
    let Some(rows) = glyph_rows(ch.to_ascii_uppercase()) else {
        return false;
    };
    (rows[row] >> (4 - col)) & 1 == 1
}

/// 5×7 uppercase/digits/punctuation font. Each row is a 5-bit mask (MSB left).
fn glyph_rows(ch: char) -> Option<[u8; 7]> {
    Some(match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00110],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        ':' => [0b00000, 0b00110, 0b00110, 0b00000, 0b00110, 0b00110, 0b00000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        ' ' => [0; 7],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_replaces_value_and_precision() {
        assert_eq!(format_overlay("TEMP {value:.0} C", 94.4), "TEMP 94 C");
        assert_eq!(format_overlay("{value:.1} %", 92.36), "92.4 %");
        assert_eq!(format_overlay("{value}", 3.5), "3.5");
        assert_eq!(format_overlay("plain", 1.0), "plain");
        assert_eq!(format_overlay("{other}", 1.0), "{other}");
    }

    #[test]
    fn glyphs_cover_digits_and_letters_and_space_is_empty() {
        for ch in "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ./:-+%".chars() {
            assert!(glyph_rows(ch).is_some(), "missing glyph for {ch}");
        }
        assert_eq!(glyph_rows(' '), Some([0; 7]));
        assert!(glyph_bit('1', 0, 2));
        assert!(!glyph_bit('1', 0, 0));
        assert!(!glyph_bit(' ', 3, 2));
    }
}
