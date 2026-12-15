"""Unit tests for the deterministic Phase 0 synthetic probe generator."""

from __future__ import annotations

import hashlib
import json
import math
import struct
import sys
import tempfile
import unittest
from array import array
from pathlib import Path
from typing import Any, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import probes  # noqa: E402

TYPE_SIZES = {1: 1, 2: 1, 3: 2, 4: 4, 5: 8, 10: 8}

EXPECTED_PROBE_IDS = {
    "colorchecker24",
    "saturated_primaries",
    "near_neutrals",
    "neutral_ramp",
    "low_amplitude_ramp",
    "hue_ramp",
    "highlight_shoulder_ramp",
    "shadow_toe_ramp",
    "noise_field",
    "fine_lines",
    "checkerboard",
    "slanted_edge",
    "slanted_edge_tone",
    "siemens_star",
    "geometry_grid",
}

TIFF_TAG_TYPES = {
    256: 4,
    257: 4,
    258: 3,
    259: 3,
    262: 3,
    273: 4,
    277: 3,
    278: 4,
    279: 4,
    282: 5,
    283: 5,
    284: 3,
    296: 3,
    339: 3,
}

DNG_TAG_TYPES = {
    254: 4,
    256: 4,
    257: 4,
    258: 3,
    259: 3,
    262: 3,
    271: 2,
    272: 2,
    273: 4,
    277: 3,
    278: 4,
    279: 4,
    282: 5,
    283: 5,
    284: 3,
    296: 3,
    305: 2,
    339: 3,
    50706: 1,
    50707: 1,
    50708: 2,
    50714: 3,
    50717: 3,
    50721: 10,
    50728: 5,
    50778: 3,
    50829: 4,
}

EXPECTED_COLOR_MATRIX = (
    (32_404_548, 10_000_000),
    (-15_371_389, 10_000_000),
    (-4_985_315, 10_000_000),
    (-9_692_664, 10_000_000),
    (18_760_109, 10_000_000),
    (415_561, 10_000_000),
    (556_434, 10_000_000),
    (-2_040_259, 10_000_000),
    (10_572_252, 10_000_000),
)


class TiffInfo(NamedTuple):
    data: bytes
    entries: dict[int, dict[str, Any]]
    ifd_offset: int
    ifd_end: int
    next_ifd: int
    out_of_line_ranges: list[tuple[int, int]]


def _decode_value(typ: int, count: int, raw: bytes) -> Any:
    if typ == 1:
        return tuple(raw)
    if typ == 2:
        if not raw.endswith(b"\x00"):
            raise AssertionError("ASCII tag is missing its NUL terminator")
        return raw[:-1].decode("ascii")
    if typ == 3:
        return struct.unpack(f"<{count}H", raw)
    if typ == 4:
        return struct.unpack(f"<{count}I", raw)
    if typ == 5:
        values = struct.unpack(f"<{2 * count}I", raw)
        return tuple((values[2 * i], values[2 * i + 1]) for i in range(count))
    if typ == 10:
        values = struct.unpack(f"<{2 * count}i", raw)
        return tuple((values[2 * i], values[2 * i + 1]) for i in range(count))
    raise AssertionError(f"unsupported TIFF type {typ}")


def _parse_tiff(data: bytes) -> TiffInfo:
    if len(data) < 8:
        raise AssertionError("file too short for TIFF header")
    if data[:2] != b"II":
        raise AssertionError("expected little-endian TIFF byte order")
    magic, ifd_offset = struct.unpack_from("<HI", data, 2)
    if magic != 42:
        raise AssertionError(f"bad TIFF magic {magic}")
    if ifd_offset != 8:
        raise AssertionError(f"unexpected first IFD offset {ifd_offset}")
    count = struct.unpack_from("<H", data, ifd_offset)[0]
    ifd_end = ifd_offset + 2 + count * 12 + 4
    if ifd_end > len(data):
        raise AssertionError("IFD extends beyond end of file")

    entries: dict[int, dict[str, Any]] = {}
    ranges: list[tuple[int, int]] = []
    previous_tag: int | None = None
    for index in range(count):
        entry_offset = ifd_offset + 2 + index * 12
        tag, typ, entry_count = struct.unpack_from("<HHI", data, entry_offset)
        if previous_tag is not None and tag <= previous_tag:
            raise AssertionError(f"IFD tags are not strictly sorted at tag {tag}")
        previous_tag = tag
        if tag in entries:
            raise AssertionError(f"duplicate IFD tag {tag}")
        if typ not in TYPE_SIZES:
            raise AssertionError(f"unsupported TIFF type {typ} for tag {tag}")
        total = TYPE_SIZES[typ] * entry_count
        value_field = data[entry_offset + 8 : entry_offset + 12]
        value_offset: int | None = None
        if total <= 4:
            raw = value_field[:total]
        else:
            value_offset = struct.unpack_from("<I", value_field, 0)[0]
            if value_offset % 2 != 0:
                raise AssertionError(f"tag {tag} value offset {value_offset} is not word aligned")
            if value_offset < ifd_end:
                raise AssertionError(f"tag {tag} value offset overlaps IFD")
            if value_offset + total > len(data):
                raise AssertionError(f"tag {tag} value extends beyond end of file")
            raw = data[value_offset : value_offset + total]
            ranges.append((value_offset, value_offset + total))
        if len(raw) != total:
            raise AssertionError(f"tag {tag} value length mismatch")
        value = _decode_value(typ, entry_count, raw)
        entries[tag] = {
            "type": typ,
            "count": entry_count,
            "value": value,
            "offset": value_offset,
            "byte_length": total,
        }

    next_ifd = struct.unpack_from("<I", data, ifd_offset + 2 + count * 12)[0]
    ordered = sorted(ranges)
    for (start_a, end_a), (start_b, end_b) in zip(ordered, ordered[1:]):
        if start_b < end_a:
            raise AssertionError("out-of-line TIFF values overlap")
    return TiffInfo(
        data=data,
        entries=entries,
        ifd_offset=ifd_offset,
        ifd_end=ifd_end,
        next_ifd=next_ifd,
        out_of_line_ranges=ranges,
    )


def _u16_pixels(blob: bytes) -> array:
    pixels = array("H")
    if pixels.itemsize != 2:
        raise AssertionError("unexpected array('H') item size")
    pixels.frombytes(blob)
    if sys.byteorder != "little":
        pixels.byteswap()
    return pixels


def _strip_pixels(info: TiffInfo) -> array:
    strip_offsets = info.entries[273]["value"]
    strip_counts = info.entries[279]["value"]
    if len(strip_offsets) != 1 or len(strip_counts) != 1:
        raise AssertionError("expected one strip")
    start = strip_offsets[0]
    length = strip_counts[0]
    return _u16_pixels(info.data[start : start + length])


def _pixel(pixels: array, width: int, x: int, y: int) -> list[int]:
    offset = (y * width + x) * 3
    return [pixels[offset], pixels[offset + 1], pixels[offset + 2]]


class ProbeGeneratorTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls._tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls._tmp.cleanup)
        cls.out_dir = Path(cls._tmp.name)
        cls.catalog = probes.generate_probe_set(cls.out_dir)
        cls._cache: dict[tuple[str, str], tuple[bytes, TiffInfo]] = {}

    def _load(self, probe_id: str, kind: str) -> tuple[bytes, TiffInfo]:
        key = (probe_id, kind)
        if key not in self._cache:
            entry = self.catalog["probes"][probe_id]
            record = entry["files"][kind]
            path = self.out_dir / record["filename"]
            data = path.read_bytes()
            self._cache[key] = (data, _parse_tiff(data))
        return self._cache[key]

    def _pixels(self, probe_id: str, kind: str = "tiff") -> array:
        _data, info = self._load(probe_id, kind)
        return _strip_pixels(info)

    def test_catalog_shape_coverage_and_file_records(self) -> None:
        catalog = self.catalog
        self.assertEqual(set(catalog), {"schema_version", "generator", "probes"})
        self.assertEqual(catalog["schema_version"], 1)
        generator = catalog["generator"]
        self.assertEqual(
            generator,
            {
                "name": "c-41-phase0-synthetic-probes",
                "version": "0.1.0",
                "implementation": "python-stdlib",
                "byte_order": "little",
                "bit_depth": 16,
                "deterministic": True,
            },
        )
        for key in generator:
            self.assertNotIn("time", key.lower())
            self.assertNotIn("date", key.lower())

        catalog_probes = catalog["probes"]
        self.assertEqual(set(catalog_probes), EXPECTED_PROBE_IDS)
        self.assertEqual(len(catalog_probes), 15)
        self.assertEqual(list(catalog_probes), list(probes.PROBE_IDS))

        expected_files = set()
        for probe_id, entry in catalog_probes.items():
            expected_files.add(f"{probe_id}.tiff")
            expected_files.add(f"{probe_id}.dng")
            self.assertEqual(entry["probe_id"], probe_id)
            self.assertIsInstance(entry["description"], str)
            self.assertTrue(entry["description"])
            self.assertIsInstance(entry["width"], int)
            self.assertGreater(entry["width"], 0)
            self.assertIsInstance(entry["height"], int)
            self.assertGreater(entry["height"], 0)
            self.assertEqual(entry["bit_depth"], 16)
            self.assertEqual(entry["color_space"], "linear-srgb-d65")
            self.assertIsInstance(entry["seed"], int)
            self.assertIsInstance(entry["known_values"], dict)
            self.assertIsInstance(entry["known_values"]["samples"], list)
            self.assertTrue(entry["known_values"]["samples"])

            self.assertEqual(set(entry["files"]), {"tiff", "dng"})
            for kind in ("tiff", "dng"):
                record = entry["files"][kind]
                self.assertEqual(set(record), {"filename", "sha256", "byte_length"})
                self.assertEqual(record["filename"], f"{probe_id}.{kind}")
                self.assertRegex(record["sha256"], r"^[0-9a-f]{64}$")
                path = self.out_dir / record["filename"]
                self.assertTrue(path.is_file())
                data = path.read_bytes()
                self.assertEqual(len(data), record["byte_length"])
                self.assertEqual(hashlib.sha256(data).hexdigest(), record["sha256"])

        self.assertEqual({path.name for path in self.out_dir.iterdir()}, expected_files)
        serialized = json.dumps(catalog, sort_keys=True, separators=(",", ":"))
        self.assertEqual(
            serialized, json.dumps(json.loads(serialized), sort_keys=True, separators=(",", ":"))
        )

    def test_tiff_and_dng_container_structure_offsets_and_pixels(self) -> None:
        expected_common_tags = {
            256,
            257,
            258,
            259,
            262,
            273,
            277,
            278,
            279,
            282,
            283,
            284,
            296,
            339,
        }
        for probe_id, entry in self.catalog["probes"].items():
            width = entry["width"]
            height = entry["height"]
            tiff_data, tiff = self._load(probe_id, "tiff")
            dng_data, dng = self._load(probe_id, "dng")

            for label, data, info, expected_tags, expected_types in (
                ("tiff", tiff_data, tiff, expected_common_tags, TIFF_TAG_TYPES),
                ("dng", dng_data, dng, set(DNG_TAG_TYPES), DNG_TAG_TYPES),
            ):
                with self.subTest(probe=probe_id, kind=label):
                    self.assertEqual(info.ifd_offset, 8)
                    self.assertEqual(info.next_ifd, 0)
                    self.assertEqual(set(info.entries), expected_tags)
                    for tag, expected_type in expected_types.items():
                        self.assertEqual(info.entries[tag]["type"], expected_type)
                    entries = info.entries
                    self.assertEqual(entries[256]["value"], (width,))
                    self.assertEqual(entries[257]["value"], (height,))
                    self.assertEqual(entries[258]["value"], (16, 16, 16))
                    self.assertEqual(entries[258]["count"], 3)
                    self.assertEqual(entries[259]["value"], (1,))
                    self.assertEqual(entries[277]["value"], (3,))
                    self.assertEqual(entries[278]["value"], (height,))
                    self.assertEqual(entries[282]["value"], ((300, 1),))
                    self.assertEqual(entries[283]["value"], ((300, 1),))
                    self.assertEqual(entries[284]["value"], (1,))
                    self.assertEqual(entries[296]["value"], (2,))
                    self.assertEqual(entries[339]["value"], (1, 1, 1))
                    self.assertEqual(entries[339]["count"], 3)

                    strip_offsets = entries[273]["value"]
                    strip_counts = entries[279]["value"]
                    self.assertEqual(len(strip_offsets), 1)
                    self.assertEqual(len(strip_counts), 1)
                    strip_offset = strip_offsets[0]
                    strip_count = strip_counts[0]
                    self.assertEqual(strip_count, width * height * 6)
                    self.assertGreaterEqual(strip_offset, info.ifd_end)
                    self.assertEqual(strip_offset % 4, 0)
                    self.assertEqual(strip_offset + strip_count, len(data))
                    for range_start, range_end in info.out_of_line_ranges:
                        self.assertLessEqual(range_end, strip_offset)
                    for tag, record in entries.items():
                        if record["offset"] is not None:
                            self.assertGreaterEqual(record["offset"], info.ifd_end)
                            self.assertEqual(record["offset"] % 2, 0)
                            self.assertLessEqual(record["offset"] + record["byte_length"], len(data))

            self.assertEqual(tiff.entries[262]["value"], (2,))
            self.assertEqual(dng.entries[262]["value"], (34892,))
            self.assertEqual(_strip_pixels(tiff), _strip_pixels(dng))

    def test_dng_fixed_metadata_and_required_tags(self) -> None:
        for probe_id, entry in self.catalog["probes"].items():
            _data, dng = self._load(probe_id, "dng")
            entries = dng.entries
            with self.subTest(probe=probe_id):
                self.assertEqual(entries[254]["value"], (0,))
                self.assertEqual(entries[254]["type"], 4)
                self.assertEqual(entries[254]["count"], 1)
                self.assertEqual(entries[271]["value"], "C-41")
                self.assertEqual(entries[272]["value"], "C-41 Synthetic Probe")
                self.assertEqual(entries[305]["value"], "c-41-phase0-synthetic-probes 0.1.0")
                self.assertEqual(entries[50708]["value"], "C-41 Synthetic Probe Camera")
                self.assertEqual(entries[50706]["count"], 4)
                self.assertEqual(entries[50706]["value"], (1, 4, 0, 0))
                self.assertEqual(entries[50707]["count"], 4)
                self.assertEqual(entries[50707]["value"], (1, 1, 0, 0))
                self.assertEqual(entries[50714]["value"], (0, 0, 0))
                self.assertEqual(entries[50714]["count"], 3)
                self.assertEqual(entries[50717]["value"], (65535, 65535, 65535))
                self.assertEqual(entries[50717]["count"], 3)
                self.assertEqual(entries[50728]["value"], ((1, 1), (1, 1), (1, 1)))
                self.assertEqual(entries[50728]["count"], 3)
                self.assertEqual(entries[50721]["value"], EXPECTED_COLOR_MATRIX)
                self.assertEqual(entries[50721]["count"], 9)
                self.assertEqual(entries[50778]["value"], (21,))
                self.assertEqual(
                    entries[50829]["value"],
                    (0, 0, entry["height"], entry["width"]),
                )
                self.assertNotIn(306, entries)

    def test_known_samples_match_tiff_and_dng(self) -> None:
        for probe_id, entry in self.catalog["probes"].items():
            width = entry["width"]
            tiff_pixels = self._pixels(probe_id, "tiff")
            dng_pixels = self._pixels(probe_id, "dng")
            self.assertEqual(tiff_pixels, dng_pixels)
            self.assertEqual(len(tiff_pixels), width * entry["height"] * 3)
            samples = list(entry["known_values"]["samples"])
            if probe_id == "noise_field":
                samples.extend(entry["known_values"]["first_pixels"])
            for sample in samples:
                with self.subTest(probe=probe_id, x=sample["x"], y=sample["y"]):
                    self.assertEqual(
                        _pixel(tiff_pixels, width, sample["x"], sample["y"]),
                        sample["rgb16"],
                    )

    def test_color_patch_tables_and_pixel_values(self) -> None:
        color_entry = self.catalog["probes"]["colorchecker24"]
        color_known = color_entry["known_values"]
        color_pixels = self._pixels("colorchecker24")
        width = color_entry["width"]
        patch_size = color_known["patch_size_px"]
        columns = color_known["columns"]
        self.assertEqual(patch_size, 32)
        self.assertEqual(columns, 6)
        self.assertEqual(len(color_known["patches"]), 24)
        self.assertEqual(color_entry["width"], 6 * 32)
        self.assertEqual(color_entry["height"], 4 * 32)

        expected_linear = {
            0: (11235, 5530, 3788),
            12: (2592, 3058, 19987),
            15: (52369, 37429, 898),
            18: (58737, 58737, 58190),
            23: (2250, 2250, 2250),
        }
        for index, expected in expected_linear.items():
            self.assertEqual(tuple(color_known["patches"][index]["linear16"]), expected)

        for patch in color_known["patches"]:
            index = patch["index"]
            x0 = (index % columns) * patch_size
            y0 = (index // columns) * patch_size
            rgb = patch["linear16"]
            self.assertEqual(len(rgb), 3)
            for dx, dy in ((0, 0), (patch_size // 2, patch_size // 2), (patch_size - 1, patch_size - 1)):
                self.assertEqual(_pixel(color_pixels, width, x0 + dx, y0 + dy), rgb)

        primaries_entry = self.catalog["probes"]["saturated_primaries"]
        primaries_known = primaries_entry["known_values"]
        primaries_pixels = self._pixels("saturated_primaries")
        expected_primaries = [
            ("red", (65535, 0, 0)),
            ("green", (0, 65535, 0)),
            ("blue", (0, 0, 65535)),
            ("cyan", (0, 65535, 65535)),
            ("magenta", (65535, 0, 65535)),
            ("yellow", (65535, 65535, 0)),
        ]
        self.assertEqual(len(primaries_known["patches"]), len(expected_primaries))
        for index, (name, rgb) in enumerate(expected_primaries):
            patch = primaries_known["patches"][index]
            self.assertEqual(patch["name"], name)
            self.assertEqual(patch["rgb16"], list(rgb))
            x0 = index * 32
            self.assertEqual(_pixel(primaries_pixels, primaries_entry["width"], x0, 0), list(rgb))
            self.assertEqual(
                _pixel(primaries_pixels, primaries_entry["width"], x0 + 31, 31),
                list(rgb),
            )

        neutral_entry = self.catalog["probes"]["near_neutrals"]
        neutral_known = neutral_entry["known_values"]
        neutral_pixels = self._pixels("near_neutrals")
        expected_neutrals = [
            ("mid neutral", (32768, 32768, 32768)),
            ("cool tint", (32768, 33024, 33280)),
            ("warm tint", (33280, 33024, 32768)),
            ("blue tint", (32768, 32768, 33024)),
            ("red tint", (33024, 32768, 32768)),
            ("green tint", (32768, 33024, 32768)),
            ("dark neutral", (8192, 8192, 8192)),
            ("bright neutral", (57344, 57344, 57344)),
        ]
        self.assertEqual(len(neutral_known["patches"]), len(expected_neutrals))
        for index, (name, rgb) in enumerate(expected_neutrals):
            patch = neutral_known["patches"][index]
            self.assertEqual(patch["name"], name)
            self.assertEqual(patch["rgb16"], list(rgb))
            x0 = index * 32
            self.assertEqual(
                _pixel(neutral_pixels, neutral_entry["width"], x0 + 16, 16),
                list(rgb),
            )

    def test_ramps_have_known_values_and_shape(self) -> None:
        neutral_entry = self.catalog["probes"]["neutral_ramp"]
        neutral_pixels = self._pixels("neutral_ramp")
        width = neutral_entry["width"]
        height = neutral_entry["height"]
        row_length = width * 3
        for y in range(1, height):
            self.assertEqual(
                neutral_pixels[y * row_length : (y + 1) * row_length],
                neutral_pixels[:row_length],
            )
        neutral_row = [neutral_pixels[x * 3] for x in range(width)]
        self.assertEqual(neutral_row[0], 0)
        self.assertEqual(neutral_row[-1], 65535)
        denom = width - 1
        expected_neutral = [(x * 65535 + denom // 2) // denom for x in range(width)]
        self.assertEqual(neutral_row, expected_neutral)
        for x in range(width):
            self.assertEqual(
                _pixel(neutral_pixels, width, x, 0),
                [neutral_row[x], neutral_row[x], neutral_row[x]],
            )

        low_entry = self.catalog["probes"]["low_amplitude_ramp"]
        low_pixels = self._pixels("low_amplitude_ramp")
        low_width = low_entry["width"]
        low_height = low_entry["height"]
        low_known = low_entry["known_values"]
        self.assertEqual(low_known["base"], 32768)
        self.assertEqual(low_known["half_span"], 512)
        self.assertEqual(low_pixels[0], 32256)
        self.assertEqual(low_pixels[(low_width - 1) * 3], 33280)
        low_denom = low_width - 1
        expected_low = [
            32768 - 512 + (2 * 512 * x + low_denom // 2) // low_denom
            for x in range(low_width)
        ]
        self.assertEqual([low_pixels[x * 3] for x in range(low_width)], expected_low)
        self.assertEqual(
            low_pixels[(low_height - 1) * low_width * 3],
            low_pixels[0],
        )
        for x in range(low_width):
            self.assertEqual(low_pixels[x * 3], low_pixels[x * 3 + 1])
            self.assertEqual(low_pixels[x * 3], low_pixels[x * 3 + 2])

        highlight_entry = self.catalog["probes"]["highlight_shoulder_ramp"]
        highlight_pixels = self._pixels("highlight_shoulder_ramp")
        highlight_width = highlight_entry["width"]
        highlight_denom = highlight_width - 1
        highlight_row = [highlight_pixels[x * 3] for x in range(highlight_width)]
        self.assertEqual(highlight_row[0], 49151)
        self.assertEqual(highlight_row[-1], 65535)
        self.assertTrue(all(a <= b for a, b in zip(highlight_row, highlight_row[1:])))
        for x, value in enumerate(highlight_row):
            expected = 65535.0 * (1.0 - 0.25 * (1.0 - x / highlight_denom) ** 2)
            self.assertLessEqual(abs(value - expected), 0.5 + 1e-9)
        self.assertGreaterEqual(
            highlight_row[1] - highlight_row[0],
            highlight_row[-1] - highlight_row[-2],
        )
        for x in range(highlight_width):
            self.assertEqual(
                _pixel(highlight_pixels, highlight_width, x, 0),
                [highlight_row[x]] * 3,
            )

        shadow_entry = self.catalog["probes"]["shadow_toe_ramp"]
        shadow_pixels = self._pixels("shadow_toe_ramp")
        shadow_width = shadow_entry["width"]
        shadow_denom = shadow_width - 1
        shadow_row = [shadow_pixels[x * 3] for x in range(shadow_width)]
        self.assertEqual(shadow_row[0], 0)
        self.assertEqual(shadow_row[-1], 16384)
        self.assertTrue(all(a <= b for a, b in zip(shadow_row, shadow_row[1:])))
        for x, value in enumerate(shadow_row):
            expected = 16384.0 * (x / shadow_denom) ** 2
            self.assertLessEqual(abs(value - expected), 0.5 + 1e-9)
        self.assertGreater(
            shadow_row[-1] - shadow_row[-2],
            shadow_row[1] - shadow_row[0],
        )
        for x in range(shadow_width):
            self.assertEqual(
                _pixel(shadow_pixels, shadow_width, x, 0),
                [shadow_row[x]] * 3,
            )

    def test_noise_field_matches_splitmix64(self) -> None:
        entry = self.catalog["probes"]["noise_field"]
        width = entry["width"]
        height = entry["height"]
        known = entry["known_values"]
        seed = entry["seed"]
        self.assertEqual(seed, probes.NOISE_SEED)
        self.assertEqual(known["prng"], "splitmix64")
        self.assertEqual(known["channel_order"], "RGB")
        self.assertEqual(known["center"], 32768)
        self.assertEqual(known["noise_range"], [-4096, 4095])
        self.assertGreaterEqual(min(known["first_pixels"][0]["rgb16"]), 28672)
        self.assertLessEqual(max(known["first_pixels"][0]["rgb16"]), 36863)

        mask = (1 << 64) - 1
        state = seed & mask
        expected = array("H")
        append = expected.append
        for _ in range(width * height):
            for _channel in range(3):
                state = (state + 0x9E3779B97F4A7C15) & mask
                z = state
                z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & mask
                z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & mask
                z ^= z >> 31
                append(32768 + ((z & 0x1FFF) - 4096))
        pixels = self._pixels("noise_field")
        self.assertEqual(pixels, expected)
        self.assertGreaterEqual(min(pixels), 28672)
        self.assertLessEqual(max(pixels), 36863)
        self.assertGreater(len(set(pixels[::3])), 5000)
        for sample in known["first_pixels"]:
            self.assertEqual(
                _pixel(pixels, width, sample["x"], sample["y"]),
                sample["rgb16"],
            )

    def test_fine_lines_and_checkerboard(self) -> None:
        lines_entry = self.catalog["probes"]["fine_lines"]
        lines_known = lines_entry["known_values"]
        lines_pixels = self._pixels("fine_lines")
        width = lines_entry["width"]
        height = lines_entry["height"]
        periods = (2, 4, 8, 16)
        band_height = 16
        self.assertEqual(height, len(periods) * 2 * band_height)
        self.assertEqual(len(lines_known["bands"]), 8)
        for band in range(8):
            period = periods[band // 2]
            half = period // 2
            y0 = band * band_height
            self.assertEqual(lines_known["bands"][band]["period_px"], period)
            self.assertEqual(
                lines_known["bands"][band]["orientation"],
                "vertical" if band % 2 == 0 else "horizontal",
            )
            for local_y in range(band_height):
                y = y0 + local_y
                for x in range(width):
                    if band % 2 == 0:
                        on = ((x // half) % 2) == 0
                    else:
                        on = ((local_y // half) % 2) == 0
                    expected = 65535 if on else 0
                    offset = (y * width + x) * 3
                    self.assertEqual(
                        (lines_pixels[offset], lines_pixels[offset + 1], lines_pixels[offset + 2]),
                        (expected, expected, expected),
                    )

        checker_entry = self.catalog["probes"]["checkerboard"]
        checker_pixels = self._pixels("checkerboard")
        checker_width = checker_entry["width"]
        checker_height = checker_entry["height"]
        cells = (1, 2, 4, 8)
        quadrant = 64
        for y in range(checker_height):
            qy = 0 if y < quadrant else 1
            ly = y % quadrant
            for x in range(checker_width):
                qx = 0 if x < quadrant else 1
                lx = x % quadrant
                cell = cells[qy * 2 + qx]
                expected = 65535 if ((lx // cell + ly // cell) % 2 == 0) else 0
                offset = (y * checker_width + x) * 3
                self.assertEqual(
                    (
                        checker_pixels[offset],
                        checker_pixels[offset + 1],
                        checker_pixels[offset + 2],
                    ),
                    (expected, expected, expected),
                )

    def test_slanted_edge_and_siemens_star(self) -> None:
        edge_entry = self.catalog["probes"]["slanted_edge"]
        edge_pixels = self._pixels("slanted_edge")
        width = edge_entry["width"]
        height = edge_entry["height"]
        for y in range(height):
            edge_x = None
            for x in range(width):
                expected = 65535 if 32 * (x - 80) >= (y - 64) else 0
                offset = (y * width + x) * 3
                self.assertEqual(
                    (edge_pixels[offset], edge_pixels[offset + 1], edge_pixels[offset + 2]),
                    (expected, expected, expected),
                )
                if expected == 65535 and edge_x is None:
                    edge_x = x
            self.assertIsNotNone(edge_x)
        self.assertEqual(
            [next(x for x in range(width) if 32 * (x - 80) >= (y - 64)) for y in (0, 64, 127)],
            [78, 80, 82],
        )

        star_entry = self.catalog["probes"]["siemens_star"]
        star_pixels = self._pixels("siemens_star")
        star_width = star_entry["width"]
        star_height = star_entry["height"]
        spokes = 32
        for y in range(star_height):
            dy = y + 0.5 - 96.0
            for x in range(star_width):
                dx = x + 0.5 - 96.0
                angle = math.atan2(dy, dx)
                sector = int(math.floor((angle + math.pi) / (2.0 * math.pi) * spokes)) % spokes
                expected = 65535 if sector % 2 == 0 else 0
                offset = (y * star_width + x) * 3
                self.assertEqual(
                    (star_pixels[offset], star_pixels[offset + 1], star_pixels[offset + 2]),
                    (expected, expected, expected),
                )

    def test_geometry_grid_known_coordinates(self) -> None:
        entry = self.catalog["probes"]["geometry_grid"]
        known = entry["known_values"]
        pixels = self._pixels("geometry_grid")
        width = entry["width"]
        height = entry["height"]
        self.assertEqual((width, height), (256, 192))
        self.assertEqual(known["grid_spacing_px"], 16)
        self.assertEqual(known["grid_origin_px"], [0, 0])

        background = (0, 0, 0)
        grid_color = (32768, 32768, 32768)
        border_color = (65535, 65535, 65535)
        crosshair_color = (65535, 0, 65535)
        markers = (
            (12, 12, 20, 20, (65535, 0, 0)),
            (236, 12, 244, 20, (0, 65535, 0)),
            (236, 172, 244, 180, (0, 0, 65535)),
            (12, 172, 20, 180, (65535, 65535, 0)),
        )
        self.assertEqual(
            [marker["center_px"] for marker in known["markers"]],
            [[16, 16], [240, 16], [240, 176], [16, 176]],
        )
        self.assertEqual(
            [marker["bbox_inclusive"] for marker in known["markers"]],
            [list(marker[:4]) for marker in markers],
        )
        self.assertEqual(
            [marker["rgb16"] for marker in known["markers"]],
            [list(marker[4]) for marker in markers],
        )
        self.assertEqual(known["center_crosshair"]["bbox_inclusive"], [116, 84, 140, 108])

        for y in range(height):
            for x in range(width):
                if x in (0, width - 1) or y in (0, height - 1):
                    rgb = border_color
                else:
                    rgb = background
                    for x0, y0, x1, y1, marker_rgb in markers:
                        if x0 <= x <= x1 and y0 <= y <= y1:
                            rgb = marker_rgb
                            break
                    else:
                        if (y == 96 and 116 <= x <= 140) or (x == 128 and 84 <= y <= 108):
                            rgb = crosshair_color
                        elif x % 16 == 0 or y % 16 == 0:
                            rgb = grid_color
                self.assertEqual(_pixel(pixels, width, x, y), list(rgb))

    def test_determinism_subset_and_unknown_probe(self) -> None:
        with (
            tempfile.TemporaryDirectory() as dir_a,
            tempfile.TemporaryDirectory() as dir_b,
        ):
            catalog_a = probes.generate_probe_set(Path(dir_a))
            catalog_b = probes.generate_probe_set(Path(dir_b))
            self.assertEqual(catalog_a, catalog_b)
            self.assertEqual(catalog_a, self.catalog)
            files_a = sorted(path.name for path in Path(dir_a).iterdir())
            files_b = sorted(path.name for path in Path(dir_b).iterdir())
            self.assertEqual(files_a, files_b)
            for filename in files_a:
                bytes_a = (Path(dir_a) / filename).read_bytes()
                bytes_b = (Path(dir_b) / filename).read_bytes()
                self.assertEqual(bytes_a, bytes_b)
                self.assertEqual(
                    hashlib.sha256(bytes_a).hexdigest(),
                    hashlib.sha256(bytes_b).hexdigest(),
                )

        with tempfile.TemporaryDirectory() as subset_dir:
            subset = probes.generate_probe_set(
                Path(subset_dir), probes=["noise_field", "neutral_ramp"]
            )
            self.assertEqual(set(subset["probes"]), {"neutral_ramp", "noise_field"})
            self.assertEqual(list(subset["probes"]), ["neutral_ramp", "noise_field"])
            self.assertEqual(
                {path.name for path in Path(subset_dir).iterdir()},
                {
                    "neutral_ramp.tiff",
                    "neutral_ramp.dng",
                    "noise_field.tiff",
                    "noise_field.dng",
                },
            )
            for probe_id, entry in subset["probes"].items():
                self.assertEqual(entry, self.catalog["probes"][probe_id])

        with tempfile.TemporaryDirectory() as bad_dir:
            with self.assertRaises(ValueError):
                probes.generate_probe_set(Path(bad_dir), probes=["not_a_probe"])
            self.assertEqual(list(Path(bad_dir).iterdir()), [])

    def test_existing_identical_files_and_conflict_refusal(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            first = probes.generate_probe_set(directory, probes=["saturated_primaries"])
            second = probes.generate_probe_set(directory, probes=["saturated_primaries"])
            self.assertEqual(first, second)
            self.assertEqual(
                sorted(path.name for path in directory.iterdir()),
                ["saturated_primaries.dng", "saturated_primaries.tiff"],
            )

            tiff_path = directory / "saturated_primaries.tiff"
            tiff_bytes = tiff_path.read_bytes()
            tiff_path.write_bytes(tiff_bytes + b"\x00")
            with self.assertRaises(FileExistsError):
                probes.generate_probe_set(directory, probes=["saturated_primaries"])
            self.assertEqual(tiff_path.read_bytes(), tiff_bytes + b"\x00")
            self.assertEqual(
                sorted(path.name for path in directory.iterdir()),
                ["saturated_primaries.dng", "saturated_primaries.tiff"],
            )

            tiff_path.unlink()
            dng_path = directory / "saturated_primaries.dng"
            dng_path.write_bytes(dng_path.read_bytes() + b"\x00")
            with self.assertRaises(FileExistsError):
                probes.generate_probe_set(directory, probes=["saturated_primaries"])
            self.assertFalse(tiff_path.exists())
            self.assertEqual(
                sorted(path.name for path in directory.iterdir()),
                ["saturated_primaries.dng"],
            )


if __name__ == "__main__":
    unittest.main()
