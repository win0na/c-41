//! White balance in linear working ProPhoto RGB with D50 white.
//!
//! The temperature and tint sliders are incremental relative controls in
//! `-100..=100` with `0` meaning no change. They map deterministically to a
//! source white point in Bradford cone response, then to a chromatic adaptation
//! matrix from that source white to D50:
//!
//! - Temperature `+100` selects the CIE 1931 Planckian chromaticity at
//!   `5000 K * exp(0.5)` (`~8243.6 K`), expressed relative to the Planckian
//!   chromaticity at `5000 K` and anchored on the D50 white `xy`
//!   `[0.3457, 0.3585]`. The Bradford cone ratio of that white to D50 is
//!   `r_plus`. A normalized temperature `s = temperature / 100` scales the
//!   source white cone response by `r_plus^s` componentwise.
//! - Tint `+100` shifts the D50 chromaticity in CIE 1960 `uv` along the
//!   normal to the Planckian locus toward green (the `+Duv` / green side by
//!   `0.03` in `uv`). The Bradford cone ratio of that white to D50 is
//!   `q_plus`. A normalized tint `t = tint / 100` scales the source white cone
//!   response by `q_plus^t`; adapting a greenish source back to D50 therefore
//!   produces a magenta shift in the image, and vice versa.
//! - The adaptation matrix scales Bradford cone responses from the source
//!   white to D50 and is conjugated into linear ProPhoto RGB. Because the
//!   source white cone ratios multiply as `r_plus^s q_plus^t`, opposite slider
//!   values invert the transform to rounding error.
//!
//! Positive temperature raises red relative to blue (warms the image). The
//! transform is a linear matrix applied without gamut clamping, so negative and
//! above-one HDR working values remain finite and keep their range.

use super::oklab::{clamp_slider, mat_mul, mat_vec, sanitize_to_f64, to_f32_finite};
use crate::color::{D50_XYZ, NamedSpace};
use crate::settings::WhiteBalanceSettings;

const CCT_NOMINAL: f64 = 5_000.0;
const TEMPERATURE_LOG_SCALE: f64 = 0.5;
const TINT_UV_SHIFT: f64 = 0.03;

const BRADFORD: [[f64; 3]; 3] = [
    [0.895_1, 0.266_4, -0.161_4],
    [-0.750_2, 1.713_5, 0.036_7],
    [0.038_9, -0.068_5, 1.029_6],
];

const BRADFORD_INVERSE: [[f64; 3]; 3] = [
    [0.986_992_9, -0.147_054_3, 0.159_962_7],
    [0.432_305_3, 0.518_360_3, 0.049_291_2],
    [-0.008_528_7, 0.040_042_8, 0.968_486_7],
];

/// Compiled white balance matrix in linear working RGB.
#[derive(Clone, Copy, Debug)]
pub(super) struct WhiteBalanceMatrix {
    matrix: [[f64; 3]; 3],
}

impl WhiteBalanceMatrix {
    /// Compiles settings into a matrix; neutral settings return `None`.
    pub(super) fn compile(settings: &WhiteBalanceSettings) -> Option<Self> {
        let temperature = clamp_slider(settings.temperature, -100.0, 100.0) / 100.0;
        let tint = clamp_slider(settings.tint, -100.0, 100.0) / 100.0;
        if temperature == 0.0 && tint == 0.0 {
            return None;
        }

        let temperature_ratio = temperature_ratio_plus();
        let tint_ratio = tint_ratio_plus();
        let mut scales = [0.0f64; 3];
        for index in 0..3 {
            let source_ratio =
                temperature_ratio[index].powf(temperature) * tint_ratio[index].powf(tint);
            scales[index] = 1.0 / source_ratio;
        }

        // Adaptation in XYZ: B^-1 * diag(scales) * B.
        let mut adaptation = [[0.0f64; 3]; 3];
        for row in 0..3 {
            for column in 0..3 {
                adaptation[row][column] = (0..3)
                    .map(|k| BRADFORD_INVERSE[row][k] * scales[k] * BRADFORD[k][column])
                    .sum();
            }
        }

        let prophoto_to_xyz = NamedSpace::ProPhoto.rgb_to_xyz_d50();
        let xyz_to_prophoto = NamedSpace::ProPhoto.xyz_d50_to_rgb();
        let matrix = mat_mul(xyz_to_prophoto, mat_mul(adaptation, prophoto_to_xyz));
        Some(Self { matrix })
    }

    pub(super) fn apply(&self, pixel: [f32; 3]) -> [f32; 3] {
        let rgb = sanitize_to_f64(pixel);
        to_f32_finite(mat_vec(self.matrix, rgb))
    }
}

/// Applies white balance to one linear working RGB pixel.
///
/// Input and output are linear ProPhoto RGB with D50 white. Values may be
/// negative or above one and are not clamped to a display range. Non-finite
/// input components are treated as zero; finite overflow saturates at the
/// finite `f32` limits. The slider mapping is documented on
/// [`apply_white_balance`](super::apply_white_balance).
pub fn white_balance_pixel(pixel: [f32; 3], settings: &WhiteBalanceSettings) -> [f32; 3] {
    match WhiteBalanceMatrix::compile(settings) {
        Some(matrix) => matrix.apply(pixel),
        None => to_f32_finite(sanitize_to_f64(pixel)),
    }
}

fn planckian_xy(cct: f64) -> [f64; 2] {
    let t = cct.clamp(1_667.0, 25_000.0);
    let x = if t <= 4_000.0 {
        -0.266_123_9e9 / (t * t * t) - 0.234_358_9e6 / (t * t) + 0.877_695_6e3 / t + 0.179_910
    } else {
        -3.025_846_9e9 / (t * t * t) + 2.107_037_9e6 / (t * t) + 0.222_634_7e3 / t + 0.240_390
    };
    let y = if t <= 2_222.0 {
        -1.106_381_4 * x * x * x - 1.348_110_20 * x * x + 2.185_558_32 * x - 0.202_196_83
    } else if t <= 4_000.0 {
        -0.954_947_6 * x * x * x - 1.374_185_93 * x * x + 2.091_370_15 * x - 0.167_488_67
    } else {
        3.081_758_0 * x * x * x - 5.873_386_70 * x * x + 3.751_129_97 * x - 0.370_014_83
    };
    [x, y]
}

fn xy_to_xyz(xy: [f64; 2]) -> [f64; 3] {
    let y = if xy[1].abs() < 1e-9 { 1e-9 } else { xy[1] };
    [xy[0] / y, 1.0, (1.0 - xy[0] - y) / y]
}

fn xy_to_uv(xy: [f64; 2]) -> [f64; 2] {
    let denominator = -2.0 * xy[0] + 12.0 * xy[1] + 3.0;
    [4.0 * xy[0] / denominator, 6.0 * xy[1] / denominator]
}

fn uv_to_xy(uv: [f64; 2]) -> [f64; 2] {
    let denominator = 2.0 * uv[0] - 8.0 * uv[1] + 4.0;
    [3.0 * uv[0] / denominator, 2.0 * uv[1] / denominator]
}

fn cone_responses(xyz: [f64; 3]) -> [f64; 3] {
    mat_vec(BRADFORD, xyz)
}

fn ratio_to_d50(source_xyz: [f64; 3]) -> [f64; 3] {
    let source = cone_responses(source_xyz);
    let destination = cone_responses(D50_XYZ);
    [
        source[0] / destination[0],
        source[1] / destination[1],
        source[2] / destination[2],
    ]
}

fn temperature_ratio_plus() -> [f64; 3] {
    let base = planckian_xy(CCT_NOMINAL);
    let warm = planckian_xy(CCT_NOMINAL * TEMPERATURE_LOG_SCALE.exp());
    let d50_xy = NamedSpace::ProPhoto.white_point_xy();
    let source_xy = [
        d50_xy[0] + (warm[0] - base[0]),
        d50_xy[1] + (warm[1] - base[1]),
    ];
    ratio_to_d50(xy_to_xyz(source_xy))
}

fn tint_ratio_plus() -> [f64; 3] {
    let before = planckian_xy(CCT_NOMINAL - 1.0);
    let after = planckian_xy(CCT_NOMINAL + 1.0);
    let uv_before = xy_to_uv(before);
    let uv_after = xy_to_uv(after);
    let tangent = [uv_after[0] - uv_before[0], uv_after[1] - uv_before[1]];
    // Normal to the Planckian locus towards positive Duv (green). With the
    // Planckian tangent (du, dv), that direction is (du, -dv) for the CCT
    // range used here.
    let mut normal = [tangent[0], -tangent[1]];
    if normal[0] > 0.0 {
        normal[0] = -normal[0];
        normal[1] = -normal[1];
    }
    let length = (normal[0] * normal[0] + normal[1] * normal[1]).sqrt();
    let unit = [normal[0] / length, normal[1] / length];

    let d50_xy = NamedSpace::ProPhoto.white_point_xy();
    let uv_d50 = xy_to_uv(d50_xy);
    let shifted = [
        uv_d50[0] + TINT_UV_SHIFT * unit[0],
        uv_d50[1] + TINT_UV_SHIFT * unit[1],
    ];
    ratio_to_d50(xy_to_xyz(uv_to_xy(shifted)))
}
