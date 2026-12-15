"""Deterministic synthetic probe generator for the C-41 PV6 Phase 0 harness.

The generator writes one matching 16-bit little-endian uncompressed TIFF and
one matching linear DNG per probe. Both files carry the same raw sample data:
interleaved RGB, unsigned 16-bit, linear sRGB primaries with a D65 white point.
The probes cover the Phase 0 needs listed in ``reference/README.md``:

* known color patches (ColorChecker-like 24, saturated primaries, near-neutrals);
* neutral and low-amplitude smooth ramps for PV6 banding;
* highlight/shoulder and shadow/toe ramps;
* a deterministic noise field;
* edges and fine detail (fine lines, checkerboard, slanted edge, Siemens star);
* a geometry, crop, and perspective target grid with known coordinates.

All metadata is fixed and no timestamp is written, so outputs are byte-for-byte
deterministic. Analytic probes record ``seed=0`` because they do not consume a
PRNG. The noise probe uses a fixed SplitMix64 seed and records it in the
catalog and in its ``known_values``. The generator reads no environment
variables and writes only inside the caller-supplied ``out_dir``.

TIFF writer
    Baseline little-endian TIFF with one uncompressed RGB strip, sorted IFD
    tags, ``BitsPerSample=[16, 16, 16]``, ``SampleFormat=[1, 1, 1]``,
    ``PhotometricInterpretation=2``, and Resolution 300/1.

DNG writer
    TIFF-based DNG (DNGVersion 1.4.0.0, DNGBackwardVersion 1.1.0.0) with
    ``PhotometricInterpretation=34892`` (LinearRaw), 3 samples of 16-bit data,
    ``UniqueCameraModel``, Make/Model/Software, ``BlackLevel=[0, 0, 0]``,
    ``WhiteLevel=[65535, 65535, 65535]``, ``AsShotNeutral=[1/1, 1/1, 1/1]``,
    ``ColorMatrix1`` holding the CIE XYZ (D65) to linear sRGB matrix as
    SRATIONALs, ``CalibrationIlluminant1=21`` (D65), and ``ActiveArea`` in
    top/left/bottom/right order.

    ACR acceptance of these DNGs is pending the Phase 0 gate and pinned-build
    validation. The unit tests validate the container structure, offsets, tag
    values, and samples directly.

The public entry point is :func:`generate_probe_set`.
"""

from __future__ import annotations

import hashlib
import math
import os
import struct
import sys
from array import array
from collections.abc import Callable, Iterable
from pathlib import Path
from typing import Any, NamedTuple

SCHEMA_VERSION = 1
GENERATOR_NAME = "c-41-phase0-synthetic-probes"
GENERATOR_VERSION = "0.1.0"
BIT_DEPTH = 16
COLOR_SPACE = "linear-srgb-d65"
NOISE_SEED = 0xC41F00D5EED
DNG_VERSION = b"\x01\x04\x00\x00"
DNG_BACKWARD_VERSION = b"\x01\x01\x00\x00"
DNG_MAKE = "C-41"
DNG_MODEL = "C-41 Synthetic Probe"
DNG_UNIQUE_CAMERA_MODEL = "C-41 Synthetic Probe Camera"
DNG_SOFTWARE = f"{GENERATOR_NAME} {GENERATOR_VERSION}"

GENERATOR_INFO = {
    "name": GENERATOR_NAME,
    "version": GENERATOR_VERSION,
    "implementation": "python-stdlib",
    "byte_order": "little",
    "bit_depth": BIT_DEPTH,
    "deterministic": True,
}

# CIE XYZ (D65) to linear sRGB matrix, stored as SRATIONALs with a common
# denominator of 10_000_000. DNG ColorMatrix1 maps XYZ to camera-native values,
# so the inverse of the sRGB-to-XYZ matrix keeps our linear sRGB samples intact.
_COLOR_MATRIX_DEN = 10_000_000
COLOR_MATRIX1_SRATIONAL = (
    (32_404_548, _COLOR_MATRIX_DEN),
    (-15_371_389, _COLOR_MATRIX_DEN),
    (-4_985_315, _COLOR_MATRIX_DEN),
    (-9_692_664, _COLOR_MATRIX_DEN),
    (18_760_109, _COLOR_MATRIX_DEN),
    (415_561, _COLOR_MATRIX_DEN),
    (556_434, _COLOR_MATRIX_DEN),
    (-2_040_259, _COLOR_MATRIX_DEN),
    (10_572_252, _COLOR_MATRIX_DEN),
)

_TIFF_TYPE_SIZES = {1: 1, 2: 1, 3: 2, 4: 4, 5: 8, 10: 8}

# ColorChecker-like 24 patches. The 8-bit sRGB reference tuples are the
# standard ColorChecker averages. The linear16 values are hardcoded results of
# the sRGB transfer-function inverse so no libm differences can alter output.
_COLORCHECKER_PATCHES: tuple[tuple[str, tuple[int, int, int], tuple[int, int, int]], ...] = (
    ("dark skin", (115, 82, 68), (11235, 5530, 3788)),
    ("light skin", (194, 150, 130), (35355, 19987, 14629)),
    ("blue sky", (98, 122, 157), (8004, 12754, 22096)),
    ("foliage", (87, 108, 67), (6246, 9828, 3678)),
    ("blue flower", (133, 128, 177), (15371, 14146, 28813)),
    ("bluish green", (103, 189, 170), (8889, 33350, 26344)),
    ("orange", (214, 126, 44), (44069, 13673, 1651)),
    ("purplish blue", (80, 91, 166), (5257, 6856, 24990)),
    ("moderate red", (193, 90, 99), (34948, 6700, 8177)),
    ("purple", (94, 60, 108), (7335, 2961, 9828)),
    ("yellow green", (157, 188, 64), (22096, 32957, 3360)),
    ("orange yellow", (224, 163, 46), (48850, 24002, 1790)),
    ("blue", (56, 61, 150), (2592, 3058, 19987)),
    ("green", (70, 148, 73), (4014, 19407, 4366)),
    ("red", (175, 54, 60), (28094, 2418, 2961)),
    ("yellow", (231, 199, 31), (52369, 37429, 898)),
    ("magenta", (187, 86, 149), (32567, 6099, 19696)),
    ("cyan", (8, 133, 161), (159, 15371, 23357)),
    ("white", (243, 243, 242), (58737, 58737, 58190)),
    ("neutral 8", (200, 200, 200), (37852, 37852, 37852)),
    ("neutral 6.5", (160, 160, 160), (23038, 23038, 23038)),
    ("neutral 5", (122, 122, 121), (12754, 12754, 12530)),
    ("neutral 3.5", (85, 85, 85), (5953, 5953, 5953)),
    ("black", (52, 52, 52), (2250, 2250, 2250)),
)

_PRIMARY_PATCHES: tuple[tuple[str, tuple[int, int, int]], ...] = (
    ("red", (65535, 0, 0)),
    ("green", (0, 65535, 0)),
    ("blue", (0, 0, 65535)),
    ("cyan", (0, 65535, 65535)),
    ("magenta", (65535, 0, 65535)),
    ("yellow", (65535, 65535, 0)),
)

_NEAR_NEUTRAL_PATCHES: tuple[tuple[str, tuple[int, int, int]], ...] = (
    ("mid neutral", (32768, 32768, 32768)),
    ("cool tint", (32768, 33024, 33280)),
    ("warm tint", (33280, 33024, 32768)),
    ("blue tint", (32768, 32768, 33024)),
    ("red tint", (33024, 32768, 32768)),
    ("green tint", (32768, 33024, 32768)),
    ("dark neutral", (8192, 8192, 8192)),
    ("bright neutral", (57344, 57344, 57344)),
)


def _pixels_to_bytes(pixels: array) -> bytes:
    if pixels.typecode != "H":
        raise ValueError("pixel buffer must use unsigned 16-bit array type 'H'")
    if array("H").itemsize != 2:
        raise RuntimeError("platform unsigned short is not 16 bits")
    if sys.byteorder == "little":
        return pixels.tobytes()
    swapped = array("H", pixels)
    swapped.byteswap()
    return swapped.tobytes()


def _extract_samples(
    pixels: array, width: int, coords: Iterable[tuple[int, int]]
) -> list[dict[str, Any]]:
    samples: list[dict[str, Any]] = []
    for x, y in coords:
        offset = (y * width + x) * 3
        samples.append(
            {
                "x": x,
                "y": y,
                "rgb16": [pixels[offset], pixels[offset + 1], pixels[offset + 2]],
            }
        )
    return samples


def _solid_row(width: int, value: int) -> array:
    return array("H", [value]) * (width * 3)


def _patch_grid(
    patches: list[tuple[int, int, int]], columns: int, patch_size: int
) -> tuple[int, int, array]:
    rows = len(patches) // columns
    width = columns * patch_size
    height = rows * patch_size
    pixels = array("H")
    for row_index in range(rows):
        row = array("H")
        for column in range(columns):
            r, g, b = patches[row_index * columns + column]
            row.extend((r, g, b) * patch_size)
        pixels.extend(row * patch_size)
    return width, height, pixels


class _Tag(NamedTuple):
    tag: int
    type: int
    count: int
    data: bytes


def _tag_byte(tag: int, values: bytes) -> _Tag:
    return _Tag(tag, 1, len(values), bytes(values))


def _tag_ascii(tag: int, text: str) -> _Tag:
    data = text.encode("ascii") + b"\x00"
    return _Tag(tag, 2, len(data), data)


def _tag_shorts(tag: int, values: Iterable[int]) -> _Tag:
    vals = tuple(values)
    return _Tag(tag, 3, len(vals), struct.pack(f"<{len(vals)}H", *vals))


def _tag_short(tag: int, value: int) -> _Tag:
    return _tag_shorts(tag, (value,))


def _tag_longs(tag: int, values: Iterable[int]) -> _Tag:
    vals = tuple(values)
    return _Tag(tag, 4, len(vals), struct.pack(f"<{len(vals)}I", *vals))


def _tag_long(tag: int, value: int) -> _Tag:
    return _tag_longs(tag, (value,))


def _tag_rationals(tag: int, pairs: Iterable[tuple[int, int]]) -> _Tag:
    vals = tuple(pairs)
    data = b"".join(struct.pack("<II", num, den) for num, den in vals)
    return _Tag(tag, 5, len(vals), data)


def _tag_srationals(tag: int, pairs: Iterable[tuple[int, int]]) -> _Tag:
    vals = tuple(pairs)
    data = b"".join(struct.pack("<ii", num, den) for num, den in vals)
    return _Tag(tag, 10, len(vals), data)


def _build_tiff_container(tags: list[_Tag], pixel_data: bytes) -> bytes:
    """Build a little-endian TIFF with sorted IFD tags and one data stream.

    ``tags`` must include a LONG count-1 tag 273 (StripOffsets) placeholder;
    the builder replaces its value with the computed pixel-data offset.
    """
    sorted_tags = sorted(tags, key=lambda t: t.tag)
    if len({t.tag for t in sorted_tags}) != len(sorted_tags):
        raise ValueError("duplicate TIFF tag")
    for item in sorted_tags:
        expected = _TIFF_TYPE_SIZES[item.type] * item.count
        if expected != len(item.data):
            raise ValueError(f"tag {item.tag} data length mismatch")

    ifd_offset = 8
    ifd_byte_count = 2 + 12 * len(sorted_tags) + 4
    cursor = ifd_offset + ifd_byte_count
    extras = bytearray()
    extra_offsets: dict[int, int] = {}

    for item in sorted_tags:
        if len(item.data) <= 4:
            continue
        if cursor % 2:
            extras.append(0)
            cursor += 1
        extra_offsets[item.tag] = cursor
        extras.extend(item.data)
        cursor += len(item.data)

    while cursor % 4:
        extras.append(0)
        cursor += 1
    pixel_offset = cursor

    entries = bytearray()
    for item in sorted_tags:
        data = item.data
        if item.tag == 273:
            if item.type != 4 or item.count != 1:
                raise ValueError("StripOffsets tag must be LONG count 1")
            data = struct.pack("<I", pixel_offset)
        if len(data) <= 4:
            value_field = data.ljust(4, b"\x00")
        else:
            value_field = struct.pack("<I", extra_offsets[item.tag])
        entries.extend(struct.pack("<HHI", item.tag, item.type, item.count))
        entries.extend(value_field)

    header = b"II" + struct.pack("<HI", 42, ifd_offset)
    ifd = struct.pack("<H", len(sorted_tags)) + entries + struct.pack("<I", 0)
    return header + bytes(ifd) + bytes(extras) + pixel_data


def _build_tiff_bytes(width: int, height: int, pixel_data: bytes) -> bytes:
    byte_count = len(pixel_data)
    if width <= 0 or height <= 0 or byte_count != width * height * 6:
        raise ValueError("pixel data length does not match RGB16 dimensions")
    tags = [
        _tag_long(256, width),  # ImageWidth
        _tag_long(257, height),  # ImageLength
        _tag_shorts(258, (16, 16, 16)),  # BitsPerSample
        _tag_short(259, 1),  # Compression: none
        _tag_short(262, 2),  # PhotometricInterpretation: RGB
        _tag_long(273, 0),  # StripOffsets (replaced by builder)
        _tag_short(277, 3),  # SamplesPerPixel
        _tag_long(278, height),  # RowsPerStrip
        _tag_long(279, byte_count),  # StripByteCounts
        _tag_rationals(282, ((300, 1),)),  # XResolution
        _tag_rationals(283, ((300, 1),)),  # YResolution
        _tag_short(284, 1),  # PlanarConfiguration: chunky
        _tag_short(296, 2),  # ResolutionUnit: inch
        _tag_shorts(339, (1, 1, 1)),  # SampleFormat: unsigned integer
    ]
    return _build_tiff_container(tags, pixel_data)


def _build_dng_bytes(width: int, height: int, pixel_data: bytes) -> bytes:
    """Build a simple TIFF-based linear DNG.

    Camera Raw requires NewSubFileType=0 on the LinearRaw IFD; the other tags
    follow the DNG 1.4 LinearRaw recipe.
    """
    byte_count = len(pixel_data)
    if width <= 0 or height <= 0 or byte_count != width * height * 6:
        raise ValueError("pixel data length does not match RGB16 dimensions")
    tags = [
        _tag_long(254, 0),  # NewSubFileType: full-resolution raw image (required by ACR)
        _tag_long(256, width),  # ImageWidth
        _tag_long(257, height),  # ImageLength
        _tag_shorts(258, (16, 16, 16)),  # BitsPerSample
        _tag_short(259, 1),  # Compression: none
        _tag_short(262, 34892),  # PhotometricInterpretation: LinearRaw
        _tag_ascii(271, DNG_MAKE),  # Make
        _tag_ascii(272, DNG_MODEL),  # Model
        _tag_long(273, 0),  # StripOffsets (replaced by builder)
        _tag_short(277, 3),  # SamplesPerPixel
        _tag_long(278, height),  # RowsPerStrip
        _tag_long(279, byte_count),  # StripByteCounts
        _tag_rationals(282, ((300, 1),)),  # XResolution
        _tag_rationals(283, ((300, 1),)),  # YResolution
        _tag_short(284, 1),  # PlanarConfiguration: chunky
        _tag_short(296, 2),  # ResolutionUnit: inch
        _tag_ascii(305, DNG_SOFTWARE),  # Software
        _tag_shorts(339, (1, 1, 1)),  # SampleFormat: unsigned integer
        _tag_byte(50706, DNG_VERSION),  # DNGVersion
        _tag_byte(50707, DNG_BACKWARD_VERSION),  # DNGBackwardVersion
        _tag_ascii(50708, DNG_UNIQUE_CAMERA_MODEL),  # UniqueCameraModel
        _tag_shorts(50714, (0, 0, 0)),  # BlackLevel
        _tag_shorts(50717, (65535, 65535, 65535)),  # WhiteLevel
        _tag_srationals(50721, COLOR_MATRIX1_SRATIONAL),  # ColorMatrix1
        _tag_rationals(50728, ((1, 1), (1, 1), (1, 1))),  # AsShotNeutral
        _tag_short(50778, 21),  # CalibrationIlluminant1: D65
        _tag_longs(50829, (0, 0, height, width)),  # ActiveArea top/left/bottom/right
    ]
    return _build_tiff_container(tags, pixel_data)


def _build_colorchecker24() -> tuple[int, int, array, dict[str, Any]]:
    patch_size = 32
    columns = 6
    patch_rgb = [entry[2] for entry in _COLORCHECKER_PATCHES]
    width, height, pixels = _patch_grid(patch_rgb, columns, patch_size)
    patches = []
    for index, (name, srgb8, linear16) in enumerate(_COLORCHECKER_PATCHES):
        patches.append(
            {
                "index": index,
                "name": name,
                "srgb8": list(srgb8),
                "linear16": list(linear16),
            }
        )
    coords = []
    for index in (0, 5, 12, 18, 23):
        x0 = (index % columns) * patch_size
        y0 = (index // columns) * patch_size
        coords.append((x0 + patch_size // 2, y0 + patch_size // 2))
    known = {
        "patch_size_px": patch_size,
        "columns": columns,
        "rows": 4,
        "layout": "row-major 6x4 grid, 32x32 px patches",
        "patches": patches,
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_saturated_primaries() -> tuple[int, int, array, dict[str, Any]]:
    patch_size = 32
    columns = len(_PRIMARY_PATCHES)
    patch_rgb = [rgb for _, rgb in _PRIMARY_PATCHES]
    width, height, pixels = _patch_grid(patch_rgb, columns, patch_size)
    patches = [
        {"index": index, "name": name, "rgb16": list(rgb)}
        for index, (name, rgb) in enumerate(_PRIMARY_PATCHES)
    ]
    coords = [(index * patch_size + patch_size // 2, patch_size // 2) for index in range(columns)]
    known = {
        "patch_size_px": patch_size,
        "columns": columns,
        "rows": 1,
        "patches": patches,
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_near_neutrals() -> tuple[int, int, array, dict[str, Any]]:
    patch_size = 32
    columns = len(_NEAR_NEUTRAL_PATCHES)
    patch_rgb = [rgb for _, rgb in _NEAR_NEUTRAL_PATCHES]
    width, height, pixels = _patch_grid(patch_rgb, columns, patch_size)
    patches = [
        {"index": index, "name": name, "rgb16": list(rgb)}
        for index, (name, rgb) in enumerate(_NEAR_NEUTRAL_PATCHES)
    ]
    coords = [(index * patch_size + patch_size // 2, patch_size // 2) for index in range(columns)]
    known = {
        "patch_size_px": patch_size,
        "columns": columns,
        "rows": 1,
        "patches": patches,
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _make_neutral_ramp(
    width: int, height: int, value_fn: Callable[[int], int]
) -> tuple[int, int, array]:
    row = array("H")
    for x in range(width):
        value = value_fn(x)
        if not 0 <= value <= 65535:
            raise ValueError(f"ramp value out of range: {value}")
        row.append(value)
        row.append(value)
        row.append(value)
    pixels = array("H")
    for _ in range(height):
        pixels.extend(row)
    return width, height, pixels


def _build_neutral_ramp() -> tuple[int, int, array, dict[str, Any]]:
    width = 2048
    height = 16
    denom = width - 1

    def value_fn(x: int) -> int:
        return (x * 65535 + denom // 2) // denom

    width, height, pixels = _make_neutral_ramp(width, height, value_fn)
    coords = [(0, 0), (width // 4, 0), (width // 2, 0), (width - 1, 0), (width - 1, height - 1)]
    known = {
        "ramp_axis": "x",
        "formula": "round(x * 65535 / (width - 1))",
        "channels_equal": True,
        "start_value": 0,
        "end_value": 65535,
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_low_amplitude_ramp() -> tuple[int, int, array, dict[str, Any]]:
    width = 2048
    height = 16
    base = 32768
    half_span = 512
    denom = width - 1
    span = 2 * half_span

    def value_fn(x: int) -> int:
        return base - half_span + (span * x + denom // 2) // denom

    width, height, pixels = _make_neutral_ramp(width, height, value_fn)
    coords = [(0, 0), (width // 4, 0), (width // 2, 0), (width - 1, 0), (width - 1, height - 1)]
    known = {
        "ramp_axis": "x",
        "formula": "round((base - half_span) + 2 * half_span * x / (width - 1))",
        "channels_equal": True,
        "base": base,
        "half_span": half_span,
        "start_value": base - half_span,
        "end_value": base + half_span,
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_highlight_shoulder_ramp() -> tuple[int, int, array, dict[str, Any]]:
    width = 1024
    height = 16
    denom = width - 1
    denom_sq = denom * denom
    four_denom_sq = 4 * denom_sq

    def value_fn(x: int) -> int:
        remaining = denom - x
        numerator = four_denom_sq - remaining * remaining
        return (65535 * numerator + four_denom_sq // 2) // four_denom_sq

    width, height, pixels = _make_neutral_ramp(width, height, value_fn)
    coords = [(0, 0), (width // 4, 0), (width // 2, 0), (width - 1, 0), (width - 1, height - 1)]
    known = {
        "ramp_axis": "x",
        "formula": "round(65535 * (1 - 0.25 * (1 - x / (width - 1))^2))",
        "channels_equal": True,
        "start_value": value_fn(0),
        "end_value": value_fn(width - 1),
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_shadow_toe_ramp() -> tuple[int, int, array, dict[str, Any]]:
    width = 1024
    height = 16
    denom = width - 1
    denom_sq = denom * denom

    def value_fn(x: int) -> int:
        return (16384 * x * x + denom_sq // 2) // denom_sq

    width, height, pixels = _make_neutral_ramp(width, height, value_fn)
    coords = [(0, 0), (width // 4, 0), (width // 2, 0), (width - 1, 0), (width - 1, height - 1)]
    known = {
        "ramp_axis": "x",
        "formula": "round(16384 * (x / (width - 1))^2)",
        "channels_equal": True,
        "start_value": value_fn(0),
        "end_value": value_fn(width - 1),
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_hue_ramp() -> tuple[int, int, array, dict[str, Any]]:
    width = 2048
    height = 16
    stops = (
        (65535, 0, 0),
        (65535, 65535, 0),
        (0, 65535, 0),
        (0, 65535, 65535),
        (0, 0, 65535),
        (65535, 0, 65535),
        (65535, 0, 0),
    )
    den = width - 1
    row = array("H")
    for x in range(width):
        t = x * 6
        segment = min(5, t // den)
        remainder = t - segment * den
        a = stops[segment]
        b = stops[segment + 1]
        for channel in range(3):
            value = (a[channel] * (den - remainder) + b[channel] * remainder + den // 2) // den
            row.append(value)
    pixels = array("H")
    for _ in range(height):
        pixels.extend(row)
    coords = [
        (0, 0),
        (den // 6, 0),
        (den // 2, 0),
        (5 * den // 6, 0),
        (width - 1, 0),
        (width - 1, height - 1),
    ]
    known = {
        "ramp_axis": "x",
        "formula": "piecewise linear interpolation across six segments: red, yellow, green, cyan, blue, magenta, red",
        "stops_rgb16": [list(stop) for stop in stops],
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


_MASK64 = (1 << 64) - 1
_SM_SPLITMIX_MULT1 = 0xBF58476D1CE4E5B9
_SM_SPLITMIX_MULT2 = 0x94D049BB133111EB
_SM_SPLITMIX_INC = 0x9E3779B97F4A7C15


def _splitmix64_next(state: int) -> tuple[int, int]:
    state = (state + _SM_SPLITMIX_INC) & _MASK64
    z = state
    z = ((z ^ (z >> 30)) * _SM_SPLITMIX_MULT1) & _MASK64
    z = ((z ^ (z >> 27)) * _SM_SPLITMIX_MULT2) & _MASK64
    z ^= z >> 31
    return state, z


def _build_noise_field() -> tuple[int, int, array, dict[str, Any]]:
    width = 128
    height = 128
    center = 32768
    state = NOISE_SEED & _MASK64
    pixels = array("H")
    append = pixels.append
    for _ in range(width * height):
        for _channel in range(3):
            state, z = _splitmix64_next(state)
            append(center + ((z & 0x1FFF) - 4096))
    first = _extract_samples(pixels, width, [(0, 0), (1, 0), (2, 0), (3, 0)])
    known = {
        "prng": "splitmix64",
        "channel_order": "RGB",
        "center": center,
        "noise_range": [-4096, 4095],
        "value_formula": "32768 + ((z & 0x1FFF) - 4096), low 13 bits of each SplitMix64 output",
        "first_pixels": first,
        "samples": _extract_samples(pixels, width, [(0, 0), (1, 0), (0, 1), (width - 1, height - 1)]),
    }
    return width, height, pixels, known


def _build_fine_lines() -> tuple[int, int, array, dict[str, Any]]:
    width = 256
    height = 128
    periods = (2, 4, 8, 16)
    band_height = 16
    on_row = _solid_row(width, 65535)
    off_row = _solid_row(width, 0)
    pixels = array("H")
    bands = []
    for band in range(len(periods) * 2):
        period = periods[band // 2]
        half = period // 2
        orientation = "vertical" if band % 2 == 0 else "horizontal"
        y0 = band * band_height
        bands.append(
            {
                "band": band,
                "orientation": orientation,
                "period_px": period,
                "row_range": [y0, y0 + band_height],
            }
        )
        if orientation == "vertical":
            row = array("H")
            for x in range(width):
                value = 65535 if ((x // half) % 2 == 0) else 0
                row.extend((value, value, value))
            for _ in range(band_height):
                pixels.extend(row)
        else:
            for local_y in range(band_height):
                pixels.extend(on_row if ((local_y // half) % 2 == 0) else off_row)
    coords = []
    for band in range(len(periods) * 2):
        period = periods[band // 2]
        half = period // 2
        y0 = band * band_height
        if band % 2 == 0:
            coords.append((0, y0))
            coords.append((half, y0))
        else:
            coords.append((0, y0))
            coords.append((0, y0 + half))
    known = {
        "on_rgb16": [65535, 65535, 65535],
        "off_rgb16": [0, 0, 0],
        "band_height_px": band_height,
        "bands": bands,
        "formula": (
            "vertical: on when (x // (period/2)) % 2 == 0; "
            "horizontal: on when (local_y // (period/2)) % 2 == 0"
        ),
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_checkerboard() -> tuple[int, int, array, dict[str, Any]]:
    width = 128
    height = 128
    quadrant = 64
    cells = (1, 2, 4, 8)
    pixels = array("H")
    for y in range(height):
        qy = 0 if y < quadrant else 1
        ly = y % quadrant
        row = array("H")
        for x in range(width):
            qx = 0 if x < quadrant else 1
            lx = x % quadrant
            cell = cells[qy * 2 + qx]
            value = 65535 if ((lx // cell + ly // cell) % 2 == 0) else 0
            row.append(value)
            row.append(value)
            row.append(value)
        pixels.extend(row)
    quadrants = []
    names = ("top_left", "top_right", "bottom_left", "bottom_right")
    for index, name in enumerate(names):
        qx = index % 2
        qy = index // 2
        quadrants.append(
            {
                "name": name,
                "x_range": [qx * quadrant, (qx + 1) * quadrant],
                "y_range": [qy * quadrant, (qy + 1) * quadrant],
                "cell_px": cells[index],
            }
        )
    coords = [
        (0, 0),
        (1, 0),
        (0, 1),
        (32, 32),
        (64, 0),
        (66, 0),
        (64, 2),
        (64, 64),
        (68, 64),
        (127, 127),
    ]
    known = {
        "on_rgb16": [65535, 65535, 65535],
        "off_rgb16": [0, 0, 0],
        "quadrants": quadrants,
        "formula": "white when ((local_x // cell_px + local_y // cell_px) % 2 == 0)",
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_slanted_edge() -> tuple[int, int, array, dict[str, Any]]:
    width = 160
    height = 128
    pivot_x = 80
    pivot_y = 64
    slope_den = 32
    black_row = _solid_row(width, 0)
    white_row = _solid_row(width, 65535)
    pixels = array("H")
    for y in range(height):
        rhs = y - pivot_y
        rise = -((-rhs) // slope_den)  # ceil(rhs / slope_den)
        x_white = max(0, min(width, pivot_x + rise))
        row = array("H")
        row.extend(black_row[: x_white * 3])
        row.extend(white_row[: (width - x_white) * 3])
        pixels.extend(row)
    coords = [
        (0, 0),
        (77, 0),
        (78, 0),
        (79, 64),
        (80, 64),
        (81, 64),
        (80, 127),
        (81, 127),
        (82, 127),
        (159, 127),
    ]
    known = {
        "black_rgb16": [0, 0, 0],
        "white_rgb16": [65535, 65535, 65535],
        "pivot_px": [pivot_x, pivot_y],
        "slope": "dx/dy = 1/32",
        "formula": "white when 32 * (x - 80) >= (y - 64)",
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_slanted_edge_tone() -> tuple[int, int, array, dict[str, Any]]:
    width = 160
    height = 128
    pivot_x = 80
    pivot_y = 64
    slope_den = 32
    low = 8192
    high = 49152
    low_row = _solid_row(width, low)
    high_row = _solid_row(width, high)
    pixels = array("H")
    for y in range(height):
        rhs = y - pivot_y
        rise = -((-rhs) // slope_den)
        x_high = max(0, min(width, pivot_x + rise))
        row = array("H")
        row.extend(low_row[: x_high * 3])
        row.extend(high_row[: (width - x_high) * 3])
        pixels.extend(row)
    coords = [
        (0, 0),
        (77, 0),
        (78, 0),
        (79, 64),
        (80, 64),
        (81, 64),
        (80, 127),
        (81, 127),
        (82, 127),
        (159, 127),
    ]
    known = {
        "low_rgb16": [low, low, low],
        "high_rgb16": [high, high, high],
        "pivot_px": [pivot_x, pivot_y],
        "slope": "dx/dy = 1/32",
        "formula": "high when 32 * (x - 80) >= (y - 64)",
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_siemens_star() -> tuple[int, int, array, dict[str, Any]]:
    width = 192
    height = 192
    center_x = 96.0
    center_y = 96.0
    spokes = 32
    angle_scale = spokes / (2.0 * math.pi)
    pixels = array("H")
    for y in range(height):
        dy = y + 0.5 - center_y
        row = array("H")
        for x in range(width):
            dx = x + 0.5 - center_x
            angle = math.atan2(dy, dx)
            sector = int(math.floor((angle + math.pi) * angle_scale)) % spokes
            value = 65535 if (sector % 2 == 0) else 0
            row.append(value)
            row.append(value)
            row.append(value)
        pixels.extend(row)
    coords = [
        (0, 0),
        (191, 0),
        (0, 96),
        (191, 96),
        (96, 0),
        (96, 191),
        (95, 95),
        (96, 96),
        (100, 96),
        (96, 100),
    ]
    known = {
        "black_rgb16": [0, 0, 0],
        "white_rgb16": [65535, 65535, 65535],
        "center_px": [center_x, center_y],
        "spokes": spokes,
        "coordinate_convention": "star center at (96.0, 96.0); pixel sample points at (x+0.5, y+0.5)",
        "formula": (
            "sector = floor(((atan2(y+0.5-96, x+0.5-96) + pi) / (2*pi)) * 32) % 32; "
            "white when sector % 2 == 0"
        ),
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


def _build_geometry_grid() -> tuple[int, int, array, dict[str, Any]]:
    width = 256
    height = 192
    spacing = 16
    background = (0, 0, 0)
    grid_color = (32768, 32768, 32768)
    border_color = (65535, 65535, 65535)
    crosshair_color = (65535, 0, 65535)
    marker_half = 4
    marker_defs = (
        ("top_left", (16, 16), (65535, 0, 0)),
        ("top_right", (240, 16), (0, 65535, 0)),
        ("bottom_right", (240, 176), (0, 0, 65535)),
        ("bottom_left", (16, 176), (65535, 65535, 0)),
    )
    markers = []
    marker_shapes = []
    for name, (cx, cy), rgb in marker_defs:
        bbox = [
            cx - marker_half,
            cy - marker_half,
            cx + marker_half,
            cy + marker_half,
        ]
        markers.append(
            {
                "name": name,
                "center_px": [cx, cy],
                "bbox_inclusive": bbox,
                "rgb16": list(rgb),
            }
        )
        marker_shapes.append((*bbox, rgb))
    crosshair_cx = 128
    crosshair_cy = 96
    crosshair_half = 12
    pixels = array("H")
    for y in range(height):
        row = array("H")
        for x in range(width):
            if x == 0 or x == width - 1 or y == 0 or y == height - 1:
                rgb = border_color
            else:
                rgb = background
                for x0, y0, x1, y1, marker_rgb in marker_shapes:
                    if x0 <= x <= x1 and y0 <= y <= y1:
                        rgb = marker_rgb
                        break
                else:
                    if (
                        y == crosshair_cy
                        and crosshair_cx - crosshair_half <= x <= crosshair_cx + crosshair_half
                    ) or (
                        x == crosshair_cx
                        and crosshair_cy - crosshair_half <= y <= crosshair_cy + crosshair_half
                    ):
                        rgb = crosshair_color
                    elif x % spacing == 0 or y % spacing == 0:
                        rgb = grid_color
            row.extend(rgb)
        pixels.extend(row)
    crosshair_bbox = [
        crosshair_cx - crosshair_half,
        crosshair_cy - crosshair_half,
        crosshair_cx + crosshair_half,
        crosshair_cy + crosshair_half,
    ]
    coords = [
        (0, 0),
        (1, 1),
        (16, 1),
        (48, 96),
        (16, 16),
        (240, 16),
        (240, 176),
        (16, 176),
        (128, 96),
        (116, 96),
        (140, 96),
        (128, 84),
        (128, 108),
        (128, 109),
        (255, 191),
        (254, 190),
    ]
    known = {
        "grid_spacing_px": spacing,
        "grid_origin_px": [0, 0],
        "background_rgb16": list(background),
        "grid_rgb16": list(grid_color),
        "border_rgb16": list(border_color),
        "border_width_px": 1,
        "markers": markers,
        "center_crosshair": {
            "center_px": [crosshair_cx, crosshair_cy],
            "half_length_px": crosshair_half,
            "bbox_inclusive": crosshair_bbox,
            "rgb16": list(crosshair_color),
        },
        "draw_order": ["background", "grid", "border", "markers", "center_crosshair"],
        "samples": _extract_samples(pixels, width, coords),
    }
    return width, height, pixels, known


class _ProbeSpec(NamedTuple):
    probe_id: str
    description: str
    seed: int
    builder: Callable[[], tuple[int, int, array, dict[str, Any]]]


_PROBE_SPECS: tuple[_ProbeSpec, ...] = (
    _ProbeSpec(
        "colorchecker24",
        "ColorChecker-like 24-patch linear sRGB chart, 6x4 patches of 32x32 px.",
        0,
        _build_colorchecker24,
    ),
    _ProbeSpec(
        "saturated_primaries",
        "Six saturated RGB primary and secondary color patches, 32 px each.",
        0,
        _build_saturated_primaries,
    ),
    _ProbeSpec(
        "near_neutrals",
        "Eight near-neutral gray and subtle-tint patches around mid gray, dark, and bright levels.",
        0,
        _build_near_neutrals,
    ),
    _ProbeSpec(
        "neutral_ramp",
        "Smooth horizontal neutral 16-bit ramp from 0 to 65535 for PV6 banding tests.",
        0,
        _build_neutral_ramp,
    ),
    _ProbeSpec(
        "low_amplitude_ramp",
        "Smooth low-amplitude horizontal neutral ramp 32256..33280 around mid gray for PV6 banding tests.",
        0,
        _build_low_amplitude_ramp,
    ),
    _ProbeSpec(
        "hue_ramp",
        "Smooth horizontal saturated hue ramp through six RGB primaries and secondaries for PV6 banding tests.",
        0,
        _build_hue_ramp,
    ),
    _ProbeSpec(
        "highlight_shoulder_ramp",
        "Horizontal highlight ramp with a decreasing-slope shoulder from 49151 to 65535.",
        0,
        _build_highlight_shoulder_ramp,
    ),
    _ProbeSpec(
        "shadow_toe_ramp",
        "Horizontal shadow ramp with a toe curve from 0 to 16384.",
        0,
        _build_shadow_toe_ramp,
    ),
    _ProbeSpec(
        "noise_field",
        "Deterministic SplitMix64 RGB noise field centered at mid gray with signed 13-bit deviations.",
        NOISE_SEED,
        _build_noise_field,
    ),
    _ProbeSpec(
        "fine_lines",
        "Fine vertical and horizontal line bands at 2, 4, 8, and 16 px periods.",
        0,
        _build_fine_lines,
    ),
    _ProbeSpec(
        "checkerboard",
        "Fine checkerboard quadrants with 1, 2, 4, and 8 px cells.",
        0,
        _build_checkerboard,
    ),
    _ProbeSpec(
        "slanted_edge",
        "High-contrast slanted edge with slope dx/dy = 1/32 through (80, 64).",
        0,
        _build_slanted_edge,
    ),
    _ProbeSpec(
        "slanted_edge_tone",
        "Mid-contrast slanted edge with 8192 and 49152 levels for sharpening and clarity tests.",
        0,
        _build_slanted_edge_tone,
    ),
    _ProbeSpec(
        "siemens_star",
        "32-spoke Siemens star centered at (96.0, 96.0) for resolution and aliasing checks.",
        0,
        _build_siemens_star,
    ),
    _ProbeSpec(
        "geometry_grid",
        "Geometry, crop, and perspective target grid with 16 px spacing, border, corner markers, and crosshair.",
        0,
        _build_geometry_grid,
    ),
)

PROBE_IDS: tuple[str, ...] = tuple(spec.probe_id for spec in _PROBE_SPECS)
_SPEC_BY_ID: dict[str, _ProbeSpec] = {spec.probe_id: spec for spec in _PROBE_SPECS}


def _file_record(filename: str, data: bytes) -> dict[str, Any]:
    return {
        "filename": filename,
        "sha256": hashlib.sha256(data).hexdigest(),
        "byte_length": len(data),
    }


def generate_probe_set(
    out_dir: Path, *, probes: Iterable[str] | None = None
) -> dict[str, Any]:
    """Generate synthetic TIFF/DNG probe pairs and return their catalog.

    ``out_dir`` is the only directory read or written. Selected probes are
    built in memory first. Existing target files are accepted only when their
    bytes are identical to the generated output; a differing target raises
    ``FileExistsError`` before anything is written. Missing files are written
    atomically via a temporary file in ``out_dir`` followed by ``os.replace``.
    ``probes`` limits generation to the requested probe IDs; unknown IDs raise
    ``ValueError``. With ``probes=None`` the full probe set is generated.
    """
    out_path = Path(out_dir)
    if probes is None:
        selected_ids = list(PROBE_IDS)
    else:
        requested = list(probes)
        unknown = sorted({probe_id for probe_id in requested if probe_id not in _SPEC_BY_ID})
        if unknown:
            raise ValueError(f"unknown probe id(s): {', '.join(unknown)}")
        wanted = set(requested)
        selected_ids = [probe_id for probe_id in PROBE_IDS if probe_id in wanted]

    built: list[tuple[dict[str, Any], dict[str, bytes]]] = []
    for probe_id in selected_ids:
        spec = _SPEC_BY_ID[probe_id]
        width, height, pixels, known_values = spec.builder()
        if len(pixels) != width * height * 3:
            raise ValueError(f"probe {probe_id} pixel count mismatch")
        pixel_data = _pixels_to_bytes(pixels)
        tiff_name = f"{probe_id}.tiff"
        dng_name = f"{probe_id}.dng"
        tiff_data = _build_tiff_bytes(width, height, pixel_data)
        dng_data = _build_dng_bytes(width, height, pixel_data)
        entry = {
            "probe_id": probe_id,
            "description": spec.description,
            "width": width,
            "height": height,
            "bit_depth": BIT_DEPTH,
            "color_space": COLOR_SPACE,
            "seed": spec.seed,
            "known_values": known_values,
            "files": {
                "tiff": _file_record(tiff_name, tiff_data),
                "dng": _file_record(dng_name, dng_data),
            },
        }
        built.append((entry, {tiff_name: tiff_data, dng_name: dng_data}))

    out_path.mkdir(parents=True, exist_ok=True)

    for _entry, files in built:
        for filename, data in files.items():
            target = out_path / filename
            if target.exists() or target.is_symlink():
                if not target.is_file():
                    raise FileExistsError(f"target path is not a regular file: {target}")
                if target.read_bytes() != data:
                    raise FileExistsError(
                        f"refusing to overwrite existing file with different content: {target}"
                    )

    for _entry, files in built:
        for filename, data in files.items():
            target = out_path / filename
            if target.exists():
                continue
            tmp_path = out_path / f".{filename}.tmp"
            try:
                with open(tmp_path, "wb") as handle:
                    handle.write(data)
                os.replace(tmp_path, target)
            except BaseException:
                try:
                    tmp_path.unlink()
                except FileNotFoundError:
                    pass
                raise

    catalog_probes = {entry["probe_id"]: entry for entry, _ in built}
    return {
        "schema_version": SCHEMA_VERSION,
        "generator": dict(GENERATOR_INFO),
        "probes": catalog_probes,
    }
