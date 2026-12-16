//! Strip and tile compression codecs and horizontal predictors.

use super::{ByteOrder, TiffCompression, TiffError};
use fax::{BitReader, BitWriter};
use std::convert::Infallible;
use std::io::{Read, Write};

pub(crate) fn compress_bytes(
    compression: TiffCompression,
    data: &[u8],
) -> Result<Vec<u8>, TiffError> {
    match compression {
        TiffCompression::None => Ok(data.to_vec()),
        TiffCompression::PackBits => Ok(packbits_encode(data)),
        TiffCompression::Lzw => {
            let mut encoder =
                weezl::encode::Encoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8);
            encoder
                .encode(data)
                .map_err(|_| TiffError::Compression("LZW encoding failed"))
        }
        TiffCompression::Deflate | TiffCompression::AdobeDeflate => {
            let mut encoder =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            encoder
                .write_all(data)
                .map_err(|_| TiffError::Compression("Deflate encoding failed"))?;
            encoder
                .finish()
                .map_err(|_| TiffError::Compression("Deflate encoding failed"))
        }
        TiffCompression::Ccitt1D
        | TiffCompression::CcittGroup3
        | TiffCompression::CcittGroup4
        | TiffCompression::OldJpeg
        | TiffCompression::Jpeg => Err(TiffError::Unsupported(
            "compression codec requires specialized encoding",
        )),
    }
}

pub(crate) fn decompress_bytes(
    compression: TiffCompression,
    input: &[u8],
    expected: usize,
) -> Result<Vec<u8>, TiffError> {
    match compression {
        TiffCompression::None => {
            if input.len() < expected {
                return Err(TiffError::Compression(
                    "uncompressed data is shorter than expected",
                ));
            }
            Ok(input[..expected].to_vec())
        }
        TiffCompression::PackBits => packbits_decode(input, expected),
        TiffCompression::Lzw => lzw_decode(input, expected),
        TiffCompression::Deflate | TiffCompression::AdobeDeflate => deflate_decode(input, expected),
        _ => Err(TiffError::Unsupported(
            "compression codec requires specialized decoding",
        )),
    }
}

fn packbits_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < data.len() {
        let mut run = 1usize;
        while index + run < data.len() && run < 128 && data[index + run] == data[index] {
            run += 1;
        }
        if run >= 3 {
            out.push((257 - run) as u8);
            out.push(data[index]);
            index += run;
            continue;
        }
        let start = index;
        let mut literal = 0usize;
        while index < data.len() && literal < 128 {
            if index + 2 < data.len()
                && data[index] == data[index + 1]
                && data[index] == data[index + 2]
            {
                break;
            }
            index += 1;
            literal += 1;
        }
        if literal == 0 {
            literal = 1;
            index += 1;
        }
        out.push((literal - 1) as u8);
        out.extend_from_slice(&data[start..start + literal]);
    }
    out
}

fn packbits_decode(input: &[u8], expected: usize) -> Result<Vec<u8>, TiffError> {
    let mut out = Vec::with_capacity(expected);
    let mut index = 0usize;
    while index < input.len() && out.len() < expected {
        let control = input[index] as i8;
        index += 1;
        if control == -128 {
            continue;
        }
        if control >= 0 {
            let count = control as usize + 1;
            let end = index
                .checked_add(count)
                .ok_or(TiffError::Compression("PackBits length overflow"))?;
            if end > input.len() {
                return Err(TiffError::Compression("PackBits literal run is truncated"));
            }
            if out.len() + count > expected {
                return Err(TiffError::Compression(
                    "PackBits output exceeds the expected size",
                ));
            }
            out.extend_from_slice(&input[index..end]);
            index = end;
        } else {
            let count = usize::try_from(1 - i32::from(control))
                .map_err(|_| TiffError::Compression("PackBits length overflow"))?;
            let byte = *input
                .get(index)
                .ok_or(TiffError::Compression("PackBits repeat run is truncated"))?;
            index += 1;
            if out.len() + count > expected {
                return Err(TiffError::Compression(
                    "PackBits output exceeds the expected size",
                ));
            }
            out.resize(out.len() + count, byte);
        }
    }
    if out.len() != expected {
        return Err(TiffError::Compression(
            "PackBits data is shorter than expected",
        ));
    }
    Ok(out)
}

fn lzw_decode(input: &[u8], expected: usize) -> Result<Vec<u8>, TiffError> {
    if expected == 0 {
        return Ok(Vec::new());
    }
    let mut decoder = weezl::decode::Decoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8);
    let mut output = Vec::with_capacity(expected.min(1 << 20));
    let mut remaining = input;
    let mut chunk = [0u8; 4096];
    loop {
        let result = decoder.decode_bytes(remaining, &mut chunk);
        if result.consumed_out > 0 {
            if output.len() + result.consumed_out > expected {
                return Err(TiffError::Compression(
                    "LZW output exceeds the expected size",
                ));
            }
            output.extend_from_slice(&chunk[..result.consumed_out]);
        }
        let consumed_in = result.consumed_in;
        if consumed_in > remaining.len() {
            return Err(TiffError::Compression("invalid LZW stream"));
        }
        remaining = &remaining[consumed_in..];
        match result.status {
            Ok(weezl::LzwStatus::Done) => break,
            Ok(weezl::LzwStatus::NoProgress) | Ok(weezl::LzwStatus::Ok) => {
                if result.consumed_in == 0 && result.consumed_out == 0 {
                    if remaining.is_empty() && output.len() == expected {
                        break;
                    }
                    return Err(TiffError::Compression("invalid LZW stream"));
                }
                if remaining.is_empty() && output.len() == expected {
                    break;
                }
            }
            Err(_) => return Err(TiffError::Compression("invalid LZW code")),
        }
    }
    if output.len() != expected {
        return Err(TiffError::Compression(
            "LZW output does not match the expected size",
        ));
    }
    Ok(output)
}

fn deflate_decode(input: &[u8], expected: usize) -> Result<Vec<u8>, TiffError> {
    let decoder = flate2::read::ZlibDecoder::new(input);
    let limit = u64::try_from(expected)
        .ok()
        .and_then(|value| value.checked_add(1))
        .ok_or(TiffError::Compression("Deflate size overflow"))?;
    let mut out = Vec::new();
    decoder
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|_| TiffError::Compression("Deflate decoding failed"))?;
    if out.len() != expected {
        return Err(TiffError::Compression(
            "Deflate output does not match the expected size",
        ));
    }
    Ok(out)
}

pub(crate) fn swap_endian_samples(
    data: &mut [u8],
    sample_bytes: usize,
    byte_order: ByteOrder,
) -> Result<(), TiffError> {
    if byte_order == ByteOrder::Little || sample_bytes <= 1 {
        return Ok(());
    }
    if !data.len().is_multiple_of(sample_bytes) {
        return Err(TiffError::Compression(
            "sample buffer is not aligned to the sample size",
        ));
    }
    for chunk in data.chunks_exact_mut(sample_bytes) {
        chunk.reverse();
    }
    Ok(())
}

fn read_word(slice: &[u8], order: ByteOrder) -> u64 {
    match slice.len() {
        1 => u64::from(slice[0]),
        2 => u64::from(order.read_u16([slice[0], slice[1]])),
        4 => u64::from(order.read_u32([slice[0], slice[1], slice[2], slice[3]])),
        8 => order.read_u64([
            slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
        ]),
        _ => 0,
    }
}

fn write_word(slice: &mut [u8], value: u64, order: ByteOrder) {
    match slice.len() {
        1 => slice[0] = value as u8,
        2 => {
            let bytes = match order {
                ByteOrder::Little => (value as u16).to_le_bytes(),
                ByteOrder::Big => (value as u16).to_be_bytes(),
            };
            slice.copy_from_slice(&bytes);
        }
        4 => {
            let bytes = match order {
                ByteOrder::Little => (value as u32).to_le_bytes(),
                ByteOrder::Big => (value as u32).to_be_bytes(),
            };
            slice.copy_from_slice(&bytes);
        }
        8 => {
            let bytes = match order {
                ByteOrder::Little => value.to_le_bytes(),
                ByteOrder::Big => value.to_be_bytes(),
            };
            slice.copy_from_slice(&bytes);
        }
        _ => {}
    }
}

fn mask_for(sample_bytes: usize) -> u64 {
    match sample_bytes {
        1 => u64::from(u8::MAX),
        2 => u64::from(u16::MAX),
        4 => u64::from(u32::MAX),
        _ => u64::MAX,
    }
}

fn predictor_shape(
    data: &[u8],
    rows: usize,
    row_samples: usize,
    stride: usize,
    sample_bytes: usize,
) -> Result<(), TiffError> {
    if sample_bytes == 0 || sample_bytes > 8 {
        return Err(TiffError::Compression("invalid predictor sample size"));
    }
    if stride == 0 || stride > row_samples {
        return Err(TiffError::Compression("invalid predictor stride"));
    }
    let expected = rows
        .checked_mul(row_samples)
        .and_then(|count| count.checked_mul(sample_bytes))
        .ok_or(TiffError::Compression("predictor size overflow"))?;
    if expected != data.len() {
        return Err(TiffError::Compression("predictor buffer size mismatch"));
    }
    Ok(())
}

pub(crate) fn undo_horizontal_predictor(
    data: &mut [u8],
    rows: usize,
    row_samples: usize,
    stride: usize,
    sample_bytes: usize,
    byte_order: ByteOrder,
) -> Result<(), TiffError> {
    predictor_shape(data, rows, row_samples, stride, sample_bytes)?;
    let mask = mask_for(sample_bytes);
    let row_bytes = row_samples * sample_bytes;
    for row in 0..rows {
        let base = row * row_bytes;
        for sample in stride..row_samples {
            let current = base + sample * sample_bytes;
            let previous = base + (sample - stride) * sample_bytes;
            let prev_value = read_word(&data[previous..previous + sample_bytes], byte_order);
            let cur_value = read_word(&data[current..current + sample_bytes], byte_order);
            let restored = cur_value.wrapping_sub(prev_value) & mask;
            write_word(
                &mut data[current..current + sample_bytes],
                restored,
                byte_order,
            );
        }
    }
    Ok(())
}

pub(crate) fn apply_horizontal_predictor(
    data: &mut [u8],
    rows: usize,
    row_samples: usize,
    stride: usize,
    sample_bytes: usize,
    byte_order: ByteOrder,
) -> Result<(), TiffError> {
    predictor_shape(data, rows, row_samples, stride, sample_bytes)?;
    let mask = mask_for(sample_bytes);
    let row_bytes = row_samples * sample_bytes;
    for row in 0..rows {
        let base = row * row_bytes;
        for sample in (stride..row_samples).rev() {
            let current = base + sample * sample_bytes;
            let previous = base + (sample - stride) * sample_bytes;
            let prev_value = read_word(&data[previous..previous + sample_bytes], byte_order);
            let cur_value = read_word(&data[current..current + sample_bytes], byte_order);
            let difference = cur_value.wrapping_add(prev_value) & mask;
            write_word(
                &mut data[current..current + sample_bytes],
                difference,
                byte_order,
            );
        }
    }
    Ok(())
}

fn reverse_bits(data: &[u8]) -> Vec<u8> {
    data.iter().map(|byte| byte.reverse_bits()).collect()
}

pub(crate) fn decode_fax_rows(
    compression: TiffCompression,
    data: &[u8],
    width: u32,
    rows: u32,
    fill_order: u16,
) -> Result<Vec<u8>, TiffError> {
    let width_usize = usize::try_from(width)
        .map_err(|_| TiffError::Compression("fax width does not fit in memory"))?;
    let rows_usize = usize::try_from(rows)
        .map_err(|_| TiffError::Compression("fax height does not fit in memory"))?;
    let total = width_usize
        .checked_mul(rows_usize)
        .ok_or(TiffError::Compression("fax output size overflow"))?;
    let reversed;
    let slice: &[u8] = if fill_order == 2 {
        reversed = reverse_bits(data);
        &reversed
    } else {
        data
    };
    if compression == TiffCompression::Ccitt1D {
        return decode_ccitt1d_rows(slice, width_usize, rows_usize);
    }
    let mut output = vec![0u8; total];
    match compression {
        TiffCompression::CcittGroup3 => {
            let reader = slice.iter().copied().map(Ok::<u8, Infallible>);
            let mut decoder = match fax::decoder::Group3Decoder::new(reader) {
                Ok(decoder) => decoder,
                Err(_) => return Err(TiffError::Compression("invalid Group 3 stream header")),
            };
            for row in 0..rows_usize {
                match decoder.advance() {
                    Ok(status) => {
                        let row_base = row * width_usize;
                        let transitions = decoder.transitions();
                        let mut x = 0usize;
                        for color in fax::decoder::pels(transitions, width) {
                            if x >= width_usize {
                                break;
                            }
                            output[row_base + x] = match color {
                                fax::Color::White => 255,
                                fax::Color::Black => 0,
                            };
                            x += 1;
                        }
                        for pixel in &mut output[row_base + x..row_base + width_usize] {
                            *pixel = 255;
                        }
                        if status == fax::decoder::DecodeStatus::End && row + 1 < rows_usize {
                            return Err(TiffError::Compression(
                                "Group 3 stream ended before all rows",
                            ));
                        }
                    }
                    Err(_) => return Err(TiffError::Compression("invalid Group 3 stream")),
                }
            }
        }
        TiffCompression::CcittGroup4 => {
            let reader = slice.iter().copied().map(Ok::<u8, Infallible>);
            let mut decoder = match fax::decoder::Group4Decoder::new(reader, width) {
                Ok(decoder) => decoder,
                Err(_) => return Err(TiffError::Compression("invalid Group 4 stream header")),
            };
            let mut row = 0usize;
            while row < rows_usize {
                match decoder.advance() {
                    Ok(fax::decoder::DecodeStatus::End) => {
                        for remaining in &mut output[row * width_usize..] {
                            *remaining = 255;
                        }
                        break;
                    }
                    Ok(fax::decoder::DecodeStatus::Incomplete) => {
                        let row_base = row * width_usize;
                        let mut x = 0usize;
                        for color in fax::decoder::pels(decoder.transition(), width) {
                            if x >= width_usize {
                                break;
                            }
                            output[row_base + x] = match color {
                                fax::Color::White => 255,
                                fax::Color::Black => 0,
                            };
                            x += 1;
                        }
                        for pixel in &mut output[row_base + x..row_base + width_usize] {
                            *pixel = 255;
                        }
                        row += 1;
                    }
                    Err(_) => return Err(TiffError::Compression("invalid Group 4 stream")),
                }
            }
        }
        _ => {
            return Err(TiffError::Unsupported("compression is not a fax codec"));
        }
    }
    Ok(output)
}

struct SliceBitReader<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> SliceBitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    fn align_byte(&mut self) {
        self.bit = self.bit.saturating_add(7) & !7;
    }
}

impl BitReader for SliceBitReader<'_> {
    type Error = ();

    fn peek(&self, bits: u8) -> Option<u16> {
        let count = usize::from(bits);
        if count > 16 {
            return None;
        }
        let end = self.bit.checked_add(count)?;
        if end > self.data.len().checked_mul(8)? {
            return None;
        }
        let mut value = 0u16;
        for position in self.bit..end {
            let byte = self.data[position / 8];
            let bit = (byte >> (7 - position % 8)) & 1;
            value = (value << 1) | u16::from(bit);
        }
        Some(value)
    }

    fn consume(&mut self, bits: u8) -> Result<(), Self::Error> {
        let end = self.bit.checked_add(usize::from(bits)).ok_or(())?;
        if end > self.data.len().checked_mul(8).ok_or(())? {
            return Err(());
        }
        self.bit = end;
        Ok(())
    }

    fn bits_to_byte_boundary(&self) -> u8 {
        ((8 - (self.bit % 8)) % 8) as u8
    }
}

fn decode_ccitt1d_run(
    reader: &mut SliceBitReader<'_>,
    color: fax::Color,
) -> Result<u32, TiffError> {
    let mut total = 0u32;
    loop {
        let part = match color {
            fax::Color::White => fax::maps::white::decode(reader),
            fax::Color::Black => fax::maps::black::decode(reader),
        }
        .ok_or(TiffError::Compression("invalid CCITT 1D run code"))?;
        let part = u32::from(part);
        total = total
            .checked_add(part)
            .ok_or(TiffError::Compression("CCITT 1D run length overflow"))?;
        if part < 64 {
            return Ok(total);
        }
    }
}

fn decode_ccitt1d_rows(data: &[u8], width: usize, rows: usize) -> Result<Vec<u8>, TiffError> {
    let total = width
        .checked_mul(rows)
        .ok_or(TiffError::Compression("CCITT 1D output size overflow"))?;
    let mut output = vec![0u8; total];
    let mut reader = SliceBitReader::new(data);
    for row in 0..rows {
        let mut x = 0usize;
        let mut color = fax::Color::White;
        while x < width {
            let run = usize::try_from(decode_ccitt1d_run(&mut reader, color)?)
                .map_err(|_| TiffError::Compression("CCITT 1D run length overflow"))?;
            let end = x
                .checked_add(run)
                .ok_or(TiffError::Compression("CCITT 1D row position overflow"))?;
            if end > width {
                return Err(TiffError::Compression(
                    "CCITT 1D run extends past the row width",
                ));
            }
            let value = match color {
                fax::Color::White => 255u8,
                fax::Color::Black => 0u8,
            };
            for pixel in &mut output[row * width + x..row * width + end] {
                *pixel = value;
            }
            x = end;
            color = match color {
                fax::Color::White => fax::Color::Black,
                fax::Color::Black => fax::Color::White,
            };
        }
        reader.align_byte();
    }
    Ok(output)
}

fn write_g3_run(
    writer: &mut fax::VecWriter,
    color: fax::Color,
    mut count: u32,
) -> Result<(), TiffError> {
    let table: &[(u16, fax::Bits)] = match color {
        fax::Color::White => &fax::maps::white::ENTRIES,
        fax::Color::Black => &fax::maps::black::ENTRIES,
    };
    let write_entry = |writer: &mut fax::VecWriter, index: usize| -> Result<(), TiffError> {
        let (_, bits) = table[index];
        writer
            .write(bits)
            .map_err(|_| TiffError::Compression("Group 3 encoding failed"))
    };
    while count >= 2560 {
        write_entry(writer, 103)?;
        count -= 2560;
    }
    if count >= 64 {
        let major = count & !63;
        let index = 63
            + usize::try_from(major / 64)
                .map_err(|_| TiffError::Compression("Group 3 run too long"))?;
        write_entry(writer, index)?;
        count -= major;
    }
    write_entry(writer, count as usize)?;
    Ok(())
}

pub(crate) fn encode_fax_image(
    compression: TiffCompression,
    pixels: &[u8],
    width: u32,
    rows: u32,
) -> Result<Vec<u8>, TiffError> {
    let width_usize = usize::try_from(width)
        .map_err(|_| TiffError::Compression("fax width does not fit in memory"))?;
    let rows_usize = usize::try_from(rows)
        .map_err(|_| TiffError::Compression("fax height does not fit in memory"))?;
    let total = width_usize
        .checked_mul(rows_usize)
        .ok_or(TiffError::Compression("fax input size overflow"))?;
    if pixels.len() != total {
        return Err(TiffError::Compression("fax input size mismatch"));
    }
    match compression {
        TiffCompression::CcittGroup4 => {
            let mut encoder = fax::encoder::Encoder::new(fax::VecWriter::new());
            for row in 0..rows_usize {
                let row_slice = &pixels[row * width_usize..(row + 1) * width_usize];
                let pels = row_slice.iter().map(|&value| {
                    if value >= 128 {
                        fax::Color::White
                    } else {
                        fax::Color::Black
                    }
                });
                encoder
                    .encode_line(pels, width)
                    .map_err(|_| TiffError::Compression("Group 4 encoding failed"))?;
            }
            let writer = encoder
                .finish()
                .map_err(|_| TiffError::Compression("Group 4 encoding failed"))?;
            Ok(writer.finish())
        }
        TiffCompression::Ccitt1D => {
            let mut writer = fax::VecWriter::new();
            for row in 0..rows_usize {
                let row_slice = &pixels[row * width_usize..(row + 1) * width_usize];
                let mut current = fax::Color::White;
                let mut run: u32 = 0;
                for &value in row_slice {
                    let color = if value >= 128 {
                        fax::Color::White
                    } else {
                        fax::Color::Black
                    };
                    if color == current {
                        run = run
                            .checked_add(1)
                            .ok_or(TiffError::Compression("CCITT 1D run overflow"))?;
                    } else {
                        write_g3_run(&mut writer, current, run)?;
                        current = color;
                        run = 1;
                    }
                }
                write_g3_run(&mut writer, current, run)?;
                writer.pad();
            }
            Ok(writer.finish())
        }
        TiffCompression::CcittGroup3 => {
            let mut writer = fax::VecWriter::new();
            let eol = fax::maps::EOL;
            writer
                .write(eol)
                .map_err(|_| TiffError::Compression("Group 3 encoding failed"))?;
            for row in 0..rows_usize {
                let row_slice = &pixels[row * width_usize..(row + 1) * width_usize];
                let mut current = fax::Color::White;
                let mut run: u32 = 0;
                for &value in row_slice {
                    let color = if value >= 128 {
                        fax::Color::White
                    } else {
                        fax::Color::Black
                    };
                    if color == current {
                        run = run
                            .checked_add(1)
                            .ok_or(TiffError::Compression("Group 3 run overflow"))?;
                    } else {
                        write_g3_run(&mut writer, current, run)?;
                        current = color;
                        run = 1;
                    }
                }
                write_g3_run(&mut writer, current, run)?;
                writer
                    .write(eol)
                    .map_err(|_| TiffError::Compression("Group 3 encoding failed"))?;
            }
            for _ in 0..5 {
                writer
                    .write(eol)
                    .map_err(|_| TiffError::Compression("Group 3 encoding failed"))?;
            }
            Ok(writer.finish())
        }
        _ => Err(TiffError::Unsupported("compression is not a fax codec")),
    }
}
