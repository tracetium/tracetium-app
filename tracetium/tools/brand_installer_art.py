#!/usr/bin/env python3
"""Brand slice 1 (BRAND.md §7): NSIS installer bitmaps from the owner's identity page §05 (design/Tracetium Identity.dc.html).

Renders the sidebar (164 x 314, Welcome + Finish pages) and header (150 x 57, inner pages) exactly as the design page draws
them at 1:1 – same geometry, colours and IBM Plex fonts – in headless Chromium, then writes 24-bit BMPs (what NSIS takes).
Build tool only (needs Python + playwright + Pillow; fonts = the bundled assets/fonts TTFs); the app never runs it. The version number
of the design mock-up is left out on purpose (a committed bitmap would go stale on every version bump – the Welcome page
title carries the version).

usage: brand_installer_art.py <out-dir>      (the committed bitmaps live in assets/nsis/)
"""
import io
import pathlib
import sys

from PIL import Image
from playwright.sync_api import sync_playwright

BRAND = pathlib.Path(__file__).resolve().parents[1] / "assets" / "brand"
FONTS = pathlib.Path(__file__).resolve().parents[1] / "assets" / "fonts"


def logo(size: int) -> str:
    svg = (BRAND / "logo-dark.svg").read_text()
    return svg.replace('width="512" height="512"', f'width="{size}" height="{size}"', 1)


def page() -> str:
    return f"""<!doctype html><html><head><style>
@font-face {{ font-family: 'IBM Plex Sans'; font-weight: 400; src: url('{(FONTS / 'IBMPlexSans-Regular.ttf').as_uri()}'); }}
@font-face {{ font-family: 'IBM Plex Sans'; font-weight: 600; src: url('{(FONTS / 'IBMPlexSans-SemiBold.ttf').as_uri()}'); }}
@font-face {{ font-family: 'IBM Plex Mono'; font-weight: 400; src: url('{(FONTS / 'IBMPlexMono-Regular.ttf').as_uri()}'); }}
body {{ margin: 0; font-family: 'IBM Plex Sans', sans-serif; }}
</style></head><body>
<div id="sidebar" style="width:164px;height:314px;position:relative;overflow:hidden;background:#121315">
  <div style="position:absolute;inset:0;background-image:linear-gradient(#1c1e21 1px,transparent 1px),linear-gradient(90deg,#1c1e21 1px,transparent 1px);background-size:12px 12px;background-position:-1px -1px"></div>
  <svg width="164" height="314" viewBox="0 0 164 314" style="position:absolute;inset:0"><path d="M50 116V196L82 228V314" fill="none" stroke="#45cdd4" stroke-width="2"></path><path d="M62 116V184L94 216V314" fill="none" stroke="#33363c" stroke-width="2"></path><circle cx="82" cy="262" r="5" fill="#121315" stroke="#45cdd4" stroke-width="2"></circle></svg>
  <div style="position:absolute;left:24px;top:36px;line-height:0">{logo(56)}</div>
  <div style="position:absolute;left:24px;top:132px;right:12px;padding:6px 0;background:#121315">
    <div style="font-size:19px;font-weight:600;color:#eceef0;letter-spacing:-0.01em">Tracetium</div>
    <div style="font-size:10.5px;color:#a9adb4;margin-top:2px">Schematic · PCB · Outputs</div>
  </div>
  <div style="position:absolute;left:24px;bottom:16px;font-family:'IBM Plex Mono',monospace;font-size:10px;color:#80848c;background:#121315">x64</div>
</div>
<div id="header" style="width:150px;height:57px;position:relative;overflow:hidden;background:#fbfbfb">
  <div style="position:absolute;inset:0;background-image:linear-gradient(#eef0f1 1px,transparent 1px),linear-gradient(90deg,#eef0f1 1px,transparent 1px);background-size:9px 9px"></div>
  <svg width="150" height="57" viewBox="0 0 150 57" style="position:absolute;inset:0"><path d="M0 34H40L52 22H100" fill="none" stroke="#008295" stroke-width="1.6"></path><path d="M0 42H46L58 30H100" fill="none" stroke="#c9cbcf" stroke-width="1.6"></path><circle cx="40" cy="34" r="3.2" fill="#fbfbfb" stroke="#008295" stroke-width="1.6"></circle></svg>
  <div style="position:absolute;right:12px;top:10px;line-height:0">{logo(37)}</div>
</div>
</body></html>"""


def main() -> None:
    out = pathlib.Path(sys.argv[1]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    html = out / "_installer_art.html"
    html.write_text(page(), encoding="utf-8")
    with sync_playwright() as p:
        b = p.chromium.launch()
        pg = b.new_page(device_scale_factor=1)
        pg.goto(html.as_uri())
        pg.evaluate("document.fonts.ready")
        for name in ("sidebar", "header"):
            png = pg.locator(f"#{name}").screenshot()
            Image.open(io.BytesIO(png)).convert("RGB").save(out / f"{name}.bmp", format="BMP")
            print(name, Image.open(out / f"{name}.bmp").size)
        b.close()
    html.unlink()


if __name__ == "__main__":
    main()
