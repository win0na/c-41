//! Tone and curve math.
//!
//! The foundation exposes linear exposure scaling. Later stages add the PV6
//! base tone map, curves, levels, auto tone, and clipping analysis.

/// Converts exposure stops to a linear gain.
pub fn exposure_gain(exposure: f32) -> f32 {
    exposure.exp2()
}

/// Applies exposure in stops to one scene-referred linear RGB pixel.
pub fn apply_exposure_pixel(pixel: [f32; 3], exposure: f32) -> [f32; 3] {
    let gain = exposure_gain(exposure);
    [pixel[0] * gain, pixel[1] * gain, pixel[2] * gain]
}

/// Applies the base-tone pass to a tile of linear RGB pixels.
pub fn apply_base_tone_tile(input: &[[f32; 3]], exposure: f32) -> Vec<[f32; 3]> {
    let gain = exposure_gain(exposure);
    input
        .iter()
        .map(|pixel| [pixel[0] * gain, pixel[1] * gain, pixel[2] * gain])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposure_scales_linear_light() {
        assert_eq!(exposure_gain(0.0), 1.0);
        assert!((exposure_gain(1.0) - 2.0).abs() < 1.0e-6);
        let out = apply_base_tone_tile(&[[0.25, 0.5, 1.0]], -1.0)[0];
        assert!((out[0] - 0.125).abs() < 1.0e-6);
        assert!((out[1] - 0.25).abs() < 1.0e-6);
        assert!((out[2] - 0.5).abs() < 1.0e-6);
    }
}
