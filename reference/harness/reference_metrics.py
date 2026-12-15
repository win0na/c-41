#!/usr/bin/env python3
"""Summarize restricted PV6 reference outputs into a metrics report.

The script reads the restricted store only. It decodes uncompressed TIFF outputs
for probe sampling, reads container headers for every exported format, and
writes a JSON report with per-row metadata plus probe metrics.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import struct
from pathlib import Path
from typing import Any

try:
    from . import manifest as manifest_mod, strict_json
    from .store import RestrictedStore
except ImportError:
    import manifest as manifest_mod, strict_json
    from store import RestrictedStore

TYPE_SIZES = {1: 1, 2: 1, 3: 2, 4: 4, 5: 8, 6: 1, 7: 1, 8: 2, 9: 4, 10: 8, 11: 4, 12: 8}


def parse_tiff(data: bytes) -> dict[str, Any]:
    if len(data) < 8 or data[:2] not in (b"II", b"MM"):
        raise ValueError("not a TIFF")
    endian = "<" if data[:2] == b"II" else ">"
    magic, ifd = struct.unpack_from(endian + "HI", data, 2)
    if magic != 42:
        raise ValueError("not a classic TIFF")
    count = struct.unpack_from(endian + "H", data, ifd)[0]
    tags: dict[int, Any] = {}
    for index in range(count):
        offset = ifd + 2 + index * 12
        tag, typ, num = struct.unpack_from(endian + "HHI", data, offset)
        size = TYPE_SIZES.get(typ, 1) * num
        raw = data[offset + 8 : offset + 8 + size] if size <= 4 else data[struct.unpack_from(endian + "I", data, offset + 8)[0] :][:size]
        if typ == 2:
            value: Any = raw.rstrip(b"\x00").decode("latin-1")
        elif typ == 1 or typ == 6 or typ == 7:
            value = tuple(raw)
        elif typ == 3:
            value = struct.unpack(endian + f"{num}H", raw[: 2 * num])
        elif typ == 4:
            value = struct.unpack(endian + f"{num}I", raw[: 4 * num])
        elif typ == 5:
            vals = struct.unpack(endian + f"{2 * num}I", raw[: 8 * num])
            value = tuple((vals[2 * i], vals[2 * i + 1]) for i in range(num))
        elif typ == 10:
            vals = struct.unpack(endian + f"{2 * num}i", raw[: 8 * num])
            value = tuple((vals[2 * i], vals[2 * i + 1]) for i in range(num))
        else:
            value = raw
        tags[tag] = value
    return {"endian": endian, "ifd": ifd, "tags": tags}


def tiff_pixels(data: bytes, parsed: dict[str, Any]) -> tuple[int, int, int, int, bytes]:
    tags = parsed["tags"]
    width = tags[256][0] if isinstance(tags[256], tuple) else tags[256]
    height = tags[257][0] if isinstance(tags[257], tuple) else tags[257]
    bits = tags.get(258)
    bit_depth = bits[0] if isinstance(bits, tuple) else bits
    samples = tags.get(277, 1)
    samples = samples[0] if isinstance(samples, tuple) else samples
    compression = tags.get(259, 1)
    compression = compression[0] if isinstance(compression, tuple) else compression
    if compression != 1:
        raise ValueError(f"compression {compression} not decoded")
    offsets = tags[273]
    counts = tags[279]
    if not isinstance(offsets, tuple):
        offsets = (offsets,)
    if not isinstance(counts, tuple):
        counts = (counts,)
    chunks = [data[off : off + count] for off, count in zip(offsets, counts)]
    pixels = b"".join(chunks)
    expected = width * height * samples * (bit_depth // 8)
    if len(pixels) < expected:
        raise ValueError("truncated TIFF pixels")
    return width, height, bit_depth, samples, pixels[:expected]


def sample_pixels(pixels: bytes, width: int, height: int, bit_depth: int, samples: int) -> Any:
    step = samples
    if bit_depth == 16:
        vals = struct.unpack("<" + f"{width * height * samples}H", pixels)
    elif bit_depth == 8:
        vals = tuple(pixels)
    else:
        raise ValueError(f"unsupported sample depth {bit_depth}")
    def pixel(x: int, y: int) -> tuple[int, ...]:
        off = (y * width + x) * step
        return vals[off : off + step]
    return pixel


def parse_jpeg(data: bytes) -> dict[str, Any]:
    if not data.startswith(b"\xff\xd8"):
        raise ValueError("not JPEG")
    i = 2
    while i + 4 <= len(data):
        if data[i] != 0xFF:
            i += 1
            continue
        marker = data[i + 1]
        if marker in (0xD8, 0xD9):
            i += 2
            continue
        length = struct.unpack_from(">H", data, i + 2)[0]
        if marker in (0xC0, 0xC1, 0xC2):
            precision = data[i + 4]
            height, width, comps = struct.unpack_from(">HHB", data, i + 5)
            return {"format": "JPEG", "width": width, "height": height, "bit_depth": precision, "samples": comps}
        i += 2 + length
    raise ValueError("JPEG SOF not found")


def parse_psd(data: bytes) -> dict[str, Any]:
    if data[:4] != b"8BPS":
        raise ValueError("not PSD")
    channels, height, width, depth, mode = struct.unpack_from(">HIIHH", data, 12)
    return {"format": "PSD", "width": width, "height": height, "channels": channels, "bit_depth": depth, "color_mode": mode}


def parse_png(data: bytes) -> dict[str, Any]:
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not PNG")
    width, height, depth, color_type = struct.unpack_from(">IIBB", data, 16)
    return {"format": "PNG", "width": width, "height": height, "bit_depth": depth, "color_type": color_type}


def read_image_header(path: Path) -> dict[str, Any]:
    data = path.read_bytes()
    if len(data) >= 8 and data[:2] in (b"II", b"MM"):
        parsed = parse_tiff(data)
        tags = parsed["tags"]
        width = tags[256][0] if isinstance(tags[256], tuple) else tags[256]
        height = tags[257][0] if isinstance(tags[257], tuple) else tags[257]
        bits = tags.get(258)
        depth = bits[0] if isinstance(bits, tuple) else bits
        samples = tags.get(277)
        samples = samples[0] if isinstance(samples, tuple) else samples
        def scalar(tag: int):
            value = tags.get(tag)
            return value[0] if isinstance(value, tuple) and len(value) == 1 else value

        result = {
            "format": "DNG" if 50706 in tags else "TIFF",
            "width": width,
            "height": height,
            "bit_depth": depth,
            "samples": samples,
            "photometric": scalar(262),
            "compression": scalar(259),
            "planar": scalar(284),
            "icc_profile": 34675 in tags,
            "software": tags.get(305),
            "xmp": 700 in tags,
            "endian": parsed["endian"],
        }
        if tags.get(259) in (1,) or (isinstance(tags.get(259), tuple) and tags[259][0] == 1):
            w, h, depth, samples, pixels = tiff_pixels(data, parsed)
            result["_pixels"] = (w, h, depth, samples, pixels)
        return result
    if data[:2] == b"\xff\xd8":
        return parse_jpeg(data)
    if data[:4] == b"8BPS":
        return parse_psd(data)
    if data[:8] == b"\x89PNG\r\n\x1a\n":
        return parse_png(data)
    return {"format": "unknown"}


def sample_metrics(probe: str, catalog_entry: dict[str, Any], header: dict[str, Any]) -> dict[str, Any] | None:
    if "_pixels" not in header:
        return None
    width, height, bit_depth, samples, pixels = header["_pixels"]
    if bit_depth not in (8, 16) or samples < 3:
        return None
    pixel = sample_pixels(pixels, width, height, bit_depth, samples)
    result: dict[str, Any] = {"width": width, "height": height, "bit_depth": bit_depth, "samples": samples}
    catalog_width = catalog_entry.get("width")
    catalog_height = catalog_entry.get("height")
    if width != catalog_width or height != catalog_height:
        total = width * height
        stride = max(1, total // 4096)
        samples_list = []
        for idx in range(0, total, stride):
            x = idx % width
            y = idx // width
            samples_list.append(pixel(x, y)[:3])
        flat = [v for p in samples_list for v in p]
        result["sample_count"] = len(samples_list)
        result["min"] = min(flat) if flat else 0
        result["max"] = max(flat) if flat else 0
        result["mean"] = sum(flat) / len(flat) if flat else 0.0
        return result
    known = catalog_entry.get("known_values", {})
    if probe in ("colorchecker24", "saturated_primaries", "near_neutrals"):
        patch_size = known.get("patch_size_px", 32)
        cols = known.get("columns", width // patch_size)
        patches = []
        for index in range(cols * known.get("rows", height // patch_size)):
            cx = (index % cols) * patch_size + patch_size // 2
            cy = (index // cols) * patch_size + patch_size // 2
            patches.append(list(pixel(cx, cy)[:3]))
        result["patch_rgb16"] = patches
        return result
    if probe == "hue_ramp":
        count = 33
        values = []
        for i in range(count):
            x = round(i * (width - 1) / (count - 1))
            values.append(list(pixel(x, height // 2)[:3]))
        per_channel = []
        for channel in range(3):
            row_values = [pixel(x, height // 2)[channel] for x in range(width)]
            full_steps = [abs(row_values[i + 1] - row_values[i]) for i in range(width - 1)]
            per_channel.append(
                {
                    "max_step": max(full_steps) if full_steps else 0,
                    "mean_step": sum(full_steps) / len(full_steps) if full_steps else 0.0,
                    "distinct_levels": len(set(row_values)),
                }
            )
        result["samples_rgb16"] = values
        result["channels"] = per_channel
        result["max_full_row_step"] = max(c["max_step"] for c in per_channel)
        result["mean_full_row_step"] = sum(c["mean_step"] for c in per_channel) / 3.0
        result["distinct_full_row_levels"] = len({tuple(pixel(x, height // 2)[:3]) for x in range(width)})
        return result
    if probe.endswith("_ramp") or probe == "neutral_ramp" or probe in ("low_amplitude_ramp", "highlight_shoulder_ramp", "shadow_toe_ramp"):
        count = 33
        values = []
        for i in range(count):
            x = round(i * (width - 1) / (count - 1))
            values.append(list(pixel(x, height // 2)[:3]))
        gray = [v[0] for v in values]
        steps = [abs(gray[i + 1] - gray[i]) for i in range(len(gray) - 1)]
        # Full-row maximum step for banding.
        row_values = [pixel(x, height // 2)[0] for x in range(width)]
        full_steps = [abs(row_values[i + 1] - row_values[i]) for i in range(width - 1)]
        result["samples_rgb16"] = values
        result["max_full_row_step"] = max(full_steps) if full_steps else 0
        result["mean_full_row_step"] = sum(full_steps) / len(full_steps) if full_steps else 0
        result["distinct_full_row_levels"] = len(set(row_values))
        result["monotonic_nondecreasing"] = all(row_values[i + 1] >= row_values[i] for i in range(width - 1))
        return result
    # Generic image statistics.
    vals = sample_pixels(pixels, width, height, bit_depth, samples)
    total = width * height
    stride = max(1, total // 4096)
    samples_list = []
    for idx in range(0, total, stride):
        x = idx % width
        y = idx // width
        samples_list.append(vals(x, y)[:3])
    flat = [v for p in samples_list for v in p]
    result["sample_count"] = len(samples_list)
    result["min"] = min(flat) if flat else 0
    result["max"] = max(flat) if flat else 0
    result["mean"] = sum(flat) / len(flat) if flat else 0.0
    return result


def _pixel_values(header: dict[str, Any]) -> tuple[int, tuple[int, ...]]:
    if "_pixels" not in header:
        raise ValueError("no decoded pixels")
    width, height, depth, samples, pixels = header["_pixels"]
    if depth == 16:
        vals = struct.unpack("<" + f"{width * height * samples}H", pixels)
    elif depth == 8:
        vals = tuple(pixels)
    else:
        raise ValueError(f"unsupported depth {depth}")
    return depth, vals


def build_report(store_root: Path, build_id: str, catalog_path: Path) -> dict[str, Any]:
    catalog = json.loads(catalog_path.read_text(encoding="utf-8"))
    coverage = strict_json.load_path(store_root / "reference-matrix" / build_id / "coverage.json")
    rows: list[dict[str, Any]] = []
    baseline_values: dict[tuple[str, str], tuple[str, tuple[int, ...], int]] = {}
    for row in coverage["rows"]:
        if row["status"] != "exported":
            continue
        manifest_rel = row["manifest_id"]
        manifest = strict_json.load_path(store_root / manifest_rel)
        manifest_mod.validate_manifest(manifest)
        row_id = row["row_id"]
        outputs_dir = store_root / "reference-exports" / build_id / row_id
        files = sorted(p for p in outputs_dir.iterdir() if p.is_file())
        if len(files) != 1:
            raise ValueError(f"unexpected outputs for {row_id}: {files}")
        output_path = files[0]
        data = output_path.read_bytes()
        sha = hashlib.sha256(data).hexdigest()
        if sha != row["output_sha256"]:
            raise ValueError(f"output sha mismatch for {row_id}")
        header = read_image_header(output_path)
        probe_ref = manifest["input"].get("probe", "")
        parts = probe_ref.split("/")
        probe = parts[1] if len(parts) >= 3 and parts[0] == "synthetic-probe" else None
        kind = parts[2] if len(parts) >= 3 and parts[0] == "synthetic-probe" else None
        record: dict[str, Any] = {
            "row_id": row_id,
            "cell": row.get("cell", ""),
            "probe": probe,
            "bytes": len(data),
            "sha256": sha,
            "format": header.get("format"),
            "width": header.get("width"),
            "height": header.get("height"),
            "bit_depth": header.get("bit_depth"),
            "samples": header.get("samples"),
            "photometric": header.get("photometric"),
            "compression": header.get("compression"),
            "planar": header.get("planar"),
            "icc_profile": header.get("icc_profile"),
        }
        if probe and probe in catalog["probes"]:
            metrics = sample_metrics(probe, catalog["probes"][probe], header)
            if metrics is not None:
                record["metrics"] = metrics
        if "_pixels" in header and probe and kind:
            try:
                depth, values = _pixel_values(header)
            except ValueError:
                values = ()
                depth = 0
            if values and row_id == f"baseline-{probe}-{kind}":
                baseline_values[(probe, kind)] = (row_id, values, depth)
            elif values and (probe, kind) in baseline_values:
                base_id, base_values, base_depth = baseline_values[(probe, kind)]
                if base_depth == depth and len(base_values) == len(values):
                    diffs = [abs(a - b) for a, b in zip(values, base_values)]
                    record["diff_vs_baseline"] = {
                        "baseline_row_id": base_id,
                        "max_abs": max(diffs) if diffs else 0,
                        "mean_abs": sum(diffs) / len(diffs) if diffs else 0.0,
                        "changed": any(diffs),
                    }
        rows.append(record)
    return {"schema_version": 1, "build_id": build_id, "rows": rows}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--store", required=True)
    parser.add_argument("--build-id", default="lightroom-classic-15.5.1-win64")
    parser.add_argument("--catalog", required=True)
    parser.add_argument("--output", required=True)
    args = parser.parse_args()
    report = build_report(Path(args.store), args.build_id, Path(args.catalog))
    out = Path(args.output)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(strict_json.canonical_bytes(report) + b"\n")
    print(f"wrote metrics for {len(report['rows'])} rows to {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
