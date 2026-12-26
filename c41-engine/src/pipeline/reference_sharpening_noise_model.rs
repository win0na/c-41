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

fn reference_sharpen_weights_with_limit(radius: f64, count: usize) -> Vec<f64> {
    if radius == 0.0 {
        let mut weights = vec![0.0; count + 1];
        weights[0] = 1.0;
        return weights;
    }
    let mut total = 1.0;
    for step in 1..=count * 10 {
        let scaled = (step as f64 / radius) / 10.0;
        let value = (-scaled * scaled).exp();
        total += value + value;
    }
    let normalizer = 16384.0 / total;
    let mut quantized = vec![0i32; count + 1];
    let mut used = 0i32;
    for (offset, slot) in quantized.iter_mut().enumerate().take(count + 1).skip(1) {
        let mut sum = 0.0;
        for sample in 0..=10 {
            let scaled = ((sample as f64 - 5.0) + offset as f64 * 10.0) / radius / 10.0;
            let mut value = (-scaled * scaled).exp();
            if sample == 0 || sample == 10 {
                value *= 0.5;
            }
            sum += value;
        }
        let weight = (sum * normalizer + 0.5).floor() as i32;
        *slot = weight;
        used += weight * 2;
    }
    quantized[0] = 16384 - used;
    let mut last = count;
    while last > 0 && quantized[last] == 0 {
        last -= 1;
    }
    quantized[..=last]
        .iter()
        .map(|&value| f64::from(value) / 16384.0)
        .collect()
}

fn reference_sharpen_weights(radius: f64) -> Vec<f64> {
    reference_sharpen_weights_with_limit(radius, 60)
}

fn blur_plane(plane: &[f64], width: usize, height: usize, weights: &[f64]) -> Vec<f64> {
    let radius = weights.len().saturating_sub(1);
    if radius == 0 || width == 0 || height == 0 {
        return plane
            .iter()
            .map(|&value| value * weights.first().copied().unwrap_or(1.0))
            .collect();
    }
    let mut horizontal = vec![0.0f64; width * height];
    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let mut sum = weights[0] * plane[row + x];
            for (offset, &weight) in weights.iter().enumerate().skip(1) {
                if weight == 0.0 {
                    continue;
                }
                let left = x.saturating_sub(offset);
                let right = (x + offset).min(width - 1);
                sum += weight * (plane[row + left] + plane[row + right]);
            }
            horizontal[row + x] = sum;
        }
    }
    let mut output = vec![0.0f64; width * height];
    for y in 0..height {
        for x in 0..width {
            let mut sum = weights[0] * horizontal[y * width + x];
            for (offset, &weight) in weights.iter().enumerate().skip(1) {
                if weight == 0.0 {
                    continue;
                }
                let up = y.saturating_sub(offset);
                let down = (y + offset).min(height - 1);
                sum += weight * (horizontal[up * width + x] + horizontal[down * width + x]);
            }
            output[y * width + x] = sum;
        }
    }
    output
}

fn neighborhood_min_max(plane: &[f64], width: usize, height: usize) -> (Vec<f64>, Vec<f64>) {
    let count = width * height;
    let mut minimum = vec![0.0f64; count];
    let mut maximum = vec![0.0f64; count];
    for y in 0..height {
        let up = y.saturating_sub(1);
        let down = (y + 1).min(height - 1);
        for x in 0..width {
            let left = x.saturating_sub(1);
            let right = (x + 1).min(width - 1);
            let mut low = plane[y * width + x];
            let mut high = low;
            for sy in [up, y, down] {
                for sx in [left, x, right] {
                    let value = plane[sy * width + sx];
                    low = low.min(value);
                    high = high.max(value);
                }
            }
            minimum[y * width + x] = low;
            maximum[y * width + x] = high;
        }
    }
    (minimum, maximum)
}

fn encode_sharpen_channel(linear: f64) -> f64 {
    linear.clamp(0.0, 1.0).powf(5.0 / 9.0)
}

fn decode_sharpen_channel(encoded: f64) -> f64 {
    encoded.clamp(0.0, 1.0).powf(1.8)
}

fn apply_sharpening(image: &mut LinearImage, settings: &SharpeningSettings) {
    if image.pixels.is_empty() {
        return;
    }
    let width = image.width as usize;
    let height = image.height as usize;
    let count = width * height;
    let all_zero = settings.amount == 0.0
        && settings.detail == 0.0
        && settings.masking == 0.0
        && settings.threshold == 0.0
        && (settings.radius - 1.0).abs() < 1.0e-6;
    let amount = if all_zero {
        40.0
    } else {
        finite_range(settings.amount, 0.0, 150.0)
    };
    let radius = if all_zero {
        1.0
    } else {
        finite_range(settings.radius, 0.5, 3.0)
    };
    let detail = if all_zero {
        25.0
    } else {
        finite_range(settings.detail, 0.0, 100.0)
    };
    let masking = if all_zero {
        0.0
    } else {
        finite_range(settings.masking, 0.0, 100.0)
    };
    let sharpness = amount * 0.01;
    if sharpness <= 0.0 {
        return;
    }
    let detail = (detail * 0.01).clamp(0.0, 1.0);
    let masking_fraction = (masking * 0.01).clamp(0.0, 1.0);
    let radius_int = (radius * 10.0).round();
    let blur_scale = ((radius_int - 5.0) / 25.0) * 2.2 + 0.8;
    let main_sigma = blur_scale.max(0.5);
    let big_sigma = 0.3f64.max(0.3 * blur_scale).max(0.5) * 1.0;
    let main_weights = reference_sharpen_weights(main_sigma);
    let big_weights = reference_sharpen_weights(big_sigma);
    let v77 = 5.2;
    let gain = (main_weights[0] + main_weights[1]) * v77 * sharpness;
    let v48 = 1.0 + 2.0 * v77 * sharpness;
    let z_factor = (v48 - 1.0) * detail + 1.0;
    let blend = detail * 0.67 + 0.33;

    let mut encoded_rgb = vec![[0.0f64; 3]; count];
    let mut y1 = vec![0.0f64; count];
    for index in 0..count {
        let pixel = image.pixels[index];
        let red = f64::from(pixel[0]).clamp(0.0, 1.0);
        let green = f64::from(pixel[1]).clamp(0.0, 1.0);
        let blue = f64::from(pixel[2]).clamp(0.0, 1.0);
        let luma_linear = (0.288086 * red + 0.711914 * green).clamp(0.0, 1.0);
        y1[index] = encode_sharpen_channel(luma_linear);
        encoded_rgb[index] = [
            encode_sharpen_channel(red),
            encode_sharpen_channel(green),
            encode_sharpen_channel(blue),
        ];
    }

    let edge_factor = if masking > 0.0 {
        let edge_span = 3.0 * main_sigma;
        let first_sigma = 0.3f64.max(0.5 * edge_span);
        let second_sigma = 0.3f64.max(edge_span - first_sigma);
        let first_weights = reference_sharpen_weights_with_limit(first_sigma, 31);
        let second_weights = reference_sharpen_weights_with_limit(second_sigma, 31);
        let smoothed = blur_plane(&y1, width, height, &first_weights);
        let (low, high) = neighborhood_min_max(&smoothed, width, height);
        let first_sum = first_weights[0] + first_weights.get(1).copied().unwrap_or(0.0);
        let second_sum = second_weights[0] + second_weights.get(1).copied().unwrap_or(0.0);
        let base = 0.95 - 0.8 * masking_fraction;
        let edge_scale = (base * 8.0) / (1.0 - base);
        let slope = edge_scale / (first_sum * second_sum);
        let mut edge_mask = vec![0.0f64; count];
        for index in 0..count {
            let range = (high[index] - low[index]).max(0.0);
            let curved = slope * range / (1.0 + (slope - 1.0) * range);
            let first = curved * (2.0 - curved);
            let shaped = first * (2.0 - first);
            edge_mask[index] = (shaped * shaped * shaped * shaped * shaped).clamp(0.0, 1.0);
        }
        let blurred_mask = blur_plane(&edge_mask, width, height, &second_weights);
        let remaining = (1.0 - masking_fraction) * 10.0;
        let floor = if remaining > 9.0 {
            (remaining - 9.0) * (remaining - 9.0)
        } else {
            0.0
        };
        blurred_mask
            .into_iter()
            .map(|value| (value + floor * (1.0 - value)).clamp(0.0, 1.0))
            .collect()
    } else {
        vec![1.0f64; count]
    };

    let mut y2 = y1.clone();
    for pass in 0..4usize {
        let blurred = blur_plane(&y2, width, height, &main_weights);
        let pass_gain = gain / (4.0 - pass as f64);
        for index in 0..count {
            let value = y1[index] + pass_gain * (y2[index] - blurred[index]);
            y2[index] = value.clamp(0.0, 1.0);
        }
    }
    let main_blur = blur_plane(&y1, width, height, &main_weights);
    let big_blur = blur_plane(&y1, width, height, &big_weights);
    let mut y3 = vec![0.0f64; count];
    for index in 0..count {
        let value = y1[index] + gain * (big_blur[index] - main_blur[index]);
        y3[index] = value.clamp(0.0, 1.0);
    }
    let (minimum, maximum) = neighborhood_min_max(&big_blur, width, height);
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            let base_y1 = y1[index];
            let mixed = y3[index] + detail * (y2[index] - y3[index]);
            let mid = 0.5 * (maximum[index] + minimum[index]);
            let half = 0.5 * (maximum[index] - minimum[index]) * z_factor;
            let clamped = mixed.clamp(mid - half, mid + half);
            let new_y = clamped + blend * (mixed - clamped);
            let delta = new_y - base_y1;
            let rgb = encoded_rgb[index];
            let spread = (rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2])).abs();
            let neutral = 1.0 - ((spread - 0.01) / 0.03).clamp(0.0, 1.0);
            let low_mid = ((0.60 - base_y1) / 0.05).clamp(0.0, 1.0);
            let small = (-(delta / 0.0008).powi(2)).exp() * neutral * low_mid;
            let diff = delta * (1.0 + 0.5 * small) / (1.0 + 3.0 * delta.abs());
            let clipped = base_y1 + diff;
            let shadow = (5.882_352_829 * base_y1.min(clipped) - 0.176_470_593).clamp(0.0, 1.0);
            let highlight = (-8.333_333_015 * base_y1 + 8.083_333_015).clamp(0.0, 1.0);
            let roll = shadow * highlight * edge_factor[index];
            let factor = if base_y1 > 0.0 {
                1.0 + roll * (clipped / base_y1 - 1.0)
            } else {
                1.0 - roll
            };
            let pixel = &mut image.pixels[index];
            for channel in 0..3 {
                let encoded = (encoded_rgb[index][channel] * factor).clamp(0.0, 1.0);
                pixel[channel] = decode_sharpen_channel(encoded) as f32;
            }
        }
    }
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

fn noise_values(settings: &NoiseReductionSettings) -> (f64, f64, f64, f64) {
    let luminance = finite_range(settings.luminance, 0.0, 100.0);
    let raw_luminance_detail = settings.luminance_detail;
    let luminance_detail = if !raw_luminance_detail.is_finite() || raw_luminance_detail == 0.0 {
        50.0
    } else {
        finite_range(raw_luminance_detail, 0.0, 100.0)
    };
    let raw_color = settings.color;
    let color = if !raw_color.is_finite() || raw_color == 0.0 {
        25.0
    } else {
        finite_range(raw_color, 0.0, 100.0)
    };
    let raw_color_detail = settings.color_detail;
    let color_detail = if !raw_color_detail.is_finite() || raw_color_detail == 0.0 {
        50.0
    } else {
        finite_range(raw_color_detail, 0.0, 100.0)
    };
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

fn srgb_linearize(value: f64) -> f64 {
    let value = clamp01(value);
    if value <= 0.040_449_936 {
        value / 12.92
    } else {
        ((value + 0.055) * 0.947_867_298_6).powf(2.4)
    }
}

fn noise_filter_radius(sigma: f64) -> usize {
    if sigma <= 0.0 || sigma.is_nan() {
        return 1;
    }
    let count = (sigma * 4.0 + 0.5).floor().max(1.0) as usize;
    let mut total = 1.0;
    for step in 1..=count * 10 {
        let scaled = (step as f64 / sigma) / 10.0;
        total += 2.0 * (-scaled * scaled).exp();
    }
    let normalizer = 16384.0 / total;
    let mut taps = vec![0i32; count + 1];
    let mut used = 0i32;
    for (tap, slot) in taps.iter_mut().enumerate().take(count + 1).skip(1) {
        let mut sum = 0.0;
        for sample in 0..=10 {
            let scaled = ((sample as f64 - 5.0) + tap as f64 * 10.0) / sigma / 10.0;
            let mut weight = (-scaled * scaled).exp();
            if sample == 0 || sample == 10 {
                weight *= 0.5;
            }
            sum += weight;
        }
        let value = (sum * normalizer + 0.5).floor() as i32;
        *slot = value;
        used += value;
    }
    taps[0] = 16384 - 2 * used;
    let mut last = count;
    while last > 0 && taps[last] == 0 {
        last -= 1;
    }
    last.max(1)
}

fn median3x3_plane(plane: &[f64], width: usize, height: usize) -> Vec<f64> {
    let mut output = vec![0.0f64; plane.len()];
    for y in 0..height {
        let up = y.saturating_sub(1);
        let down = (y + 1).min(height - 1);
        for x in 0..width {
            let left = x.saturating_sub(1);
            let right = (x + 1).min(width - 1);
            let mut values = [0.0f64; 9];
            let mut index = 0;
            for sy in [up, y, down] {
                for sx in [left, x, right] {
                    values[index] = plane[sy * width + sx];
                    index += 1;
                }
            }
            values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            output[y * width + x] = values[4];
        }
    }
    output
}

fn coring_plane(plane: &mut [f64], sigma: f64) {
    if sigma <= 0.0 || sigma.is_nan() {
        return;
    }
    const TABLE_SIZE: usize = 4096;
    let exponent = -1.0 / (sigma * sigma);
    let mut table = [0.0f64; TABLE_SIZE + 1];
    for (index, slot) in table.iter_mut().enumerate() {
        let x = index as f64 / TABLE_SIZE as f64 - 0.5;
        *slot = clamp01(1.0 - (x * x * exponent).exp());
    }
    for value in plane {
        let position = clamp01(*value + 0.5) * TABLE_SIZE as f64;
        let mut index = position.floor() as usize;
        let fraction = if index >= TABLE_SIZE {
            index = TABLE_SIZE - 1;
            1.0
        } else {
            position - index as f64
        };
        let factor = table[index] * (1.0 - fraction) + table[index + 1] * fraction;
        *value *= factor;
    }
}

struct ChromaBilateral {
    radius: usize,
    guide_coeff: f64,
    first_coeff: f64,
    second_coeff: f64,
    spatial_coeff: f64,
    detail: f64,
}

fn bilateral_chroma_axis(
    guide: &[f64],
    first: &[f64],
    second: &[f64],
    width: usize,
    height: usize,
    filter: &ChromaBilateral,
    horizontal: bool,
) -> (Vec<f64>, Vec<f64>) {
    let radius = filter.radius;
    let mut out_first = first.to_vec();
    let mut out_second = second.to_vec();
    if width == 0 || height == 0 {
        return (out_first, out_second);
    }
    let mut spatial = vec![0.0f64; 2 * radius + 1];
    for (slot, offset) in (-(radius as i32)..=radius as i32).enumerate() {
        let d2 = f64::from(offset * offset) * filter.spatial_coeff;
        spatial[slot] = 0.2 * ((1.0 - d2) * filter.detail + d2);
    }
    let outer_count = if horizontal { height } else { width };
    let inner_count = if horizontal { width } else { height };
    for outer in 0..outer_count {
        for inner in 0..inner_count {
            let (x, y) = if horizontal {
                (inner, outer)
            } else {
                (outer, inner)
            };
            let center = y * width + x;
            let guide_center = guide[center];
            let first_center = first[center];
            let second_center = second[center];
            let mut total = 1.0;
            let mut sum_first = first_center;
            let mut sum_second = second_center;
            for offset in -(radius as i32)..=radius as i32 {
                if offset == 0 {
                    continue;
                }
                let neighbor_x = if horizontal {
                    inner as i32 + offset
                } else {
                    outer as i32
                };
                let neighbor_y = if horizontal {
                    outer as i32
                } else {
                    inner as i32 + offset
                };
                let guide_n = sample_linear_extend(guide, width, height, neighbor_x, neighbor_y);
                let first_n = sample_linear_extend(first, width, height, neighbor_x, neighbor_y);
                let second_n = sample_linear_extend(second, width, height, neighbor_x, neighbor_y);
                let dg = guide_n - guide_center;
                let d1 = first_n - first_center;
                let d2 = second_n - second_center;
                let t = 1.0
                    + spatial[(offset + radius as i32) as usize]
                        * (filter.guide_coeff * dg * dg
                            + filter.first_coeff * d1 * d1
                            + filter.second_coeff * d2 * d2);
                let weight = t.clamp(0.0, 1.0);
                let weight = weight * weight * weight;
                total += weight;
                sum_first += weight * first_n;
                sum_second += weight * second_n;
            }
            if total > 0.0 {
                out_first[center] = sum_first / total;
                out_second[center] = sum_second / total;
            }
        }
    }
    (out_first, out_second)
}

fn sample_linear_extend(plane: &[f64], width: usize, height: usize, x: i32, y: i32) -> f64 {
    if width == 0 || height == 0 {
        return 0.0;
    }
    let row_value = |row: usize, x: i32| -> f64 {
        let base = row * width;
        if width == 1 {
            return plane[base];
        }
        if x < 0 {
            plane[base] + (x as f64) * (plane[base + 1] - plane[base])
        } else if x >= width as i32 {
            let k = (x - width as i32 + 1) as f64;
            plane[base + width - 1] + k * (plane[base + width - 1] - plane[base + width - 2])
        } else {
            plane[base + x as usize]
        }
    };
    if height == 1 {
        return row_value(0, x);
    }
    let (r0, r1, k) = if y < 0 {
        (0usize, 1usize, y as f64)
    } else if y >= height as i32 {
        (height - 1, height - 2, (y - height as i32 + 1) as f64)
    } else {
        return row_value(y as usize, x);
    };
    row_value(r0, x) + k * (row_value(r0, x) - row_value(r1, x))
}

fn downsample_half(source: &[f64], width: usize, height: usize) -> (usize, usize, Vec<f64>) {
    const K: [f64; 5] = [0.05, 0.25, 0.4, 0.25, 0.05];
    let cw = width.div_ceil(2);
    let ch = height.div_ceil(2);
    let mut out = vec![0.0; cw * ch];
    for cy in 0..ch {
        for cx in 0..cw {
            let mut sum = 0.0;
            for (dy, &ky) in K.iter().enumerate() {
                let sy = 2 * cy as i32 + dy as i32 - 2;
                for (dx, &kx) in K.iter().enumerate() {
                    let sx = 2 * cx as i32 + dx as i32 - 2;
                    sum += ky * kx * sample_linear_extend(source, width, height, sx, sy);
                }
            }
            out[cy * cw + cx] = sum;
        }
    }
    (cw, ch, out)
}

fn interpolate_chroma(
    coarse: &[f64],
    cw: usize,
    ch: usize,
    width: usize,
    height: usize,
) -> Vec<f64> {
    let mut out = vec![0.0; width * height];
    let sample = |cx: i32, cy: i32| -> f64 { sample_linear_extend(coarse, cw, ch, cx, cy) };
    const CENTER: f64 = 10484.0 / 16384.0;
    const AXIAL: f64 = 1311.0 / 16384.0;
    const DIAG: f64 = 164.0 / 16384.0;
    const MAIN: f64 = 6554.0 / 16384.0;
    const SIDE: f64 = 819.0 / 16384.0;
    for y in 0..height {
        let cy = (y / 2) as i32;
        let odd_y = (y & 1) != 0;
        for x in 0..width {
            let cx = (x / 2) as i32;
            let odd_x = (x & 1) != 0;
            let value = match (odd_x, odd_y) {
                (false, false) => {
                    CENTER * sample(cx, cy)
                        + AXIAL
                            * (sample(cx - 1, cy)
                                + sample(cx + 1, cy)
                                + sample(cx, cy - 1)
                                + sample(cx, cy + 1))
                        + DIAG
                            * (sample(cx - 1, cy - 1)
                                + sample(cx + 1, cy - 1)
                                + sample(cx - 1, cy + 1)
                                + sample(cx + 1, cy + 1))
                }
                (true, false) => {
                    MAIN * (sample(cx, cy) + sample(cx + 1, cy))
                        + SIDE
                            * (sample(cx, cy - 1)
                                + sample(cx + 1, cy - 1)
                                + sample(cx, cy + 1)
                                + sample(cx + 1, cy + 1))
                }
                (false, true) => {
                    MAIN * (sample(cx, cy) + sample(cx, cy + 1))
                        + SIDE
                            * (sample(cx - 1, cy)
                                + sample(cx - 1, cy + 1)
                                + sample(cx + 1, cy)
                                + sample(cx + 1, cy + 1))
                }
                (true, true) => {
                    0.25 * (sample(cx, cy)
                        + sample(cx + 1, cy)
                        + sample(cx, cy + 1)
                        + sample(cx + 1, cy + 1))
                }
            };
            out[y * width + x] = value;
        }
    }
    out
}

fn ycc_from_working(pixel: [f64; 3]) -> [f64; 3] {
    let red = pixel[0];
    let green = pixel[1];
    let blue = pixel[2];
    [
        0.391_946_680_206 * red + 0.395_725_940_493 * green + 0.212_327_379_301 * blue,
        0.5 * red - 0.325_403_979_891 * green - 0.174_596_020_110 * blue,
        -0.248_800_497_761 * red - 0.251_199_502_239 * green + 0.5 * blue,
    ]
}

fn working_from_ycc(ycc: [f64; 3]) -> [f64; 3] {
    let luma = ycc[0];
    let first = ycc[1];
    let second = ycc[2];
    [
        luma + 1.216_106_639_587_030_1 * first,
        luma - 1.204_492_582_842_580_8 * first - 0.845_253_981_034_146_7 * second,
        luma + 1.575_345_241_397_361_9 * second,
    ]
}

fn phase_base_at(lp: &[[f64; 3]], lp_width: usize, sy: i32, sx: i32) -> [f64; 3] {
    let jy = sy.div_euclid(2) + 20;
    let jx = sx.div_euclid(2) + 20;
    let py = sy.rem_euclid(2) as usize;
    let px = sx.rem_euclid(2) as usize;
    let at = |y: i32, x: i32| -> [f64; 3] { lp[(y as usize) * lp_width + x as usize] };
    let center = at(jy, jx);
    let north = at(jy - 1, jx);
    let south = at(jy + 1, jx);
    let west = at(jy, jx - 1);
    let east = at(jy, jx + 1);
    let north_east = at(jy - 1, jx + 1);
    let north_west = at(jy - 1, jx - 1);
    let south_east = at(jy + 1, jx + 1);
    let south_west = at(jy + 1, jx - 1);
    let mut out = [0.0f64; 3];
    for channel in 0..3 {
        out[channel] = match (py, px) {
            (0, 0) => {
                0.639_893 * center[channel]
                    + 0.080_017 * (north[channel] + south[channel] + east[channel] + west[channel])
                    + 0.010_010
                        * (north_west[channel]
                            + north_east[channel]
                            + south_west[channel]
                            + south_east[channel])
            }
            (0, 1) => {
                0.400_024 * (center[channel] + east[channel])
                    + 0.049_988
                        * (north[channel]
                            + north_east[channel]
                            + south[channel]
                            + south_east[channel])
            }
            (1, 0) => {
                0.400_024 * (center[channel] + south[channel])
                    + 0.049_988
                        * (west[channel]
                            + east[channel]
                            + south_west[channel]
                            + south_east[channel])
            }
            _ => 0.25 * (center[channel] + east[channel] + south[channel] + south_east[channel]),
        };
    }
    out
}

fn chroma_highpass_is_negligible(pixels: &[[f32; 3]], width: usize, height: usize) -> bool {
    let count = width * height;
    if count == 0 {
        return true;
    }
    let mut guide = vec![0.0f64; count];
    let mut first = vec![0.0f64; count];
    let mut second = vec![0.0f64; count];
    for index in 0..count {
        let pixel = pixels[index];
        let red = f64::from(pixel[0]);
        let green = f64::from(pixel[1]);
        let blue = f64::from(pixel[2]);
        guide[index] =
            0.391_946_680_206 * red + 0.395_725_940_493 * green + 0.212_327_379_301 * blue;
        first[index] = 0.5 * red - 0.325_403_979_891 * green - 0.174_596_020_110 * blue;
        second[index] = -0.248_800_497_761 * red - 0.251_199_502_239 * green + 0.5 * blue;
    }
    let (coarse_width, coarse_height, _) = downsample_half(&guide, width, height);
    let (_, _, coarse_first) = downsample_half(&first, width, height);
    let (_, _, coarse_second) = downsample_half(&second, width, height);
    let up_first = interpolate_chroma(&coarse_first, coarse_width, coarse_height, width, height);
    let up_second = interpolate_chroma(&coarse_second, coarse_width, coarse_height, width, height);
    let mut magnitudes = Vec::with_capacity(count * 2);
    for index in 0..count {
        magnitudes.push((0.5 * (first[index] - up_first[index])).abs());
        magnitudes.push((0.5 * (second[index] - up_second[index])).abs());
    }
    let middle = magnitudes.len() / 2;
    if middle >= magnitudes.len() {
        return true;
    }
    magnitudes.select_nth_unstable_by(middle, |a, b| a.total_cmp(b));
    magnitudes[middle] < 0.001
}

fn apply_reference_chroma_denoise(
    pixels: &mut [[f32; 3]],
    width: usize,
    height: usize,
    color: f64,
    color_detail: f64,
) {
    let color_fraction = (color / 100.0).clamp(0.0, 1.0);
    if color_fraction <= 0.0 || width == 0 || height == 0 {
        return;
    }
    if chroma_highpass_is_negligible(pixels, width, height) {
        return;
    }
    let detail_fraction = (color_detail / 100.0).clamp(0.0, 1.0);
    let count = width * height;
    let radius = 17usize;
    let a9 = 1.0 / 144.0;
    let q = if detail_fraction <= 0.040_449_936 {
        detail_fraction / 12.92
    } else {
        ((detail_fraction + 0.055) * 0.947_867_298_578_199_1).powf(2.4)
    };
    let color_scale = (0.25 / color_fraction).powi(2);
    let detail_scale = (0.75 / (1.25 - detail_fraction)).powi(2);
    let scales = [
        -10_724.288 * color_scale,
        -18_246.548 * color_scale,
        -6_303.129 * color_scale,
    ];
    let thresholds = [-402_664.5 * detail_scale, -139_097.3 * detail_scale];
    let mut full = vec![[0.0f64; 3]; count];
    for index in 0..count {
        let pixel = pixels[index];
        full[index] = ycc_from_working([
            f64::from(pixel[0]),
            f64::from(pixel[1]),
            f64::from(pixel[2]),
        ]);
    }
    let lp_width = width.div_ceil(2) + 39;
    let lp_height = height.div_ceil(2) + 39;
    let kernel = [0.05f64, 0.25, 0.4, 0.25, 0.05];
    let mut lp = vec![[0.0f64; 3]; lp_width * lp_height];
    for jy in 0..lp_height {
        let center_y = 2 * jy as i32 - 40;
        for jx in 0..lp_width {
            let center_x = 2 * jx as i32 - 40;
            let mut accumulation = [0.0f64; 3];
            for (dy, wy) in kernel.iter().enumerate() {
                let y = (center_y + dy as i32 - 2).clamp(0, height as i32 - 1) as usize;
                for (dx, wx) in kernel.iter().enumerate() {
                    let x = (center_x + dx as i32 - 2).clamp(0, width as i32 - 1) as usize;
                    let weight = wy * wx;
                    let source = full[y * width + x];
                    for channel in 0..3 {
                        accumulation[channel] += weight * source[channel];
                    }
                }
            }
            lp[jy * lp_width + jx] = accumulation;
        }
    }
    let hp_width = width + 10;
    let hp_height = height + 10;
    let mut high_pass = vec![[0.0f64; 2]; hp_width * hp_height];
    for d_y in 0..hp_height {
        let source_y = d_y as i32 - 6;
        let clamped_y = source_y.clamp(0, height as i32 - 1) as usize;
        for d_x in 0..hp_width {
            let source_x = d_x as i32 - 6;
            let clamped_x = source_x.clamp(0, width as i32 - 1) as usize;
            let base = phase_base_at(&lp, lp_width, source_y, source_x);
            let source = full[clamped_y * width + clamped_x];
            high_pass[d_y * hp_width + d_x] = [
                0.5 + 0.5 * (source[1] - base[1]),
                0.5 + 0.5 * (source[2] - base[2]),
            ];
        }
    }
    let mut ranked = vec![[0.0f64; 2]; count];
    for y in 0..height {
        for x in 0..width {
            for channel in 0..2 {
                let mut values = [0.0f64; 9];
                let mut slot = 0usize;
                for dy in 0..3 {
                    for dx in 0..3 {
                        values[slot] = high_pass[(y + 5 + dy) * hp_width + (x + 5 + dx)][channel];
                        slot += 1;
                    }
                }
                values.sort_by(|a, b| a.total_cmp(b));
                let median = values[4];
                let saturated = median.clamp(0.0, 1.0);
                let delta = saturated - 0.5;
                let factor = (1.0 - (delta * delta * thresholds[channel]).exp()).max(0.0);
                ranked[y * width + x][channel] = 0.5 + (median - 0.5) * factor;
            }
        }
    }
    let final_min = 19i32;
    let final_max_y = 20 + (height as i32 - 1).div_euclid(2) + 1;
    let final_max_x = 20 + (width as i32 - 1).div_euclid(2) + 1;
    let r_min = final_min - radius as i32;
    let r_max = final_max_y + radius as i32;
    let temp_rows = (r_max - r_min + 1) as usize;
    let final_cols = (final_max_x - final_min + 1) as usize;
    let mut ring = [0.0f64; 18];
    for (k, value) in ring.iter_mut().enumerate() {
        let offset = k as f64;
        let scaled = offset * offset * a9;
        *value = 0.2 * (scaled + (1.0 - scaled) * q);
    }
    let mut horizontal = vec![[0.0f64; 3]; temp_rows * final_cols];
    for (row_index, center_y) in (r_min..=r_max).enumerate() {
        for (column_index, center_x) in (final_min..=final_max_x).enumerate() {
            let center = lp[center_y as usize * lp_width + center_x as usize];
            let guide = center[0];
            let first = center[1];
            let second = center[2];
            let mut numerator_first = first;
            let mut denominator_first = 1.0f64;
            let mut numerator_second = second;
            let mut denominator_second = 1.0f64;
            for (k, weight) in ring.iter().enumerate() {
                for sign in [-1i32, 1] {
                    let neighbor_x = center_x + sign * k as i32;
                    let neighbor = lp[center_y as usize * lp_width + neighbor_x as usize];
                    let delta_guide = guide - neighbor[0];
                    let delta_first = first - neighbor[1];
                    let delta_second = second - neighbor[2];
                    let guide_weight = (1.0 + scales[0] * delta_guide * delta_guide)
                        .max(0.0)
                        .powi(3);
                    let first_weight = (1.0 + scales[1] * delta_first * delta_first)
                        .max(0.0)
                        .powi(3);
                    let second_weight = (1.0 + scales[2] * delta_second * delta_second)
                        .max(0.0)
                        .powi(3);
                    let weight_first = weight * guide_weight * first_weight;
                    let weight_second = weight * guide_weight * second_weight;
                    numerator_first += weight_first * neighbor[1];
                    denominator_first += weight_first;
                    numerator_second += weight_second * neighbor[2];
                    denominator_second += weight_second;
                }
            }
            horizontal[row_index * final_cols + column_index] = [
                guide,
                numerator_first / denominator_first,
                numerator_second / denominator_second,
            ];
        }
    }
    let mut low_pass_filtered = vec![[0.0f64; 3]; lp_width * lp_height];
    for center_y in final_min..=final_max_y {
        let center_row = (center_y - r_min) as usize;
        for (column_index, center_x) in (final_min..=final_max_x).enumerate() {
            let center = horizontal[center_row * final_cols + column_index];
            let guide = center[0];
            let first = center[1];
            let second = center[2];
            let mut numerator_first = first;
            let mut denominator_first = 1.0f64;
            let mut numerator_second = second;
            let mut denominator_second = 1.0f64;
            for (k, weight) in ring.iter().enumerate() {
                for sign in [-1i32, 1] {
                    let neighbor_row = (center_row as i32 + sign * k as i32) as usize;
                    let neighbor = horizontal[neighbor_row * final_cols + column_index];
                    let delta_guide = guide - neighbor[0];
                    let delta_first = first - neighbor[1];
                    let delta_second = second - neighbor[2];
                    let guide_weight = (1.0 + scales[0] * delta_guide * delta_guide)
                        .max(0.0)
                        .powi(3);
                    let first_weight = (1.0 + scales[1] * delta_first * delta_first)
                        .max(0.0)
                        .powi(3);
                    let second_weight = (1.0 + scales[2] * delta_second * delta_second)
                        .max(0.0)
                        .powi(3);
                    let weight_first = weight * guide_weight * first_weight;
                    let weight_second = weight * guide_weight * second_weight;
                    numerator_first += weight_first * neighbor[1];
                    denominator_first += weight_first;
                    numerator_second += weight_second * neighbor[2];
                    denominator_second += weight_second;
                }
            }
            low_pass_filtered[center_y as usize * lp_width + center_x as usize] = [
                guide,
                numerator_first / denominator_first,
                numerator_second / denominator_second,
            ];
        }
    }
    for y in 0..height {
        for x in 0..width {
            let base = phase_base_at(&low_pass_filtered, lp_width, y as i32, x as i32);
            let high = ranked[y * width + x];
            let filtered = [full[y * width + x][0], base[1], base[2]];
            let chroma = [
                filtered[0],
                filtered[1] + (2.0 * high[0] - 1.0),
                filtered[2] + (2.0 * high[1] - 1.0),
            ];
            let output = working_from_ycc(chroma);
            let index = y * width + x;
            pixels[index] = [
                clamp01(output[0]) as f32,
                clamp01(output[1]) as f32,
                clamp01(output[2]) as f32,
            ];
        }
    }
}

#[allow(dead_code)]
fn apply_reference_chroma_denoise_legacy(
    pixels: &mut [[f32; 3]],
    width: usize,
    height: usize,
    color: f64,
    color_detail: f64,
) {
    let color_fraction = (color / 100.0).clamp(0.0, 1.0);
    if color_fraction <= 0.0 || width == 0 || height == 0 {
        return;
    }
    let detail_fraction = (color_detail / 100.0).clamp(0.0, 1.0);
    let count = width * height;
    let mut guide = vec![0.0f64; count];
    let mut first = vec![0.0f64; count];
    let mut second = vec![0.0f64; count];
    for index in 0..count {
        let pixel = pixels[index];
        let red = f64::from(pixel[0]);
        let green = f64::from(pixel[1]);
        let blue = f64::from(pixel[2]);
        let y = 0.391_946_680_206 * red + 0.395_725_940_493 * green + 0.212_327_379_301 * blue;
        guide[index] = y;
        first[index] = 0.5 * red - 0.325_403_979_891 * green - 0.174_596_020_110 * blue;
        second[index] = -0.248_800_497_761 * red - 0.251_199_502_239 * green + 0.5 * blue;
    }
    let (cw, ch, coarse_y) = downsample_half(&guide, width, height);
    let (_, _, coarse_c1) = downsample_half(&first, width, height);
    let (_, _, coarse_c2) = downsample_half(&second, width, height);
    let up_c1 = interpolate_chroma(&coarse_c1, cw, ch, width, height);
    let up_c2 = interpolate_chroma(&coarse_c2, cw, ch, width, height);
    let mut residual1: Vec<f64> = (0..count).map(|i| 0.5 * (first[i] - up_c1[i])).collect();
    let mut residual2: Vec<f64> = (0..count).map(|i| 0.5 * (second[i] - up_c2[i])).collect();
    let mut magnitudes: Vec<f64> = residual1
        .iter()
        .chain(residual2.iter())
        .map(|value| value.abs())
        .collect();
    let middle = magnitudes.len() / 2;
    if middle < magnitudes.len() {
        magnitudes.select_nth_unstable_by(middle, |a, b| a.total_cmp(b));
        if magnitudes[middle] < 0.001 {
            return;
        }
    }
    residual1 = median3x3_plane(&residual1, width, height);
    residual2 = median3x3_plane(&residual2, width, height);
    let sigma = 0.006 * 0.5 * (1.25 - detail_fraction);
    coring_plane(&mut residual1, sigma);
    coring_plane(&mut residual2, sigma);
    let radius = noise_filter_radius(6.0);
    let range = 2.0 * color_fraction * 0.006;
    let range_coeff = -1.0 / (range * range);
    let filter = ChromaBilateral {
        radius,
        guide_coeff: range_coeff,
        first_coeff: range_coeff,
        second_coeff: range_coeff,
        spatial_coeff: 1.0 / 144.0,
        detail: srgb_linearize(detail_fraction),
    };
    let horizontal =
        bilateral_chroma_axis(&coarse_y, &coarse_c1, &coarse_c2, cw, ch, &filter, true);
    let coarse_filtered = bilateral_chroma_axis(
        &coarse_y,
        &horizontal.0,
        &horizontal.1,
        cw,
        ch,
        &filter,
        false,
    );
    let filtered_up1: Vec<f64> = interpolate_chroma(&coarse_filtered.0, cw, ch, width, height)
        .into_iter()
        .map(|value| 0.25 * value)
        .collect();
    let filtered_up2: Vec<f64> = interpolate_chroma(&coarse_filtered.1, cw, ch, width, height)
        .into_iter()
        .map(|value| 0.25 * value)
        .collect();
    for index in 0..count {
        let y = guide[index];
        let c1 = 2.0 * residual1[index] + 4.0 * filtered_up1[index];
        let c2 = 2.0 * residual2[index] + 4.0 * filtered_up2[index];
        let red = y + 1.216_106_639_587_030_1 * c1;
        let green = y - 1.204_492_582_842_580_8 * c1 - 0.845_253_981_034_146_7 * c2;
        let blue = y + 1.575_345_241_397_361_9 * c2;
        pixels[index] = [
            clamp01(red) as f32,
            clamp01(green) as f32,
            clamp01(blue) as f32,
        ];
    }
}

fn prepare_image(image: &mut LinearImage) -> bool {
    if image.pixels.len() != (image.width as usize * image.height as usize) {
        let width = image.width as usize;
        let height = image.height as usize;
        if width == 0 || height == 0 || image.pixels.is_empty() {
            return false;
        }
        image.pixels.truncate(width * height);
        if image.pixels.len() < width * height {
            return false;
        }
    }
    for pixel in &mut image.pixels {
        let clean = sanitize(*pixel);
        *pixel = [clean[0] as f32, clean[1] as f32, clean[2] as f32];
    }
    true
}

fn apply_noise_reduction_raw(image: &mut LinearImage, settings: &NoiseReductionSettings) {
    let (luminance, luminance_detail, color, color_detail) = noise_values(settings);
    if luminance <= 0.0 && color <= 0.0 {
        return;
    }
    let width = image.width as usize;
    let height = image.height as usize;
    let count = width * height;
    if color > 0.0 {
        apply_reference_chroma_denoise(&mut image.pixels, width, height, color, color_detail);
    }
    if luminance <= 0.0 {
        return;
    }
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
    for index in 0..count {
        let delta = denoised_light[index] - light[index];
        for (channel, value) in original[index].iter().enumerate() {
            image.pixels[index][channel] = clamp01(*value + delta) as f32;
        }
    }
}

/// Applies reference linear-working chroma/luminance noise reduction.
pub fn apply_reference_noise_reduction(image: &mut LinearImage, settings: &NoiseReductionSettings) {
    if prepare_image(image) {
        apply_noise_reduction_raw(image, settings);
    }
}

/// Applies reference late capture sharpening.
pub fn apply_reference_sharpening(image: &mut LinearImage, settings: &SharpeningSettings) {
    if prepare_image(image) {
        apply_sharpening(image, settings);
    }
}

/// Applies reference capture sharpening and luminance/chroma noise reduction.
pub fn apply_reference_sharpening_noise(image: &mut LinearImage, detail: &DetailSettings) {
    if !prepare_image(image) {
        return;
    }
    apply_noise_reduction_raw(image, &detail.noise_reduction);
    apply_sharpening(image, &detail.sharpening);
}
