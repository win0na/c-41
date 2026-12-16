use c41_engine::frame::{
    Channels, Frame, MemoryLimits, Metadata, PixelLayout, SampleType, Samples,
};
use c41_engine::tiff::{
    ByteOrder, PlanarConfig, Predictor, TiffCompression, TiffDecodeOptions, TiffEncodeOptions,
    TiffError, TiffLayout, decode_tiff, encode_tiff, encode_tiff_pages, tiff_page_count,
};
use std::collections::BTreeMap;

fn make_samples(sample_type: SampleType, count: usize) -> Samples {
    match sample_type {
        SampleType::U8 => Samples::U8(
            (0..count)
                .map(|index| ((index * 73 + 19) % 256) as u8)
                .collect(),
        ),
        SampleType::I8 => Samples::I8(
            (0..count)
                .map(|index| (((index * 37 + 11) % 256) as i32 - 128) as i8)
                .collect(),
        ),
        SampleType::U16 => Samples::U16(
            (0..count)
                .map(|index| ((index * 1009 + 12345) % 65536) as u16)
                .collect(),
        ),
        SampleType::I16 => Samples::I16(
            (0..count)
                .map(|index| (((index * 811 + 4096) % 65536) as i32 - 32768) as i16)
                .collect(),
        ),
        SampleType::U32 => Samples::U32(
            (0..count)
                .map(|index| {
                    (index as u32)
                        .wrapping_mul(2_654_435_761)
                        .wrapping_add(0x9E37_79B9)
                })
                .collect(),
        ),
        SampleType::I32 => Samples::I32(
            (0..count)
                .map(|index| {
                    ((index as i32)
                        .wrapping_mul(1_103_515_245)
                        .wrapping_add(12_345))
                        ^ 0x5A5A_5A5A
                })
                .collect(),
        ),
        SampleType::F32 => Samples::F32(
            (0..count)
                .map(|index| ((index % 53) as f32 - 26.0) / 8.0 + ((index % 7) as f32) * 0.125)
                .collect(),
        ),
        SampleType::F64 => Samples::F64(
            (0..count)
                .map(|index| ((index % 67) as f64 - 33.0) / 11.0 + ((index % 5) as f64) * 0.0625)
                .collect(),
        ),
    }
}

fn make_frame(
    width: u32,
    height: u32,
    channels: Channels,
    sample_type: SampleType,
    layout: PixelLayout,
    metadata: Metadata,
) -> Frame {
    let count = width as usize * height as usize * channels.count();
    Frame::new(
        width,
        height,
        channels,
        layout,
        make_samples(sample_type, count),
        metadata,
    )
    .unwrap()
}

fn default_decode_options() -> TiffDecodeOptions {
    TiffDecodeOptions::default()
}

fn assert_simple_roundtrip(frame: &Frame, options: &TiffEncodeOptions) {
    let bytes = encode_tiff(frame, options).expect("encode should succeed");
    assert_eq!(
        tiff_page_count(&bytes).expect("page count should succeed"),
        1
    );
    let decoded = decode_tiff(&bytes, &default_decode_options()).expect("decode should succeed");
    assert_eq!(decoded.page, 0);
    assert_eq!(decoded.page_count, 1);
    assert_eq!(decoded.byte_order, options.byte_order);
    assert_eq!(decoded.compression, options.compression);
    assert_eq!(decoded.frame.width, frame.width);
    assert_eq!(decoded.frame.height, frame.height);
    assert_eq!(decoded.frame.channels, frame.channels);
    assert_eq!(decoded.frame.sample_type, frame.sample_type);
    assert_eq!(decoded.frame.layout, frame.layout);
    assert_eq!(decoded.frame.samples, frame.samples);
    assert_eq!(decoded.frame.metadata, frame.metadata);
}

#[test]
fn roundtrip_sample_types_and_channel_counts() {
    let sample_types = [
        SampleType::U8,
        SampleType::I8,
        SampleType::U16,
        SampleType::I16,
        SampleType::U32,
        SampleType::I32,
        SampleType::F32,
        SampleType::F64,
    ];
    let channel_sets = [Channels::Gray, Channels::Rgb, Channels::Rgba];
    for (type_index, &sample_type) in sample_types.iter().enumerate() {
        for (channel_index, &channels) in channel_sets.iter().enumerate() {
            let planar = if (type_index + channel_index) % 3 == 0 {
                PlanarConfig::Planar
            } else {
                PlanarConfig::Chunky
            };
            let options = TiffEncodeOptions {
                byte_order: if (type_index + channel_index) % 2 == 0 {
                    ByteOrder::Little
                } else {
                    ByteOrder::Big
                },
                bigtiff: (type_index + channel_index) % 3 == 0,
                layout: if (type_index + channel_index) % 2 == 0 {
                    TiffLayout::Strips { rows_per_strip: 3 }
                } else {
                    TiffLayout::Tiles {
                        width: 4,
                        height: 4,
                    }
                },
                planar,
                ..TiffEncodeOptions::default()
            };
            let layout = if options.planar == PlanarConfig::Planar {
                PixelLayout::Planar
            } else {
                PixelLayout::Interleaved
            };
            let frame = make_frame(7, 5, channels, sample_type, layout, Metadata::default());
            assert_simple_roundtrip(&frame, &options);
        }
    }
}

#[test]
fn roundtrip_byte_orders_bigtiff_layouts_and_planar() {
    for byte_order in [ByteOrder::Little, ByteOrder::Big] {
        for bigtiff in [false, true] {
            for tiled in [false, true] {
                for planar in [PlanarConfig::Chunky, PlanarConfig::Planar] {
                    for channels in [Channels::Gray, Channels::Rgb, Channels::Rgba] {
                        let options = TiffEncodeOptions {
                            byte_order,
                            bigtiff,
                            layout: if tiled {
                                TiffLayout::Tiles {
                                    width: 8,
                                    height: 8,
                                }
                            } else {
                                TiffLayout::Strips { rows_per_strip: 4 }
                            },
                            planar,
                            ..TiffEncodeOptions::default()
                        };
                        let layout = if planar == PlanarConfig::Planar {
                            PixelLayout::Planar
                        } else {
                            PixelLayout::Interleaved
                        };
                        let frame = make_frame(
                            17,
                            11,
                            channels,
                            SampleType::U16,
                            layout,
                            Metadata::default(),
                        );
                        assert_simple_roundtrip(&frame, &options);
                    }
                }
            }
        }
    }
}

#[test]
fn transcode_between_interleaved_and_planar_frame_layouts() {
    let width = 3u32;
    let height = 2u32;
    let interleaved: Vec<u8> = (0u8..18).collect();
    let frame = Frame::new(
        width,
        height,
        Channels::Rgb,
        PixelLayout::Interleaved,
        Samples::U8(interleaved.clone()),
        Metadata::default(),
    )
    .unwrap();
    let options = TiffEncodeOptions {
        planar: PlanarConfig::Planar,
        layout: TiffLayout::Strips { rows_per_strip: 2 },
        ..TiffEncodeOptions::default()
    };
    let bytes = encode_tiff(&frame, &options).unwrap();
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.layout, PixelLayout::Planar);
    let mut expected_planar = Vec::new();
    for channel in 0..3 {
        for pixel in 0..6 {
            expected_planar.push(interleaved[pixel * 3 + channel]);
        }
    }
    assert_eq!(decoded.frame.samples, Samples::U8(expected_planar));

    let back_options = TiffEncodeOptions {
        planar: PlanarConfig::Chunky,
        layout: TiffLayout::Tiles {
            width: 4,
            height: 4,
        },
        ..TiffEncodeOptions::default()
    };
    let back_bytes = encode_tiff(&decoded.frame, &back_options).unwrap();
    let back = decode_tiff(&back_bytes, &default_decode_options()).unwrap();
    assert_eq!(back.frame.layout, PixelLayout::Interleaved);
    assert_eq!(back.frame.samples, Samples::U8(interleaved));
}

#[test]
fn roundtrip_compressions_and_horizontal_predictor() {
    let compressions = [
        TiffCompression::None,
        TiffCompression::PackBits,
        TiffCompression::Lzw,
        TiffCompression::Deflate,
        TiffCompression::AdobeDeflate,
    ];
    let sample_types = [
        SampleType::U8,
        SampleType::I16,
        SampleType::U32,
        SampleType::F32,
    ];
    for &compression in &compressions {
        for predictor in [Predictor::None, Predictor::Horizontal] {
            for (type_index, &sample_type) in sample_types.iter().enumerate() {
                for bigtiff in [false, true] {
                    let options = TiffEncodeOptions {
                        compression,
                        predictor,
                        byte_order: if type_index % 2 == 0 {
                            ByteOrder::Little
                        } else {
                            ByteOrder::Big
                        },
                        bigtiff,
                        layout: TiffLayout::Strips { rows_per_strip: 3 },
                        ..TiffEncodeOptions::default()
                    };
                    let frame = make_frame(
                        13,
                        9,
                        Channels::Rgb,
                        sample_type,
                        PixelLayout::Interleaved,
                        Metadata::default(),
                    );
                    assert_simple_roundtrip(&frame, &options);
                }
            }
        }
    }

    let options = TiffEncodeOptions {
        compression: TiffCompression::Lzw,
        predictor: Predictor::Horizontal,
        planar: PlanarConfig::Planar,
        layout: TiffLayout::Tiles {
            width: 8,
            height: 8,
        },
        byte_order: ByteOrder::Big,
        ..TiffEncodeOptions::default()
    };
    let frame = make_frame(
        19,
        13,
        Channels::Rgba,
        SampleType::U16,
        PixelLayout::Planar,
        Metadata::default(),
    );
    assert_simple_roundtrip(&frame, &options);
}

fn bilevel_frame(width: u32, height: u32) -> Frame {
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let black = ((x / 3 + y / 2 + x * y) % 5 == 0)
                || (y == 5 && x > width / 4)
                || x == 0
                || (y == height - 1 && x % 4 == 0);
            pixels.push(if black { 0u8 } else { 255u8 });
        }
    }
    Frame::new(
        width,
        height,
        Channels::Gray,
        PixelLayout::Interleaved,
        Samples::U8(pixels),
        Metadata::default(),
    )
    .unwrap()
}

#[test]
fn ccitt_group3_and_group4_bilevel_roundtrip() {
    for compression in [TiffCompression::CcittGroup3, TiffCompression::CcittGroup4] {
        for tiled in [false, true] {
            for bigtiff in [false, true] {
                let options = TiffEncodeOptions {
                    compression,
                    byte_order: if bigtiff {
                        ByteOrder::Big
                    } else {
                        ByteOrder::Little
                    },
                    bigtiff,
                    layout: if tiled {
                        TiffLayout::Tiles {
                            width: 16,
                            height: 16,
                        }
                    } else {
                        TiffLayout::Strips { rows_per_strip: 7 }
                    },
                    ..TiffEncodeOptions::default()
                };
                let frame = bilevel_frame(37, 21);
                assert_simple_roundtrip(&frame, &options);
            }
        }
    }

    let rgb = make_frame(
        4,
        4,
        Channels::Rgb,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    let options = TiffEncodeOptions {
        compression: TiffCompression::CcittGroup4,
        ..TiffEncodeOptions::default()
    };
    assert!(matches!(
        encode_tiff(&rgb, &options),
        Err(TiffError::Unsupported(_))
    ));
    let predictor_options = TiffEncodeOptions {
        predictor: Predictor::Horizontal,
        ..options
    };
    let gray = make_frame(
        4,
        4,
        Channels::Gray,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    assert!(matches!(
        encode_tiff(&gray, &predictor_options),
        Err(TiffError::Unsupported(_))
    ));
}

#[test]
fn multipage_selection_and_bounds() {
    for bigtiff in [false, true] {
        let frames = vec![
            make_frame(
                5,
                4,
                Channels::Gray,
                SampleType::U8,
                PixelLayout::Interleaved,
                Metadata::default(),
            ),
            make_frame(
                6,
                3,
                Channels::Rgb,
                SampleType::U16,
                PixelLayout::Interleaved,
                Metadata::default(),
            ),
            make_frame(
                3,
                2,
                Channels::Rgba,
                SampleType::I8,
                PixelLayout::Interleaved,
                Metadata::default(),
            ),
        ];
        let options = TiffEncodeOptions {
            bigtiff,
            compression: TiffCompression::Lzw,
            layout: TiffLayout::Strips { rows_per_strip: 2 },
            ..TiffEncodeOptions::default()
        };
        let bytes = encode_tiff_pages(&frames, &options).unwrap();
        assert_eq!(tiff_page_count(&bytes).unwrap(), frames.len());
        for (index, expected) in frames.iter().enumerate() {
            let decode_options = TiffDecodeOptions {
                page: index,
                ..TiffDecodeOptions::default()
            };
            let decoded = decode_tiff(&bytes, &decode_options).unwrap();
            assert_eq!(decoded.page, index);
            assert_eq!(decoded.page_count, frames.len());
            assert_eq!(decoded.frame.width, expected.width);
            assert_eq!(decoded.frame.height, expected.height);
            assert_eq!(decoded.frame.channels, expected.channels);
            assert_eq!(decoded.frame.sample_type, expected.sample_type);
            assert_eq!(decoded.frame.samples, expected.samples);
        }
        let too_far = TiffDecodeOptions {
            page: 3,
            ..TiffDecodeOptions::default()
        };
        assert!(matches!(
            decode_tiff(&bytes, &too_far),
            Err(TiffError::PageOutOfRange {
                page: 3,
                page_count: 3
            })
        ));
    }
    let frame = make_frame(
        2,
        2,
        Channels::Gray,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    assert!(encode_tiff_pages(&[], &TiffEncodeOptions::default()).is_err());
    let _ = frame;
}

#[test]
fn orientation_maps_all_eight_values() {
    let stored: Vec<u8> = vec![0, 1, 2, 3, 4, 5];
    let expectations: [(u32, u32, [u8; 6]); 8] = [
        (3, 2, [0, 1, 2, 3, 4, 5]),
        (3, 2, [2, 1, 0, 5, 4, 3]),
        (3, 2, [5, 4, 3, 2, 1, 0]),
        (3, 2, [3, 4, 5, 0, 1, 2]),
        (2, 3, [0, 3, 1, 4, 2, 5]),
        (2, 3, [3, 0, 4, 1, 5, 2]),
        (2, 3, [5, 2, 4, 1, 3, 0]),
        (2, 3, [2, 5, 1, 4, 0, 3]),
    ];
    for orientation in 1u16..=8 {
        let metadata = Metadata {
            orientation,
            ..Metadata::default()
        };
        let frame = Frame::new(
            3,
            2,
            Channels::Gray,
            PixelLayout::Interleaved,
            Samples::U8(stored.clone()),
            metadata,
        )
        .unwrap();
        let bytes = encode_tiff(&frame, &TiffEncodeOptions::default()).unwrap();
        let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
        let (expected_width, expected_height, expected_pixels) =
            expectations[usize::from(orientation - 1)];
        assert_eq!(decoded.orientation, orientation);
        assert_eq!(decoded.tags.orientation, orientation);
        assert_eq!(decoded.frame.metadata.orientation, 1);
        assert_eq!(decoded.frame.width, expected_width);
        assert_eq!(decoded.frame.height, expected_height);
        assert_eq!(decoded.frame.samples, Samples::U8(expected_pixels.to_vec()));

        let raw_options = TiffDecodeOptions {
            apply_orientation: false,
            ..TiffDecodeOptions::default()
        };
        let raw = decode_tiff(&bytes, &raw_options).unwrap();
        assert_eq!(raw.orientation, orientation);
        assert_eq!(raw.frame.metadata.orientation, orientation);
        assert_eq!(raw.frame.width, 3);
        assert_eq!(raw.frame.height, 2);
        assert_eq!(raw.frame.samples, Samples::U8(stored.clone()));
    }

    let rgb = Frame::new(
        3,
        2,
        Channels::Rgb,
        PixelLayout::Interleaved,
        Samples::U8((0u8..18).collect()),
        Metadata {
            orientation: 6,
            ..Metadata::default()
        },
    )
    .unwrap();
    let bytes = encode_tiff(&rgb, &TiffEncodeOptions::default()).unwrap();
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.width, 2);
    assert_eq!(decoded.frame.height, 3);
    let expected_pixel_order = [3usize, 0, 4, 1, 5, 2];
    let mut expected = Vec::new();
    for pixel in expected_pixel_order {
        let start = pixel * 3;
        expected.extend_from_slice(&[(start) as u8, (start + 1) as u8, (start + 2) as u8]);
    }
    assert_eq!(decoded.frame.samples, Samples::U8(expected));
}

#[test]
fn orientation_preserves_planar_layout() {
    let mut planar_samples = Vec::new();
    for channel in 0..3u8 {
        for pixel in 0..6u8 {
            planar_samples.push(pixel * 10 + channel);
        }
    }
    let frame = Frame::new(
        3,
        2,
        Channels::Rgb,
        PixelLayout::Planar,
        Samples::U8(planar_samples),
        Metadata {
            orientation: 6,
            ..Metadata::default()
        },
    )
    .unwrap();
    let options = TiffEncodeOptions {
        planar: PlanarConfig::Planar,
        ..TiffEncodeOptions::default()
    };
    let bytes = encode_tiff(&frame, &options).unwrap();
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.width, 2);
    assert_eq!(decoded.frame.height, 3);
    assert_eq!(decoded.frame.layout, PixelLayout::Planar);
    let pixel_order = [3usize, 0, 4, 1, 5, 2];
    let mut expected = Vec::new();
    for channel in 0..3u8 {
        for pixel in pixel_order {
            expected.push((pixel as u8) * 10 + channel);
        }
    }
    assert_eq!(decoded.frame.samples, Samples::U8(expected));
}

#[test]
fn metadata_icc_xmp_exif_orientation_and_unknown_tags_roundtrip() {
    let mut exif_block = Vec::new();
    exif_block.extend_from_slice(&2u16.to_le_bytes());
    // Tag 271 (Make), ASCII count 3, inline "Ab\0".
    exif_block.extend_from_slice(&271u16.to_le_bytes());
    exif_block.extend_from_slice(&2u16.to_le_bytes());
    exif_block.extend_from_slice(&3u32.to_le_bytes());
    exif_block.extend_from_slice(&[b'A', b'b', 0, 0]);
    // Tag 33434 (ExposureTime), RATIONAL count 1, offset 30.
    exif_block.extend_from_slice(&33434u16.to_le_bytes());
    exif_block.extend_from_slice(&5u16.to_le_bytes());
    exif_block.extend_from_slice(&1u32.to_le_bytes());
    exif_block.extend_from_slice(&30u32.to_le_bytes());
    exif_block.extend_from_slice(&0u32.to_le_bytes());
    exif_block.extend_from_slice(&1u32.to_le_bytes());
    exif_block.extend_from_slice(&125u32.to_le_bytes());
    assert_eq!(exif_block.len(), 38);

    let mut extra = BTreeMap::new();
    extra.insert("tiff-tag-65000-2-5".to_string(), b"hello".to_vec());
    let mut rational = Vec::new();
    rational.extend_from_slice(&1u32.to_le_bytes());
    rational.extend_from_slice(&3u32.to_le_bytes());
    extra.insert("tiff-tag-65001-5-1".to_string(), rational);
    let mut srational = Vec::new();
    srational.extend_from_slice(&(-2i32).to_le_bytes());
    srational.extend_from_slice(&5i32.to_le_bytes());
    extra.insert("tiff-tag-65002-10-1".to_string(), srational);
    extra.insert(
        "tiff-tag-65003-11-1".to_string(),
        1.5f32.to_bits().to_le_bytes().to_vec(),
    );
    extra.insert(
        "tiff-tag-65004-12-1".to_string(),
        (-2.25f64).to_bits().to_le_bytes().to_vec(),
    );
    extra.insert(
        "tiff-tag-65005-16-1".to_string(),
        0x1234_5678_9ABC_DEF0u64.to_le_bytes().to_vec(),
    );
    extra.insert(
        "tiff-tag-65006-17-1".to_string(),
        (-1_234_567_890_123i64).to_le_bytes().to_vec(),
    );
    extra.insert(
        "tiff-tag-65007-18-1".to_string(),
        42u64.to_le_bytes().to_vec(),
    );
    let mut shorts = Vec::new();
    shorts.extend_from_slice(&1000u16.to_le_bytes());
    shorts.extend_from_slice(&65000u16.to_le_bytes());
    extra.insert("tiff-tag-65008-3-2".to_string(), shorts);
    let mut longs = Vec::new();
    longs.extend_from_slice(&1u32.to_le_bytes());
    longs.extend_from_slice(&2u32.to_le_bytes());
    longs.extend_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    extra.insert("tiff-tag-65009-4-3".to_string(), longs);

    let metadata = Metadata {
        icc_profile: Some(vec![0x01, 0x02, 0x03, 0x04, 0x05]),
        xmp: Some(b"<x:xmpmeta>roundtrip</x:xmpmeta>".to_vec()),
        exif: Some(exif_block),
        orientation: 6,
        extra,
    };
    for byte_order in [ByteOrder::Little, ByteOrder::Big] {
        for bigtiff in [false, true] {
            let frame = make_frame(
                4,
                3,
                Channels::Rgb,
                SampleType::U8,
                PixelLayout::Interleaved,
                metadata.clone(),
            );
            let options = TiffEncodeOptions {
                byte_order,
                bigtiff,
                layout: TiffLayout::Strips { rows_per_strip: 2 },
                ..TiffEncodeOptions::default()
            };
            let bytes = encode_tiff(&frame, &options).unwrap();
            let decode_options = TiffDecodeOptions {
                apply_orientation: false,
                ..TiffDecodeOptions::default()
            };
            let decoded = decode_tiff(&bytes, &decode_options).unwrap();
            assert_eq!(decoded.frame.metadata.icc_profile, metadata.icc_profile);
            assert_eq!(decoded.frame.metadata.xmp, metadata.xmp);
            assert_eq!(decoded.frame.metadata.orientation, 6);
            assert_eq!(decoded.frame.metadata.extra, metadata.extra);
            assert_eq!(decoded.frame.samples, frame.samples);
            let first_exif = decoded.frame.metadata.exif.clone().expect("exif present");
            assert!(!first_exif.is_empty());
            assert!(first_exif.windows(2).any(|pair| pair == b"Ab"));

            let reencoded = encode_tiff(&decoded.frame, &options).unwrap();
            let second = decode_tiff(&reencoded, &decode_options).unwrap();
            assert_eq!(second.frame.metadata.exif, Some(first_exif));
            assert_eq!(second.frame.metadata.extra, metadata.extra);
        }
    }

    let frame = make_frame(
        4,
        3,
        Channels::Rgb,
        SampleType::U8,
        PixelLayout::Interleaved,
        metadata,
    );
    let options = TiffEncodeOptions {
        include_metadata: false,
        ..TiffEncodeOptions::default()
    };
    let bytes = encode_tiff(&frame, &options).unwrap();
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.metadata.orientation, 1);
    assert_eq!(decoded.frame.metadata.icc_profile, None);
    assert_eq!(decoded.frame.metadata.xmp, None);
    assert_eq!(decoded.frame.metadata.exif, None);
    assert!(decoded.frame.metadata.extra.is_empty());
    assert_eq!(decoded.frame.samples, frame.samples);
}

#[test]
fn moderately_sized_image_strips_and_tiles() {
    let width = 257u32;
    let height = 193u32;
    let frame = make_frame(
        width,
        height,
        Channels::Rgb,
        SampleType::U16,
        PixelLayout::Interleaved,
        Metadata::default(),
    );

    let strip_options = TiffEncodeOptions {
        byte_order: ByteOrder::Big,
        compression: TiffCompression::Lzw,
        predictor: Predictor::Horizontal,
        layout: TiffLayout::Strips { rows_per_strip: 37 },
        ..TiffEncodeOptions::default()
    };
    assert_simple_roundtrip(&frame, &strip_options);

    let tile_options = TiffEncodeOptions {
        bigtiff: true,
        compression: TiffCompression::Deflate,
        layout: TiffLayout::Tiles {
            width: 32,
            height: 32,
        },
        ..TiffEncodeOptions::default()
    };
    assert_simple_roundtrip(&frame, &tile_options);
}

#[test]
fn memory_limits_reject_oversized_decodes() {
    let frame = make_frame(
        8,
        8,
        Channels::Rgb,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    let bytes = encode_tiff(&frame, &TiffEncodeOptions::default()).unwrap();
    let image_bytes = 8 * 8 * 3;
    let tight = TiffDecodeOptions {
        limits: MemoryLimits {
            max_image_bytes: image_bytes - 1,
            max_tile_bytes: 1_000_000,
        },
        ..TiffDecodeOptions::default()
    };
    assert!(matches!(
        decode_tiff(&bytes, &tight),
        Err(TiffError::LimitExceeded { .. })
    ));
    let enough = TiffDecodeOptions {
        limits: MemoryLimits {
            max_image_bytes: image_bytes,
            max_tile_bytes: image_bytes,
        },
        ..TiffDecodeOptions::default()
    };
    assert!(decode_tiff(&bytes, &enough).is_ok());

    let big = make_frame(
        32,
        32,
        Channels::Gray,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    let options = TiffEncodeOptions {
        layout: TiffLayout::Strips { rows_per_strip: 32 },
        ..TiffEncodeOptions::default()
    };
    let big_bytes = encode_tiff(&big, &options).unwrap();
    let tile_limit = TiffDecodeOptions {
        limits: MemoryLimits {
            max_image_bytes: 100_000,
            max_tile_bytes: 100,
        },
        ..TiffDecodeOptions::default()
    };
    assert!(matches!(
        decode_tiff(&big_bytes, &tile_limit),
        Err(TiffError::LimitExceeded { .. })
    ));
}

#[derive(Clone)]
enum TestValue {
    Data(Vec<u8>),
    Offsets(Vec<usize>),
    Counts(Vec<usize>),
}

#[derive(Clone)]
struct TestTag {
    tag: u16,
    field_type: u16,
    value: TestValue,
}

fn test_type_size(field_type: u16) -> usize {
    match field_type {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 | 16 | 17 | 18 => 8,
        _ => 1,
    }
}

fn build_test_tiff(mut tags: Vec<TestTag>, blobs: Vec<Vec<u8>>) -> Vec<u8> {
    tags.sort_by_key(|tag| tag.tag);
    let count = tags.len();
    let ifd_offset = 8usize;
    let ifd_size = 2 + 12 * count + 4;
    let mut cursor = ifd_offset + ifd_size;
    let mut counts = Vec::with_capacity(count);
    let mut sizes = Vec::with_capacity(count);
    for tag in &tags {
        let (elements, size) = match &tag.value {
            TestValue::Data(data) => (data.len() / test_type_size(tag.field_type), data.len()),
            TestValue::Offsets(refs) => (refs.len(), refs.len() * 4),
            TestValue::Counts(refs) => (refs.len(), refs.len() * 4),
        };
        counts.push(elements as u32);
        sizes.push(size);
    }
    let mut external_offsets = vec![None; count];
    for index in 0..count {
        if sizes[index] > 4 {
            cursor = (cursor + 1) & !1;
            external_offsets[index] = Some(cursor);
            cursor += sizes[index];
        }
    }
    let mut blob_offsets = vec![0usize; blobs.len()];
    for (index, blob) in blobs.iter().enumerate() {
        cursor = (cursor + 1) & !1;
        blob_offsets[index] = cursor;
        cursor += blob.len();
    }
    let mut output = vec![0u8; cursor];
    output[0..4].copy_from_slice(&[b'I', b'I', 42, 0]);
    output[4..8].copy_from_slice(&(ifd_offset as u32).to_le_bytes());
    output[ifd_offset..ifd_offset + 2].copy_from_slice(&(count as u16).to_le_bytes());
    for (index, tag) in tags.iter().enumerate() {
        let position = ifd_offset + 2 + index * 12;
        output[position..position + 2].copy_from_slice(&tag.tag.to_le_bytes());
        output[position + 2..position + 4].copy_from_slice(&tag.field_type.to_le_bytes());
        output[position + 4..position + 8].copy_from_slice(&counts[index].to_le_bytes());
        let data = match &tag.value {
            TestValue::Data(data) => data.clone(),
            TestValue::Offsets(refs) => refs
                .iter()
                .flat_map(|&reference| (blob_offsets[reference] as u32).to_le_bytes())
                .collect(),
            TestValue::Counts(refs) => refs
                .iter()
                .flat_map(|&reference| (blobs[reference].len() as u32).to_le_bytes())
                .collect(),
        };
        if data.len() <= 4 {
            output[position + 8..position + 8 + data.len()].copy_from_slice(&data);
        } else {
            let offset = external_offsets[index].expect("external offset");
            output[position + 8..position + 12].copy_from_slice(&(offset as u32).to_le_bytes());
            output[offset..offset + data.len()].copy_from_slice(&data);
        }
    }
    for (index, blob) in blobs.iter().enumerate() {
        let offset = blob_offsets[index];
        output[offset..offset + blob.len()].copy_from_slice(blob);
    }
    output
}

fn data_tag(tag: u16, field_type: u16, data: &[u8]) -> TestTag {
    TestTag {
        tag,
        field_type,
        value: TestValue::Data(data.to_vec()),
    }
}

fn short_tag(tag: u16, value: u16) -> TestTag {
    data_tag(tag, 3, &value.to_le_bytes())
}

fn short_array_tag(tag: u16, values: &[u16]) -> TestTag {
    let mut data = Vec::new();
    for value in values {
        data.extend_from_slice(&value.to_le_bytes());
    }
    data_tag(tag, 3, &data)
}

fn long_tag(tag: u16, value: u32) -> TestTag {
    data_tag(tag, 4, &value.to_le_bytes())
}

fn raw_gray_tiff(
    width: u32,
    height: u32,
    bits: u16,
    photometric: u16,
    fill_order: u16,
    data: Vec<u8>,
) -> Vec<u8> {
    let row_bytes = (width as usize * usize::from(bits)).div_ceil(8);
    assert_eq!(data.len(), row_bytes * height as usize);
    let tags = vec![
        long_tag(256, width),
        long_tag(257, height),
        short_tag(258, bits),
        short_tag(259, 1),
        short_tag(262, photometric),
        TestTag {
            tag: 273,
            field_type: 4,
            value: TestValue::Offsets(vec![0]),
        },
        short_tag(266, fill_order),
        short_tag(277, 1),
        long_tag(278, height),
        TestTag {
            tag: 279,
            field_type: 4,
            value: TestValue::Counts(vec![0]),
        },
        short_tag(284, 1),
        short_tag(339, 1),
    ];
    build_test_tiff(tags, vec![data])
}

#[test]
fn white_is_zero_inverts_eight_and_sixteen_bit_samples() {
    let bytes = raw_gray_tiff(3, 1, 8, 0, 1, vec![0, 128, 255]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.samples, Samples::U8(vec![255, 127, 0]));

    let mut data = Vec::new();
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&32768u16.to_le_bytes());
    data.extend_from_slice(&65535u16.to_le_bytes());
    let bytes = raw_gray_tiff(3, 1, 16, 0, 1, data);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.samples, Samples::U16(vec![65535, 32767, 0]));
}

#[test]
fn low_bit_grayscale_expands_and_normalizes_white_is_zero() {
    let bytes = raw_gray_tiff(5, 1, 4, 0, 1, vec![0x01, 0x23, 0xF0]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.sample_type, SampleType::U8);
    assert_eq!(decoded.frame.channels, Channels::Gray);
    assert_eq!(
        decoded.frame.samples,
        Samples::U8(vec![255, 238, 221, 204, 0])
    );

    let bytes = raw_gray_tiff(4, 1, 2, 0, 1, vec![0x1B]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.samples, Samples::U8(vec![255, 170, 85, 0]));

    let bytes = raw_gray_tiff(8, 1, 1, 0, 1, vec![0b1010_0000]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(
        decoded.frame.samples,
        Samples::U8(vec![0, 255, 0, 255, 255, 255, 255, 255])
    );

    let bytes = raw_gray_tiff(4, 1, 4, 1, 1, vec![0x12, 0x30]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.samples, Samples::U8(vec![17, 34, 51, 0]));

    let bytes = raw_gray_tiff(4, 1, 4, 1, 2, vec![0x21, 0x03]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.samples, Samples::U8(vec![17, 34, 51, 0]));

    let tags = vec![
        long_tag(256, 3),
        long_tag(257, 1),
        short_tag(258, 8),
        short_tag(259, 1),
        short_tag(262, 4),
        TestTag {
            tag: 273,
            field_type: 4,
            value: TestValue::Offsets(vec![0]),
        },
        short_tag(277, 1),
        long_tag(278, 1),
        TestTag {
            tag: 279,
            field_type: 4,
            value: TestValue::Counts(vec![0]),
        },
        short_tag(284, 1),
        short_tag(339, 1),
    ];
    let mask = build_test_tiff(tags, vec![vec![0, 64, 255]]);
    let decoded = decode_tiff(&mask, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.channels, Channels::Gray);
    assert_eq!(decoded.frame.samples, Samples::U8(vec![0, 64, 255]));
}

fn classic_first_ifd_offset(bytes: &[u8]) -> usize {
    u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize
}

fn classic_entry_position(bytes: &[u8], tag: u16) -> usize {
    let ifd = classic_first_ifd_offset(bytes);
    let count = u16::from_le_bytes([bytes[ifd], bytes[ifd + 1]]) as usize;
    for index in 0..count {
        let position = ifd + 2 + index * 12;
        let found = u16::from_le_bytes([bytes[position], bytes[position + 1]]);
        if found == tag {
            return position;
        }
    }
    panic!("tag {tag} not found");
}

fn patch_u16(bytes: &mut [u8], position: usize, value: u16) {
    bytes[position..position + 2].copy_from_slice(&value.to_le_bytes());
}

fn patch_u32(bytes: &mut [u8], position: usize, value: u32) {
    bytes[position..position + 4].copy_from_slice(&value.to_le_bytes());
}

fn patch_u64(bytes: &mut [u8], position: usize, value: u64) {
    bytes[position..position + 8].copy_from_slice(&value.to_le_bytes());
}

#[test]
fn corrupt_inputs_fail_cleanly() {
    let options = default_decode_options();
    assert!(decode_tiff(&[], &options).is_err());
    assert!(decode_tiff(b"II", &options).is_err());
    assert!(tiff_page_count(&[]).is_err());

    let frame = make_frame(
        16,
        16,
        Channels::Rgb,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    let encode_options = TiffEncodeOptions {
        layout: TiffLayout::Strips { rows_per_strip: 8 },
        ..TiffEncodeOptions::default()
    };
    let valid = encode_tiff(&frame, &encode_options).unwrap();

    for length in [4usize, valid.len() / 2, valid.len() - 1] {
        assert!(decode_tiff(&valid[..length], &options).is_err());
    }

    let mut bad = valid.clone();
    bad[0] = b'X';
    bad[1] = b'X';
    assert!(decode_tiff(&bad, &options).is_err());
    assert!(tiff_page_count(&bad).is_err());

    let mut bad = valid.clone();
    bad[2] = 0;
    bad[3] = 0;
    assert!(decode_tiff(&bad, &options).is_err());

    let mut bad = valid.clone();
    patch_u32(&mut bad, 4, 0xFFFF_FFF0);
    assert!(decode_tiff(&bad, &options).is_err());

    let mut bad = valid.clone();
    let ifd = classic_first_ifd_offset(&bad);
    let entries = u16::from_le_bytes([bad[ifd], bad[ifd + 1]]) as usize;
    patch_u32(&mut bad, ifd + 2 + entries * 12, ifd as u32);
    assert!(matches!(
        decode_tiff(&bad, &options),
        Err(TiffError::IfdLoop)
    ));
    assert!(matches!(tiff_page_count(&bad), Err(TiffError::IfdLoop)));

    let mut bad = valid.clone();
    let position = classic_entry_position(&bad, 256);
    patch_u32(&mut bad, position + 8, u32::MAX);
    assert!(decode_tiff(&bad, &options).is_err());

    let mut bad = valid.clone();
    let position = classic_entry_position(&bad, 256);
    patch_u32(&mut bad, position + 8, 0);
    assert!(matches!(
        decode_tiff(&bad, &options),
        Err(TiffError::InvalidDimensions(0, 16))
    ));

    let mut bad = valid.clone();
    let position = classic_entry_position(&bad, 258);
    patch_u32(&mut bad, position + 4, u32::MAX);
    assert!(decode_tiff(&bad, &options).is_err());

    let mut bad = valid.clone();
    let position = classic_entry_position(&bad, 259);
    patch_u16(&mut bad, position + 8, 999);
    assert!(matches!(
        decode_tiff(&bad, &options),
        Err(TiffError::UnsupportedCompression(999))
    ));

    for photometric in [3u16, 5, 6, 99] {
        let mut bad = valid.clone();
        let position = classic_entry_position(&bad, 262);
        patch_u16(&mut bad, position + 8, photometric);
        assert!(decode_tiff(&bad, &options).is_err());
    }

    let mut bad = valid.clone();
    let position = classic_entry_position(&bad, 277);
    patch_u16(&mut bad, position + 8, 0);
    assert!(matches!(
        decode_tiff(&bad, &options),
        Err(TiffError::UnsupportedSamplesPerPixel(0))
    ));

    let single = make_frame(
        8,
        8,
        Channels::Rgb,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    let single_options = TiffEncodeOptions {
        layout: TiffLayout::Strips { rows_per_strip: 8 },
        ..TiffEncodeOptions::default()
    };
    let single_bytes = encode_tiff(&single, &single_options).unwrap();
    let mut bad = single_bytes.clone();
    let position = classic_entry_position(&bad, 273);
    patch_u32(&mut bad, position + 8, (single_bytes.len() + 100) as u32);
    assert!(decode_tiff(&bad, &options).is_err());
    let mut bad = single_bytes;
    let position = classic_entry_position(&bad, 279);
    patch_u32(&mut bad, position + 8, u32::MAX);
    assert!(decode_tiff(&bad, &options).is_err());

    let mut bad = valid.clone();
    let position = classic_entry_position(&bad, 273);
    let original_count = u32::from_le_bytes([
        bad[position + 4],
        bad[position + 5],
        bad[position + 6],
        bad[position + 7],
    ]);
    assert_eq!(original_count, 2);
    patch_u32(&mut bad, position + 4, 1);
    assert!(matches!(
        decode_tiff(&bad, &options),
        Err(TiffError::InvalidStripCount { .. })
    ));

    let tiled_frame = make_frame(
        32,
        32,
        Channels::Gray,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    let tile_options = TiffEncodeOptions {
        layout: TiffLayout::Tiles {
            width: 16,
            height: 16,
        },
        ..TiffEncodeOptions::default()
    };
    let tile_bytes = encode_tiff(&tiled_frame, &tile_options).unwrap();
    let mut bad = tile_bytes;
    let position = classic_entry_position(&bad, 324);
    patch_u32(&mut bad, position + 4, 3);
    assert!(matches!(
        decode_tiff(&bad, &options),
        Err(TiffError::InvalidTileCount { .. })
    ));

    let big_options = TiffEncodeOptions {
        bigtiff: true,
        ..TiffEncodeOptions::default()
    };
    let big = encode_tiff(&single, &big_options).unwrap();
    let first_ifd = u64::from_le_bytes(big[8..16].try_into().expect("bigtiff offset")) as usize;
    let mut bad = big;
    patch_u64(&mut bad, first_ifd, u64::MAX);
    assert!(matches!(
        tiff_page_count(&bad),
        Err(TiffError::TooManyIfdEntries { .. })
    ));

    let missing_byte_counts = build_test_tiff(
        vec![
            long_tag(256, 4),
            long_tag(257, 4),
            short_tag(258, 8),
            short_tag(259, 1),
            short_tag(262, 1),
            TestTag {
                tag: 273,
                field_type: 4,
                value: TestValue::Offsets(vec![0]),
            },
            short_tag(277, 1),
            long_tag(278, 4),
            short_tag(284, 1),
        ],
        vec![vec![0u8; 16]],
    );
    assert!(matches!(
        decode_tiff(&missing_byte_counts, &options),
        Err(TiffError::MissingTag(279))
    ));

    let invalid_field_type = build_test_tiff(
        vec![
            long_tag(256, 1),
            long_tag(257, 1),
            short_tag(258, 8),
            short_tag(259, 1),
            short_tag(262, 1),
            TestTag {
                tag: 273,
                field_type: 4,
                value: TestValue::Offsets(vec![0]),
            },
            short_tag(277, 1),
            long_tag(278, 1),
            TestTag {
                tag: 279,
                field_type: 4,
                value: TestValue::Counts(vec![0]),
            },
            data_tag(65000, 77, &[1]),
        ],
        vec![vec![42u8]],
    );
    assert!(matches!(
        decode_tiff(&invalid_field_type, &options),
        Err(TiffError::InvalidFieldType(77))
    ));

    let bad_bits = build_test_tiff(
        vec![
            long_tag(256, 2),
            long_tag(257, 1),
            short_array_tag(258, &[8, 8]),
            short_tag(259, 1),
            short_tag(262, 2),
            TestTag {
                tag: 273,
                field_type: 4,
                value: TestValue::Offsets(vec![0]),
            },
            short_tag(277, 3),
            long_tag(278, 1),
            TestTag {
                tag: 279,
                field_type: 4,
                value: TestValue::Counts(vec![0]),
            },
        ],
        vec![vec![0u8; 6]],
    );
    assert!(decode_tiff(&bad_bits, &options).is_err());

    let bad_samples = build_test_tiff(
        vec![
            long_tag(256, 2),
            long_tag(257, 1),
            short_array_tag(258, &[8, 8, 8, 8, 8]),
            short_tag(259, 1),
            short_tag(262, 2),
            TestTag {
                tag: 273,
                field_type: 4,
                value: TestValue::Offsets(vec![0]),
            },
            short_tag(277, 5),
            long_tag(278, 1),
            TestTag {
                tag: 279,
                field_type: 4,
                value: TestValue::Counts(vec![0]),
            },
        ],
        vec![vec![0u8; 10]],
    );
    assert!(matches!(
        decode_tiff(&bad_samples, &options),
        Err(TiffError::UnsupportedSamplesPerPixel(5))
    ));
}

#[test]
fn rejects_unsupported_tile_and_offset_shapes() {
    let options = default_decode_options();
    let bad_rows = build_test_tiff(
        vec![
            long_tag(256, 2),
            long_tag(257, 2),
            short_tag(258, 8),
            short_tag(259, 1),
            short_tag(262, 1),
            TestTag {
                tag: 273,
                field_type: 4,
                value: TestValue::Offsets(vec![0]),
            },
            short_tag(277, 1),
            long_tag(278, 0),
            TestTag {
                tag: 279,
                field_type: 4,
                value: TestValue::Counts(vec![0]),
            },
        ],
        vec![vec![0u8; 4]],
    );
    assert!(decode_tiff(&bad_rows, &options).is_err());

    let zero_tile = build_test_tiff(
        vec![
            long_tag(256, 4),
            long_tag(257, 4),
            short_tag(258, 8),
            short_tag(259, 1),
            short_tag(262, 1),
            short_tag(277, 1),
            long_tag(322, 0),
            long_tag(323, 16),
            TestTag {
                tag: 324,
                field_type: 4,
                value: TestValue::Offsets(vec![0]),
            },
            TestTag {
                tag: 325,
                field_type: 4,
                value: TestValue::Counts(vec![0]),
            },
        ],
        vec![vec![0u8; 16]],
    );
    assert!(decode_tiff(&zero_tile, &options).is_err());
}

fn bits_to_bytes(bits: &[u8]) -> Vec<u8> {
    let mut output = Vec::new();
    let mut byte = 0u8;
    let mut count = 0u8;
    for &bit in bits {
        byte = (byte << 1) | (bit & 1);
        count += 1;
        if count == 8 {
            output.push(byte);
            byte = 0;
            count = 0;
        }
    }
    if count > 0 {
        byte <<= 8 - count;
        output.push(byte);
    }
    output
}

#[test]
fn ccitt_known_tiny_vectors() {
    let eol: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    let mut bits = Vec::new();
    bits.extend_from_slice(&eol);
    bits.extend_from_slice(&[1, 0, 1, 1]); // white 4
    bits.extend_from_slice(&[0, 1, 1]); // black 4
    bits.extend_from_slice(&[1, 0, 0, 1, 1]); // white 8
    bits.extend_from_slice(&eol);
    for _ in 0..5 {
        bits.extend_from_slice(&eol);
    }
    let stream = bits_to_bytes(&bits);
    let tags = vec![
        long_tag(256, 16),
        long_tag(257, 1),
        short_tag(258, 1),
        short_tag(259, 3),
        short_tag(262, 0),
        TestTag {
            tag: 273,
            field_type: 4,
            value: TestValue::Offsets(vec![0]),
        },
        short_tag(277, 1),
        long_tag(278, 1),
        TestTag {
            tag: 279,
            field_type: 4,
            value: TestValue::Counts(vec![0]),
        },
        short_tag(284, 1),
        short_tag(292, 0),
        short_tag(339, 1),
    ];
    let bytes = build_test_tiff(tags, vec![stream.clone()]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    let mut expected = vec![255u8; 4];
    expected.extend(std::iter::repeat_n(0u8, 4));
    expected.extend(std::iter::repeat_n(255u8, 8));
    assert_eq!(decoded.frame.samples, Samples::U8(expected));

    let reversed: Vec<u8> = stream.iter().map(|byte| byte.reverse_bits()).collect();
    let tags = vec![
        long_tag(256, 16),
        long_tag(257, 1),
        short_tag(258, 1),
        short_tag(259, 3),
        short_tag(262, 0),
        short_tag(266, 2),
        TestTag {
            tag: 273,
            field_type: 4,
            value: TestValue::Offsets(vec![0]),
        },
        short_tag(277, 1),
        long_tag(278, 1),
        TestTag {
            tag: 279,
            field_type: 4,
            value: TestValue::Counts(vec![0]),
        },
        short_tag(284, 1),
        short_tag(292, 0),
        short_tag(339, 1),
    ];
    let bytes = build_test_tiff(tags, vec![reversed]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    let mut expected = vec![255u8; 4];
    expected.extend(std::iter::repeat_n(0u8, 4));
    expected.extend(std::iter::repeat_n(255u8, 8));
    assert_eq!(decoded.frame.samples, Samples::U8(expected));

    // Minimal Group 4 all-white line followed by an EOFB marker.
    let g4_stream = vec![0x80, 0x08, 0x00, 0x80];
    let tags = vec![
        long_tag(256, 8),
        long_tag(257, 1),
        short_tag(258, 1),
        short_tag(259, 4),
        short_tag(262, 0),
        TestTag {
            tag: 273,
            field_type: 4,
            value: TestValue::Offsets(vec![0]),
        },
        short_tag(277, 1),
        long_tag(278, 1),
        TestTag {
            tag: 279,
            field_type: 4,
            value: TestValue::Counts(vec![0]),
        },
        short_tag(284, 1),
        short_tag(293, 0),
        short_tag(339, 1),
    ];
    let bytes = build_test_tiff(tags, vec![g4_stream]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.samples, Samples::U8(vec![255u8; 8]));
}

fn jpeg_fixture(hex: &str) -> Vec<u8> {
    let hex: Vec<u8> = hex
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    let (pairs, _) = hex.as_chunks::<2>();
    let mut bytes = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let high = (pair[0] as char).to_digit(16).expect("hex high") as u8;
        let low = (pair[1] as char).to_digit(16).expect("hex low") as u8;
        bytes.push((high << 4) | low);
    }
    bytes
}

#[test]
fn jpeg_compressed_strip_decodes() {
    let gray_hex = concat!(
        "ffd8ffdb004300",
        "010101010101010101010101010101010101010101010101",
        "010101010101010101010101010101010101010101010101",
        "01010101010101010101010101010101",
        "ffc0000b080008000801011100",
        "ffc40014000100000000000000000000000000000000",
        "ffc40014100100000000000000000000000000000000",
        "ffda0008010100003f003f",
        "ffd9"
    );
    let gray_tags = vec![
        long_tag(256, 8),
        long_tag(257, 8),
        short_tag(258, 8),
        short_tag(259, 7),
        short_tag(262, 1),
        TestTag {
            tag: 273,
            field_type: 4,
            value: TestValue::Offsets(vec![0]),
        },
        short_tag(277, 1),
        long_tag(278, 8),
        TestTag {
            tag: 279,
            field_type: 4,
            value: TestValue::Counts(vec![0]),
        },
        short_tag(284, 1),
        short_tag(339, 1),
    ];
    let gray_bytes = build_test_tiff(gray_tags, vec![jpeg_fixture(gray_hex)]);
    let decoded = decode_tiff(&gray_bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.compression, TiffCompression::Jpeg);
    assert_eq!(decoded.frame.channels, Channels::Gray);
    assert_eq!(decoded.frame.sample_type, SampleType::U8);
    assert_eq!(decoded.frame.width, 8);
    assert_eq!(decoded.frame.height, 8);
    assert_eq!(decoded.frame.samples, Samples::U8(vec![128u8; 64]));

    let rgb_hex = concat!(
        "ffd8ffdb004300",
        "010101010101010101010101010101010101010101010101",
        "010101010101010101010101010101010101010101010101",
        "01010101010101010101010101010101",
        "ffc00011080008000803011100021100031100",
        "ffc40014000100000000000000000000000000000000",
        "ffc40014100100000000000000000000000000000000",
        "ffda000c03010002000300003f0003",
        "ffd9"
    );
    let rgb_tags = vec![
        long_tag(256, 8),
        long_tag(257, 8),
        short_array_tag(258, &[8, 8, 8]),
        short_tag(259, 7),
        short_tag(262, 6),
        TestTag {
            tag: 273,
            field_type: 4,
            value: TestValue::Offsets(vec![0]),
        },
        short_tag(277, 3),
        long_tag(278, 8),
        TestTag {
            tag: 279,
            field_type: 4,
            value: TestValue::Counts(vec![0]),
        },
        short_tag(284, 1),
        short_array_tag(339, &[1, 1, 1]),
    ];
    let rgb_bytes = build_test_tiff(rgb_tags, vec![jpeg_fixture(rgb_hex)]);
    let decoded = decode_tiff(&rgb_bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.frame.channels, Channels::Rgb);
    assert_eq!(decoded.frame.width, 8);
    assert_eq!(decoded.frame.height, 8);
    match decoded.frame.samples {
        Samples::U8(pixels) => {
            assert_eq!(pixels.len(), 8 * 8 * 3);
            assert!(pixels.iter().all(|value| (120..=136).contains(value)));
        }
        other => panic!("unexpected samples: {other:?}"),
    }
}

#[test]
fn ccitt_1d_bilevel_roundtrip() {
    for tiled in [false, true] {
        for bigtiff in [false, true] {
            let options = TiffEncodeOptions {
                compression: TiffCompression::Ccitt1D,
                byte_order: if bigtiff {
                    ByteOrder::Big
                } else {
                    ByteOrder::Little
                },
                bigtiff,
                layout: if tiled {
                    TiffLayout::Tiles {
                        width: 16,
                        height: 16,
                    }
                } else {
                    TiffLayout::Strips { rows_per_strip: 7 }
                },
                ..TiffEncodeOptions::default()
            };
            let frame = bilevel_frame(37, 21);
            assert_simple_roundtrip(&frame, &options);
        }
    }

    // Two rows of Modified Huffman codes: white 4, black 4, white 8; then
    // one all-white row of 16 pixels. Rows are independently byte aligned.
    let stream = vec![0b1011_0111, 0b0011_0000, 0b1010_1000];
    let tags = vec![
        long_tag(256, 16),
        long_tag(257, 3),
        short_tag(258, 1),
        short_tag(259, 2),
        short_tag(262, 0),
        TestTag {
            tag: 273,
            field_type: 4,
            value: TestValue::Offsets(vec![0]),
        },
        short_tag(277, 1),
        long_tag(278, 3),
        TestTag {
            tag: 279,
            field_type: 4,
            value: TestValue::Counts(vec![0]),
        },
        short_tag(284, 1),
        short_tag(339, 1),
    ];
    // The third row is another white-16 run encoded in the next byte.
    let stream = [stream.as_slice(), &[0b1010_1000][..]].concat();
    let bytes = build_test_tiff(tags.clone(), vec![stream.clone()]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    let mut expected = vec![255u8; 4];
    expected.extend(std::iter::repeat_n(0u8, 4));
    expected.extend(std::iter::repeat_n(255u8, 8));
    expected.extend(std::iter::repeat_n(255u8, 16));
    expected.extend(std::iter::repeat_n(255u8, 16));
    assert_eq!(decoded.frame.samples, Samples::U8(expected));

    let reversed: Vec<u8> = stream.iter().map(|byte| byte.reverse_bits()).collect();
    let mut reversed_tags = tags;
    reversed_tags.push(short_tag(266, 2));
    let bytes = build_test_tiff(reversed_tags, vec![reversed]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    let mut expected = vec![255u8; 4];
    expected.extend(std::iter::repeat_n(0u8, 4));
    expected.extend(std::iter::repeat_n(255u8, 8));
    expected.extend(std::iter::repeat_n(255u8, 16));
    expected.extend(std::iter::repeat_n(255u8, 16));
    assert_eq!(decoded.frame.samples, Samples::U8(expected));

    let rgb = make_frame(
        4,
        4,
        Channels::Rgb,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    let options = TiffEncodeOptions {
        compression: TiffCompression::Ccitt1D,
        ..TiffEncodeOptions::default()
    };
    assert!(matches!(
        encode_tiff(&rgb, &options),
        Err(TiffError::Unsupported(_))
    ));
}

#[test]
fn jpeg_and_old_jpeg_roundtrip_approximately() {
    for compression in [TiffCompression::Jpeg, TiffCompression::OldJpeg] {
        for channels in [Channels::Gray, Channels::Rgb] {
            for (layout, bigtiff) in [
                (TiffLayout::Strips { rows_per_strip: 5 }, false),
                (
                    TiffLayout::Tiles {
                        width: 8,
                        height: 8,
                    },
                    true,
                ),
            ] {
                let width = 13u32;
                let height = 11u32;
                let count = width as usize * height as usize * channels.count();
                let mut pixels = Vec::with_capacity(count);
                for y in 0..height {
                    for x in 0..width {
                        let luma = ((x * 19 + y * 7 + 16) % 200) as u8 + 20;
                        match channels {
                            Channels::Gray => pixels.push(luma),
                            Channels::Rgb => {
                                pixels.push(luma);
                                pixels.push(luma / 2 + 60);
                                pixels.push(200 - luma / 3);
                            }
                            _ => unreachable!(),
                        }
                    }
                }
                let frame = Frame::new(
                    width,
                    height,
                    channels,
                    PixelLayout::Interleaved,
                    Samples::U8(pixels),
                    Metadata::default(),
                )
                .unwrap();
                let options = TiffEncodeOptions {
                    compression,
                    layout,
                    bigtiff,
                    byte_order: if bigtiff {
                        ByteOrder::Big
                    } else {
                        ByteOrder::Little
                    },
                    ..TiffEncodeOptions::default()
                };
                let bytes = encode_tiff(&frame, &options).unwrap();
                if compression == TiffCompression::OldJpeg && !bigtiff {
                    classic_entry_position(&bytes, 513);
                    classic_entry_position(&bytes, 514);
                }
                let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
                assert_eq!(decoded.compression, compression);
                assert_eq!(decoded.byte_order, options.byte_order);
                assert_eq!(decoded.frame.width, width);
                assert_eq!(decoded.frame.height, height);
                assert_eq!(decoded.frame.channels, channels);
                assert_eq!(decoded.frame.sample_type, SampleType::U8);
                match (&frame.samples, &decoded.frame.samples) {
                    (Samples::U8(expected), Samples::U8(actual)) => {
                        assert_eq!(expected.len(), actual.len());
                        let total_error: u32 = expected
                            .iter()
                            .zip(actual)
                            .map(|(&left, &right)| u32::from(left.abs_diff(right)))
                            .sum();
                        let mean_error = total_error as f64 / expected.len() as f64;
                        assert!(
                            mean_error <= 6.0,
                            "mean JPEG error {mean_error} for {compression:?} {channels:?}"
                        );
                    }
                    _ => panic!("unexpected JPEG roundtrip sample type"),
                }
            }
        }
    }

    let gray = make_frame(
        4,
        4,
        Channels::Gray,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    for options in [
        TiffEncodeOptions {
            compression: TiffCompression::Jpeg,
            planar: PlanarConfig::Planar,
            ..TiffEncodeOptions::default()
        },
        TiffEncodeOptions {
            compression: TiffCompression::Jpeg,
            predictor: Predictor::Horizontal,
            ..TiffEncodeOptions::default()
        },
        TiffEncodeOptions {
            compression: TiffCompression::OldJpeg,
            predictor: Predictor::Horizontal,
            ..TiffEncodeOptions::default()
        },
    ] {
        assert!(matches!(
            encode_tiff(&gray, &options),
            Err(TiffError::Unsupported(_))
        ));
    }
    let rgba = make_frame(
        4,
        4,
        Channels::Rgba,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    let options = TiffEncodeOptions {
        compression: TiffCompression::Jpeg,
        ..TiffEncodeOptions::default()
    };
    assert!(matches!(
        encode_tiff(&rgba, &options),
        Err(TiffError::Unsupported(_))
    ));
}

#[test]
fn corrupt_input_sweeps_are_bounded() {
    let frame = make_frame(
        8,
        8,
        Channels::Gray,
        SampleType::U8,
        PixelLayout::Interleaved,
        Metadata::default(),
    );
    let cases = [
        encode_tiff(
            &frame,
            &TiffEncodeOptions {
                compression: TiffCompression::Lzw,
                layout: TiffLayout::Strips { rows_per_strip: 3 },
                ..TiffEncodeOptions::default()
            },
        )
        .unwrap(),
        encode_tiff(
            &frame,
            &TiffEncodeOptions {
                compression: TiffCompression::Lzw,
                layout: TiffLayout::Tiles {
                    width: 4,
                    height: 4,
                },
                bigtiff: true,
                byte_order: ByteOrder::Big,
                ..TiffEncodeOptions::default()
            },
        )
        .unwrap(),
        encode_tiff_pages(
            std::slice::from_ref(&frame),
            &TiffEncodeOptions {
                compression: TiffCompression::PackBits,
                bigtiff: true,
                ..TiffEncodeOptions::default()
            },
        )
        .unwrap(),
    ];
    let options = default_decode_options();
    for (case_index, bytes) in cases.iter().enumerate() {
        for length in 0..bytes.len() {
            let prefix = &bytes[..length];
            assert!(
                decode_tiff(prefix, &options).is_err(),
                "decode accepted truncated case {case_index} at {length}/{}",
                bytes.len()
            );
            let _ = tiff_page_count(prefix);
        }
        for index in 0..bytes.len() {
            for mask in [0x01u8, 0x80, 0xff] {
                let mut mutated = bytes.clone();
                mutated[index] ^= mask;
                let _ = decode_tiff(&mutated, &options);
                let _ = tiff_page_count(&mutated);
            }
        }
    }
}

#[test]
fn jpeg_tables_and_old_style_interchange_decode() {
    let gray_hex = concat!(
        "ffd8ffdb004300",
        "010101010101010101010101010101010101010101010101",
        "010101010101010101010101010101010101010101010101",
        "01010101010101010101010101010101",
        "ffc0000b080008000801011100",
        "ffc40014000100000000000000000000000000000000",
        "ffc40014100100000000000000000000000000000000",
        "ffda0008010100003f003f",
        "ffd9"
    );
    let full = jpeg_fixture(gray_hex);
    let sos = full
        .windows(2)
        .position(|pair| pair == [0xff, 0xda])
        .expect("SOI fixture has SOS");
    let mut tables_with_eoi = full[..sos].to_vec();
    tables_with_eoi.extend_from_slice(&[0xff, 0xd9]);
    let strip = full[sos..].to_vec();

    let base_tags = |compression: u16, offsets: TestTag, counts: TestTag| {
        vec![
            long_tag(256, 8),
            long_tag(257, 8),
            short_tag(258, 8),
            short_tag(259, compression),
            short_tag(262, 1),
            offsets,
            short_tag(277, 1),
            long_tag(278, 8),
            counts,
            short_tag(284, 1),
            short_tag(339, 1),
        ]
    };
    let strip_offsets = TestTag {
        tag: 273,
        field_type: 4,
        value: TestValue::Offsets(vec![1]),
    };
    let strip_counts = TestTag {
        tag: 279,
        field_type: 4,
        value: TestValue::Counts(vec![1]),
    };

    for tables in [tables_with_eoi.clone(), full[2..sos].to_vec()] {
        let mut tags = base_tags(7, strip_offsets.clone(), strip_counts.clone());
        tags.push(data_tag(347, 7, &tables));
        let bytes = build_test_tiff(tags, vec![tables, strip.clone()]);
        let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
        assert_eq!(decoded.compression, TiffCompression::Jpeg);
        assert_eq!(decoded.frame.samples, Samples::U8(vec![128u8; 64]));
    }

    let mut old_tags = base_tags(
        6,
        TestTag {
            tag: 513,
            field_type: 4,
            value: TestValue::Offsets(vec![0]),
        },
        TestTag {
            tag: 514,
            field_type: 4,
            value: TestValue::Counts(vec![0]),
        },
    );
    old_tags.retain(|tag| tag.tag != 273 && tag.tag != 279);
    let bytes = build_test_tiff(old_tags, vec![full]);
    let decoded = decode_tiff(&bytes, &default_decode_options()).unwrap();
    assert_eq!(decoded.compression, TiffCompression::OldJpeg);
    assert_eq!(decoded.frame.samples, Samples::U8(vec![128u8; 64]));
}
