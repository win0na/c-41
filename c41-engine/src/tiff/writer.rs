//! TIFF and BigTIFF encoder.

use super::compression::{
    apply_horizontal_predictor, compress_bytes, encode_fax_image, swap_endian_samples,
};
use super::jpeg::encode_jpeg_tiff;
use super::tags::{
    IfdEntry, TAG_BITS_PER_SAMPLE, TAG_COMPRESSION, TAG_EXIF_IFD, TAG_EXTRA_SAMPLES,
    TAG_ICC_PROFILE, TAG_IMAGE_LENGTH, TAG_IMAGE_WIDTH, TAG_JPEG_INTERCHANGE_FORMAT,
    TAG_JPEG_INTERCHANGE_FORMAT_LENGTH, TAG_ORIENTATION, TAG_PHOTOMETRIC, TAG_PLANAR_CONFIGURATION,
    TAG_PREDICTOR, TAG_RESOLUTION_UNIT, TAG_ROWS_PER_STRIP, TAG_SAMPLE_FORMAT,
    TAG_SAMPLES_PER_PIXEL, TAG_STRIP_BYTE_COUNTS, TAG_STRIP_OFFSETS, TAG_T4_OPTIONS,
    TAG_T6_OPTIONS, TAG_TILE_BYTE_COUNTS, TAG_TILE_LENGTH, TAG_TILE_OFFSETS, TAG_TILE_WIDTH,
    TAG_X_RESOLUTION, TAG_XMP, TAG_Y_RESOLUTION, TYPE_BYTE, TYPE_IFD8, TYPE_UNDEFINED,
    collect_ifd_offsets, is_reserved_tag, lookup_u64_scalar, parse_header, parse_ifd_at,
    serialize_ifd_at,
};
use super::{
    ByteOrder, MAX_PAGES, PlanarConfig, Predictor, TiffCompression, TiffEncodeOptions, TiffError,
    TiffLayout,
};
use crate::frame::{
    Channels, Frame, MAX_DIMENSION, MemoryLimits, PixelLayout, SampleType, Samples,
};
use std::collections::BTreeMap;

const MAX_CHUNKS: usize = 1_000_000;

struct FileBuilder {
    bytes: Vec<u8>,
    byte_order: ByteOrder,
    bigtiff: bool,
}

impl FileBuilder {
    fn new(byte_order: ByteOrder, bigtiff: bool) -> Self {
        let mut bytes = Vec::new();
        match byte_order {
            ByteOrder::Little => bytes.extend_from_slice(b"II"),
            ByteOrder::Big => bytes.extend_from_slice(b"MM"),
        }
        if bigtiff {
            byte_order.write_u16(43, &mut bytes);
            byte_order.write_u16(8, &mut bytes);
            byte_order.write_u16(0, &mut bytes);
            byte_order.write_u64(0, &mut bytes);
        } else {
            byte_order.write_u16(42, &mut bytes);
            byte_order.write_u32(0, &mut bytes);
        }
        Self {
            bytes,
            byte_order,
            bigtiff,
        }
    }

    fn check_size(&self) -> Result<(), TiffError> {
        if !self.bigtiff && self.bytes.len() as u64 > u64::from(u32::MAX) {
            return Err(TiffError::LimitExceeded {
                what: "TIFF 6.0 file size",
                value: self.bytes.len(),
                limit: u32::MAX as usize,
            });
        }
        Ok(())
    }

    fn align(&mut self, alignment: usize) -> Result<u64, TiffError> {
        let remainder = self.bytes.len() % alignment;
        if remainder != 0 {
            let padding = alignment - remainder;
            self.bytes.resize(self.bytes.len() + padding, 0);
        }
        self.check_size()?;
        Ok(self.bytes.len() as u64)
    }

    fn append_raw(&mut self, data: &[u8]) -> Result<(), TiffError> {
        let new_len = self
            .bytes
            .len()
            .checked_add(data.len())
            .ok_or(TiffError::LimitExceeded {
                what: "output size",
                value: usize::MAX,
                limit: usize::MAX,
            })?;
        if new_len > self.bytes.capacity() {
            self.bytes.reserve(new_len - self.bytes.len());
        }
        self.bytes.extend_from_slice(data);
        self.check_size()
    }

    fn append_aligned(&mut self, data: &[u8], alignment: usize) -> Result<u64, TiffError> {
        let offset = self.align(alignment)?;
        self.append_raw(data)?;
        Ok(offset)
    }

    fn patch_u32(&mut self, position: usize, value: u32) -> Result<(), TiffError> {
        let bytes = match self.byte_order {
            ByteOrder::Little => value.to_le_bytes(),
            ByteOrder::Big => value.to_be_bytes(),
        };
        let target = self
            .bytes
            .get_mut(position..position + 4)
            .ok_or(TiffError::InvalidOffset(
                "IFD pointer patch is out of range",
            ))?;
        target.copy_from_slice(&bytes);
        Ok(())
    }

    fn patch_u64(&mut self, position: usize, value: u64) -> Result<(), TiffError> {
        let bytes = match self.byte_order {
            ByteOrder::Little => value.to_le_bytes(),
            ByteOrder::Big => value.to_be_bytes(),
        };
        let target = self
            .bytes
            .get_mut(position..position + 8)
            .ok_or(TiffError::InvalidOffset(
                "IFD pointer patch is out of range",
            ))?;
        target.copy_from_slice(&bytes);
        Ok(())
    }

    fn patch_first_ifd(&mut self, offset: u64) -> Result<(), TiffError> {
        if self.bigtiff {
            self.patch_u64(8, offset)
        } else {
            let offset = u32::try_from(offset).map_err(|_| TiffError::LimitExceeded {
                what: "TIFF 6.0 file offset",
                value: usize::try_from(offset).unwrap_or(usize::MAX),
                limit: u32::MAX as usize,
            })?;
            self.patch_u32(4, offset)
        }
    }

    fn patch_next_ifd(&mut self, position: usize, offset: u64) -> Result<(), TiffError> {
        if self.bigtiff {
            self.patch_u64(position, offset)
        } else {
            let offset = u32::try_from(offset).map_err(|_| TiffError::LimitExceeded {
                what: "TIFF 6.0 file offset",
                value: usize::try_from(offset).unwrap_or(usize::MAX),
                limit: u32::MAX as usize,
            })?;
            self.patch_u32(position, offset)
        }
    }
}

struct PreparedPage {
    blocks: Vec<Vec<u8>>,
    entries: BTreeMap<u16, IfdEntry>,
    offsets_tag: u16,
    byte_counts_tag: u16,
    exif_entries: Option<BTreeMap<u16, IfdEntry>>,
    jpeg_interchange: bool,
}

impl PreparedPage {
    fn final_entries(
        &self,
        offsets: &[u64],
        byte_counts: &[u64],
        bigtiff: bool,
        exif_offset: Option<u64>,
    ) -> Result<BTreeMap<u16, IfdEntry>, TiffError> {
        let mut entries = self.entries.clone();
        entries.insert(
            self.offsets_tag,
            integer_array_entry(self.offsets_tag, offsets, bigtiff, "file offset")?,
        );
        entries.insert(
            self.byte_counts_tag,
            integer_array_entry(self.byte_counts_tag, byte_counts, bigtiff, "byte count")?,
        );
        if self.jpeg_interchange {
            let (&offset, &length) =
                offsets
                    .first()
                    .zip(byte_counts.first())
                    .ok_or(TiffError::InvalidOptions(
                        "old-style JPEG requires one exchange stream",
                    ))?;
            if offsets.len() != 1 || byte_counts.len() != 1 {
                return Err(TiffError::InvalidOptions(
                    "old-style JPEG requires one exchange stream",
                ));
            }
            entries.insert(
                TAG_JPEG_INTERCHANGE_FORMAT,
                integer_array_entry(
                    TAG_JPEG_INTERCHANGE_FORMAT,
                    &[offset],
                    bigtiff,
                    "JPEG interchange offset",
                )?,
            );
            entries.insert(
                TAG_JPEG_INTERCHANGE_FORMAT_LENGTH,
                integer_array_entry(
                    TAG_JPEG_INTERCHANGE_FORMAT_LENGTH,
                    &[length],
                    bigtiff,
                    "JPEG interchange length",
                )?,
            );
        }
        if let Some(offset) = exif_offset {
            let entry = if bigtiff {
                IfdEntry {
                    tag: TAG_EXIF_IFD,
                    field_type: TYPE_IFD8,
                    count: 1,
                    data: offset.to_le_bytes().to_vec(),
                }
            } else {
                let offset = u32::try_from(offset).map_err(|_| TiffError::LimitExceeded {
                    what: "TIFF 6.0 EXIF offset",
                    value: usize::try_from(offset).unwrap_or(usize::MAX),
                    limit: u32::MAX as usize,
                })?;
                IfdEntry::long(TAG_EXIF_IFD, offset)
            };
            entries.insert(TAG_EXIF_IFD, entry);
        }
        Ok(entries)
    }
}

fn integer_array_entry(
    tag: u16,
    values: &[u64],
    bigtiff: bool,
    what: &'static str,
) -> Result<IfdEntry, TiffError> {
    if bigtiff {
        Ok(IfdEntry::long8s(tag, values))
    } else {
        let mut converted = Vec::with_capacity(values.len());
        for &value in values {
            converted.push(u32::try_from(value).map_err(|_| TiffError::LimitExceeded {
                what,
                value: usize::try_from(value).unwrap_or(usize::MAX),
                limit: u32::MAX as usize,
            })?);
        }
        Ok(IfdEntry::longs(tag, &converted))
    }
}

fn parse_extra_key(key: &str) -> Result<Option<(u16, u16, u64)>, TiffError> {
    let Some(remainder) = key.strip_prefix("tiff-tag-") else {
        return Ok(None);
    };
    let mut parts = remainder.split('-');
    let tag = parts.next().and_then(|value| value.parse::<u16>().ok());
    let field_type = parts.next().and_then(|value| value.parse::<u16>().ok());
    let count = parts.next().and_then(|value| value.parse::<u64>().ok());
    let trailing = parts.next();
    match (tag, field_type, count, trailing) {
        (Some(tag), Some(field_type), Some(count), None) => Ok(Some((tag, field_type, count))),
        _ => Err(TiffError::InvalidMetadata),
    }
}

fn exif_error(error: TiffError) -> TiffError {
    match error {
        TiffError::LimitExceeded { .. } => error,
        _ => TiffError::InvalidExif,
    }
}

fn metadata_exif_entries(
    bytes: &[u8],
    limits: &MemoryLimits,
) -> Result<BTreeMap<u16, IfdEntry>, TiffError> {
    let payload = if bytes.len() >= 6 && &bytes[..6] == b"Exif\0\0" {
        &bytes[6..]
    } else {
        bytes
    };
    let has_tiff_header = payload.len() >= 4
        && match &payload[..2] {
            b"II" => matches!(u16::from_le_bytes([payload[2], payload[3]]), 42 | 43),
            b"MM" => matches!(u16::from_be_bytes([payload[2], payload[3]]), 42 | 43),
            _ => false,
        };
    if has_tiff_header {
        let header = parse_header(payload).map_err(exif_error)?;
        let offsets = collect_ifd_offsets(payload, &header).map_err(exif_error)?;
        let first_offset = *offsets.first().ok_or(TiffError::InvalidExif)?;
        let first = parse_ifd_at(
            payload,
            header.byte_order,
            header.bigtiff,
            first_offset,
            header.size(),
            limits,
        )
        .map_err(exif_error)?;
        if let Some(offset) = lookup_u64_scalar(&first, TAG_EXIF_IFD).map_err(exif_error)? {
            return parse_ifd_at(
                payload,
                header.byte_order,
                header.bigtiff,
                offset,
                header.size(),
                limits,
            )
            .map_err(exif_error);
        }
        return Ok(first);
    }
    parse_ifd_at(bytes, ByteOrder::Little, false, 0, 0, limits).map_err(exif_error)
}

fn samples_to_canonical_le(frame: &Frame) -> Vec<u8> {
    match &frame.samples {
        Samples::U8(values) => values.clone(),
        Samples::I8(values) => values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect(),
        Samples::U16(values) => values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect(),
        Samples::I16(values) => values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect(),
        Samples::U32(values) => values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect(),
        Samples::I32(values) => values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect(),
        Samples::F32(values) => values
            .iter()
            .flat_map(|value| value.to_bits().to_le_bytes())
            .collect(),
        Samples::F64(values) => values
            .iter()
            .flat_map(|value| value.to_bits().to_le_bytes())
            .collect(),
    }
}

fn convert_layout(
    raw: &[u8],
    width: usize,
    height: usize,
    channels: usize,
    from: PixelLayout,
    to: PixelLayout,
    sample_bytes: usize,
) -> Result<Vec<u8>, TiffError> {
    if from == to {
        return Ok(raw.to_vec());
    }
    let pixels = width
        .checked_mul(height)
        .ok_or(TiffError::InvalidOptions("frame dimensions overflow"))?;
    let samples = pixels
        .checked_mul(channels)
        .ok_or(TiffError::InvalidOptions("frame sample count overflow"))?;
    let expected = samples
        .checked_mul(sample_bytes)
        .ok_or(TiffError::InvalidOptions("frame byte count overflow"))?;
    if raw.len() != expected {
        return Err(TiffError::InvalidOptions(
            "frame sample length does not match its dimensions",
        ));
    }
    let mut output = vec![0u8; expected];
    for y in 0..height {
        for x in 0..width {
            for channel in 0..channels {
                let (source_index, destination_index) = match (from, to) {
                    (PixelLayout::Interleaved, PixelLayout::Planar) => (
                        (y * width + x) * channels + channel,
                        channel * height * width + y * width + x,
                    ),
                    (PixelLayout::Planar, PixelLayout::Interleaved) => (
                        channel * height * width + y * width + x,
                        (y * width + x) * channels + channel,
                    ),
                    _ => (
                        (y * width + x) * channels + channel,
                        (y * width + x) * channels + channel,
                    ),
                };
                let source_start = source_index * sample_bytes;
                let destination_start = destination_index * sample_bytes;
                output[destination_start..destination_start + sample_bytes]
                    .copy_from_slice(&raw[source_start..source_start + sample_bytes]);
            }
        }
    }
    Ok(output)
}

fn slice_checked(data: &[u8], start: usize, length: usize) -> Result<&[u8], TiffError> {
    let end = start
        .checked_add(length)
        .ok_or(TiffError::InvalidOptions("frame slice overflow"))?;
    data.get(start..end).ok_or(TiffError::InvalidOptions(
        "frame sample slice is out of range",
    ))
}

fn div_ceil_u64(numerator: u64, denominator: u64) -> Result<u64, TiffError> {
    if denominator == 0 {
        return Err(TiffError::InvalidOptions("divisor must be nonzero"));
    }
    let adjusted = numerator
        .checked_add(denominator - 1)
        .ok_or(TiffError::InvalidOptions("dimension overflow"))?;
    Ok(adjusted / denominator)
}

fn prepare_page(frame: &Frame, options: &TiffEncodeOptions) -> Result<PreparedPage, TiffError> {
    let limits = MemoryLimits::default();
    frame.validate(&limits)?;
    let compression = options.compression;
    let jpeg = matches!(
        compression,
        TiffCompression::Jpeg | TiffCompression::OldJpeg
    );
    if jpeg {
        if frame.sample_type != SampleType::U8
            || !matches!(frame.channels, Channels::Gray | Channels::Rgb)
        {
            return Err(TiffError::Unsupported(
                "JPEG TIFF data requires 8-bit grayscale or RGB samples",
            ));
        }
        if options.planar == PlanarConfig::Planar {
            return Err(TiffError::Unsupported("planar JPEG TIFF data"));
        }
        if options.predictor == Predictor::Horizontal {
            return Err(TiffError::Unsupported("predictor with JPEG compression"));
        }
    }
    let ccitt = matches!(
        compression,
        TiffCompression::Ccitt1D | TiffCompression::CcittGroup3 | TiffCompression::CcittGroup4
    );
    if options.predictor == Predictor::Horizontal && ccitt {
        return Err(TiffError::Unsupported("predictor with CCITT compression"));
    }
    let (tiled, tile_width, tile_length, rows_per_strip) =
        if compression == TiffCompression::OldJpeg {
            (false, 0u32, 0u32, frame.height)
        } else {
            match options.layout {
                TiffLayout::Strips { rows_per_strip } => {
                    if rows_per_strip == 0 {
                        return Err(TiffError::InvalidOptions("rows per strip must be nonzero"));
                    }
                    (false, 0u32, 0u32, rows_per_strip)
                }
                TiffLayout::Tiles { width, height } => {
                    if width == 0 || height == 0 {
                        return Err(TiffError::InvalidOptions("tile dimensions must be nonzero"));
                    }
                    if width > MAX_DIMENSION {
                        return Err(TiffError::LimitExceeded {
                            what: "tile width",
                            value: width as usize,
                            limit: MAX_DIMENSION as usize,
                        });
                    }
                    if height > MAX_DIMENSION {
                        return Err(TiffError::LimitExceeded {
                            what: "tile height",
                            value: height as usize,
                            limit: MAX_DIMENSION as usize,
                        });
                    }
                    (true, width, height, 0u32)
                }
            }
        };
    let samples_per_pixel = u16::try_from(frame.channels.count())
        .map_err(|_| TiffError::InvalidOptions("invalid channel count"))?;
    let sample_bytes = frame.sample_type.bytes();
    let (bits, format) = if ccitt {
        if frame.channels != Channels::Gray || frame.sample_type != SampleType::U8 {
            return Err(TiffError::Unsupported(
                "CCITT compression requires an 8-bit grayscale frame",
            ));
        }
        (1u16, 1u16)
    } else {
        match frame.sample_type {
            SampleType::U8 => (8u16, 1u16),
            SampleType::I8 => (8u16, 2u16),
            SampleType::U16 => (16u16, 1u16),
            SampleType::I16 => (16u16, 2u16),
            SampleType::U32 => (32u16, 1u16),
            SampleType::I32 => (32u16, 2u16),
            SampleType::F32 => (32u16, 3u16),
            SampleType::F64 => (64u16, 3u16),
        }
    };
    let photometric = if ccitt {
        0u16
    } else if jpeg && frame.channels == Channels::Rgb {
        6u16
    } else if frame.channels == Channels::Gray {
        1u16
    } else {
        2u16
    };
    let planar = options.planar;
    let target_layout = if planar == PlanarConfig::Chunky {
        PixelLayout::Interleaved
    } else {
        PixelLayout::Planar
    };
    let width = frame.width as usize;
    let height = frame.height as usize;
    let spp_usize = usize::from(samples_per_pixel);
    let frame_raw = samples_to_canonical_le(frame);
    let expected_raw = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(spp_usize))
        .and_then(|samples| samples.checked_mul(sample_bytes))
        .ok_or(TiffError::InvalidOptions("frame size overflow"))?;
    if frame_raw.len() != expected_raw {
        return Err(TiffError::InvalidOptions(
            "frame sample length does not match its dimensions",
        ));
    }
    let source_raw = if ccitt || spp_usize == 1 || frame.layout == target_layout {
        frame_raw
    } else {
        convert_layout(
            &frame_raw,
            width,
            height,
            spp_usize,
            frame.layout,
            target_layout,
            sample_bytes,
        )?
    };
    let orientation = if options.include_metadata {
        let orientation = frame.metadata.orientation;
        if !(1..=8).contains(&orientation) {
            return Err(TiffError::InvalidOrientation(orientation));
        }
        orientation
    } else {
        1
    };
    let mut entries = BTreeMap::new();
    entries.insert(
        TAG_IMAGE_WIDTH,
        IfdEntry::long(TAG_IMAGE_WIDTH, frame.width),
    );
    entries.insert(
        TAG_IMAGE_LENGTH,
        IfdEntry::long(TAG_IMAGE_LENGTH, frame.height),
    );
    entries.insert(
        TAG_BITS_PER_SAMPLE,
        IfdEntry::shorts(TAG_BITS_PER_SAMPLE, &vec![bits; spp_usize]),
    );
    entries.insert(
        TAG_COMPRESSION,
        IfdEntry::short(
            TAG_COMPRESSION,
            u16::try_from(compression.code())
                .map_err(|_| TiffError::InvalidOptions("compression code too large"))?,
        ),
    );
    entries.insert(
        TAG_PHOTOMETRIC,
        IfdEntry::short(TAG_PHOTOMETRIC, photometric),
    );
    entries.insert(
        TAG_ORIENTATION,
        IfdEntry::short(TAG_ORIENTATION, orientation),
    );
    entries.insert(
        TAG_SAMPLES_PER_PIXEL,
        IfdEntry::short(TAG_SAMPLES_PER_PIXEL, samples_per_pixel),
    );
    entries.insert(
        TAG_PLANAR_CONFIGURATION,
        IfdEntry::short(
            TAG_PLANAR_CONFIGURATION,
            if planar == PlanarConfig::Planar { 2 } else { 1 },
        ),
    );
    entries.insert(
        TAG_PREDICTOR,
        IfdEntry::short(
            TAG_PREDICTOR,
            if options.predictor == Predictor::Horizontal {
                2
            } else {
                1
            },
        ),
    );
    entries.insert(
        TAG_SAMPLE_FORMAT,
        IfdEntry::shorts(TAG_SAMPLE_FORMAT, &vec![format; spp_usize]),
    );
    entries.insert(
        TAG_X_RESOLUTION,
        IfdEntry::rationals(TAG_X_RESOLUTION, &[(72, 1)]),
    );
    entries.insert(
        TAG_Y_RESOLUTION,
        IfdEntry::rationals(TAG_Y_RESOLUTION, &[(72, 1)]),
    );
    entries.insert(TAG_RESOLUTION_UNIT, IfdEntry::short(TAG_RESOLUTION_UNIT, 2));
    if frame.channels == Channels::Rgba && !ccitt {
        entries.insert(TAG_EXTRA_SAMPLES, IfdEntry::shorts(TAG_EXTRA_SAMPLES, &[2]));
    }
    if tiled {
        entries.insert(TAG_TILE_WIDTH, IfdEntry::long(TAG_TILE_WIDTH, tile_width));
        entries.insert(
            TAG_TILE_LENGTH,
            IfdEntry::long(TAG_TILE_LENGTH, tile_length),
        );
    } else {
        entries.insert(
            TAG_ROWS_PER_STRIP,
            IfdEntry::long(TAG_ROWS_PER_STRIP, rows_per_strip),
        );
    }
    if compression == TiffCompression::CcittGroup3 {
        entries.insert(TAG_T4_OPTIONS, IfdEntry::short(TAG_T4_OPTIONS, 0));
    }
    if compression == TiffCompression::CcittGroup4 {
        entries.insert(TAG_T6_OPTIONS, IfdEntry::short(TAG_T6_OPTIONS, 0));
    }
    let mut exif_entries = None;
    if options.include_metadata {
        if let Some(icc) = &frame.metadata.icc_profile {
            entries.insert(
                TAG_ICC_PROFILE,
                IfdEntry::bytes(TAG_ICC_PROFILE, TYPE_UNDEFINED, icc),
            );
        }
        if let Some(xmp) = &frame.metadata.xmp {
            entries.insert(TAG_XMP, IfdEntry::bytes(TAG_XMP, TYPE_BYTE, xmp));
        }
        if let Some(exif) = &frame.metadata.exif {
            exif_entries = Some(metadata_exif_entries(exif, &limits)?);
        }
        for (key, value) in &frame.metadata.extra {
            if let Some((tag, field_type, count)) = parse_extra_key(key)? {
                if is_reserved_tag(tag) || entries.contains_key(&tag) {
                    continue;
                }
                let entry = IfdEntry::new(tag, field_type, count, value.clone())
                    .map_err(|_| TiffError::InvalidMetadata)?;
                entries.insert(tag, entry);
            }
        }
    }
    let plane_count = if planar == PlanarConfig::Planar {
        spp_usize
    } else {
        1
    };
    let mut blocks = Vec::new();
    let offsets_tag;
    let byte_counts_tag;
    if tiled {
        offsets_tag = TAG_TILE_OFFSETS;
        byte_counts_tag = TAG_TILE_BYTE_COUNTS;
        let tile_width_usize = tile_width as usize;
        let tile_height_usize = tile_length as usize;
        let column_tiles = div_ceil_u64(u64::from(frame.width), u64::from(tile_width))?;
        let row_tiles = div_ceil_u64(u64::from(frame.height), u64::from(tile_length))?;
        let across = usize::try_from(column_tiles)
            .map_err(|_| TiffError::InvalidOptions("tile column count overflow"))?;
        let down = usize::try_from(row_tiles)
            .map_err(|_| TiffError::InvalidOptions("tile row count overflow"))?;
        let per_plane = across
            .checked_mul(down)
            .ok_or(TiffError::InvalidOptions("tile count overflow"))?;
        let total = per_plane
            .checked_mul(plane_count)
            .ok_or(TiffError::InvalidOptions("tile count overflow"))?;
        if total > MAX_CHUNKS {
            return Err(TiffError::LimitExceeded {
                what: "tile count",
                value: total,
                limit: MAX_CHUNKS,
            });
        }
        let samples_per_unit = if planar == PlanarConfig::Planar {
            1
        } else {
            spp_usize
        };
        let unit_bytes = tile_width_usize
            .checked_mul(tile_height_usize)
            .and_then(|pixels| pixels.checked_mul(samples_per_unit))
            .and_then(|samples| samples.checked_mul(sample_bytes))
            .ok_or(TiffError::InvalidOptions("tile buffer overflow"))?;
        let allocation_bytes = if ccitt {
            tile_width_usize
                .checked_mul(tile_height_usize)
                .ok_or(TiffError::InvalidOptions("tile buffer overflow"))?
        } else {
            unit_bytes
        };
        if allocation_bytes > limits.max_image_bytes {
            return Err(TiffError::LimitExceeded {
                what: "tile buffer",
                value: allocation_bytes,
                limit: limits.max_image_bytes,
            });
        }
        blocks.reserve(total.min(4096));
        for index in 0..total {
            let (plane, local) = if planar == PlanarConfig::Planar {
                (index / per_plane, index % per_plane)
            } else {
                (0, index)
            };
            let tx = local % across;
            let ty = local / across;
            let x0 = tx
                .checked_mul(tile_width_usize)
                .ok_or(TiffError::InvalidOptions("tile origin overflow"))?;
            let y0 = ty
                .checked_mul(tile_height_usize)
                .ok_or(TiffError::InvalidOptions("tile origin overflow"))?;
            let visible_width = tile_width_usize.min(width - x0);
            let visible_height = tile_height_usize.min(height - y0);
            if ccitt {
                let mut pixels = vec![255u8; allocation_bytes];
                for local_y in 0..visible_height {
                    let source_start = (y0 + local_y) * width + x0;
                    let source = slice_checked(&source_raw, source_start, visible_width)?;
                    let destination_start = local_y * tile_width_usize;
                    let destination = pixels
                        .get_mut(destination_start..destination_start + visible_width)
                        .ok_or(TiffError::InvalidOptions("tile destination out of range"))?;
                    destination.copy_from_slice(source);
                }
                blocks.push(encode_fax_image(
                    compression,
                    &pixels,
                    tile_width,
                    tile_length,
                )?);
            } else {
                let mut tile = vec![0u8; unit_bytes];
                if planar == PlanarConfig::Planar {
                    for local_y in 0..visible_height {
                        let source_start =
                            ((plane * height + y0 + local_y) * width + x0) * sample_bytes;
                        let source =
                            slice_checked(&source_raw, source_start, visible_width * sample_bytes)?;
                        let destination_start = local_y * tile_width_usize * sample_bytes;
                        let destination = tile
                            .get_mut(
                                destination_start..destination_start + visible_width * sample_bytes,
                            )
                            .ok_or(TiffError::InvalidOptions("tile destination out of range"))?;
                        destination.copy_from_slice(source);
                    }
                } else {
                    for local_y in 0..visible_height {
                        let source_start = ((y0 + local_y) * width + x0) * spp_usize * sample_bytes;
                        let source = slice_checked(
                            &source_raw,
                            source_start,
                            visible_width * spp_usize * sample_bytes,
                        )?;
                        let destination_start =
                            local_y * tile_width_usize * spp_usize * sample_bytes;
                        let destination = tile
                            .get_mut(
                                destination_start
                                    ..destination_start + visible_width * spp_usize * sample_bytes,
                            )
                            .ok_or(TiffError::InvalidOptions("tile destination out of range"))?;
                        destination.copy_from_slice(source);
                    }
                }
                if jpeg {
                    blocks.push(encode_jpeg_tiff(
                        &tile,
                        tile_width,
                        tile_length,
                        frame.channels,
                    )?);
                } else {
                    swap_endian_samples(&mut tile, sample_bytes, options.byte_order)?;
                    if options.predictor == Predictor::Horizontal {
                        let row_samples = if planar == PlanarConfig::Planar {
                            tile_width_usize
                        } else {
                            tile_width_usize * spp_usize
                        };
                        let stride = if planar == PlanarConfig::Planar {
                            1
                        } else {
                            spp_usize
                        };
                        apply_horizontal_predictor(
                            &mut tile,
                            tile_height_usize,
                            row_samples,
                            stride,
                            sample_bytes,
                            options.byte_order,
                        )?;
                    }
                    blocks.push(compress_bytes(compression, &tile)?);
                }
            }
        }
    } else {
        offsets_tag = TAG_STRIP_OFFSETS;
        byte_counts_tag = TAG_STRIP_BYTE_COUNTS;
        let rows_per_strip_usize = usize::try_from(rows_per_strip)
            .map_err(|_| TiffError::InvalidOptions("rows per strip overflow"))?;
        let strips_per_plane_u64 = div_ceil_u64(frame.height.into(), rows_per_strip.into())?;
        let strips_per_plane = usize::try_from(strips_per_plane_u64)
            .map_err(|_| TiffError::InvalidOptions("strip count overflow"))?;
        let total = strips_per_plane
            .checked_mul(plane_count)
            .ok_or(TiffError::InvalidOptions("strip count overflow"))?;
        if total > MAX_CHUNKS {
            return Err(TiffError::LimitExceeded {
                what: "strip count",
                value: total,
                limit: MAX_CHUNKS,
            });
        }
        let row_bytes = if planar == PlanarConfig::Planar {
            width
                .checked_mul(sample_bytes)
                .ok_or(TiffError::InvalidOptions("row size overflow"))?
        } else {
            width
                .checked_mul(spp_usize)
                .and_then(|samples| samples.checked_mul(sample_bytes))
                .ok_or(TiffError::InvalidOptions("row size overflow"))?
        };
        let max_strip_rows = rows_per_strip_usize.min(height);
        let max_strip_bytes = max_strip_rows
            .checked_mul(row_bytes)
            .ok_or(TiffError::InvalidOptions("strip buffer overflow"))?;
        if max_strip_bytes > limits.max_image_bytes {
            return Err(TiffError::LimitExceeded {
                what: "strip buffer",
                value: max_strip_bytes,
                limit: limits.max_image_bytes,
            });
        }
        blocks.reserve(total.min(4096));
        for index in 0..total {
            let (plane, strip_in_plane) = if planar == PlanarConfig::Planar {
                (index / strips_per_plane, index % strips_per_plane)
            } else {
                (0, index)
            };
            let y0 = strip_in_plane
                .checked_mul(rows_per_strip_usize)
                .ok_or(TiffError::InvalidOptions("strip origin overflow"))?;
            let rows = rows_per_strip_usize.min(height - y0);
            if ccitt {
                let source_start = y0 * width;
                let source = slice_checked(&source_raw, source_start, rows * width)?;
                blocks.push(encode_fax_image(
                    compression,
                    source,
                    frame.width,
                    u32::try_from(rows)
                        .map_err(|_| TiffError::InvalidOptions("strip row count overflow"))?,
                )?);
            } else {
                let data_start = if planar == PlanarConfig::Planar {
                    ((plane * height + y0) * width)
                        .checked_mul(sample_bytes)
                        .ok_or(TiffError::InvalidOptions("strip offset overflow"))?
                } else {
                    (y0 * width * spp_usize)
                        .checked_mul(sample_bytes)
                        .ok_or(TiffError::InvalidOptions("strip offset overflow"))?
                };
                let length = rows
                    .checked_mul(row_bytes)
                    .ok_or(TiffError::InvalidOptions("strip size overflow"))?;
                let mut buffer = slice_checked(&source_raw, data_start, length)?.to_vec();
                if jpeg {
                    blocks.push(encode_jpeg_tiff(
                        &buffer,
                        frame.width,
                        u32::try_from(rows)
                            .map_err(|_| TiffError::InvalidOptions("strip row count overflow"))?,
                        frame.channels,
                    )?);
                } else {
                    swap_endian_samples(&mut buffer, sample_bytes, options.byte_order)?;
                    if options.predictor == Predictor::Horizontal {
                        let row_samples = if planar == PlanarConfig::Planar {
                            width
                        } else {
                            width * spp_usize
                        };
                        let stride = if planar == PlanarConfig::Planar {
                            1
                        } else {
                            spp_usize
                        };
                        apply_horizontal_predictor(
                            &mut buffer,
                            rows,
                            row_samples,
                            stride,
                            sample_bytes,
                            options.byte_order,
                        )?;
                    }
                    blocks.push(compress_bytes(compression, &buffer)?);
                }
            }
        }
    }
    Ok(PreparedPage {
        blocks,
        entries,
        offsets_tag,
        byte_counts_tag,
        exif_entries,
        jpeg_interchange: compression == TiffCompression::OldJpeg,
    })
}

/// Encodes a single frame as a TIFF or BigTIFF file.
pub fn encode_tiff(frame: &Frame, options: &TiffEncodeOptions) -> Result<Vec<u8>, TiffError> {
    encode_tiff_pages(std::slice::from_ref(frame), options)
}

/// Encodes frames as a multipage TIFF or BigTIFF file.
pub fn encode_tiff_pages(
    frames: &[Frame],
    options: &TiffEncodeOptions,
) -> Result<Vec<u8>, TiffError> {
    if frames.is_empty() {
        return Err(TiffError::InvalidOptions("at least one frame is required"));
    }
    if frames.len() > MAX_PAGES {
        return Err(TiffError::LimitExceeded {
            what: "page count",
            value: frames.len(),
            limit: MAX_PAGES,
        });
    }
    let mut builder = FileBuilder::new(options.byte_order, options.bigtiff);
    let mut previous_next_pointer: Option<usize> = None;
    for frame in frames {
        let page = prepare_page(frame, options)?;
        let mut offsets = Vec::with_capacity(page.blocks.len());
        let mut byte_counts = Vec::with_capacity(page.blocks.len());
        for block in &page.blocks {
            let offset = builder.append_aligned(block, 8)?;
            offsets.push(offset);
            byte_counts.push(block.len() as u64);
        }
        let exif_offset = if let Some(exif_entries) = &page.exif_entries {
            let base = builder.align(8)?;
            let built =
                serialize_ifd_at(exif_entries, options.byte_order, options.bigtiff, base, 0)?;
            builder.append_raw(&built.bytes)?;
            Some(base)
        } else {
            None
        };
        let entries = page.final_entries(&offsets, &byte_counts, options.bigtiff, exif_offset)?;
        let ifd_base = builder.align(8)?;
        let built = serialize_ifd_at(&entries, options.byte_order, options.bigtiff, ifd_base, 0)?;
        builder.append_raw(&built.bytes)?;
        if let Some(previous) = previous_next_pointer {
            builder.patch_next_ifd(previous, ifd_base)?;
        } else {
            builder.patch_first_ifd(ifd_base)?;
        }
        let next_pointer_position = usize::try_from(ifd_base)
            .map_err(|_| TiffError::InvalidOptions("IFD offset does not fit in memory"))?
            .checked_add(built.next_pointer_offset)
            .ok_or(TiffError::InvalidOptions("IFD pointer overflow"))?;
        previous_next_pointer = Some(next_pointer_position);
    }
    Ok(builder.bytes)
}
