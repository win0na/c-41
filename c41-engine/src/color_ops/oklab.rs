//! Perceptual color math shared by the color operations.
//!
//! The working frame is linear ProPhoto RGB with D50 white. Hue-dependent
//! operations convert through linear sRGB (D50-adapted by the ICC matrices in
//! `color::NamedSpace`) into Oklab and OKLCH. All intermediate math runs in
//! `f64`; only the public boundaries cast to `f32`.

use crate::color::NamedSpace;

/// OKLCH hue centers for the eight Color Mixer bands, in degrees.
///
/// The centers are the OKLCH hues of the corresponding pure sRGB primaries and
/// secondaries (red, orange, yellow, green, aqua, blue, purple, magenta). They
/// wrap around the hue circle from magenta back to red.
pub(super) const BAND_CENTERS: [f64; 8] = [
    29.233_885,  // red
    52.775_738,  // orange
    109.769_232, // yellow
    142.495_339, // green
    194.768_948, // aqua
    264.052_021, // blue
    293.774_045, // purple
    328.363_418, // magenta
];

/// Converts an `f32` pixel to finite `f64`, mapping non-finite values to zero.
pub(super) fn sanitize_to_f64(pixel: [f32; 3]) -> [f64; 3] {
    pixel.map(sanitize_component)
}

pub(super) fn sanitize_component(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        0.0
    }
}

/// Converts finite `f64` channels back to `f32`, saturating only at the finite
/// `f32` limits so HDR and negative working values survive.
pub(super) fn to_f32_finite(values: [f64; 3]) -> [f32; 3] {
    let limit = f64::from(f32::MAX);
    values.map(|value| {
        if !value.is_finite() {
            0.0
        } else {
            value.clamp(-limit, limit) as f32
        }
    })
}

/// Clamps a slider value to `lo..=hi`; non-finite values become zero.
pub(super) fn clamp_slider(value: f32, lo: f64, hi: f64) -> f64 {
    if value.is_finite() {
        f64::from(value).clamp(lo, hi)
    } else {
        0.0
    }
}

pub(super) fn mat_vec(matrix: [[f64; 3]; 3], vector: [f64; 3]) -> [f64; 3] {
    [
        matrix[0][0] * vector[0] + matrix[0][1] * vector[1] + matrix[0][2] * vector[2],
        matrix[1][0] * vector[0] + matrix[1][1] * vector[1] + matrix[1][2] * vector[2],
        matrix[2][0] * vector[0] + matrix[2][1] * vector[1] + matrix[2][2] * vector[2],
    ]
}

pub(super) fn mat_mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut result = [[0.0f64; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            result[row][column] =
                a[row][0] * b[0][column] + a[row][1] * b[1][column] + a[row][2] * b[2][column];
        }
    }
    result
}

/// Quintic smootherstep with zero first and second derivatives at both ends.
pub(super) fn smootherstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (6.0 * t - 15.0) + 10.0)
}

/// Maps `x` across `edges.0..=edges.1` with a quintic smootherstep.
pub(super) fn smoothstep_edges(edge0: f64, edge1: f64, x: f64) -> f64 {
    if (edge1 - edge0).abs() <= f64::EPSILON {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    smootherstep((x - edge0) / (edge1 - edge0))
}

/// Normalizes an angle in degrees to `0..360`.
pub(super) fn normalize_hue(hue: f64) -> f64 {
    if hue.is_finite() {
        hue.rem_euclid(360.0)
    } else {
        0.0
    }
}

/// Shortest circular distance between two hues in degrees, in `0..=180`.
pub(super) fn hue_distance_deg(a: f64, b: f64) -> f64 {
    let delta = (normalize_hue(a) - normalize_hue(b) + 180.0).rem_euclid(360.0) - 180.0;
    delta.abs()
}

/// Smooth, cyclic partition-of-unity weights for the eight Color Mixer bands.
///
/// The hue circle is split into eight arcs between adjacent band centers. A
/// quintic smootherstep blends the two bands bracketing the hue, so the weights
/// are C2 continuous at every band center and across the hue wrap. The weights
/// always sum to one in `f64`.
pub(super) fn band_weights(hue_deg: f64) -> [f64; 8] {
    let mut weights = [0.0f64; 8];
    let hue = normalize_hue(hue_deg);
    for index in 0..8 {
        let start = BAND_CENTERS[index];
        let end = if index == 7 {
            BAND_CENTERS[0] + 360.0
        } else {
            BAND_CENTERS[index + 1]
        };
        let mut adjusted = hue;
        if adjusted < start {
            adjusted += 360.0;
        }
        if adjusted >= start && adjusted < end {
            let t = (adjusted - start) / (end - start);
            let blend = smootherstep(t);
            weights[index] = 1.0 - blend;
            weights[(index + 1) % 8] = blend;
            return weights;
        }
    }
    // At the red center exactly (hue == start of arc 0), the loop above matches.
    // This fallback only guards floating point edge cases.
    weights[0] = 1.0;
    weights
}

/// Converts linear working ProPhoto RGB (D50) to Oklab in `f64`.
pub(super) fn rgb_to_oklab(rgb: [f64; 3]) -> [f64; 3] {
    let xyz_d50 = mat_vec(NamedSpace::ProPhoto.rgb_to_xyz_d50(), rgb);
    let linear_srgb = mat_vec(NamedSpace::Srgb.xyz_d50_to_rgb(), xyz_d50);

    let l = 0.412_221_470_8 * linear_srgb[0]
        + 0.536_332_536_3 * linear_srgb[1]
        + 0.051_445_992_9 * linear_srgb[2];
    let m = 0.211_903_498_2 * linear_srgb[0]
        + 0.680_699_545_1 * linear_srgb[1]
        + 0.107_396_956_6 * linear_srgb[2];
    let s = 0.088_302_461_9 * linear_srgb[0]
        + 0.281_718_837_6 * linear_srgb[1]
        + 0.629_978_700_5 * linear_srgb[2];

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    [
        0.210_454_255_3 * l_ + 0.793_617_785_0 * m_ - 0.004_072_046_8 * s_,
        1.977_998_495_1 * l_ - 2.428_592_205_0 * m_ + 0.450_593_709_9 * s_,
        0.025_904_037_1 * l_ + 0.782_771_766_2 * m_ - 0.808_675_766_0 * s_,
    ]
}

/// Converts Oklab back to linear working ProPhoto RGB (D50) in `f64`.
pub(super) fn oklab_to_rgb(lab: [f64; 3]) -> [f64; 3] {
    let l_ = lab[0] + 0.396_337_777_4 * lab[1] + 0.215_803_757_3 * lab[2];
    let m_ = lab[0] - 0.105_561_345_8 * lab[1] - 0.063_854_172_8 * lab[2];
    let s_ = lab[0] - 0.089_484_177_5 * lab[1] - 1.291_485_548_0 * lab[2];

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    let linear_srgb = [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s,
    ];

    let xyz_d50 = mat_vec(NamedSpace::Srgb.rgb_to_xyz_d50(), linear_srgb);
    mat_vec(NamedSpace::ProPhoto.xyz_d50_to_rgb(), xyz_d50)
}

/// Splits Oklab into lightness, chroma, and hue in degrees.
pub(super) fn oklab_to_oklch(lab: [f64; 3]) -> (f64, f64, f64) {
    let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    let hue = if chroma > 1e-12 {
        normalize_hue(lab[2].atan2(lab[1]).to_degrees())
    } else {
        0.0
    };
    (lab[0], chroma, hue)
}

/// Builds Oklab from lightness, chroma, and hue in degrees.
pub(super) fn oklch_to_oklab(lightness: f64, chroma: f64, hue_deg: f64) -> [f64; 3] {
    let radians = normalize_hue(hue_deg).to_radians();
    [lightness, chroma * radians.cos(), chroma * radians.sin()]
}
