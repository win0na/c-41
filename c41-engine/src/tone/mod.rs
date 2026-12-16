//! Tone, levels, auto tone, and curve math for the PV6 develop pipeline.
//!
//! Stages operate on scene-referred linear RGB in the ProPhoto RGB working
//! space. The base-tone stage runs exposure, image-adaptive contrast,
//! highlights, shadows, whites, blacks, local tone, and levels. The curves
//! stage runs the parametric curve and the master and per-channel point
//! curves. [`apply_tone_stage`] runs both in order for callers that do not
//! need the separate pipeline passes.
//!
//! Exposure retains negative and above-one values. Luminance-based controls
//! work in the extended display encoding and scale linear RGB to preserve
//! channel ratios. Local tone uses a deterministic separable box blur on
//! encoded luminance and leaves flat images unchanged. Levels and active
//! curves clamp transformed channels to `0..=1`. Default settings and
//! identity curves return the input unchanged and preserve metadata.

mod auto;
mod curves;
mod local_tone;
mod math;

pub use auto::compute_auto_tone;
pub use curves::{
    apply_level_channel_encoded, apply_levels_encoded, apply_levels_pixel, apply_parametric_curves,
    apply_parametric_curves_encoded, apply_point_curves, apply_point_curves_encoded,
    evaluate_parametric_curve, evaluate_point_curve,
};
pub use math::{decode_display, encode_display};

use crate::frame::LinearImage;
use crate::settings::{CurvesSettings, LevelsSettings, ToneSettings};
use curves::{PreparedParametricCurve, PreparedPointCurves, levels_is_identity};
use math::{
    apply_luma_curve, blacks_curve, contrast_curve, encode_display_f64, highlight_curve,
    linear_luma_percentiles_scaled, scale_pixel_finite, shadows_curve, slider_unit, smoothstep,
    whites_curve,
};
use std::fmt;

/// Converts exposure stops to a linear gain.
pub fn exposure_gain(exposure: f32) -> f32 {
    exposure.exp2()
}

/// Applies exposure in stops to one scene-referred linear RGB pixel.
pub fn apply_exposure_pixel(pixel: [f32; 3], exposure: f32) -> [f32; 3] {
    let gain = exposure_gain(exposure);
    [pixel[0] * gain, pixel[1] * gain, pixel[2] * gain]
}

/// Applies the base-tone pass to a tile of linear RGB pixels.
pub fn apply_base_tone_tile(input: &[[f32; 3]], exposure: f32) -> Vec<[f32; 3]> {
    let gain = exposure_gain(exposure);
    input
        .iter()
        .map(|pixel| [pixel[0] * gain, pixel[1] * gain, pixel[2] * gain])
        .collect()
}

/// A tone stage failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToneError {
    EmptyImage,
    DimensionOverflow,
    LengthMismatch { expected: usize, actual: usize },
}

impl fmt::Display for ToneError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("image dimensions must be nonzero"),
            Self::DimensionOverflow => formatter.write_str("image dimensions overflow"),
            Self::LengthMismatch { expected, actual } => {
                write!(formatter, "expected {expected} pixels, got {actual}")
            }
        }
    }
}

impl std::error::Error for ToneError {}

/// Applies highlights and shadows to one working linear RGB pixel.
///
/// `highlights` in `-100..=100`: negative recovers highlights, positive lifts
/// them. `shadows` in `-100..=100`: positive lifts shadows, negative deepens
/// them. Both are global smooth luminance curves with no spatial filtering.
pub fn apply_highlights_shadows_pixel(pixel: [f32; 3], highlights: f32, shadows: f32) -> [f32; 3] {
    let highlights = slider_unit(highlights);
    let shadows = slider_unit(shadows);
    if highlights == 0.0 && shadows == 0.0 {
        return pixel;
    }
    apply_luma_curve(pixel, |encoded| {
        let encoded = if highlights != 0.0 {
            highlight_curve(encoded, highlights)
        } else {
            encoded
        };
        if shadows != 0.0 {
            shadows_curve(encoded, shadows)
        } else {
            encoded
        }
    })
}

/// Applies whites and blacks to one working linear RGB pixel.
///
/// `whites` in `-100..=100`: positive brightens the white end and can push
/// above one, negative lowers the white endpoint. `blacks` in `-100..=100`:
/// positive lifts blacks, negative deepens shadows. Both curves are monotone
/// and operate on luminance without spatial filtering.
pub fn apply_whites_blacks_pixel(pixel: [f32; 3], whites: f32, blacks: f32) -> [f32; 3] {
    let whites = slider_unit(whites);
    let blacks = slider_unit(blacks);
    if whites == 0.0 && blacks == 0.0 {
        return pixel;
    }
    apply_luma_curve(pixel, |encoded| {
        let encoded = if whites != 0.0 {
            whites_curve(encoded, whites)
        } else {
            encoded
        };
        if blacks != 0.0 {
            blacks_curve(encoded, blacks)
        } else {
            encoded
        }
    })
}

fn validate_image(image: &LinearImage) -> Result<(), ToneError> {
    if image.width == 0 || image.height == 0 {
        return Err(ToneError::EmptyImage);
    }
    let expected = usize::try_from(image.width).ok().and_then(|width| {
        usize::try_from(image.height)
            .ok()
            .and_then(|height| width.checked_mul(height))
    });
    match expected {
        Some(expected) if image.pixels.len() == expected => Ok(()),
        Some(expected) => Err(ToneError::LengthMismatch {
            expected,
            actual: image.pixels.len(),
        }),
        None => Err(ToneError::DimensionOverflow),
    }
}

#[derive(Clone, Debug)]
struct PreparedTone {
    exposure_gain: f32,
    contrast_amplitude: f64,
    highlights: f64,
    shadows: f64,
    whites: f64,
    blacks: f64,
    local_tone: f64,
    levels: LevelsSettings,
    levels_identity: bool,
}

impl PreparedTone {
    fn new(image: &LinearImage, tone: &ToneSettings) -> Result<Self, ToneError> {
        validate_image(image)?;
        let auto = if tone.auto_tone {
            Some(compute_auto_tone(image))
        } else {
            None
        };
        let exposure_value = auto
            .as_ref()
            .map_or(tone.exposure, |settings| settings.exposure);
        let contrast_value = auto
            .as_ref()
            .map_or(tone.contrast, |settings| settings.contrast);
        let highlights_value = auto
            .as_ref()
            .map_or(tone.highlights, |settings| settings.highlights);
        let shadows_value = auto
            .as_ref()
            .map_or(tone.shadows, |settings| settings.shadows);
        let whites_value = auto
            .as_ref()
            .map_or(tone.whites, |settings| settings.whites);
        let blacks_value = auto
            .as_ref()
            .map_or(tone.blacks, |settings| settings.blacks);
        let exposure = if exposure_value.is_finite() {
            exposure_value.clamp(-5.0, 5.0)
        } else {
            0.0
        };
        let exposure_gain = exposure_gain(exposure);
        let contrast_slider = slider_unit(contrast_value);
        let contrast_amplitude = if contrast_slider == 0.0 {
            0.0
        } else {
            match linear_luma_percentiles_scaled(&image.pixels, exposure_gain) {
                Some(stats) => {
                    let low = encode_display_f64(f64::from(stats.low));
                    let high = encode_display_f64(f64::from(stats.high));
                    let range = (high - low).max(0.0);
                    let adaptive = smoothstep(0.0, 0.08, range);
                    contrast_slider * 0.8 * adaptive
                }
                None => 0.0,
            }
        };
        Ok(Self {
            exposure_gain,
            contrast_amplitude,
            highlights: slider_unit(highlights_value),
            shadows: slider_unit(shadows_value),
            whites: slider_unit(whites_value),
            blacks: slider_unit(blacks_value),
            local_tone: slider_unit(tone.local_tone),
            levels: tone.levels.clone(),
            levels_identity: levels_is_identity(&tone.levels),
        })
    }

    fn pre_local_active(&self) -> bool {
        self.exposure_gain != 1.0
            || self.contrast_amplitude != 0.0
            || self.highlights != 0.0
            || self.shadows != 0.0
            || self.whites != 0.0
            || self.blacks != 0.0
    }

    fn post_local_active(&self) -> bool {
        !self.levels_identity
    }

    fn pre_local(&self, pixel: [f32; 3]) -> [f32; 3] {
        let mut pixel = pixel;
        if self.exposure_gain != 1.0 {
            pixel = scale_pixel_finite(pixel, self.exposure_gain);
        }
        if self.contrast_amplitude != 0.0 {
            let amplitude = self.contrast_amplitude;
            pixel = apply_luma_curve(pixel, |encoded| contrast_curve(encoded, amplitude));
        }
        if self.highlights != 0.0 || self.shadows != 0.0 {
            let highlights = self.highlights;
            let shadows = self.shadows;
            pixel = apply_luma_curve(pixel, |encoded| {
                let encoded = if highlights != 0.0 {
                    highlight_curve(encoded, highlights)
                } else {
                    encoded
                };
                if shadows != 0.0 {
                    shadows_curve(encoded, shadows)
                } else {
                    encoded
                }
            });
        }
        if self.whites != 0.0 || self.blacks != 0.0 {
            let whites = self.whites;
            let blacks = self.blacks;
            pixel = apply_luma_curve(pixel, |encoded| {
                let encoded = if whites != 0.0 {
                    whites_curve(encoded, whites)
                } else {
                    encoded
                };
                if blacks != 0.0 {
                    blacks_curve(encoded, blacks)
                } else {
                    encoded
                }
            });
        }
        pixel
    }

    fn local_pixel(&self, pixel: [f32; 3], blurred_luma: f64) -> [f32; 3] {
        local_tone::apply_local_tone_pixel(pixel, blurred_luma, self.local_tone)
    }

    fn post_local(&self, pixel: [f32; 3]) -> [f32; 3] {
        if self.levels_identity {
            pixel
        } else {
            apply_levels_pixel(pixel, &self.levels)
        }
    }
}

/// Applies the PV6 base-tone stage in documented order.
///
/// Order: exposure, image-adaptive contrast, highlights/shadows, whites/blacks,
/// local tone, and levels. Parametric and point curves belong to the separate
/// curves stage. Empty or malformed images return `ToneError`. Metadata is
/// copied from the input.
pub fn apply_base_tone_stage(
    image: &LinearImage,
    tone: &ToneSettings,
) -> Result<LinearImage, ToneError> {
    let prepared = PreparedTone::new(image, tone)?;
    let mut result = image.clone();
    if prepared.pre_local_active() {
        for pixel in &mut result.pixels {
            *pixel = prepared.pre_local(*pixel);
        }
    }
    if prepared.local_tone != 0.0 {
        let width = image.width as usize;
        let height = image.height as usize;
        local_tone::apply_local_tone_to_pixels(
            &mut result.pixels,
            width,
            height,
            prepared.local_tone,
        );
    }
    if prepared.post_local_active() {
        for pixel in &mut result.pixels {
            *pixel = prepared.post_local(*pixel);
        }
    }
    Ok(result)
}

/// Applies only the parametric and point curve stages.
///
/// Order is parametric curve, then master point curve, then red, green, and
/// blue point curves. Default identity curves return the input unchanged.
/// Empty or malformed images return `ToneError`. Metadata is copied.
pub fn try_apply_curves_stage(
    image: &LinearImage,
    curves: &CurvesSettings,
) -> Result<LinearImage, ToneError> {
    validate_image(image)?;
    let parametric = PreparedParametricCurve::new(&curves.parametric);
    let points = PreparedPointCurves::new(&curves.point);
    if parametric.is_identity() && points.is_identity() {
        return Ok(image.clone());
    }
    let mut result = image.clone();
    for pixel in &mut result.pixels {
        let mut value = *pixel;
        if !parametric.is_identity() {
            value = parametric.apply_linear(value);
        }
        if !points.is_identity() {
            value = points.apply_linear(value);
        }
        *pixel = value;
    }
    Ok(result)
}

/// Applies the curves stage, returning malformed input clones unchanged.
///
/// Callers that need to reject empty or malformed images use
/// [`try_apply_curves_stage`].
pub fn apply_curves_stage(image: &LinearImage, curves: &CurvesSettings) -> LinearImage {
    try_apply_curves_stage(image, curves).unwrap_or_else(|_| image.clone())
}

/// Applies the full tone stage: base tone followed by curves.
pub fn apply_tone_stage(
    image: &LinearImage,
    tone: &ToneSettings,
    curves: &CurvesSettings,
) -> Result<LinearImage, ToneError> {
    let base = apply_base_tone_stage(image, tone)?;
    try_apply_curves_stage(&base, curves)
}

/// Reusable analysis and settings for per-pixel or tile tone processing.
///
/// `ToneProcessor::new` validates and analyzes the image once: it resolves
/// auto tone, measures the image-adaptive contrast range, and builds the local
/// tone blur map. `apply_pixel` processes a pixel at full-image coordinates and
/// matches [`apply_tone_stage`] for that image. It returns `None` for
/// coordinates outside the analyzed dimensions.
#[derive(Clone, Debug)]
pub struct ToneProcessor {
    prepared: PreparedTone,
    blurred_luma: Option<Vec<f32>>,
    parametric: PreparedParametricCurve,
    points: PreparedPointCurves,
    width: u32,
    height: u32,
}

impl ToneProcessor {
    /// Analyzes an image and prepares reusable tone processing context.
    pub fn new(
        image: &LinearImage,
        tone: &ToneSettings,
        curves: &CurvesSettings,
    ) -> Result<Self, ToneError> {
        let prepared = PreparedTone::new(image, tone)?;
        let width = image.width as usize;
        let height = image.height as usize;
        let blurred_luma = if prepared.local_tone != 0.0 {
            if prepared.pre_local_active() {
                let pre_local: Vec<[f32; 3]> = image
                    .pixels
                    .iter()
                    .map(|pixel| prepared.pre_local(*pixel))
                    .collect();
                local_tone::blurred_luma_map(&pre_local, width, height)
            } else {
                local_tone::blurred_luma_map(&image.pixels, width, height)
            }
        } else {
            None
        };
        Ok(Self {
            prepared,
            blurred_luma,
            parametric: PreparedParametricCurve::new(&curves.parametric),
            points: PreparedPointCurves::new(&curves.point),
            width: image.width,
            height: image.height,
        })
    }

    /// Applies prepared tone processing to one pixel at `(x, y)`.
    pub fn apply_pixel(&self, x: u32, y: u32, pixel: [f32; 3]) -> Option<[f32; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let mut value = self.prepared.pre_local(pixel);
        if let Some(blurred) = &self.blurred_luma {
            let index = y as usize * self.width as usize + x as usize;
            if let Some(&blurred_luma) = blurred.get(index) {
                value = self.prepared.local_pixel(value, f64::from(blurred_luma));
            }
        }
        let mut value = self.prepared.post_local(value);
        if !self.parametric.is_identity() {
            value = self.parametric.apply_linear(value);
        }
        if !self.points.is_identity() {
            value = self.points.apply_linear(value);
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposure_scales_linear_light() {
        assert_eq!(exposure_gain(0.0), 1.0);
        assert!((exposure_gain(1.0) - 2.0).abs() < 1.0e-6);
        let out = apply_base_tone_tile(&[[0.25, 0.5, 1.0]], -1.0)[0];
        assert!((out[0] - 0.125).abs() < 1.0e-6);
        assert!((out[1] - 0.25).abs() < 1.0e-6);
        assert!((out[2] - 0.5).abs() < 1.0e-6);
    }
}
