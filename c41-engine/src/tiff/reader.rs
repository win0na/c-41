//! TIFF and BigTIFF decoder.

use super::compression::{
    decode_fax_rows, decompress_bytes, swap_endian_samples, undo_horizontal_predictor,
};
use super::tags::{
    Header, IfdEntry, TAG_BITS_PER_SAMPLE, TAG_COMPRESSION, TAG_EXIF_IFD, TAG_EXTRA_SAMPLES,
    TAG_FILL_ORDER, TAG_ICC_PROFILE, TAG_IMAGE_LENGTH, TAG_IMAGE_WIDTH,
    TAG_JPEG_INTERCHANGE_FORMAT, TAG_JPEG_INTERCHANGE_FORMAT_LENGTH, TAG_JPEG_TABLES,
    TAG_NEW_SUBFILE_TYPE, TAG_ORIENTATION, TAG_PHOTOMETRIC, TAG_PLANAR_CONFIGURATION,
    TAG_PREDICTOR, TAG_ROWS_PER_STRIP, TAG_SAMPLE_FORMAT, TAG_SAMPLES_PER_PIXEL,
    TAG_STRIP_BYTE_COUNTS, TAG_STRIP_OFFSETS, TAG_T4_OPTIONS, TAG_T6_OPTIONS, TAG_TILE_BYTE_COUNTS,
    TAG_TILE_LENGTH, TAG_TILE_OFFSETS, TAG_TILE_WIDTH, TAG_XMP, collect_ifd_offsets,
    is_reserved_tag, lookup_raw_bytes, lookup_u16_scalar, lookup_u16_vec, lookup_u32_scalar,
    lookup_u64_scalar, lookup_u64_vec, parse_header, parse_ifd_at, serialize_ifd_at,
};
use super::{
    ByteOrder, DecodedTiff, PlanarConfig, Predictor, TiffCompression, TiffDecodeOptions, TiffError,
    TiffSummary,
};
use crate::frame::{
    Channels, Frame, MAX_DIMENSION, MemoryLimits, Metadata, PixelLayout, SampleType, Samples,
};
use std::collections::BTreeMap;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// Counts the pages in a TIFF or BigTIFF file.
pub fn tiff_page_count(bytes: &[u8]) -> Result<usize, TiffError> {
    let header = parse_header(bytes)?;
    Ok(collect_ifd_offsets(bytes, &header)?.len())
}

struct PageSpec {
    width: u32,
    height: u32,
    channels: Channels,
    sample_type: SampleType,
    sample_bytes: usize,
    planar: PlanarConfig,
    compression: TiffCompression,
    predictor: Predictor,
    fill_order: u16,
    photometric: u16,
    low_bits: Option<u8>,
    bits_per_sample: Vec<u16>,
    sample_format: Vec<u16>,
    orientation: u16,
    samples_per_pixel: u16,
}

struct UnitGeometry {
    plane: usize,
    x0: u32,
    y0: u32,
    unit_width: u32,
    unit_height: u32,
    visible_width: u32,
    visible_height: u32,
}

enum PageLayout {
    Strips {
        rows_per_strip: u64,
        strips_per_plane: u64,
        ranges: Vec<(usize, usize)>,
    },
    Tiles {
        tile_width: u32,
        tile_length: u32,
        across: u64,
        per_plane: u64,
        ranges: Vec<(usize, usize)>,
    },
}

struct MetadataParts {
    icc: Option<Vec<u8>>,
    xmp: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
    extra: BTreeMap<String, Vec<u8>>,
}

impl MetadataParts {
    fn into_metadata(self, orientation: u16) -> Metadata {
        Metadata {
            icc_profile: self.icc,
            exif: self.exif,
            xmp: self.xmp,
            orientation,
            extra: self.extra,
        }
    }
}

fn ceil_div(numerator: u64, denominator: u64) -> Result<u64, TiffError> {
    if denominator == 0 {
        return Err(TiffError::InvalidTag {
            tag: TAG_ROWS_PER_STRIP,
            reason: "divisor must be nonzero",
        });
    }
    let adjusted = numerator
        .checked_add(denominator - 1)
        .ok_or(TiffError::InvalidDimensions(0, 0))?;
    Ok(adjusted / denominator)
}

fn check_dimension(value: u64, what: &'static str) -> Result<u32, TiffError> {
    if value > u64::from(MAX_DIMENSION) {
        return Err(TiffError::LimitExceeded {
            what,
            value: usize::try_from(value).unwrap_or(usize::MAX),
            limit: MAX_DIMENSION as usize,
        });
    }
    u32::try_from(value).map_err(|_| TiffError::LimitExceeded {
        what,
        value: usize::try_from(value).unwrap_or(usize::MAX),
        limit: MAX_DIMENSION as usize,
    })
}

fn validate_extra_samples(
    entries: &BTreeMap<u16, IfdEntry>,
    samples_per_pixel: u16,
) -> Result<(), TiffError> {
    let values = lookup_u16_vec(entries, TAG_EXTRA_SAMPLES)?
        .ok_or(TiffError::MissingTag(TAG_EXTRA_SAMPLES))?;
    let expected = usize::from(samples_per_pixel.saturating_sub(3));
    if values.len() != expected {
        return Err(TiffError::InvalidTag {
            tag: TAG_EXTRA_SAMPLES,
            reason: "ExtraSamples count does not match the alpha channels",
        });
    }
    if values.iter().any(|value| *value > 2) {
        return Err(TiffError::InvalidTag {
            tag: TAG_EXTRA_SAMPLES,
            reason: "extra sample value must be 0, 1, or 2",
        });
    }
    Ok(())
}

fn parse_page_spec(entries: &BTreeMap<u16, IfdEntry>) -> Result<PageSpec, TiffError> {
    let width_raw = lookup_u64_scalar(entries, TAG_IMAGE_WIDTH)?
        .ok_or(TiffError::MissingTag(TAG_IMAGE_WIDTH))?;
    let height_raw = lookup_u64_scalar(entries, TAG_IMAGE_LENGTH)?
        .ok_or(TiffError::MissingTag(TAG_IMAGE_LENGTH))?;
    let width = check_dimension(width_raw, "image width")?;
    let height = check_dimension(height_raw, "image height")?;
    if width == 0 || height == 0 {
        return Err(TiffError::InvalidDimensions(width, height));
    }
    let compression_code = lookup_u64_scalar(entries, TAG_COMPRESSION)?.unwrap_or(1);
    let compression_code =
        u32::try_from(compression_code).map_err(|_| TiffError::UnsupportedCompression(u32::MAX))?;
    let compression = TiffCompression::from_code(compression_code)?;
    let photometric = lookup_u16_scalar(entries, TAG_PHOTOMETRIC)?
        .ok_or(TiffError::MissingTag(TAG_PHOTOMETRIC))?;
    let fill_order = lookup_u16_scalar(entries, TAG_FILL_ORDER)?.unwrap_or(1);
    if fill_order != 1 && fill_order != 2 {
        return Err(TiffError::InvalidTag {
            tag: TAG_FILL_ORDER,
            reason: "FillOrder must be 1 or 2",
        });
    }
    let orientation = lookup_u16_scalar(entries, TAG_ORIENTATION)?.unwrap_or(1);
    if !(1..=8).contains(&orientation) {
        return Err(TiffError::InvalidOrientation(orientation));
    }
    let planar_code = lookup_u16_scalar(entries, TAG_PLANAR_CONFIGURATION)?.unwrap_or(1);
    let planar = match planar_code {
        1 => PlanarConfig::Chunky,
        2 => PlanarConfig::Planar,
        _ => return Err(TiffError::UnsupportedLayout("unknown planar configuration")),
    };
    let predictor_code = lookup_u16_scalar(entries, TAG_PREDICTOR)?.unwrap_or(1);
    let predictor = match predictor_code {
        1 => Predictor::None,
        2 => Predictor::Horizontal,
        _ => return Err(TiffError::UnsupportedPredictor(predictor_code)),
    };
    let t4_options = lookup_u32_scalar(entries, TAG_T4_OPTIONS)?.unwrap_or(0);
    let t6_options = lookup_u32_scalar(entries, TAG_T6_OPTIONS)?.unwrap_or(0);
    if compression == TiffCompression::CcittGroup3 && (t4_options & 0x3) != 0 {
        return Err(TiffError::Unsupported(
            "CCITT Group 3 2D and uncompressed options",
        ));
    }
    if compression == TiffCompression::CcittGroup4 && (t6_options & 0x2) != 0 {
        return Err(TiffError::Unsupported("CCITT Group 4 uncompressed option"));
    }
    let samples_per_pixel = lookup_u16_scalar(entries, TAG_SAMPLES_PER_PIXEL)?.unwrap_or(1);
    if samples_per_pixel == 0 {
        return Err(TiffError::UnsupportedSamplesPerPixel(0));
    }
    let bits_per_sample = lookup_u16_vec(entries, TAG_BITS_PER_SAMPLE)?
        .unwrap_or_else(|| vec![1; usize::from(samples_per_pixel)]);
    if bits_per_sample.len() != usize::from(samples_per_pixel) {
        return Err(TiffError::InvalidTag {
            tag: TAG_BITS_PER_SAMPLE,
            reason: "BitsPerSample count does not match SamplesPerPixel",
        });
    }
    let sample_format = lookup_u16_vec(entries, TAG_SAMPLE_FORMAT)?
        .unwrap_or_else(|| vec![1; usize::from(samples_per_pixel)]);
    if sample_format.len() != usize::from(samples_per_pixel) {
        return Err(TiffError::InvalidTag {
            tag: TAG_SAMPLE_FORMAT,
            reason: "SampleFormat count does not match SamplesPerPixel",
        });
    }
    let bits = bits_per_sample[0];
    if bits_per_sample.iter().any(|value| *value != bits) {
        return Err(TiffError::InvalidTag {
            tag: TAG_BITS_PER_SAMPLE,
            reason: "all samples must share one bit depth",
        });
    }
    let format = sample_format[0];
    if sample_format.iter().any(|value| *value != format) {
        return Err(TiffError::InvalidTag {
            tag: TAG_SAMPLE_FORMAT,
            reason: "all samples must share one sample format",
        });
    }
    let (sample_type, sample_bytes, low_bits) = match (bits, format) {
        (1 | 2 | 4, 1) => (SampleType::U8, 1, Some(bits as u8)),
        (8, 1) => (SampleType::U8, 1, None),
        (8, 2) => (SampleType::I8, 1, None),
        (16, 1) => (SampleType::U16, 2, None),
        (16, 2) => (SampleType::I16, 2, None),
        (32, 1) => (SampleType::U32, 4, None),
        (32, 2) => (SampleType::I32, 4, None),
        (32, 3) => (SampleType::F32, 4, None),
        (64, 3) => (SampleType::F64, 8, None),
        _ => {
            return Err(TiffError::UnsupportedSampleFormat { bits, format });
        }
    };
    let channels = match photometric {
        0 | 1 => {
            if samples_per_pixel != 1 {
                return Err(TiffError::UnsupportedSamplesPerPixel(samples_per_pixel));
            }
            Channels::Gray
        }
        2 => match samples_per_pixel {
            3 => Channels::Rgb,
            4 => {
                if matches!(
                    compression,
                    TiffCompression::Jpeg | TiffCompression::OldJpeg
                ) {
                    return Err(TiffError::UnsupportedSamplesPerPixel(samples_per_pixel));
                }
                validate_extra_samples(entries, samples_per_pixel)?;
                Channels::Rgba
            }
            _ => return Err(TiffError::UnsupportedSamplesPerPixel(samples_per_pixel)),
        },
        3 => return Err(TiffError::UnsupportedPhotometric(3)),
        4 => {
            if samples_per_pixel != 1 {
                return Err(TiffError::UnsupportedSamplesPerPixel(samples_per_pixel));
            }
            Channels::Gray
        }
        5 => return Err(TiffError::UnsupportedPhotometric(5)),
        6 => {
            if matches!(
                compression,
                TiffCompression::Jpeg | TiffCompression::OldJpeg
            ) && samples_per_pixel == 3
            {
                Channels::Rgb
            } else {
                return Err(TiffError::UnsupportedPhotometric(6));
            }
        }
        34892 => {
            // DNG LinearRaw pages carry raw RGB samples directly. Camera Raw
            // requires the full-resolution IFD to set NewSubFileType=0.
            if lookup_u64_scalar(entries, TAG_NEW_SUBFILE_TYPE)? != Some(0) {
                return Err(TiffError::InvalidTag {
                    tag: TAG_NEW_SUBFILE_TYPE,
                    reason: "LinearRaw DNG requires NewSubFileType 0",
                });
            }
            match samples_per_pixel {
                3 => Channels::Rgb,
                _ => return Err(TiffError::UnsupportedSamplesPerPixel(samples_per_pixel)),
            }
        }
        other => return Err(TiffError::UnsupportedPhotometric(other)),
    };
    if low_bits.is_some() && channels != Channels::Gray {
        return Err(TiffError::Unsupported(
            "1/2/4-bit samples require a grayscale image",
        ));
    }
    if matches!(
        compression,
        TiffCompression::Jpeg | TiffCompression::OldJpeg
    ) {
        if bits != 8 || format != 1 {
            return Err(TiffError::Unsupported(
                "JPEG TIFF data must use 8-bit unsigned samples",
            ));
        }
        if planar == PlanarConfig::Planar {
            return Err(TiffError::Unsupported("planar JPEG TIFF data"));
        }
        if predictor != Predictor::None {
            return Err(TiffError::Unsupported("predictor with JPEG compression"));
        }
    }
    if matches!(
        compression,
        TiffCompression::Ccitt1D | TiffCompression::CcittGroup3 | TiffCompression::CcittGroup4
    ) {
        if bits != 1 || format != 1 || samples_per_pixel != 1 || low_bits != Some(1) {
            return Err(TiffError::Unsupported(
                "CCITT compression requires 1-bit grayscale samples",
            ));
        }
        if predictor != Predictor::None {
            return Err(TiffError::Unsupported("predictor with CCITT compression"));
        }
    }
    if predictor == Predictor::Horizontal && low_bits.is_some() {
        return Err(TiffError::Unsupported(
            "horizontal predictor requires at least 8-bit samples",
        ));
    }
    Ok(PageSpec {
        width,
        height,
        channels,
        sample_type,
        sample_bytes,
        planar,
        compression,
        predictor,
        fill_order,
        photometric,
        low_bits,
        bits_per_sample,
        sample_format,
        orientation,
        samples_per_pixel,
    })
}

fn validate_ranges(
    bytes_len: usize,
    header: &Header,
    offsets: &[u64],
    byte_counts: &[u64],
) -> Result<Vec<(usize, usize)>, TiffError> {
    let mut ranges = Vec::with_capacity(offsets.len());
    for (offset, count) in offsets.iter().zip(byte_counts.iter()) {
        let end = offset.checked_add(*count).ok_or(TiffError::InvalidOffset(
            "strip or tile data offset overflow",
        ))?;
        if end > bytes_len as u64 {
            return Err(TiffError::InvalidOffset(
                "strip or tile data extends past the end of the file",
            ));
        }
        if *count > 0 && *offset < header.size() {
            return Err(TiffError::InvalidOffset(
                "strip or tile data overlaps the file header",
            ));
        }
        let start_usize = usize::try_from(*offset)
            .map_err(|_| TiffError::InvalidOffset("strip or tile offset is too large"))?;
        let end_usize = usize::try_from(end)
            .map_err(|_| TiffError::InvalidOffset("strip or tile end is too large"))?;
        ranges.push((start_usize, end_usize));
    }
    Ok(ranges)
}

fn parse_layout(
    bytes_len: usize,
    header: &Header,
    entries: &BTreeMap<u16, IfdEntry>,
    spec: &PageSpec,
) -> Result<(PageLayout, bool), TiffError> {
    if spec.compression == TiffCompression::OldJpeg
        && (entries.contains_key(&TAG_JPEG_INTERCHANGE_FORMAT)
            || entries.contains_key(&TAG_JPEG_INTERCHANGE_FORMAT_LENGTH))
    {
        let offset = lookup_u64_scalar(entries, TAG_JPEG_INTERCHANGE_FORMAT)?
            .ok_or(TiffError::MissingTag(TAG_JPEG_INTERCHANGE_FORMAT))?;
        let length = lookup_u64_scalar(entries, TAG_JPEG_INTERCHANGE_FORMAT_LENGTH)?
            .ok_or(TiffError::MissingTag(TAG_JPEG_INTERCHANGE_FORMAT_LENGTH))?;
        let ranges = validate_ranges(bytes_len, header, &[offset], &[length])?;
        return Ok((
            PageLayout::Strips {
                rows_per_strip: u64::from(spec.height),
                strips_per_plane: 1,
                ranges,
            },
            false,
        ));
    }
    let has_tile_tags = entries.contains_key(&TAG_TILE_WIDTH)
        || entries.contains_key(&TAG_TILE_LENGTH)
        || entries.contains_key(&TAG_TILE_OFFSETS)
        || entries.contains_key(&TAG_TILE_BYTE_COUNTS);
    let has_strip_tags =
        entries.contains_key(&TAG_STRIP_OFFSETS) || entries.contains_key(&TAG_STRIP_BYTE_COUNTS);
    if has_tile_tags {
        if has_strip_tags {
            return Err(TiffError::UnsupportedLayout(
                "both strip and tile tags are present",
            ));
        }
        let tile_width = lookup_u32_scalar(entries, TAG_TILE_WIDTH)?
            .ok_or(TiffError::MissingTag(TAG_TILE_WIDTH))?;
        let tile_length = lookup_u32_scalar(entries, TAG_TILE_LENGTH)?
            .ok_or(TiffError::MissingTag(TAG_TILE_LENGTH))?;
        if tile_width == 0 || tile_length == 0 {
            return Err(TiffError::InvalidTag {
                tag: TAG_TILE_WIDTH,
                reason: "tile dimensions must be nonzero",
            });
        }
        if tile_width > MAX_DIMENSION {
            return Err(TiffError::LimitExceeded {
                what: "tile width",
                value: tile_width as usize,
                limit: MAX_DIMENSION as usize,
            });
        }
        if tile_length > MAX_DIMENSION {
            return Err(TiffError::LimitExceeded {
                what: "tile length",
                value: tile_length as usize,
                limit: MAX_DIMENSION as usize,
            });
        }
        let offsets = lookup_u64_vec(entries, TAG_TILE_OFFSETS)?;
        let byte_counts = lookup_u64_vec(entries, TAG_TILE_BYTE_COUNTS)?;
        let across = ceil_div(u64::from(spec.width), u64::from(tile_width))?;
        let down = ceil_div(u64::from(spec.height), u64::from(tile_length))?;
        let per_plane = across
            .checked_mul(down)
            .ok_or(TiffError::InvalidDimensions(spec.width, spec.height))?;
        let plane_count = if spec.planar == PlanarConfig::Planar {
            u64::from(spec.samples_per_pixel)
        } else {
            1
        };
        let expected_u64 = per_plane
            .checked_mul(plane_count)
            .ok_or(TiffError::InvalidDimensions(spec.width, spec.height))?;
        let expected = usize::try_from(expected_u64).map_err(|_| TiffError::LimitExceeded {
            what: "tile count",
            value: usize::MAX,
            limit: usize::MAX,
        })?;
        if offsets.len() != expected {
            return Err(TiffError::InvalidTileCount {
                expected,
                actual: offsets.len(),
            });
        }
        if byte_counts.len() != expected {
            return Err(TiffError::InvalidTileCount {
                expected,
                actual: byte_counts.len(),
            });
        }
        let ranges = validate_ranges(bytes_len, header, &offsets, &byte_counts)?;
        Ok((
            PageLayout::Tiles {
                tile_width,
                tile_length,
                across,
                per_plane,
                ranges,
            },
            true,
        ))
    } else {
        let offsets = lookup_u64_vec(entries, TAG_STRIP_OFFSETS)?;
        let byte_counts = lookup_u64_vec(entries, TAG_STRIP_BYTE_COUNTS)?;
        let rows_per_strip =
            lookup_u64_scalar(entries, TAG_ROWS_PER_STRIP)?.unwrap_or(u64::from(spec.height));
        if rows_per_strip == 0 {
            return Err(TiffError::InvalidTag {
                tag: TAG_ROWS_PER_STRIP,
                reason: "RowsPerStrip must be nonzero",
            });
        }
        let strips_per_plane = ceil_div(u64::from(spec.height), rows_per_strip)?;
        let plane_count = if spec.planar == PlanarConfig::Planar {
            u64::from(spec.samples_per_pixel)
        } else {
            1
        };
        let expected_u64 = strips_per_plane
            .checked_mul(plane_count)
            .ok_or(TiffError::InvalidDimensions(spec.width, spec.height))?;
        let expected = usize::try_from(expected_u64).map_err(|_| TiffError::LimitExceeded {
            what: "strip count",
            value: usize::MAX,
            limit: usize::MAX,
        })?;
        if offsets.len() != expected {
            return Err(TiffError::InvalidStripCount {
                expected,
                actual: offsets.len(),
            });
        }
        if byte_counts.len() != expected {
            return Err(TiffError::InvalidStripCount {
                expected,
                actual: byte_counts.len(),
            });
        }
        let ranges = validate_ranges(bytes_len, header, &offsets, &byte_counts)?;
        Ok((
            PageLayout::Strips {
                rows_per_strip,
                strips_per_plane,
                ranges,
            },
            false,
        ))
    }
}

fn extract_metadata(
    bytes: &[u8],
    header: &Header,
    entries: &BTreeMap<u16, IfdEntry>,
    limits: &MemoryLimits,
) -> Result<MetadataParts, TiffError> {
    let icc = lookup_raw_bytes(entries, TAG_ICC_PROFILE)?.map(<[u8]>::to_vec);
    let xmp = lookup_raw_bytes(entries, TAG_XMP)?.map(<[u8]>::to_vec);
    let exif = if let Some(offset) = lookup_u64_scalar(entries, TAG_EXIF_IFD)? {
        let min_offset = header.size();
        let exif_entries = match parse_ifd_at(
            bytes,
            header.byte_order,
            header.bigtiff,
            offset,
            min_offset,
            limits,
        ) {
            Ok(found) => found,
            Err(primary) if header.bigtiff => {
                parse_ifd_at(bytes, header.byte_order, false, offset, min_offset, limits)
                    .map_err(|_| primary)?
            }
            Err(error) => return Err(error),
        };
        let mut canonical = BTreeMap::new();
        for (tag, entry) in exif_entries {
            if entry.field_type == 0 || entry.count > u64::from(u32::MAX) {
                return Err(TiffError::InvalidExif);
            }
            if usize::try_from(entry.count).is_err() {
                return Err(TiffError::InvalidExif);
            }
            canonical.insert(tag, entry);
        }
        let built = serialize_ifd_at(&canonical, ByteOrder::Little, false, 0, 0)
            .map_err(|_| TiffError::InvalidExif)?;
        Some(built.bytes)
    } else {
        None
    };
    let mut extra = BTreeMap::new();
    for (&tag, entry) in entries {
        if is_reserved_tag(tag) {
            continue;
        }
        let key = format!("tiff-tag-{}-{}-{}", tag, entry.field_type, entry.count);
        extra.insert(key, entry.data.clone());
    }
    Ok(MetadataParts {
        icc,
        xmp,
        exif,
        extra,
    })
}

struct UnitDecoder<'a> {
    spec: &'a PageSpec,
    header: Header,
    jpeg_tables: Option<&'a [u8]>,
    limits: MemoryLimits,
}

impl UnitDecoder<'_> {
    fn decode(
        &self,
        input: &[u8],
        unit: &UnitGeometry,
        output: &mut [u8],
    ) -> Result<(), TiffError> {
        match self.spec.compression {
            TiffCompression::Jpeg | TiffCompression::OldJpeg => {
                self.decode_jpeg_unit(input, unit, output)
            }
            TiffCompression::Ccitt1D
            | TiffCompression::CcittGroup3
            | TiffCompression::CcittGroup4 => self.decode_fax_unit(input, unit, output),
            TiffCompression::None
            | TiffCompression::PackBits
            | TiffCompression::Lzw
            | TiffCompression::Deflate
            | TiffCompression::AdobeDeflate => self.decode_raster_unit(input, unit, output),
        }
    }

    fn check_unit_buffer(&self, bytes: usize) -> Result<(), TiffError> {
        if bytes > self.limits.max_tile_bytes {
            return Err(TiffError::LimitExceeded {
                what: "strip or tile buffer",
                value: bytes,
                limit: self.limits.max_tile_bytes,
            });
        }
        Ok(())
    }

    fn decode_raster_unit(
        &self,
        input: &[u8],
        unit: &UnitGeometry,
        output: &mut [u8],
    ) -> Result<(), TiffError> {
        let spec = self.spec;
        let unit_width = unit.unit_width as usize;
        let unit_height = unit.unit_height as usize;
        let visible_width = unit.visible_width as usize;
        let visible_height = unit.visible_height as usize;
        let image_width = spec.width as usize;
        let image_height = spec.height as usize;
        if let Some(bits) = spec.low_bits {
            let bits_usize = usize::from(bits);
            let row_bytes = unit_width
                .checked_mul(bits_usize)
                .and_then(|value| value.checked_add(7))
                .map(|value| value / 8)
                .ok_or(TiffError::Compression("row size overflow"))?;
            let expected = row_bytes
                .checked_mul(unit_height)
                .ok_or(TiffError::Compression("unit size overflow"))?;
            self.check_unit_buffer(expected)?;
            let data = decompress_bytes(spec.compression, input, expected)?;
            let max_value: u32 = (1u32 << bits) - 1;
            let bit_mask = max_value as u8;
            for local_y in 0..visible_height {
                let row_start = local_y * row_bytes;
                let row = data
                    .get(row_start..row_start + row_bytes)
                    .ok_or(TiffError::Compression("decoded row is truncated"))?;
                let y_global = unit.y0 as usize + local_y;
                for local_x in 0..visible_width {
                    let x_global = unit.x0 as usize + local_x;
                    let bit_index = local_x * bits_usize;
                    let byte_index = bit_index / 8;
                    let bit_offset = bit_index % 8;
                    let byte = *row
                        .get(byte_index)
                        .ok_or(TiffError::Compression("decoded sample is truncated"))?;
                    let value = if spec.fill_order == 2 {
                        (byte >> bit_offset) & bit_mask
                    } else {
                        let shift = 8 - bits_usize - bit_offset;
                        (byte >> shift) & bit_mask
                    };
                    let logical = if spec.photometric == 0 {
                        max_value - u32::from(value)
                    } else {
                        u32::from(value)
                    };
                    let scaled = u8::try_from((logical * 255) / max_value)
                        .map_err(|_| TiffError::Compression("scaled sample overflow"))?;
                    let destination = y_global * image_width + x_global;
                    let slot = output
                        .get_mut(destination)
                        .ok_or(TiffError::Compression("pixel destination out of range"))?;
                    *slot = scaled;
                }
            }
            return Ok(());
        }
        let samples_per_unit = if spec.planar == PlanarConfig::Chunky {
            usize::from(spec.samples_per_pixel)
        } else {
            1
        };
        let row_samples = unit_width
            .checked_mul(samples_per_unit)
            .ok_or(TiffError::Compression("row sample count overflow"))?;
        let row_bytes = row_samples
            .checked_mul(spec.sample_bytes)
            .ok_or(TiffError::Compression("row byte count overflow"))?;
        let expected = row_bytes
            .checked_mul(unit_height)
            .ok_or(TiffError::Compression("unit byte count overflow"))?;
        self.check_unit_buffer(expected)?;
        let mut data = decompress_bytes(spec.compression, input, expected)?;
        if spec.predictor == Predictor::Horizontal {
            let stride = if spec.planar == PlanarConfig::Chunky {
                samples_per_unit
            } else {
                1
            };
            undo_horizontal_predictor(
                &mut data,
                unit_height,
                row_samples,
                stride,
                spec.sample_bytes,
                self.header.byte_order,
            )?;
        }
        swap_endian_samples(&mut data, spec.sample_bytes, self.header.byte_order)?;
        if spec.photometric == 0
            && matches!(
                spec.sample_type,
                SampleType::U8
                    | SampleType::I8
                    | SampleType::U16
                    | SampleType::I16
                    | SampleType::U32
                    | SampleType::I32
            )
        {
            for byte in &mut data {
                *byte = !*byte;
            }
        }
        let plane = unit.plane;
        for local_y in 0..visible_height {
            let row_start = local_y * row_bytes;
            let row = data
                .get(row_start..row_start + row_bytes)
                .ok_or(TiffError::Compression("decoded row is truncated"))?;
            let y_global = unit.y0 as usize + local_y;
            for local_x in 0..visible_width {
                let x_global = unit.x0 as usize + local_x;
                if spec.planar == PlanarConfig::Chunky {
                    let pixel_bytes = samples_per_unit * spec.sample_bytes;
                    let source_start = local_x * pixel_bytes;
                    let source = row
                        .get(source_start..source_start + pixel_bytes)
                        .ok_or(TiffError::Compression("decoded pixel is truncated"))?;
                    let pixel_index = y_global * image_width + x_global;
                    let destination_start = pixel_index * pixel_bytes;
                    let destination = output
                        .get_mut(destination_start..destination_start + pixel_bytes)
                        .ok_or(TiffError::Compression("pixel destination out of range"))?;
                    destination.copy_from_slice(source);
                } else {
                    let source_start = local_x * spec.sample_bytes;
                    let source = row
                        .get(source_start..source_start + spec.sample_bytes)
                        .ok_or(TiffError::Compression("decoded sample is truncated"))?;
                    let pixel_index =
                        plane * image_height * image_width + y_global * image_width + x_global;
                    let destination_start = pixel_index * spec.sample_bytes;
                    let destination = output
                        .get_mut(destination_start..destination_start + spec.sample_bytes)
                        .ok_or(TiffError::Compression("pixel destination out of range"))?;
                    destination.copy_from_slice(source);
                }
            }
        }
        Ok(())
    }

    fn decode_fax_unit(
        &self,
        input: &[u8],
        unit: &UnitGeometry,
        output: &mut [u8],
    ) -> Result<(), TiffError> {
        let width = unit.unit_width;
        let height = unit.unit_height;
        let buffer_bytes = (width as usize)
            .checked_mul(height as usize)
            .ok_or(TiffError::Compression("fax output size overflow"))?;
        self.check_unit_buffer(buffer_bytes)?;
        let fax = decode_fax_rows(
            self.spec.compression,
            input,
            width,
            height,
            self.spec.fill_order,
        )?;
        let unit_width = width as usize;
        let image_width = self.spec.width as usize;
        for local_y in 0..unit.visible_height as usize {
            let y_global = unit.y0 as usize + local_y;
            for local_x in 0..unit.visible_width as usize {
                let x_global = unit.x0 as usize + local_x;
                let source = *fax
                    .get(local_y * unit_width + local_x)
                    .ok_or(TiffError::Compression("fax sample out of range"))?;
                let destination_index = y_global * image_width + x_global;
                let slot = output
                    .get_mut(destination_index)
                    .ok_or(TiffError::Compression("fax destination out of range"))?;
                *slot = source;
            }
        }
        Ok(())
    }

    fn decode_jpeg_unit(
        &self,
        input: &[u8],
        unit: &UnitGeometry,
        output: &mut [u8],
    ) -> Result<(), TiffError> {
        let combined = assemble_jpeg(self.jpeg_tables, input);
        let jpeg_bytes = combined.as_slice();
        let wants_gray = self.spec.channels == Channels::Gray;
        let colorspace = if wants_gray {
            ColorSpace::Luma
        } else {
            ColorSpace::RGB
        };
        let max_width = self.spec.width.max(unit.unit_width) as usize;
        let max_height = self.spec.height.max(unit.unit_height) as usize;
        let options = DecoderOptions::default()
            .jpeg_set_out_colorspace(colorspace)
            .set_max_width(max_width)
            .set_max_height(max_height);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg_bytes), options);
        let pixels = decoder
            .decode()
            .map_err(|_| TiffError::Compression("JPEG decoding failed"))?;
        let info = decoder
            .info()
            .ok_or(TiffError::Compression("JPEG headers are missing"))?;
        let jpeg_width = usize::from(info.width);
        let jpeg_height = usize::from(info.height);
        let components = if wants_gray { 1 } else { 3 };
        let expected = jpeg_width
            .checked_mul(jpeg_height)
            .and_then(|value| value.checked_mul(components))
            .ok_or(TiffError::Compression("JPEG size overflow"))?;
        if pixels.len() != expected {
            return Err(TiffError::Compression("JPEG output size mismatch"));
        }
        let visible_width = unit.visible_width as usize;
        let visible_height = unit.visible_height as usize;
        if jpeg_width < visible_width || jpeg_height < visible_height {
            return Err(TiffError::Compression(
                "JPEG dimensions are smaller than the TIFF unit",
            ));
        }
        let image_width = self.spec.width as usize;
        for local_y in 0..visible_height {
            let y_global = unit.y0 as usize + local_y;
            for local_x in 0..visible_width {
                let x_global = unit.x0 as usize + local_x;
                let source_start = (local_y * jpeg_width + local_x) * components;
                let destination_index = (y_global * image_width + x_global) * components;
                let source = pixels
                    .get(source_start..source_start + components)
                    .ok_or(TiffError::Compression("JPEG sample is truncated"))?;
                let destination = output
                    .get_mut(destination_index..destination_index + components)
                    .ok_or(TiffError::Compression("JPEG destination out of range"))?;
                if wants_gray && self.spec.photometric == 0 {
                    destination[0] = !source[0];
                } else {
                    destination.copy_from_slice(source);
                }
            }
        }
        Ok(())
    }
}

fn assemble_jpeg(tables: Option<&[u8]>, input: &[u8]) -> Vec<u8> {
    if input.starts_with(&[0xFF, 0xD8]) {
        return input.to_vec();
    }
    let Some(tables) = tables else {
        return input.to_vec();
    };
    let mut table_end = tables.len();
    if table_end >= 2 && tables[table_end - 2] == 0xFF && tables[table_end - 1] == 0xD9 {
        table_end -= 2;
    }
    let mut combined = Vec::with_capacity(tables.len() + input.len() + 2);
    if !tables.starts_with(&[0xFF, 0xD8]) {
        combined.extend_from_slice(&[0xFF, 0xD8]);
    }
    combined.extend_from_slice(&tables[..table_end]);
    combined.extend_from_slice(input);
    combined
}

fn canonical_le_to_samples(raw: &[u8], sample_type: SampleType) -> Result<Samples, TiffError> {
    fn raw_chunks<const N: usize>(raw: &[u8]) -> Result<&[[u8; N]], TiffError> {
        let (chunks, remainder) = raw.as_chunks::<N>();
        if !remainder.is_empty() {
            return Err(TiffError::InvalidMetadata);
        }
        Ok(chunks)
    }
    fn collect_u16(raw: &[u8]) -> Result<Vec<u16>, TiffError> {
        Ok(raw_chunks::<2>(raw)?
            .iter()
            .map(|chunk| u16::from_le_bytes(*chunk))
            .collect())
    }
    fn collect_i16(raw: &[u8]) -> Result<Vec<i16>, TiffError> {
        Ok(raw_chunks::<2>(raw)?
            .iter()
            .map(|chunk| i16::from_le_bytes(*chunk))
            .collect())
    }
    fn collect_u32(raw: &[u8]) -> Result<Vec<u32>, TiffError> {
        Ok(raw_chunks::<4>(raw)?
            .iter()
            .map(|chunk| u32::from_le_bytes(*chunk))
            .collect())
    }
    fn collect_i32(raw: &[u8]) -> Result<Vec<i32>, TiffError> {
        Ok(raw_chunks::<4>(raw)?
            .iter()
            .map(|chunk| i32::from_le_bytes(*chunk))
            .collect())
    }
    fn collect_f32(raw: &[u8]) -> Result<Vec<f32>, TiffError> {
        Ok(raw_chunks::<4>(raw)?
            .iter()
            .map(|chunk| f32::from_le_bytes(*chunk))
            .collect())
    }
    fn collect_f64(raw: &[u8]) -> Result<Vec<f64>, TiffError> {
        Ok(raw_chunks::<8>(raw)?
            .iter()
            .map(|chunk| f64::from_le_bytes(*chunk))
            .collect())
    }
    match sample_type {
        SampleType::U8 => Ok(Samples::U8(raw.to_vec())),
        SampleType::I8 => Ok(Samples::I8(
            raw.iter().map(|byte| i8::from_le_bytes([*byte])).collect(),
        )),
        SampleType::U16 => Ok(Samples::U16(collect_u16(raw)?)),
        SampleType::I16 => Ok(Samples::I16(collect_i16(raw)?)),
        SampleType::U32 => Ok(Samples::U32(collect_u32(raw)?)),
        SampleType::I32 => Ok(Samples::I32(collect_i32(raw)?)),
        SampleType::F32 => Ok(Samples::F32(collect_f32(raw)?)),
        SampleType::F64 => Ok(Samples::F64(collect_f64(raw)?)),
    }
}

fn orient_canonical(
    raw: &[u8],
    width: u32,
    height: u32,
    channels: usize,
    layout: PixelLayout,
    orientation: u16,
    sample_bytes: usize,
) -> (Vec<u8>, u32, u32) {
    if orientation == 1 {
        return (raw.to_vec(), width, height);
    }
    let width_usize = width as usize;
    let height_usize = height as usize;
    let (out_width, out_height) = if orientation >= 5 {
        (height_usize, width_usize)
    } else {
        (width_usize, height_usize)
    };
    let mut output = vec![0u8; raw.len()];
    for y in 0..height_usize {
        for x in 0..width_usize {
            let (ox, oy) = match orientation {
                1 => (x, y),
                2 => (width_usize - 1 - x, y),
                3 => (width_usize - 1 - x, height_usize - 1 - y),
                4 => (x, height_usize - 1 - y),
                5 => (y, x),
                6 => (height_usize - 1 - y, x),
                7 => (height_usize - 1 - y, width_usize - 1 - x),
                8 => (y, width_usize - 1 - x),
                _ => (x, y),
            };
            for channel in 0..channels {
                let source_index = match layout {
                    PixelLayout::Interleaved => (y * width_usize + x) * channels + channel,
                    PixelLayout::Planar => {
                        channel * height_usize * width_usize + y * width_usize + x
                    }
                };
                let destination_index = match layout {
                    PixelLayout::Interleaved => (oy * out_width + ox) * channels + channel,
                    PixelLayout::Planar => channel * out_height * out_width + oy * out_width + ox,
                };
                let source_start = source_index * sample_bytes;
                let destination_start = destination_index * sample_bytes;
                output[destination_start..destination_start + sample_bytes]
                    .copy_from_slice(&raw[source_start..source_start + sample_bytes]);
            }
        }
    }
    (
        output,
        u32::try_from(out_width).unwrap_or(width),
        u32::try_from(out_height).unwrap_or(height),
    )
}

/// Decodes one page of a TIFF or BigTIFF file.
pub fn decode_tiff(bytes: &[u8], options: &TiffDecodeOptions) -> Result<DecodedTiff, TiffError> {
    let header = parse_header(bytes)?;
    let offsets = collect_ifd_offsets(bytes, &header)?;
    let page_count = offsets.len();
    if options.page >= page_count {
        return Err(TiffError::PageOutOfRange {
            page: options.page,
            page_count,
        });
    }
    let ifd_offset = offsets[options.page];
    let entries = parse_ifd_at(
        bytes,
        header.byte_order,
        header.bigtiff,
        ifd_offset,
        header.size(),
        &options.limits,
    )?;
    let spec = parse_page_spec(&entries)?;
    let layout = if spec.planar == PlanarConfig::Planar {
        PixelLayout::Planar
    } else {
        PixelLayout::Interleaved
    };
    let pixel_count = (spec.width as usize)
        .checked_mul(spec.height as usize)
        .ok_or(TiffError::LimitExceeded {
            what: "pixel count",
            value: usize::MAX,
            limit: options.limits.max_image_bytes,
        })?;
    let sample_count =
        pixel_count
            .checked_mul(spec.channels.count())
            .ok_or(TiffError::LimitExceeded {
                what: "sample count",
                value: usize::MAX,
                limit: options.limits.max_image_bytes,
            })?;
    let byte_count =
        sample_count
            .checked_mul(spec.sample_bytes)
            .ok_or(TiffError::LimitExceeded {
                what: "image size",
                value: usize::MAX,
                limit: options.limits.max_image_bytes,
            })?;
    if byte_count > options.limits.max_image_bytes {
        return Err(TiffError::LimitExceeded {
            what: "image size",
            value: byte_count,
            limit: options.limits.max_image_bytes,
        });
    }
    let (page_layout, tiled) = parse_layout(bytes.len(), &header, &entries, &spec)?;
    let metadata_parts = extract_metadata(bytes, &header, &entries, &options.limits)?;
    let jpeg_tables = if matches!(
        spec.compression,
        TiffCompression::Jpeg | TiffCompression::OldJpeg
    ) {
        lookup_raw_bytes(&entries, TAG_JPEG_TABLES)?
    } else {
        None
    };
    let mut output = vec![0u8; byte_count];
    let decoder = UnitDecoder {
        spec: &spec,
        header,
        jpeg_tables,
        limits: options.limits,
    };
    match &page_layout {
        PageLayout::Strips {
            rows_per_strip,
            strips_per_plane,
            ranges,
        } => {
            for (index, (start, end)) in ranges.iter().enumerate() {
                let (plane, strip_in_plane) = if spec.planar == PlanarConfig::Planar {
                    let per_plane = usize::try_from(*strips_per_plane)
                        .map_err(|_| TiffError::InvalidDimensions(spec.width, spec.height))?;
                    (index / per_plane, index % per_plane)
                } else {
                    (0, index)
                };
                let y_start_u64 = u64::try_from(strip_in_plane)
                    .map_err(|_| TiffError::InvalidDimensions(spec.width, spec.height))?
                    .checked_mul(*rows_per_strip)
                    .ok_or(TiffError::InvalidDimensions(spec.width, spec.height))?;
                let y_start = u32::try_from(y_start_u64)
                    .map_err(|_| TiffError::InvalidDimensions(spec.width, spec.height))?;
                let remaining = spec.height - y_start;
                let strip_rows = if *rows_per_strip >= u64::from(remaining) {
                    remaining
                } else {
                    u32::try_from(*rows_per_strip)
                        .map_err(|_| TiffError::InvalidDimensions(spec.width, spec.height))?
                };
                let unit = UnitGeometry {
                    plane,
                    x0: 0,
                    y0: y_start,
                    unit_width: spec.width,
                    unit_height: strip_rows,
                    visible_width: spec.width,
                    visible_height: strip_rows,
                };
                let input = bytes
                    .get(*start..*end)
                    .ok_or(TiffError::InvalidOffset("strip data is out of range"))?;
                decoder.decode(input, &unit, &mut output)?;
            }
        }
        PageLayout::Tiles {
            tile_width,
            tile_length,
            across,
            per_plane,
            ranges,
        } => {
            let across_usize = usize::try_from(*across)
                .map_err(|_| TiffError::InvalidDimensions(spec.width, spec.height))?;
            let per_plane_usize = usize::try_from(*per_plane)
                .map_err(|_| TiffError::InvalidDimensions(spec.width, spec.height))?;
            for (index, (start, end)) in ranges.iter().enumerate() {
                let (plane, local) = if spec.planar == PlanarConfig::Planar {
                    (index / per_plane_usize, index % per_plane_usize)
                } else {
                    (0, index)
                };
                let tx = local % across_usize;
                let ty = local / across_usize;
                let x0 = u32::try_from(
                    u64::try_from(tx)
                        .map_err(|_| TiffError::InvalidDimensions(spec.width, spec.height))?
                        * u64::from(*tile_width),
                )
                .map_err(|_| TiffError::InvalidDimensions(spec.width, spec.height))?;
                let y0 = u32::try_from(
                    u64::try_from(ty)
                        .map_err(|_| TiffError::InvalidDimensions(spec.width, spec.height))?
                        * u64::from(*tile_length),
                )
                .map_err(|_| TiffError::InvalidDimensions(spec.width, spec.height))?;
                let visible_width = (*tile_width).min(spec.width - x0);
                let visible_height = (*tile_length).min(spec.height - y0);
                let unit = UnitGeometry {
                    plane,
                    x0,
                    y0,
                    unit_width: *tile_width,
                    unit_height: *tile_length,
                    visible_width,
                    visible_height,
                };
                let input = bytes
                    .get(*start..*end)
                    .ok_or(TiffError::InvalidOffset("tile data is out of range"))?;
                decoder.decode(input, &unit, &mut output)?;
            }
        }
    }
    let raw_orientation = spec.orientation;
    let (raw, final_width, final_height) = if options.apply_orientation && raw_orientation != 1 {
        orient_canonical(
            &output,
            spec.width,
            spec.height,
            spec.channels.count(),
            if matches!(
                spec.compression,
                TiffCompression::Jpeg | TiffCompression::OldJpeg
            ) {
                PixelLayout::Interleaved
            } else {
                layout
            },
            raw_orientation,
            spec.sample_bytes,
        )
    } else {
        (output, spec.width, spec.height)
    };
    let metadata_orientation = if options.apply_orientation {
        1
    } else {
        raw_orientation
    };
    let metadata = metadata_parts.into_metadata(metadata_orientation);
    let samples = canonical_le_to_samples(&raw, spec.sample_type)?;
    let frame = Frame {
        width: final_width,
        height: final_height,
        channels: spec.channels,
        sample_type: spec.sample_type,
        layout,
        samples,
        metadata,
    };
    frame.validate(&options.limits)?;
    let tags = TiffSummary {
        bigtiff: header.bigtiff,
        width: spec.width,
        height: spec.height,
        samples_per_pixel: spec.samples_per_pixel,
        bits_per_sample: spec.bits_per_sample.clone(),
        sample_format: spec.sample_format.clone(),
        photometric: spec.photometric,
        planar_configuration: spec.planar,
        predictor: spec.predictor,
        orientation: raw_orientation,
        tiled,
        page_count,
    };
    Ok(DecodedTiff {
        frame,
        page: options.page,
        page_count,
        byte_order: header.byte_order,
        compression: spec.compression,
        orientation: raw_orientation,
        tags,
    })
}
