use c41_engine::film::{
    DEFAULT_TABLE_SIZE, FilmAnalysis, FilmConverter, FilmError, FilmMeasurement, FilmPreset,
    MeasureOptions, analyze, convert_sample_exact, convert_scan_exact, convert_scan_table,
    measure_scan,
};
use c41_engine::frame::NormalizedPoint;
use c41_engine::settings::{FilmPolarity, FilmSettings};

const ORANGE_BASE: [f32; 3] = [0.92, 0.68, 0.36];
const RESPONSE: [f32; 3] = [1.0, 1.15, 0.90];
const MONO_BASE: [f32; 3] = [0.8, 0.8, 0.8];

fn scan_settings(polarity: FilmPolarity) -> FilmSettings {
    FilmSettings {
        polarity,
        ..FilmSettings::default()
    }
}

fn border_extent(dimension: u32, border: f32) -> u32 {
    if border <= 0.0 {
        0
    } else {
        (f64::from(dimension) * f64::from(border)).ceil() as u32
    }
}

fn synthetic_scan(width: u32, height: u32, border: f32, polarity: FilmPolarity) -> Vec<[f32; 3]> {
    let base = match polarity {
        FilmPolarity::MonochromeNegative => MONO_BASE,
        FilmPolarity::ColorNegative | FilmPolarity::Positive => ORANGE_BASE,
    };
    let bx = border_extent(width, border);
    let by = border_extent(height, border);
    let inner_width = width.saturating_sub(bx.saturating_mul(2));
    let inner_height = height.saturating_sub(by.saturating_mul(2));
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let on_border =
                x < bx || x >= width.saturating_sub(bx) || y < by || y >= height.saturating_sub(by);
            if on_border || inner_width == 0 || inner_height == 0 {
                pixels.push(base);
                continue;
            }
            let denominator = inner_width.saturating_sub(1).max(1) as f32;
            let u = (x - bx) as f32 / denominator;
            let density = 0.15 + 1.85 * u;
            match polarity {
                FilmPolarity::MonochromeNegative => {
                    let sample = base[0] * (-density).exp();
                    pixels.push([sample, sample, sample]);
                }
                FilmPolarity::ColorNegative | FilmPolarity::Positive => {
                    pixels.push([
                        base[0] * (-density * RESPONSE[0]).exp(),
                        base[1] * (-density * RESPONSE[1]).exp(),
                        base[2] * (-density * RESPONSE[2]).exp(),
                    ]);
                }
            }
        }
    }
    pixels
}

fn almost_equal(a: f32, b: f32, tolerance: f32) {
    assert!(
        (a - b).abs() <= tolerance,
        "expected {a} to be within {tolerance} of {b}"
    );
}

fn pixel_bits(pixels: &[[f32; 3]]) -> Vec<u32> {
    pixels
        .iter()
        .flat_map(|pixel| pixel.iter().map(|value| value.to_bits()))
        .collect()
}

fn next_random(state: &mut u64) -> u32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    (*state >> 32) as u32
}

fn random_pixels(seed: u64, count: usize, base: [f32; 3]) -> Vec<[f32; 3]> {
    let mut state = seed;
    let mut pixels = Vec::with_capacity(count);
    for _ in 0..count {
        let mut pixel = [0.0_f32; 3];
        for (channel, slot) in pixel.iter_mut().enumerate() {
            let unit = f64::from(next_random(&mut state)) / f64::from(u32::MAX);
            *slot = (f64::from(base[channel]) * unit * 1.3) as f32;
        }
        pixels.push(pixel);
    }
    pixels.push([0.0, 0.0, 0.0]);
    pixels.push(base);
    pixels.push([base[0] * 1.5, base[1] * 0.5, base[2] * 1.2]);
    pixels
}

#[test]
fn measures_border_base_and_maps_density() {
    let (width, height, border) = (60, 40, 0.1);
    let pixels = synthetic_scan(width, height, border, FilmPolarity::ColorNegative);
    let options = MeasureOptions {
        border,
        ..MeasureOptions::default()
    };
    let measurement = measure_scan(&pixels, width, height, &options).unwrap();
    for (channel, base) in ORANGE_BASE.iter().enumerate() {
        almost_equal(measurement.base[channel], *base, 1.0e-6);
        assert!(measurement.black[channel] > 0.0);
        assert!(measurement.black[channel] < measurement.base[channel]);
    }
    assert!(measurement.base[0] > measurement.base[1]);
    assert!(measurement.base[1] > measurement.base[2]);
    assert_eq!(measurement.sample_count, (width * height) as usize);
    let density = measurement.density_range();
    assert!(
        density
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
    );
    assert!(density[1] > density[0]);
    assert!(density[0] > density[2]);

    let settings = FilmSettings {
        border,
        ..FilmSettings::default()
    };
    let analysis = analyze(&measurement, &settings, &pixels, width, height).unwrap();
    assert_eq!(analysis.polarity, FilmPolarity::ColorNegative);
    assert_eq!(analysis.base, measurement.base);
    assert_eq!(analysis.black, measurement.black);
    assert!(analysis.neutral);

    let converter = FilmConverter::new(analysis);
    let border_output = converter.convert_pixel_exact(ORANGE_BASE);
    for value in border_output {
        assert!(
            value.abs() < 1.0e-5,
            "border must map to zero: {border_output:?}"
        );
    }

    let interior_row = 20;
    let dense_x = width - border_extent(width, border) - 1;
    let dense = pixels[(interior_row * width + dense_x) as usize];
    let dense_output = converter.convert_pixel_exact(dense);
    for value in dense_output {
        assert!(
            value > 0.999,
            "densest reference must map near one: {dense_output:?}"
        );
    }

    let first_sample = pixels[(interior_row * width + 10) as usize];
    let middle_sample = pixels[(interior_row * width + 30) as usize];
    let first_output = converter.convert_pixel_exact(first_sample);
    let middle_output = converter.convert_pixel_exact(middle_sample);
    for channel in 0..3 {
        assert!(first_output[channel] < middle_output[channel]);
        assert!(middle_output[channel] < dense_output[channel] || dense_output[channel] >= 1.0);
    }

    let converted = converter.convert_scan_exact(&pixels);
    assert_eq!(converted.len(), pixels.len());
    for output in converted {
        assert!(output.iter().all(|value| value.is_finite()));
        assert!(output.iter().all(|value| (0.0..=1.0).contains(value)));
    }
}

#[test]
fn neutral_policy_removes_or_keeps_the_cast() {
    let (width, height, border) = (60, 40, 0.1);
    let pixels = synthetic_scan(width, height, border, FilmPolarity::ColorNegative);
    let options = MeasureOptions {
        border,
        ..MeasureOptions::default()
    };
    let measurement = measure_scan(&pixels, width, height, &options).unwrap();
    let neutral_settings = FilmSettings {
        neutral: true,
        ..FilmSettings::default()
    };
    let cast_settings = FilmSettings {
        neutral: false,
        ..FilmSettings::default()
    };
    let neutral_analysis =
        analyze(&measurement, &neutral_settings, &pixels, width, height).unwrap();
    let cast_analysis = analyze(&measurement, &cast_settings, &pixels, width, height).unwrap();
    assert!(neutral_analysis.neutral);
    assert!(!cast_analysis.neutral);

    let neutral_converter = FilmConverter::new(neutral_analysis);
    let cast_converter = FilmConverter::new(cast_analysis);
    let dense_x = width - border_extent(width, border) - 1;
    let dense = pixels[20 * width as usize + dense_x as usize];
    let neutral_dense = neutral_converter.convert_pixel_exact(dense);
    assert!(
        neutral_dense
            .iter()
            .all(|value| *value > 0.999 && value.is_finite()),
        "neutral response should balance densest reference: {neutral_dense:?}"
    );
    let cast_dense_a = cast_converter.convert_pixel_exact(dense);
    let cast_dense_b = cast_converter.convert_pixel_exact(dense);
    assert_eq!(cast_dense_a, cast_dense_b);
    let minimum = cast_dense_a.iter().copied().fold(f32::INFINITY, f32::min);
    let maximum = cast_dense_a
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        maximum - minimum > 0.05,
        "neutral off should keep a cast: {cast_dense_a:?}"
    );

    let border_output = cast_converter.convert_pixel_exact(ORANGE_BASE);
    assert!(border_output.iter().all(|value| value.abs() < 1.0e-5));
    let neutral_border = neutral_converter.convert_pixel_exact(ORANGE_BASE);
    assert!(neutral_border.iter().all(|value| value.abs() < 1.0e-5));
}

#[test]
fn base_override_and_picker_change_the_base() {
    let (width, height, border) = (60, 40, 0.1);
    let pixels = synthetic_scan(width, height, border, FilmPolarity::ColorNegative);
    let options = MeasureOptions {
        border,
        ..MeasureOptions::default()
    };
    let measurement = measure_scan(&pixels, width, height, &options).unwrap();
    let probe = pixels[20 * width as usize + 25];
    let measured_settings = FilmSettings::default();
    let measured_analysis =
        analyze(&measurement, &measured_settings, &pixels, width, height).unwrap();
    let measured_converter = FilmConverter::new(measured_analysis.clone());
    let measured_probe = measured_converter.convert_pixel_exact(probe);

    let override_base = [0.85, 0.62, 0.34];
    let override_settings = FilmSettings {
        base_override: Some(override_base),
        ..FilmSettings::default()
    };
    let override_analysis =
        analyze(&measurement, &override_settings, &pixels, width, height).unwrap();
    assert_eq!(override_analysis.base, override_base);
    let override_probe = FilmConverter::new(override_analysis).convert_pixel_exact(probe);
    assert_ne!(override_probe, measured_probe);

    let picker = NormalizedPoint::new(0.75, 0.5);
    let picker_settings = FilmSettings {
        neutral_picker: Some(picker),
        ..FilmSettings::default()
    };
    let picker_analysis = analyze(&measurement, &picker_settings, &pixels, width, height).unwrap();
    let picked_pixel = pixels[(height as usize / 2) * width as usize + 45];
    assert_eq!(picker_analysis.base, picked_pixel);
    let picker_converter = FilmConverter::new(picker_analysis);
    let picked_output = picker_converter.convert_pixel_exact(picked_pixel);
    assert!(picked_output.iter().all(|value| value.abs() < 1.0e-5));
    let measured_picked =
        FilmConverter::new(measured_analysis.clone()).convert_pixel_exact(picked_pixel);
    assert!(measured_picked[0] > 0.01);

    let priority_settings = FilmSettings {
        base_override: Some(override_base),
        neutral_picker: Some(picker),
        ..FilmSettings::default()
    };
    let priority_analysis =
        analyze(&measurement, &priority_settings, &pixels, width, height).unwrap();
    assert_eq!(priority_analysis.base, override_base);

    let clamped_point = NormalizedPoint::new(1.5, -0.5);
    let clamped_settings = FilmSettings {
        neutral_picker: Some(clamped_point),
        ..FilmSettings::default()
    };
    let clamped_analysis =
        analyze(&measurement, &clamped_settings, &pixels, width, height).unwrap();
    assert_eq!(clamped_analysis.base, ORANGE_BASE);

    let invalid_point_settings = FilmSettings {
        neutral_picker: Some(NormalizedPoint::new(f32::NAN, 0.5)),
        ..FilmSettings::default()
    };
    assert_eq!(
        analyze(
            &measurement,
            &invalid_point_settings,
            &pixels,
            width,
            height
        ),
        Err(FilmError::InvalidPoint)
    );
    let short = &pixels[..10];
    assert_eq!(
        analyze(&measurement, &picker_settings, short, width, height),
        Err(FilmError::DimensionMismatch)
    );
    assert_eq!(
        analyze(&measurement, &picker_settings, &[], 0, 0),
        Err(FilmError::EmptyImage)
    );

    for bad in [[0.0, 0.5, 0.5], [f32::NAN, 0.5, 0.5], [-0.1, 0.5, 0.5]] {
        let bad_settings = FilmSettings {
            base_override: Some(bad),
            ..FilmSettings::default()
        };
        assert_eq!(
            analyze(&measurement, &bad_settings, &pixels, width, height),
            Err(FilmError::InvalidBase)
        );
    }
}

#[test]
fn monochrome_negative_is_inverted_grayscale() {
    let (width, height, border) = (60, 40, 0.1);
    let pixels = synthetic_scan(width, height, border, FilmPolarity::MonochromeNegative);
    let options = MeasureOptions {
        border,
        ..MeasureOptions::default()
    };
    let measurement = measure_scan(&pixels, width, height, &options).unwrap();
    let settings = scan_settings(FilmPolarity::MonochromeNegative);
    let analysis = analyze(&measurement, &settings, &pixels, width, height).unwrap();
    let converter = FilmConverter::new(analysis);
    let converted = converter.convert_scan_exact(&pixels);
    for output in &converted {
        assert_eq!(output[0], output[1]);
        assert_eq!(output[1], output[2]);
        assert!(output[0].is_finite());
        assert!((0.0..=1.0).contains(&output[0]));
    }
    let border_output = converted[0][0];
    assert!(border_output.abs() < 1.0e-5);
    let row = 20usize;
    let dense_x = width - border_extent(width, border) - 1;
    let light = converted[row * width as usize + 10][0];
    let middle = converted[row * width as usize + 30][0];
    let dense = converted[row * width as usize + dense_x as usize][0];
    assert!(light > border_output);
    assert!(middle > light);
    assert!(dense > middle);
    assert!(dense > 0.999);
}

#[test]
fn positive_polarity_passes_samples_through() {
    let measurement = FilmMeasurement {
        base: [0.9, 0.6, 0.3],
        black: [0.9, 0.6, 0.3],
        sample_count: 4,
    };
    let settings = scan_settings(FilmPolarity::Positive);
    let analysis = analyze(&measurement, &settings, &[], 0, 0).unwrap();
    assert_eq!(analysis.polarity, FilmPolarity::Positive);
    assert_eq!(analysis.base, [1.0; 3]);
    assert_eq!(analysis.black, [0.0; 3]);
    let converter = FilmConverter::new(analysis.clone());
    let samples = vec![[0.05_f32, 0.5, 1.25], [-0.1, 0.0, 2.0], [0.0, 0.0, 0.0]];
    for sample in &samples {
        assert_eq!(converter.convert_pixel_exact(*sample), *sample);
        assert_eq!(convert_sample_exact(&analysis, *sample), *sample);
    }
    let exact = converter.convert_scan_exact(&samples);
    assert_eq!(exact, samples);
    assert_eq!(convert_scan_exact(&analysis, &samples), samples);
    let tables = converter.build_tables().unwrap();
    let tabled = tables.convert_scan(&samples);
    assert_eq!(tabled, samples);
    assert_eq!(convert_scan_table(&analysis, &samples).unwrap(), samples);
    assert_eq!(
        converter.convert_scan_with_tables(&samples).unwrap(),
        samples
    );
}

#[test]
fn density_formula_has_expected_values() {
    let analysis = FilmAnalysis {
        polarity: FilmPolarity::ColorNegative,
        base: [1.0; 3],
        black: [0.5; 3],
        neutral: true,
    };
    let map = |value: f32| convert_sample_exact(&analysis, [value; 3]);
    for channel in 0..3 {
        almost_equal(map(1.0)[channel], 0.0, 1.0e-7);
        almost_equal(map(1.5)[channel], 0.0, 1.0e-7);
        almost_equal(map(0.75)[channel], 1.0 / 3.0, 1.0e-5);
        almost_equal(map(0.5)[channel], 1.0, 1.0e-6);
        almost_equal(map(0.25)[channel], 1.0, 1.0e-6);
        almost_equal(map(0.0)[channel], 1.0, 1.0e-6);
        assert!(map(0.9)[channel] < map(0.75)[channel]);
        assert!(map(0.75)[channel] < map(0.6)[channel]);
    }

    let cast_analysis = FilmAnalysis {
        polarity: FilmPolarity::ColorNegative,
        base: [1.0, 0.8, 0.6],
        black: [0.5, 0.2, 0.3],
        neutral: false,
    };
    let at_black = convert_sample_exact(&cast_analysis, [0.5, 0.2, 0.3]);
    almost_equal(at_black[0], at_black[2], 1.0e-5);
    assert!(at_black[1] > at_black[0] + 0.1);
    let at_base = convert_sample_exact(&cast_analysis, [1.0, 0.8, 0.6]);
    assert!(at_base.iter().all(|value| value.abs() < 1.0e-6));
}

#[test]
fn exact_and_table_paths_agree() {
    let (width, height, border) = (60, 40, 0.1);
    let color_pixels = synthetic_scan(width, height, border, FilmPolarity::ColorNegative);
    let options = MeasureOptions {
        border,
        ..MeasureOptions::default()
    };
    let measurement = measure_scan(&color_pixels, width, height, &options).unwrap();
    let color_neutral = analyze(
        &measurement,
        &FilmSettings::default(),
        &color_pixels,
        width,
        height,
    )
    .unwrap();
    let color_cast = analyze(
        &measurement,
        &FilmSettings {
            neutral: false,
            ..FilmSettings::default()
        },
        &color_pixels,
        width,
        height,
    )
    .unwrap();
    let mono_pixels = synthetic_scan(width, height, border, FilmPolarity::MonochromeNegative);
    let mono_measurement = measure_scan(&mono_pixels, width, height, &options).unwrap();
    let mono = analyze(
        &mono_measurement,
        &scan_settings(FilmPolarity::MonochromeNegative),
        &mono_pixels,
        width,
        height,
    )
    .unwrap();

    for analysis in [color_neutral, color_cast, mono] {
        let samples = random_pixels(0x5eed_1234_abcd, 1200, analysis.base);
        let converter = FilmConverter::new(analysis.clone());
        assert_eq!(converter.table_size, DEFAULT_TABLE_SIZE);
        let exact = converter.convert_scan_exact(&samples);
        assert_eq!(convert_scan_exact(&analysis, &samples), exact);
        for sample in &samples {
            assert_eq!(
                convert_sample_exact(&analysis, *sample),
                converter.convert_pixel_exact(*sample)
            );
        }

        for size in [64usize, 256, 4096, 65_536] {
            let sized = FilmConverter::with_table_size(analysis.clone(), size).unwrap();
            let tables = sized.build_tables().unwrap();
            assert_eq!(tables.table_size(), size);
            let table_output = tables.convert_scan(&samples);
            assert_eq!(table_output.len(), exact.len());
            let mut max_error = 0.0_f32;
            for (left, right) in exact.iter().zip(table_output.iter()) {
                for channel in 0..3 {
                    assert!(right[channel].is_finite());
                    assert!((0.0..=1.0).contains(&right[channel]));
                    max_error = max_error.max((left[channel] - right[channel]).abs());
                }
            }
            if size >= 4096 {
                assert!(
                    max_error < 2.0e-3,
                    "table size {size} error {max_error} exceeds tolerance"
                );
            } else {
                assert!(
                    max_error < 0.05,
                    "table size {size} error {max_error} is too large"
                );
            }
            if size == DEFAULT_TABLE_SIZE {
                assert_eq!(
                    convert_scan_table(&analysis, &samples).unwrap(),
                    table_output
                );
                assert_eq!(
                    converter.convert_scan_with_tables(&samples).unwrap(),
                    table_output
                );
            }
        }
    }

    let analysis = FilmAnalysis {
        polarity: FilmPolarity::ColorNegative,
        base: [1.0, 0.8, 0.6],
        black: [0.4, 0.3, 0.2],
        neutral: true,
    };
    for invalid in [0usize, 1, 15, 65_537] {
        let error = FilmConverter::with_table_size(analysis.clone(), invalid).unwrap_err();
        assert_eq!(error, FilmError::InvalidTableSize);
        let mut converter = FilmConverter::new(analysis.clone());
        converter.table_size = invalid;
        assert_eq!(
            converter.build_tables().unwrap_err(),
            FilmError::InvalidTableSize
        );
    }
    for valid in [16usize, 65_536] {
        let converter = FilmConverter::with_table_size(analysis.clone(), valid).unwrap();
        assert_eq!(converter.build_tables().unwrap().table_size(), valid);
    }
}

#[test]
fn rejects_bad_measurement_input_and_flat_scans() {
    let options = MeasureOptions::default();
    assert_eq!(
        measure_scan(&[], 0, 0, &options),
        Err(FilmError::EmptyImage)
    );
    assert_eq!(
        measure_scan(&[], 0, 5, &options),
        Err(FilmError::EmptyImage)
    );
    assert_eq!(
        measure_scan(&[[0.5; 3]; 6], 3, 3, &options),
        Err(FilmError::DimensionMismatch)
    );
    assert_eq!(
        measure_scan(&[], u32::MAX, u32::MAX, &options),
        Err(FilmError::DimensionMismatch)
    );
    for bad_border in [f32::NAN, -0.01, 0.451] {
        let bad = MeasureOptions {
            border: bad_border,
            ..MeasureOptions::default()
        };
        assert_eq!(
            measure_scan(&[[0.5; 3]; 4], 2, 2, &bad),
            Err(FilmError::InvalidBorder)
        );
    }
    let zero_samples = MeasureOptions {
        max_samples: 0,
        ..MeasureOptions::default()
    };
    assert_eq!(
        measure_scan(&[[0.5; 3]; 4], 2, 2, &zero_samples),
        Err(FilmError::InvalidOptions)
    );
    for bad_percentile in [f32::NAN, -0.1, 1.1] {
        let bad = MeasureOptions {
            black_percentile: bad_percentile,
            ..MeasureOptions::default()
        };
        assert_eq!(
            measure_scan(&[[0.5; 3]; 4], 2, 2, &bad),
            Err(FilmError::InvalidOptions)
        );
    }

    let flat = vec![[0.4; 3]; 64];
    let flat_measurement = measure_scan(&flat, 8, 8, &options).unwrap();
    assert_eq!(flat_measurement.base, flat_measurement.black);
    assert_eq!(
        analyze(&flat_measurement, &FilmSettings::default(), &flat, 8, 8),
        Err(FilmError::NoUsableDensityRange)
    );

    let zero_image = vec![[0.0; 3]; 16];
    let zero_measurement = measure_scan(&zero_image, 4, 4, &options).unwrap();
    assert!(zero_measurement.base.iter().all(|value| *value >= 1.0e-6));
    assert!(zero_measurement.black.iter().all(|value| *value >= 1.0e-6));

    let nonfinite = vec![
        [f32::NAN, f32::INFINITY, -1.0],
        [0.5, 0.25, 0.125],
        [f32::NEG_INFINITY, f32::NAN, 0.0],
        [0.75, 0.5, 0.25],
    ];
    let sanitized = measure_scan(&nonfinite, 2, 2, &options).unwrap();
    assert!(sanitized.base.iter().all(|value| value.is_finite()));
    assert!(sanitized.black.iter().all(|value| value.is_finite()));

    let bad_measurement = FilmMeasurement {
        base: [0.0, 0.5, 0.5],
        black: [0.1, 0.1, 0.1],
        sample_count: 4,
    };
    assert_eq!(
        analyze(&bad_measurement, &FilmSettings::default(), &flat, 8, 8),
        Err(FilmError::NoUsableDensityRange)
    );
    let bad_black = FilmMeasurement {
        base: [0.5; 3],
        black: [f32::NAN, 0.1, 0.1],
        sample_count: 4,
    };
    assert_eq!(
        analyze(&bad_black, &FilmSettings::default(), &flat, 8, 8),
        Err(FilmError::NoUsableDensityRange)
    );
}

#[test]
fn handles_small_images_aspect_ratios_and_sampling_limits() {
    for (width, height) in [(1u32, 1u32), (1, 20), (20, 1), (2, 3), (3, 5), (7, 5)] {
        let pixels = vec![[0.7, 0.5, 0.3]; (width * height) as usize];
        for border in [0.0_f32, 0.08, 0.45] {
            for max_samples in [1u32, 5, 1_000_000] {
                let options = MeasureOptions {
                    border,
                    max_samples,
                    ..MeasureOptions::default()
                };
                let measurement = measure_scan(&pixels, width, height, &options).unwrap();
                assert!(measurement.sample_count >= 1);
                assert!(measurement.sample_count <= max_samples as usize);
                assert!(measurement.base.iter().all(|value| value.is_finite()));
                assert!(measurement.black.iter().all(|value| value.is_finite()));
                assert!(measurement.base.iter().all(|value| *value >= 1.0e-6));
                assert!(measurement.black.iter().all(|value| *value >= 1.0e-6));
            }
        }
    }

    for (width, height) in [(37u32, 5u32), (5, 37), (71, 9), (19, 13)] {
        let border = 0.08;
        let pixels = synthetic_scan(width, height, border, FilmPolarity::ColorNegative);
        let options = MeasureOptions {
            border,
            ..MeasureOptions::default()
        };
        let measurement = measure_scan(&pixels, width, height, &options).unwrap();
        let analysis = analyze(
            &measurement,
            &FilmSettings::default(),
            &pixels,
            width,
            height,
        )
        .unwrap();
        let converter = FilmConverter::new(analysis);
        let output = converter.convert_scan_exact(&pixels);
        assert_eq!(output.len(), pixels.len());
        for pixel in output {
            assert!(pixel.iter().all(|value| value.is_finite()));
            assert!(pixel.iter().all(|value| (0.0..=1.0).contains(value)));
        }
    }

    let mut pixels = Vec::new();
    let mut state = 0x1234_5678_9abc_def0_u64;
    for _ in 0..120 * 90 {
        pixels.push([
            f64::from(next_random(&mut state)) as f32 / u32::MAX as f32,
            f64::from(next_random(&mut state)) as f32 / u32::MAX as f32,
            f64::from(next_random(&mut state)) as f32 / u32::MAX as f32,
        ]);
    }
    for max_samples in [1u32, 2, 7, 64, 1000] {
        let options = MeasureOptions {
            border: 0.1,
            max_samples,
            ..MeasureOptions::default()
        };
        let first = measure_scan(&pixels, 120, 90, &options).unwrap();
        let second = measure_scan(&pixels, 120, 90, &options).unwrap();
        assert!(first.sample_count >= 1);
        assert!(first.sample_count <= max_samples as usize);
        assert_eq!(first.base.map(f32::to_bits), second.base.map(f32::to_bits));
        assert_eq!(
            first.black.map(f32::to_bits),
            second.black.map(f32::to_bits)
        );
        assert_eq!(first.sample_count, second.sample_count);
    }

    let small = vec![[0.7, 0.5, 0.3]; 80];
    let options = MeasureOptions {
        border: 0.08,
        ..MeasureOptions::default()
    };
    let measurement = measure_scan(&small, 10, 8, &options).unwrap();
    assert_eq!(measurement.sample_count, 80);
}

#[test]
fn settings_combinations_keep_conversion_invariants() {
    let (width, height) = (60u32, 40u32);
    let pixels = synthetic_scan(width, height, 0.1, FilmPolarity::ColorNegative);
    let mono_pixels = synthetic_scan(width, height, 0.1, FilmPolarity::MonochromeNegative);
    let picker = NormalizedPoint::new(0.75, 0.5);
    for polarity in [
        FilmPolarity::ColorNegative,
        FilmPolarity::MonochromeNegative,
        FilmPolarity::Positive,
    ] {
        let source_pixels = if polarity == FilmPolarity::MonochromeNegative {
            &mono_pixels
        } else {
            &pixels
        };
        for neutral in [true, false] {
            for border in [0.0_f32, 0.08, 0.45] {
                for max_samples in [1u32, 1000] {
                    for base_override in [None, Some([0.85, 0.65, 0.4])] {
                        for picker_option in [None, Some(picker)] {
                            let settings = FilmSettings {
                                polarity,
                                border,
                                max_samples,
                                neutral,
                                base_override,
                                neutral_picker: picker_option,
                                ..FilmSettings::default()
                            };
                            let options = MeasureOptions::from(&settings);
                            assert_eq!(options.border, settings.border);
                            assert_eq!(options.max_samples, settings.max_samples);
                            let measurement =
                                measure_scan(source_pixels, width, height, &options).unwrap();
                            let analysis = match analyze(
                                &measurement,
                                &settings,
                                source_pixels,
                                width,
                                height,
                            ) {
                                Ok(analysis) => analysis,
                                Err(error) => {
                                    assert_eq!(error, FilmError::NoUsableDensityRange);
                                    continue;
                                }
                            };
                            let converter = FilmConverter::new(analysis);
                            let exact = converter.convert_scan_exact(source_pixels);
                            let tables = converter.build_tables().unwrap();
                            let tabled = tables.convert_scan(source_pixels);
                            assert_eq!(exact.len(), source_pixels.len());
                            assert_eq!(tabled.len(), source_pixels.len());
                            for (input, (exact_pixel, table_pixel)) in
                                source_pixels.iter().zip(exact.iter().zip(tabled.iter()))
                            {
                                assert!(exact_pixel.iter().all(|value| value.is_finite()));
                                assert!(table_pixel.iter().all(|value| value.is_finite()));
                                if polarity == FilmPolarity::Positive {
                                    assert_eq!(exact_pixel, input);
                                    assert_eq!(table_pixel, input);
                                } else {
                                    assert!(
                                        exact_pixel.iter().all(|value| (0.0..=1.0).contains(value))
                                    );
                                    assert!(
                                        table_pixel.iter().all(|value| (0.0..=1.0).contains(value))
                                    );
                                    if polarity == FilmPolarity::MonochromeNegative {
                                        assert_eq!(exact_pixel[0], exact_pixel[1]);
                                        assert_eq!(exact_pixel[1], exact_pixel[2]);
                                        assert_eq!(table_pixel[0], table_pixel[1]);
                                        assert_eq!(table_pixel[1], table_pixel[2]);
                                    }
                                    for channel in 0..3 {
                                        assert!(
                                            (exact_pixel[channel] - table_pixel[channel]).abs()
                                                < 2.0e-3
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn measurement_and_conversion_are_deterministic() {
    let (width, height, border) = (60, 40, 0.1);
    let pixels = synthetic_scan(width, height, border, FilmPolarity::ColorNegative);
    let options = MeasureOptions {
        border,
        ..MeasureOptions::default()
    };
    let first = measure_scan(&pixels, width, height, &options).unwrap();
    let second = measure_scan(&pixels, width, height, &options).unwrap();
    assert_eq!(first.base.map(f32::to_bits), second.base.map(f32::to_bits));
    assert_eq!(
        first.black.map(f32::to_bits),
        second.black.map(f32::to_bits)
    );
    assert_eq!(first.sample_count, second.sample_count);
    assert_eq!(
        first.density_range().map(f32::to_bits),
        second.density_range().map(f32::to_bits)
    );

    let settings = FilmSettings::default();
    let analysis_a = analyze(&first, &settings, &pixels, width, height).unwrap();
    let analysis_b = analyze(&second, &settings, &pixels, width, height).unwrap();
    assert_eq!(analysis_a, analysis_b);

    let converter = FilmConverter::new(analysis_a);
    let exact_a = converter.convert_scan_exact(&pixels);
    let exact_b = converter.convert_scan_exact(&pixels);
    assert_eq!(pixel_bits(&exact_a), pixel_bits(&exact_b));
    let tables_a = converter.build_tables().unwrap();
    let tables_b = converter.build_tables().unwrap();
    assert_eq!(tables_a, tables_b);
    let table_a = tables_a.convert_scan(&pixels);
    let table_b = tables_b.convert_scan(&pixels);
    assert_eq!(pixel_bits(&table_a), pixel_bits(&table_b));
}

#[test]
fn presets_roundtrip_all_film_fields() {
    let mut source = FilmSettings {
        polarity: FilmPolarity::MonochromeNegative,
        stock: Some("Acme 400".to_string()),
        preset: Some("Old Name".to_string()),
        border: 0.12,
        max_samples: 12_345,
        neutral: false,
        base_override: Some([0.8, 0.7, 0.6]),
        neutral_picker: Some(NormalizedPoint::new(0.25, 0.75)),
    };
    let original = source.clone();
    let preset = FilmPreset::from_settings("Acme 400 B&W", &source);
    assert_eq!(preset.name, "Acme 400 B&W");
    assert_eq!(preset.polarity, source.polarity);
    assert_eq!(preset.stock, source.stock);
    assert_eq!(preset.border, source.border);
    assert_eq!(preset.max_samples, source.max_samples);
    assert_eq!(preset.neutral, source.neutral);
    assert_eq!(preset.base_override, source.base_override);
    assert_eq!(preset.neutral_picker, source.neutral_picker);
    assert_eq!(source, original);

    let mut target = FilmSettings::default();
    preset.apply_to(&mut target);
    assert_eq!(target.polarity, source.polarity);
    assert_eq!(target.stock, source.stock);
    assert_eq!(target.preset, Some("Acme 400 B&W".to_string()));
    assert_eq!(target.border, source.border);
    assert_eq!(target.max_samples, source.max_samples);
    assert_eq!(target.neutral, source.neutral);
    assert_eq!(target.base_override, source.base_override);
    assert_eq!(target.neutral_picker, source.neutral_picker);

    let minimal = FilmPreset::from_settings(
        "Positive",
        &FilmSettings {
            polarity: FilmPolarity::Positive,
            ..FilmSettings::default()
        },
    );
    minimal.apply_to(&mut source);
    assert_eq!(source.polarity, FilmPolarity::Positive);
    assert_eq!(source.stock, None);
    assert_eq!(source.preset, Some("Positive".to_string()));
    assert_eq!(source.base_override, None);
    assert_eq!(source.neutral_picker, None);
    assert!(source.neutral);
}

#[test]
fn uniform_fog_absorption_is_removed_with_the_base() {
    let (width, height, border) = (60u32, 40u32, 0.1f32);
    let clean = synthetic_scan(width, height, border, FilmPolarity::ColorNegative);
    let fog_transmittance = [0.96f32, 0.92, 0.87];
    let fogged: Vec<[f32; 3]> = clean
        .iter()
        .map(|pixel| {
            [
                pixel[0] * fog_transmittance[0],
                pixel[1] * fog_transmittance[1],
                pixel[2] * fog_transmittance[2],
            ]
        })
        .collect();
    let options = MeasureOptions {
        border,
        ..MeasureOptions::default()
    };
    let clean_measurement = measure_scan(&clean, width, height, &options).unwrap();
    let fogged_measurement = measure_scan(&fogged, width, height, &options).unwrap();
    for (channel, &fog) in fog_transmittance.iter().enumerate() {
        almost_equal(
            fogged_measurement.base[channel],
            clean_measurement.base[channel] * fog,
            1.0e-6,
        );
        assert!(
            (fogged_measurement.density_range()[channel]
                - clean_measurement.density_range()[channel])
                .abs()
                < 1.0e-3
        );
    }
    let settings = FilmSettings {
        border,
        ..FilmSettings::default()
    };
    let clean_analysis = analyze(&clean_measurement, &settings, &clean, width, height).unwrap();
    let fogged_analysis = analyze(&fogged_measurement, &settings, &fogged, width, height).unwrap();
    let clean_converter = FilmConverter::new(clean_analysis);
    let fogged_converter = FilmConverter::new(fogged_analysis);
    for (clean_pixel, fogged_pixel) in clean.iter().zip(fogged.iter()) {
        let clean_output = clean_converter.convert_pixel_exact(*clean_pixel);
        let fogged_output = fogged_converter.convert_pixel_exact(*fogged_pixel);
        for channel in 0..3 {
            almost_equal(fogged_output[channel], clean_output[channel], 1.0e-3);
        }
    }
}

#[test]
fn monochrome_negative_balances_per_channel_density_and_returns_gray() {
    let analysis = FilmAnalysis {
        polarity: FilmPolarity::MonochromeNegative,
        base: [0.82, 0.76, 0.70],
        black: [0.10, 0.07, 0.05],
        neutral: true,
    };
    for target in [0.08f32, 0.30, 0.65, 0.95] {
        let sample = [
            analysis.base[0] / (1.0 + target * (analysis.base[0] / analysis.black[0] - 1.0)),
            analysis.base[1] / (1.0 + target * (analysis.base[1] / analysis.black[1] - 1.0)),
            analysis.base[2] / (1.0 + target * (analysis.base[2] / analysis.black[2] - 1.0)),
        ];
        let output = convert_sample_exact(&analysis, sample);
        assert_eq!(output[0], output[1]);
        assert_eq!(output[1], output[2]);
        almost_equal(output[0], target, 1.0e-5);
    }
}

const CHART_BASE: [f32; 3] = [0.90, 0.64, 0.34];
const CHART_BLACK: [f32; 3] = [0.08, 0.035, 0.018];
const APPROVED_CHART_TOLERANCE: f32 = 2.5e-3;
const APPROVED_FILM_TOLERANCE: f32 = 6.0e-3;
const CHART_PATCHES: [[f32; 3]; 16] = [
    [0.04, 0.04, 0.04],
    [0.10, 0.10, 0.10],
    [0.25, 0.25, 0.25],
    [0.50, 0.50, 0.50],
    [0.75, 0.75, 0.75],
    [0.92, 0.92, 0.92],
    [0.80, 0.18, 0.14],
    [0.15, 0.65, 0.20],
    [0.12, 0.25, 0.80],
    [0.80, 0.75, 0.12],
    [0.75, 0.25, 0.72],
    [0.12, 0.72, 0.76],
    [0.38, 0.22, 0.12],
    [0.55, 0.42, 0.30],
    [0.66, 0.55, 0.45],
    [1.00, 1.00, 1.00],
];

fn negative_sample_for(target: [f32; 3]) -> [f32; 3] {
    let mut sample = [0.0f32; 3];
    for channel in 0..3 {
        let ratio = CHART_BASE[channel] / CHART_BLACK[channel] - 1.0;
        sample[channel] = CHART_BASE[channel] / (1.0 + target[channel] * ratio);
    }
    sample
}

fn signed_noise(state: &mut u64) -> f32 {
    let unit = next_random(state) as f32 / u32::MAX as f32;
    unit * 2.0 - 1.0
}

fn synthetic_chart_scan(noise_amplitude: f32) -> Vec<[f32; 3]> {
    let (width, height, border) = (96u32, 72u32, 0.1f32);
    let bx = border_extent(width, border);
    let by = border_extent(height, border);
    let inner_width = width - bx * 2;
    let inner_height = height - by * 2;
    let columns = 4u32;
    let rows = 4u32;
    let mut state = 0x0c41_5ca1_e123_4567u64;
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let on_border = x < bx || x >= width - bx || y < by || y >= height - by;
            let mut sample = if on_border {
                CHART_BASE
            } else {
                let column = (((x - bx) * columns) / inner_width).min(columns - 1);
                let row = (((y - by) * rows) / inner_height).min(rows - 1);
                negative_sample_for(CHART_PATCHES[(row * columns + column) as usize])
            };
            if noise_amplitude > 0.0 {
                for channel in &mut sample {
                    *channel *= 1.0 + noise_amplitude * signed_noise(&mut state);
                }
            }
            pixels.push(sample);
        }
    }
    pixels
}

fn chart_patch_center(index: usize) -> (usize, usize) {
    let (width, height, border) = (96u32, 72u32, 0.1f32);
    let bx = border_extent(width, border) as usize;
    let by = border_extent(height, border) as usize;
    let inner_width = width as usize - bx * 2;
    let inner_height = height as usize - by * 2;
    let cell_width = inner_width / 4;
    let cell_height = inner_height / 4;
    let column = index % 4;
    let row = index / 4;
    (
        bx + column * cell_width + cell_width / 2,
        by + row * cell_height + cell_height / 2,
    )
}

#[test]
fn synthetic_chart_and_film_samples_pass_approved_tolerances() {
    for (noise, tolerance) in [
        (0.0_f32, APPROVED_CHART_TOLERANCE),
        (0.0015_f32, APPROVED_FILM_TOLERANCE),
    ] {
        let pixels = synthetic_chart_scan(noise);
        let (width, height, border) = (96u32, 72u32, 0.1f32);
        let measurement = measure_scan(
            &pixels,
            width,
            height,
            &MeasureOptions {
                border,
                ..MeasureOptions::default()
            },
        )
        .unwrap();
        let analysis = analyze(
            &measurement,
            &FilmSettings {
                border,
                ..FilmSettings::default()
            },
            &pixels,
            width,
            height,
        )
        .unwrap();
        let converter = FilmConverter::new(analysis);
        let tables = converter.build_tables().unwrap();
        for (index, expected) in CHART_PATCHES.iter().enumerate() {
            let (cx, cy) = chart_patch_center(index);
            let mut exact_average = [0.0f32; 3];
            let mut table_average = [0.0f32; 3];
            let mut count = 0.0f32;
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let x = (cx as isize + dx) as usize;
                    let y = (cy as isize + dy) as usize;
                    let sample = pixels[y * width as usize + x];
                    let exact = converter.convert_pixel_exact(sample);
                    let table = tables.convert_pixel(sample);
                    for channel in 0..3 {
                        exact_average[channel] += exact[channel];
                        table_average[channel] += table[channel];
                    }
                    count += 1.0;
                }
            }
            for channel in 0..3 {
                let exact_value = exact_average[channel] / count;
                let table_value = table_average[channel] / count;
                almost_equal(exact_value, expected[channel], tolerance);
                almost_equal(table_value, expected[channel], tolerance);
                almost_equal(exact_value, table_value, tolerance);
            }
        }
    }
}

#[test]
fn positive_synthetic_scan_across_density_ranges_passes_through() {
    let (width, height, border) = (80u32, 60u32, 0.1f32);
    let bx = border_extent(width, border);
    let by = border_extent(height, border);
    let inner_width = width - bx * 2;
    let inner_height = height - by * 2;
    let paper = [0.97, 0.95, 0.92];
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let on_border = x < bx || x >= width - bx || y < by || y >= height - by;
            if on_border {
                pixels.push(paper);
                continue;
            }
            let u = (x - bx) as f32 / (inner_width - 1) as f32;
            let v = (y - by) as f32 / (inner_height - 1) as f32;
            let density = 0.02 + 3.2 * u + 0.3 * v;
            let transmittance = 10.0_f32.powf(-density);
            pixels.push([
                transmittance,
                transmittance,
                transmittance * (0.85 + 0.15 * paper[2]),
            ]);
        }
    }
    let measurement = measure_scan(
        &pixels,
        width,
        height,
        &MeasureOptions {
            border,
            ..MeasureOptions::default()
        },
    )
    .unwrap();
    assert!(measurement.density_range().iter().all(|value| *value > 0.0));
    for neutral in [true, false] {
        let settings = FilmSettings {
            polarity: FilmPolarity::Positive,
            border,
            neutral,
            ..FilmSettings::default()
        };
        let analysis = analyze(&measurement, &settings, &pixels, width, height).unwrap();
        assert_eq!(analysis.polarity, FilmPolarity::Positive);
        let converter = FilmConverter::new(analysis.clone());
        let exact = converter.convert_scan_exact(&pixels);
        assert_eq!(convert_scan_exact(&analysis, &pixels), exact);
        for size in [64usize, DEFAULT_TABLE_SIZE] {
            let tables = FilmConverter::with_table_size(analysis.clone(), size)
                .unwrap()
                .build_tables()
                .unwrap();
            let tabled = tables.convert_scan(&pixels);
            for (input, (exact_pixel, table_pixel)) in
                pixels.iter().zip(exact.iter().zip(tabled.iter()))
            {
                assert_eq!(exact_pixel, input);
                assert_eq!(table_pixel, input);
                assert!(table_pixel.iter().all(|value| value.is_finite()));
            }
        }
    }
}

#[test]
fn negative_density_sweep_keeps_exact_table_agreement_and_monotonicity() {
    let analysis = FilmAnalysis {
        polarity: FilmPolarity::ColorNegative,
        base: [0.92, 0.68, 0.36],
        black: [0.05, 0.025, 0.012],
        neutral: true,
    };
    let converter = FilmConverter::new(analysis.clone());
    let tables = converter.build_tables().unwrap();
    let mut previous = [1.0f32; 3];
    for step in 0..=256 {
        let t = 1.0 - step as f32 / 256.0;
        let sample = [
            analysis.base[0] * t,
            analysis.base[1] * t,
            analysis.base[2] * t,
        ];
        let exact = converter.convert_pixel_exact(sample);
        let table = tables.convert_pixel(sample);
        for channel in 0..3 {
            assert!(exact[channel].is_finite());
            assert!((0.0..=1.0).contains(&exact[channel]));
            assert!((0.0..=1.0).contains(&table[channel]));
            assert!((exact[channel] - table[channel]).abs() < APPROVED_CHART_TOLERANCE);
            if step > 0 {
                assert!(
                    exact[channel] + 1.0e-6 >= previous[channel],
                    "output must rise as transmittance falls"
                );
            }
            previous[channel] = exact[channel];
        }
    }
}
