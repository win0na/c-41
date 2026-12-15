//! Crop, straighten, rotation, perspective, and resizing.

use crate::frame::{LinearImage, MAX_DIMENSION, NormalizedPoint, PixelSize};
use crate::settings::geometry::{GeometrySettings, ResampleMethod, ResizeSettings, Rotation};
use std::fmt;

/// A geometry transform failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GeometryError {
    EmptyImage,
    InvalidCrop,
    InvalidResize(&'static str),
    DimensionOverflow,
    SingularTransform,
}

impl fmt::Display for GeometryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("image dimensions must be nonzero"),
            Self::InvalidCrop => formatter.write_str("crop must contain at least one pixel"),
            Self::InvalidResize(reason) => write!(formatter, "invalid resize: {reason}"),
            Self::DimensionOverflow => formatter.write_str("geometry dimensions overflow"),
            Self::SingularTransform => formatter.write_str("geometry transform is singular"),
        }
    }
}

impl std::error::Error for GeometryError {}

/// Computes output dimensions for a resize request.
pub fn resize_dimensions(
    source: PixelSize,
    resize: &ResizeSettings,
) -> Result<PixelSize, GeometryError> {
    if source.is_empty() {
        return Err(GeometryError::EmptyImage);
    }
    let (width, height) = match (resize.width, resize.height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => {
            let scaled = (source.height as f64 * w as f64 / source.width as f64)
                .round()
                .max(1.0);
            (w, scaled as u32)
        }
        (None, Some(h)) => {
            let scaled = (source.width as f64 * h as f64 / source.height as f64)
                .round()
                .max(1.0);
            (scaled as u32, h)
        }
        (None, None) => {
            return Err(GeometryError::InvalidResize(
                "one of width or height is required",
            ));
        }
    };
    let (width, height) = if resize.allow_upscale {
        (width, height)
    } else {
        (width.min(source.width), height.min(source.height))
    };
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(GeometryError::InvalidResize("dimensions out of range"));
    }
    Ok(PixelSize::new(width, height))
}

/// Applies geometry settings in this order: perspective and straighten warp,
/// crop, quarter-turn rotation and flips, then resize.
pub fn apply_geometry(
    image: &LinearImage,
    settings: &GeometrySettings,
) -> Result<LinearImage, GeometryError> {
    if image.width == 0 || image.height == 0 {
        return Err(GeometryError::EmptyImage);
    }
    let identity_warp = settings.straighten_angle == 0.0
        && settings.perspective.vertical == 0.0
        && settings.perspective.horizontal == 0.0
        && settings.perspective.rotate == 0.0
        && settings.perspective.aspect == 0.0
        && (settings.perspective.scale - 100.0).abs() < 1.0e-6;
    let full_crop = settings.crop.x == 0.0
        && settings.crop.y == 0.0
        && settings.crop.width == 1.0
        && settings.crop.height == 1.0;

    let mut current = if identity_warp {
        image.clone()
    } else {
        warp_perspective(
            image,
            settings.straighten_angle + settings.perspective.rotate,
            settings.perspective.vertical,
            settings.perspective.horizontal,
            settings.perspective.aspect,
            settings.perspective.scale,
        )?
    };

    if !full_crop {
        current = crop(&current, settings.crop)?;
    }
    if settings.rotation != Rotation::None {
        current = rotate_quarter_turns(&current, settings.rotation)?;
    }
    if settings.flip_horizontal {
        current = flip_horizontal(&current);
    }
    if settings.flip_vertical {
        current = flip_vertical(&current);
    }
    current.metadata.orientation = 1;
    Ok(current)
}

/// Applies a resize request to a linear image.
pub fn resize(image: &LinearImage, resize: &ResizeSettings) -> Result<LinearImage, GeometryError> {
    let target = resize_dimensions(image.size(), resize)?;
    if target == image.size() {
        return Ok(image.clone());
    }
    resample(image, target, resize.method)
}

fn crop(
    image: &LinearImage,
    rect: crate::frame::NormalizedRect,
) -> Result<LinearImage, GeometryError> {
    let x0 = (rect.x * image.width as f32)
        .round()
        .clamp(0.0, image.width as f32) as u32;
    let y0 = (rect.y * image.height as f32)
        .round()
        .clamp(0.0, image.height as f32) as u32;
    let x1 = ((rect.x + rect.width) * image.width as f32)
        .round()
        .clamp(0.0, image.width as f32) as u32;
    let y1 = ((rect.y + rect.height) * image.height as f32)
        .round()
        .clamp(0.0, image.height as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return Err(GeometryError::InvalidCrop);
    }
    let width = x1 - x0;
    let height = y1 - y0;
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for y in y0..y1 {
        let row = y as usize * image.width as usize;
        let start = row + x0 as usize;
        let end = start + width as usize;
        pixels.extend_from_slice(&image.pixels[start..end]);
    }
    LinearImage::new(width, height, pixels, image.metadata.clone())
        .map_err(|_| GeometryError::DimensionOverflow)
}

fn rotate_quarter_turns(
    image: &LinearImage,
    rotation: Rotation,
) -> Result<LinearImage, GeometryError> {
    let swap = matches!(rotation, Rotation::Clockwise90 | Rotation::Clockwise270);
    let width = if swap { image.height } else { image.width };
    let height = if swap { image.width } else { image.height };
    let mut pixels = vec![[0.0f32; 3]; width as usize * height as usize];
    for y in 0..image.height {
        for x in 0..image.width {
            let source = image.pixels[y as usize * image.width as usize + x as usize];
            let (dx, dy) = match rotation {
                Rotation::None => (x, y),
                Rotation::Clockwise90 => (image.height - 1 - y, x),
                Rotation::Clockwise180 => (image.width - 1 - x, image.height - 1 - y),
                Rotation::Clockwise270 => (y, image.width - 1 - x),
            };
            pixels[dy as usize * width as usize + dx as usize] = source;
        }
    }
    LinearImage::new(width, height, pixels, image.metadata.clone())
        .map_err(|_| GeometryError::DimensionOverflow)
}

fn flip_horizontal(image: &LinearImage) -> LinearImage {
    let mut pixels = image.pixels.clone();
    for y in 0..image.height {
        let row = y as usize * image.width as usize;
        for x in 0..image.width / 2 {
            let opposite = image.width as usize - 1 - x as usize;
            pixels.swap(row + x as usize, row + opposite);
        }
    }
    LinearImage {
        width: image.width,
        height: image.height,
        pixels,
        metadata: image.metadata.clone(),
    }
}

fn flip_vertical(image: &LinearImage) -> LinearImage {
    let mut pixels = image.pixels.clone();
    let row_len = image.width as usize;
    for y in 0..image.height / 2 {
        let top = y as usize * row_len;
        let bottom = (image.height as usize - 1 - y as usize) * row_len;
        for x in 0..row_len {
            pixels.swap(top + x, bottom + x);
        }
    }
    LinearImage {
        width: image.width,
        height: image.height,
        pixels,
        metadata: image.metadata.clone(),
    }
}

fn warp_perspective(
    image: &LinearImage,
    angle_degrees: f32,
    vertical: f32,
    horizontal: f32,
    aspect: f32,
    scale_percent: f32,
) -> Result<LinearImage, GeometryError> {
    let aspect_factor = (1.0 + aspect as f64 / 200.0).max(0.05);
    let scale = (scale_percent as f64 / 100.0).max(0.01);
    let vk = vertical as f64 / 200.0;
    let hk = horizontal as f64 / 200.0;

    let corners = [
        (-0.5 * (1.0 + vk), -0.5 * (1.0 + hk)),
        (0.5 * (1.0 + vk), -0.5 * (1.0 - hk)),
        (-0.5 * (1.0 - vk), 0.5 * (1.0 + hk)),
        (0.5 * (1.0 - vk), 0.5 * (1.0 - hk)),
    ];
    let angle = (angle_degrees as f64).to_radians();
    let cos = angle.cos();
    let sin = angle.sin();
    let mut destination = [(0.0f64, 0.0f64); 4];
    for (index, (x, y)) in corners.into_iter().enumerate() {
        let x = x * aspect_factor;
        let y = y / aspect_factor;
        let rx = x * cos - y * sin;
        let ry = x * sin + y * cos;
        destination[index] = (rx * scale + 0.5, ry * scale + 0.5);
    }
    let source = [(0.0f64, 0.0f64), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
    let forward = homography(&source, &destination).ok_or(GeometryError::SingularTransform)?;
    let inverse = invert_homography(forward).ok_or(GeometryError::SingularTransform)?;

    let width = image.width as usize;
    let height = image.height as usize;
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let dx = (x as f64 + 0.5) / width as f64;
            let dy = (y as f64 + 0.5) / height as f64;
            let mapped = apply_homography(inverse, dx, dy);
            let sx = (mapped.0 * image.width as f64 - 0.5) as f32;
            let sy = (mapped.1 * image.height as f64 - 0.5) as f32;
            pixels.push(sample_bilinear(image, sx, sy));
        }
    }
    LinearImage::new(image.width, image.height, pixels, image.metadata.clone())
        .map_err(|_| GeometryError::DimensionOverflow)
}

fn homography(source: &[(f64, f64); 4], dest: &[(f64, f64); 4]) -> Option<[[f64; 3]; 3]> {
    let mut matrix = [[0.0f64; 9]; 8];
    for index in 0..4 {
        let (x, y) = source[index];
        let (u, v) = dest[index];
        let rows = [
            [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u],
            [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v],
        ];
        matrix[index * 2] = rows[0];
        matrix[index * 2 + 1] = rows[1];
    }
    for column in 0..8 {
        let pivot = (column..8).max_by(|a, b| {
            matrix[*a][column]
                .abs()
                .partial_cmp(&matrix[*b][column].abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
        if matrix[pivot][column].abs() < 1.0e-12 {
            return None;
        }
        matrix.swap(column, pivot);
        let divisor = matrix[column][column];
        for entry in &mut matrix[column][column..] {
            *entry /= divisor;
        }
        let pivot_row = matrix[column];
        for (row_index, row_values) in matrix.iter_mut().enumerate() {
            if row_index == column {
                continue;
            }
            let factor = row_values[column];
            if factor == 0.0 {
                continue;
            }
            for (value, pivot_value) in row_values[column..]
                .iter_mut()
                .zip(pivot_row[column..].iter())
            {
                *value -= factor * *pivot_value;
            }
        }
    }
    let h = [
        matrix[0][8],
        matrix[1][8],
        matrix[2][8],
        matrix[3][8],
        matrix[4][8],
        matrix[5][8],
        matrix[6][8],
        matrix[7][8],
    ];
    Some([[h[0], h[1], h[2]], [h[3], h[4], h[5]], [h[6], h[7], 1.0]])
}

fn invert_homography(h: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let determinant = h[0][0] * (h[1][1] * h[2][2] - h[1][2] * h[2][1])
        - h[0][1] * (h[1][0] * h[2][2] - h[1][2] * h[2][0])
        + h[0][2] * (h[1][0] * h[2][1] - h[1][1] * h[2][0]);
    if determinant.abs() < 1.0e-15 {
        return None;
    }
    let mut inverse = [[0.0f64; 3]; 3];
    inverse[0][0] = (h[1][1] * h[2][2] - h[1][2] * h[2][1]) / determinant;
    inverse[0][1] = (h[0][2] * h[2][1] - h[0][1] * h[2][2]) / determinant;
    inverse[0][2] = (h[0][1] * h[1][2] - h[0][2] * h[1][1]) / determinant;
    inverse[1][0] = (h[1][2] * h[2][0] - h[1][0] * h[2][2]) / determinant;
    inverse[1][1] = (h[0][0] * h[2][2] - h[0][2] * h[2][0]) / determinant;
    inverse[1][2] = (h[0][2] * h[1][0] - h[0][0] * h[1][2]) / determinant;
    inverse[2][0] = (h[1][0] * h[2][1] - h[1][1] * h[2][0]) / determinant;
    inverse[2][1] = (h[0][1] * h[2][0] - h[0][0] * h[2][1]) / determinant;
    inverse[2][2] = (h[0][0] * h[1][1] - h[0][1] * h[1][0]) / determinant;
    Some(inverse)
}

fn apply_homography(h: [[f64; 3]; 3], x: f64, y: f64) -> (f64, f64) {
    let w = h[2][0] * x + h[2][1] * y + h[2][2];
    let u = (h[0][0] * x + h[0][1] * y + h[0][2]) / w;
    let v = (h[1][0] * x + h[1][1] * y + h[1][2]) / w;
    (u, v)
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

fn resample(
    image: &LinearImage,
    target: PixelSize,
    method: ResampleMethod,
) -> Result<LinearImage, GeometryError> {
    let mut horizontal = vec![[0.0f32; 3]; target.width as usize * image.height as usize];
    let scale_x = target.width as f32 / image.width as f32;
    for y in 0..image.height {
        for x in 0..target.width {
            let source_x = (x as f32 + 0.5) / scale_x - 0.5;
            horizontal[y as usize * target.width as usize + x as usize] =
                sample_filter_x(image, source_x, y, method, scale_x);
        }
    }
    let scale_y = target.height as f32 / image.height as f32;
    let mut pixels = vec![[0.0f32; 3]; target.width as usize * target.height as usize];
    let horizontal_image = LinearImage {
        width: target.width,
        height: image.height,
        pixels: horizontal,
        metadata: image.metadata.clone(),
    };
    for y in 0..target.height {
        let source_y = (y as f32 + 0.5) / scale_y - 0.5;
        for x in 0..target.width {
            pixels[y as usize * target.width as usize + x as usize] =
                sample_filter_y(&horizontal_image, x, source_y, method, scale_y);
        }
    }
    LinearImage::new(target.width, target.height, pixels, image.metadata.clone())
        .map_err(|_| GeometryError::DimensionOverflow)
}

fn kernel_weight(distance: f32, method: ResampleMethod) -> f32 {
    let x = distance.abs();
    match method {
        ResampleMethod::Bilinear => (1.0 - x).max(0.0),
        ResampleMethod::Bicubic => {
            let a = -0.5f32;
            if x < 1.0 {
                (a + 2.0) * x.powi(3) - (a + 3.0) * x.powi(2) + 1.0
            } else if x < 2.0 {
                a * x.powi(3) - 5.0 * a * x.powi(2) + 8.0 * a * x - 4.0 * a
            } else {
                0.0
            }
        }
        ResampleMethod::Lanczos => {
            if x < 0.001 {
                1.0
            } else if x < 3.0 {
                let pi_x = std::f32::consts::PI * x;
                (pi_x.sin() / pi_x) * ((pi_x / 3.0).sin() / (pi_x / 3.0))
            } else {
                0.0
            }
        }
    }
}

fn kernel_radius(method: ResampleMethod) -> f32 {
    match method {
        ResampleMethod::Bilinear => 1.0,
        ResampleMethod::Bicubic => 2.0,
        ResampleMethod::Lanczos => 3.0,
    }
}

fn sample_filter_x(
    image: &LinearImage,
    source_x: f32,
    y: u32,
    method: ResampleMethod,
    scale: f32,
) -> [f32; 3] {
    let support = kernel_radius(method) * (1.0 / scale).max(1.0);
    let left = (source_x - support).floor() as i32;
    let right = (source_x + support).ceil() as i32;
    let mut sum = [0.0f32; 3];
    let mut weight_sum = 0.0;
    for sample in left..=right {
        let weight = kernel_weight((sample as f32 - source_x) / (1.0 / scale).max(1.0), method);
        if weight == 0.0 {
            continue;
        }
        let clamped = sample.clamp(0, image.width as i32 - 1) as u32;
        let pixel = image.pixels[y as usize * image.width as usize + clamped as usize];
        for channel in 0..3 {
            sum[channel] += pixel[channel] * weight;
        }
        weight_sum += weight;
    }
    if weight_sum.abs() < 1.0e-8 {
        return [0.0; 3];
    }
    [
        sum[0] / weight_sum,
        sum[1] / weight_sum,
        sum[2] / weight_sum,
    ]
}

fn sample_filter_y(
    image: &LinearImage,
    x: u32,
    source_y: f32,
    method: ResampleMethod,
    scale: f32,
) -> [f32; 3] {
    let support = kernel_radius(method) * (1.0 / scale).max(1.0);
    let top = (source_y - support).floor() as i32;
    let bottom = (source_y + support).ceil() as i32;
    let mut sum = [0.0f32; 3];
    let mut weight_sum = 0.0;
    for sample in top..=bottom {
        let weight = kernel_weight((sample as f32 - source_y) / (1.0 / scale).max(1.0), method);
        if weight == 0.0 {
            continue;
        }
        let clamped = sample.clamp(0, image.height as i32 - 1) as u32;
        let pixel = image.pixels[clamped as usize * image.width as usize + x as usize];
        for channel in 0..3 {
            sum[channel] += pixel[channel] * weight;
        }
        weight_sum += weight;
    }
    if weight_sum.abs() < 1.0e-8 {
        return [0.0; 3];
    }
    [
        sum[0] / weight_sum,
        sum[1] / weight_sum,
        sum[2] / weight_sum,
    ]
}

/// Maps a normalized output coordinate back to normalized source coordinates
/// for the crop and quarter-turn steps. It does not invert perspective.
pub fn map_output_to_source(
    output: NormalizedPoint,
    settings: &GeometrySettings,
) -> NormalizedPoint {
    let mut point = output;
    if settings.rotation != Rotation::None {
        let turns = settings.rotation.quarter_turns();
        for _ in 0..turns {
            point = NormalizedPoint::new(1.0 - point.y, point.x);
        }
    }
    if settings.flip_horizontal {
        point.x = 1.0 - point.x;
    }
    if settings.flip_vertical {
        point.y = 1.0 - point.y;
    }
    NormalizedPoint::new(
        settings.crop.x + point.x * settings.crop.width,
        settings.crop.y + point.y * settings.crop.height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{Metadata, NormalizedRect};
    use crate::settings::geometry::PerspectiveSettings;

    fn pattern(width: u32, height: u32) -> LinearImage {
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                pixels.push([
                    x as f32 / width as f32,
                    y as f32 / height as f32,
                    (x + y) as f32 / (width + height) as f32,
                ]);
            }
        }
        LinearImage::new(width, height, pixels, Metadata::default()).unwrap()
    }

    #[test]
    fn default_geometry_is_identity() {
        let image = pattern(7, 5);
        let result = apply_geometry(&image, &GeometrySettings::default()).unwrap();
        assert_eq!(result, image);
    }

    #[test]
    fn crop_rotation_and_flip_map_exact_pixels() {
        let image = pattern(4, 3);
        let settings = GeometrySettings {
            crop: NormalizedRect {
                x: 0.25,
                y: 0.0,
                width: 0.5,
                height: 1.0,
            },
            ..GeometrySettings::default()
        };
        let cropped = apply_geometry(&image, &settings).unwrap();
        assert_eq!(cropped.size(), PixelSize::new(2, 3));
        assert_eq!(cropped.pixels[0], image.pixels[1]);

        let rotated = apply_geometry(
            &image,
            &GeometrySettings {
                rotation: Rotation::Clockwise90,
                ..GeometrySettings::default()
            },
        )
        .unwrap();
        assert_eq!(rotated.size(), PixelSize::new(3, 4));
        assert_eq!(rotated.pixels[0], image.pixels[(3 - 1) * 4]);

        let flipped = apply_geometry(
            &image,
            &GeometrySettings {
                flip_horizontal: true,
                ..GeometrySettings::default()
            },
        )
        .unwrap();
        assert_eq!(flipped.pixels[0], image.pixels[3]);
    }

    #[test]
    fn resize_dimensions_respect_aspect_and_upscale_rules() {
        let source = PixelSize::new(400, 300);
        let down = resize_dimensions(
            source,
            &ResizeSettings {
                width: Some(200),
                height: None,
                allow_upscale: true,
                method: ResampleMethod::Bilinear,
            },
        )
        .unwrap();
        assert_eq!(down, PixelSize::new(200, 150));

        let blocked = resize_dimensions(
            source,
            &ResizeSettings {
                width: Some(800),
                height: None,
                allow_upscale: false,
                method: ResampleMethod::Bicubic,
            },
        )
        .unwrap();
        assert_eq!(blocked.width, 400);

        let image = LinearImage::new(2, 2, vec![[0.2, 0.4, 0.6]; 4], Metadata::default()).unwrap();
        for method in [
            ResampleMethod::Bilinear,
            ResampleMethod::Bicubic,
            ResampleMethod::Lanczos,
        ] {
            let resized = resize(
                &image,
                &ResizeSettings {
                    width: Some(4),
                    height: Some(4),
                    allow_upscale: true,
                    method,
                },
            )
            .unwrap();
            assert_eq!(resized.size(), PixelSize::new(4, 4));
            for pixel in &resized.pixels {
                assert!((pixel[0] - 0.2).abs() < 1.0e-4);
                assert!((pixel[2] - 0.6).abs() < 1.0e-4);
            }
        }
    }

    #[test]
    fn perspective_and_straighten_are_finite_and_deterministic() {
        let image = pattern(16, 12);
        let settings = GeometrySettings {
            straighten_angle: 12.0,
            perspective: PerspectiveSettings {
                vertical: 25.0,
                horizontal: -15.0,
                rotate: 3.0,
                aspect: 10.0,
                scale: 110.0,
            },
            ..GeometrySettings::default()
        };
        let a = apply_geometry(&image, &settings).unwrap();
        let b = apply_geometry(&image, &settings).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.size(), image.size());
        assert!(a.pixels.iter().flatten().all(|value| value.is_finite()));
    }

    #[test]
    fn coordinate_mapping_tracks_crop_and_rotation() {
        let settings = GeometrySettings {
            crop: NormalizedRect {
                x: 0.1,
                y: 0.2,
                width: 0.5,
                height: 0.6,
            },
            rotation: Rotation::Clockwise90,
            ..GeometrySettings::default()
        };
        let mapped = map_output_to_source(NormalizedPoint::new(0.0, 0.0), &settings);
        assert!((mapped.x - 0.6).abs() < 1.0e-6);
        assert!((mapped.y - 0.2).abs() < 1.0e-6);
    }
}
