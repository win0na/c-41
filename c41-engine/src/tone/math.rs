//! Shared tone math: transfer functions, luminance curves, and summaries.

/// Luma weights used by the histogram and tone masks.
pub(crate) const LUMA_WEIGHTS: [f64; 3] = [0.2126, 0.7152, 0.0722];

/// Histogram resolution for linear luminance percentiles.
const HISTOGRAM_BINS: usize = 4096;

/// Clamps a potentially non-finite or out-of-range f64 to a finite f32.
pub(crate) fn finite_f32(value: f64) -> f32 {
    if value.is_nan() {
        0.0
    } else if value > f64::from(f32::MAX) {
        f32::MAX
    } else if value < f64::from(f32::MIN) {
        f32::MIN
    } else {
        value as f32
    }
}

/// Maps a validated-style slider in `-100..=100` to `-1..=1`.
pub(crate) fn slider_unit(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value.clamp(-100.0, 100.0)) / 100.0
    } else {
        0.0
    }
}

/// Returns scene-referred luminance for a linear RGB pixel.
pub(crate) fn luminance_f64(pixel: [f32; 3]) -> f64 {
    f64::from(pixel[0]) * LUMA_WEIGHTS[0]
        + f64::from(pixel[1]) * LUMA_WEIGHTS[1]
        + f64::from(pixel[2]) * LUMA_WEIGHTS[2]
}

/// Encodes linear light to the extended display domain used by tone controls.
///
/// Values in `0..=1` follow the sRGB transfer curve. Negative inputs continue
/// the linear segment and values above one continue the power segment, so the
/// mapping is monotone over all finite values.
pub(crate) fn encode_display_f64(value: f64) -> f64 {
    if !value.is_finite() || value == 0.0 {
        0.0
    } else if value == 1.0 {
        1.0
    } else if value <= 0.003_130_8 {
        12.92 * value
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// Inverse of `encode_display_f64`, extended to all finite values.
pub(crate) fn decode_display_f64(value: f64) -> f64 {
    if !value.is_finite() || value == 0.0 {
        0.0
    } else if value == 1.0 {
        1.0
    } else if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Encodes linear light to the extended display domain used by tone controls.
pub fn encode_display(value: f32) -> f32 {
    finite_f32(encode_display_f64(f64::from(value)))
}

/// Decodes the extended display domain back to linear light.
pub fn decode_display(value: f32) -> f32 {
    finite_f32(decode_display_f64(f64::from(value)))
}

/// Smooth cubic Hermite ramp between two edges.
pub(crate) fn smoothstep(edge0: f64, edge1: f64, value: f64) -> f64 {
    if edge1 <= edge0 {
        return if value < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Applies a luminance curve while preserving color ratios in linear RGB.
///
/// Pixels whose luminance is non-positive or non-finite are returned unchanged.
/// When a curve leaves its encoded input unchanged the original pixel is returned
/// bit-for-bit, which keeps identity regions and HDR values intact.
pub(crate) fn apply_luma_curve<F>(pixel: [f32; 3], curve: F) -> [f32; 3]
where
    F: FnOnce(f64) -> f64,
{
    let luminance = luminance_f64(pixel);
    if !luminance.is_finite() {
        return pixel;
    }
    if luminance == 0.0 {
        if pixel == [0.0, 0.0, 0.0] {
            let mapped = curve(0.0);
            if mapped.is_finite() && mapped > 0.0 {
                let gray = finite_f32(decode_display_f64(mapped).max(0.0));
                return [gray, gray, gray];
            }
        }
        return pixel;
    }
    if luminance < 0.0 {
        return pixel;
    }
    let encoded = encode_display_f64(luminance);
    if !encoded.is_finite() {
        return pixel;
    }
    let mapped = curve(encoded);
    if !mapped.is_finite() || mapped == encoded {
        return pixel;
    }
    let new_luminance = decode_display_f64(mapped);
    if !new_luminance.is_finite() {
        return pixel;
    }
    let new_luminance = new_luminance.max(0.0);
    let ratio = new_luminance / luminance;
    if !ratio.is_finite() {
        return pixel;
    }
    [
        finite_f32(f64::from(pixel[0]) * ratio),
        finite_f32(f64::from(pixel[1]) * ratio),
        finite_f32(f64::from(pixel[2]) * ratio),
    ]
}

/// Contrast S-curve in the encoded domain.
///
/// The curve fixes `0`, `0.5`, and `1`, is monotone for `|amplitude| <= 0.8`,
/// and is the identity outside `0..=1` with matching endpoint slopes.
pub(crate) fn contrast_curve(encoded: f64, amplitude: f64) -> f64 {
    if !encoded.is_finite() || amplitude == 0.0 || encoded <= 0.0 || encoded >= 1.0 {
        return encoded;
    }
    let x = encoded;
    let squared_edge = (1.0 - x) * (1.0 - x);
    let basis = 16.0 * x * x * squared_edge * (x - 0.5);
    x + amplitude.clamp(-0.8, 0.8) * basis
}

/// Highlight recovery (negative amount) or lift (positive amount) in encoded light.
///
/// The mask is a global smooth function of luminance, so there is no spatial
/// filtering and no halo mechanism. Output stays monotone and finite.
pub(crate) fn highlight_curve(encoded: f64, amount: f64) -> f64 {
    let amount = amount.clamp(-1.0, 1.0);
    if amount == 0.0 || !encoded.is_finite() || encoded <= 0.5 {
        return encoded;
    }
    if amount > 0.0 {
        if encoded >= 1.0 {
            return encoded;
        }
        let weight = smoothstep(0.5, 1.0, encoded);
        encoded + amount * 0.5 * weight * (1.0 - encoded)
    } else {
        let weight = if encoded < 1.0 {
            smoothstep(0.5, 1.0, encoded)
        } else {
            1.0
        };
        encoded + amount * 0.5 * weight * (encoded - 0.5)
    }
}

/// Shadow lift (positive amount) or deepening (negative amount) in encoded light.
///
/// The multiplier is a global smooth luminance mask, so the curve is monotone
/// and needs no spatial filtering. Pure black and tones at or above 0.5 are
/// unchanged.
pub(crate) fn shadows_curve(encoded: f64, amount: f64) -> f64 {
    let amount = amount.clamp(-1.0, 1.0);
    if amount == 0.0 || !encoded.is_finite() || encoded <= 0.0 || encoded >= 0.5 {
        return encoded;
    }
    let weight = 1.0 - smoothstep(0.0, 0.5, encoded);
    encoded * (1.0 + amount * 0.5 * weight)
}

/// White endpoint adjustment in encoded light.
///
/// Positive values brighten upper tones and can push highlights above 1.
/// Negative values lower the white point. The curve is monotone for all real
/// inputs; inputs above 1 shift with their excess preserved.
pub(crate) fn whites_curve(encoded: f64, amount: f64) -> f64 {
    let amount = amount.clamp(-1.0, 1.0);
    if amount == 0.0 || !encoded.is_finite() {
        return encoded;
    }
    let clamped = encoded.clamp(0.0, 1.0);
    let weight = clamped * clamped * clamped;
    encoded + amount * 0.25 * weight
}

/// Black endpoint adjustment in encoded light.
///
/// Positive values lift blacks softly; negative values deepen shadows while
/// preserving zero and one. The curve is monotone for all real inputs.
pub(crate) fn blacks_curve(encoded: f64, amount: f64) -> f64 {
    let amount = amount.clamp(-1.0, 1.0);
    if amount == 0.0 || !encoded.is_finite() {
        return encoded;
    }
    let clamped = encoded.clamp(0.0, 1.0);
    let edge = (1.0 - clamped) * (1.0 - clamped);
    if amount > 0.0 {
        encoded + amount * 0.35 * edge
    } else {
        encoded * (1.0 + amount * 0.5 * edge)
    }
}

/// Linear luminance percentiles for an image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LumaPercentiles {
    pub low: f32,
    pub median: f32,
    pub high: f32,
}

/// Multiplies all channels by a gain and clamps to finite f32 values.
pub(crate) fn scale_pixel_finite(pixel: [f32; 3], factor: f32) -> [f32; 3] {
    [
        finite_f32(f64::from(pixel[0]) * f64::from(factor)),
        finite_f32(f64::from(pixel[1]) * f64::from(factor)),
        finite_f32(f64::from(pixel[2]) * f64::from(factor)),
    ]
}

/// Computes 2nd, 50th, and 98th percentile linear luminance after a gain.
///
/// Luminance is clamped to `0..=1` for histogram binning. The gain is applied
/// to each channel with the same finite scaling as the exposure stage.
pub(crate) fn linear_luma_percentiles_scaled(
    pixels: &[[f32; 3]],
    gain: f32,
) -> Option<LumaPercentiles> {
    if pixels.is_empty() {
        return None;
    }
    let mut bins = vec![0u64; HISTOGRAM_BINS];
    let mut total = 0u64;
    for pixel in pixels {
        let scaled = scale_pixel_finite(*pixel, gain);
        let luminance = luminance_f64(scaled);
        let normalized = if luminance.is_finite() {
            luminance.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let last = (HISTOGRAM_BINS - 1) as f64;
        let index = ((normalized * last).round() as usize).min(HISTOGRAM_BINS - 1);
        bins[index] += 1;
        total += 1;
    }
    Some(LumaPercentiles {
        low: percentile_from_bins(&bins, total, 0.02),
        median: percentile_from_bins(&bins, total, 0.5),
        high: percentile_from_bins(&bins, total, 0.98),
    })
}

/// Computes percentiles from a linear luminance histogram.
fn percentile_from_bins(bins: &[u64], total: u64, quantile: f64) -> f32 {
    if total == 0 || bins.is_empty() {
        return 0.0;
    }
    let target = quantile.clamp(0.0, 1.0) * total as f64;
    let mut cumulative = 0u64;
    let last_index = bins.len() - 1;
    for (index, &count) in bins.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let next = cumulative + count;
        if next as f64 >= target || index == last_index {
            let value = index as f64 / last_index as f64;
            return value.clamp(0.0, 1.0) as f32;
        }
        cumulative = next;
    }
    1.0
}
