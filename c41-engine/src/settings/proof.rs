//! Soft-proofing and output-profile settings.

use super::Validator;
use crate::frame::{HashBuilder, StableHash};

/// A named or embedded output color profile.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum OutputProfile {
    #[default]
    Srgb,
    AdobeRgb,
    ProPhoto,
    EmbeddedIcc {
        name: String,
        data: Vec<u8>,
    },
}

impl OutputProfile {
    /// Human-readable profile name.
    pub fn name(&self) -> &str {
        match self {
            Self::Srgb => "sRGB",
            Self::AdobeRgb => "Adobe RGB (1998)",
            Self::ProPhoto => "ProPhoto RGB",
            Self::EmbeddedIcc { name, .. } => name,
        }
    }

    /// Embedded ICC bytes when the profile is user supplied.
    pub fn icc_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::EmbeddedIcc { data, .. } => Some(data),
            _ => None,
        }
    }

    pub(super) fn validate_with_path(&self, validator: &mut Validator, path: &str) {
        if let Self::EmbeddedIcc { name, data } = self {
            let count = name.chars().count();
            validator.check(
                (1..=128).contains(&count),
                &format!("{path}.name"),
                "profile name must be 1 to 128 characters",
            );
            validator.check(
                !data.is_empty(),
                &format!("{path}.data"),
                "embedded ICC data must not be empty",
            );
            validator.check(
                data.len() <= 16 * 1024 * 1024,
                &format!("{path}.data"),
                "embedded ICC data exceeds 16 MiB",
            );
        }
    }
}

impl StableHash for OutputProfile {
    fn hash_into(&self, builder: &mut HashBuilder) {
        match self {
            Self::Srgb => 0u8.hash_into(builder),
            Self::AdobeRgb => 1u8.hash_into(builder),
            Self::ProPhoto => 2u8.hash_into(builder),
            Self::EmbeddedIcc { name, data } => {
                3u8.hash_into(builder);
                name.hash_into(builder);
                data.hash_into(builder);
            }
        }
    }
}

/// ICC rendering intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum RenderingIntent {
    Perceptual,
    #[default]
    RelativeColorimetric,
    Saturation,
    AbsoluteColorimetric,
}

impl RenderingIntent {
    /// Stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Perceptual => "perceptual",
            Self::RelativeColorimetric => "relative-colorimetric",
            Self::Saturation => "saturation",
            Self::AbsoluteColorimetric => "absolute-colorimetric",
        }
    }
}

impl StableHash for RenderingIntent {
    fn hash_into(&self, builder: &mut HashBuilder) {
        let tag: u8 = match self {
            Self::Perceptual => 0,
            Self::RelativeColorimetric => 1,
            Self::Saturation => 2,
            Self::AbsoluteColorimetric => 3,
        };
        crate::frame::StableHash::hash_into(&tag, builder);
    }
}

/// Explicit paper-white and ink-black simulation colors.
#[derive(Clone, Debug, PartialEq)]
pub struct ProofSimulation {
    pub paper_white: [f32; 3],
    pub ink_black: [f32; 3],
}

impl Default for ProofSimulation {
    fn default() -> Self {
        Self {
            paper_white: [1.0; 3],
            ink_black: [0.0; 3],
        }
    }
}

impl ProofSimulation {
    pub(super) fn validate(&self, validator: &mut Validator, path: &str) {
        for (index, value) in self.paper_white.iter().enumerate() {
            validator.unit(&format!("{path}.paper_white[{index}]"), *value);
        }
        for (index, value) in self.ink_black.iter().enumerate() {
            validator.unit(&format!("{path}.ink_black[{index}]"), *value);
        }
    }
}

crate::hash_fields!(ProofSimulation {
    paper_white,
    ink_black,
});

/// Soft-proof settings.
#[derive(Clone, Debug, PartialEq)]
pub struct ProofSettings {
    pub enabled: bool,
    pub profile: Option<OutputProfile>,
    pub intent: RenderingIntent,
    pub black_point_compensation: bool,
    pub simulation: Option<ProofSimulation>,
    pub gamut_warning: bool,
    pub proof_copy: bool,
}

impl Default for ProofSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            profile: None,
            intent: RenderingIntent::RelativeColorimetric,
            black_point_compensation: true,
            simulation: None,
            gamut_warning: false,
            proof_copy: false,
        }
    }
}

impl ProofSettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        if self.enabled && self.profile.is_none() {
            validator.issue("proof.profile", "is required when proofing is enabled");
        }
        if let Some(profile) = &self.profile {
            profile.validate_with_path(validator, "proof.profile");
        }
        if let Some(simulation) = &self.simulation {
            simulation.validate(validator, "proof.simulation");
        }
    }
}

crate::hash_fields!(ProofSettings {
    enabled,
    profile,
    intent,
    black_point_compensation,
    simulation,
    gamut_warning,
    proof_copy,
});
