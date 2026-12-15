//! Typed engine settings, validation, and process-version rules.

pub mod color;
pub mod detail;
pub mod effects;
pub mod export;
pub mod film;
pub mod geometry;
pub mod local;
pub mod proof;
pub mod tone;

pub use color::{
    BlackAndWhiteMixer, ColorGrading, ColorMixer, ColorSettings, HslBand, HueSatLum, LutSettings,
    LutTable, PointColorAdjustment, SplitToning, WhiteBalanceSettings,
};
pub use detail::{
    DefringeSettings, DetailSettings, LensCorrectionSettings, NoiseReductionSettings,
    SharpeningSettings,
};
pub use effects::{EffectsSettings, GlowSettings, GrainSettings, VignetteSettings};
pub use export::{
    BitDepth, ChromaSubsampling, DitherMode, ExportFormat, ExportSettings, MetadataOptions,
    OutputSharpeningSettings,
};
pub use film::{FilmPolarity, FilmSettings};
pub use geometry::{
    GeometrySettings, PerspectiveSettings, ResampleMethod, ResizeSettings, Rotation,
};
pub use local::{
    BrushPoint, BrushStroke, ColorRangeMask, CoverageGrid, DustSettings, LocalAdjustment,
    LocalSliders, Mask, MaskCombine, MaskShape, RepairKind, RepairSettings,
};
pub use proof::{OutputProfile, ProofSettings, ProofSimulation, RenderingIntent};
pub use tone::{
    CurvePoint, CurvesSettings, LevelChannel, LevelsSettings, ParametricCurve, PointCurves,
    ToneSettings,
};

use crate::frame::{ContentHash, HashBuilder, NormalizedPoint, NormalizedRect, StableHash};
use std::collections::BTreeMap;
use std::fmt;

/// The current settings schema version.
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;
/// The XMP process-version string that selects PV6.
pub const PV6_TOKEN: &str = "15.4";

/// Which Camera Raw process version a document uses.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum ProcessVersion {
    /// Process Version 6, selected by `crs:ProcessVersion="15.4"`.
    #[default]
    Pv6,
    /// A version the engine does not render; the raw token is preserved.
    Unsupported(String),
    /// No process version was present in the document.
    Missing,
}

impl ProcessVersion {
    /// Returns the PV6 variant.
    pub const fn pv6() -> Self {
        Self::Pv6
    }

    /// Parses a process-version token from XMP.
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            Self::Missing
        } else if trimmed == PV6_TOKEN {
            Self::Pv6
        } else {
            Self::Unsupported(trimmed.to_string())
        }
    }

    /// Returns the serialized token when one exists.
    pub fn token(&self) -> Option<&str> {
        match self {
            Self::Pv6 => Some(PV6_TOKEN),
            Self::Unsupported(value) => Some(value.as_str()),
            Self::Missing => None,
        }
    }

    /// Returns true only for PV6.
    pub const fn is_supported(&self) -> bool {
        matches!(self, Self::Pv6)
    }

    /// Returns an error unless this is PV6.
    pub fn require_supported(&self) -> Result<(), SettingsError> {
        if self.is_supported() {
            Ok(())
        } else {
            Err(SettingsError::UnsupportedProcessVersion(self.clone()))
        }
    }
}

impl fmt::Display for ProcessVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pv6 => formatter.write_str(PV6_TOKEN),
            Self::Unsupported(value) => formatter.write_str(value),
            Self::Missing => formatter.write_str("missing"),
        }
    }
}

impl StableHash for ProcessVersion {
    fn hash_into(&self, builder: &mut HashBuilder) {
        match self {
            Self::Pv6 => 0u8.hash_into(builder),
            Self::Unsupported(value) => {
                1u8.hash_into(builder);
                value.hash_into(builder);
            }
            Self::Missing => 2u8.hash_into(builder),
        }
    }
}

/// One field-validation failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationIssue {
    pub path: String,
    pub message: String,
}

/// A collection of field-validation failures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    pub issues: Vec<ValidationIssue>,
}

impl Default for ValidationError {
    fn default() -> Self {
        Self::new()
    }
}

impl ValidationError {
    /// Creates an empty issue list.
    pub fn new() -> Self {
        Self { issues: Vec::new() }
    }

    /// Returns true when no issues were recorded.
    pub fn is_empty(&self) -> bool {
        self.issues.is_empty()
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, issue) in self.issues.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            write!(formatter, "{}: {}", issue.path, issue.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationError {}

/// Why a settings document cannot be used for rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsError {
    /// The document uses a process version the engine does not render.
    UnsupportedProcessVersion(ProcessVersion),
    /// One or more fields failed validation.
    Invalid(ValidationError),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedProcessVersion(version) => {
                write!(formatter, "process version {version} is not supported")
            }
            Self::Invalid(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for SettingsError {}

impl From<ValidationError> for SettingsError {
    fn from(error: ValidationError) -> Self {
        Self::Invalid(error)
    }
}

pub(super) struct Validator {
    issues: Vec<ValidationIssue>,
}

impl Validator {
    pub(super) fn new() -> Self {
        Self { issues: Vec::new() }
    }

    pub(super) fn issue(&mut self, path: &str, message: impl Into<String>) {
        self.issues.push(ValidationIssue {
            path: path.to_string(),
            message: message.into(),
        });
    }

    pub(super) fn check(&mut self, condition: bool, path: &str, message: &str) {
        if !condition {
            self.issue(path, message);
        }
    }

    pub(super) fn range(&mut self, path: &str, value: f32, min: f32, max: f32) {
        if !value.is_finite() {
            self.issue(path, "must be finite");
        } else if value < min || value > max {
            self.issue(
                path,
                format!("must be between {min} and {max}, got {value}"),
            );
        }
    }

    pub(super) fn unit(&mut self, path: &str, value: f32) {
        self.range(path, value, 0.0, 1.0);
    }

    pub(super) fn normalized_point(&mut self, path: &str, value: NormalizedPoint) {
        if value.validate().is_err() {
            self.issue(path, "must be a normalized point inside the frame");
        }
    }

    pub(super) fn normalized_rect(&mut self, path: &str, value: NormalizedRect) {
        if value.validate().is_err() {
            self.issue(path, "must be a normalized rectangle inside the frame");
        }
    }

    pub(super) fn optional_name(&mut self, path: &str, value: &Option<String>) {
        if let Some(name) = value {
            let count = name.chars().count();
            if !(1..=128).contains(&count) {
                self.issue(path, "name must be 1 to 128 characters");
            }
        }
    }

    pub(super) fn finish(self) -> Result<(), ValidationError> {
        if self.issues.is_empty() {
            Ok(())
        } else {
            Err(ValidationError {
                issues: self.issues,
            })
        }
    }
}

/// The complete non-destructive edit for one image.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderSettings {
    pub schema_version: u32,
    pub process_version: ProcessVersion,
    pub film: FilmSettings,
    pub white_balance: WhiteBalanceSettings,
    pub tone: ToneSettings,
    pub curves: CurvesSettings,
    pub color: ColorSettings,
    pub detail: DetailSettings,
    pub effects: EffectsSettings,
    pub local_adjustments: Vec<LocalAdjustment>,
    pub repairs: Vec<RepairSettings>,
    pub dust: DustSettings,
    pub geometry: GeometrySettings,
    pub proof: ProofSettings,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            process_version: ProcessVersion::Pv6,
            film: FilmSettings::default(),
            white_balance: WhiteBalanceSettings::default(),
            tone: ToneSettings::default(),
            curves: CurvesSettings::default(),
            color: ColorSettings::default(),
            detail: DetailSettings::default(),
            effects: EffectsSettings::default(),
            local_adjustments: Vec::new(),
            repairs: Vec::new(),
            dust: DustSettings::default(),
            geometry: GeometrySettings::default(),
            proof: ProofSettings::default(),
        }
    }
}

impl RenderSettings {
    /// Validates every field and blocks unsupported process versions.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if !self.process_version.is_supported() {
            return Err(SettingsError::UnsupportedProcessVersion(
                self.process_version.clone(),
            ));
        }
        self.validate_fields().map_err(SettingsError::Invalid)
    }

    /// Validates every field while ignoring the process version.
    ///
    /// This lets metadata loading report an unsupported process version and
    /// field problems separately.
    pub fn validate_fields(&self) -> Result<(), ValidationError> {
        let mut validator = Validator::new();
        validator.check(
            self.schema_version == SETTINGS_SCHEMA_VERSION,
            "schema_version",
            &format!("unsupported schema version {}", self.schema_version),
        );
        self.film.validate(&mut validator);
        self.white_balance.validate(&mut validator);
        self.tone.validate(&mut validator);
        self.curves.validate(&mut validator);
        self.color.validate(&mut validator);
        self.detail.validate(&mut validator);
        self.effects.validate(&mut validator);
        self.dust.validate(&mut validator);
        self.geometry.validate(&mut validator);
        self.proof.validate(&mut validator);

        let mut identifiers: BTreeMap<u64, String> = BTreeMap::new();
        for (index, adjustment) in self.local_adjustments.iter().enumerate() {
            let path = format!("local_adjustments[{index}]");
            adjustment.validate(&mut validator, &path);
            register_identifier(
                &mut validator,
                &mut identifiers,
                adjustment.id,
                &format!("{path}.id"),
            );
            for (mask_index, mask) in adjustment.masks.iter().enumerate() {
                register_identifier(
                    &mut validator,
                    &mut identifiers,
                    mask.id,
                    &format!("{path}.masks[{mask_index}].id"),
                );
            }
        }
        for (index, repair) in self.repairs.iter().enumerate() {
            let path = format!("repairs[{index}]");
            repair.validate(&mut validator, &path);
            register_identifier(
                &mut validator,
                &mut identifiers,
                repair.id,
                &format!("{path}.id"),
            );
        }
        validator.finish()
    }

    /// Computes the deterministic settings fingerprint.
    pub fn fingerprint(&self) -> ContentHash {
        let mut builder = HashBuilder::new("c41-engine.settings.v1");
        self.hash_into(&mut builder);
        builder.finish()
    }
}

impl StableHash for RenderSettings {
    fn hash_into(&self, builder: &mut HashBuilder) {
        self.schema_version.hash_into(builder);
        self.process_version.hash_into(builder);
        self.film.hash_into(builder);
        self.white_balance.hash_into(builder);
        self.tone.hash_into(builder);
        self.curves.hash_into(builder);
        self.color.hash_into(builder);
        self.detail.hash_into(builder);
        self.effects.hash_into(builder);
        self.local_adjustments.hash_into(builder);
        self.repairs.hash_into(builder);
        self.dust.hash_into(builder);
        self.geometry.hash_into(builder);
        self.proof.hash_into(builder);
    }
}

fn register_identifier(
    validator: &mut Validator,
    seen: &mut BTreeMap<u64, String>,
    id: u64,
    path: &str,
) {
    if let Some(first) = seen.get(&id) {
        validator.issue(
            path,
            format!("duplicate identifier {id}; first used at {first}"),
        );
    } else {
        seen.insert(id, path.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_stable() {
        let settings = RenderSettings::default();
        assert!(settings.validate().is_ok());
        assert_eq!(
            settings.fingerprint(),
            RenderSettings::default().fingerprint()
        );
        assert_eq!(settings.process_version, ProcessVersion::Pv6);
    }

    #[test]
    fn process_versions_are_parsed_and_blocked() {
        assert_eq!(ProcessVersion::parse("15.4"), ProcessVersion::Pv6);
        assert_eq!(ProcessVersion::parse(" "), ProcessVersion::Missing);
        let older = ProcessVersion::parse("11.0");
        assert!(!older.is_supported());
        let settings = RenderSettings {
            process_version: older.clone(),
            ..RenderSettings::default()
        };
        assert!(matches!(
            settings.validate(),
            Err(SettingsError::UnsupportedProcessVersion(_))
        ));
        assert!(settings.validate_fields().is_ok());
    }

    #[test]
    fn invalid_fields_report_paths() {
        let mut settings = RenderSettings::default();
        settings.tone.exposure = 9.0;
        settings.geometry.crop = NormalizedRect::new(0.5, 0.0, 0.8, 1.0);
        let error = settings.validate().unwrap_err();
        let SettingsError::Invalid(error) = error else {
            panic!("expected field errors");
        };
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.path == "tone.exposure")
        );
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.path == "geometry.crop")
        );
    }

    #[test]
    fn fingerprints_change_with_fields() {
        let base = RenderSettings::default();
        let mut changed = base.clone();
        changed.tone.contrast = 10.0;
        assert_ne!(base.fingerprint(), changed.fingerprint());
        let mut version = base.clone();
        version.process_version = ProcessVersion::Unsupported("11.0".into());
        assert_ne!(base.fingerprint(), version.fingerprint());
    }

    #[test]
    fn duplicate_identifiers_are_rejected() {
        let mut settings = RenderSettings::default();
        settings.local_adjustments.push(LocalAdjustment {
            id: 7,
            name: None,
            masks: vec![Mask {
                id: 8,
                name: None,
                shape: MaskShape::Luminosity { min: 0.0, max: 1.0 },
                combine: MaskCombine::Replace,
                invert: false,
                feather: 0.0,
                density: 100.0,
            }],
            enabled: true,
            sliders: LocalSliders::default(),
        });
        settings.repairs.push(RepairSettings {
            id: 8,
            kind: RepairKind::Heal,
            center: NormalizedPoint::new(0.5, 0.5),
            radius: 0.05,
            source: None,
            feather: 0.25,
            opacity: 1.0,
            enabled: true,
        });
        let error = settings.validate_fields().unwrap_err();
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.message.contains("duplicate"))
        );
    }
}
