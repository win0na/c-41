//! Deterministic histogram and percentile auto tone.

use crate::frame::LinearImage;
use crate::settings::ToneSettings;
use crate::tone::math::{encode_display_f64, linear_luma_percentiles_scaled};

/// Target linear luminance for automatic exposure.
const TARGET_MID: f64 = 0.18;
/// Exposure deadband in stops so balanced images do not move.
const EXPOSURE_DEADBAND: f64 = 0.15;

/// Computes deterministic tone adjustments from linear luminance percentiles.
///
/// The analysis builds a fixed 4096-bin histogram of linear luminance over
/// `0..=1`, reads the 2nd, 50th, and 98th percentiles, and derives exposure,
/// contrast, highlights, shadows, whites, and blacks. Uniform mid-gray and
/// already balanced images return `ToneSettings::default()`. Dark images get
/// positive exposure and shadow/white support; bright or clipped images get
/// negative exposure and highlight recovery. The returned settings have
/// `auto_tone = false` and neutral local tone and levels, so they can be passed
/// directly to `apply_tone_stage`. Empty images return the default settings.
pub fn compute_auto_tone(image: &LinearImage) -> ToneSettings {
    let default = ToneSettings::default();
    if image.width == 0 || image.height == 0 || image.pixels.is_empty() {
        return default;
    }
    let Some(stats) = linear_luma_percentiles_scaled(&image.pixels, 1.0) else {
        return default;
    };
    let low = f64::from(stats.low);
    let median = f64::from(stats.median);
    let high = f64::from(stats.high);
    let low_encoded = encode_display_f64(low);
    let median_encoded = encode_display_f64(median);
    let high_encoded = encode_display_f64(high);

    let uniform = high - low < 0.02;
    if uniform && (0.08..=0.60).contains(&median) {
        return default;
    }
    let balanced =
        low_encoded <= 0.36 && high_encoded >= 0.78 && (0.35..=0.78).contains(&median_encoded);
    if balanced {
        return default;
    }

    let raw_exposure = (TARGET_MID / median.max(1.0e-4)).log2();
    let exposure = if raw_exposure.abs() <= EXPOSURE_DEADBAND {
        0.0
    } else {
        let adjusted = raw_exposure - raw_exposure.signum() * EXPOSURE_DEADBAND;
        (adjusted * 0.8).clamp(-4.0, 4.0)
    };

    let gain = exposure.exp2();
    let low_after = (low * gain).clamp(0.0, 2.0);
    let high_after = (high * gain).clamp(0.0, 2.0);
    let median_after = median * gain;
    let low_after_encoded = encode_display_f64(low_after.clamp(0.0, 1.0));
    let high_after_encoded = encode_display_f64(high_after.clamp(0.0, 1.0));
    let predicted_range = (high_after_encoded - low_after_encoded).max(0.0);

    let contrast = if predicted_range < 0.35 {
        (0.35 - predicted_range) * 80.0
    } else if predicted_range > 0.95 {
        -(predicted_range - 0.95) * 80.0
    } else {
        0.0
    }
    .clamp(-10.0, 25.0);

    let highlights = if high_after > 0.95 {
        -((high_after - 0.95) * 60.0).min(20.0)
    } else if high_after < 0.45 {
        ((0.45 - high_after) * 25.0).min(10.0)
    } else {
        0.0
    };

    let shadows = if low_after < 0.015 {
        ((0.015 - low_after) / 0.015 * 15.0).min(15.0)
    } else if low_after > 0.08 {
        -((low_after - 0.08) * 50.0).min(10.0)
    } else {
        0.0
    };

    let whites = if high_after < 0.80 {
        ((0.80 - high_after) * 35.0).min(20.0)
    } else if high_after > 0.98 {
        -((high_after - 0.98) * 50.0).min(15.0)
    } else {
        0.0
    };

    let blacks = if low_after > 0.04 {
        -((low_after - 0.04) * 70.0).min(20.0)
    } else if low_after < 0.006 && median_after < 0.09 {
        ((0.006 - low_after) * 1500.0).min(10.0)
    } else {
        0.0
    };

    ToneSettings {
        exposure: exposure as f32,
        contrast: contrast as f32,
        highlights: highlights as f32,
        shadows: shadows as f32,
        whites: whites as f32,
        blacks: blacks as f32,
        local_tone: 0.0,
        levels: Default::default(),
        auto_tone: false,
    }
}
