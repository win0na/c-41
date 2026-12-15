//! Frame buffers, geometry, metadata, hashing, and memory limits.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;

/// Largest accepted image dimension in pixels.
pub const MAX_DIMENSION: u32 = 65_535;
/// Default cap on a single full-resolution image allocation.
pub const DEFAULT_MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024 * 1024;
/// Default cap on a single tile or pass buffer allocation.
pub const DEFAULT_MAX_TILE_BYTES: usize = 128 * 1024 * 1024;

/// A width and height in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

impl PixelSize {
    /// Creates a size from pixel dimensions.
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// Returns the pixel count when the product fits in `usize`.
    pub fn area(self) -> Option<usize> {
        usize::try_from(self.width)
            .ok()?
            .checked_mul(usize::try_from(self.height).ok()?)
    }

    /// Returns true when either dimension is zero.
    pub fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Checks that both dimensions are nonzero.
    pub fn validate(self) -> Result<(), FrameError> {
        if self.is_empty() {
            Err(FrameError::EmptyImage)
        } else {
            Ok(())
        }
    }
}

/// A rectangle in full-image pixel coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    /// Creates a rectangle from its origin and size.
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Covers an entire image.
    pub const fn full(size: PixelSize) -> Self {
        Self::new(0, 0, size.width, size.height)
    }

    /// The right edge as a wide integer to avoid overflow.
    pub const fn right(self) -> u64 {
        self.x as u64 + self.width as u64
    }

    /// The bottom edge as a wide integer to avoid overflow.
    pub const fn bottom(self) -> u64 {
        self.y as u64 + self.height as u64
    }

    /// Returns true when the rectangle has no pixels.
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Returns true when `other` lies wholly inside this rectangle.
    pub fn contains(self, other: PixelRect) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }

    /// Returns the overlap of two rectangles, or an empty rectangle at the origin.
    pub fn intersect(self, other: PixelRect) -> PixelRect {
        let x0 = u64::from(self.x.max(other.x));
        let y0 = u64::from(self.y.max(other.y));
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        if x0 >= x1 || y0 >= y1 {
            return PixelRect::new(0, 0, 0, 0);
        }
        let width = u32::try_from(x1 - x0).unwrap_or(u32::MAX);
        let height = u32::try_from(y1 - y0).unwrap_or(u32::MAX);
        PixelRect::new(x0 as u32, y0 as u32, width, height)
    }

    /// Clips the rectangle to an image bound.
    pub fn clamp_to(self, bounds: PixelSize) -> PixelRect {
        let x0 = self.x.min(bounds.width);
        let y0 = self.y.min(bounds.height);
        let x1 = u32::try_from(self.right().min(u64::from(bounds.width))).unwrap_or(bounds.width);
        let y1 =
            u32::try_from(self.bottom().min(u64::from(bounds.height))).unwrap_or(bounds.height);
        if x0 >= x1 || y0 >= y1 {
            return PixelRect::new(x0, y0, 0, 0);
        }
        PixelRect::new(x0, y0, x1 - x0, y1 - y0)
    }

    /// Expands the rectangle by `margin` pixels and clips it to `bounds`.
    pub fn expand(self, margin: u32, bounds: PixelSize) -> PixelRect {
        if self.is_empty() {
            return self;
        }
        let x0 = self.x.saturating_sub(margin);
        let y0 = self.y.saturating_sub(margin);
        let x1 = u32::try_from(self.right().saturating_add(u64::from(margin)))
            .unwrap_or(bounds.width)
            .min(bounds.width);
        let y1 = u32::try_from(self.bottom().saturating_add(u64::from(margin)))
            .unwrap_or(bounds.height)
            .min(bounds.height);
        if x0 >= x1 || y0 >= y1 {
            return PixelRect::new(x0, y0, 0, 0);
        }
        PixelRect::new(x0, y0, x1 - x0, y1 - y0)
    }

    /// Checks that the rectangle is non-empty and fits inside `bounds`.
    pub fn validate_in(self, bounds: PixelSize) -> Result<(), FrameError> {
        if self.is_empty() {
            return Err(FrameError::OutOfBounds {
                what: "empty rectangle",
            });
        }
        if self.right() > u64::from(bounds.width) || self.bottom() > u64::from(bounds.height) {
            return Err(FrameError::OutOfBounds {
                what: "rectangle exceeds bounds",
            });
        }
        Ok(())
    }
}

/// A point in normalized image coordinates, with zero at the top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormalizedPoint {
    pub x: f32,
    pub y: f32,
}

impl NormalizedPoint {
    /// Creates a normalized point.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Checks that both coordinates are finite and lie in `0..=1`.
    pub fn validate(self) -> Result<(), FrameError> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !(0.0..=1.0).contains(&self.x)
            || !(0.0..=1.0).contains(&self.y)
        {
            Err(FrameError::InvalidNormalized("point"))
        } else {
            Ok(())
        }
    }
}

/// A rectangle in normalized image coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormalizedRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl NormalizedRect {
    /// Creates a normalized rectangle.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The full-frame rectangle.
    pub const fn full() -> Self {
        Self::new(0.0, 0.0, 1.0, 1.0)
    }

    /// Checks that the rectangle is finite, non-empty, and inside the frame.
    pub fn validate(self) -> Result<(), FrameError> {
        let finite = self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite();
        if !finite || self.x < 0.0 || self.y < 0.0 || self.width <= 0.0 || self.height <= 0.0 {
            return Err(FrameError::InvalidNormalized("rectangle"));
        }
        if self.x + self.width > 1.0 + f32::EPSILON || self.y + self.height > 1.0 + f32::EPSILON {
            return Err(FrameError::InvalidNormalized("rectangle"));
        }
        Ok(())
    }

    /// Converts the rectangle to pixels with rounding and clamping.
    pub fn to_pixels(self, size: PixelSize) -> PixelRect {
        let x = (self.x.clamp(0.0, 1.0) * size.width as f32).round() as u32;
        let y = (self.y.clamp(0.0, 1.0) * size.height as f32).round() as u32;
        let width = (self.width.clamp(0.0, 1.0) * size.width as f32).round() as u32;
        let height = (self.height.clamp(0.0, 1.0) * size.height as f32).round() as u32;
        PixelRect::new(x.min(size.width), y.min(size.height), width, height).clamp_to(size)
    }
}

/// How each sample is stored in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SampleType {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    F32,
    F64,
}

impl SampleType {
    /// Bytes occupied by one sample.
    pub const fn bytes(self) -> usize {
        match self {
            Self::U8 | Self::I8 => 1,
            Self::U16 | Self::I16 => 2,
            Self::U32 | Self::I32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }
}

/// Color channels stored by a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channels {
    Gray,
    Rgb,
    Rgba,
}

impl Channels {
    /// Number of channels per pixel.
    pub const fn count(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }
}

/// How channel samples are ordered in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PixelLayout {
    Interleaved,
    Planar,
}

/// Typed storage for frame samples.
#[derive(Clone, Debug, PartialEq)]
pub enum Samples {
    U8(Vec<u8>),
    I8(Vec<i8>),
    U16(Vec<u16>),
    I16(Vec<i16>),
    U32(Vec<u32>),
    I32(Vec<i32>),
    F32(Vec<f32>),
    F64(Vec<f64>),
}

impl Samples {
    /// The sample type stored by this buffer.
    pub const fn sample_type(&self) -> SampleType {
        match self {
            Self::U8(_) => SampleType::U8,
            Self::I8(_) => SampleType::I8,
            Self::U16(_) => SampleType::U16,
            Self::I16(_) => SampleType::I16,
            Self::U32(_) => SampleType::U32,
            Self::I32(_) => SampleType::I32,
            Self::F32(_) => SampleType::F32,
            Self::F64(_) => SampleType::F64,
        }
    }

    /// Number of stored samples.
    pub fn len(&self) -> usize {
        match self {
            Self::U8(data) => data.len(),
            Self::I8(data) => data.len(),
            Self::U16(data) => data.len(),
            Self::I16(data) => data.len(),
            Self::U32(data) => data.len(),
            Self::I32(data) => data.len(),
            Self::F32(data) => data.len(),
            Self::F64(data) => data.len(),
        }
    }

    /// Returns true when no samples are stored.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Metadata carried alongside pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    /// Raw ICC profile bytes from the source.
    pub icc_profile: Option<Vec<u8>>,
    /// Raw EXIF payload from the source.
    pub exif: Option<Vec<u8>>,
    /// Raw XMP packet from the source.
    pub xmp: Option<Vec<u8>>,
    /// EXIF or TIFF orientation value, 1 through 8.
    pub orientation: u16,
    /// Unknown tags preserved by name.
    pub extra: BTreeMap<String, Vec<u8>>,
}

impl Default for Metadata {
    fn default() -> Self {
        Self {
            icc_profile: None,
            exif: None,
            xmp: None,
            orientation: 1,
            extra: BTreeMap::new(),
        }
    }
}

impl Metadata {
    /// Checks the orientation value.
    pub fn validate(&self) -> Result<(), FrameError> {
        if (1..=8).contains(&self.orientation) {
            Ok(())
        } else {
            Err(FrameError::InvalidOrientation(self.orientation))
        }
    }
}

/// A decoded or encoded image with typed samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub channels: Channels,
    pub sample_type: SampleType,
    pub layout: PixelLayout,
    pub samples: Samples,
    pub metadata: Metadata,
}

impl Frame {
    /// Builds a frame and checks its sample count and storage type.
    pub fn new(
        width: u32,
        height: u32,
        channels: Channels,
        layout: PixelLayout,
        samples: Samples,
        metadata: Metadata,
    ) -> Result<Self, FrameError> {
        let frame = Self {
            width,
            height,
            channels,
            sample_type: samples.sample_type(),
            layout,
            samples,
            metadata,
        };
        frame.validate(&MemoryLimits::default())?;
        Ok(frame)
    }

    /// The frame dimensions.
    pub const fn size(&self) -> PixelSize {
        PixelSize::new(self.width, self.height)
    }

    /// Validates dimensions, sample storage, and memory bounds.
    pub fn validate(&self, limits: &MemoryLimits) -> Result<(), FrameError> {
        let size = self.size();
        size.validate()?;
        self.metadata.validate()?;
        let expected = expected_samples(size, self.channels)?;
        if self.samples.sample_type() != self.sample_type {
            return Err(FrameError::SampleTypeMismatch);
        }
        if self.samples.len() != expected {
            return Err(FrameError::LengthMismatch {
                expected,
                actual: self.samples.len(),
            });
        }
        let expected_bytes = expected
            .checked_mul(self.sample_type.bytes())
            .ok_or(FrameError::DimensionOverflow)?;
        if expected_bytes > limits.max_image_bytes {
            return Err(FrameError::TooLarge {
                bytes: expected_bytes,
                limit: limits.max_image_bytes,
            });
        }
        Ok(())
    }
}

/// A scene-referred linear RGB working image in interleaved `f32`.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[f32; 3]>,
    pub metadata: Metadata,
}

impl LinearImage {
    /// Builds a working image and checks its pixel count.
    pub fn new(
        width: u32,
        height: u32,
        pixels: Vec<[f32; 3]>,
        metadata: Metadata,
    ) -> Result<Self, FrameError> {
        let image = Self {
            width,
            height,
            pixels,
            metadata,
        };
        image.validate(&MemoryLimits::default())?;
        Ok(image)
    }

    /// The image dimensions.
    pub const fn size(&self) -> PixelSize {
        PixelSize::new(self.width, self.height)
    }

    /// Validates dimensions and pixel count.
    pub fn validate(&self, limits: &MemoryLimits) -> Result<(), FrameError> {
        let size = self.size();
        size.validate()?;
        self.metadata.validate()?;
        let expected = size.area().ok_or(FrameError::DimensionOverflow)?;
        if self.pixels.len() != expected {
            return Err(FrameError::LengthMismatch {
                expected,
                actual: self.pixels.len(),
            });
        }
        let bytes = expected
            .checked_mul(std::mem::size_of::<[f32; 3]>())
            .ok_or(FrameError::DimensionOverflow)?;
        if bytes > limits.max_image_bytes {
            return Err(FrameError::TooLarge {
                bytes,
                limit: limits.max_image_bytes,
            });
        }
        Ok(())
    }

    /// Returns one pixel when the coordinates are inside the image.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.pixels
            .get(y as usize * self.width as usize + x as usize)
            .copied()
    }

    /// Hashes pixel content and dimensions, excluding metadata.
    pub fn content_hash(&self) -> ContentHash {
        let mut hasher = HashBuilder::new("c41-engine.linear-image.v1");
        self.width.hash_into(&mut hasher);
        self.height.hash_into(&mut hasher);
        for pixel in &self.pixels {
            pixel.hash_into(&mut hasher);
        }
        hasher.finish()
    }
}

/// A tile of linear RGB pixels positioned in full-image coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearTile {
    pub rect: PixelRect,
    pub pixels: Vec<[f32; 3]>,
}

impl LinearTile {
    /// Builds a tile and checks its pixel count.
    pub fn new(rect: PixelRect, pixels: Vec<[f32; 3]>) -> Result<Self, FrameError> {
        let expected = rect
            .width
            .checked_mul(rect.height)
            .and_then(|count| usize::try_from(count).ok())
            .ok_or(FrameError::DimensionOverflow)?;
        if pixels.len() != expected {
            return Err(FrameError::LengthMismatch {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self { rect, pixels })
    }
}

/// Limits on allocations made for images and tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryLimits {
    pub max_image_bytes: usize,
    pub max_tile_bytes: usize,
}

impl Default for MemoryLimits {
    fn default() -> Self {
        Self {
            max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
            max_tile_bytes: DEFAULT_MAX_TILE_BYTES,
        }
    }
}

impl MemoryLimits {
    /// Checks a full-image allocation against the limit.
    pub fn check_image_bytes(
        &self,
        width: u32,
        height: u32,
        channels: Channels,
        sample_type: SampleType,
    ) -> Result<usize, FrameError> {
        let bytes = sample_bytes(PixelSize::new(width, height), channels, sample_type)?;
        if bytes > self.max_image_bytes {
            return Err(FrameError::TooLarge {
                bytes,
                limit: self.max_image_bytes,
            });
        }
        Ok(bytes)
    }

    /// Checks a tile allocation against the limit.
    pub fn check_tile_bytes(
        &self,
        width: u32,
        height: u32,
        channels: Channels,
        sample_type: SampleType,
    ) -> Result<usize, FrameError> {
        let bytes = sample_bytes(PixelSize::new(width, height), channels, sample_type)?;
        if bytes > self.max_tile_bytes {
            return Err(FrameError::TooLarge {
                bytes,
                limit: self.max_tile_bytes,
            });
        }
        Ok(bytes)
    }
}

/// A failure while constructing or validating a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    EmptyImage,
    DimensionOverflow,
    LengthMismatch { expected: usize, actual: usize },
    SampleTypeMismatch,
    InvalidOrientation(u16),
    TooLarge { bytes: usize, limit: usize },
    OutOfBounds { what: &'static str },
    InvalidNormalized(&'static str),
}

impl fmt::Display for FrameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("image dimensions must be nonzero"),
            Self::DimensionOverflow => formatter.write_str("image dimensions overflow"),
            Self::LengthMismatch { expected, actual } => {
                write!(formatter, "expected {expected} samples, got {actual}")
            }
            Self::SampleTypeMismatch => formatter.write_str("sample storage type does not match"),
            Self::InvalidOrientation(value) => {
                write!(
                    formatter,
                    "invalid orientation {value}; expected 1 through 8"
                )
            }
            Self::TooLarge { bytes, limit } => {
                write!(
                    formatter,
                    "allocation of {bytes} bytes exceeds limit {limit}"
                )
            }
            Self::OutOfBounds { what } => write!(formatter, "{what}"),
            Self::InvalidNormalized(what) => {
                write!(formatter, "normalized {what} is outside the frame")
            }
        }
    }
}

impl std::error::Error for FrameError {}

fn expected_samples(size: PixelSize, channels: Channels) -> Result<usize, FrameError> {
    size.area()
        .and_then(|pixels| pixels.checked_mul(channels.count()))
        .ok_or(FrameError::DimensionOverflow)
}

fn sample_bytes(
    size: PixelSize,
    channels: Channels,
    sample_type: SampleType,
) -> Result<usize, FrameError> {
    expected_samples(size, channels)?
        .checked_mul(sample_type.bytes())
        .ok_or(FrameError::DimensionOverflow)
}

/// A 256-bit content hash used for cache keys and manifests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ContentHash(pub [u8; 32]);

impl ContentHash {
    /// Hashes a byte slice with domain separation.
    pub fn of_bytes(domain: &str, bytes: &[u8]) -> Self {
        let mut builder = HashBuilder::new(domain);
        builder.write_bytes(bytes);
        builder.finish()
    }

    /// Formats the hash as lowercase hexadecimal.
    pub fn to_hex(&self) -> String {
        let mut output = String::with_capacity(64);
        for byte in self.0 {
            use std::fmt::Write;
            let _ = write!(&mut output, "{byte:02x}");
        }
        output
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

/// Incremental hash builder with unambiguous length-prefixed fields.
pub struct HashBuilder {
    hasher: Sha256,
}

impl HashBuilder {
    /// Starts hashing under a domain string.
    pub fn new(domain: &str) -> Self {
        let mut builder = Self {
            hasher: Sha256::new(),
        };
        builder.write_bytes(domain.as_bytes());
        builder
    }

    /// Adds a length-prefixed byte string.
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.write_u64(bytes.len() as u64);
        self.hasher.update(bytes);
    }

    /// Adds a length-prefixed UTF-8 string.
    pub fn write_str(&mut self, value: &str) {
        self.write_bytes(value.as_bytes());
    }

    /// Adds one byte.
    pub fn write_u8(&mut self, value: u8) {
        self.hasher.update([value]);
    }

    /// Adds a little-endian 16-bit value.
    pub fn write_u16(&mut self, value: u16) {
        self.hasher.update(value.to_le_bytes());
    }

    /// Adds a little-endian 32-bit value.
    pub fn write_u32(&mut self, value: u32) {
        self.hasher.update(value.to_le_bytes());
    }

    /// Adds a little-endian 64-bit value.
    pub fn write_u64(&mut self, value: u64) {
        self.hasher.update(value.to_le_bytes());
    }

    /// Adds a little-endian 32-bit signed value.
    pub fn write_i32(&mut self, value: i32) {
        self.hasher.update(value.to_le_bytes());
    }

    /// Adds a boolean as one byte.
    pub fn write_bool(&mut self, value: bool) {
        self.write_u8(u8::from(value));
    }

    /// Adds an `f32` by its bit pattern.
    pub fn write_f32(&mut self, value: f32) {
        self.write_u32(value.to_bits());
    }

    /// Adds an `f64` by its bit pattern.
    pub fn write_f64(&mut self, value: f64) {
        self.hasher.update(value.to_bits().to_le_bytes());
    }

    /// Finishes the hash.
    pub fn finish(self) -> ContentHash {
        let digest = self.hasher.finalize();
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&digest);
        ContentHash(bytes)
    }
}

/// A value that contributes deterministically to fingerprints.
pub trait StableHash {
    /// Feeds the value into the builder.
    fn hash_into(&self, builder: &mut HashBuilder);
}

impl StableHash for u8 {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_u8(*self);
    }
}

impl StableHash for u16 {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_u16(*self);
    }
}

impl StableHash for u32 {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_u32(*self);
    }
}

impl StableHash for u64 {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_u64(*self);
    }
}

impl StableHash for usize {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_u64(*self as u64);
    }
}

impl StableHash for i32 {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_i32(*self);
    }
}

impl StableHash for bool {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_bool(*self);
    }
}

impl StableHash for f32 {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_f32(*self);
    }
}

impl StableHash for f64 {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_f64(*self);
    }
}

impl StableHash for str {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_str(self);
    }
}

impl StableHash for String {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_str(self);
    }
}

impl StableHash for ContentHash {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_bytes(&self.0);
    }
}

impl<T: StableHash> StableHash for Option<T> {
    fn hash_into(&self, builder: &mut HashBuilder) {
        match self {
            Some(value) => {
                builder.write_bool(true);
                value.hash_into(builder);
            }
            None => builder.write_bool(false),
        }
    }
}

impl<T: StableHash> StableHash for Vec<T> {
    fn hash_into(&self, builder: &mut HashBuilder) {
        builder.write_u64(self.len() as u64);
        for value in self {
            value.hash_into(builder);
        }
    }
}

impl<T: StableHash, const N: usize> StableHash for [T; N] {
    fn hash_into(&self, builder: &mut HashBuilder) {
        for value in self {
            value.hash_into(builder);
        }
    }
}

impl StableHash for NormalizedPoint {
    fn hash_into(&self, builder: &mut HashBuilder) {
        self.x.hash_into(builder);
        self.y.hash_into(builder);
    }
}

impl StableHash for NormalizedRect {
    fn hash_into(&self, builder: &mut HashBuilder) {
        self.x.hash_into(builder);
        self.y.hash_into(builder);
        self.width.hash_into(builder);
        self.height.hash_into(builder);
    }
}

#[macro_export]
macro_rules! hash_fields {
    ($ty:ty { $($field:ident),+ $(,)? }) => {
        impl $crate::frame::StableHash for $ty {
            fn hash_into(&self, builder: &mut $crate::frame::HashBuilder) {
                $($crate::frame::StableHash::hash_into(&self.$field, builder);)+
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_math_clamps_and_clips() {
        let bounds = PixelSize::new(100, 50);
        let rect = PixelRect::new(10, 5, 20, 10);
        assert!(rect.validate_in(bounds).is_ok());
        assert_eq!(rect.expand(3, bounds), PixelRect::new(7, 2, 26, 16));
        assert_eq!(
            PixelRect::new(0, 0, 10, 10).expand(5, bounds),
            PixelRect::new(0, 0, 15, 15)
        );
        assert_eq!(
            rect.intersect(PixelRect::new(20, 10, 50, 50)),
            PixelRect::new(20, 10, 10, 5)
        );
        assert!(rect.intersect(PixelRect::new(40, 40, 1, 1)).is_empty());
        assert_eq!(
            PixelRect::new(90, 45, 20, 20).clamp_to(bounds),
            PixelRect::new(90, 45, 10, 5)
        );
    }

    #[test]
    fn normalized_rect_round_trips_to_pixels() {
        let rect = NormalizedRect::new(0.25, 0.5, 0.5, 0.5);
        assert!(rect.validate().is_ok());
        assert_eq!(
            rect.to_pixels(PixelSize::new(400, 200)),
            PixelRect::new(100, 100, 200, 100)
        );
        assert!(NormalizedRect::new(0.8, 0.0, 0.5, 1.0).validate().is_err());
        assert!(NormalizedPoint::new(1.1, 0.5).validate().is_err());
    }

    #[test]
    fn frame_validates_length_and_limits() {
        let frame = Frame::new(
            2,
            2,
            Channels::Rgb,
            PixelLayout::Interleaved,
            Samples::U16(vec![0; 12]),
            Metadata::default(),
        )
        .unwrap();
        assert!(frame.validate(&MemoryLimits::default()).is_ok());
        let bad = Frame::new(
            2,
            2,
            Channels::Rgb,
            PixelLayout::Interleaved,
            Samples::U16(vec![0; 11]),
            Metadata::default(),
        );
        assert!(matches!(bad, Err(FrameError::LengthMismatch { .. })));
        let limits = MemoryLimits {
            max_image_bytes: 4,
            max_tile_bytes: 4,
        };
        assert!(matches!(
            frame.validate(&limits),
            Err(FrameError::TooLarge { .. })
        ));
        let meta = Metadata {
            orientation: 9,
            ..Metadata::default()
        };
        assert!(meta.validate().is_err());
    }

    #[test]
    fn hashes_are_deterministic_and_length_separated() {
        let a = ContentHash::of_bytes("test", b"ab");
        let b = ContentHash::of_bytes("test", b"ab");
        let c = ContentHash::of_bytes("test", b"a");
        assert_eq!(a, b);
        assert_ne!(a, c);

        let mut left = HashBuilder::new("test");
        left.write_bytes(b"a");
        left.write_bytes(b"bc");
        let mut right = HashBuilder::new("test");
        right.write_bytes(b"ab");
        right.write_bytes(b"c");
        assert_ne!(left.finish(), right.finish());
    }

    #[test]
    fn linear_image_content_hash_tracks_pixels() {
        let image = LinearImage::new(1, 1, vec![[0.1, 0.2, 0.3]], Metadata::default()).unwrap();
        let same = image.clone();
        let changed = LinearImage::new(1, 1, vec![[0.1, 0.2, 0.4]], Metadata::default()).unwrap();
        assert_eq!(image.content_hash(), same.content_hash());
        assert_ne!(image.content_hash(), changed.content_hash());
        assert_eq!(image.pixel(0, 0), Some([0.1, 0.2, 0.3]));
        assert_eq!(image.pixel(1, 0), None);
    }
}
