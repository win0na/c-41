//! Masks, local adjustments, repair spots, and dust settings.

use super::Validator;
use crate::frame::{HashBuilder, NormalizedPoint, StableHash};

/// How a mask combines with the previous mask in the same adjustment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum MaskCombine {
    #[default]
    Replace,
    Intersect,
    Subtract,
}

impl StableHash for MaskCombine {
    fn hash_into(&self, builder: &mut HashBuilder) {
        let tag: u8 = match self {
            Self::Replace => 0,
            Self::Intersect => 1,
            Self::Subtract => 2,
        };
        crate::frame::StableHash::hash_into(&tag, builder);
    }
}

/// One point in a brush stroke.
#[derive(Clone, Debug, PartialEq)]
pub struct BrushPoint {
    pub position: NormalizedPoint,
    /// Stylus pressure, `0..=1`.
    pub pressure: f32,
}

impl BrushPoint {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.normalized_point(&format!("{path}.position"), self.position);
        validator.unit(&format!("{path}.pressure"), self.pressure);
    }
}

crate::hash_fields!(BrushPoint { position, pressure });

/// A brush stroke with smoothing, hardness, and flow.
#[derive(Clone, Debug, PartialEq)]
pub struct BrushStroke {
    pub points: Vec<BrushPoint>,
    /// Radius as a fraction of the shorter image edge, `0..=1`.
    pub radius: f32,
    pub hardness: f32,
    pub flow: f32,
}

impl BrushStroke {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.check(
            !self.points.is_empty(),
            &format!("{path}.points"),
            "must contain at least one point",
        );
        validator.check(
            self.points.len() <= 65_536,
            &format!("{path}.points"),
            "must contain at most 65536 points",
        );
        for (index, point) in self.points.iter().enumerate() {
            point.validate(validator, &format!("{path}.points[{index}]"));
        }
        validator.range(&format!("{path}.radius"), self.radius, 0.0, 1.0);
        validator.unit(&format!("{path}.hardness"), self.hardness);
        validator.unit(&format!("{path}.flow"), self.flow);
    }
}

crate::hash_fields!(BrushStroke {
    points,
    radius,
    hardness,
    flow,
});

/// Model-supplied coverage grid imported from the app layer.
#[derive(Clone, Debug, PartialEq)]
pub struct CoverageGrid {
    pub width: u32,
    pub height: u32,
    /// Row-major coverage values, `0..=1`.
    pub values: Vec<f32>,
}

impl CoverageGrid {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.check(
            self.width > 0 && self.height > 0,
            path,
            "coverage grid dimensions must be nonzero",
        );
        validator.check(
            self.width <= 16_384 && self.height <= 16_384,
            path,
            "coverage grid dimensions exceed 16384",
        );
        let expected = usize::try_from(self.width).ok().and_then(|width| {
            usize::try_from(self.height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        });
        if let Some(expected) = expected {
            validator.check(
                expected <= 16_777_216,
                path,
                "coverage grid exceeds 16777216 pixels",
            );
            validator.check(
                self.values.len() == expected,
                &format!("{path}.values"),
                &format!("expected {expected} coverage values"),
            );
        }
        for (index, value) in self.values.iter().enumerate() {
            validator.unit(&format!("{path}.values[{index}]"), *value);
        }
    }
}

crate::hash_fields!(CoverageGrid {
    width,
    height,
    values,
});

/// A sampled color range and tolerance.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorRangeMask {
    pub sample: [f32; 3],
    pub tolerance: f32,
}

impl Default for ColorRangeMask {
    fn default() -> Self {
        Self {
            sample: [0.5; 3],
            tolerance: 0.2,
        }
    }
}

impl ColorRangeMask {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        for (index, value) in self.sample.iter().enumerate() {
            validator.unit(&format!("{path}.sample[{index}]"), *value);
        }
        validator.unit(&format!("{path}.tolerance"), self.tolerance);
    }
}

crate::hash_fields!(ColorRangeMask { sample, tolerance });

/// Geometry or coverage that produces a mask.
#[derive(Clone, Debug, PartialEq)]
pub enum MaskShape {
    Brush {
        strokes: Vec<BrushStroke>,
    },
    Linear {
        start: NormalizedPoint,
        end: NormalizedPoint,
    },
    Radial {
        center: NormalizedPoint,
        radius_x: f32,
        radius_y: f32,
        rotation_degrees: f32,
    },
    Luminosity {
        min: f32,
        max: f32,
    },
    ColorRange(ColorRangeMask),
    External {
        source: String,
        grid: CoverageGrid,
    },
}

impl MaskShape {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        match self {
            Self::Brush { strokes } => {
                validator.check(
                    !strokes.is_empty(),
                    &format!("{path}.strokes"),
                    "must contain at least one stroke",
                );
                validator.check(
                    strokes.len() <= 256,
                    &format!("{path}.strokes"),
                    "must contain at most 256 strokes",
                );
                for (index, stroke) in strokes.iter().enumerate() {
                    stroke.validate(validator, &format!("{path}.strokes[{index}]"));
                }
            }
            Self::Linear { start, end } => {
                validator.normalized_point(&format!("{path}.start"), *start);
                validator.normalized_point(&format!("{path}.end"), *end);
                let dx = end.x - start.x;
                let dy = end.y - start.y;
                validator.check(
                    dx * dx + dy * dy > 1.0e-12,
                    &format!("{path}.end"),
                    "must differ from start",
                );
            }
            Self::Radial {
                center,
                radius_x,
                radius_y,
                rotation_degrees,
            } => {
                validator.normalized_point(&format!("{path}.center"), *center);
                validator.range(&format!("{path}.radius_x"), *radius_x, 0.001, 2.0);
                validator.range(&format!("{path}.radius_y"), *radius_y, 0.001, 2.0);
                validator.range(
                    &format!("{path}.rotation_degrees"),
                    *rotation_degrees,
                    -180.0,
                    180.0,
                );
            }
            Self::Luminosity { min, max } => {
                validator.unit(&format!("{path}.min"), *min);
                validator.unit(&format!("{path}.max"), *max);
                validator.check(min <= max, &format!("{path}.min"), "must not exceed max");
            }
            Self::ColorRange(range) => range.validate(validator, &format!("{path}.color_range")),
            Self::External { source, grid } => {
                let count = source.chars().count();
                validator.check(
                    (1..=128).contains(&count),
                    &format!("{path}.source"),
                    "source must be 1 to 128 characters",
                );
                grid.validate(validator, &format!("{path}.grid"));
            }
        }
    }
}

impl StableHash for MaskShape {
    fn hash_into(&self, builder: &mut HashBuilder) {
        match self {
            Self::Brush { strokes } => {
                0u8.hash_into(builder);
                strokes.hash_into(builder);
            }
            Self::Linear { start, end } => {
                1u8.hash_into(builder);
                start.hash_into(builder);
                end.hash_into(builder);
            }
            Self::Radial {
                center,
                radius_x,
                radius_y,
                rotation_degrees,
            } => {
                2u8.hash_into(builder);
                center.hash_into(builder);
                radius_x.hash_into(builder);
                radius_y.hash_into(builder);
                rotation_degrees.hash_into(builder);
            }
            Self::Luminosity { min, max } => {
                3u8.hash_into(builder);
                min.hash_into(builder);
                max.hash_into(builder);
            }
            Self::ColorRange(range) => {
                4u8.hash_into(builder);
                range.hash_into(builder);
            }
            Self::External { source, grid } => {
                5u8.hash_into(builder);
                source.hash_into(builder);
                grid.hash_into(builder);
            }
        }
    }
}

/// One masking component in a local adjustment.
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    pub id: u64,
    pub name: Option<String>,
    pub shape: MaskShape,
    pub combine: MaskCombine,
    pub invert: bool,
    pub feather: f32,
    pub density: f32,
}

impl Mask {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.check(
            self.id != 0,
            &format!("{path}.id"),
            "identifier must be nonzero",
        );
        validator.optional_name(&format!("{path}.name"), &self.name);
        self.shape.validate(validator, &format!("{path}.shape"));
        validator.range(&format!("{path}.feather"), self.feather, 0.0, 100.0);
        validator.range(&format!("{path}.density"), self.density, 0.0, 100.0);
    }
}

crate::hash_fields!(Mask {
    id,
    name,
    shape,
    combine,
    invert,
    feather,
    density,
});

/// Local adjustment sliders. Exposure covers dodge and burn.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalSliders {
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    pub temperature: f32,
    pub tint: f32,
    pub saturation: f32,
    pub vibrance: f32,
    pub clarity: f32,
    pub texture: f32,
    pub dehaze: f32,
    pub sharpness: f32,
    pub noise_reduction: f32,
    pub moire: f32,
    pub colorize_hue: f32,
    pub colorize_amount: f32,
}

impl Default for LocalSliders {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            temperature: 0.0,
            tint: 0.0,
            saturation: 0.0,
            vibrance: 0.0,
            clarity: 0.0,
            texture: 0.0,
            dehaze: 0.0,
            sharpness: 0.0,
            noise_reduction: 0.0,
            moire: 0.0,
            colorize_hue: 0.0,
            colorize_amount: 0.0,
        }
    }
}

impl LocalSliders {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.exposure"), self.exposure, -5.0, 5.0);
        for (name, value) in [
            ("contrast", self.contrast),
            ("highlights", self.highlights),
            ("shadows", self.shadows),
            ("whites", self.whites),
            ("blacks", self.blacks),
            ("temperature", self.temperature),
            ("tint", self.tint),
            ("saturation", self.saturation),
            ("vibrance", self.vibrance),
            ("clarity", self.clarity),
            ("texture", self.texture),
            ("dehaze", self.dehaze),
            ("sharpness", self.sharpness),
            ("moire", self.moire),
        ] {
            validator.range(&format!("{path}.{name}"), value, -100.0, 100.0);
        }
        validator.range(
            &format!("{path}.noise_reduction"),
            self.noise_reduction,
            0.0,
            100.0,
        );
        validator.range(
            &format!("{path}.colorize_hue"),
            self.colorize_hue,
            0.0,
            360.0,
        );
        validator.range(
            &format!("{path}.colorize_amount"),
            self.colorize_amount,
            0.0,
            100.0,
        );
    }
}

crate::hash_fields!(LocalSliders {
    exposure,
    contrast,
    highlights,
    shadows,
    whites,
    blacks,
    temperature,
    tint,
    saturation,
    vibrance,
    clarity,
    texture,
    dehaze,
    sharpness,
    noise_reduction,
    moire,
    colorize_hue,
    colorize_amount,
});

/// One local adjustment and its mask stack.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalAdjustment {
    pub id: u64,
    pub name: Option<String>,
    pub masks: Vec<Mask>,
    pub enabled: bool,
    pub sliders: LocalSliders,
}

impl LocalAdjustment {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.check(
            self.id != 0,
            &format!("{path}.id"),
            "identifier must be nonzero",
        );
        validator.optional_name(&format!("{path}.name"), &self.name);
        validator.check(
            !self.masks.is_empty(),
            &format!("{path}.masks"),
            "must contain at least one mask",
        );
        validator.check(
            self.masks.len() <= 32,
            &format!("{path}.masks"),
            "must contain at most 32 masks",
        );
        if let Some(first) = self.masks.first() {
            validator.check(
                first.combine == MaskCombine::Replace,
                &format!("{path}.masks[0].combine"),
                "the first mask must replace",
            );
        }
        for (index, mask) in self.masks.iter().enumerate() {
            mask.validate(validator, &format!("{path}.masks[{index}]"));
        }
        self.sliders.validate(validator, &format!("{path}.sliders"));
    }
}

crate::hash_fields!(LocalAdjustment {
    id,
    name,
    masks,
    enabled,
    sliders,
});

/// Repair operation kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum RepairKind {
    #[default]
    Heal,
    Clone,
    Patch,
}

impl StableHash for RepairKind {
    fn hash_into(&self, builder: &mut HashBuilder) {
        let tag: u8 = match self {
            Self::Heal => 0,
            Self::Clone => 1,
            Self::Patch => 2,
        };
        crate::frame::StableHash::hash_into(&tag, builder);
    }
}

/// One heal, clone, or patch spot.
#[derive(Clone, Debug, PartialEq)]
pub struct RepairSettings {
    pub id: u64,
    pub kind: RepairKind,
    pub center: NormalizedPoint,
    /// Radius as a fraction of the shorter image edge, `0..=1`.
    pub radius: f32,
    pub source: Option<NormalizedPoint>,
    pub feather: f32,
    pub opacity: f32,
    pub enabled: bool,
}

impl RepairSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.check(
            self.id != 0,
            &format!("{path}.id"),
            "identifier must be nonzero",
        );
        validator.normalized_point(&format!("{path}.center"), self.center);
        validator.range(&format!("{path}.radius"), self.radius, 0.001, 1.0);
        if let Some(source) = self.source {
            validator.normalized_point(&format!("{path}.source"), source);
        }
        if self.kind == RepairKind::Clone && self.source.is_none() {
            validator.issue(&format!("{path}.source"), "clone requires a source point");
        }
        validator.unit(&format!("{path}.feather"), self.feather);
        validator.unit(&format!("{path}.opacity"), self.opacity);
    }
}

crate::hash_fields!(RepairSettings {
    id,
    kind,
    center,
    radius,
    source,
    feather,
    opacity,
    enabled,
});

/// Dust and scratch detection settings.
#[derive(Clone, Debug, PartialEq)]
pub struct DustSettings {
    pub detect: bool,
    pub threshold: f32,
    pub infrared_cleanup: bool,
}

impl Default for DustSettings {
    fn default() -> Self {
        Self {
            detect: false,
            threshold: 0.08,
            infrared_cleanup: false,
        }
    }
}

impl DustSettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        validator.unit("dust.threshold", self.threshold);
    }
}

crate::hash_fields!(DustSettings {
    detect,
    threshold,
    infrared_cleanup,
});
