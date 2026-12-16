#!/usr/bin/env python3
"""Compare clean-room PV6 outputs with approved reference fixture metrics.

The module is public tooling for the numeric contract in
``reference/pv6-reference.md``. It never opens the restricted reference store;
callers pass an approved metrics report, an approved fixture manifest, and a
clean-room output path. The reference role can run the same CLI against a
restricted output path without changing the metrics code.

Supported comparisons:

* ColorChecker patch error with CIEDE2000 mean and maximum limits;
* neutral-ramp tone error in exposure stops;
* ramp and hue-ramp adjacent-step mean/max and distinct level statistics;
* hue and chroma shifts from Lab samples;
* aligned luminance and chroma differences between equal-size images.

The metrics report format matches ``reference_metrics.build_report``. A fixture
manifest is strict JSON with ``schema_version`` 1, ``probe``, optional
``row_id`` and ``color_space``, reference metrics (inline or a path), optional
``reference_image_path``, optional ``tolerances`` and ``edge_exceptions``.
"""

from __future__ import annotations

import argparse
import math
import re
import sys
from pathlib import Path
from typing import Any, Mapping, Sequence

try:
    from . import reference_metrics, strict_json
except ImportError:  # Running as a script from reference/harness.
    import reference_metrics  # type: ignore[no-redef]
    import strict_json  # type: ignore[no-redef]

SCHEMA_VERSION = 1

DEFAULT_LIMITS: dict[str, float] = {
    "patch_delta_e_mean": 2.0,
    "patch_delta_e_max": 4.0,
    "tone_stop_mean": 0.10,
    "tone_stop_max": 0.25,
    "ramp_mean_step": 0.25,
    "ramp_max_step": 2.0,
    "hue_shift_mean_deg": 1.0,
    "hue_shift_max_deg": 3.0,
    "chroma_shift_mean_percent": 2.0,
    "aligned_luma_mean_abs": 1.5,
    "aligned_chroma_mean_abs": 1.5,
}

PATCH_PROBES = frozenset({"colorchecker24", "saturated_primaries", "near_neutrals"})
TONE_PROBES = frozenset(
    {
        "neutral_ramp",
        "low_amplitude_ramp",
        "highlight_shoulder_ramp",
        "shadow_toe_ramp",
    }
)
HUE_CHROMA_PROBES = frozenset(
    {"hue_ramp", "colorchecker24", "saturated_primaries", "near_neutrals"}
)
DETAIL_NOISE_PROBES = frozenset(
    {
        "noise_field",
        "fine_lines",
        "checkerboard",
        "slanted_edge",
        "slanted_edge_tone",
        "siemens_star",
    }
)

# Profile definitions: decode encoded RGB to linear RGB, linear RGB to XYZ,
# and the profile reference white for CIELAB.
_PROFILES: dict[str, dict[str, Any]] = {
    "srgb": {
        "decoder": "srgb",
        "matrix": (
            (0.4124564, 0.3575761, 0.1804375),
            (0.2126729, 0.7151522, 0.0721750),
            (0.0193339, 0.1191920, 0.9503041),
        ),
        "white": (0.95047, 1.0, 1.08883),
    },
    "adobe-rgb": {
        "decoder": "adobe",
        "matrix": (
            (0.5767309, 0.1855540, 0.1881852),
            (0.2973769, 0.6273491, 0.0752741),
            (0.0270343, 0.0706872, 0.9911085),
        ),
        "white": (0.95047, 1.0, 1.08883),
    },
    "prophoto-rgb": {
        "decoder": "prophoto",
        "matrix": (
            (0.7976749, 0.1351917, 0.0313534),
            (0.2880402, 0.7118741, 0.0000857),
            (0.0, 0.0, 0.8252100),
        ),
        "white": (0.96422, 1.0, 0.82521),
    },
}

_COLOR_SPACE_ALIASES = {
    "srgb": "srgb",
    "srgbiec6196621": "srgb",
    "adobergb": "adobe-rgb",
    "adobergb1998": "adobe-rgb",
    "adobe": "adobe-rgb",
    "adobe-rgb": "adobe-rgb",
    "prophoto": "prophoto-rgb",
    "prophotorgb": "prophoto-rgb",
    "prophoto-rgb": "prophoto-rgb",
    "romm": "prophoto-rgb",
    "rommrgb": "prophoto-rgb",
}


class ComparisonError(ValueError):
    """Raised when comparison inputs are malformed or incompatible."""


def normalize_color_space(name: str) -> str:
    if not isinstance(name, str):
        raise ComparisonError("color_space must be a string")
    token = re.sub(r"[^a-z0-9-]", "", name.strip().lower())
    canonical = _COLOR_SPACE_ALIASES.get(token) or _COLOR_SPACE_ALIASES.get(
        token.replace("-", "")
    )
    if canonical is None:
        raise ComparisonError(f"unsupported color space: {name!r}")
    return canonical


def _decode_srgb(value: float) -> float:
    if value <= 0.04045:
        return value / 12.92
    return ((value + 0.055) / 1.055) ** 2.4


def _decode_adobe(value: float) -> float:
    return value**2.19921875


def _decode_prophoto(value: float) -> float:
    if value <= 16.0 / 512.0:
        return value / 16.0
    return value**1.8


def _decode_component(decoder: str, value: float) -> float:
    if decoder == "srgb":
        return _decode_srgb(value)
    if decoder == "adobe":
        return _decode_adobe(value)
    if decoder == "prophoto":
        return _decode_prophoto(value)
    raise ComparisonError(f"unknown transfer decoder: {decoder}")


def _max_code(bit_depth: int) -> int:
    if bit_depth == 8:
        return 255
    if bit_depth == 16:
        return 65535
    raise ComparisonError(f"unsupported bit depth: {bit_depth}")


def rgb_to_linear(rgb: Sequence[float], color_space: str = "srgb", bit_depth: int = 16) -> tuple[float, float, float]:
    if len(rgb) < 3:
        raise ComparisonError("RGB samples need at least three channels")
    space = normalize_color_space(color_space)
    maximum = float(_max_code(bit_depth))
    decoder = _PROFILES[space]["decoder"]
    values = []
    for index in range(3):
        raw = rgb[index]
        if isinstance(raw, bool) or not isinstance(raw, (int, float)) or not math.isfinite(raw):
            raise ComparisonError(f"RGB sample channel {index} is not finite")
        normalized = float(raw) / maximum
        if normalized < 0.0 or normalized > 1.0:
            raise ComparisonError(
                f"RGB sample channel {index} {raw} is outside 0..{maximum}"
            )
        values.append(_decode_component(decoder, normalized))
    return values[0], values[1], values[2]


def rgb16_to_xyz(
    rgb: Sequence[float], color_space: str = "srgb", bit_depth: int = 16
) -> tuple[float, float, float]:
    space = normalize_color_space(color_space)
    linear = rgb_to_linear(rgb, space, bit_depth)
    matrix = _PROFILES[space]["matrix"]
    return tuple(
        sum(row[index] * linear[index] for index in range(3)) for row in matrix
    )  # type: ignore[return-value]


def xyz_to_lab(
    xyz: Sequence[float], white: Sequence[float]
) -> tuple[float, float, float]:
    epsilon = (6.0 / 29.0) ** 3

    def f(value: float) -> float:
        if value > epsilon:
            return math.cbrt(value)
        return value / (3.0 * (6.0 / 29.0) ** 2) + 4.0 / 29.0

    fx = f(xyz[0] / white[0])
    fy = f(xyz[1] / white[1])
    fz = f(xyz[2] / white[2])
    return 116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)


def rgb16_to_lab(
    rgb: Sequence[float], color_space: str = "srgb", bit_depth: int = 16
) -> tuple[float, float, float]:
    space = normalize_color_space(color_space)
    xyz = rgb16_to_xyz(rgb, space, bit_depth)
    return xyz_to_lab(xyz, _PROFILES[space]["white"])


def lab_to_lch(lab: Sequence[float]) -> tuple[float, float, float]:
    lightness, a, b = lab
    chroma = math.hypot(a, b)
    hue = math.degrees(math.atan2(b, a)) % 360.0
    return lightness, chroma, hue


def delta_e_2000(lab1: Sequence[float], lab2: Sequence[float]) -> float:
    """Return CIEDE2000 with kL = kC = kH = 1."""
    if len(lab1) < 3 or len(lab2) < 3:
        raise ComparisonError("Lab values need three components")
    for label, lab in (("lab1", lab1), ("lab2", lab2)):
        for component in lab[:3]:
            if not isinstance(component, (int, float)) or not math.isfinite(component):
                raise ComparisonError(f"{label} contains a non-finite value")
    l1, a1, b1 = (float(v) for v in lab1[:3])
    l2, a2, b2 = (float(v) for v in lab2[:3])

    c1 = math.hypot(a1, b1)
    c2 = math.hypot(a2, b2)
    c_bar = (c1 + c2) / 2.0
    c_bar7 = c_bar**7
    g = 0.5 * (1.0 - math.sqrt(c_bar7 / (c_bar7 + 25.0**7)))
    a1p = (1.0 + g) * a1
    a2p = (1.0 + g) * a2
    c1p = math.hypot(a1p, b1)
    c2p = math.hypot(a2p, b2)

    def hue_angle(b: float, a: float) -> float:
        if a == 0.0 and b == 0.0:
            return 0.0
        return math.degrees(math.atan2(b, a)) % 360.0

    h1p = hue_angle(b1, a1p)
    h2p = hue_angle(b2, a2p)

    delta_lp = l2 - l1
    delta_cp = c2p - c1p
    if c1p * c2p == 0.0:
        delta_hp = 0.0
    elif abs(h2p - h1p) <= 180.0:
        delta_hp = h2p - h1p
    elif h2p - h1p > 180.0:
        delta_hp = h2p - h1p - 360.0
    else:
        delta_hp = h2p - h1p + 360.0
    delta_big_hp = 2.0 * math.sqrt(c1p * c2p) * math.sin(
        math.radians(delta_hp / 2.0)
    )

    l_bar = (l1 + l2) / 2.0
    c_bar_p = (c1p + c2p) / 2.0
    if c1p * c2p == 0.0:
        h_bar_p = h1p + h2p
    elif abs(h1p - h2p) <= 180.0:
        h_bar_p = (h1p + h2p) / 2.0
    elif h1p + h2p < 360.0:
        h_bar_p = (h1p + h2p + 360.0) / 2.0
    else:
        h_bar_p = (h1p + h2p - 360.0) / 2.0

    t = (
        1.0
        - 0.17 * math.cos(math.radians(h_bar_p - 30.0))
        + 0.24 * math.cos(math.radians(2.0 * h_bar_p))
        + 0.32 * math.cos(math.radians(3.0 * h_bar_p + 6.0))
        - 0.20 * math.cos(math.radians(4.0 * h_bar_p - 63.0))
    )
    delta_theta = 30.0 * math.exp(-(((h_bar_p - 275.0) / 25.0) ** 2))
    c_bar_p7 = c_bar_p**7
    r_c = 2.0 * math.sqrt(c_bar_p7 / (c_bar_p7 + 25.0**7))
    s_l = 1.0 + (
        0.015 * (l_bar - 50.0) ** 2 / math.sqrt(20.0 + (l_bar - 50.0) ** 2)
    )
    s_c = 1.0 + 0.045 * c_bar_p
    s_h = 1.0 + 0.015 * c_bar_p * t
    r_t = -math.sin(math.radians(2.0 * delta_theta)) * r_c
    term_l = delta_lp / s_l
    term_c = delta_cp / s_c
    term_h = delta_big_hp / s_h
    return math.sqrt(
        term_l * term_l
        + term_c * term_c
        + term_h * term_h
        + r_t * term_c * term_h
    )


def _resolve_limits(overrides: Mapping[str, Any] | None) -> dict[str, float]:
    limits = dict(DEFAULT_LIMITS)
    if overrides is None:
        return limits
    if not isinstance(overrides, Mapping):
        raise ComparisonError("tolerances must be a JSON object")
    for key, value in overrides.items():
        if key not in limits:
            raise ComparisonError(f"unknown tolerance: {key!r}")
        if isinstance(value, bool) or not isinstance(value, (int, float)):
            raise ComparisonError(f"tolerance {key!r} must be a number")
        number = float(value)
        if not math.isfinite(number) or number < 0.0:
            raise ComparisonError(f"tolerance {key!r} must be finite and non-negative")
        limits[key] = number
    return limits


def _check_result(
    *,
    applicable: bool,
    passed: bool = False,
    skipped_reason: str | None = None,
    **fields: Any,
) -> dict[str, Any]:
    if not applicable:
        result: dict[str, Any] = {"applicable": False}
        if skipped_reason:
            result["reason"] = skipped_reason
        return result
    result = {"applicable": True, "passed": bool(passed)}
    if not passed and skipped_reason:
        result["reason"] = skipped_reason
    result.update(fields)
    return result


def _normalize_samples(samples: Any, label: str) -> list[list[float]]:
    if not isinstance(samples, list) or not samples:
        raise ComparisonError(f"{label} must be a non-empty sample list")
    normalized: list[list[float]] = []
    for index, sample in enumerate(samples):
        if not isinstance(sample, (list, tuple)) or len(sample) < 3:
            raise ComparisonError(f"{label}[{index}] must have three channels")
        values = []
        for channel, value in enumerate(sample[:3]):
            if isinstance(value, bool) or not isinstance(value, (int, float)):
                raise ComparisonError(
                    f"{label}[{index}][{channel}] must be a number"
                )
            number = float(value)
            if not math.isfinite(number):
                raise ComparisonError(
                    f"{label}[{index}][{channel}] must be finite"
                )
            values.append(number)
        normalized.append(values)
    return normalized


def compare_patches(
    reference_patches: Sequence[Sequence[float]],
    candidate_patches: Sequence[Sequence[float]],
    *,
    color_space: str,
    bit_depth: int,
    limits: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    resolved = _resolve_limits(limits)
    reference = _normalize_samples(list(reference_patches), "reference_patches")
    candidate = _normalize_samples(list(candidate_patches), "candidate_patches")
    if len(reference) != len(candidate):
        raise ComparisonError(
            f"patch count mismatch: reference {len(reference)}, candidate {len(candidate)}"
        )
    errors = []
    for ref_patch, cand_patch in zip(reference, candidate):
        ref_lab = rgb16_to_lab(ref_patch, color_space, bit_depth)
        cand_lab = rgb16_to_lab(cand_patch, color_space, bit_depth)
        errors.append(delta_e_2000(ref_lab, cand_lab))
    mean_error = sum(errors) / len(errors)
    max_error = max(errors)
    passed = (
        mean_error <= resolved["patch_delta_e_mean"]
        and max_error <= resolved["patch_delta_e_max"]
    )
    return _check_result(
        applicable=True,
        passed=passed,
        delta_e2000_mean=mean_error,
        delta_e2000_max=max_error,
        patch_count=len(errors),
        per_patch=[round(value, 9) for value in errors],
        limits={
            "mean": resolved["patch_delta_e_mean"],
            "max": resolved["patch_delta_e_max"],
        },
    )


def _luminance(rgb: Sequence[float], color_space: str, bit_depth: int, floor: float) -> float:
    _, y, _ = rgb16_to_xyz(rgb, color_space, bit_depth)
    return max(y, floor)


def compare_tone(
    reference_samples: Sequence[Sequence[float]],
    candidate_samples: Sequence[Sequence[float]],
    *,
    color_space: str,
    bit_depth: int,
    limits: Mapping[str, Any] | None = None,
    floor: float = 1.0e-6,
) -> dict[str, Any]:
    resolved = _resolve_limits(limits)
    reference = _normalize_samples(list(reference_samples), "reference_samples")
    candidate = _normalize_samples(list(candidate_samples), "candidate_samples")
    if len(reference) != len(candidate):
        raise ComparisonError(
            f"tone sample count mismatch: reference {len(reference)}, candidate {len(candidate)}"
        )
    if not math.isfinite(floor) or floor <= 0.0:
        raise ComparisonError("tone floor must be finite and positive")
    errors = []
    for ref_sample, cand_sample in zip(reference, candidate):
        ref_luma = _luminance(ref_sample, color_space, bit_depth, floor)
        cand_luma = _luminance(cand_sample, color_space, bit_depth, floor)
        errors.append(abs(math.log2(cand_luma / ref_luma)))
    mean_error = sum(errors) / len(errors)
    max_error = max(errors)
    passed = (
        mean_error <= resolved["tone_stop_mean"]
        and max_error <= resolved["tone_stop_max"]
    )
    return _check_result(
        applicable=True,
        passed=passed,
        stop_error_mean=mean_error,
        stop_error_max=max_error,
        sample_count=len(errors),
        per_sample_stops=[round(value, 9) for value in errors],
        limits={
            "mean": resolved["tone_stop_mean"],
            "max": resolved["tone_stop_max"],
        },
    )


def compare_ramp_stats(
    reference_metrics: Mapping[str, Any],
    candidate_metrics: Mapping[str, Any],
    *,
    bit_depth: int,
    limits: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    resolved = _resolve_limits(limits)
    keys = ("mean_full_row_step", "max_full_row_step", "distinct_full_row_levels")
    if any(key not in reference_metrics or key not in candidate_metrics for key in keys):
        return _check_result(
            applicable=False,
            skipped_reason="metrics do not contain ramp step statistics",
        )
    ref_mean = float(reference_metrics["mean_full_row_step"])
    cand_mean = float(candidate_metrics["mean_full_row_step"])
    ref_max = float(reference_metrics["max_full_row_step"])
    cand_max = float(candidate_metrics["max_full_row_step"])
    ref_distinct = int(reference_metrics["distinct_full_row_levels"])
    cand_distinct = int(candidate_metrics["distinct_full_row_levels"])
    mean_delta = abs(cand_mean - ref_mean)
    max_delta = abs(cand_max - ref_max)
    distinct_delta = cand_distinct - ref_distinct
    passed = (
        mean_delta <= resolved["ramp_mean_step"]
        and max_delta <= resolved["ramp_max_step"]
    )
    result = _check_result(
        applicable=True,
        passed=passed,
        mean_step_delta=mean_delta,
        max_step_delta=max_delta,
        distinct_levels_delta=distinct_delta,
        reference={
            "mean_step": ref_mean,
            "max_step": ref_max,
            "distinct_levels": ref_distinct,
        },
        candidate={
            "mean_step": cand_mean,
            "max_step": cand_max,
            "distinct_levels": cand_distinct,
        },
        limits={
            "mean_step": resolved["ramp_mean_step"],
            "max_step": resolved["ramp_max_step"],
        },
    )
    ref_channels = reference_metrics.get("channels")
    cand_channels = candidate_metrics.get("channels")
    if isinstance(ref_channels, list) and isinstance(cand_channels, list) and len(ref_channels) == len(cand_channels):
        channel_deltas = []
        for ref_channel, cand_channel in zip(ref_channels, cand_channels):
            if not isinstance(ref_channel, Mapping) or not isinstance(cand_channel, Mapping):
                channel_deltas = []
                break
            try:
                channel_deltas.append(
                    {
                        "mean_step_delta": abs(
                            float(cand_channel["mean_step"])
                            - float(ref_channel["mean_step"])
                        ),
                        "max_step_delta": abs(
                            float(cand_channel["max_step"])
                            - float(ref_channel["max_step"])
                        ),
                        "distinct_levels_delta": int(
                            cand_channel["distinct_levels"]
                        )
                        - int(ref_channel["distinct_levels"]),
                    }
                )
            except (KeyError, TypeError, ValueError):
                channel_deltas = []
                break
        if channel_deltas:
            result["channels"] = channel_deltas
    result["bit_depth"] = bit_depth
    return result


def _hue_delta(candidate_hue: float, reference_hue: float) -> float:
    difference = (candidate_hue - reference_hue + 180.0) % 360.0 - 180.0
    return abs(difference)


def compare_hue_chroma(
    reference_samples: Sequence[Sequence[float]],
    candidate_samples: Sequence[Sequence[float]],
    *,
    color_space: str,
    bit_depth: int,
    limits: Mapping[str, Any] | None = None,
    min_chroma: float = 1.0,
) -> dict[str, Any]:
    resolved = _resolve_limits(limits)
    reference = _normalize_samples(list(reference_samples), "reference_samples")
    candidate = _normalize_samples(list(candidate_samples), "candidate_samples")
    if len(reference) != len(candidate):
        raise ComparisonError(
            f"hue/chroma sample count mismatch: reference {len(reference)}, candidate {len(candidate)}"
        )
    if not math.isfinite(min_chroma) or min_chroma < 0.0:
        raise ComparisonError("min_chroma must be finite and non-negative")
    hue_errors: list[float] = []
    chroma_errors: list[float] = []
    for ref_sample, cand_sample in zip(reference, candidate):
        ref_lch = lab_to_lch(rgb16_to_lab(ref_sample, color_space, bit_depth))
        cand_lch = lab_to_lch(rgb16_to_lab(cand_sample, color_space, bit_depth))
        ref_chroma = ref_lch[1]
        cand_chroma = cand_lch[1]
        if max(ref_chroma, cand_chroma) < min_chroma:
            continue
        hue_errors.append(_hue_delta(cand_lch[2], ref_lch[2]))
        chroma_errors.append(
            abs(cand_chroma - ref_chroma) / max(ref_chroma, 1.0e-9) * 100.0
        )
    if not hue_errors:
        return _check_result(
            applicable=False,
            skipped_reason="all samples are near-neutral below min_chroma",
        )
    hue_mean = sum(hue_errors) / len(hue_errors)
    hue_max = max(hue_errors)
    chroma_mean = sum(chroma_errors) / len(chroma_errors)
    passed = (
        hue_mean <= resolved["hue_shift_mean_deg"]
        and hue_max <= resolved["hue_shift_max_deg"]
        and chroma_mean <= resolved["chroma_shift_mean_percent"]
    )
    return _check_result(
        applicable=True,
        passed=passed,
        hue_shift_mean_deg=hue_mean,
        hue_shift_max_deg=hue_max,
        chroma_shift_mean_percent=chroma_mean,
        chroma_shift_max_percent=max(chroma_errors),
        sample_count=len(hue_errors),
        limits={
            "hue_mean_deg": resolved["hue_shift_mean_deg"],
            "hue_max_deg": resolved["hue_shift_max_deg"],
            "chroma_mean_percent": resolved["chroma_shift_mean_percent"],
        },
    )


def _scaled_pixels(path: Path) -> tuple[int, int, int, list[tuple[float, float, float]]]:
    header = reference_metrics.read_image_header(path)
    if "_pixels" not in header:
        raise ComparisonError(f"image pixels are not readable: {path}")
    width, height, bit_depth, samples, pixels = header["_pixels"]
    if samples < 3:
        raise ComparisonError(f"image needs at least three samples per pixel: {path}")
    if bit_depth not in (8, 16):
        raise ComparisonError(f"image bit depth {bit_depth} is unsupported: {path}")
    iterator = reference_metrics.sample_pixels(
        pixels, width, height, bit_depth, samples
    )
    if bit_depth == 8:
        scale = 257.0
    else:
        scale = 1.0
    values: list[tuple[float, float, float]] = []
    for y in range(height):
        for x in range(width):
            pixel = iterator(x, y)
            values.append(
                (
                    float(pixel[0]) * scale,
                    float(pixel[1]) * scale,
                    float(pixel[2]) * scale,
                )
            )
    return width, height, bit_depth, values


def _validate_edge_exceptions(
    exceptions: Any, width: int, height: int
) -> list[dict[str, Any]]:
    if exceptions is None:
        return []
    if not isinstance(exceptions, list):
        raise ComparisonError("edge_exceptions must be a list")
    validated: list[dict[str, Any]] = []
    for index, item in enumerate(exceptions):
        if not isinstance(item, Mapping):
            raise ComparisonError(f"edge_exceptions[{index}] must be an object")
        for key in ("x", "y", "width", "height"):
            value = item.get(key)
            if isinstance(value, bool) or not isinstance(value, int) or value < 0:
                raise ComparisonError(
                    f"edge_exceptions[{index}].{key} must be a non-negative integer"
                )
        x = int(item["x"])
        y = int(item["y"])
        w = int(item["width"])
        h = int(item["height"])
        if w == 0 or h == 0:
            raise ComparisonError(
                f"edge_exceptions[{index}] width and height must be positive"
            )
        if x >= width or y >= height:
            raise ComparisonError(
                f"edge_exceptions[{index}] lies outside the image"
            )
        reason = item.get("reason", "")
        if not isinstance(reason, str):
            raise ComparisonError(f"edge_exceptions[{index}].reason must be a string")
        validated.append(
            {
                "x": x,
                "y": y,
                "width": min(w, width - x),
                "height": min(h, height - y),
                "reason": reason,
            }
        )
    return validated


def _in_exceptions(
    x: int,
    y: int,
    exceptions: Sequence[Mapping[str, Any]],
) -> bool:
    for item in exceptions:
        if (
            item["x"] <= x < item["x"] + item["width"]
            and item["y"] <= y < item["y"] + item["height"]
        ):
            return True
    return False


def compare_aligned_images(
    reference_image: str | Path,
    candidate_image: str | Path,
    *,
    limits: Mapping[str, Any] | None = None,
    edge_exceptions: Sequence[Mapping[str, Any]] | None = None,
) -> dict[str, Any]:
    resolved = _resolve_limits(limits)
    ref_width, ref_height, ref_depth, ref_values = _scaled_pixels(Path(reference_image))
    cand_width, cand_height, cand_depth, cand_values = _scaled_pixels(Path(candidate_image))
    if (ref_width, ref_height) != (cand_width, cand_height):
        raise ComparisonError(
            "aligned image sizes differ: "
            f"reference {ref_width}x{ref_height}, candidate {cand_width}x{cand_height}"
        )
    if ref_depth != cand_depth:
        raise ComparisonError(
            f"aligned image bit depths differ: reference {ref_depth}, candidate {cand_depth}"
        )
    exceptions = _validate_edge_exceptions(
        list(edge_exceptions) if edge_exceptions is not None else None,
        ref_width,
        ref_height,
    )
    luma_sum = 0.0
    luma_max = 0.0
    chroma_sum = 0.0
    chroma_max = 0.0
    compared = 0
    excluded = 0
    for y in range(ref_height):
        for x in range(ref_width):
            if _in_exceptions(x, y, exceptions):
                excluded += 1
                continue
            index = y * ref_width + x
            ref_r, ref_g, ref_b = ref_values[index]
            cand_r, cand_g, cand_b = cand_values[index]
            ref_luma = 0.2126 * ref_r + 0.7152 * ref_g + 0.0722 * ref_b
            cand_luma = 0.2126 * cand_r + 0.7152 * cand_g + 0.0722 * cand_b
            luma_diff = abs(cand_luma - ref_luma)
            ref_cb = (ref_b - ref_luma) / 1.8556
            ref_cr = (ref_r - ref_luma) / 1.5748
            cand_cb = (cand_b - cand_luma) / 1.8556
            cand_cr = (cand_r - cand_luma) / 1.5748
            chroma_diff_cb = abs(cand_cb - ref_cb)
            chroma_diff_cr = abs(cand_cr - ref_cr)
            chroma_diff = max(chroma_diff_cb, chroma_diff_cr)
            luma_sum += luma_diff
            luma_max = max(luma_max, luma_diff)
            chroma_sum += chroma_diff_cb + chroma_diff_cr
            chroma_max = max(chroma_max, chroma_diff_cb, chroma_diff_cr)
            compared += 1
    if compared == 0:
        return _check_result(
            applicable=False,
            skipped_reason="all pixels were excluded by edge_exceptions",
            edge_exceptions=exceptions,
        )
    luma_mean = luma_sum / compared
    chroma_mean = chroma_sum / (2.0 * compared)
    passed = (
        luma_mean <= resolved["aligned_luma_mean_abs"]
        and chroma_mean <= resolved["aligned_chroma_mean_abs"]
    )
    return _check_result(
        applicable=True,
        passed=passed,
        luma_mean_abs=luma_mean,
        luma_max_abs=luma_max,
        chroma_mean_abs=chroma_mean,
        chroma_max_abs=chroma_max,
        compared_pixels=compared,
        excluded_pixels=excluded,
        edge_exceptions=exceptions,
        limits={
            "luma_mean_abs": resolved["aligned_luma_mean_abs"],
            "chroma_mean_abs": resolved["aligned_chroma_mean_abs"],
        },
    )


def candidate_metrics_for_image(
    candidate_path: str | Path,
    probe: str,
    catalog_entry: Mapping[str, Any],
) -> tuple[dict[str, Any], int]:
    header = reference_metrics.read_image_header(Path(candidate_path))
    metrics = reference_metrics.sample_metrics(probe, dict(catalog_entry), header)
    if metrics is None:
        raise ComparisonError(
            f"candidate image does not provide metrics for probe {probe!r}: {candidate_path}"
        )
    bit_depth = header.get("bit_depth")
    if not isinstance(bit_depth, int):
        raise ComparisonError(f"candidate image bit depth is unknown: {candidate_path}")
    return metrics, bit_depth


def compare_probe_metrics(
    reference_metrics_object: Mapping[str, Any],
    candidate_metrics_object: Mapping[str, Any],
    *,
    probe: str,
    color_space: str = "srgb",
    bit_depth: int | None = None,
    limits: Mapping[str, Any] | None = None,
    reference_image: str | Path | None = None,
    candidate_image: str | Path | None = None,
    edge_exceptions: Sequence[Mapping[str, Any]] | None = None,
    row_id: str | None = None,
) -> dict[str, Any]:
    space = normalize_color_space(color_space)
    resolved_limits = _resolve_limits(limits)
    depths = []
    for label, metrics in (
        ("reference", reference_metrics_object),
        ("candidate", candidate_metrics_object),
    ):
        value = metrics.get("bit_depth")
        if isinstance(value, int) and not isinstance(value, bool):
            depths.append((label, value))
        elif bit_depth is None:
            raise ComparisonError(
                f"{label} metrics do not include bit_depth; pass bit_depth explicitly"
            )
    if bit_depth is not None:
        if bit_depth not in (8, 16):
            raise ComparisonError(f"unsupported bit depth: {bit_depth}")
        for label, value in depths:
            if value != bit_depth:
                raise ComparisonError(
                    f"{label} metrics bit depth {value} does not match requested {bit_depth}"
                )
        depth = bit_depth
    else:
        depth = depths[0][1]
        for label, value in depths[1:]:
            if value != depth:
                raise ComparisonError(
                    f"{label} metrics bit depth {value} does not match reference {depth}"
                )
    checks: dict[str, Any] = {}

    if probe in PATCH_PROBES and "patch_rgb16" in reference_metrics_object and "patch_rgb16" in candidate_metrics_object:
        checks["patch"] = compare_patches(
            reference_metrics_object["patch_rgb16"],
            candidate_metrics_object["patch_rgb16"],
            color_space=space,
            bit_depth=depth,
            limits=resolved_limits,
        )
    else:
        checks["patch"] = _check_result(
            applicable=False,
            skipped_reason="probe metrics do not include color patch samples",
        )

    if probe in TONE_PROBES and "samples_rgb16" in reference_metrics_object and "samples_rgb16" in candidate_metrics_object:
        checks["tone"] = compare_tone(
            reference_metrics_object["samples_rgb16"],
            candidate_metrics_object["samples_rgb16"],
            color_space=space,
            bit_depth=depth,
            limits=resolved_limits,
        )
    else:
        checks["tone"] = _check_result(
            applicable=False,
            skipped_reason="probe is not a neutral ramp with tone samples",
        )

    checks["ramp"] = compare_ramp_stats(
        reference_metrics_object,
        candidate_metrics_object,
        bit_depth=depth,
        limits=resolved_limits,
    )

    color_samples_ref = None
    color_samples_cand = None
    for key in ("patch_rgb16", "samples_rgb16"):
        if key in reference_metrics_object and key in candidate_metrics_object:
            color_samples_ref = reference_metrics_object[key]
            color_samples_cand = candidate_metrics_object[key]
            break
    if probe in HUE_CHROMA_PROBES and color_samples_ref is not None and color_samples_cand is not None:
        checks["hue_chroma"] = compare_hue_chroma(
            color_samples_ref,
            color_samples_cand,
            color_space=space,
            bit_depth=depth,
            limits=resolved_limits,
        )
    else:
        checks["hue_chroma"] = _check_result(
            applicable=False,
            skipped_reason="probe is not a hue or color probe with RGB samples",
        )

    if (
        (probe in DETAIL_NOISE_PROBES or reference_image is not None or candidate_image is not None)
        and reference_image is not None
        and candidate_image is not None
    ):
        checks["aligned"] = compare_aligned_images(
            reference_image,
            candidate_image,
            limits=resolved_limits,
            edge_exceptions=edge_exceptions,
        )
    elif probe in DETAIL_NOISE_PROBES:
        checks["aligned"] = _check_result(
            applicable=False,
            skipped_reason="reference and candidate image paths are required for aligned differences",
        )
    else:
        checks["aligned"] = _check_result(
            applicable=False,
            skipped_reason="aligned image comparison is for detail and noise probes",
        )

    failures: list[str] = []
    applicable = 0
    for name, check in checks.items():
        if not check.get("applicable", False):
            continue
        applicable += 1
        if not check.get("passed", False):
            failures.append(name)
    passed = applicable > 0 and not failures
    report: dict[str, Any] = {
        "schema_version": SCHEMA_VERSION,
        "row_id": row_id,
        "probe": probe,
        "color_space": normalize_color_space(color_space),
        "bit_depth": depth,
        "status": "pass" if passed else "fail",
        "passed": passed,
        "checks": checks,
        "failures": failures,
        "tolerances": resolved_limits,
    }
    if applicable == 0:
        report["status_detail"] = "no applicable comparison checks were run"
    return report


def _select_metrics_row(
    data: Any,
    row_id: str | None,
    label: str,
) -> tuple[dict[str, Any], dict[str, Any] | None]:
    if not isinstance(data, Mapping):
        raise ComparisonError(f"{label} must be a JSON object")
    if "rows" not in data:
        metrics = data.get("metrics", data)
        if not isinstance(metrics, Mapping):
            raise ComparisonError(f"{label} metrics must be an object")
        return dict(metrics), None
    rows = data["rows"]
    if not isinstance(rows, list):
        raise ComparisonError(f"{label}.rows must be a list")
    selected: Mapping[str, Any] | None = None
    if row_id is not None:
        for row in rows:
            if isinstance(row, Mapping) and row.get("row_id") == row_id:
                selected = row
                break
        if selected is None:
            raise ComparisonError(f"{label} has no row_id {row_id!r}")
    else:
        if len(rows) != 1:
            raise ComparisonError(
                f"{label} has {len(rows)} rows; pass row_id to choose one"
            )
        if not isinstance(rows[0], Mapping):
            raise ComparisonError(f"{label}.rows[0] must be an object")
        selected = rows[0]
    metrics = selected.get("metrics")
    if not isinstance(metrics, Mapping):
        raise ComparisonError(f"{label} selected row has no metrics object")
    return dict(metrics), dict(selected)


def _resolve_path(value: Any, base_dir: Path, label: str) -> Path:
    if not isinstance(value, str) or not value:
        raise ComparisonError(f"{label} must be a non-empty path string")
    path = Path(value)
    if not path.is_absolute():
        path = base_dir / path
    return path


def _catalog_entry_from(
    *,
    probe: str,
    catalog_path: str | Path | None,
    manifest: Mapping[str, Any],
    base_dir: Path,
) -> dict[str, Any]:
    inline = manifest.get("catalog_entry")
    if inline is not None:
        if not isinstance(inline, Mapping):
            raise ComparisonError("catalog_entry must be an object")
        return dict(inline)
    path: Path | None
    if catalog_path is not None:
        path = Path(catalog_path)
    elif "catalog_path" in manifest:
        path = _resolve_path(manifest["catalog_path"], base_dir, "catalog_path")
    else:
        raise ComparisonError("catalog path is required to read candidate probe metrics")
    catalog = strict_json.load_path(path)
    if not isinstance(catalog, Mapping):
        raise ComparisonError("catalog must be a JSON object")
    probes = catalog.get("probes")
    if not isinstance(probes, Mapping) or probe not in probes or not isinstance(probes[probe], Mapping):
        raise ComparisonError(f"catalog has no probe entry {probe!r}")
    return dict(probes[probe])


def run_comparison(
    reference_data: Any,
    *,
    probe: str,
    candidate_image: str | Path,
    catalog_path: str | Path | None,
    catalog_entry: Mapping[str, Any] | None = None,
    row_id: str | None = None,
    color_space: str = "srgb",
    bit_depth: int | None = None,
    reference_image: str | Path | None = None,
    tolerances: Mapping[str, Any] | None = None,
    edge_exceptions: Sequence[Mapping[str, Any]] | None = None,
    base_dir: Path | None = None,
) -> dict[str, Any]:
    base = base_dir if base_dir is not None else Path.cwd()
    reference_metrics_object, selected_row = _select_metrics_row(
        reference_data, row_id, "reference metrics"
    )
    if row_id is None and selected_row is not None:
        candidate_row_id = selected_row.get("row_id")
        if isinstance(candidate_row_id, str):
            row_id = candidate_row_id
    candidate_path = Path(candidate_image)
    if catalog_entry is None:
        if catalog_path is not None:
            catalog = strict_json.load_path(catalog_path)
            if not isinstance(catalog, Mapping):
                raise ComparisonError("catalog must be a JSON object")
            probes = catalog.get("probes")
            if not isinstance(probes, Mapping) or probe not in probes or not isinstance(probes[probe], Mapping):
                raise ComparisonError(f"catalog has no probe entry {probe!r}")
            catalog_entry = dict(probes[probe])
        else:
            raise ComparisonError("catalog path is required to read candidate probe metrics")
    candidate_metrics_object, detected_depth = candidate_metrics_for_image(
        candidate_path, probe, catalog_entry
    )
    reference_depth = reference_metrics_object.get("bit_depth")
    chosen_depth = bit_depth
    if chosen_depth is None:
        if isinstance(reference_depth, int) and not isinstance(reference_depth, bool):
            chosen_depth = reference_depth
        else:
            chosen_depth = detected_depth
    if chosen_depth != detected_depth:
        raise ComparisonError(
            f"candidate image bit depth {detected_depth} does not match requested {chosen_depth}"
        )
    return compare_probe_metrics(
        reference_metrics_object,
        candidate_metrics_object,
        probe=probe,
        color_space=color_space,
        bit_depth=chosen_depth,
        limits=tolerances,
        reference_image=reference_image,
        candidate_image=candidate_path,
        edge_exceptions=edge_exceptions,
        row_id=row_id,
    )


def compare_manifest(
    manifest_path: str | Path,
    *,
    candidate_path: str | Path | None = None,
    catalog_path: str | Path | None = None,
    tolerance_overrides: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    path = Path(manifest_path)
    manifest = strict_json.load_path(path)
    if not isinstance(manifest, Mapping):
        raise ComparisonError("manifest must be a JSON object")
    if manifest.get("schema_version") != SCHEMA_VERSION:
        raise ComparisonError("manifest schema_version must be 1")
    probe = manifest.get("probe")
    if not isinstance(probe, str) or not probe:
        raise ComparisonError("manifest probe must be a non-empty string")
    base_dir = path.parent
    if candidate_path is None:
        if "candidate_path" not in manifest:
            raise ComparisonError("pass candidate_path or set manifest candidate_path")
        candidate_path = _resolve_path(
            manifest["candidate_path"], base_dir, "candidate_path"
        )
    else:
        candidate_path = Path(candidate_path)
    row_id = manifest.get("row_id")
    if row_id is not None and not isinstance(row_id, str):
        raise ComparisonError("manifest row_id must be a string")
    color_space = manifest.get("color_space", "srgb")
    if not isinstance(color_space, str):
        raise ComparisonError("manifest color_space must be a string")
    bit_depth = manifest.get("bit_depth")
    if bit_depth is not None:
        if isinstance(bit_depth, bool) or not isinstance(bit_depth, int) or bit_depth not in (8, 16):
            raise ComparisonError("manifest bit_depth must be 8 or 16")
    reference_data: Any
    if "reference_metrics_path" in manifest:
        reference_data = strict_json.load_path(
            _resolve_path(manifest["reference_metrics_path"], base_dir, "reference_metrics_path")
        )
    elif "reference_metrics" in manifest:
        inline = manifest["reference_metrics"]
        if isinstance(inline, str):
            reference_data = strict_json.load_path(
                _resolve_path(inline, base_dir, "reference_metrics")
            )
        elif isinstance(inline, Mapping):
            reference_data = dict(inline)
        else:
            raise ComparisonError("manifest reference_metrics must be an object or path")
    elif "metrics" in manifest:
        if not isinstance(manifest["metrics"], Mapping):
            raise ComparisonError("manifest metrics must be an object")
        reference_data = {"metrics": dict(manifest["metrics"])}
    else:
        raise ComparisonError("manifest needs reference_metrics, reference_metrics_path, or metrics")
    reference_image = None
    if "reference_image_path" in manifest:
        reference_image = _resolve_path(
            manifest["reference_image_path"], base_dir, "reference_image_path"
        )
    tolerances = manifest.get("tolerances")
    if tolerances is not None and not isinstance(tolerances, Mapping):
        raise ComparisonError("manifest tolerances must be an object")
    if tolerance_overrides:
        merged_tolerances = dict(tolerances or {})
        merged_tolerances.update(tolerance_overrides)
        tolerances = merged_tolerances
    edge_exceptions = manifest.get("edge_exceptions")
    if edge_exceptions is not None and not isinstance(edge_exceptions, list):
        raise ComparisonError("manifest edge_exceptions must be a list")
    catalog_entry = None
    if "catalog_entry" in manifest:
        if not isinstance(manifest["catalog_entry"], Mapping):
            raise ComparisonError("manifest catalog_entry must be an object")
        catalog_entry = dict(manifest["catalog_entry"])
    resolved_catalog_path = Path(catalog_path) if catalog_path is not None else None
    if resolved_catalog_path is None and "catalog_path" in manifest:
        resolved_catalog_path = _resolve_path(manifest["catalog_path"], base_dir, "catalog_path")
    return run_comparison(
        reference_data,
        probe=probe,
        candidate_image=candidate_path,
        catalog_path=resolved_catalog_path,
        catalog_entry=catalog_entry,
        row_id=row_id,
        color_space=color_space,
        bit_depth=bit_depth,
        reference_image=reference_image,
        tolerances=tolerances,
        edge_exceptions=edge_exceptions,
        base_dir=base_dir,
    )


def _parse_tolerance_overrides(values: Sequence[str] | None) -> dict[str, Any]:
    overrides: dict[str, Any] = {}
    for item in values or []:
        if "=" not in item:
            raise ComparisonError(f"tolerance override must be name=value: {item!r}")
        name, raw = item.split("=", 1)
        name = name.strip()
        if not name:
            raise ComparisonError("tolerance override name is empty")
        try:
            overrides[name] = float(raw)
        except ValueError as exc:
            raise ComparisonError(f"invalid tolerance value for {name!r}: {raw!r}") from exc
    return overrides


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="pv6_compare",
        description=(
            "Compare a clean-room PV6 render against approved reference metrics "
            "or a fixture manifest using the published numeric contract."
        ),
    )
    parser.add_argument("--manifest", help="approved fixture/comparison manifest path")
    parser.add_argument("--reference-metrics", help="reference metrics report path")
    parser.add_argument("--row-id", help="row id to select in a multi-row reference report")
    parser.add_argument("--probe", help="probe id (inferred from the manifest or selected row)")
    parser.add_argument("--candidate", help="clean-room output image path")
    parser.add_argument("--reference-image", help="approved reference image path for aligned diffs")
    parser.add_argument("--catalog", help="public probe catalog path")
    parser.add_argument("--color-space", default=None, help="output profile: sRGB, AdobeRGB, ProPhotoRGB")
    parser.add_argument("--tolerance", action="append", help="override a tolerance as name=value")
    parser.add_argument("--output", help="write the report JSON here instead of stdout")
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(list(argv) if argv is not None else None)
    try:
        if args.manifest:
            report = compare_manifest(
                args.manifest,
                candidate_path=args.candidate,
                catalog_path=args.catalog,
                tolerance_overrides=_parse_tolerance_overrides(args.tolerance),
            )
        else:
            if not args.reference_metrics:
                raise ComparisonError("pass --manifest or --reference-metrics")
            if not args.candidate:
                raise ComparisonError("--candidate is required")
            reference_data = strict_json.load_path(args.reference_metrics)
            selected_metrics, selected_row = _select_metrics_row(
                reference_data, args.row_id, "reference metrics"
            )
            row_id = args.row_id
            probe = args.probe
            if probe is None and selected_row is not None:
                value = selected_row.get("probe")
                if isinstance(value, str):
                    probe = value
            if probe is None:
                raise ComparisonError("--probe is required when the row has no probe")
            if row_id is None and selected_row is not None:
                value = selected_row.get("row_id")
                if isinstance(value, str):
                    row_id = value
            if not args.catalog:
                raise ComparisonError("--catalog is required in --reference-metrics mode")
            report = run_comparison(
                {"metrics": selected_metrics},
                probe=probe,
                candidate_image=args.candidate,
                catalog_path=args.catalog,
                row_id=row_id,
                color_space=args.color_space or "sRGB",
                reference_image=args.reference_image,
                tolerances=_parse_tolerance_overrides(args.tolerance),
            )
        text = strict_json.dumps(report, indent=2, sort_keys=True) + "\n"
        if args.output:
            out = Path(args.output)
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(text, encoding="utf-8")
        else:
            sys.stdout.write(text)
        return 0 if report.get("passed") else 1
    except (
        ComparisonError,
        strict_json.StrictJSONError,
        ValueError,
        OSError,
    ) as exc:
        print(f"pv6_compare: {exc}", file=sys.stderr)
        return 2



if __name__ == "__main__":
    raise SystemExit(main())
