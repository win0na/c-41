//! Errors returned by the film measurement and conversion API.

use std::fmt;

/// A bounded failure from film measurement, analysis, or conversion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilmError {
    /// The image width or height is zero.
    EmptyImage,
    /// The pixel buffer length does not match `width * height`.
    DimensionMismatch,
    /// The border fraction is not finite or is outside `0..=0.45`.
    InvalidBorder,
    /// A measurement option is outside its valid range.
    InvalidOptions,
    /// A requested base override is zero, negative, or not finite.
    InvalidBase,
    /// A neutral picker point is not finite.
    InvalidPoint,
    /// The scan has no usable density range between base and black.
    NoUsableDensityRange,
    /// A lookup table size is outside `16..=65536`.
    InvalidTableSize,
}

impl fmt::Display for FilmError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("image dimensions must be nonzero"),
            Self::DimensionMismatch => {
                formatter.write_str("pixel buffer length does not match image dimensions")
            }
            Self::InvalidBorder => {
                formatter.write_str("film border must be finite and between 0 and 0.45")
            }
            Self::InvalidOptions => formatter.write_str("film measurement options are invalid"),
            Self::InvalidBase => {
                formatter.write_str("film base override must be finite and positive")
            }
            Self::InvalidPoint => formatter.write_str("neutral picker point must be finite"),
            Self::NoUsableDensityRange => {
                formatter.write_str("the scan has no usable density range")
            }
            Self::InvalidTableSize => {
                formatter.write_str("film table size must be between 16 and 65536")
            }
        }
    }
}

impl std::error::Error for FilmError {}
