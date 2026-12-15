//! Portable compute-backend contract and CPU reference implementation.

pub mod cpu;

pub use cpu::CpuBackend;

use crate::frame::{HashBuilder, PixelRect, PixelSize, StableHash};
use crate::pipeline::Stage;
use crate::settings::RenderSettings;
use std::fmt;
use std::sync::Arc;

/// Handle to a backend buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BufferHandle(pub u64);

/// Handle to an asynchronous pass submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SubmissionHandle(pub u64);

/// Pixel storage layout for a backend buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BufferFormat {
    RgbF32,
    RgbaF32,
    GrayF32,
    MaskF32,
}

impl BufferFormat {
    /// Number of scalar samples per pixel.
    pub const fn channels(self) -> usize {
        match self {
            Self::RgbF32 => 3,
            Self::RgbaF32 => 4,
            Self::GrayF32 | Self::MaskF32 => 1,
        }
    }

    /// Stable name for manifests and errors.
    pub const fn name(self) -> &'static str {
        match self {
            Self::RgbF32 => "rgb-f32",
            Self::RgbaF32 => "rgba-f32",
            Self::GrayF32 => "gray-f32",
            Self::MaskF32 => "mask-f32",
        }
    }
}

impl StableHash for BufferFormat {
    fn hash_into(&self, builder: &mut HashBuilder) {
        let tag: u8 = match self {
            Self::RgbF32 => 0,
            Self::RgbaF32 => 1,
            Self::GrayF32 => 2,
            Self::MaskF32 => 3,
        };
        crate::frame::StableHash::hash_into(&tag, builder);
    }
}

/// Dimensions and format of a buffer allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BufferSpec {
    pub size: PixelSize,
    pub format: BufferFormat,
}

impl BufferSpec {
    /// Total scalar samples when the size fits in `usize`.
    pub fn sample_count(self) -> Option<usize> {
        self.size
            .area()
            .and_then(|pixels| pixels.checked_mul(self.format.channels()))
    }

    /// Total bytes at four bytes per sample.
    pub fn byte_len(self) -> Option<usize> {
        self.sample_count()
            .and_then(|samples| samples.checked_mul(std::mem::size_of::<f32>()))
    }
}

/// One compute pass or stage kernel that a backend may implement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PassKind {
    InputProfile,
    FlatField,
    Repair,
    DustCleanup,
    FilmInvert,
    WhiteBalance,
    BaseTone,
    Curves,
    ColorOperations,
    ColorMixer,
    BlackAndWhiteMixer,
    PointColor,
    ColorGrading,
    SplitToning,
    Lut,
    Detail,
    NoiseReduction,
    Effects,
    Optics,
    MaskCompose,
    LocalAdjust,
    Geometry,
    Proof,
    OutputConvert,
}

impl PassKind {
    /// Every pass kind in pipeline order.
    pub const ALL: [Self; 24] = [
        Self::InputProfile,
        Self::FlatField,
        Self::Repair,
        Self::DustCleanup,
        Self::FilmInvert,
        Self::WhiteBalance,
        Self::BaseTone,
        Self::Curves,
        Self::ColorOperations,
        Self::ColorMixer,
        Self::BlackAndWhiteMixer,
        Self::PointColor,
        Self::ColorGrading,
        Self::SplitToning,
        Self::Lut,
        Self::Detail,
        Self::NoiseReduction,
        Self::Effects,
        Self::Optics,
        Self::MaskCompose,
        Self::LocalAdjust,
        Self::Geometry,
        Self::Proof,
        Self::OutputConvert,
    ];

    /// Stable name used by cache keys and diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Self::InputProfile => "input-profile",
            Self::FlatField => "flat-field",
            Self::Repair => "repair",
            Self::DustCleanup => "dust-cleanup",
            Self::FilmInvert => "film-invert",
            Self::WhiteBalance => "white-balance",
            Self::BaseTone => "base-tone",
            Self::Curves => "curves",
            Self::ColorOperations => "color-operations",
            Self::ColorMixer => "color-mixer",
            Self::BlackAndWhiteMixer => "black-and-white-mixer",
            Self::PointColor => "point-color",
            Self::ColorGrading => "color-grading",
            Self::SplitToning => "split-toning",
            Self::Lut => "lut",
            Self::Detail => "detail",
            Self::NoiseReduction => "noise-reduction",
            Self::Effects => "effects",
            Self::Optics => "optics",
            Self::MaskCompose => "mask-compose",
            Self::LocalAdjust => "local-adjust",
            Self::Geometry => "geometry",
            Self::Proof => "proof",
            Self::OutputConvert => "output-convert",
        }
    }

    /// The pipeline stage this pass belongs to.
    pub const fn stage(self) -> Stage {
        match self {
            Self::InputProfile => Stage::InputProfile,
            Self::FlatField => Stage::FlatField,
            Self::Repair => Stage::Repair,
            Self::DustCleanup => Stage::DustCleanup,
            Self::FilmInvert => Stage::FilmInversion,
            Self::WhiteBalance => Stage::WhiteBalance,
            Self::BaseTone => Stage::BaseTone,
            Self::Curves => Stage::Curves,
            Self::ColorOperations
            | Self::PointColor
            | Self::ColorGrading
            | Self::SplitToning
            | Self::Lut => Stage::ColorOperations,
            Self::ColorMixer | Self::BlackAndWhiteMixer => Stage::Mixers,
            Self::Detail => Stage::Detail,
            Self::NoiseReduction => Stage::NoiseReduction,
            Self::Effects => Stage::Effects,
            Self::Optics => Stage::Optics,
            Self::MaskCompose | Self::LocalAdjust => Stage::LocalAdjustments,
            Self::Geometry => Stage::Geometry,
            Self::Proof => Stage::Proof,
            Self::OutputConvert => Stage::Output,
        }
    }
}

impl StableHash for PassKind {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_str(self.name());
    }
}

impl fmt::Display for PassKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// Which mask, adjustment, or repair a pass applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PassScope {
    Global,
    Local { index: usize },
    Mask { local: usize, mask: usize },
    Repair { index: usize },
}

impl StableHash for PassScope {
    fn hash_into(&self, builder: &mut HashBuilder) {
        match self {
            Self::Global => 0u8.hash_into(builder),
            Self::Local { index } => {
                1u8.hash_into(builder);
                index.hash_into(builder);
            }
            Self::Mask { local, mask } => {
                2u8.hash_into(builder);
                local.hash_into(builder);
                mask.hash_into(builder);
            }
            Self::Repair { index } => {
                3u8.hash_into(builder);
                index.hash_into(builder);
            }
        }
    }
}

/// Settings and scope a pass reads.
#[derive(Clone, Debug)]
pub struct PassParameters {
    pub settings: Arc<RenderSettings>,
    pub scope: PassScope,
}

/// Description of one tile pass.
#[derive(Clone, Debug)]
pub struct PassDescriptor {
    pub stage: Stage,
    pub kind: PassKind,
    pub full_size: PixelSize,
    /// Output tile region in full-image coordinates.
    pub tile: PixelRect,
    /// Input region in full-image coordinates, including any halo.
    pub input_region: PixelRect,
    /// Primary input buffer followed by any auxiliary buffers.
    pub inputs: Vec<BufferHandle>,
    pub output: BufferHandle,
    pub parameters: PassParameters,
}

impl PassDescriptor {
    /// Checks the regions against the full image.
    pub fn validate_geometry(&self) -> Result<(), BackendError> {
        self.full_size
            .validate()
            .map_err(|error| BackendError::InvalidDescriptor(error.to_string()))?;
        self.tile
            .validate_in(self.full_size)
            .map_err(|error| BackendError::InvalidDescriptor(error.to_string()))?;
        self.input_region
            .validate_in(self.full_size)
            .map_err(|error| BackendError::InvalidDescriptor(error.to_string()))?;
        if self.kind.stage() != self.stage {
            return Err(BackendError::InvalidDescriptor(format!(
                "pass {} does not belong to stage {}",
                self.kind.name(),
                self.stage
            )));
        }
        Ok(())
    }
}

/// What a backend implements and its limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendCapabilities {
    pub name: String,
    pub supported: Vec<PassKind>,
    pub max_tile_bytes: usize,
    pub deterministic: bool,
}

impl BackendCapabilities {
    /// Returns true when the pass kind is listed.
    pub fn supports(&self, kind: PassKind) -> bool {
        self.supported.contains(&kind)
    }
}

/// State of a submitted pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubmissionStatus {
    Pending,
    Running,
    Complete,
    Failed(String),
    Cancelled,
}

/// A deterministic backend failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendError {
    UnsupportedPass(PassKind),
    InvalidBuffer(BufferHandle),
    InvalidSubmission(SubmissionHandle),
    InvalidDescriptor(String),
    ResourceLimit(String),
    Cancelled,
    Execution { pass: PassKind, message: String },
}

impl fmt::Display for BackendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedPass(kind) => {
                write!(formatter, "backend does not implement pass {}", kind.name())
            }
            Self::InvalidBuffer(handle) => {
                write!(formatter, "unknown buffer handle {}", handle.0)
            }
            Self::InvalidSubmission(handle) => {
                write!(formatter, "unknown submission handle {}", handle.0)
            }
            Self::InvalidDescriptor(message) => {
                write!(formatter, "invalid pass descriptor: {message}")
            }
            Self::ResourceLimit(message) => {
                write!(formatter, "backend resource limit: {message}")
            }
            Self::Cancelled => formatter.write_str("pass was cancelled"),
            Self::Execution { pass, message } => {
                write!(formatter, "pass {} failed: {message}", pass.name())
            }
        }
    }
}

impl std::error::Error for BackendError {}

/// Portable compute backend contract.
///
/// Buffers are interleaved typed samples addressed by opaque handles.
/// Submissions complete asynchronously; callers may poll status, wait in
/// `complete`, or cancel before completion.
pub trait ComputeBackend: Send + Sync {
    /// Describes the backend and its pass coverage.
    fn capabilities(&self) -> BackendCapabilities;

    /// Allocates a zeroed buffer.
    fn create_buffer(&self, spec: BufferSpec) -> Result<BufferHandle, BackendError>;

    /// Releases a buffer.
    fn destroy_buffer(&self, buffer: BufferHandle) -> Result<(), BackendError>;

    /// Writes samples into the whole buffer or into a local region of it.
    fn write_buffer(
        &self,
        buffer: BufferHandle,
        region: Option<PixelRect>,
        data: &[f32],
    ) -> Result<(), BackendError>;

    /// Reads samples from the whole buffer or from a local region of it.
    fn read_buffer(
        &self,
        buffer: BufferHandle,
        region: Option<PixelRect>,
    ) -> Result<Vec<f32>, BackendError>;

    /// Submits a pass for execution.
    fn submit(&self, pass: PassDescriptor) -> Result<SubmissionHandle, BackendError>;

    /// Returns the current submission status.
    fn status(&self, submission: SubmissionHandle) -> Result<SubmissionStatus, BackendError>;

    /// Waits for a submission and returns its result.
    fn complete(&self, submission: SubmissionHandle) -> Result<(), BackendError>;

    /// Requests cancellation of a submission.
    fn cancel(&self, submission: SubmissionHandle) -> Result<(), BackendError>;

    /// Returns true when the backend implements a pass kind.
    fn supports(&self, kind: PassKind) -> bool {
        self.capabilities().supports(kind)
    }

    /// Submits and waits for a single pass.
    fn execute(&self, pass: PassDescriptor) -> Result<(), BackendError> {
        let submission = self.submit(pass)?;
        self.complete(submission)
    }
}
