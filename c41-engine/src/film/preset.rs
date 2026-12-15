//! Film presets that copy non-destructive film settings.

use crate::frame::NormalizedPoint;
use crate::settings::{FilmPolarity, FilmSettings};

/// A named film look stored independently of the original image.
#[derive(Clone, Debug, PartialEq)]
pub struct FilmPreset {
    /// Preset name written to `FilmSettings::preset` when applied.
    pub name: String,
    /// Scan polarity and inversion family.
    pub polarity: FilmPolarity,
    /// Optional film stock label.
    pub stock: Option<String>,
    /// Border fraction used for measurement.
    pub border: f32,
    /// Upper bound on measurement samples.
    pub max_samples: u32,
    /// Whether channel response ranges are neutralized.
    pub neutral: bool,
    /// Optional explicit linear RGB film base.
    pub base_override: Option<[f32; 3]>,
    /// Optional normalized neutral picker position.
    pub neutral_picker: Option<NormalizedPoint>,
}

impl FilmPreset {
    /// Captures the film settings under a preset name without touching pixels or files.
    pub fn from_settings(name: impl Into<String>, settings: &FilmSettings) -> Self {
        Self {
            name: name.into(),
            polarity: settings.polarity,
            stock: settings.stock.clone(),
            border: settings.border,
            max_samples: settings.max_samples,
            neutral: settings.neutral,
            base_override: settings.base_override,
            neutral_picker: settings.neutral_picker,
        }
    }

    /// Copies the preset fields into settings and records the preset name.
    pub fn apply_to(&self, settings: &mut FilmSettings) {
        settings.polarity = self.polarity;
        settings.stock = self.stock.clone();
        settings.preset = Some(self.name.clone());
        settings.border = self.border;
        settings.max_samples = self.max_samples;
        settings.neutral = self.neutral;
        settings.base_override = self.base_override;
        settings.neutral_picker = self.neutral_picker;
    }
}
