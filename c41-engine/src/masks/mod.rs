//! Mask rasterization, feathering, and combining.

use crate::frame::{LinearImage, PixelSize};
use crate::settings::{Mask, MaskCombine, MaskShape};
use std::fmt;

/// Scalar coverage in `0..=1`, row-major, one value per pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct CoverageMap {
    pub width: u32,
    pub height: u32,
    pub values: Vec<f32>,
}

impl CoverageMap {
    /// Creates a zeroed coverage map.
    pub fn zeros(size: PixelSize) -> Self {
        Self {
            width: size.width,
            height: size.height,
            values: vec![0.0; size.area().unwrap_or(0)],
        }
    }

    /// Creates a map from existing values and checks its size.
    pub fn from_values(width: u32, height: u32, values: Vec<f32>) -> Result<Self, MaskError> {
        let expected = PixelSize::new(width, height)
            .area()
            .ok_or(MaskError::DimensionOverflow)?;
        if values.len() != expected {
            return Err(MaskError::DimensionMismatch {
                expected,
                actual: values.len(),
            });
        }
        Ok(Self {
            width,
            height,
            values,
        })
    }

    /// The map dimensions.
    pub const fn size(&self) -> PixelSize {
        PixelSize::new(self.width, self.height)
    }

    /// Returns the coverage at one pixel.
    pub fn get(&self, x: u32, y: u32) -> Option<f32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.values
            .get(y as usize * self.width as usize + x as usize)
            .copied()
    }
}

/// A mask rasterization failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaskError {
    EmptyImage,
    DimensionOverflow,
    DimensionMismatch { expected: usize, actual: usize },
    InvalidShape(&'static str),
}

impl fmt::Display for MaskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("image dimensions must be nonzero"),
            Self::DimensionOverflow => formatter.write_str("mask dimensions overflow"),
            Self::DimensionMismatch { expected, actual } => {
                write!(
                    formatter,
                    "expected {expected} coverage values, got {actual}"
                )
            }
            Self::InvalidShape(reason) => write!(formatter, "invalid mask shape: {reason}"),
        }
    }
}

impl std::error::Error for MaskError {}

/// Rasterizes one mask shape against an image.
pub fn rasterize_shape(shape: &MaskShape, image: &LinearImage) -> Result<CoverageMap, MaskError> {
    let size = image.size();
    if size.is_empty() {
        return Err(MaskError::EmptyImage);
    }
    let mut map = CoverageMap::zeros(size);
    let width = width_f32(size);
    let height = height_f32(size);
    let short_edge = size.width.min(size.height) as f32;

    match shape {
        MaskShape::Brush { strokes } => {
            if strokes.is_empty() {
                return Err(MaskError::InvalidShape("brush stroke list is empty"));
            }
            let mut best = vec![0.0f32; map.values.len()];
            for stroke in strokes {
                if stroke.points.is_empty() {
                    continue;
                }
                let points: Vec<(f32, f32, f32)> = stroke
                    .points
                    .iter()
                    .map(|point| {
                        (
                            point.position.x * width,
                            point.position.y * height,
                            point.pressure.clamp(0.0, 1.0),
                        )
                    })
                    .collect();
                if points.len() == 1 {
                    apply_brush_point(
                        &mut best,
                        size,
                        points[0],
                        stroke.radius * short_edge,
                        stroke.hardness,
                        stroke.flow,
                    );
                    continue;
                }
                for pair in points.windows(2) {
                    apply_brush_segment(
                        &mut best,
                        size,
                        pair[0],
                        pair[1],
                        stroke.radius * short_edge,
                        stroke.hardness,
                        stroke.flow,
                    );
                }
            }
            map.values = best;
        }
        MaskShape::Linear { start, end } => {
            let dx = (end.x - start.x) * width;
            let dy = (end.y - start.y) * height;
            let length_squared = dx * dx + dy * dy;
            if length_squared <= 1.0e-12 {
                return Err(MaskError::InvalidShape("linear gradient has zero length"));
            }
            for y in 0..size.height {
                for x in 0..size.width {
                    let px = (x as f32 + 0.5) / width;
                    let py = (y as f32 + 0.5) / height;
                    let vx = (px - start.x) * width;
                    let vy = (py - start.y) * height;
                    let t = ((vx * dx + vy * dy) / length_squared).clamp(0.0, 1.0);
                    map.values[y as usize * size.width as usize + x as usize] = 1.0 - t;
                }
            }
        }
        MaskShape::Radial {
            center,
            radius_x,
            radius_y,
            rotation_degrees,
        } => {
            if *radius_x <= 0.0 || *radius_y <= 0.0 {
                return Err(MaskError::InvalidShape("radial radius must be positive"));
            }
            let cx = center.x * width;
            let cy = center.y * height;
            let rx = radius_x * short_edge;
            let ry = radius_y * short_edge;
            let angle = -rotation_degrees.to_radians();
            let cos = angle.cos();
            let sin = angle.sin();
            for y in 0..size.height {
                for x in 0..size.width {
                    let dx = x as f32 + 0.5 - cx;
                    let dy = y as f32 + 0.5 - cy;
                    let rx_rot = dx * cos - dy * sin;
                    let ry_rot = dx * sin + dy * cos;
                    let distance = ((rx_rot / rx).powi(2) + (ry_rot / ry).powi(2)).sqrt();
                    map.values[y as usize * size.width as usize + x as usize] =
                        if distance <= 1.0 { 1.0 } else { 0.0 };
                }
            }
        }
        MaskShape::Luminosity { min, max } => {
            let low = min.min(*max);
            let high = min.max(*max);
            for (index, pixel) in image.pixels.iter().enumerate() {
                let luminance = working_luminance(*pixel);
                map.values[index] = range_coverage(luminance, low, high);
            }
        }
        MaskShape::ColorRange(range) => {
            let distance_scale = 3.0f32.sqrt();
            let tolerance = range.tolerance.max(1.0e-6);
            for (index, pixel) in image.pixels.iter().enumerate() {
                let difference = [
                    pixel[0] - range.sample[0],
                    pixel[1] - range.sample[1],
                    pixel[2] - range.sample[2],
                ];
                let distance = (difference[0] * difference[0]
                    + difference[1] * difference[1]
                    + difference[2] * difference[2])
                    .sqrt()
                    / distance_scale;
                map.values[index] = (1.0 - distance / tolerance).clamp(0.0, 1.0);
            }
        }
        MaskShape::External { grid, .. } => {
            if grid.width == 0 || grid.height == 0 {
                return Err(MaskError::InvalidShape("coverage grid is empty"));
            }
            let expected = (grid.width as usize)
                .checked_mul(grid.height as usize)
                .ok_or(MaskError::DimensionOverflow)?;
            if grid.values.len() != expected {
                return Err(MaskError::DimensionMismatch {
                    expected,
                    actual: grid.values.len(),
                });
            }
            if grid.width == size.width && grid.height == size.height {
                map.values.copy_from_slice(&grid.values);
            } else {
                for y in 0..size.height {
                    let gy = (y as f32 + 0.5) / height * grid.height as f32 - 0.5;
                    for x in 0..size.width {
                        let gx = (x as f32 + 0.5) / width * grid.width as f32 - 0.5;
                        map.values[y as usize * size.width as usize + x as usize] =
                            sample_grid(&grid.values, grid.width, grid.height, gx, gy);
                    }
                }
            }
        }
    }
    Ok(map)
}

/// Rasterizes and combines a local adjustment's mask stack.
pub fn evaluate_mask_chain(masks: &[Mask], image: &LinearImage) -> Result<CoverageMap, MaskError> {
    let size = image.size();
    if size.is_empty() {
        return Err(MaskError::EmptyImage);
    }
    let mut accumulated = CoverageMap::zeros(size);
    for mask in masks {
        let mut current = rasterize_shape(&mask.shape, image)?;
        if mask.invert {
            for value in &mut current.values {
                *value = 1.0 - *value;
            }
        }
        let radius = feather_radius(mask.feather, size);
        if radius > 0 {
            blur_coverage(&mut current, radius);
        }
        let density = (mask.density / 100.0).clamp(0.0, 1.0);
        for value in &mut current.values {
            *value = (*value * density).clamp(0.0, 1.0);
        }
        match mask.combine {
            MaskCombine::Replace => accumulated.values = current.values,
            MaskCombine::Intersect => {
                for (base, addition) in accumulated.values.iter_mut().zip(&current.values) {
                    *base = (*base * *addition).clamp(0.0, 1.0);
                }
            }
            MaskCombine::Subtract => {
                for (base, removal) in accumulated.values.iter_mut().zip(&current.values) {
                    *base = (*base * (1.0 - *removal)).clamp(0.0, 1.0);
                }
            }
        }
    }
    Ok(accumulated)
}

fn width_f32(size: PixelSize) -> f32 {
    size.width as f32
}

fn height_f32(size: PixelSize) -> f32 {
    size.height as f32
}

fn working_luminance(pixel: [f32; 3]) -> f32 {
    (0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2]).clamp(0.0, 1.0)
}

fn range_coverage(value: f32, low: f32, high: f32) -> f32 {
    if value < low || value > high {
        return 0.0;
    }
    let edge = 0.01f32.min((high - low) * 0.5);
    if edge <= 0.0 {
        return 1.0;
    }
    let rise = ((value - low) / edge).clamp(0.0, 1.0);
    let fall = ((high - value) / edge).clamp(0.0, 1.0);
    smoothstep(rise).min(smoothstep(fall))
}

fn smoothstep(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sample_grid(values: &[f32], width: u32, height: u32, gx: f32, gy: f32) -> f32 {
    let x0 = gx.floor() as i32;
    let y0 = gy.floor() as i32;
    let fx = gx - x0 as f32;
    let fy = gy - y0 as f32;
    let get = |x: i32, y: i32| -> f32 {
        let cx = x.clamp(0, width as i32 - 1) as usize;
        let cy = y.clamp(0, height as i32 - 1) as usize;
        values[cy * width as usize + cx]
    };
    let top = get(x0, y0) * (1.0 - fx) + get(x0 + 1, y0) * fx;
    let bottom = get(x0, y0 + 1) * (1.0 - fx) + get(x0 + 1, y0 + 1) * fx;
    top * (1.0 - fy) + bottom * fy
}

fn apply_brush_segment(
    best: &mut [f32],
    size: PixelSize,
    start: (f32, f32, f32),
    end: (f32, f32, f32),
    base_radius: f32,
    hardness: f32,
    flow: f32,
) {
    let min_x = start.0.min(end.0) - base_radius * 2.0;
    let max_x = start.0.max(end.0) + base_radius * 2.0;
    let min_y = start.1.min(end.1) - base_radius * 2.0;
    let max_y = start.1.max(end.1) + base_radius * 2.0;
    let x_start = min_x.floor().max(0.0) as u32;
    let x_end = (max_x.ceil() as i64).clamp(0, size.width as i64) as u32;
    let y_start = min_y.floor().max(0.0) as u32;
    let y_end = (max_y.ceil() as i64).clamp(0, size.height as i64) as u32;
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let length_squared = dx * dx + dy * dy;
    for y in y_start..y_end {
        for x in x_start..x_end {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let t = if length_squared <= 1.0e-12 {
                0.0
            } else {
                (((px - start.0) * dx + (py - start.1) * dy) / length_squared).clamp(0.0, 1.0)
            };
            let cx = start.0 + dx * t;
            let cy = start.1 + dy * t;
            let distance = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            let pressure = start.2 + (end.2 - start.2) * t;
            let radius = base_radius * pressure;
            if radius <= 0.0 {
                continue;
            }
            let coverage = brush_coverage(distance, radius, hardness, flow);
            let index = y as usize * size.width as usize + x as usize;
            if coverage > best[index] {
                best[index] = coverage;
            }
        }
    }
}

fn apply_brush_point(
    best: &mut [f32],
    size: PixelSize,
    point: (f32, f32, f32),
    base_radius: f32,
    hardness: f32,
    flow: f32,
) {
    apply_brush_segment(best, size, point, point, base_radius, hardness, flow);
}

fn brush_coverage(distance: f32, radius: f32, hardness: f32, flow: f32) -> f32 {
    if distance >= radius {
        return 0.0;
    }
    let hardness = hardness.clamp(0.0, 1.0);
    let inner = radius * hardness;
    if distance <= inner {
        return flow.clamp(0.0, 1.0);
    }
    let span = (radius - inner).max(1.0e-6);
    let t = (radius - distance) / span;
    flow.clamp(0.0, 1.0) * smoothstep(t)
}

fn feather_radius(feather: f32, size: PixelSize) -> u32 {
    let fraction = (feather / 100.0).clamp(0.0, 1.0) * 0.1;
    let pixels = (fraction * size.width.min(size.height) as f32).round();
    if pixels.is_finite() && pixels >= 1.0 {
        pixels as u32
    } else {
        0
    }
}

fn blur_coverage(map: &mut CoverageMap, radius: u32) {
    let width = map.width as usize;
    let height = map.height as usize;
    if width == 0 || height == 0 || radius == 0 {
        return;
    }
    let mut temp = vec![0.0f32; map.values.len()];
    for _ in 0..2 {
        box_blur_horizontal(&map.values, &mut temp, width, height, radius as usize);
        box_blur_vertical(&temp, &mut map.values, width, height, radius as usize);
    }
}

fn box_blur_horizontal(
    source: &[f32],
    target: &mut [f32],
    width: usize,
    height: usize,
    radius: usize,
) {
    let window = (radius * 2 + 1) as f32;
    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let mut total = 0.0;
            for delta in 0..=radius * 2 {
                let sample = x as isize + delta as isize - radius as isize;
                let clamped = sample.clamp(0, width as isize - 1) as usize;
                total += source[row + clamped];
            }
            target[row + x] = total / window;
        }
    }
}

fn box_blur_vertical(
    source: &[f32],
    target: &mut [f32],
    width: usize,
    height: usize,
    radius: usize,
) {
    let window = (radius * 2 + 1) as f32;
    for x in 0..width {
        for y in 0..height {
            let mut total = 0.0;
            for delta in 0..=radius * 2 {
                let sample = y as isize + delta as isize - radius as isize;
                let clamped = sample.clamp(0, height as isize - 1) as usize;
                total += source[clamped * width + x];
            }
            target[y * width + x] = total / window;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{Metadata, NormalizedPoint};
    use crate::settings::{BrushPoint, BrushStroke, ColorRangeMask, CoverageGrid, MaskCombine};

    fn image(width: u32, height: u32) -> LinearImage {
        let pixels = (0..width * height)
            .map(|index| {
                let t = index as f32 / (width * height).max(1) as f32;
                [t, t, t]
            })
            .collect();
        LinearImage::new(width, height, pixels, Metadata::default()).unwrap()
    }

    fn mask(shape: MaskShape) -> Mask {
        Mask {
            id: 1,
            name: None,
            shape,
            combine: MaskCombine::Replace,
            invert: false,
            feather: 0.0,
            density: 100.0,
        }
    }

    #[test]
    fn linear_gradient_runs_from_start_to_end() {
        let img = image(100, 4);
        let shape = MaskShape::Linear {
            start: NormalizedPoint::new(0.0, 0.5),
            end: NormalizedPoint::new(1.0, 0.5),
        };
        let coverage = rasterize_shape(&shape, &img).unwrap();
        let left = coverage.get(0, 0).unwrap();
        let right = coverage.get(99, 0).unwrap();
        assert!(left > 0.98, "{left}");
        assert!(right < 0.02, "{right}");
        let mut m = mask(shape);
        m.invert = true;
        let inverted = evaluate_mask_chain(&[m], &img).unwrap();
        assert!((inverted.get(0, 0).unwrap() - (1.0 - left)).abs() < 1.0e-6);
    }

    #[test]
    fn radial_and_brush_shapes_cover_expected_areas() {
        let img = image(64, 64);
        let radial = MaskShape::Radial {
            center: NormalizedPoint::new(0.5, 0.5),
            radius_x: 0.25,
            radius_y: 0.25,
            rotation_degrees: 0.0,
        };
        let coverage = rasterize_shape(&radial, &img).unwrap();
        assert!(coverage.get(32, 32).unwrap() > 0.99);
        assert_eq!(coverage.get(0, 0).unwrap(), 0.0);

        let brush = MaskShape::Brush {
            strokes: vec![BrushStroke {
                points: vec![BrushPoint {
                    position: NormalizedPoint::new(0.5, 0.5),
                    pressure: 1.0,
                }],
                radius: 0.1,
                hardness: 0.5,
                flow: 1.0,
            }],
        };
        let coverage = rasterize_shape(&brush, &img).unwrap();
        assert!(coverage.get(32, 32).unwrap() > 0.9);
        assert_eq!(coverage.get(0, 0).unwrap(), 0.0);
    }

    #[test]
    fn external_grids_resample_and_algebra_combines() {
        let img = image(4, 4);
        let grid = CoverageGrid {
            width: 2,
            height: 2,
            values: vec![1.0, 0.0, 0.0, 1.0],
        };
        let first = mask(MaskShape::External {
            source: "sky".to_string(),
            grid,
        });
        let second = Mask {
            id: 2,
            combine: MaskCombine::Subtract,
            feather: 0.0,
            density: 100.0,
            ..mask(MaskShape::Luminosity { min: 0.0, max: 1.0 })
        };
        let combined = evaluate_mask_chain(&[first, second], &img).unwrap();
        assert!(combined.values.iter().all(|value| *value <= 1.0));
        assert!(combined.values.iter().any(|value| *value > 0.0));

        let exact = CoverageGrid {
            width: 4,
            height: 4,
            values: (0..16).map(|index| index as f32 / 15.0).collect(),
        };
        let map = rasterize_shape(
            &MaskShape::External {
                source: "exact".to_string(),
                grid: exact.clone(),
            },
            &img,
        )
        .unwrap();
        assert_eq!(map.values, exact.values);

        let bad = CoverageGrid {
            width: 2,
            height: 2,
            values: vec![0.0; 3],
        };
        assert!(matches!(
            rasterize_shape(
                &MaskShape::External {
                    source: "bad".to_string(),
                    grid: bad
                },
                &img
            ),
            Err(MaskError::DimensionMismatch { .. })
        ));
    }

    #[test]
    fn luminosity_and_color_ranges_select_pixels() {
        let img = LinearImage::new(
            2,
            1,
            vec![[0.05, 0.05, 0.05], [0.9, 0.9, 0.9]],
            Metadata::default(),
        )
        .unwrap();
        let dark = rasterize_shape(&MaskShape::Luminosity { min: 0.0, max: 0.2 }, &img).unwrap();
        assert!(dark.get(0, 0).unwrap() > 0.5);
        assert_eq!(dark.get(1, 0).unwrap(), 0.0);

        let color = ColorRangeMask {
            sample: [0.9, 0.9, 0.9],
            tolerance: 0.1,
        };
        let selected = rasterize_shape(&MaskShape::ColorRange(color), &img).unwrap();
        assert_eq!(selected.get(0, 0).unwrap(), 0.0);
        assert!(selected.get(1, 0).unwrap() > 0.9);
    }

    #[test]
    fn feather_softens_edges_and_preserves_uniform_maps() {
        let img = image(64, 64);
        let hard = Mask {
            id: 1,
            name: None,
            shape: MaskShape::Linear {
                start: NormalizedPoint::new(0.5, 0.0),
                end: NormalizedPoint::new(1.0, 0.0),
            },
            combine: MaskCombine::Replace,
            invert: false,
            feather: 0.0,
            density: 100.0,
        };
        let soft = Mask {
            feather: 50.0,
            ..hard.clone()
        };
        let a = evaluate_mask_chain(&[hard], &img).unwrap();
        let b = evaluate_mask_chain(&[soft], &img).unwrap();
        let edge_a = a.get(32, 0).unwrap();
        let edge_b = b.get(32, 0).unwrap();
        assert!((edge_a - edge_b).abs() > 1.0e-6);
        assert!(b.values.iter().all(|v| (0.0..=1.0).contains(v)));

        let uniform = Mask {
            id: 1,
            name: None,
            shape: MaskShape::Luminosity { min: 0.0, max: 1.0 },
            combine: MaskCombine::Replace,
            invert: false,
            feather: 100.0,
            density: 100.0,
        };
        let map = evaluate_mask_chain(&[uniform], &img).unwrap();
        assert!(map.values.iter().all(|value| *value > 0.5));
    }
}
