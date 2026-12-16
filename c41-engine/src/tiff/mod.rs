//! TIFF 6.0 and BigTIFF decoding and encoding.
//!
//! The reader handles both byte orders, strips and tiles, chunky and planar
//! layouts, integer and floating point samples, multipage files, orientation,
//! common compression schemes, and embedded ICC, XMP, and EXIF metadata. The
//! writer emits deterministic TIFF 6.0 and BigTIFF files with matching
//! metadata roundtrips.

mod compression;
mod jpeg;
mod reader;
mod tags;
mod writer;

use crate::frame::{Frame, FrameError, MemoryLimits};
use std::fmt;

pub use reader::{decode_tiff, tiff_page_count};
pub use writer::{encode_tiff, encode_tiff_pages};

/// Maximum number of IFD pages followed while reading a file.
pub const MAX_PAGES: usize = 1024;
/// Maximum number of entries accepted in one IFD.
pub const MAX_IFD_ENTRIES: usize = 65_536;

/// Byte order of a TIFF container.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ByteOrder {
    /// Intel byte order (`II`).
    #[default]
    Little,
    /// Motorola byte order (`MM`).
    Big,
}

impl ByteOrder {
    pub(crate) fn read_u16(self, bytes: [u8; 2]) -> u16 {
        match self {
            Self::Little => u16::from_le_bytes(bytes),
            Self::Big => u16::from_be_bytes(bytes),
        }
    }

    pub(crate) fn read_u32(self, bytes: [u8; 4]) -> u32 {
        match self {
            Self::Little => u32::from_le_bytes(bytes),
            Self::Big => u32::from_be_bytes(bytes),
        }
    }

    pub(crate) fn read_u64(self, bytes: [u8; 8]) -> u64 {
        match self {
            Self::Little => u64::from_le_bytes(bytes),
            Self::Big => u64::from_be_bytes(bytes),
        }
    }

    pub(crate) fn write_u16(self, value: u16, out: &mut Vec<u8>) {
        match self {
            Self::Little => out.extend_from_slice(&value.to_le_bytes()),
            Self::Big => out.extend_from_slice(&value.to_be_bytes()),
        }
    }

    pub(crate) fn write_u32(self, value: u32, out: &mut Vec<u8>) {
        match self {
            Self::Little => out.extend_from_slice(&value.to_le_bytes()),
            Self::Big => out.extend_from_slice(&value.to_be_bytes()),
        }
    }

    pub(crate) fn write_u64(self, value: u64, out: &mut Vec<u8>) {
        match self {
            Self::Little => out.extend_from_slice(&value.to_le_bytes()),
            Self::Big => out.extend_from_slice(&value.to_be_bytes()),
        }
    }
}

/// How sample components are ordered in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum PlanarConfig {
    /// Samples of one pixel are stored together.
    #[default]
    Chunky,
    /// Each channel is stored as its own plane.
    Planar,
}

/// Horizontal differencing predictor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Predictor {
    /// No predictor.
    #[default]
    None,
    /// Horizontal differencing applied to every sample row.
    Horizontal,
}

/// TIFF compression scheme codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TiffCompression {
    /// Uncompressed data (code 1).
    #[default]
    None,
    /// CCITT Modified Huffman 1D (code 2).
    Ccitt1D,
    /// CCITT Group 3 fax (code 3).
    CcittGroup3,
    /// CCITT Group 4 fax (code 4).
    CcittGroup4,
    /// LZW with TIFF early-change codes (code 5).
    Lzw,
    /// Old-style JPEG (code 6).
    OldJpeg,
    /// JPEG (code 7).
    Jpeg,
    /// Deflate with zlib wrapper (code 8).
    Deflate,
    /// Adobe Deflate with zlib wrapper (code 32946).
    AdobeDeflate,
    /// Apple PackBits RLE (code 32773).
    PackBits,
}

impl TiffCompression {
    /// TIFF compression code for this scheme.
    pub const fn code(self) -> u32 {
        match self {
            Self::None => 1,
            Self::Ccitt1D => 2,
            Self::CcittGroup3 => 3,
            Self::CcittGroup4 => 4,
            Self::Lzw => 5,
            Self::OldJpeg => 6,
            Self::Jpeg => 7,
            Self::Deflate => 8,
            Self::AdobeDeflate => 32_946,
            Self::PackBits => 32_773,
        }
    }

    /// Maps a TIFF compression code to a known scheme.
    pub fn from_code(code: u32) -> Result<Self, TiffError> {
        match code {
            1 => Ok(Self::None),
            2 => Ok(Self::Ccitt1D),
            3 => Ok(Self::CcittGroup3),
            4 => Ok(Self::CcittGroup4),
            5 => Ok(Self::Lzw),
            6 => Ok(Self::OldJpeg),
            7 => Ok(Self::Jpeg),
            8 => Ok(Self::Deflate),
            32_946 => Ok(Self::AdobeDeflate),
            32_773 => Ok(Self::PackBits),
            other => Err(TiffError::UnsupportedCompression(other)),
        }
    }
}

impl TryFrom<u32> for TiffCompression {
    type Error = TiffError;

    fn try_from(code: u32) -> Result<Self, Self::Error> {
        Self::from_code(code)
    }
}

/// Options that bound a decode operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TiffDecodeOptions {
    /// Zero-based page index to decode.
    pub page: usize,
    /// Transform pixels according to the Orientation tag.
    pub apply_orientation: bool,
    /// Allocation limits applied while decoding.
    pub limits: MemoryLimits,
}

impl Default for TiffDecodeOptions {
    fn default() -> Self {
        Self {
            page: 0,
            apply_orientation: true,
            limits: MemoryLimits::default(),
        }
    }
}

/// A compact summary of tags from the decoded page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TiffSummary {
    pub bigtiff: bool,
    pub width: u32,
    pub height: u32,
    pub samples_per_pixel: u16,
    pub bits_per_sample: Vec<u16>,
    pub sample_format: Vec<u16>,
    pub photometric: u16,
    pub planar_configuration: PlanarConfig,
    pub predictor: Predictor,
    pub orientation: u16,
    pub tiled: bool,
    pub page_count: usize,
}

/// A decoded TIFF page.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedTiff {
    pub frame: Frame,
    pub page: usize,
    pub page_count: usize,
    pub byte_order: ByteOrder,
    pub compression: TiffCompression,
    /// Raw Orientation tag from the file before any pixel transform.
    pub orientation: u16,
    pub tags: TiffSummary,
}

/// Physical layout used by the writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TiffLayout {
    /// Strip layout with a maximum of `rows_per_strip` rows in each strip.
    Strips { rows_per_strip: u32 },
    /// Tile layout with fixed tile dimensions.
    Tiles { width: u32, height: u32 },
}

impl Default for TiffLayout {
    fn default() -> Self {
        Self::Strips { rows_per_strip: 64 }
    }
}

/// Options that control TIFF encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TiffEncodeOptions {
    pub byte_order: ByteOrder,
    pub layout: TiffLayout,
    pub planar: PlanarConfig,
    pub compression: TiffCompression,
    pub predictor: Predictor,
    pub bigtiff: bool,
    pub include_metadata: bool,
}

impl Default for TiffEncodeOptions {
    fn default() -> Self {
        Self {
            byte_order: ByteOrder::Little,
            layout: TiffLayout::Strips { rows_per_strip: 64 },
            planar: PlanarConfig::Chunky,
            compression: TiffCompression::None,
            predictor: Predictor::None,
            bigtiff: false,
            include_metadata: true,
        }
    }
}

/// Failure while reading or writing a TIFF file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TiffError {
    /// The file header is missing or inconsistent.
    InvalidHeader(&'static str),
    /// The file ended before a required field.
    UnexpectedEof,
    /// An offset points outside the file or overlaps a header.
    InvalidOffset(&'static str),
    /// An IFD chain revisits an offset.
    IfdLoop,
    /// The IFD chain exceeds the configured page cap.
    TooManyPages { limit: usize },
    /// An IFD has too many entries.
    TooManyIfdEntries { limit: usize },
    /// The file has no image file directories.
    NoPages,
    /// The requested page does not exist.
    PageOutOfRange { page: usize, page_count: usize },
    /// A tag uses an unknown TIFF field type.
    InvalidFieldType(u16),
    /// A required tag is missing.
    MissingTag(u16),
    /// A tag has an invalid value or shape.
    InvalidTag { tag: u16, reason: &'static str },
    /// Image dimensions are zero or too large.
    InvalidDimensions(u32, u32),
    /// Orientation must be between 1 and 8.
    InvalidOrientation(u16),
    /// A compression code is unknown.
    UnsupportedCompression(u32),
    /// A photometric interpretation is unsupported.
    UnsupportedPhotometric(u16),
    /// A bit depth and sample format combination is unsupported.
    UnsupportedSampleFormat { bits: u16, format: u16 },
    /// Samples per pixel is unsupported for this photometric value.
    UnsupportedSamplesPerPixel(u16),
    /// A predictor code is unsupported.
    UnsupportedPredictor(u16),
    /// A strip or tile layout is inconsistent.
    UnsupportedLayout(&'static str),
    /// The requested feature is not supported.
    Unsupported(&'static str),
    /// Compressed data could not be decoded.
    Compression(&'static str),
    /// Strip count does not match the computed layout.
    InvalidStripCount { expected: usize, actual: usize },
    /// Tile count does not match the computed layout.
    InvalidTileCount { expected: usize, actual: usize },
    /// EXIF metadata is not a valid IFD block.
    InvalidExif,
    /// Extra metadata or metadata options are invalid.
    InvalidMetadata,
    /// Encoder options are invalid.
    InvalidOptions(&'static str),
    /// An allocation or count exceeds a memory limit.
    LimitExceeded {
        what: &'static str,
        value: usize,
        limit: usize,
    },
    /// Frame validation failed.
    Frame(FrameError),
}

impl From<FrameError> for TiffError {
    fn from(error: FrameError) -> Self {
        Self::Frame(error)
    }
}

impl fmt::Display for TiffError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHeader(reason) => write!(formatter, "invalid TIFF header: {reason}"),
            Self::UnexpectedEof => formatter.write_str("unexpected end of TIFF data"),
            Self::InvalidOffset(reason) => write!(formatter, "invalid TIFF offset: {reason}"),
            Self::IfdLoop => formatter.write_str("TIFF IFD chain contains a loop"),
            Self::TooManyPages { limit } => {
                write!(formatter, "TIFF page count exceeds limit {limit}")
            }
            Self::TooManyIfdEntries { limit } => {
                write!(formatter, "TIFF IFD entry count exceeds limit {limit}")
            }
            Self::NoPages => formatter.write_str("TIFF file contains no pages"),
            Self::PageOutOfRange { page, page_count } => {
                write!(formatter, "TIFF page {page} is outside {page_count} pages")
            }
            Self::InvalidFieldType(field_type) => {
                write!(formatter, "invalid TIFF field type {field_type}")
            }
            Self::MissingTag(tag) => write!(formatter, "missing TIFF tag {tag}"),
            Self::InvalidTag { tag, reason } => {
                write!(formatter, "invalid TIFF tag {tag}: {reason}")
            }
            Self::InvalidDimensions(width, height) => {
                write!(formatter, "invalid TIFF dimensions {width}x{height}")
            }
            Self::InvalidOrientation(value) => {
                write!(formatter, "invalid TIFF orientation {value}")
            }
            Self::UnsupportedCompression(code) => {
                write!(formatter, "unsupported TIFF compression {code}")
            }
            Self::UnsupportedPhotometric(value) => {
                write!(formatter, "unsupported TIFF photometric {value}")
            }
            Self::UnsupportedSampleFormat { bits, format } => {
                write!(
                    formatter,
                    "unsupported TIFF sample format {format} with {bits} bits"
                )
            }
            Self::UnsupportedSamplesPerPixel(value) => {
                write!(formatter, "unsupported TIFF samples per pixel {value}")
            }
            Self::UnsupportedPredictor(value) => {
                write!(formatter, "unsupported TIFF predictor {value}")
            }
            Self::UnsupportedLayout(reason) => {
                write!(formatter, "unsupported TIFF layout: {reason}")
            }
            Self::Unsupported(reason) => write!(formatter, "unsupported TIFF feature: {reason}"),
            Self::Compression(reason) => write!(formatter, "TIFF compression error: {reason}"),
            Self::InvalidStripCount { expected, actual } => {
                write!(formatter, "expected {expected} strips, got {actual}")
            }
            Self::InvalidTileCount { expected, actual } => {
                write!(formatter, "expected {expected} tiles, got {actual}")
            }
            Self::InvalidExif => formatter.write_str("invalid EXIF IFD block"),
            Self::InvalidMetadata => formatter.write_str("invalid TIFF metadata"),
            Self::InvalidOptions(reason) => write!(formatter, "invalid TIFF options: {reason}"),
            Self::LimitExceeded { what, value, limit } => {
                write!(formatter, "TIFF {what} {value} exceeds limit {limit}")
            }
            Self::Frame(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for TiffError {}
