//! End-to-end PV6 global develop rendering on the portable CPU backend.
//!
//! This module covers the Phase 4 global develop path:
//!
//! 1. Decode a TIFF frame and convert its samples into linear working ProPhoto
//!    RGB (D50) through an explicit input domain.
//! 2. Run white balance, base tone, curves, color operations, and mixers on
//!    the compute backend in declared pipeline order.
//! 3. Convert the result to an output RGB space and quantize it to 8-bit or
//!    16-bit samples with optional deterministic dithering.
//!
//! Every render validates [`RenderSettings`] before reading pixels, so older,
//! missing, and unknown process versions stay blocked. Each executed stage
//! records a [`CacheKey`] derived from the process version, stage, complete
//! settings fingerprint, stage input content hash, and engine code revision.
//! Unsupported process versions fail before a key is recorded.

use crate::ENGINE_VERSION;
use crate::backend::{
    BackendError, BufferFormat, BufferSpec, ComputeBackend, CpuBackend, PassDescriptor, PassKind,
    PassParameters, PassScope,
};
use crate::color::{ColorError, IccProfile, NamedSpace};
use crate::color_ops::ColorOpsError;
use crate::frame::{
    Channels, ContentHash, Frame, FrameError, LinearImage, Metadata, PixelLayout, PixelRect,
    PixelSize, Samples,
};
use crate::pipeline::{CacheKey, CacheKeyInputs, Stage, stage_cache_key};
use crate::settings::{BitDepth, DitherMode, RenderSettings, RenderingIntent, SettingsError};
use crate::tiff::{TiffDecodeOptions, TiffEncodeOptions, TiffError, decode_tiff, encode_tiff};
use crate::tone::ToneError;
use std::fmt;
use std::sync::Arc;

/// Code revision included in stage cache keys.
pub const CACHE_CODE_REVISION: &str = ENGINE_VERSION;

/// How decoded device or source samples enter the linear working space.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum InputDomain {
    /// Public synthetic probes store linear sRGB D65 samples in 16-bit TIFF or
    /// linear DNG containers.
    #[default]
    LinearSrgbD65,
    /// Device samples encoded with a named RGB space's transfer curve.
    Encoded(NamedSpace),
    /// Device samples described by an embedded ICC profile.
    EmbeddedIcc {
        intent: RenderingIntent,
        black_point_compensation: bool,
    },
}

/// A Phase 4 develop or encode failure.
#[derive(Clone, Debug, PartialEq)]
pub enum RenderError {
    Settings(SettingsError),
    Frame(FrameError),
    Tiff(TiffError),
    Color(ColorError),
    Tone(ToneError),
    ColorOps(ColorOpsError),
    Backend(BackendError),
    UnsupportedSampleType,
    UnsupportedChannels,
    MissingInputProfile,
    UnsupportedStage(Stage),
}

impl fmt::Display for RenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Settings(error) => write!(formatter, "render settings: {error}"),
            Self::Frame(error) => write!(formatter, "frame: {error}"),
            Self::Tiff(error) => write!(formatter, "TIFF: {error}"),
            Self::Color(error) => write!(formatter, "color: {error}"),
            Self::Tone(error) => write!(formatter, "tone: {error}"),
            Self::ColorOps(error) => write!(formatter, "color operations: {error}"),
            Self::Backend(error) => write!(formatter, "backend: {error}"),
            Self::UnsupportedSampleType => {
                formatter.write_str("frame sample type is unsupported for input conversion")
            }
            Self::UnsupportedChannels => {
                formatter.write_str("frame channels are unsupported for input conversion")
            }
            Self::MissingInputProfile => {
                formatter.write_str("embedded input ICC profile is required")
            }
            Self::UnsupportedStage(stage) => {
                write!(
                    formatter,
                    "stage {stage} is not part of the global develop path"
                )
            }
        }
    }
}

impl std::error::Error for RenderError {}

impl From<SettingsError> for RenderError {
    fn from(error: SettingsError) -> Self {
        Self::Settings(error)
    }
}

impl From<FrameError> for RenderError {
    fn from(error: FrameError) -> Self {
        Self::Frame(error)
    }
}

impl From<TiffError> for RenderError {
    fn from(error: TiffError) -> Self {
        Self::Tiff(error)
    }
}

impl From<ColorError> for RenderError {
    fn from(error: ColorError) -> Self {
        Self::Color(error)
    }
}

impl From<ToneError> for RenderError {
    fn from(error: ToneError) -> Self {
        Self::Tone(error)
    }
}

impl From<ColorOpsError> for RenderError {
    fn from(error: ColorOpsError) -> Self {
        Self::ColorOps(error)
    }
}

impl From<BackendError> for RenderError {
    fn from(error: BackendError) -> Self {
        Self::Backend(error)
    }
}

/// Record of one executed stage and its deterministic cache identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageTrace {
    pub stage: Stage,
    pub cache_key: CacheKey,
    pub input_hash: ContentHash,
    pub output_hash: ContentHash,
}

/// Rendered working image and the per-stage trace for the execute pipeline.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderResult {
    pub image: LinearImage,
    pub trace: Vec<StageTrace>,
}

/// Derives the cache key for one stage of the global develop path.
pub fn render_cache_key(
    settings: &RenderSettings,
    stage: Stage,
    input_hash: ContentHash,
) -> CacheKey {
    stage_cache_key(&CacheKeyInputs {
        process_version: &settings.process_version,
        stage,
        settings_hash: settings.fingerprint(),
        input_hash,
        code_revision: CACHE_CODE_REVISION,
    })
}

fn frame_to_working_pixels(
    frame: &Frame,
    input: &InputDomain,
) -> Result<Vec<[f32; 3]>, RenderError> {
    frame.validate(&crate::frame::MemoryLimits::default())?;
    let width = frame.width as usize;
    let height = frame.height as usize;
    let pixel_count = width
        .checked_mul(height)
        .ok_or(FrameError::DimensionOverflow)?;
    let channel_count = frame.channels.count();
    let sample_at = |channel: usize, pixel: usize| -> Result<f32, RenderError> {
        let index = match frame.layout {
            PixelLayout::Interleaved => pixel
                .checked_mul(channel_count)
                .and_then(|base| base.checked_add(channel))
                .ok_or(FrameError::DimensionOverflow)?,
            PixelLayout::Planar => channel
                .checked_mul(pixel_count)
                .and_then(|base| base.checked_add(pixel))
                .ok_or(FrameError::DimensionOverflow)?,
        };
        let value = match &frame.samples {
            Samples::U8(samples) => f32::from(samples[index]) / 255.0,
            Samples::U16(samples) => f32::from(samples[index]) / 65535.0,
            Samples::F32(samples) => samples[index],
            _ => return Err(RenderError::UnsupportedSampleType),
        };
        if !value.is_finite() {
            return Err(RenderError::Color(ColorError::Numerical(
                "input sample is not finite",
            )));
        }
        Ok(value)
    };
    let sample_pixel = |pixel: usize| -> Result<[f32; 3], RenderError> {
        match frame.channels {
            Channels::Gray => {
                let value = sample_at(0, pixel)?;
                Ok([value, value, value])
            }
            Channels::Rgb | Channels::Rgba => Ok([
                sample_at(0, pixel)?,
                sample_at(1, pixel)?,
                sample_at(2, pixel)?,
            ]),
        }
    };

    let embedded_transform = match input {
        InputDomain::EmbeddedIcc {
            intent,
            black_point_compensation,
        } => {
            let profile_bytes = frame
                .metadata
                .icc_profile
                .as_ref()
                .ok_or(RenderError::MissingInputProfile)?;
            let profile = IccProfile::parse(profile_bytes)?;
            Some(profile.to_working_transform(*intent, *black_point_compensation)?)
        }
        _ => None,
    };

    let mut pixels = Vec::with_capacity(pixel_count);
    for pixel_index in 0..pixel_count {
        let source = sample_pixel(pixel_index)?;
        let working = match input {
            InputDomain::LinearSrgbD65 => NamedSpace::Srgb.linear_to_working(source),
            InputDomain::Encoded(space) => space.encoded_to_working(source),
            InputDomain::EmbeddedIcc { .. } => embedded_transform
                .as_ref()
                .expect("transform built for embedded profiles")
                .transform(source)?,
        };
        pixels.push(working);
    }
    Ok(pixels)
}

/// Converts a decoded frame into linear working ProPhoto RGB (D50).
pub fn frame_to_linear_image(
    frame: &Frame,
    input: &InputDomain,
) -> Result<LinearImage, RenderError> {
    let pixels = frame_to_working_pixels(frame, input)?;
    Ok(LinearImage::new(
        frame.width,
        frame.height,
        pixels,
        frame.metadata.clone(),
    )?)
}

/// Decodes one TIFF page and converts it into linear working ProPhoto RGB.
pub fn decode_tiff_to_working(
    bytes: &[u8],
    options: &TiffDecodeOptions,
    input: &InputDomain,
) -> Result<LinearImage, RenderError> {
    let decoded = decode_tiff(bytes, options)?;
    frame_to_linear_image(&decoded.frame, input)
}

fn apply_backend_pass(
    backend: &dyn ComputeBackend,
    image: &LinearImage,
    kind: PassKind,
    settings: Arc<RenderSettings>,
) -> Result<LinearImage, RenderError> {
    if image.width == 0 || image.height == 0 {
        return Err(RenderError::Frame(FrameError::EmptyImage));
    }
    if !backend.supports(kind) {
        return Err(RenderError::Backend(BackendError::UnsupportedPass(kind)));
    }
    let size = PixelSize::new(image.width, image.height);
    let spec = BufferSpec {
        size,
        format: BufferFormat::RgbF32,
    };
    let input = backend.create_buffer(spec)?;
    let output = backend.create_buffer(spec)?;
    let data: Vec<f32> = image
        .pixels
        .iter()
        .flat_map(|pixel| pixel.iter().copied())
        .collect();
    let result = (|| -> Result<LinearImage, RenderError> {
        backend.write_buffer(input, None, &data)?;
        let pass = PassDescriptor {
            stage: kind.stage(),
            kind,
            full_size: size,
            tile: PixelRect::full(size),
            input_region: PixelRect::full(size),
            inputs: vec![input],
            output,
            parameters: PassParameters {
                settings,
                scope: PassScope::Global,
            },
        };
        backend.execute(pass)?;
        let mapped = backend.read_buffer(output, None)?;
        let expected = size
            .area()
            .and_then(|pixels| pixels.checked_mul(3))
            .ok_or(FrameError::DimensionOverflow)?;
        if mapped.len() != expected {
            return Err(RenderError::Frame(FrameError::LengthMismatch {
                expected: expected / 3,
                actual: mapped.len() / 3,
            }));
        }
        let mut pixels = Vec::with_capacity(mapped.len() / 3);
        for chunk in mapped.as_chunks::<3>().0 {
            pixels.push([chunk[0], chunk[1], chunk[2]]);
        }
        Ok(LinearImage::new(
            image.width,
            image.height,
            pixels,
            image.metadata.clone(),
        )?)
    })();
    let _ = backend.destroy_buffer(input);
    let _ = backend.destroy_buffer(output);
    result
}

fn apply_stage_with_backend(
    backend: &dyn ComputeBackend,
    image: &LinearImage,
    stage: Stage,
    settings: Arc<RenderSettings>,
) -> Result<LinearImage, RenderError> {
    match stage {
        Stage::WhiteBalance => apply_backend_pass(backend, image, PassKind::WhiteBalance, settings),
        Stage::BaseTone => apply_backend_pass(backend, image, PassKind::BaseTone, settings),
        Stage::Curves => apply_backend_pass(backend, image, PassKind::Curves, settings),
        Stage::ColorOperations => {
            apply_backend_pass(backend, image, PassKind::ColorOperations, settings)
        }
        Stage::Mixers => {
            let color_mixed =
                apply_backend_pass(backend, image, PassKind::ColorMixer, Arc::clone(&settings))?;
            apply_backend_pass(
                backend,
                &color_mixed,
                PassKind::BlackAndWhiteMixer,
                settings,
            )
        }
        other => Err(RenderError::UnsupportedStage(other)),
    }
}

/// Global Phase 4 develop stages in execution order.
pub const GLOBAL_DEVELOP_STAGES: [Stage; 5] = [
    Stage::WhiteBalance,
    Stage::BaseTone,
    Stage::Curves,
    Stage::ColorOperations,
    Stage::Mixers,
];

/// Renders the global PV6 develop stages with an explicit compute backend.
pub fn render_global_develop_with_backend(
    backend: &dyn ComputeBackend,
    image: &LinearImage,
    settings: &RenderSettings,
) -> Result<RenderResult, RenderError> {
    settings.validate()?;
    image.validate(&crate::frame::MemoryLimits::default())?;
    let settings_arc = Arc::new(settings.clone());
    let mut current = image.clone();
    let mut trace = Vec::with_capacity(GLOBAL_DEVELOP_STAGES.len());
    for stage in GLOBAL_DEVELOP_STAGES {
        let input_hash = current.content_hash();
        let cache_key = render_cache_key(settings, stage, input_hash);
        current = apply_stage_with_backend(backend, &current, stage, Arc::clone(&settings_arc))?;
        let output_hash = current.content_hash();
        trace.push(StageTrace {
            stage,
            cache_key,
            input_hash,
            output_hash,
        });
    }
    Ok(RenderResult {
        image: current,
        trace,
    })
}

/// Renders the global PV6 develop stages with the CPU reference backend.
pub fn render_global_develop(
    image: &LinearImage,
    settings: &RenderSettings,
) -> Result<RenderResult, RenderError> {
    let backend = CpuBackend::new();
    render_global_develop_with_backend(&backend, image, settings)
}

const BAYER_8: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn quantize_u16(
    pixels: &[[f32; 3]],
    width: u32,
    height: u32,
    dither: DitherMode,
) -> Result<Vec<[u16; 3]>, RenderError> {
    let count = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .ok_or(FrameError::DimensionOverflow)?;
    if count != pixels.len() {
        return Err(RenderError::Frame(FrameError::LengthMismatch {
            expected: count,
            actual: pixels.len(),
        }));
    }
    let mut output = vec![[0u16; 3]; count];
    let quantize = |value: f32, threshold: f32| -> u16 {
        (unit(value) * 65535.0 + threshold)
            .round()
            .clamp(0.0, 65535.0) as u16
    };
    match dither {
        DitherMode::None => {
            for (slot, pixel) in output.iter_mut().zip(pixels) {
                for channel in 0..3 {
                    slot[channel] = quantize(pixel[channel], 0.0);
                }
            }
        }
        DitherMode::Ordered => {
            for y in 0..height {
                for x in 0..width {
                    let threshold =
                        (BAYER_8[y as usize % 8][x as usize % 8] as f32 + 0.5) / 64.0 - 0.5;
                    let index = y as usize * width as usize + x as usize;
                    for channel in 0..3 {
                        output[index][channel] = quantize(pixels[index][channel], threshold);
                    }
                }
            }
        }
        DitherMode::ErrorDiffusion => {
            let mut errors = vec![[0.0f32; 3]; pixels.len()];
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let index = y * width as usize + x;
                    for channel in 0..3 {
                        let scaled =
                            unit(pixels[index][channel]) * 65535.0 + errors[index][channel];
                        let rounded = scaled.round().clamp(0.0, 65535.0);
                        let residual = scaled - rounded;
                        output[index][channel] = rounded as u16;
                        let mut spread = |nx: isize, ny: isize, weight: f32| {
                            if nx >= 0 && ny >= 0 && nx < width as isize && ny < height as isize {
                                let target = ny as usize * width as usize + nx as usize;
                                errors[target][channel] += residual * weight;
                            }
                        };
                        spread(x as isize + 1, y as isize, 7.0 / 16.0);
                        spread(x as isize - 1, y as isize + 1, 3.0 / 16.0);
                        spread(x as isize, y as isize + 1, 5.0 / 16.0);
                        spread(x as isize + 1, y as isize + 1, 1.0 / 16.0);
                    }
                }
            }
        }
    }
    Ok(output)
}

fn quantize_u8(
    pixels: &[[f32; 3]],
    width: u32,
    height: u32,
    dither: DitherMode,
) -> Result<Vec<[u8; 3]>, RenderError> {
    let count = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .ok_or(FrameError::DimensionOverflow)?;
    if count != pixels.len() {
        return Err(RenderError::Frame(FrameError::LengthMismatch {
            expected: count,
            actual: pixels.len(),
        }));
    }
    let mut output = vec![[0u8; 3]; count];
    let quantize = |value: f32, threshold: f32| -> u8 {
        (unit(value) * 255.0 + threshold).round().clamp(0.0, 255.0) as u8
    };
    match dither {
        DitherMode::None => {
            for (slot, pixel) in output.iter_mut().zip(pixels) {
                for channel in 0..3 {
                    slot[channel] = quantize(pixel[channel], 0.0);
                }
            }
        }
        DitherMode::Ordered => {
            for y in 0..height {
                for x in 0..width {
                    let threshold =
                        (BAYER_8[y as usize % 8][x as usize % 8] as f32 + 0.5) / 64.0 - 0.5;
                    let index = y as usize * width as usize + x as usize;
                    for channel in 0..3 {
                        output[index][channel] = quantize(pixels[index][channel], threshold);
                    }
                }
            }
        }
        DitherMode::ErrorDiffusion => {
            let mut errors = vec![[0.0f32; 3]; pixels.len()];
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let index = y * width as usize + x;
                    for channel in 0..3 {
                        let scaled = unit(pixels[index][channel]) * 255.0 + errors[index][channel];
                        let rounded = scaled.round().clamp(0.0, 255.0);
                        let residual = scaled - rounded;
                        output[index][channel] = rounded as u8;
                        let mut spread = |nx: isize, ny: isize, weight: f32| {
                            if nx >= 0 && ny >= 0 && nx < width as isize && ny < height as isize {
                                let target = ny as usize * width as usize + nx as usize;
                                errors[target][channel] += residual * weight;
                            }
                        };
                        spread(x as isize + 1, y as isize, 7.0 / 16.0);
                        spread(x as isize - 1, y as isize + 1, 3.0 / 16.0);
                        spread(x as isize, y as isize + 1, 5.0 / 16.0);
                        spread(x as isize + 1, y as isize + 1, 1.0 / 16.0);
                    }
                }
            }
        }
    }
    Ok(output)
}

/// Converts a linear working image into an encoded output frame.
///
/// Channels are transformed into `space`, clamped to `0..=1`, and quantized to
/// the requested bit depth. Dithering is deterministic for ordered and error
/// diffusion modes.
pub fn linear_image_to_encoded_frame(
    image: &LinearImage,
    space: NamedSpace,
    bit_depth: BitDepth,
    dither: DitherMode,
    embed_icc: bool,
) -> Result<Frame, RenderError> {
    image.validate(&crate::frame::MemoryLimits::default())?;
    let mut metadata = image.metadata.clone();
    metadata.orientation = 1;
    if embed_icc {
        metadata.icc_profile = Some(space.write_icc_profile());
    }
    let mut encoded = Vec::with_capacity(image.pixels.len());
    for pixel in &image.pixels {
        encoded.push(space.working_to_encoded(*pixel));
    }
    match bit_depth {
        BitDepth::Eight => {
            let samples = quantize_u8(&encoded, image.width, image.height, dither)?;
            let values: Vec<u8> = samples.into_iter().flatten().collect();
            Ok(Frame::new(
                image.width,
                image.height,
                Channels::Rgb,
                PixelLayout::Interleaved,
                Samples::U8(values),
                metadata,
            )?)
        }
        BitDepth::Sixteen => {
            let samples = quantize_u16(&encoded, image.width, image.height, dither)?;
            let values: Vec<u16> = samples.into_iter().flatten().collect();
            Ok(Frame::new(
                image.width,
                image.height,
                Channels::Rgb,
                PixelLayout::Interleaved,
                Samples::U16(values),
                metadata,
            )?)
        }
        BitDepth::ThirtyTwo => Err(RenderError::UnsupportedSampleType),
    }
}

/// Converts a linear working image to a reference PV6 ProPhoto frame.
///
/// This applies the calibrated ProPhoto shadow-toe transfer for `q <= 2048` and
/// pure gamma 1.8 above it. It is the encoding used when matching reference
/// PV6 export renders in the ProPhoto working space.
pub fn linear_image_to_reference_encoded_frame(
    image: &LinearImage,
    bit_depth: BitDepth,
    dither: DitherMode,
    embed_icc: bool,
) -> Result<Frame, RenderError> {
    image.validate(&crate::frame::MemoryLimits::default())?;
    let mut metadata = image.metadata.clone();
    metadata.orientation = 1;
    if embed_icc {
        metadata.icc_profile = Some(NamedSpace::ProPhoto.write_icc_profile());
    }
    let encoded: Vec<[f32; 3]> = image
        .pixels
        .iter()
        .map(|pixel| super::reference_transfer::encode_reference_prophoto(*pixel))
        .collect();
    match bit_depth {
        BitDepth::Eight => {
            let samples = quantize_u8(&encoded, image.width, image.height, dither)?;
            let values: Vec<u8> = samples.into_iter().flatten().collect();
            Ok(Frame::new(
                image.width,
                image.height,
                Channels::Rgb,
                PixelLayout::Interleaved,
                Samples::U8(values),
                metadata,
            )?)
        }
        BitDepth::Sixteen => {
            let samples = quantize_u16(&encoded, image.width, image.height, dither)?;
            let values: Vec<u16> = samples.into_iter().flatten().collect();
            Ok(Frame::new(
                image.width,
                image.height,
                Channels::Rgb,
                PixelLayout::Interleaved,
                Samples::U16(values),
                metadata,
            )?)
        }
        BitDepth::ThirtyTwo => Err(RenderError::UnsupportedSampleType),
    }
}

/// Encodes a linear working image as a reference PV6 ProPhoto TIFF.
pub fn encode_reference_linear_tiff(
    image: &LinearImage,
    bit_depth: BitDepth,
    dither: DitherMode,
    embed_icc: bool,
    options: &TiffEncodeOptions,
) -> Result<Vec<u8>, RenderError> {
    let frame = linear_image_to_reference_encoded_frame(image, bit_depth, dither, embed_icc)?;
    encode_tiff(&frame, options).map_err(RenderError::Tiff)
}

/// Converts a linear working image to an output space and encodes a TIFF file.
pub fn encode_linear_tiff(
    image: &LinearImage,
    space: NamedSpace,
    bit_depth: BitDepth,
    dither: DitherMode,
    embed_icc: bool,
    options: &TiffEncodeOptions,
) -> Result<Vec<u8>, RenderError> {
    let frame = linear_image_to_encoded_frame(image, space, bit_depth, dither, embed_icc)?;
    encode_tiff(&frame, options).map_err(RenderError::Tiff)
}

/// Convenience wrapper for encoding a 16-bit TIFF in the default export space.
pub fn encode_working_tiff16(
    image: &LinearImage,
    space: NamedSpace,
    options: &TiffEncodeOptions,
) -> Result<Vec<u8>, RenderError> {
    encode_linear_tiff(
        image,
        space,
        BitDepth::Sixteen,
        DitherMode::None,
        true,
        options,
    )
}

/// Convenience wrapper that uses a default 16-bit TIFF encode configuration.
pub fn encode_encoded_tiff_default(
    image: &LinearImage,
    space: NamedSpace,
) -> Result<Vec<u8>, RenderError> {
    encode_working_tiff16(image, space, &TiffEncodeOptions::default())
}

// Silence an unused-import warning if a later phase moves these helpers.
#[allow(dead_code)]
fn _render_module_metadata(_metadata: &Metadata) {}
