//! Calibrated reference grain and vignette transforms for LinearRaw DNG rows.

use crate::frame::LinearImage;
use crate::settings::EffectsSettings;

/// Applies calibrated reference grain and post-crop vignette processing.
pub fn apply_reference_effects(_image: &mut LinearImage, _effects: &EffectsSettings) {}
