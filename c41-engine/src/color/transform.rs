//! ICC profile transforms, rendering intents, black point compensation, and gamut checks.

use crate::color::icc::{DataSpace, IccProfile, Lut, Pcs};
use crate::color::spaces::{D50_XYZ, NamedSpace, WORKING_SPACE, invert_matrix, mat_vec};
use crate::color::transfer::clamp_unit;
use crate::color::{ColorError, TransferCurve};
use crate::settings::RenderingIntent;

/// A transform from a source profile to a destination profile through D50 PCS XYZ.
///
/// A transform with only a source converts device values to linear working ProPhoto RGB.
/// A transform with only a destination converts linear working ProPhoto RGB to device
/// values. A transform with both connects the source profile to the destination profile.
///
/// Rendering intent selection uses the matching A2B/B2A tag (0 perceptual, 1 relative
/// colorimetric, 2 saturation, 3 absolute colorimetric) with fallbacks to the other
/// tags and then to the RGB matrix-shaper or gray transform. LUT profiles with Lab PCS
/// convert through D50 CIE Lab; XYZ PCS uses the ICC 16-bit `u1Fixed15` encoding scale
/// (one is 32768) except for 8-bit `lut8Type` XYZ data, which is treated as normalized
/// `0..=1` because ICC leaves 8-bit XYZ PCS undefined.
///
/// Absolute colorimetric intent scales relative PCS XYZ by the source media white
/// divided by D50 and by D50 divided by the destination media white. Profiles whose
/// `wtpt` tag is D50 therefore leave absolute equal to relative. This is the common
/// ICC media-white approximation; it does not simulate flare or viewing conditions.
///
/// Black point compensation applies only to relative colorimetric intent. It remaps
/// PCS XYZ componentwise so source black maps to destination black while D50 white maps
/// to D50 white. Destination device values are clamped to `0..=1` through the
/// destination transfer curves.
#[derive(Clone, Debug)]
pub struct ProfileTransform {
    intent: RenderingIntent,
    bpc: bool,
    source: Option<SourcePipe>,
    destination: Option<DestPipe>,
    src_black: [f64; 3],
    dst_black: [f64; 3],
    src_abs_scale: [f64; 3],
    dst_abs_scale: [f64; 3],
}

#[derive(Clone, Debug)]
enum SourcePipe {
    MatrixRgb {
        trc: [TransferCurve; 3],
        matrix: [[f64; 3]; 3],
    },
    Gray {
        trc: TransferCurve,
        white: [f64; 3],
    },
    Lut {
        lut: Lut,
        pcs: Pcs,
    },
}

#[derive(Clone, Debug)]
enum DestPipe {
    MatrixRgb {
        trc: [TransferCurve; 3],
        inv_matrix: [[f64; 3]; 3],
    },
    Gray {
        trc: TransferCurve,
        white: [f64; 3],
    },
    Lut {
        lut: Lut,
        pcs: Pcs,
    },
}

impl SourcePipe {
    fn eval_pcs(&self, input: [f64; 3]) -> Result<[f64; 3], ColorError> {
        match self {
            Self::MatrixRgb { trc, matrix } => {
                let mut linear = [0.0f64; 3];
                for (index, value) in input.iter().enumerate() {
                    let encoded = clamp_unit(*value);
                    linear[index] = trc[index].to_linear(encoded)?;
                }
                Ok(mat_vec(*matrix, linear))
            }
            Self::Gray { trc, white } => {
                let encoded = clamp_unit(input[0]);
                let luminance = trc.to_linear(encoded)?;
                Ok([
                    luminance * white[0],
                    luminance * white[1],
                    luminance * white[2],
                ])
            }
            Self::Lut { lut, pcs } => {
                let channels = lut.input_channels();
                let values: Vec<f64> = match channels {
                    1 => vec![clamp_unit(input[0])],
                    3 => input.iter().map(|value| clamp_unit(*value)).collect(),
                    _ => {
                        return Err(ColorError::Transform(
                            "source LUT expects unsupported channel count",
                        ));
                    }
                };
                let output = lut.evaluate(&values)?;
                if output.len() < 3 {
                    return Err(ColorError::Transform(
                        "source LUT must output three PCS channels",
                    ));
                }
                match pcs {
                    Pcs::Xyz => {
                        let scale = lut.pcs_xyz_scale();
                        Ok([output[0] * scale, output[1] * scale, output[2] * scale])
                    }
                    Pcs::Lab => {
                        let lab = [
                            output[0] * 100.0,
                            output[1] * 255.0 - 128.0,
                            output[2] * 255.0 - 128.0,
                        ];
                        Ok(lab_to_xyz_d50(lab))
                    }
                }
            }
        }
    }
}

impl DestPipe {
    fn eval_device(&self, xyz: [f64; 3]) -> Result<[f64; 3], ColorError> {
        match self {
            Self::MatrixRgb { trc, inv_matrix } => {
                let linear = mat_vec(*inv_matrix, xyz);
                let mut output = [0.0f64; 3];
                for (index, value) in linear.iter().enumerate() {
                    let bounded = clamp_unit(*value);
                    output[index] = trc[index].from_linear(bounded)?;
                }
                Ok(output)
            }
            Self::Gray { trc, white } => {
                let white_y = if white[1].is_finite() && white[1].abs() > 1e-12 {
                    white[1]
                } else {
                    1.0
                };
                let bounded = clamp_unit(xyz[1] / white_y);
                let encoded = trc.from_linear(bounded)?;
                Ok([encoded, encoded, encoded])
            }
            Self::Lut { lut, pcs } => {
                if lut.input_channels() != 3 {
                    return Err(ColorError::Transform(
                        "destination LUT must accept three PCS channels",
                    ));
                }
                let normalized = match pcs {
                    Pcs::Xyz => {
                        let scale = lut.pcs_xyz_scale();
                        if !scale.is_finite() || scale.abs() < 1e-12 {
                            return Err(ColorError::Transform("invalid LUT PCS scale"));
                        }
                        [xyz[0] / scale, xyz[1] / scale, xyz[2] / scale]
                    }
                    Pcs::Lab => {
                        let lab = xyz_to_lab_d50(xyz);
                        [
                            lab[0] / 100.0,
                            (lab[1] + 128.0) / 255.0,
                            (lab[2] + 128.0) / 255.0,
                        ]
                    }
                };
                let output = lut.evaluate(&normalized)?;
                match output.len() {
                    1 => {
                        let value = clamp_unit(output[0]);
                        Ok([value, value, value])
                    }
                    3 => Ok([
                        clamp_unit(output[0]),
                        clamp_unit(output[1]),
                        clamp_unit(output[2]),
                    ]),
                    _ => Err(ColorError::Transform(
                        "destination LUT returned unsupported channel count",
                    )),
                }
            }
        }
    }
}

impl IccProfile {
    fn device_channels(&self) -> usize {
        match self.header.data_space {
            DataSpace::Rgb => 3,
            DataSpace::Gray => 1,
        }
    }

    fn media_white_or_d50(&self) -> [f64; 3] {
        self.media_white.unwrap_or(D50_XYZ)
    }

    fn select_a2b(&self, intent: RenderingIntent) -> Option<&Lut> {
        let order: [usize; 4] = match intent {
            RenderingIntent::Perceptual => [0, 1, 2, 3],
            RenderingIntent::RelativeColorimetric => [1, 0, 2, 3],
            RenderingIntent::AbsoluteColorimetric => [3, 1, 0, 2],
            RenderingIntent::Saturation => [2, 0, 1, 3],
        };
        let device_channels = self.device_channels();
        for index in order {
            if let Some(lut) = self.a2b[index].as_ref()
                && lut.is_atob()
                && lut.input_channels() == device_channels
                && lut.output_channels() == 3
            {
                return Some(lut);
            }
        }
        None
    }

    fn select_b2a(&self, intent: RenderingIntent) -> Option<&Lut> {
        let order: [usize; 4] = match intent {
            RenderingIntent::Perceptual => [0, 1, 2, 3],
            RenderingIntent::RelativeColorimetric => [1, 0, 2, 3],
            RenderingIntent::AbsoluteColorimetric => [3, 1, 0, 2],
            RenderingIntent::Saturation => [2, 0, 1, 3],
        };
        let device_channels = self.device_channels();
        for index in order {
            if let Some(lut) = self.b2a[index].as_ref()
                && lut.is_btoa()
                && lut.input_channels() == 3
                && lut.output_channels() == device_channels
            {
                return Some(lut);
            }
        }
        None
    }

    fn build_source_pipe(&self, intent: RenderingIntent) -> Result<SourcePipe, ColorError> {
        if let Some(lut) = self.select_a2b(intent) {
            return Ok(SourcePipe::Lut {
                lut: lut.clone(),
                pcs: self.header.pcs,
            });
        }
        match self.header.data_space {
            DataSpace::Rgb => {
                if let (Some(matrix), Some(trc)) = (self.rgb_matrix, self.rgb_trc.clone()) {
                    return Ok(SourcePipe::MatrixRgb { trc, matrix });
                }
            }
            DataSpace::Gray => {
                if let Some(trc) = self.gray_trc.clone() {
                    return Ok(SourcePipe::Gray {
                        trc,
                        white: self.media_white_or_d50(),
                    });
                }
            }
        }
        Err(ColorError::MissingTag(
            "no device-to-PCS transform in profile",
        ))
    }

    fn build_destination_pipe(&self, intent: RenderingIntent) -> Result<DestPipe, ColorError> {
        if let Some(lut) = self.select_b2a(intent) {
            return Ok(DestPipe::Lut {
                lut: lut.clone(),
                pcs: self.header.pcs,
            });
        }
        match self.header.data_space {
            DataSpace::Rgb => {
                if let (Some(matrix), Some(trc)) = (self.rgb_matrix, self.rgb_trc.clone()) {
                    let inv_matrix = invert_matrix(matrix)?;
                    return Ok(DestPipe::MatrixRgb { trc, inv_matrix });
                }
            }
            DataSpace::Gray => {
                if let Some(trc) = self.gray_trc.clone() {
                    return Ok(DestPipe::Gray {
                        trc,
                        white: self.media_white_or_d50(),
                    });
                }
            }
        }
        Err(ColorError::MissingTag(
            "no PCS-to-device transform in profile",
        ))
    }

    fn black_point_relative(&self) -> [f64; 3] {
        if let Some(tag) = self.media_black
            && tag.iter().all(|value| value.is_finite())
            && tag.iter().any(|value| value.abs() > 1e-9)
        {
            return tag;
        }
        if let Ok(pipe) = self.build_source_pipe(RenderingIntent::RelativeColorimetric)
            && let Ok(xyz) = pipe.eval_pcs([0.0, 0.0, 0.0])
            && xyz.iter().all(|value| value.is_finite())
        {
            return xyz;
        }
        if let Some(tag) = self.media_black
            && tag.iter().all(|value| value.is_finite())
        {
            return tag;
        }
        [0.0, 0.0, 0.0]
    }

    /// Builds a transform from this profile's device values to working linear ProPhoto.
    pub fn to_working_transform(
        &self,
        intent: RenderingIntent,
        bpc: bool,
    ) -> Result<ProfileTransform, ColorError> {
        let source = self.build_source_pipe(intent)?;
        let src_black = source.eval_pcs([0.0, 0.0, 0.0])?;
        let (src_abs_scale, dst_abs_scale) = if intent == RenderingIntent::AbsoluteColorimetric {
            (source_absolute_scale(self.media_white), [1.0; 3])
        } else {
            ([1.0; 3], [1.0; 3])
        };
        Ok(ProfileTransform {
            intent,
            bpc,
            source: Some(source),
            destination: None,
            src_black,
            dst_black: [0.0; 3],
            src_abs_scale,
            dst_abs_scale,
        })
    }

    /// Builds a transform from working linear ProPhoto to this profile's device values.
    pub fn from_working_transform(
        &self,
        intent: RenderingIntent,
        bpc: bool,
    ) -> Result<ProfileTransform, ColorError> {
        let destination = self.build_destination_pipe(intent)?;
        let dst_black = self.black_point_relative();
        let (src_abs_scale, dst_abs_scale) = if intent == RenderingIntent::AbsoluteColorimetric {
            ([1.0; 3], destination_absolute_scale(self.media_white))
        } else {
            ([1.0; 3], [1.0; 3])
        };
        Ok(ProfileTransform {
            intent,
            bpc,
            source: None,
            destination: Some(destination),
            src_black: [0.0; 3],
            dst_black,
            src_abs_scale,
            dst_abs_scale,
        })
    }

    /// Checks whether a linear working color lies inside this profile's device gamut.
    ///
    /// The check is available for RGB matrix-shaper and gray profiles, using linear
    /// device channels and the same tolerance convention as [`is_in_gamut`].
    pub fn working_in_gamut(
        &self,
        working_rgb: [f32; 3],
        tolerance: f32,
    ) -> Result<bool, ColorError> {
        if !working_rgb.iter().all(|value| value.is_finite())
            || !tolerance.is_finite()
            || tolerance < 0.0
        {
            return Ok(false);
        }
        let tolerance = f64::from(tolerance);
        let xyz = working_to_xyz(working_rgb.map(f64::from));
        if let (Some(matrix), Some(_trc)) = (self.rgb_matrix, self.rgb_trc.as_ref()) {
            let inverse = invert_matrix(matrix)?;
            let linear = mat_vec(inverse, xyz);
            return Ok(linear.iter().all(|value| {
                value.is_finite() && *value >= -tolerance && *value <= 1.0 + tolerance
            }));
        }
        if self.header.data_space == DataSpace::Gray && self.gray_trc.is_some() {
            let white = self.media_white_or_d50();
            let white_y = if white[1].is_finite() && white[1].abs() > 1e-12 {
                white[1]
            } else {
                1.0
            };
            let luminance = xyz[1] / white_y;
            return Ok(luminance.is_finite()
                && luminance >= -tolerance
                && luminance <= 1.0 + tolerance);
        }
        Err(ColorError::Unsupported(
            "ICC gamut check requires a matrix-shaper or gray profile",
        ))
    }
}

/// Builds a transform from a source ICC profile to a destination ICC profile.
pub fn transform_between(
    source: &IccProfile,
    destination: &IccProfile,
    intent: RenderingIntent,
    bpc: bool,
) -> Result<ProfileTransform, ColorError> {
    let source_pipe = source.build_source_pipe(intent)?;
    let destination_pipe = destination.build_destination_pipe(intent)?;
    let src_black = source_pipe.eval_pcs([0.0, 0.0, 0.0])?;
    let dst_black = destination.black_point_relative();
    let (src_abs_scale, dst_abs_scale) = if intent == RenderingIntent::AbsoluteColorimetric {
        (
            source_absolute_scale(source.media_white),
            destination_absolute_scale(destination.media_white),
        )
    } else {
        ([1.0; 3], [1.0; 3])
    };
    Ok(ProfileTransform {
        intent,
        bpc,
        source: Some(source_pipe),
        destination: Some(destination_pipe),
        src_black,
        dst_black,
        src_abs_scale,
        dst_abs_scale,
    })
}

/// Checks whether a linear working color lies inside a named target space.
///
/// The color is converted to linear target RGB without clamping. The check passes when
/// every linear channel is finite and lies in `[-tolerance, 1 + tolerance]`, where
/// tolerance is measured in linear target channel units. Negative or non-finite
/// tolerances fail.
pub fn is_in_gamut(working_rgb: [f32; 3], target: NamedSpace, tolerance: f32) -> bool {
    is_in_gamut_impl(working_rgb, target, tolerance)
}

/// Checks whether a linear working color lies inside an ICC profile's device gamut.
pub fn working_in_icc_gamut(
    working_rgb: [f32; 3],
    target: &IccProfile,
    tolerance: f32,
) -> Result<bool, ColorError> {
    target.working_in_gamut(working_rgb, tolerance)
}

pub(crate) fn is_in_gamut_impl(working_rgb: [f32; 3], target: NamedSpace, tolerance: f32) -> bool {
    if !working_rgb.iter().all(|value| value.is_finite())
        || !tolerance.is_finite()
        || tolerance < 0.0
    {
        return false;
    }
    let linear = target.working_to_linear(working_rgb);
    linear
        .iter()
        .all(|value| value.is_finite() && *value >= -tolerance && *value <= 1.0 + tolerance)
}

impl NamedSpace {
    /// Builds a direct transform from this encoded space to working linear ProPhoto.
    pub fn to_working_transform(
        self,
        intent: RenderingIntent,
        bpc: bool,
    ) -> Result<ProfileTransform, ColorError> {
        let trc = self.trc();
        let source = SourcePipe::MatrixRgb {
            trc: [trc.clone(), trc.clone(), trc],
            matrix: self.rgb_to_xyz_d50(),
        };
        let src_black = source.eval_pcs([0.0, 0.0, 0.0])?;
        Ok(ProfileTransform {
            intent,
            bpc,
            source: Some(source),
            destination: None,
            src_black,
            dst_black: [0.0; 3],
            src_abs_scale: [1.0; 3],
            dst_abs_scale: [1.0; 3],
        })
    }

    /// Builds a direct transform from working linear ProPhoto to this encoded space.
    pub fn from_working_transform(
        self,
        intent: RenderingIntent,
        bpc: bool,
    ) -> Result<ProfileTransform, ColorError> {
        let trc = self.trc();
        let destination = DestPipe::MatrixRgb {
            trc: [trc.clone(), trc.clone(), trc],
            inv_matrix: self.xyz_d50_to_rgb(),
        };
        Ok(ProfileTransform {
            intent,
            bpc,
            source: None,
            destination: Some(destination),
            src_black: [0.0; 3],
            dst_black: [0.0; 3],
            src_abs_scale: [1.0; 3],
            dst_abs_scale: [1.0; 3],
        })
    }
}

impl ProfileTransform {
    /// Rendering intent used by this transform.
    pub fn intent(&self) -> RenderingIntent {
        self.intent
    }

    /// Whether black point compensation is enabled.
    pub fn bpc(&self) -> bool {
        self.bpc
    }

    /// Transforms one RGB triplet in `f64`.
    pub fn transform_f64(&self, input: [f64; 3]) -> Result<[f64; 3], ColorError> {
        if input.iter().any(|value| !value.is_finite()) {
            return Err(ColorError::Numerical("transform input is not finite"));
        }
        let mut xyz = match &self.source {
            Some(source) => source.eval_pcs(input)?,
            None => working_to_xyz(input),
        };
        if self.intent == RenderingIntent::AbsoluteColorimetric {
            for (index, value) in xyz.iter_mut().enumerate() {
                *value *= self.src_abs_scale[index] * self.dst_abs_scale[index];
            }
        }
        if self.bpc && self.intent == RenderingIntent::RelativeColorimetric {
            xyz = remap_black(xyz, self.src_black, self.dst_black);
        }
        let output = match &self.destination {
            Some(destination) => destination.eval_device(xyz)?,
            None => xyz_to_working(xyz),
        };
        if output.iter().any(|value| !value.is_finite()) {
            return Err(ColorError::Numerical("transform output is not finite"));
        }
        Ok(output)
    }

    /// Transforms one RGB triplet in `f32`.
    pub fn transform(&self, input: [f32; 3]) -> Result<[f32; 3], ColorError> {
        let output = self.transform_f64(input.map(f64::from))?;
        let mut result = [0.0f32; 3];
        for (index, value) in output.into_iter().enumerate() {
            let cast = value as f32;
            if !cast.is_finite() {
                return Err(ColorError::Numerical("transform output overflows f32"));
            }
            result[index] = cast;
        }
        Ok(result)
    }

    /// Transforms an interleaved RGB slice in place.
    pub fn transform_slice(&self, pixels: &mut [[f32; 3]]) -> Result<(), ColorError> {
        let mut output = Vec::with_capacity(pixels.len());
        for &pixel in pixels.iter() {
            output.push(self.transform(pixel)?);
        }
        pixels.copy_from_slice(&output);
        Ok(())
    }

    /// Transforms an interleaved `f64` RGB slice in place.
    pub fn transform_f64_slice(&self, pixels: &mut [[f64; 3]]) -> Result<(), ColorError> {
        let mut output = Vec::with_capacity(pixels.len());
        for &pixel in pixels.iter() {
            output.push(self.transform_f64(pixel)?);
        }
        pixels.copy_from_slice(&output);
        Ok(())
    }

    /// Checks whether a working color lies inside the destination device gamut.
    pub fn working_in_destination_gamut(
        &self,
        working_rgb: [f32; 3],
        tolerance: f32,
    ) -> Result<bool, ColorError> {
        if !working_rgb.iter().all(|value| value.is_finite())
            || !tolerance.is_finite()
            || tolerance < 0.0
        {
            return Ok(false);
        }
        let Some(destination) = &self.destination else {
            return Err(ColorError::Transform(
                "transform has no destination profile",
            ));
        };
        let tolerance = f64::from(tolerance);
        let xyz = working_to_xyz(working_rgb.map(f64::from));
        match destination {
            DestPipe::MatrixRgb { inv_matrix, .. } => {
                let linear = mat_vec(*inv_matrix, xyz);
                Ok(linear.iter().all(|value| {
                    value.is_finite() && *value >= -tolerance && *value <= 1.0 + tolerance
                }))
            }
            DestPipe::Gray { white, .. } => {
                let white_y = if white[1].is_finite() && white[1].abs() > 1e-12 {
                    white[1]
                } else {
                    1.0
                };
                let luminance = xyz[1] / white_y;
                Ok(
                    luminance.is_finite()
                        && luminance >= -tolerance
                        && luminance <= 1.0 + tolerance,
                )
            }
            DestPipe::Lut { .. } => Err(ColorError::Unsupported(
                "destination LUT gamut check is not supported",
            )),
        }
    }
}

fn source_absolute_scale(media_white: Option<[f64; 3]>) -> [f64; 3] {
    let white = media_white.unwrap_or(D50_XYZ);
    let mut scale = [1.0f64; 3];
    for index in 0..3 {
        if white[index].is_finite() && white[index].abs() > 1e-9 {
            scale[index] = white[index] / D50_XYZ[index];
        }
    }
    scale
}

fn destination_absolute_scale(media_white: Option<[f64; 3]>) -> [f64; 3] {
    let white = media_white.unwrap_or(D50_XYZ);
    let mut scale = [1.0f64; 3];
    for index in 0..3 {
        if white[index].is_finite() && white[index].abs() > 1e-9 {
            scale[index] = D50_XYZ[index] / white[index];
        }
    }
    scale
}

fn remap_black(xyz: [f64; 3], source_black: [f64; 3], destination_black: [f64; 3]) -> [f64; 3] {
    let mut output = xyz;
    for index in 0..3 {
        let white = D50_XYZ[index];
        let denominator = white - source_black[index];
        if !source_black[index].is_finite()
            || !destination_black[index].is_finite()
            || !denominator.is_finite()
            || denominator.abs() < 1e-9
        {
            continue;
        }
        let mapped = destination_black[index]
            + (xyz[index] - source_black[index]) * (white - destination_black[index]) / denominator;
        if mapped.is_finite() {
            output[index] = mapped;
        }
    }
    output
}

fn working_to_xyz(rgb: [f64; 3]) -> [f64; 3] {
    mat_vec(WORKING_SPACE.rgb_to_xyz_d50(), rgb)
}

fn xyz_to_working(xyz: [f64; 3]) -> [f64; 3] {
    mat_vec(WORKING_SPACE.xyz_d50_to_rgb(), xyz)
}

fn lab_threshold() -> f64 {
    (6.0 / 29.0) * (6.0 / 29.0) * (6.0 / 29.0)
}

fn lab_forward(value: f64) -> f64 {
    if value > lab_threshold() {
        value.cbrt()
    } else {
        value / (3.0 * (6.0 / 29.0) * (6.0 / 29.0)) + 4.0 / 29.0
    }
}

fn lab_inverse(value: f64) -> f64 {
    if value > 6.0 / 29.0 {
        value * value * value
    } else {
        3.0 * (6.0 / 29.0) * (6.0 / 29.0) * (value - 4.0 / 29.0)
    }
}

fn xyz_to_lab_d50(xyz: [f64; 3]) -> [f64; 3] {
    let fx = lab_forward(xyz[0] / D50_XYZ[0]);
    let fy = lab_forward(xyz[1] / D50_XYZ[1]);
    let fz = lab_forward(xyz[2] / D50_XYZ[2]);
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn lab_to_xyz_d50(lab: [f64; 3]) -> [f64; 3] {
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;
    [
        lab_inverse(fx) * D50_XYZ[0],
        lab_inverse(fy) * D50_XYZ[1],
        lab_inverse(fz) * D50_XYZ[2],
    ]
}
