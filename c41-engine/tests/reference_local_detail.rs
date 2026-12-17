use c41_engine::frame::{LinearImage, Metadata};
use c41_engine::pipeline::apply_reference_local_detail;
use c41_engine::settings::DetailSettings;

fn image(width: u32, height: u32, pixels: Vec<[f32; 3]>) -> LinearImage {
    LinearImage::new(width, height, pixels, Metadata::default()).unwrap()
}

fn step_pixels(width: u32, height: u32) -> Vec<[f32; 3]> {
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for _y in 0..height {
        for x in 0..width {
            let value = if x < width / 2 { 0.25 } else { 0.75 };
            pixels.push([value, value, value]);
        }
    }
    pixels
}

fn gradient_pixels(width: u32, height: u32) -> Vec<[f32; 3]> {
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let fx = x as f32 / width.max(1) as f32;
            let fy = y as f32 / height.max(1) as f32;
            pixels.push([0.1 + 0.7 * fx, 0.15 + 0.6 * fy, 0.2 + 0.5 * (fx + fy)]);
        }
    }
    pixels
}

fn luma_mean(pixels: &[[f32; 3]]) -> f32 {
    let total: f32 = pixels
        .iter()
        .map(|pixel| 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2])
        .sum();
    total / pixels.len() as f32
}

fn max_abs_difference(left: &[[f32; 3]], right: &[[f32; 3]]) -> f32 {
    left.iter()
        .zip(right)
        .flat_map(|(a, b)| (0..3).map(move |channel| (a[channel] - b[channel]).abs()))
        .fold(0.0, f32::max)
}

#[test]
fn default_detail_is_exact_no_op() {
    let source = gradient_pixels(17, 13);
    let mut result = image(17, 13, source.clone());
    apply_reference_local_detail(&mut result, &DetailSettings::default());
    assert_eq!(result.pixels, source);
}

#[test]
fn nonzero_detail_is_deterministic() {
    let source = step_pixels(32, 32);
    let settings = DetailSettings {
        texture: 35.0,
        clarity: -25.0,
        dehaze: 30.0,
        ..DetailSettings::default()
    };
    let mut first = image(32, 32, source.clone());
    apply_reference_local_detail(&mut first, &settings);
    let mut second = image(32, 32, source.clone());
    apply_reference_local_detail(&mut second, &settings);
    assert_eq!(first.pixels, second.pixels);
    assert_ne!(first.pixels, source);
}

#[test]
fn texture_and_clarity_respond_to_both_signs() {
    let source = step_pixels(32, 32);
    for (name, positive) in [
        (
            "texture",
            DetailSettings {
                texture: 50.0,
                ..DetailSettings::default()
            },
        ),
        (
            "clarity",
            DetailSettings {
                clarity: 50.0,
                ..DetailSettings::default()
            },
        ),
    ] {
        let mut plus = image(32, 32, source.clone());
        apply_reference_local_detail(&mut plus, &positive);
        let negative = DetailSettings {
            texture: -positive.texture,
            clarity: -positive.clarity,
            ..DetailSettings::default()
        };
        let mut minus = image(32, 32, source.clone());
        apply_reference_local_detail(&mut minus, &negative);
        assert!(
            max_abs_difference(&plus.pixels, &source) > 1.0e-3,
            "{name} positive did not change the image"
        );
        assert!(
            max_abs_difference(&minus.pixels, &source) > 1.0e-3,
            "{name} negative did not change the image"
        );
        assert!(
            max_abs_difference(&plus.pixels, &minus.pixels) > 1.0e-3,
            "{name} signs produced the same image"
        );
        for pixel in plus.pixels.iter().chain(&minus.pixels) {
            assert!(pixel.iter().all(|value| value.is_finite()));
            assert!(pixel.iter().all(|value| (0.0..=1.0).contains(value)));
        }
    }
}

#[test]
fn dehaze_darkens_positive_and_lifts_negative() {
    let source = vec![[0.5, 0.5, 0.5]; 8 * 8];
    let mut plus = image(8, 8, source.clone());
    apply_reference_local_detail(
        &mut plus,
        &DetailSettings {
            dehaze: 50.0,
            ..DetailSettings::default()
        },
    );
    let mut minus = image(8, 8, source.clone());
    apply_reference_local_detail(
        &mut minus,
        &DetailSettings {
            dehaze: -50.0,
            ..DetailSettings::default()
        },
    );
    let base = luma_mean(&source);
    assert!(luma_mean(&plus.pixels) < base - 0.02);
    assert!(luma_mean(&minus.pixels) > base + 0.02);
    assert!(
        max_abs_difference(&plus.pixels, &minus.pixels) > 0.02,
        "dehaze signs did not separate"
    );
}
