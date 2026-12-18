use c41_engine::color::NamedSpace;
use c41_engine::color_ops::apply_color_mixer;
use c41_engine::frame::{
    Channels, ContentHash, Frame, LinearImage, Metadata, PixelLayout, Samples,
};
use c41_engine::pipeline::Stage;
use c41_engine::pipeline::render::{
    GLOBAL_DEVELOP_STAGES, InputDomain, RenderError, decode_tiff_to_working, encode_linear_tiff,
    frame_to_linear_image, linear_image_to_encoded_frame, render_cache_key, render_global_develop,
};
use c41_engine::settings::{
    BitDepth, DitherMode, HslBand, ProcessVersion, RenderSettings, RenderingIntent, SettingsError,
};
use c41_engine::tiff::{TiffDecodeOptions, TiffEncodeOptions, TiffError, decode_tiff, encode_tiff};

fn linear_image(width: u32, height: u32, pixels: Vec<[f32; 3]>, metadata: Metadata) -> LinearImage {
    LinearImage::new(width, height, pixels, metadata).unwrap()
}

fn encoded_sample(linear_srgb: [f32; 3]) -> [f32; 3] {
    linear_srgb.map(|channel| {
        if channel <= 0.003_130_8 {
            12.92 * channel
        } else {
            1.055 * channel.powf(1.0 / 2.4) - 0.055
        }
    })
}

fn frame_to_u16_tiff(width: u32, height: u32, samples: Vec<u16>, metadata: Metadata) -> Vec<u8> {
    let frame = Frame::new(
        width,
        height,
        Channels::Rgb,
        PixelLayout::Interleaved,
        Samples::U16(samples),
        metadata,
    )
    .unwrap();
    encode_tiff(&frame, &TiffEncodeOptions::default()).unwrap()
}

fn decode_u16_samples(frame: &Frame) -> Vec<u16> {
    match &frame.samples {
        Samples::U16(values) => values.clone(),
        other => panic!("expected U16 samples, got {:?}", other.sample_type()),
    }
}

#[test]
fn public_probe_tiff_roundtrips_through_working_space_and_output() {
    let width = 3;
    let height = 2;
    let linear_values: Vec<[f32; 3]> = vec![
        [0.0, 0.0, 0.0],
        [0.25, 0.5, 0.75],
        [1.0, 1.0, 1.0],
        [0.1, 0.2, 0.3],
        [0.18, 0.18, 0.18],
        [0.0, 1.0, 0.5],
    ];
    let samples16: Vec<u16> = linear_values
        .iter()
        .flat_map(|pixel| pixel.map(|value| (value * 65535.0).round() as u16))
        .collect();
    let encoded_tiff = frame_to_u16_tiff(width, height, samples16.clone(), Metadata::default());

    let working = decode_tiff_to_working(
        &encoded_tiff,
        &TiffDecodeOptions::default(),
        &InputDomain::LinearSrgbD65,
    )
    .unwrap();
    assert_eq!((working.width, working.height), (width, height));
    for (actual, expected) in working.pixels.iter().zip(&linear_values) {
        let reconstructed = NamedSpace::Srgb.working_to_linear(*actual);
        for channel in 0..3 {
            assert!((reconstructed[channel] - expected[channel]).abs() < 1.0e-5);
        }
    }

    let settings = RenderSettings::default();
    let rendered = render_global_develop(&working, &settings).unwrap();
    let output_frame = linear_image_to_encoded_frame(
        &rendered.image,
        NamedSpace::Srgb,
        BitDepth::Sixteen,
        DitherMode::None,
        true,
    )
    .unwrap();
    let output_samples = decode_u16_samples(&output_frame);
    assert_eq!(output_samples.len(), samples16.len());
    for (index, expected) in linear_values.iter().enumerate() {
        let encoded = encoded_sample(*expected);
        for channel in 0..3 {
            let expected_code = (encoded[channel] * 65535.0).round() as i32;
            let actual_code = i32::from(output_samples[index * 3 + channel]);
            assert!(
                (actual_code - expected_code).abs() <= 2,
                "pixel {index} channel {channel}: actual {actual_code}, expected {expected_code}"
            );
        }
    }
    assert!(output_frame.metadata.icc_profile.is_some());

    let output_tiff = encode_linear_tiff(
        &rendered.image,
        NamedSpace::Srgb,
        BitDepth::Sixteen,
        DitherMode::None,
        true,
        &TiffEncodeOptions::default(),
    )
    .unwrap();
    let decoded = decode_tiff(&output_tiff, &TiffDecodeOptions::default()).unwrap();
    assert_eq!(decoded.frame.width, width);
    assert_eq!(decoded.frame.height, height);
    assert!(decoded.frame.metadata.icc_profile.is_some());
}

#[test]
fn exposure_renders_in_linear_light_through_cpu_backend() {
    let pixels = vec![[0.25, 0.5, 0.125], [0.1, 0.2, 0.4]];
    let image = linear_image(2, 1, pixels.clone(), Metadata::default());
    let mut settings = RenderSettings::default();
    settings.tone.exposure = 1.0;
    let result = render_global_develop(&image, &settings).unwrap();
    for (actual, original) in result.image.pixels.iter().zip(&pixels) {
        for channel in 0..3 {
            let expected = original[channel] * 2.0;
            assert!((actual[channel] - expected).abs() < 1.0e-6);
        }
    }
    assert_eq!(
        result
            .trace
            .iter()
            .map(|entry| entry.stage)
            .collect::<Vec<_>>(),
        GLOBAL_DEVELOP_STAGES.to_vec()
    );
}

#[test]
fn render_preserves_metadata_and_blocks_non_pv6_versions() {
    let metadata = Metadata {
        icc_profile: Some(vec![1, 2, 16, 32]),
        exif: Some(vec![4, 5]),
        xmp: Some(b"<xmp>keep</xmp>".to_vec()),
        orientation: 3,
        extra: [("custom".to_string(), vec![9, 8, 7])]
            .into_iter()
            .collect(),
    };
    let image = linear_image(1, 1, vec![[0.18, 0.2, 0.22]], metadata.clone());
    let result = render_global_develop(&image, &RenderSettings::default()).unwrap();
    assert_eq!(result.image.metadata, metadata);

    for version in [
        ProcessVersion::Unsupported("11.0".to_string()),
        ProcessVersion::Unsupported("15.3".to_string()),
        ProcessVersion::Missing,
    ] {
        let settings = RenderSettings {
            process_version: version.clone(),
            ..RenderSettings::default()
        };
        let error = render_global_develop(&image, &settings).unwrap_err();
        assert_eq!(
            error,
            RenderError::Settings(SettingsError::UnsupportedProcessVersion(version))
        );
    }
}

#[test]
fn render_trace_keys_are_deterministic_and_invalidate() {
    let image = linear_image(
        2,
        1,
        vec![[0.1, 0.2, 0.3], [0.4, 0.5, 0.6]],
        Metadata::default(),
    );
    let settings = RenderSettings::default();
    let first = render_global_develop(&image, &settings).unwrap();
    let second = render_global_develop(&image, &settings).unwrap();
    assert_eq!(first.trace.len(), GLOBAL_DEVELOP_STAGES.len());
    assert_eq!(first.trace, second.trace);
    assert_eq!(first.image.content_hash(), second.image.content_hash());

    for pair in first.trace.windows(2) {
        assert_eq!(pair[0].output_hash, pair[1].input_hash);
    }
    for (entry, stage) in first.trace.iter().zip(GLOBAL_DEVELOP_STAGES) {
        assert_eq!(entry.stage, stage);
        assert_eq!(
            entry.cache_key,
            render_cache_key(&settings, stage, entry.input_hash)
        );
    }

    let mut changed = settings.clone();
    changed.tone.exposure = 0.5;
    let altered = render_global_develop(&image, &changed).unwrap();
    assert_eq!(altered.trace.len(), first.trace.len());
    for (before, after) in first.trace.iter().zip(&altered.trace) {
        assert_ne!(before.cache_key, after.cache_key);
    }

    let changed_input = linear_image(
        2,
        1,
        vec![[0.1, 0.2, 0.3], [0.4, 0.5, 0.7]],
        Metadata::default(),
    );
    let changed_render = render_global_develop(&changed_input, &settings).unwrap();
    assert_ne!(
        first.trace[0].input_hash,
        changed_render.trace[0].input_hash
    );
    assert_ne!(first.trace[0].cache_key, changed_render.trace[0].cache_key);

    let hash = ContentHash::of_bytes("input", b"probe");
    let unsupported = RenderSettings {
        process_version: ProcessVersion::Unsupported("11.0".to_string()),
        ..settings.clone()
    };
    assert_ne!(
        render_cache_key(&settings, Stage::BaseTone, hash),
        render_cache_key(&unsupported, Stage::BaseTone, hash)
    );
}

#[test]
fn input_domain_paths_convert_linear_and_icc_samples() {
    let source_linear = [0.25f32, 0.5, 0.75];
    let encoded = encoded_sample(source_linear);
    let samples: Vec<u16> = encoded
        .iter()
        .map(|value| (value * 65535.0).round() as u16)
        .collect();
    let metadata = Metadata {
        icc_profile: Some(NamedSpace::Srgb.write_icc_profile()),
        ..Metadata::default()
    };
    let tiff = frame_to_u16_tiff(1, 1, samples.clone(), metadata);
    let by_space = decode_tiff_to_working(
        &tiff,
        &TiffDecodeOptions::default(),
        &InputDomain::Encoded(NamedSpace::Srgb),
    )
    .unwrap();
    let by_icc = decode_tiff_to_working(
        &tiff,
        &TiffDecodeOptions::default(),
        &InputDomain::EmbeddedIcc {
            intent: RenderingIntent::RelativeColorimetric,
            black_point_compensation: false,
        },
    )
    .unwrap();
    for channel in 0..3 {
        assert!((by_space.pixels[0][channel] - by_icc.pixels[0][channel]).abs() < 1.0e-4);
    }
    let expected_working = NamedSpace::Srgb.linear_to_working(source_linear);
    for (channel, expected) in expected_working.iter().enumerate() {
        assert!((by_space.pixels[0][channel] - expected).abs() < 1.0e-4);
    }

    let no_profile = frame_to_u16_tiff(1, 1, samples, Metadata::default());
    let error = decode_tiff_to_working(
        &no_profile,
        &TiffDecodeOptions::default(),
        &InputDomain::EmbeddedIcc {
            intent: RenderingIntent::RelativeColorimetric,
            black_point_compensation: true,
        },
    )
    .unwrap_err();
    assert_eq!(error, RenderError::MissingInputProfile);

    // A malformed TIFF surfaces as a TIFF error.
    let tiff_error = decode_tiff_to_working(
        b"not a tiff",
        &TiffDecodeOptions::default(),
        &InputDomain::LinearSrgbD65,
    )
    .unwrap_err();
    assert!(matches!(
        tiff_error,
        RenderError::Tiff(TiffError::InvalidHeader(_))
    ));
}

#[test]
fn frame_conversion_handles_gray_and_planar_rgb() {
    let gray = Frame::new(
        2,
        1,
        Channels::Gray,
        PixelLayout::Interleaved,
        Samples::U16(vec![0, 65535]),
        Metadata::default(),
    )
    .unwrap();
    let gray_image = frame_to_linear_image(&gray, &InputDomain::LinearSrgbD65).unwrap();
    assert_eq!(gray_image.pixels[0], [0.0, 0.0, 0.0]);
    assert!(gray_image.pixels[1][0] > 0.99);

    let planar = Frame::new(
        1,
        1,
        Channels::Rgb,
        PixelLayout::Planar,
        Samples::U16(vec![65535, 32768, 0]),
        Metadata::default(),
    )
    .unwrap();
    let planar_image = frame_to_linear_image(&planar, &InputDomain::LinearSrgbD65).unwrap();
    let back = NamedSpace::Srgb.working_to_linear(planar_image.pixels[0]);
    assert!((back[0] - 1.0).abs() < 1.0e-5);
    assert!((back[1] - 32768.0 / 65535.0).abs() < 1.0e-5);
    assert!(back[2].abs() < 1.0e-5);
}

#[test]
fn output_dithering_is_deterministic_and_spreads_quantization_error() {
    let target_code = 100.4f32 / 255.0;
    let working = NamedSpace::Srgb.encoded_to_working([target_code; 3]);
    let pixels = vec![working; 64];
    let image = linear_image(8, 8, pixels, Metadata::default());

    let none = linear_image_to_encoded_frame(
        &image,
        NamedSpace::Srgb,
        BitDepth::Eight,
        DitherMode::None,
        false,
    )
    .unwrap();
    let Samples::U8(none_samples) = none.samples else {
        panic!("expected U8");
    };
    assert!(none_samples.chunks(3).all(|pixel| pixel == [100, 100, 100]));

    for mode in [DitherMode::Ordered, DitherMode::ErrorDiffusion] {
        let first =
            linear_image_to_encoded_frame(&image, NamedSpace::Srgb, BitDepth::Eight, mode, false)
                .unwrap();
        let second =
            linear_image_to_encoded_frame(&image, NamedSpace::Srgb, BitDepth::Eight, mode, false)
                .unwrap();
        assert_eq!(first, second);
        let Samples::U8(samples) = first.samples else {
            panic!("expected U8");
        };
        let levels: std::collections::BTreeSet<u8> = samples.iter().copied().collect();
        assert!(levels.len() >= 2, "mode {mode:?} did not dither");
        let mean: f64 =
            samples.iter().map(|value| f64::from(*value)).sum::<f64>() / samples.len() as f64;
        assert!((mean - 100.4).abs() < 0.35, "mode {mode:?} mean {mean}");
    }

    let target16 = 40000.4f32 / 65535.0;
    let working16 = NamedSpace::Srgb.encoded_to_working([target16; 3]);
    let image16 = linear_image(8, 8, vec![working16; 64], Metadata::default());
    let dithered16 = linear_image_to_encoded_frame(
        &image16,
        NamedSpace::Srgb,
        BitDepth::Sixteen,
        DitherMode::Ordered,
        false,
    )
    .unwrap();
    let Samples::U16(samples16) = dithered16.samples else {
        panic!("expected U16");
    };
    let values: std::collections::BTreeSet<u16> = samples16.iter().copied().collect();
    assert!(values.len() >= 2);
    let mean16: f64 =
        samples16.iter().map(|value| f64::from(*value)).sum::<f64>() / samples16.len() as f64;
    assert!((mean16 - 40000.4).abs() < 0.35);
}

fn hsv_to_linear_srgb(hue_degrees: f32, saturation: f32, value: f32) -> [f32; 3] {
    let hue = hue_degrees.rem_euclid(360.0) / 60.0;
    let sector = hue.floor() as i32;
    let fraction = hue - sector as f32;
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - saturation * fraction);
    let t = value * (1.0 - saturation * (1.0 - fraction));
    let encoded = match sector {
        0 => [value, t, p],
        1 => [q, value, p],
        2 => [p, value, t],
        3 => [p, q, value],
        4 => [t, p, value],
        _ => [value, p, q],
    };
    encoded.map(|channel| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    })
}

#[test]
fn strong_mixer_ramp_dithers_at_16_and_8_bits_without_banding_blowup() {
    let count = 2048usize;
    let pixels: Vec<[f32; 3]> = (0..count)
        .map(|index| {
            let linear_srgb = hsv_to_linear_srgb(index as f32 * 360.0 / count as f32, 1.0, 0.8);
            NamedSpace::Srgb.linear_to_working(linear_srgb)
        })
        .collect();
    let image = linear_image(count as u32, 1, pixels, Metadata::default());
    let extreme = || HslBand {
        hue: 100.0,
        saturation: 100.0,
        luminance: 100.0,
    };
    let mut settings = RenderSettings::default();
    settings.color.mixer = c41_engine::settings::ColorMixer {
        red: extreme(),
        orange: extreme(),
        yellow: extreme(),
        green: extreme(),
        aqua: extreme(),
        blue: extreme(),
        purple: extreme(),
        magenta: extreme(),
    };
    let rendered = render_global_develop(&image, &settings).unwrap();
    assert_eq!(
        rendered.image.content_hash(),
        render_global_develop(&image, &settings)
            .unwrap()
            .image
            .content_hash()
    );

    let direct = apply_color_mixer(&image, &settings.color.mixer).unwrap();
    for (from_stage, from_direct) in rendered.image.pixels.iter().zip(&direct.pixels) {
        for channel in 0..3 {
            assert!((from_stage[channel] - from_direct[channel]).abs() < 1.0e-5);
        }
    }

    for (depth, dither) in [
        (BitDepth::Sixteen, DitherMode::Ordered),
        (BitDepth::Eight, DitherMode::Ordered),
    ] {
        let frame =
            linear_image_to_encoded_frame(&rendered.image, NamedSpace::Srgb, depth, dither, false)
                .unwrap();
        let values: Vec<u16> = match depth {
            BitDepth::Sixteen => decode_u16_samples(&frame),
            BitDepth::Eight => match frame.samples {
                Samples::U8(values) => values.into_iter().map(u16::from).collect(),
                _ => panic!("expected U8"),
            },
            _ => unreachable!(),
        };
        assert_eq!(values.len(), count * 3);
        let max_code: i32 = match depth {
            BitDepth::Eight => 255,
            BitDepth::Sixteen => 65535,
            _ => unreachable!(),
        };
        let mut max_step = 0i32;
        for channel in 0..3 {
            for x in 1..count {
                let before = i32::from(values[(x - 1) * 3 + channel]);
                let after = i32::from(values[x * 3 + channel]);
                assert!((0..=max_code).contains(&before));
                assert!((0..=max_code).contains(&after));
                max_step = max_step.max((after - before).abs());
            }
        }
        let distinct: std::collections::BTreeSet<u16> = values.iter().copied().collect();
        assert!(max_step > 0);
        assert!(distinct.len() > 200, "too few levels for {depth:?}");
        // The smooth cyclic mixer keeps adjacent quantization steps bounded.
        let bound = match depth {
            BitDepth::Eight => 40,
            BitDepth::Sixteen => 12_000,
            _ => unreachable!(),
        };
        assert!(
            max_step <= bound,
            "max step {max_step} exceeded {bound} at {depth:?}"
        );
    }
}

fn minimal_dng_bytes(
    width: u32,
    height: u32,
    pixels: &[u16],
    new_subfile_type: Option<u32>,
) -> Vec<u8> {
    use std::collections::BTreeMap;
    let mut tags: BTreeMap<u16, (u16, Vec<u8>)> = BTreeMap::new();
    fn put_short(tags: &mut BTreeMap<u16, (u16, Vec<u8>)>, tag: u16, values: &[u16]) {
        let mut raw = Vec::with_capacity(values.len() * 2);
        for value in values {
            raw.extend_from_slice(&value.to_le_bytes());
        }
        tags.insert(tag, (3, raw));
    }
    fn put_long(tags: &mut BTreeMap<u16, (u16, Vec<u8>)>, tag: u16, value: u32) {
        tags.insert(tag, (4, value.to_le_bytes().to_vec()));
    }
    if let Some(value) = new_subfile_type {
        put_long(&mut tags, 254, value);
    }
    put_long(&mut tags, 256, width);
    put_long(&mut tags, 257, height);
    put_short(&mut tags, 258, &[16, 16, 16]);
    put_short(&mut tags, 259, &[1]);
    put_short(&mut tags, 262, &[34892]);
    put_long(&mut tags, 273, 0);
    put_short(&mut tags, 277, &[3]);
    put_long(&mut tags, 278, height);
    put_short(&mut tags, 284, &[1]);
    put_short(&mut tags, 339, &[1, 1, 1]);
    let pixel_bytes: Vec<u8> = pixels
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    put_long(&mut tags, 279, pixel_bytes.len() as u32);

    let count = tags.len() as u16;
    let ifd_size = 2 + 12 * tags.len() + 4;
    let mut extra_offset = 8 + ifd_size;
    let mut extra = Vec::new();
    let mut offsets = BTreeMap::new();
    for (&tag, (_, raw)) in &tags {
        if raw.len() > 4 {
            if !extra_offset.is_multiple_of(2) {
                extra.push(0);
                extra_offset += 1;
            }
            offsets.insert(tag, extra_offset as u32);
            extra.extend_from_slice(raw);
            extra_offset += raw.len();
        }
    }
    while !extra_offset.is_multiple_of(4) {
        extra.push(0);
        extra_offset += 1;
    }
    let pixel_offset = extra_offset as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&8u32.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    for (&tag, (field_type, raw)) in &tags {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&field_type.to_le_bytes());
        let count: u32 = match field_type {
            3 => (raw.len() / 2) as u32,
            4 => (raw.len() / 4) as u32,
            _ => raw.len() as u32,
        };
        out.extend_from_slice(&count.to_le_bytes());
        if let Some(offset) = offsets.get(&tag) {
            out.extend_from_slice(&offset.to_le_bytes());
        } else if tag == 273 {
            out.extend_from_slice(&pixel_offset.to_le_bytes());
        } else {
            let mut value = raw.clone();
            value.resize(4, 0);
            out.extend_from_slice(&value);
        }
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&extra);
    out.extend_from_slice(&pixel_bytes);
    out
}

#[test]
fn linear_dng_probe_decodes_only_with_full_resolution_subfile_tag() {
    let samples = vec![0u16, 32768, 65535, 16384, 16384, 16384];
    let bytes = minimal_dng_bytes(2, 1, &samples, Some(0));
    let working = decode_tiff_to_working(
        &bytes,
        &TiffDecodeOptions::default(),
        &InputDomain::LinearSrgbD65,
    )
    .unwrap();
    assert_eq!((working.width, working.height), (2, 1));
    let second = NamedSpace::Srgb.working_to_linear(working.pixels[1]);
    assert!((second[0] - 0.25).abs() < 1.0e-5);

    for missing in [None, Some(1)] {
        let invalid = minimal_dng_bytes(2, 1, &samples, missing);
        let error = decode_tiff(&invalid, &TiffDecodeOptions::default()).unwrap_err();
        assert_eq!(
            error,
            TiffError::InvalidTag {
                tag: 254,
                reason: "LinearRaw DNG requires NewSubFileType 0",
            }
        );
    }
}

#[test]
fn reference_prophoto_transfer_matches_pv6_shadow_toe() {
    use c41_engine::pipeline::render::linear_image_to_reference_encoded_frame;

    let low_codes = [0.0f32, 5.0 / 65535.0, 21.0 / 65535.0, 64.0 / 65535.0, 0.5];
    let pixels: Vec<[f32; 3]> = low_codes.iter().map(|v| [*v, *v, *v]).collect();
    let image = linear_image(5, 1, pixels, Metadata::default());
    let frame =
        linear_image_to_reference_encoded_frame(&image, BitDepth::Sixteen, DitherMode::None, true)
            .unwrap();
    assert!(frame.metadata.icc_profile.is_some());
    let samples = decode_u16_samples(&frame);
    assert_eq!(
        [samples[0], samples[3], samples[6], samples[9]],
        [0, 149, 603, 1393]
    );
    let pure_mid = (65535.0f64 * 0.5f64.powf(1.0 / 1.8)).round() as u16;
    assert!((i32::from(samples[12]) - i32::from(pure_mid)).abs() <= 1);
}

#[test]
fn reference_dng_profile_maps_neutral_and_color_patches() {
    use c41_engine::pipeline::apply_reference_dng_profile;
    let mut image = linear_image(
        2,
        1,
        vec![[0.0, 0.0, 0.0], [0.5, 0.5, 0.5]],
        Metadata::default(),
    );
    apply_reference_dng_profile(&mut image);
    assert_eq!(image.pixels[0], [0.0, 0.0, 0.0]);
    let encoded = c41_engine::pipeline::encode_reference_prophoto(image.pixels[1]);
    let expected = [58039i32, 58029, 58050];
    for (channel, want) in encoded.into_iter().zip(expected) {
        let code = (channel * 65535.0).round() as i32;
        assert!((code - want).abs() <= 1, "{code} vs {want}");
    }
    let mut white = linear_image(1, 1, vec![[1.0, 1.0, 1.0]], Metadata::default());
    apply_reference_dng_profile(&mut white);
    assert!(
        white.pixels[0]
            .iter()
            .all(|&channel| (channel - 1.0).abs() < 1.0e-4)
    );
}

#[test]
fn reference_vibrance_saturation_preserves_neutral_and_changes_color() {
    use c41_engine::pipeline::apply_reference_vibrance_saturation;
    let neutral = [[0.5f32, 0.5, 0.5], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]];
    for saturation in [-50.0, 50.0] {
        let mut image = linear_image(3, 1, neutral.to_vec(), Metadata::default());
        apply_reference_vibrance_saturation(&mut image, 30.0, saturation);
        for pixel in &image.pixels {
            assert!((pixel[0] - pixel[1]).abs() < 1.0e-5);
            assert!((pixel[1] - pixel[2]).abs() < 1.0e-5);
        }
    }
    let color = linear_image(1, 1, vec![[0.5, 0.2, 0.1]], Metadata::default());
    let mut saturated = color.clone();
    apply_reference_vibrance_saturation(&mut saturated, 0.0, 50.0);
    assert_ne!(saturated.pixels[0], color.pixels[0]);
    let mut repeated = color.clone();
    apply_reference_vibrance_saturation(&mut repeated, 0.0, 50.0);
    assert_eq!(saturated.pixels[0], repeated.pixels[0]);
}

#[test]
fn reference_white_balance_is_deterministic_and_shifts_neutral() {
    use c41_engine::pipeline::apply_reference_white_balance;
    let image = linear_image(1, 1, vec![[0.5, 0.5, 0.5]], Metadata::default());
    let mut warm = image.clone();
    apply_reference_white_balance(&mut warm, 7500.0, 0.0);
    assert!(!(warm.pixels[0][0] - warm.pixels[0][1]).abs().lt(&1.0e-5));
    let mut identity = image.clone();
    apply_reference_white_balance(&mut identity, 0.0, 0.0);
    assert_eq!(identity.pixels, image.pixels);
    let mut repeat = image.clone();
    apply_reference_white_balance(&mut repeat, 7500.0, 0.0);
    assert_eq!(warm.pixels, repeat.pixels);
    let mut incremental = image.clone();
    apply_reference_white_balance(&mut incremental, 20.0, -10.0);
    assert_ne!(incremental.pixels, image.pixels);
}

#[test]
fn reference_black_and_white_conversion_and_mixer_are_deterministic() {
    use c41_engine::pipeline::apply_reference_black_and_white;
    use c41_engine::settings::BlackAndWhiteMixer;
    let image = linear_image(1, 1, vec![[0.6, 0.3, 0.1]], Metadata::default());
    let mut converted = image.clone();
    apply_reference_black_and_white(
        &mut converted,
        &BlackAndWhiteMixer {
            enabled: true,
            ..BlackAndWhiteMixer::default()
        },
    );
    let pixel = converted.pixels[0];
    assert!((pixel[0] - pixel[1]).abs() < 1.0e-6 && (pixel[1] - pixel[2]).abs() < 1.0e-6);
    let mut red = image.clone();
    let red_mixer = BlackAndWhiteMixer {
        enabled: true,
        red: 100.0,
        ..BlackAndWhiteMixer::default()
    };
    apply_reference_black_and_white(&mut red, &red_mixer);
    assert_ne!(red.pixels[0], converted.pixels[0]);
    let mut repeat = image.clone();
    apply_reference_black_and_white(&mut repeat, &red_mixer);
    assert_eq!(red.pixels, repeat.pixels);
}

#[test]
fn reference_color_grading_changes_color_and_default_is_identity() {
    use c41_engine::pipeline::apply_reference_color_grading;
    use c41_engine::settings::ColorGrading;
    let image = linear_image(1, 1, vec![[0.4, 0.3, 0.2]], Metadata::default());
    let grading = ColorGrading::default();
    let mut unchanged = image.clone();
    apply_reference_color_grading(&mut unchanged, &grading);
    assert_eq!(unchanged.pixels[0], image.pixels[0]);
    let tinted = ColorGrading {
        shadows: c41_engine::settings::HueSatLum {
            saturation: 30.0,
            ..grading.shadows
        },
        ..grading
    };
    let mut adjusted = image.clone();
    apply_reference_color_grading(&mut adjusted, &tinted);
    assert_ne!(adjusted.pixels[0], image.pixels[0]);
    let mut repeat = image.clone();
    apply_reference_color_grading(&mut repeat, &tinted);
    assert_eq!(adjusted.pixels, repeat.pixels);
}

#[test]
fn reference_color_mixer_changes_color_and_default_is_identity() {
    use c41_engine::pipeline::apply_reference_color_mixer;
    use c41_engine::settings::ColorMixer;
    let image = linear_image(1, 1, vec![[0.6, 0.2, 0.1]], Metadata::default());
    let mixer = ColorMixer::default();
    let mut unchanged = image.clone();
    apply_reference_color_mixer(&mut unchanged, &mixer);
    assert_eq!(unchanged.pixels[0], image.pixels[0]);
    let adjusted_mixer = ColorMixer {
        red: c41_engine::settings::HslBand {
            hue: 50.0,
            ..mixer.red
        },
        ..mixer
    };
    let mut adjusted = image.clone();
    apply_reference_color_mixer(&mut adjusted, &adjusted_mixer);
    assert_ne!(adjusted.pixels[0], image.pixels[0]);
}
