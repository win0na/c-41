use c41_engine::frame::{LinearImage, Metadata};
use c41_engine::pipeline::apply_reference_sharpening_noise;
use c41_engine::settings::{DetailSettings, NoiseReductionSettings, SharpeningSettings};

fn image(width: u32, height: u32, pixels: Vec<[f32; 3]>) -> LinearImage {
    LinearImage::new(width, height, pixels, Metadata::default()).unwrap()
}

fn luma(pixel: [f32; 3]) -> f32 {
    0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2]
}

fn max_difference(left: &[[f32; 3]], right: &[[f32; 3]]) -> f32 {
    left.iter()
        .zip(right)
        .flat_map(|(a, b)| (0..3).map(move |channel| (a[channel] - b[channel]).abs()))
        .fold(0.0, f32::max)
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

fn noisy_pixels(width: u32, height: u32) -> Vec<[f32; 3]> {
    let mut state = 0x1234_5678u32;
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for _ in 0..width * height {
        let mut pixel = [0.0f32; 3];
        for slot in &mut pixel {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let unit = (state >> 8) as f32 / 16_777_216.0;
            *slot = 0.5 + (unit - 0.5) * 0.05;
        }
        pixels.push(pixel);
    }
    pixels
}

fn chroma_spread(pixels: &[[f32; 3]]) -> f32 {
    pixels
        .iter()
        .map(|pixel| {
            let max = pixel[0].max(pixel[1]).max(pixel[2]);
            let min = pixel[0].min(pixel[1]).min(pixel[2]);
            max - min
        })
        .sum::<f32>()
        / pixels.len().max(1) as f32
}

#[test]
fn degenerate_and_uniform_inputs_are_safe_and_preserved() {
    let settings = DetailSettings::default();
    let mut empty = LinearImage {
        width: 0,
        height: 0,
        pixels: Vec::new(),
        metadata: Metadata::default(),
    };
    apply_reference_sharpening_noise(&mut empty, &settings);
    assert!(empty.pixels.is_empty());

    let mut uniform = image(8, 8, vec![[0.5, 0.5, 0.5]; 64]);
    let source = uniform.pixels.clone();
    apply_reference_sharpening_noise(&mut uniform, &settings);
    assert!(max_difference(&uniform.pixels, &source) < 1.0e-6);

    let mut sanitized = image(4, 4, vec![[f32::NAN, f32::NEG_INFINITY, 2.0]; 16]);
    apply_reference_sharpening_noise(&mut sanitized, &settings);
    assert!(
        sanitized
            .pixels
            .iter()
            .flatten()
            .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
    );
}

#[test]
fn capture_sharpening_is_edge_limited_and_deterministic() {
    let source = step_pixels(32, 32);
    let sharpening = DetailSettings {
        sharpening: SharpeningSettings {
            amount: 40.0,
            radius: 1.0,
            detail: 25.0,
            masking: 0.0,
            threshold: 0.0,
        },
        ..DetailSettings::default()
    };
    let mut first = image(32, 32, source.clone());
    apply_reference_sharpening_noise(&mut first, &sharpening);
    let mut second = image(32, 32, source.clone());
    apply_reference_sharpening_noise(&mut second, &sharpening);
    assert_eq!(first.pixels, second.pixels);
    assert!(max_difference(&first.pixels, &source) > 1.0e-5);
    let near_edge = 16 * 32 + 15;
    let far_edge = 16 * 32;
    let near_change = (first.pixels[near_edge][0] - source[near_edge][0]).abs();
    let far_change = (first.pixels[far_edge][0] - source[far_edge][0]).abs();
    assert!(near_change > 1.0e-3);
    assert!(far_change < near_change * 0.1);

    let mut fine = image(32, 32, source.clone());
    let detail = DetailSettings {
        sharpening: SharpeningSettings {
            amount: 80.0,
            radius: 1.5,
            detail: 60.0,
            masking: 0.0,
            threshold: 0.0,
        },
        ..DetailSettings::default()
    };
    apply_reference_sharpening_noise(&mut fine, &detail);
    assert!(max_difference(&fine.pixels, &first.pixels) > 1.0e-5);

    let mut masked = image(32, 32, source.clone());
    let mask_settings = DetailSettings {
        sharpening: SharpeningSettings {
            amount: 80.0,
            radius: 1.5,
            detail: 60.0,
            masking: 80.0,
            threshold: 0.0,
        },
        ..DetailSettings::default()
    };
    apply_reference_sharpening_noise(&mut masked, &mask_settings);
    assert_eq!(masked.pixels, masked.pixels);
    assert!(max_difference(&masked.pixels, &source) > 1.0e-5);
    let masked_far = (masked.pixels[far_edge][0] - source[far_edge][0]).abs();
    let masked_near = (masked.pixels[near_edge][0] - source[near_edge][0]).abs();
    assert!(masked_near > 1.0e-3);
    assert!(masked_far < masked_near * 0.1);
}

#[test]
fn noise_reduction_is_deterministic_and_preserves_edges() {
    let noisy = noisy_pixels(24, 24);
    let mut lum = image(24, 24, noisy.clone());
    let lum_settings = DetailSettings {
        noise_reduction: NoiseReductionSettings {
            luminance: 70.0,
            luminance_detail: 30.0,
            color: 0.0,
            color_detail: 0.0,
        },
        ..DetailSettings::default()
    };
    apply_reference_sharpening_noise(&mut lum, &lum_settings);
    let mut repeat = image(24, 24, noisy.clone());
    apply_reference_sharpening_noise(&mut repeat, &lum_settings);
    assert_eq!(lum.pixels, repeat.pixels);
    assert!(max_difference(&lum.pixels, &noisy) > 1.0e-5);

    let mut color = image(24, 24, noisy.clone());
    let color_settings = DetailSettings {
        noise_reduction: NoiseReductionSettings {
            luminance: 0.0,
            luminance_detail: 0.0,
            color: 70.0,
            color_detail: 30.0,
        },
        ..DetailSettings::default()
    };
    apply_reference_sharpening_noise(&mut color, &color_settings);
    assert!(chroma_spread(&color.pixels) < chroma_spread(&noisy));
    assert!(
        lum.pixels
            .iter()
            .chain(color.pixels.iter())
            .flatten()
            .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
    );

    let edge = step_pixels(24, 24);
    let mut edge_out = image(24, 24, edge.clone());
    apply_reference_sharpening_noise(
        &mut edge_out,
        &DetailSettings {
            noise_reduction: NoiseReductionSettings {
                luminance: 70.0,
                luminance_detail: 30.0,
                color: 50.0,
                color_detail: 30.0,
            },
            ..DetailSettings::default()
        },
    );
    let left = edge_out.pixels[12 * 24 + 4][0];
    let right = edge_out.pixels[12 * 24 + 20][0];
    assert!(luma([left, left, left]) < 0.35);
    assert!(luma([right, right, right]) > 0.65);
}
