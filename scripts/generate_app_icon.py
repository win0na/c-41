#!/usr/bin/env python3
"""Generate the C-41 Liquid Glass app icon as an Icon Composer 2 bundle.

The icon is two layered, bending 35mm film strips on a lilac gradient. Each
strip is built from accurate 135-film proportions (35 mm wide, 36 x 24 mm
frames, 2.8 x 2.0 mm perforations at 4.75 mm pitch), bent in 3D, viewed at an
angle, and projected to a full 1024 x 1024 canvas. The transparent frame
windows and sprocket holes let the rear strip and lilac background show
through for the layered Liquid Glass depth.

Rendered and verified with Apple's bundled `ictool` on the `xcode-27` runner.
"""

from __future__ import annotations

import json
import math
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUNDLE = ROOT / "Resources" / "AppIcon.icon"

CANVAS = 1024

# 135 (35 mm) film geometry in millimetres.
FILM_W = 35.0
FILM_L = 120.0
FRAME_CENTERS = (-38.0, 0.0, 38.0)
FRAME_HS = 18.0
FRAME_V = 12.0
FRAME_R = 1.5
HOLE_S0 = -57.0
HOLE_COUNT = 25
HOLE_PITCH = 4.75
HOLE_HS = 2.79 / 2
HOLE_HV = 1.98 / 2
HOLE_VC = 15.2
HOLE_R = 0.55
OUTER_R = 1.6

LIGHT_TOP = "#A082DC"
LIGHT_BOTTOM = "#8667C4"
DARK_TOP = "#3A2A57"
DARK_BOTTOM = "#241A3B"


def rounded_rect_points(
    s0: float, v0: float, hs: float, hv: float, r: float, step: float
) -> list[tuple[float, float]]:
    """Sample a rounded rectangle boundary in film coordinates (s along, v across)."""
    r = min(r, hs, hv)
    points: list[tuple[float, float]] = []

    def arc(cs: float, cv: float, a0: float, a1: float, n: int = 5) -> None:
        for i in range(n):
            a = a0 + (a1 - a0) * i / (n - 1)
            points.append((cs + r * math.cos(a), cv + r * math.sin(a)))

    def line(s1: float, v1: float, s2: float, v2: float) -> None:
        dist = math.hypot(s2 - s1, v2 - v1)
        n = max(1, int(math.ceil(dist / step)))
        for i in range(n):
            t = i / n
            points.append((s1 + (s2 - s1) * t, v1 + (v2 - v1) * t))

    line(s0 - hs + r, v0 - hv, s0 + hs - r, v0 - hv)
    arc(s0 + hs - r, v0 - hv + r, -math.pi / 2, 0)
    line(s0 + hs, v0 - hv + r, s0 + hs, v0 + hv - r)
    arc(s0 + hs - r, v0 + hv - r, 0, math.pi / 2)
    line(s0 + hs - r, v0 + hv, s0 - hs + r, v0 + hv)
    arc(s0 - hs + r, v0 + hv - r, math.pi / 2, math.pi)
    line(s0 - hs, v0 + hv - r, s0 - hs, v0 - hv + r)
    arc(s0 - hs + r, v0 - hv + r, math.pi, 3 * math.pi / 2)
    return points


def rotate_x(p: tuple[float, float, float], a: float):
    x, y, z = p
    c, s = math.cos(a), math.sin(a)
    return (x, y * c - z * s, y * s + z * c)


def rotate_y(p: tuple[float, float, float], a: float):
    x, y, z = p
    c, s = math.cos(a), math.sin(a)
    return (x * c + z * s, y, -x * s + z * c)


def rotate_z(p: tuple[float, float, float], a: float):
    x, y, z = p
    c, s = math.cos(a), math.sin(a)
    return (x * c - y * s, x * s + y * c, z)


class FilmStrip:
    """A bending 35 mm film strip posed in 3D and projected to the icon canvas."""

    def __init__(
        self,
        *,
        bend_x: float,
        bend_z: float,
        twist: float,
        roll: float,
        yaw: float,
        pitch: float,
        target: float,
        cx: float,
        cy: float,
        camera: float = 340.0,
    ) -> None:
        self.bend_x = bend_x
        self.bend_z = bend_z
        self.twist = math.radians(twist)
        self.roll = math.radians(roll)
        self.yaw = math.radians(yaw)
        self.pitch = math.radians(pitch)
        self.target = target
        self.cx = cx
        self.cy = cy
        self.camera = camera
        self._fit()

    def _local_point(self, s: float, v: float) -> tuple[float, float, float]:
        cx_ = self.bend_x * math.sin(math.pi * s / FILM_L)
        cy_ = s
        cz_ = self.bend_z * math.cos(math.pi * s / FILM_L)

        tx = self.bend_x * (math.pi / FILM_L) * math.cos(math.pi * s / FILM_L)
        ty = 1.0
        tz = -self.bend_z * (math.pi / FILM_L) * math.sin(math.pi * s / FILM_L)
        tl = math.sqrt(tx * tx + ty * ty + tz * tz)
        tangent = (tx / tl, ty / tl, tz / tl)

        # Across-width direction, kept perpendicular to the bent centreline.
        dot = tangent[0]
        bx, by, bz = 1.0 - dot * tangent[0], -dot * tangent[1], -dot * tangent[2]
        bl = math.sqrt(bx * bx + by * by + bz * bz)
        base = (bx / bl, by / bl, bz / bl)

        # A gentle twist along the length gives the strip its bent-film attitude.
        phi = self.twist * (s / (FILM_L / 2))
        cross = (
            tangent[1] * base[2] - tangent[2] * base[1],
            tangent[2] * base[0] - tangent[0] * base[2],
            tangent[0] * base[1] - tangent[1] * base[0],
        )
        c, sn = math.cos(phi), math.sin(phi)
        width_dir = (
            base[0] * c + cross[0] * sn,
            base[1] * c + cross[1] * sn,
            base[2] * c + cross[2] * sn,
        )
        return (cx_ + v * width_dir[0], cy_ + v * width_dir[1], cz_ + v * width_dir[2])

    def _project_raw(self, s: float, v: float) -> tuple[float, float]:
        p = self._local_point(s, v)
        p = rotate_y(p, self.yaw)
        p = rotate_x(p, self.pitch)
        p = rotate_z(p, self.roll)
        k = self.camera / (self.camera - p[2])
        return (p[0] * k, p[1] * k)

    def _fit(self) -> None:
        raw = [
            self._project_raw(s, v)
            for s in (-FILM_L / 2, -FILM_L / 4, 0.0, FILM_L / 4, FILM_L / 2)
            for v in (-FILM_W / 2, FILM_W / 2)
        ]
        for i in range(61):
            s = -FILM_L / 2 + i * FILM_L / 60
            for v in (-FILM_W / 2, FILM_W / 2):
                raw.append(self._project_raw(s, v))
        min_x = min(p[0] for p in raw)
        max_x = max(p[0] for p in raw)
        min_y = min(p[1] for p in raw)
        max_y = max(p[1] for p in raw)
        self.scale = self.target / max(max_x - min_x, max_y - min_y)
        self.raw_cx = (min_x + max_x) / 2
        self.raw_cy = (min_y + max_y) / 2

    def map(self, s: float, v: float) -> tuple[float, float]:
        x, y = self._project_raw(s, v)
        return (
            self.cx + (x - self.raw_cx) * self.scale,
            self.cy - (y - self.raw_cy) * self.scale,
        )

    def _polygon(self, points: list[tuple[float, float]]) -> str:
        mapped = [self.map(s, v) for s, v in points]
        return "M " + " L ".join(f"{x:.2f} {y:.2f}" for x, y in mapped) + " Z"

    def path(self) -> str:
        parts = [
            self._polygon(
                rounded_rect_points(0.0, 0.0, FILM_L / 2, FILM_W / 2, OUTER_R, step=2.0)
            )
        ]
        for center in FRAME_CENTERS:
            parts.append(
                self._polygon(
                    rounded_rect_points(
                        center, 0.0, FRAME_HS, FRAME_V, FRAME_R, step=3.0
                    )
                )
            )
        for i in range(HOLE_COUNT):
            s = HOLE_S0 + i * HOLE_PITCH
            for v in (-HOLE_VC, HOLE_VC):
                parts.append(
                    self._polygon(
                        rounded_rect_points(s, v, HOLE_HS, HOLE_HV, HOLE_R, step=1.2)
                    )
                )
        return " ".join(parts)

    def svg(self) -> str:
        return (
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{CANVAS}" '
            f'height="{CANVAS}" viewBox="0 0 {CANVAS} {CANVAS}">\n'
            f'  <path fill="#ffffff" fill-rule="evenodd" d="{self.path()}"/>\n'
            "</svg>\n"
        )


def icon_color(hex_rgb: str) -> str:
    h = hex_rgb.lstrip("#")
    r, g, b = (int(h[i : i + 2], 16) / 255 for i in (0, 2, 4))
    return f"srgb:{r:.5f},{g:.5f},{b:.5f},1.00000"


def vertical_gradient(top: str, bottom: str) -> dict:
    return {
        "linear-gradient": [icon_color(top), icon_color(bottom)],
        "orientation": {
            "start": {"x": 0.5, "y": 0.0},
            "stop": {"x": 0.5, "y": 1.0},
        },
    }


def layer_group(
    name: str,
    asset: str,
    *,
    opacity: float,
    translucency: float,
    shadow: float,
    refraction_strength: float,
    refraction_depth: float,
    blur_material: float,
    specular_placement: str,
) -> dict:
    return {
        "name": name,
        "lighting": "combined",
        "specular": True,
        "specular-highlight-placement": specular_placement,
        "refractivity": {
            "enabled": True,
            "strength": refraction_strength,
            "depth": refraction_depth,
        },
        "blur-material": blur_material,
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


def main() -> None:
    if BUNDLE.exists():
        shutil.rmtree(BUNDLE)
    assets = BUNDLE / "Assets"
    assets.mkdir(parents=True)

    front = FilmStrip(
        bend_x=8.0,
        bend_z=24.0,
        twist=12.0,
        roll=-17.0,
        yaw=18.0,
        pitch=5.0,
        target=735.0,
        cx=502.0,
        cy=520.0,
    )
    rear = FilmStrip(
        bend_x=-6.0,
        bend_z=20.0,
        twist=-10.0,
        roll=11.0,
        yaw=-16.0,
        pitch=4.0,
        target=670.0,
        cx=580.0,
        cy=462.0,
    )

    (assets / "strip-front.svg").write_text(front.svg(), encoding="utf-8")
    (assets / "strip-rear.svg").write_text(rear.svg(), encoding="utf-8")

    document = {
        "features": ["refractivity", "specular-location"],
        "fill-specializations": [
            {"value": vertical_gradient(LIGHT_TOP, LIGHT_BOTTOM)},
            {"appearance": "dark", "value": vertical_gradient(DARK_TOP, DARK_BOTTOM)},
        ],
        "groups": [
            layer_group(
                "Front Film Strip",
                "strip-front.svg",
                opacity=1.0,
                translucency=0.10,
                shadow=0.42,
                refraction_strength=0.30,
                refraction_depth=0.42,
                blur_material=0.35,
                specular_placement="automatic",
            ),
            layer_group(
                "Rear Film Strip",
                "strip-rear.svg",
                opacity=0.58,
                translucency=0.42,
                shadow=0.22,
                refraction_strength=0.20,
                refraction_depth=0.30,
                blur_material=0.50,
                specular_placement="outside",
            ),
        ],
        "supported-platforms": {"squares": "shared"},
    }
    (BUNDLE / "icon.json").write_text(
        json.dumps(document, indent=2) + "\n", encoding="utf-8"
    )
    print(f"wrote {BUNDLE.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
