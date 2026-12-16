"""Isolated tests for public PV6 tolerance comparison tooling."""

from __future__ import annotations

import json
import math
import struct
import sys
import tempfile
import unittest
from array import array
from pathlib import Path
from typing import Any

HARNESS_DIR = Path(__file__).resolve().parents[1]
if str(HARNESS_DIR) not in sys.path:
    sys.path.insert(0, str(HARNESS_DIR))

import probes  # noqa: E402
import pv6_compare  # noqa: E402
import reference_metrics  # noqa: E402


def _write_tiff16(path: Path, rows: list[list[tuple[int, int, int]]]) -> None:
    height = len(rows)
    width = len(rows[0])
    pixels = array("H")
    for row in rows:
        if len(row) != width:
            raise ValueError("row width mismatch")
        for rgb in row:
            pixels.extend(rgb)
    data = pixels.tobytes() if sys.byteorder == "little" else _swap_bytes(pixels)
    path.write_bytes(probes._build_tiff_bytes(width, height, data))


def _swap_bytes(pixels: array) -> bytes:
    copy = array("H", pixels)
    copy.byteswap()
    return copy.tobytes()


def _copy_probe_image(source: Path, target: Path, change: dict[tuple[int, int], tuple[int, int, int]] | None = None) -> None:
    header = reference_metrics.read_image_header(source)
    width, height, depth, samples, raw = header["_pixels"]
    if depth != 16:
        raise ValueError("test helper expects 16-bit probe")
    pixels = array("H")
    pixels.frombytes(raw)
    if sys.byteorder != "little":
        pixels.byteswap()
    for (x, y), rgb in (change or {}).items():
        offset = (y * width + x) * samples
        pixels[offset : offset + 3] = array("H", rgb)
    data = pixels.tobytes() if sys.byteorder == "little" else _swap_bytes(pixels)
    target.write_bytes(probes._build_tiff_bytes(width, height, data))


def _linear_to_srgb_code(linear: float) -> int:
    if linear <= 0.0031308:
        encoded = 12.92 * linear
    else:
        encoded = 1.055 * linear ** (1.0 / 2.4) - 0.055
    return round(encoded * 65535.0)


class DeltaE2000Tests(unittest.TestCase):
    def test_matches_published_reference_pairs(self) -> None:
        pairs = (
            ((50.0, 2.6772, -79.7751), (50.0, 0.0, -82.7485), 2.0425),
            ((50.0, 3.1571, -77.2803), (50.0, 0.0, -82.7485), 2.8615),
            ((50.0, 2.8361, -74.0200), (50.0, 0.0, -82.7485), 3.4412),
            ((50.0, -1.3802, -84.2814), (50.0, 0.0, -82.7485), 1.0),
        )
        for lab1, lab2, expected in pairs:
            actual = pv6_compare.delta_e_2000(lab1, lab2)
            self.assertAlmostEqual(actual, expected, places=4)

    def test_rejects_malformed_lab(self) -> None:
        with self.assertRaises(pv6_compare.ComparisonError):
            pv6_compare.delta_e_2000((50.0, 0.0), (50.0, 0.0, 0.0))
        with self.assertRaises(pv6_compare.ComparisonError):
            pv6_compare.delta_e_2000((math.nan, 0.0, 0.0), (50.0, 0.0, 0.0))


class MetricComparisonTests(unittest.TestCase):
    def test_patch_tolerances_pass_identical_and_fail_changed(self) -> None:
        patches = [
            [11235, 5530, 3788],
            [58737, 58737, 58190],
            [44173, 21845, 10923],
        ]
        passing = pv6_compare.compare_patches(
            patches,
            patches,
            color_space="sRGB",
            bit_depth=16,
            limits={},
        )
        self.assertTrue(passing["passed"])
        self.assertEqual(passing["delta_e2000_mean"], 0.0)
        self.assertEqual(passing["delta_e2000_max"], 0.0)

        changed = [[11235, 5530, 3788], [58737, 58737, 58190], [65535, 0, 0]]
        failing = pv6_compare.compare_patches(
            patches,
            changed,
            color_space="sRGB",
            bit_depth=16,
        )
        self.assertFalse(failing["passed"])
        self.assertGreater(failing["delta_e2000_max"], 4.0)

    def test_tone_error_uses_exposure_stops(self) -> None:
        reference_value = _linear_to_srgb_code(0.5)
        slightly_brighter = _linear_to_srgb_code(0.5 * 1.07)
        reference = [[reference_value] * 3] * 3
        candidate = [[slightly_brighter] * 3] * 3
        result = pv6_compare.compare_tone(
            reference,
            candidate,
            color_space="sRGB",
            bit_depth=16,
        )
        self.assertTrue(result["passed"])
        self.assertAlmostEqual(
            result["stop_error_mean"], math.log2(1.07), places=3
        )
        self.assertAlmostEqual(
            result["stop_error_max"], math.log2(1.07), places=3
        )

        double = [[_linear_to_srgb_code(1.0)] * 3] * 3
        failing = pv6_compare.compare_tone(
            reference,
            double,
            color_space="sRGB",
            bit_depth=16,
        )
        self.assertFalse(failing["passed"])
        self.assertGreater(failing["stop_error_mean"], 0.10)
        self.assertGreater(failing["stop_error_max"], 0.25)

    def test_tone_error_rejects_mismatched_sample_count(self) -> None:
        with self.assertRaises(pv6_compare.ComparisonError):
            pv6_compare.compare_tone(
                [[1000, 1000, 1000]],
                [[1000, 1000, 1000], [1000, 1000, 1000]],
                color_space="sRGB",
                bit_depth=16,
            )

    def test_ramp_step_statistics_compare_mean_max_and_distinct(self) -> None:
        reference = {
            "mean_full_row_step": 58.17,
            "max_full_row_step": 222.0,
            "distinct_full_row_levels": 2047,
            "bit_depth": 16,
        }
        candidate = {
            "mean_full_row_step": 58.30,
            "max_full_row_step": 224.0,
            "distinct_full_row_levels": 2045,
        }
        passing = pv6_compare.compare_ramp_stats(
            reference,
            candidate,
            bit_depth=16,
        )
        self.assertTrue(passing["passed"])
        self.assertAlmostEqual(passing["mean_step_delta"], 0.13, places=5)
        self.assertAlmostEqual(passing["max_step_delta"], 2.0)
        self.assertEqual(passing["distinct_levels_delta"], -2)

        failing = pv6_compare.compare_ramp_stats(
            reference,
            {
                "mean_full_row_step": 58.60,
                "max_full_row_step": 225.0,
                "distinct_full_row_levels": 2000,
            },
            bit_depth=16,
        )
        self.assertFalse(failing["passed"])
        self.assertGreater(failing["mean_step_delta"], 0.25)
        self.assertGreater(failing["max_step_delta"], 2.0)

        eight_bit = pv6_compare.compare_ramp_stats(
            {
                "mean_full_row_step": 0.51,
                "max_full_row_step": 11.0,
                "distinct_full_row_levels": 1281,
            },
            {
                "mean_full_row_step": 0.60,
                "max_full_row_step": 12.0,
                "distinct_full_row_levels": 1270,
            },
            bit_depth=8,
        )
        self.assertTrue(eight_bit["passed"])
        self.assertEqual(eight_bit["bit_depth"], 8)

        missing = pv6_compare.compare_ramp_stats(
            reference, {"mean": 1.0}, bit_depth=16
        )
        self.assertFalse(missing["applicable"])

    def test_hue_chroma_shift_limits_and_near_neutral_skip(self) -> None:
        reference = [[65535, 0, 0], [0, 0, 65535]]
        passing = pv6_compare.compare_hue_chroma(
            reference,
            reference,
            color_space="sRGB",
            bit_depth=16,
        )
        self.assertTrue(passing["passed"])
        self.assertEqual(passing["hue_shift_mean_deg"], 0.0)
        self.assertEqual(passing["chroma_shift_mean_percent"], 0.0)

        failing = pv6_compare.compare_hue_chroma(
            reference,
            [[0, 65535, 0], [0, 65535, 0]],
            color_space="sRGB",
            bit_depth=16,
        )
        self.assertFalse(failing["passed"])
        self.assertGreater(failing["hue_shift_max_deg"], 3.0)
        self.assertGreater(failing["chroma_shift_mean_percent"], 2.0)

        neutral = [[32768, 32768, 32768]]
        skipped = pv6_compare.compare_hue_chroma(
            neutral,
            neutral,
            color_space="sRGB",
            bit_depth=16,
        )
        self.assertFalse(skipped["applicable"])

    def test_tolerances_reject_unknown_or_negative_values(self) -> None:
        with self.assertRaises(pv6_compare.ComparisonError):
            pv6_compare.compare_patches(
                [[1, 1, 1]],
                [[1, 1, 1]],
                color_space="sRGB",
                bit_depth=16,
                limits={"unknown": 1.0},
            )
        with self.assertRaises(pv6_compare.ComparisonError):
            pv6_compare.compare_patches(
                [[1, 1, 1]],
                [[1, 1, 1]],
                color_space="sRGB",
                bit_depth=16,
                limits={"patch_delta_e_mean": -0.1},
            )


class AlignedImageTests(unittest.TestCase):
    def setUp(self) -> None:
        self._temp_dir = tempfile.TemporaryDirectory(prefix="c41-compare-aligned-")
        self.addCleanup(self._temp_dir.cleanup)
        self.tmp = Path(self._temp_dir.name)

    def test_aligned_identical_images_pass_and_exceptions_are_recorded(self) -> None:
        pixels = [
            [(1000, 2000, 3000)] * 4,
            [(4000, 5000, 6000)] * 4,
            [(7000, 8000, 9000)] * 4,
            [(10000, 11000, 12000)] * 4,
        ]
        reference = self.tmp / "reference.tiff"
        candidate = self.tmp / "candidate.tiff"
        _write_tiff16(reference, pixels)
        _write_tiff16(candidate, pixels)
        passing = pv6_compare.compare_aligned_images(reference, candidate)
        self.assertTrue(passing["passed"])
        self.assertEqual(passing["luma_mean_abs"], 0.0)
        self.assertEqual(passing["chroma_mean_abs"], 0.0)
        self.assertEqual(passing["compared_pixels"], 16)
        self.assertEqual(passing["excluded_pixels"], 0)

        changed = [list(row) for row in pixels]
        changed[1][2] = (30000, 20000, 10000)
        _write_tiff16(candidate, changed)
        failing = pv6_compare.compare_aligned_images(reference, candidate)
        self.assertFalse(failing["passed"])
        self.assertGreater(failing["luma_mean_abs"], 1.5)

        excluded = pv6_compare.compare_aligned_images(
            reference,
            candidate,
            edge_exceptions=[
                {"x": 2, "y": 1, "width": 1, "height": 1, "reason": "edge outlier"}
            ],
        )
        self.assertTrue(excluded["passed"])
        self.assertEqual(excluded["compared_pixels"], 15)
        self.assertEqual(excluded["excluded_pixels"], 1)
        self.assertEqual(excluded["edge_exceptions"][0]["reason"], "edge outlier")

    def test_aligned_dimension_mismatch_fails(self) -> None:
        first = self.tmp / "first.tiff"
        second = self.tmp / "second.tiff"
        _write_tiff16(first, [[(0, 0, 0), (0, 0, 0)]])
        _write_tiff16(second, [[(0, 0, 0)]] * 2)
        with self.assertRaises(pv6_compare.ComparisonError):
            pv6_compare.compare_aligned_images(first, second)


class ProbeManifestAndCliTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls._temp_dir = tempfile.TemporaryDirectory(prefix="c41-pv6-compare-")
        cls.out = Path(cls._temp_dir.name)
        cls.catalog = probes.generate_probe_set(
            cls.out, probes=["colorchecker24", "neutral_ramp", "hue_ramp"]
        )
        cls.catalog_path = cls.out / "probe-catalog.json"
        cls.catalog_path.write_text(json.dumps(cls.catalog) + "\n", encoding="utf-8")

    @classmethod
    def tearDownClass(cls) -> None:
        cls._temp_dir.cleanup()

    def _probe_metrics(self, probe: str) -> tuple[dict[str, Any], Path]:
        path = self.out / f"{probe}.tiff"
        header = reference_metrics.read_image_header(path)
        metrics = reference_metrics.sample_metrics(
            probe, self.catalog["probes"][probe], header
        )
        assert metrics is not None
        return metrics, path

    def _candidate(self, probe: str, name: str) -> Path:
        source = self.out / f"{probe}.tiff"
        target = self.out / name
        _copy_probe_image(source, target)
        return target

    def test_probe_metrics_compare_all_probe_classes(self) -> None:
        for probe in ("colorchecker24", "neutral_ramp", "hue_ramp"):
            reference, source = self._probe_metrics(probe)
            candidate = self._candidate(probe, f"same-{probe}.tiff")
            candidate_metrics, candidate_depth = pv6_compare.candidate_metrics_for_image(
                candidate, probe, self.catalog["probes"][probe]
            )
            self.assertEqual(candidate_depth, 16)
            report = pv6_compare.compare_probe_metrics(
                reference,
                candidate_metrics,
                probe=probe,
                color_space="sRGB",
                row_id=f"baseline-{probe}-tiff",
            )
            self.assertTrue(report["passed"], msg=f"{probe}: {report}")
            self.assertEqual(report["failures"], [])
            if probe in ("neutral_ramp", "hue_ramp"):
                self.assertTrue(report["checks"]["ramp"]["applicable"])

    def test_changed_colorchecker_patch_fails_patch_check(self) -> None:
        reference, source = self._probe_metrics("colorchecker24")
        candidate = self.out / "changed-colorchecker24.tiff"
        _copy_probe_image(source, candidate, {(16, 16): (65535, 0, 0)})
        candidate_metrics, _ = pv6_compare.candidate_metrics_for_image(
            candidate, "colorchecker24", self.catalog["probes"]["colorchecker24"]
        )
        report = pv6_compare.compare_probe_metrics(
            reference,
            candidate_metrics,
            probe="colorchecker24",
            color_space="sRGB",
        )
        self.assertFalse(report["passed"])
        self.assertIn("patch", report["failures"])
        self.assertFalse(report["checks"]["patch"]["passed"])

    def test_manifest_accepts_reference_metrics_path_and_candidate_path(self) -> None:
        reference, source = self._probe_metrics("colorchecker24")
        candidate = self._candidate("colorchecker24", "manifest-candidate.tiff")
        candidate_from_manifest = self._candidate(
            "colorchecker24", "manifest-candidate-2.tiff"
        )
        metrics_report = {
            "schema_version": 1,
            "build_id": "test-build",
            "rows": [
                {
                    "row_id": "baseline-colorchecker24-tiff",
                    "probe": "colorchecker24",
                    "bit_depth": 16,
                    "metrics": reference,
                }
            ],
        }
        report_path = self.out / "metrics-report.json"
        report_path.write_text(json.dumps(metrics_report) + "\n", encoding="utf-8")
        manifest_path = self.out / "comparison-manifest.json"
        manifest_path.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "row_id": "baseline-colorchecker24-tiff",
                    "probe": "colorchecker24",
                    "color_space": "sRGB",
                    "reference_metrics_path": "metrics-report.json",
                    "candidate_path": candidate_from_manifest.name,
                    "catalog_path": "probe-catalog.json",
                }
            )
            + "\n",
            encoding="utf-8",
        )
        report = pv6_compare.compare_manifest(manifest_path)
        self.assertTrue(report["passed"])
        self.assertEqual(report["row_id"], "baseline-colorchecker24-tiff")

        overridden = pv6_compare.compare_manifest(
            manifest_path,
            candidate_path=candidate,
            tolerance_overrides={"patch_delta_e_mean": 0.0},
        )
        self.assertTrue(overridden["passed"])
        self.assertEqual(overridden["tolerances"]["patch_delta_e_mean"], 0.0)

    def test_manifest_inline_metrics_and_edge_exceptions(self) -> None:
        probe = "slanted_edge_tone"
        generated = probes.generate_probe_set(self.out, probes=[probe])
        catalog_entry = generated["probes"][probe]
        source = self.out / f"{probe}.tiff"
        header = reference_metrics.read_image_header(source)
        metrics = reference_metrics.sample_metrics(probe, catalog_entry, header)
        assert metrics is not None
        manifest_path = self.out / "inline-manifest.json"
        manifest_path.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "probe": probe,
                    "color_space": "sRGB",
                    "metrics": metrics,
                    "candidate_path": f"{probe}.tiff",
                    "reference_image_path": f"{probe}.tiff",
                    "catalog_entry": catalog_entry,
                }
            )
            + "\n",
            encoding="utf-8",
        )
        report = pv6_compare.compare_manifest(manifest_path)
        self.assertTrue(report["passed"])
        self.assertTrue(report["checks"]["aligned"]["applicable"])
        self.assertEqual(report["checks"]["aligned"]["luma_mean_abs"], 0.0)

    def test_non_detail_probe_skips_aligned_check_even_with_images(self) -> None:
        reference, source = self._probe_metrics("colorchecker24")
        report = pv6_compare.compare_probe_metrics(
            reference,
            reference,
            probe="colorchecker24",
            color_space="sRGB",
            reference_image=source,
            candidate_image=source,
        )
        self.assertTrue(report["passed"])
        self.assertFalse(report["checks"]["aligned"]["applicable"])
        self.assertIn("detail and noise", report["checks"]["aligned"]["reason"])

    def test_cli_returns_zero_for_pass_and_one_for_fail(self) -> None:
        reference, _ = self._probe_metrics("colorchecker24")
        candidate = self._candidate("colorchecker24", "cli-candidate.tiff")
        report_path = self.out / "cli-metrics.json"
        report_path.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "build_id": "test-build",
                    "rows": [
                        {
                            "row_id": "row-1",
                            "probe": "colorchecker24",
                            "bit_depth": 16,
                            "metrics": reference,
                        }
                    ],
                }
            )
            + "\n",
            encoding="utf-8",
        )
        output_path = self.out / "cli-report.json"
        status = pv6_compare.main(
            [
                "--reference-metrics",
                str(report_path),
                "--row-id",
                "row-1",
                "--candidate",
                str(candidate),
                "--catalog",
                str(self.catalog_path),
                "--color-space",
                "sRGB",
                "--output",
                str(output_path),
            ]
        )
        self.assertEqual(status, 0)
        report = json.loads(output_path.read_text(encoding="utf-8"))
        self.assertTrue(report["passed"])
        self.assertEqual(report["row_id"], "row-1")

        failing_status = pv6_compare.main(
            [
                "--reference-metrics",
                str(report_path),
                "--row-id",
                "row-1",
                "--candidate",
                str(self.out / "changed-colorchecker24.tiff"),
                "--catalog",
                str(self.catalog_path),
                "--color-space",
                "sRGB",
                "--output",
                str(self.out / "cli-fail.json"),
            ]
        )
        self.assertEqual(failing_status, 1)
        failed = json.loads((self.out / "cli-fail.json").read_text(encoding="utf-8"))
        self.assertFalse(failed["passed"])
        self.assertIn("patch", failed["failures"])


if __name__ == "__main__":
    unittest.main()
