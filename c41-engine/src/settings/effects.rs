//! Grain, vignette, glow, bloom, and halation settings.

use super::Validator;

/// Grain controls, including preservation of scan grain.
#[derive(Clone, Debug, PartialEq)]
pub struct GrainSettings {
    pub enabled: bool,
    /// Keep the scan's existing grain when noise reduction runs.
    pub preserve: bool,
    pub amount: f32,
    pub size: f32,
    pub roughness: f32,
}

impl Default for GrainSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preserve: true,
            amount: 0.0,
            size: 25.0,
            roughness: 50.0,
        }
    }
}

impl GrainSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.amount"), self.amount, 0.0, 100.0);
        validator.range(&format!("{path}.size"), self.size, 0.0, 100.0);
        validator.range(&format!("{path}.roughness"), self.roughness, 0.0, 100.0);
    }
}

crate::hash_fields!(GrainSettings {
    enabled,
    preserve,
    amount,
    size,
    roughness,
});

/// Post-crop vignette controls.
#[derive(Clone, Debug, PartialEq)]
pub struct VignetteSettings {
    pub amount: f32,
    pub midpoint: f32,
    pub roundness: f32,
    pub feather: f32,
    pub highlights: f32,
}

impl Default for VignetteSettings {
    fn default() -> Self {
        Self {
            amount: 0.0,
            midpoint: 50.0,
            roundness: 0.0,
            feather: 50.0,
            highlights: 0.0,
        }
    }
}

impl VignetteSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.amount"), self.amount, -100.0, 100.0);
        validator.range(&format!("{path}.midpoint"), self.midpoint, 0.0, 100.0);
        validator.range(&format!("{path}.roundness"), self.roundness, -100.0, 100.0);
        validator.range(&format!("{path}.feather"), self.feather, 0.0, 100.0);
        validator.range(&format!("{path}.highlights"), self.highlights, 0.0, 100.0);
    }
}

crate::hash_fields!(VignetteSettings {
    amount,
    midpoint,
    roundness,
    feather,
    highlights,
});

/// Film-lab glow, bloom, and halation amounts.
#[derive(Clone, Debug, PartialEq)]
pub struct GlowSettings {
    pub glow: f32,
    pub bloom: f32,
    pub halation: f32,
}

impl Default for GlowSettings {
    fn default() -> Self {
        Self {
            glow: 0.0,
            bloom: 0.0,
            halation: 0.0,
        }
    }
}

impl GlowSettings {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.glow"), self.glow, 0.0, 100.0);
        validator.range(&format!("{path}.bloom"), self.bloom, 0.0, 100.0);
        validator.range(&format!("{path}.halation"), self.halation, 0.0, 100.0);
    }
}

crate::hash_fields!(GlowSettings {
    glow,
    bloom,
    halation,
});

/// All effects settings.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct EffectsSettings {
    pub grain: GrainSettings,
    pub vignette: VignetteSettings,
    pub glow: GlowSettings,
}

impl EffectsSettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        self.grain.validate(validator, "effects.grain");
        self.vignette.validate(validator, "effects.vignette");
        self.glow.validate(validator, "effects.glow");
    }
}

crate::hash_fields!(EffectsSettings {
    grain,
    vignette,
    glow,
});
