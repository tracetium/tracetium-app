"""Reference comparison (b): the frozen reference (Python legacy prototype, run as a black box) and tr-out both write a
fabrication set of the same synthetic board; this script compares them layer by layer.  Only the OUTPUT files are
read (gerbonara, Apache-2.0, as the parser) – never the reference's writer source.

usage: reference_check.py <ref_dir> <tr_dir> <dpmm> <ref_name>=<tr_name> ...
  .gbr pairs are rasterised by the same gerbonara + Pillow fill in one common pixel window (no registration: one
  rasteriser, so identical geometry gives identical pixels up to edge rounding of 1 px);
  .drl pairs are compared hole by hole (position and diameter, 1 um tolerance).

stdout, one line per pair:
  G <ref_name> <tr_name> <ref_dark> <tr_dark> <bad> <ref_filefunction>|<tr_filefunction>
  D <ref_name> <tr_name> <ref_holes> <tr_holes> <unmatched> <max_diameter_delta_um>
bad = pixels dark in one image whose 1-pixel neighbourhood is not dark in the other.
"""

import math
import re
import sys
import warnings

import numpy as np
from PIL import Image, ImageDraw

warnings.filterwarnings("ignore")

from gerbonara import ExcellonFile, GerberFile  # noqa: E402
from gerbonara.graphic_primitives import Rectangle  # noqa: E402
from gerbonara.utils import MM  # noqa: E402

TOL = 1  # pixels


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


def rect_corners(r):
    # gerbonara 1.6.3 Rectangle.to_arc_poly returns the bbox of a rotated rectangle (see pygerber_check.py).
    c, s = math.cos(r.rotation), math.sin(r.rotation)
    return [(r.x + u * r.w / 2 * c - v * r.h / 2 * s, r.y + u * r.w / 2 * s + v * r.h / 2 * c)
            for u, v in ((-1, -1), (1, -1), (1, 1), (-1, 1))]


def flatten_arc_poly(poly, err):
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


def prims(path):
    g = GerberFile.open(path)
    out = []
    for obj in g.objects:
        ap = getattr(obj, "aperture", None)
        if type(obj).__name__ == "Flash" and getattr(ap, "hole_dia", None):
            k = 1.0 if ap.unit is None else ap.unit.convert_to(MM, 1.0)
            fk = 1.0 if obj.unit is None else obj.unit.convert_to(MM, 1.0)
            out.append(("ring", obj.x * fk, obj.y * fk, ap.diameter * k / 2, ap.hole_dia * k / 2, obj.polarity_dark))
            continue
        for p in obj.to_primitives(unit="mm"):
            out.append(("prim", p))
    return out, file_function(path)


def file_function(path):
    m = re.search(r"%TF\.FileFunction,([^*]*)\*%", open(path, encoding="latin-1").read())
    return m.group(1) if m else "-"


def bbox(ps, err):
    xs, ys = [], []
    for p in ps:
        if p[0] == "ring":
            _, x, y, ro, _, _ = p
            xs += [x - ro, x + ro]
            ys += [y - ro, y + ro]
        else:
            pr = p[1]
            pts = rect_corners(pr) if isinstance(pr, Rectangle) else flatten_arc_poly(pr.to_arc_poly(), err)
            xs += [q[0] for q in pts]
            ys += [q[1] for q in pts]
    return (min(xs), min(ys), max(xs), max(ys)) if xs else None


def render(ps, dpmm, minx, maxy, w, h):
    img = Image.new("L", (w, h), 0)
    d = ImageDraw.Draw(img)
    err = 0.25 / dpmm
    for p in ps:
        if p[0] == "ring":
            _, x, y, ro, ri, dark = p
            px, py = (x - minx) * dpmm, (maxy - y) * dpmm
            ro, ri = ro * dpmm, ri * dpmm
            x0, y0, x1, y1 = math.floor(px - ro) - 1, math.floor(py - ro) - 1, math.ceil(px + ro) + 1, math.ceil(py + ro) + 1
            mask = Image.new("L", (x1 - x0, y1 - y0), 0)
            md = ImageDraw.Draw(mask)
            md.ellipse((px - ro - x0, py - ro - y0, px + ro - x0, py + ro - y0), fill=255)
            md.ellipse((px - ri - x0, py - ri - y0, px + ri - x0, py + ri - y0), fill=0)
            img.paste(255 if dark else 0, (x0, y0, x1, y1), mask)
            continue
        pr = p[1]
        outline = rect_corners(pr) if isinstance(pr, Rectangle) else flatten_arc_poly(pr.to_arc_poly(), err)
        pts = [((x - minx) * dpmm, (maxy - y) * dpmm) for x, y in outline]
        if len(pts) >= 3:
            d.polygon(pts, fill=255 if pr.polarity_dark else 0)
    return np.asarray(img) > 127


def gerber_pair(ref, es, dpmm, rn, en):
    a, fa = prims(ref)
    b, fb = prims(es)
    boxes = [x for x in (bbox(a, 0.01), bbox(b, 0.01)) if x]
    if not boxes:
        print("G", rn, en, 0, 0, 0, f"{fa}|{fb}")
        return
    minx = min(x[0] for x in boxes) - 1
    miny = min(x[1] for x in boxes) - 1
    maxx = max(x[2] for x in boxes) + 1
    maxy = max(x[3] for x in boxes) + 1
    w, h = math.ceil((maxx - minx) * dpmm), math.ceil((maxy - miny) * dpmm)
    ra = render(a, dpmm, minx, maxy, w, h)
    rb = render(b, dpmm, minx, maxy, w, h)
    bad = int(np.count_nonzero(ra & ~dilate(rb, TOL)) + np.count_nonzero(rb & ~dilate(ra, TOL)))
    print("G", rn, en, int(ra.sum()), int(rb.sum()), bad, f"{fa}|{fb}".replace(" ", "_"), flush=True)


def holes(path):
    f = ExcellonFile.open(path)
    out = []
    for o in f.objects:
        k = 1.0 if o.unit is None else o.unit.convert_to(MM, 1.0)
        ak = 1.0 if o.tool.unit is None else o.tool.unit.convert_to(MM, 1.0)
        if type(o).__name__ == "Flash":
            out.append((round(o.x * k, 4), round(o.y * k, 4), o.tool.diameter * ak))
        else:  # slot: both ends
            out.append((round(o.x1 * k, 4), round(o.y1 * k, 4), o.tool.diameter * ak))
            out.append((round(o.x2 * k, 4), round(o.y2 * k, 4), o.tool.diameter * ak))
    return out


def drill_pair(ref, es, rn, en):
    a, b = holes(ref), holes(es)
    left = list(b)
    unmatched, dmax = 0, 0.0
    for x, y, d in a:
        j = next((i for i, (u, v, _) in enumerate(left) if abs(u - x) <= 0.001 and abs(v - y) <= 0.001), None)
        if j is None:
            unmatched += 1
            continue
        dmax = max(dmax, abs(left[j][2] - d) * 1000)
        left.pop(j)
    print("D", rn, en, len(a), len(b), unmatched + len(left), f"{dmax:.3f}", flush=True)


def main():
    ref_dir, tr_dir, dpmm = sys.argv[1], sys.argv[2], float(sys.argv[3])
    for pair in sys.argv[4:]:
        rn, en = pair.split("=", 1)
        r, e = f"{ref_dir}/{rn}", f"{tr_dir}/{en}"
        if rn.endswith(".drl"):
            drill_pair(r, e, rn, en)
        else:
            gerber_pair(r, e, dpmm, rn, en)


if __name__ == "__main__":
    main()
