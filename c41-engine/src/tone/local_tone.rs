//! Deterministic luminance-based local contrast.

use crate::tone::math::{
    decode_display_f64, encode_display_f64, finite_f32, luminance_f64, smoothstep,
};

/// Smallest and largest blur radii in pixels.
const MIN_RADIUS: usize = 1;
const MAX_RADIUS: usize = 32;
/// Bounded strength at the maximum slider value.
const LOCAL_STRENGTH: f64 = 0.5;
/// Flat-image detection tolerance in encoded luminance.
const FLAT_TOLERANCE: f32 = 1.0e-6;

/// Chooses a deterministic blur radius from the image dimensions.
pub(crate) fn blur_radius(width: usize, height: usize) -> usize {
    let minimum = width.min(height) as f32;
    let scaled = (minimum * 0.02).round() as usize;
    scaled.clamp(MIN_RADIUS, MAX_RADIUS)
}

/// Builds the encoded luminance map used by local tone.
///
/// Luminance is encoded with the extended display transfer and clamped to
/// `0..=1` for the low-frequency map; out-of-range pixels get a zero mask in
/// the application pass and are left unchanged there.
pub(crate) fn encoded_luma_map(pixels: &[[f32; 3]]) -> Vec<f32> {
    pixels
        .iter()
        .map(|pixel| {
            let luminance = luminance_f64(*pixel);
            if !luminance.is_finite() || luminance <= 0.0 {
                0.0
            } else {
                finite_f32(encode_display_f64(luminance).clamp(0.0, 1.0))
            }
        })
        .collect()
}

/// Separable box blur with clamped edges.
pub(crate) fn box_blur(input: &[f32], width: usize, height: usize, radius: usize) -> Vec<f32> {
    if width == 0 || height == 0 || input.len() != width * height {
        return vec![0.0; input.len()];
    }
    let radius = radius.max(1);
    let window = (2 * radius + 1) as f64;
    let mut horizontal = vec![0.0f32; input.len()];
    let mut output = vec![0.0f32; input.len()];

    for y in 0..height {
        let row_start = y * width;
        let row = &input[row_start..row_start + width];
        let mut sum = 0.0f64;
        for offset in -(radius as isize)..=(radius as isize) {
            let index = index_i64(offset, width);
            sum += f64::from(row[index]);
        }
        for x in 0..width {
            horizontal[row_start + x] = (sum / window) as f32;
            let remove = x.saturating_sub(radius);
            let add = (x + radius + 1).min(width - 1);
            sum += f64::from(row[add]) - f64::from(row[remove]);
        }
    }

    for x in 0..width {
        let mut sum = 0.0f64;
        for offset in -(radius as isize)..=(radius as isize) {
            let index = index_i64(offset, height);
            sum += f64::from(horizontal[index * width + x]);
        }
        for y in 0..height {
            output[y * width + x] = (sum / window) as f32;
            let remove = y.saturating_sub(radius);
            let add = (y + radius + 1).min(height - 1);
            sum +=
                f64::from(horizontal[add * width + x]) - f64::from(horizontal[remove * width + x]);
        }
    }

    output
}

fn index_i64(offset: isize, len: usize) -> usize {
    if offset < 0 {
        0
    } else {
        (offset as usize).min(len - 1)
    }
}

/// Applies local contrast to one working pixel using a blurred encoded luminance.
///
/// A smooth luminosity mask fades the effect at black and white and at
/// out-of-range luminance. The result preserves color ratios by scaling linear
/// RGB by the luminance ratio. `amount` and `blurred_luma` come from the same
/// image analysis pass.
pub(crate) fn apply_local_tone_pixel(pixel: [f32; 3], blurred_luma: f64, amount: f64) -> [f32; 3] {
    if amount == 0.0 || !amount.is_finite() || !blurred_luma.is_finite() {
        return pixel;
    }
    let luminance = luminance_f64(pixel);
    if !luminance.is_finite() || luminance <= 0.0 {
        return pixel;
    }
    let encoded = encode_display_f64(luminance);
    if !encoded.is_finite() || encoded <= 0.0 || encoded >= 1.0 {
        return pixel;
    }
    let mask = smoothstep(0.0, 0.15, encoded) * (1.0 - smoothstep(0.85, 1.0, encoded));
    if mask <= 0.0 {
        return pixel;
    }
    let detail = encoded - blurred_luma;
    if detail.abs() <= 1.0e-9 {
        return pixel;
    }
    let delta = amount.clamp(-1.0, 1.0) * LOCAL_STRENGTH * mask * detail;
    let mapped = (encoded + delta).clamp(0.0, 1.0);
    if mapped == encoded {
        return pixel;
    }
    let new_luminance = decode_display_f64(mapped);
    if !new_luminance.is_finite() {
        return pixel;
    }
    let ratio = new_luminance / luminance;
    if !ratio.is_finite() {
        return pixel;
    }
    [
        finite_f32(f64::from(pixel[0]) * ratio),
        finite_f32(f64::from(pixel[1]) * ratio),
        finite_f32(f64::from(pixel[2]) * ratio),
    ]
}

/// Builds the blurred encoded luminance map, or `None` for flat images.
pub(crate) fn blurred_luma_map(
    pixels: &[[f32; 3]],
    width: usize,
    height: usize,
) -> Option<Vec<f32>> {
    if width == 0 || height == 0 || pixels.len() != width * height {
        return None;
    }
    let map = encoded_luma_map(pixels);
    let mut minimum = f32::INFINITY;
    let mut maximum = f32::NEG_INFINITY;
    for &value in &map {
        minimum = minimum.min(value);
        maximum = maximum.max(value);
    }
    if !minimum.is_finite() || !maximum.is_finite() || maximum - minimum <= FLAT_TOLERANCE {
        return None;
    }
    let radius = blur_radius(width, height);
    Some(box_blur(&map, width, height, radius))
}

/// Applies local contrast across a full image grid.
pub(crate) fn apply_local_tone_to_pixels(
    pixels: &mut [[f32; 3]],
    width: usize,
    height: usize,
    amount: f64,
) {
    if amount == 0.0 {
        return;
    }
    let Some(blurred) = blurred_luma_map(pixels, width, height) else {
        return;
    };
    for (index, pixel) in pixels.iter_mut().enumerate() {
        if let Some(&blurred_luma) = blurred.get(index) {
            *pixel = apply_local_tone_pixel(*pixel, f64::from(blurred_luma), amount);
        }
    }
}
