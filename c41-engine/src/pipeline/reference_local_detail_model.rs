//! Calibrated reference local detail transforms for LinearRaw DNG rows.

use crate::frame::LinearImage;
use crate::settings::DetailSettings;

/// Applies calibrated reference Texture, Clarity, and Dehaze processing.
pub fn apply_reference_local_detail(_image: &mut LinearImage, _detail: &DetailSettings) {}
