//! Color, white balance, color mixer, grading, and LUT settings.

use super::Validator;

/// Relative temperature and tint controls, `-100..=100`.
#[derive(Clone, Debug, PartialEq)]
pub struct WhiteBalanceSettings {
    pub temperature: f32,
    pub tint: f32,
}

impl Default for WhiteBalanceSettings {
    fn default() -> Self {
        Self {
            temperature: 0.0,
            tint: 0.0,
        }
    }
}

impl WhiteBalanceSettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        validator.range("white_balance.temperature", self.temperature, -100.0, 100.0);
        validator.range("white_balance.tint", self.tint, -100.0, 100.0);
    }
}

crate::hash_fields!(WhiteBalanceSettings { temperature, tint });

/// One band of the eight-band HSL mixer.
#[derive(Clone, Debug, PartialEq)]
pub struct HslBand {
    pub hue: f32,
    pub saturation: f32,
    pub luminance: f32,
}

impl Default for HslBand {
    fn default() -> Self {
        Self {
            hue: 0.0,
            saturation: 0.0,
            luminance: 0.0,
        }
    }
}

impl HslBand {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.hue"), self.hue, -100.0, 100.0);
        validator.range(
            &format!("{path}.saturation"),
            self.saturation,
            -100.0,
            100.0,
        );
        validator.range(&format!("{path}.luminance"), self.luminance, -100.0, 100.0);
    }
}

crate::hash_fields!(HslBand {
    hue,
    saturation,
    luminance,
});

/// PV6 eight-band color mixer.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ColorMixer {
    pub red: HslBand,
    pub orange: HslBand,
    pub yellow: HslBand,
    pub green: HslBand,
    pub aqua: HslBand,
    pub blue: HslBand,
    pub purple: HslBand,
    pub magenta: HslBand,
}

impl ColorMixer {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        self.red.validate(validator, &format!("{path}.red"));
        self.orange.validate(validator, &format!("{path}.orange"));
        self.yellow.validate(validator, &format!("{path}.yellow"));
        self.green.validate(validator, &format!("{path}.green"));
        self.aqua.validate(validator, &format!("{path}.aqua"));
        self.blue.validate(validator, &format!("{path}.blue"));
        self.purple.validate(validator, &format!("{path}.purple"));
        self.magenta.validate(validator, &format!("{path}.magenta"));
    }
}

crate::hash_fields!(ColorMixer {
    red,
    orange,
    yellow,
    green,
    aqua,
    blue,
    purple,
    magenta,
});

/// Monochrome channel mixer.
#[derive(Clone, Debug, PartialEq)]
pub struct BlackAndWhiteMixer {
    pub enabled: bool,
    pub red: f32,
    pub orange: f32,
    pub yellow: f32,
    pub green: f32,
    pub aqua: f32,
    pub blue: f32,
    pub purple: f32,
    pub magenta: f32,
}

impl Default for BlackAndWhiteMixer {
    fn default() -> Self {
        Self {
            enabled: false,
            red: 0.0,
            orange: 0.0,
            yellow: 0.0,
            green: 0.0,
            aqua: 0.0,
            blue: 0.0,
            purple: 0.0,
            magenta: 0.0,
        }
    }
}

impl BlackAndWhiteMixer {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        for (name, value) in [
            ("red", self.red),
            ("orange", self.orange),
            ("yellow", self.yellow),
            ("green", self.green),
            ("aqua", self.aqua),
            ("blue", self.blue),
            ("purple", self.purple),
            ("magenta", self.magenta),
        ] {
            validator.range(&format!("{path}.{name}"), value, -200.0, 200.0);
        }
    }
}

crate::hash_fields!(BlackAndWhiteMixer {
    enabled,
    red,
    orange,
    yellow,
    green,
    aqua,
    blue,
    purple,
    magenta,
});

/// One targeted color-range adjustment.
#[derive(Clone, Debug, PartialEq)]
pub struct PointColorAdjustment {
    pub enabled: bool,
    /// Linear RGB sample of the targeted color.
    pub sample: [f32; 3],
    pub hue_shift: f32,
    pub saturation_shift: f32,
    pub luminance_shift: f32,
    pub hue_range: f32,
    pub saturation_range: f32,
    pub luminance_range: f32,
}

impl Default for PointColorAdjustment {
    fn default() -> Self {
        Self {
            enabled: false,
            sample: [0.5, 0.5, 0.5],
            hue_shift: 0.0,
            saturation_shift: 0.0,
            luminance_shift: 0.0,
            hue_range: 50.0,
            saturation_range: 50.0,
            luminance_range: 50.0,
        }
    }
}

impl PointColorAdjustment {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        for (index, value) in self.sample.iter().enumerate() {
            validator.unit(&format!("{path}.sample[{index}]"), *value);
        }
        validator.range(&format!("{path}.hue_shift"), self.hue_shift, -100.0, 100.0);
        validator.range(
            &format!("{path}.saturation_shift"),
            self.saturation_shift,
            -100.0,
            100.0,
        );
        validator.range(
            &format!("{path}.luminance_shift"),
            self.luminance_shift,
            -100.0,
            100.0,
        );
        validator.range(&format!("{path}.hue_range"), self.hue_range, 0.0, 100.0);
        validator.range(
            &format!("{path}.saturation_range"),
            self.saturation_range,
            0.0,
            100.0,
        );
        validator.range(
            &format!("{path}.luminance_range"),
            self.luminance_range,
            0.0,
            100.0,
        );
    }
}

crate::hash_fields!(PointColorAdjustment {
    enabled,
    sample,
    hue_shift,
    saturation_shift,
    luminance_shift,
    hue_range,
    saturation_range,
    luminance_range,
});

/// One grading wheel for shadows, midtones, highlights, or global.
#[derive(Clone, Debug, PartialEq)]
pub struct HueSatLum {
    pub hue: f32,
    pub saturation: f32,
    pub luminance: f32,
}

impl Default for HueSatLum {
    fn default() -> Self {
        Self {
            hue: 0.0,
            saturation: 0.0,
            luminance: 0.0,
        }
    }
}

impl HueSatLum {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.hue"), self.hue, 0.0, 360.0);
        validator.range(
            &format!("{path}.saturation"),
            self.saturation,
            -100.0,
            100.0,
        );
        validator.range(&format!("{path}.luminance"), self.luminance, -100.0, 100.0);
    }
}

crate::hash_fields!(HueSatLum {
    hue,
    saturation,
    luminance,
});

/// Three-way color grading with global controls.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorGrading {
    pub shadows: HueSatLum,
    pub midtones: HueSatLum,
    pub highlights: HueSatLum,
    pub global: HueSatLum,
    pub blending: f32,
    pub balance: f32,
}

impl Default for ColorGrading {
    fn default() -> Self {
        Self {
            shadows: HueSatLum::default(),
            midtones: HueSatLum::default(),
            highlights: HueSatLum::default(),
            global: HueSatLum::default(),
            blending: 50.0,
            balance: 0.0,
        }
    }
}

impl ColorGrading {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        self.shadows.validate(validator, &format!("{path}.shadows"));
        self.midtones
            .validate(validator, &format!("{path}.midtones"));
        self.highlights
            .validate(validator, &format!("{path}.highlights"));
        self.global.validate(validator, &format!("{path}.global"));
        validator.range(&format!("{path}.blending"), self.blending, 0.0, 100.0);
        validator.range(&format!("{path}.balance"), self.balance, -100.0, 100.0);
    }
}

crate::hash_fields!(ColorGrading {
    shadows,
    midtones,
    highlights,
    global,
    blending,
    balance,
});

/// Legacy two-tone split toning.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitToning {
    pub shadow_hue: f32,
    pub shadow_saturation: f32,
    pub highlight_hue: f32,
    pub highlight_saturation: f32,
    pub balance: f32,
}

impl Default for SplitToning {
    fn default() -> Self {
        Self {
            shadow_hue: 0.0,
            shadow_saturation: 0.0,
            highlight_hue: 0.0,
            highlight_saturation: 0.0,
            balance: 0.0,
        }
    }
}

impl SplitToning {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.shadow_hue"), self.shadow_hue, 0.0, 360.0);
        validator.range(
            &format!("{path}.shadow_saturation"),
            self.shadow_saturation,
            0.0,
            100.0,
        );
        validator.range(
            &format!("{path}.highlight_hue"),
            self.highlight_hue,
            0.0,
            360.0,
        );
        validator.range(
            &format!("{path}.highlight_saturation"),
            self.highlight_saturation,
            0.0,
            100.0,
        );
        validator.range(&format!("{path}.balance"), self.balance, -100.0, 100.0);
    }
}

crate::hash_fields!(SplitToning {
    shadow_hue,
    shadow_saturation,
    highlight_hue,
    highlight_saturation,
    balance,
});

/// A three-dimensional lookup table.
#[derive(Clone, Debug, PartialEq)]
pub struct LutTable {
    /// Grid size per axis, `2..=129`.
    pub size: u32,
    /// RGB entries in red-fastest, then green, then blue order.
    pub entries: Vec<[f32; 3]>,
}

impl LutTable {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.check(
            (2..=129).contains(&self.size),
            &format!("{path}.size"),
            "must be between 2 and 129",
        );
        let expected = (self.size as usize)
            .checked_mul(self.size as usize)
            .and_then(|value| value.checked_mul(self.size as usize));
        if let Some(expected) = expected {
            validator.check(
                self.entries.len() == expected,
                &format!("{path}.entries"),
                &format!("expected {expected} lookup entries"),
            );
        }
        for (index, entry) in self.entries.iter().enumerate() {
            for (channel, value) in entry.iter().enumerate() {
                validator.unit(&format!("{path}.entries[{index}][{channel}]"), *value);
            }
        }
    }
}

crate::hash_fields!(LutTable { size, entries });

/// LUT application settings.
#[derive(Clone, Debug, PartialEq)]
pub struct LutSettings {
    pub enabled: bool,
    pub strength: f32,
    pub table: Option<LutTable>,
}

impl Default for LutSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            strength: 100.0,
            table: None,
        }
    }
}

impl LutSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.strength"), self.strength, 0.0, 100.0);
        if self.enabled && self.table.is_none() {
            validator.issue(
                &format!("{path}.table"),
                "is required when the LUT is enabled",
            );
        }
        if let Some(table) = &self.table {
            table.validate(validator, &format!("{path}.table"));
        }
    }
}

crate::hash_fields!(LutSettings {
    enabled,
    strength,
    table,
});

/// All color operations.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorSettings {
    pub vibrance: f32,
    pub saturation: f32,
    pub mixer: ColorMixer,
    pub black_and_white: BlackAndWhiteMixer,
    pub point_color: Vec<PointColorAdjustment>,
    pub color_grading: ColorGrading,
    pub split_toning: SplitToning,
    pub lut: LutSettings,
}

impl Default for ColorSettings {
    fn default() -> Self {
        Self {
            vibrance: 0.0,
            saturation: 0.0,
            mixer: ColorMixer::default(),
            black_and_white: BlackAndWhiteMixer::default(),
            point_color: Vec::new(),
            color_grading: ColorGrading::default(),
            split_toning: SplitToning::default(),
            lut: LutSettings::default(),
        }
    }
}

impl ColorSettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        validator.range("color.vibrance", self.vibrance, -100.0, 100.0);
        validator.range("color.saturation", self.saturation, -100.0, 100.0);
        self.mixer.validate(validator, "color.mixer");
        self.black_and_white
            .validate(validator, "color.black_and_white");
        for (index, adjustment) in self.point_color.iter().enumerate() {
            adjustment.validate(validator, &format!("color.point_color[{index}]"));
        }
        self.color_grading
            .validate(validator, "color.color_grading");
        self.split_toning.validate(validator, "color.split_toning");
        self.lut.validate(validator, "color.lut");
    }
}

crate::hash_fields!(ColorSettings {
    vibrance,
    saturation,
    mixer,
    black_and_white,
    point_color,
    color_grading,
    split_toning,
    lut,
});
