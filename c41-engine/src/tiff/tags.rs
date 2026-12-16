//! TIFF header, field, and IFD parsing and serialization primitives.

use super::{ByteOrder, MAX_IFD_ENTRIES, MAX_PAGES, TiffError};
use crate::frame::MemoryLimits;
use std::collections::{BTreeMap, HashSet};

pub(crate) const TAG_NEW_SUBFILE_TYPE: u16 = 254;
pub(crate) const TAG_IMAGE_WIDTH: u16 = 256;
pub(crate) const TAG_IMAGE_LENGTH: u16 = 257;
pub(crate) const TAG_BITS_PER_SAMPLE: u16 = 258;
pub(crate) const TAG_COMPRESSION: u16 = 259;
pub(crate) const TAG_PHOTOMETRIC: u16 = 262;
pub(crate) const TAG_FILL_ORDER: u16 = 266;
pub(crate) const TAG_STRIP_OFFSETS: u16 = 273;
pub(crate) const TAG_ORIENTATION: u16 = 274;
pub(crate) const TAG_SAMPLES_PER_PIXEL: u16 = 277;
pub(crate) const TAG_ROWS_PER_STRIP: u16 = 278;
pub(crate) const TAG_STRIP_BYTE_COUNTS: u16 = 279;
pub(crate) const TAG_X_RESOLUTION: u16 = 282;
pub(crate) const TAG_Y_RESOLUTION: u16 = 283;
pub(crate) const TAG_PLANAR_CONFIGURATION: u16 = 284;
pub(crate) const TAG_T4_OPTIONS: u16 = 292;
pub(crate) const TAG_T6_OPTIONS: u16 = 293;
pub(crate) const TAG_RESOLUTION_UNIT: u16 = 296;
pub(crate) const TAG_PREDICTOR: u16 = 317;
pub(crate) const TAG_TILE_WIDTH: u16 = 322;
pub(crate) const TAG_TILE_LENGTH: u16 = 323;
pub(crate) const TAG_TILE_OFFSETS: u16 = 324;
pub(crate) const TAG_TILE_BYTE_COUNTS: u16 = 325;
pub(crate) const TAG_EXTRA_SAMPLES: u16 = 338;
pub(crate) const TAG_SAMPLE_FORMAT: u16 = 339;
pub(crate) const TAG_JPEG_TABLES: u16 = 347;
pub(crate) const TAG_JPEG_INTERCHANGE_FORMAT: u16 = 513;
pub(crate) const TAG_JPEG_INTERCHANGE_FORMAT_LENGTH: u16 = 514;
pub(crate) const TAG_XMP: u16 = 700;
pub(crate) const TAG_EXIF_IFD: u16 = 34665;
pub(crate) const TAG_ICC_PROFILE: u16 = 34675;

pub(crate) const TYPE_BYTE: u16 = 1;
pub(crate) const TYPE_ASCII: u16 = 2;
pub(crate) const TYPE_SHORT: u16 = 3;
pub(crate) const TYPE_LONG: u16 = 4;
pub(crate) const TYPE_RATIONAL: u16 = 5;
pub(crate) const TYPE_SBYTE: u16 = 6;
pub(crate) const TYPE_UNDEFINED: u16 = 7;
pub(crate) const TYPE_SSHORT: u16 = 8;
pub(crate) const TYPE_SLONG: u16 = 9;
pub(crate) const TYPE_SRATIONAL: u16 = 10;
pub(crate) const TYPE_FLOAT: u16 = 11;
pub(crate) const TYPE_DOUBLE: u16 = 12;
pub(crate) const TYPE_IFD: u16 = 13;
pub(crate) const TYPE_LONG8: u16 = 16;
pub(crate) const TYPE_SLONG8: u16 = 17;
pub(crate) const TYPE_IFD8: u16 = 18;

pub(crate) fn type_size(field_type: u16) -> Result<usize, TiffError> {
    match field_type {
        TYPE_BYTE | TYPE_ASCII | TYPE_SBYTE | TYPE_UNDEFINED => Ok(1),
        TYPE_SHORT | TYPE_SSHORT => Ok(2),
        TYPE_LONG | TYPE_SLONG | TYPE_FLOAT | TYPE_IFD => Ok(4),
        TYPE_RATIONAL | TYPE_SRATIONAL | TYPE_DOUBLE | TYPE_LONG8 | TYPE_SLONG8 | TYPE_IFD8 => {
            Ok(8)
        }
        other => Err(TiffError::InvalidFieldType(other)),
    }
}

pub(crate) fn is_reserved_tag(tag: u16) -> bool {
    matches!(
        tag,
        TAG_IMAGE_WIDTH
            | TAG_IMAGE_LENGTH
            | TAG_BITS_PER_SAMPLE
            | TAG_COMPRESSION
            | TAG_PHOTOMETRIC
            | TAG_FILL_ORDER
            | TAG_STRIP_OFFSETS
            | TAG_ORIENTATION
            | TAG_SAMPLES_PER_PIXEL
            | TAG_ROWS_PER_STRIP
            | TAG_STRIP_BYTE_COUNTS
            | TAG_X_RESOLUTION
            | TAG_Y_RESOLUTION
            | TAG_PLANAR_CONFIGURATION
            | TAG_T4_OPTIONS
            | TAG_T6_OPTIONS
            | TAG_RESOLUTION_UNIT
            | TAG_PREDICTOR
            | TAG_TILE_WIDTH
            | TAG_TILE_LENGTH
            | TAG_TILE_OFFSETS
            | TAG_TILE_BYTE_COUNTS
            | TAG_EXTRA_SAMPLES
            | TAG_SAMPLE_FORMAT
            | TAG_JPEG_TABLES
            | TAG_XMP
            | TAG_EXIF_IFD
            | TAG_ICC_PROFILE
            | 513
            | 514
    )
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Header {
    pub byte_order: ByteOrder,
    pub bigtiff: bool,
    pub first_ifd: u64,
}

impl Header {
    pub(crate) fn size(self) -> u64 {
        if self.bigtiff { 16 } else { 8 }
    }
}

pub(crate) fn parse_header(bytes: &[u8]) -> Result<Header, TiffError> {
    if bytes.len() < 8 {
        return Err(TiffError::InvalidHeader(
            "file is shorter than a TIFF header",
        ));
    }
    let byte_order = match &bytes[0..2] {
        b"II" => ByteOrder::Little,
        b"MM" => ByteOrder::Big,
        _ => return Err(TiffError::InvalidHeader("unknown byte order marker")),
    };
    let magic = byte_order.read_u16([bytes[2], bytes[3]]);
    match magic {
        42 => {
            let first = byte_order.read_u32([bytes[4], bytes[5], bytes[6], bytes[7]]);
            Ok(Header {
                byte_order,
                bigtiff: false,
                first_ifd: u64::from(first),
            })
        }
        43 => {
            if bytes.len() < 16 {
                return Err(TiffError::UnexpectedEof);
            }
            let offset_size = byte_order.read_u16([bytes[4], bytes[5]]);
            let reserved = byte_order.read_u16([bytes[6], bytes[7]]);
            if offset_size != 8 {
                return Err(TiffError::InvalidHeader("BigTIFF offset size must be 8"));
            }
            if reserved != 0 {
                return Err(TiffError::InvalidHeader(
                    "BigTIFF reserved field must be zero",
                ));
            }
            let first = byte_order.read_u64([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ]);
            Ok(Header {
                byte_order,
                bigtiff: true,
                first_ifd: first,
            })
        }
        _ => Err(TiffError::InvalidHeader("unknown TIFF magic number")),
    }
}

fn read_u16_at(bytes: &[u8], position: usize, order: ByteOrder) -> Result<u16, TiffError> {
    let slice = bytes
        .get(position..position + 2)
        .ok_or(TiffError::UnexpectedEof)?;
    Ok(order.read_u16([slice[0], slice[1]]))
}

fn read_u32_at(bytes: &[u8], position: usize, order: ByteOrder) -> Result<u32, TiffError> {
    let slice = bytes
        .get(position..position + 4)
        .ok_or(TiffError::UnexpectedEof)?;
    Ok(order.read_u32([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64_at(bytes: &[u8], position: usize, order: ByteOrder) -> Result<u64, TiffError> {
    let slice = bytes
        .get(position..position + 8)
        .ok_or(TiffError::UnexpectedEof)?;
    Ok(order.read_u64([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

struct IfdBounds {
    count: u64,
    entries_start: u64,
    next_offset: u64,
}

fn ifd_bounds(
    bytes: &[u8],
    byte_order: ByteOrder,
    bigtiff: bool,
    offset: u64,
    min_offset: u64,
) -> Result<IfdBounds, TiffError> {
    if offset < min_offset || offset >= bytes.len() as u64 {
        return Err(TiffError::InvalidOffset("IFD offset is outside the file"));
    }
    let offset_usize = usize::try_from(offset)
        .map_err(|_| TiffError::InvalidOffset("IFD offset does not fit in memory"))?;
    let count_size: u64 = if bigtiff { 8 } else { 2 };
    let entry_size: u64 = if bigtiff { 20 } else { 12 };
    let next_size: u64 = if bigtiff { 8 } else { 4 };
    let count = if bigtiff {
        read_u64_at(bytes, offset_usize, byte_order)?
    } else {
        u64::from(read_u16_at(bytes, offset_usize, byte_order)?)
    };
    if count > MAX_IFD_ENTRIES as u64 {
        return Err(TiffError::TooManyIfdEntries {
            limit: MAX_IFD_ENTRIES,
        });
    }
    let entries_start = offset
        .checked_add(count_size)
        .ok_or(TiffError::InvalidOffset("IFD entry array overflow"))?;
    let entries_bytes = count
        .checked_mul(entry_size)
        .ok_or(TiffError::InvalidOffset("IFD entry array overflow"))?;
    let entries_end = entries_start
        .checked_add(entries_bytes)
        .ok_or(TiffError::InvalidOffset("IFD entry array overflow"))?;
    let ifd_end = entries_end
        .checked_add(next_size)
        .ok_or(TiffError::InvalidOffset("IFD end overflow"))?;
    if ifd_end > bytes.len() as u64 {
        return Err(TiffError::InvalidOffset(
            "IFD extends past the end of the file",
        ));
    }
    let next_usize = usize::try_from(entries_end)
        .map_err(|_| TiffError::InvalidOffset("IFD offset does not fit in memory"))?;
    let next_offset = if bigtiff {
        read_u64_at(bytes, next_usize, byte_order)?
    } else {
        u64::from(read_u32_at(bytes, next_usize, byte_order)?)
    };
    Ok(IfdBounds {
        count,
        entries_start,
        next_offset,
    })
}

pub(crate) fn collect_ifd_offsets(bytes: &[u8], header: &Header) -> Result<Vec<u64>, TiffError> {
    if header.first_ifd == 0 {
        return Err(TiffError::NoPages);
    }
    let mut offsets = Vec::new();
    let mut visited = HashSet::new();
    let mut current = header.first_ifd;
    while current != 0 {
        if offsets.len() >= MAX_PAGES {
            return Err(TiffError::TooManyPages { limit: MAX_PAGES });
        }
        if !visited.insert(current) {
            return Err(TiffError::IfdLoop);
        }
        let bounds = ifd_bounds(
            bytes,
            header.byte_order,
            header.bigtiff,
            current,
            header.size(),
        )?;
        offsets.push(current);
        current = bounds.next_offset;
    }
    Ok(offsets)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IfdEntry {
    pub tag: u16,
    pub field_type: u16,
    pub count: u64,
    /// Value bytes in canonical little-endian order.
    pub data: Vec<u8>,
}

impl IfdEntry {
    pub(crate) fn new(
        tag: u16,
        field_type: u16,
        count: u64,
        data: Vec<u8>,
    ) -> Result<Self, TiffError> {
        let size = type_size(field_type)?;
        let expected = count
            .checked_mul(size as u64)
            .ok_or(TiffError::InvalidMetadata)?;
        if expected != data.len() as u64 {
            return Err(TiffError::InvalidMetadata);
        }
        Ok(Self {
            tag,
            field_type,
            count,
            data,
        })
    }

    pub(crate) fn short(tag: u16, value: u16) -> Self {
        Self::shorts(tag, &[value])
    }

    pub(crate) fn shorts(tag: u16, values: &[u16]) -> Self {
        let mut data = Vec::with_capacity(values.len() * 2);
        for value in values {
            data.extend_from_slice(&value.to_le_bytes());
        }
        Self {
            tag,
            field_type: TYPE_SHORT,
            count: values.len() as u64,
            data,
        }
    }

    pub(crate) fn long(tag: u16, value: u32) -> Self {
        Self::longs(tag, &[value])
    }

    pub(crate) fn longs(tag: u16, values: &[u32]) -> Self {
        let mut data = Vec::with_capacity(values.len() * 4);
        for value in values {
            data.extend_from_slice(&value.to_le_bytes());
        }
        Self {
            tag,
            field_type: TYPE_LONG,
            count: values.len() as u64,
            data,
        }
    }

    pub(crate) fn long8s(tag: u16, values: &[u64]) -> Self {
        let mut data = Vec::with_capacity(values.len() * 8);
        for value in values {
            data.extend_from_slice(&value.to_le_bytes());
        }
        Self {
            tag,
            field_type: TYPE_LONG8,
            count: values.len() as u64,
            data,
        }
    }

    pub(crate) fn rationals(tag: u16, values: &[(u32, u32)]) -> Self {
        let mut data = Vec::with_capacity(values.len() * 8);
        for (numerator, denominator) in values {
            data.extend_from_slice(&numerator.to_le_bytes());
            data.extend_from_slice(&denominator.to_le_bytes());
        }
        Self {
            tag,
            field_type: TYPE_RATIONAL,
            count: values.len() as u64,
            data,
        }
    }

    pub(crate) fn bytes(tag: u16, field_type: u16, bytes: &[u8]) -> Self {
        Self {
            tag,
            field_type,
            count: bytes.len() as u64,
            data: bytes.to_vec(),
        }
    }
}

fn convert_field_bytes(field_type: u16, from: ByteOrder, to: ByteOrder, bytes: &[u8]) -> Vec<u8> {
    if from == to {
        return bytes.to_vec();
    }
    let component = match field_type {
        TYPE_SHORT | TYPE_SSHORT => 2,
        TYPE_LONG | TYPE_SLONG | TYPE_FLOAT | TYPE_IFD | TYPE_RATIONAL | TYPE_SRATIONAL => 4,
        TYPE_DOUBLE | TYPE_LONG8 | TYPE_SLONG8 | TYPE_IFD8 => 8,
        _ => 1,
    };
    let mut out = bytes.to_vec();
    if component > 1 {
        for chunk in out.chunks_exact_mut(component) {
            chunk.reverse();
        }
    }
    out
}

pub(crate) fn canonical_to_target(field_type: u16, target: ByteOrder, bytes: &[u8]) -> Vec<u8> {
    convert_field_bytes(field_type, ByteOrder::Little, target, bytes)
}

fn canonicalize_to_le(field_type: u16, source: ByteOrder, bytes: &[u8]) -> Vec<u8> {
    convert_field_bytes(field_type, source, ByteOrder::Little, bytes)
}

pub(crate) fn parse_ifd_at(
    bytes: &[u8],
    byte_order: ByteOrder,
    bigtiff: bool,
    offset: u64,
    min_offset: u64,
    limits: &MemoryLimits,
) -> Result<BTreeMap<u16, IfdEntry>, TiffError> {
    let bounds = ifd_bounds(bytes, byte_order, bigtiff, offset, min_offset)?;
    let count_usize = usize::try_from(bounds.count)
        .map_err(|_| TiffError::InvalidOffset("IFD entry count does not fit in memory"))?;
    let entries_start = usize::try_from(bounds.entries_start)
        .map_err(|_| TiffError::InvalidOffset("IFD entries offset does not fit in memory"))?;
    let entry_size: usize = if bigtiff { 20 } else { 12 };
    let entry_count_size: usize = if bigtiff { 8 } else { 4 };
    let inline_size: usize = if bigtiff { 8 } else { 4 };
    let mut entries = BTreeMap::new();
    let mut metadata_bytes: usize = 0;
    let metadata_limit = limits.max_image_bytes.max(1 << 20);
    for index in 0..count_usize {
        let entry_pos = entries_start
            .checked_add(index * entry_size)
            .ok_or(TiffError::InvalidOffset("IFD entry offset overflow"))?;
        let tag = read_u16_at(bytes, entry_pos, byte_order)?;
        let field_type = read_u16_at(bytes, entry_pos + 2, byte_order)?;
        let count = if bigtiff {
            read_u64_at(bytes, entry_pos + 4, byte_order)?
        } else {
            u64::from(read_u32_at(bytes, entry_pos + 4, byte_order)?)
        };
        let size = type_size(field_type)?;
        let byte_len_u64 = count
            .checked_mul(size as u64)
            .ok_or(TiffError::InvalidOffset("tag value size overflow"))?;
        if byte_len_u64 > metadata_limit as u64 {
            return Err(TiffError::LimitExceeded {
                what: "tag data",
                value: usize::try_from(byte_len_u64).unwrap_or(usize::MAX),
                limit: metadata_limit,
            });
        }
        let byte_len = usize::try_from(byte_len_u64)
            .map_err(|_| TiffError::InvalidOffset("tag value size does not fit in memory"))?;
        metadata_bytes = metadata_bytes
            .checked_add(byte_len)
            .ok_or(TiffError::LimitExceeded {
                what: "metadata",
                value: usize::MAX,
                limit: metadata_limit,
            })?;
        if metadata_bytes > metadata_limit {
            return Err(TiffError::LimitExceeded {
                what: "metadata",
                value: metadata_bytes,
                limit: metadata_limit,
            });
        }
        let value_pos = entry_pos + 4 + entry_count_size;
        let raw: &[u8] = if byte_len <= inline_size {
            let field = bytes
                .get(value_pos..value_pos + inline_size)
                .ok_or(TiffError::UnexpectedEof)?;
            field.get(..byte_len).ok_or(TiffError::UnexpectedEof)?
        } else {
            let offset_value = if bigtiff {
                read_u64_at(bytes, value_pos, byte_order)?
            } else {
                u64::from(read_u32_at(bytes, value_pos, byte_order)?)
            };
            if offset_value < min_offset {
                return Err(TiffError::InvalidOffset("tag value offset overlaps header"));
            }
            let end = offset_value
                .checked_add(byte_len_u64)
                .ok_or(TiffError::InvalidOffset("tag value offset overflow"))?;
            if end > bytes.len() as u64 {
                return Err(TiffError::InvalidOffset(
                    "tag value extends past the end of the file",
                ));
            }
            let start = usize::try_from(offset_value)
                .map_err(|_| TiffError::InvalidOffset("tag value offset does not fit in memory"))?;
            let end = usize::try_from(end)
                .map_err(|_| TiffError::InvalidOffset("tag value end does not fit in memory"))?;
            bytes.get(start..end).ok_or(TiffError::UnexpectedEof)?
        };
        let data = canonicalize_to_le(field_type, byte_order, raw);
        entries.insert(
            tag,
            IfdEntry {
                tag,
                field_type,
                count,
                data,
            },
        );
    }
    Ok(entries)
}

pub(crate) fn lookup_u64_scalar(
    entries: &BTreeMap<u16, IfdEntry>,
    tag: u16,
) -> Result<Option<u64>, TiffError> {
    let Some(entry) = entries.get(&tag) else {
        return Ok(None);
    };
    if entry.count != 1 {
        return Err(TiffError::InvalidTag {
            tag,
            reason: "expected a single value",
        });
    }
    let value = match entry.field_type {
        TYPE_BYTE => u64::from(entry.data.first().copied().unwrap_or(0)),
        TYPE_SHORT => {
            if entry.data.len() < 2 {
                return Err(TiffError::InvalidTag {
                    tag,
                    reason: "value is truncated",
                });
            }
            u64::from(u16::from_le_bytes([entry.data[0], entry.data[1]]))
        }
        TYPE_LONG | TYPE_IFD => {
            if entry.data.len() < 4 {
                return Err(TiffError::InvalidTag {
                    tag,
                    reason: "value is truncated",
                });
            }
            u64::from(u32::from_le_bytes([
                entry.data[0],
                entry.data[1],
                entry.data[2],
                entry.data[3],
            ]))
        }
        TYPE_LONG8 | TYPE_IFD8 => {
            if entry.data.len() < 8 {
                return Err(TiffError::InvalidTag {
                    tag,
                    reason: "value is truncated",
                });
            }
            u64::from_le_bytes([
                entry.data[0],
                entry.data[1],
                entry.data[2],
                entry.data[3],
                entry.data[4],
                entry.data[5],
                entry.data[6],
                entry.data[7],
            ])
        }
        _ => {
            return Err(TiffError::InvalidTag {
                tag,
                reason: "expected an unsigned integer",
            });
        }
    };
    Ok(Some(value))
}

pub(crate) fn lookup_u16_scalar(
    entries: &BTreeMap<u16, IfdEntry>,
    tag: u16,
) -> Result<Option<u16>, TiffError> {
    let Some(value) = lookup_u64_scalar(entries, tag)? else {
        return Ok(None);
    };
    u16::try_from(value)
        .map(Some)
        .map_err(|_| TiffError::InvalidTag {
            tag,
            reason: "value is out of range",
        })
}

pub(crate) fn lookup_u32_scalar(
    entries: &BTreeMap<u16, IfdEntry>,
    tag: u16,
) -> Result<Option<u32>, TiffError> {
    let Some(value) = lookup_u64_scalar(entries, tag)? else {
        return Ok(None);
    };
    u32::try_from(value)
        .map(Some)
        .map_err(|_| TiffError::InvalidTag {
            tag,
            reason: "value is out of range",
        })
}

pub(crate) fn lookup_u16_vec(
    entries: &BTreeMap<u16, IfdEntry>,
    tag: u16,
) -> Result<Option<Vec<u16>>, TiffError> {
    let Some(entry) = entries.get(&tag) else {
        return Ok(None);
    };
    match entry.field_type {
        TYPE_SHORT => {
            let (chunks, remainder) = entry.data.as_chunks::<2>();
            if !remainder.is_empty() {
                return Err(TiffError::InvalidTag {
                    tag,
                    reason: "SHORT array is truncated",
                });
            }
            let mut values = Vec::with_capacity(chunks.len());
            for chunk in chunks {
                values.push(u16::from_le_bytes(*chunk));
            }
            Ok(Some(values))
        }
        TYPE_LONG => {
            let (chunks, remainder) = entry.data.as_chunks::<4>();
            if !remainder.is_empty() {
                return Err(TiffError::InvalidTag {
                    tag,
                    reason: "LONG array is truncated",
                });
            }
            let mut values = Vec::with_capacity(chunks.len());
            for chunk in chunks {
                let value = u32::from_le_bytes(*chunk);
                values.push(u16::try_from(value).map_err(|_| TiffError::InvalidTag {
                    tag,
                    reason: "value is out of range",
                })?);
            }
            Ok(Some(values))
        }
        _ => Err(TiffError::InvalidTag {
            tag,
            reason: "expected a SHORT array",
        }),
    }
}

pub(crate) fn lookup_u64_vec(
    entries: &BTreeMap<u16, IfdEntry>,
    tag: u16,
) -> Result<Vec<u64>, TiffError> {
    let Some(entry) = entries.get(&tag) else {
        return Err(TiffError::MissingTag(tag));
    };
    match entry.field_type {
        TYPE_SHORT => {
            let (chunks, remainder) = entry.data.as_chunks::<2>();
            if !remainder.is_empty() {
                return Err(TiffError::InvalidTag {
                    tag,
                    reason: "SHORT array is truncated",
                });
            }
            let mut values = Vec::with_capacity(chunks.len());
            for chunk in chunks {
                values.push(u64::from(u16::from_le_bytes(*chunk)));
            }
            Ok(values)
        }
        TYPE_LONG | TYPE_IFD => {
            let (chunks, remainder) = entry.data.as_chunks::<4>();
            if !remainder.is_empty() {
                return Err(TiffError::InvalidTag {
                    tag,
                    reason: "LONG array is truncated",
                });
            }
            let mut values = Vec::with_capacity(chunks.len());
            for chunk in chunks {
                values.push(u64::from(u32::from_le_bytes(*chunk)));
            }
            Ok(values)
        }
        TYPE_LONG8 | TYPE_IFD8 => {
            let (chunks, remainder) = entry.data.as_chunks::<8>();
            if !remainder.is_empty() {
                return Err(TiffError::InvalidTag {
                    tag,
                    reason: "LONG8 array is truncated",
                });
            }
            let mut values = Vec::with_capacity(chunks.len());
            for chunk in chunks {
                values.push(u64::from_le_bytes(*chunk));
            }
            Ok(values)
        }
        _ => Err(TiffError::InvalidTag {
            tag,
            reason: "expected an integer array",
        }),
    }
}

pub(crate) fn lookup_raw_bytes(
    entries: &BTreeMap<u16, IfdEntry>,
    tag: u16,
) -> Result<Option<&[u8]>, TiffError> {
    let Some(entry) = entries.get(&tag) else {
        return Ok(None);
    };
    match entry.field_type {
        TYPE_BYTE | TYPE_ASCII | TYPE_SBYTE | TYPE_UNDEFINED => Ok(Some(&entry.data)),
        _ => Err(TiffError::InvalidTag {
            tag,
            reason: "expected raw byte data",
        }),
    }
}

pub(crate) struct BuiltIfd {
    pub bytes: Vec<u8>,
    pub next_pointer_offset: usize,
}

fn align_up(value: u64, alignment: u64) -> Result<u64, TiffError> {
    let mask = alignment - 1;
    value
        .checked_add(mask)
        .map(|next| next & !mask)
        .ok_or(TiffError::InvalidOffset("offset alignment overflow"))
}

fn check_offset_fits(offset: u64, bigtiff: bool) -> Result<(), TiffError> {
    if !bigtiff && offset > u64::from(u32::MAX) {
        return Err(TiffError::LimitExceeded {
            what: "TIFF 6.0 file offset",
            value: usize::try_from(offset).unwrap_or(usize::MAX),
            limit: u32::MAX as usize,
        });
    }
    Ok(())
}

struct PreparedEntry {
    tag: u16,
    field_type: u16,
    count: u64,
    data: Vec<u8>,
    offset: Option<u64>,
}

pub(crate) fn serialize_ifd_at(
    entries: &BTreeMap<u16, IfdEntry>,
    byte_order: ByteOrder,
    bigtiff: bool,
    base_offset: u64,
    next_offset: u64,
) -> Result<BuiltIfd, TiffError> {
    if entries.len() > MAX_IFD_ENTRIES {
        return Err(TiffError::TooManyIfdEntries {
            limit: MAX_IFD_ENTRIES,
        });
    }
    if !bigtiff && entries.len() > usize::from(u16::MAX) {
        return Err(TiffError::LimitExceeded {
            what: "IFD entries",
            value: entries.len(),
            limit: usize::from(u16::MAX),
        });
    }
    check_offset_fits(base_offset, bigtiff)?;
    check_offset_fits(next_offset, bigtiff)?;
    let count_size: usize = if bigtiff { 8 } else { 2 };
    let entry_size: usize = if bigtiff { 20 } else { 12 };
    let inline_size: usize = if bigtiff { 8 } else { 4 };
    let next_size: usize = if bigtiff { 8 } else { 4 };
    let entries_size = entries
        .len()
        .checked_mul(entry_size)
        .ok_or(TiffError::LimitExceeded {
            what: "IFD size",
            value: usize::MAX,
            limit: usize::MAX,
        })?;
    let body_size = count_size
        .checked_add(entries_size)
        .and_then(|size| size.checked_add(next_size))
        .ok_or(TiffError::LimitExceeded {
            what: "IFD size",
            value: usize::MAX,
            limit: usize::MAX,
        })?;
    let body_u64 = u64::try_from(body_size).map_err(|_| TiffError::LimitExceeded {
        what: "IFD size",
        value: body_size,
        limit: usize::MAX,
    })?;
    let mut cursor = base_offset
        .checked_add(body_u64)
        .ok_or(TiffError::InvalidOffset("IFD offset overflow"))?;
    let mut prepared = Vec::with_capacity(entries.len());
    for entry in entries.values() {
        let size = type_size(entry.field_type)?;
        let expected = entry
            .count
            .checked_mul(size as u64)
            .ok_or(TiffError::InvalidMetadata)?;
        if expected != entry.data.len() as u64 {
            return Err(TiffError::InvalidMetadata);
        }
        let data = canonical_to_target(entry.field_type, byte_order, &entry.data);
        let offset = if data.len() <= inline_size {
            None
        } else {
            cursor = align_up(cursor, 8)?;
            let offset = cursor;
            cursor = cursor
                .checked_add(data.len() as u64)
                .ok_or(TiffError::InvalidOffset("tag value offset overflow"))?;
            check_offset_fits(offset, bigtiff)?;
            Some(offset)
        };
        prepared.push(PreparedEntry {
            tag: entry.tag,
            field_type: entry.field_type,
            count: entry.count,
            data,
            offset,
        });
    }
    check_offset_fits(cursor, bigtiff)?;
    let total_len =
        usize::try_from(cursor - base_offset).map_err(|_| TiffError::LimitExceeded {
            what: "IFD block size",
            value: usize::MAX,
            limit: usize::MAX,
        })?;
    let mut bytes = vec![0u8; total_len];
    let mut header = Vec::with_capacity(count_size);
    if bigtiff {
        let count = u64::try_from(prepared.len()).map_err(|_| TiffError::InvalidMetadata)?;
        byte_order.write_u64(count, &mut header);
    } else {
        let count = u16::try_from(prepared.len()).map_err(|_| TiffError::InvalidMetadata)?;
        byte_order.write_u16(count, &mut header);
    }
    bytes[..count_size].copy_from_slice(&header);
    for (index, entry) in prepared.iter().enumerate() {
        let entry_start = count_size + index * entry_size;
        let mut field = Vec::with_capacity(entry_size);
        byte_order.write_u16(entry.tag, &mut field);
        byte_order.write_u16(entry.field_type, &mut field);
        if bigtiff {
            byte_order.write_u64(entry.count, &mut field);
        } else {
            let count = u32::try_from(entry.count).map_err(|_| TiffError::LimitExceeded {
                what: "TIFF 6.0 tag count",
                value: usize::try_from(entry.count).unwrap_or(usize::MAX),
                limit: u32::MAX as usize,
            })?;
            byte_order.write_u32(count, &mut field);
        }
        if let Some(offset) = entry.offset {
            if bigtiff {
                byte_order.write_u64(offset, &mut field);
            } else {
                let offset = u32::try_from(offset).map_err(|_| TiffError::LimitExceeded {
                    what: "TIFF 6.0 file offset",
                    value: usize::try_from(offset).unwrap_or(usize::MAX),
                    limit: u32::MAX as usize,
                })?;
                byte_order.write_u32(offset, &mut field);
            }
        } else {
            let mut inline = entry.data.clone();
            inline.resize(inline_size, 0);
            field.extend_from_slice(&inline);
        }
        let end = entry_start + entry_size;
        bytes[entry_start..end].copy_from_slice(&field[..entry_size]);
    }
    let next_pointer_offset = count_size + entries_size;
    let mut next_field = Vec::with_capacity(next_size);
    if bigtiff {
        byte_order.write_u64(next_offset, &mut next_field);
    } else {
        let next = u32::try_from(next_offset).map_err(|_| TiffError::LimitExceeded {
            what: "TIFF 6.0 file offset",
            value: usize::try_from(next_offset).unwrap_or(usize::MAX),
            limit: u32::MAX as usize,
        })?;
        byte_order.write_u32(next, &mut next_field);
    }
    bytes[next_pointer_offset..next_pointer_offset + next_size].copy_from_slice(&next_field);
    for entry in &prepared {
        if let Some(offset) = entry.offset {
            let relative =
                usize::try_from(offset - base_offset).map_err(|_| TiffError::InvalidMetadata)?;
            let end = relative + entry.data.len();
            bytes[relative..end].copy_from_slice(&entry.data);
        }
    }
    Ok(BuiltIfd {
        bytes,
        next_pointer_offset,
    })
}
