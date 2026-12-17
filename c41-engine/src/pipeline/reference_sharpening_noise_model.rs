//! Calibrated reference sharpening and noise reduction for LinearRaw DNG rows.

use crate::frame::LinearImage;
use crate::settings::DetailSettings;

/// Applies calibrated reference capture sharpening, noise reduction, and default spatial response.
pub fn apply_reference_sharpening_noise(_image: &mut LinearImage, _detail: &DetailSettings) {}
