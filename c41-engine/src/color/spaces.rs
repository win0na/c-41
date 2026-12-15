//! Named RGB color spaces, the D50 linear ProPhoto working space, and ICC writers.

use crate::color::transfer::{TransferCurve, clamp_unit};
use crate::color::{ColorError, is_in_gamut_impl};

/// ICC PCS D50 illuminant in XYZ.
pub const D50_XYZ: [f64; 3] = [0.9642, 1.0, 0.8249];

/// The linear working space uses ProPhoto RGB primaries with D50 white.
pub const WORKING_SPACE: NamedSpace = NamedSpace::ProPhoto;

/// Returns the working space constant.
pub const fn working_space() -> NamedSpace {
    WORKING_SPACE
}

/// A named RGB color space with standard primaries and transfer function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NamedSpace {
    Srgb,
    AdobeRgb,
    ProPhoto,
    Rec2020,
    DisplayP3,
}

impl NamedSpace {
    /// Human-readable profile name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Srgb => "sRGB",
            Self::AdobeRgb => "Adobe RGB (1998)",
            Self::ProPhoto => "ProPhoto RGB",
            Self::Rec2020 => "Rec. 2020",
            Self::DisplayP3 => "Display P3",
        }
    }

    /// Native white point chromaticity.
    pub const fn white_point_xy(self) -> [f64; 2] {
        match self {
            Self::ProPhoto => [0.3457, 0.3585],
            Self::Srgb | Self::AdobeRgb | Self::Rec2020 | Self::DisplayP3 => [0.3127, 0.3290],
        }
    }

    /// Red, green, and blue primaries in CIE xy order.
    pub const fn primaries_xy(self) -> [[f64; 2]; 3] {
        match self {
            Self::Srgb => [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]],
            Self::AdobeRgb => [[0.64, 0.33], [0.21, 0.71], [0.15, 0.06]],
            Self::ProPhoto => [[0.7347, 0.2653], [0.1596, 0.8404], [0.0366, 0.0001]],
            Self::Rec2020 => [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]],
            Self::DisplayP3 => [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]],
        }
    }

    /// Transfer function for encoded values in this space.
    pub fn trc(self) -> TransferCurve {
        match self {
            Self::Srgb | Self::DisplayP3 => TransferCurve::Srgb,
            Self::AdobeRgb => TransferCurve::Gamma(563.0 / 256.0),
            Self::ProPhoto => TransferCurve::Gamma(1.8),
            Self::Rec2020 => TransferCurve::Gamma(2.4),
        }
    }

    /// Row-major RGB to D50 XYZ matrix with Bradford adaptation to PCS D50.
    pub const fn rgb_to_xyz_d50(self) -> [[f64; 3]; 3] {
        match self {
            Self::Srgb => [
                [0.436041251616, 0.385112910798, 0.143045837586],
                [0.222484540229, 0.716905078608, 0.060610381162],
                [0.013920187471, 0.097067238697, 0.713912573832],
            ],
            Self::AdobeRgb => [
                [0.609740788801, 0.205272560383, 0.149186650816],
                [0.311112534772, 0.625675141662, 0.063212323566],
                [0.019465374108, 0.060874506822, 0.744560119071],
            ],
            Self::ProPhoto => [
                [0.797666110804, 0.135192313363, 0.031341575833],
                [0.288037048042, 0.711877319237, 0.000085632721],
                [0.0, 0.0, 0.824900000000],
            ],
            Self::Rec2020 => [
                [0.673480187925, 0.165671206658, 0.125048605417],
                [0.279042584746, 0.675344495876, 0.045612919377],
                [-0.001933482780, 0.029982849966, 0.796850632814],
            ],
            Self::DisplayP3 => [
                [0.515118700928, 0.291977832041, 0.157103467031],
                [0.241189167837, 0.692244050638, 0.066566781525],
                [-0.001050452708, 0.041879120060, 0.784071332648],
            ],
        }
    }

    /// Row-major D50 XYZ to linear RGB matrix, the inverse of [`Self::rgb_to_xyz_d50`].
    pub const fn xyz_d50_to_rgb(self) -> [[f64; 3]; 3] {
        match self {
            Self::Srgb => [
                [3.134186364237, -1.617208958998, -0.490694064006],
                [-0.978748504191, 1.916130096774, 0.033433399160],
                [0.071963927802, -0.228993873453, 1.405753732896],
            ],
            Self::AdobeRgb => [
                [1.962516539551, -0.610651139712, -0.341383571007],
                [-0.978748504191, 1.916130096774, 0.033433399160],
                [0.028714556841, -0.140696391172, 1.349266354062],
            ],
            Self::ProPhoto => [
                [1.345958206374, -0.255610340002, -0.051112331900],
                [-0.544596404570, 1.508160491660, 0.020535048643],
                [0.0, 0.0, 1.212268153716],
            ],
            Self::Rec2020 => [
                [1.647232432572, -0.393612487906, -0.235966812438],
                [-0.682617327254, 1.647612370158, 0.012810348867],
                [0.029681482924, -0.062949259747, 1.253885772714],
            ],
            Self::DisplayP3 => [
                [2.403984004890, -0.989906899172, -0.397641506053],
                [-0.842222926307, 1.798843737548, 0.016035407924],
                [0.048205851920, -0.097406753770, 1.274004935566],
            ],
        }
    }

    /// Converts encoded target RGB to linear working ProPhoto RGB with D50 white.
    ///
    /// Encoded values are clamped to `0..=1` before the transfer curve. Linear working
    /// values are not clamped.
    pub fn encoded_to_working(self, encoded_rgb: [f32; 3]) -> [f32; 3] {
        let trc = self.trc();
        let mut linear = [0.0f64; 3];
        for (index, value) in encoded_rgb.iter().enumerate() {
            let encoded = if value.is_finite() {
                clamp_unit(f64::from(*value))
            } else {
                0.0
            };
            linear[index] = trc.to_linear(encoded).unwrap_or(0.0);
        }
        let working = self.linear_to_working_f64(linear);
        working.map(|value| value as f32)
    }

    /// Converts linear working ProPhoto RGB to encoded target RGB.
    ///
    /// Linear target channels are clamped to `0..=1` before applying the transfer
    /// curve, so out-of-gamut negative and above-one values encode at `0` and `1`.
    pub fn working_to_encoded(self, working_rgb: [f32; 3]) -> [f32; 3] {
        let working = working_rgb.map(f64::from);
        let linear = self.working_to_linear_f64(working);
        let trc = self.trc();
        let mut encoded = [0.0f32; 3];
        for (index, value) in linear.iter().enumerate() {
            let bounded = if value.is_finite() {
                clamp_unit(*value)
            } else {
                0.0
            };
            let value = trc.from_linear(bounded).unwrap_or(bounded);
            encoded[index] = clamp_unit(value) as f32;
        }
        encoded
    }

    /// Converts linear target RGB to linear working ProPhoto RGB without clamping.
    pub fn linear_to_working(self, linear_rgb: [f32; 3]) -> [f32; 3] {
        self.linear_to_working_f64(linear_rgb.map(f64::from))
            .map(|value| value as f32)
    }

    /// Converts linear working ProPhoto RGB to linear target RGB without clamping.
    pub fn working_to_linear(self, working_rgb: [f32; 3]) -> [f32; 3] {
        self.working_to_linear_f64(working_rgb.map(f64::from))
            .map(|value| value as f32)
    }

    fn linear_to_working_f64(self, linear_rgb: [f64; 3]) -> [f64; 3] {
        let xyz = mat_vec(self.rgb_to_xyz_d50(), linear_rgb);
        mat_vec(WORKING_SPACE.xyz_d50_to_rgb(), xyz)
    }

    fn working_to_linear_f64(self, working_rgb: [f64; 3]) -> [f64; 3] {
        let xyz = mat_vec(WORKING_SPACE.rgb_to_xyz_d50(), working_rgb);
        mat_vec(self.xyz_d50_to_rgb(), xyz)
    }

    /// Writes a valid ICC v2.1 matrix-shaper RGB profile for this space.
    pub fn write_icc_profile(self) -> Vec<u8> {
        write_named_icc(self)
    }

    /// Returns true when an encoded color of this space lies inside `target` gamut.
    pub fn is_in_gamut(self, encoded_rgb: [f32; 3], target: NamedSpace, tolerance: f32) -> bool {
        let working = self.encoded_to_working(encoded_rgb);
        is_in_gamut_impl(working, target, tolerance)
    }
}

/// Writes a valid ICC v2.1 matrix-shaper RGB profile for a named color space.
pub fn write_named_icc(space: NamedSpace) -> Vec<u8> {
    let matrix = space.rgb_to_xyz_d50();
    let red_column = [matrix[0][0], matrix[1][0], matrix[2][0]];
    let green_column = [matrix[0][1], matrix[1][1], matrix[2][1]];
    let blue_column = [matrix[0][2], matrix[1][2], matrix[2][2]];
    let trc = tag_curv_table(&space.trc());
    let chad = if space == NamedSpace::ProPhoto {
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
    } else {
        BRADFORD_D65_TO_D50
    };

    let mut tags: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"desc", tag_description(space.name())),
        (*b"cprt", tag_text("C-41 generated RGB profile")),
        (*b"wtpt", tag_xyz(D50_XYZ)),
        (*b"bkpt", tag_xyz([0.0, 0.0, 0.0])),
        (*b"chad", tag_chad(chad)),
        (*b"rXYZ", tag_xyz(red_column)),
        (*b"gXYZ", tag_xyz(green_column)),
        (*b"bXYZ", tag_xyz(blue_column)),
        (*b"rTRC", trc.clone()),
        (*b"gTRC", trc.clone()),
        (*b"bTRC", trc),
    ];
    tags.sort_by_key(|(signature, _)| *signature);

    let table_end = 128 + 4 + tags.len() * 12;
    let mut offset = align4(table_end);
    let mut entries = Vec::with_capacity(tags.len());
    for (signature, payload) in &tags {
        let size = payload.len();
        entries.push((*signature, offset, size));
        offset = align4(offset + size);
    }
    let total_size = offset;
    let mut output = vec![0u8; total_size];

    write_u32(&mut output, 0, total_size as u32);
    output[8..12].copy_from_slice(&[2, 0x10, 0, 0]);
    output[12..16].copy_from_slice(b"mntr");
    output[16..20].copy_from_slice(b"RGB ");
    output[20..24].copy_from_slice(b"XYZ ");
    write_u16(&mut output, 24, 2026);
    write_u16(&mut output, 26, 1);
    write_u16(&mut output, 28, 1);
    write_u16(&mut output, 30, 0);
    write_u16(&mut output, 32, 0);
    write_u16(&mut output, 34, 0);
    output[36..40].copy_from_slice(b"acsp");
    write_u32(&mut output, 64, 0);
    write_s15f16(&mut output, 68, D50_XYZ[0]);
    write_s15f16(&mut output, 72, D50_XYZ[1]);
    write_s15f16(&mut output, 76, D50_XYZ[2]);

    write_u32(&mut output, 128, entries.len() as u32);
    for (index, (signature, tag_offset, tag_size)) in entries.iter().enumerate() {
        let entry = 132 + index * 12;
        output[entry..entry + 4].copy_from_slice(signature);
        write_u32(&mut output, entry + 4, *tag_offset as u32);
        write_u32(&mut output, entry + 8, *tag_size as u32);
    }
    for ((_, payload), (_, tag_offset, _)) in tags.iter().zip(entries.iter()) {
        output[*tag_offset..*tag_offset + payload.len()].copy_from_slice(payload);
    }
    output
}

/// ICC Bradford chromatic adaptation matrix from D65 to PCS D50.
pub(crate) const BRADFORD_D65_TO_D50: [[f64; 3]; 3] = [
    [1.047886003223, 0.022918765175, -0.050216095312],
    [0.029581782498, 0.990483518491, -0.017078707704],
    [-0.009251880839, 0.015072607487, 0.751678133618],
];

fn tag_description(name: &str) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"desc");
    payload.extend_from_slice(&[0; 4]);
    let ascii = name.as_bytes();
    let ascii_count = ascii.len() + 1;
    push_u32(&mut payload, ascii_count as u32);
    payload.extend_from_slice(ascii);
    payload.push(0);
    push_u32(&mut payload, 0);
    push_u32(&mut payload, 0);
    push_u16(&mut payload, 0);
    payload.push(0);
    payload.extend_from_slice(&[0; 67]);
    payload
}

fn tag_text(text: &str) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"text");
    payload.extend_from_slice(&[0; 4]);
    payload.extend_from_slice(text.as_bytes());
    payload.push(0);
    payload
}

fn tag_xyz(values: [f64; 3]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(20);
    payload.extend_from_slice(b"XYZ ");
    payload.extend_from_slice(&[0; 4]);
    for value in values {
        push_s15f16(&mut payload, value);
    }
    payload
}

fn tag_chad(matrix: [[f64; 3]; 3]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(44);
    payload.extend_from_slice(b"sf32");
    payload.extend_from_slice(&[0; 4]);
    for row in matrix {
        for value in row {
            push_s15f16(&mut payload, value);
        }
    }
    payload
}

fn tag_curv_table(curve: &TransferCurve) -> Vec<u8> {
    const SAMPLES: usize = 4096;
    let mut payload = Vec::with_capacity(12 + SAMPLES * 2);
    payload.extend_from_slice(b"curv");
    payload.extend_from_slice(&[0; 4]);
    push_u32(&mut payload, SAMPLES as u32);
    for index in 0..SAMPLES {
        let x = index as f64 / (SAMPLES - 1) as f64;
        let value = curve.to_linear(x).unwrap_or(x);
        let encoded = (clamp_unit(value) * 65535.0).round() as u16;
        push_u16(&mut payload, encoded);
    }
    payload
}

pub(crate) fn align4(value: usize) -> usize {
    (value + 3) & !3
}

fn push_u16(buffer: &mut Vec<u8>, value: u16) {
    buffer.extend_from_slice(&value.to_be_bytes());
}

fn push_u32(buffer: &mut Vec<u8>, value: u32) {
    buffer.extend_from_slice(&value.to_be_bytes());
}

fn push_s15f16(buffer: &mut Vec<u8>, value: f64) {
    let scaled = (value * 65536.0).round();
    let clamped = scaled.clamp(i32::MIN as f64, i32::MAX as f64) as i32;
    buffer.extend_from_slice(&clamped.to_be_bytes());
}

fn write_u16(buffer: &mut [u8], offset: usize, value: u16) {
    buffer[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
}

fn write_u32(buffer: &mut [u8], offset: usize, value: u32) {
    buffer[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}

fn write_s15f16(buffer: &mut [u8], offset: usize, value: f64) {
    let scaled = (value * 65536.0).round();
    let clamped = scaled.clamp(i32::MIN as f64, i32::MAX as f64) as i32;
    buffer[offset..offset + 4].copy_from_slice(&clamped.to_be_bytes());
}

pub(crate) fn mat_vec(matrix: [[f64; 3]; 3], vector: [f64; 3]) -> [f64; 3] {
    [
        matrix[0][0] * vector[0] + matrix[0][1] * vector[1] + matrix[0][2] * vector[2],
        matrix[1][0] * vector[0] + matrix[1][1] * vector[1] + matrix[1][2] * vector[2],
        matrix[2][0] * vector[0] + matrix[2][1] * vector[1] + matrix[2][2] * vector[2],
    ]
}

pub(crate) fn invert_matrix(matrix: [[f64; 3]; 3]) -> Result<[[f64; 3]; 3], ColorError> {
    let a = matrix[0][0];
    let b = matrix[0][1];
    let c = matrix[0][2];
    let d = matrix[1][0];
    let e = matrix[1][1];
    let f = matrix[1][2];
    let g = matrix[2][0];
    let h = matrix[2][1];
    let i = matrix[2][2];
    let determinant = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if !determinant.is_finite() || determinant.abs() < 1e-18 {
        return Err(ColorError::Transform("singular color matrix"));
    }
    Ok([
        [
            (e * i - f * h) / determinant,
            (c * h - b * i) / determinant,
            (b * f - c * e) / determinant,
        ],
        [
            (f * g - d * i) / determinant,
            (a * i - c * g) / determinant,
            (c * d - a * f) / determinant,
        ],
        [
            (d * h - e * g) / determinant,
            (b * g - a * h) / determinant,
            (a * e - b * d) / determinant,
        ],
    ])
}
