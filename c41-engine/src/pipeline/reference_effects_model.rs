//! Calibrated reference grain and post-crop vignette transforms for LinearRaw DNG rows.

use crate::frame::LinearImage;
use crate::settings::{EffectsSettings, GrainSettings, VignetteSettings};

/// Projective aspect exponent fitted to the reference vignette geometry.
const VIGNETTE_ASPECT_EXPONENT: f64 = 0.209_704_635_387_281_32;
/// Grid resolution for the calibrated tone-protection curve.
const VIGNETTE_TABLE_LEN: usize = 257;
/// Tone-protection curve sampled at `L = (i / (N - 1))^2`.
const VIGNETTE_PROTECTION: [f64; VIGNETTE_TABLE_LEN] = [
    1.072785, 1.072811, 1.072888, 1.073018, 1.073199, 1.073434, 1.073721, 1.074066, 1.074424,
    1.074811, 1.075251, 1.075740, 1.076280, 1.076872, 1.077545, 1.078275, 1.079063, 1.079874,
    1.080720, 1.081567, 1.082441, 1.083331, 1.084282, 1.077882, 1.067252, 1.055545, 1.045633,
    1.036795, 1.030790, 1.022942, 1.016853, 1.011758, 1.007424, 1.003730, 1.001719, 0.999113,
    0.996158, 0.993909, 0.992541, 0.990561, 0.987265, 0.984202, 0.980855, 0.977900, 0.975155,
    0.974349, 0.973893, 0.974347, 0.975200, 0.976062, 0.977855, 0.979094, 0.980083, 0.981474,
    0.982852, 0.983793, 0.984532, 0.985441, 0.986172, 0.986446, 0.987145, 0.987847, 0.988675,
    0.988939, 0.990260, 0.990963, 0.991591, 0.992827, 0.993785, 0.994459, 0.995482, 0.996659,
    0.997281, 0.998230, 0.999110, 0.999587, 1.000205, 1.000863, 1.001444, 1.001746, 1.002046,
    1.002316, 1.002101, 1.002052, 1.002079, 1.001952, 1.001986, 1.001997, 1.000444, 0.998636,
    0.995336, 0.992493, 0.990722, 0.989488, 0.988798, 0.988047, 0.988168, 0.988145, 0.988215,
    0.988229, 0.988462, 0.989112, 0.989365, 0.989413, 0.989743, 0.990013, 0.990118, 0.990683,
    0.990945, 0.991651, 0.992140, 0.992718, 0.993200, 0.993624, 0.994234, 0.994882, 0.995187,
    0.995983, 0.996522, 0.997186, 0.998210, 0.998919, 0.999676, 1.000372, 1.000124, 1.000114,
    0.999063, 0.998288, 0.997111, 0.996743, 0.996158, 0.995970, 0.995869, 0.995693, 0.995440,
    0.995257, 0.995119, 0.994842, 0.994231, 0.993395, 0.992755, 0.991940, 0.991028, 0.990006,
    0.988699, 0.987342, 0.986172, 0.984478, 0.982568, 0.980674, 0.978832, 0.976597, 0.974578,
    0.971597, 0.968931, 0.965791, 0.962581, 0.958818, 0.954816, 0.949673, 0.944385, 0.939161,
    0.934385, 0.929380, 0.924631, 0.920026, 0.915380, 0.911069, 0.906902, 0.903020, 0.899338,
    0.895944, 0.892998, 0.890346, 0.888269, 0.886761, 0.886121, 0.885626, 0.886585, 0.887509,
    0.888227, 0.890339, 0.891591, 0.892852, 0.894051, 0.894205, 0.894753, 0.895141, 0.895947,
    0.896622, 0.896608, 0.896860, 0.896940, 0.896484, 0.895412, 0.893666, 0.891941, 0.890939,
    0.887243, 0.885764, 0.883144, 0.879900, 0.875755, 0.875145, 0.867193, 0.861320, 0.850944,
    0.838980, 0.823695, 0.798612, 0.767818, 0.714054, 0.651758, 0.572072, 0.499556, 0.474307,
    0.450597, 0.428393, 0.407661, 0.388366, 0.370473, 0.353942, 0.338734, 0.324807, 0.312121,
    0.300629, 0.290286, 0.281046, 0.272858, 0.265673, 0.259437, 0.254098, 0.249598, 0.245882,
    0.242890, 0.240560, 0.238831, 0.237638, 0.236915, 0.236593, 0.288382, 0.356252, 0.383014,
    0.384808, 0.368697, 0.344347, 0.316967, 0.290287, 0.268054, 0.252909, 0.246600, 0.249806,
    0.261016, 0.272886, 0.281858, 0.285985, 0.286011,
];

/// Encoded-code grain standard deviation by encoded luminance code.
const GRAIN_TONE_CODE: [f64; 12] = [
    0.0, 2_500.0, 5_000.0, 8_000.0, 12_000.0, 16_000.0, 22_000.0, 30_000.0, 40_000.0, 50_000.0,
    58_000.0, 61_600.0,
];
/// Encoded-code grain standard deviation values matching [`GRAIN_TONE_CODE`].
const GRAIN_TONE_SIGMA: [f64; 12] = [
    0.0, 1_300.0, 2_750.0, 3_400.0, 3_850.0, 4_250.0, 4_600.0, 4_850.0, 5_200.0, 5_400.0, 5_550.0,
    5_550.0,
];
/// Highlight fade slope in encoded-code units per code of headroom.
const GRAIN_HIGHLIGHT_FADE: f64 = 1.41;

/// Applies calibrated reference grain and post-crop vignette processing.
pub fn apply_reference_effects(image: &mut LinearImage, effects: &EffectsSettings) {
    if image.pixels.is_empty() || image.width == 0 || image.height == 0 {
        return;
    }
    let active_grain =
        effects.grain.enabled && effects.grain.amount.is_finite() && effects.grain.amount > 0.0;
    let active_vignette = !is_zero(effects.vignette.amount);
    if !active_grain && !active_vignette {
        return;
    }
    if active_grain {
        apply_reference_grain(image, &effects.grain);
    }
    if active_vignette {
        apply_reference_vignette(image, &effects.vignette);
    }
}

#[inline]
fn is_zero(value: f32) -> bool {
    value.to_bits() & 0x7fff_ffff == 0
}

#[inline]
fn sanitize(value: f32, low: f32, high: f32, fallback: f32) -> f64 {
    if value.is_finite() {
        f64::from(value.clamp(low, high))
    } else {
        f64::from(fallback)
    }
}

#[inline]
fn sigmoid(value: f64) -> f64 {
    1.0 / (1.0 + (-value).exp())
}

fn apply_reference_vignette(image: &mut LinearImage, settings: &VignetteSettings) {
    let amount = sanitize(settings.amount, -100.0, 100.0, 0.0);
    if amount == 0.0 {
        return;
    }
    let midpoint = sanitize(settings.midpoint, 0.0, 100.0, 50.0);
    let roundness = sanitize(settings.roundness, -100.0, 100.0, 0.0);
    let feather = sanitize(settings.feather, 0.0, 100.0, 50.0);
    let highlights = sanitize(settings.highlights, 0.0, 100.0, 0.0);

    let width = f64::from(image.width);
    let height = f64::from(image.height);
    let aspect = width.min(height) / width.max(height);
    let roundness_scale = 1.0 + (20.0 - roundness) * 0.001;
    let aspect_scale = aspect.powf(VIGNETTE_ASPECT_EXPONENT) * roundness_scale;
    let center = 0.533 * (midpoint / 40.0).clamp(0.25, 2.0);
    let feather_width = 0.14 * (feather / 70.0).clamp(0.25, 2.5);
    let axis_origin = (0.0 - center) / feather_width;
    let t0 = sigmoid(axis_origin);
    let t0_squared = t0 * t0;
    let normalization = (1.0 - t0_squared).max(f64::MIN_POSITIVE);
    let highlight_scale = (highlights / 25.0).clamp(0.0, 4.0);
    let strength = -amount / 50.0;
    let half_width = width * 0.5;
    let half_height = height * 0.5;
    let pixel_width = image.width as usize;
    let pixel_height = image.height as usize;

    for y in 0..pixel_height {
        let v = (y as f64 + 0.5 - half_height) / half_height;
        let vertical = aspect_scale * v;
        let row_start = y * pixel_width;
        for x in 0..pixel_width {
            let u = (x as f64 + 0.5 - half_width) / half_width;
            let distance = (u * u + vertical * vertical).sqrt();
            let t = sigmoid((distance - center) / feather_width);
            let radial = ((t * t - t0_squared) / normalization).max(0.0);
            if radial <= 0.0 {
                continue;
            }
            let pixel = image.pixels[row_start + x];
            let luminance = (0.288_04 * f64::from(pixel[0])
                + 0.711_88 * f64::from(pixel[1])
                + 0.000_08 * f64::from(pixel[2]))
            .clamp(0.0, 1.0);
            let protection =
                (1.0 - highlight_scale * (1.0 - vignette_protection(luminance))).max(0.0);
            let factor = (1.0 - strength * radial * protection).max(0.0);
            if !factor.is_finite() {
                continue;
            }
            let mut out = [0.0_f32; 3];
            for (value, channel) in pixel.iter().zip(out.iter_mut()) {
                let linear = f64::from(*value);
                *channel = if linear.is_finite() {
                    (linear.clamp(0.0, 1.0) * factor).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
            }
            image.pixels[row_start + x] = out;
        }
    }
}

#[inline]
fn vignette_protection(luminance: f64) -> f64 {
    let position = luminance.clamp(0.0, 1.0).sqrt() * (VIGNETTE_TABLE_LEN - 1) as f64;
    let index = position.floor() as usize;
    if index >= VIGNETTE_TABLE_LEN - 1 {
        return VIGNETTE_PROTECTION[VIGNETTE_TABLE_LEN - 1];
    }
    let fraction = position - index as f64;
    VIGNETTE_PROTECTION[index] * (1.0 - fraction) + VIGNETTE_PROTECTION[index + 1] * fraction
}

fn apply_reference_grain(image: &mut LinearImage, settings: &GrainSettings) {
    let amount = sanitize(settings.amount, 0.0, 100.0, 0.0);
    if amount <= 0.0 {
        return;
    }
    let size = sanitize(settings.size, 0.0, 100.0, 25.0);
    let roughness = sanitize(settings.roughness, 0.0, 100.0, 50.0);
    let width = image.width as usize;
    let height = image.height as usize;
    let count = width * height;

    let mut seed = 0x6a09_e667_f3bc_c908_u64;
    seed = splitmix64(seed ^ size.to_bits());
    seed = splitmix64(seed ^ (roughness.to_bits() << 1));
    let mut raw = vec![0.0_f32; count];
    for y in 0..height {
        let y_coordinate = y as u32;
        for x in 0..width {
            raw[y * width + x] = deterministic_normal(x as u32, y_coordinate, seed);
        }
    }

    let roughness_scale = (roughness / 45.0).clamp(0.0, 2.0);
    let size_shift = ((size - 30.0) / 70.0).clamp(-0.5, 1.0);
    let axial = -0.0146 * roughness_scale + 0.15 * size_shift;
    let diagonal = -0.0505 * roughness_scale + 0.15 * size_shift;
    let amplitude = (amount / 50.0).clamp(0.0, 2.0);

    for y in 0..height {
        let row_start = y * width;
        for x in 0..width {
            let mut sum = 0.0_f64;
            let mut norm = 0.0_f64;
            for dy in -1_i32..=1 {
                let sample_y = (y as i32 + dy).clamp(0, height as i32 - 1) as usize;
                let sample_row = sample_y * width;
                for dx in -1_i32..=1 {
                    let sample_x = (x as i32 + dx).clamp(0, width as i32 - 1) as usize;
                    let weight = if dx == 0 && dy == 0 {
                        1.0
                    } else if dx != 0 && dy != 0 {
                        diagonal
                    } else {
                        axial
                    };
                    sum += weight * f64::from(raw[sample_row + sample_x]);
                    norm += weight * weight;
                }
            }
            let noise = if norm > 0.0 { sum / norm.sqrt() } else { 0.0 };
            let pixel = image.pixels[row_start + x];
            let luminance = (0.288_04 * f64::from(pixel[0])
                + 0.711_88 * f64::from(pixel[1])
                + 0.000_08 * f64::from(pixel[2]))
            .clamp(0.0, 1.0);
            let encoded_luminance = 65_535.0 * luminance.powf(1.0 / 1.8);
            let sigma = grain_sigma_code(encoded_luminance) * amplitude;
            let delta = sigma * noise;
            let mut out = [0.0_f32; 3];
            for (value, channel) in pixel.iter().zip(out.iter_mut()) {
                let linear = f64::from(*value);
                if !linear.is_finite() {
                    *channel = 0.0;
                    continue;
                }
                let clamped = linear.clamp(0.0, 1.0);
                let encoded = 65_535.0 * clamped.powf(1.0 / 1.8);
                let noisy = (encoded + delta).clamp(0.0, 65_535.0);
                *channel = (noisy / 65_535.0).powf(1.8).clamp(0.0, 1.0) as f32;
            }
            image.pixels[row_start + x] = out;
        }
    }
}

#[inline]
fn grain_sigma_code(encoded_luminance: f64) -> f64 {
    if encoded_luminance <= 0.0 {
        return 0.0;
    }
    let mut index = 0;
    while index + 2 < GRAIN_TONE_CODE.len() && encoded_luminance > GRAIN_TONE_CODE[index + 1] {
        index += 1;
    }
    let code0 = GRAIN_TONE_CODE[index];
    let code1 = GRAIN_TONE_CODE[index + 1];
    let sigma0 = GRAIN_TONE_SIGMA[index];
    let sigma1 = GRAIN_TONE_SIGMA[index + 1];
    let fraction = (encoded_luminance - code0) / (code1 - code0);
    let base = sigma0 + fraction * (sigma1 - sigma0);
    let headroom = (65_535.0 - encoded_luminance).max(0.0);
    base.min(GRAIN_HIGHLIGHT_FADE * headroom)
}

#[inline]
fn splitmix64(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

#[inline]
fn uniform_unit(x: u32, y: u32, seed: u64, salt: u64) -> f64 {
    let mixed = seed
        ^ u64::from(x).wrapping_mul(0xd6e8_feb8_6659_fd93)
        ^ u64::from(y).wrapping_mul(0xa24b_aed4_963e_e407)
        ^ salt;
    let hashed = splitmix64(mixed);
    (hashed >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
}

#[inline]
fn deterministic_normal(x: u32, y: u32, seed: u64) -> f32 {
    let u1 = uniform_unit(x, y, seed, 0x3c6e_f372_fe94_f82b).max(1.0e-12);
    let u2 = uniform_unit(x, y, seed, 0x9e37_79b9_7f4a_7c15);
    let radius = (-2.0 * u1.ln()).sqrt();
    let angle = std::f64::consts::TAU * u2;
    (radius * angle.cos()) as f32
}
