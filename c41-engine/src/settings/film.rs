//! Film-scan settings.

use super::Validator;
use crate::frame::{HashBuilder, NormalizedPoint, StableHash};

/// The scan polarity and inversion family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum FilmPolarity {
    /// A color negative that needs orange-mask removal and inversion.
    #[default]
    ColorNegative,
    /// A monochrome negative that needs inversion and channel selection.
    MonochromeNegative,
    /// A positive scan that skips inversion.
    Positive,
}

impl FilmPolarity {
    /// Stable text form for manifests and XMP.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ColorNegative => "color-negative",
            Self::MonochromeNegative => "monochrome-negative",
            Self::Positive => "positive",
        }
    }
}

impl StableHash for FilmPolarity {
    fn hash_into(&self, builder: &mut HashBuilder) {
        match self {
            Self::ColorNegative => 0u8,
            Self::MonochromeNegative => 1u8,
            Self::Positive => 2u8,
        }
        .hash_into(builder);
    }
}

/// Settings for film base measurement, inversion, and film presets.
#[derive(Clone, Debug, PartialEq)]
pub struct FilmSettings {
    pub polarity: FilmPolarity,
    pub stock: Option<String>,
    pub preset: Option<String>,
    /// Fraction of each edge left out of the border sample, `0..=0.45`.
    pub border: f32,
    /// Upper bound on border sample count.
    pub max_samples: u32,
    /// Balance channel medians to a common neutral.
    pub neutral: bool,
    /// Explicit linear-RGB film base override.
    pub base_override: Option<[f32; 3]>,
    /// Optional picker position that overrides the measured base.
    pub neutral_picker: Option<NormalizedPoint>,
}

impl Default for FilmSettings {
    fn default() -> Self {
        Self {
            polarity: FilmPolarity::ColorNegative,
            stock: None,
            preset: None,
            border: 0.08,
            max_samples: 1_000_000,
            neutral: true,
            base_override: None,
            neutral_picker: None,
        }
    }
}

impl FilmSettings {
    pub(super) fn validate(&self, validator: &mut Validator) {
        validator.optional_name("film.stock", &self.stock);
        validator.optional_name("film.preset", &self.preset);
        validator.range("film.border", self.border, 0.0, 0.45);
        validator.check(
            (1..=10_000_000).contains(&self.max_samples),
            "film.max_samples",
            "must be between 1 and 10000000",
        );
        if let Some(base) = self.base_override {
            for (index, value) in base.iter().enumerate() {
                validator.range(&format!("film.base_override[{index}]"), *value, 1.0e-6, 1.0);
            }
        }
        if let Some(point) = self.neutral_picker {
            validator.normalized_point("film.neutral_picker", point);
        }
    }
}

crate::hash_fields!(FilmSettings {
    polarity,
    stock,
    preset,
    border,
    max_samples,
    neutral,
    base_override,
    neutral_picker,
});
