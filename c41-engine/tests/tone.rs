use c41_engine::frame::{LinearImage, Metadata};
use c41_engine::pipeline::{ClippingData, Histogram};
use c41_engine::settings::{
    CurvePoint, CurvesSettings, LevelChannel, LevelsSettings, ParametricCurve, PointCurves,
    ToneSettings,
};
use c41_engine::tone::{
    ToneError, ToneProcessor, apply_base_tone_tile, apply_curves_stage, apply_exposure_pixel,
    apply_level_channel_encoded, apply_levels_encoded, apply_levels_pixel, apply_parametric_curves,
    apply_parametric_curves_encoded, apply_point_curves, apply_point_curves_encoded,
    apply_tone_stage, compute_auto_tone, decode_display, encode_display, evaluate_parametric_curve,
    evaluate_point_curve, exposure_gain,
};

fn image(width: u32, height: u32, pixels: Vec<[f32; 3]>) -> LinearImage {
    LinearImage::new(width, height, pixels, Metadata::default()).unwrap()
}

fn gray_image(values: &[f32]) -> LinearImage {
    image(
        values.len() as u32,
        1,
        values.iter().map(|value| [*value; 3]).collect(),
    )
}

fn ramp(start: f32, end: f32, count: usize) -> Vec<f32> {
    (0..count)
        .map(|index| {
            if count <= 1 {
                start
            } else {
                start + (end - start) * index as f32 / (count - 1) as f32
            }
        })
        .collect()
}

fn encoded_gray_ramp(count: usize) -> Vec<f32> {
    (0..count)
        .map(|index| decode_display(index as f32 / (count - 1) as f32))
        .collect()
}

fn assert_close(actual: f32, expected: f32, tolerance: f32, context: &str) {
    let difference = (actual - expected).abs();
    assert!(
        actual.is_finite() && difference <= tolerance,
        "{context}: actual {actual}, expected {expected}, difference {difference}"
    );
}

fn assert_pixel_close(actual: [f32; 3], expected: [f32; 3], tolerance: f32, context: &str) {
    for channel in 0..3 {
        assert_close(
            actual[channel],
            expected[channel],
            tolerance,
            &format!("{context} channel {channel}"),
        );
    }
}

fn assert_finite_pixel(pixel: [f32; 3], context: &str) {
    assert!(
        pixel.iter().all(|value| value.is_finite()),
        "{context}: non-finite pixel {pixel:?}"
    );
}

fn assert_finite_image(image: &LinearImage, context: &str) {
    for (index, pixel) in image.pixels.iter().enumerate() {
        assert!(
            pixel.iter().all(|value| value.is_finite()),
            "{context}: non-finite pixel {index}: {pixel:?}"
        );
    }
}

fn max_difference(left: &LinearImage, right: &LinearImage) -> f32 {
    left.pixels
        .iter()
        .zip(&right.pixels)
        .flat_map(|(a, b)| (0..3).map(move |channel| (a[channel] - b[channel]).abs()))
        .fold(0.0f32, f32::max)
}

fn mean_luma(image: &LinearImage) -> f64 {
    if image.pixels.is_empty() {
        return 0.0;
    }
    let sum: f64 = image
        .pixels
        .iter()
        .map(|pixel| 0.2126 * pixel[0] as f64 + 0.7152 * pixel[1] as f64 + 0.0722 * pixel[2] as f64)
        .sum();
    sum / image.pixels.len() as f64
}

fn point(input: f32, output: f32) -> CurvePoint {
    CurvePoint { input, output }
}

#[test]
fn exposure_helpers_scale_linear_light() {
    assert_eq!(exposure_gain(0.0), 1.0);
    assert_close(exposure_gain(1.0), 2.0, 1.0e-6, "one stop");
    assert_close(exposure_gain(-2.0), 0.25, 1.0e-6, "negative stops");

    let pixel = [-0.25, 0.5, 2.0];
    assert_pixel_close(
        apply_exposure_pixel(pixel, 1.0),
        [-0.5, 1.0, 4.0],
        1.0e-6,
        "exposure pixel",
    );

    let tile = apply_base_tone_tile(&[pixel, [0.0, 0.0, 0.0]], -1.0);
    assert_eq!(tile.len(), 2);
    assert_pixel_close(tile[0], [-0.125, 0.25, 1.0], 1.0e-6, "exposure tile");
    assert_pixel_close(tile[1], [0.0, 0.0, 0.0], 1.0e-6, "tile black");
    assert!(apply_base_tone_tile(&[], 1.0).is_empty());
}

#[test]
fn default_stage_is_identity_and_preserves_metadata() {
    let metadata = Metadata {
        icc_profile: Some(vec![1, 2, 3]),
        exif: Some(vec![4, 5, 6]),
        xmp: Some(b"xmp".to_vec()),
        orientation: 6,
        extra: [("tag".to_string(), vec![7, 8])].into_iter().collect(),
    };
    let pixels = vec![
        [-0.25, 0.1, 0.4],
        [0.0, 0.0, 0.0],
        [0.18, 0.18, 0.18],
        [1.0, 1.0, 1.0],
        [2.5, 0.5, -0.1],
    ];
    let input = LinearImage::new(5, 1, pixels, metadata).unwrap();

    let toned =
        apply_tone_stage(&input, &ToneSettings::default(), &CurvesSettings::default()).unwrap();
    assert_eq!(toned, input);
    assert_eq!(toned.metadata, input.metadata);

    let curved = apply_curves_stage(&input, &CurvesSettings::default());
    assert_eq!(curved, input);
    assert_eq!(curved.metadata, input.metadata);

    let processor =
        ToneProcessor::new(&input, &ToneSettings::default(), &CurvesSettings::default()).unwrap();
    for (x, pixel) in input.pixels.iter().enumerate() {
        assert_eq!(processor.apply_pixel(x as u32, 0, *pixel), Some(*pixel));
    }
    assert_eq!(processor.apply_pixel(5, 0, [0.0; 3]), None);
}

#[test]
fn empty_images_are_handled_safely() {
    let empty = LinearImage {
        width: 0,
        height: 0,
        pixels: Vec::new(),
        metadata: Metadata::default(),
    };
    assert_eq!(
        apply_tone_stage(&empty, &ToneSettings::default(), &CurvesSettings::default()),
        Err(ToneError::EmptyImage)
    );
    assert_eq!(
        apply_curves_stage(&empty, &CurvesSettings::default()),
        empty
    );
    assert_eq!(
        ToneProcessor::new(&empty, &ToneSettings::default(), &CurvesSettings::default()).err(),
        Some(ToneError::EmptyImage)
    );
    assert_eq!(compute_auto_tone(&empty), ToneSettings::default());
}

#[test]
fn contrast_is_image_adaptive_and_preserves_pivot() {
    let tone = ToneSettings {
        contrast: 80.0,
        ..ToneSettings::default()
    };

    let flat = gray_image(&[0.25; 8]);
    let flat_out = apply_tone_stage(&flat, &tone, &CurvesSettings::default()).unwrap();
    assert_eq!(flat_out.pixels, flat.pixels);

    let narrow_values: Vec<f32> = ramp(0.0, 1.0, 32)
        .into_iter()
        .map(|t| decode_display(0.24 + 0.02 * t))
        .collect();
    let wide_values = ramp(0.02, 0.9, 32);
    let narrow = gray_image(&narrow_values);
    let wide = gray_image(&wide_values);
    let narrow_out = apply_tone_stage(&narrow, &tone, &CurvesSettings::default()).unwrap();
    let wide_out = apply_tone_stage(&wide, &tone, &CurvesSettings::default()).unwrap();
    let narrow_change = max_difference(&narrow, &narrow_out);
    let wide_change = max_difference(&wide, &wide_out);
    assert!(narrow_change > 0.0, "contrast should affect narrow image");
    assert!(
        wide_change > narrow_change,
        "wide image contrast {wide_change} should exceed narrow {narrow_change}"
    );

    let pivot_linear = decode_display(0.5);
    let mut pivot_values = wide_values;
    pivot_values.push(pivot_linear);
    pivot_values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pivot_image = gray_image(&pivot_values);
    let pivot_out = apply_tone_stage(&pivot_image, &tone, &CurvesSettings::default()).unwrap();
    let mut previous = -1.0f32;
    let mut checked_pivot = false;
    for (before, after) in pivot_image.pixels.iter().zip(&pivot_out.pixels) {
        let encoded_after = encode_display(after[0]);
        assert!(
            encoded_after + 1.0e-4 >= previous,
            "contrast luminance must be monotone: {previous} -> {encoded_after}"
        );
        previous = encoded_after;
        if (encode_display(before[0]) - 0.5).abs() < 1.0e-5 {
            assert_close(after[0], before[0], 1.0e-5, "contrast pivot brightness");
            checked_pivot = true;
        }
    }
    assert!(checked_pivot, "pivot sample should be present");

    let colored = image(2, 1, vec![[0.02, 0.02, 0.02], [0.16, 0.32, 0.48]]);
    let colored_out = apply_tone_stage(&colored, &tone, &CurvesSettings::default()).unwrap();
    let mixed = colored_out.pixel(1, 0).unwrap();
    assert!(mixed[0] > 0.0);
    assert_close(mixed[1] / mixed[0], 2.0, 1.0e-4, "red-green ratio");
    assert_close(mixed[2] / mixed[0], 3.0, 1.0e-4, "red-blue ratio");
}

#[test]
fn highlights_and_shadows_are_smooth_bounded_and_flat() {
    let ramp_image = gray_image(&encoded_gray_ramp(65));
    let configs = [
        (80.0, 0.0),
        (-80.0, 0.0),
        (0.0, 80.0),
        (0.0, -80.0),
        (100.0, 100.0),
        (-100.0, -100.0),
        (100.0, -100.0),
        (-100.0, 100.0),
    ];
    for (highlights, shadows) in configs {
        let tone = ToneSettings {
            highlights,
            shadows,
            ..ToneSettings::default()
        };
        let out = apply_tone_stage(&ramp_image, &tone, &CurvesSettings::default()).unwrap();
        assert_finite_image(&out, "highlights/shadows ramp");
        let mut previous = -1.0f32;
        for pixel in &out.pixels {
            let encoded = encode_display(pixel[0]);
            assert!(
                encoded + 1.0e-4 >= previous,
                "luminance must be monotone for {highlights}, {shadows}"
            );
            assert!(
                (-1.0e-4..=1.0 + 1.0e-4).contains(&pixel[0]),
                "highlights/shadows must stay bounded: {}",
                pixel[0]
            );
            previous = encoded;
        }
    }

    let dark = gray_image(&[decode_display(0.2), decode_display(0.8)]);
    let recovery = ToneSettings {
        highlights: -80.0,
        ..ToneSettings::default()
    };
    let recovered = apply_tone_stage(&dark, &recovery, &CurvesSettings::default()).unwrap();
    assert_close(
        recovered.pixels[0][0],
        dark.pixels[0][0],
        1.0e-6,
        "shadows untouched by highlight recovery",
    );
    assert!(recovered.pixels[1][0] < dark.pixels[1][0]);

    let lift_highlights = ToneSettings {
        highlights: 80.0,
        ..ToneSettings::default()
    };
    let lifted_highlights =
        apply_tone_stage(&dark, &lift_highlights, &CurvesSettings::default()).unwrap();
    assert_close(
        lifted_highlights.pixels[0][0],
        dark.pixels[0][0],
        1.0e-6,
        "dark untouched by highlight lift",
    );
    assert!(lifted_highlights.pixels[1][0] > dark.pixels[1][0]);
    assert!(lifted_highlights.pixels[1][0] <= 1.0);

    let shadow_sample = gray_image(&[decode_display(0.25), decode_display(0.7)]);
    let lift_shadows = ToneSettings {
        shadows: 80.0,
        ..ToneSettings::default()
    };
    let lifted_shadows =
        apply_tone_stage(&shadow_sample, &lift_shadows, &CurvesSettings::default()).unwrap();
    assert!(lifted_shadows.pixels[0][0] > shadow_sample.pixels[0][0]);
    assert_close(
        lifted_shadows.pixels[1][0],
        shadow_sample.pixels[1][0],
        1.0e-6,
        "midtone untouched by shadow lift",
    );

    let deepen_shadows = ToneSettings {
        shadows: -80.0,
        ..ToneSettings::default()
    };
    let deepened =
        apply_tone_stage(&shadow_sample, &deepen_shadows, &CurvesSettings::default()).unwrap();
    assert!(deepened.pixels[0][0] < shadow_sample.pixels[0][0]);

    let flat = image(4, 4, vec![[decode_display(0.6); 3]; 16]);
    let flat_tone = ToneSettings {
        highlights: 80.0,
        shadows: -60.0,
        ..ToneSettings::default()
    };
    let flat_out = apply_tone_stage(&flat, &flat_tone, &CurvesSettings::default()).unwrap();
    let first = flat_out.pixels[0];
    for pixel in &flat_out.pixels {
        assert_pixel_close(*pixel, first, 1.0e-6, "flat image stays flat");
    }
}

#[test]
fn whites_and_blacks_are_monotonic_endpoints() {
    let ramp_image = gray_image(&encoded_gray_ramp(65));
    let configs = [
        (80.0, 0.0),
        (-80.0, 0.0),
        (0.0, 80.0),
        (0.0, -80.0),
        (100.0, 100.0),
        (-100.0, -100.0),
        (100.0, -100.0),
        (-100.0, 100.0),
    ];
    for (whites, blacks) in configs {
        let tone = ToneSettings {
            whites,
            blacks,
            ..ToneSettings::default()
        };
        let out = apply_tone_stage(&ramp_image, &tone, &CurvesSettings::default()).unwrap();
        assert_finite_image(&out, "whites/blacks ramp");
        let mut previous = -1.0f32;
        for pixel in &out.pixels {
            let encoded = encode_display(pixel[0]);
            assert!(
                encoded + 1.0e-4 >= previous,
                "whites/blacks luminance must be monotone"
            );
            assert!(pixel[0] >= -1.0e-4, "whites/blacks must not go negative");
            previous = encoded;
        }
    }

    let white = gray_image(&[decode_display(0.9), 1.0, 0.0]);
    let raise_whites = ToneSettings {
        whites: 80.0,
        ..ToneSettings::default()
    };
    let raised = apply_tone_stage(&white, &raise_whites, &CurvesSettings::default()).unwrap();
    assert!(raised.pixels[0][0] > white.pixels[0][0]);
    assert_close(raised.pixels[2][0], 0.0, 1.0e-6, "white lift anchors black");

    let lower_whites = ToneSettings {
        whites: -80.0,
        ..ToneSettings::default()
    };
    let lowered = apply_tone_stage(&white, &lower_whites, &CurvesSettings::default()).unwrap();
    assert!(lowered.pixels[1][0] < white.pixels[1][0]);
    assert!(lowered.pixels[0][0] < white.pixels[0][0]);

    let dark = gray_image(&[0.0, decode_display(0.2), 1.0]);
    let lift_blacks = ToneSettings {
        blacks: 80.0,
        ..ToneSettings::default()
    };
    let lifted = apply_tone_stage(&dark, &lift_blacks, &CurvesSettings::default()).unwrap();
    assert!(lifted.pixels[0][0] > 0.0);
    assert_close(lifted.pixels[2][0], 1.0, 1.0e-5, "black lift anchors white");

    let deepen_blacks = ToneSettings {
        blacks: -80.0,
        ..ToneSettings::default()
    };
    let deepened = apply_tone_stage(&dark, &deepen_blacks, &CurvesSettings::default()).unwrap();
    assert_close(deepened.pixels[0][0], 0.0, 1.0e-6, "black stays black");
    assert!(deepened.pixels[1][0] < dark.pixels[1][0]);
    assert_close(
        deepened.pixels[2][0],
        1.0,
        1.0e-5,
        "black deepen anchors white",
    );
}

#[test]
fn local_tone_changes_local_contrast_and_preserves_flat_images() {
    let flat = image(8, 8, vec![[0.2, 0.2, 0.2]; 64]);
    let mut tone = ToneSettings {
        local_tone: 100.0,
        ..ToneSettings::default()
    };
    let flat_out = apply_tone_stage(&flat, &tone, &CurvesSettings::default()).unwrap();
    assert_eq!(flat_out.pixels, flat.pixels);

    let dark = [0.15, 0.3, 0.15];
    let bright = [0.35, 0.7, 0.35];
    let mut pixels = vec![[0.0; 3]; 16 * 8];
    for y in 0..8 {
        for x in 0..16 {
            pixels[y * 16 + x] = if x < 8 { dark } else { bright };
        }
    }
    let step = image(16, 8, pixels);
    let out = apply_tone_stage(&step, &tone, &CurvesSettings::default()).unwrap();
    assert_finite_image(&out, "local tone step");

    let interior_index = 4 * 16 + 3;
    let dark_edge_index = 4 * 16 + 7;
    let bright_edge_index = 4 * 16 + 8;
    assert_pixel_close(
        out.pixels[interior_index],
        step.pixels[interior_index],
        1.0e-5,
        "flat interior untouched by local tone",
    );
    assert!(
        out.pixels[dark_edge_index][0] < step.pixels[dark_edge_index][0],
        "positive local tone should deepen the dark side near the edge"
    );
    assert!(
        out.pixels[bright_edge_index][0] > step.pixels[bright_edge_index][0],
        "positive local tone should lift the bright side near the edge"
    );
    assert_close(
        out.pixels[dark_edge_index][1] / out.pixels[dark_edge_index][0],
        2.0,
        1.0e-3,
        "local tone color ratio dark",
    );
    assert_close(
        out.pixels[bright_edge_index][1] / out.pixels[bright_edge_index][0],
        2.0,
        1.0e-3,
        "local tone color ratio bright",
    );

    tone.local_tone = -100.0;
    let reduced = apply_tone_stage(&step, &tone, &CurvesSettings::default()).unwrap();
    assert_finite_image(&reduced, "negative local tone step");
    assert!(reduced.pixels[dark_edge_index][0] > step.pixels[dark_edge_index][0]);
    assert!(reduced.pixels[bright_edge_index][0] < step.pixels[bright_edge_index][0]);
}

#[test]
fn levels_master_channel_gamma_and_endpoints() {
    let identity = LevelsSettings::default();
    let identity_pixel = [-0.2, 0.4, 1.5];
    assert_eq!(
        apply_levels_pixel(identity_pixel, &identity),
        identity_pixel
    );
    assert_eq!(
        apply_levels_encoded(identity_pixel, &identity),
        identity_pixel
    );

    let master = LevelChannel {
        input_black: 0.2,
        input_white: 0.8,
        gamma: 1.0,
        output_black: 0.1,
        output_white: 0.9,
    };
    let levels = LevelsSettings {
        master: master.clone(),
        ..LevelsSettings::default()
    };
    let at_black = decode_display(0.2);
    let at_white = decode_display(0.8);
    let below = decode_display(0.05);
    let above = decode_display(0.95);
    assert_close(
        apply_levels_pixel([below; 3], &levels)[0],
        decode_display(0.1),
        1.0e-4,
        "below input black maps to output black",
    );
    assert_close(
        apply_levels_pixel([at_black; 3], &levels)[0],
        decode_display(0.1),
        1.0e-4,
        "input black maps to output black",
    );
    assert_close(
        apply_levels_pixel([at_white; 3], &levels)[0],
        decode_display(0.9),
        1.0e-4,
        "input white maps to output white",
    );
    assert_close(
        apply_levels_pixel([above; 3], &levels)[0],
        decode_display(0.9),
        1.0e-4,
        "above input white maps to output white",
    );
    let mid = decode_display(0.5);
    assert_close(
        apply_levels_pixel([mid; 3], &levels)[0],
        decode_display(0.5),
        2.0e-4,
        "master midpoint",
    );

    let mid_encoded_pixel = decode_display(0.25);
    let lighten = LevelsSettings {
        master: LevelChannel {
            gamma: 2.0,
            ..LevelChannel::default()
        },
        ..LevelsSettings::default()
    };
    let darken = LevelsSettings {
        master: LevelChannel {
            gamma: 0.5,
            ..LevelChannel::default()
        },
        ..LevelsSettings::default()
    };
    let lightened = apply_levels_pixel([mid_encoded_pixel; 3], &lighten)[0];
    let darkened = apply_levels_pixel([mid_encoded_pixel; 3], &darken)[0];
    assert_close(
        encode_display(lightened),
        0.5,
        1.0e-4,
        "gamma above one lightens",
    );
    assert_close(
        encode_display(darkened),
        0.0625,
        1.0e-4,
        "gamma below one darkens",
    );
    assert!(lightened > mid_encoded_pixel);
    assert!(darkened < mid_encoded_pixel);

    let red_only = LevelsSettings {
        red: LevelChannel {
            gamma: 2.0,
            ..LevelChannel::default()
        },
        ..LevelsSettings::default()
    };
    let colored = [
        decode_display(0.25),
        decode_display(0.35),
        decode_display(0.45),
    ];
    let red_out = apply_levels_pixel(colored, &red_only);
    assert_close(encode_display(red_out[0]), 0.5, 1.0e-4, "red channel gamma");
    assert_eq!(red_out[1], colored[1]);
    assert_eq!(red_out[2], colored[2]);

    let combined = LevelsSettings {
        master: LevelChannel {
            gamma: 2.0,
            ..LevelChannel::default()
        },
        red: LevelChannel {
            gamma: 2.0,
            ..LevelChannel::default()
        },
        ..LevelsSettings::default()
    };
    let combined_out = apply_levels_pixel(colored, &combined);
    assert_close(
        encode_display(combined_out[0]),
        0.5f32.sqrt(),
        1.5e-4,
        "master then red",
    );
    assert_close(
        encode_display(combined_out[1]),
        0.35f32.sqrt(),
        1.5e-4,
        "master green",
    );
    assert_close(
        encode_display(combined_out[2]),
        0.45f32.sqrt(),
        1.5e-4,
        "master blue",
    );

    assert_close(
        apply_level_channel_encoded(0.5, &master),
        0.5,
        1.0e-5,
        "encoded channel helper",
    );
}

#[test]
fn parametric_curve_is_identity_bounded_and_monotone() {
    let default = ParametricCurve::default();
    let pixel = [-0.2, 0.5, 1.7];
    assert_eq!(apply_parametric_curves(pixel, &default), pixel);
    assert_close(
        evaluate_parametric_curve(&default, 0.37),
        0.37,
        1.0e-6,
        "parametric identity",
    );

    let all_up = ParametricCurve {
        shadows: 100.0,
        darks: 100.0,
        lights: 100.0,
        highlights: 100.0,
    };
    let all_down = ParametricCurve {
        shadows: -100.0,
        darks: -100.0,
        lights: -100.0,
        highlights: -100.0,
    };
    let alternating = ParametricCurve {
        shadows: 100.0,
        darks: -100.0,
        lights: 100.0,
        highlights: -100.0,
    };
    for curve in [&all_up, &all_down, &alternating] {
        assert_close(
            evaluate_parametric_curve(curve, 0.0),
            0.0,
            1.0e-6,
            "parametric endpoint zero",
        );
        assert_close(
            evaluate_parametric_curve(curve, 1.0),
            1.0,
            1.0e-6,
            "parametric endpoint one",
        );
        let mut previous = -1.0f32;
        for step in 0..=100 {
            let x = step as f32 / 100.0;
            let y = evaluate_parametric_curve(curve, x);
            assert!(y.is_finite() && (0.0..=1.0).contains(&y));
            assert!(
                y + 1.0e-5 >= previous,
                "parametric curve must be monotone at {x}: {previous} -> {y}"
            );
            previous = y;
        }
    }

    let shadows_up = ParametricCurve {
        shadows: 80.0,
        ..ParametricCurve::default()
    };
    let shadows_down = ParametricCurve {
        shadows: -80.0,
        ..ParametricCurve::default()
    };
    let lights_up = ParametricCurve {
        lights: 80.0,
        ..ParametricCurve::default()
    };
    assert!(evaluate_parametric_curve(&shadows_up, 0.2) > 0.2);
    assert!(evaluate_parametric_curve(&shadows_down, 0.2) < 0.2);
    assert!(evaluate_parametric_curve(&lights_up, 0.6) > 0.6);

    let clamped = apply_parametric_curves([-0.5, 0.5, 3.0], &all_up);
    assert_finite_pixel(clamped, "parametric clamped pixel");
    assert!(clamped.iter().all(|value| (0.0..=1.0).contains(value)));
    let encoded_pixel = apply_parametric_curves_encoded([0.2, 0.5, 0.9], &shadows_up);
    assert_finite_pixel(encoded_pixel, "parametric encoded pixel");
    assert!(encoded_pixel[0] > 0.2);
}

#[test]
fn point_curves_identity_interpolation_and_channels() {
    let empty: Vec<CurvePoint> = Vec::new();
    assert_close(
        evaluate_point_curve(&empty, 0.37),
        0.37,
        1.0e-6,
        "empty curve identity",
    );
    assert_close(
        evaluate_point_curve(&empty, 1.5),
        1.0,
        1.0e-6,
        "empty curve clamps high",
    );

    let linear = vec![point(0.0, 0.0), point(1.0, 1.0)];
    for x in [0.0f32, 0.1, 0.5, 0.9, 1.0] {
        assert_close(
            evaluate_point_curve(&linear, x),
            x,
            1.0e-6,
            "linear identity points",
        );
    }
    let identity_points = vec![point(0.0, 0.0), point(0.5, 0.5), point(1.0, 1.0)];
    assert_close(
        evaluate_point_curve(&identity_points, 0.37),
        0.37,
        1.0e-6,
        "identity points",
    );

    let custom = vec![
        point(0.0, 0.0),
        point(0.25, 0.1),
        point(0.75, 0.9),
        point(1.0, 1.0),
    ];
    assert_close(
        evaluate_point_curve(&custom, 0.0),
        0.0,
        1.0e-6,
        "custom endpoint zero",
    );
    assert_close(
        evaluate_point_curve(&custom, 1.0),
        1.0,
        1.0e-6,
        "custom endpoint one",
    );
    let mut previous = -1.0f32;
    for step in 0..=100 {
        let x = step as f32 / 100.0;
        let y = evaluate_point_curve(&custom, x);
        assert!(y.is_finite() && (0.0..=1.0).contains(&y));
        assert!(
            y + 1.0e-5 >= previous,
            "point curve must be monotone at {x}: {previous} -> {y}"
        );
        previous = y;
    }
    let single = vec![point(0.5, 0.3)];
    assert_close(
        evaluate_point_curve(&single, 0.2),
        0.3,
        1.0e-6,
        "single point constant",
    );

    let default_curves = PointCurves::default();
    let pixel = [-0.25, 0.4, 2.0];
    assert_eq!(apply_point_curves(pixel, &default_curves), pixel);

    let curves = PointCurves {
        master: vec![point(0.0, 0.0), point(0.5, 0.7), point(1.0, 1.0)],
        red: vec![point(0.0, 0.0), point(0.5, 0.25), point(1.0, 1.0)],
        ..PointCurves::default()
    };
    let encoded = apply_point_curves_encoded([0.5, 0.5, 0.5], &curves);
    assert_close(encoded[1], 0.7, 1.0e-5, "master green curve");
    assert_close(encoded[2], 0.7, 1.0e-5, "master blue curve");
    assert!(
        encoded[0] < encoded[1],
        "red channel curve should apply after master"
    );
    assert!((0.0..=1.0).contains(&encoded[0]));

    let linear_pixel = [decode_display(0.5); 3];
    let linear_out = apply_point_curves(linear_pixel, &curves);
    assert_close(
        encode_display(linear_out[1]),
        0.7,
        1.0e-4,
        "linear master curve",
    );
    assert!(linear_out[0] < linear_out[1]);

    let extreme = apply_point_curves([-1.0, 2.0, decode_display(0.5)], &curves);
    assert_finite_pixel(extreme, "point curve clamped pixel");
    assert!(extreme.iter().all(|value| (0.0..=1.0).contains(value)));
}

#[test]
fn auto_tone_is_deterministic_and_handles_balanced_and_exposed_images() {
    let empty = LinearImage {
        width: 0,
        height: 0,
        pixels: Vec::new(),
        metadata: Metadata::default(),
    };
    assert_eq!(compute_auto_tone(&empty), ToneSettings::default());

    for mid in [0.1f32, 0.18, 0.5] {
        let uniform = image(4, 4, vec![[mid; 3]; 16]);
        assert_eq!(
            compute_auto_tone(&uniform),
            ToneSettings::default(),
            "uniform mid-gray {mid} should not move"
        );
    }
    let balanced = gray_image(&ramp(0.0, 1.0, 64));
    assert_eq!(
        compute_auto_tone(&balanced),
        ToneSettings::default(),
        "balanced ramp should not move"
    );

    let dark = gray_image(&ramp(0.0, 0.12, 64));
    let dark_auto = compute_auto_tone(&dark);
    assert!(dark_auto.exposure > 0.0);
    assert!(dark_auto.exposure <= 5.0);
    assert_eq!(dark_auto, compute_auto_tone(&dark));
    assert!(!dark_auto.auto_tone);
    assert_eq!(dark_auto.local_tone, 0.0);
    assert_eq!(dark_auto.levels, LevelsSettings::default());
    for value in [
        dark_auto.contrast,
        dark_auto.highlights,
        dark_auto.shadows,
        dark_auto.whites,
        dark_auto.blacks,
    ] {
        assert!(value.is_finite());
        assert!((-100.0..=100.0).contains(&value));
    }
    let dark_out = apply_tone_stage(&dark, &dark_auto, &CurvesSettings::default()).unwrap();
    assert_finite_image(&dark_out, "dark auto tone");
    let dark_mean = mean_luma(&dark);
    let dark_out_mean = mean_luma(&dark_out);
    assert!(
        dark_out_mean > dark_mean * 1.2,
        "auto tone should brighten dark image: {dark_mean} -> {dark_out_mean}"
    );

    let bright = gray_image(&ramp(0.6, 1.0, 64));
    let bright_auto = compute_auto_tone(&bright);
    assert!(bright_auto.exposure < 0.0);
    assert_eq!(bright_auto, compute_auto_tone(&bright));
    let bright_out = apply_tone_stage(&bright, &bright_auto, &CurvesSettings::default()).unwrap();
    assert_finite_image(&bright_out, "bright auto tone");
    let bright_mean = mean_luma(&bright);
    let bright_out_mean = mean_luma(&bright_out);
    assert!(
        bright_out_mean < bright_mean,
        "auto tone should darken bright image: {bright_mean} -> {bright_out_mean}"
    );

    let flag_tone = ToneSettings {
        auto_tone: true,
        ..ToneSettings::default()
    };
    let flagged_out = apply_tone_stage(&dark, &flag_tone, &CurvesSettings::default()).unwrap();
    assert!(max_difference(&flagged_out, &dark_out) <= 1.0e-5);
    let balanced_flagged =
        apply_tone_stage(&balanced, &flag_tone, &CurvesSettings::default()).unwrap();
    assert_eq!(balanced_flagged, balanced);
}

#[test]
fn curves_stage_applies_parametric_then_point_and_preserves_metadata() {
    let metadata = Metadata {
        icc_profile: Some(vec![9, 9]),
        orientation: 3,
        ..Metadata::default()
    };
    let pixels = vec![
        [decode_display(0.1); 3],
        [decode_display(0.5); 3],
        [decode_display(0.9); 3],
    ];
    let input = LinearImage::new(3, 1, pixels, metadata).unwrap();
    let curves = CurvesSettings {
        parametric: ParametricCurve {
            shadows: 50.0,
            highlights: -40.0,
            ..ParametricCurve::default()
        },
        point: PointCurves {
            master: vec![point(0.0, 0.0), point(0.5, 0.6), point(1.0, 1.0)],
            ..PointCurves::default()
        },
    };
    let staged = apply_curves_stage(&input, &curves);
    assert_eq!(staged.metadata, input.metadata);
    assert_eq!(staged.width, input.width);
    assert_eq!(staged.height, input.height);
    for (index, pixel) in input.pixels.iter().enumerate() {
        let expected = apply_point_curves(
            apply_parametric_curves(*pixel, &curves.parametric),
            &curves.point,
        );
        assert_pixel_close(staged.pixels[index], expected, 1.0e-5, "curves stage");
    }
    assert!(staged.pixels[1][0] > input.pixels[1][0]);
}

#[test]
fn extreme_settings_hdr_negative_and_determinism() {
    let metadata = Metadata {
        icc_profile: Some(vec![1, 1, 1]),
        exif: Some(vec![2, 2]),
        orientation: 8,
        ..Metadata::default()
    };
    let pixels = vec![
        [-1.5, -0.5, -0.1],
        [0.0, 0.0, 0.0],
        [0.18, 0.18, 0.18],
        [1.0, 1.0, 1.0],
        [4.0, 2.0, 0.5],
        [0.02, 0.3, 1.8],
    ];
    let input = LinearImage::new(6, 1, pixels, metadata).unwrap();
    let levels = LevelsSettings {
        master: LevelChannel {
            input_black: 0.05,
            input_white: 0.95,
            gamma: 10.0,
            output_black: 0.0,
            output_white: 1.0,
        },
        red: LevelChannel {
            input_black: 0.0,
            input_white: 1.0,
            gamma: 0.1,
            output_black: 0.1,
            output_white: 0.9,
        },
        green: LevelChannel {
            input_black: 0.1,
            input_white: 0.8,
            gamma: 3.0,
            output_black: 0.05,
            output_white: 0.95,
        },
        blue: LevelChannel {
            input_black: 0.2,
            input_white: 0.9,
            gamma: 0.2,
            output_black: 0.02,
            output_white: 0.98,
        },
    };
    let curves = CurvesSettings {
        parametric: ParametricCurve {
            shadows: 100.0,
            darks: -100.0,
            lights: 100.0,
            highlights: -100.0,
        },
        point: PointCurves {
            master: vec![
                point(0.0, 0.05),
                point(0.3, 0.6),
                point(0.7, 0.4),
                point(1.0, 0.95),
            ],
            red: vec![point(0.0, 0.0), point(0.5, 0.8), point(1.0, 1.0)],
            green: Vec::new(),
            blue: vec![point(0.0, 0.1), point(0.5, 0.3), point(1.0, 0.9)],
        },
    };
    let positive = ToneSettings {
        exposure: 5.0,
        contrast: 100.0,
        highlights: 100.0,
        shadows: 100.0,
        whites: 100.0,
        blacks: 100.0,
        local_tone: 100.0,
        levels: levels.clone(),
        auto_tone: false,
    };
    let negative = ToneSettings {
        exposure: -5.0,
        contrast: -100.0,
        highlights: -100.0,
        shadows: -100.0,
        whites: -100.0,
        blacks: -100.0,
        local_tone: -100.0,
        levels,
        auto_tone: false,
    };
    for tone in [&positive, &negative] {
        let first = apply_tone_stage(&input, tone, &curves).unwrap();
        assert_finite_image(&first, "extreme tone settings");
        assert_eq!(first.metadata, input.metadata);
        let second = apply_tone_stage(&input, tone, &curves).unwrap();
        assert_eq!(first, second, "tone stage must be deterministic");
        let curve_out = apply_curves_stage(&input, &curves);
        assert_finite_image(&curve_out, "extreme curves");
        assert_eq!(curve_out.metadata, input.metadata);
    }

    // Without levels or curves, HDR and negative values stay finite too.
    let plain = ToneSettings {
        exposure: 4.0,
        contrast: 90.0,
        highlights: -90.0,
        shadows: 90.0,
        whites: -50.0,
        blacks: 50.0,
        local_tone: 70.0,
        ..ToneSettings::default()
    };
    let plain_out = apply_tone_stage(&input, &plain, &CurvesSettings::default()).unwrap();
    assert_finite_image(&plain_out, "extreme plain tone");
    assert_eq!(plain_out.metadata, input.metadata);
}

#[test]
fn tone_processor_matches_stage_for_pixels() {
    let mut pixels = vec![[0.0; 3]; 16 * 8];
    for y in 0..8 {
        for x in 0..16 {
            let base = if x < 8 {
                [0.12, 0.2, 0.15]
            } else {
                [0.4, 0.55, 0.3]
            };
            let jitter = ((x + y) % 3) as f32 * 0.02;
            pixels[y * 16 + x] = [base[0] + jitter, base[1] + jitter, base[2]];
        }
    }
    let input = image(16, 8, pixels);
    let tone = ToneSettings {
        exposure: 0.5,
        contrast: 40.0,
        highlights: -30.0,
        shadows: 25.0,
        whites: 10.0,
        blacks: -15.0,
        local_tone: 60.0,
        levels: LevelsSettings {
            master: LevelChannel {
                input_black: 0.02,
                input_white: 0.98,
                gamma: 1.2,
                output_black: 0.0,
                output_white: 1.0,
            },
            ..LevelsSettings::default()
        },
        auto_tone: false,
    };
    let curves = CurvesSettings {
        parametric: ParametricCurve {
            shadows: 30.0,
            lights: -20.0,
            ..ParametricCurve::default()
        },
        point: PointCurves {
            master: vec![point(0.0, 0.0), point(0.5, 0.55), point(1.0, 1.0)],
            ..PointCurves::default()
        },
    };
    let expected = apply_tone_stage(&input, &tone, &curves).unwrap();
    let processor = ToneProcessor::new(&input, &tone, &curves).unwrap();
    for y in 0..8 {
        for x in 0..16 {
            let index = y * 16 + x;
            let actual = processor
                .apply_pixel(x as u32, y as u32, input.pixels[index])
                .unwrap();
            assert_pixel_close(actual, expected.pixels[index], 1.0e-5, "processor pixel");
        }
    }
    assert!(processor.apply_pixel(16, 0, [0.0; 3]).is_none());
    assert!(processor.apply_pixel(0, 8, [0.0; 3]).is_none());
}

#[test]
fn histogram_and_clipping_helpers_track_tone_output() {
    let input = image(
        3,
        1,
        vec![[0.0, 0.0, 0.0], [0.5, 0.5, 0.5], [0.8, 0.8, 0.8]],
    );
    let default_out =
        apply_tone_stage(&input, &ToneSettings::default(), &CurvesSettings::default()).unwrap();
    assert_eq!(
        Histogram::from_linear_rgb(&default_out),
        Histogram::from_linear_rgb(&input)
    );
    assert_eq!(
        ClippingData::from_linear_rgb(&default_out),
        ClippingData::from_linear_rgb(&input)
    );
    let histogram = Histogram::from_linear_rgb(&input);
    assert_eq!(histogram.total_pixels, 3);
    assert!(histogram.max_bin() > 0);
    let before = ClippingData::from_linear_rgb(&input);
    assert_eq!(before.shadow_pixels, 1);
    assert_eq!(before.highlight_pixels, 0);

    let exposure_tone = ToneSettings {
        exposure: 1.0,
        ..ToneSettings::default()
    };
    let bright_out = apply_tone_stage(&input, &exposure_tone, &CurvesSettings::default()).unwrap();
    let after = ClippingData::from_linear_rgb(&bright_out);
    assert_eq!(after.total_pixels, 3);
    assert_eq!(after.highlight_pixels, 2);
    assert_eq!(Histogram::from_linear_rgb(&bright_out).total_pixels, 3);

    let levels = LevelsSettings {
        master: LevelChannel {
            output_black: 0.1,
            output_white: 0.9,
            ..LevelChannel::default()
        },
        ..LevelsSettings::default()
    };
    let levels_tone = ToneSettings {
        levels,
        ..ToneSettings::default()
    };
    let levels_out = apply_tone_stage(&input, &levels_tone, &CurvesSettings::default()).unwrap();
    let clipped = ClippingData::from_linear_rgb(&levels_out);
    assert_eq!(clipped.shadow_pixels, 0);
    assert_eq!(clipped.highlight_pixels, 0);
    assert_eq!(Histogram::from_linear_rgb(&levels_out).total_pixels, 3);
}
