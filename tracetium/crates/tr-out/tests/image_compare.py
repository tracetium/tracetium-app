"""Compare one layer of a document (IPC-2581, ODB++) with the Gerber file of the same layer (test-only).

The writers may put the same image into different objects, because each follows its own reference: the Gerber file
flashes a copper fill as a rectangle, writes a full circle as one arc and a pour as a dark outline with clear holes;
IPC-2581 keeps the fill and the pour as contours and the circle as two arcs; ODB++ writes a text as one surface.
Counts of objects therefore say nothing about such objects. `compare` works in two steps:
1. every object that has the same form on both sides must be there with the same numbers (nm), width and polarity;
2. what is left must be of a kind that has two forms, and must cover the same area.
The area is compared on scan lines across every geometry event slab (vertices, boundary intersections, contour/line
centers, and STEP subdivisions): the painted stretches are calculated from the geometry (no pixels), dark and clear
objects in drawing order. A stretch may differ by TOL, the chords of rounded text strokes.

Objects, in drawing order (numbers in nm):
  ("F", x, y, dark)                                 flash (the size is checked by the caller)
  ("L", x1, y1, x2, y2, width, dark)                line with round ends
  ("A", x1, y1, x2, y2, cx, cy, cw, width, dark)    arc, a full circle has start = end
  ("R", [[(x, y), ...], ...], dark)                 region: contours, even-odd
"""
import math
from collections import Counter

STEP = 25_000
TOL = 2_000


def flat_arc(p, q, c, cw, err=200):
    """Points after `p` up to `q` on the arc around `c`."""
    r = math.hypot(p[0] - c[0], p[1] - c[1])
    a0, a1 = math.atan2(p[1] - c[1], p[0] - c[0]), math.atan2(q[1] - c[1], q[0] - c[0])
    sweep = (a1 - a0) % (2 * math.pi) or 2 * math.pi
    if cw: sweep = sweep - 2 * math.pi or -2 * math.pi
    step = 2 * math.acos(max(-1.0, 1 - err / r)) if r > err else math.pi / 2
    n = max(1, math.ceil(abs(sweep) / step))
    return [(c[0] + r * math.cos(a0 + sweep * k / n), c[1] + r * math.sin(a0 + sweep * k / n)) for k in range(1, n)] + [q]


def is_solid_rect_flash(o):
    """True only for a Gerber flash whose aperture is a positive-size standard rectangle with no hole."""
    if type(o).__name__ != "Flash": return False
    ap = getattr(o, "aperture", None)
    return (type(ap).__name__ == "RectangleAperture"
            and float(ap.w) > 0 and float(ap.h) > 0
            and not (ap.hole_dia is not None and float(ap.hole_dia) != 0))


def gerber_objects(path, is_fill, dx=0, dy=0, kept=lambda o: True):
    """The objects gerbonara reads from a Gerber file, moved by (-dx, -dy); flashes for which `is_fill` holds and that
    are solid rectangle apertures become the rectangle they paint, objects for which `kept` does not hold are left
    out."""
    from gerbonara import GerberFile
    from gerbonara.utils import MM

    nm = lambda v: int(round(float(v) * 1_000_000))
    out = []
    for o in filter(kept, GerberFile.open(path).objects):
        t, dark = type(o).__name__, bool(o.polarity_dark)
        at = lambda x, y: (nm(x) - dx, nm(y) - dy)
        if t == "Flash" and is_fill(o) and is_solid_rect_flash(o):
            (x0, y0), (x1, y1) = o.bounding_box(MM)
            (x0, y0), (x1, y1) = at(x0, y0), at(x1, y1)
            out.append(("R", [[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]], dark))
        elif t == "Flash": out.append(("F", *at(o.x, o.y), dark))
        elif t == "Line": out.append(("L", *at(o.x1, o.y1), *at(o.x2, o.y2), nm(o.aperture.equivalent_width(MM)), dark))
        elif t == "Arc":
            p = at(o.x1, o.y1)
            out.append(("A", *p, *at(o.x2, o.y2), p[0] + nm(o.cx), p[1] + nm(o.cy), bool(o.clockwise), nm(o.aperture.equivalent_width(MM)), dark))
        elif t == "Region":
            pts = [at(*o.outline[0])]
            for (x, y), arc in zip(o.outline[1:], o.arc_centers or [None] * len(o.outline)):
                q = at(x, y)
                if arc and arc[1]: pts += flat_arc(pts[-1], q, at(*arc[1]), bool(arc[0]))
                else: pts.append(q)
            out.append(("R", [pts[:-1] if pts[0] == pts[-1] else pts], dark))
        else: raise ValueError(f"unexpected Gerber object {t}")
    return out


def merge_circles(objs):
    """Two half circles that follow each other become one full circle, as the Gerber file writes it."""
    out = []
    for o in objs:
        p = out[-1] if out else None
        if (o[0] == "A" and p and p[0] == "A" and p[5:] == o[5:] and p[1:3] != p[3:5] and p[3:5] == o[1:3]
                and o[3:5] == p[1:3] and p[1] + p[3] == 2 * p[5] and p[2] + p[4] == 2 * p[6]):
            out[-1] = p[:3] + p[1:3] + p[5:]
        else:
            out.append(o)
    return out


def key(o):
    """The same object in either direction and from either end has the same key."""
    if o[0] == "L": return ("L", *sorted((o[1:3], o[3:5])), *o[5:])
    if o[0] == "A" and o[1:3] != o[3:5] and (o[3:5], o[1:3]) < (o[1:3], o[3:5]):
        return ("A", *o[3:5], *o[1:3], *o[5:7], not o[7], *o[8:])
    if o[0] == "A" and o[1:3] == o[3:5]:
        return ("O", o[5], o[6], round(math.hypot(o[1] - o[5], o[2] - o[6])), *o[8:])
    if o[0] == "R":
        rings = []
        for c in o[1]:
            c = [p for i, p in enumerate(c) if p != c[i - 1]]
            k = min(range(len(c)), key=lambda i: c[i]) if c else 0
            f = c[k:] + c[:k]; b = [f[0]] + f[:0:-1] if f else f
            rings.append(tuple(min(f, b)))
        return ("R", tuple(sorted(rings)), o[2])
    return o


def spans(o, y):
    """Stretches of the object on the horizontal line `y`."""
    if o[0] == "R":
        xs = []
        for c in o[1]:
            for (x1, y1), (x2, y2) in zip(c, c[1:] + c[:1]):
                if (y1 > y) != (y2 > y): xs.append(x1 + (y - y1) * (x2 - x1) / (y2 - y1))
        xs.sort()
        return list(zip(xs[::2], xs[1::2]))
    x1, y1, x2, y2, w = o[1:6]
    r = w / 2; xs = []
    for cx, cy in ((x1, y1), (x2, y2)):
        if abs(y - cy) < r: h = math.sqrt(r * r - (y - cy) ** 2); xs += [cx - h, cx + h]
    n = math.hypot(x2 - x1, y2 - y1)
    if n:
        ux, uy = -(y2 - y1) / n * r, (x2 - x1) / n * r
        q = [(x1 + ux, y1 + uy), (x2 + ux, y2 + uy), (x2 - ux, y2 - uy), (x1 - ux, y1 - uy)]
        for (ax, ay), (bx, by) in zip(q, q[1:] + q[:1]):
            if (ay > y) != (by > y): xs.append(ax + (y - ay) * (bx - ax) / (by - ay))
    return [(min(xs), max(xs))] if xs else []


def y_range(o):
    if o[0] == "R":
        ys = [p[1] for c in o[1] for p in c]
        return min(ys), max(ys)
    return min(o[2], o[4]) - o[5] / 2, max(o[2], o[4]) + o[5] / 2


def union(s):
    out = []
    for a, b in sorted(s):
        if out and a <= out[-1][1]: out[-1] = (out[-1][0], max(b, out[-1][1]))
        else: out.append((a, b))
    return out


def minus(s, t):
    out = []
    t = union(t)
    for a, b in union(s):
        for c, d in t:
            if d <= a: continue
            if c >= b: break
            if c > a: out.append((a, c))
            a = max(a, d)
            if a >= b: break
        if a < b: out.append((a, b))
    return out


class Image:
    def __init__(self, objs):
        self.objs = objs
        self.rows = {}
        for o in objs:
            if o[0] == "R":
                by_k = {}
                for c in o[1]:
                    n = len(c)
                    for j in range(n):
                        x1, y1 = c[j]
                        x2, y2 = c[(j + 1) % n]
                        if y1 == y2: continue
                        lo, hi = (y1, y2) if y1 < y2 else (y2, y1)
                        slope = (x2 - x1) / (y2 - y1)
                        edge = (x1, y1, y2, slope)
                        for k in range(math.floor((lo - 2 * TOL) / STEP), math.floor((hi + 2 * TOL) / STEP) + 1):
                            by_k.setdefault(k, []).append(edge)
                dark = o[2]
                for k, edges in by_k.items():
                    self.rows.setdefault(k, []).append(("R", edges, dark))
            else:
                lo, hi = y_range(o)
                for k in range(math.floor((lo - 2 * TOL) / STEP), math.floor((hi + 2 * TOL) / STEP) + 1):
                    self.rows.setdefault(k, []).append(("L", o, o[-1]))

    def painted(self, k, y):
        s = []
        for kind, data, dark in self.rows.get(k, ()):
            if kind == "R":
                xs = [x1 + (y - y1) * slope for x1, y1, y2, slope in data if (y1 > y) != (y2 > y)]
                if not xs: continue
                xs.sort()
                t = list(zip(xs[::2], xs[1::2]))
            else:
                t = spans(data, y)
                if not t: continue
            s = union(s + t) if dark else minus(s, t)
        return s


def _seg_circle_ys(seg, circ, out):
    """Append y-coordinates where a non-horizontal segment intersects a circle strictly between its endpoints."""
    by1, by2, bxmin, bxmax, bx1, bx2 = seg
    _, _, cxmin, cxmax, cx, cy, r = circ
    if bxmax < cxmin or cxmax < bxmin:
        return
    dx, dy = bx2 - bx1, by2 - by1
    fx, fy = bx1 - cx, by1 - cy
    a_coef = dx * dx + dy * dy
    b_coef = 2.0 * (fx * dx + fy * dy)
    c_coef = fx * fx + fy * fy - r * r
    disc = b_coef * b_coef - 4.0 * a_coef * c_coef
    if disc >= 0.0:
        sq = math.sqrt(disc)
        inv = 0.5 / a_coef
        for t in ((-b_coef - sq) * inv, (-b_coef + sq) * inv):
            if 0.0 < t < 1.0:
                out.append(by1 + t * dy)


def _boundary_intersections_ys(segs, circles):
    """Return y-coordinates of interior intersections among non-horizontal boundary segments and circles."""
    out = []
    items = [(s[0], 0, s) for s in segs]
    items.extend((cy - r, 1, (cy - r, cy + r, cx - r, cx + r, cx, cy, r)) for cx, cy, r in circles)
    items.sort(key=lambda it: it[0])
    active_s, active_c = [], []
    for y_lo, kind, item in items:
        if active_s:
            active_s = [a for a in active_s if a[1] > y_lo]
        if active_c:
            active_c = [c for c in active_c if c[1] > y_lo]
        if kind == 0:
            by1, by2, bxmin, bxmax, bx1, bx2 = item
            bdx, bdy = bx2 - bx1, by2 - by1
            for ay1, ay2, axmin, axmax, ax1, ax2 in active_s:
                if axmax < bxmin or bxmax < axmin:
                    continue
                adx, ady = ax2 - ax1, ay2 - ay1
                denom = adx * bdy - ady * bdx
                if denom == 0:
                    continue
                dx, dy = bx1 - ax1, by1 - ay1
                t = (dx * bdy - dy * bdx) / denom
                if 0.0 < t < 1.0:
                    u = (dx * ady - dy * adx) / denom
                    if 0.0 < u < 1.0:
                        out.append(ay1 + t * ady)
            for c in active_c:
                _seg_circle_ys(item, c, out)
            active_s.append(item)
        else:
            _, _, cxmin, cxmax, cx2, cy2, r2 = item
            for _, _, axmin, axmax, cx1, cy1, r1 in active_c:
                if axmax < cxmin or cxmax < axmin:
                    continue
                dx, dy = cx2 - cx1, cy2 - cy1
                d2 = dx * dx + dy * dy
                if d2 == 0:
                    continue
                d = math.sqrt(d2)
                if d > r1 + r2 or d < abs(r1 - r2):
                    continue
                aa = (r1 * r1 - r2 * r2 + d2) / (2.0 * d)
                h2 = r1 * r1 - aa * aa
                ym = cy1 + aa * dy / d
                if h2 > 0.0:
                    hy = math.sqrt(h2) * dx / d
                    out.append(ym + hy)
                    out.append(ym - hy)
                else:
                    out.append(ym)
            for s in active_s:
                _seg_circle_ys(s, item, out)
            active_c.append(item)
    return out


def scan_ys(objs):
    """Scan-line coordinates covering vertices, boundary intersections, contour/line centers, and STEP subdivisions."""
    events = set()
    delta = {}
    ys = set()
    seg_set = set()
    circles = set()
    for o in objs:
        if o[0] == "R":
            olo, ohi = math.inf, -math.inf
            for c in o[1]:
                if not c: continue
                n = len(c)
                clo, chi = math.inf, -math.inf
                for j in range(n):
                    x1, y1 = c[j]
                    x2, y2 = c[(j + 1) % n]
                    events.add(y1)
                    if y1 < clo: clo = y1
                    if y1 > chi: chi = y1
                    if y1 != y2:
                        seg_set.add((y1, y2, x1, x2) if y1 < y2 else (y2, y1, x2, x1))
                if chi > clo:
                    ys.add((clo + chi) / 2)
                    if clo < olo: olo = clo
                    if chi > ohi: ohi = chi
            if ohi > olo:
                delta[olo] = delta.get(olo, 0) + 1
                delta[ohi] = delta.get(ohi, 0) - 1
        else:
            x1, y1, x2, y2, w = o[1:6]
            r = w / 2
            lo, hi = min(y1, y2) - r, max(y1, y2) + r
            events.update((lo, y1 - r, y1, y1 + r, y2 - r, y2, y2 + r, hi))
            if r > 0:
                circles.add((x1, y1, r))
                circles.add((x2, y2, r))
            n = math.hypot(x2 - x1, y2 - y1)
            if n and r > 0:
                ux, uy = -(y2 - y1) / n * r, (x2 - x1) / n * r
                for (ax, ay), (bx, by) in (((x1 + ux, y1 + uy), (x2 + ux, y2 + uy)),
                                           ((x1 - ux, y1 - uy), (x2 - ux, y2 - uy))):
                    events.add(ay)
                    events.add(by)
                    if ay != by:
                        seg_set.add((ay, by, ax, bx) if ay < by else (by, ay, bx, ax))
            if hi > lo:
                ys.add((lo + hi) / 2)
                delta[lo] = delta.get(lo, 0) + 1
                delta[hi] = delta.get(hi, 0) - 1
    segs = [(y1, y2, x1 if x1 < x2 else x2, x2 if x1 < x2 else x1, x1, x2) for y1, y2, x1, x2 in seg_set]
    events.update(_boundary_intersections_ys(segs, circles))
    ev = sorted(events)
    active = 0
    for y0, y1 in zip(ev, ev[1:]):
        active += delta.get(y0, 0)
        gap = y1 - y0
        if active <= 0 or gap <= 1e-3: continue
        if gap <= 500:
            ys.add(y0 + gap * 0.5)
        elif gap <= STEP:
            ys.add(y0 + min(gap * 0.1, 200))
            ys.add(y0 + gap * 0.5)
            ys.add(y1 - min(gap * 0.1, 200))
            if gap > 2 * TOL + 100:
                ys.add(y0 + TOL + 50)
                ys.add(y1 - TOL - 50)
        else:
            ys.add(y0 + 200)
            ys.add(y0 + TOL + 50)
            ys.add(y1 - TOL - 50)
            ys.add(y1 - 200)
            n = math.ceil(gap / STEP) | 1
            for j in range(n):
                ys.add(y0 + gap * (j + 0.5) / n)
    return sorted(ys)


def turned(o):
    """The object with x and y exchanged."""
    if o[0] == "R": return ("R", [[(y, x) for x, y in c] for c in o[1]], o[2])
    return ("L", o[2], o[1], o[4], o[3], *o[5:])


def one_way(a, b, axis):
    ia, ib = Image(a), Image(b)
    ys = scan_ys(a + b)
    for y in ys:
        k = math.floor(y / STEP)
        pa, pb = ia.painted(k, y), ib.painted(k, y)
        for what, s, t, other in (("document", pa, pb, ib), ("Gerber", pb, pa, ia)):
            rest = [v for v in minus(s, t) if v[1] - v[0] > 1]
            if rest:
                near = [(p - TOL, q + TOL) for dy in (-TOL, 0, TOL) for p, q in other.painted(k, y + dy)]
                rest = [v for v in minus(rest, near) if v[1] - v[0] > 1]
            if rest:
                p, q = rest[0]
                return f"painted in the {what} only: {axis[0]} {p / 1e6:.4f} to {q / 1e6:.4f}, {axis[1]} {y / 1e6:.4f} mm", len(ys)
    return None, len(ys)


def area_difference(a, b):
    """First place painted on one side only (`None` = same area) and the number of lines compared. Lines along x do not
    see an edge along x that lies between two of them, so the area is compared on lines along y too."""
    why, n = one_way(a, b, "xy")
    if why: return why, n
    why, m = one_way([turned(o) for o in a], [turned(o) for o in b], "yx")
    return why, n + m


def left_over(a, b):
    """The objects of `a` and `b` that have no equal partner on the other side."""
    ca, cb = Counter(map(key, a)), Counter(map(key, b))
    out = []
    for objs, rest in ((a, ca - cb), (b, cb - ca)):
        mine = []
        for o in objs:
            k = key(o)
            if rest[k] > 0: rest[k] -= 1; mine.append(o)
        out.append(mine)
    return out


def runs(objs):
    """The objects split where the polarity changes. The order inside a run has no effect on the image."""
    out = []
    for o in objs:
        if not out or out[-1][0][-1] != o[-1]: out.append([])
        out[-1].append(o)
    return out


def compare_run(a, b, kinds):
    """As `compare`, for two lists of objects without a change of polarity, or where no clear object cuts anything but
    objects of `kinds`."""
    ra, rb = left_over(a, b)
    if not ra and not rb: return None, 0
    for what, rest in (("document", ra), ("Gerber", rb)):
        # a document has no lines in place of something else, only surfaces
        bad = [o for o in rest if o[0] not in (kinds if what == "Gerber" else kinds.replace("L", ""))]
        if bad: return f"{len(bad)} objects in the {what} only, first {str(bad[0])[:160]}", 0
    ra, rb = [o for o in a if o[0] in kinds], [o for o in b if o[0] in kinds]
    if not any(o[-1] for o in ra + rb): ra, rb = [o[:-1] + (True,) for o in ra], [o[:-1] + (True,) for o in rb]
    return area_difference(ra, rb)


def compare(doc, gerber, kinds):
    """Error text or `None`, and the number of lines of the area comparison (0 = every object had an equal partner).
    `kinds` = the kinds of objects ("L", "R") that may have another form on the other side."""
    a, b = merge_circles(doc), merge_circles(gerber)
    na, nb = runs(a), runs(b)
    if [r[0][-1] for r in na] == [r[0][-1] for r in nb]:
        got = [compare_run(x, y, kinds) for x, y in zip(na, nb)]
        why = next((w for w, _ in got if w), None)
        if not why: return None, sum(n for _, n in got)
    else: why = None
    # the polarity changes at other places: the whole image, provided a clear object cuts nothing left out of the area
    for what, objs in (("document", a), ("Gerber", b)):
        last = max((i for i, o in enumerate(objs) if not o[-1]), default=0)
        if any(o[0] not in kinds for o in objs[:last]): return why or f"clear objects of the {what} cut other objects", 0
    return compare_run(a, b, kinds)
