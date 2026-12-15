//! Classical dust and scratch detection, infrared cleanup, and suggestion application.

use crate::frame::{LinearImage, NormalizedPoint};
use std::collections::VecDeque;
use std::fmt;

/// Distinguishes compact dust from elongated scratches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum DustKind {
    #[default]
    Spot,
    Scratch,
}

/// One dust or scratch suggestion in normalized image coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct DustSpot {
    pub center: NormalizedPoint,
    /// Radius as a fraction of the shorter image edge.
    pub radius: f32,
    /// Detection strength in `0..=1`.
    pub strength: f32,
    pub kind: DustKind,
}

/// Detector output.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DustDetection {
    pub spots: Vec<DustSpot>,
}

/// A dust-processing failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DustError {
    EmptyImage,
    DimensionMismatch,
    InvalidThreshold,
    InvalidSpot(&'static str),
}

impl fmt::Display for DustError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("image dimensions must be nonzero"),
            Self::DimensionMismatch => formatter.write_str("infrared channel size does not match"),
            Self::InvalidThreshold => formatter.write_str("threshold must be in 0..=1"),
            Self::InvalidSpot(reason) => write!(formatter, "invalid dust suggestion: {reason}"),
        }
    }
}

impl std::error::Error for DustError {}

/// Detects compact dust and elongated scratches from local luminance contrast.
pub fn detect_dust(image: &LinearImage, threshold: f32) -> Result<DustDetection, DustError> {
    if image.width == 0 || image.height == 0 {
        return Err(DustError::EmptyImage);
    }
    if !threshold.is_finite() || threshold <= 0.0 || threshold > 1.0 {
        return Err(DustError::InvalidThreshold);
    }
    let width = image.width as usize;
    let height = image.height as usize;
    let luminance: Vec<f32> = image
        .pixels
        .iter()
        .map(|pixel| (0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2]).clamp(0.0, 1.0))
        .collect();
    let background = box_blur_scalar(&luminance, width, height, 2);
    let mut residual = vec![0.0f32; luminance.len()];
    let mut mask = vec![false; luminance.len()];
    let margin = if width > 2 && height > 2 { 1 } else { 0 };
    for y in margin..height.saturating_sub(margin) {
        for x in margin..width.saturating_sub(margin) {
            let index = y * width + x;
            let difference = luminance[index] - background[index];
            residual[index] = difference;
            if difference.abs() >= threshold {
                mask[index] = true;
            }
        }
    }

    let mut visited = vec![false; luminance.len()];
    let mut queue = VecDeque::new();
    let mut spots = Vec::new();
    let max_components = 4096usize;
    let max_area = ((width * height) / 16).max(16);
    'scan: for y in 0..height {
        for x in 0..width {
            let start = y * width + x;
            if !mask[start] || visited[start] {
                continue;
            }
            visited[start] = true;
            queue.push_back((x, y));
            let mut area = 0usize;
            let mut weight = 0.0f64;
            let mut sum_x = 0.0f64;
            let mut sum_y = 0.0f64;
            let mut min_x = x;
            let mut max_x = x;
            let mut min_y = y;
            let mut max_y = y;
            let mut sum_residual = 0.0f64;
            let mut peak = 0.0f32;
            while let Some((cx, cy)) = queue.pop_front() {
                let index = cy * width + cx;
                let magnitude = residual[index].abs() as f64;
                area += 1;
                weight += magnitude;
                sum_x += cx as f64 * magnitude;
                sum_y += cy as f64 * magnitude;
                sum_residual += residual[index] as f64;
                peak = peak.max(residual[index].abs());
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = cx as i32 + dx;
                        let ny = cy as i32 + dy;
                        if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                            continue;
                        }
                        let neighbor = ny as usize * width + nx as usize;
                        if mask[neighbor] && !visited[neighbor] {
                            visited[neighbor] = true;
                            queue.push_back((nx as usize, ny as usize));
                        }
                    }
                }
            }
            if area < 1 || area > max_area {
                continue;
            }
            let center_x = if weight > 0.0 {
                sum_x / weight
            } else {
                (min_x + max_x) as f64 * 0.5
            };
            let center_y = if weight > 0.0 {
                sum_y / weight
            } else {
                (min_y + max_y) as f64 * 0.5
            };
            let box_w = max_x - min_x + 1;
            let box_h = max_y - min_y + 1;
            let max_dim = box_w.max(box_h);
            let min_dim = box_w.min(box_h).max(1);
            let kind = if max_dim >= 4 && max_dim >= min_dim * 4 {
                DustKind::Scratch
            } else {
                DustKind::Spot
            };
            let radius_pixels = match kind {
                DustKind::Scratch => max_dim as f32 * 0.5 + 1.0,
                DustKind::Spot => (area as f32 / std::f32::consts::PI).sqrt().max(1.0),
            };
            let short_edge = image.width.min(image.height) as f32;
            let radius = (radius_pixels / short_edge).clamp(0.001, 0.5);
            let strength =
                ((sum_residual.abs() / area.max(1) as f64) as f32 / threshold).clamp(0.0, 1.0);
            spots.push(DustSpot {
                center: NormalizedPoint::new(
                    ((center_x + 0.5) / width as f64) as f32,
                    ((center_y + 0.5) / height as f64) as f32,
                ),
                radius,
                strength: strength.max((peak / threshold).clamp(0.0, 1.0) * 0.5),
                kind,
            });
            if spots.len() >= max_components {
                break 'scan;
            }
        }
    }
    spots.sort_by(|a, b| {
        a.center
            .y
            .partial_cmp(&b.center.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                a.center
                    .x
                    .partial_cmp(&b.center.x)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    Ok(DustDetection { spots })
}

/// Applies reviewed or model-supplied dust and scratch suggestions.
pub fn apply_suggestions(
    image: &LinearImage,
    spots: &[DustSpot],
) -> Result<LinearImage, DustError> {
    if image.width == 0 || image.height == 0 {
        return Err(DustError::EmptyImage);
    }
    for spot in spots {
        if !spot.center.x.is_finite()
            || !spot.center.y.is_finite()
            || !(0.0..=1.0).contains(&spot.center.x)
            || !(0.0..=1.0).contains(&spot.center.y)
        {
            return Err(DustError::InvalidSpot("center must be normalized"));
        }
        if !spot.radius.is_finite() || spot.radius <= 0.0 || spot.radius > 1.0 {
            return Err(DustError::InvalidSpot("radius must be in (0, 1]"));
        }
        if !spot.strength.is_finite() || !(0.0..=1.0).contains(&spot.strength) {
            return Err(DustError::InvalidSpot("strength must be in 0..=1"));
        }
    }
    let mut output = image.clone();
    let width = image.width as f32;
    let height = image.height as f32;
    let short_edge = width.min(height);
    for spot in spots {
        let cx = spot.center.x * width;
        let cy = spot.center.y * height;
        let radius = (spot.radius * short_edge).max(0.5);
        let fill = ring_mean(&output, cx, cy, radius);
        let x0 = ((cx - radius).floor() as i64).clamp(0, image.width as i64 - 1) as u32;
        let x1 = ((cx + radius).ceil() as i64).clamp(0, image.width as i64) as u32;
        let y0 = ((cy - radius).floor() as i64).clamp(0, image.height as i64 - 1) as u32;
        let y1 = ((cy + radius).ceil() as i64).clamp(0, image.height as i64) as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                let distance = (dx * dx + dy * dy).sqrt();
                if distance >= radius {
                    continue;
                }
                let blend = if distance <= radius * 0.6 {
                    1.0
                } else {
                    smoothstep((radius - distance) / (radius * 0.4).max(1.0e-6))
                };
                let alpha = (blend * spot.strength).clamp(0.0, 1.0);
                let index = y as usize * image.width as usize + x as usize;
                for (channel, fill_value) in output.pixels[index].iter_mut().zip(fill.iter()) {
                    *channel = *channel * (1.0 - alpha) + fill_value * alpha;
                }
            }
        }
    }
    Ok(output)
}

/// Replaces dust-marked areas using an optional infrared channel.
pub fn apply_infrared_cleanup(
    image: &LinearImage,
    infrared: &LinearImage,
    threshold: f32,
) -> Result<(LinearImage, usize), DustError> {
    if image.width == 0 || image.height == 0 {
        return Err(DustError::EmptyImage);
    }
    if image.width != infrared.width || image.height != infrared.height {
        return Err(DustError::DimensionMismatch);
    }
    if !threshold.is_finite() || threshold <= 0.0 || threshold > 1.0 {
        return Err(DustError::InvalidThreshold);
    }
    let width = image.width as usize;
    let height = image.height as usize;
    let ir_luma: Vec<f32> = infrared
        .pixels
        .iter()
        .map(|pixel| (0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2]).clamp(0.0, 1.0))
        .collect();
    let background = box_blur_scalar(&ir_luma, width, height, 2);
    let mut marked = vec![false; width * height];
    let mut count = 0usize;
    for index in 0..width * height {
        if background[index] - ir_luma[index] >= threshold {
            marked[index] = true;
            count += 1;
        }
    }
    let mut output = image.clone();
    let source = image.pixels.clone();
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            if !marked[index] {
                continue;
            }
            let mut sum = [0.0f32; 3];
            let mut weight = 0.0f32;
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                        continue;
                    }
                    let neighbor = ny as usize * width + nx as usize;
                    if marked[neighbor] {
                        continue;
                    }
                    let distance = (dx * dx + dy * dy) as f32;
                    let sample_weight = 1.0 / (1.0 + distance);
                    for (total, value) in sum.iter_mut().zip(source[neighbor].iter()) {
                        *total += value * sample_weight;
                    }
                    weight += sample_weight;
                }
            }
            if weight > 0.0 {
                for (channel, total) in output.pixels[index].iter_mut().zip(sum.iter()) {
                    *channel = total / weight;
                }
            }
        }
    }
    Ok((output, count))
}

fn box_blur_scalar(source: &[f32], width: usize, height: usize, radius: usize) -> Vec<f32> {
    if width == 0 || height == 0 || radius == 0 {
        return source.to_vec();
    }
    let window = (radius * 2 + 1) as f32;
    let mut horizontal = vec![0.0f32; source.len()];
    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let mut total = 0.0;
            for delta in 0..=radius * 2 {
                let sample = x as isize + delta as isize - radius as isize;
                let clamped = sample.clamp(0, width as isize - 1) as usize;
                total += source[row + clamped];
            }
            horizontal[row + x] = total / window;
        }
    }
    let mut output = vec![0.0f32; source.len()];
    for y in 0..height {
        for x in 0..width {
            let mut total = 0.0;
            for delta in 0..=radius * 2 {
                let sample = y as isize + delta as isize - radius as isize;
                let clamped = sample.clamp(0, height as isize - 1) as usize;
                total += horizontal[clamped * width + x];
            }
            output[y * width + x] = total / window;
        }
    }
    output
}

fn ring_mean(image: &LinearImage, cx: f32, cy: f32, radius: f32) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    let mut count = 0.0f32;
    let inner = radius * 0.85;
    let outer = radius * 1.35 + 1.0;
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

fn smoothstep(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Metadata;

    fn gray_image(width: u32, height: u32, value: f32) -> LinearImage {
        LinearImage::new(
            width,
            height,
            vec![[value, value, value]; width as usize * height as usize],
            Metadata::default(),
        )
        .unwrap()
    }

    #[test]
    fn clean_plate_has_no_detections() {
        let image = gray_image(32, 32, 0.5);
        let detection = detect_dust(&image, 0.1).unwrap();
        assert!(detection.spots.is_empty());
    }

    #[test]
    fn detects_spots_and_scratches_deterministically() {
        let mut image = gray_image(64, 64, 0.5);
        for y in 9..12 {
            for x in 14..17 {
                image.pixels[y * 64 + x] = [0.95, 0.95, 0.95];
            }
        }
        for x in 30..50 {
            image.pixels[40 * 64 + x] = [0.95, 0.95, 0.95];
            image.pixels[41 * 64 + x] = [0.95, 0.95, 0.95];
        }
        let a = detect_dust(&image, 0.15).unwrap();
        let b = detect_dust(&image, 0.15).unwrap();
        assert_eq!(a, b);
        assert!(!a.spots.is_empty());
        assert!(a.spots.iter().any(|spot| spot.kind == DustKind::Scratch));
        assert!(a.spots.iter().any(|spot| spot.kind == DustKind::Spot));
    }

    #[test]
    fn suggestions_fill_marked_spot() {
        let mut image = gray_image(32, 32, 0.4);
        image.pixels[16 * 32 + 16] = [0.95, 0.95, 0.95];
        let spot = DustSpot {
            center: NormalizedPoint::new(0.5, 0.5),
            radius: 0.1,
            strength: 1.0,
            kind: DustKind::Spot,
        };
        let cleaned = apply_suggestions(&image, &[spot]).unwrap();
        assert!((cleaned.pixels[16 * 32 + 16][0] - 0.4).abs() < 1.0e-3);

        let bad = DustSpot {
            center: NormalizedPoint::new(0.5, 0.5),
            radius: 0.0,
            strength: 1.0,
            kind: DustKind::Spot,
        };
        assert!(matches!(
            apply_suggestions(&image, &[bad]),
            Err(DustError::InvalidSpot(_))
        ));
    }

    #[test]
    fn infrared_cleanup_replaces_dark_ir_spots() {
        let color = gray_image(24, 24, 0.6);
        let mut infrared = gray_image(24, 24, 0.9);
        for y in 10..14 {
            for x in 10..14 {
                infrared.pixels[y * 24 + x] = [0.05, 0.05, 0.05];
            }
        }
        let (cleaned, count) = apply_infrared_cleanup(&color, &infrared, 0.2).unwrap();
        assert!(count >= 16);
        let center = cleaned.pixels[12 * 24 + 12][0];
        assert!((center - 0.6).abs() < 1.0e-3);

        let (clean, unchanged) =
            apply_infrared_cleanup(&color, &gray_image(24, 24, 0.9), 0.2).unwrap();
        assert_eq!(unchanged, 0);
        assert_eq!(clean, color);
        assert!(matches!(
            apply_infrared_cleanup(&color, &gray_image(4, 4, 0.9), 0.2),
            Err(DustError::DimensionMismatch)
        ));
    }
}
