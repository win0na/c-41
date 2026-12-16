//! Grain, vignette, glow, bloom, and halation.
//!
//! [`apply_effects`] runs glow, bloom, and halation first, then grain, then a
//! post-crop vignette. Default settings are an exact identity. Grain is an
//! additive deterministic layer; it never removes the scan's existing grain.
//! With [`GrainSettings::preserve`] set, the additive amplitude is reduced where
//! the input already carries strong high-frequency detail, so preserved scan
//! grain stays dominant instead of being masked by synthetic grain. Vignette
//! positive amounts darken corners and negative amounts lighten them. Every
//! effect keeps metadata and rejects malformed frame buffers.

use crate::frame::LinearImage;
use crate::settings::effects::{EffectsSettings, GlowSettings, GrainSettings, VignetteSettings};
use std::fmt;

/// An effects failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectError {
    EmptyImage,
    DimensionMismatch,
}

impl fmt::Display for EffectError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("image dimensions must be nonzero"),
            Self::DimensionMismatch => {
                formatter.write_str("pixel buffer length does not match image dimensions")
            }
        }
    }
}

impl std::error::Error for EffectError {}

fn validate_image(image: &LinearImage) -> Result<(), EffectError> {
    if image.width == 0 || image.height == 0 {
        return Err(EffectError::EmptyImage);
    }
    let expected = (image.width as usize)
        .checked_mul(image.height as usize)
        .ok_or(EffectError::DimensionMismatch)?;
    if image.pixels.len() != expected {
        return Err(EffectError::DimensionMismatch);
    }
    Ok(())
}

fn sanitize_range(value: f32, minimum: f32, maximum: f32) -> f32 {
    if value.is_finite() {
        value.clamp(minimum, maximum)
    } else {
        0.0
    }
}

/// Applies glow, bloom, halation, grain, and vignette in that order.
pub fn apply_effects(
    image: &LinearImage,
    settings: &EffectsSettings,
) -> Result<LinearImage, EffectError> {
    validate_image(image)?;
    let mut result = image.clone();
    let glow = sanitize_range(settings.glow.glow, 0.0, 100.0);
    let bloom = sanitize_range(settings.glow.bloom, 0.0, 100.0);
    let halation = sanitize_range(settings.glow.halation, 0.0, 100.0);
    if glow > 0.0 || bloom > 0.0 || halation > 0.0 {
        apply_glow(
            &mut result,
            &GlowSettings {
                glow,
                bloom,
                halation,
            },
        )?;
    }
    if settings.grain.enabled && sanitize_range(settings.grain.amount, 0.0, 100.0) > 0.0 {
        apply_grain(&mut result, &settings.grain);
    }
    if sanitize_range(settings.vignette.amount, -100.0, 100.0).abs() > 0.0 {
        apply_vignette(&mut result, &settings.vignette);
    }
    Ok(result)
}

/// Adds deterministic grain based on pixel coordinates and the settings.
///
/// When `settings.preserve` is true, high-frequency input variation reduces
/// the added amplitude so the scan's existing grain remains dominant.
pub fn apply_grain(image: &mut LinearImage, settings: &GrainSettings) {
    if validate_image(image).is_err() {
        return;
    }
    let raw_amount = sanitize_range(settings.amount, 0.0, 100.0);
    if raw_amount <= 0.0 {
        return;
    }
    let amount = raw_amount / 100.0 * 0.12;
    let size = sanitize_range(settings.size, 0.0, 100.0);
    let cell = 0.75 + size / 100.0 * 4.0;
    let roughness = sanitize_range(settings.roughness, 0.0, 100.0) / 100.0;
    let seed = hash_settings(settings);
    let existing_detail = if settings.preserve {
        let blurred = box_blur_rgb(image, 1, 1);
        Some(
            image
                .pixels
                .iter()
                .zip(blurred.iter())
                .map(|(pixel, blurred_pixel)| {
                    let original = luma(*pixel);
                    let smooth = luma(*blurred_pixel);
                    (original - smooth).abs()
                })
                .collect::<Vec<f32>>(),
        )
    } else {
        None
    };
    for y in 0..image.height {
        for x in 0..image.width {
            let gx = x as f32 / cell;
            let gy = y as f32 / cell;
            let base = value_noise(gx, gy, seed);
            let fine = value_noise(
                x as f32 * 0.75 + 13.0,
                y as f32 * 0.75 + 7.0,
                seed ^ 0x9e37_79b9,
            );
            let noise = base * (1.0 - roughness * 0.5) + fine * roughness * 0.5;
            let index = y as usize * image.width as usize + x as usize;
            let preserve_factor = match &existing_detail {
                Some(detail) => 1.0 / (1.0 + 16.0 * detail[index].clamp(0.0, 1.0)),
                None => 1.0,
            };
            let pixel = &mut image.pixels[index];
            let luminance = luma(*pixel).clamp(0.0, 1.0);
            let amplitude = amount * (0.35 + 0.65 * luminance.sqrt()) * preserve_factor;
            let offset = noise * amplitude;
            for channel in pixel.iter_mut() {
                *channel += offset;
            }
        }
    }
}

/// Applies a post-crop vignette. Positive amounts darken corners.
pub fn apply_vignette(image: &mut LinearImage, settings: &VignetteSettings) {
    if validate_image(image).is_err() {
        return;
    }
    let raw_amount = sanitize_range(settings.amount, -100.0, 100.0);
    if raw_amount == 0.0 {
        return;
    }
    let amount = raw_amount / 100.0 * 0.85;
    let midpoint = sanitize_range(settings.midpoint, 0.0, 100.0) / 100.0;
    let roundness = sanitize_range(settings.roundness, -100.0, 100.0) / 100.0;
    let feather = sanitize_range(settings.feather, 0.0, 100.0) / 100.0;
    let highlight_guard = sanitize_range(settings.highlights, 0.0, 100.0) / 100.0;
    let width = image.width as f32;
    let height = image.height as f32;
    for y in 0..image.height {
        for x in 0..image.width {
            let dx = ((x as f32 + 0.5) / width * 2.0 - 1.0).abs();
            let dy = ((y as f32 + 0.5) / height * 2.0 - 1.0).abs();
            let euclidean = ((dx * dx + dy * dy) * 0.5).sqrt();
            let square = dx.max(dy);
            let distance =
                (euclidean * (1.0 - roundness * 0.5) + square * (0.5 + roundness * 0.5)).min(1.0);
            let radius = 1.0 - midpoint * 0.75;
            let edge = (1.0 - feather).max(0.05);
            let mut falloff = ((distance - (radius - edge)) / edge).clamp(0.0, 1.0);
            falloff = falloff * falloff * (3.0 - 2.0 * falloff);
            let index = y as usize * image.width as usize + x as usize;
            let pixel = &mut image.pixels[index];
            let luminance = luma(*pixel).clamp(0.0, 1.0);
            let protection = 1.0 - highlight_guard * smoothstep(luminance);
            let factor = (1.0 - amount * falloff * protection).max(0.0);
            for channel in pixel.iter_mut() {
                *channel *= factor;
            }
        }
    }
}

/// Applies glow, bloom, and halation.
pub fn apply_glow(image: &mut LinearImage, settings: &GlowSettings) -> Result<(), EffectError> {
    validate_image(image)?;
    let glow_amount = sanitize_range(settings.glow, 0.0, 100.0);
    let bloom_amount = sanitize_range(settings.bloom, 0.0, 100.0);
    let halation_amount = sanitize_range(settings.halation, 0.0, 100.0);
    let short_edge = image.width.min(image.height) as f32;
    if glow_amount > 0.0 {
        let radius = ((short_edge * 0.015).round() as usize).max(1);
        let blurred = box_blur_rgb(image, radius, 2);
        let amount = glow_amount / 100.0 * 0.55;
        for (pixel, glow) in image.pixels.iter_mut().zip(blurred) {
            let luminance = luma(glow);
            for channel in 0..3 {
                pixel[channel] = pixel[channel] * (1.0 - amount * 0.25)
                    + (glow[channel] * (1.0 - amount * 0.5) + luminance * amount * 0.5) * amount;
            }
        }
    }
    if bloom_amount > 0.0 {
        let radius = ((short_edge * 0.03).round() as usize).max(1);
        let highlights: Vec<[f32; 3]> = image
            .pixels
            .iter()
            .map(|pixel| {
                let luminance = luma(*pixel);
                let excess = (luminance - 0.55).max(0.0);
                if excess <= 0.0 {
                    [0.0; 3]
                } else {
                    [pixel[0] * excess, pixel[1] * excess, pixel[2] * excess]
                }
            })
            .collect();
        let blurred = blur_pixels(image.width, image.height, &highlights, radius, 3);
        let amount = bloom_amount / 100.0 * 0.9;
        for (pixel, bloom) in image.pixels.iter_mut().zip(blurred) {
            for channel in 0..3 {
                pixel[channel] += bloom[channel] * amount;
            }
        }
    }
    if halation_amount > 0.0 {
        let radius = ((short_edge * 0.02).round() as usize).max(1);
        let highlights: Vec<[f32; 3]> = image
            .pixels
            .iter()
            .map(|pixel| {
                let luminance = luma(*pixel).clamp(0.0, 4.0);
                let excess = (luminance - 0.5).max(0.0);
                [excess, excess * 0.35, excess * 0.12]
            })
            .collect();
        let blurred = blur_pixels(image.width, image.height, &highlights, radius, 2);
        let amount = halation_amount / 100.0 * 0.8;
        for (pixel, halo) in image.pixels.iter_mut().zip(blurred) {
            for channel in 0..3 {
                pixel[channel] += halo[channel] * amount;
            }
        }
    }
    Ok(())
}

fn smoothstep(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn luma(pixel: [f32; 3]) -> f32 {
    0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2]
}

fn hash_settings(settings: &GrainSettings) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for value in [settings.amount, settings.size, settings.roughness] {
        for byte in value.to_bits().to_le_bytes() {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x1000_0000_01b3);
        }
    }
    hash ^= u64::from(settings.preserve);
    hash.wrapping_mul(0x1000_0000_01b3)
}

fn hash_cell(x: i32, y: i32, seed: u64) -> f32 {
    let mut value = seed
        ^ ((x as i64 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
        ^ ((y as i64 as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9));
    value ^= value >> 30;
    value = value.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^= value >> 31;
    let unit = (value >> 40) as f32 / ((1u32 << 24) as f32);
    unit * 2.0 - 1.0
}

fn value_noise(x: f32, y: f32, seed: u64) -> f32 {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = smoothstep(x - x0 as f32);
    let fy = smoothstep(y - y0 as f32);
    let a = hash_cell(x0, y0, seed);
    let b = hash_cell(x0 + 1, y0, seed);
    let c = hash_cell(x0, y0 + 1, seed);
    let d = hash_cell(x0 + 1, y0 + 1, seed);
    let top = a * (1.0 - fx) + b * fx;
    let bottom = c * (1.0 - fx) + d * fx;
    top * (1.0 - fy) + bottom * fy
}

fn box_blur_rgb(image: &LinearImage, radius: usize, passes: usize) -> Vec<[f32; 3]> {
    blur_pixels(image.width, image.height, &image.pixels, radius, passes)
}

fn blur_pixels(
    width: u32,
    height: u32,
    pixels: &[[f32; 3]],
    radius: usize,
    passes: usize,
) -> Vec<[f32; 3]> {
    let mut current = pixels.to_vec();
    let mut next = vec![[0.0f32; 3]; pixels.len()];
    for _ in 0..passes {
        box_blur_horizontal(width, height, &current, &mut next, radius);
        box_blur_vertical(width, height, &next, &mut current, radius);
    }
    current
}

fn box_blur_horizontal(
    width: u32,
    height: u32,
    source: &[[f32; 3]],
    target: &mut [[f32; 3]],
    radius: usize,
) {
    let w = width as usize;
    let window = (radius * 2 + 1) as f32;
    let mut prefix = vec![[0.0f32; 3]; w + 1];
    for y in 0..height as usize {
        for x in 0..w {
            let pixel = source[y * w + x];
            for channel in 0..3 {
                prefix[x + 1][channel] = prefix[x][channel] + pixel[channel];
            }
        }
        for x in 0..w {
            let left = x.saturating_sub(radius);
            let right = (x + radius).min(w - 1);
            let left_pad = radius.saturating_sub(x) as f32;
            let right_pad = (x + radius + 1).saturating_sub(w) as f32;
            let left_pixel = source[y * w];
            let right_pixel = source[y * w + w - 1];
            let mut sum = [0.0f32; 3];
            for channel in 0..3 {
                let inside = prefix[right + 1][channel] - prefix[left][channel];
                sum[channel] =
                    (inside + left_pad * left_pixel[channel] + right_pad * right_pixel[channel])
                        / window;
            }
            target[y * w + x] = sum;
        }
    }
}

fn box_blur_vertical(
    width: u32,
    height: u32,
    source: &[[f32; 3]],
    target: &mut [[f32; 3]],
    radius: usize,
) {
    let w = width as usize;
    let h = height as usize;
    let window = (radius * 2 + 1) as f32;
    for x in 0..w {
        for y in 0..h {
            let mut sum = [0.0f32; 3];
            for dy in 0..=radius * 2 {
                let sample = y as isize + dy as isize - radius as isize;
                let clamped = sample.clamp(0, h as isize - 1) as usize;
                let pixel = source[clamped * w + x];
                for channel in 0..3 {
                    sum[channel] += pixel[channel];
                }
            }
            for value in &mut sum {
                *value /= window;
            }
            target[y * w + x] = sum;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Metadata;
    use crate::settings::effects::{GrainSettings, VignetteSettings};

    fn image(width: u32, height: u32) -> LinearImage {
        let mut pixels = Vec::new();
        for _ in 0..height {
            for x in 0..width {
                let value = 0.25 + 0.5 * (x as f32 / width as f32);
                pixels.push([value, value * 0.8, value * 0.6]);
            }
        }
        LinearImage::new(width, height, pixels, Metadata::default()).unwrap()
    }

    #[test]
    fn default_effects_is_identity() {
        let img = image(8, 6);
        let out = apply_effects(&img, &EffectsSettings::default()).unwrap();
        assert_eq!(out, img);
    }

    #[test]
    fn grain_is_deterministic_and_changes_pixels() {
        let img = image(16, 16);
        let settings = EffectsSettings {
            grain: GrainSettings {
                enabled: true,
                amount: 40.0,
                size: 20.0,
                roughness: 70.0,
                ..GrainSettings::default()
            },
            ..EffectsSettings::default()
        };
        let a = apply_effects(&img, &settings).unwrap();
        let b = apply_effects(&img, &settings).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, img);
        assert_eq!(a.metadata, img.metadata);
        assert!(a.pixels.iter().flatten().all(|v| v.is_finite()));
        assert_eq!(
            apply_effects(&img, &EffectsSettings::default()).unwrap(),
            img
        );
    }

    #[test]
    fn grain_preserve_keeps_existing_scan_grain_dominant() {
        let mut pixels = Vec::new();
        for y in 0..32 {
            for x in 0..32 {
                let noise = if (x + y) % 2 == 0 { 0.08 } else { -0.08 };
                let value = 0.5 + noise;
                pixels.push([value, value, value]);
            }
        }
        let grainy = LinearImage::new(32, 32, pixels, Metadata::default()).unwrap();
        let base = GrainSettings {
            enabled: true,
            amount: 50.0,
            size: 20.0,
            roughness: 60.0,
            preserve: false,
        };
        let unpreserved = apply_effects(
            &grainy,
            &EffectsSettings {
                grain: base.clone(),
                ..EffectsSettings::default()
            },
        )
        .unwrap();
        let preserved = apply_effects(
            &grainy,
            &EffectsSettings {
                grain: GrainSettings {
                    preserve: true,
                    ..base
                },
                ..EffectsSettings::default()
            },
        )
        .unwrap();
        let diff = |output: &LinearImage| -> f32 {
            output
                .pixels
                .iter()
                .zip(grainy.pixels.iter())
                .map(|(out, source)| (out[0] - source[0]).abs())
                .sum::<f32>()
                / output.pixels.len() as f32
        };
        assert!(diff(&preserved) > 0.0);
        assert!(diff(&preserved) < diff(&unpreserved));
        for (out, source) in preserved.pixels.iter().zip(grainy.pixels.iter()) {
            assert!((out[0] - source[0]) < 0.2);
        }
    }

    #[test]
    fn zero_grain_and_vignette_are_identity_and_bad_frames_error() {
        let img = image(8, 8);
        let settings = EffectsSettings {
            grain: GrainSettings {
                enabled: true,
                amount: 0.0,
                ..GrainSettings::default()
            },
            vignette: VignetteSettings {
                amount: 0.0,
                ..VignetteSettings::default()
            },
            ..EffectsSettings::default()
        };
        assert_eq!(apply_effects(&img, &settings).unwrap(), img);
        let malformed = LinearImage {
            width: 2,
            height: 2,
            pixels: vec![[0.0; 3]; 3],
            metadata: Metadata::default(),
        };
        assert_eq!(
            apply_effects(&malformed, &EffectsSettings::default()),
            Err(EffectError::DimensionMismatch)
        );
    }

    #[test]
    fn vignette_darkens_corners_more_than_center() {
        let img =
            LinearImage::new(32, 32, vec![[0.5, 0.5, 0.5]; 32 * 32], Metadata::default()).unwrap();
        let settings = EffectsSettings {
            vignette: VignetteSettings {
                amount: 60.0,
                midpoint: 30.0,
                feather: 30.0,
                ..VignetteSettings::default()
            },
            ..EffectsSettings::default()
        };
        let out = apply_effects(&img, &settings).unwrap();
        let center = out.pixels[16 * 32 + 16][0];
        let corner = out.pixels[0][0];
        assert!(center > corner, "center={center} corner={corner}");
        assert!(corner >= 0.0);
    }

    #[test]
    fn glow_bloom_and_halation_add_energy() {
        let mut img =
            LinearImage::new(32, 32, vec![[0.0, 0.0, 0.0]; 32 * 32], Metadata::default()).unwrap();
        img.pixels[16 * 32 + 16] = [1.0, 0.9, 0.8];
        for (glow, bloom, halation) in [(100.0, 0.0, 0.0), (0.0, 100.0, 0.0), (0.0, 0.0, 100.0)] {
            let settings = EffectsSettings {
                glow: GlowSettings {
                    glow,
                    bloom,
                    halation,
                },
                ..EffectsSettings::default()
            };
            let out = apply_effects(&img, &settings).unwrap();
            let neighbor = out.pixels[16 * 32 + 15];
            assert!(
                neighbor.iter().any(|value| *value > 0.0001),
                "effect {glow}/{bloom}/{halation} did not spread energy"
            );
        }
    }

    #[test]
    fn empty_image_errors() {
        let image = LinearImage {
            width: 0,
            height: 0,
            pixels: Vec::new(),
            metadata: Metadata::default(),
        };
        assert_eq!(
            apply_effects(&image, &EffectsSettings::default()),
            Err(EffectError::EmptyImage)
        );
    }
}
