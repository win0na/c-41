//! PV6 color operations on linear working pixels.
//!
//! # Working domain
//!
//! All image functions accept a [`LinearImage`] in linear ProPhoto RGB with D50
//! white. Pixels are scene-referred `f32` triplets; negative values and values
//! above one are valid working values. Operations compute in `f64` and do not
//! clamp to `0..=1`, except where a control explicitly targets a unit range
//! (LUT lookup input and OKLCH hue/luminance math). Outputs are always finite:
//! non-finite input components are treated as zero, and finite overflow
//! saturates only at the finite `f32` limits.
//!
//! # Stage order
//!
//! [`apply_color_operations`] applies its stages in this fixed order:
//!
//! 1. Vibrance, then saturation ([`vibrance_saturation_pixel`]).
//! 2. Point Color adjustments in list order ([`point_color_pixel`]).
//! 3. Three-way color grading ([`color_grading_pixel`]).
//! 4. Split toning ([`split_toning_pixel`]).
//! 5. LUT application when enabled ([`apply_lut`]).
//!
//! The Color Mixer and B&W Mixer are separate stages. [`apply_color_mixer`]
//! and [`apply_black_and_white_mixer`] run them independently, while
//! [`apply_mixers`] applies Color Mixer first and then B&W Mixer.
//! [`apply_color_operations`] intentionally does not read
//! `ColorSettings::mixer` or `ColorSettings::black_and_white`.
//!
//! White balance runs as its own stage through [`apply_white_balance`] before
//! tone and color operations. Every image function preserves dimensions and
//! clones metadata unchanged.

mod adjustments;
mod lut;
mod oklab;
mod white_balance;

use std::fmt;

use crate::frame::LinearImage;
use crate::settings::{
    BlackAndWhiteMixer, ColorMixer, ColorSettings, LutSettings, LutTable, WhiteBalanceSettings,
};

use lut::LutApplier;
use oklab::{sanitize_to_f64, to_f32_finite};
use white_balance::WhiteBalanceMatrix;

pub use adjustments::{
    color_grading_pixel, point_color_pixel, split_toning_pixel, vibrance_saturation_pixel,
};
pub use white_balance::white_balance_pixel;

/// A failure in a color operations stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorOpsError {
    /// The input image has no pixels or its pixel buffer length is inconsistent
    /// with its dimensions.
    EmptyImage,
    /// An enabled LUT is missing or its table dimensions, length, or entries
    /// are invalid.
    InvalidLut,
}

impl fmt::Display for ColorOpsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("image has no pixels"),
            Self::InvalidLut => formatter.write_str("LUT table is invalid"),
        }
    }
}

impl std::error::Error for ColorOpsError {}

fn validate_image(image: &LinearImage) -> Result<(), ColorOpsError> {
    if image.width == 0 || image.height == 0 || image.pixels.is_empty() {
        return Err(ColorOpsError::EmptyImage);
    }
    let expected = image.size().area().ok_or(ColorOpsError::EmptyImage)?;
    if image.pixels.len() != expected {
        return Err(ColorOpsError::EmptyImage);
    }
    Ok(())
}

/// Applies white balance to every pixel and preserves metadata.
///
/// Temperature and tint are incremental relative controls in `-100..=100` with
/// `0` neutral. Positive temperature warms the image (raises red relative to
/// blue); positive tint shifts green toward magenta. The mapping takes the
/// CIE 1931 Planckian chromaticity for `+100` temperature and the CIE 1960
/// `uv` normal to the Planckian locus for `+100` tint, expresses both as
/// Bradford cone response ratios relative to D50, and interpolates the source
/// white logarithmically with the normalized sliders. The result is the
/// Bradford adaptation matrix from that source white to D50, conjugated into
/// linear ProPhoto RGB. Opposite slider values invert the transform. Neutral
/// settings leave pixels unchanged.
pub fn apply_white_balance(
    image: &LinearImage,
    settings: &WhiteBalanceSettings,
) -> Result<LinearImage, ColorOpsError> {
    validate_image(image)?;
    let matrix = WhiteBalanceMatrix::compile(settings);
    let pixels = image
        .pixels
        .iter()
        .map(|&pixel| match matrix.as_ref() {
            Some(matrix) => matrix.apply(pixel),
            None => to_f32_finite(sanitize_to_f64(pixel)),
        })
        .collect();
    Ok(LinearImage {
        width: image.width,
        height: image.height,
        pixels,
        metadata: image.metadata.clone(),
    })
}

/// Applies the color operation stages to every pixel and preserves metadata.
///
/// Stage order is vibrance/saturation, Point Color, color grading, split
/// toning, and LUT. Mixers are a separate stage; see [`apply_mixers`].
pub fn apply_color_operations(
    image: &LinearImage,
    color: &ColorSettings,
) -> Result<LinearImage, ColorOpsError> {
    validate_image(image)?;
    let lut = LutApplier::from_settings(&color.lut)?;
    let pixels = image
        .pixels
        .iter()
        .map(|&pixel| apply_color_operations_inner(pixel, color, lut.as_ref()))
        .collect();
    Ok(LinearImage {
        width: image.width,
        height: image.height,
        pixels,
        metadata: image.metadata.clone(),
    })
}

/// Applies the color operation stages to one linear working RGB pixel.
///
/// Stage order matches [`apply_color_operations`]. Returns [`ColorOpsError`]
/// when the enabled LUT settings are missing or invalid.
pub fn apply_color_operations_pixel(
    pixel: [f32; 3],
    color: &ColorSettings,
) -> Result<[f32; 3], ColorOpsError> {
    let lut = LutApplier::from_settings(&color.lut)?;
    Ok(apply_color_operations_inner(pixel, color, lut.as_ref()))
}

fn apply_color_operations_inner(
    pixel: [f32; 3],
    color: &ColorSettings,
    lut: Option<&LutApplier<'_>>,
) -> [f32; 3] {
    let pixel = vibrance_saturation_pixel(pixel, color.vibrance, color.saturation);
    let pixel = point_color_pixel(pixel, &color.point_color);
    let pixel = color_grading_pixel(pixel, &color.color_grading);
    let pixel = split_toning_pixel(pixel, &color.split_toning);
    match lut {
        Some(applier) => applier.apply(pixel),
        None => to_f32_finite(sanitize_to_f64(pixel)),
    }
}

/// Applies the eight-band Color Mixer to every pixel and preserves metadata.
///
/// Hue shifts map `-100..=100` to `+-60` degrees, saturation and luminance map
/// to `0..=2` chroma and Oklab lightness factors, and band weights use cyclic
/// quintic interpolation between adjacent OKLCH hue centers. An identity mixer
/// leaves pixels unchanged.
pub fn apply_color_mixer(
    image: &LinearImage,
    mixer: &ColorMixer,
) -> Result<LinearImage, ColorOpsError> {
    validate_image(image)?;
    let mixer = adjustments::CompiledMixer::compile(mixer);
    let pixels = image
        .pixels
        .iter()
        .map(|&pixel| mixer.apply(pixel))
        .collect();
    Ok(LinearImage {
        width: image.width,
        height: image.height,
        pixels,
        metadata: image.metadata.clone(),
    })
}

/// Applies the Color Mixer to one linear working RGB pixel.
pub fn apply_color_mixer_pixel(pixel: [f32; 3], mixer: &ColorMixer) -> [f32; 3] {
    let mixer = adjustments::CompiledMixer::compile(mixer);
    mixer.apply(pixel)
}

/// Applies the B&W Mixer to every pixel and preserves metadata.
///
/// A disabled B&W Mixer leaves pixels unchanged.
pub fn apply_black_and_white_mixer(
    image: &LinearImage,
    black_and_white: &BlackAndWhiteMixer,
) -> Result<LinearImage, ColorOpsError> {
    validate_image(image)?;
    let black_and_white = adjustments::CompiledBlackAndWhite::compile(black_and_white);
    let pixels = image
        .pixels
        .iter()
        .map(|&pixel| black_and_white.apply(pixel))
        .collect();
    Ok(LinearImage {
        width: image.width,
        height: image.height,
        pixels,
        metadata: image.metadata.clone(),
    })
}

/// Applies the B&W Mixer to one linear working RGB pixel.
pub fn apply_black_and_white_mixer_pixel(
    pixel: [f32; 3],
    black_and_white: &BlackAndWhiteMixer,
) -> [f32; 3] {
    let black_and_white = adjustments::CompiledBlackAndWhite::compile(black_and_white);
    black_and_white.apply(pixel)
}

/// Applies the Color Mixer and then the B&W Mixer to every pixel.
///
/// The Color Mixer is an eight-band HSL mixer with cyclic quintic
/// interpolation between adjacent OKLCH hue bands. Hue shifts map `-100..=100`
/// to `+-60` degrees, and saturation and luminance map to `0..=2` chroma and
/// Oklab lightness factors. An identity mixer and a disabled B&W Mixer leave
/// pixels unchanged. When B&W Mixer is enabled, the result has three equal
/// channels derived from linear luminance and per-band weights `-200..=200`
/// mapped to gains from `1/4` to `4` (`2^(weight/100)`) through the same smooth
/// band weights. Metadata is preserved.
pub fn apply_mixers(
    image: &LinearImage,
    mixer: &ColorMixer,
    black_and_white: &BlackAndWhiteMixer,
) -> Result<LinearImage, ColorOpsError> {
    validate_image(image)?;
    let mixer = adjustments::CompiledMixer::compile(mixer);
    let black_and_white = adjustments::CompiledBlackAndWhite::compile(black_and_white);
    let pixels = if mixer.is_identity() && !black_and_white.enabled() {
        image
            .pixels
            .iter()
            .map(|&pixel| to_f32_finite(sanitize_to_f64(pixel)))
            .collect()
    } else {
        image
            .pixels
            .iter()
            .map(|&pixel| {
                let mixed = mixer.apply(pixel);
                black_and_white.apply(mixed)
            })
            .collect()
    };
    Ok(LinearImage {
        width: image.width,
        height: image.height,
        pixels,
        metadata: image.metadata.clone(),
    })
}

/// Applies the Color Mixer and B&W Mixer to one linear working RGB pixel.
///
/// The input and output are linear ProPhoto RGB with D50 white; values may be
/// negative or above one and are not clipped to a display range. Non-finite
/// input components are treated as zero.
pub fn apply_mixers_pixel(
    pixel: [f32; 3],
    mixer: &ColorMixer,
    black_and_white: &BlackAndWhiteMixer,
) -> [f32; 3] {
    let mixer = adjustments::CompiledMixer::compile(mixer);
    let black_and_white = adjustments::CompiledBlackAndWhite::compile(black_and_white);
    let mixed = mixer.apply(pixel);
    black_and_white.apply(mixed)
}

fn apply_lut_pixel_inner(pixel: [f32; 3], applier: Option<&LutApplier<'_>>) -> [f32; 3] {
    match applier {
        Some(applier) => applier.apply(pixel),
        None => to_f32_finite(sanitize_to_f64(pixel)),
    }
}

/// Applies LUT settings to one linear working RGB pixel.
///
/// A disabled LUT returns the finite input unchanged. When enabled, the table
/// must have size in `2..=129`, exactly `size^3` entries in red-fastest, then
/// green, then blue order, and finite entry components in `0..=1`. Lookup
/// coordinates clamp each input channel to `0..=1`; interpolation is trilinear
/// in `f64`. The mapped result blends with the original pixel by `strength`
/// (`0..=100`), with full strength returning the LUT result. Finite `f32`
/// overflow saturates at the `f32` limits.
pub fn apply_lut(pixel: [f32; 3], settings: &LutSettings) -> Result<[f32; 3], ColorOpsError> {
    let applier = LutApplier::from_settings(settings)?;
    Ok(apply_lut_pixel_inner(pixel, applier.as_ref()))
}

/// Applies a validated LUT table and strength to one linear working RGB pixel.
pub fn apply_lut_table(
    pixel: [f32; 3],
    table: &LutTable,
    strength: f32,
) -> Result<[f32; 3], ColorOpsError> {
    let applier = LutApplier::new(table, f64::from(strength))?;
    Ok(applier.apply(pixel))
}

/// Validates a 3D LUT table for use with this stage.
pub fn validate_lut_table(table: &LutTable) -> Result<(), ColorOpsError> {
    lut::validate_table(table)
}
