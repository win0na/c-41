//! Color space and ICC handling.
//!
//! The working frame is linear ProPhoto RGB with D50 white. Conversions preserve
//! negative and above-one linear working values unless a destination encoding step
//! explicitly clamps to its `0..=1` device range.

mod error;
mod icc;
mod spaces;
mod transfer;
mod transform;

pub use error::ColorError;
pub use icc::{DataSpace, ICC_HEADER_SIZE, IccHeader, IccProfile, Pcs};
pub use spaces::{D50_XYZ, NamedSpace, WORKING_SPACE, working_space, write_named_icc};
pub use transfer::TransferCurve;
pub use transform::{ProfileTransform, is_in_gamut, transform_between, working_in_icc_gamut};

pub(crate) use transform::is_in_gamut_impl;
