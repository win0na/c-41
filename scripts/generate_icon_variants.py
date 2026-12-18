#!/usr/bin/env python3
"""Generate lilac Liquid Glass film-strip icon candidates as `.icon` bundles.

The bundles target Icon Composer 2 (Xcode 27 / iOS 27) and are rendered in CI
with Apple's bundled `ictool`. Each strip is a single even-odd SVG path so the
sprocket holes and frame windows are true transparent cutouts.
"""

from __future__ import annotations

import json
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "Resources" / "IconCandidates"

CANVAS = 1024

STRIP_W = 260.0
STRIP_H = 660.0
STRIP_R = 30.0

HOLE_W = 34.0
HOLE_H = 46.0
HOLE_R = 10.0
HOLE_X = (14.0, STRIP_W - 14.0 - HOLE_W)
HOLE_Y = (33.0, 170.0, 307.0, 444.0, 581.0)

FRAME_X = 58.0
FRAME_W = 144.0
FRAME_H = 148.0
FRAME_R = 18.0
FRAME_Y = (73.0, 256.0, 439.0)


def rounded_rect(x: float, y: float, w: float, h: float, r: float) -> str:
    """Return a clockwise SVG rounded-rectangle path."""
    return (
        f"M {x + r:.2f} {y:.2f} "
        f"H {x + w - r:.2f} "
        f"A {r:.2f} {r:.2f} 0 0 1 {x + w:.2f} {y + r:.2f} "
        f"V {y + h - r:.2f} "
        f"A {r:.2f} {r:.2f} 0 0 1 {x + w - r:.2f} {y + h:.2f} "
        f"H {x + r:.2f} "
        f"A {r:.2f} {r:.2f} 0 0 1 {x:.2f} {y + h - r:.2f} "
        f"V {y + r:.2f} "
        f"A {r:.2f} {r:.2f} 0 0 1 {x + r:.2f} {y:.2f} Z"
    )


def strip_path() -> str:
    parts = [rounded_rect(0, 0, STRIP_W, STRIP_H, STRIP_R)]
    for x in HOLE_X:
        for y in HOLE_Y:
            parts.append(rounded_rect(x, y, HOLE_W, HOLE_H, HOLE_R))
    for y in FRAME_Y:
        parts.append(rounded_rect(FRAME_X, y, FRAME_W, FRAME_H, FRAME_R))
    return " ".join(parts)


STRIP_D = strip_path()


def strip_svg(cx: float, cy: float, angle: float, scale: float = 1.0) -> str:
    """Full-canvas transparent SVG with one rotated 35mm-style film strip."""
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="{CANVAS}" height="{CANVAS}" viewBox="0 0 {CANVAS} {CANVAS}">
  <g transform="translate({cx:.2f} {cy:.2f}) rotate({angle:.2f}) scale({scale:.4f}) translate({-STRIP_W / 2:.2f} {-STRIP_H / 2:.2f})">
    <path fill="#ffffff" fill-rule="evenodd" d="{STRIP_D}"/>
  </g>
</svg>
"""


def color(hex_rgb: str) -> str:
    h = hex_rgb.lstrip("#")
    r, g, b = (int(h[i : i + 2], 16) / 255 for i in (0, 2, 4))
    return f"srgb:{r:.5f},{g:.5f},{b:.5f},1.00000"


def gradient(top: str, bottom: str) -> dict:
    return {
        "linear-gradient": [color(top), color(bottom)],
        "orientation": {"start": {"x": 0.5, "y": 0.0}, "stop": {"x": 0.5, "y": 1.0}},
    }


def group(
    name: str,
    asset: str,
    *,
    opacity: float,
    translucency: float,
    shadow: float,
    refraction: tuple[float, float],
    blur: float,
    specular_placement: str = "outside",
) -> dict:
    return {
        "name": name,
        "lighting": "combined",
        "specular": True,
        "specular-highlight-placement": specular_placement,
        "refractivity": {
            "enabled": True,
            "strength": refraction[0],
            "depth": refraction[1],
        },
        "blur-material": blur,
        "translucency": {"enabled": True, "value": translucency},
        "shadow": {"kind": "neutral", "opacity": shadow},
        "opacity": opacity,
        "layers": [
            {
                "name": f"{name} artwork",
                "image-name": asset,
                "glass": True,
            }
        ],
    }


# Front-to-back groups: each entry is (name, cx, cy, angle, scale, opacity,
# translucency, shadow, (refraction strength, depth), blur).
VARIANTS: dict[str, list[tuple]] = {
    "cascade": [
        ("Front Film Strip", 512, 516, -13, 1.00, 1.00, 0.10, 0.42, (0.30, 0.42), 0.35),
        ("Rear Film Strip", 580, 464, 9, 0.93, 0.58, 0.42, 0.22, (0.18, 0.30), 0.50),
    ],
    "fan": [
        ("Front Film Strip", 520, 530, -10, 0.96, 1.00, 0.10, 0.42, (0.30, 0.42), 0.35),
        ("Middle Film Strip", 565, 475, 6, 0.92, 0.64, 0.38, 0.20, (0.20, 0.32), 0.45),
        ("Back Film Strip", 468, 560, -27, 0.86, 0.40, 0.50, 0.14, (0.14, 0.26), 0.55),
    ],
    "slip": [
        ("Front Film Strip", 490, 540, -15, 0.98, 1.00, 0.10, 0.42, (0.30, 0.42), 0.35),
        ("Rear Film Strip", 575, 455, -15, 0.98, 0.55, 0.42, 0.22, (0.18, 0.30), 0.50),
    ],
}

LIGHT_TOP = "#A082DC"
LIGHT_BOTTOM = "#8667C4"
DARK_TOP = "#3A2A57"
DARK_BOTTOM = "#241A3B"


def write_variant(slug: str, strips: list[tuple]) -> Path:
    bundle = OUT / f"{slug}.icon"
    if bundle.exists():
        shutil.rmtree(bundle)
    assets = bundle / "Assets"
    assets.mkdir(parents=True)

    groups = []
    for idx, entry in enumerate(strips):
        name, cx, cy, angle, scale, opacity, trans, shadow, refraction, blur = entry
        filename = f"strip-{idx + 1}.svg"
        (assets / filename).write_text(strip_svg(cx, cy, angle, scale), encoding="utf-8")
        groups.append(
            group(
                name,
                filename,
                opacity=opacity,
                translucency=trans,
                shadow=shadow,
                refraction=refraction,
                blur=blur,
                specular_placement="automatic" if idx == 0 else "outside",
            )
        )

    doc = {
        "features": ["refractivity", "specular-location"],
        "fill-specializations": [
            {"value": gradient(LIGHT_TOP, LIGHT_BOTTOM)},
            {"appearance": "dark", "value": gradient(DARK_TOP, DARK_BOTTOM)},
        ],
        "groups": groups,
        "supported-platforms": {"squares": "shared"},
    }
    (bundle / "icon.json").write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
    return bundle


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    for slug, strips in VARIANTS.items():
        bundle = write_variant(slug, strips)
        print(f"wrote {bundle.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
