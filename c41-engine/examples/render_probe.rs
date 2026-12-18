//! Render a public synthetic probe TIFF/DNG through the Phase 4 global develop path.
//!
//! Settings are a small `key=value` file emitted by the public reference
//! tooling; it maps the matrix keys onto [`RenderSettings`] without adding a
//! serialization dependency to the engine. Example:
//!
//! ```text
//! tone.exposure=0.5
//! color.mixer.red.hue=50
//! curves.point.master=0:0,64:48,128:140,192:210,255:255
//! ```
//!
//! Curve points are given on the 0..255 matrix scale and converted to 0..1.

use c41_engine::color::NamedSpace;
use c41_engine::pipeline::render::{
    InputDomain, decode_tiff_to_working, encode_linear_tiff, encode_reference_linear_tiff,
    render_global_develop,
};
use c41_engine::pipeline::{
    apply_reference_black_and_white, apply_reference_color_grading, apply_reference_color_mixer,
    apply_reference_dng_profile, apply_reference_dng_profile_adjusted, apply_reference_effects,
    apply_reference_local_detail, apply_reference_noise_reduction, apply_reference_sharpening,
    apply_reference_smooth_tone_correction, apply_reference_tone_model,
    apply_reference_vibrance_saturation, apply_reference_white_balance,
};
use c41_engine::settings::{
    BitDepth, ColorSettings, CurvePoint, CurvesSettings, DitherMode, ProcessVersion,
    RenderSettings, ToneSettings,
};
use c41_engine::tiff::{TiffDecodeOptions, TiffEncodeOptions};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> &'static str {
    "usage: render_probe --input PROBE --output OUT.tiff [--settings FILE] \
     [--input-domain linear-srgb|encoded-srgb] \
     [--output-space ProPhotoRGB|sRGB|AdobeRGB] [--bit-depth 8|16] \
     [--dither none|ordered|error-diffusion] [--reference-prophoto] [--reference-dng]"
}

fn parse_f32(value: &str, key: &str) -> Result<f32, String> {
    value
        .trim()
        .parse::<f32>()
        .map_err(|_| format!("invalid number for {key}: {value:?}"))
}

fn parse_bool(value: &str, key: &str) -> Result<bool, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" => Ok(true),
        "0" | "false" | "no" => Ok(false),
        _ => Err(format!("invalid boolean for {key}: {value:?}")),
    }
}

fn parse_points(value: &str, key: &str) -> Result<Vec<CurvePoint>, String> {
    let mut points = Vec::new();
    for item in value.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let (input, output) = item
            .split_once(':')
            .ok_or_else(|| format!("invalid curve point for {key}: {item:?}"))?;
        let input = parse_f32(input, key)? / 255.0;
        let output = parse_f32(output, key)? / 255.0;
        points.push(CurvePoint { input, output });
    }
    Ok(points)
}

fn apply_setting(settings: &mut RenderSettings, key: &str, value: &str) -> Result<(), String> {
    match key {
        "process.version" => settings.process_version = ProcessVersion::parse(value),
        "tone.exposure" => settings.tone.exposure = parse_f32(value, key)?,
        "tone.contrast" => settings.tone.contrast = parse_f32(value, key)?,
        "tone.highlights" => settings.tone.highlights = parse_f32(value, key)?,
        "tone.shadows" => settings.tone.shadows = parse_f32(value, key)?,
        "tone.whites" => settings.tone.whites = parse_f32(value, key)?,
        "tone.blacks" => settings.tone.blacks = parse_f32(value, key)?,
        "tone.local_tone" => settings.tone.local_tone = parse_f32(value, key)?,
        "tone.auto_tone" => settings.tone.auto_tone = parse_bool(value, key)?,
        "white_balance.temperature" => settings.white_balance.temperature = parse_f32(value, key)?,
        "white_balance.tint" => settings.white_balance.tint = parse_f32(value, key)?,
        "curves.parametric.shadows" => settings.curves.parametric.shadows = parse_f32(value, key)?,
        "curves.parametric.darks" => settings.curves.parametric.darks = parse_f32(value, key)?,
        "curves.parametric.lights" => settings.curves.parametric.lights = parse_f32(value, key)?,
        "curves.parametric.highlights" => {
            settings.curves.parametric.highlights = parse_f32(value, key)?
        }
        "curves.point.master" => settings.curves.point.master = parse_points(value, key)?,
        "curves.point.red" => settings.curves.point.red = parse_points(value, key)?,
        "curves.point.green" => settings.curves.point.green = parse_points(value, key)?,
        "curves.point.blue" => settings.curves.point.blue = parse_points(value, key)?,
        "color.vibrance" => settings.color.vibrance = parse_f32(value, key)?,
        "color.saturation" => settings.color.saturation = parse_f32(value, key)?,
        "color.black_and_white.enabled" => {
            settings.color.black_and_white.enabled = parse_bool(value, key)?
        }
        key if key.starts_with("color.black_and_white.") => {
            let band = &key["color.black_and_white.".len()..];
            let value = parse_f32(value, key)?;
            let mixer = &mut settings.color.black_and_white;
            match band {
                "red" => mixer.red = value,
                "orange" => mixer.orange = value,
                "yellow" => mixer.yellow = value,
                "green" => mixer.green = value,
                "aqua" => mixer.aqua = value,
                "blue" => mixer.blue = value,
                "purple" => mixer.purple = value,
                "magenta" => mixer.magenta = value,
                _ => return Err(format!("unknown setting: {key}")),
            }
        }
        key if key.starts_with("color.mixer.") => {
            let rest = &key["color.mixer.".len()..];
            let (band, field) = rest
                .split_once('.')
                .ok_or_else(|| format!("unknown setting: {key}"))?;
            let value = parse_f32(value, key)?;
            let hsl = |current: &mut c41_engine::settings::HslBand| match field {
                "hue" => current.hue = value,
                "saturation" => current.saturation = value,
                "luminance" => current.luminance = value,
                _ => {}
            };
            let ok = matches!(field, "hue" | "saturation" | "luminance");
            if !ok {
                return Err(format!("unknown setting: {key}"));
            }
            match band {
                "red" => hsl(&mut settings.color.mixer.red),
                "orange" => hsl(&mut settings.color.mixer.orange),
                "yellow" => hsl(&mut settings.color.mixer.yellow),
                "green" => hsl(&mut settings.color.mixer.green),
                "aqua" => hsl(&mut settings.color.mixer.aqua),
                "blue" => hsl(&mut settings.color.mixer.blue),
                "purple" => hsl(&mut settings.color.mixer.purple),
                "magenta" => hsl(&mut settings.color.mixer.magenta),
                _ => return Err(format!("unknown setting: {key}")),
            }
        }
        "color.split_toning.shadow_hue" => {
            settings.color.split_toning.shadow_hue = parse_f32(value, key)?
        }
        "color.split_toning.shadow_saturation" => {
            settings.color.split_toning.shadow_saturation = parse_f32(value, key)?
        }
        "color.split_toning.highlight_hue" => {
            settings.color.split_toning.highlight_hue = parse_f32(value, key)?
        }
        "color.split_toning.highlight_saturation" => {
            settings.color.split_toning.highlight_saturation = parse_f32(value, key)?
        }
        "color.split_toning.balance" => {
            settings.color.split_toning.balance = parse_f32(value, key)?
        }
        "color.color_grading.blending" => {
            settings.color.color_grading.blending = parse_f32(value, key)?
        }
        "color.color_grading.balance" => {
            settings.color.color_grading.balance = parse_f32(value, key)?
        }
        key if key.starts_with("color.color_grading.") => {
            let rest = &key["color.color_grading.".len()..];
            let (wheel, field) = rest
                .split_once('.')
                .ok_or_else(|| format!("unknown setting: {key}"))?;
            let value = parse_f32(value, key)?;
            let slot = match wheel {
                "shadows" => &mut settings.color.color_grading.shadows,
                "midtones" => &mut settings.color.color_grading.midtones,
                "highlights" => &mut settings.color.color_grading.highlights,
                "global" => &mut settings.color.color_grading.global,
                _ => return Err(format!("unknown setting: {key}")),
            };
            match field {
                "hue" => slot.hue = value,
                "saturation" => slot.saturation = value,
                "luminance" => slot.luminance = value,
                _ => return Err(format!("unknown setting: {key}")),
            }
        }
        "detail.texture" => settings.detail.texture = parse_f32(value, key)?,
        "detail.clarity" => settings.detail.clarity = parse_f32(value, key)?,
        "detail.dehaze" => settings.detail.dehaze = parse_f32(value, key)?,
        "detail.sharpening.amount" => settings.detail.sharpening.amount = parse_f32(value, key)?,
        "detail.sharpening.radius" => settings.detail.sharpening.radius = parse_f32(value, key)?,
        "detail.sharpening.detail" => settings.detail.sharpening.detail = parse_f32(value, key)?,
        "detail.sharpening.masking" => settings.detail.sharpening.masking = parse_f32(value, key)?,
        "detail.sharpening.threshold" => {
            settings.detail.sharpening.threshold = parse_f32(value, key)?
        }
        "detail.noise_reduction.luminance" => {
            settings.detail.noise_reduction.luminance = parse_f32(value, key)?
        }
        "detail.noise_reduction.luminance_detail" => {
            settings.detail.noise_reduction.luminance_detail = parse_f32(value, key)?
        }
        "detail.noise_reduction.color" => {
            settings.detail.noise_reduction.color = parse_f32(value, key)?
        }
        "detail.noise_reduction.color_detail" => {
            settings.detail.noise_reduction.color_detail = parse_f32(value, key)?
        }
        "detail.defringe.purple_amount" => {
            settings.detail.defringe.purple_amount = parse_f32(value, key)?
        }
        "detail.defringe.purple_hue_low" => {
            settings.detail.defringe.purple_hue_low = parse_f32(value, key)?
        }
        "detail.defringe.purple_hue_high" => {
            settings.detail.defringe.purple_hue_high = parse_f32(value, key)?
        }
        "detail.defringe.green_amount" => {
            settings.detail.defringe.green_amount = parse_f32(value, key)?
        }
        "detail.defringe.green_hue_low" => {
            settings.detail.defringe.green_hue_low = parse_f32(value, key)?
        }
        "detail.defringe.green_hue_high" => {
            settings.detail.defringe.green_hue_high = parse_f32(value, key)?
        }
        "detail.defringe.red_cyan" => settings.detail.defringe.red_cyan = parse_f32(value, key)?,
        "detail.defringe.blue_yellow" => {
            settings.detail.defringe.blue_yellow = parse_f32(value, key)?
        }
        "detail.lens.distortion_amount" => {
            settings.detail.lens.distortion_amount = parse_f32(value, key)?
        }
        "detail.lens.vignette_amount" => {
            settings.detail.lens.vignette_amount = parse_f32(value, key)?
        }
        "detail.lens.vignette_midpoint" => {
            settings.detail.lens.vignette_midpoint = parse_f32(value, key)?
        }
        "detail.lens.chromatic_aberration_red_cyan" => {
            settings.detail.lens.chromatic_aberration_red_cyan = parse_f32(value, key)?
        }
        "detail.lens.chromatic_aberration_blue_yellow" => {
            settings.detail.lens.chromatic_aberration_blue_yellow = parse_f32(value, key)?
        }
        "effects.grain.enabled" => settings.effects.grain.enabled = parse_bool(value, key)?,
        "effects.grain.amount" => settings.effects.grain.amount = parse_f32(value, key)?,
        "effects.grain.size" => settings.effects.grain.size = parse_f32(value, key)?,
        "effects.grain.roughness" => settings.effects.grain.roughness = parse_f32(value, key)?,
        "effects.vignette.amount" => settings.effects.vignette.amount = parse_f32(value, key)?,
        "effects.vignette.midpoint" => settings.effects.vignette.midpoint = parse_f32(value, key)?,
        "effects.vignette.roundness" => {
            settings.effects.vignette.roundness = parse_f32(value, key)?
        }
        "effects.vignette.feather" => settings.effects.vignette.feather = parse_f32(value, key)?,
        "effects.vignette.highlights" => {
            settings.effects.vignette.highlights = parse_f32(value, key)?
        }
        "effects.glow.glow" => settings.effects.glow.glow = parse_f32(value, key)?,
        "effects.glow.bloom" => settings.effects.glow.bloom = parse_f32(value, key)?,
        "effects.glow.halation" => settings.effects.glow.halation = parse_f32(value, key)?,
        _ => return Err(format!("unknown setting: {key}")),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut settings_path: Option<PathBuf> = None;
    let mut output_space = "ProPhotoRGB".to_string();
    let mut input_domain = "linear-srgb".to_string();
    let mut bit_depth = BitDepth::Sixteen;
    let mut dither = DitherMode::None;
    let mut reference_prophoto = false;
    let mut reference_dng_requested = false;
    let mut i = 0;
    while i < args.len() {
        let key = &args[i];
        let next = args.get(i + 1).cloned();
        match key.as_str() {
            "--input" => input = next.map(PathBuf::from),
            "--output" => output = next.map(PathBuf::from),
            "--settings" => settings_path = next.map(PathBuf::from),
            "--output-space" => output_space = next.unwrap_or_default(),
            "--input-domain" => input_domain = next.unwrap_or_default(),
            "--bit-depth" => {
                bit_depth = match next.as_deref() {
                    Some("8") => BitDepth::Eight,
                    Some("16") => BitDepth::Sixteen,
                    _ => {
                        eprintln!("{}", usage());
                        return ExitCode::from(2);
                    }
                }
            }
            "--dither" => {
                dither = match next.as_deref() {
                    Some("none") => DitherMode::None,
                    Some("ordered") => DitherMode::Ordered,
                    Some("error-diffusion") => DitherMode::ErrorDiffusion,
                    _ => {
                        eprintln!("{}", usage());
                        return ExitCode::from(2);
                    }
                }
            }
            "--reference-prophoto" => {
                reference_prophoto = true;
                i += 1;
                continue;
            }
            "--reference-dng" => {
                reference_dng_requested = true;
                i += 1;
                continue;
            }
            "--help" | "-h" => {
                println!("{}", usage());
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("unknown argument: {key}\n{}", usage());
                return ExitCode::from(2);
            }
        }
        i += if key.starts_with("--") { 2 } else { 1 };
    }
    let (Some(input), Some(output)) = (input, output) else {
        eprintln!("{}", usage());
        return ExitCode::from(2);
    };
    let mut settings = RenderSettings::default();
    if let Some(path) = settings_path {
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("settings: {error}");
                return ExitCode::from(2);
            }
        };
        for (line_index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                eprintln!("settings line {}: expected key=value", line_index + 1);
                return ExitCode::from(2);
            };
            if let Err(error) = apply_setting(&mut settings, key.trim(), value.trim()) {
                eprintln!("settings line {}: {error}", line_index + 1);
                return ExitCode::from(2);
            }
        }
    }
    let input_domain_value = match input_domain.trim().to_ascii_lowercase().as_str() {
        "linear-srgb" | "linear-srgb-d65" => InputDomain::LinearSrgbD65,
        "encoded-srgb" | "srgb" => InputDomain::Encoded(NamedSpace::Srgb),
        "encoded-adobe-rgb" | "adobergb" => InputDomain::Encoded(NamedSpace::AdobeRgb),
        "encoded-prophoto-rgb" | "prophotorgb" => InputDomain::Encoded(NamedSpace::ProPhoto),
        other => {
            eprintln!("unsupported input domain: {other}");
            return ExitCode::from(2);
        }
    };
    let space = match output_space
        .trim()
        .to_ascii_lowercase()
        .replace(['-', '_', ' '], "")
        .as_str()
    {
        "prophotorgb" | "prophoto" => NamedSpace::ProPhoto,
        "srgb" | "srgbiec6196621" => NamedSpace::Srgb,
        "adobergb" | "adobergb1998" => NamedSpace::AdobeRgb,
        other => {
            eprintln!("unsupported output space: {other}");
            return ExitCode::from(2);
        }
    };
    let result = (|| -> Result<(), String> {
        let bytes = fs::read(&input).map_err(|error| format!("input: {error}"))?;
        let mut image =
            decode_tiff_to_working(&bytes, &TiffDecodeOptions::default(), &input_domain_value)
                .map_err(|error| format!("decode: {error}"))?;
        let reference_dng = (reference_dng_requested || reference_prophoto)
            && input_domain_value == InputDomain::LinearSrgbD65;
        let has_reference_adjustments = settings.tone != ToneSettings::default()
            || settings.curves != CurvesSettings::default()
            || settings.white_balance.temperature != 0.0
            || settings.white_balance.tint != 0.0
            || settings.color != ColorSettings::default();
        if reference_dng {
            apply_reference_noise_reduction(&mut image, &settings.detail.noise_reduction);
            if has_reference_adjustments {
                apply_reference_dng_profile_adjusted(&mut image);
            } else {
                apply_reference_dng_profile(&mut image);
            }
        }
        let mut engine_settings = settings.clone();
        if reference_dng {
            if settings.color.vibrance != 0.0 || settings.color.saturation != 0.0 {
                engine_settings.color.vibrance = 0.0;
                engine_settings.color.saturation = 0.0;
            }
            if settings.white_balance.temperature != 0.0 || settings.white_balance.tint != 0.0 {
                engine_settings.white_balance.temperature = 0.0;
                engine_settings.white_balance.tint = 0.0;
            }
            if settings.color.black_and_white.enabled {
                engine_settings.color.black_and_white.enabled = false;
            }
            engine_settings.color.color_grading = Default::default();
            engine_settings.color.split_toning = Default::default();
            engine_settings.color.mixer = Default::default();
            engine_settings.tone = ToneSettings::default();
            engine_settings.curves = CurvesSettings::default();
            apply_reference_tone_model(&mut image, &settings.tone, &settings.curves);
        }
        let mut rendered = render_global_develop(&image, &engine_settings)
            .map_err(|error| format!("render: {error}"))?;
        if reference_dng {
            apply_reference_white_balance(
                &mut rendered.image,
                settings.white_balance.temperature,
                settings.white_balance.tint,
            );
            apply_reference_vibrance_saturation(
                &mut rendered.image,
                settings.color.vibrance,
                settings.color.saturation,
            );
            apply_reference_color_grading(&mut rendered.image, &settings.color.color_grading);
            apply_reference_color_mixer(&mut rendered.image, &settings.color.mixer);
            apply_reference_black_and_white(&mut rendered.image, &settings.color.black_and_white);
            apply_reference_local_detail(&mut rendered.image, &settings.detail);
            apply_reference_sharpening(&mut rendered.image, &settings.detail.sharpening);
            if !has_reference_adjustments {
                apply_reference_smooth_tone_correction(&mut rendered.image);
            }
            apply_reference_effects(&mut rendered.image, &settings.effects);
        }
        let output_bytes = if reference_prophoto && space == NamedSpace::ProPhoto {
            encode_reference_linear_tiff(
                &rendered.image,
                bit_depth,
                dither,
                true,
                &TiffEncodeOptions::default(),
            )
        } else {
            encode_linear_tiff(
                &rendered.image,
                space,
                bit_depth,
                dither,
                true,
                &TiffEncodeOptions::default(),
            )
        }
        .map_err(|error| format!("encode: {error}"))?;
        fs::write(&output, output_bytes).map_err(|error| format!("output: {error}"))?;
        println!(
            "{} -> {} ({}x{}, {} stages)",
            input.display(),
            output.display(),
            rendered.image.width,
            rendered.image.height,
            rendered.trace.len()
        );
        Ok(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("render_probe: {error}");
            ExitCode::from(2)
        }
    }
}
