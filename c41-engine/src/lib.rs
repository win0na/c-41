//! The C-41 clean-room image engine.
//!
//! The crate owns image decoding, TIFF and ICC handling, color transforms, film
//! inversion, the PV6 develop pipeline, masks, repair, proofing, export
//! encoding, the typed settings model, and the XMP codec. It is pure Rust and
//! carries no platform imaging code.

#![forbid(unsafe_code)]

pub mod backend;
pub mod color;
pub mod color_ops;
pub mod dust;
pub mod effects;
pub mod film;
pub mod frame;
pub mod geometry;
pub mod heal;
pub mod job;
pub mod masks;
pub mod pipeline;
pub mod settings;
pub mod tiff;
pub mod tone;

/// The engine package version used in deterministic fingerprints.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
