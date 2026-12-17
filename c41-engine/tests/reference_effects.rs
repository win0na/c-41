use c41_engine::frame::{LinearImage, Metadata};
use c41_engine::pipeline::apply_reference_effects;
use c41_engine::settings::{EffectsSettings, GrainSettings, VignetteSettings};

fn image(width: u32, height: u32, pixels: Vec<[f32; 3]>) -> LinearImage {
    LinearImage::new(width, height, pixels, Metadata::default()).expect("valid image")
}

fn mean_absolute_change(before: &LinearImage, after: &LinearImage) -> f64 {
    let total: f64 = before
        .pixels
        .iter()
        .zip(&after.pixels)
        .flat_map(|(left, right)| {
            left.iter()
                .zip(right)
                .map(|(a, b)| f64::from((a - b).abs()))
        })
        .sum();
    total / (before.pixels.len() * 3) as f64
}

fn reference_grain() -> GrainSettings {
    GrainSettings {
        enabled: true,
        amount: 50.0,
        size: 30.0,
        roughness: 45.0,
        ..GrainSettings::default()
    }
}

fn reference_vignette() -> VignetteSettings {
    VignetteSettings {
        amount: -50.0,
        midpoint: 40.0,
        roundness: 20.0,
        feather: 70.0,
        highlights: 25.0,
    }
}

#[test]
fn default_reference_effects_are_exact_noop() {
    let original = image(
        5,
        2,
        vec![
            [0.0, 0.0, 0.0],
            [0.02, 0.05, 0.09],
            [0.4, 0.3, 0.2],
            [0.8, 0.9, 1.0],
            [1.0, 1.0, 1.0],
            [0.18, 0.18, 0.18],
            [0.0, 1.0, 0.5],
            [0.7, 0.2, 0.1],
            [0.01, 0.01, 0.01],
            [0.5, 0.5, 0.5],
        ],
    );
    let mut rendered = original.clone();

    apply_reference_effects(&mut rendered, &EffectsSettings::default());

    assert_eq!(rendered.width, original.width);
    assert_eq!(rendered.height, original.height);
    assert_eq!(rendered.pixels, original.pixels);
    assert_eq!(rendered.metadata, original.metadata);

    let mut disabled_grain = original.clone();
    let settings = EffectsSettings {
        grain: GrainSettings {
            enabled: false,
            amount: 80.0,
            ..GrainSettings::default()
        },
        ..EffectsSettings::default()
    };
    apply_reference_effects(&mut disabled_grain, &settings);
    assert_eq!(disabled_grain.pixels, original.pixels);

    let mut zero_amount = original.clone();
    let settings = EffectsSettings {
        grain: GrainSettings {
            enabled: true,
            amount: 0.0,
            ..GrainSettings::default()
        },
        ..EffectsSettings::default()
    };
    apply_reference_effects(&mut zero_amount, &settings);
    assert_eq!(zero_amount.pixels, original.pixels);
}

#[test]
fn grain_is_deterministic_and_scales_with_amount() {
    let width = 96;
    let height = 48;
    let pixels: Vec<[f32; 3]> = (0..width * height)
        .map(|index| {
            let x = (index % width) as f32 / (width - 1) as f32;
            let value = 0.05 + 0.9 * x;
            [value, value, value]
        })
        .collect();
    let source = image(width, height, pixels);
    let settings = EffectsSettings {
        grain: reference_grain(),
        ..EffectsSettings::default()
    };

    let mut first = source.clone();
    let mut second = source.clone();
    apply_reference_effects(&mut first, &settings);
    apply_reference_effects(&mut second, &settings);
    assert_eq!(first.pixels, second.pixels);
    assert_ne!(first.pixels, source.pixels);

    let low_settings = EffectsSettings {
        grain: GrainSettings {
            amount: 20.0,
            ..reference_grain()
        },
        ..EffectsSettings::default()
    };
    let high_settings = EffectsSettings {
        grain: GrainSettings {
            amount: 90.0,
            ..reference_grain()
        },
        ..EffectsSettings::default()
    };
    let mut low = source.clone();
    let mut high = source.clone();
    apply_reference_effects(&mut low, &low_settings);
    apply_reference_effects(&mut high, &high_settings);
    let low_change = mean_absolute_change(&source, &low);
    let high_change = mean_absolute_change(&source, &high);
    assert!(low_change > 0.0);
    assert!(high_change > low_change * 2.0);

    let mut black = image(4, 4, vec![[0.0, 0.0, 0.0]; 16]);
    apply_reference_effects(&mut black, &settings);
    for pixel in &black.pixels {
        assert_eq!(*pixel, [0.0, 0.0, 0.0]);
    }
}

#[test]
fn vignette_darkens_edges_more_than_center() {
    let width = 129;
    let height = 65;
    let midtone = [0.4, 0.38, 0.36];
    let mut rendered = image(width, height, vec![midtone; (width * height) as usize]);
    let settings = EffectsSettings {
        vignette: reference_vignette(),
        ..EffectsSettings::default()
    };

    apply_reference_effects(&mut rendered, &settings);

    let center = rendered.pixel(width / 2, height / 2).expect("center");
    let left_edge = rendered.pixel(0, height / 2).expect("left edge");
    let right_edge = rendered.pixel(width - 1, height / 2).expect("right edge");
    let corner = rendered.pixel(0, 0).expect("corner");
    assert!(center[0] > left_edge[0]);
    assert!(center[0] > right_edge[0]);
    assert!(left_edge[0] < midtone[0]);
    assert!(right_edge[0] < midtone[0]);
    assert!(corner[0] < left_edge[0]);
    for pixel in &rendered.pixels {
        assert!(pixel.iter().all(|value| value.is_finite()));
        assert!(pixel.iter().all(|value| (0.0..=1.0).contains(value)));
    }
}

#[test]
fn effects_keep_pixels_finite_and_in_range_for_extreme_settings() {
    let mut pixels = Vec::new();
    for y in 0..9 {
        for x in 0..17 {
            let value = (x * 17 + y * 3) as f32 / 160.0;
            pixels.push([value, value * 0.8, value * 0.6]);
        }
    }
    pixels[0] = [0.0, 0.0, 0.0];
    pixels[1] = [1.0, 1.0, 1.0];
    pixels[2] = [f32::NAN, 0.25, 0.5];
    let source = image(17, 9, pixels);

    let settings = EffectsSettings {
        grain: GrainSettings {
            enabled: true,
            amount: 100.0,
            size: 100.0,
            roughness: 100.0,
            ..GrainSettings::default()
        },
        vignette: VignetteSettings {
            amount: -100.0,
            midpoint: 0.0,
            roundness: -100.0,
            feather: 0.0,
            highlights: 100.0,
        },
        ..EffectsSettings::default()
    };
    let mut rendered = source.clone();
    apply_reference_effects(&mut rendered, &settings);
    for pixel in &rendered.pixels {
        assert!(pixel.iter().all(|value| value.is_finite()));
        assert!(pixel.iter().all(|value| (0.0..=1.0).contains(value)));
    }
    assert!(rendered.pixels[0].iter().all(|value| *value == 0.0));

    let mut positive = image(17, 9, vec![[0.25, 0.35, 0.45]; 17 * 9]);
    let settings = EffectsSettings {
        vignette: VignetteSettings {
            amount: 100.0,
            ..reference_vignette()
        },
        ..EffectsSettings::default()
    };
    apply_reference_effects(&mut positive, &settings);
    for pixel in &positive.pixels {
        assert!(pixel.iter().all(|value| value.is_finite()));
        assert!(pixel.iter().all(|value| (0.0..=1.0).contains(value)));
    }
}

#[test]
fn single_pixel_image_is_safe_for_active_effects() {
    let settings = EffectsSettings {
        grain: reference_grain(),
        vignette: reference_vignette(),
        ..EffectsSettings::default()
    };
    let mut rendered = image(1, 1, vec![[0.5, 0.5, 0.5]]);
    apply_reference_effects(&mut rendered, &settings);
    let pixel = rendered.pixels[0];
    assert!(pixel.iter().all(|value| value.is_finite()));
    assert!(pixel.iter().all(|value| (0.0..=1.0).contains(value)));
}
