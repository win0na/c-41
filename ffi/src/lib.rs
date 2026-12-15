#![allow(non_snake_case)]

//! The C41 engine boundary.
//!
//! The crate keeps the project name, which Rust would write in snake case.
//! Swift never reaches into the vendored engine directly. This crate is the one
//! place that calls it, and the UniFFI bindings are generated from here. The film
//! functions mirror `lightcraft-film`: measure a scan once, then convert every
//! sample of that scan with the same analysis.

uniffi::setup_scaffolding!();

pub use lightcraft_film::measure::Measurement;
pub use lightcraft_film::{Analysis, Encoding, Params};

use craft_develop::tone::ToneMap;
use lightcraft_codecs::space::{NamedSpace, Trc};
use lightcraft_codecs::{
    ChromaSubsampling, DecodeOptions, EncodeImage, EncodeMeta, Samples, TiffCompression,
};
use lightcraft_film::measure::{MeasureOptions, measure};
use lightcraft_film::{Converter, Tables};

/// How much of each edge to ignore when the scan is measured, and whether the
/// channel medians are balanced to a common grey.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScanSettings {
    /// Fraction of each edge left out, 0..0.45. The film holder and the border
    /// live here, so keep it just wide enough to clear them.
    pub border: f32,
    /// Balance the channel medians. Off keeps the film's own colour cast.
    pub neutral: bool,
    /// Upper bound on the pixels sampled. One million is enough for a 100 MP scan.
    pub max_samples: u32,
}

impl Default for ScanSettings {
    fn default() -> Self {
        Self {
            border: 0.08,
            neutral: true,
            max_samples: 1_000_000,
        }
    }
}

/// Measures the film base and the black and white points of a scan.
///
/// `pixels` is row-major RGB in linear light, 0..1 per channel, and must hold
/// at least `width * height` samples.
pub fn measure_scan(
    pixels: &[[f32; 3]],
    width: u32,
    height: u32,
    settings: &ScanSettings,
) -> Result<Measurement, String> {
    let options = MeasureOptions {
        border: settings.border,
        neutral: settings.neutral,
        max_samples: settings.max_samples as usize,
        ..MeasureOptions::default()
    };
    measure(pixels, width as usize, height as usize, &options)
}

/// The levels for a measurement. `base` overrides the measured film base, which
/// is how the neutral picker corrects a scan whose border is not clean.
pub fn analysis(measurement: &Measurement, base: Option<[f32; 3]>) -> Result<Analysis, String> {
    measurement
        .analysis(base)
        .ok_or_else(|| "the scan has no usable density range".to_string())
}

/// Converts one sample through the exact path: two `powf` per channel.
pub fn convert_sample(
    sample: [f32; 3],
    analysis: &Analysis,
    params: &Params,
    encoding: Encoding,
    neutral: Option<[f32; 3]>,
) -> [f32; 3] {
    Converter::new(analysis, params, encoding, neutral).convert(sample)
}

/// Converts a scan through lookup tables: no transcendental call per sample,
/// under a thousandth of the range from [`convert_sample`].
pub fn convert_scan(
    pixels: &[[f32; 3]],
    analysis: &Analysis,
    params: &Params,
    encoding: Encoding,
    neutral: Option<[f32; 3]>,
) -> Vec<[f32; 3]> {
    let converter = Converter::new(analysis, params, encoding, neutral);
    let mut tables = Tables::default();
    converter.tables(&mut tables);
    pixels
        .iter()
        .map(|sample| converter.convert_with(&tables, *sample))
        .collect()
}

/// The exact path over a whole scan. The parity harness holds this against
/// [`convert_scan`].
pub fn convert_scan_exact(
    pixels: &[[f32; 3]],
    analysis: &Analysis,
    params: &Params,
    encoding: Encoding,
    neutral: Option<[f32; 3]>,
) -> Vec<[f32; 3]> {
    let converter = Converter::new(analysis, params, encoding, neutral);
    pixels
        .iter()
        .map(|sample| converter.convert(*sample))
        .collect()
}

/// Encodes a scan as a 16-bit RGB TIFF with an embedded profile.
///
/// The scan is measured and converted with the same path [`convert_scan`] uses.
/// `encoding` picks the transfer curve: sRGB for display documents, linear for
/// scene-referred ones. The embedded profile matches that choice.
pub fn export_tiff(
    pixels: &[[f32; 3]],
    width: u32,
    height: u32,
    analysis: &Analysis,
    params: &Params,
    options: ExportOptions,
) -> Result<Vec<u8>, String> {
    let converted = convert_scan(pixels, analysis, params, options.encoding, options.neutral);
    export_samples(&converted, width, height, options)
}

/// Encodes already converted samples as a 16-bit RGB TIFF with a profile.
pub fn export_samples(
    pixels: &[[f32; 3]],
    width: u32,
    height: u32,
    options: ExportOptions,
) -> Result<Vec<u8>, String> {
    if pixels.len() != width as usize * height as usize {
        return Err(format!("{} samples for {width}x{height}", pixels.len()));
    }
    let tone =
        (options.contrast != 0.0).then(|| ToneMap::display(f64::from(options.contrast), 0.0, 0.0));
    let samples: Vec<u16> = pixels
        .iter()
        .flat_map(|pixel| encode_for_profile(*pixel, options, tone.as_ref()).map(quantize))
        .collect();
    let icc = lightcraft_codecs::icc::write_named(options.profile.named());
    let image = EncodeImage::new(width, height, 3, Samples::U16(&samples));
    let meta = EncodeMeta {
        icc: Some(&icc),
        ..EncodeMeta::default()
    };
    lightcraft_codecs::encode_tiff(&image, TiffCompression::Deflate, &meta)
        .map_err(|error| error.to_string())
}

/// Encodes already converted samples as an 8-bit JPEG with a profile.
pub fn jpeg_samples(
    pixels: &[[f32; 3]],
    width: u32,
    height: u32,
    options: ExportOptions,
    quality: u8,
) -> Result<Vec<u8>, String> {
    if pixels.len() != width as usize * height as usize {
        return Err(format!("{} samples for {width}x{height}", pixels.len()));
    }
    let tone =
        (options.contrast != 0.0).then(|| ToneMap::display(f64::from(options.contrast), 0.0, 0.0));
    let mut samples = Vec::with_capacity(width as usize * height as usize * 3);
    for pixel in pixels {
        samples.extend(
            encode_for_profile(*pixel, options, tone.as_ref())
                .into_iter()
                .map(quantize8),
        );
    }
    let icc = lightcraft_codecs::icc::write_named(options.profile.named());
    let image = EncodeImage::new(width, height, 3, Samples::U8(&samples));
    let meta = EncodeMeta {
        icc: Some(&icc),
        ..EncodeMeta::default()
    };
    lightcraft_codecs::encode_jpeg(
        &image,
        quality.clamp(1, 100),
        ChromaSubsampling::S420,
        &meta,
    )
    .map_err(|error| error.to_string())
}

/// The colour profile an export embeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Srgb,
    AdobeRgb,
    ProPhoto,
}

impl Profile {
    fn named(self) -> NamedSpace {
        match self {
            Profile::Srgb => NamedSpace::Srgb,
            Profile::AdobeRgb => NamedSpace::AdobeRgb,
            Profile::ProPhoto => NamedSpace::ProPhoto,
        }
    }

    fn trc(self) -> Trc {
        self.named().trc()
    }
}

/// How an export is encoded and profiled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportOptions {
    /// The encoding of the samples handed to [`export_samples`], or the
    /// conversion output that [`export_tiff`] produces.
    pub encoding: Encoding,
    pub profile: Profile,
    /// Overrides the measured film base, as the neutral picker does.
    pub neutral: Option<[f32; 3]>,
    /// Exposure in stops, applied in linear light after inversion.
    pub exposure: f32,
    /// Contrast in the engine's slider units, -100..100, applied after exposure.
    pub contrast: f32,
    /// Saturation in the engine's slider units, -100..100, applied after tone.
    pub saturation: f32,
}

fn encode_for_profile(pixel: [f32; 3], options: ExportOptions, tone: Option<&ToneMap>) -> [f32; 3] {
    let linear: [f32; 3] = match options.encoding {
        Encoding::Srgb => pixel.map(|value| Trc::Srgb.to_linear(value)),
        Encoding::Linear => pixel,
    };
    let gain = options.exposure.exp2();
    let linear = linear.map(|value| value * gain);
    let linear = apply_develop(linear, tone, options.saturation);
    let target = options.profile.named().rgb_space();
    let matrix = NamedSpace::Srgb.rgb_space().to_space(&target);
    let trc = options.profile.trc();
    matrix.apply_f32(linear).map(|value| trc.from_linear(value))
}

/// An image decoded to linear RGB.
pub struct DecodedScan {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub pixels: Vec<[f32; 3]>,
}

/// Decodes an image to linear RGB with its stored bit depth.
pub fn decode_rgb(bytes: &[u8]) -> Result<DecodedScan, String> {
    let decoded = lightcraft_codecs::decode(bytes, DecodeOptions::default())
        .map_err(|error| error.to_string())?;
    let matrix = decoded.space.to_space(&NamedSpace::Srgb.rgb_space());
    Ok(DecodedScan {
        width: decoded.image.width as u32,
        height: decoded.image.height as u32,
        bit_depth: decoded.bit_depth,
        pixels: decoded
            .image
            .data
            .iter()
            .map(|pixel| matrix.apply_f32(*pixel))
            .collect(),
    })
}

/// The engine's display chain after exposure: tone on luminance, then chroma,
/// then a gamut map into sRGB primaries.
fn apply_develop(pixel: [f32; 3], tone: Option<&ToneMap>, saturation: f32) -> [f32; 3] {
    if tone.is_none() && saturation == 0.0 {
        return pixel;
    }
    let srgb = NamedSpace::Srgb.rgb_space();
    let working = srgb
        .to_space(&NamedSpace::Rec2020.rgb_space())
        .apply_f32(pixel);
    let working = match tone {
        Some(tone) => apply_tone(working, tone),
        None => working,
    };
    let working = if saturation == 0.0 {
        working
    } else {
        let mut lab = lightcraft_color::perceptual::oklab_from_2020(working);
        let gain = 1.0 + saturation / 100.0;
        lab[1] *= gain;
        lab[2] *= gain;
        lightcraft_color::perceptual::oklab_to_2020(lab)
    };
    let out = NamedSpace::Rec2020
        .rgb_space()
        .to_space(&srgb)
        .apply_f32(working);
    let luma = srgb.luma();
    craft_develop::finish::gamut_map_to(out, [luma[0] as f32, luma[1] as f32, luma[2] as f32], 1.0)
        .0
}

/// The tone map on luminance with over-peak desaturation, in linear Rec.2020.
fn apply_tone(working: [f32; 3], tone: &ToneMap) -> [f32; 3] {
    let luma = NamedSpace::Rec2020.rgb_space().luma();
    let luminance = (f64::from(working[0]) * luma[0]
        + f64::from(working[1]) * luma[1]
        + f64::from(working[2]) * luma[2]) as f32;
    if luminance <= 1e-9 {
        return working;
    }
    let mapped = tone.apply(luminance);
    let mut scaled = working.map(|value| value * mapped / luminance);
    let max = scaled[0].max(scaled[1]).max(scaled[2]);
    if max > 1.0 {
        let t = ((max - 1.0) / (max - mapped).max(1e-6)).clamp(0.0, 1.0);
        scaled = scaled.map(|value| value + (mapped - value) * t);
    }
    scaled
}

fn quantize(value: f32) -> u16 {
    if !value.is_finite() {
        return 0;
    }
    (value.clamp(0.0, 1.0) * 65535.0).round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan() -> (Vec<[f32; 3]>, u32, u32) {
        let (w, h) = (32u32, 24u32);
        let mut pixels = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let border = x < 3 || y < 3 || x >= w - 3 || y >= h - 3;
                let density = if border {
                    0.0
                } else {
                    0.2 + 1.4 * (x - 3) as f32 / (w - 6) as f32
                };
                let v = (-density).exp();
                pixels.push([0.92 * v, 0.72 * v, 0.45 * v]);
            }
        }
        (pixels, w, h)
    }

    #[test]
    fn measures_a_border_and_converts_it() {
        let (pixels, w, h) = scan();
        let m = measure_scan(&pixels, w, h, &ScanSettings::default()).unwrap();
        assert!(
            m.base[0] > m.base[2],
            "the orange base keeps its channel order"
        );
        let a = analysis(&m, None).unwrap();
        let out = convert_scan(&pixels, &a, &Params::default(), Encoding::Srgb, None);
        assert_eq!(out.len(), pixels.len());
        assert!(
            out.iter()
                .flatten()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
        );
    }

    #[test]
    fn exports_a_16_bit_tiff_with_a_profile() {
        let (pixels, w, h) = scan();
        let m = measure_scan(&pixels, w, h, &ScanSettings::default()).unwrap();
        let a = analysis(&m, None).unwrap();
        let converted = convert_scan(&pixels, &a, &Params::default(), Encoding::Linear, None);
        for profile in [Profile::Srgb, Profile::AdobeRgb, Profile::ProPhoto] {
            let options = ExportOptions {
                encoding: Encoding::Linear,
                profile,
                neutral: None,
                exposure: 0.0,
                contrast: 0.0,
                saturation: 0.0,
            };
            let tiff = export_samples(&converted, w, h, options).unwrap();
            let decoded = decode_rgb(&tiff).unwrap();
            assert_eq!((decoded.width, decoded.height), (w, h));
            assert_eq!(decoded.bit_depth, 16);
            let worst = converted
                .iter()
                .zip(&decoded.pixels)
                .flat_map(|(e, d)| e.iter().zip(d).map(|(a, b)| (a - b).abs()))
                .fold(0.0f32, f32::max);
            assert!(worst < 2e-3, "{profile:?} drifted by {worst}");
        }
    }

    #[test]
    fn writes_a_named_icc_profile() {
        for choice in [
            ProfileChoice::Srgb,
            ProfileChoice::AdobeRgb,
            ProfileChoice::ProPhoto,
        ] {
            let icc = profile_icc(choice);
            assert!(icc.len() > 128, "{choice:?} is {} bytes", icc.len());
            assert_eq!(&icc[36..40], b"acsp", "{choice:?} is not an ICC profile");
            assert_eq!(&icc[16..20], b"RGB ", "{choice:?} is not an RGB profile");
        }
    }

    #[test]
    fn finds_a_bright_speck() {
        let (w, h) = (32u32, 32u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for pixel in rgba.chunks_mut(4) {
            pixel[3] = 255;
        }
        for y in 10..12 {
            for x in 10..12 {
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = 255;
                rgba[i + 1] = 255;
                rgba[i + 2] = 255;
            }
        }
        let spots = detect_dust(rgba, w, h, 0.08);
        assert_eq!(spots.len(), 1, "{spots:?}");
        assert!((10..=11).contains(&spots[0].x), "{spots:?}");
        assert!((10..=11).contains(&spots[0].y), "{spots:?}");
        assert!(spots[0].strength > 0.5, "{spots:?}");
    }

    #[test]
    fn healing_removes_the_speck() {
        let (w, h) = (32u32, 32u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for pixel in rgba.chunks_mut(4) {
            pixel[1] = 80;
            pixel[3] = 255;
        }
        for y in 10..12 {
            for x in 10..12 {
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = 255;
                rgba[i + 1] = 255;
                rgba[i + 2] = 255;
            }
        }
        let spots = detect_dust(rgba.clone(), w, h, 0.08);
        assert_eq!(spots.len(), 1);
        let healed = heal_dust(rgba, w, h, spots);
        assert!(detect_dust(healed, w, h, 0.08).is_empty());
    }

    #[test]
    fn healing_samples_removes_a_bright_speck() {
        let (width, height) = (32usize, 32usize);
        let surround = [0.1f32; 3];
        let mut pixels = vec![surround; width * height];
        for y in 10..12 {
            for x in 10..12 {
                pixels[y * width + x] = [1.0f32; 3];
            }
        }
        let healed = heal_samples(
            pixels,
            width,
            height,
            &[HealSpot {
                x: 11.0 / 32.0,
                y: 11.0 / 32.0,
                radius: 2.0 / 32.0,
            }],
        );
        for y in 10..12 {
            for x in 10..12 {
                assert_eq!(healed[y * width + x], surround);
            }
        }
        assert_eq!(healed[0], surround);
    }

    #[test]
    fn output_sharpening_changes_the_export() {
        let scan = include_bytes!("../tests/fixtures/ramp.png").to_vec();
        let plain = develop_tiff(
            scan.clone(),
            0.0,
            0.0,
            0.0,
            false,
            ProfileChoice::Srgb,
            false,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0,
            false,
            0.0,
            0.0,
            0.0,
            0,
            vec![],
        )
        .unwrap();
        let sharp = develop_tiff(
            scan,
            0.0,
            0.0,
            0.0,
            false,
            ProfileChoice::Srgb,
            false,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            100.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0,
            false,
            0.0,
            0.0,
            0.0,
            0,
            vec![],
        )
        .unwrap();
        let a = decode_rgb(&plain).unwrap().pixels;
        let b = decode_rgb(&sharp).unwrap().pixels;
        assert!(a.iter().zip(&b).any(|(x, y)| x != y));
    }

    #[test]
    fn resizing_keeps_the_aspect() {
        let mut pixels = Vec::new();
        for y in 0..4u32 {
            for x in 0..8u32 {
                pixels.push([x as f32, y as f32, 0.0]);
            }
        }
        let (small, w, h) = resample(pixels.clone(), 8, 4, 4);
        assert_eq!((w, h), (4, 2));
        assert_eq!(small.len(), 8);
        assert_eq!(resample(pixels.clone(), 8, 4, 0), (pixels.clone(), 8, 4));
        assert_eq!(resample(pixels.clone(), 8, 4, 8), (pixels, 8, 4));
    }

    #[test]
    fn a_curve_deepens_the_s_curve() {
        let dark = vec![[0.25f32; 3]];
        let bright = vec![[0.75f32; 3]];
        let mid = vec![[0.5f32; 3]];
        let d = add_curve(dark.clone(), 100.0)[0][0];
        let b = add_curve(bright.clone(), 100.0)[0][0];
        let m = add_curve(mid.clone(), 100.0)[0][0];
        assert!(d < 0.25, "{d}");
        assert!(b > 0.75, "{b}");
        assert!((m - 0.5).abs() < 1e-6, "{m}");
        assert_eq!(add_curve(dark.clone(), 0.0), dark);
    }

    #[test]
    fn a_red_mix_whitens_a_red_frame() {
        let p = [1.0f32, 0.0, 0.0];
        assert_eq!(apply_mixer(vec![p], 100.0, 0.0), vec![[1.0, 1.0, 1.0]]);
        assert_eq!(apply_mixer(vec![p], 0.0, 100.0), vec![[0.0, 0.0, 0.0]]);
        assert_eq!(apply_mixer(vec![p], 0.0, 0.0), vec![p]);
    }

    #[test]
    fn split_toning_warms_shadows_and_cools_highlights() {
        let dark = add_split_toning(vec![[0.1f32; 3]], 100.0, 0.0)[0];
        assert!(dark[0] > dark[2] + 1e-3, "{dark:?}");
        let bright = add_split_toning(vec![[0.9f32; 3]], 0.0, 100.0)[0];
        assert!(bright[2] > bright[0] + 1e-3, "{bright:?}");
        let flat = vec![[0.4f32, 0.5, 0.6]];
        assert_eq!(add_split_toning(flat.clone(), 0.0, 0.0), flat);
    }

    #[test]
    fn proofing_a_saturated_green_changes_it() {
        let green = [0.0f32, 1.0, 0.0];
        assert_eq!(apply_proof(vec![green], ProofChoice::None), vec![green]);
        // Adobe RGB and ProPhoto are wider than sRGB, so an in-gamut green
        // round-trips. Only content the proof space cannot hold moves.
        let inside = apply_proof(vec![green], ProofChoice::AdobeRgb)[0];
        assert!(inside.iter().all(|v| (0.0..=1.0).contains(v)), "{inside:?}");
        let drift: f32 = (0..3)
            .map(|i| (inside[i] - green[i]).abs())
            .fold(0.0, f32::max);
        assert!(drift < 1e-3, "{inside:?}");
        let hot = [0.0f32, 1.4, 0.0];
        let clipped = apply_proof(vec![hot], ProofChoice::AdobeRgb)[0];
        let shift: f32 = (0..3)
            .map(|i| (clipped[i] - hot[i]).abs())
            .fold(0.0, f32::max);
        assert!(shift > 1e-3, "{clipped:?}");
        assert!(
            clipped.iter().all(|v| (0.0..=1.0).contains(v)),
            "{clipped:?}"
        );
    }

    #[test]
    fn noise_reduction_smooths_chroma() {
        let (width, height) = (8usize, 8usize);
        let mut pixels = vec![[0.5f32; 3]; width * height];
        for y in 0..height {
            for x in 0..width {
                pixels[y * width + x] = if (x + y) % 2 == 0 {
                    [0.6, 0.4, 0.4]
                } else {
                    [0.4, 0.6, 0.6]
                };
            }
        }
        let index = 3 * width + 3;
        let before = pixels[index][0] - pixels[index][1];
        let smoothed = add_noise_reduction(pixels.clone(), width, height, 100.0);
        let after = smoothed[index][0] - smoothed[index][1];
        assert!(after.abs() < before.abs(), "{before} -> {after}");
        assert_eq!(
            add_noise_reduction(pixels.clone(), width, height, 0.0),
            pixels
        );
    }

    #[test]
    fn halation_bleeds_bright_highlights() {
        let (width, height) = (16usize, 16usize);
        let mut pixels = vec![[0.0f32; 3]; width * height];
        for y in 7..9 {
            for x in 7..9 {
                pixels[y * width + x] = [1.0; 3];
            }
        }
        let glow = add_halation(pixels.clone(), width, height, 100.0);
        assert!(glow[7 * width + 6][0] > 0.0, "the neighbour picks up light");
        assert_eq!(add_halation(pixels.clone(), width, height, 0.0), pixels);
        let flat = vec![[0.0f32; 3]; width * height];
        assert_eq!(add_halation(flat.clone(), width, height, 100.0), flat);
    }

    #[test]
    fn sharpening_raises_edge_contrast() {
        let (width, height) = (8usize, 8usize);
        let mut pixels = vec![[0.2f32; 3]; width * height];
        for y in 0..height {
            for x in 4..width {
                pixels[y * width + x] = [0.8; 3];
            }
        }
        let sharp = add_sharpen(pixels.clone(), width, height, 100.0, 0.0);
        assert!(sharp[4 * width + 4][0] > 0.8, "{:?}", sharp[4 * width + 4]);
        assert!(sharp[4 * width + 3][0] < 0.2, "{:?}", sharp[4 * width + 3]);
        let flat = vec![[0.5f32; 3]; width * height];
        assert_eq!(add_sharpen(flat.clone(), width, height, 100.0, 0.0), flat);
    }

    #[test]
    fn a_vignette_darkens_the_corner() {
        let (width, height) = (8usize, 8usize);
        let pixels = vec![[0.8f32, 0.8, 0.8]; width * height];
        let shaded = add_vignette(pixels, width, height, 100.0);
        let centre = shaded[(height / 2) * width + width / 2][0];
        let corner = shaded[0][0];
        assert!(corner < centre - 0.2, "{corner} vs {centre}");
    }

    #[test]
    fn grain_changes_the_frame_only_when_asked() {
        let pixels = vec![[0.4f32, 0.5, 0.6]; 64];
        assert_eq!(add_grain(pixels.clone(), 8, 0.0), pixels);
        let grainy = add_grain(pixels.clone(), 8, 60.0);
        assert!(grainy.iter().flatten().any(|v| (v - 0.5).abs() > 1e-4));
        assert!(
            grainy
                .iter()
                .flatten()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
        );
    }

    #[test]
    fn a_flat_frame_has_no_dust() {
        let (w, h) = (16u32, 16u32);
        let mut rgba = vec![40u8; (w * h * 4) as usize];
        for pixel in rgba.chunks_mut(4) {
            pixel[3] = 255;
        }
        assert!(detect_dust(rgba, w, h, 0.08).is_empty());
    }

    #[test]
    fn a_positive_scan_is_not_inverted() {
        let scan = include_bytes!("../tests/fixtures/ramp.png").to_vec();
        let positive = develop_preview(
            scan.clone(),
            0.0,
            0.0,
            0.0,
            false,
            false,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            ProofChoice::None,
            0.0,
            0.0,
            0.0,
            0.0,
            0,
            false,
            0.0,
            0.0,
            0.0,
        )
        .unwrap();
        let inverted = develop_preview(
            scan,
            0.0,
            0.0,
            0.0,
            false,
            true,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            ProofChoice::None,
            0.0,
            0.0,
            0.0,
            0.0,
            0,
            false,
            0.0,
            0.0,
            0.0,
        )
        .unwrap();
        let light = &positive.rgba[0..4];
        let dark = &inverted.rgba[0..4];
        assert!(light.iter().take(3).all(|v| *v > 200), "{light:?}");
        assert!(light[0] > dark[0] + 60, "{light:?} vs {dark:?}");
    }

    #[test]
    fn rotation_turns_a_wide_frame() {
        // Coordinates are one-based rows, so the bottom row reads y = 2.
        let pixels: Vec<[f32; 3]> = (0..6)
            .map(|index| [(index % 3) as f32, (index / 3 + 1) as f32, 0.0])
            .collect();
        let (rotated, width, height) = rotate_flip(pixels.clone(), 3, 2, 1, false);
        assert_eq!((width, height), (2, 3), "the turn kept the wrong size");
        assert_eq!(rotated[0], [0.0, 2.0, 0.0]);
        let (flipped, width, height) = rotate_flip(pixels.clone(), 3, 2, 1, true);
        assert_eq!((width, height), (2, 3));
        assert_eq!(flipped[0], [0.0, 1.0, 0.0], "the flip kept row order");
        assert_eq!(flipped[1], [0.0, 2.0, 0.0]);
        let (zero, zero_width, zero_height) = rotate_flip(pixels.clone(), 3, 2, 0, false);
        let (four, four_width, four_height) = rotate_flip(pixels, 3, 2, 4, false);
        assert_eq!((four_width, four_height), (zero_width, zero_height));
        assert_eq!(four, zero, "a full turn is not the identity");
    }

    #[test]
    fn straightening_keeps_a_flat_frame_flat() {
        let pixels = vec![[0.4f32, 0.2, 0.1]; 64];
        let (same, width, height) = straighten_pixels(pixels.clone(), 8, 8, 0.0);
        assert_eq!((width, height), (8, 8));
        assert_eq!(same, pixels);
        let (tilted, width, height) = straighten_pixels(pixels.clone(), 8, 8, 10.0);
        assert!(width < 8 && height < 8, "{width}x{height} did not shrink");
        let flat = tilted
            .iter()
            .all(|p| p.iter().zip(&pixels[0]).all(|(a, b)| (a - b).abs() < 1e-4));
        assert!(flat, "{:?}", tilted[0]);
    }

    #[test]
    fn a_crop_keeps_the_asked_rectangle() {
        let pixels: Vec<[f32; 3]> = (0..16)
            .map(|index| [(index % 4) as f32, (index / 4) as f32, 0.0])
            .collect();
        let (cropped, width, height) = crop_pixels(pixels, 4, 4, 50.0, 0.0, 0.0, 50.0);
        assert_eq!((width, height), (2, 2), "the crop kept the wrong size");
        assert_eq!(cropped.len(), 4);
        assert_eq!(cropped[0], [2.0, 0.0, 0.0]);
        let (empty, width, height) = crop_pixels(Vec::new(), 4, 4, 0.0, 0.0, 0.0, 0.0);
        assert!(empty.is_empty());
        assert_eq!((width, height), (4, 4));
    }

    #[test]
    fn writes_a_web_jpeg() {
        let pixels = vec![[0.25f32, 0.5, 0.75]; 4];
        let jpeg = jpeg_samples(
            &pixels,
            2,
            2,
            ExportOptions {
                encoding: Encoding::Srgb,
                profile: Profile::Srgb,
                neutral: None,
                exposure: 0.0,
                contrast: 0.0,
                saturation: 0.0,
            },
            82,
        )
        .unwrap();
        assert!(jpeg.starts_with(&[0xff, 0xd8]), "no jpeg marker");
        let decoded = decode_rgb(&jpeg).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 2));
        let pixel = decoded.pixels[0];
        assert!(pixel[0] < pixel[1] && pixel[1] < pixel[2], "{pixel:?}");
    }

    #[test]
    fn rejects_a_jpeg_with_the_wrong_sample_count() {
        let error = jpeg_samples(
            &[[0.5f32, 0.5, 0.5]; 3],
            2,
            2,
            ExportOptions {
                encoding: Encoding::Srgb,
                profile: Profile::Srgb,
                neutral: None,
                exposure: 0.0,
                contrast: 0.0,
                saturation: 0.0,
            },
            82,
        )
        .unwrap_err();
        assert!(error.contains("3 samples"), "{error}");
    }

    #[test]
    fn a_positive_ramp_keeps_its_order() {
        let pixels = vec![[0.25f32, 0.5, 0.75]; 4];
        let tiff = export_samples(
            &pixels,
            2,
            2,
            ExportOptions {
                encoding: Encoding::Linear,
                profile: Profile::Srgb,
                neutral: None,
                exposure: 0.0,
                contrast: 0.0,
                saturation: 0.0,
            },
        )
        .unwrap();
        let pixel = decode_rgb(&tiff).unwrap().pixels[0];
        assert!(pixel[0] < pixel[1] && pixel[1] < pixel[2], "{pixel:?}");
    }

    #[test]
    fn exposure_scales_linear_light() {
        let pixels = vec![[0.5f32, 0.25, 0.1]; 4];
        let plain = export_samples(
            &pixels,
            2,
            2,
            ExportOptions {
                encoding: Encoding::Linear,
                profile: Profile::Srgb,
                neutral: None,
                exposure: 0.0,
                contrast: 0.0,
                saturation: 0.0,
            },
        )
        .unwrap();
        let dark = export_samples(
            &pixels,
            2,
            2,
            ExportOptions {
                encoding: Encoding::Linear,
                profile: Profile::Srgb,
                neutral: None,
                exposure: -1.0,
                contrast: 0.0,
                saturation: 0.0,
            },
        )
        .unwrap();
        let a = decode_rgb(&plain).unwrap().pixels[0][0];
        let b = decode_rgb(&dark).unwrap().pixels[0][0];
        assert!((b - a * 0.5).abs() < 2e-3, "{a} became {b}");

        let displayed = vec![[0.5f32, 0.25, 0.1]; 4];
        let plain = export_samples(
            &displayed,
            2,
            2,
            ExportOptions {
                encoding: Encoding::Srgb,
                profile: Profile::Srgb,
                neutral: None,
                exposure: 0.0,
                contrast: 0.0,
                saturation: 0.0,
            },
        )
        .unwrap();
        let dark = export_samples(
            &displayed,
            2,
            2,
            ExportOptions {
                encoding: Encoding::Srgb,
                profile: Profile::Srgb,
                neutral: None,
                exposure: -1.0,
                contrast: 0.0,
                saturation: 0.0,
            },
        )
        .unwrap();
        let a = decode_rgb(&plain).unwrap().pixels[0][0];
        let b = decode_rgb(&dark).unwrap().pixels[0][0];
        assert!((b - a * 0.5).abs() < 2e-3, "display: {a} became {b}");
    }

    #[test]
    fn contrast_moves_a_midtone() {
        let pixels = vec![[0.4f32, 0.4, 0.4]; 4];
        let options = |contrast| ExportOptions {
            encoding: Encoding::Linear,
            profile: Profile::Srgb,
            neutral: None,
            exposure: 0.0,
            contrast,
            saturation: 0.0,
        };
        let plain = decode_rgb(&export_samples(&pixels, 2, 2, options(0.0)).unwrap()).unwrap();
        let more = decode_rgb(&export_samples(&pixels, 2, 2, options(40.0)).unwrap()).unwrap();
        let plain = plain.pixels[0][0];
        let more = more.pixels[0][0];
        assert!(more > plain, "contrast {plain} did not rise to {more}");
        assert!(more.is_finite() && more <= 1.0);
    }

    #[test]
    fn saturation_scales_chroma() {
        let pixels = vec![[0.5f32, 0.3, 0.1]; 4];
        let options = |saturation| ExportOptions {
            encoding: Encoding::Linear,
            profile: Profile::Srgb,
            neutral: None,
            exposure: 0.0,
            contrast: 0.0,
            saturation,
        };
        let spread = |p: [f32; 3]| p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2]);
        let plain = decode_rgb(&export_samples(&pixels, 2, 2, options(0.0)).unwrap())
            .unwrap()
            .pixels[0];
        let more = decode_rgb(&export_samples(&pixels, 2, 2, options(40.0)).unwrap())
            .unwrap()
            .pixels[0];
        assert!(
            spread(more) > spread(plain),
            "{plain:?} did not gain chroma: {more:?}"
        );
    }

    #[test]
    fn tables_track_the_exact_path() {
        let (pixels, w, h) = scan();
        let m = measure_scan(&pixels, w, h, &ScanSettings::default()).unwrap();
        let a = analysis(&m, None).unwrap();
        let exact = convert_scan_exact(&pixels, &a, &Params::default(), Encoding::Srgb, None);
        let fast = convert_scan(&pixels, &a, &Params::default(), Encoding::Srgb, None);
        let worst = exact
            .iter()
            .zip(&fast)
            .flat_map(|(e, f)| e.iter().zip(f).map(|(a, b)| (a - b).abs()))
            .fold(0.0f32, f32::max);
        assert!(worst < 2e-3, "tables drift by {worst}");
    }
}

/// A failure at the boundary.
#[derive(Debug, uniffi::Error)]
pub enum DevelopError {
    Failed { message: String },
}

impl std::fmt::Display for DevelopError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DevelopError::Failed { message } => formatter.write_str(message),
        }
    }
}

impl std::error::Error for DevelopError {}

/// The profile an exported TIFF carries.
#[derive(Clone, Copy, Debug, uniffi::Enum)]
pub enum ProfileChoice {
    Srgb,
    AdobeRgb,
    ProPhoto,
}

impl From<ProfileChoice> for Profile {
    fn from(choice: ProfileChoice) -> Self {
        match choice {
            ProfileChoice::Srgb => Profile::Srgb,
            ProfileChoice::AdobeRgb => Profile::AdobeRgb,
            ProfileChoice::ProPhoto => Profile::ProPhoto,
        }
    }
}

/// The ICC profile bytes an export embeds for a named space.
///
/// The TIFF writer and the contact-sheet PDF use the same bytes, so a print
/// and a file carry an identical profile.
#[uniffi::export]
pub fn profile_icc(profile: ProfileChoice) -> Vec<u8> {
    lightcraft_codecs::icc::write_named(Profile::from(profile).named())
}

/// The output space the preview is soft proofed against.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofChoice {
    None,
    Srgb,
    AdobeRgb,
    ProPhoto,
}

impl From<ProofChoice> for Profile {
    fn from(choice: ProofChoice) -> Self {
        match choice {
            ProofChoice::None | ProofChoice::Srgb => Profile::Srgb,
            ProofChoice::AdobeRgb => Profile::AdobeRgb,
            ProofChoice::ProPhoto => Profile::ProPhoto,
        }
    }
}

/// An RGBA8 image the app can draw.
#[derive(Debug, uniffi::Record)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA, four bytes per pixel.
    pub rgba: Vec<u8>,
}

/// Inverts and develops an encoded image into sRGB RGBA8.
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn develop_preview(
    scan: Vec<u8>,
    exposure: f32,
    contrast: f32,
    saturation: f32,
    monochrome: bool,
    invert: bool,
    grain: f32,
    vignette: f32,
    sharpen: f32,
    sharpen_mask: f32,
    halation: f32,
    noise: f32,
    curve: f32,
    mix_red: f32,
    mix_green: f32,
    proof: ProofChoice,
    crop_left: f32,
    crop_top: f32,
    crop_right: f32,
    crop_bottom: f32,
    rotation: u32,
    flip: bool,
    straighten: f32,
    shadow_tint: f32,
    highlight_tint: f32,
) -> Result<Preview, DevelopError> {
    let decoded = decode_rgb(&scan).map_err(failed)?;
    let measurement = measure_scan(
        &decoded.pixels,
        decoded.width,
        decoded.height,
        &ScanSettings::default(),
    )
    .map_err(failed)?;
    let analysis = analysis(&measurement, None).map_err(failed)?;
    let params = Params {
        monochrome: monochrome && mix_red == 0.0 && mix_green == 0.0,
        ..Default::default()
    };
    let options = ExportOptions {
        encoding: Encoding::Linear,
        profile: Profile::Srgb,
        neutral: None,
        exposure,
        contrast,
        saturation,
    };
    let converted = if invert {
        convert_scan(
            &decoded.pixels,
            &analysis,
            &params,
            options.encoding,
            options.neutral,
        )
    } else {
        decoded.pixels.clone()
    };
    let converted = add_grain(converted, decoded.width as usize, grain);
    let converted = add_vignette(
        converted,
        decoded.width as usize,
        decoded.height as usize,
        vignette,
    );
    let converted = add_sharpen(
        converted,
        decoded.width as usize,
        decoded.height as usize,
        sharpen,
        sharpen_mask,
    );
    let converted = add_halation(
        converted,
        decoded.width as usize,
        decoded.height as usize,
        halation,
    );
    let converted = add_noise_reduction(
        converted,
        decoded.width as usize,
        decoded.height as usize,
        noise,
    );
    let converted = add_curve(converted, curve);
    let converted = add_split_toning(converted, shadow_tint, highlight_tint);
    let converted = apply_mixer(converted, mix_red, mix_green);
    let converted = apply_proof(converted, proof);
    let (converted, width, height) = crop_pixels(
        converted,
        decoded.width,
        decoded.height,
        crop_left,
        crop_top,
        crop_right,
        crop_bottom,
    );
    let (converted, width, height) = rotate_flip(converted, width, height, rotation, flip);
    let (converted, width, height) = straighten_pixels(converted, width, height, straighten);
    let tone =
        (options.contrast != 0.0).then(|| ToneMap::display(f64::from(options.contrast), 0.0, 0.0));
    let mut rgba = Vec::with_capacity(converted.len() * 4);
    for pixel in &converted {
        for value in encode_for_profile(*pixel, options, tone.as_ref()) {
            rgba.push(quantize8(value));
        }
        rgba.push(255);
    }
    Ok(Preview {
        width,
        height,
        rgba,
    })
}

/// A heal spot in normalised coordinates of the developed frame.
#[derive(Clone, Debug, uniffi::Record)]
pub struct HealSpot {
    /// Horizontal centre as a fraction of the frame width, 0..1.
    pub x: f32,
    /// Vertical centre as a fraction of the frame height, 0..1.
    pub y: f32,
    /// Radius as a fraction of the frame width.
    pub radius: f32,
}

/// A bright speck the detector wants reviewed.
#[derive(Clone, Debug, uniffi::Record)]
pub struct DustSpot {
    pub x: u32,
    pub y: u32,
    pub radius: u32,
    pub strength: f32,
}

/// Find bright specks against their local median.
///
/// This is the classical pass: a 3x3 median, a threshold, and 4-neighbour
/// components. It runs on a developed RGBA frame, so dust reads as light.
#[uniffi::export]
pub fn detect_dust(pixels: Vec<u8>, width: u32, height: u32, threshold: f32) -> Vec<DustSpot> {
    let w = width as usize;
    let h = height as usize;
    if w < 3 || h < 3 || pixels.len() < w * h * 4 {
        return Vec::new();
    }
    let luma: Vec<f32> = pixels
        .chunks(4)
        .map(|p| {
            (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])) / 255.0
        })
        .collect();
    let mut marked = vec![false; w * h];
    let mut strength = vec![0.0f32; w * h];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let mut window = [0.0f32; 9];
            let mut k = 0;
            for dy in 0..3 {
                for dx in 0..3 {
                    window[k] = luma[(y + dy - 1) * w + (x + dx - 1)];
                    k += 1;
                }
            }
            window.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let diff = luma[y * w + x] - window[4];
            if diff > threshold {
                marked[y * w + x] = true;
                strength[y * w + x] = diff;
            }
        }
    }
    let mut visited = vec![false; w * h];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut spots = Vec::new();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let seed = y * w + x;
            if !marked[seed] || visited[seed] {
                continue;
            }
            stack.clear();
            stack.push((x, y));
            visited[seed] = true;
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (x, x, y, y);
            let mut best = 0.0f32;
            let mut count = 0usize;
            while let Some((cx, cy)) = stack.pop() {
                count += 1;
                best = best.max(strength[cy * w + cx]);
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                let nearby = [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ];
                for (nx, ny) in nearby {
                    if nx == 0 || ny == 0 || nx >= w - 1 || ny >= h - 1 {
                        continue;
                    }
                    let index = ny * w + nx;
                    if marked[index] && !visited[index] {
                        visited[index] = true;
                        stack.push((nx, ny));
                    }
                }
            }
            if (1..=256).contains(&count) {
                spots.push(DustSpot {
                    x: ((min_x + max_x) / 2) as u32,
                    y: ((min_y + max_y) / 2) as u32,
                    radius: ((max_x - min_x).max(max_y - min_y) / 2) as u32,
                    strength: best,
                });
            }
        }
    }
    spots.sort_by(|a, b| {
        b.strength
            .partial_cmp(&a.strength)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    spots
}

/// Replace each reviewed spot with the median colour around it.
#[uniffi::export]
pub fn heal_dust(pixels: Vec<u8>, width: u32, height: u32, spots: Vec<DustSpot>) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    if w < 3 || h < 3 || pixels.len() < w * h * 4 {
        return pixels;
    }
    let mut out = pixels;
    for spot in spots {
        let x = spot.x as usize;
        let y = spot.y as usize;
        if x >= w || y >= h {
            continue;
        }
        let r = (spot.radius as usize + 2).clamp(1, 8);
        let x0 = x.saturating_sub(r);
        let x1 = (x + r).min(w - 1);
        let y0 = y.saturating_sub(r);
        let y1 = (y + r).min(h - 1);
        let mut border: Vec<[u8; 3]> = Vec::new();
        for xx in x0..=x1 {
            if y0 > 0 {
                border.push(sample(&out, w, xx, y0 - 1));
            }
            if y1 + 1 < h {
                border.push(sample(&out, w, xx, y1 + 1));
            }
        }
        for yy in y0..=y1 {
            if x0 > 0 {
                border.push(sample(&out, w, x0 - 1, yy));
            }
            if x1 + 1 < w {
                border.push(sample(&out, w, x1 + 1, yy));
            }
        }
        if border.is_empty() {
            continue;
        }
        let mut fill = [0u8; 3];
        for channel in 0..3 {
            let mut values: Vec<u8> = border.iter().map(|p| p[channel]).collect();
            values.sort_unstable();
            fill[channel] = values[values.len() / 2];
        }
        for yy in y0..=y1 {
            for xx in x0..=x1 {
                let index = (yy * w + xx) * 4;
                out[index] = fill[0];
                out[index + 1] = fill[1];
                out[index + 2] = fill[2];
            }
        }
    }
    out
}

/// Replace each heal spot with the median colour around it.
fn heal_samples(
    mut pixels: Vec<[f32; 3]>,
    width: usize,
    height: usize,
    spots: &[HealSpot],
) -> Vec<[f32; 3]> {
    if width < 3 || height < 3 || pixels.len() < width * height {
        return pixels;
    }
    for spot in spots {
        let cx = (spot.x.clamp(0.0, 1.0) * width as f32).round() as usize;
        let cy = (spot.y.clamp(0.0, 1.0) * height as f32).round() as usize;
        if cx >= width || cy >= height {
            continue;
        }
        let r = ((spot.radius.max(0.0) * width as f32).round() as usize + 2).clamp(2, 64);
        let x0 = cx.saturating_sub(r);
        let x1 = (cx + r).min(width - 1);
        let y0 = cy.saturating_sub(r);
        let y1 = (cy + r).min(height - 1);
        let mut border: Vec<[f32; 3]> = Vec::new();
        for xx in x0..=x1 {
            if y0 > 0 {
                border.push(pixels[(y0 - 1) * width + xx]);
            }
            if y1 + 1 < height {
                border.push(pixels[(y1 + 1) * width + xx]);
            }
        }
        for yy in y0..=y1 {
            if x0 > 0 {
                border.push(pixels[yy * width + (x0 - 1)]);
            }
            if x1 + 1 < width {
                border.push(pixels[yy * width + (x1 + 1)]);
            }
        }
        if border.is_empty() {
            continue;
        }
        let mut fill = [0.0f32; 3];
        for channel in 0..3 {
            let mut values: Vec<f32> = border.iter().map(|p| p[channel]).collect();
            values.sort_by(|a, b| a.total_cmp(b));
            fill[channel] = values[values.len() / 2];
        }
        for yy in y0..=y1 {
            let row = &mut pixels[yy * width + x0..=yy * width + x1];
            for pixel in row {
                *pixel = fill;
            }
        }
    }
    pixels
}

/// Add deterministic luminance grain before the tone stage.
fn add_grain(mut pixels: Vec<[f32; 3]>, width: usize, amount: f32) -> Vec<[f32; 3]> {
    if amount <= 0.0 || width == 0 {
        return pixels;
    }
    let scale = (amount / 100.0).clamp(0.0, 1.0) * 0.08;
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let noise = grain_at(index % width, index / width) * scale;
        for value in pixel.iter_mut() {
            *value = (*value + noise).clamp(0.0, 1.0);
        }
    }
    pixels
}

/// Darken the frame toward its corners.
fn add_vignette(
    mut pixels: Vec<[f32; 3]>,
    width: usize,
    height: usize,
    amount: f32,
) -> Vec<[f32; 3]> {
    if amount <= 0.0 || width == 0 || height == 0 {
        return pixels;
    }
    let strength = (amount / 100.0).clamp(0.0, 1.0) * 0.8;
    let centre_x = width as f32 / 2.0;
    let centre_y = height as f32 / 2.0;
    let corner = (centre_x * centre_x + centre_y * centre_y).sqrt();
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let x = (index % width) as f32 - centre_x;
        let y = (index / width) as f32 - centre_y;
        let radius = ((x * x + y * y).sqrt() / corner).clamp(0.0, 1.0);
        let falloff = 1.0 - strength * radius * radius;
        for value in pixel.iter_mut() {
            *value *= falloff;
        }
    }
    pixels
}

/// Unsharp mask in linear light, limited to edges above the mask threshold.
fn add_sharpen(
    mut pixels: Vec<[f32; 3]>,
    width: usize,
    height: usize,
    amount: f32,
    mask: f32,
) -> Vec<[f32; 3]> {
    if amount <= 0.0 || width < 3 || height < 3 {
        return pixels;
    }
    let strength = (amount / 100.0).clamp(0.0, 1.0) * 1.5;
    let threshold = (mask / 100.0).clamp(0.0, 1.0) * 0.2;
    let luma: Vec<f32> = pixels
        .iter()
        .map(|p| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2])
        .collect();
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let index = y * width + x;
            let mut sum = 0.0;
            for dy in 0..3 {
                for dx in 0..3 {
                    if dx == 1 && dy == 1 {
                        continue;
                    }
                    sum += luma[(y + dy - 1) * width + (x + dx - 1)];
                }
            }
            let detail = luma[index] - sum / 8.0;
            if detail.abs() < threshold {
                continue;
            }
            let delta = detail * strength;
            for value in pixels[index].iter_mut() {
                *value = (*value + delta).clamp(0.0, 1.0);
            }
        }
    }
    pixels
}

/// Add a blurred highlight glow in linear light.
fn add_halation(
    mut pixels: Vec<[f32; 3]>,
    width: usize,
    height: usize,
    amount: f32,
) -> Vec<[f32; 3]> {
    if amount <= 0.0 || width < 3 || height < 3 {
        return pixels;
    }
    let mut glow = vec![0.0f32; width * height];
    for (index, pixel) in pixels.iter().enumerate() {
        let luma = 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2];
        if luma > 0.7 {
            glow[index] = ((luma - 0.7) / 0.3).min(1.0);
        }
    }
    let radius = (width.min(height) / 64).max(1);
    let blurred = box_blur(&glow, width, height, radius);
    let strength = (amount / 100.0).clamp(0.0, 1.0) * 0.5;
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let delta = blurred[index] * strength;
        for value in pixel.iter_mut() {
            *value = (*value + delta).clamp(0.0, 1.0);
        }
    }
    pixels
}

/// A separable box blur, used only by halation.
fn box_blur(source: &[f32], width: usize, height: usize, radius: usize) -> Vec<f32> {
    let mut horizontal = vec![0.0f32; source.len()];
    for y in 0..height {
        let row = &source[y * width..(y + 1) * width];
        let mut prefix = Vec::with_capacity(width + 1);
        prefix.push(0.0);
        for value in row {
            prefix.push(prefix[prefix.len() - 1] + value);
        }
        for x in 0..width {
            let low = x.saturating_sub(radius);
            let high = (x + radius + 1).min(width);
            horizontal[y * width + x] = (prefix[high] - prefix[low]) / (high - low) as f32;
        }
    }
    let mut out = vec![0.0f32; source.len()];
    for x in 0..width {
        let mut prefix = Vec::with_capacity(height + 1);
        prefix.push(0.0);
        for y in 0..height {
            prefix.push(prefix[prefix.len() - 1] + horizontal[y * width + x]);
        }
        for y in 0..height {
            let low = y.saturating_sub(radius);
            let high = (y + radius + 1).min(height);
            out[y * width + x] = (prefix[high] - prefix[low]) / (high - low) as f32;
        }
    }
    out
}

/// Bend luminance around the mid point: positive deepens the S, negative flattens it.
fn add_curve(pixels: Vec<[f32; 3]>, amount: f32) -> Vec<[f32; 3]> {
    if amount == 0.0 {
        return pixels;
    }
    let t = (amount / 100.0).clamp(-1.0, 1.0);
    pixels
        .into_iter()
        .map(|pixel| {
            let luma = 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2];
            if luma <= 1e-6 {
                return pixel;
            }
            let curved = if t > 0.0 {
                let s = luma * luma * (3.0 - 2.0 * luma);
                luma + (s - luma) * t
            } else {
                0.5 + (luma - 0.5) * (1.0 + t)
            };
            let ratio = curved / luma;
            [
                (pixel[0] * ratio).clamp(0.0, 1.0),
                (pixel[1] * ratio).clamp(0.0, 1.0),
                (pixel[2] * ratio).clamp(0.0, 1.0),
            ]
        })
        .collect()
}

/// Split toning: warm the shadows and cool the highlights.
///
/// Each tint scales with distance from mid grey, so midtones stay put and the
/// two ends of the range move apart.
fn add_split_toning(pixels: Vec<[f32; 3]>, shadow: f32, highlight: f32) -> Vec<[f32; 3]> {
    let s = (shadow / 100.0).clamp(-1.0, 1.0);
    let h = (highlight / 100.0).clamp(-1.0, 1.0);
    if s == 0.0 && h == 0.0 {
        return pixels;
    }
    pixels
        .into_iter()
        .map(|p| {
            let luma = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
            let ws = (1.0 - luma).powi(2);
            let wh = luma * luma;
            let mut out = p;
            out[0] += 0.20 * s * ws;
            out[1] += 0.05 * s * ws;
            out[2] -= 0.20 * s * ws;
            out[2] += 0.20 * h * wh;
            out[1] += 0.05 * h * wh;
            out[0] -= 0.20 * h * wh;
            for value in &mut out {
                *value = value.clamp(0.0, 1.0);
            }
            out
        })
        .collect()
}

/// Mix the channels into one luminance plane, weighted by red and green.
fn apply_mixer(pixels: Vec<[f32; 3]>, red: f32, green: f32) -> Vec<[f32; 3]> {
    if red <= 0.0 && green <= 0.0 {
        return pixels;
    }
    let r = (red / 100.0).clamp(0.0, 1.0);
    let g = (green / 100.0).clamp(0.0, 1.0);
    let b = (1.0 - r - g).max(0.0);
    pixels
        .into_iter()
        .map(|pixel| {
            let luma = r * pixel[0] + g * pixel[1] + b * pixel[2];
            [luma; 3]
        })
        .collect()
}

/// Soft proof linear pixels through an output space and back to sRGB.
///
/// The forward transform clips what the proof space cannot hold, so highlight
/// and wide-gamut overshoot land where the output medium would put them.
fn apply_proof(pixels: Vec<[f32; 3]>, proof: ProofChoice) -> Vec<[f32; 3]> {
    if proof == ProofChoice::None {
        return pixels;
    }
    let target = Profile::from(proof).named().rgb_space();
    let srgb = NamedSpace::Srgb.rgb_space();
    let forward = srgb.to_space(&target);
    let back = target.to_space(&srgb);
    pixels
        .into_iter()
        .map(|pixel| {
            let clipped = forward.apply_f32(pixel).map(|value| value.clamp(0.0, 1.0));
            back.apply_f32(clipped).map(|value| value.clamp(0.0, 1.0))
        })
        .collect()
}

/// Smooth chroma noise while keeping most of the luminance detail.
fn add_noise_reduction(
    mut pixels: Vec<[f32; 3]>,
    width: usize,
    height: usize,
    amount: f32,
) -> Vec<[f32; 3]> {
    if amount <= 0.0 || width < 3 || height < 3 {
        return pixels;
    }
    let strength = (amount / 100.0).clamp(0.0, 1.0);
    let source = pixels.clone();
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let mut sum = [0.0f32; 3];
            let mut luma_sum = 0.0;
            for dy in 0..3 {
                for dx in 0..3 {
                    if dx == 1 && dy == 1 {
                        continue;
                    }
                    let p = source[(y + dy - 1) * width + (x + dx - 1)];
                    for c in 0..3 {
                        sum[c] += p[c];
                    }
                    luma_sum += 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
                }
            }
            let mean = [sum[0] / 8.0, sum[1] / 8.0, sum[2] / 8.0];
            let mean_luma = luma_sum / 8.0;
            let index = y * width + x;
            let pixel = source[index];
            let luma = 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2];
            let mixed_luma = luma + (mean_luma - luma) * strength * 0.3;
            for c in 0..3 {
                let chroma = pixel[c] - luma;
                let mean_chroma = mean[c] - mean_luma;
                let mixed = chroma + (mean_chroma - chroma) * strength;
                pixels[index][c] = (mixed_luma + mixed).clamp(0.0, 1.0);
            }
        }
    }
    pixels
}

fn grain_at(x: usize, y: usize) -> f32 {
    let mut bits = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    bits ^= bits >> 33;
    bits = bits.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    bits ^= bits >> 33;
    (bits % 10_000) as f32 / 10_000.0 - 0.5
}

fn sample(pixels: &[u8], width: usize, x: usize, y: usize) -> [u8; 3] {
    let index = (y * width + x) * 4;
    [pixels[index], pixels[index + 1], pixels[index + 2]]
}

fn failed(message: String) -> DevelopError {
    DevelopError::Failed { message }
}

fn quantize8(value: f32) -> u8 {
    if !value.is_finite() {
        return 0;
    }
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Crop a percentage off each edge of a row-major frame.
///
/// Each edge is a percentage of the full width or height, clamped to 0..40. A
/// crop that would leave nothing to keep returns the frame unchanged.
fn crop_pixels(
    pixels: Vec<[f32; 3]>,
    width: u32,
    height: u32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
) -> (Vec<[f32; 3]>, u32, u32) {
    if pixels.len() < width as usize * height as usize {
        return (pixels, width, height);
    }
    let percent = |edge: f32| edge.clamp(0.0, 40.0) / 100.0;
    let x0 = (width as f32 * percent(left)).round() as u32;
    let x1 = width - (width as f32 * percent(right)).round() as u32;
    let y0 = (height as f32 * percent(top)).round() as u32;
    let y1 = height - (height as f32 * percent(bottom)).round() as u32;
    if x1 <= x0 || y1 <= y0 {
        return (pixels, width, height);
    }
    let span = (x1 - x0) as usize;
    let mut cropped = Vec::with_capacity(span * (y1 - y0) as usize);
    for y in y0..y1 {
        let start = (y * width + x0) as usize;
        cropped.extend_from_slice(&pixels[start..start + span]);
    }
    (cropped, x1 - x0, y1 - y0)
}

/// Rotate a row-major frame by quarter turns and optionally mirror it.
///
/// The pixels are returned with the dimensions that match `rotation`:
/// a quarter turn swaps the width and height, and the others keep them.
/// An empty frame comes back unchanged.
fn rotate_flip(
    pixels: Vec<[f32; 3]>,
    width: u32,
    height: u32,
    rotation: u32,
    flip: bool,
) -> (Vec<[f32; 3]>, u32, u32) {
    if pixels.is_empty() {
        return (pixels, width, height);
    }
    let turns = rotation % 4;
    let (new_width, new_height) = if turns == 1 || turns == 3 {
        (height, width)
    } else {
        (width, height)
    };
    let src = |x: u32, y: u32| pixels[(y * width + x) as usize];
    let mut rotated = Vec::with_capacity(pixels.len());
    for cy in 0..new_height {
        let mut row = Vec::with_capacity(new_width as usize);
        for cx in 0..new_width {
            let pixel = match turns {
                1 => src(cy, height - 1 - cx),
                2 => src(width - 1 - cx, height - 1 - cy),
                3 => src(width - 1 - cy, cx),
                _ => src(cx, cy),
            };
            row.push(pixel);
        }
        if flip {
            row.reverse();
        }
        rotated.extend_from_slice(&row);
    }
    (rotated, new_width, new_height)
}

/// Straighten a row-major frame by a small angle.
///
/// The frame shrinks to the largest rectangle that fits inside the turned
/// source, so no black corners appear. The output is sampled bilinearly with
/// an edge clamp, and a zero angle or an empty frame comes back unchanged.
fn straighten_pixels(
    pixels: Vec<[f32; 3]>,
    width: u32,
    height: u32,
    degrees: f32,
) -> (Vec<[f32; 3]>, u32, u32) {
    let degrees = degrees.clamp(-45.0, 45.0);
    if degrees == 0.0 || pixels.is_empty() || width == 0 || height == 0 {
        return (pixels, width, height);
    }
    let angle = degrees.to_radians();
    let c = angle.cos().abs();
    let s = angle.sin().abs();
    let area = width as f32 * height as f32;
    let nw = (area / (width as f32 * s + height as f32 * c)).round() as u32;
    let nh = (area / (width as f32 * c + height as f32 * s)).round() as u32;
    let nw = nw.clamp(1, width);
    let nh = nh.clamp(1, height);
    let cos = angle.cos();
    let sin = angle.sin();
    let mut out = Vec::with_capacity((nw * nh) as usize);
    for dy in 0..nh {
        for dx in 0..nw {
            let u = ((dx as f32 + 0.5) / nw as f32 - 0.5) * width as f32;
            let v = ((dy as f32 + 0.5) / nh as f32 - 0.5) * height as f32;
            let sx = u * cos + v * sin + width as f32 / 2.0;
            let sy = -u * sin + v * cos + height as f32 / 2.0;
            out.push(sample_bilinear(
                &pixels,
                width as usize,
                height as usize,
                sx,
                sy,
            ));
        }
    }
    (out, nw, nh)
}

/// Scale a row-major frame so its long edge is at most `long_edge`.
///
/// A zero or oversized long edge, and an empty frame, come back unchanged. The
/// output is sampled bilinearly with an edge clamp, so the aspect holds.
fn resample(
    pixels: Vec<[f32; 3]>,
    width: u32,
    height: u32,
    long_edge: u32,
) -> (Vec<[f32; 3]>, u32, u32) {
    if long_edge == 0 || long_edge >= width.max(height) || pixels.is_empty() {
        return (pixels, width, height);
    }
    let scale = long_edge as f32 / width.max(height) as f32;
    let nw = ((width as f32 * scale).round() as u32).max(1);
    let nh = ((height as f32 * scale).round() as u32).max(1);
    let mut out = Vec::with_capacity((nw * nh) as usize);
    for dy in 0..nh {
        for dx in 0..nw {
            let sx = (dx as f32 + 0.5) * width as f32 / nw as f32 - 0.5;
            let sy = (dy as f32 + 0.5) * height as f32 / nh as f32 - 0.5;
            out.push(sample_bilinear(
                &pixels,
                width as usize,
                height as usize,
                sx,
                sy,
            ));
        }
    }
    (out, nw, nh)
}

/// Sample a row-major frame at a fractional point with an edge clamp.
fn sample_bilinear(pixels: &[[f32; 3]], width: usize, height: usize, x: f32, y: f32) -> [f32; 3] {
    let max_x = (width - 1) as f32;
    let max_y = (height - 1) as f32;
    let x = x.clamp(0.0, max_x);
    let y = y.clamp(0.0, max_y);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let at = |px: usize, py: usize| pixels[py * width + px];
    let top = mix_rgb(at(x0, y0), at(x1, y0), fx);
    let bottom = mix_rgb(at(x0, y1), at(x1, y1), fx);
    mix_rgb(top, bottom, fy)
}

/// Blend two pixels by `t`.
fn mix_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// The develop knobs a TIFF or JPEG export shares.
struct DevelopKnobs {
    exposure: f32,
    contrast: f32,
    saturation: f32,
    monochrome: bool,
    profile: ProfileChoice,
    invert: bool,
    grain: f32,
    vignette: f32,
    sharpen: f32,
    sharpen_mask: f32,
    halation: f32,
    noise: f32,
    curve: f32,
    mix_red: f32,
    mix_green: f32,
    output_sharpen: f32,
    crop_left: f32,
    crop_top: f32,
    crop_right: f32,
    crop_bottom: f32,
    rotation: u32,
    flip: bool,
    straighten: f32,
    shadow_tint: f32,
    highlight_tint: f32,
    long_edge: u32,
    heals: Vec<HealSpot>,
}

/// The developed samples and the options that encode them.
struct Developed {
    pixels: Vec<[f32; 3]>,
    width: u32,
    height: u32,
    options: ExportOptions,
}

/// Develops an encoded image to samples at the export size.
fn develop_pixels(scan: Vec<u8>, knobs: DevelopKnobs) -> Result<Developed, DevelopError> {
    let decoded = decode_rgb(&scan).map_err(failed)?;
    let measurement = measure_scan(
        &decoded.pixels,
        decoded.width,
        decoded.height,
        &ScanSettings::default(),
    )
    .map_err(failed)?;
    let analysis = analysis(&measurement, None).map_err(failed)?;
    let params = Params {
        monochrome: knobs.monochrome && knobs.mix_red == 0.0 && knobs.mix_green == 0.0,
        ..Default::default()
    };
    let options = ExportOptions {
        encoding: Encoding::Linear,
        profile: knobs.profile.into(),
        neutral: None,
        exposure: knobs.exposure,
        contrast: knobs.contrast,
        saturation: knobs.saturation,
    };
    let converted = if knobs.invert {
        convert_scan(
            &decoded.pixels,
            &analysis,
            &params,
            options.encoding,
            options.neutral,
        )
    } else {
        decoded.pixels.clone()
    };
    let converted = add_grain(converted, decoded.width as usize, knobs.grain);
    let converted = add_vignette(
        converted,
        decoded.width as usize,
        decoded.height as usize,
        knobs.vignette,
    );
    let converted = add_sharpen(
        converted,
        decoded.width as usize,
        decoded.height as usize,
        knobs.sharpen,
        knobs.sharpen_mask,
    );
    let converted = add_halation(
        converted,
        decoded.width as usize,
        decoded.height as usize,
        knobs.halation,
    );
    let converted = add_noise_reduction(
        converted,
        decoded.width as usize,
        decoded.height as usize,
        knobs.noise,
    );
    let converted = add_curve(converted, knobs.curve);
    let converted = add_split_toning(converted, knobs.shadow_tint, knobs.highlight_tint);
    let converted = apply_mixer(converted, knobs.mix_red, knobs.mix_green);
    let (converted, width, height) = crop_pixels(
        converted,
        decoded.width,
        decoded.height,
        knobs.crop_left,
        knobs.crop_top,
        knobs.crop_right,
        knobs.crop_bottom,
    );
    let (converted, width, height) =
        rotate_flip(converted, width, height, knobs.rotation, knobs.flip);
    let (converted, width, height) = straighten_pixels(converted, width, height, knobs.straighten);
    let (converted, width, height) = resample(converted, width, height, knobs.long_edge);
    let converted = heal_samples(converted, width as usize, height as usize, &knobs.heals);
    let converted = add_sharpen(
        converted,
        width as usize,
        height as usize,
        knobs.output_sharpen,
        0.0,
    );
    Ok(Developed {
        pixels: converted,
        width,
        height,
        options,
    })
}

/// Inverts and develops an encoded image into a 16-bit TIFF with a profile.
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn develop_tiff(
    scan: Vec<u8>,
    exposure: f32,
    contrast: f32,
    saturation: f32,
    monochrome: bool,
    profile: ProfileChoice,
    invert: bool,
    grain: f32,
    vignette: f32,
    sharpen: f32,
    sharpen_mask: f32,
    halation: f32,
    noise: f32,
    curve: f32,
    mix_red: f32,
    mix_green: f32,
    output_sharpen: f32,
    crop_left: f32,
    crop_top: f32,
    crop_right: f32,
    crop_bottom: f32,
    rotation: u32,
    flip: bool,
    straighten: f32,
    shadow_tint: f32,
    highlight_tint: f32,
    long_edge: u32,
    heals: Vec<HealSpot>,
) -> Result<Vec<u8>, DevelopError> {
    let knobs = DevelopKnobs {
        exposure,
        contrast,
        saturation,
        monochrome,
        profile,
        invert,
        grain,
        vignette,
        sharpen,
        sharpen_mask,
        halation,
        noise,
        curve,
        mix_red,
        mix_green,
        output_sharpen,
        crop_left,
        crop_top,
        crop_right,
        crop_bottom,
        rotation,
        flip,
        straighten,
        shadow_tint,
        highlight_tint,
        long_edge,
        heals,
    };
    let developed = develop_pixels(scan, knobs)?;
    export_samples(
        &developed.pixels,
        developed.width,
        developed.height,
        developed.options,
    )
    .map_err(failed)
}

/// Inverts and develops an encoded image into an 8-bit JPEG with a profile.
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn develop_jpeg(
    scan: Vec<u8>,
    exposure: f32,
    contrast: f32,
    saturation: f32,
    monochrome: bool,
    profile: ProfileChoice,
    invert: bool,
    grain: f32,
    vignette: f32,
    sharpen: f32,
    sharpen_mask: f32,
    halation: f32,
    noise: f32,
    curve: f32,
    mix_red: f32,
    mix_green: f32,
    output_sharpen: f32,
    crop_left: f32,
    crop_top: f32,
    crop_right: f32,
    crop_bottom: f32,
    rotation: u32,
    flip: bool,
    straighten: f32,
    shadow_tint: f32,
    highlight_tint: f32,
    long_edge: u32,
    heals: Vec<HealSpot>,
    quality: u8,
) -> Result<Vec<u8>, DevelopError> {
    let knobs = DevelopKnobs {
        exposure,
        contrast,
        saturation,
        monochrome,
        profile,
        invert,
        grain,
        vignette,
        sharpen,
        sharpen_mask,
        halation,
        noise,
        curve,
        mix_red,
        mix_green,
        output_sharpen,
        crop_left,
        crop_top,
        crop_right,
        crop_bottom,
        rotation,
        flip,
        straighten,
        shadow_tint,
        highlight_tint,
        long_edge,
        heals,
    };
    let developed = develop_pixels(scan, knobs)?;
    jpeg_samples(
        &developed.pixels,
        developed.width,
        developed.height,
        developed.options,
        quality,
    )
    .map_err(failed)
}
