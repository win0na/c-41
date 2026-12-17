use c41_engine::frame::{LinearImage, Metadata};
use c41_engine::pipeline::{apply_reference_black_and_white, apply_reference_color_mixer};
use c41_engine::settings::{BlackAndWhiteMixer, ColorMixer, HslBand};

fn image(pixels: Vec<[f32; 3]>) -> LinearImage {
    LinearImage::new(pixels.len() as u32, 1, pixels, Metadata::default()).unwrap()
}

#[test]
fn color_mixer_default_and_black_and_white_disabled_are_identity() {
    let source = vec![[0.6, 0.2, 0.1], [0.5, 0.5, 0.5], [0.1, 0.4, 0.7]];
    let mut color = image(source.clone());
    apply_reference_color_mixer(&mut color, &ColorMixer::default());
    assert_eq!(color.pixels, source);
    let mut mono = image(source.clone());
    apply_reference_black_and_white(
        &mut mono,
        &BlackAndWhiteMixer {
            enabled: false,
            ..BlackAndWhiteMixer::default()
        },
    );
    assert_eq!(mono.pixels, source);
}

#[test]
fn color_mixer_is_deterministic_and_changes_color() {
    let source = vec![[0.6, 0.2, 0.1], [0.2, 0.5, 0.3]];
    let mixer = ColorMixer {
        red: HslBand {
            hue: 50.0,
            ..HslBand::default()
        },
        green: HslBand {
            saturation: -50.0,
            ..HslBand::default()
        },
        ..ColorMixer::default()
    };
    let mut first = image(source.clone());
    apply_reference_color_mixer(&mut first, &mixer);
    let mut second = image(source.clone());
    apply_reference_color_mixer(&mut second, &mixer);
    assert_eq!(first.pixels, second.pixels);
    assert_ne!(first.pixels, source);
}

#[test]
fn color_mixer_keeps_neutral_channels_equal() {
    let source = vec![[0.25, 0.25, 0.25], [0.8, 0.8, 0.8]];
    let mixer = ColorMixer {
        red: HslBand {
            saturation: 100.0,
            ..HslBand::default()
        },
        blue: HslBand {
            hue: -50.0,
            ..HslBand::default()
        },
        ..ColorMixer::default()
    };
    let mut adjusted = image(source);
    apply_reference_color_mixer(&mut adjusted, &mixer);
    for pixel in &adjusted.pixels {
        assert!((pixel[0] - pixel[1]).abs() < 1.0e-6);
        assert!((pixel[1] - pixel[2]).abs() < 1.0e-6);
    }
}

#[test]
fn black_and_white_is_deterministic_grayscale_and_uses_mixer() {
    let source = vec![[0.6, 0.3, 0.1], [0.2, 0.5, 0.7], [0.4, 0.4, 0.4]];
    let convert = BlackAndWhiteMixer {
        enabled: true,
        ..BlackAndWhiteMixer::default()
    };
    let mut first = image(source.clone());
    apply_reference_black_and_white(&mut first, &convert);
    let mut second = image(source.clone());
    apply_reference_black_and_white(&mut second, &convert);
    assert_eq!(first.pixels, second.pixels);
    for pixel in &first.pixels {
        assert!((pixel[0] - pixel[1]).abs() < 1.0e-6);
        assert!((pixel[1] - pixel[2]).abs() < 1.0e-6);
    }
    let mixed = BlackAndWhiteMixer {
        enabled: true,
        red: 100.0,
        blue: -50.0,
        ..BlackAndWhiteMixer::default()
    };
    let mut adjusted = image(source);
    apply_reference_black_and_white(&mut adjusted, &mixed);
    assert_ne!(adjusted.pixels, first.pixels);
    for pixel in &adjusted.pixels {
        assert!((pixel[0] - pixel[1]).abs() < 1.0e-6);
        assert!((pixel[1] - pixel[2]).abs() < 1.0e-6);
    }
}
