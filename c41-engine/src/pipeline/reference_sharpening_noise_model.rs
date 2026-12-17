//! Reference capture sharpening and noise reduction for LinearRaw DNG rows.
//!
//! REA inspection of Camera Raw 18.5.1 (`CameraRaw.dll`) shows:
//! `cr_stage_sharpen_3::vfunc_9` calls `sub_18199a4b0`, a circular disc-mean
//! blur over 16-bit working samples, and `sub_18199ab20`, a rational
//! edge-limited difference blend (`d * gain / (1 + |d| * (gain - 1))`).
//! `cr_stage_denoise::vfunc_6` builds two 65,536-entry Gaussian lookup tables
//! and `vfunc_9` runs a multi-pass luma/chroma pyramid with separate detail
//! buffers. The reference stages therefore reduce to an edge-limited disc
//! blur unsharp mask plus an edge-aware luminance/chroma filter. This module
//! keeps those operations compact and deterministic rather than embedding
//! probe-derived lookup blobs.

use crate::frame::LinearImage;
use crate::settings::{DetailSettings, NoiseReductionSettings, SharpeningSettings};

const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

fn luma(rgb: [f64; 3]) -> f64 {
    rgb[0] * LUMA[0] + rgb[1] * LUMA[1] + rgb[2] * LUMA[2]
}

fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

fn sanitize(pixel: [f32; 3]) -> [f64; 3] {
    [
        if pixel[0].is_finite() {
            f64::from(pixel[0]).clamp(0.0, 1.0)
        } else {
            0.0
        },
        if pixel[1].is_finite() {
            f64::from(pixel[1]).clamp(0.0, 1.0)
        } else {
            0.0
        },
        if pixel[2].is_finite() {
            f64::from(pixel[2]).clamp(0.0, 1.0)
        } else {
            0.0
        },
    ]
}

fn finite_range(value: f32, low: f64, high: f64) -> f64 {
    if value.is_finite() {
        f64::from(value).clamp(low, high)
    } else {
        low
    }
}

fn sharpening_values(settings: &SharpeningSettings) -> (f64, f64, f64, f64, f64) {
    let all_zero = settings.amount == 0.0
        && settings.detail == 0.0
        && settings.masking == 0.0
        && settings.threshold == 0.0
        && (settings.radius - 1.0).abs() < 1.0e-6;
    if all_zero {
        (40.0, 1.0, 25.0, 0.0, 0.0)
    } else {
        (
            finite_range(settings.amount, 0.0, 150.0),
            finite_range(settings.radius, 0.5, 3.0),
            finite_range(settings.detail, 0.0, 100.0),
            finite_range(settings.masking, 0.0, 100.0),
            finite_range(settings.threshold, 0.0, 100.0),
        )
    }
}

fn disc_offsets(radius: f64) -> Vec<(i32, i32)> {
    let limit = radius.ceil() as i32;
    let radius_squared = radius * radius + 1.0e-6;
    let mut offsets = Vec::new();
    for dy in -limit..=limit {
        for dx in -limit..=limit {
            if (dx * dx + dy * dy) as f64 <= radius_squared {
                offsets.push((dx, dy));
            }
        }
    }
    offsets
}

fn activity_from_range(range: f64) -> f64 {
    let t = ((range - 0.012) / 0.013).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn local_luma_range(light: &[f64], width: usize, height: usize, x: usize, y: usize) -> f64 {
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for dy in -1i32..=1 {
        let sy = (y as i32 + dy).clamp(0, height as i32 - 1) as usize;
        for dx in -1i32..=1 {
            let sx = (x as i32 + dx).clamp(0, width as i32 - 1) as usize;
            let value = light[sy * width + sx];
            low = low.min(value);
            high = high.max(value);
        }
    }
    (high - low).max(0.0)
}

fn blurred_luma(image: &LinearImage, left: &[f64], offsets: &[(i32, i32)]) -> Vec<f64> {
    let width = image.width as i32;
    let height = image.height as i32;
    let mut output = vec![0.0; left.len()];
    let count = offsets.len() as f64;
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for &(dx, dy) in offsets {
                let sx = (x + dx).clamp(0, width - 1) as usize;
                let sy = (y + dy).clamp(0, height - 1) as usize;
                sum += left[sy * image.width as usize + sx];
            }
            output[y as usize * image.width as usize + x as usize] = sum / count;
        }
    }
    output
}

fn apply_sharpening(image: &mut LinearImage, settings: &SharpeningSettings) {
    if image.pixels.is_empty() {
        return;
    }
    let (amount, radius, detail, masking, threshold) = sharpening_values(settings);
    if amount <= 0.0 {
        return;
    }
    let offsets = disc_offsets(radius);
    let original: Vec<[f64; 3]> = image.pixels.iter().map(|&pixel| sanitize(pixel)).collect();
    let light: Vec<f64> = original.iter().map(|&pixel| luma(pixel)).collect();
    let blur = blurred_luma(image, &light, &offsets);
    let width = image.width as i32;
    let height = image.height as i32;
    let gain = amount / 100.0 * 0.5 * (0.75 + 0.5 * detail / 100.0);
    let threshold_delta = threshold / 100.0 * 0.03;
    let mask_width = 0.002 + 0.06 * masking / 100.0;
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * image.width as usize + x as usize;
            let delta = light[index] - blur[index];
            let magnitude = delta.abs();
            if magnitude <= threshold_delta {
                continue;
            }
            let local_range = local_luma_range(
                &light,
                width as usize,
                height as usize,
                x as usize,
                y as usize,
            );
            let activity = activity_from_range(local_range);
            if activity <= 1.0e-6 {
                continue;
            }
            let mask_weight = if masking > 0.0 {
                // Masking suppresses low-contrast texture but always lets real edges through.
                let strength = (local_range / mask_width).clamp(0.0, 1.0);
                activity * strength * strength * (3.0 - 2.0 * strength)
            } else {
                activity
            };
            if mask_weight <= 1.0e-6 {
                continue;
            }
            let limited = delta * gain / (1.0 + delta.abs() * 1.5);
            let adjusted = clamp01(light[index] + limited * mask_weight);
            if magnitude > 1.0e-12 {
                let scale = if light[index] > 1.0e-12 {
                    adjusted / light[index]
                } else {
                    1.0 + limited / light[index].max(1.0e-12)
                };
                if scale.is_finite() && scale > 0.0 {
                    for (channel, value) in original[index].iter().enumerate().take(3) {
                        image.pixels[index][channel] = clamp01(value * scale) as f32;
                    }
                }
            }
        }
    }
}

fn noise_values(settings: &NoiseReductionSettings) -> (f64, f64, f64, f64) {
    let luminance = finite_range(settings.luminance, 0.0, 100.0);
    let luminance_detail = finite_range(settings.luminance_detail, 0.0, 100.0);
    let raw_color = settings.color;
    let color = if !raw_color.is_finite() || raw_color == 0.0 {
        25.0
    } else {
        finite_range(raw_color, 0.0, 100.0)
    };
    let color_detail = finite_range(settings.color_detail, 0.0, 100.0);
    (luminance, luminance_detail, color, color_detail)
}

struct LumaFilter {
    radius: i32,
    sigma_range: f64,
    strength: f64,
    spatial_scale: f64,
}

fn bilateral_luma(
    width: usize,
    height: usize,
    values: &[f64],
    activity: &[f64],
    filter: &LumaFilter,
) -> Vec<f64> {
    let LumaFilter {
        radius,
        sigma_range,
        strength,
        spatial_scale,
    } = *filter;
    if strength <= 0.0 || width == 0 || height == 0 {
        return values.to_vec();
    }
    let mut output = values.to_vec();
    let range_divisor = 2.0 * sigma_range * sigma_range;
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let center = values[y as usize * width + x as usize];
            let mut weighted = 0.0;
            let mut total = 0.0;
            for dy in -radius..=radius {
                let sy = (y + dy).clamp(0, height as i32 - 1) as usize;
                for dx in -radius..=radius {
                    let sx = (x + dx).clamp(0, width as i32 - 1) as usize;
                    let spatial =
                        (-(dx * dx + dy * dy) as f64 / (2.0 * spatial_scale * spatial_scale)).exp();
                    let other = values[sy * width + sx];
                    let diff = other - center;
                    let range = (-(diff * diff) / range_divisor).exp();
                    let weight = spatial * range;
                    weighted += weight * other;
                    total += weight;
                }
            }
            let filtered = if total > 0.0 {
                weighted / total
            } else {
                center
            };
            let index = y as usize * width + x as usize;
            output[index] = center + strength * activity[index] * (filtered - center);
        }
    }
    output
}

struct ChromaFilter {
    radius: i32,
    sigma_range: f64,
    strength: f64,
    spatial_scale: f64,
}

fn bilateral_chroma(
    width: usize,
    height: usize,
    luma_values: &[f64],
    activity: &[f64],
    chroma: [&mut [f64]; 2],
    filter: &ChromaFilter,
) {
    let ChromaFilter {
        radius,
        sigma_range,
        strength,
        spatial_scale,
    } = *filter;
    if strength <= 0.0 || width == 0 || height == 0 {
        return;
    }
    let range_divisor = 2.0 * sigma_range * sigma_range;
    for channel in chroma {
        let source = channel.to_vec();
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let index = y as usize * width + x as usize;
                let center = source[index];
                let center_luma = luma_values[index];
                let mut weighted = 0.0;
                let mut total = 0.0;
                for dy in -radius..=radius {
                    let sy = (y + dy).clamp(0, height as i32 - 1) as usize;
                    for dx in -radius..=radius {
                        let sx = (x + dx).clamp(0, width as i32 - 1) as usize;
                        let spatial = (-(dx * dx + dy * dy) as f64
                            / (2.0 * spatial_scale * spatial_scale))
                            .exp();
                        let other_index = sy * width + sx;
                        let luma_diff = luma_values[other_index] - center_luma;
                        let range = (-(luma_diff * luma_diff) / range_divisor).exp();
                        let weight = spatial * range;
                        weighted += weight * source[other_index];
                        total += weight;
                    }
                }
                let filtered = if total > 0.0 {
                    weighted / total
                } else {
                    center
                };
                channel[index] = center + strength * activity[index] * (filtered - center);
            }
        }
    }
}

fn apply_noise_reduction(image: &mut LinearImage, settings: &NoiseReductionSettings) {
    if image.pixels.is_empty() {
        return;
    }
    let (luminance, luminance_detail, color, color_detail) = noise_values(settings);
    if luminance <= 0.0 && color <= 0.0 {
        return;
    }
    let width = image.width as usize;
    let height = image.height as usize;
    let count = width * height;
    let original: Vec<[f64; 3]> = image.pixels.iter().map(|&pixel| sanitize(pixel)).collect();
    let light: Vec<f64> = original.iter().map(|&pixel| luma(pixel)).collect();
    let mut activity = vec![0.0f64; count];
    for y in 0..height {
        for x in 0..width {
            let range = local_luma_range(&light, width, height, x, y);
            activity[y * width + x] = activity_from_range(range);
        }
    }
    let luma_strength = (luminance / 100.0).clamp(0.0, 1.0) * 0.9;
    let luma_radius = 1 + ((100.0 - luminance_detail) / 100.0 * 1.5).round() as i32;
    let luma_spatial = 0.7 + luminance_detail / 100.0 * 0.8;
    let luma_range = 0.0015 + luminance / 100.0 * 0.025;
    let luma_filter = LumaFilter {
        radius: luma_radius,
        sigma_range: luma_range,
        strength: luma_strength,
        spatial_scale: luma_spatial,
    };
    let denoised_light = bilateral_luma(width, height, &light, &activity, &luma_filter);
    let mut cb = vec![0.0; count];
    let mut cr = vec![0.0; count];
    for index in 0..count {
        let y = light[index];
        cb[index] = original[index][2] - y;
        cr[index] = original[index][0] - y;
    }
    let color_strength = (color / 100.0).clamp(0.0, 1.0) * 0.85;
    let color_radius = 1 + ((100.0 - color_detail) / 100.0 * 1.5).round() as i32;
    let color_spatial = 0.7 + color_detail / 100.0 * 0.8;
    let color_range = 0.02 + color / 100.0 * 0.04;
    let chroma_filter = ChromaFilter {
        radius: color_radius,
        sigma_range: color_range,
        strength: color_strength,
        spatial_scale: color_spatial,
    };
    bilateral_chroma(
        width,
        height,
        &light,
        &activity,
        [&mut cb, &mut cr],
        &chroma_filter,
    );
    for index in 0..count {
        let y = denoised_light[index];
        let blue = y + cb[index];
        let red = y + cr[index];
        let green = if LUMA[1] > 0.0 {
            (y - red * LUMA[0] - blue * LUMA[2]) / LUMA[1]
        } else {
            y
        };
        image.pixels[index][0] = clamp01(red) as f32;
        image.pixels[index][1] = clamp01(green) as f32;
        image.pixels[index][2] = clamp01(blue) as f32;
    }
}

/// Applies reference capture sharpening and luminance/chroma noise reduction.
pub fn apply_reference_sharpening_noise(image: &mut LinearImage, detail: &DetailSettings) {
    if image.pixels.len() != (image.width as usize * image.height as usize) {
        let width = image.width as usize;
        let height = image.height as usize;
        if width == 0 || height == 0 || image.pixels.is_empty() {
            return;
        }
        image.pixels.truncate(width * height);
        if image.pixels.len() < width * height {
            return;
        }
    }
    for pixel in &mut image.pixels {
        let clean = sanitize(*pixel);
        *pixel = [clean[0] as f32, clean[1] as f32, clean[2] as f32];
    }
    let noise_default = detail.noise_reduction == NoiseReductionSettings::default();
    let sharpening_default = detail.sharpening == SharpeningSettings::default();
    if !noise_default {
        apply_noise_reduction(image, &detail.noise_reduction);
    }
    if !sharpening_default {
        apply_sharpening(image, &detail.sharpening);
    }
}
