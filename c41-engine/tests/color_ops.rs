use c41_engine::color::NamedSpace;
use c41_engine::color_ops::{
    ColorOpsError, apply_color_operations, apply_color_operations_pixel, apply_lut,
    apply_lut_table, apply_mixers, apply_mixers_pixel, apply_white_balance, color_grading_pixel,
    point_color_pixel, split_toning_pixel, validate_lut_table, vibrance_saturation_pixel,
    white_balance_pixel,
};
use c41_engine::frame::{LinearImage, Metadata};
use c41_engine::settings::{
    BlackAndWhiteMixer, ColorGrading, ColorMixer, ColorSettings, HslBand, HueSatLum, LutSettings,
    LutTable, PointColorAdjustment, SplitToning, WhiteBalanceSettings,
};
use std::collections::BTreeMap;

fn image(width: u32, height: u32, pixels: Vec<[f32; 3]>, metadata: Metadata) -> LinearImage {
    LinearImage::new(width, height, pixels, metadata).unwrap()
}

fn metadata() -> Metadata {
    let mut extra = BTreeMap::new();
    extra.insert("Make".to_string(), b"Fixture".to_vec());
    Metadata {
        icc_profile: Some(vec![1, 2, 3, 4]),
        exif: Some(vec![5, 6]),
        xmp: Some(b"<x:xmpmeta/>".to_vec()),
        orientation: 6,
        extra,
    }
}

fn spread(pixel: [f32; 3]) -> f32 {
    let max = pixel[0].max(pixel[1]).max(pixel[2]);
    let min = pixel[0].min(pixel[1]).min(pixel[2]);
    max - min
}

fn srgb_working(encoded: [f32; 3]) -> [f32; 3] {
    NamedSpace::Srgb.encoded_to_working(encoded)
}

fn hsv_encoded(hue_degrees: f32, saturation: f32, value: f32) -> [f32; 3] {
    let hue = hue_degrees.rem_euclid(360.0) / 60.0;
    let chroma = value * saturation;
    let x = chroma * (1.0 - (hue % 2.0 - 1.0).abs());
    let (r, g, b) = match hue as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = value - chroma;
    [r + m, g + m, b + m]
}

fn identity_lut(size: u32) -> LutTable {
    let denominator = (size - 1) as f32;
    let mut entries = Vec::with_capacity((size * size * size) as usize);
    for blue in 0..size {
        for green in 0..size {
            for red in 0..size {
                entries.push([
                    red as f32 / denominator,
                    green as f32 / denominator,
                    blue as f32 / denominator,
                ]);
            }
        }
    }
    LutTable { size, entries }
}

fn assert_close(actual: [f32; 3], expected: [f32; 3], tolerance: f32) {
    for channel in 0..3 {
        assert!(
            (actual[channel] - expected[channel]).abs() <= tolerance,
            "channel {channel}: actual {:?} expected {:?} tolerance {tolerance}",
            actual,
            expected
        );
    }
}

#[test]
fn white_balance_neutral_is_exact_and_preserves_metadata() {
    let pixels = vec![[0.4, 0.4, 0.4], [1.0, 1.0, 1.0], [2.5, -0.1, 3.0]];
    let meta = metadata();
    let input = image(3, 1, pixels.clone(), meta.clone());
    let settings = WhiteBalanceSettings::default();
    let output = apply_white_balance(&input, &settings).unwrap();
    assert_eq!(output.pixels, pixels);
    assert_eq!(output.width, 3);
    assert_eq!(output.height, 1);
    assert_eq!(output.metadata, meta);
    for pixel in pixels {
        assert_eq!(white_balance_pixel(pixel, &settings), pixel);
    }
}

#[test]
fn white_balance_temperature_warms_and_cools() {
    let gray = [0.5, 0.5, 0.5];
    let warm = white_balance_pixel(
        gray,
        &WhiteBalanceSettings {
            temperature: 60.0,
            tint: 0.0,
        },
    );
    assert!(warm[0] > warm[2]);
    assert!(warm[0] > gray[0]);
    assert!(warm[2] < gray[2]);

    let cool = white_balance_pixel(
        gray,
        &WhiteBalanceSettings {
            temperature: -60.0,
            tint: 0.0,
        },
    );
    assert!(cool[2] > cool[0]);
    assert!(cool[2] > gray[2]);
    assert!(cool[0] < gray[0]);

    let mut previous = 0.0f32;
    for temperature in [-100.0, -30.0, 0.0, 30.0, 100.0] {
        let output = white_balance_pixel(
            gray,
            &WhiteBalanceSettings {
                temperature,
                tint: 0.0,
            },
        );
        let ratio = output[0] / output[2];
        assert!(ratio > previous, "temperature {temperature} ratio {ratio}");
        previous = ratio;
    }
}

#[test]
fn white_balance_tint_shifts_green_and_magenta() {
    let gray = [0.5, 0.5, 0.5];
    let magenta = white_balance_pixel(
        gray,
        &WhiteBalanceSettings {
            temperature: 0.0,
            tint: 60.0,
        },
    );
    assert!(magenta[0] > magenta[1]);
    assert!(magenta[2] > magenta[1]);

    let green = white_balance_pixel(
        gray,
        &WhiteBalanceSettings {
            temperature: 0.0,
            tint: -60.0,
        },
    );
    assert!(green[1] > green[0]);
    assert!(green[1] > green[2]);
}

#[test]
fn white_balance_inverse_roundtrips_and_keeps_hdr_finite() {
    let original = [0.2, 0.5, 0.9];
    let forward = white_balance_pixel(
        original,
        &WhiteBalanceSettings {
            temperature: 42.0,
            tint: -27.0,
        },
    );
    let back = white_balance_pixel(
        forward,
        &WhiteBalanceSettings {
            temperature: -42.0,
            tint: 27.0,
        },
    );
    assert_close(back, original, 1e-4);

    let settings = WhiteBalanceSettings {
        temperature: 100.0,
        tint: 100.0,
    };
    let hdr = white_balance_pixel([8.0, -0.5, 12.0], &settings);
    assert!(hdr.iter().all(|value| value.is_finite()));
    assert!(hdr[0].abs() > 1.0 || hdr[2].abs() > 1.0);

    let extreme = white_balance_pixel([f32::MAX, f32::MIN, f32::NAN], &settings);
    assert!(extreme.iter().all(|value| value.is_finite()));

    let empty = LinearImage {
        width: 0,
        height: 0,
        pixels: Vec::new(),
        metadata: Metadata::default(),
    };
    assert_eq!(
        apply_white_balance(&empty, &WhiteBalanceSettings::default()).unwrap_err(),
        ColorOpsError::EmptyImage
    );
}

#[test]
fn vibrance_boosts_low_saturation_more_than_high() {
    let low = [0.5, 0.42, 0.35];
    let high = [0.7, 0.12, 0.05];
    let low_after = vibrance_saturation_pixel(low, 80.0, 0.0);
    let high_after = vibrance_saturation_pixel(high, 80.0, 0.0);
    let low_relative = spread(low_after) / spread(low);
    let high_relative = spread(high_after) / spread(high);
    assert!(low_relative > 1.05, "low gain {low_relative}");
    assert!(
        low_relative > high_relative + 0.05,
        "low {low_relative} high {high_relative}"
    );
    assert!(high_relative >= 0.99, "high gain {high_relative}");

    let saturation_up = vibrance_saturation_pixel(low, 0.0, 50.0);
    assert!(spread(saturation_up) > spread(low));

    let desaturated = vibrance_saturation_pixel(high, 0.0, -100.0);
    assert!(spread(desaturated) < 1e-4, "not neutral: {desaturated:?}");

    let gray = [0.3, 0.3, 0.3];
    for (vibrance, saturation) in [
        (80.0, 0.0),
        (-80.0, 0.0),
        (0.0, 60.0),
        (0.0, -60.0),
        (60.0, 40.0),
    ] {
        assert_eq!(vibrance_saturation_pixel(gray, vibrance, saturation), gray);
    }
}

#[test]
fn mixer_identity_preserves_pixels_and_metadata() {
    let pixels = vec![srgb_working([1.0, 0.0, 0.0]), srgb_working([0.1, 0.7, 0.3])];
    let meta = metadata();
    let input = image(2, 1, pixels.clone(), meta.clone());
    let output = apply_mixers(
        &input,
        &ColorMixer::default(),
        &BlackAndWhiteMixer::default(),
    )
    .unwrap();
    assert_eq!(output.pixels, pixels);
    assert_eq!(output.metadata, meta);

    let empty = LinearImage {
        width: 0,
        height: 0,
        pixels: Vec::new(),
        metadata: Metadata::default(),
    };
    assert_eq!(
        apply_mixers(
            &empty,
            &ColorMixer::default(),
            &BlackAndWhiteMixer::default()
        )
        .unwrap_err(),
        ColorOpsError::EmptyImage
    );
}

#[test]
fn mixer_band_isolation_and_adjustments() {
    let red = srgb_working([1.0, 0.0, 0.0]);
    let green = srgb_working([0.0, 1.0, 0.0]);
    let blue = srgb_working([0.0, 0.0, 1.0]);
    let bw = BlackAndWhiteMixer::default();

    let mut desaturate_red = ColorMixer::default();
    desaturate_red.red.saturation = -100.0;
    let red_after = apply_mixers_pixel(red, &desaturate_red, &bw);
    assert!(spread(red_after) < 1e-4, "red not neutral: {red_after:?}");
    assert_eq!(apply_mixers_pixel(green, &desaturate_red, &bw), green);
    assert_eq!(apply_mixers_pixel(blue, &desaturate_red, &bw), blue);

    let mut brighten_red = ColorMixer::default();
    brighten_red.red.luminance = 100.0;
    let red_bright = apply_mixers_pixel(red, &brighten_red, &bw);
    let sum_before = red[0] + red[1] + red[2];
    let sum_after = red_bright[0] + red_bright[1] + red_bright[2];
    assert!(sum_after > sum_before * 1.2, "{sum_before} -> {sum_after}");
    assert_eq!(apply_mixers_pixel(green, &brighten_red, &bw), green);

    let mut shift_red_hue = ColorMixer::default();
    shift_red_hue.red.hue = 100.0;
    let red_shifted = apply_mixers_pixel(red, &shift_red_hue, &bw);
    assert_ne!(red_shifted, red);
    assert!(
        red_shifted[1] > red[1],
        "green did not rise: {red_shifted:?}"
    );
    assert_eq!(apply_mixers_pixel(blue, &shift_red_hue, &bw), blue);
}

fn strong_mixer() -> ColorMixer {
    ColorMixer {
        red: HslBand {
            hue: 85.0,
            saturation: 70.0,
            luminance: -35.0,
        },
        orange: HslBand {
            hue: -70.0,
            saturation: -55.0,
            luminance: 50.0,
        },
        yellow: HslBand {
            hue: 60.0,
            saturation: 80.0,
            luminance: -20.0,
        },
        green: HslBand {
            hue: -90.0,
            saturation: 65.0,
            luminance: 40.0,
        },
        aqua: HslBand {
            hue: 75.0,
            saturation: -70.0,
            luminance: 30.0,
        },
        blue: HslBand {
            hue: -80.0,
            saturation: 85.0,
            luminance: -55.0,
        },
        purple: HslBand {
            hue: 65.0,
            saturation: 60.0,
            luminance: 45.0,
        },
        magenta: HslBand {
            hue: -75.0,
            saturation: -60.0,
            luminance: -40.0,
        },
    }
}

fn hue_ramp(count: usize) -> Vec<[f32; 3]> {
    (0..count)
        .map(|index| {
            let hue = 360.0 * index as f32 / count as f32;
            srgb_working(hsv_encoded(hue, 0.85, 0.8))
        })
        .collect()
}

#[test]
fn mixer_dense_hue_ramp_is_smooth_and_deterministic() {
    let ramp = hue_ramp(1440);
    let mixer = strong_mixer();
    let bw = BlackAndWhiteMixer::default();
    let first: Vec<[f32; 3]> = ramp
        .iter()
        .map(|&pixel| apply_mixers_pixel(pixel, &mixer, &bw))
        .collect();
    let second: Vec<[f32; 3]> = ramp
        .iter()
        .map(|&pixel| apply_mixers_pixel(pixel, &mixer, &bw))
        .collect();
    assert_eq!(first, second);
    for pixel in &first {
        assert!(pixel.iter().all(|value| value.is_finite()));
    }

    let count = first.len();
    let mut max_step = 0.0f32;
    for index in 0..count {
        let next = (index + 1) % count;
        let delta = spread([
            first[next][0] - first[index][0],
            first[next][1] - first[index][1],
            first[next][2] - first[index][2],
        ]);
        max_step = max_step.max(delta);
    }
    assert!(max_step < 0.05, "max adjacent step {max_step}");

    let wrap_delta = spread([
        first[0][0] - first[count - 1][0],
        first[0][1] - first[count - 1][1],
        first[0][2] - first[count - 1][2],
    ]);
    assert!(wrap_delta < 0.01, "wrap step {wrap_delta}");
}

#[test]
fn black_and_white_mixer_equal_channels_and_band_weights() {
    let red = srgb_working([1.0, 0.0, 0.0]);
    let blue = srgb_working([0.0, 0.0, 1.0]);
    let mixer = ColorMixer::default();

    let disabled = BlackAndWhiteMixer::default();
    assert_eq!(apply_mixers_pixel(red, &mixer, &disabled), red);

    let enabled_zero = BlackAndWhiteMixer {
        enabled: true,
        ..BlackAndWhiteMixer::default()
    };
    let gray = apply_mixers_pixel(red, &mixer, &enabled_zero);
    assert_eq!(gray[0], gray[1]);
    assert_eq!(gray[1], gray[2]);
    assert!(gray[0] > 0.0);

    let red_boost = BlackAndWhiteMixer {
        enabled: true,
        red: 100.0,
        ..BlackAndWhiteMixer::default()
    };
    let blue_boost = BlackAndWhiteMixer {
        enabled: true,
        blue: 100.0,
        ..BlackAndWhiteMixer::default()
    };
    let red_with_red = apply_mixers_pixel(red, &mixer, &red_boost);
    let red_with_blue = apply_mixers_pixel(red, &mixer, &blue_boost);
    assert_eq!(red_with_red[0], red_with_red[2]);
    assert!(red_with_red[0] > red_with_blue[0] * 1.2);

    let blue_with_red = apply_mixers_pixel(blue, &mixer, &red_boost);
    let blue_with_blue = apply_mixers_pixel(blue, &mixer, &blue_boost);
    assert_eq!(blue_with_blue[0], blue_with_blue[2]);
    assert!(blue_with_blue[0] > blue_with_red[0] * 1.2);

    let meta = metadata();
    let input = image(2, 1, vec![red, blue], meta.clone());
    let output = apply_mixers(&input, &mixer, &red_boost).unwrap();
    assert_eq!(output.metadata, meta);
    assert_eq!(output.pixels[0][0], output.pixels[0][1]);
    assert_eq!(output.pixels[1][0], output.pixels[1][2]);
}

#[test]
fn black_and_white_dense_hue_ramp_is_smooth_and_deterministic() {
    let ramp = hue_ramp(720);
    let mut bw = BlackAndWhiteMixer {
        enabled: true,
        ..BlackAndWhiteMixer::default()
    };
    bw.red = 90.0;
    bw.orange = -60.0;
    bw.yellow = 45.0;
    bw.green = -80.0;
    bw.aqua = 70.0;
    bw.blue = -55.0;
    bw.purple = 60.0;
    bw.magenta = -75.0;
    let mixer = ColorMixer::default();
    let first: Vec<f32> = ramp
        .iter()
        .map(|&pixel| apply_mixers_pixel(pixel, &mixer, &bw)[0])
        .collect();
    let second: Vec<f32> = ramp
        .iter()
        .map(|&pixel| apply_mixers_pixel(pixel, &mixer, &bw)[0])
        .collect();
    assert_eq!(first, second);
    let count = first.len();
    let mut max_step = 0.0f32;
    for index in 0..count {
        let next = (index + 1) % count;
        max_step = max_step.max((first[next] - first[index]).abs());
    }
    assert!(max_step < 0.04, "max grayscale step {max_step}");
}

#[test]
fn point_color_targets_sampled_range_smoothly() {
    let red = srgb_working([1.0, 0.0, 0.0]);
    let orange = srgb_working([1.0, 0.5, 0.0]);
    let green = srgb_working([0.0, 1.0, 0.0]);
    let blue = srgb_working([0.0, 0.0, 1.0]);

    let mut adjustment = PointColorAdjustment {
        enabled: true,
        sample: red,
        hue_shift: 40.0,
        saturation_shift: -35.0,
        luminance_shift: 20.0,
        hue_range: 35.0,
        saturation_range: 90.0,
        luminance_range: 90.0,
    };
    let red_after = apply_color_operations_pixel(
        red,
        &ColorSettings {
            point_color: vec![adjustment.clone()],
            ..ColorSettings::default()
        },
    )
    .unwrap();
    let orange_after = apply_color_operations_pixel(
        orange,
        &ColorSettings {
            point_color: vec![adjustment.clone()],
            ..ColorSettings::default()
        },
    )
    .unwrap();
    assert_ne!(red_after, red);
    assert_ne!(orange_after, orange);
    assert_eq!(
        apply_color_operations_pixel(
            green,
            &ColorSettings {
                point_color: vec![adjustment.clone()],
                ..ColorSettings::default()
            },
        )
        .unwrap(),
        green
    );
    assert_eq!(
        apply_color_operations_pixel(
            blue,
            &ColorSettings {
                point_color: vec![adjustment.clone()],
                ..ColorSettings::default()
            },
        )
        .unwrap(),
        blue
    );

    adjustment.hue_shift = 0.0;
    adjustment.luminance_shift = 0.0;
    adjustment.saturation_shift = -100.0;
    adjustment.hue_range = 100.0;
    adjustment.saturation_range = 100.0;
    adjustment.luminance_range = 100.0;
    let neutral = point_color_pixel(red, &[adjustment.clone()]);
    assert!(spread(neutral) < 1e-4, "target not neutral: {neutral:?}");

    let disabled = PointColorAdjustment {
        enabled: false,
        ..adjustment
    };
    assert_eq!(point_color_pixel(red, &[disabled]), red);

    let ramp = hue_ramp(720);
    let first: Vec<[f32; 3]> = ramp
        .iter()
        .map(|&pixel| point_color_pixel(pixel, &[adjustment.clone()]))
        .collect();
    let second: Vec<[f32; 3]> = ramp
        .iter()
        .map(|&pixel| point_color_pixel(pixel, &[adjustment.clone()]))
        .collect();
    assert_eq!(first, second);
    let count = first.len();
    let mut max_step = 0.0f32;
    for index in 0..count {
        let next = (index + 1) % count;
        let delta = spread([
            first[next][0] - first[index][0],
            first[next][1] - first[index][1],
            first[next][2] - first[index][2],
        ]);
        max_step = max_step.max(delta);
    }
    assert!(max_step < 0.06, "point color max step {max_step}");
}

#[test]
fn color_grading_identity_and_shadow_highlight_separation() {
    let pixel = [0.25, 0.5, 0.8];
    assert_eq!(color_grading_pixel(pixel, &ColorGrading::default()), pixel);

    let grading = ColorGrading {
        shadows: HueSatLum {
            hue: 240.0,
            saturation: 100.0,
            luminance: 0.0,
        },
        highlights: HueSatLum {
            hue: 40.0,
            saturation: 100.0,
            luminance: 0.0,
        },
        ..ColorGrading::default()
    };
    let shadow = color_grading_pixel([0.01, 0.01, 0.01], &grading);
    let highlight = color_grading_pixel([0.8, 0.8, 0.8], &grading);
    let midtone = color_grading_pixel([0.12, 0.12, 0.12], &grading);
    assert!(shadow[2] > shadow[0], "shadow not cool: {shadow:?}");
    assert!(
        highlight[0] > highlight[2],
        "highlight not warm: {highlight:?}"
    );
    assert_eq!(midtone, [0.12, 0.12, 0.12]);

    let mut brighten_shadows = ColorGrading::default();
    brighten_shadows.shadows.luminance = 100.0;
    let bright = color_grading_pixel([0.01, 0.01, 0.01], &brighten_shadows);
    assert!(bright[0] > 0.01);
    assert_eq!(bright[0], bright[1]);
    assert_eq!(bright[1], bright[2]);

    let ramp: Vec<[f32; 3]> = (0..=1024)
        .map(|index| {
            let lightness = index as f32 / 1024.0;
            let linear = lightness * lightness * lightness;
            [linear, linear, linear]
        })
        .collect();
    let graded: Vec<[f32; 3]> = ramp
        .iter()
        .map(|&value| color_grading_pixel(value, &grading))
        .collect();
    let mut max_step = 0.0f32;
    for pair in graded.windows(2) {
        let delta = spread([
            pair[1][0] - pair[0][0],
            pair[1][1] - pair[0][1],
            pair[1][2] - pair[0][2],
        ]);
        max_step = max_step.max(delta);
    }
    assert!(max_step < 0.01, "grading mask step {max_step}");
}

#[test]
fn color_grading_balance_shifts_masks() {
    let mid_linear = 0.5f32 * 0.5 * 0.5; // Oklab L ~= 0.5 for neutral gray
    let mut grading = ColorGrading {
        shadows: HueSatLum {
            hue: 240.0,
            saturation: 100.0,
            luminance: 0.0,
        },
        highlights: HueSatLum {
            hue: 40.0,
            saturation: 100.0,
            luminance: 0.0,
        },
        ..ColorGrading::default()
    };
    grading.balance = -100.0;
    let shadow_balance = color_grading_pixel([mid_linear; 3], &grading);
    assert!(shadow_balance[2] > shadow_balance[0]);
    grading.balance = 100.0;
    let highlight_balance = color_grading_pixel([mid_linear; 3], &grading);
    assert!(highlight_balance[0] > highlight_balance[2]);
}

#[test]
fn split_toning_identity_separation_and_balance() {
    let pixel = [0.2, 0.4, 0.7];
    assert_eq!(split_toning_pixel(pixel, &SplitToning::default()), pixel);

    let split = SplitToning {
        shadow_hue: 240.0,
        shadow_saturation: 70.0,
        highlight_hue: 40.0,
        highlight_saturation: 70.0,
        balance: 0.0,
    };
    let shadow = split_toning_pixel([0.01, 0.01, 0.01], &split);
    let highlight = split_toning_pixel([0.8, 0.8, 0.8], &split);
    assert!(shadow[2] > shadow[0], "shadow not cool: {shadow:?}");
    assert!(
        highlight[0] > highlight[2],
        "highlight not warm: {highlight:?}"
    );

    let mid_linear = 0.5f32 * 0.5 * 0.5;
    let shadow_balance = SplitToning {
        balance: -100.0,
        ..split
    };
    let highlight_balance = SplitToning {
        balance: 100.0,
        ..split
    };
    let shadow_mid = split_toning_pixel([mid_linear; 3], &shadow_balance);
    let highlight_mid = split_toning_pixel([mid_linear; 3], &highlight_balance);
    assert!(shadow_mid[2] > shadow_mid[0]);
    assert!(highlight_mid[0] > highlight_mid[2]);

    let meta = metadata();
    let input = image(1, 1, vec![pixel], meta.clone());
    let output = apply_color_operations(
        &input,
        &ColorSettings {
            split_toning: split,
            ..ColorSettings::default()
        },
    )
    .unwrap();
    assert_eq!(output.metadata, meta);
    assert_ne!(output.pixels[0], pixel);
}

#[test]
fn lut_identity_offset_trilinear_and_strength() {
    for size in [2u32, 17u32] {
        let settings = LutSettings {
            enabled: true,
            strength: 100.0,
            table: Some(identity_lut(size)),
        };
        let pixel = [0.2, 0.5, 0.8];
        let out = apply_lut(pixel, &settings).unwrap();
        assert_close(out, pixel, 1e-5);
    }

    let offset_table = LutTable {
        size: 2,
        entries: vec![
            [0.25, 0.25, 0.25],
            [0.75, 0.25, 0.25],
            [0.25, 0.75, 0.25],
            [0.75, 0.75, 0.25],
            [0.25, 0.25, 0.75],
            [0.75, 0.25, 0.75],
            [0.25, 0.75, 0.75],
            [0.75, 0.75, 0.75],
        ],
    };
    let settings = LutSettings {
        enabled: true,
        strength: 100.0,
        table: Some(offset_table.clone()),
    };
    assert_close(
        apply_lut([0.0, 0.0, 0.0], &settings).unwrap(),
        [0.25, 0.25, 0.25],
        1e-6,
    );
    assert_close(
        apply_lut([1.0, 1.0, 1.0], &settings).unwrap(),
        [0.75, 0.75, 0.75],
        1e-6,
    );
    assert_close(
        apply_lut([0.25, 0.75, 0.5], &settings).unwrap(),
        [0.375, 0.625, 0.5],
        1e-6,
    );

    let mut product_entries = Vec::with_capacity(8);
    for blue in 0..2 {
        for green in 0..2 {
            for red in 0..2 {
                let r = red as f32;
                let g = green as f32;
                let b = blue as f32;
                product_entries.push([r * g, g * b, b * r]);
            }
        }
    }
    let product_table = LutTable {
        size: 2,
        entries: product_entries,
    };
    let point = [0.25, 0.5, 0.75];
    let expected = [0.25 * 0.5, 0.5 * 0.75, 0.75 * 0.25];
    let first = apply_lut_table(point, &product_table, 100.0).unwrap();
    let second = apply_lut_table(point, &product_table, 100.0).unwrap();
    assert_eq!(first, second);
    assert_close(first, expected, 1e-6);

    let half = apply_lut_table(point, &product_table, 50.0).unwrap();
    let blended = [
        point[0] + (expected[0] - point[0]) * 0.5,
        point[1] + (expected[1] - point[1]) * 0.5,
        point[2] + (expected[2] - point[2]) * 0.5,
    ];
    assert_close(half, blended, 1e-6);
    assert_close(
        apply_lut_table(point, &product_table, 0.0).unwrap(),
        point,
        1e-6,
    );

    let clamped = apply_lut([-1.0, 2.0, 0.5], &settings).unwrap();
    assert_close(clamped, [0.25, 0.75, 0.5], 1e-6);
    let identity_settings = LutSettings {
        enabled: true,
        strength: 100.0,
        table: Some(identity_lut(2)),
    };
    assert_close(
        apply_lut([-1.0, 2.0, 0.5], &identity_settings).unwrap(),
        [0.0, 1.0, 0.5],
        1e-6,
    );

    let disabled = LutSettings {
        enabled: false,
        strength: 100.0,
        table: None,
    };
    assert_eq!(apply_lut(point, &disabled).unwrap(), point);
    assert_eq!(
        apply_color_operations_pixel(point, &ColorSettings::default()).unwrap(),
        point
    );
}

#[test]
fn lut_invalid_tables_and_metadata_preservation() {
    assert_eq!(
        apply_lut(
            [0.5, 0.5, 0.5],
            &LutSettings {
                enabled: true,
                strength: 100.0,
                table: None,
            }
        )
        .unwrap_err(),
        ColorOpsError::InvalidLut
    );
    assert_eq!(
        apply_lut_table(
            [0.5, 0.5, 0.5],
            &LutTable {
                size: 1,
                entries: vec![[0.0, 0.0, 0.0]],
            },
            100.0,
        )
        .unwrap_err(),
        ColorOpsError::InvalidLut
    );
    assert_eq!(
        apply_lut_table(
            [0.5, 0.5, 0.5],
            &LutTable {
                size: 3,
                entries: vec![[0.0, 0.0, 0.0]; 26],
            },
            100.0,
        )
        .unwrap_err(),
        ColorOpsError::InvalidLut
    );
    let mut nan_table = identity_lut(2);
    nan_table.entries[1][0] = f32::NAN;
    assert_eq!(
        apply_lut_table([0.5, 0.5, 0.5], &nan_table, 100.0).unwrap_err(),
        ColorOpsError::InvalidLut
    );
    let mut out_of_range = identity_lut(2);
    out_of_range.entries[0][0] = 1.5;
    assert_eq!(
        validate_lut_table(&out_of_range).unwrap_err(),
        ColorOpsError::InvalidLut
    );
    assert!(validate_lut_table(&identity_lut(3)).is_ok());

    let meta = metadata();
    let input = image(1, 1, vec![[0.2, 0.5, 0.8]], meta.clone());
    let color = ColorSettings {
        lut: LutSettings {
            enabled: true,
            strength: 100.0,
            table: Some(identity_lut(5)),
        },
        ..ColorSettings::default()
    };
    let output = apply_color_operations(&input, &color).unwrap();
    assert_eq!(output.metadata, meta);
    assert_close(output.pixels[0], [0.2, 0.5, 0.8], 1e-5);

    let invalid_color = ColorSettings {
        lut: LutSettings {
            enabled: true,
            strength: 100.0,
            table: Some(LutTable {
                size: 2,
                entries: vec![[0.0, 0.0, 0.0]],
            }),
        },
        ..ColorSettings::default()
    };
    assert_eq!(
        apply_color_operations(&input, &invalid_color).unwrap_err(),
        ColorOpsError::InvalidLut
    );
}

#[test]
fn color_operations_defaults_order_and_extreme_inputs() {
    let pixels = vec![[0.1, 0.2, 0.3], [1.5, -0.2, 0.8]];
    let meta = metadata();
    let input = image(2, 1, pixels.clone(), meta.clone());
    let output = apply_color_operations(&input, &ColorSettings::default()).unwrap();
    assert_eq!(output.pixels, pixels);
    assert_eq!(output.metadata, meta);

    // Mixers are separate from apply_color_operations.
    let mut color = ColorSettings::default();
    color.mixer.red.saturation = -100.0;
    color.black_and_white.enabled = true;
    let output = apply_color_operations(&input, &color).unwrap();
    assert_eq!(output.pixels, pixels);

    let mut combined = ColorSettings {
        vibrance: 80.0,
        saturation: 40.0,
        color_grading: ColorGrading {
            shadows: HueSatLum {
                hue: 200.0,
                saturation: 60.0,
                luminance: 10.0,
            },
            highlights: HueSatLum {
                hue: 60.0,
                saturation: 50.0,
                luminance: -5.0,
            },
            ..ColorGrading::default()
        },
        split_toning: SplitToning {
            shadow_hue: 240.0,
            shadow_saturation: 40.0,
            highlight_hue: 40.0,
            highlight_saturation: 30.0,
            balance: 0.0,
        },
        lut: LutSettings {
            enabled: true,
            strength: 50.0,
            table: Some(identity_lut(3)),
        },
        ..ColorSettings::default()
    };
    combined.point_color.push(PointColorAdjustment {
        enabled: true,
        sample: srgb_working([1.0, 0.0, 0.0]),
        hue_shift: 30.0,
        saturation_shift: 20.0,
        luminance_shift: -10.0,
        hue_range: 60.0,
        saturation_range: 60.0,
        luminance_range: 60.0,
    });
    let extreme_pixels = vec![
        [f32::NAN, -0.5, 2.0],
        [5.0, -2.0, 0.0],
        [f32::MAX, f32::MIN, -1e30],
    ];
    let extreme_input = image(3, 1, extreme_pixels, metadata());
    let extreme_output = apply_color_operations(&extreme_input, &combined).unwrap();
    assert_eq!(extreme_output.metadata, extreme_input.metadata);
    for pixel in &extreme_output.pixels {
        assert!(pixel.iter().all(|value| value.is_finite()), "{pixel:?}");
    }

    let mixers_output = apply_mixers(
        &extreme_input,
        &ColorMixer::default(),
        &BlackAndWhiteMixer::default(),
    )
    .unwrap();
    for pixel in &mixers_output.pixels {
        assert!(pixel.iter().all(|value| value.is_finite()), "{pixel:?}");
    }

    let empty = LinearImage {
        width: 0,
        height: 0,
        pixels: Vec::new(),
        metadata: Metadata::default(),
    };
    assert_eq!(
        apply_color_operations(&empty, &ColorSettings::default()).unwrap_err(),
        ColorOpsError::EmptyImage
    );

    let error = ColorOpsError::InvalidLut;
    assert!(!error.to_string().is_empty());
    let dynamic: &dyn std::error::Error = &error;
    assert!(!dynamic.to_string().is_empty());
    assert_ne!(ColorOpsError::EmptyImage, ColorOpsError::InvalidLut);
}
