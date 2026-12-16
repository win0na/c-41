//! Validated three-dimensional LUT application with trilinear interpolation.

use super::ColorOpsError;
use super::oklab::{sanitize_to_f64, to_f32_finite};
use crate::settings::{LutSettings, LutTable};

/// A validated LUT table and strength.
pub(super) struct LutApplier<'a> {
    table: &'a LutTable,
    size: usize,
    strength: f64,
}

impl<'a> LutApplier<'a> {
    pub(super) fn from_settings(settings: &'a LutSettings) -> Result<Option<Self>, ColorOpsError> {
        if !settings.enabled {
            return Ok(None);
        }
        let table = settings.table.as_ref().ok_or(ColorOpsError::InvalidLut)?;
        let strength = if settings.strength.is_finite() {
            f64::from(settings.strength).clamp(0.0, 100.0)
        } else {
            0.0
        };
        Self::new(table, strength).map(Some)
    }

    pub(super) fn new(table: &'a LutTable, strength: f64) -> Result<Self, ColorOpsError> {
        validate_table(table)?;
        let strength = if strength.is_finite() {
            strength.clamp(0.0, 100.0)
        } else {
            0.0
        };
        Ok(Self {
            table,
            size: table.size as usize,
            strength,
        })
    }

    pub(super) fn apply(&self, pixel: [f32; 3]) -> [f32; 3] {
        let original = sanitize_to_f64(pixel);
        if self.strength <= 0.0 {
            return to_f32_finite(original);
        }
        let mapped = self.sample(original);
        let factor = self.strength / 100.0;
        let blended = if factor >= 1.0 {
            mapped
        } else {
            [
                original[0] + (mapped[0] - original[0]) * factor,
                original[1] + (mapped[1] - original[1]) * factor,
                original[2] + (mapped[2] - original[2]) * factor,
            ]
        };
        to_f32_finite(blended)
    }

    fn sample(&self, rgb: [f64; 3]) -> [f64; 3] {
        let size = self.size;
        let last = (size - 1) as f64;
        let mut base = [0usize; 3];
        let mut upper = [0usize; 3];
        let mut fraction = [0.0f64; 3];
        for channel in 0..3 {
            let position = rgb[channel].clamp(0.0, 1.0) * last;
            let lower = position.floor() as usize;
            let lower = lower.min(size - 1);
            let next = (lower + 1).min(size - 1);
            base[channel] = lower;
            upper[channel] = next;
            fraction[channel] = position - lower as f64;
        }

        let entries = &self.table.entries;
        let index =
            |red: usize, green: usize, blue: usize| -> usize { (blue * size + green) * size + red };

        let c000 = entries[index(base[0], base[1], base[2])];
        let c100 = entries[index(upper[0], base[1], base[2])];
        let c010 = entries[index(base[0], upper[1], base[2])];
        let c110 = entries[index(upper[0], upper[1], base[2])];
        let c001 = entries[index(base[0], base[1], upper[2])];
        let c101 = entries[index(upper[0], base[1], upper[2])];
        let c011 = entries[index(base[0], upper[1], upper[2])];
        let c111 = entries[index(upper[0], upper[1], upper[2])];

        let tr = fraction[0];
        let tg = fraction[1];
        let tb = fraction[2];

        let mut output = [0.0f64; 3];
        for channel in 0..3 {
            let c00 = f64::from(c000[channel]) * (1.0 - tr) + f64::from(c100[channel]) * tr;
            let c10 = f64::from(c010[channel]) * (1.0 - tr) + f64::from(c110[channel]) * tr;
            let c01 = f64::from(c001[channel]) * (1.0 - tr) + f64::from(c101[channel]) * tr;
            let c11 = f64::from(c011[channel]) * (1.0 - tr) + f64::from(c111[channel]) * tr;
            let c0 = c00 * (1.0 - tg) + c10 * tg;
            let c1 = c01 * (1.0 - tg) + c11 * tg;
            output[channel] = c0 * (1.0 - tb) + c1 * tb;
        }
        output
    }
}

pub(super) fn validate_table(table: &LutTable) -> Result<(), ColorOpsError> {
    if !(2..=129).contains(&table.size) {
        return Err(ColorOpsError::InvalidLut);
    }
    let size = table.size as usize;
    let expected = size
        .checked_mul(size)
        .and_then(|value| value.checked_mul(size))
        .ok_or(ColorOpsError::InvalidLut)?;
    if table.entries.len() != expected {
        return Err(ColorOpsError::InvalidLut);
    }
    for entry in &table.entries {
        for &value in entry {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(ColorOpsError::InvalidLut);
            }
        }
    }
    Ok(())
}
