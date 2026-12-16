//! Film scan measurement, base selection, and density-based inversion.
//!
//! The module works on linear RGB samples. It measures the unexposed film
//! base plus fog from the border and the densest reference from the interior,
//! derives per-scan inversion parameters, and converts samples through an exact
//! path or per-channel lookup tables. Base subtraction divides by the measured
//! border level, so the orange mask and uniform fog are removed together while
//! each dye layer keeps its own density response. The same measurement and
//! validation path serves color negative, monochrome negative, and positive
//! scans; positives skip inversion and pass finite samples through unchanged.
//!
//! # Border sampling and measurement
//!
//! [`MeasureOptions::border`] is the fraction of each edge that forms the
//! border band. The base is the per-channel median of border-band pixels:
//! pixels within `border * width` or `border * height` of an edge. The densest
//! reference is a per-channel low percentile ([`MeasureOptions::black_percentile`])
//! of the remaining interior pixels. If the interior is empty, the whole
//! sampled image supplies the dense reference; if the border band is empty,
//! the whole image supplies the base. Sampling is a deterministic regular
//! stride over each population with a shared budget of
//! [`MeasureOptions::max_samples`] pixels. Tiny images and images smaller
//! than the sample budget are sampled exhaustively. Measured values are
//! clamped to at least `1e-6`, and non-finite input samples are clamped into
//! a finite range instead of causing a panic.
//!
//! # Density conversion
//!
//! For a linear sample `S_c` and channel base `B_c`, normalized transmittance
//! is `t = clamp(S_c / B_c, 1e-6, 1)`. Optical density is
//! `d = max(0, ln(1 / t))`. With a channel reference density
//! `d_black = max(ln(B_c / black_c), eps)`, the scene-referred positive
//! response is:
//!
//! ```text
//! p_c = clamp((exp(d_c) - 1) / (exp(d_black) - 1), 0, 1)
//!     = clamp((B_c / S_c - 1) / (B_c / black_c - 1), 0, 1)
//! ```
//!
//! The response maps base and fog to 0, maps the densest reference to 1, and
//! rises monotonically as density increases. Base removal divides each channel
//! by its own base, which removes the orange mask of a color negative while
//! preserving each dye layer's density response.
//!
//! # Neutral policy
//!
//! With `neutral = true`, every channel uses its own `black_c` reference
//! density. This balances channel response differences and makes the densest
//! reference neutral. With `neutral = false`, base removal stays per channel,
//! but all channels share the arithmetic mean of the three channel reference
//! densities. The film's own color cast remains visible in exposed areas.
//!
//! # Polarity
//!
//! [`FilmPolarity::ColorNegative`] returns per-channel inverted RGB.
//! [`FilmPolarity::MonochromeNegative`] inverts each channel with the same
//! normalization and then combines the result to a neutral grayscale with
//! Rec.709 luminance. [`FilmPolarity::Positive`] returns identity analysis
//! parameters and passes finite samples through unchanged without inversion or
//! base removal.
//!
//! # Exact and table equivalence
//!
//! [`FilmConverter::convert_pixel_exact`] evaluates the density formula with
//! floating-point transcendental functions. [`FilmConverter::build_tables`]
//! evaluates the same formula at uniformly spaced normalized transmittance
//! nodes and linearly interpolates between them. Both paths use the same
//! sanitization, reference densities, and output combination. A 4096-node
//! table stays within `2e-3` absolute error of the exact path for ordinary
//! scans; larger tables reduce the error further. The paths are deterministic
//! and contain no random state.

mod convert;
mod error;
mod measure;
mod preset;

pub use convert::{
    DEFAULT_TABLE_SIZE, FilmAnalysis, FilmConverter, FilmTables, MAX_TABLE_SIZE, MIN_TABLE_SIZE,
    analyze, convert_sample_exact, convert_scan_exact, convert_scan_table,
};
pub use error::FilmError;
pub use measure::{FilmMeasurement, MeasureOptions, measure_scan};
pub use preset::FilmPreset;
