//! Pixel-level color adjustments: vibrance, saturation, Point Color, color
//! grading, split toning, Color Mixer, and the B&W Mixer.

use super::oklab::{
    band_weights, clamp_slider, hue_distance_deg, normalize_hue, oklab_to_oklch, oklab_to_rgb,
    oklch_to_oklab, rgb_to_oklab, sanitize_to_f64, smootherstep, smoothstep_edges, to_f32_finite,
};
use crate::settings::{
    BlackAndWhiteMixer, ColorGrading, ColorMixer, HslBand, HueSatLum, PointColorAdjustment,
    SplitToning,
};

const VIBRANCE_CHROMA_REFERENCE: f64 = 0.32;
const POINT_HUE_SHIFT_DEGREES: f64 = 60.0;
const POINT_HUE_RANGE_DEGREES: f64 = 180.0;
const POINT_CHROMA_RANGE: f64 = 0.5;
const POINT_LIGHTNESS_RANGE: f64 = 1.0;
const GRADING_CHROMA_SCALE: f64 = 0.20;
const SPLIT_CHROMA_SCALE: f64 = 0.20;
const MIXER_HUE_SHIFT_DEGREES: f64 = 60.0;
const CHROMA_GATE_END: f64 = 0.02;

/// Applies vibrance and saturation to one linear working RGB pixel.
///
/// Vibrance and saturation scale OKLCH chroma while holding Oklab lightness
/// and hue fixed. Exact neutral pixels stay exact. Negative and above-one
/// working values are allowed; final values saturate only at the finite `f32`
/// limits. Non-finite inputs map to zero.
pub fn vibrance_saturation_pixel(pixel: [f32; 3], vibrance: f32, saturation: f32) -> [f32; 3] {
    let vibrance = clamp_slider(vibrance, -100.0, 100.0) / 100.0;
    let saturation = clamp_slider(saturation, -100.0, 100.0) / 100.0;
    let rgb = sanitize_to_f64(pixel);
    if vibrance == 0.0 && saturation == 0.0 {
        return to_f32_finite(rgb);
    }
    if rgb[0] == rgb[1] && rgb[1] == rgb[2] {
        return to_f32_finite(rgb);
    }

    let lab = rgb_to_oklab(rgb);
    let (lightness, chroma, hue) = oklab_to_oklch(lab);
    if chroma <= 1e-12 {
        return to_f32_finite(rgb);
    }

    let saturation_norm = (chroma / VIBRANCE_CHROMA_REFERENCE).clamp(0.0, 1.0);
    let mut scale = 1.0f64;
    if vibrance > 0.0 {
        // Low-saturation colors receive the strongest boost; already saturated
        // colors are protected.
        let weight = (1.0 - saturation_norm) * (1.0 - saturation_norm);
        scale *= 1.0 + vibrance * weight;
    } else if vibrance < 0.0 {
        // Negative vibrance removes more chroma from already saturated colors.
        let weight = 0.5 + 0.5 * saturation_norm;
        scale *= (1.0 + vibrance * weight).max(0.0);
    }
    scale *= (1.0 + saturation).max(0.0);

    if (scale - 1.0).abs() <= f64::EPSILON {
        return to_f32_finite(rgb);
    }
    let adjusted = oklch_to_oklab(lightness, chroma * scale, hue);
    to_f32_finite(oklab_to_rgb(adjusted))
}

/// Applies Point Color adjustments in order to one linear working RGB pixel.
///
/// Each enabled adjustment converts its linear RGB sample and the pixel to
/// OKLCH. The selector weight is the product of compact smootherstep supports
/// on circular hue distance, Oklab chroma difference, and Oklab lightness
/// difference. Range `100` maps to `180` degrees of hue, `0.5` Oklab chroma,
/// and `1.0` Oklab lightness respectively; the inner 70% of each support has
/// weight one and the outer 30% fades smoothly to zero, so pixels outside the
/// ranges are unchanged. Shifts map `-100..=100` to `+-60` degrees of hue and
/// to multiplicative `0..=2` saturation and lightness factors. Input and
/// output are linear working RGB with no display clamping; non-finite inputs
/// become zero and finite overflow saturates at the finite `f32` limits.
pub fn point_color_pixel(pixel: [f32; 3], adjustments: &[PointColorAdjustment]) -> [f32; 3] {
    let mut current = pixel;
    for adjustment in adjustments {
        if adjustment.enabled {
            current = apply_point_color_one(current, adjustment);
        }
    }
    current
}

fn apply_point_color_one(pixel: [f32; 3], adjustment: &PointColorAdjustment) -> [f32; 3] {
    let hue_shift = clamp_slider(adjustment.hue_shift, -100.0, 100.0) / 100.0;
    let saturation_shift = clamp_slider(adjustment.saturation_shift, -100.0, 100.0) / 100.0;
    let luminance_shift = clamp_slider(adjustment.luminance_shift, -100.0, 100.0) / 100.0;
    let hue_range = clamp_slider(adjustment.hue_range, 0.0, 100.0) / 100.0;
    let saturation_range = clamp_slider(adjustment.saturation_range, 0.0, 100.0) / 100.0;
    let luminance_range = clamp_slider(adjustment.luminance_range, 0.0, 100.0) / 100.0;

    let rgb = sanitize_to_f64(pixel);
    if hue_shift == 0.0 && saturation_shift == 0.0 && luminance_shift == 0.0 {
        return to_f32_finite(rgb);
    }

    let sample = sanitize_to_f64(adjustment.sample).map(|value| value.clamp(0.0, 1.0));
    let sample_lab = rgb_to_oklab(sample);
    let (sample_l, sample_c, sample_h) = oklab_to_oklch(sample_lab);

    let lab = rgb_to_oklab(rgb);
    let (lightness, chroma, hue) = oklab_to_oklch(lab);

    let sample_achromatic = sample_c <= 1e-4;
    let pixel_achromatic = chroma <= 1e-4;

    let hue_weight = if hue_range <= 0.0 {
        0.0
    } else if sample_achromatic {
        1.0
    } else if pixel_achromatic {
        0.0
    } else {
        let distance = hue_distance_deg(hue, sample_h);
        compact_falloff(distance, hue_range * POINT_HUE_RANGE_DEGREES)
    };

    let saturation_weight = compact_falloff(
        (chroma - sample_c).abs(),
        saturation_range * POINT_CHROMA_RANGE,
    );
    let luminance_weight = compact_falloff(
        (lightness - sample_l).abs(),
        luminance_range * POINT_LIGHTNESS_RANGE,
    );

    let weight = hue_weight * saturation_weight * luminance_weight;
    if weight <= 0.0 {
        return to_f32_finite(rgb);
    }

    let adjusted_hue = normalize_hue(hue + hue_shift * POINT_HUE_SHIFT_DEGREES);
    let saturation_scale = (1.0 + saturation_shift).max(0.0);
    let luminance_scale = (1.0 + luminance_shift).max(0.0);
    let adjusted_lab = oklch_to_oklab(
        lightness * luminance_scale,
        chroma * saturation_scale,
        adjusted_hue,
    );
    let mixed = [
        lab[0] + (adjusted_lab[0] - lab[0]) * weight,
        lab[1] + (adjusted_lab[1] - lab[1]) * weight,
        lab[2] + (adjusted_lab[2] - lab[2]) * weight,
    ];
    to_f32_finite(oklab_to_rgb(mixed))
}

/// Flat-to-smooth compact support falloff used by Point Color ranges.
fn compact_falloff(distance: f64, outer: f64) -> f64 {
    if !distance.is_finite() || !outer.is_finite() || outer <= 0.0 {
        return 0.0;
    }
    if distance >= outer {
        return 0.0;
    }
    let inner = 0.7 * outer;
    if distance <= inner {
        1.0
    } else {
        1.0 - smootherstep((distance - inner) / (outer - inner))
    }
}

#[derive(Clone, Copy, Debug)]
struct Wheel {
    hue_degrees: f64,
    saturation: f64,
    luminance: f64,
}

impl Wheel {
    fn from_hsl(value: &HueSatLum) -> Self {
        Self {
            hue_degrees: clamp_slider(value.hue, 0.0, 360.0),
            saturation: clamp_slider(value.saturation, -100.0, 100.0) / 100.0,
            luminance: clamp_slider(value.luminance, -100.0, 100.0) / 100.0,
        }
    }

    fn is_identity(self) -> bool {
        self.saturation == 0.0 && self.luminance == 0.0
    }

    fn accumulate(self, weight: f64, chroma_a: &mut f64, chroma_b: &mut f64, log_l: &mut f64) {
        if weight <= 0.0 || self.is_identity() {
            return;
        }
        let hue = normalize_hue(self.hue_degrees).to_radians();
        if self.saturation != 0.0 {
            let amount = weight * self.saturation * GRADING_CHROMA_SCALE;
            *chroma_a += amount * hue.cos();
            *chroma_b += amount * hue.sin();
        }
        if self.luminance != 0.0 {
            let factor = (1.0 + self.luminance).max(0.01);
            *log_l += weight * factor.ln();
        }
    }
}

/// Applies three-way color grading to one linear working RGB pixel.
///
/// Input and output are linear working RGB with no display clamping. Luminance
/// masks use the Oklab lightness clamped to `0..=1`. Shadows, midtones, and
/// highlights form a smooth quintic partition of unity; balance shifts the
/// transitions by up to `0.20` lightness and blending widens them with a
/// smootherstep width from `0.04` to `0.15`. Wheel hue is an OKLCH hue angle
/// in degrees; signed saturation adds chroma up to `0.20` along that angle,
/// and luminance scales Oklab lightness multiplicatively.
pub fn color_grading_pixel(pixel: [f32; 3], grading: &ColorGrading) -> [f32; 3] {
    let shadows = Wheel::from_hsl(&grading.shadows);
    let midtones = Wheel::from_hsl(&grading.midtones);
    let highlights = Wheel::from_hsl(&grading.highlights);
    let global = Wheel::from_hsl(&grading.global);
    let rgb = sanitize_to_f64(pixel);
    if shadows.is_identity()
        && midtones.is_identity()
        && highlights.is_identity()
        && global.is_identity()
    {
        return to_f32_finite(rgb);
    }

    let blending = clamp_slider(grading.blending, 0.0, 100.0) / 100.0;
    let balance = clamp_slider(grading.balance, -100.0, 100.0) / 100.0;
    let width = 0.04 + 0.11 * blending;
    let shift = 0.20 * balance;
    let split_low = 0.33 - shift;
    let split_high = 0.66 - shift;

    let lab = rgb_to_oklab(rgb);
    let position = lab[0].clamp(0.0, 1.0);
    let highlight_weight = smoothstep_edges(split_high - width, split_high + width, position);
    let shadow_weight = 1.0 - smoothstep_edges(split_low - width, split_low + width, position);
    let midtone_weight = (1.0 - shadow_weight - highlight_weight).max(0.0);

    let mut chroma_a = 0.0f64;
    let mut chroma_b = 0.0f64;
    let mut log_l = 0.0f64;
    shadows.accumulate(shadow_weight, &mut chroma_a, &mut chroma_b, &mut log_l);
    midtones.accumulate(midtone_weight, &mut chroma_a, &mut chroma_b, &mut log_l);
    highlights.accumulate(highlight_weight, &mut chroma_a, &mut chroma_b, &mut log_l);
    global.accumulate(1.0, &mut chroma_a, &mut chroma_b, &mut log_l);
    if chroma_a == 0.0 && chroma_b == 0.0 && log_l == 0.0 {
        return to_f32_finite(rgb);
    }
    if chroma_a == 0.0 && chroma_b == 0.0 && rgb[0] == rgb[1] && rgb[1] == rgb[2] {
        let lightness = lab[0] * log_l.exp();
        let linear = lightness * lightness * lightness;
        return to_f32_finite([linear, linear, linear]);
    }

    let lightness = lab[0] * log_l.exp();
    let adjusted = [lightness, lab[1] + chroma_a, lab[2] + chroma_b];
    to_f32_finite(oklab_to_rgb(adjusted))
}

/// Applies split toning to one linear working RGB pixel.
///
/// Input and output are linear working RGB with no display clamping. The
/// luminance mask is an Oklab lightness quintic smootherstep split shifted by
/// `balance` (positive favors highlights, negative favors shadows). Hue is an
/// OKLCH hue angle in degrees and saturation is `0..=100`, adding up to `0.20`
/// chroma along each hue.
pub fn split_toning_pixel(pixel: [f32; 3], split: &SplitToning) -> [f32; 3] {
    let shadow_saturation = clamp_slider(split.shadow_saturation, 0.0, 100.0) / 100.0;
    let highlight_saturation = clamp_slider(split.highlight_saturation, 0.0, 100.0) / 100.0;
    let rgb = sanitize_to_f64(pixel);
    if shadow_saturation == 0.0 && highlight_saturation == 0.0 {
        return to_f32_finite(rgb);
    }

    let shadow_hue = normalize_hue(clamp_slider(split.shadow_hue, 0.0, 360.0)).to_radians();
    let highlight_hue = normalize_hue(clamp_slider(split.highlight_hue, 0.0, 360.0)).to_radians();
    let balance = clamp_slider(split.balance, -100.0, 100.0) / 100.0;
    let pivot = 0.5 - 0.25 * balance;
    let width = 0.18;

    let lab = rgb_to_oklab(rgb);
    let position = lab[0].clamp(0.0, 1.0);
    let highlight_weight = smoothstep_edges(pivot - width, pivot + width, position);
    let shadow_weight = 1.0 - highlight_weight;

    let mut chroma_a = 0.0f64;
    let mut chroma_b = 0.0f64;
    if shadow_saturation != 0.0 {
        let amount = shadow_weight * shadow_saturation * SPLIT_CHROMA_SCALE;
        chroma_a += amount * shadow_hue.cos();
        chroma_b += amount * shadow_hue.sin();
    }
    if highlight_saturation != 0.0 {
        let amount = highlight_weight * highlight_saturation * SPLIT_CHROMA_SCALE;
        chroma_a += amount * highlight_hue.cos();
        chroma_b += amount * highlight_hue.sin();
    }
    let adjusted = [lab[0], lab[1] + chroma_a, lab[2] + chroma_b];
    to_f32_finite(oklab_to_rgb(adjusted))
}

#[derive(Clone, Copy, Debug, Default)]
struct BandValues {
    hue: f64,
    saturation: f64,
    luminance: f64,
}

impl BandValues {
    fn from_band(band: &HslBand) -> Self {
        Self {
            hue: clamp_slider(band.hue, -100.0, 100.0) / 100.0,
            saturation: clamp_slider(band.saturation, -100.0, 100.0) / 100.0,
            luminance: clamp_slider(band.luminance, -100.0, 100.0) / 100.0,
        }
    }

    fn is_identity(self) -> bool {
        self.hue == 0.0 && self.saturation == 0.0 && self.luminance == 0.0
    }
}

/// Compiled eight-band Color Mixer parameters.
#[derive(Clone, Copy, Debug)]
pub(super) struct CompiledMixer {
    bands: [BandValues; 8],
    identity: bool,
}

impl CompiledMixer {
    pub(super) fn compile(mixer: &ColorMixer) -> Self {
        let bands = [
            BandValues::from_band(&mixer.red),
            BandValues::from_band(&mixer.orange),
            BandValues::from_band(&mixer.yellow),
            BandValues::from_band(&mixer.green),
            BandValues::from_band(&mixer.aqua),
            BandValues::from_band(&mixer.blue),
            BandValues::from_band(&mixer.purple),
            BandValues::from_band(&mixer.magenta),
        ];
        let identity = bands.iter().all(|band| band.is_identity());
        Self { bands, identity }
    }

    pub(super) fn is_identity(&self) -> bool {
        self.identity
    }

    pub(super) fn apply(&self, pixel: [f32; 3]) -> [f32; 3] {
        let rgb = sanitize_to_f64(pixel);
        if self.identity {
            return to_f32_finite(rgb);
        }
        let lab = rgb_to_oklab(rgb);
        let (lightness, chroma, hue) = oklab_to_oklch(lab);
        if chroma <= 1e-4 {
            return to_f32_finite(rgb);
        }

        let weights = band_weights(hue);
        let mut hue_delta = 0.0f64;
        let mut saturation_delta = 0.0f64;
        let mut luminance_delta = 0.0f64;
        for (weight, band) in weights.iter().zip(self.bands.iter()) {
            if *weight == 0.0 {
                continue;
            }
            hue_delta += weight * band.hue;
            saturation_delta += weight * band.saturation;
            luminance_delta += weight * band.luminance;
        }
        if hue_delta == 0.0 && saturation_delta == 0.0 && luminance_delta == 0.0 {
            return to_f32_finite(rgb);
        }

        let gate = smoothstep_edges(0.0, CHROMA_GATE_END, chroma);
        let new_hue = normalize_hue(hue + hue_delta * gate * MIXER_HUE_SHIFT_DEGREES);
        let saturation_scale = (1.0 + saturation_delta * gate).max(0.0);
        let luminance_scale = (1.0 + luminance_delta * gate).max(0.0);
        let adjusted = oklch_to_oklab(
            lightness * luminance_scale,
            chroma * saturation_scale,
            new_hue,
        );
        to_f32_finite(oklab_to_rgb(adjusted))
    }
}

/// Compiled B&W Mixer parameters.
#[derive(Clone, Copy, Debug)]
pub(super) struct CompiledBlackAndWhite {
    enabled: bool,
    weights: [f64; 8],
    any_weight: bool,
}

impl CompiledBlackAndWhite {
    pub(super) fn compile(mixer: &BlackAndWhiteMixer) -> Self {
        let weights = [
            clamp_slider(mixer.red, -200.0, 200.0) / 100.0,
            clamp_slider(mixer.orange, -200.0, 200.0) / 100.0,
            clamp_slider(mixer.yellow, -200.0, 200.0) / 100.0,
            clamp_slider(mixer.green, -200.0, 200.0) / 100.0,
            clamp_slider(mixer.aqua, -200.0, 200.0) / 100.0,
            clamp_slider(mixer.blue, -200.0, 200.0) / 100.0,
            clamp_slider(mixer.purple, -200.0, 200.0) / 100.0,
            clamp_slider(mixer.magenta, -200.0, 200.0) / 100.0,
        ];
        let any_weight = weights.iter().any(|&value| value != 0.0);
        Self {
            enabled: mixer.enabled,
            weights,
            any_weight,
        }
    }

    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn apply(&self, pixel: [f32; 3]) -> [f32; 3] {
        let rgb = sanitize_to_f64(pixel);
        if !self.enabled {
            return to_f32_finite(rgb);
        }
        // XYZ Y of linear ProPhoto RGB with D50 white (Y row sums to one).
        let luminance =
            0.288_037_048_042 * rgb[0] + 0.711_877_319_237 * rgb[1] + 0.000_085_632_721 * rgb[2];

        let mut weighted = 0.0f64;
        if self.any_weight {
            let lab = rgb_to_oklab(rgb);
            let (_, chroma, hue) = oklab_to_oklch(lab);
            let gate = smoothstep_edges(0.0, CHROMA_GATE_END, chroma);
            if gate > 0.0 {
                let band_weight = band_weights(hue);
                for (weight, value) in band_weight.iter().zip(self.weights.iter()) {
                    weighted += weight * value;
                }
                weighted *= gate;
            }
        }
        let value = luminance * (weighted * std::f64::consts::LN_2).exp();
        let value = to_f32_finite([value; 3])[0];
        [value, value, value]
    }
}
