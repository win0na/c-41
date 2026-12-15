//! Bounded color and ICC errors.

use std::fmt;

/// A failure while parsing an ICC profile, evaluating a curve, or transforming a color.
///
/// Variants carry static descriptions so errors stay small, comparable, and safe to
/// propagate from untrusted profile bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColorError {
    /// ICC bytes violate the structural rules described by the message.
    MalformedIcc(&'static str),
    /// The profile major version is not 2 or 4.
    UnsupportedIccVersion(u8),
    /// The profile data color space is not RGB or GRAY.
    UnsupportedColorSpace(&'static str),
    /// The profile connection space is not XYZ or Lab.
    UnsupportedPcs(&'static str),
    /// A curve or parametric function type is outside the supported set.
    UnsupportedCurveType(u16),
    /// A curve definition is invalid or cannot be inverted.
    InvalidCurve(&'static str),
    /// A tag or transform stage required for the requested operation is missing.
    MissingTag(&'static str),
    /// A numerical input or result is not finite.
    Numerical(&'static str),
    /// A mathematical domain was violated, such as a negative power base.
    Domain(&'static str),
    /// A transform cannot be built or evaluated as requested.
    Transform(&'static str),
    /// A feature is recognized but not supported by this implementation.
    Unsupported(&'static str),
}

impl fmt::Display for ColorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedIcc(message) => write!(formatter, "malformed ICC profile: {message}"),
            Self::UnsupportedIccVersion(version) => {
                write!(formatter, "unsupported ICC major version {version}")
            }
            Self::UnsupportedColorSpace(message) => {
                write!(formatter, "unsupported ICC color space: {message}")
            }
            Self::UnsupportedPcs(message) => {
                write!(formatter, "unsupported ICC PCS: {message}")
            }
            Self::UnsupportedCurveType(function_type) => {
                write!(formatter, "unsupported curve function type {function_type}")
            }
            Self::InvalidCurve(message) => write!(formatter, "invalid curve: {message}"),
            Self::MissingTag(message) => write!(formatter, "missing color tag: {message}"),
            Self::Numerical(message) => write!(formatter, "numerical color error: {message}"),
            Self::Domain(message) => write!(formatter, "color domain error: {message}"),
            Self::Transform(message) => write!(formatter, "color transform error: {message}"),
            Self::Unsupported(message) => {
                write!(formatter, "unsupported color operation: {message}")
            }
        }
    }
}

impl std::error::Error for ColorError {}
