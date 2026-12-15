//! Film analysis and density-based conversion with exact and lookup-table paths.

use crate::frame::NormalizedPoint;
use crate::settings::{FilmPolarity, FilmSettings};

use super::error::FilmError;
use super::measure::{FilmMeasurement, MAX_LEVEL, MIN_LEVEL, sanitize_level, validate_grid};

/// Default number of lookup-table nodes per channel.
pub const DEFAULT_TABLE_SIZE: usize = 4096;
/// Smallest accepted lookup-table size.
pub const MIN_TABLE_SIZE: usize = 16;
/// Largest accepted lookup-table size.
pub const MAX_TABLE_SIZE: usize = 65_536;

const T_MIN: f64 = 1.0e-6;
const DENSITY_MIN: f64 = 1.0e-4;
const RATIO_EPS: f64 = 1.0e-4;

/// Per-scan inversion and base-removal parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct FilmAnalysis {
    /// Scan polarity and inversion family.
    pub polarity: FilmPolarity,
    /// Linear RGB film base used for channel normalization.
    pub base: [f32; 3],
    /// Linear RGB densest reference used for negative normalization.
    pub black: [f32; 3],
    /// Whether channel response ranges are balanced to a common reference.
    pub neutral: bool,
}

/// Builds an analysis for a measured scan with settings overrides.
pub fn analyze(
    measurement: &FilmMeasurement,
    settings: &FilmSettings,
    pixels: &[[f32; 3]],
    width: u32,
    height: u32,
) -> Result<FilmAnalysis, FilmError> {
    if let Some(base) = settings.base_override {
        for value in base {
            if !value.is_finite() || value <= 0.0 {
                return Err(FilmError::InvalidBase);
            }
        }
    }
    if let Some(point) = settings.neutral_picker
        && (!point.x.is_finite() || !point.y.is_finite())
    {
        return Err(FilmError::InvalidPoint);
    }
    if settings.polarity == FilmPolarity::Positive {
        return Ok(FilmAnalysis {
            polarity: FilmPolarity::Positive,
            base: [1.0; 3],
            black: [0.0; 3],
            neutral: settings.neutral,
        });
    }

    let base = if let Some(base) = settings.base_override {
        base
    } else if let Some(point) = settings.neutral_picker {
        validate_grid(pixels, width, height)?;
        picker_base(pixels, width, height, point)?
    } else {
        let mut measured = measurement.base;
        for slot in &mut measured {
            if !slot.is_finite() || *slot <= 0.0 {
                return Err(FilmError::NoUsableDensityRange);
            }
            *slot = slot.clamp(MIN_LEVEL, MAX_LEVEL);
        }
        measured
    };

    let mut black = [MIN_LEVEL; 3];
    for (index, slot) in black.iter_mut().enumerate() {
        let channel_base = f64::from(base[index]);
        if !channel_base.is_finite() || channel_base <= 0.0 {
            return Err(FilmError::NoUsableDensityRange);
        }
        let measured = f64::from(measurement.black[index]);
        if !measured.is_finite() || measured <= 0.0 {
            return Err(FilmError::NoUsableDensityRange);
        }
        let ratio = channel_base / measured;
        if !ratio.is_finite() || ratio <= 1.0 + RATIO_EPS {
            return Err(FilmError::NoUsableDensityRange);
        }
        let clamped = if measured >= channel_base * 0.99 {
            channel_base * 0.99
        } else {
            measured
        };
        let mut value = clamped as f32;
        if !value.is_finite() || value <= 0.0 {
            return Err(FilmError::NoUsableDensityRange);
        }
        if base[index] >= MIN_LEVEL && value < MIN_LEVEL {
            value = MIN_LEVEL;
        }
        let below_base = (base[index] * 0.99).max(f32::MIN_POSITIVE);
        if value >= base[index] {
            value = below_base;
        }
        let final_ratio = f64::from(base[index]) / f64::from(value);
        if !final_ratio.is_finite() || final_ratio <= 1.0 + RATIO_EPS * 0.5 {
            return Err(FilmError::NoUsableDensityRange);
        }
        *slot = value;
    }

    Ok(FilmAnalysis {
        polarity: settings.polarity,
        base,
        black,
        neutral: settings.neutral,
    })
}

fn picker_base(
    pixels: &[[f32; 3]],
    width: u32,
    height: u32,
    point: NormalizedPoint,
) -> Result<[f32; 3], FilmError> {
    let x = picker_index(point.x, width);
    let y = picker_index(point.y, height);
    let index = y
        .checked_mul(width as usize)
        .and_then(|row| row.checked_add(x))
        .ok_or(FilmError::DimensionMismatch)?;
    let sample = pixels
        .get(index)
        .copied()
        .ok_or(FilmError::DimensionMismatch)?;
    Ok([
        sanitize_level(sample[0]),
        sanitize_level(sample[1]),
        sanitize_level(sample[2]),
    ])
}

fn picker_index(normalized: f32, dimension: u32) -> usize {
    let clamped = f64::from(normalized.clamp(0.0, 1.0));
    let scaled = (clamped * f64::from(dimension)).floor();
    let maximum = dimension.saturating_sub(1) as usize;
    (scaled as usize).min(maximum)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ChannelResponse {
    base: f64,
    d_black: f64,
}

fn sanitize_positive_param(value: f32) -> f64 {
    if value.is_finite() && value > 0.0 {
        f64::from(value).clamp(f64::from(MIN_LEVEL), f64::from(MAX_LEVEL))
    } else {
        1.0
    }
}

fn build_responses(analysis: &FilmAnalysis) -> [ChannelResponse; 3] {
    let mut bases = [1.0_f64; 3];
    let mut densities = [DENSITY_MIN; 3];
    for (index, (base_slot, density_slot)) in bases.iter_mut().zip(densities.iter_mut()).enumerate()
    {
        *base_slot = sanitize_positive_param(analysis.base[index]);
        let black = sanitize_positive_param(analysis.black[index]);
        let ratio = if *base_slot > black {
            *base_slot / black
        } else {
            1.0 + RATIO_EPS
        };
        let density = if ratio.is_finite() && ratio > 1.0 + RATIO_EPS * 0.5 {
            ratio.ln()
        } else {
            DENSITY_MIN
        };
        *density_slot = density.max(DENSITY_MIN);
    }
    if !analysis.neutral {
        let common = ((densities[0] + densities[1] + densities[2]) / 3.0).max(DENSITY_MIN);
        densities = [common; 3];
    }
    [
        ChannelResponse {
            base: bases[0],
            d_black: densities[0],
        },
        ChannelResponse {
            base: bases[1],
            d_black: densities[1],
        },
        ChannelResponse {
            base: bases[2],
            d_black: densities[2],
        },
    ]
}

fn sanitize_scan_sample(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value).clamp(0.0, f64::from(MAX_LEVEL))
    } else if value > 0.0 {
        f64::from(MAX_LEVEL)
    } else {
        0.0
    }
}

fn sanitize_identity_pixel(pixel: [f32; 3]) -> [f32; 3] {
    pixel.map(|value| if value.is_finite() { value } else { 0.0 })
}

fn response_from_t(t: f64, response: ChannelResponse) -> f64 {
    let t = t.clamp(T_MIN, 1.0);
    let density = (-t.ln()).max(0.0);
    let denominator = response.d_black.exp_m1();
    if !denominator.is_finite() || denominator <= 0.0 {
        return 0.0;
    }
    let value = density.exp_m1() / denominator;
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else if value > 0.0 {
        1.0
    } else {
        0.0
    }
}

fn response_channel(sample: f32, response: ChannelResponse) -> f64 {
    response_from_t(sanitize_scan_sample(sample) / response.base, response)
}

fn combine_output(polarity: FilmPolarity, values: [f64; 3]) -> [f32; 3] {
    match polarity {
        FilmPolarity::MonochromeNegative => {
            let luminance = 0.2126 * values[0] + 0.7152 * values[1] + 0.0722 * values[2];
            let luminance = luminance.clamp(0.0, 1.0) as f32;
            [luminance; 3]
        }
        FilmPolarity::ColorNegative | FilmPolarity::Positive => [
            values[0].clamp(0.0, 1.0) as f32,
            values[1].clamp(0.0, 1.0) as f32,
            values[2].clamp(0.0, 1.0) as f32,
        ],
    }
}

fn convert_pixel_exact(analysis: &FilmAnalysis, pixel: [f32; 3]) -> [f32; 3] {
    if analysis.polarity == FilmPolarity::Positive {
        return sanitize_identity_pixel(pixel);
    }
    let responses = build_responses(analysis);
    let values = [
        response_channel(pixel[0], responses[0]),
        response_channel(pixel[1], responses[1]),
        response_channel(pixel[2], responses[2]),
    ];
    combine_output(analysis.polarity, values)
}

/// Converts one sample with the exact density formula.
pub fn convert_sample_exact(analysis: &FilmAnalysis, sample: [f32; 3]) -> [f32; 3] {
    convert_pixel_exact(analysis, sample)
}

/// Converts a scan with the exact density formula.
pub fn convert_scan_exact(analysis: &FilmAnalysis, pixels: &[[f32; 3]]) -> Vec<[f32; 3]> {
    pixels
        .iter()
        .map(|pixel| convert_pixel_exact(analysis, *pixel))
        .collect()
}

/// Converts a scan through default-size lookup tables.
pub fn convert_scan_table(
    analysis: &FilmAnalysis,
    pixels: &[[f32; 3]],
) -> Result<Vec<[f32; 3]>, FilmError> {
    let converter = FilmConverter::new(analysis.clone());
    let tables = converter.build_tables()?;
    Ok(tables.convert_scan(pixels))
}

/// Exact and table-based converter for one analysis.
#[derive(Clone, Debug, PartialEq)]
pub struct FilmConverter {
    /// The parameters used for conversion.
    pub analysis: FilmAnalysis,
    /// Number of lookup-table nodes per channel.
    pub table_size: usize,
}

impl FilmConverter {
    /// Creates a converter with the default table size of 4096.
    pub fn new(analysis: FilmAnalysis) -> Self {
        Self {
            analysis,
            table_size: DEFAULT_TABLE_SIZE,
        }
    }

    /// Creates a converter with a validated table size.
    pub fn with_table_size(analysis: FilmAnalysis, table_size: usize) -> Result<Self, FilmError> {
        validate_table_size(table_size)?;
        Ok(Self {
            analysis,
            table_size,
        })
    }

    /// Converts one sample with the exact density formula.
    pub fn convert_pixel_exact(&self, pixel: [f32; 3]) -> [f32; 3] {
        convert_pixel_exact(&self.analysis, pixel)
    }

    /// Converts a scan with the exact density formula.
    pub fn convert_scan_exact(&self, pixels: &[[f32; 3]]) -> Vec<[f32; 3]> {
        pixels
            .iter()
            .map(|pixel| convert_pixel_exact(&self.analysis, *pixel))
            .collect()
    }

    /// Builds per-channel lookup tables for this converter.
    pub fn build_tables(&self) -> Result<FilmTables, FilmError> {
        validate_table_size(self.table_size)?;
        if self.analysis.polarity == FilmPolarity::Positive {
            return Ok(FilmTables {
                polarity: FilmPolarity::Positive,
                table_size: self.table_size,
                base: [1.0; 3],
                luts: [Vec::new(), Vec::new(), Vec::new()],
            });
        }
        let responses = build_responses(&self.analysis);
        let luts = std::array::from_fn(|channel| {
            let response = responses[channel];
            let last = (self.table_size - 1) as f64;
            (0..self.table_size)
                .map(|index| {
                    let t = if last > 0.0 { index as f64 / last } else { 0.0 };
                    response_from_t(t, response) as f32
                })
                .collect::<Vec<f32>>()
        });
        Ok(FilmTables {
            polarity: self.analysis.polarity,
            table_size: self.table_size,
            base: [responses[0].base, responses[1].base, responses[2].base],
            luts,
        })
    }

    /// Builds tables and converts a scan with them.
    pub fn convert_scan_with_tables(
        &self,
        pixels: &[[f32; 3]],
    ) -> Result<Vec<[f32; 3]>, FilmError> {
        Ok(self.build_tables()?.convert_scan(pixels))
    }
}

fn validate_table_size(table_size: usize) -> Result<(), FilmError> {
    if (MIN_TABLE_SIZE..=MAX_TABLE_SIZE).contains(&table_size) {
        Ok(())
    } else {
        Err(FilmError::InvalidTableSize)
    }
}

/// Per-channel lookup tables for one film analysis.
#[derive(Clone, Debug, PartialEq)]
pub struct FilmTables {
    polarity: FilmPolarity,
    table_size: usize,
    base: [f64; 3],
    luts: [Vec<f32>; 3],
}

impl FilmTables {
    /// The number of lookup-table nodes per channel.
    pub fn table_size(&self) -> usize {
        self.table_size
    }

    /// Converts one sample by interpolating the lookup tables.
    pub fn convert_pixel(&self, pixel: [f32; 3]) -> [f32; 3] {
        if self.polarity == FilmPolarity::Positive {
            return sanitize_identity_pixel(pixel);
        }
        let values = [
            lookup_channel(pixel[0], self.base[0], &self.luts[0]),
            lookup_channel(pixel[1], self.base[1], &self.luts[1]),
            lookup_channel(pixel[2], self.base[2], &self.luts[2]),
        ];
        combine_output(self.polarity, values)
    }

    /// Converts a scan by interpolating the lookup tables.
    pub fn convert_scan(&self, pixels: &[[f32; 3]]) -> Vec<[f32; 3]> {
        pixels
            .iter()
            .map(|pixel| self.convert_pixel(*pixel))
            .collect()
    }
}

fn lookup_channel(sample: f32, base: f64, lut: &[f32]) -> f64 {
    let count = lut.len();
    if count == 0 || base <= 0.0 || !base.is_finite() {
        return 0.0;
    }
    let density_input = sanitize_scan_sample(sample);
    let t = (density_input / base).clamp(T_MIN, 1.0);
    let scaled = t * (count - 1) as f64;
    let index = scaled.floor() as usize;
    if index >= count - 1 {
        return f64::from(lut[count - 1]).clamp(0.0, 1.0);
    }
    let fraction = scaled - index as f64;
    let low = f64::from(lut[index]);
    let high = f64::from(lut[index + 1]);
    (low + (high - low) * fraction).clamp(0.0, 1.0)
}
