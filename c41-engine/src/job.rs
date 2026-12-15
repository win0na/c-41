//! Immutable render requests, stage plans, progress, and cancellation.

use crate::ENGINE_VERSION;
use crate::frame::{ContentHash, HashBuilder, NormalizedRect, PixelSize, StableHash};
use crate::pipeline::{Stage, stages_are_ordered};
use crate::settings::{
    ExportSettings, FilmPolarity, ProcessVersion, RenderSettings, SettingsError, ValidationError,
};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Source identity and dimensions for a render.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceDescriptor {
    pub hash: ContentHash,
    pub size: PixelSize,
}

impl StableHash for SourceDescriptor {
    fn hash_into(&self, builder: &mut HashBuilder) {
        self.hash.hash_into(builder);
        self.size.width.hash_into(builder);
        self.size.height.hash_into(builder);
    }
}

/// What the render produces.
#[derive(Clone, Debug, PartialEq)]
pub enum RenderTarget {
    Preview {
        viewport: NormalizedRect,
        max_size: PixelSize,
    },
    Export,
    Analysis,
}

impl StableHash for RenderTarget {
    fn hash_into(&self, builder: &mut HashBuilder) {
        match self {
            Self::Preview { viewport, max_size } => {
                0u8.hash_into(builder);
                viewport.hash_into(builder);
                max_size.width.hash_into(builder);
                max_size.height.hash_into(builder);
            }
            Self::Export => 1u8.hash_into(builder),
            Self::Analysis => 2u8.hash_into(builder),
        }
    }
}

/// Why a render request cannot run.
#[derive(Clone, Debug, PartialEq)]
pub enum RequestError {
    Settings(SettingsError),
    Export(ValidationError),
    InvalidSource(String),
    InvalidTarget(String),
    MissingExport,
}

impl fmt::Display for RequestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Settings(error) => write!(formatter, "{error}"),
            Self::Export(error) => write!(formatter, "export settings: {error}"),
            Self::InvalidSource(message) => write!(formatter, "invalid source: {message}"),
            Self::InvalidTarget(message) => write!(formatter, "invalid target: {message}"),
            Self::MissingExport => formatter.write_str("export target needs export settings"),
        }
    }
}

impl std::error::Error for RequestError {}

impl From<SettingsError> for RequestError {
    fn from(error: SettingsError) -> Self {
        Self::Settings(error)
    }
}

/// An immutable render request.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderRequest {
    pub settings: RenderSettings,
    pub source: SourceDescriptor,
    pub target: RenderTarget,
    pub export: Option<ExportSettings>,
}

impl RenderRequest {
    /// Builds and validates a request.
    pub fn new(
        settings: RenderSettings,
        source: SourceDescriptor,
        target: RenderTarget,
        export: Option<ExportSettings>,
    ) -> Result<Self, RequestError> {
        let request = Self {
            settings,
            source,
            target,
            export,
        };
        request.validate()?;
        Ok(request)
    }

    /// Validates settings, source, target, and export options.
    pub fn validate(&self) -> Result<(), RequestError> {
        self.settings.validate().map_err(RequestError::Settings)?;
        self.source
            .size
            .validate()
            .map_err(|error| RequestError::InvalidSource(error.to_string()))?;
        match &self.target {
            RenderTarget::Preview { viewport, max_size } => {
                viewport
                    .validate()
                    .map_err(|error| RequestError::InvalidTarget(format!("viewport: {error}")))?;
                max_size
                    .validate()
                    .map_err(|error| RequestError::InvalidTarget(format!("max size: {error}")))?;
            }
            RenderTarget::Export => {
                if self.export.is_none() {
                    return Err(RequestError::MissingExport);
                }
            }
            RenderTarget::Analysis => {}
        }
        if let Some(export) = &self.export {
            export.validate().map_err(RequestError::Export)?;
        }
        Ok(())
    }

    /// Fingerprints the complete render inputs and settings.
    pub fn fingerprint(&self) -> ContentHash {
        let mut builder = HashBuilder::new("c41-engine.render-request.v1");
        ENGINE_VERSION.hash_into(&mut builder);
        self.settings.fingerprint().hash_into(&mut builder);
        self.source.hash_into(&mut builder);
        self.target.hash_into(&mut builder);
        self.export.hash_into(&mut builder);
        builder.finish()
    }
}

/// Deterministic plan and fingerprints for a render.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderPlan {
    pub stages: Vec<Stage>,
    pub source: SourceDescriptor,
    pub target: RenderTarget,
    pub settings_hash: ContentHash,
    pub output_fingerprint: ContentHash,
}

/// Validates a request and builds its ordered stage plan.
pub fn plan_request(request: &RenderRequest) -> Result<RenderPlan, RequestError> {
    request.validate()?;
    let stages = active_stages(&request.settings);
    debug_assert!(stages_are_ordered(&stages));
    Ok(RenderPlan {
        stages,
        source: request.source.clone(),
        target: request.target.clone(),
        settings_hash: request.settings.fingerprint(),
        output_fingerprint: request.fingerprint(),
    })
}

/// Lists the stages a render will execute in pipeline order.
pub fn active_stages(settings: &RenderSettings) -> Vec<Stage> {
    let mut stages = vec![Stage::Decode, Stage::InputProfile, Stage::FlatField];
    if !settings.repairs.is_empty() {
        stages.push(Stage::Repair);
    }
    if settings.dust.infrared_cleanup {
        stages.push(Stage::DustCleanup);
    }
    if settings.film.polarity != FilmPolarity::Positive {
        stages.push(Stage::FilmInversion);
    }
    stages.extend([
        Stage::WhiteBalance,
        Stage::BaseTone,
        Stage::Curves,
        Stage::ColorOperations,
        Stage::Mixers,
        Stage::Detail,
        Stage::NoiseReduction,
        Stage::Effects,
        Stage::Optics,
    ]);
    if !settings.local_adjustments.is_empty() {
        stages.push(Stage::LocalAdjustments);
    }
    stages.push(Stage::Geometry);
    if settings.proof.enabled {
        stages.push(Stage::Proof);
    }
    stages.push(Stage::Output);
    stages
}

/// Progress through a tiled render.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub stage: Stage,
    pub completed_tiles: u32,
    pub total_tiles: u32,
}

impl Progress {
    /// Fraction complete in `0..=1`.
    pub fn fraction(&self) -> f32 {
        if self.total_tiles == 0 {
            1.0
        } else {
            (self.completed_tiles as f32 / self.total_tiles as f32).clamp(0.0, 1.0)
        }
    }

    /// Returns true when all tiles are done.
    pub fn is_complete(&self) -> bool {
        self.completed_tiles >= self.total_tiles
    }
}

/// Cancellation signal shared across a render.
#[derive(Clone, Debug, Default)]
pub struct CancellationToken {
    flag: Arc<AtomicBool>,
}

impl CancellationToken {
    /// Creates an uncancelled token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    /// Returns true after cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }

    /// Returns an error after cancellation was requested.
    pub fn check(&self) -> Result<(), Cancelled> {
        if self.is_cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }
}

/// The render was cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("render cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Convenience constructor for a PV6 settings document.
pub fn pv6_process_version() -> ProcessVersion {
    ProcessVersion::Pv6
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> RenderRequest {
        RenderRequest {
            settings: RenderSettings::default(),
            source: SourceDescriptor {
                hash: ContentHash::of_bytes("fixture", b"scan"),
                size: PixelSize::new(64, 48),
            },
            target: RenderTarget::Analysis,
            export: None,
        }
    }

    #[test]
    fn validates_requests_and_export_requirement() {
        let mut req = request();
        assert!(req.validate().is_ok());
        req.target = RenderTarget::Export;
        assert_eq!(req.validate(), Err(RequestError::MissingExport));
        req.export = Some(ExportSettings::default());
        assert!(req.validate().is_ok());

        let mut req = request();
        req.settings.process_version = ProcessVersion::Unsupported("11.0".into());
        assert!(matches!(req.validate(), Err(RequestError::Settings(_))));
    }

    #[test]
    fn plan_lists_ordered_active_stages() {
        let mut req = request();
        let plan = plan_request(&req).unwrap();
        assert!(stages_are_ordered(&plan.stages));
        assert!(plan.stages.contains(&Stage::FilmInversion));
        assert!(plan.stages.contains(&Stage::Decode));
        assert!(plan.stages.contains(&Stage::Output));

        req.settings.film.polarity = FilmPolarity::Positive;
        req.settings.proof.enabled = true;
        req.settings.proof.profile = Some(crate::settings::OutputProfile::Srgb);
        req.settings.dust.infrared_cleanup = true;
        let plan = plan_request(&req).unwrap();
        assert!(!plan.stages.contains(&Stage::FilmInversion));
        assert!(plan.stages.contains(&Stage::DustCleanup));
        assert!(plan.stages.contains(&Stage::Proof));
        assert!(stages_are_ordered(&plan.stages));
    }

    #[test]
    fn fingerprints_are_deterministic_and_sensitive() {
        let req = request();
        let first = req.fingerprint();
        assert_eq!(first, req.fingerprint());
        let mut changed = req.clone();
        changed.settings.tone.exposure = 0.5;
        assert_ne!(first, changed.fingerprint());
        let mut changed = req.clone();
        changed.source.size = PixelSize::new(65, 48);
        assert_ne!(first, changed.fingerprint());
        let plan = plan_request(&req).unwrap();
        assert_eq!(plan.settings_hash, req.settings.fingerprint());
        assert_eq!(plan.output_fingerprint, first);
    }

    #[test]
    fn cancellation_and_progress_work() {
        let token = CancellationToken::new();
        assert!(token.check().is_ok());
        token.cancel();
        assert!(token.check().is_err());
        let progress = Progress {
            stage: Stage::BaseTone,
            completed_tiles: 1,
            total_tiles: 4,
        };
        assert!((progress.fraction() - 0.25).abs() < 1.0e-6);
        assert!(!progress.is_complete());
        assert_eq!(
            Progress {
                stage: Stage::BaseTone,
                completed_tiles: 0,
                total_tiles: 0
            }
            .fraction(),
            1.0
        );
    }
}
