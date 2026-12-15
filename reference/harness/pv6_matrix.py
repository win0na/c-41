#!/usr/bin/env python3
"""Build the Lightroom Classic PV6 reference export matrix.

The matrix is generated from a probe catalog so input hashes, dimensions, and
row settings stay tied to the deterministic synthetic probes. Unavailable cells
record the SDK check and an evidence file outside the public repository.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
from typing import Any

import strict_json

BASE_EXPORT = {
    "LR_format": "TIFF",
    "LR_export_colorSpace": "ProPhotoRGB",
    "LR_export_bitDepth": 16,
    "LR_tiff_compressionMethod": "compressionMethod_None",
    "LR_embeddedMetadataOption": "all",
}

MIXER_BANDS = (
    "Red",
    "Orange",
    "Yellow",
    "Green",
    "Aqua",
    "Blue",
    "Purple",
    "Magenta",
)


class MatrixBuilder:
    def __init__(
        self,
        catalog_path: Path,
        prose_dir: Path,
        build_id: str,
        evidence_dir: Path,
    ) -> None:
        self.catalog = json.loads(catalog_path.read_text(encoding="utf-8"))
        self.probes_dir = catalog_path.parent
        self.build_id = build_id
        self.evidence_dir = evidence_dir
        self.evidence_dir.mkdir(parents=True, exist_ok=True)
        self.rows: list[dict[str, Any]] = []
        self.seen_ids: set[str] = set()

    def input_ref(self, probe: str, kind: str) -> dict[str, Any]:
        entry = self.catalog["probes"][probe]
        record = entry["files"][kind]
        return {
            "path": str((self.probes_dir / record["filename"]).resolve()),
            "manifest_id": f"synthetic-probe/{probe}/{kind}",
            "kind": "synthetic-dng" if kind == "dng" else "synthetic-tiff",
            "sha256": record["sha256"],
            "width": entry["width"],
            "height": entry["height"],
            "bit_depth": entry["bit_depth"],
            "color_space": entry["color_space"],
        }

    def add(
        self,
        row_id: str,
        cell: str,
        probe: str,
        kind: str,
        develop: dict[str, Any] | None,
        export: dict[str, Any] | None,
        *,
        process_version: str = "15.4",
        output_format: str = "TIFF",
        color_space: str = "ProPhotoRGB",
        bit_depth: int = 16,
        output_filename: str | None = None,
    ) -> None:
        if row_id in self.seen_ids:
            raise ValueError(f"duplicate row id {row_id}")
        self.seen_ids.add(row_id)
        if output_filename is None:
            extension = {
                "TIFF": "tiff",
                "JPEG": "jpg",
                "PSD": "psd",
                "PNG": "png",
                "DNG": "dng",
            }[output_format]
            output_filename = f"output.{extension}"
        settings: dict[str, Any] = {
            "process_version": process_version,
            "develop": dict(develop or {}),
            "export": dict(export if export is not None else BASE_EXPORT),
        }
        self.rows.append(
            {
                "row_id": row_id,
                "cell": cell,
                "status": "available",
                "input": self.input_ref(probe, kind),
                "settings": settings,
                "output_format": output_format,
                "color_space": color_space,
                "bit_depth": bit_depth,
                "output_filename": output_filename,
            }
        )

    def unavailable(
        self,
        row_id: str,
        cell: str,
        reason: str,
        check: str,
    ) -> None:
        if row_id in self.seen_ids:
            raise ValueError(f"duplicate row id {row_id}")
        self.seen_ids.add(row_id)
        evidence = {
            "schema_version": 1,
            "cell": cell,
            "status": "unavailable",
            "reason": reason,
            "check": check,
            "build_id": self.build_id,
            "recorded_utc": "2026-12-15T23:22:00Z",
        }
        raw = strict_json.canonical_bytes(evidence) + b"\n"
        path = self.evidence_dir / f"{row_id}.json"
        path.write_bytes(raw)
        os.chmod(path, 0o600)
        self.rows.append(
            {
                "row_id": row_id,
                "cell": cell,
                "status": "unavailable",
                "reason": reason,
                "check": check,
                "evidence_sha256": hashlib.sha256(raw).hexdigest(),
            }
        )

    def build(self) -> dict[str, Any]:
        probe_ids = sorted(self.catalog["probes"])

        # Acceptance baselines for every probe and input container.
        for probe in probe_ids:
            for kind in ("dng", "tiff"):
                self.add(
                    f"baseline-{probe}-{kind}",
                    f"baseline/{kind}/{probe}",
                    probe,
                    kind,
                    {},
                    BASE_EXPORT,
                )

        # Process version behavior.
        for version, row_suffix in (("15.3", "15-3"), ("11.0", "11-0"), ("99.9", "99-9")):
            self.add(
                f"process-version-{row_suffix}",
                f"process-version/{version}",
                "colorchecker24",
                "dng",
                {"ProcessVersion": version},
                BASE_EXPORT,
                process_version=version,
            )

        # Tone controls.
        tone_rows = [
            ("tone-exposure-plus0.5-neutral", "tone/exposure/+0.5", "neutral_ramp", {"Exposure2012": 0.5}),
            ("tone-exposure-plus1-neutral", "tone/exposure/+1", "neutral_ramp", {"Exposure2012": 1.0}),
            ("tone-exposure-minus1-neutral", "tone/exposure/-1", "neutral_ramp", {"Exposure2012": -1.0}),
            ("tone-exposure-plus2-shoulder", "tone/exposure/+2", "highlight_shoulder_ramp", {"Exposure2012": 2.0}),
            ("tone-exposure-minus2-toe", "tone/exposure/-2", "shadow_toe_ramp", {"Exposure2012": -2.0}),
            ("tone-contrast-plus50-neutral", "tone/contrast/+50", "neutral_ramp", {"Contrast2012": 50}),
            ("tone-contrast-minus50-neutral", "tone/contrast/-50", "neutral_ramp", {"Contrast2012": -50}),
            ("tone-highlights-plus100-shoulder", "tone/highlights/+100", "highlight_shoulder_ramp", {"Highlights2012": 100}),
            ("tone-highlights-minus100-shoulder", "tone/highlights/-100", "highlight_shoulder_ramp", {"Highlights2012": -100}),
            ("tone-shadows-plus100-toe", "tone/shadows/+100", "shadow_toe_ramp", {"Shadows2012": 100}),
            ("tone-shadows-minus100-toe", "tone/shadows/-100", "shadow_toe_ramp", {"Shadows2012": -100}),
            ("tone-whites-plus50-neutral", "tone/whites/+50", "neutral_ramp", {"Whites2012": 50}),
            ("tone-whites-minus50-neutral", "tone/whites/-50", "neutral_ramp", {"Whites2012": -50}),
            ("tone-blacks-plus50-neutral", "tone/blacks/+50", "neutral_ramp", {"Blacks2012": 50}),
            ("tone-blacks-minus50-neutral", "tone/blacks/-50", "neutral_ramp", {"Blacks2012": -50}),
            (
                "tone-parametric-neutral",
                "tone/parametric",
                "neutral_ramp",
                {
                    "ParametricShadows": 25,
                    "ParametricDarks": 15,
                    "ParametricLights": 10,
                    "ParametricHighlights": -10,
                    "ParametricShadowSplit": 30,
                    "ParametricMidtoneSplit": 55,
                    "ParametricHighlightSplit": 80,
                },
            ),
            (
                "tone-curve-rgb-neutral",
                "tone/curve-rgb",
                "neutral_ramp",
                {"ToneCurvePV2012": [0, 0, 64, 48, 128, 140, 192, 210, 255, 255]},
            ),
            (
                "tone-curve-red-colorchecker",
                "tone/curve-per-channel",
                "colorchecker24",
                {
                    "ToneCurvePV2012Red": [0, 0, 64, 70, 128, 140, 192, 205, 255, 255],
                    "ToneCurvePV2012Green": [0, 0, 128, 120, 255, 255],
                    "ToneCurvePV2012Blue": [0, 0, 128, 135, 255, 255],
                },
            ),
        ]
        for row_id, cell, probe, develop in tone_rows:
            self.add(row_id, cell, probe, "dng", develop, BASE_EXPORT)

        # Color controls.
        color_rows = [
            ("color-temperature-5500", "color/white-balance/temperature-5500", {"WhiteBalance": "Custom", "Temperature": 5500, "Tint": 0}),
            ("color-temperature-7500", "color/white-balance/temperature-7500", {"WhiteBalance": "Custom", "Temperature": 7500, "Tint": 0}),
            ("color-tint-plus30", "color/white-balance/tint+30", {"WhiteBalance": "Custom", "Temperature": 5500, "Tint": 30}),
            ("color-incremental-wb", "color/white-balance/incremental", {"WhiteBalance": "Custom", "IncrementalTemperature": 20, "IncrementalTint": -10}),
            ("color-vibrance-plus50", "color/vibrance/+50", {"Vibrance": 50}),
            ("color-vibrance-minus50", "color/vibrance/-50", {"Vibrance": -50}),
            ("color-saturation-plus50", "color/saturation/+50", {"Saturation": 50}),
            ("color-saturation-minus50", "color/saturation/-50", {"Saturation": -50}),
            ("color-saturation-plus100-primaries", "color/saturation/+100", {"Saturation": 100}),
        ]
        for row_id, cell, develop in color_rows:
            probe = "saturated_primaries" if row_id.endswith("primaries") else "colorchecker24"
            self.add(row_id, cell, probe, "dng", develop, BASE_EXPORT)

        for band in MIXER_BANDS:
            lower = band.lower()
            self.add(
                f"color-mixer-hue-{lower}-plus50",
                f"color/mixer-hue/{band}/+50",
                "colorchecker24",
                "dng",
                {f"HueAdjustment{band}": 50},
                BASE_EXPORT,
            )
            self.add(
                f"color-mixer-saturation-{lower}-minus100",
                f"color/mixer-saturation/{band}/-100",
                "colorchecker24",
                "dng",
                {f"SaturationAdjustment{band}": -100},
                BASE_EXPORT,
            )
            self.add(
                f"color-mixer-luminance-{lower}-plus50",
                f"color/mixer-luminance/{band}/+50",
                "colorchecker24",
                "dng",
                {f"LuminanceAdjustment{band}": 50},
                BASE_EXPORT,
            )

        self.add(
            "color-mixer-banding-near",
            "pv6/mixer-banding",
            "near_neutrals",
            "dng",
            {
                "SaturationAdjustmentRed": -100,
                "SaturationAdjustmentOrange": -100,
                "SaturationAdjustmentYellow": -100,
                "SaturationAdjustmentGreen": -100,
                "SaturationAdjustmentAqua": 100,
                "SaturationAdjustmentBlue": 100,
                "SaturationAdjustmentPurple": 100,
                "SaturationAdjustmentMagenta": 100,
                "LuminanceAdjustmentRed": 50,
                "LuminanceAdjustmentBlue": -50,
            },
            BASE_EXPORT,
        )
        self.add(
            "color-mixer-banding-hue-ramp-16",
            "pv6/mixer-banding-hue-ramp/16",
            "hue_ramp",
            "dng",
            {
                "SaturationAdjustmentRed": 100,
                "SaturationAdjustmentOrange": -100,
                "SaturationAdjustmentYellow": 100,
                "SaturationAdjustmentGreen": -100,
                "SaturationAdjustmentAqua": 100,
                "SaturationAdjustmentBlue": -100,
                "SaturationAdjustmentPurple": 100,
                "SaturationAdjustmentMagenta": -100,
                "HueAdjustmentRed": 50,
                "HueAdjustmentYellow": -50,
                "HueAdjustmentGreen": 50,
                "HueAdjustmentAqua": -50,
                "HueAdjustmentBlue": 50,
                "HueAdjustmentMagenta": -50,
            },
            BASE_EXPORT,
        )
        export8 = dict(BASE_EXPORT)
        export8["LR_export_bitDepth"] = 8
        self.add(
            "color-mixer-banding-hue-ramp-8",
            "pv6/mixer-banding-hue-ramp/8",
            "hue_ramp",
            "dng",
            {
                "SaturationAdjustmentRed": 100,
                "SaturationAdjustmentOrange": -100,
                "SaturationAdjustmentYellow": 100,
                "SaturationAdjustmentGreen": -100,
                "SaturationAdjustmentAqua": 100,
                "SaturationAdjustmentBlue": -100,
                "SaturationAdjustmentPurple": 100,
                "SaturationAdjustmentMagenta": -100,
                "HueAdjustmentRed": 50,
                "HueAdjustmentYellow": -50,
                "HueAdjustmentGreen": 50,
                "HueAdjustmentAqua": -50,
                "HueAdjustmentBlue": 50,
                "HueAdjustmentMagenta": -50,
            },
            export8,
            bit_depth=8,
        )
        self.add(
            "bw-mixer-banding-hue-ramp-16",
            "pv6/bw-mixer-banding-hue-ramp/16",
            "hue_ramp",
            "dng",
            {
                "ConvertToGrayscale": True,
                "GrayMixerRed": 100,
                "GrayMixerOrange": -100,
                "GrayMixerYellow": 100,
                "GrayMixerGreen": -100,
                "GrayMixerAqua": 100,
                "GrayMixerBlue": -100,
                "GrayMixerPurple": 100,
                "GrayMixerMagenta": -100,
            },
            BASE_EXPORT,
        )
        self.add(
            "color-mixer-banding-lowramp",
            "pv6/mixer-banding-lowramp",
            "low_amplitude_ramp",
            "dng",
            {
                "SaturationAdjustmentRed": 100,
                "SaturationAdjustmentGreen": -100,
                "SaturationAdjustmentBlue": 100,
                "HueAdjustmentRed": 50,
                "HueAdjustmentBlue": -50,
            },
            BASE_EXPORT,
        )

        color_grade_rows = [
            ("color-split-toning", "color/split-toning", {"SplitToningShadowHue": 220, "SplitToningShadowSaturation": 30, "SplitToningHighlightHue": 45, "SplitToningHighlightSaturation": 25, "SplitToningBalance": 10, "ColorGradeBlending": 60}),
            ("color-grade-shadow", "color/grade/shadow", {"SplitToningShadowHue": 210, "SplitToningShadowSaturation": 35, "ColorGradeShadowLum": -10}),
            ("color-grade-mid", "color/grade/mid", {"ColorGradeMidtoneHue": 120, "ColorGradeMidtoneSat": 25, "ColorGradeMidtoneLum": 5}),
            ("color-grade-highlight", "color/grade/highlight", {"SplitToningHighlightHue": 40, "SplitToningHighlightSaturation": 30, "ColorGradeHighlightLum": 10}),
            ("color-grade-global", "color/grade/global", {"ColorGradeGlobalHue": 200, "ColorGradeGlobalSat": 20, "ColorGradeGlobalLum": -5}),
        ]
        for row_id, cell, develop in color_grade_rows:
            self.add(row_id, cell, "colorchecker24", "dng", develop, BASE_EXPORT)

        self.add("bw-convert", "bw/convert", "colorchecker24", "dng", {"ConvertToGrayscale": True}, BASE_EXPORT)
        for band in ("Red", "Green", "Blue"):
            self.add(
                f"bw-mixer-{band.lower()}-plus100",
                f"bw/mixer/{band}/+100",
                "colorchecker24",
                "dng",
                {"ConvertToGrayscale": True, f"GrayMixer{band}": 100},
                BASE_EXPORT,
            )
        self.add(
            "bw-mixer-banding-lowramp",
            "pv6/bw-mixer-banding",
            "low_amplitude_ramp",
            "dng",
            {
                "ConvertToGrayscale": True,
                "GrayMixerRed": 100,
                "GrayMixerOrange": -50,
                "GrayMixerYellow": 50,
                "GrayMixerGreen": -50,
                "GrayMixerAqua": 100,
                "GrayMixerBlue": -100,
                "GrayMixerPurple": 50,
                "GrayMixerMagenta": -50,
            },
            BASE_EXPORT,
        )

        # Detail, effects, and optics.
        detail_rows = [
            ("detail-texture-plus50", "detail/texture/+50", "slanted_edge_tone", {"Texture": 50}),
            ("detail-texture-minus50", "detail/texture/-50", "slanted_edge_tone", {"Texture": -50}),
            ("detail-clarity-plus50", "detail/clarity/+50", "slanted_edge_tone", {"Clarity2012": 50}),
            ("detail-clarity-minus50", "detail/clarity/-50", "slanted_edge_tone", {"Clarity2012": -50}),
            ("detail-dehaze-plus50", "detail/dehaze/+50", "colorchecker24", {"Dehaze": 50}),
            ("detail-dehaze-minus50", "detail/dehaze/-50", "colorchecker24", {"Dehaze": -50}),
            (
                "detail-sharpen-fine",
                "detail/sharpen",
                "slanted_edge_tone",
                {"Sharpness": 60, "SharpenRadius": 1.0, "SharpenDetail": 50, "SharpenEdgeMasking": 0},
            ),
            (
                "detail-sharpen-mask-slanted",
                "detail/sharpen-mask",
                "slanted_edge_tone",
                {"Sharpness": 80, "SharpenRadius": 1.5, "SharpenDetail": 60, "SharpenEdgeMasking": 80},
            ),
            (
                "detail-noise-luminance",
                "detail/noise-reduction/luminance",
                "noise_field",
                {"LuminanceSmoothing": 70, "LuminanceNoiseReductionDetail": 30, "LuminanceNoiseReductionContrast": 0},
            ),
            (
                "detail-noise-color",
                "detail/noise-reduction/color",
                "noise_field",
                {"ColorNoiseReduction": 70, "ColorNoiseReductionDetail": 30, "ColorNoiseReductionSmoothness": 50},
            ),
            (
                "effects-grain-neutral",
                "effects/grain",
                "neutral_ramp",
                {"GrainAmount": 50, "GrainSize": 30, "GrainFrequency": 45},
            ),
            (
                "effects-vignette-neutral",
                "effects/vignette",
                "neutral_ramp",
                {"PostCropVignetteAmount": -50, "PostCropVignetteMidpoint": 40, "PostCropVignetteFeather": 70, "PostCropVignetteRoundness": 20, "PostCropVignetteStyle": 1, "PostCropVignetteHighlightContrast": 25},
            ),
            (
                "optics-lens-manual-grid",
                "optics/lens-manual",
                "geometry_grid",
                {"LensManualDistortionAmount": 25, "VignetteAmount": -25, "VignetteMidpoint": 40},
            ),
            (
                "optics-perspective-grid",
                "optics/perspective",
                "geometry_grid",
                {"PerspectiveVertical": 20, "PerspectiveHorizontal": -10, "PerspectiveRotate": 5, "PerspectiveScale": 105},
            ),
            (
                "optics-defringe-colorchecker",
                "optics/defringe",
                "colorchecker24",
                {"AutoLateralCA": 1, "DefringePurpleAmount": 50, "DefringePurpleHueLo": 30, "DefringePurpleHueHi": 70, "DefringeGreenAmount": 50, "DefringeGreenHueLo": 40, "DefringeGreenHueHi": 60},
            ),
        ]
        for row_id, cell, probe, develop in detail_rows:
            self.add(row_id, cell, probe, "dng", develop, BASE_EXPORT)

        # Export matrix rows.
        export_rows = [
            ("export-tiff16-prophoto-zip", "export/tiff16-prophoto-zip", {"LR_format": "TIFF", "LR_export_colorSpace": "ProPhotoRGB", "LR_export_bitDepth": 16, "LR_tiff_compressionMethod": "compressionMethod_ZIP"}, "TIFF", "ProPhotoRGB", 16),
            ("export-tiff16-srgb-none", "export/tiff16-srgb-none", {"LR_format": "TIFF", "LR_export_colorSpace": "sRGB", "LR_export_bitDepth": 16, "LR_tiff_compressionMethod": "compressionMethod_None"}, "TIFF", "sRGB", 16),
            ("export-tiff16-adobe-none", "export/tiff16-adobe-none", {"LR_format": "TIFF", "LR_export_colorSpace": "AdobeRGB", "LR_export_bitDepth": 16, "LR_tiff_compressionMethod": "compressionMethod_None"}, "TIFF", "AdobeRGB", 16),
            ("export-tiff8-prophoto-none", "export/tiff8-prophoto-none", {"LR_format": "TIFF", "LR_export_colorSpace": "ProPhotoRGB", "LR_export_bitDepth": 8, "LR_tiff_compressionMethod": "compressionMethod_None"}, "TIFF", "ProPhotoRGB", 8),
            ("export-tiff8-srgb-none", "export/tiff8-srgb-none", {"LR_format": "TIFF", "LR_export_colorSpace": "sRGB", "LR_export_bitDepth": 8, "LR_tiff_compressionMethod": "compressionMethod_None"}, "TIFF", "sRGB", 8),
            ("export-tiff8-adobe-none", "export/tiff8-adobe-none", {"LR_format": "TIFF", "LR_export_colorSpace": "AdobeRGB", "LR_export_bitDepth": 8, "LR_tiff_compressionMethod": "compressionMethod_None"}, "TIFF", "AdobeRGB", 8),
            ("export-tiff8-prophoto-lzw", "export/tiff8-prophoto-lzw", {"LR_format": "TIFF", "LR_export_colorSpace": "ProPhotoRGB", "LR_export_bitDepth": 8, "LR_tiff_compressionMethod": "compressionMethod_LZW"}, "TIFF", "ProPhotoRGB", 8),
            ("export-tiff8-prophoto-zip", "export/tiff8-prophoto-zip", {"LR_format": "TIFF", "LR_export_colorSpace": "ProPhotoRGB", "LR_export_bitDepth": 8, "LR_tiff_compressionMethod": "compressionMethod_ZIP"}, "TIFF", "ProPhotoRGB", 8),
            ("export-jpeg-srgb-q100", "export/jpeg8-srgb-q100", {"LR_format": "JPEG", "LR_export_colorSpace": "sRGB", "LR_jpeg_quality": 1.0}, "JPEG", "sRGB", 8),
            ("export-jpeg-adobe-q92", "export/jpeg8-adobe-q92", {"LR_format": "JPEG", "LR_export_colorSpace": "AdobeRGB", "LR_jpeg_quality": 0.92}, "JPEG", "AdobeRGB", 8),
            ("export-psd16-prophoto", "export/psd16-prophoto", {"LR_format": "PSD", "LR_export_colorSpace": "ProPhotoRGB", "LR_export_bitDepth": 16}, "PSD", "ProPhotoRGB", 16),
            ("export-psd8-srgb", "export/psd8-srgb", {"LR_format": "PSD", "LR_export_colorSpace": "sRGB", "LR_export_bitDepth": 8}, "PSD", "sRGB", 8),
            ("export-png16-srgb", "export/png16-srgb", {"LR_format": "PNG", "LR_export_colorSpace": "sRGB", "LR_export_bitDepth": 16}, "PNG", "sRGB", 16),
            ("export-dng-preserve", "export/dng-preserve", {"LR_format": "DNG", "LR_DNG_previewSize": "none", "LR_DNG_conversionMethod": "preserveRAW", "LR_DNG_embedRAW": False}, "DNG", "linear-srgb-d65", 16),
            (
                "export-tiff16-resize64",
                "export/tiff16-resize64",
                {"LR_format": "TIFF", "LR_export_colorSpace": "ProPhotoRGB", "LR_export_bitDepth": 16, "LR_tiff_compressionMethod": "compressionMethod_None", "LR_size_doConstrain": True, "LR_size_resizeType": "longEdge", "LR_size_maxWidth": 64, "LR_size_maxHeight": 64, "LR_size_doNotEnlarge": False, "LR_size_units": "pixels", "LR_size_resolution": 72, "LR_size_resolutionUnits": "inch"},
                "TIFF", "ProPhotoRGB", 16,
            ),
            (
                "export-tiff16-outsharp",
                "export/tiff16-outsharp",
                {"LR_format": "TIFF", "LR_export_colorSpace": "ProPhotoRGB", "LR_export_bitDepth": 16, "LR_tiff_compressionMethod": "compressionMethod_None", "LR_outputSharpeningOn": True, "LR_outputSharpeningMedia": "screen", "LR_outputSharpeningLevel": 2},
                "TIFF", "ProPhotoRGB", 16,
            ),
            (
                "export-tiff16-metadata-copyright",
                "export/tiff16-metadata-copyright",
                {"LR_format": "TIFF", "LR_export_colorSpace": "ProPhotoRGB", "LR_export_bitDepth": 16, "LR_tiff_compressionMethod": "compressionMethod_None", "LR_embeddedMetadataOption": "copyrightOnly"},
                "TIFF", "ProPhotoRGB", 16,
            ),
        ]
        for row_id, cell, export, fmt, color_space, bit_depth in export_rows:
            self.add(
                row_id,
                cell,
                "colorchecker24",
                "dng",
                {},
                export,
                output_format=fmt,
                color_space=color_space,
                bit_depth=bit_depth,
            )

        # Unavailable cells recorded with checks.
        unavailable = [
            ("unavailable-levels", "tone/levels", "ACR PV2012 exposes curves and parametric tone controls, not a separate Levels panel.", "Checked getDevelopSettings() keys from Lightroom Classic 15.5.1; no Levels key exists; curves/parametric keys are covered."),
            ("unavailable-point-color", "color/point-color", "Point Color swatches are not accepted through applyDevelopSettings in this build.", "Checked getDevelopSettings() returns PointColors={}; LrDevelopController.addPointColorSwatch is required and was not scripted in the first matrix."),
            ("unavailable-lut", "color/lut", "Lightroom Classic does not expose a generic LUT develop settings key through the SDK.", "Checked applyDevelopSettings keys and LrExportSession settings; LUT import is UI/profile-only or absent."),
            ("unavailable-auto-tone", "tone/auto-tone", "Auto Tone is a controller action, not a develop settings key.", "Checked getDevelopSettings() has no AutoTone key; LrDevelopController.setAutoTone requires active Develop module interaction and was not run in the first matrix."),
            ("unavailable-local-masks", "local/masks", "Local adjustment masks and local corrections are stored as opaque local correction blobs.", "Checked applyDevelopSettings via photo:getDevelopSettings(); local corrections require XMP blob or LrDevelopController mask API not covered by the simple develop table."),
            ("unavailable-local-heal", "local/heal-clone", "Healing/clone spots are not exposed through applyDevelopSettings in this build.", "Checked getDevelopSettings() keys; spot operations are exposed only through LrDevelopController spot APIs."),
            ("unavailable-soft-proof", "proof/soft-proof", "Soft proof preview and paper/ink simulation are UI-only in Lightroom Classic.", "Checked LrExportSession exportSettings and LrDevelopController; no proof destination or simulate-paper export key was found."),
            ("unavailable-hdr-export", "output/hdr", "Lightroom Classic export session has no HDR output format or HDR metadata option in this build.", "Checked LrExportSettings formats TIFF/JPEG/PSD/PNG/DNG/JXL/AVIF and export keys; no 32-bit float or HDR output option was exposed."),
            ("unavailable-pdf", "output/pdf", "PDF layout is app-owned in C-41 and is not a Lightroom Classic export format.", "Checked LrExportSettings formats; PDF is not in the format list."),
            ("unavailable-tiff16-lzw", "export/tiff16-prophoto-lzw", "Lightroom Classic 15.5.1 does not expose 16-bit LZW TIFF compression; the export setting leaves Compression=1 (uncompressed).", "Sent LR_tiff_compressionMethod=compressionMethod_LZW with LR_export_bitDepth=16; output TIFF tag 259 remained 1 while the same setting produced Compression=5 at 8-bit."),
            ("unavailable-tiff-planar", "export/tiff-planar", "Lightroom Classic TIFF export does not expose a planar sample layout option.", "Checked LR tiff export keys in the SDK; only compression and bit depth are exposed; verified output PlanarConfiguration=1 (chunky)."),
            ("unavailable-tiff-float", "export/tiff-float32", "Lightroom Classic TIFF export bit depth is limited to 8 or 16 integer bits in this build.", "Checked SDK export bit-depth property; output SampleFormat=1 unsigned integer."),
            ("unavailable-profile-embed-toggle", "export/profile-embed-toggle", "Lightroom Classic export always embeds the destination profile in the tested formats; no toggle is exposed.", "Checked LrExportSession keys and TIFF output tag 34675 (ICC profile) present for TIFF/PSD; no embed-profile toggle key was found."),
            ("unavailable-glow-bloom", "effects/glow-bloom-halation", "Lightroom Classic does not expose glow, bloom, or halation controls in the PV6 develop panel.", "Checked getDevelopSettings() and SDK develop parameter list; no glow/bloom/halation setting exists."),
        ]
        for row_id, cell, reason, check in unavailable:
            self.unavailable(row_id, cell, reason, check)

        return {"schema_version": 1, "build_id": self.build_id, "rows": self.rows}


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--catalog", required=True)
    parser.add_argument("--build-id", default="lightroom-classic-15.5.1-win64")
    parser.add_argument("--output", required=True)
    parser.add_argument("--evidence-dir", required=True)
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    builder = MatrixBuilder(
        Path(args.catalog).resolve(),
        Path(args.output).resolve().parent,
        args.build_id,
        Path(args.evidence_dir).resolve(),
    )
    matrix = builder.build()
    out = Path(args.output)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(strict_json.canonical_bytes(matrix) + b"\n")
    print(f"wrote {len(matrix['rows'])} rows to {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
