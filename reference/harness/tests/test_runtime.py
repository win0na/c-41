"""Isolated tests for the Lightroom driver and reference metrics helpers."""

from __future__ import annotations

import math
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import lightroom_driver  # noqa: E402
import probes  # noqa: E402
import reference_metrics  # noqa: E402


class LightroomDriverTests(unittest.TestCase):
    def test_lua_value_serializes_strings_and_sorted_objects(self) -> None:
        value = {
            "b": [1, True, None],
            "a": 'quote"slash\\line\n',
            "c": 1.5,
        }
        text = lightroom_driver.lua_value(value)
        self.assertIn('["a"] = "quote\\"slash\\\\line\\n"', text)
        self.assertLess(text.index('["a"]'), text.index('["b"]'))
        self.assertIn("false", lightroom_driver.lua_value(False))
        self.assertIn("nil", lightroom_driver.lua_value(None))

    def test_lua_value_rejects_non_finite_numbers(self) -> None:
        for bad in (math.nan, math.inf, -math.inf):
            with self.assertRaises(lightroom_driver.DriverError):
                lightroom_driver.lua_value({"x": bad})

    def test_build_export_settings_applies_driver_defaults(self) -> None:
        settings = {
            "export": {
                "LR_format": "TIFF",
                "LR_export_destinationType": "specificFolder",
                "LR_export_useSubfolder": True,
            }
        }
        export = lightroom_driver.build_export_settings(
            settings, r"C:\c41ref\work\outputs"
        )
        self.assertEqual(export["LR_format"], "TIFF")
        self.assertFalse(export["LR_export_useSubfolder"])
        self.assertFalse(export["LR_size_doConstrain"])
        self.assertFalse(export["LR_outputSharpeningOn"])
        self.assertEqual(
            export["LR_export_destinationPathPrefix"], r"C:\c41ref\work\outputs"
        )


class ReferenceMetricsTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls._temp_dir = tempfile.TemporaryDirectory(prefix="c41-metrics-test-")
        cls.out = Path(cls._temp_dir.name)
        cls.catalog = probes.generate_probe_set(
            cls.out, probes=["colorchecker24", "neutral_ramp", "hue_ramp"]
        )

    @classmethod
    def tearDownClass(cls) -> None:
        cls._temp_dir.cleanup()

    def test_reads_probe_headers_and_samples_patch_centers(self) -> None:
        path = self.out / "colorchecker24.tiff"
        header = reference_metrics.read_image_header(path)
        self.assertEqual(header["format"], "TIFF")
        self.assertEqual(header["width"], 192)
        self.assertEqual(header["height"], 128)
        self.assertEqual(header["bit_depth"], 16)
        metrics = reference_metrics.sample_metrics(
            "colorchecker24", self.catalog["probes"]["colorchecker24"], header
        )
        self.assertIsNotNone(metrics)
        patches = metrics["patch_rgb16"]
        self.assertEqual(len(patches), 24)
        self.assertEqual(patches[0], [11235, 5530, 3788])
        self.assertEqual(patches[18], [58737, 58737, 58190])

    def test_ramp_metrics_report_steps_and_distinct_levels(self) -> None:
        header = reference_metrics.read_image_header(self.out / "neutral_ramp.tiff")
        metrics = reference_metrics.sample_metrics(
            "neutral_ramp", self.catalog["probes"]["neutral_ramp"], header
        )
        self.assertIsNotNone(metrics)
        self.assertEqual(len(metrics["samples_rgb16"]), 33)
        self.assertTrue(metrics["monotonic_nondecreasing"])
        self.assertGreaterEqual(metrics["distinct_full_row_levels"], 2048)

    def test_hue_ramp_metrics_report_per_channel_steps(self) -> None:
        header = reference_metrics.read_image_header(self.out / "hue_ramp.tiff")
        metrics = reference_metrics.sample_metrics(
            "hue_ramp", self.catalog["probes"]["hue_ramp"], header
        )
        self.assertIsNotNone(metrics)
        self.assertEqual(len(metrics["channels"]), 3)
        self.assertGreaterEqual(metrics["max_full_row_step"], 1)

    def test_unknown_container_reports_unknown_format(self) -> None:
        not_image = self.out / "not-image.bin"
        not_image.write_bytes(b"not a tiff")
        self.assertEqual(
            reference_metrics.read_image_header(not_image), {"format": "unknown"}
        )


if __name__ == "__main__":
    unittest.main()
