//! Export encoding settings.

use super::Validator;
use super::geometry::ResizeSettings;
use super::proof::OutputProfile;
use crate::frame::{HashBuilder, StableHash};

/// Output container format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ExportFormat {
    #[default]
    Tiff,
    Jpeg,
    Psd,
    Hdr,
}

impl ExportFormat {
    /// Stable text form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tiff => "tiff",
            Self::Jpeg => "jpeg",
            Self::Psd => "psd",
            Self::Hdr => "hdr",
        }
    }
}

impl StableHash for ExportFormat {
    fn hash_into(&self, builder: &mut HashBuilder) {
        let tag: u8 = match self {
            Self::Tiff => 0,
            Self::Jpeg => 1,
            Self::Psd => 2,
            Self::Hdr => 3,
        };
        crate::frame::StableHash::hash_into(&tag, builder);
    }
}

/// Output sample bit depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum BitDepth {
    Eight,
    #[default]
    Sixteen,
    ThirtyTwo,
}

impl BitDepth {
    /// Number of bits per sample.
    pub const fn bits(self) -> u8 {
        match self {
            Self::Eight => 8,
            Self::Sixteen => 16,
            Self::ThirtyTwo => 32,
        }
    }
}

impl StableHash for BitDepth {
    fn hash_into(&self, builder: &mut HashBuilder) {
        let tag: u8 = match self {
            Self::Eight => 8,
            Self::Sixteen => 16,
            Self::ThirtyTwo => 32,
        };
        crate::frame::StableHash::hash_into(&tag, builder);
    }
}

/// JPEG chroma subsampling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ChromaSubsampling {
    S444,
    S422,
    #[default]
    S420,
}

impl StableHash for ChromaSubsampling {
    fn hash_into(&self, builder: &mut HashBuilder) {
        let tag: u8 = match self {
            Self::S444 => 0,
            Self::S422 => 1,
            Self::S420 => 2,
        };
        crate::frame::StableHash::hash_into(&tag, builder);
    }
}

/// Dither applied during bit-depth reduction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum DitherMode {
    #[default]
    None,
    Ordered,
    ErrorDiffusion,
}

impl StableHash for DitherMode {
    fn hash_into(&self, builder: &mut HashBuilder) {
        let tag: u8 = match self {
            Self::None => 0,
            Self::Ordered => 1,
            Self::ErrorDiffusion => 2,
        };
        crate::frame::StableHash::hash_into(&tag, builder);
    }
}

/// Which metadata payloads are embedded in the output file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MetadataOptions {
    pub embed_icc: bool,
    pub embed_exif: bool,
    pub embed_xmp: bool,
}

impl Default for MetadataOptions {
    fn default() -> Self {
        Self {
            embed_icc: true,
            embed_exif: false,
            embed_xmp: false,
        }
    }
}

crate::hash_fields!(MetadataOptions {
    embed_icc,
    embed_exif,
    embed_xmp,
});

/// Output sharpening applied after resizing.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputSharpeningSettings {
    pub amount: f32,
    pub radius: f32,
    pub detail: f32,
    pub masking: f32,
    pub threshold: f32,
}

impl Default for OutputSharpeningSettings {
    fn default() -> Self {
        Self {
            amount: 0.0,
            radius: 1.0,
            detail: 0.0,
            masking: 0.0,
            threshold: 0.0,
        }
    }
}

impl OutputSharpeningSettings {
    pub(super) fn validate_with_path(&self, validator: &mut Validator, path: &str) {
        validator.range(&format!("{path}.amount"), self.amount, 0.0, 150.0);
        validator.range(&format!("{path}.radius"), self.radius, 0.5, 3.0);
        validator.range(&format!("{path}.detail"), self.detail, 0.0, 100.0);
        validator.range(&format!("{path}.masking"), self.masking, 0.0, 100.0);
        validator.range(&format!("{path}.threshold"), self.threshold, 0.0, 100.0);
    }
}

crate::hash_fields!(OutputSharpeningSettings {
    amount,
    radius,
    detail,
    masking,
    threshold,
});

/// Complete export settings.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportSettings {
    pub format: ExportFormat,
    pub profile: OutputProfile,
    pub bit_depth: BitDepth,
    pub jpeg_quality: u8,
    pub chroma_subsampling: ChromaSubsampling,
    pub resize: Option<ResizeSettings>,
    pub output_sharpening: Option<OutputSharpeningSettings>,
    pub dither: DitherMode,
    pub metadata: MetadataOptions,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            format: ExportFormat::Tiff,
            profile: OutputProfile::Srgb,
            bit_depth: BitDepth::Sixteen,
            jpeg_quality: 82,
            chroma_subsampling: ChromaSubsampling::S420,
            resize: None,
            output_sharpening: None,
            dither: DitherMode::None,
            metadata: MetadataOptions::default(),
        }
    }
}

impl ExportSettings {
    /// Validates every export field.
    pub fn validate(&self) -> Result<(), super::ValidationError> {
        let mut validator = Validator::new();
        self.validate_into(&mut validator);
        validator.finish()
    }

    pub(super) fn validate_into(&self, validator: &mut Validator) {
        self.profile.validate_with_path(validator, "export.profile");
        validator.check(
            (1..=100).contains(&self.jpeg_quality),
            "export.jpeg_quality",
            "must be between 1 and 100",
        );
        match self.format {
            ExportFormat::Tiff => {}
            ExportFormat::Jpeg => validator.check(
                self.bit_depth == BitDepth::Eight,
                "export.bit_depth",
                "JPEG export requires 8-bit output",
            ),
            ExportFormat::Psd => validator.check(
                self.bit_depth != BitDepth::ThirtyTwo,
                "export.bit_depth",
                "PSD export requires 8-bit or 16-bit output",
            ),
            ExportFormat::Hdr => validator.check(
                self.bit_depth == BitDepth::ThirtyTwo,
                "export.bit_depth",
                "HDR export requires 32-bit float output",
            ),
        }
        if let Some(resize) = &self.resize {
            resize.validate(validator, "export.resize");
        }
        if let Some(sharpening) = &self.output_sharpening {
            sharpening.validate_with_path(validator, "export.output_sharpening");
        }
    }
}

crate::hash_fields!(ExportSettings {
    format,
    profile,
    bit_depth,
    jpeg_quality,
    chroma_subsampling,
    resize,
    output_sharpening,
    dither,
    metadata,
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_format_bit_depth_rules() {
        let mut validator = Validator::new();
        let mut jpeg = ExportSettings {
            format: ExportFormat::Jpeg,
            bit_depth: BitDepth::Sixteen,
            ..ExportSettings::default()
        };
        jpeg.validate_into(&mut validator);
        assert!(validator.finish().is_err());
        jpeg.bit_depth = BitDepth::Eight;
        let mut validator = Validator::new();
        jpeg.validate_into(&mut validator);
        assert!(validator.finish().is_ok());

        let mut validator = Validator::new();
        let mut hdr = ExportSettings {
            format: ExportFormat::Hdr,
            bit_depth: BitDepth::Sixteen,
            ..ExportSettings::default()
        };
        hdr.validate_into(&mut validator);
        assert!(validator.finish().is_err());
        hdr.bit_depth = BitDepth::ThirtyTwo;
        let mut validator = Validator::new();
        hdr.validate_into(&mut validator);
        assert!(validator.finish().is_ok());
    }
}
