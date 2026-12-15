//! Tone response curves and lookup table evaluation.

use crate::color::ColorError;

/// A one-dimensional transfer function.
///
/// `Linear` is the identity for every finite value, including values below zero and
/// above one. `Srgb` implements the IEC 61966-2-1 piecewise function with exact
/// thresholds `0.04045` (encoded to linear) and `0.0031308` (linear to encoded), and
/// extends the linear branch to negative inputs. `Gamma(g)` evaluates `x^g` and
/// `y^(1/g)` for non-negative finite values and returns a domain error for negative
/// inputs. ICC `curv` tables and `para` curves clamp their input to `0..=1` before
/// evaluation and clamp the inverse target to `0..=1`, matching the ICC unit-interval
/// curve domain.
#[derive(Clone, Debug, PartialEq)]
pub enum TransferCurve {
    /// Identity transfer function.
    Linear,
    /// IEC 61966-2-1 sRGB transfer function.
    Srgb,
    /// Pure power function with the given exponent.
    Gamma(f64),
    /// ICC parametricCurveType function types 0 through 4.
    ParametricCurve {
        /// Function type from 0 through 4.
        function_type: u8,
        /// The parameters for that function type (1, 3, 4, 5, or 7 values).
        params: Vec<f64>,
    },
    /// ICC curveType sampled table, linearly interpolated over `0..=1`.
    Table(Vec<f64>),
}

impl TransferCurve {
    /// Builds a gamma curve after checking that the exponent is finite and positive.
    pub fn gamma(gamma: f64) -> Result<Self, ColorError> {
        if !gamma.is_finite() || gamma <= 0.0 {
            return Err(ColorError::InvalidCurve(
                "gamma must be finite and positive",
            ));
        }
        Ok(Self::Gamma(gamma))
    }

    /// Builds an ICC parametric curve after checking the type and parameter count.
    pub fn parametric(function_type: u8, params: &[f64]) -> Result<Self, ColorError> {
        validate_parametric(function_type, params)?;
        Ok(Self::ParametricCurve {
            function_type,
            params: params.to_vec(),
        })
    }

    /// Builds a sampled table curve with values in `0..=1`.
    pub fn table(values: Vec<f64>) -> Result<Self, ColorError> {
        validate_table(&values)?;
        Ok(Self::Table(values))
    }

    /// Evaluates the curve in the device-to-linear direction.
    pub fn to_linear(&self, value: f64) -> Result<f64, ColorError> {
        if !value.is_finite() {
            return Err(ColorError::Numerical("curve input is not finite"));
        }
        let result = match self {
            Self::Linear => value,
            Self::Srgb => srgb_to_linear(value),
            Self::Gamma(gamma) => {
                if !gamma.is_finite() || *gamma <= 0.0 {
                    return Err(ColorError::InvalidCurve(
                        "gamma must be finite and positive",
                    ));
                }
                if value < 0.0 {
                    return Err(ColorError::Domain(
                        "gamma curve cannot evaluate a negative input",
                    ));
                }
                value.powf(*gamma)
            }
            Self::ParametricCurve {
                function_type,
                params,
            } => {
                validate_parametric(*function_type, params)?;
                let x = clamp_unit(value);
                eval_parametric(*function_type, params, x)?
            }
            Self::Table(values) => {
                validate_table(values)?;
                let x = clamp_unit(value);
                interpolate_table(values, x)?
            }
        };
        if !result.is_finite() {
            return Err(ColorError::Numerical("curve result is not finite"));
        }
        Ok(result)
    }

    /// Evaluates the inverse curve in the linear-to-device direction.
    pub fn from_linear(&self, value: f64) -> Result<f64, ColorError> {
        if !value.is_finite() {
            return Err(ColorError::Numerical("curve input is not finite"));
        }
        let result = match self {
            Self::Linear => value,
            Self::Srgb => srgb_from_linear(value),
            Self::Gamma(gamma) => {
                if !gamma.is_finite() || *gamma <= 0.0 {
                    return Err(ColorError::InvalidCurve(
                        "gamma must be finite and positive",
                    ));
                }
                if value < 0.0 {
                    return Err(ColorError::Domain(
                        "gamma curve cannot invert a negative input",
                    ));
                }
                value.powf(1.0 / *gamma)
            }
            Self::ParametricCurve {
                function_type,
                params,
            } => {
                validate_parametric(*function_type, params)?;
                let target = clamp_unit(value);
                invert_parametric(*function_type, params, target)?
            }
            Self::Table(values) => {
                validate_table(values)?;
                let target = clamp_unit(value);
                invert_table(values, target)?
            }
        };
        if !result.is_finite() {
            return Err(ColorError::Numerical("inverse curve result is not finite"));
        }
        Ok(result)
    }

    /// Decodes an RGB triplet in `f64`.
    pub fn decode_f64(&self, rgb: [f64; 3]) -> Result<[f64; 3], ColorError> {
        Ok([
            self.to_linear(rgb[0])?,
            self.to_linear(rgb[1])?,
            self.to_linear(rgb[2])?,
        ])
    }

    /// Encodes an RGB triplet in `f64`.
    pub fn encode_f64(&self, rgb: [f64; 3]) -> Result<[f64; 3], ColorError> {
        Ok([
            self.from_linear(rgb[0])?,
            self.from_linear(rgb[1])?,
            self.from_linear(rgb[2])?,
        ])
    }

    /// Decodes an RGB triplet in `f32`.
    pub fn decode_f32(&self, rgb: [f32; 3]) -> Result<[f32; 3], ColorError> {
        let decoded = self.decode_f64([f64::from(rgb[0]), f64::from(rgb[1]), f64::from(rgb[2])])?;
        cast_triplet(decoded)
    }

    /// Encodes an RGB triplet in `f32`.
    pub fn encode_f32(&self, rgb: [f32; 3]) -> Result<[f32; 3], ColorError> {
        let encoded = self.encode_f64([f64::from(rgb[0]), f64::from(rgb[1]), f64::from(rgb[2])])?;
        cast_triplet(encoded)
    }

    /// Decodes an interleaved `f32` RGB slice in place.
    pub fn decode_f32_slice(&self, pixels: &mut [[f32; 3]]) -> Result<(), ColorError> {
        let mut decoded = Vec::with_capacity(pixels.len());
        for &pixel in pixels.iter() {
            decoded.push(self.decode_f32(pixel)?);
        }
        pixels.copy_from_slice(&decoded);
        Ok(())
    }

    /// Encodes an interleaved `f32` RGB slice in place.
    pub fn encode_f32_slice(&self, pixels: &mut [[f32; 3]]) -> Result<(), ColorError> {
        let mut encoded = Vec::with_capacity(pixels.len());
        for &pixel in pixels.iter() {
            encoded.push(self.encode_f32(pixel)?);
        }
        pixels.copy_from_slice(&encoded);
        Ok(())
    }

    /// Decodes an interleaved `f32` RGB slice in place.
    pub fn decode_slice(&self, pixels: &mut [[f32; 3]]) -> Result<(), ColorError> {
        self.decode_f32_slice(pixels)
    }

    /// Encodes an interleaved `f32` RGB slice in place.
    pub fn encode_slice(&self, pixels: &mut [[f32; 3]]) -> Result<(), ColorError> {
        self.encode_f32_slice(pixels)
    }

    /// Decodes an interleaved `f64` RGB slice in place.
    pub fn decode_f64_slice(&self, pixels: &mut [[f64; 3]]) -> Result<(), ColorError> {
        let mut decoded = Vec::with_capacity(pixels.len());
        for &pixel in pixels.iter() {
            decoded.push(self.decode_f64(pixel)?);
        }
        pixels.copy_from_slice(&decoded);
        Ok(())
    }

    /// Encodes an interleaved `f64` RGB slice in place.
    pub fn encode_f64_slice(&self, pixels: &mut [[f64; 3]]) -> Result<(), ColorError> {
        let mut encoded = Vec::with_capacity(pixels.len());
        for &pixel in pixels.iter() {
            encoded.push(self.encode_f64(pixel)?);
        }
        pixels.copy_from_slice(&encoded);
        Ok(())
    }
}

pub(crate) fn clamp_unit(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

fn srgb_to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb_from_linear(value: f64) -> f64 {
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

fn validate_table(values: &[f64]) -> Result<(), ColorError> {
    if values.len() < 2 {
        return Err(ColorError::InvalidCurve(
            "sampled curve needs at least two entries",
        ));
    }
    for &value in values {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(ColorError::InvalidCurve(
                "sampled curve values must lie in 0..=1",
            ));
        }
    }
    Ok(())
}

fn interpolate_table(values: &[f64], x: f64) -> Result<f64, ColorError> {
    let last = values.len() - 1;
    let position = x * last as f64;
    let lower = position.floor() as usize;
    if lower >= last {
        return values
            .last()
            .copied()
            .ok_or(ColorError::InvalidCurve("empty sampled curve"));
    }
    let fraction = position - lower as f64;
    let low = *values.get(lower).ok_or(ColorError::InvalidCurve(
        "sampled curve index out of bounds",
    ))?;
    let high = *values.get(lower + 1).ok_or(ColorError::InvalidCurve(
        "sampled curve index out of bounds",
    ))?;
    Ok(low * (1.0 - fraction) + high * fraction)
}

fn invert_table(values: &[f64], target: f64) -> Result<f64, ColorError> {
    for pair in values.windows(2) {
        if pair[1] < pair[0] {
            return Err(ColorError::InvalidCurve(
                "sampled curve must be non-decreasing to invert",
            ));
        }
    }
    let last = values.len() - 1;
    for (index, pair) in values.windows(2).enumerate() {
        let low = pair[0];
        let high = pair[1];
        if target <= low {
            return Ok(index as f64 / last as f64);
        }
        if target <= high {
            let span = high - low;
            if span <= 0.0 {
                return Ok(index as f64 / last as f64);
            }
            let fraction = (target - low) / span;
            return Ok((index as f64 + fraction) / last as f64);
        }
    }
    Ok(1.0)
}

fn validate_parametric(function_type: u8, params: &[f64]) -> Result<(), ColorError> {
    let expected = match function_type {
        0 => 1,
        1 => 3,
        2 => 4,
        3 => 5,
        4 => 7,
        _ => return Err(ColorError::UnsupportedCurveType(u16::from(function_type))),
    };
    if params.len() != expected {
        return Err(ColorError::InvalidCurve(
            "parametric curve parameter count does not match function type",
        ));
    }
    if params.iter().any(|value| !value.is_finite()) {
        return Err(ColorError::InvalidCurve(
            "parametric curve parameters must be finite",
        ));
    }
    if params[0] <= 0.0 {
        return Err(ColorError::InvalidCurve(
            "parametric curve gamma must be positive",
        ));
    }
    if function_type != 0 && params[1] == 0.0 {
        return Err(ColorError::InvalidCurve(
            "parametric curve scale parameter must be nonzero",
        ));
    }
    Ok(())
}

fn eval_parametric(function_type: u8, params: &[f64], x: f64) -> Result<f64, ColorError> {
    let result = match function_type {
        0 => x.powf(params[0]),
        1 => {
            let threshold = -params[2] / params[1];
            if x >= threshold {
                let base = params[1] * x + params[2];
                if base < 0.0 {
                    return Err(ColorError::Domain(
                        "negative base in parametric curve type 1",
                    ));
                }
                base.powf(params[0])
            } else {
                0.0
            }
        }
        2 => {
            let threshold = -params[2] / params[1];
            if x >= threshold {
                let base = params[1] * x + params[2];
                if base < 0.0 {
                    return Err(ColorError::Domain(
                        "negative base in parametric curve type 2",
                    ));
                }
                base.powf(params[0]) + params[3]
            } else {
                params[3]
            }
        }
        3 => {
            let d = params[4];
            if x >= d {
                let base = params[1] * x + params[2];
                if base < 0.0 {
                    return Err(ColorError::Domain(
                        "negative base in parametric curve type 3",
                    ));
                }
                base.powf(params[0])
            } else {
                params[3] * x
            }
        }
        4 => {
            let d = params[4];
            if x >= d {
                let base = params[1] * x + params[2];
                if base < 0.0 {
                    return Err(ColorError::Domain(
                        "negative base in parametric curve type 4",
                    ));
                }
                base.powf(params[0]) + params[5]
            } else {
                params[3] * x + params[6]
            }
        }
        _ => return Err(ColorError::UnsupportedCurveType(u16::from(function_type))),
    };
    if !result.is_finite() {
        return Err(ColorError::Numerical(
            "parametric curve result is not finite",
        ));
    }
    Ok(result)
}

fn invert_parametric(function_type: u8, params: &[f64], target: f64) -> Result<f64, ColorError> {
    let low_value = eval_parametric(function_type, params, 0.0)?;
    let high_value = eval_parametric(function_type, params, 1.0)?;
    let increasing = low_value <= high_value;
    let (minimum, maximum) = if increasing {
        (low_value, high_value)
    } else {
        (high_value, low_value)
    };
    if (maximum - minimum).abs() < f64::EPSILON {
        return Ok(if target <= minimum { 0.0 } else { 1.0 });
    }
    if target <= minimum {
        return Ok(if increasing { 0.0 } else { 1.0 });
    }
    if target >= maximum {
        return Ok(if increasing { 1.0 } else { 0.0 });
    }
    let mut lower = 0.0f64;
    let mut upper = 1.0f64;
    for _ in 0..80 {
        let middle = 0.5 * (lower + upper);
        let value = eval_parametric(function_type, params, middle)?;
        if increasing {
            if value < target {
                lower = middle;
            } else {
                upper = middle;
            }
        } else if value > target {
            lower = middle;
        } else {
            upper = middle;
        }
    }
    Ok(0.5 * (lower + upper))
}

fn cast_triplet(values: [f64; 3]) -> Result<[f32; 3], ColorError> {
    let mut output = [0.0f32; 3];
    for (index, value) in values.into_iter().enumerate() {
        if !value.is_finite() {
            return Err(ColorError::Numerical("color value is not finite"));
        }
        let cast = value as f32;
        if !cast.is_finite() {
            return Err(ColorError::Numerical("color value overflows f32"));
        }
        output[index] = cast;
    }
    Ok(output)
}
