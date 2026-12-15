//! Crop, straighten, rotation, perspective, and resize settings.

use super::Validator;
use crate::frame::{HashBuilder, MAX_DIMENSION, NormalizedRect, StableHash};

/// Quarter-turn rotation for display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Rotation {
    #[default]
    None,
    Clockwise90,
    Clockwise180,
    Clockwise270,
}

impl Rotation {
    /// Converts quarter turns modulo four.
    pub const fn from_quarter_turns(turns: u32) -> Self {
        match turns % 4 {
            0 => Self::None,
            1 => Self::Clockwise90,
            2 => Self::Clockwise180,
            _ => Self::Clockwise270,
        }
    }

    /// Returns the number of clockwise quarter turns.
    pub const fn quarter_turns(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Clockwise90 => 1,
            Self::Clockwise180 => 2,
            Self::Clockwise270 => 3,
        }
    }
}

impl StableHash for Rotation {
    fn hash_into(&self, builder: &mut HashBuilder) {
        crate::frame::StableHash::hash_into(&self.quarter_turns(), builder);
    }
}

/// Perspective and keystone correction.
#[derive(Clone, Debug, PartialEq)]
pub struct PerspectiveSettings {
    pub vertical: f32,
    pub horizontal: f32,
    pub rotate: f32,
    pub aspect: f32,
    pub scale: f32,
}

impl Default for PerspectiveSettings {
    fn default() -> Self {
        Self {
            vertical: 0.0,
            horizontal: 0.0,
            rotate: 0.0,
            aspect: 0.0,
            scale: 100.0,
        }
    }
}

impl PerspectiveSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.vertical"), self.vertical, -100.0, 100.0);
        validator.range(
            &format!("{path}.horizontal"),
            self.horizontal,
            -100.0,
            100.0,
        );
        validator.range(&format!("{path}.rotate"), self.rotate, -45.0, 45.0);
        validator.range(&format!("{path}.aspect"), self.aspect, -100.0, 100.0);
        validator.range(&format!("{path}.scale"), self.scale, 1.0, 200.0);
    }
}

crate::hash_fields!(PerspectiveSettings {
    vertical,
    horizontal,
    rotate,
    aspect,
    scale,
});

/// Resampling filter choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ResampleMethod {
    Bilinear,
    #[default]
    Bicubic,
    Lanczos,
}

impl StableHash for ResampleMethod {
    fn hash_into(&self, builder: &mut HashBuilder) {
        let tag: u8 = match self {
            Self::Bilinear => 0,
            Self::Bicubic => 1,
            Self::Lanczos => 2,
        };
        crate::frame::StableHash::hash_into(&tag, builder);
    }
}

/// Output resize request. A single dimension preserves aspect ratio.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResizeSettings {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub allow_upscale: bool,
    pub method: ResampleMethod,
}

impl ResizeSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.check(
            self.width.is_some() || self.height.is_some(),
            path,
            "must set width, height, or both",
        );
        for (name, value) in [("width", self.width), ("height", self.height)] {
            if let Some(value) = value {
                validator.check(
                    (1..=MAX_DIMENSION).contains(&value),
                    &format!("{path}.{name}"),
                    &format!("must be between 1 and {MAX_DIMENSION}"),
                );
            }
        }
    }
}

impl StableHash for ResizeSettings {
    fn hash_into(&self, builder: &mut HashBuilder) {
        self.width.hash_into(builder);
        self.height.hash_into(builder);
        self.allow_upscale.hash_into(builder);
        self.method.hash_into(builder);
    }
}

/// Geometry settings.
#[derive(Clone, Debug, PartialEq)]
pub struct GeometrySettings {
    pub crop: NormalizedRect,
    pub straighten_angle: f32,
    pub rotation: Rotation,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub perspective: PerspectiveSettings,
}

impl Default for GeometrySettings {
    fn default() -> Self {
        Self {
            crop: NormalizedRect::full(),
            straighten_angle: 0.0,
            rotation: Rotation::None,
            flip_horizontal: false,
            flip_vertical: false,
            perspective: PerspectiveSettings::default(),
        }
    }
}

impl GeometrySettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        validator.normalized_rect("geometry.crop", self.crop);
        validator.range(
            "geometry.straighten_angle",
            self.straighten_angle,
            -45.0,
            45.0,
        );
        self.perspective.validate(validator, "geometry.perspective");
    }
}

crate::hash_fields!(GeometrySettings {
    crop,
    straighten_angle,
    rotation,
    flip_horizontal,
    flip_vertical,
    perspective,
});
