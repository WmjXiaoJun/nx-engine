//! Image diffing for the visual feedback loop.
//!
//! Returns structured metrics (changed pixels, mean/max channel error, bounding
//! box of changed pixels) so both humans and LLM tools can judge "did the
//! render change as intended?". Optionally writes a highlight image.

use std::path::Path;

use image::RgbaImage;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BoundingBox {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ImageDiff {
    pub width: u32,
    pub height: u32,
    pub total_pixels: u64,
    pub changed_pixels: u64,
    pub changed_ratio: f64,
    pub mean_abs_error: f64,
    pub max_abs_error: u8,
    /// Bounding box of pixels whose max channel delta exceeded the threshold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbox: Option<BoundingBox>,
    pub threshold: u8,
}

#[derive(Clone, Debug)]
pub enum DiffError {
    Load(String),
    Dimensions { left: (u32, u32), right: (u32, u32) },
    Save(String),
}

impl std::fmt::Display for DiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiffError::Load(message) => write!(f, "failed to load image: {message}"),
            DiffError::Dimensions { left, right } => write!(
                f,
                "image dimensions differ: {}x{} vs {}x{}",
                left.0, left.1, right.0, right.1
            ),
            DiffError::Save(message) => write!(f, "failed to save diff image: {message}"),
        }
    }
}

impl std::error::Error for DiffError {}

/// Compares two RGBA images. Pixels whose per-channel absolute difference is
/// greater than `threshold` count as changed.
pub fn diff_rgba(left: &RgbaImage, right: &RgbaImage, threshold: u8) -> ImageDiff {
    let (width, height) = left.dimensions();
    let total_pixels = width as u64 * height as u64;

    // Only call this when dimensions match.
    let mut changed_pixels = 0u64;
    let mut sum_abs = 0f64;
    let mut max_abs = 0u8;
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;

    for (x, y, left_pixel) in left.enumerate_pixels() {
        let right_pixel = right.get_pixel(x, y);
        let mut pixel_max = 0u8;
        for channel in 0..4 {
            let delta = left_pixel[channel].abs_diff(right_pixel[channel]);
            sum_abs += delta as f64;
            if delta > pixel_max {
                pixel_max = delta;
            }
        }
        if pixel_max > max_abs {
            max_abs = pixel_max;
        }
        if pixel_max > threshold {
            changed_pixels += 1;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }

    let bbox = (changed_pixels > 0).then(|| BoundingBox {
        x: min_x,
        y: min_y,
        width: max_x - min_x + 1,
        height: max_y - min_y + 1,
    });
    let channels = total_pixels * 4;
    ImageDiff {
        width,
        height,
        total_pixels,
        changed_pixels,
        changed_ratio: if total_pixels == 0 {
            0.0
        } else {
            changed_pixels as f64 / total_pixels as f64
        },
        mean_abs_error: if channels == 0 {
            0.0
        } else {
            sum_abs / channels as f64
        },
        max_abs_error: max_abs,
        bbox,
        threshold,
    }
}

/// Writes a highlight image: unchanged pixels are dimmed, changed pixels are
/// highlighted in warm red/orange proportional to their delta.
pub fn write_diff_image(
    left: &RgbaImage,
    right: &RgbaImage,
    threshold: u8,
    out_path: &Path,
) -> Result<(), DiffError> {
    let (width, height) = left.dimensions();
    let mut out = RgbaImage::new(width, height);
    for (x, y, a) in left.enumerate_pixels() {
        let b = right.get_pixel(x, y);
        let delta = (0..4).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
        if delta > threshold {
            let strength = (delta as f32 / 255.0).max(0.35);
            out.put_pixel(
                x,
                y,
                image::Rgba([
                    (255.0 * strength) as u8,
                    (120.0 * strength) as u8,
                    (40.0 * strength) as u8,
                    255,
                ]),
            );
        } else {
            out.put_pixel(
                x,
                y,
                image::Rgba([a[0] / 5, a[1] / 5, a[2] / 5, 255]),
            );
        }
    }
    out.save(out_path).map_err(|e| DiffError::Save(e.to_string()))
}

/// Loads two PNG files, diffs them, and optionally writes a highlight image.
pub fn diff_png_files(
    left_path: &Path,
    right_path: &Path,
    threshold: u8,
    diff_out: Option<&Path>,
) -> Result<ImageDiff, DiffError> {
    let left = image::open(left_path)
        .map_err(|e| DiffError::Load(format!("{}: {e}", left_path.display())))?
        .to_rgba8();
    let right = image::open(right_path)
        .map_err(|e| DiffError::Load(format!("{}: {e}", right_path.display())))?
        .to_rgba8();
    if left.dimensions() != right.dimensions() {
        return Err(DiffError::Dimensions {
            left: left.dimensions(),
            right: right.dimensions(),
        });
    }
    if let Some(out) = diff_out {
        write_diff_image(&left, &right, threshold, out)?;
    }
    Ok(diff_rgba(&left, &right, threshold))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image_with(pixels: &[(u32, u32, [u8; 4])], width: u32, height: u32) -> RgbaImage {
        let mut image = RgbaImage::new(width, height);
        for (x, y, rgba) in pixels {
            image.put_pixel(*x, *y, image::Rgba(*rgba));
        }
        image
    }

    #[test]
    fn identical_images_have_no_changes() {
        let a = image_with(&[(0, 0, [10, 20, 30, 255])], 2, 2);
        let diff = diff_rgba(&a, &a, 0);
        assert_eq!(diff.changed_pixels, 0);
        assert_eq!(diff.changed_ratio, 0.0);
        assert_eq!(diff.max_abs_error, 0);
        assert!(diff.bbox.is_none());
    }

    #[test]
    fn changed_region_is_measured_and_located() {
        let a = image_with(&[], 8, 8);
        let mut b = a.clone();
        b.put_pixel(2, 3, image::Rgba([255, 0, 0, 255]));
        b.put_pixel(5, 6, image::Rgba([0, 128, 0, 255]));
        let diff = diff_rgba(&a, &b, 0);
        assert_eq!(diff.changed_pixels, 2);
        assert_eq!(diff.total_pixels, 64);
        assert_eq!(diff.max_abs_error, 255);
        let bbox = diff.bbox.unwrap();
        assert_eq!((bbox.x, bbox.y, bbox.width, bbox.height), (2, 3, 4, 4));
        // Alpha also differs from 0 to 255 on both pixels:
        // pixel 1: 255 + 255, pixel 2: 128 + 255, over 256 channels.
        assert!((diff.mean_abs_error - (510.0 + 383.0) / 256.0).abs() < 1e-9);
    }

    #[test]
    fn threshold_ignores_small_deltas() {
        let a = image_with(&[(0, 0, [100, 100, 100, 255])], 1, 1);
        let b = image_with(&[(0, 0, [104, 100, 100, 255])], 1, 1);
        assert_eq!(diff_rgba(&a, &b, 0).changed_pixels, 1);
        let diff = diff_rgba(&a, &b, 8);
        assert_eq!(diff.changed_pixels, 0);
        assert!(diff.bbox.is_none());
        assert_eq!(diff.max_abs_error, 4);
    }

    #[test]
    fn diff_image_is_written() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../out/test_tmp/nx_image_diff");
        std::fs::create_dir_all(&dir).unwrap();
        let a_path = dir.join("a.png");
        let b_path = dir.join("b.png");
        let out_path = dir.join("diff.png");
        let a = image_with(&[(0, 0, [200, 200, 200, 255])], 4, 4);
        let mut b = a.clone();
        b.put_pixel(1, 1, image::Rgba([0, 0, 0, 255]));
        a.save(&a_path).unwrap();
        b.save(&b_path).unwrap();
        let diff = diff_png_files(&a_path, &b_path, 10, Some(&out_path)).unwrap();
        assert_eq!(diff.changed_pixels, 1);
        assert!(out_path.exists());
        let loaded = image::open(&out_path).unwrap().to_rgba8();
        let highlight = loaded.get_pixel(1, 1);
        assert!(highlight[0] > highlight[2], "changed pixel should be highlighted");
        let unchanged = loaded.get_pixel(0, 0);
        assert!(unchanged[0] < 100, "unchanged pixel should be dimmed");
    }
}
