use c41_engine::color::{
    ColorError, D50_XYZ, DataSpace, IccProfile, NamedSpace, Pcs, TransferCurve, WORKING_SPACE,
    is_in_gamut, transform_between, working_in_icc_gamut, write_named_icc,
};
use c41_engine::settings::RenderingIntent;

fn approx(actual: f64, expected: f64, tolerance: f64, context: &str) {
    let difference = (actual - expected).abs();
    assert!(
        difference <= tolerance,
        "{context}: actual {actual}, expected {expected}, difference {difference} exceeds {tolerance}"
    );
}

fn assert_rgb_close(actual: [f32; 3], expected: [f64; 3], tolerance: f32, context: &str) {
    for (index, value) in actual.iter().enumerate() {
        let difference = (f64::from(*value) - expected[index]).abs();
        assert!(
            difference <= f64::from(tolerance),
            "{context} channel {index}: actual {value}, expected {}, difference {difference}",
            expected[index]
        );
    }
}

fn mat_vec(matrix: [[f64; 3]; 3], vector: [f64; 3]) -> [f64; 3] {
    [
        matrix[0][0] * vector[0] + matrix[0][1] * vector[1] + matrix[0][2] * vector[2],
        matrix[1][0] * vector[0] + matrix[1][1] * vector[1] + matrix[1][2] * vector[2],
        matrix[2][0] * vector[0] + matrix[2][1] * vector[1] + matrix[2][2] * vector[2],
    ]
}

fn mat_mul(left: [[f64; 3]; 3], right: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0f64; 3]; 3];
    for (row, row_values) in out.iter_mut().enumerate() {
        for (column, value) in row_values.iter_mut().enumerate() {
            *value = (0..3)
                .map(|index| left[row][index] * right[index][column])
                .sum();
        }
    }
    out
}

fn xyz_to_working(xyz: [f64; 3]) -> [f64; 3] {
    mat_vec(WORKING_SPACE.xyz_d50_to_rgb(), xyz)
}

fn working_to_xyz(working: [f64; 3]) -> [f64; 3] {
    mat_vec(WORKING_SPACE.rgb_to_xyz_d50(), working)
}

fn lab_forward(value: f64) -> f64 {
    let delta = 6.0 / 29.0;
    if value > delta * delta * delta {
        value.cbrt()
    } else {
        value / (3.0 * delta * delta) + 4.0 / 29.0
    }
}

fn lab_inverse(value: f64) -> f64 {
    let delta = 6.0 / 29.0;
    if value > delta {
        value * value * value
    } else {
        3.0 * delta * delta * (value - 4.0 / 29.0)
    }
}

fn lab_to_xyz(lab: [f64; 3]) -> [f64; 3] {
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;
    [
        lab_inverse(fx) * D50_XYZ[0],
        lab_inverse(fy) * D50_XYZ[1],
        lab_inverse(fz) * D50_XYZ[2],
    ]
}

fn xyz_to_lab(xyz: [f64; 3]) -> [f64; 3] {
    let fx = lab_forward(xyz[0] / D50_XYZ[0]);
    let fy = lab_forward(xyz[1] / D50_XYZ[1]);
    let fz = lab_forward(xyz[2] / D50_XYZ[2]);
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn normalized_lab(lab: [f64; 3]) -> [f64; 3] {
    [
        lab[0] / 100.0,
        (lab[1] + 128.0) / 255.0,
        (lab[2] + 128.0) / 255.0,
    ]
}

fn decode_normalized_lab(normalized: [f64; 3]) -> [f64; 3] {
    [
        normalized[0] * 100.0,
        normalized[1] * 255.0 - 128.0,
        normalized[2] * 255.0 - 128.0,
    ]
}

fn push_u16(buffer: &mut Vec<u8>, value: u16) {
    buffer.extend_from_slice(&value.to_be_bytes());
}

fn push_u32(buffer: &mut Vec<u8>, value: u32) {
    buffer.extend_from_slice(&value.to_be_bytes());
}

fn push_s15f16(buffer: &mut Vec<u8>, value: f64) {
    let scaled = (value * 65536.0).round();
    let clamped = scaled.clamp(i32::MIN as f64, i32::MAX as f64) as i32;
    buffer.extend_from_slice(&clamped.to_be_bytes());
}

fn s15f16_bytes(value: f64) -> [u8; 4] {
    let mut buffer = Vec::with_capacity(4);
    push_s15f16(&mut buffer, value);
    [buffer[0], buffer[1], buffer[2], buffer[3]]
}

fn write_u32_at(buffer: &mut [u8], offset: usize, value: u32) {
    buffer[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}

fn write_u16_at(buffer: &mut [u8], offset: usize, value: u16) {
    buffer[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
}

fn align4(value: usize) -> usize {
    (value + 3) & !3
}

fn tag_xyz(values: [f64; 3]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(20);
    payload.extend_from_slice(b"XYZ ");
    payload.extend_from_slice(&[0; 4]);
    for value in values {
        push_s15f16(&mut payload, value);
    }
    payload
}

fn tag_chad(matrix: [[f64; 3]; 3]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"sf32");
    payload.extend_from_slice(&[0; 4]);
    for row in matrix {
        for value in row {
            push_s15f16(&mut payload, value);
        }
    }
    payload
}

fn tag_text(text: &str) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"text");
    payload.extend_from_slice(&[0; 4]);
    payload.extend_from_slice(text.as_bytes());
    payload.push(0);
    payload
}

fn tag_desc_v2(name: &str) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"desc");
    payload.extend_from_slice(&[0; 4]);
    push_u32(&mut payload, name.len() as u32 + 1);
    payload.extend_from_slice(name.as_bytes());
    payload.push(0);
    push_u32(&mut payload, 0);
    push_u32(&mut payload, 0);
    push_u16(&mut payload, 0);
    payload.push(0);
    payload.extend_from_slice(&[0; 67]);
    payload
}

fn tag_mluc(name: &str) -> Vec<u8> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let mut payload = Vec::new();
    payload.extend_from_slice(b"mluc");
    payload.extend_from_slice(&[0; 4]);
    push_u32(&mut payload, 1);
    push_u32(&mut payload, 12);
    payload.extend_from_slice(b"enUS");
    push_u32(&mut payload, (units.len() * 2) as u32);
    push_u32(&mut payload, 28);
    for unit in units {
        push_u16(&mut payload, unit);
    }
    payload
}

fn tag_curve_identity() -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"curv");
    payload.extend_from_slice(&[0; 4]);
    push_u32(&mut payload, 0);
    payload
}

fn tag_curve_gamma(gamma: f64) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"curv");
    payload.extend_from_slice(&[0; 4]);
    push_u32(&mut payload, 1);
    push_u16(&mut payload, (gamma * 256.0).round() as u16);
    payload
}

fn tag_curve_table(values: &[f64]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"curv");
    payload.extend_from_slice(&[0; 4]);
    push_u32(&mut payload, values.len() as u32);
    for value in values {
        push_u16(&mut payload, (value * 65535.0).round() as u16);
    }
    payload
}

fn tag_para(function_type: u8, params: &[f64]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"para");
    payload.extend_from_slice(&[0; 4]);
    push_u16(&mut payload, u16::from(function_type));
    push_u16(&mut payload, 0);
    for parameter in params {
        push_s15f16(&mut payload, *parameter);
    }
    payload
}

fn build_icc(
    version: u8,
    minor: u8,
    data_space: &[u8; 4],
    pcs: &[u8; 4],
    mut tags: Vec<([u8; 4], Vec<u8>)>,
) -> Vec<u8> {
    tags.sort_by_key(|(signature, _)| *signature);
    for (_, payload) in &mut tags {
        while !payload.len().is_multiple_of(4) {
            payload.push(0);
        }
    }
    let table_end = 128 + 4 + tags.len() * 12;
    let mut offset = align4(table_end);
    let mut entries = Vec::new();
    for (signature, payload) in &tags {
        entries.push((*signature, offset, payload.len()));
        offset += payload.len();
    }
    let total = offset;
    let mut output = vec![0u8; total];
    write_u32_at(&mut output, 0, total as u32);
    output[8] = version;
    output[9] = minor << 4;
    output[12..16].copy_from_slice(b"mntr");
    output[16..20].copy_from_slice(data_space);
    output[20..24].copy_from_slice(pcs);
    write_u16_at(&mut output, 24, 2026);
    write_u16_at(&mut output, 26, 1);
    write_u16_at(&mut output, 28, 1);
    output[36..40].copy_from_slice(b"acsp");
    output[64..68].copy_from_slice(&0u32.to_be_bytes());
    output[68..72].copy_from_slice(&s15f16_bytes(D50_XYZ[0]));
    output[72..76].copy_from_slice(&s15f16_bytes(D50_XYZ[1]));
    output[76..80].copy_from_slice(&s15f16_bytes(D50_XYZ[2]));
    write_u32_at(&mut output, 128, entries.len() as u32);
    for (index, (signature, tag_offset, size)) in entries.iter().enumerate() {
        let entry = 132 + index * 12;
        output[entry..entry + 4].copy_from_slice(signature);
        write_u32_at(&mut output, entry + 4, *tag_offset as u32);
        write_u32_at(&mut output, entry + 8, *size as u32);
    }
    for ((_, payload), (_, tag_offset, _)) in tags.iter().zip(entries.iter()) {
        output[*tag_offset..*tag_offset + payload.len()].copy_from_slice(payload);
    }
    output
}

fn build_rgb_matrix_profile(
    version: u8,
    matrix: [[f64; 3]; 3],
    trcs: [Vec<u8>; 3],
    white: [f64; 3],
    name: &str,
) -> Vec<u8> {
    let description = if version == 4 {
        tag_mluc(name)
    } else {
        tag_desc_v2(name)
    };
    let copyright = if version == 4 {
        tag_mluc("Copyright C-41 test")
    } else {
        tag_text("Copyright C-41 test")
    };
    let tags = vec![
        (*b"desc", description),
        (*b"cprt", copyright),
        (*b"wtpt", tag_xyz(white)),
        (*b"bkpt", tag_xyz([0.0, 0.0, 0.0])),
        (
            *b"chad",
            tag_chad([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
        ),
        (
            *b"rXYZ",
            tag_xyz([matrix[0][0], matrix[1][0], matrix[2][0]]),
        ),
        (
            *b"gXYZ",
            tag_xyz([matrix[0][1], matrix[1][1], matrix[2][1]]),
        ),
        (
            *b"bXYZ",
            tag_xyz([matrix[0][2], matrix[1][2], matrix[2][2]]),
        ),
        (*b"rTRC", trcs[0].clone()),
        (*b"gTRC", trcs[1].clone()),
        (*b"bTRC", trcs[2].clone()),
    ];
    build_icc(version, 0, b"RGB ", b"XYZ ", tags)
}

fn build_rgb_lut_profile(
    version: u8,
    pcs: &[u8; 4],
    extra_tags: Vec<([u8; 4], Vec<u8>)>,
) -> Vec<u8> {
    let mut tags = vec![
        (*b"desc", tag_desc_v2("Synthetic LUT profile")),
        (*b"cprt", tag_text("Copyright C-41 test")),
        (*b"wtpt", tag_xyz(D50_XYZ)),
        (
            *b"chad",
            tag_chad([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
        ),
    ];
    tags.extend(extra_tags);
    build_icc(version, 0, b"RGB ", pcs, tags)
}

fn clut_3d(grid: usize, map: impl Fn(usize, usize, usize) -> [f64; 3]) -> Vec<f64> {
    let mut values = Vec::with_capacity(grid * grid * grid * 3);
    for first in 0..grid {
        for second in 0..grid {
            for third in 0..grid {
                values.extend_from_slice(&map(first, second, third));
            }
        }
    }
    values
}

fn mft2_bytes(
    input_channels: u8,
    output_channels: u8,
    grid: u8,
    matrix: [[f64; 3]; 3],
    input_tables: &[Vec<f64>],
    clut: &[f64],
    output_tables: &[Vec<f64>],
) -> Vec<u8> {
    assert_eq!(usize::from(input_channels), input_tables.len());
    assert_eq!(usize::from(output_channels), output_tables.len());
    let input_entries = input_tables[0].len() as u16;
    let output_entries = output_tables[0].len() as u16;
    let mut payload = Vec::new();
    payload.extend_from_slice(b"mft2");
    payload.extend_from_slice(&[0; 4]);
    payload.push(input_channels);
    payload.push(output_channels);
    payload.push(grid);
    payload.push(0);
    for row in matrix {
        for value in row {
            push_s15f16(&mut payload, value);
        }
    }
    push_u16(&mut payload, input_entries);
    push_u16(&mut payload, output_entries);
    for table in input_tables {
        for value in table {
            push_u16(&mut payload, (value * 65535.0).round() as u16);
        }
    }
    for value in clut {
        push_u16(&mut payload, (value * 65535.0).round() as u16);
    }
    for table in output_tables {
        for value in table {
            push_u16(&mut payload, (value * 65535.0).round() as u16);
        }
    }
    payload
}

fn mft1_bytes(
    input_channels: u8,
    output_channels: u8,
    grid: u8,
    matrix: [[f64; 3]; 3],
    input_tables: &[Vec<f64>],
    clut: &[f64],
    output_tables: &[Vec<f64>],
) -> Vec<u8> {
    assert_eq!(usize::from(input_channels), input_tables.len());
    assert_eq!(usize::from(output_channels), output_tables.len());
    let mut payload = Vec::new();
    payload.extend_from_slice(b"mft1");
    payload.extend_from_slice(&[0; 4]);
    payload.push(input_channels);
    payload.push(output_channels);
    payload.push(grid);
    payload.push(0);
    for row in matrix {
        for value in row {
            push_s15f16(&mut payload, value);
        }
    }
    for table in input_tables {
        assert_eq!(table.len(), 256);
        for value in table {
            payload.push((value * 255.0).round() as u8);
        }
    }
    for value in clut {
        payload.push((value * 255.0).round() as u8);
    }
    for table in output_tables {
        assert_eq!(table.len(), 256);
        for value in table {
            payload.push((value * 255.0).round() as u8);
        }
    }
    payload
}

fn curves_section(curves: &[Vec<u8>]) -> Vec<u8> {
    let mut section = Vec::new();
    for curve in curves {
        while !section.len().is_multiple_of(4) {
            section.push(0);
        }
        section.extend_from_slice(curve);
    }
    section
}

fn clut_section(input_channels: usize, grid: &[u8], width: u8, values: &[f64]) -> Vec<u8> {
    let mut section = vec![0u8; 20];
    for (index, points) in grid.iter().enumerate().take(input_channels) {
        section[index] = *points;
    }
    section[16] = width;
    for value in values {
        if width == 2 {
            push_u16(&mut section, (value * 65535.0).round() as u16);
        } else {
            section.push((value * 255.0).round() as u8);
        }
    }
    section
}

fn append_section(payload: &mut Vec<u8>, section: &[u8]) -> usize {
    while !payload.len().is_multiple_of(4) {
        payload.push(0);
    }
    let offset = payload.len();
    payload.extend_from_slice(section);
    offset
}

#[allow(clippy::too_many_arguments)]
fn multi_lut_bytes(
    a_to_b: bool,
    input_channels: u8,
    output_channels: u8,
    a_curves: Option<&[Vec<u8>]>,
    b_curves: &[Vec<u8>],
    m_curves: Option<&[Vec<u8>]>,
    matrix: Option<[f64; 12]>,
    clut: Option<(&[u8], u8, &[f64])>,
) -> Vec<u8> {
    let mut payload = vec![0u8; 32];
    payload[0..4].copy_from_slice(if a_to_b { b"mAB " } else { b"mBA " });
    payload[8] = input_channels;
    payload[9] = output_channels;
    let b_offset = append_section(&mut payload, &curves_section(b_curves));
    write_u32_at(&mut payload, 12, b_offset as u32);
    if let (Some(matrix), Some(m_curves)) = (matrix, m_curves) {
        let m_offset = append_section(&mut payload, &curves_section(m_curves));
        write_u32_at(&mut payload, 20, m_offset as u32);
        let mut matrix_bytes = Vec::with_capacity(48);
        for value in matrix {
            push_s15f16(&mut matrix_bytes, value);
        }
        let matrix_offset = append_section(&mut payload, &matrix_bytes);
        write_u32_at(&mut payload, 16, matrix_offset as u32);
    }
    if let (Some((grid, width, values)), Some(a_curves)) = (clut, a_curves) {
        let clut_offset = append_section(
            &mut payload,
            &clut_section(usize::from(input_channels), grid, width, values),
        );
        write_u32_at(&mut payload, 24, clut_offset as u32);
        let a_offset = append_section(&mut payload, &curves_section(a_curves));
        write_u32_at(&mut payload, 28, a_offset as u32);
    }
    payload
}

fn find_tag_entry(profile: &[u8], signature: &[u8; 4]) -> usize {
    let count =
        u32::from_be_bytes([profile[128], profile[129], profile[130], profile[131]]) as usize;
    for index in 0..count {
        let entry = 132 + index * 12;
        if &profile[entry..entry + 4] == signature {
            return entry;
        }
    }
    panic!("tag not found");
}

fn prophoto_matrix() -> [[f64; 3]; 3] {
    NamedSpace::ProPhoto.rgb_to_xyz_d50()
}

fn identity_matrix() -> [[f64; 3]; 3] {
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
}

fn expected_parametric(function_type: u8, params: &[f64], x: f64) -> f64 {
    match function_type {
        0 => x.powf(params[0]),
        1 => {
            if x >= -params[2] / params[1] {
                (params[1] * x + params[2]).powf(params[0])
            } else {
                0.0
            }
        }
        2 => {
            if x >= -params[2] / params[1] {
                (params[1] * x + params[2]).powf(params[0]) + params[3]
            } else {
                params[3]
            }
        }
        3 => {
            if x >= params[4] {
                (params[1] * x + params[2]).powf(params[0])
            } else {
                params[3] * x
            }
        }
        4 => {
            if x >= params[4] {
                (params[1] * x + params[2]).powf(params[0]) + params[5]
            } else {
                params[3] * x + params[6]
            }
        }
        _ => unreachable!("unsupported test curve type"),
    }
}

#[test]
fn named_space_metadata_and_matrices_are_consistent() {
    let spaces = [
        NamedSpace::Srgb,
        NamedSpace::AdobeRgb,
        NamedSpace::ProPhoto,
        NamedSpace::Rec2020,
        NamedSpace::DisplayP3,
    ];
    for space in spaces {
        assert!(!space.name().is_empty());
        let white = space.white_point_xy();
        assert!(white.iter().all(|value| value.is_finite()));
        let primaries = space.primaries_xy();
        for primary in primaries {
            assert!(primary.iter().all(|value| value.is_finite()));
        }
        let forward = space.rgb_to_xyz_d50();
        let inverse = space.xyz_d50_to_rgb();
        let product = mat_mul(forward, inverse);
        let identity = identity_matrix();
        for row in 0..3 {
            for column in 0..3 {
                approx(
                    product[row][column],
                    identity[row][column],
                    1e-9,
                    "matrix inverse",
                );
            }
        }
        let white_xyz = mat_vec(forward, [1.0, 1.0, 1.0]);
        for channel in 0..3 {
            approx(
                white_xyz[channel],
                D50_XYZ[channel],
                5e-7,
                "white point maps to D50",
            );
        }
        assert_eq!(WORKING_SPACE, NamedSpace::ProPhoto);
        let working = space.encoded_to_working([1.0, 1.0, 1.0]);
        assert_rgb_close(working, [1.0, 1.0, 1.0], 5e-6, "white to working");
        let encoded = space.working_to_encoded([1.0, 1.0, 1.0]);
        assert_rgb_close(encoded, [1.0, 1.0, 1.0], 5e-6, "working white to encoded");
    }
    assert_eq!(NamedSpace::ProPhoto.trc(), TransferCurve::Gamma(1.8));
    assert_eq!(
        NamedSpace::AdobeRgb.trc(),
        TransferCurve::Gamma(563.0 / 256.0)
    );
    assert_eq!(NamedSpace::Rec2020.trc(), TransferCurve::Gamma(2.4));
    assert_eq!(NamedSpace::Srgb.trc(), TransferCurve::Srgb);
    assert_eq!(NamedSpace::DisplayP3.trc(), TransferCurve::Srgb);
}

#[test]
fn named_space_cross_conversion_matches_matrix_math() {
    let red = NamedSpace::Srgb.encoded_to_working([1.0, 0.0, 0.0]);
    let srgb_matrix = NamedSpace::Srgb.rgb_to_xyz_d50();
    let expected_working = xyz_to_working(mat_vec(srgb_matrix, [1.0, 0.0, 0.0]));
    assert_rgb_close(red, expected_working, 5e-6, "sRGB red to working");
    let back = NamedSpace::Srgb.working_to_encoded(red);
    assert_rgb_close(back, [1.0, 0.0, 0.0], 5e-6, "sRGB red roundtrip");

    let sample = [0.42, 0.73, 0.18];
    let working = NamedSpace::DisplayP3.encoded_to_working(sample);
    let back = NamedSpace::DisplayP3.working_to_encoded(working);
    assert_rgb_close(back, sample.map(f64::from), 5e-5, "P3 roundtrip");

    let direct_linear = NamedSpace::Srgb.working_to_linear(red);
    let decoded = TransferCurve::Srgb
        .decode_f32([1.0, 0.0, 0.0])
        .expect("sRGB decode");
    assert_rgb_close(direct_linear, decoded.map(f64::from), 5e-5, "linear helper");

    let extended = [1.2f32, -0.1f32, 0.5f32];
    let extended_working = NamedSpace::Srgb.linear_to_working(extended);
    let extended_back = NamedSpace::Srgb.working_to_linear(extended_working);
    assert_rgb_close(
        extended_back,
        extended.map(f64::from),
        5e-5,
        "linear preserves range",
    );
    let clamped_back = NamedSpace::Srgb.working_to_encoded(extended_working);
    let expected_middle = TransferCurve::Srgb.from_linear(0.5).expect("sRGB encode");
    assert_rgb_close(
        clamped_back,
        [1.0, 0.0, expected_middle],
        5e-5,
        "encoding clamps",
    );
}

#[test]
fn transfer_curves_cover_srgb_gamma_table_and_parametric_types() {
    let srgb = TransferCurve::Srgb;
    approx(srgb.to_linear(0.0).unwrap(), 0.0, 0.0, "sRGB zero");
    approx(srgb.to_linear(1.0).unwrap(), 1.0, 1e-12, "sRGB one");
    approx(
        srgb.to_linear(0.04045).unwrap(),
        0.04045 / 12.92,
        1e-15,
        "sRGB threshold linear",
    );
    approx(
        srgb.to_linear(0.5).unwrap(),
        0.21404114,
        1e-7,
        "sRGB mid decode",
    );
    approx(
        srgb.from_linear(0.5).unwrap(),
        0.73535698,
        1e-7,
        "sRGB mid encode",
    );
    approx(
        srgb.from_linear(0.0031308).unwrap(),
        0.0031308 * 12.92,
        1e-15,
        "sRGB inverse threshold",
    );
    for value in [0.0, 0.02, 0.04045, 0.2, 0.5, 0.9, 1.0] {
        let linear = srgb.to_linear(value).unwrap();
        let roundtrip = srgb.from_linear(linear).unwrap();
        approx(roundtrip, value, 1e-7, "sRGB roundtrip");
    }
    let linear = TransferCurve::Linear;
    approx(
        linear.to_linear(-0.25).unwrap(),
        -0.25,
        0.0,
        "linear negative",
    );
    approx(linear.from_linear(2.5).unwrap(), 2.5, 0.0, "linear high");

    let gamma = TransferCurve::gamma(2.2).unwrap();
    approx(
        gamma.to_linear(0.5).unwrap(),
        0.5f64.powf(2.2),
        1e-12,
        "gamma decode",
    );
    approx(
        gamma.from_linear(0.25).unwrap(),
        0.25f64.powf(1.0 / 2.2),
        1e-12,
        "gamma encode",
    );
    assert!(matches!(gamma.to_linear(-0.1), Err(ColorError::Domain(_))));
    assert!(TransferCurve::gamma(0.0).is_err());
    assert!(matches!(
        srgb.to_linear(f64::NAN),
        Err(ColorError::Numerical(_))
    ));

    let table = TransferCurve::table(vec![0.0, 0.25, 1.0]).unwrap();
    approx(table.to_linear(0.25).unwrap(), 0.125, 1e-12, "table interp");
    approx(
        table.to_linear(-1.0).unwrap(),
        0.0,
        0.0,
        "table lower clamp",
    );
    approx(table.to_linear(2.0).unwrap(), 1.0, 0.0, "table upper clamp");
    approx(
        table.from_linear(0.125).unwrap(),
        0.25,
        1e-12,
        "table inverse",
    );
    approx(
        table.from_linear(-1.0).unwrap(),
        0.0,
        0.0,
        "inverse lower clamp",
    );
    approx(
        table.from_linear(2.0).unwrap(),
        1.0,
        0.0,
        "inverse upper clamp",
    );
    assert!(TransferCurve::table(vec![0.0]).is_err());
    let descending = TransferCurve::table(vec![0.0, 1.0, 0.5]).unwrap();
    assert!(matches!(
        descending.from_linear(0.6),
        Err(ColorError::InvalidCurve(_))
    ));

    let samples = [0.0, 0.2, 0.5, 1.0];
    let table_values: Vec<f64> = (0..samples.len())
        .map(|index| index as f64 / (samples.len() - 1) as f64)
        .collect();
    let linear_table = TransferCurve::table(table_values).unwrap();
    for value in samples {
        approx(
            linear_table.to_linear(value).unwrap(),
            value,
            1e-12,
            "linear table",
        );
    }

    let parametric_cases: Vec<(u8, Vec<f64>)> = vec![
        (0, vec![2.2]),
        (1, vec![2.0, 1.0, 0.0]),
        (2, vec![2.0, 1.0, 0.0, 0.05]),
        (
            3,
            vec![2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045],
        ),
        (4, vec![1.8, 1.0, 0.0, 0.5, 0.5, 0.05, 0.02]),
    ];
    for (function_type, params) in parametric_cases {
        let curve = TransferCurve::parametric(function_type, &params).unwrap();
        for value in [0.0, 0.1, 0.25, 0.5, 0.8, 1.0] {
            let expected = expected_parametric(function_type, &params, value);
            if !(0.0..=1.0).contains(&expected) {
                continue;
            }
            let decoded = curve.to_linear(value).unwrap();
            approx(decoded, expected, 1e-7, "parametric decode");
            let encoded = curve.from_linear(decoded).unwrap();
            approx(encoded, value, 1e-6, "parametric inverse");
        }
    }
    assert!(TransferCurve::parametric(5, &[1.0]).is_err());
    assert!(TransferCurve::parametric(1, &[1.0, 1.0]).is_err());

    let mut pixels = vec![[0.0f32, 0.5, 1.0], [0.25, 0.75, 0.1]];
    let original = pixels.clone();
    srgb.decode_f32_slice(&mut pixels).unwrap();
    for (index, pixel) in pixels.iter().enumerate() {
        for channel in 0..3 {
            approx(
                f64::from(pixel[channel]),
                srgb.to_linear(f64::from(original[index][channel])).unwrap(),
                1e-6,
                "slice decode",
            );
        }
    }
    srgb.encode_f32_slice(&mut pixels).unwrap();
    for (index, pixel) in pixels.iter().enumerate() {
        for channel in 0..3 {
            approx(
                f64::from(pixel[channel]),
                f64::from(original[index][channel]),
                1e-5,
                "slice encode roundtrip",
            );
        }
    }
    let triplet = srgb.decode_f64([0.5, 0.0, 1.0]).unwrap();
    approx(triplet[0], srgb.to_linear(0.5).unwrap(), 0.0, "f64 decode");
    let encoded_f32 = srgb.encode_f32([0.5, 0.0, 1.0]).unwrap();
    approx(
        f64::from(encoded_f32[0]),
        srgb.from_linear(0.5).unwrap(),
        1e-6,
        "f32 encode",
    );
}

#[test]
fn generated_named_icc_profiles_parse_and_roundtrip() {
    for space in [
        NamedSpace::Srgb,
        NamedSpace::AdobeRgb,
        NamedSpace::ProPhoto,
        NamedSpace::Rec2020,
        NamedSpace::DisplayP3,
    ] {
        let bytes = write_named_icc(space);
        assert_eq!(bytes, space.write_icc_profile());
        let profile = IccProfile::parse(&bytes).expect("generated profile parses");
        assert_eq!(profile.version(), (2, 1));
        assert_eq!(profile.name(), Some(space.name()));
        assert_eq!(profile.data_space(), DataSpace::Rgb);
        assert_eq!(profile.pcs(), Pcs::Xyz);
        assert_eq!(profile.device_class(), *b"mntr");
        assert_eq!(profile.declared_size(), bytes.len());
        assert_eq!(profile.tag_count(), 11);
        for required in [
            b"desc", b"cprt", b"wtpt", b"chad", b"rXYZ", b"gXYZ", b"bXYZ", b"rTRC", b"gTRC",
            b"bTRC",
        ] {
            assert!(profile.has_tag(required), "missing required tag");
        }
        assert!(profile.has_tag(b"bkpt"));
        assert!(profile.has_tag(b"desc"));
        assert!(!profile.has_tag(b"gamt"));
        assert!(!profile.has_tag(b"bad!"));
        for (index, channel) in profile.illuminant().iter().enumerate() {
            approx(*channel, D50_XYZ[index], 2e-5, "header illuminant D50");
        }
        let white = profile.media_white_point().expect("wtpt");
        for (index, channel) in white.iter().enumerate() {
            approx(*channel, D50_XYZ[index], 2e-5, "media white D50");
        }
        assert_eq!(profile.media_black_point(), Some([0.0, 0.0, 0.0]));
        assert!(profile.chromatic_adaptation().is_some());
        assert!(profile.copyright().is_some());
        assert_eq!(profile.raw(), bytes.as_slice());
        let signatures = profile.tag_signatures();
        assert!(signatures.windows(2).all(|pair| pair[0] < pair[1]));

        let input = [0.86f32, 0.31, 0.12];
        let expected_working = space.encoded_to_working(input);
        let to_working = profile
            .to_working_transform(RenderingIntent::RelativeColorimetric, false)
            .expect("to working transform");
        let actual_working = to_working.transform(input).expect("transform");
        assert_rgb_close(
            actual_working,
            expected_working.map(f64::from),
            3e-4,
            "named profile to working",
        );
        let from_working = profile
            .from_working_transform(RenderingIntent::RelativeColorimetric, false)
            .expect("from working transform");
        let actual_encoded = from_working
            .transform(actual_working)
            .expect("encode transform");
        assert_rgb_close(
            actual_encoded,
            input.map(f64::from),
            3e-4,
            "named profile roundtrip",
        );
        assert_rgb_close(
            profile
                .to_working_transform(RenderingIntent::RelativeColorimetric, false)
                .unwrap()
                .transform([1.0, 1.0, 1.0])
                .unwrap(),
            [1.0, 1.0, 1.0],
            3e-4,
            "generated white to working",
        );

        let mut with_trailing = bytes.clone();
        with_trailing.extend_from_slice(&[0xAA; 17]);
        let parsed_trailing = IccProfile::parse(&with_trailing).expect("trailing bytes allowed");
        assert_eq!(parsed_trailing.declared_size(), bytes.len());
    }

    let srgb = IccProfile::parse(&write_named_icc(NamedSpace::Srgb)).unwrap();
    let adobe = IccProfile::parse(&write_named_icc(NamedSpace::AdobeRgb)).unwrap();
    let between =
        transform_between(&srgb, &adobe, RenderingIntent::RelativeColorimetric, false).unwrap();
    let sample = [0.9f32, 0.2, 0.4];
    let transformed = between.transform(sample).unwrap();
    let expected =
        NamedSpace::AdobeRgb.working_to_encoded(NamedSpace::Srgb.encoded_to_working(sample));
    assert_rgb_close(
        transformed,
        expected.map(f64::from),
        1e-3,
        "profile chain matches named chain",
    );
}

#[test]
fn synthetic_matrix_profiles_match_independent_math() {
    let matrix = [[0.55, 0.21, 0.12], [0.28, 0.63, 0.07], [0.04, 0.09, 0.71]];
    let table_values = [0.0, 0.2, 0.6, 1.0];
    let table_tag = tag_curve_table(&table_values);
    let profile_bytes = build_rgb_matrix_profile(
        2,
        matrix,
        [table_tag.clone(), table_tag.clone(), table_tag],
        D50_XYZ,
        "Synthetic table profile",
    );
    let profile = IccProfile::parse(&profile_bytes).expect("v2 profile parses");
    assert_eq!(profile.version(), (2, 0));
    assert_eq!(profile.name(), Some("Synthetic table profile"));
    assert_eq!(profile.media_black_point(), Some([0.0, 0.0, 0.0]));
    let transform = profile
        .to_working_transform(RenderingIntent::RelativeColorimetric, false)
        .unwrap();
    let input = [0.1f32, 0.4, 0.9];
    let decoded: [f64; 3] = std::array::from_fn(|index| {
        let x = f64::from(input[index]);
        let last = table_values.len() - 1;
        let position = x.clamp(0.0, 1.0) * last as f64;
        let lower = position.floor() as usize;
        if lower >= last {
            table_values[last]
        } else {
            let fraction = position - lower as f64;
            table_values[lower] * (1.0 - fraction) + table_values[lower + 1] * fraction
        }
    });
    let expected = xyz_to_working(mat_vec(matrix, decoded));
    assert_rgb_close(
        transform.transform(input).unwrap(),
        expected,
        2e-3,
        "v2 curv table matrix transform",
    );

    let parametric_cases: Vec<(u8, Vec<f64>)> = vec![
        (0, vec![2.2]),
        (1, vec![2.0, 1.0, 0.0]),
        (2, vec![1.5, 0.8, 0.1, 0.02]),
        (
            3,
            vec![2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045],
        ),
        (4, vec![1.8, 1.0, 0.0, 0.5, 0.5, 0.05, 0.02]),
    ];
    for (function_type, params) in parametric_cases {
        let curve = tag_para(function_type, &params);
        let bytes = build_rgb_matrix_profile(
            4,
            prophoto_matrix(),
            [curve.clone(), curve.clone(), curve],
            D50_XYZ,
            "Synthetic parametric profile",
        );
        let profile = IccProfile::parse(&bytes).expect("v4 profile parses");
        assert_eq!(profile.version(), (4, 0));
        assert_eq!(profile.name(), Some("Synthetic parametric profile"));
        let transform = profile
            .to_working_transform(RenderingIntent::RelativeColorimetric, false)
            .unwrap();
        let input = [0.2f32, 0.45, 0.7];
        let expected: [f64; 3] = std::array::from_fn(|index| {
            expected_parametric(function_type, &params, f64::from(input[index]))
        });
        assert_rgb_close(
            transform.transform(input).unwrap(),
            expected,
            3e-3,
            "v4 parametric transform",
        );
        let reverse = profile
            .from_working_transform(RenderingIntent::RelativeColorimetric, false)
            .unwrap();
        let working = expected;
        let encoded = reverse.transform([working[0] as f32, working[1] as f32, working[2] as f32]);
        assert_rgb_close(
            encoded.unwrap(),
            input.map(f64::from),
            3e-3,
            "v4 parametric inverse",
        );
    }

    let gray_bytes = build_icc(
        2,
        0,
        b"GRAY",
        b"XYZ ",
        vec![
            (*b"desc", tag_desc_v2("Synthetic gray")),
            (*b"cprt", tag_text("Copyright C-41 test")),
            (*b"wtpt", tag_xyz(D50_XYZ)),
            (*b"kTRC", tag_curve_gamma(2.2)),
        ],
    );
    let gray = IccProfile::parse(&gray_bytes).expect("gray profile parses");
    assert_eq!(gray.data_space(), DataSpace::Gray);
    assert_eq!(gray.pcs(), Pcs::Xyz);
    assert_eq!(gray.name(), Some("Synthetic gray"));
    let gray_transform = gray
        .to_working_transform(RenderingIntent::RelativeColorimetric, false)
        .unwrap();
    let gray_value = 0.5f32;
    let quantum_gamma = (2.2f64 * 256.0).round() / 256.0;
    let expected_value = f64::from(gray_value).powf(quantum_gamma);
    assert_rgb_close(
        gray_transform.transform([gray_value, 0.0, 0.0]).unwrap(),
        [expected_value, expected_value, expected_value],
        3e-3,
        "gray decode",
    );
    let gray_reverse = gray
        .from_working_transform(RenderingIntent::RelativeColorimetric, false)
        .unwrap();
    assert_rgb_close(
        gray_reverse.transform([expected_value as f32; 3]).unwrap(),
        [0.5, 0.5, 0.5],
        3e-3,
        "gray encode",
    );
}

#[test]
fn synthetic_mft1_and_mft2_luts_evaluate_with_lab_pcs() {
    let identity_tables = [vec![0.0, 1.0], vec![0.0, 1.0], vec![0.0, 1.0]];
    let clut_2 = {
        let mut values = Vec::new();
        for i0 in 0..2 {
            for i1 in 0..2 {
                for i2 in 0..2 {
                    values.extend_from_slice(&[
                        0.1 + 0.2 * i0 as f64 + 0.3 * i1 as f64 * i2 as f64,
                        i2 as f64,
                        1.0 - i0 as f64,
                    ]);
                }
            }
        }
        values
    };
    let mft2 = mft2_bytes(
        3,
        3,
        2,
        identity_matrix(),
        &identity_tables,
        &clut_2,
        &identity_tables,
    );
    let bytes = build_rgb_lut_profile(2, b"Lab ", vec![(*b"A2B0", mft2)]);
    let profile = IccProfile::parse(&bytes).expect("mft2 profile parses");
    let transform = profile
        .to_working_transform(RenderingIntent::Perceptual, false)
        .unwrap();
    let input = [0.25f32, 0.5, 0.75];
    let expected_normalized = [0.1 + 0.2 * 0.25 + 0.3 * 0.5 * 0.75, 0.75, 0.75];
    let expected_xyz = lab_to_xyz(decode_normalized_lab(expected_normalized));
    let expected_working = xyz_to_working(expected_xyz);
    assert_rgb_close(
        transform.transform(input).unwrap(),
        expected_working,
        2e-3,
        "mft2 Lab transform",
    );

    let clut_swap = clut_3d(2, |i0, i1, i2| [i2 as f64, i0 as f64, i1 as f64]);
    let mft2_dest = mft2_bytes(
        3,
        3,
        2,
        identity_matrix(),
        &identity_tables,
        &clut_swap,
        &identity_tables,
    );
    let bytes = build_rgb_lut_profile(4, b"Lab ", vec![(*b"B2A0", mft2_dest)]);
    let destination = IccProfile::parse(&bytes).expect("mft2 destination parses");
    let reverse = destination
        .from_working_transform(RenderingIntent::Perceptual, false)
        .unwrap();
    let working = [0.5f32, 0.5, 0.5];
    let working_xyz = working_to_xyz(working.map(f64::from));
    let lab_normalized = normalized_lab(xyz_to_lab(working_xyz));
    let expected_device = [lab_normalized[2], lab_normalized[0], lab_normalized[1]]
        .map(|value| value.clamp(0.0, 1.0));
    assert_rgb_close(
        reverse.transform(working).unwrap(),
        expected_device,
        2e-3,
        "mft2 B2A transform",
    );

    let input_tables_8: Vec<Vec<f64>> = (0..3)
        .map(|_| (0..256).map(|value| value as f64 / 255.0).collect())
        .collect();
    let output_tables_8 = input_tables_8.clone();
    let clut_8 = clut_3d(2, |i0, i1, i2| [i0 as f64, i1 as f64, i2 as f64]);
    let mft1 = mft1_bytes(
        3,
        3,
        2,
        identity_matrix(),
        &input_tables_8,
        &clut_8,
        &output_tables_8,
    );
    let bytes = build_rgb_lut_profile(2, b"Lab ", vec![(*b"A2B0", mft1)]);
    let profile = IccProfile::parse(&bytes).expect("mft1 profile parses");
    let transform = profile
        .to_working_transform(RenderingIntent::Perceptual, false)
        .unwrap();
    let normalized = [0.2f64, 0.4, 0.6];
    let expected_xyz = lab_to_xyz(decode_normalized_lab(normalized));
    assert_rgb_close(
        transform.transform([0.2, 0.4, 0.6]).unwrap(),
        xyz_to_working(expected_xyz),
        2e-3,
        "mft1 Lab transform",
    );

    let xyz_identity = mft2_bytes(
        3,
        3,
        2,
        identity_matrix(),
        &identity_tables,
        &clut_3d(2, |i0, i1, i2| [i0 as f64, i1 as f64, i2 as f64]),
        &identity_tables,
    );
    let bytes = build_rgb_lut_profile(2, b"XYZ ", vec![(*b"A2B0", xyz_identity)]);
    let profile = IccProfile::parse(&bytes).expect("XYZ mft2 profile parses");
    let transform = profile
        .to_working_transform(RenderingIntent::Perceptual, false)
        .unwrap();
    let input = [0.2f32, 0.4, 0.6];
    let scale = 65535.0 / 32768.0;
    let expected_xyz = [
        f64::from(input[0]) * scale,
        f64::from(input[1]) * scale,
        f64::from(input[2]) * scale,
    ];
    assert_rgb_close(
        transform.transform(input).unwrap(),
        xyz_to_working(expected_xyz),
        2e-3,
        "mft2 XYZ PCS scaling",
    );
}

#[test]
fn synthetic_mab_and_mba_luts_evaluate_all_stages() {
    let identity_curves = vec![
        tag_curve_identity(),
        tag_curve_identity(),
        tag_curve_identity(),
    ];
    let table_identity = vec![
        tag_curve_table(&[0.0, 0.5, 1.0]),
        tag_curve_table(&[0.0, 0.5, 1.0]),
        tag_curve_table(&[0.0, 0.5, 1.0]),
    ];
    let para_identity = vec![
        tag_para(0, &[1.0]),
        tag_para(0, &[1.0]),
        tag_para(0, &[1.0]),
    ];
    let swap_values = clut_3d(2, |i0, i1, i2| [i2 as f64, i0 as f64, i1 as f64]);
    let grid = [2u8, 2, 2];
    let offset_matrix = [1.0, 0.0, 0.0, 0.05, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let mab = multi_lut_bytes(
        true,
        3,
        3,
        Some(&table_identity),
        &para_identity,
        Some(&identity_curves),
        Some(offset_matrix),
        Some((&grid, 2, &swap_values)),
    );
    let bytes = build_rgb_lut_profile(4, b"Lab ", vec![(*b"A2B0", mab)]);
    let profile = IccProfile::parse(&bytes).expect("mAB profile parses");
    let transform = profile
        .to_working_transform(RenderingIntent::Perceptual, false)
        .unwrap();
    let input = [0.2f32, 0.4, 0.6];
    let swapped = [0.6f64, 0.2, 0.4];
    let expected_normalized = [swapped[0] + 0.05, swapped[1], swapped[2]];
    let expected_xyz = lab_to_xyz(decode_normalized_lab(expected_normalized));
    assert_rgb_close(
        transform.transform(input).unwrap(),
        xyz_to_working(expected_xyz),
        3e-3,
        "mAB transform",
    );

    let mba = multi_lut_bytes(
        false,
        3,
        3,
        Some(&identity_curves),
        &table_identity,
        Some(&para_identity),
        Some(offset_matrix),
        Some((&grid, 2, &swap_values)),
    );
    let bytes = build_rgb_lut_profile(4, b"Lab ", vec![(*b"B2A0", mba)]);
    let profile = IccProfile::parse(&bytes).expect("mBA profile parses");
    let reverse = profile
        .from_working_transform(RenderingIntent::Perceptual, false)
        .unwrap();
    let working = [0.5f32, 0.5, 0.5];
    let working_xyz = working_to_xyz(working.map(f64::from));
    let normalized = normalized_lab(xyz_to_lab(working_xyz));
    let after_matrix = [normalized[0] + 0.05, normalized[1], normalized[2]];
    let expected_device =
        [after_matrix[2], after_matrix[0], after_matrix[1]].map(|value| value.clamp(0.0, 1.0));
    assert_rgb_close(
        reverse.transform(working).unwrap(),
        expected_device,
        3e-3,
        "mBA transform",
    );
}

#[test]
fn rendering_intents_and_absolute_media_white_behave() {
    let identity_tables = [vec![0.0, 1.0], vec![0.0, 1.0], vec![0.0, 1.0]];
    let constant_clut = |values: [f64; 3]| {
        let mut clut = Vec::new();
        for _ in 0..8 {
            clut.extend_from_slice(&values);
        }
        clut
    };
    let make_mft2 = |values: [f64; 3]| {
        let clut = constant_clut(values);
        mft2_bytes(
            3,
            3,
            2,
            identity_matrix(),
            &identity_tables,
            &clut,
            &identity_tables,
        )
    };
    let bytes = build_rgb_lut_profile(
        4,
        b"Lab ",
        vec![
            (*b"A2B0", make_mft2([0.2, 0.4, 0.6])),
            (*b"A2B1", make_mft2([0.3, 0.4, 0.6])),
            (*b"A2B2", make_mft2([0.4, 0.4, 0.6])),
        ],
    );
    let profile = IccProfile::parse(&bytes).expect("intent profile parses");
    let cases = [
        (RenderingIntent::Perceptual, [0.2, 0.4, 0.6]),
        (RenderingIntent::RelativeColorimetric, [0.3, 0.4, 0.6]),
        (RenderingIntent::Saturation, [0.4, 0.4, 0.6]),
        (RenderingIntent::AbsoluteColorimetric, [0.3, 0.4, 0.6]),
    ];
    for (intent, normalized) in cases {
        let transform = profile.to_working_transform(intent, false).unwrap();
        let expected_xyz = lab_to_xyz(decode_normalized_lab(normalized));
        assert_rgb_close(
            transform.transform([0.1, 0.2, 0.3]).unwrap(),
            xyz_to_working(expected_xyz),
            3e-3,
            "intent tag selection",
        );
    }

    let source_white = [0.80, 0.90, 0.70];
    let destination_white = [0.90, 0.95, 0.75];
    let identity_para = [
        tag_para(0, &[1.0]),
        tag_para(0, &[1.0]),
        tag_para(0, &[1.0]),
    ];
    let source_bytes = build_rgb_matrix_profile(
        2,
        prophoto_matrix(),
        identity_para.clone(),
        source_white,
        "Source media",
    );
    let destination_bytes = build_rgb_matrix_profile(
        2,
        prophoto_matrix(),
        identity_para,
        destination_white,
        "Destination media",
    );
    let source = IccProfile::parse(&source_bytes).unwrap();
    let destination = IccProfile::parse(&destination_bytes).unwrap();

    let relative = source
        .to_working_transform(RenderingIntent::RelativeColorimetric, false)
        .unwrap();
    assert_rgb_close(
        relative.transform([1.0, 1.0, 1.0]).unwrap(),
        [1.0, 1.0, 1.0],
        2e-3,
        "relative white",
    );
    let absolute = source
        .to_working_transform(RenderingIntent::AbsoluteColorimetric, false)
        .unwrap();
    let expected_absolute_working = xyz_to_working(source_white);
    assert_rgb_close(
        absolute.transform([1.0, 1.0, 1.0]).unwrap(),
        expected_absolute_working,
        3e-3,
        "absolute source media white",
    );

    let between_relative = transform_between(
        &source,
        &destination,
        RenderingIntent::RelativeColorimetric,
        false,
    )
    .unwrap();
    assert_rgb_close(
        between_relative.transform([1.0, 1.0, 1.0]).unwrap(),
        [1.0, 1.0, 1.0],
        2e-3,
        "relative between white",
    );
    let between_absolute = transform_between(
        &source,
        &destination,
        RenderingIntent::AbsoluteColorimetric,
        false,
    )
    .unwrap();
    let scaled_xyz = [
        D50_XYZ[0] * source_white[0] / destination_white[0],
        D50_XYZ[1] * source_white[1] / destination_white[1],
        D50_XYZ[2] * source_white[2] / destination_white[2],
    ];
    let expected_between = xyz_to_working(scaled_xyz).map(|value| value.clamp(0.0, 1.0));
    assert_rgb_close(
        between_absolute.transform([1.0, 1.0, 1.0]).unwrap(),
        expected_between,
        3e-3,
        "absolute between media whites",
    );
}

#[test]
fn black_point_compensation_maps_blacks_and_preserves_white() {
    let source_curve = [
        tag_para(2, &[1.0, 1.0, 0.0, 0.1]),
        tag_para(2, &[1.0, 1.0, 0.0, 0.1]),
        tag_para(2, &[1.0, 1.0, 0.0, 0.1]),
    ];
    let destination_curve = [
        tag_para(2, &[1.0, 1.0, 0.0, 0.05]),
        tag_para(2, &[1.0, 1.0, 0.0, 0.05]),
        tag_para(2, &[1.0, 1.0, 0.0, 0.05]),
    ];
    let source_bytes = build_rgb_matrix_profile(
        2,
        prophoto_matrix(),
        source_curve,
        D50_XYZ,
        "Black point source",
    );
    let destination_bytes = build_rgb_matrix_profile(
        2,
        prophoto_matrix(),
        destination_curve,
        D50_XYZ,
        "Black point destination",
    );
    let source = IccProfile::parse(&source_bytes).unwrap();
    let destination = IccProfile::parse(&destination_bytes).unwrap();

    let no_bpc = source
        .to_working_transform(RenderingIntent::RelativeColorimetric, false)
        .unwrap();
    assert_rgb_close(
        no_bpc.transform([0.0, 0.0, 0.0]).unwrap(),
        [0.1, 0.1, 0.1],
        2e-3,
        "source black without bpc",
    );
    let with_bpc = source
        .to_working_transform(RenderingIntent::RelativeColorimetric, true)
        .unwrap();
    assert_rgb_close(
        with_bpc.transform([0.0, 0.0, 0.0]).unwrap(),
        [0.0, 0.0, 0.0],
        2e-3,
        "bpc maps source black to working black",
    );
    assert_rgb_close(
        with_bpc.transform([0.5, 0.5, 0.5]).unwrap(),
        [0.5 / 0.9; 3],
        2e-3,
        "bpc scales midtone",
    );
    let absolute_with_bpc = source
        .to_working_transform(RenderingIntent::AbsoluteColorimetric, true)
        .unwrap();
    assert_rgb_close(
        absolute_with_bpc.transform([0.0, 0.0, 0.0]).unwrap(),
        [0.1, 0.1, 0.1],
        2e-3,
        "bpc is ignored for absolute intent",
    );

    let between_without = transform_between(
        &source,
        &destination,
        RenderingIntent::RelativeColorimetric,
        false,
    )
    .unwrap();
    assert_rgb_close(
        between_without.transform([0.0, 0.0, 0.0]).unwrap(),
        [0.05, 0.05, 0.05],
        3e-3,
        "between black without bpc",
    );
    let between_with = transform_between(
        &source,
        &destination,
        RenderingIntent::RelativeColorimetric,
        true,
    )
    .unwrap();
    assert_rgb_close(
        between_with.transform([0.0, 0.0, 0.0]).unwrap(),
        [0.0, 0.0, 0.0],
        3e-3,
        "between bpc maps source black to destination black",
    );
    assert_rgb_close(
        between_with.transform([0.9, 0.9, 0.9]).unwrap(),
        [0.95, 0.95, 0.95],
        3e-3,
        "between bpc preserves PCS white",
    );
}

#[test]
fn gamut_checks_detect_out_of_gamut_colors() {
    assert!(is_in_gamut([1.0, 1.0, 1.0], NamedSpace::Srgb, 1e-4));
    assert!(is_in_gamut([0.0, 0.0, 0.0], NamedSpace::Srgb, 1e-4));
    let p3_red = NamedSpace::DisplayP3.encoded_to_working([1.0, 0.0, 0.0]);
    assert!(!is_in_gamut(p3_red, NamedSpace::Srgb, 1e-4));
    assert!(is_in_gamut(p3_red, NamedSpace::DisplayP3, 1e-4));
    assert!(is_in_gamut(p3_red, NamedSpace::Srgb, 10.0));
    assert!(!is_in_gamut([f32::NAN, 0.0, 0.0], NamedSpace::Srgb, 0.1));
    assert!(!is_in_gamut([1.0, 1.0, 1.0], NamedSpace::Srgb, -0.1));
    assert!(!NamedSpace::DisplayP3.is_in_gamut([1.0, 0.0, 0.0], NamedSpace::Srgb, 1e-4));

    let srgb_profile = IccProfile::parse(&write_named_icc(NamedSpace::Srgb)).unwrap();
    assert!(working_in_icc_gamut([1.0, 1.0, 1.0], &srgb_profile, 1e-3).unwrap());
    assert!(!srgb_profile.working_in_gamut(p3_red, 1e-3).unwrap());
    let transform = srgb_profile
        .from_working_transform(RenderingIntent::RelativeColorimetric, false)
        .unwrap();
    assert!(
        transform
            .working_in_destination_gamut([1.0, 1.0, 1.0], 1e-3)
            .unwrap()
    );
    assert!(
        !transform
            .working_in_destination_gamut(p3_red, 1e-3)
            .unwrap()
    );
    assert!(
        srgb_profile
            .to_working_transform(RenderingIntent::RelativeColorimetric, false)
            .unwrap()
            .working_in_destination_gamut([1.0, 1.0, 1.0], 1e-3)
            .is_err()
    );
}

#[test]
fn malformed_icc_profiles_return_bounded_errors() {
    let base = write_named_icc(NamedSpace::Srgb);
    assert!(IccProfile::parse(&base[..100]).is_err());
    let mut bad = base.clone();
    bad[36] = b'x';
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut bad = base.clone();
    write_u32_at(&mut bad, 0, (base.len() + 1) as u32);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut bad = base.clone();
    write_u32_at(&mut bad, 0, 64);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut bad = base.clone();
    bad[8] = 3;
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::UnsupportedIccVersion(3))
    ));

    let mut bad = base.clone();
    bad[16..20].copy_from_slice(b"CMYK");
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::UnsupportedColorSpace(_))
    ));

    let mut bad = base.clone();
    bad[20..24].copy_from_slice(b"RGB ");
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::UnsupportedPcs(_))
    ));

    let mut bad = base.clone();
    bad[12..16].copy_from_slice(b"xxxx");
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut bad = base.clone();
    write_u32_at(&mut bad, 128, u32::MAX);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut bad = base.clone();
    let count = u32::from_be_bytes([base[128], base[129], base[130], base[131]]);
    write_u32_at(&mut bad, 128, count + 100);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let entry = find_tag_entry(&base, b"rXYZ");
    let original_offset = u32::from_be_bytes([
        base[entry + 4],
        base[entry + 5],
        base[entry + 6],
        base[entry + 7],
    ]);
    let mut bad = base.clone();
    write_u32_at(&mut bad, entry + 4, base.len() as u32);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut bad = base.clone();
    write_u32_at(&mut bad, entry + 4, 0xFFFF_FFF0);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut bad = base.clone();
    write_u32_at(&mut bad, entry + 4, original_offset + 1);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let g_entry = find_tag_entry(&base, b"gXYZ");
    let mut bad = base.clone();
    bad[g_entry..g_entry + 4].copy_from_slice(b"rXYZ");
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut bad = base.clone();
    write_u32_at(&mut bad, g_entry + 4, original_offset);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut bad = base.clone();
    bad[original_offset as usize..original_offset as usize + 4].copy_from_slice(b"XXXX");
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let trc_entry = find_tag_entry(&base, b"rTRC");
    let trc_offset = u32::from_be_bytes([
        base[trc_entry + 4],
        base[trc_entry + 5],
        base[trc_entry + 6],
        base[trc_entry + 7],
    ]) as usize;
    let mut bad = base.clone();
    write_u32_at(&mut bad, trc_offset + 8, u32::MAX);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut bad = base.clone();
    write_u32_at(&mut bad, trc_offset + 8, 10_000);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let v4_curve = tag_para(0, &[1.0]);
    let v4_bytes = build_rgb_matrix_profile(
        4,
        prophoto_matrix(),
        [v4_curve.clone(), v4_curve.clone(), v4_curve],
        D50_XYZ,
        "Malformed para",
    );
    let v4 = IccProfile::parse(&v4_bytes).unwrap();
    assert_eq!(v4.name(), Some("Malformed para"));
    let para_entry = find_tag_entry(&v4_bytes, b"rTRC");
    let para_offset = u32::from_be_bytes([
        v4_bytes[para_entry + 4],
        v4_bytes[para_entry + 5],
        v4_bytes[para_entry + 6],
        v4_bytes[para_entry + 7],
    ]) as usize;
    let mut bad = v4_bytes.clone();
    write_u16_at(&mut bad, para_offset + 8, 5);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::UnsupportedCurveType(5))
    ));

    let identity_tables = [vec![0.0, 1.0], vec![0.0, 1.0], vec![0.0, 1.0]];
    let valid_mft = mft2_bytes(
        3,
        3,
        2,
        identity_matrix(),
        &identity_tables,
        &clut_3d(2, |i0, i1, i2| [i0 as f64, i1 as f64, i2 as f64]),
        &identity_tables,
    );
    let mft_bytes = build_rgb_lut_profile(2, b"Lab ", vec![(*b"A2B0", valid_mft.clone())]);
    let mft_profile = IccProfile::parse(&mft_bytes).unwrap();
    assert_eq!(mft_profile.name(), Some("Synthetic LUT profile"));
    let a2b_entry = find_tag_entry(&mft_bytes, b"A2B0");
    let a2b_offset = u32::from_be_bytes([
        mft_bytes[a2b_entry + 4],
        mft_bytes[a2b_entry + 5],
        mft_bytes[a2b_entry + 6],
        mft_bytes[a2b_entry + 7],
    ]) as usize;
    let mut bad = mft_bytes.clone();
    bad[a2b_offset + 10] = 1;
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));
    let mut bad = mft_bytes.clone();
    write_u16_at(&mut bad, a2b_offset + 48, 1);
    assert!(matches!(
        IccProfile::parse(&bad),
        Err(ColorError::MalformedIcc(_))
    ));

    let mut oversized = valid_mft;
    oversized[10] = 255;
    oversized.truncate(52);
    let oversized_bytes = build_rgb_lut_profile(2, b"Lab ", vec![(*b"A2B0", oversized)]);
    assert!(matches!(
        IccProfile::parse(&oversized_bytes),
        Err(ColorError::MalformedIcc(_))
    ));

    for length in 0..v4_bytes.len() {
        let _ = IccProfile::parse(&v4_bytes[..length]);
    }
    for length in 0..mft_bytes.len() {
        let _ = IccProfile::parse(&mft_bytes[..length]);
    }
    for length in 0..base.len().min(600) {
        let _ = IccProfile::parse(&base[..length]);
    }
}
