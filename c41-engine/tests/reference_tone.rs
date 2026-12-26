use c41_engine::frame::{LinearImage, Metadata};
use c41_engine::pipeline::apply_reference_tone_model;
use c41_engine::settings::{
    CurvePoint, CurvesSettings, ParametricCurve, PointCurves, ToneSettings,
};

fn image(pixels: Vec<[f32; 3]>) -> LinearImage {
    let width = pixels.len() as u32;
    LinearImage::new(width, 1, pixels, Metadata::default()).expect("valid image")
}

fn neutral_ramp() -> LinearImage {
    image(vec![
        [0.0, 0.0, 0.0],
        [0.02, 0.02, 0.02],
        [0.1, 0.1, 0.1],
        [0.35, 0.35, 0.35],
        [0.75, 0.75, 0.75],
        [1.0, 1.0, 1.0],
    ])
}

#[test]
fn default_reference_tone_settings_are_identity() {
    let original = image(vec![
        [0.0, 0.0, 0.0],
        [0.02, 0.05, 0.09],
        [0.4, 0.3, 0.2],
        [0.8, 0.9, 1.0],
    ]);
    let mut rendered = original.clone();

    apply_reference_tone_model(
        &mut rendered,
        &ToneSettings::default(),
        &CurvesSettings::default(),
    );

    assert_eq!(rendered.pixels, original.pixels);
    assert_eq!(rendered.metadata, original.metadata);
}

#[test]
fn reference_tone_render_is_deterministic() {
    let tone = ToneSettings {
        exposure: 0.75,
        contrast: 25.0,
        ..ToneSettings::default()
    };
    let curves = CurvesSettings {
        point: PointCurves {
            master: vec![
                CurvePoint {
                    input: 0.0,
                    output: 0.0,
                },
                CurvePoint {
                    input: 0.5,
                    output: 0.6,
                },
                CurvePoint {
                    input: 1.0,
                    output: 1.0,
                },
            ],
            ..PointCurves::default()
        },
        ..CurvesSettings::default()
    };

    let mut first = neutral_ramp();
    let mut second = neutral_ramp();
    apply_reference_tone_model(&mut first, &tone, &curves);
    apply_reference_tone_model(&mut second, &tone, &curves);

    assert_eq!(first.pixels, second.pixels);
    let source = neutral_ramp();
    assert_ne!(first.pixels, source.pixels);
}

#[test]
fn exposure_changes_midtones_while_keeping_endpoints() {
    let tone = ToneSettings {
        exposure: 1.0,
        ..ToneSettings::default()
    };

    let mut rendered = neutral_ramp();
    apply_reference_tone_model(&mut rendered, &tone, &CurvesSettings::default());

    assert_eq!(rendered.pixels[0], [0.0, 0.0, 0.0]);
    assert_eq!(rendered.pixels[5], [1.0, 1.0, 1.0]);
    for pair in rendered.pixels.windows(2) {
        assert!(pair[0][0] <= pair[1][0]);
    }
    let ramp = neutral_ramp();
    for (index, pixel) in rendered.pixels.iter().enumerate().take(5).skip(1) {
        assert!(pixel[0] > ramp.pixels[index][0]);
    }
}

#[test]
fn point_curves_move_midtones_and_keep_black_and_white() {
    let mut curves = CurvesSettings::default();
    curves.point.master = vec![
        CurvePoint {
            input: 0.0,
            output: 0.0,
        },
        CurvePoint {
            input: 0.5,
            output: 0.65,
        },
        CurvePoint {
            input: 1.0,
            output: 1.0,
        },
    ];

    let mut lifted = image(vec![[0.0, 0.0, 0.0], [0.18, 0.18, 0.18], [1.0, 1.0, 1.0]]);
    apply_reference_tone_model(&mut lifted, &ToneSettings::default(), &curves);

    assert_eq!(lifted.pixels[0], [0.0, 0.0, 0.0]);
    assert_eq!(lifted.pixels[2], [1.0, 1.0, 1.0]);
    assert!(lifted.pixels[1][0] > 0.18);
    for pixel in &lifted.pixels {
        assert_eq!(pixel[0], pixel[1]);
        assert_eq!(pixel[1], pixel[2]);
    }
}

#[test]
fn positive_blacks_tint_shadow_black_and_parametric_controls_tone() {
    let tone = ToneSettings {
        blacks: 50.0,
        ..ToneSettings::default()
    };
    let mut shadow = image(vec![[0.0, 0.0, 0.0], [1.0e-5, 0.0, 0.0]]);
    apply_reference_tone_model(&mut shadow, &tone, &CurvesSettings::default());
    assert_eq!(shadow.pixels[0][0], 0.0);
    assert!(shadow.pixels[0][1] > 0.0);
    assert!(shadow.pixels[0][2] > 0.0);
    assert!(shadow.pixels[1][1] > 0.0);
    assert!(shadow.pixels[1][2] > 0.0);

    let curves = CurvesSettings {
        parametric: ParametricCurve {
            shadows: 25.0,
            darks: 15.0,
            lights: 10.0,
            highlights: -10.0,
        },
        ..CurvesSettings::default()
    };
    let mut parametric = image(vec![[0.2, 0.2, 0.2], [0.6, 0.6, 0.6]]);
    apply_reference_tone_model(&mut parametric, &ToneSettings::default(), &curves);
    let source = image(vec![[0.2, 0.2, 0.2], [0.6, 0.6, 0.6]]);
    assert_ne!(parametric.pixels, source.pixels);
    assert_eq!(parametric.pixels[0][0], parametric.pixels[0][1]);
    assert_eq!(parametric.pixels[1][0], parametric.pixels[1][2]);
}
