"""Second independent reader: pygerber (MIT) renders every Gerber of a directory to a raster; the same file is
parsed by gerbonara (Apache-2.0), its graphic primitives are flattened and filled with Pillow in the same pixel
grid, and the two images are compared.  Both readers are used only as black boxes in tests.

usage: pygerber_check.py <dir> <dpmm>[:<tolerance>] [<file for pygerber>=<file for gerbonara> ...]
       Without pairs every *.gbr in <dir> is checked against itself.  A pair renders the first file with pygerber
       and the second with gerbonara (the mutation test uses it to prove the comparison is sensitive).

stdout, one line per file:
  <name> <pg_minx> <pg_miny> <pg_maxx> <pg_maxy> <gb_minx> <gb_miny> <gb_maxx> <gb_maxy> <pg_dark> <gb_dark> <bad>
bad = pixels dark in one image without a dark pixel of the other within the tolerance (2 pixels unless given). The two
rasterisers round edges by up to ~1 px. On top of that pygerber cuts the size of a flash down to whole pixels and
snaps its place: the straight edge of a rectangle ends up to 2.5 px early, at any resolution (`quirk_check`).
"""

import io
import math
import re
import sys
import warnings
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

warnings.filterwarnings("ignore")

from gerbonara import GerberFile as GbFile  # noqa: E402
from gerbonara.graphic_primitives import Rectangle  # noqa: E402
from gerbonara.utils import MM  # noqa: E402
from pygerber.common.rgba import RGBA  # noqa: E402
from pygerber.gerberx3.api.v2 import ColorScheme, GerberFile as PgFile, ImageFormatEnum  # noqa: E402

WHITE = RGBA.from_rgba(255, 255, 255)
BLACK = RGBA.from_rgba(0, 0, 0)
SCHEME = ColorScheme(
    background_color=BLACK,
    clear_color=BLACK,
    solid_color=WHITE,
    clear_region_color=BLACK,
    solid_region_color=WHITE,
)
TOL = 2  # pixels, without a tolerance on the command line


def dilate(a, r):
    out = a.copy()
    h, w = a.shape
    for dy in range(-r, r + 1):
        for dx in range(-r, r + 1):
            if dx == 0 and dy == 0:
                continue
            ys, yd = (slice(dy, h), slice(0, h - dy)) if dy >= 0 else (slice(0, h + dy), slice(-dy, h))
            xs, xd = (slice(dx, w), slice(0, w - dx)) if dx >= 0 else (slice(0, w + dx), slice(-dx, w))
            out[yd, xd] |= a[ys, xs]
    return out


COORD = re.compile(r"([XYIJ])(-?\d+)")


def flatten_region_arcs(text, scale=1e-6, max_err=0.001):
    """pygerber 2.4.3 draws every arc inside a G36/G37 region clockwise (G03 is ignored; stroked arcs are right) –
    `quirk_check` proves it on a canonical file.  For the pygerber copy only, region arcs are replaced by chords
    (error <= max_err mm, far below a pixel), so the comparison checks contours, not pygerber's region arcs.
    Assumes FSLAX46 mm coordinates and G75 (what tr-out writes); gerbonara reads the unmodified file."""
    out = []
    inside = False
    mode = "G01"
    cx = cy = 0
    for stmt in text.split("*"):
        s = stmt.strip()
        prefix = ""
        if s.startswith("%"):
            # "%TA…" opens an extended command; "%\nG36" closes the previous one and holds a normal statement
            if len(s) == 1 or not s[1].isspace():
                out.append(stmt)
                continue
            prefix, s = "%\n", s[1:].strip()
        for g in ("G01", "G02", "G03"):
            if s.startswith(g):
                mode = g
        if s.startswith("G36"):
            inside = True
        elif s.startswith("G37"):
            inside = False
        vals = dict(COORD.findall(s))
        nx = int(vals.get("X", cx))
        ny = int(vals.get("Y", cy))
        if inside and mode in ("G02", "G03") and s.endswith("D01") and ("X" in vals or "Y" in vals):
            ox, oy = cx + int(vals.get("I", 0)), cy + int(vals.get("J", 0))
            r = math.hypot(cx - ox, cy - oy) * scale
            a0 = math.atan2(cy - oy, cx - ox)
            a1 = math.atan2(ny - oy, nx - ox)
            if mode == "G03":
                sweep = (a1 - a0) % (2 * math.pi) or 2 * math.pi
            else:
                sweep = -((a0 - a1) % (2 * math.pi) or 2 * math.pi)
            step = 2 * math.acos(max(-1.0, 1 - max_err / r)) if r > max_err else math.pi / 2
            n = max(1, math.ceil(abs(sweep) / step))
            pts = []
            for k in range(1, n):
                t = a0 + sweep * k / n
                pts.append(f"X{round(ox + r / scale * math.cos(t))}Y{round(oy + r / scale * math.sin(t))}D01")
            pts.append(f"X{nx}Y{ny}D01")
            out.append(prefix + "G01")
            out.extend("\n" + q for q in pts)
            if mode != "G01":
                out.append("\n" + mode)  # keep the modal state for whatever follows
        else:
            out.append(stmt)
        cx, cy = nx, ny
    return "*".join(out)


AM_BLOCK = re.compile(r"%AM([A-Za-z_.$][\w.$]*)\*(.*?)%", re.S)
AD_MACRO = re.compile(r"%ADD(\d+)([A-Za-z_.$][\w.$]*)(?:,([^*]*))?\*%")


def macro_eval(expr, params):
    e = re.sub(r"\$(\d+)", lambda m: repr(params[int(m.group(1)) - 1]), expr.strip()).replace("x", "*").replace("X", "*")
    if not re.fullmatch(r"[-+*/().\d\se]*", e):
        raise ValueError(expr)
    return float(eval(e))  # arithmetic only (checked above)


def expand_rotated_circles(text):
    """pygerber 2.4.3 ignores the rotation of macro circle primitives (code 1, 6th modifier) – the centre is not
    rotated about the macro origin (`quirk_check`).  For the pygerber copy only, every aperture that instantiates a
    macro with a rotated circle gets its own macro with all modifiers evaluated and circle centres pre-rotated."""
    macros = {name: [p.strip() for p in body.split("*") if p.strip()] for name, body in AM_BLOCK.findall(text)}

    def needs(name):
        return any(p.split(",")[0] == "1" and len(p.split(",")) >= 6 for p in macros.get(name, []))

    def repl(m):
        num, name, args = m.group(1), m.group(2), m.group(3)
        if not needs(name):
            return m.group(0)
        params = [float(v) for v in args.split("X")] if args else []
        prims = []
        for p in macros[name]:
            f = p.split(",")
            if f[0].split()[0] == "0":  # comment primitive
                continue
            v = [macro_eval(x, params) for x in f[1:]]
            if f[0] == "1" and len(v) >= 5:
                a = math.radians(v[4])
                x, y = v[2], v[3]
                v = [v[0], v[1], x * math.cos(a) - y * math.sin(a), x * math.sin(a) + y * math.cos(a), 0.0]
            prims.append(",".join([f[0]] + [f"{q:.9f}".rstrip("0").rstrip(".") if q % 1 else str(int(q)) for q in v]))
        return f"%AMPGQ{num}*\n" + "*\n".join(prims) + f"*%\n%ADD{num}PGQ{num}*%"

    return AD_MACRO.sub(repl, text)


def pg_adapt(text):
    # Only the region-arc adapter: tr-out's macros place circles with pre-rotated centres (no circle rotation
    # modifier), so pygerber reads them unmodified; `expand_rotated_circles` stays for the quirk check that
    # documents why.
    return flatten_region_arcs(text)


def pg_render_text(text, dpmm):
    parsed = PgFile.from_str(text).parse()
    info = parsed.get_info()
    buf = io.BytesIO()
    parsed.render_raster(buf, color_scheme=SCHEME, dpmm=dpmm, image_format=ImageFormatEnum.PNG)
    buf.seek(0)
    img = np.asarray(Image.open(buf).convert("L")) > 127
    return img, tuple(float(v) for v in (info.min_x_mm, info.min_y_mm, info.max_x_mm, info.max_y_mm))


def pg_render(path, dpmm):
    return pg_render_text(pg_adapt(Path(path).read_text()), dpmm)


def rect_corners(r):
    """gerbonara 1.6.3 `Rectangle.to_arc_poly` returns the axis-aligned bounding box of a rotated rectangle (its
    `to_svg` is right); found by this very comparison (RotRect pads at 45°).  Corners computed here instead."""
    c, s = math.cos(r.rotation), math.sin(r.rotation)
    pts = []
    for dx, dy in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
        u, v = dx * r.w / 2, dy * r.h / 2
        pts.append((r.x + u * c - v * s, r.y + u * s + v * c))
    return pts


def flatten_arc_poly(poly, err):
    """Own chord flattening of a gerbonara ArcPoly (its `approximate_arcs` fails on arcs with r < error)."""
    pts = []
    for (x1, y1), (x2, y2), (cw, (cx, cy)) in poly.segments:
        pts.append((x1, y1))
        if cw is None:
            continue
        r = math.hypot(x1 - cx, y1 - cy)
        a0, a1 = math.atan2(y1 - cy, x1 - cx), math.atan2(y2 - cy, x2 - cx)
        sweep = -((a0 - a1) % (2 * math.pi) or 2 * math.pi) if cw else ((a1 - a0) % (2 * math.pi) or 2 * math.pi)
        step = 2 * math.acos(max(-1.0, 1 - err / r)) if r > err else math.pi / 2
        n = max(1, math.ceil(abs(sweep) / step))
        pts.extend((cx + r * math.cos(a0 + sweep * k / n), cy + r * math.sin(a0 + sweep * k / n)) for k in range(1, n))
    return pts


def draw_ring(img, flash, minx, maxy, dpmm):
    ap = flash.aperture
    k = 1.0 if ap.unit is None else ap.unit.convert_to(MM, 1.0)
    fk = 1.0 if flash.unit is None else flash.unit.convert_to(MM, 1.0)
    x, y = (flash.x * fk - minx) * dpmm, (maxy - flash.y * fk) * dpmm
    ro, ri = ap.diameter * k / 2 * dpmm, ap.hole_dia * k / 2 * dpmm
    x0, y0, x1, y1 = math.floor(x - ro) - 1, math.floor(y - ro) - 1, math.ceil(x + ro) + 1, math.ceil(y + ro) + 1
    mask = Image.new("L", (x1 - x0, y1 - y0), 0)
    md = ImageDraw.Draw(mask)
    md.ellipse((x - ro - x0, y - ro - y0, x + ro - x0, y + ro - y0), fill=255)
    md.ellipse((x - ri - x0, y - ri - y0, x + ri - x0, y + ri - y0), fill=0)
    img.paste(255 if flash.polarity_dark else 0, (x0, y0, x1, y1), mask)


def gb_render(path, dpmm, window, shape):
    g = GbFile.open(path)
    (bx0, by0), (bx1, by1) = g.bounding_box(unit="mm") if hasattr(g, "bounding_box") else ((0, 0), (0, 0))
    minx, _, _, maxy = window
    h, w = shape
    img = Image.new("L", (w, h), 0)
    d = ImageDraw.Draw(img)
    err = 0.25 / dpmm  # flattening error: a quarter pixel
    for obj in g.objects:
        hole = getattr(getattr(obj, "aperture", None), "hole_dia", None)
        if type(obj).__name__ == "Flash" and hole:
            # gerbonara 1.6.3 turns a flash of `C,<o>X<i>` into a circle of the flash polarity plus a DARK circle
            # for the hole; by the spec the hole is transparent (tr-out's clear relief donuts rely on that), so
            # only the ring is painted here.
            draw_ring(img, obj, minx, maxy, dpmm)
            continue
        for prim in obj.to_primitives(unit="mm"):
            if isinstance(prim, Rectangle):
                outline = rect_corners(prim)
            else:
                outline = flatten_arc_poly(prim.to_arc_poly(), err)
            pts = [((x - minx) * dpmm, (maxy - y) * dpmm) for x, y in outline]
            if len(pts) < 3:
                continue
            d.polygon(pts, fill=255 if prim.polarity_dark else 0)
    return np.asarray(img) > 127, (bx0, by0, bx1, by1)


def shifted(b, dx, dy):
    out = np.zeros_like(b)
    h, w = b.shape
    out[max(dy, 0):h + min(dy, 0), max(dx, 0):w + min(dx, 0)] = b[max(-dy, 0):h - max(dy, 0), max(-dx, 0):w - max(dx, 0)]
    return out


def register(a, b):
    """pygerber snaps every flash to the pixel grid with a constant ~1 px bias (measured: -1.1 px in x, -0.9 px in y
    at 20 px/mm for a flash at the origin); align the gerbonara raster by the whole-pixel shift (|d| <= 1) that
    minimises the XOR before comparing."""
    best = None
    for dy in (-1, 0, 1):
        for dx in (-1, 0, 1):
            c = shifted(b, dx, dy)
            x = int(np.count_nonzero(a ^ c))
            if best is None or x < best[0]:
                best = (x, c)
    return best[1]


def check(pg_path, gb_path, dpmm, tol=TOL):
    a, pg_box = pg_render(pg_path, dpmm)
    b, gb_box = gb_render(gb_path, dpmm, pg_box, a.shape)
    b = register(a, b)
    bad = int(np.count_nonzero(a & ~dilate(b, tol)) + np.count_nonzero(b & ~dilate(a, tol)))
    vals = [*pg_box, *gb_box]
    print(Path(gb_path).name, *(f"{v:.4f}" for v in vals), int(a.sum()), int(b.sum()), bad, flush=True)


def quirk_check():
    """Canonical file: region (0,0) -> G03 arc centre (0,2) -> (0,4) -> back.  By the spec the arc bulges to +X.
    Prints `quirk <raw ok> <adapted ok>` for region arcs, then for rotated macro circles; the Rust test expects
    `quirk 0 1 0 1 1` (region arcs, rotated macro circles, short edges of rectangle flashes) (if a future pygerber
    fixes the bug this fails and the adapter must go)."""
    src = ("%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG75*\nG36*\nX0Y0D02*\nG03X0Y4000000I0J2000000D01*\nG01*\n"
           "X0Y0D01*\nG37*\nM02*\n")
    res = []
    for adapt in (False, True):
        text = flatten_region_arcs(src) if adapt else src
        img, box = pg_render_text(text, 20)

        def px(x, y):
            r, c = int((box[3] - y) * 20), int((x - box[0]) * 20)
            return 0 <= r < img.shape[0] and 0 <= c < img.shape[1] and bool(img[r, c])

        right, left = px(1.5, 2.0), px(-1.5, 2.0)
        res.append(int(right and not left))
    circ = ("%FSLAX46Y46*%\n%MOMM*%\n%AMT*\n1,1,0.5,1,0,$1*%\n%ADD10T,90*%\n%ADD11C,0.01*%\nD11*\n"
            "X-2000000Y-2000000D03*\nX2000000Y2000000D03*\nD10*\nX0Y0D03*\nM02*\n")
    for adapt in (False, True):
        text = expand_rotated_circles(circ) if adapt else circ
        img, box = pg_render_text(text, 20)

        def px(x, y):
            r, c = int((box[3] - y) * 20), int((x - box[0]) * 20)
            return bool(img[r, c])

        # spec: circle at (1, 0) rotated 90° about the macro origin -> centre (0, 1)
        res.append(int(px(0, 1) and not px(1, 0)))
    # flashes of a 2.526 x 8.343 mm rectangle at places a fraction of a pixel apart: where does the right edge end?
    short = []
    for dpmm in (20, 30):
        for k in range(12):
            x = 5 + k * 0.0137
            rect = ("%FSLAX46Y46*%\n%MOMM*%\n%ADD10R,2.526X8.343*%\n%ADD11C,0.01*%\nD11*\nX-5000000Y-5000000D03*\n"
                    f"X15000000Y15000000D03*\nD10*\nX{round(x * 1e6)}Y5000000D03*\nM02*\n")
            img, box = pg_render_text(rect, dpmm)
            row = np.nonzero(img[int((box[3] - 5) * dpmm)])[0]
            short.append((x + 1.263 - box[0]) * dpmm - (row.max() + 1))
    # more than 2 px at both resolutions, never more than 3: this is what the tolerance of the test rests on
    n = len(short) // 2
    res.append(int(max(short[:n]) > 2 and max(short[n:]) > 2 and max(short) <= 3))
    print("quirk", *res, flush=True)


def main():
    if sys.argv[1] == "--quirk":
        quirk_check()
        return
    root = Path(sys.argv[1])
    dpmm, _, tol = sys.argv[2].partition(":")
    dpmm, tol = int(dpmm), int(tol or TOL)
    pairs = sys.argv[3:]
    if pairs:
        for p in pairs:
            x, y = p.split("=")
            check(root / x, root / y, dpmm, tol)
    else:
        for f in sorted(root.glob("*.gbr")):
            check(f, f, dpmm, tol)


main()
