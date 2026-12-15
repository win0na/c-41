//! Detail, noise reduction, defringe, and lens settings.

use super::Validator;

/// Capture sharpening controls.
#[derive(Clone, Debug, PartialEq)]
pub struct SharpeningSettings {
    /// Amount, `0..=150`.
    pub amount: f32,
    /// Radius in pixels, `0.5..=3.0`.
    pub radius: f32,
    /// Detail, `0..=100`.
    pub detail: f32,
    /// Masking, `0..=100`.
    pub masking: f32,
    /// Edge threshold, `0..=100`.
    pub threshold: f32,
}

impl Default for SharpeningSettings {
    fn default() -> Self {
        Self {
            amount: 0.0,
            radius: 1.0,
            detail: 0.0,
            masking: 0.0,
            threshold: 0.0,
        }
    }
}

impl SharpeningSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.amount"), self.amount, 0.0, 150.0);
        validator.range(&format!("{path}.radius"), self.radius, 0.5, 3.0);
        validator.range(&format!("{path}.detail"), self.detail, 0.0, 100.0);
        validator.range(&format!("{path}.masking"), self.masking, 0.0, 100.0);
        validator.range(&format!("{path}.threshold"), self.threshold, 0.0, 100.0);
    }
}

crate::hash_fields!(SharpeningSettings {
    amount,
    radius,
    detail,
    masking,
    threshold,
});

/// Luminance and chroma noise reduction.
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseReductionSettings {
    /// Luminance reduction, `0..=100`.
    pub luminance: f32,
    /// Luminance detail retention, `0..=100`.
    pub luminance_detail: f32,
    /// Chroma reduction, `0..=100`.
    pub color: f32,
    /// Chroma detail retention, `0..=100`.
    pub color_detail: f32,
}

impl Default for NoiseReductionSettings {
    fn default() -> Self {
        Self {
            luminance: 0.0,
            luminance_detail: 0.0,
            color: 0.0,
            color_detail: 0.0,
        }
    }
}

impl NoiseReductionSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.luminance"), self.luminance, 0.0, 100.0);
        validator.range(
            &format!("{path}.luminance_detail"),
            self.luminance_detail,
            0.0,
            100.0,
        );
        validator.range(&format!("{path}.color"), self.color, 0.0, 100.0);
        validator.range(
            &format!("{path}.color_detail"),
            self.color_detail,
            0.0,
            100.0,
        );
    }
}

crate::hash_fields!(NoiseReductionSettings {
    luminance,
    luminance_detail,
    color,
    color_detail,
});

/// Defringe controls for purple and green fringes plus lateral color correction.
#[derive(Clone, Debug, PartialEq)]
pub struct DefringeSettings {
    pub purple_amount: f32,
    pub purple_hue_low: f32,
    pub purple_hue_high: f32,
    pub green_amount: f32,
    pub green_hue_low: f32,
    pub green_hue_high: f32,
    pub red_cyan: f32,
    pub blue_yellow: f32,
}

impl Default for DefringeSettings {
    fn default() -> Self {
        Self {
            purple_amount: 0.0,
            purple_hue_low: 30.0,
            purple_hue_high: 70.0,
            green_amount: 0.0,
            green_hue_low: 120.0,
            green_hue_high: 180.0,
            red_cyan: 0.0,
            blue_yellow: 0.0,
        }
    }
}

impl DefringeSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(
            &format!("{path}.purple_amount"),
            self.purple_amount,
            0.0,
            100.0,
        );
        validator.range(
            &format!("{path}.purple_hue_low"),
            self.purple_hue_low,
            0.0,
            360.0,
        );
        validator.range(
            &format!("{path}.purple_hue_high"),
            self.purple_hue_high,
            0.0,
            360.0,
        );
        validator.check(
            self.purple_hue_low < self.purple_hue_high,
            &format!("{path}.purple_hue_low"),
            "must be below purple_hue_high",
        );
        validator.range(
            &format!("{path}.green_amount"),
            self.green_amount,
            0.0,
            100.0,
        );
        validator.range(
            &format!("{path}.green_hue_low"),
            self.green_hue_low,
            0.0,
            360.0,
        );
        validator.range(
            &format!("{path}.green_hue_high"),
            self.green_hue_high,
            0.0,
            360.0,
        );
        validator.check(
            self.green_hue_low < self.green_hue_high,
            &format!("{path}.green_hue_low"),
            "must be below green_hue_high",
        );
        validator.range(&format!("{path}.red_cyan"), self.red_cyan, -100.0, 100.0);
        validator.range(
            &format!("{path}.blue_yellow"),
            self.blue_yellow,
            -100.0,
            100.0,
        );
    }
}

crate::hash_fields!(DefringeSettings {
    purple_amount,
    purple_hue_low,
    purple_hue_high,
    green_amount,
    green_hue_low,
    green_hue_high,
    red_cyan,
    blue_yellow,
});

/// Lens correction parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct LensCorrectionSettings {
    pub distortion_amount: f32,
    pub vignette_amount: f32,
    pub vignette_midpoint: f32,
    pub chromatic_aberration_red_cyan: f32,
    pub chromatic_aberration_blue_yellow: f32,
}

impl Default for LensCorrectionSettings {
    fn default() -> Self {
        Self {
            distortion_amount: 0.0,
            vignette_amount: 0.0,
            vignette_midpoint: 50.0,
            chromatic_aberration_red_cyan: 0.0,
            chromatic_aberration_blue_yellow: 0.0,
        }
    }
}

impl LensCorrectionSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(
            &format!("{path}.distortion_amount"),
            self.distortion_amount,
            -100.0,
            100.0,
        );
        validator.range(
            &format!("{path}.vignette_amount"),
            self.vignette_amount,
            -100.0,
            100.0,
        );
        validator.range(
            &format!("{path}.vignette_midpoint"),
            self.vignette_midpoint,
            0.0,
            100.0,
        );
        validator.range(
            &format!("{path}.chromatic_aberration_red_cyan"),
            self.chromatic_aberration_red_cyan,
            -100.0,
            100.0,
        );
        validator.range(
            &format!("{path}.chromatic_aberration_blue_yellow"),
            self.chromatic_aberration_blue_yellow,
            -100.0,
            100.0,
        );
    }
}

crate::hash_fields!(LensCorrectionSettings {
    distortion_amount,
    vignette_amount,
    vignette_midpoint,
    chromatic_aberration_red_cyan,
    chromatic_aberration_blue_yellow,
});

/// All detail and optics settings.
#[derive(Clone, Debug, PartialEq)]
pub struct DetailSettings {
    pub texture: f32,
    pub clarity: f32,
    pub dehaze: f32,
    pub sharpening: SharpeningSettings,
    pub noise_reduction: NoiseReductionSettings,
    pub defringe: DefringeSettings,
    pub lens: LensCorrectionSettings,
}

impl Default for DetailSettings {
    fn default() -> Self {
        Self {
            texture: 0.0,
            clarity: 0.0,
            dehaze: 0.0,
            sharpening: SharpeningSettings::default(),
            noise_reduction: NoiseReductionSettings::default(),
            defringe: DefringeSettings::default(),
            lens: LensCorrectionSettings::default(),
        }
    }
}

impl DetailSettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        validator.range("detail.texture", self.texture, -100.0, 100.0);
        validator.range("detail.clarity", self.clarity, -100.0, 100.0);
        validator.range("detail.dehaze", self.dehaze, -100.0, 100.0);
        self.sharpening.validate(validator, "detail.sharpening");
        self.noise_reduction
            .validate(validator, "detail.noise_reduction");
        self.defringe.validate(validator, "detail.defringe");
        self.lens.validate(validator, "detail.lens");
    }
}

crate::hash_fields!(DetailSettings {
    texture,
    clarity,
    dehaze,
    sharpening,
    noise_reduction,
    defringe,
    lens,
});
