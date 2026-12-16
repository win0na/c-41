//! Minimal baseline JPEG encoder for 8-bit grayscale and RGB TIFF units.

use super::TiffError;
use crate::frame::Channels;

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const DC_CATEGORIES: u8 = 13;
const AC_SYMBOL_COUNT: usize = 178;
const QUANT_TABLE_VALUE: u16 = 8;
const AC_SYMBOLS: [u8; AC_SYMBOL_COUNT] = build_ac_symbols();

const fn build_ac_symbols() -> [u8; AC_SYMBOL_COUNT] {
    let mut symbols = [0u8; AC_SYMBOL_COUNT];
    symbols[0] = 0x00;
    symbols[1] = 0xf0;
    let mut index = 2;
    let mut run = 0u8;
    while run < 16 {
        let mut size = 1u8;
        while size <= 11 {
            symbols[index] = (run << 4) | size;
            index += 1;
            size += 1;
        }
        run += 1;
    }
    symbols
}

/// Encodes one TIFF strip or tile as a complete baseline JPEG stream.
pub(crate) fn encode_jpeg_tiff(
    pixels: &[u8],
    width: u32,
    height: u32,
    channels: Channels,
) -> Result<Vec<u8>, TiffError> {
    if width == 0 || height == 0 {
        return Err(TiffError::InvalidDimensions(width, height));
    }
    let components = match channels {
        Channels::Gray => 1usize,
        Channels::Rgb => 3usize,
        _ => {
            return Err(TiffError::Unsupported(
                "JPEG TIFF data requires grayscale or RGB samples",
            ));
        }
    };
    let width_usize =
        usize::try_from(width).map_err(|_| TiffError::InvalidDimensions(width, height))?;
    let height_usize =
        usize::try_from(height).map_err(|_| TiffError::InvalidDimensions(width, height))?;
    let expected = width_usize
        .checked_mul(height_usize)
        .and_then(|count| count.checked_mul(components))
        .ok_or(TiffError::Compression("JPEG input size overflow"))?;
    if pixels.len() != expected {
        return Err(TiffError::Compression("JPEG input size mismatch"));
    }
    if width > u32::from(u16::MAX) || height > u32::from(u16::MAX) {
        return Err(TiffError::Compression(
            "baseline JPEG dimensions exceed 65535",
        ));
    }
    let padded_width = width_usize.div_ceil(8) * 8;
    let padded_height = height_usize.div_ceil(8) * 8;
    let plane_len = padded_width
        .checked_mul(padded_height)
        .ok_or(TiffError::Compression("JPEG plane size overflow"))?;
    let mut y_plane = vec![0u8; plane_len];
    let mut cb_plane = if components == 3 {
        vec![0u8; plane_len]
    } else {
        Vec::new()
    };
    let mut cr_plane = if components == 3 {
        vec![0u8; plane_len]
    } else {
        Vec::new()
    };
    for y in 0..height_usize {
        for x in 0..width_usize {
            let index = y * padded_width + x;
            if components == 1 {
                y_plane[index] = pixels[y * width_usize + x];
            } else {
                let source = (y * width_usize + x) * 3;
                let r = f32::from(pixels[source]);
                let g = f32::from(pixels[source + 1]);
                let b = f32::from(pixels[source + 2]);
                y_plane[index] = (0.299 * r + 0.587 * g + 0.114 * b)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                cb_plane[index] = (-0.168_736 * r - 0.331_264 * g + 0.5 * b + 128.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                cr_plane[index] = (0.5 * r - 0.418_688 * g - 0.081_312 * b + 128.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
        let last = y * padded_width + width_usize - 1;
        for x in width_usize..padded_width {
            let index = y * padded_width + x;
            y_plane[index] = y_plane[last];
            if components == 3 {
                cb_plane[index] = cb_plane[last];
                cr_plane[index] = cr_plane[last];
            }
        }
    }
    for y in height_usize..padded_height {
        let source = (height_usize - 1) * padded_width;
        let target = y * padded_width;
        for x in 0..padded_width {
            y_plane[target + x] = y_plane[source + x];
            if components == 3 {
                cb_plane[target + x] = cb_plane[source + x];
                cr_plane[target + x] = cr_plane[source + x];
            }
        }
    }

    let mut dc_bits = [0u8; 16];
    dc_bits[3] = DC_CATEGORIES;
    let dc_codes = build_huffman_codes(&(0..DC_CATEGORIES).collect::<Vec<_>>(), &dc_bits);
    let mut ac_bits = [0u8; 16];
    ac_bits[7] = AC_SYMBOL_COUNT as u8;
    let ac_codes = build_huffman_codes(&AC_SYMBOLS, &ac_bits);

    let mut output = Vec::new();
    output.extend_from_slice(&[0xff, 0xd8]);
    // JFIF APP0.
    output.extend_from_slice(&[
        0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ]);
    // One flat quantization table shared by every component.
    output.extend_from_slice(&[0xff, 0xdb, 0x00, 0x43, 0x00]);
    output.extend(std::iter::repeat_n(QUANT_TABLE_VALUE as u8, 64));

    let sof_length = (8 + 3 * components) as u16;
    output.extend_from_slice(&[0xff, 0xc0]);
    output.extend_from_slice(&sof_length.to_be_bytes());
    output.push(8);
    output.extend_from_slice(&(height as u16).to_be_bytes());
    output.extend_from_slice(&(width as u16).to_be_bytes());
    output.push(components as u8);
    for component in 1..=components {
        output.extend_from_slice(&[component as u8, 0x11, 0]);
    }

    let mut dht = Vec::new();
    // DC table class 0, id 0.
    dht.push(0x00);
    dht.extend_from_slice(&dc_bits);
    dht.extend(0..DC_CATEGORIES);
    // AC table class 1, id 0.
    dht.push(0x10);
    dht.extend_from_slice(&ac_bits);
    dht.extend_from_slice(&AC_SYMBOLS);
    output.extend_from_slice(&[0xff, 0xc4]);
    let dht_length = u16::try_from(dht.len() + 2)
        .map_err(|_| TiffError::Compression("JPEG Huffman table is too large"))?;
    output.extend_from_slice(&dht_length.to_be_bytes());
    output.extend_from_slice(&dht);

    let sos_length = (6 + 2 * components) as u16;
    output.extend_from_slice(&[0xff, 0xda]);
    output.extend_from_slice(&sos_length.to_be_bytes());
    output.push(components as u8);
    for component in 1..=components {
        output.extend_from_slice(&[component as u8, 0x00]);
    }
    output.extend_from_slice(&[0, 63, 0]);

    let mut writer = BitWriter::new(output);
    let mut previous_dc = [0i32; 3];
    let cosines = dct_cosines();
    for block_y in (0..padded_height).step_by(8) {
        for block_x in (0..padded_width).step_by(8) {
            let luma = extract_block(&y_plane, padded_width, block_x, block_y);
            encode_block(
                &mut writer,
                &luma,
                QUANT_TABLE_VALUE,
                &cosines,
                &dc_codes,
                &ac_codes,
                &mut previous_dc[0],
            )?;
            if components == 3 {
                let cb = extract_block(&cb_plane, padded_width, block_x, block_y);
                encode_block(
                    &mut writer,
                    &cb,
                    QUANT_TABLE_VALUE,
                    &cosines,
                    &dc_codes,
                    &ac_codes,
                    &mut previous_dc[1],
                )?;
                let cr = extract_block(&cr_plane, padded_width, block_x, block_y);
                encode_block(
                    &mut writer,
                    &cr,
                    QUANT_TABLE_VALUE,
                    &cosines,
                    &dc_codes,
                    &ac_codes,
                    &mut previous_dc[2],
                )?;
            }
        }
    }
    writer.finish()?;
    output = writer.into_bytes();
    output.extend_from_slice(&[0xff, 0xd9]);
    Ok(output)
}

fn extract_block(plane: &[u8], stride: usize, x0: usize, y0: usize) -> [[f32; 8]; 8] {
    let mut block = [[0.0f32; 8]; 8];
    for (y, row) in block.iter_mut().enumerate() {
        for (x, slot) in row.iter_mut().enumerate() {
            *slot = f32::from(plane[(y0 + y) * stride + x0 + x]) - 128.0;
        }
    }
    block
}

fn build_huffman_codes(values: &[u8], bits: &[u8]) -> [(u16, u8); 256] {
    let mut table = [(0u16, 0u8); 256];
    let mut code = 0u16;
    let mut index = 0usize;
    for (length_index, &count) in bits.iter().enumerate() {
        let length = u8::try_from(length_index + 1).unwrap_or(16);
        for _ in 0..count {
            if let Some(&symbol) = values.get(index) {
                table[usize::from(symbol)] = (code, length);
                code = code.wrapping_add(1);
                index += 1;
            }
        }
        code <<= 1;
    }
    table
}

struct BitWriter {
    bytes: Vec<u8>,
    accumulator: u64,
    bit_count: u8,
}

impl BitWriter {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            accumulator: 0,
            bit_count: 0,
        }
    }

    fn write_bits(&mut self, value: u32, count: u8) {
        if count == 0 {
            return;
        }
        let mask = (1u64 << count) - 1;
        self.accumulator = (self.accumulator << count) | (u64::from(value) & mask);
        self.bit_count += count;
        while self.bit_count >= 8 {
            self.bit_count -= 8;
            let byte = ((self.accumulator >> self.bit_count) & 0xff) as u8;
            self.bytes.push(byte);
            if byte == 0xff {
                self.bytes.push(0x00);
            }
            self.accumulator &= (1u64 << self.bit_count) - 1;
        }
    }

    fn finish(&mut self) -> Result<(), TiffError> {
        if self.bit_count > 0 {
            let padding = 8 - self.bit_count;
            let all_ones = (1u64 << padding) - 1;
            self.accumulator = (self.accumulator << padding) | all_ones;
            let byte = (self.accumulator & 0xff) as u8;
            self.bytes.push(byte);
            if byte == 0xff {
                self.bytes.push(0x00);
            }
            self.bit_count = 0;
            self.accumulator = 0;
        }
        Ok(())
    }

    fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

fn dct_cosines() -> [[f32; 8]; 8] {
    let mut table = [[0.0f32; 8]; 8];
    for (u, row) in table.iter_mut().enumerate() {
        for (x, entry) in row.iter_mut().enumerate() {
            let angle = ((2 * x + 1) as f32) * (u as f32) * std::f32::consts::PI / 16.0;
            *entry = angle.cos();
        }
    }
    table
}

fn forward_dct(block: &[[f32; 8]; 8], cosines: &[[f32; 8]; 8]) -> [[f32; 8]; 8] {
    let mut temp = [[0.0f32; 8]; 8];
    for y in 0..8 {
        for u in 0..8 {
            let mut sum = 0.0f32;
            for x in 0..8 {
                sum += block[y][x] * cosines[u][x];
            }
            let scale = if u == 0 {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.0
            };
            temp[y][u] = sum * scale;
        }
    }
    let mut output = [[0.0f32; 8]; 8];
    for v in 0..8 {
        for u in 0..8 {
            let mut sum = 0.0f32;
            for y in 0..8 {
                sum += temp[y][u] * cosines[v][y];
            }
            let scale = if v == 0 {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.0
            };
            output[v][u] = sum * scale / 4.0;
        }
    }
    output
}

fn encode_block(
    writer: &mut BitWriter,
    block: &[[f32; 8]; 8],
    quant: u16,
    cosines: &[[f32; 8]; 8],
    dc_codes: &[(u16, u8); 256],
    ac_codes: &[(u16, u8); 256],
    previous_dc: &mut i32,
) -> Result<(), TiffError> {
    let dct = forward_dct(block, cosines);
    let scale = f32::from(quant.max(1));
    let mut coefficients = [0i32; 64];
    for v in 0..8 {
        for u in 0..8 {
            coefficients[v * 8 + u] = (dct[v][u] / scale).round() as i32;
        }
    }
    let dc = coefficients[0];
    let difference = dc - *previous_dc;
    *previous_dc = dc;
    let category = category_of(difference);
    if category >= DC_CATEGORIES {
        return Err(TiffError::Compression("JPEG DC category overflow"));
    }
    let (code, bits) = dc_codes[usize::from(category)];
    writer.write_bits(u32::from(code), bits);
    if category > 0 {
        let amplitude = if difference >= 0 {
            difference as u32
        } else {
            (difference + (1 << category) - 1) as u32
        };
        writer.write_bits(amplitude, category);
    }
    let mut zero_run = 0usize;
    for &zigzag_index in ZIGZAG.iter().skip(1) {
        let coefficient = coefficients[zigzag_index];
        if coefficient == 0 {
            zero_run += 1;
            continue;
        }
        while zero_run >= 16 {
            let (code, bits) = ac_codes[0xf0];
            writer.write_bits(u32::from(code), bits);
            zero_run -= 16;
        }
        let size = category_of(coefficient);
        if size > 11 {
            return Err(TiffError::Compression("JPEG AC category overflow"));
        }
        let symbol = (zero_run << 4) | usize::from(size);
        let (code, bits) = ac_codes[symbol];
        writer.write_bits(u32::from(code), bits);
        let amplitude = if coefficient >= 0 {
            coefficient as u32
        } else {
            (coefficient + (1 << size) - 1) as u32
        };
        writer.write_bits(amplitude, size);
        zero_run = 0;
    }
    if zero_run > 0 {
        let (code, bits) = ac_codes[0];
        writer.write_bits(u32::from(code), bits);
    }
    Ok(())
}

fn category_of(value: i32) -> u8 {
    if value == 0 {
        0
    } else {
        (32 - value.unsigned_abs().leading_zeros()) as u8
    }
}
