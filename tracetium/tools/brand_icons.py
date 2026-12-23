#!/usr/bin/env python3
"""Brand export set (BRAND.md §1): every program icon bitmap from the logo SVGs.

Writes assets/brand/icons/tracetium-{16,20,24,32,40,48,64,128,256,512}.png, assets/brand/icons/tracetium.ico (16–256) and
the binary crate's crates/tracetium/assets/icon.{png,ico} (512 PNG; ICO 16–256). Sizes ≤ 24 px come from the pixel-hinted
16-grid logo (logo-dark-16.svg), larger ones from the 32-grid logo (logo-dark.svg) – the app icon uses the dark tile.
Build tool only (needs rsvg-convert + Pillow); the app never runs it. Re-run after any change of the logo SVGs.

usage: brand_icons.py
"""
import io
import pathlib
import subprocess

from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parents[1]
BRAND = ROOT / "assets" / "brand"
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256, 512]
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
CRATE_ICO_SIZES = [16, 32, 48, 64, 128, 256]


def render(size: int) -> Image.Image:
    svg = BRAND / ("logo-dark-16.svg" if size <= 24 else "logo-dark.svg")
    png = subprocess.run(
        ["rsvg-convert", "-w", str(size), "-h", str(size), str(svg)], check=True, capture_output=True
    ).stdout
    return Image.open(io.BytesIO(png)).convert("RGBA")


def write_ico(path: pathlib.Path, imgs: dict, sizes: list) -> None:
    big = imgs[max(sizes)]
    big.save(path, format="ICO", sizes=[(s, s) for s in sizes], append_images=[imgs[s] for s in sizes if s != max(sizes)])


def main() -> None:
    imgs = {s: render(s) for s in SIZES}
    icons = BRAND / "icons"
    for s, im in imgs.items():
        im.save(icons / f"tracetium-{s}.png", optimize=True)
    write_ico(icons / "tracetium.ico", imgs, ICO_SIZES)
    crate = ROOT / "crates" / "tracetium" / "assets"
    imgs[512].save(crate / "icon.png", optimize=True)
    write_ico(crate / "icon.ico", imgs, CRATE_ICO_SIZES)


if __name__ == "__main__":
    main()
