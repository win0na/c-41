//! Deterministic heal, clone, and patch repair.

use crate::frame::{LinearImage, NormalizedPoint};
use crate::settings::{RepairKind, RepairSettings};
use std::fmt;

/// A repair failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HealError {
    EmptyImage,
    InvalidRadius(u64),
    MissingSource(u64),
}

impl fmt::Display for HealError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("image dimensions must be nonzero"),
            Self::InvalidRadius(id) => write!(formatter, "repair {id} has an invalid radius"),
            Self::MissingSource(id) => write!(formatter, "clone repair {id} needs a source point"),
        }
    }
}

impl std::error::Error for HealError {}

/// Applies enabled repairs in order.
pub fn apply_repairs(
    image: &LinearImage,
    repairs: &[RepairSettings],
) -> Result<LinearImage, HealError> {
    if image.width == 0 || image.height == 0 {
        return Err(HealError::EmptyImage);
    }
    let mut output = image.clone();
    for repair in repairs {
        if !repair.enabled {
            continue;
        }
        if !repair.radius.is_finite() || repair.radius <= 0.0 {
            return Err(HealError::InvalidRadius(repair.id));
        }
        if repair.kind == RepairKind::Clone && repair.source.is_none() {
            return Err(HealError::MissingSource(repair.id));
        }
        apply_one(&mut output, repair);
    }
    Ok(output)
}

fn apply_one(image: &mut LinearImage, repair: &RepairSettings) {
    let width = image.width as f32;
    let height = image.height as f32;
    let short_edge = width.min(height);
    let radius = repair.radius * short_edge;
    let cx = repair.center.x * width;
    let cy = repair.center.y * height;
    let opacity = repair.opacity.clamp(0.0, 1.0);
    if radius <= 0.0 || opacity <= 0.0 {
        return;
    }

    let needs_fill = match repair.kind {
        RepairKind::Clone => false,
        RepairKind::Heal => repair.source.is_none(),
        RepairKind::Patch => repair.source.is_none(),
    };
    let filled = if needs_fill {
        Some(harmonic_fill(image, cx, cy, radius))
    } else {
        None
    };

    let source_delta = repair
        .source
        .map(|source| (source.x * width - cx, source.y * height - cy));
    let ring_offset = if matches!(repair.kind, RepairKind::Heal | RepairKind::Patch) {
        repair.source.map(|source| {
            (
                ring_mean(image, cx, cy, radius),
                ring_mean(image, source.x * width, source.y * height, radius),
            )
        })
    } else {
        None
    };

    let x0 = ((cx - radius).floor() as i64).clamp(0, image.width as i64 - 1) as u32;
    let x1 = ((cx + radius).ceil() as i64).clamp(0, image.width as i64) as u32;
    let y0 = ((cy - radius).floor() as i64).clamp(0, image.height as i64 - 1) as u32;
    let y1 = ((cy + radius).ceil() as i64).clamp(0, image.height as i64) as u32;
    let feather = repair.feather.clamp(0.0, 1.0);
    let solid_radius = radius * (1.0 - feather);

    for y in y0..y1 {
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let distance = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            if distance >= radius {
                continue;
            }
            let blend = if distance <= solid_radius {
                1.0
            } else {
                let span = (radius - solid_radius).max(1.0e-6);
                smoothstep((radius - distance) / span)
            };
            let alpha = (blend * opacity).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let index = y as usize * image.width as usize + x as usize;
            let target = image.pixels[index];
            let replacement = if let (Some((dx, dy)), Some(offset)) = (source_delta, ring_offset) {
                let sx = x as f32 + dx;
                let sy = y as f32 + dy;
                let sampled = sample_bilinear(image, sx, sy);
                let correction = [
                    offset.0[0] - offset.1[0],
                    offset.0[1] - offset.1[1],
                    offset.0[2] - offset.1[2],
                ];
                [
                    sampled[0] + correction[0],
                    sampled[1] + correction[1],
                    sampled[2] + correction[2],
                ]
            } else if let Some((dx, dy)) = source_delta {
                sample_bilinear(image, x as f32 + dx, y as f32 + dy)
            } else if let Some(filled) = &filled {
                filled[index]
            } else {
                target
            };
            let mut blended = [0.0f32; 3];
            for channel in 0..3 {
                blended[channel] = target[channel] * (1.0 - alpha) + replacement[channel] * alpha;
            }
            image.pixels[index] = blended;
        }
    }
}

fn harmonic_fill(image: &LinearImage, cx: f32, cy: f32, radius: f32) -> Vec<[f32; 3]> {
    let width = image.width as usize;
    let height = image.height as usize;
    let x0 = (cx - radius).floor().max(0.0) as usize;
    let x1 = ((cx + radius).ceil() as usize).min(width);
    let y0 = (cy - radius).floor().max(0.0) as usize;
    let y1 = ((cy + radius).ceil() as usize).min(height);
    let mean = ring_mean(image, cx, cy, radius);
    let mut values = image.pixels.clone();
    for y in y0..y1 {
        for x in x0..x1 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            if dx * dx + dy * dy < radius * radius {
                values[y * width + x] = mean;
            }
        }
    }
    let mut next = values.clone();
    for _ in 0..96 {
        for y in y0..y1 {
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                if dx * dx + dy * dy >= radius * radius {
                    continue;
                }
                let mut sum = [0.0f32; 3];
                let mut count = 0.0f32;
                let neighbors = [
                    (x.wrapping_sub(1), y, x > 0),
                    (x + 1, y, x + 1 < width),
                    (x, y.wrapping_sub(1), y > 0),
                    (x, y + 1, y + 1 < height),
                ];
                for (nx, ny, valid) in neighbors {
                    if !valid {
                        continue;
                    }
                    let neighbor = values[ny * width + nx];
                    for channel in 0..3 {
                        sum[channel] += neighbor[channel];
                    }
                    count += 1.0;
                }
                if count > 0.0 {
                    for channel in 0..3 {
                        next[y * width + x][channel] = sum[channel] / count;
                    }
                }
            }
        }
        std::mem::swap(&mut values, &mut next);
    }
    values
}

fn ring_mean(image: &LinearImage, cx: f32, cy: f32, radius: f32) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    let mut count = 0.0f32;
    let inner = radius * 0.85;
    let outer = radius * 1.3 + 1.0;
    let x0 = ((cx - outer).floor() as i64).max(0) as usize;
    let x1 = ((cx + outer).ceil() as i64).min(image.width as i64) as usize;
    let y0 = ((cy - outer).floor() as i64).max(0) as usize;
    let y1 = ((cy + outer).ceil() as i64).min(image.height as i64) as usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let distance = (dx * dx + dy * dy).sqrt();
            if distance >= inner && distance <= outer {
                let pixel = image.pixels[y * image.width as usize + x];
                for channel in 0..3 {
                    sum[channel] += pixel[channel];
                }
                count += 1.0;
            }
        }
    }
    if count > 0.0 {
        [sum[0] / count, sum[1] / count, sum[2] / count]
    } else {
        image
            .pixels
            .iter()
            .fold([0.0f32; 3], |mut total, pixel| {
                for channel in 0..3 {
                    total[channel] += pixel[channel];
                }
                total
            })
            .map(|value| value / image.pixels.len().max(1) as f32)
    }
}

fn sample_bilinear(image: &LinearImage, x: f32, y: f32) -> [f32; 3] {
    let x = x.clamp(0.0, image.width as f32 - 1.0);
    let y = y.clamp(0.0, image.height as f32 - 1.0);
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(image.width - 1);
    let y1 = (y0 + 1).min(image.height - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let p00 = image.pixels[y0 as usize * image.width as usize + x0 as usize];
    let p10 = image.pixels[y0 as usize * image.width as usize + x1 as usize];
    let p01 = image.pixels[y1 as usize * image.width as usize + x0 as usize];
    let p11 = image.pixels[y1 as usize * image.width as usize + x1 as usize];
    let mut out = [0.0f32; 3];
    for channel in 0..3 {
        let top = p00[channel] * (1.0 - fx) + p10[channel] * fx;
        let bottom = p01[channel] * (1.0 - fx) + p11[channel] * fx;
        out[channel] = top * (1.0 - fy) + bottom * fy;
    }
    out
}

fn smoothstep(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Estimates a point at a normalized position in the source image.
pub fn sample_point(image: &LinearImage, point: NormalizedPoint) -> [f32; 3] {
    sample_bilinear(
        image,
        point.x * image.width as f32 - 0.5,
        point.y * image.height as f32 - 0.5,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Metadata;

    fn flat_image(value: [f32; 3]) -> LinearImage {
        LinearImage::new(16, 16, vec![value; 16 * 16], Metadata::default()).unwrap()
    }

    #[test]
    fn clone_copies_source_patch_and_respects_opacity() {
        let mut image = flat_image([0.2, 0.3, 0.4]);
        image.pixels[8 * 16 + 12] = [0.9, 0.1, 0.1];
        let repair = RepairSettings {
            id: 1,
            kind: RepairKind::Clone,
            center: NormalizedPoint::new(0.5, 0.5),
            radius: 0.1,
            source: Some(NormalizedPoint::new(0.75, 0.5)),
            feather: 0.2,
            opacity: 1.0,
            enabled: true,
        };
        let out = apply_repairs(&image, std::slice::from_ref(&repair)).unwrap();
        assert_eq!(out.pixels[8 * 16 + 8], [0.9, 0.1, 0.1]);

        let half = apply_repairs(
            &image,
            &[RepairSettings {
                opacity: 0.5,
                ..repair
            }],
        )
        .unwrap();
        let blended = half.pixels[8 * 16 + 8][0];
        assert!((blended - 0.55).abs() < 1.0e-4);
    }

    #[test]
    fn heal_without_source_fills_uniform_image_and_feathers() {
        let image = flat_image([0.5, 0.4, 0.3]);
        let repair = RepairSettings {
            id: 2,
            kind: RepairKind::Heal,
            center: NormalizedPoint::new(0.5, 0.5),
            radius: 0.2,
            source: None,
            feather: 0.5,
            opacity: 1.0,
            enabled: true,
        };
        let out = apply_repairs(&image, &[repair]).unwrap();
        for pixel in &out.pixels {
            for (value, reference) in pixel.iter().zip(image.pixels[0].iter()) {
                assert!((value - reference).abs() < 1.0e-4);
            }
        }
    }

    #[test]
    fn disabled_repairs_and_errors_are_handled() {
        let image = flat_image([0.1, 0.1, 0.1]);
        let clone = RepairSettings {
            id: 3,
            kind: RepairKind::Clone,
            center: NormalizedPoint::new(0.5, 0.5),
            radius: 0.1,
            source: None,
            feather: 0.0,
            opacity: 1.0,
            enabled: true,
        };
        assert!(matches!(
            apply_repairs(&image, std::slice::from_ref(&clone)),
            Err(HealError::MissingSource(3))
        ));
        let disabled = RepairSettings {
            enabled: false,
            ..clone
        };
        assert_eq!(apply_repairs(&image, &[disabled]).unwrap(), image);
    }
}
