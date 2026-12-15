//! Deterministic film base and density-range measurement.

use crate::settings::FilmSettings;

use super::FilmError;

/// Smallest level retained by measurement and density conversion.
pub(crate) const MIN_LEVEL: f32 = 1.0e-6;
/// Largest level retained by measurement so ratios stay finite.
pub(crate) const MAX_LEVEL: f32 = 1.0e30;

/// Options for measuring a scan's film base and densest reference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasureOptions {
    /// Fraction of each edge treated as the border band, `0..=0.45`.
    pub border: f32,
    /// Upper bound on the number of samples used for the measurement.
    pub max_samples: u32,
    /// Low quantile of non-border pixels used as the densest reference, `0..=1`.
    pub black_percentile: f32,
}

impl Default for MeasureOptions {
    fn default() -> Self {
        Self {
            border: 0.08,
            max_samples: 1_000_000,
            black_percentile: 0.01,
        }
    }
}

impl From<&FilmSettings> for MeasureOptions {
    fn from(settings: &FilmSettings) -> Self {
        Self {
            border: settings.border,
            max_samples: settings.max_samples,
            black_percentile: Self::default().black_percentile,
        }
    }
}

impl MeasureOptions {
    /// Checks the option ranges.
    pub fn validate(&self) -> Result<(), FilmError> {
        if !self.border.is_finite() || !(0.0..=0.45).contains(&self.border) {
            return Err(FilmError::InvalidBorder);
        }
        if self.max_samples == 0 {
            return Err(FilmError::InvalidOptions);
        }
        if !self.black_percentile.is_finite() || !(0.0..=1.0).contains(&self.black_percentile) {
            return Err(FilmError::InvalidOptions);
        }
        Ok(())
    }
}

/// A measured scan base and densest reference in linear RGB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilmMeasurement {
    /// Per-channel median of border-band samples.
    pub base: [f32; 3],
    /// Per-channel low-percentile of non-border samples.
    pub black: [f32; 3],
    /// Number of distinct pixels sampled by the measurement.
    pub sample_count: usize,
}

impl FilmMeasurement {
    /// Returns `ln(base / black)` per channel where `base >= black`, otherwise zero.
    pub fn density_range(&self) -> [f32; 3] {
        let mut range = [0.0_f32; 3];
        for (slot, (&base, &black)) in range
            .iter_mut()
            .zip(self.base.iter().zip(self.black.iter()))
        {
            if base.is_finite() && black.is_finite() && base > 0.0 && black > 0.0 && base >= black {
                let ratio = f64::from(base) / f64::from(black);
                let density = ratio.ln();
                if density.is_finite() {
                    *slot = density.max(0.0) as f32;
                }
            }
        }
        range
    }
}

/// Measures the border base and densest reference of a linear RGB scan.
pub fn measure_scan(
    pixels: &[[f32; 3]],
    width: u32,
    height: u32,
    options: &MeasureOptions,
) -> Result<FilmMeasurement, FilmError> {
    options.validate()?;
    validate_grid(pixels, width, height)?;
    let w = width as usize;
    let h = height as usize;
    let total = w * h;
    let max_samples = options.max_samples as usize;

    let bx = border_width(w, options.border);
    let by = border_width(h, options.border);
    let interior_nonempty = bx.saturating_mul(2) < w && by.saturating_mul(2) < h;
    let (ix0, ix1, iy0, iy1) = if interior_nonempty {
        (bx, w - bx, by, h - by)
    } else {
        (w / 2, w / 2, h / 2, h / 2)
    };
    let interior_area = if interior_nonempty {
        (ix1 - ix0) * (iy1 - iy0)
    } else {
        0
    };
    let border_count = total - interior_area;

    let (border_budget, interior_budget) = if border_count == 0 {
        (0, max_samples)
    } else if interior_area == 0 {
        (max_samples, 0)
    } else if total <= max_samples {
        (border_count, interior_area)
    } else if max_samples == 1 {
        (1, 0)
    } else {
        let proportional = ((max_samples as u128 * border_count as u128) / total as u128) as usize;
        let border_budget = proportional.clamp(1, max_samples - 1);
        (border_budget, max_samples - border_budget)
    };

    let border_samples = if border_count == 0 {
        Vec::new()
    } else if interior_area == 0 {
        sample_rect(pixels, w, 0, w, 0, h, border_budget)
    } else {
        sample_border(
            pixels,
            w,
            h,
            ix0,
            ix1,
            iy0,
            iy1,
            border_count,
            border_budget,
        )
    };
    let interior_samples = if interior_area == 0 || interior_budget == 0 {
        Vec::new()
    } else {
        sample_rect(pixels, w, ix0, ix1, iy0, iy1, interior_budget)
    };

    let shared = border_samples.is_empty() || interior_samples.is_empty();
    let (base_samples, black_samples) = if border_samples.is_empty() {
        (&interior_samples, &interior_samples)
    } else if interior_samples.is_empty() {
        (&border_samples, &border_samples)
    } else {
        (&border_samples, &interior_samples)
    };
    let sample_count = if shared {
        base_samples.len()
    } else {
        base_samples.len() + black_samples.len()
    };

    let mut base = [MIN_LEVEL; 3];
    let mut black = [MIN_LEVEL; 3];
    for (index, slot) in base.iter_mut().enumerate() {
        *slot = median_channel(base_samples, index).clamp(MIN_LEVEL, MAX_LEVEL);
    }
    for (index, slot) in black.iter_mut().enumerate() {
        *slot = percentile_channel(black_samples, index, options.black_percentile)
            .clamp(MIN_LEVEL, MAX_LEVEL);
    }

    Ok(FilmMeasurement {
        base,
        black,
        sample_count,
    })
}

pub(crate) fn validate_grid(pixels: &[[f32; 3]], width: u32, height: u32) -> Result<(), FilmError> {
    if width == 0 || height == 0 {
        return Err(FilmError::EmptyImage);
    }
    let w = width as usize;
    let h = height as usize;
    let expected = w.checked_mul(h).ok_or(FilmError::DimensionMismatch)?;
    if pixels.len() != expected {
        return Err(FilmError::DimensionMismatch);
    }
    Ok(())
}

pub(crate) fn sanitize_level(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(MIN_LEVEL, MAX_LEVEL)
    } else if value > 0.0 {
        MAX_LEVEL
    } else {
        MIN_LEVEL
    }
}

fn sanitize_pixel(pixel: [f32; 3]) -> [f32; 3] {
    [
        sanitize_level(pixel[0]),
        sanitize_level(pixel[1]),
        sanitize_level(pixel[2]),
    ]
}

fn border_width(dimension: usize, border: f32) -> usize {
    if dimension == 0 || border <= 0.0 {
        return 0;
    }
    let scaled = (dimension as f64 * f64::from(border)).ceil();
    (scaled as usize).min(dimension)
}

fn sample_rect(
    pixels: &[[f32; 3]],
    width: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
    budget: usize,
) -> Vec<[f32; 3]> {
    if x1 <= x0 || y1 <= y0 || budget == 0 {
        return Vec::new();
    }
    let rect_width = x1 - x0;
    let rect_height = y1 - y0;
    let area = rect_width * rect_height;
    let stride = area.div_ceil(budget);
    let mut samples = Vec::with_capacity(area.div_ceil(stride));
    let mut index = 0;
    while index < area {
        let row = index / rect_width;
        let column = index % rect_width;
        let x = x0 + column;
        let y = y0 + row;
        if let Some(pixel) = pixels.get(y * width + x) {
            samples.push(sanitize_pixel(*pixel));
        }
        index += stride;
    }
    samples
}

#[allow(clippy::too_many_arguments)]
fn sample_border(
    pixels: &[[f32; 3]],
    width: usize,
    height: usize,
    ix0: usize,
    ix1: usize,
    iy0: usize,
    iy1: usize,
    count: usize,
    budget: usize,
) -> Vec<[f32; 3]> {
    if count == 0 || budget == 0 {
        return Vec::new();
    }
    let stride = count.div_ceil(budget);
    let mut samples = Vec::with_capacity(count.div_ceil(stride));
    let mut index = 0;
    while index < count {
        let (x, y) = border_pixel_at(index, width, height, ix0, ix1, iy0, iy1);
        if let Some(pixel) = pixels.get(y * width + x) {
            samples.push(sanitize_pixel(*pixel));
        }
        index += stride;
    }
    samples
}

fn border_pixel_at(
    mut index: usize,
    width: usize,
    height: usize,
    ix0: usize,
    ix1: usize,
    iy0: usize,
    iy1: usize,
) -> (usize, usize) {
    let top_count = iy0 * width;
    if index < top_count {
        return (index % width, index / width);
    }
    index -= top_count;

    let middle_rows = iy1 - iy0;
    let middle_width = ix0 + (width - ix1);
    let middle_count = middle_rows * middle_width;
    if middle_count > 0 && index < middle_count {
        let row = index / middle_width;
        let column = index % middle_width;
        let y = iy0 + row;
        let x = if column < ix0 {
            column
        } else {
            ix1 + (column - ix0)
        };
        return (x, y);
    }
    index -= middle_count;

    let y = iy1 + index / width;
    let x = index % width;
    (x.min(width - 1), y.min(height - 1))
}

fn median_channel(samples: &[[f32; 3]], channel: usize) -> f32 {
    let mut values: Vec<f32> = samples
        .iter()
        .map(|pixel| sanitize_level(pixel[channel]))
        .collect();
    values.sort_by(f32::total_cmp);
    let count = values.len();
    if count == 0 {
        return MIN_LEVEL;
    }
    if count.is_multiple_of(2) {
        let middle = count / 2;
        ((f64::from(values[middle - 1]) + f64::from(values[middle])) * 0.5) as f32
    } else {
        values[count / 2]
    }
}

fn percentile_channel(samples: &[[f32; 3]], channel: usize, quantile: f32) -> f32 {
    let mut values: Vec<f32> = samples
        .iter()
        .map(|pixel| sanitize_level(pixel[channel]))
        .collect();
    values.sort_by(f32::total_cmp);
    let count = values.len();
    if count == 0 {
        return MIN_LEVEL;
    }
    let position = f64::from(quantile.clamp(0.0, 1.0)) * (count - 1) as f64;
    let index = (position.floor() as usize).min(count - 1);
    values[index]
}
