//! ICC v2 and v4 profile parsing, tag decoding, and LUT evaluation.

use std::collections::BTreeMap;

use crate::color::spaces::align4;
use crate::color::transfer::clamp_unit;
use crate::color::{ColorError, TransferCurve};

/// ICC header size in bytes.
pub const ICC_HEADER_SIZE: usize = 128;

const PCS_XYZ_LUT_SCALE: f64 = 65535.0 / 32768.0;
const MAX_CURVE_ENTRIES: usize = 4096;
const MAX_LUT_SAMPLES: usize = 16_777_216;

/// ICC profile data color space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DataSpace {
    /// Three-channel RGB data.
    Rgb,
    /// Single-channel grayscale data.
    Gray,
}

/// ICC profile connection space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pcs {
    /// CIE XYZ relative to D50.
    Xyz,
    /// CIE L*a*b* relative to D50.
    Lab,
}

/// Decoded ICC header fields.
#[derive(Clone, Debug, PartialEq)]
pub struct IccHeader {
    /// Declared profile size from the header.
    pub declared_size: u32,
    /// CMM type signature.
    pub cmm_type: [u8; 4],
    /// Major version, 2 or 4.
    pub version_major: u8,
    /// Minor version.
    pub version_minor: u8,
    /// Bugfix version.
    pub version_bugfix: u8,
    /// Device class signature.
    pub device_class: [u8; 4],
    /// Data color space.
    pub data_space: DataSpace,
    /// Profile connection space.
    pub pcs: Pcs,
    /// Creation date as year, month, day, hour, minute, second.
    pub creation_date: [u16; 6],
    /// Primary platform signature.
    pub platform: [u8; 4],
    /// Profile flags.
    pub flags: u32,
    /// Device manufacturer signature.
    pub manufacturer: u32,
    /// Device model signature.
    pub model: u32,
    /// Device attributes.
    pub attributes: u64,
    /// Header rendering intent.
    pub rendering_intent: u32,
    /// PCS illuminant XYZ.
    pub illuminant: [f64; 3],
    /// Profile creator signature.
    pub creator: [u8; 4],
    /// Profile ID bytes.
    pub profile_id: [u8; 16],
}

/// A parsed ICC profile with bounded tag data.
#[derive(Clone, Debug, PartialEq)]
pub struct IccProfile {
    raw: Vec<u8>,
    pub(crate) header: IccHeader,
    tags: BTreeMap<[u8; 4], TagSpan>,
    name: Option<String>,
    copyright: Option<String>,
    pub(crate) media_white: Option<[f64; 3]>,
    pub(crate) media_black: Option<[f64; 3]>,
    luminance: Option<[f64; 3]>,
    pub(crate) chad: Option<[[f64; 3]; 3]>,
    pub(crate) rgb_matrix: Option<[[f64; 3]; 3]>,
    pub(crate) rgb_trc: Option<[TransferCurve; 3]>,
    pub(crate) gray_trc: Option<TransferCurve>,
    pub(crate) a2b: [Option<Lut>; 4],
    pub(crate) b2a: [Option<Lut>; 4],
    gamt: Option<Lut>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TagSpan {
    offset: usize,
    size: usize,
    #[allow(dead_code)]
    type_signature: [u8; 4],
}

impl IccProfile {
    /// Parses and validates an ICC profile.
    ///
    /// The declared profile size must be at least 128 bytes and no larger than the
    /// input slice. Version major 2 and 4 profiles are accepted. Tag offsets must be
    /// four-byte aligned, lie after the tag table, fit inside the declared profile,
    /// have unique signatures, and must not overlap each other.
    pub fn parse(bytes: &[u8]) -> Result<Self, ColorError> {
        if bytes.len() < ICC_HEADER_SIZE {
            return Err(ColorError::MalformedIcc(
                "profile shorter than 128-byte header",
            ));
        }
        let declared_size = read_u32(bytes, 0)? as usize;
        if declared_size < ICC_HEADER_SIZE || declared_size > bytes.len() {
            return Err(ColorError::MalformedIcc("invalid declared profile size"));
        }
        let data = &bytes[..declared_size];
        if &data[36..40] != b"acsp" {
            return Err(ColorError::MalformedIcc("missing acsp signature"));
        }
        let version_major = data[8];
        let version_minor = data[9] >> 4;
        let version_bugfix = data[9] & 0x0f;
        if version_major != 2 && version_major != 4 {
            return Err(ColorError::UnsupportedIccVersion(version_major));
        }
        let device_class = read_sig(data, 12)?;
        if !matches!(
            &device_class,
            b"mntr" | b"scnr" | b"prtr" | b"spac" | b"abst" | b"link"
        ) {
            return Err(ColorError::MalformedIcc("invalid device class signature"));
        }
        let data_space_sig = read_sig(data, 16)?;
        let data_space = if &data_space_sig == b"RGB " {
            DataSpace::Rgb
        } else if &data_space_sig == b"GRAY" {
            DataSpace::Gray
        } else {
            return Err(ColorError::UnsupportedColorSpace(
                "data color space must be RGB or GRAY",
            ));
        };
        let pcs_sig = read_sig(data, 20)?;
        let pcs = if &pcs_sig == b"XYZ " {
            Pcs::Xyz
        } else if &pcs_sig == b"Lab " {
            Pcs::Lab
        } else {
            return Err(ColorError::UnsupportedPcs("PCS must be XYZ or Lab"));
        };

        let creation_date = [
            read_u16(data, 24)?,
            read_u16(data, 26)?,
            read_u16(data, 28)?,
            read_u16(data, 30)?,
            read_u16(data, 32)?,
            read_u16(data, 34)?,
        ];
        let header = IccHeader {
            declared_size: declared_size as u32,
            cmm_type: read_sig(data, 4)?,
            version_major,
            version_minor,
            version_bugfix,
            device_class,
            data_space,
            pcs,
            creation_date,
            platform: read_sig(data, 40)?,
            flags: read_u32(data, 44)?,
            manufacturer: read_u32(data, 48)?,
            model: read_u32(data, 52)?,
            attributes: read_u64(data, 56)?,
            rendering_intent: read_u32(data, 64)?,
            illuminant: [
                read_s15f16(data, 68)?,
                read_s15f16(data, 72)?,
                read_s15f16(data, 76)?,
            ],
            creator: read_sig(data, 80)?,
            profile_id: {
                let mut id = [0u8; 16];
                id.copy_from_slice(checked_slice(data, 84, 16)?);
                id
            },
        };

        if data.len() < 132 {
            return Err(ColorError::MalformedIcc("missing tag table"));
        }
        let tag_count = read_u32(data, 128)? as usize;
        let table_bytes = tag_count
            .checked_mul(12)
            .ok_or(ColorError::MalformedIcc("tag table size overflow"))?;
        let table_end = 132usize
            .checked_add(table_bytes)
            .ok_or(ColorError::MalformedIcc("tag table size overflow"))?;
        if table_end > data.len() {
            return Err(ColorError::MalformedIcc("tag table out of bounds"));
        }

        let mut tags = BTreeMap::new();
        let mut spans: Vec<(usize, usize)> = Vec::with_capacity(tag_count.min(1024));
        for index in 0..tag_count {
            let entry = 132 + index * 12;
            let signature = read_sig(data, entry)?;
            let offset = read_u32(data, entry + 4)? as usize;
            let size = read_u32(data, entry + 8)? as usize;
            if size < 8 {
                return Err(ColorError::MalformedIcc("tag payload is too small"));
            }
            if !offset.is_multiple_of(4) {
                return Err(ColorError::MalformedIcc("tag offset is not 4-byte aligned"));
            }
            if offset < table_end {
                return Err(ColorError::MalformedIcc("tag payload overlaps tag table"));
            }
            let end = offset
                .checked_add(size)
                .ok_or(ColorError::MalformedIcc("tag payload offset overflow"))?;
            if end > data.len() {
                return Err(ColorError::MalformedIcc("tag payload is out of bounds"));
            }
            if tags.contains_key(&signature) {
                return Err(ColorError::MalformedIcc("duplicate tag signature"));
            }
            let type_signature = read_sig(data, offset)?;
            tags.insert(
                signature,
                TagSpan {
                    offset,
                    size,
                    type_signature,
                },
            );
            spans.push((offset, size));
        }
        spans.sort_unstable_by_key(|span| span.0);
        for pair in spans.windows(2) {
            let first_end = pair[0]
                .0
                .checked_add(pair[0].1)
                .ok_or(ColorError::MalformedIcc("tag payload offset overflow"))?;
            if first_end > pair[1].0 {
                return Err(ColorError::MalformedIcc("overlapping tag payloads"));
            }
        }

        let mut name = None;
        let mut copyright = None;
        let mut media_white = None;
        let mut media_black = None;
        let mut luminance = None;
        let mut chad = None;
        let mut colorants: [Option<[f64; 3]>; 3] = [None, None, None];
        let mut trcs: [Option<TransferCurve>; 3] = [None, None, None];
        let mut gray_trc = None;
        let mut a2b: [Option<Lut>; 4] = [None, None, None, None];
        let mut b2a: [Option<Lut>; 4] = [None, None, None, None];
        let mut gamt = None;

        for (signature, span) in &tags {
            let payload = checked_slice(data, span.offset, span.size)?;
            let signature = *signature;
            if signature == *b"desc" {
                name = parse_description_tag(payload)?;
            } else if signature == *b"cprt" {
                copyright = parse_text_tag(payload)?;
            } else if signature == *b"wtpt" {
                media_white = Some(parse_xyz_tag(payload)?);
            } else if signature == *b"bkpt" {
                media_black = Some(parse_xyz_tag(payload)?);
            } else if signature == *b"lumi" {
                luminance = Some(parse_xyz_tag(payload)?);
            } else if signature == *b"chad" {
                chad = Some(parse_chad_tag(payload)?);
            } else if signature == *b"rXYZ" {
                colorants[0] = Some(parse_xyz_tag(payload)?);
            } else if signature == *b"gXYZ" {
                colorants[1] = Some(parse_xyz_tag(payload)?);
            } else if signature == *b"bXYZ" {
                colorants[2] = Some(parse_xyz_tag(payload)?);
            } else if signature == *b"rTRC" {
                trcs[0] = Some(parse_curve_tag(payload)?);
            } else if signature == *b"gTRC" {
                trcs[1] = Some(parse_curve_tag(payload)?);
            } else if signature == *b"bTRC" {
                trcs[2] = Some(parse_curve_tag(payload)?);
            } else if signature == *b"kTRC" {
                gray_trc = Some(parse_curve_tag(payload)?);
            } else if signature == *b"gamt" {
                gamt = Some(parse_lut(payload)?);
            } else if let Some(index) = lut_tag_index(signature, b"A2B") {
                a2b[index] = Some(parse_lut(payload)?);
            } else if let Some(index) = lut_tag_index(signature, b"B2A") {
                b2a[index] = Some(parse_lut(payload)?);
            }
        }

        let rgb_matrix = match (colorants[0], colorants[1], colorants[2]) {
            (Some(red), Some(green), Some(blue)) => Some([
                [red[0], green[0], blue[0]],
                [red[1], green[1], blue[1]],
                [red[2], green[2], blue[2]],
            ]),
            _ => None,
        };
        let rgb_trc = match (trcs[0].take(), trcs[1].take(), trcs[2].take()) {
            (Some(red), Some(green), Some(blue)) => Some([red, green, blue]),
            _ => None,
        };

        let profile = Self {
            raw: data.to_vec(),
            header,
            tags,
            name,
            copyright,
            media_white,
            media_black,
            luminance,
            chad,
            rgb_matrix,
            rgb_trc,
            gray_trc,
            a2b,
            b2a,
            gamt,
        };
        let _ = profile.gamt.is_some();
        Ok(profile)
    }

    /// Major and minor version numbers.
    pub fn version(&self) -> (u8, u8) {
        (self.header.version_major, self.header.version_minor)
    }

    /// Full decoded header.
    pub fn header(&self) -> &IccHeader {
        &self.header
    }

    /// Profile description name when present.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Profile copyright text when present.
    pub fn copyright(&self) -> Option<&str> {
        self.copyright.as_deref()
    }

    /// Declared profile size in bytes.
    pub fn declared_size(&self) -> usize {
        self.raw.len()
    }

    /// Data color space.
    pub fn data_space(&self) -> DataSpace {
        self.header.data_space
    }

    /// Profile connection space.
    pub fn pcs(&self) -> Pcs {
        self.header.pcs
    }

    /// Device class signature.
    pub fn device_class(&self) -> [u8; 4] {
        self.header.device_class
    }

    /// Header illuminant XYZ.
    pub fn illuminant(&self) -> [f64; 3] {
        self.header.illuminant
    }

    /// Media white point tag value.
    pub fn media_white_point(&self) -> Option<[f64; 3]> {
        self.media_white
    }

    /// Media black point tag value.
    pub fn media_black_point(&self) -> Option<[f64; 3]> {
        self.media_black
    }

    /// Luminance tag value.
    pub fn luminance(&self) -> Option<[f64; 3]> {
        self.luminance
    }

    /// Chromatic adaptation matrix tag value.
    pub fn chromatic_adaptation(&self) -> Option<[[f64; 3]; 3]> {
        self.chad
    }

    /// Number of tags in the profile.
    pub fn tag_count(&self) -> usize {
        self.tags.len()
    }

    /// Tag signatures in sorted order.
    pub fn tag_signatures(&self) -> Vec<[u8; 4]> {
        self.tags.keys().copied().collect()
    }

    /// Returns true when a four-byte tag signature is present.
    pub fn has_tag(&self, signature: impl AsRef<[u8]>) -> bool {
        let bytes = signature.as_ref();
        if bytes.len() != 4 {
            return false;
        }
        let mut signature = [0u8; 4];
        signature.copy_from_slice(bytes);
        self.tags.contains_key(&signature)
    }

    /// Original declared profile bytes.
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    /// Returns whether the profile contains a gamut boundary tag.
    pub fn has_gamut_tag(&self) -> bool {
        self.gamt.is_some()
    }
}

fn lut_tag_index(signature: [u8; 4], prefix: &[u8; 3]) -> Option<usize> {
    if signature[..3] != *prefix {
        return None;
    }
    match signature[3] {
        b'0' => Some(0),
        b'1' => Some(1),
        b'2' => Some(2),
        b'3' => Some(3),
        _ => None,
    }
}

fn read_sig(data: &[u8], offset: usize) -> Result<[u8; 4], ColorError> {
    let bytes = checked_slice(data, offset, 4)?;
    Ok([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn checked_slice(data: &[u8], offset: usize, length: usize) -> Result<&[u8], ColorError> {
    let end = offset
        .checked_add(length)
        .ok_or(ColorError::MalformedIcc("ICC offset overflow"))?;
    data.get(offset..end)
        .ok_or(ColorError::MalformedIcc("ICC data is out of bounds"))
}

fn read_u8(data: &[u8], offset: usize) -> Result<u8, ColorError> {
    data.get(offset)
        .copied()
        .ok_or(ColorError::MalformedIcc("truncated ICC data"))
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, ColorError> {
    let bytes = checked_slice(data, offset, 2)?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, ColorError> {
    let bytes = checked_slice(data, offset, 4)?;
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(data: &[u8], offset: usize) -> Result<u64, ColorError> {
    let bytes = checked_slice(data, offset, 8)?;
    Ok(u64::from_be_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

fn read_s15f16(data: &[u8], offset: usize) -> Result<f64, ColorError> {
    let bytes = checked_slice(data, offset, 4)?;
    let value = i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    Ok(f64::from(value) / 65536.0)
}

fn parse_xyz_tag(payload: &[u8]) -> Result<[f64; 3], ColorError> {
    if payload.len() < 20 || &payload[0..4] != b"XYZ " {
        return Err(ColorError::MalformedIcc("invalid XYZ tag"));
    }
    if !(payload.len() - 8).is_multiple_of(12) {
        return Err(ColorError::MalformedIcc("invalid XYZ tag size"));
    }
    Ok([
        read_s15f16(payload, 8)?,
        read_s15f16(payload, 12)?,
        read_s15f16(payload, 16)?,
    ])
}

fn parse_chad_tag(payload: &[u8]) -> Result<[[f64; 3]; 3], ColorError> {
    if payload.len() < 44 || &payload[0..4] != b"sf32" {
        return Err(ColorError::MalformedIcc("invalid chad tag"));
    }
    let mut matrix = [[0.0f64; 3]; 3];
    for (row_index, row) in matrix.iter_mut().enumerate() {
        for (column_index, value) in row.iter_mut().enumerate() {
            let offset = 8 + (row_index * 3 + column_index) * 4;
            *value = read_s15f16(payload, offset)?;
        }
    }
    Ok(matrix)
}

fn parse_description_tag(payload: &[u8]) -> Result<Option<String>, ColorError> {
    if payload.len() < 8 {
        return Err(ColorError::MalformedIcc("description tag is too short"));
    }
    if &payload[0..4] == b"desc" {
        parse_description_v2(payload)
    } else if &payload[0..4] == b"mluc" {
        parse_mluc(payload)
    } else {
        Err(ColorError::MalformedIcc("invalid description tag type"))
    }
}

fn parse_description_v2(payload: &[u8]) -> Result<Option<String>, ColorError> {
    if payload.len() < 12 {
        return Err(ColorError::MalformedIcc("description tag is too short"));
    }
    let ascii_count = read_u32(payload, 8)? as usize;
    if ascii_count == 0 {
        return Err(ColorError::MalformedIcc("description ASCII count is zero"));
    }
    let ascii = checked_slice(payload, 12, ascii_count)?;
    let end = ascii
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(ascii.len());
    let text = std::str::from_utf8(&ascii[..end])
        .map_err(|_| ColorError::MalformedIcc("description is not valid UTF-8"))?;
    let mut cursor = 12usize
        .checked_add(ascii_count)
        .ok_or(ColorError::MalformedIcc("description offset overflow"))?;
    let _unicode_language = read_u32(payload, cursor)?;
    cursor = cursor
        .checked_add(4)
        .ok_or(ColorError::MalformedIcc("description offset overflow"))?;
    let unicode_count = read_u32(payload, cursor)? as usize;
    cursor = cursor
        .checked_add(4)
        .ok_or(ColorError::MalformedIcc("description offset overflow"))?;
    let unicode_bytes = unicode_count
        .checked_mul(2)
        .ok_or(ColorError::MalformedIcc("description offset overflow"))?;
    let _ = checked_slice(payload, cursor, unicode_bytes)?;
    cursor = cursor
        .checked_add(unicode_bytes)
        .ok_or(ColorError::MalformedIcc("description offset overflow"))?;
    let _script_code = read_u16(payload, cursor)?;
    cursor = cursor
        .checked_add(2)
        .ok_or(ColorError::MalformedIcc("description offset overflow"))?;
    let _script_count = read_u8(payload, cursor)?;
    cursor = cursor
        .checked_add(1)
        .ok_or(ColorError::MalformedIcc("description offset overflow"))?;
    let _ = checked_slice(payload, cursor, 67)?;
    Ok(Some(text.to_string()))
}

fn parse_mluc(payload: &[u8]) -> Result<Option<String>, ColorError> {
    if payload.len() < 16 || &payload[0..4] != b"mluc" {
        return Err(ColorError::MalformedIcc("invalid mluc tag"));
    }
    let record_count = read_u32(payload, 8)? as usize;
    let record_size = read_u32(payload, 12)? as usize;
    if record_size < 12 {
        return Err(ColorError::MalformedIcc("invalid mluc record size"));
    }
    if record_count == 0 {
        return Ok(None);
    }
    let records_bytes = record_count
        .checked_mul(record_size)
        .ok_or(ColorError::MalformedIcc("mluc record table overflow"))?;
    let records_end = 16usize
        .checked_add(records_bytes)
        .ok_or(ColorError::MalformedIcc("mluc record table overflow"))?;
    if records_end > payload.len() {
        return Err(ColorError::MalformedIcc("mluc record table out of bounds"));
    }
    let mut first = None;
    let mut preferred = None;
    for index in 0..record_count {
        let base = 16 + index * record_size;
        let language = read_sig(payload, base)?;
        let length = read_u32(payload, base + 4)? as usize;
        let offset = read_u32(payload, base + 8)? as usize;
        if !length.is_multiple_of(2) {
            return Err(ColorError::MalformedIcc("mluc string length is odd"));
        }
        let bytes = checked_slice(payload, offset, length)?;
        let mut units = Vec::with_capacity(bytes.len() / 2);
        for pair in bytes.as_chunks::<2>().0 {
            units.push(u16::from_be_bytes(*pair));
        }
        let mut text = String::new();
        for decoded in char::decode_utf16(units) {
            let character =
                decoded.map_err(|_| ColorError::MalformedIcc("mluc text is not valid UTF-16"))?;
            text.push(character);
        }
        let text = text.trim_end_matches('\0').to_string();
        if &language[..2] == b"en" && preferred.is_none() {
            preferred = Some(text.clone());
        }
        if first.is_none() {
            first = Some(text);
        }
    }
    Ok(preferred.or(first))
}

fn parse_text_tag(payload: &[u8]) -> Result<Option<String>, ColorError> {
    if payload.len() < 8 {
        return Err(ColorError::MalformedIcc("text tag is too short"));
    }
    if &payload[0..4] == b"text" {
        let bytes = &payload[8..];
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        let text = std::str::from_utf8(&bytes[..end])
            .map_err(|_| ColorError::MalformedIcc("text tag is not valid UTF-8"))?;
        Ok(Some(text.to_string()))
    } else if &payload[0..4] == b"mluc" {
        parse_mluc(payload)
    } else {
        Err(ColorError::MalformedIcc("invalid text tag type"))
    }
}

fn parse_curve_tag(payload: &[u8]) -> Result<TransferCurve, ColorError> {
    let (curve, _) = parse_curve_at(payload, 0)?;
    Ok(curve)
}

fn parse_curve_at(payload: &[u8], offset: usize) -> Result<(TransferCurve, usize), ColorError> {
    let header = checked_slice(payload, offset, 12)?;
    let type_signature = [header[0], header[1], header[2], header[3]];
    if type_signature == *b"curv" {
        let count = read_u32(payload, offset + 8)? as usize;
        if count == 0 {
            return Ok((TransferCurve::Linear, 12));
        }
        if count == 1 {
            let _ = checked_slice(payload, offset, 14)?;
            let gamma = f64::from(read_u16(payload, offset + 12)?) / 256.0;
            if gamma <= 0.0 {
                return Err(ColorError::InvalidCurve("curv gamma must be positive"));
            }
            return Ok((TransferCurve::Gamma(gamma), 14));
        }
        if count > MAX_CURVE_ENTRIES {
            return Err(ColorError::MalformedIcc("curve table is too large"));
        }
        let table_bytes = count
            .checked_mul(2)
            .and_then(|bytes| 12usize.checked_add(bytes))
            .ok_or(ColorError::MalformedIcc("curve table size overflow"))?;
        let _ = checked_slice(payload, offset, table_bytes)?;
        let mut values = Vec::with_capacity(count);
        for index in 0..count {
            let raw = read_u16(payload, offset + 12 + index * 2)?;
            values.push(f64::from(raw) / 65535.0);
        }
        let curve = TransferCurve::table(values)?;
        Ok((curve, table_bytes))
    } else if type_signature == *b"para" {
        let function_type = read_u16(payload, offset + 8)?;
        let parameter_count = match function_type {
            0 => 1usize,
            1 => 3,
            2 => 4,
            3 => 5,
            4 => 7,
            other => return Err(ColorError::UnsupportedCurveType(other)),
        };
        let total = 12usize
            .checked_add(
                parameter_count
                    .checked_mul(4)
                    .ok_or(ColorError::MalformedIcc("curve size overflow"))?,
            )
            .ok_or(ColorError::MalformedIcc("curve size overflow"))?;
        let _ = checked_slice(payload, offset, total)?;
        let mut params = Vec::with_capacity(parameter_count);
        for index in 0..parameter_count {
            params.push(read_s15f16(payload, offset + 12 + index * 4)?);
        }
        let curve = TransferCurve::parametric(function_type as u8, &params)?;
        Ok((curve, total))
    } else {
        Err(ColorError::MalformedIcc("unsupported curve tag type"))
    }
}

pub(crate) fn parse_lut(payload: &[u8]) -> Result<Lut, ColorError> {
    if payload.len() < 12 {
        return Err(ColorError::MalformedIcc("LUT tag is too short"));
    }
    let type_signature = read_sig(payload, 0)?;
    if type_signature == *b"mft1" {
        parse_mft(payload, false)
    } else if type_signature == *b"mft2" {
        parse_mft(payload, true)
    } else if type_signature == *b"mAB " {
        parse_multi(payload, MultiDirection::AToB)
    } else if type_signature == *b"mBA " {
        parse_multi(payload, MultiDirection::BToA)
    } else {
        Err(ColorError::MalformedIcc("unsupported LUT tag type"))
    }
}

fn parse_mft(payload: &[u8], is_16_bit: bool) -> Result<Lut, ColorError> {
    let header_size = if is_16_bit { 52usize } else { 48usize };
    if payload.len() < header_size {
        return Err(ColorError::MalformedIcc("LUT tag is too short"));
    }
    let input_channels = read_u8(payload, 8)? as usize;
    let output_channels = read_u8(payload, 9)? as usize;
    let grid_points = read_u8(payload, 10)? as usize;
    if !(1..=4).contains(&input_channels) || !(1..=4).contains(&output_channels) {
        return Err(ColorError::MalformedIcc("invalid LUT channel count"));
    }
    if grid_points < 2 {
        return Err(ColorError::MalformedIcc("invalid CLUT grid points"));
    }
    let mut matrix = [[0.0f64; 3]; 3];
    for (row_index, row) in matrix.iter_mut().enumerate() {
        for (column_index, value) in row.iter_mut().enumerate() {
            *value = read_s15f16(payload, 12 + (row_index * 3 + column_index) * 4)?;
        }
    }
    let (input_entries, output_entries, data_offset) = if is_16_bit {
        let input_entries = read_u16(payload, 48)? as usize;
        let output_entries = read_u16(payload, 50)? as usize;
        if !(2..=4096).contains(&input_entries) || !(2..=4096).contains(&output_entries) {
            return Err(ColorError::MalformedIcc("invalid LUT table entry count"));
        }
        (input_entries, output_entries, 52usize)
    } else {
        (256usize, 256usize, 48usize)
    };
    let mut total_points = 1usize;
    for _ in 0..input_channels {
        total_points = total_points
            .checked_mul(grid_points)
            .ok_or(ColorError::MalformedIcc("CLUT grid overflow"))?;
    }
    let total_clut_values = total_points
        .checked_mul(output_channels)
        .ok_or(ColorError::MalformedIcc("CLUT size overflow"))?;
    if total_clut_values > MAX_LUT_SAMPLES {
        return Err(ColorError::MalformedIcc("CLUT is too large"));
    }
    let width = if is_16_bit { 2usize } else { 1usize };
    let input_table_entries = input_channels
        .checked_mul(input_entries)
        .ok_or(ColorError::MalformedIcc("LUT table size overflow"))?;
    let output_table_entries = output_channels
        .checked_mul(output_entries)
        .ok_or(ColorError::MalformedIcc("LUT table size overflow"))?;
    let total_entries = input_table_entries
        .checked_add(total_clut_values)
        .and_then(|value| value.checked_add(output_table_entries))
        .ok_or(ColorError::MalformedIcc("LUT table size overflow"))?;
    let total_bytes = total_entries
        .checked_mul(width)
        .ok_or(ColorError::MalformedIcc("LUT table size overflow"))?;
    let _ = checked_slice(payload, data_offset, total_bytes)?;

    let mut cursor = data_offset;
    let mut input_tables = Vec::with_capacity(input_channels);
    for _ in 0..input_channels {
        let mut table = Vec::with_capacity(input_entries);
        for _ in 0..input_entries {
            table.push(read_lut_sample(payload, cursor, is_16_bit)?);
            cursor += width;
        }
        input_tables.push(table);
    }
    let mut clut_values = Vec::with_capacity(total_clut_values);
    for _ in 0..total_clut_values {
        clut_values.push(read_lut_sample(payload, cursor, is_16_bit)?);
        cursor += width;
    }
    let clut = Clut {
        input_channels,
        output_channels,
        grid: vec![grid_points; input_channels],
        values: clut_values,
    };
    let mut output_tables = Vec::with_capacity(output_channels);
    for _ in 0..output_channels {
        let mut table = Vec::with_capacity(output_entries);
        for _ in 0..output_entries {
            table.push(read_lut_sample(payload, cursor, is_16_bit)?);
            cursor += width;
        }
        output_tables.push(table);
    }
    let pcs_xyz_scale = if is_16_bit { PCS_XYZ_LUT_SCALE } else { 1.0 };
    Ok(Lut::Mft {
        input_channels,
        output_channels,
        matrix,
        input_tables,
        clut,
        output_tables,
        pcs_xyz_scale,
    })
}

fn read_lut_sample(data: &[u8], offset: usize, is_16_bit: bool) -> Result<f64, ColorError> {
    if is_16_bit {
        Ok(f64::from(read_u16(data, offset)?) / 65535.0)
    } else {
        Ok(f64::from(read_u8(data, offset)?) / 255.0)
    }
}

fn parse_multi(payload: &[u8], direction: MultiDirection) -> Result<Lut, ColorError> {
    if payload.len() < 32 {
        return Err(ColorError::MalformedIcc("mAB/mBA tag is too short"));
    }
    let input_channels = read_u8(payload, 8)? as usize;
    let output_channels = read_u8(payload, 9)? as usize;
    if !(1..=4).contains(&input_channels) || !(1..=4).contains(&output_channels) {
        return Err(ColorError::MalformedIcc("invalid LUT channel count"));
    }
    let b_curve_offset = read_u32(payload, 12)? as usize;
    let matrix_offset = read_u32(payload, 16)? as usize;
    let m_curve_offset = read_u32(payload, 20)? as usize;
    let clut_offset = read_u32(payload, 24)? as usize;
    let a_curve_offset = read_u32(payload, 28)? as usize;

    if b_curve_offset == 0 || !b_curve_offset.is_multiple_of(4) {
        return Err(ColorError::MalformedIcc("invalid B curve offset"));
    }
    let b_curve_count = if direction == MultiDirection::AToB {
        output_channels
    } else {
        input_channels
    };
    let b_curves = parse_curves_at(payload, b_curve_offset, b_curve_count)?;

    let (matrix, m_curves) = if matrix_offset != 0 || m_curve_offset != 0 {
        if matrix_offset == 0 || m_curve_offset == 0 {
            return Err(ColorError::MalformedIcc(
                "LUT matrix and M curves must be paired",
            ));
        }
        if !matrix_offset.is_multiple_of(4) || !m_curve_offset.is_multiple_of(4) {
            return Err(ColorError::MalformedIcc("unaligned LUT matrix or curve"));
        }
        let matrix_bytes = checked_slice(payload, matrix_offset, 48)?;
        let mut matrix = [[0.0f64; 4]; 3];
        for (row_index, row) in matrix.iter_mut().enumerate() {
            for (column_index, value) in row.iter_mut().enumerate() {
                let offset = (row_index * 4 + column_index) * 4;
                let bytes = &matrix_bytes[offset..offset + 4];
                let raw = i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                *value = f64::from(raw) / 65536.0;
            }
        }
        let matrix_channels = if direction == MultiDirection::AToB {
            output_channels
        } else {
            input_channels
        };
        if matrix_channels != 3 {
            return Err(ColorError::MalformedIcc(
                "LUT matrix requires three channels",
            ));
        }
        let m_curves = parse_curves_at(payload, m_curve_offset, matrix_channels)?;
        (Some(matrix), Some(m_curves))
    } else {
        (None, None)
    };

    let (a_curves, clut) = if a_curve_offset != 0 || clut_offset != 0 {
        if a_curve_offset == 0 || clut_offset == 0 {
            return Err(ColorError::MalformedIcc(
                "LUT A curves and CLUT must be paired",
            ));
        }
        if !a_curve_offset.is_multiple_of(4) || !clut_offset.is_multiple_of(4) {
            return Err(ColorError::MalformedIcc("unaligned LUT CLUT or curve"));
        }
        let a_curve_count = if direction == MultiDirection::AToB {
            input_channels
        } else {
            output_channels
        };
        let a_curves = parse_curves_at(payload, a_curve_offset, a_curve_count)?;
        let clut = parse_clut_at(payload, clut_offset, input_channels, output_channels)?;
        (Some(a_curves), Some(clut))
    } else {
        if input_channels != output_channels {
            return Err(ColorError::MalformedIcc(
                "LUT channel count mismatch without CLUT",
            ));
        }
        (None, None)
    };

    Ok(Lut::Multi {
        direction,
        input_channels,
        output_channels,
        a_curves,
        b_curves,
        m_curves,
        matrix,
        clut,
        pcs_xyz_scale: PCS_XYZ_LUT_SCALE,
    })
}

fn parse_curves_at(
    payload: &[u8],
    mut offset: usize,
    count: usize,
) -> Result<Vec<TransferCurve>, ColorError> {
    if count == 0 || count > 16 {
        return Err(ColorError::MalformedIcc("invalid LUT curve count"));
    }
    let mut curves = Vec::with_capacity(count);
    for _ in 0..count {
        if offset >= payload.len() {
            return Err(ColorError::MalformedIcc("LUT curve out of bounds"));
        }
        let (curve, consumed) = parse_curve_at(payload, offset)?;
        let aligned = align4(consumed);
        offset = offset
            .checked_add(aligned)
            .ok_or(ColorError::MalformedIcc("LUT curve offset overflow"))?;
        curves.push(curve);
    }
    Ok(curves)
}

fn parse_clut_at(
    payload: &[u8],
    offset: usize,
    input_channels: usize,
    output_channels: usize,
) -> Result<Clut, ColorError> {
    let header = checked_slice(payload, offset, 20)?;
    let byte_width = header[16] as usize;
    if byte_width != 1 && byte_width != 2 {
        return Err(ColorError::MalformedIcc("invalid CLUT byte width"));
    }
    let mut grid = Vec::with_capacity(input_channels);
    let mut total_points = 1usize;
    for &grid_byte in header.iter().take(input_channels) {
        let points = grid_byte as usize;
        if points < 2 {
            return Err(ColorError::MalformedIcc("invalid CLUT grid points"));
        }
        total_points = total_points
            .checked_mul(points)
            .ok_or(ColorError::MalformedIcc("CLUT grid overflow"))?;
        grid.push(points);
    }
    let total_values = total_points
        .checked_mul(output_channels)
        .ok_or(ColorError::MalformedIcc("CLUT size overflow"))?;
    if total_values > MAX_LUT_SAMPLES {
        return Err(ColorError::MalformedIcc("CLUT is too large"));
    }
    let table_bytes = total_values
        .checked_mul(byte_width)
        .ok_or(ColorError::MalformedIcc("CLUT size overflow"))?;
    let data_offset = offset
        .checked_add(20)
        .ok_or(ColorError::MalformedIcc("CLUT offset overflow"))?;
    let _ = checked_slice(payload, data_offset, table_bytes)?;
    let mut values = Vec::with_capacity(total_values);
    let mut cursor = data_offset;
    for _ in 0..total_values {
        let value = if byte_width == 2 {
            f64::from(read_u16(payload, cursor)?) / 65535.0
        } else {
            f64::from(read_u8(payload, cursor)?) / 255.0
        };
        values.push(value);
        cursor += byte_width;
    }
    Ok(Clut {
        input_channels,
        output_channels,
        grid,
        values,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MultiDirection {
    AToB,
    BToA,
}

/// A parsed lookup table transform.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Lut {
    Mft {
        input_channels: usize,
        output_channels: usize,
        matrix: [[f64; 3]; 3],
        input_tables: Vec<Vec<f64>>,
        clut: Clut,
        output_tables: Vec<Vec<f64>>,
        pcs_xyz_scale: f64,
    },
    Multi {
        direction: MultiDirection,
        input_channels: usize,
        output_channels: usize,
        a_curves: Option<Vec<TransferCurve>>,
        b_curves: Vec<TransferCurve>,
        m_curves: Option<Vec<TransferCurve>>,
        matrix: Option<[[f64; 4]; 3]>,
        clut: Option<Clut>,
        pcs_xyz_scale: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Clut {
    input_channels: usize,
    output_channels: usize,
    grid: Vec<usize>,
    values: Vec<f64>,
}

impl Lut {
    pub(crate) fn input_channels(&self) -> usize {
        match self {
            Self::Mft { input_channels, .. } | Self::Multi { input_channels, .. } => {
                *input_channels
            }
        }
    }

    pub(crate) fn output_channels(&self) -> usize {
        match self {
            Self::Mft {
                output_channels, ..
            }
            | Self::Multi {
                output_channels, ..
            } => *output_channels,
        }
    }

    pub(crate) fn pcs_xyz_scale(&self) -> f64 {
        match self {
            Self::Mft { pcs_xyz_scale, .. } | Self::Multi { pcs_xyz_scale, .. } => *pcs_xyz_scale,
        }
    }

    pub(crate) fn is_atob(&self) -> bool {
        match self {
            Self::Mft { .. } => true,
            Self::Multi { direction, .. } => *direction == MultiDirection::AToB,
        }
    }

    pub(crate) fn is_btoa(&self) -> bool {
        match self {
            Self::Mft { .. } => true,
            Self::Multi { direction, .. } => *direction == MultiDirection::BToA,
        }
    }

    pub(crate) fn evaluate(&self, input: &[f64]) -> Result<Vec<f64>, ColorError> {
        let output = match self {
            Self::Mft {
                input_channels,
                output_channels,
                matrix,
                input_tables,
                clut,
                output_tables,
                ..
            } => {
                if input.len() != *input_channels {
                    return Err(ColorError::Transform("LUT input channel mismatch"));
                }
                let mut values: Vec<f64> = input.iter().map(|value| clamp_unit(*value)).collect();
                if *input_channels == 3 {
                    let multiplied = [
                        matrix[0][0] * values[0]
                            + matrix[0][1] * values[1]
                            + matrix[0][2] * values[2],
                        matrix[1][0] * values[0]
                            + matrix[1][1] * values[1]
                            + matrix[1][2] * values[2],
                        matrix[2][0] * values[0]
                            + matrix[2][1] * values[1]
                            + matrix[2][2] * values[2],
                    ];
                    values = multiplied.to_vec();
                }
                for (index, table) in input_tables.iter().enumerate() {
                    values[index] = interpolate_table(table, clamp_unit(values[index]))?;
                }
                values = clut.evaluate(&values)?;
                if values.len() != *output_channels || output_tables.len() != *output_channels {
                    return Err(ColorError::Transform("LUT output channel mismatch"));
                }
                for (index, table) in output_tables.iter().enumerate() {
                    values[index] = interpolate_table(table, clamp_unit(values[index]))?;
                }
                values
            }
            Self::Multi {
                direction,
                input_channels,
                output_channels,
                a_curves,
                b_curves,
                m_curves,
                matrix,
                clut,
                ..
            } => {
                if input.len() != *input_channels {
                    return Err(ColorError::Transform("LUT input channel mismatch"));
                }
                let mut values: Vec<f64> = input.iter().map(|value| clamp_unit(*value)).collect();
                match direction {
                    MultiDirection::AToB => {
                        if let Some(curves) = a_curves {
                            values = apply_curves(curves, &values)?;
                        }
                        if let Some(clut) = clut {
                            values = clut.evaluate(&values)?;
                        }
                        if let Some(curves) = m_curves {
                            values = apply_curves(curves, &values)?;
                        }
                        if let Some(matrix) = matrix {
                            values = apply_matrix4(matrix, &values)?;
                        }
                        values = apply_curves(b_curves, &values)?;
                    }
                    MultiDirection::BToA => {
                        values = apply_curves(b_curves, &values)?;
                        if let Some(matrix) = matrix {
                            values = apply_matrix4(matrix, &values)?;
                        }
                        if let Some(curves) = m_curves {
                            values = apply_curves(curves, &values)?;
                        }
                        if let Some(clut) = clut {
                            values = clut.evaluate(&values)?;
                        }
                        if let Some(curves) = a_curves {
                            values = apply_curves(curves, &values)?;
                        }
                    }
                }
                if values.len() != *output_channels {
                    return Err(ColorError::Transform("LUT output channel mismatch"));
                }
                values
            }
        };
        let clamped: Vec<f64> = output.iter().map(|value| clamp_unit(*value)).collect();
        if clamped.iter().any(|value| !value.is_finite()) {
            return Err(ColorError::Numerical("LUT result is not finite"));
        }
        Ok(clamped)
    }
}

impl Clut {
    fn evaluate(&self, input: &[f64]) -> Result<Vec<f64>, ColorError> {
        let dimensions = self.input_channels;
        if input.len() != dimensions || self.grid.len() != dimensions {
            return Err(ColorError::Transform("CLUT input channel mismatch"));
        }
        let mut lower = Vec::with_capacity(dimensions);
        let mut upper = Vec::with_capacity(dimensions);
        let mut fractions = Vec::with_capacity(dimensions);
        for (axis, &input_value) in input.iter().enumerate() {
            let points = *self
                .grid
                .get(axis)
                .ok_or(ColorError::MalformedIcc("invalid CLUT grid points"))?;
            if points < 2 {
                return Err(ColorError::MalformedIcc("invalid CLUT grid points"));
            }
            let position = clamp_unit(input_value) * (points - 1) as f64;
            let mut low = position.floor() as usize;
            let fraction;
            if low >= points - 1 {
                low = points - 1;
                fraction = 0.0;
            } else {
                fraction = position - low as f64;
            }
            let high = (low + 1).min(points - 1);
            lower.push(low);
            upper.push(high);
            fractions.push(fraction);
        }
        let mut strides = vec![1usize; dimensions];
        for axis in (0..dimensions.saturating_sub(1)).rev() {
            strides[axis] = strides[axis + 1]
                .checked_mul(self.grid[axis + 1])
                .ok_or(ColorError::MalformedIcc("CLUT stride overflow"))?;
        }
        let mut output = vec![0.0f64; self.output_channels];
        let corners = 1usize << dimensions;
        for mask in 0..corners {
            let mut index = 0usize;
            let mut weight = 1.0f64;
            for axis in 0..dimensions {
                let use_upper = (mask >> axis) & 1 == 1;
                let coordinate = if use_upper { upper[axis] } else { lower[axis] };
                let term = coordinate
                    .checked_mul(strides[axis])
                    .ok_or(ColorError::MalformedIcc("CLUT index overflow"))?;
                index = index
                    .checked_add(term)
                    .ok_or(ColorError::MalformedIcc("CLUT index overflow"))?;
                let fraction = fractions[axis];
                weight *= if use_upper { fraction } else { 1.0 - fraction };
            }
            let base = index
                .checked_mul(self.output_channels)
                .ok_or(ColorError::MalformedIcc("CLUT index overflow"))?;
            let end = base
                .checked_add(self.output_channels)
                .ok_or(ColorError::MalformedIcc("CLUT index overflow"))?;
            let sample = self
                .values
                .get(base..end)
                .ok_or(ColorError::MalformedIcc("CLUT sample out of bounds"))?;
            for channel in 0..self.output_channels {
                output[channel] += weight * sample[channel];
            }
        }
        Ok(output)
    }
}

fn interpolate_table(table: &[f64], x: f64) -> Result<f64, ColorError> {
    if table.is_empty() {
        return Err(ColorError::MalformedIcc("empty LUT table"));
    }
    if table.len() == 1 {
        return Ok(table[0]);
    }
    let last = table.len() - 1;
    let position = clamp_unit(x) * last as f64;
    let lower = position.floor() as usize;
    if lower >= last {
        return Ok(table[last]);
    }
    let fraction = position - lower as f64;
    Ok(table[lower] * (1.0 - fraction) + table[lower + 1] * fraction)
}

fn apply_curves(curves: &[TransferCurve], values: &[f64]) -> Result<Vec<f64>, ColorError> {
    if curves.len() != values.len() {
        return Err(ColorError::Transform("LUT curve channel mismatch"));
    }
    let mut output = Vec::with_capacity(values.len());
    for (curve, value) in curves.iter().zip(values.iter()) {
        let mapped = curve.to_linear(clamp_unit(*value))?;
        if !mapped.is_finite() {
            return Err(ColorError::Numerical("LUT curve result is not finite"));
        }
        output.push(clamp_unit(mapped));
    }
    Ok(output)
}

fn apply_matrix4(matrix: &[[f64; 4]; 3], values: &[f64]) -> Result<Vec<f64>, ColorError> {
    if values.len() != 3 {
        return Err(ColorError::Transform("LUT matrix channel mismatch"));
    }
    let mut output = Vec::with_capacity(3);
    for row in matrix {
        let mapped = values[0] * row[0] + values[1] * row[1] + values[2] * row[2] + row[3];
        if !mapped.is_finite() {
            return Err(ColorError::Numerical("LUT matrix result is not finite"));
        }
        output.push(mapped);
    }
    Ok(output)
}
