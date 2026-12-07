#!/usr/bin/env python3
"""Renders the icon of the desktop client.

    scripts/render-icon.py

Output, in crates/gui/assets/icon:
    airc.icns     the icon of the macOS bundle, all sizes from 16 to 1024
    airc-512.png  the icon the client gives its window and the Dock

The shapes are SVG paths on a 1024 grid that follows the macOS icon
template: an 824 square plate with 185 corners, centred. rsvg-convert
rasterizes each shape as a mask; the colours, gradients, and shadows are
composed here in floating point and dithered, since rsvg-convert renders
gradients in coarse, tinted steps.

Needs rsvg-convert (librsvg), iconutil (macOS), Pillow, and NumPy.
"""

import os
import shutil
import subprocess
import sys
import tempfile

import numpy as np
from PIL import Image, ImageFilter

SIZE = 1024

PLATE = '<rect x="100" y="100" width="824" height="824" rx="185"/>'
PLATE_EDGE = (
    '<rect x="101" y="101" width="822" height="822" rx="184" fill="none" '
    'stroke="#fff" stroke-width="2"/>'
)
# A speech bubble whose tail continues its left edge to a point.
BUBBLE = (
    '<path d="M352 244 H672 A120 120 0 0 1 792 364 V604 A120 120 0 0 1 672 724 '
    'H404 L232 828 V364 A120 120 0 0 1 352 244 Z"/>'
)
# Three peers, each joined to the others.
PEERS = (
    '<path d="M512 345 L392 553 L632 553 Z" fill="none" stroke="#fff" '
    'stroke-width="30" stroke-linejoin="round"/>'
    '<circle cx="512" cy="345" r="58"/>'
    '<circle cx="392" cy="553" r="58"/>'
    '<circle cx="632" cy="553" r="58"/>'
)

PLATE_TOP = (44, 44, 51)
PLATE_BOTTOM = (21, 21, 24)
BUBBLE_TOP = (180, 234, 214)
BUBBLE_BOTTOM = (131, 208, 180)
INK = (18, 36, 31)


def mask(shape: str, work: str) -> np.ndarray:
    """Coverage of `shape`, from 0 to 1, on the 1024 grid."""
    svg = os.path.join(work, "shape.svg")
    png = os.path.join(work, "shape.png")
    with open(svg, "w") as file:
        file.write(
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{SIZE}" height="{SIZE}" '
            f'viewBox="0 0 {SIZE} {SIZE}"><g fill="#fff">{shape}</g></svg>'
        )
    subprocess.run(["rsvg-convert", "-w", str(SIZE), "-h", str(SIZE), svg, "-o", png], check=True)
    return np.asarray(Image.open(png).convert("RGBA"), dtype=np.float64)[..., 3] / 255


def blur(coverage: np.ndarray, radius: float, dy: int) -> np.ndarray:
    """`coverage` moved down by `dy` and blurred."""
    image = Image.fromarray(np.round(coverage * 255).astype(np.uint8))
    image = image.filter(ImageFilter.GaussianBlur(radius))
    shifted = np.zeros((SIZE, SIZE))
    shifted[dy:] = np.asarray(image, dtype=np.float64)[: SIZE - dy] / 255
    return shifted


def vertical(top, bottom, start: float, end: float) -> np.ndarray:
    """A colour that runs from `top` at row `start` to `bottom` at `end`."""
    t = np.clip((np.arange(SIZE) - start) / (end - start), 0, 1)[:, None, None]
    colour = np.array(top) * (1 - t) + np.array(bottom) * t
    return np.broadcast_to(colour / 255, (SIZE, SIZE, 3))


def over(rgb, alpha, colour, coverage):
    """Paints `colour` with `coverage` over the premultiplied `rgb`, `alpha`."""
    coverage = coverage[..., None]
    return rgb * (1 - coverage) + colour * coverage, alpha * (1 - coverage[..., 0]) + coverage[..., 0]


def compose(work: str) -> Image.Image:
    plate = mask(PLATE, work)
    bubble = mask(BUBBLE, work)
    rgb = np.zeros((SIZE, SIZE, 3))
    alpha = np.zeros((SIZE, SIZE))
    rgb, alpha = over(rgb, alpha, np.zeros(3), blur(plate, 14, 12) * 0.45)
    rgb, alpha = over(rgb, alpha, vertical(PLATE_TOP, PLATE_BOTTOM, 100, 924), plate)
    rgb, alpha = over(rgb, alpha, np.ones(3), mask(PLATE_EDGE, work) * 0.09)
    rgb, alpha = over(rgb, alpha, np.zeros(3), blur(bubble, 18, 10) * plate * 0.35)
    rgb, alpha = over(rgb, alpha, vertical(BUBBLE_TOP, BUBBLE_BOTTOM, 244, 828), bubble)
    rgb, alpha = over(rgb, alpha, np.array(INK) / 255, mask(PEERS, work))
    # Unpremultiply, then dither to eight bits.
    with np.errstate(invalid="ignore", divide="ignore"):
        straight = np.where(alpha[..., None] > 0, rgb / alpha[..., None], 0)
    noise = np.random.default_rng(0).uniform(-0.5, 0.5, (SIZE, SIZE, 4))
    pixels = np.dstack([straight, alpha]) * 255 + noise
    return Image.fromarray(np.clip(np.round(pixels), 0, 255).astype(np.uint8), "RGBA")


def main() -> None:
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    out = os.path.join(root, "crates", "gui", "assets", "icon")
    os.makedirs(out, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        icon = compose(work)
        icon.resize((512, 512), Image.LANCZOS).save(os.path.join(out, "airc-512.png"), optimize=True)
        iconset = os.path.join(work, "airc.iconset")
        os.mkdir(iconset)
        for points in (16, 32, 128, 256, 512):
            for scale, suffix in ((1, ""), (2, "@2x")):
                pixels = points * scale
                image = icon if pixels == SIZE else icon.resize((pixels, pixels), Image.LANCZOS)
                image.save(os.path.join(iconset, f"icon_{points}x{points}{suffix}.png"))
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", os.path.join(out, "airc.icns")], check=True)


if __name__ == "__main__":
    for tool in ("rsvg-convert", "iconutil"):
        if shutil.which(tool) is None:
            sys.exit(f"render-icon: {tool} is missing")
    main()
