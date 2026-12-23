"""Independent check of the silk clip (run 22): gerbonara (Apache-2.0) parses the clipped silk, the unclipped silk and
the solder mask of one side; its graphic primitives are filled with Pillow in one pixel grid and three properties are
counted (pixels, with a tolerance band of TOL px for rasteriser edge rounding):

  extra  = clipped ink outside the original ink                    (the clip must only remove)
  inside = clipped ink inside the mask opening grown by clearance  (nothing may remain there)
  lost   = original ink away from the grown opening that is gone   (nothing else may be removed)

usage: silk_clip_check.py <clipped.gbr> <orig.gbr> <mask.gbr> <clearance_mm> <dpmm>
stdout: `<extra> <inside> <lost> <clipped_px> <orig_px>`
"""

import math
import sys
import warnings

import numpy as np
from PIL import Image, ImageDraw

warnings.filterwarnings("ignore")

from gerbonara import GerberFile  # noqa: E402
from gerbonara.graphic_primitives import Rectangle  # noqa: E402

TOL = 2


def rect_corners(r):
    # gerbonara 1.6.3 `Rectangle.to_arc_poly` gives the bounding box of a rotated rectangle (see pygerber_check.py)
    c, s = math.cos(r.rotation), math.sin(r.rotation)
    return [(r.x + u * c - v * s, r.y + u * s + v * c)
            for u, v in ((-r.w / 2, -r.h / 2), (r.w / 2, -r.h / 2), (r.w / 2, r.h / 2), (-r.w / 2, r.h / 2))]


def flatten(poly, err):
    pts = []
    for (x1, y1), (x2, y2), (cw, (cx, cy)) in poly.segments:
        pts.append((x1, y1))
        if cw is None:
            continue
        r = math.hypot(x1 - cx, y1 - cy)
        a0, a1 = math.atan2(y1 - cy, x1 - cx), math.atan2(y2 - cy, x2 - cx)
        sw = -((a0 - a1) % (2 * math.pi) or 2 * math.pi) if cw else ((a1 - a0) % (2 * math.pi) or 2 * math.pi)
        step = 2 * math.acos(max(-1.0, 1 - err / r)) if r > err else math.pi / 2
        n = max(1, math.ceil(abs(sw) / step))
        pts.extend((cx + r * math.cos(a0 + sw * k / n), cy + r * math.sin(a0 + sw * k / n)) for k in range(1, n))
    return pts


def prims(path):
    out = []
    for obj in GerberFile.open(path).objects:
        out.extend(obj.to_primitives(unit="mm"))
    return out


def render(ps, window, dpmm):
    minx, miny, maxx, maxy = window
    w, h = int((maxx - minx) * dpmm) + 1, int((maxy - miny) * dpmm) + 1
    img = Image.new("L", (w, h), 0)
    d = ImageDraw.Draw(img)
    for p in ps:
        outline = rect_corners(p) if isinstance(p, Rectangle) else flatten(p.to_arc_poly(), 0.25 / dpmm)
        pts = [((x - minx) * dpmm, (maxy - y) * dpmm) for x, y in outline]
        if len(pts) >= 3:
            d.polygon(pts, fill=255 if p.polarity_dark else 0)
    return np.asarray(img) > 127


def disk_dilate(a, r):
    out = a.copy()
    h, w = a.shape
    for dy in range(-r, r + 1):
        for dx in range(-r, r + 1):
            if dx * dx + dy * dy > r * r or (dx == 0 and dy == 0):
                continue
            ys, yd = (slice(dy, h), slice(0, h - dy)) if dy >= 0 else (slice(0, h + dy), slice(-dy, h))
            xs, xd = (slice(dx, w), slice(0, w - dx)) if dx >= 0 else (slice(0, w + dx), slice(-dx, w))
            out[yd, xd] |= a[ys, xs]
    return out


def main():
    clipped, orig, mask = (prims(p) for p in sys.argv[1:4])
    clearance, dpmm = float(sys.argv[4]), int(sys.argv[5])
    xs, ys = [], []
    for p in orig + mask:
        (x0, y0), (x1, y1) = p.bounding_box()
        xs += [x0, x1]
        ys += [y0, y1]
    window = (min(xs) - 1, min(ys) - 1, max(xs) + 1, max(ys) + 1)
    c, o, m = (render(ps, window, dpmm) for ps in (clipped, orig, mask))
    grown = disk_dilate(m, round(clearance * dpmm))
    extra = int(np.count_nonzero(c & ~disk_dilate(o, TOL)))
    inside = int(np.count_nonzero(c & ~disk_dilate(~grown, TOL)))
    lost = int(np.count_nonzero(o & ~disk_dilate(grown, TOL) & ~disk_dilate(c, TOL)))
    print(extra, inside, lost, int(c.sum()), int(o.sum()), flush=True)


main()
