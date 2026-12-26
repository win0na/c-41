#!/usr/bin/env python3
"""Generate the rounded web icon from the full-bleed app icon.

The asset-catalog AppIcon.png stays opaque and square because iOS applies the
app-icon mask itself. This script derives Resources/AppIconWeb.png for the
README and the root app-icon.png link, with transparent corners cut to a
continuous-corner squircle.

Run:
    python3 scripts/generate_web_icon.py
    python3 scripts/generate_web_icon.py --check
"""

from __future__ import annotations

import argparse
import math
from pathlib import Path
import struct
import sys
import zlib

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "Resources/Assets.xcassets/AppIcon.appiconset/AppIcon.png"
DESTINATION = ROOT / "Resources/AppIconWeb.png"

# Measured against Icon Composer 27.2 for the iOS 26 Liquid Glass shape.
CORNER_RADIUS_FRACTION = 0.26
CORNER_SMOOTHING = 0.6
SUPERSAMPLE = 8
CURVE_STEPS = 48
COPY_CHUNKS = {
    b"cHRM",
    b"cICP",
    b"cLLi",
    b"gAMA",
    b"iCCP",
    b"mDCv",
    b"pHYs",
    b"sRGB",
}


def read_png(path: Path):
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path}: not a PNG")

    pos = 8
    chunks = []
    while pos + 12 <= len(data):
        length = struct.unpack(">I", data[pos : pos + 4])[0]
        kind = data[pos + 4 : pos + 8]
        payload = data[pos + 8 : pos + 8 + length]
        chunks.append((kind, payload))
        pos += length + 12
    if pos != len(data):
        raise ValueError(f"{path}: truncated PNG")

    if not chunks or chunks[0][0] != b"IHDR":
        raise ValueError(f"{path}: missing IHDR")
    width, height, depth, color_type, compression, filter_method, interlace = (
        struct.unpack(">IIBBBBB", chunks[0][1])
    )
    if depth != 8 or color_type not in (2, 6) or compression or filter_method:
        raise ValueError(f"{path}: unsupported PNG format")
    if interlace:
        raise ValueError(f"{path}: interlaced PNG is unsupported")

    compressed = b"".join(payload for kind, payload in chunks if kind == b"IDAT")
    raw = zlib.decompress(compressed)
    bytes_per_pixel = 3 if color_type == 2 else 4
    stride = width * bytes_per_pixel
    if len(raw) != (stride + 1) * height:
        raise ValueError(f"{path}: unexpected image data size")

    rows = []
    previous = bytearray(stride)
    offset = 0
    for _ in range(height):
        filter_type = raw[offset]
        offset += 1
        row = bytearray(raw[offset : offset + stride])
        offset += stride

        if filter_type == 1:
            for i in range(bytes_per_pixel, stride):
                row[i] = (row[i] + row[i - bytes_per_pixel]) & 0xFF
        elif filter_type == 2:
            for i in range(stride):
                row[i] = (row[i] + previous[i]) & 0xFF
        elif filter_type == 3:
            for i in range(stride):
                left = row[i - bytes_per_pixel] if i >= bytes_per_pixel else 0
                row[i] = (row[i] + ((left + previous[i]) >> 1)) & 0xFF
        elif filter_type == 4:
            for i in range(stride):
                left = row[i - bytes_per_pixel] if i >= bytes_per_pixel else 0
                up = previous[i]
                upper_left = previous[i - bytes_per_pixel] if i >= bytes_per_pixel else 0
                estimate = left + up - upper_left
                left_distance = abs(estimate - left)
                up_distance = abs(estimate - up)
                upper_left_distance = abs(estimate - upper_left)
                if left_distance <= up_distance and left_distance <= upper_left_distance:
                    predictor = left
                elif up_distance <= upper_left_distance:
                    predictor = up
                else:
                    predictor = upper_left
                row[i] = (row[i] + predictor) & 0xFF
        elif filter_type != 0:
            raise ValueError(f"{path}: unsupported PNG filter {filter_type}")

        rows.append(bytes(row))
        previous = row

    metadata = [(kind, payload) for kind, payload in chunks if kind in COPY_CHUNKS]
    return width, height, color_type, rows, metadata


def append_chunk(output: bytearray, kind: bytes, payload: bytes):
    output += struct.pack(">I", len(payload))
    output += kind
    output += payload
    output += struct.pack(">I", zlib.crc32(kind + payload) & 0xFFFFFFFF)


def append_cubic(points, p0, p1, p2, p3, include_start):
    start = 0 if include_start else 1
    for i in range(start, CURVE_STEPS + 1):
        t = i / CURVE_STEPS
        u = 1.0 - t
        x = (
            u * u * u * p0[0]
            + 3.0 * u * u * t * p1[0]
            + 3.0 * u * t * t * p2[0]
            + t * t * t * p3[0]
        )
        y = (
            u * u * u * p0[1]
            + 3.0 * u * u * t * p1[1]
            + 3.0 * u * t * t * p2[1]
            + t * t * t * p3[1]
        )
        points.append((x, y))


def squircle_polygon(width: int, height: int):
    radius = min(width, height) * CORNER_RADIUS_FRACTION
    budget = min(width, height) / 2.0
    radius = min(radius, budget)
    smoothing = CORNER_SMOOTHING
    p = (1.0 + smoothing) * radius
    if p > budget:
        smoothing = min(smoothing, budget / radius - 1.0)
        p = min(p, budget)

    arc_measure = 90.0 * (1.0 - smoothing)
    arc_section = (
        math.sin(math.radians(arc_measure / 2.0)) * radius * math.sqrt(2.0)
    )
    angle_alpha = (90.0 - arc_measure) / 2.0
    angle_beta = 45.0 * smoothing
    p3_to_p4 = radius * math.tan(math.radians(angle_alpha / 2.0))
    c = p3_to_p4 * math.cos(math.radians(angle_beta))
    d = c * math.tan(math.radians(angle_beta))
    b = (p - arc_section - c - d) / 3.0
    a = 2.0 * b

    top_right = []
    append_cubic(
        top_right,
        (width - p, 0.0),
        (width - p + a, 0.0),
        (width - p + a + b, 0.0),
        (width - p + a + b + c, d),
        True,
    )

    center_x = width - radius
    center_y = radius
    theta_start = -math.pi / 2.0 + math.radians(angle_alpha)
    theta_span = math.radians(arc_measure)
    for i in range(1, CURVE_STEPS + 1):
        theta = theta_start + theta_span * i / CURVE_STEPS
        top_right.append(
            (
                center_x + radius * math.cos(theta),
                center_y + radius * math.sin(theta),
            )
        )

    arc_end = top_right[-1]
    append_cubic(
        top_right,
        arc_end,
        (arc_end[0] + d, arc_end[1] + c),
        (arc_end[0] + d, arc_end[1] + b + c),
        (arc_end[0] + d, arc_end[1] + a + b + c),
        False,
    )

    polygon = list(top_right)
    polygon.append((width, height - p))

    bottom_right = [(x, height - y) for x, y in top_right][::-1]
    polygon.extend(bottom_right[1:])

    polygon.append((p, height))
    bottom_left = [(width - x, height - y) for x, y in top_right]
    polygon.extend(bottom_left[1:])

    polygon.append((0.0, p))
    top_left = [(width - x, y) for x, y in top_right][::-1]
    polygon.extend(top_left[1:])

    return polygon


def mask_alpha(width: int, height: int, polygon):
    scale = SUPERSAMPLE
    scaled = [(x * scale, y * scale) for x, y in polygon]
    edges = []
    for index, (x0, y0) in enumerate(scaled):
        x1, y1 = scaled[(index + 1) % len(scaled)]
        if y0 != y1:
            edges.append((x0, y0, x1, y1))

    alpha = bytearray(width * height)
    full_count = scale * scale
    scaled_width = width * scale

    for output_y in range(height):
        counts = [0] * width
        for sub_y in range(scale):
            y = (output_y * scale + sub_y) + 0.5
            intersections = []
            for x0, y0, x1, y1 in edges:
                if (y0 <= y < y1) or (y1 <= y < y0):
                    intersections.append(x0 + (y - y0) * (x1 - x0) / (y1 - y0))
            intersections.sort()

            for index in range(0, len(intersections) - 1, 2):
                x0 = intersections[index]
                x1 = intersections[index + 1]
                start = max(0, math.ceil(x0 - 0.5))
                end = min(scaled_width, math.ceil(x1 - 0.5))
                if start >= end:
                    continue
                first_column = start // scale
                last_column = (end - 1) // scale
                for column in range(first_column, last_column + 1):
                    lo = max(start, column * scale)
                    hi = min(end, (column + 1) * scale)
                    counts[column] += hi - lo

        row_offset = output_y * width
        for x, count in enumerate(counts):
            alpha[row_offset + x] = (count * 255 + full_count // 2) // full_count

    return alpha


def compose_png(width, height, color_type, rows, metadata, alpha):
    rgba_rows = []
    for y, row in enumerate(rows):
        alpha_row = alpha[y * width : (y + 1) * width]
        out_row = bytearray(width * 4)
        if color_type == 2:
            for x in range(width):
                source_offset = x * 3
                dest_offset = x * 4
                out_row[dest_offset] = row[source_offset]
                out_row[dest_offset + 1] = row[source_offset + 1]
                out_row[dest_offset + 2] = row[source_offset + 2]
                out_row[dest_offset + 3] = alpha_row[x]
        else:
            out_row[:] = row
            for x in range(width):
                dest_offset = x * 4
                out_row[dest_offset + 3] = (
                    out_row[dest_offset + 3] * alpha_row[x] + 127
                ) // 255
        rgba_rows.append(bytes(out_row))

    raw = b"".join(b"\x00" + row for row in rgba_rows)
    compressed = zlib.compress(raw, 9)

    output = bytearray(b"\x89PNG\r\n\x1a\n")
    append_chunk(output, b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    for kind, payload in metadata:
        append_chunk(output, kind, payload)
    append_chunk(output, b"IDAT", compressed)
    append_chunk(output, b"IEND", b"")
    return bytes(output)


def validate_output(path: Path, expected_size):
    width, height, color_type, rows, _ = read_png(path)
    if (width, height) != expected_size:
        raise ValueError(f"{path}: size is {width}x{height}, expected {expected_size}")
    if color_type != 6:
        raise ValueError(f"{path}: output is not RGBA")
    if rows[0][3] != 0 or rows[-1][3] != 0:
        raise ValueError(f"{path}: corners are not transparent")
    stride = width * 4
    middle = rows[height // 2]
    if middle[(width // 2) * 4 + 3] != 255:
        raise ValueError(f"{path}: center is not opaque")
    if middle[0 * 4 + 3] != 255 or middle[(width - 1) * 4 + 3] != 255:
        raise ValueError(f"{path}: edge midpoint is not opaque")
    if rows[0][0 * 4 + 3] != 0 or rows[0][(width - 1) * 4 + 3] != 0:
        raise ValueError(f"{path}: top corners are not transparent")
    if rows[-1][0 * 4 + 3] != 0 or rows[-1][(width - 1) * 4 + 3] != 0:
        raise ValueError(f"{path}: bottom corners are not transparent")
    antialiased = False
    for y in range(height):
        row = rows[y]
        for x in range(1, width - 1, 7):
            alpha_value = row[x * 4 + 3]
            if 0 < alpha_value < 255:
                antialiased = True
                break
        if antialiased:
            break
    if not antialiased:
        raise ValueError(f"{path}: mask edge is not antialiased")
    if stride != width * 4:
        raise AssertionError("stride mismatch")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="check that Resources/AppIconWeb.png is up to date",
    )
    args = parser.parse_args()

    width, height, color_type, rows, metadata = read_png(SOURCE)
    if width != height:
        raise ValueError(f"{SOURCE}: app icon must be square")
    polygon = squircle_polygon(width, height)
    alpha = mask_alpha(width, height, polygon)
    output = compose_png(width, height, color_type, rows, metadata, alpha)

    relative = DESTINATION.relative_to(ROOT)
    if args.check:
        if not DESTINATION.exists() or DESTINATION.read_bytes() != output:
            print(
                f"{relative} is out of date; run python3 scripts/generate_web_icon.py",
                file=sys.stderr,
            )
            return 1
        validate_output(DESTINATION, (width, height))
        print(f"{relative} is up to date")
        return 0

    DESTINATION.write_bytes(output)
    validate_output(DESTINATION, (width, height))
    print(f"wrote {relative} ({width}x{height} RGBA)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
