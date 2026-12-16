use c41_engine::dust::{
    DustKind, DustSpot, DustSuggestionImport, apply_infrared_cleanup, apply_suggestions,
    detect_dust,
};
use c41_engine::effects::apply_effects;
use c41_engine::frame::{LinearImage, Metadata, NormalizedPoint};
use c41_engine::settings::{EffectsSettings, GlowSettings, GrainSettings, VignetteSettings};

fn gray_image(width: u32, height: u32, value: f32) -> LinearImage {
    LinearImage::new(
        width,
        height,
        vec![[value, value, value]; width as usize * height as usize],
        Metadata::default(),
    )
    .unwrap()
}

#[test]
fn dust_and_infrared_clean_plates_report_no_false_positives() {
    let clean = gray_image(48, 48, 0.5);
    assert!(detect_dust(&clean, 0.1).unwrap().spots.is_empty());

    let mut scene = gray_image(64, 64, 0.9);
    for y in 0..64 {
        for x in 20..64 {
            let value = 0.15 + 0.22 * (x - 20) as f32 / 44.0;
            scene.pixels[y * 64 + x] = [value, value, value];
        }
    }
    assert!(detect_dust(&scene, 0.15).unwrap().spots.is_empty());

    let clean_infrared = gray_image(48, 48, 0.9);
    let (unchanged, count) = apply_infrared_cleanup(&clean, &clean_infrared, 0.15).unwrap();
    assert_eq!(count, 0);
    assert_eq!(unchanged, clean);

    let mut stepped_infrared = gray_image(48, 48, 0.9);
    for y in 0..48 {
        for x in 24..48 {
            stepped_infrared.pixels[y * 48 + x] = [0.15, 0.15, 0.15];
        }
    }
    let (unchanged, count) = apply_infrared_cleanup(&clean, &stepped_infrared, 0.15).unwrap();
    assert_eq!(count, 0);
    assert_eq!(unchanged, clean);
}

#[test]
fn dust_scratch_infrared_and_imports_are_repeatable() {
    let mut image = gray_image(64, 64, 0.5);
    for y in 10..13 {
        for x in 12..15 {
            image.pixels[y * 64 + x] = [0.95, 0.95, 0.95];
        }
    }
    for x in 30..52 {
        image.pixels[42 * 64 + x] = [0.95, 0.95, 0.95];
        image.pixels[43 * 64 + x] = [0.95, 0.95, 0.95];
    }
    let first = detect_dust(&image, 0.15).unwrap();
    let second = detect_dust(&image, 0.15).unwrap();
    assert_eq!(first, second);
    assert!(first.spots.iter().any(|spot| spot.kind == DustKind::Spot));
    assert!(
        first
            .spots
            .iter()
            .any(|spot| spot.kind == DustKind::Scratch)
    );

    let spot = DustSpot {
        center: NormalizedPoint::new(0.5, 0.5),
        radius: 0.08,
        strength: 1.0,
        kind: DustKind::Spot,
    };
    let import = DustSuggestionImport::new("owned-model-v1", vec![spot.clone()]);
    let applied_a = import.apply(&image).unwrap();
    let applied_b = import.apply(&image).unwrap();
    assert_eq!(applied_a, applied_b);
    assert_eq!(applied_a, apply_suggestions(&image, &[spot]).unwrap());

    let color = gray_image(64, 64, 0.6);
    let mut infrared = gray_image(64, 64, 0.9);
    for y in 28..34 {
        for x in 28..34 {
            infrared.pixels[y * 64 + x] = [0.05, 0.05, 0.05];
        }
    }
    let cleaned_a = apply_infrared_cleanup(&color, &infrared, 0.2).unwrap();
    let cleaned_b = apply_infrared_cleanup(&color, &infrared, 0.2).unwrap();
    assert!(cleaned_a.1 >= 36, "count={}", cleaned_a.1);
    assert_eq!(cleaned_a, cleaned_b);
    assert!(cleaned_a.0.pixels[30 * 64 + 30][0] > 0.5);
}

#[test]
fn grain_and_film_effects_are_clean_plate_safe_and_repeatable() {
    let clean = gray_image(32, 32, 0.4);
    let settings = EffectsSettings {
        grain: GrainSettings {
            enabled: true,
            preserve: true,
            amount: 35.0,
            size: 25.0,
            roughness: 60.0,
        },
        vignette: VignetteSettings {
            amount: 25.0,
            midpoint: 50.0,
            roundness: 0.0,
            feather: 50.0,
            highlights: 20.0,
        },
        glow: GlowSettings {
            glow: 20.0,
            bloom: 15.0,
            halation: 10.0,
        },
    };
    let first = apply_effects(&clean, &settings).unwrap();
    let second = apply_effects(&clean, &settings).unwrap();
    assert_eq!(first, second);
    assert_ne!(first, clean);
    assert_eq!(first.metadata, clean.metadata);
    assert!(first.pixels.iter().flatten().all(|value| value.is_finite()));

    assert_eq!(
        apply_effects(&clean, &EffectsSettings::default()).unwrap(),
        clean
    );

    let mut noisy = clean.clone();
    for (index, pixel) in noisy.pixels.iter_mut().enumerate() {
        let offset = if index % 2 == 0 { 0.08 } else { -0.08 };
        pixel[0] += offset;
        pixel[1] += offset;
        pixel[2] += offset;
    }
    let unpreserved = apply_effects(
        &noisy,
        &EffectsSettings {
            grain: GrainSettings {
                preserve: false,
                ..settings.grain.clone()
            },
            ..EffectsSettings::default()
        },
    )
    .unwrap();
    let preserved = apply_effects(
        &noisy,
        &EffectsSettings {
            grain: settings.grain.clone(),
            ..EffectsSettings::default()
        },
    )
    .unwrap();
    let change = |output: &LinearImage| -> f32 {
        output
            .pixels
            .iter()
            .zip(noisy.pixels.iter())
            .map(|(out, source)| (out[0] - source[0]).abs())
            .sum::<f32>()
            / output.pixels.len() as f32
    };
    assert!(change(&preserved) > 0.0);
    assert!(change(&preserved) < change(&unpreserved));

    let safe = EffectsSettings {
        grain: GrainSettings {
            enabled: true,
            preserve: true,
            amount: f32::NAN,
            size: f32::NAN,
            roughness: f32::NAN,
        },
        vignette: VignetteSettings {
            amount: f32::NAN,
            midpoint: f32::NAN,
            roundness: f32::NAN,
            feather: f32::NAN,
            highlights: f32::NAN,
        },
        glow: GlowSettings {
            glow: f32::NAN,
            bloom: f32::NAN,
            halation: f32::NAN,
        },
    };
    assert_eq!(apply_effects(&clean, &safe).unwrap(), clean);
}
