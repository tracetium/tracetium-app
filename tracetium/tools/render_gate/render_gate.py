#!/usr/bin/env python3
"""Render gate, phase 4: compare OUR vector PDF of a sheet with a reference PDF of the same sheet.

Both PDFs become primitive lists in sheet mils:
  lines  - runs of collinear stroke segments (a dashed line is one run with its on / gap lengths)
  curves - stroked Bezier chains (arcs, circles, ellipses)
  fills  - filled regions (bounding box, area, colour)
  images - placed pictures (bounding box)
  texts  - text runs (string, origin, height, rotation, colour)
Vectors are read from `pdftocairo -svg` (any producer, all transforms resolved), text runs from the page
content stream (pypdf), the coarse picture diff from `pdftocairo -png` (200 dpi, 5 px blur: half-pixel shifts are no change).

Every primitive of one side is paired with the nearest primitive of the other side and counted as
`matched`, `differ` (with the attribute that differs), `only-ours` or `only-reference`.
The report holds counts only; `--details` writes the single primitives (may hold texts of the document:
keep that file where the document may be).

Usage:
  render_gate.py compare OURS.pdf REFERENCE.pdf [options]      exit 0 = no difference, 1 = differences
  render_gate.py dump FILE.pdf [--page N]                       primitive counts of one file
Needs: pdftocairo (poppler), pypdf; Pillow for the picture diff (skipped with a note when missing).
"""
import argparse
import json
import math
import os
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

MIL_PER_PT = 1000.0 / 72.0
EPS = 1e-9

# ----------------------------------------------------------------------------------------------- matrices


def mat_mul(m1, m2):
    """Apply m1, then m2 (PDF row-vector convention, [a b c d e f])."""
    a1, b1, c1, d1, e1, f1 = m1
    a2, b2, c2, d2, e2, f2 = m2
    return (
        a1 * a2 + b1 * c2,
        a1 * b2 + b1 * d2,
        c1 * a2 + d1 * c2,
        c1 * b2 + d1 * d2,
        e1 * a2 + f1 * c2 + e2,
        e1 * b2 + f1 * d2 + f2,
    )


def mat_pt(m, x, y):
    return (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])


IDENT = (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)

# ------------------------------------------------------------------------------------------- SVG vectors

NUM = r"[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?"


def parse_transform(s):
    m = IDENT
    for name, args in re.findall(r"(\w+)\s*\(([^)]*)\)", s or ""):
        v = [float(x) for x in re.findall(NUM, args)]
        if name == "matrix" and len(v) == 6:
            t = tuple(v)
        elif name == "translate":
            t = (1, 0, 0, 1, v[0], v[1] if len(v) > 1 else 0.0)
        elif name == "scale":
            t = (v[0], 0, 0, v[1] if len(v) > 1 else v[0], 0, 0)
        elif name == "rotate":
            a = math.radians(v[0])
            t = (math.cos(a), math.sin(a), -math.sin(a), math.cos(a), 0, 0)
        else:
            raise ValueError(f"unsupported SVG transform: {name}")
        m = mat_mul(t, m)
    return m


def parse_colour(s):
    """-> (r, g, b) 0..255 or None for none / unknown paint."""
    if s is None:
        return None
    s = s.strip()
    if s in ("none", "transparent") or s.startswith("url("):
        return None
    m = re.match(r"rgba?\(([^)]*)\)", s)
    if m:
        out = []
        for part in m.group(1).split(",")[:3]:
            part = part.strip()
            v = float(part[:-1]) * 2.55 if part.endswith("%") else float(part)
            out.append(max(0, min(255, int(round(v)))))
        return tuple(out)
    if s.startswith("#"):
        h = s[1:]
        if len(h) == 3:
            h = "".join(c * 2 for c in h)
        return tuple(int(h[i : i + 2], 16) for i in (0, 2, 4))
    return {"black": (0, 0, 0), "white": (255, 255, 255)}.get(s)


STYLE_KEYS = (
    "fill",
    "stroke",
    "stroke-width",
    "stroke-dasharray",
    "stroke-dashoffset",
    "fill-opacity",
    "stroke-opacity",
    "opacity",
)


def element_style(el, inherited):
    st = dict(inherited)
    for k in STYLE_KEYS:
        if el.get(k) is not None:
            st[k] = el.get(k)
    for part in (el.get("style") or "").split(";"):
        if ":" in part:
            k, v = part.split(":", 1)
            if k.strip() in STYLE_KEYS:
                st[k.strip()] = v.strip()
    return st


def parse_path(d):
    """SVG path data (absolute M L H V C Z, as cairo writes it) -> subpaths.
    A subpath = (items, closed); item = ('L', p0, p1) or ('C', p0, c1, c2, p3)."""
    toks = re.findall(r"[MLHVCZmlhvcz]|" + NUM, d or "")
    subs, items, cur, start, i, cmd = [], [], None, None, 0, None

    def flush(closed):
        nonlocal items
        if items:
            subs.append((items, closed))
        items = []

    def num():
        nonlocal i
        v = float(toks[i])
        i += 1
        return v

    while i < len(toks):
        if re.match(r"[A-Za-z]", toks[i]):
            cmd = toks[i]
            i += 1
            if cmd in "Zz":
                if cur is not None and start is not None:
                    if math.dist(cur, start) > 1e-7:
                        items.append(("L", cur, start))
                    cur = start
                flush(True)
                continue
        if cmd == "M":
            flush(False)
            cur = start = (num(), num())
            cmd = "L"
        elif cmd == "L":
            p = (num(), num())
            items.append(("L", cur, p))
            cur = p
        elif cmd == "H":
            p = (num(), cur[1])
            items.append(("L", cur, p))
            cur = p
        elif cmd == "V":
            p = (cur[0], num())
            items.append(("L", cur, p))
            cur = p
        elif cmd == "C":
            c1, c2, p = (num(), num()), (num(), num()), (num(), num())
            items.append(("C", cur, c1, c2, p))
            cur = p
        else:
            raise ValueError(f"unsupported SVG path command: {cmd}")
    flush(False)
    return subs


def bezier_points(p0, c1, c2, p3, n=12):
    out = []
    for k in range(1, n + 1):
        t = k / n
        u = 1 - t
        out.append(
            (
                u**3 * p0[0] + 3 * u * u * t * c1[0] + 3 * u * t * t * c2[0] + t**3 * p3[0],
                u**3 * p0[1] + 3 * u * u * t * c1[1] + 3 * u * t * t * c2[1] + t**3 * p3[1],
            )
        )
    return out


def bbox_of(points):
    xs = [p[0] for p in points]
    ys = [p[1] for p in points]
    return (min(xs), min(ys), max(xs), max(ys))


def shoelace(points):
    a = 0.0
    for k in range(len(points)):
        x0, y0 = points[k]
        x1, y1 = points[(k + 1) % len(points)]
        a += x0 * y1 - x1 * y0
    return abs(a) / 2.0


def dash_pieces(p0, p1, pattern, state):
    """Cut the segment p0-p1 by a dash pattern; `state` = [index, remaining, on] carried along the subpath."""
    length = math.dist(p0, p1)
    if length < EPS:
        return [(p0, p1)] if state[2] else []
    ux, uy = (p1[0] - p0[0]) / length, (p1[1] - p0[1]) / length
    out, pos = [], 0.0
    while pos < length - EPS:
        step = min(state[1], length - pos)
        if state[2]:
            out.append(
                ((p0[0] + ux * pos, p0[1] + uy * pos), (p0[0] + ux * (pos + step), p0[1] + uy * (pos + step)))
            )
        pos += step
        state[1] -= step
        if state[1] <= EPS:
            state[0] = (state[0] + 1) % len(pattern)
            state[1] = pattern[state[0]]
            state[2] = not state[2]
    return out


def is_axis_rect(points, tol=1e-3):
    """4 corners of an axis-aligned rectangle (a repeated closing point is accepted)."""
    pts = list(points)
    if len(pts) == 5 and math.dist(pts[0], pts[4]) < tol:
        pts = pts[:4]
    if len(pts) != 4:
        return False
    x0, y0, x1, y1 = bbox_of(pts)
    if x1 - x0 < tol or y1 - y0 < tol:
        return False
    return all(
        (abs(p[0] - x0) < tol or abs(p[0] - x1) < tol) and (abs(p[1] - y0) < tol or abs(p[1] - y1) < tol)
        for p in pts
    )


def svg_local(tag):
    return tag.rsplit("}", 1)[-1]


def read_vectors(pdf, page):
    """-> dict(segments, curves, fills, rects, images, page) in page points, y down."""
    with tempfile.TemporaryDirectory() as tmp:
        svg = os.path.join(tmp, "p.svg")
        subprocess.run(
            ["pdftocairo", "-svg", "-f", str(page), "-l", str(page), pdf, svg],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
        )
        root = ET.parse(svg).getroot()
    vb = [float(x) for x in (root.get("viewBox") or "0 0 0 0").split()]
    out = {"segments": [], "curves": [], "fills": [], "rects": [], "images": 0, "page": (vb[2], vb[3])}

    def walk(el, m, style):
        tag = svg_local(el.tag)
        if tag in ("defs", "symbol", "clipPath", "mask", "pattern", "use", "metadata", "title"):
            return  # glyph outlines and clip shapes are no drawn vector primitives of the page
        m = mat_mul(parse_transform(el.get("transform")), m)
        style = element_style(el, style)
        if tag == "image":
            out["images"] += 1
            return
        if tag == "rect":
            x, y = float(el.get("x", 0)), float(el.get("y", 0))
            w, h = float(el.get("width", 0)), float(el.get("height", 0))
            subs = [
                (
                    [
                        ("L", (x, y), (x + w, y)),
                        ("L", (x + w, y), (x + w, y + h)),
                        ("L", (x + w, y + h), (x, y + h)),
                        ("L", (x, y + h), (x, y)),
                    ],
                    True,
                )
            ]
            emit(subs, m, style)
        elif tag == "path":
            emit(parse_path(el.get("d")), m, style)
        for ch in el:
            walk(ch, m, style)

    def visible(style, kind):
        if float(style.get("opacity", 1)) <= 0 or float(style.get(kind + "-opacity", 1)) <= 0:
            return None
        return parse_colour(style.get(kind, "black" if kind == "fill" else "none"))

    def emit(subs, m, style):
        scale = math.sqrt(abs(m[0] * m[3] - m[1] * m[2]))
        fill = visible(style, "fill")
        stroke = visible(style, "stroke")
        tsubs = []
        for items, closed in subs:
            t = []
            for it in items:
                t.append((it[0],) + tuple(mat_pt(m, *p) for p in it[1:]))
            tsubs.append((t, closed))
        if fill is not None:
            allpts, area = [], 0.0
            for items, _ in tsubs:
                pts = [items[0][1]]
                for it in items:
                    pts += [it[2]] if it[0] == "L" else bezier_points(*it[1:])
                area += shoelace(pts)
                allpts += pts
                if is_axis_rect(pts) and len(tsubs) == 1:
                    rb = bbox_of(pts)
                    out["rects"].append((max(rb[0], 0.0), max(rb[1], 0.0), min(rb[2], out["page"][0]), min(rb[3], out["page"][1])))
            if allpts and area > 1e-9:
                bb = bbox_of(allpts)
                pw, ph = out["page"]
                cl = (max(bb[0], 0.0), max(bb[1], 0.0), min(bb[2], pw), min(bb[3], ph))
                if cl != bb:  # nothing is drawn outside the page (cairo writes a page-wide fill larger than the page)
                    whole = (bb[2] - bb[0]) * (bb[3] - bb[1])
                    inside = max(cl[2] - cl[0], 0.0) * max(cl[3] - cl[1], 0.0)
                    area = area * inside / whole if whole > 0 else 0.0
                    bb = cl
                if area > 1e-9:
                    out["fills"].append({"bbox": bb, "area": area, "colour": fill})
        if stroke is not None:
            width = float(re.findall(NUM, style.get("stroke-width", "1"))[0]) * scale
            dash = [float(x) * scale for x in re.findall(NUM, style.get("stroke-dasharray", "") or "")]
            if dash and len(dash) % 2:
                dash = dash * 2
            if dash and sum(dash) < EPS:
                dash = []
            for items, closed in tsubs:
                if closed and len(items) == 4 and all(it[0] == "L" for it in items):
                    pts = [it[1] for it in items]
                    if is_axis_rect(pts):
                        out["rects"].append(bbox_of(pts))
                state = None
                if dash:
                    off = float(re.findall(NUM, style.get("stroke-dashoffset", "0") or "0")[0]) * scale
                    state = [0, dash[0], True]
                    off %= sum(dash)
                    while off > EPS:  # consume the dash offset
                        step = min(off, state[1])
                        off -= step
                        state[1] -= step
                        if state[1] <= EPS:
                            state[0] = (state[0] + 1) % len(dash)
                            state[1] = dash[state[0]]
                            state[2] = not state[2]
                chain = []

                def close_chain():
                    if chain:
                        pts = [chain[0][1]]
                        for it in chain:
                            pts += bezier_points(*it[1:])
                        out["curves"].append(
                            {"bbox": bbox_of(pts), "p0": pts[0], "p1": pts[-1], "width": width, "colour": stroke}
                        )
                        chain.clear()

                for it in items:
                    if it[0] == "C":
                        chain.append(it)
                        continue
                    close_chain()
                    pieces = dash_pieces(it[1], it[2], dash, state) if state else [(it[1], it[2])]
                    for a, b in pieces:
                        out["segments"].append({"p0": a, "p1": b, "width": width, "colour": stroke})
                close_chain()

    walk(root, IDENT, {})
    return out


# -------------------------------------------------------------------------------------------- PDF text


def read_texts(pdf, page_no):
    """-> (text runs, count of runs whose string could not be decoded, placed images) in page points, y down."""
    from pypdf import PdfReader
    from pypdf.generic import ContentStream

    reader = PdfReader(pdf)
    page = reader.pages[page_no - 1]
    box = page.cropbox
    x_off, y_top = float(box.left), float(box.top)
    runs, undecoded, images = [], [0], []

    def obj(o):
        return o.get_object() if hasattr(o, "get_object") else o

    def font_kind(resources, name):
        try:
            return str(obj(obj(resources["/Font"])[name]).get("/Subtype", ""))
        except Exception:
            return ""

    def decode(raw, kind):
        if kind == "/Type0":
            undecoded[0] += 1
            return None
        try:
            return raw.decode("cp1252")
        except UnicodeDecodeError:
            return raw.decode("latin-1")

    def raw_bytes(op):
        b = getattr(op, "original_bytes", None)
        return b if isinstance(b, (bytes, bytearray)) else str(op).encode("latin-1", "replace")

    def interpret(stream_obj, resources, ctm, depth):
        ops = ContentStream(stream_obj, reader).operations
        stack, fill = [], (0, 0, 0)
        tm = tlm = IDENT
        font, size, leading, cur = None, 0.0, 0.0, None

        def rgb(v):
            return tuple(max(0, min(255, int(round(float(x) * 255)))) for x in v)

        def show(raw):
            nonlocal cur
            s = decode(raw, font_kind(resources, font))
            if s is None:
                return
            if cur is not None:
                cur["text"] += s
                return
            m = mat_mul(tm, ctm)
            x, y = mat_pt(m, 0, 0)
            cur = {
                "text": s,
                "x": x - x_off,
                "y": y_top - y,
                "height": size * math.hypot(m[2], m[3]),
                "angle": math.degrees(math.atan2(m[1], m[0])) % 360.0,
                "colour": fill,
            }
            runs.append(cur)

        for operands, op in ops:
            op = op.decode("latin-1") if isinstance(op, bytes) else op
            if op == "q":
                stack.append((ctm, fill))
            elif op == "Q":
                if stack:
                    ctm, fill = stack.pop()
            elif op == "cm":
                ctm = mat_mul(tuple(float(x) for x in operands), ctm)
            elif op == "rg" and len(operands) == 3:
                fill = rgb(operands)
            elif op == "g" and len(operands) == 1:
                fill = rgb([operands[0]] * 3)
            elif op == "k" and len(operands) == 4:
                c, m_, y_, k_ = (float(x) for x in operands)
                fill = rgb([(1 - c) * (1 - k_), (1 - m_) * (1 - k_), (1 - y_) * (1 - k_)])
            elif op in ("sc", "scn"):
                nums = [x for x in operands if isinstance(x, (int, float))]
                if len(nums) == 3:
                    fill = rgb(nums)
                elif len(nums) == 1:
                    fill = rgb(nums * 3)
            elif op == "BT":
                tm = tlm = IDENT
                cur = None
            elif op == "ET":
                cur = None
            elif op == "Tf":
                font, size = operands[0], float(operands[1])
                cur = None
            elif op == "TL":
                leading = float(operands[0])
            elif op == "Tm":
                tm = tlm = tuple(float(x) for x in operands)
                cur = None
            elif op in ("Td", "TD"):
                tx, ty = float(operands[0]), float(operands[1])
                if op == "TD":
                    leading = -ty
                tm = tlm = mat_mul((1, 0, 0, 1, tx, ty), tlm)
                cur = None
            elif op == "T*":
                tm = tlm = mat_mul((1, 0, 0, 1, 0, -leading), tlm)
                cur = None
            elif op == "Tj":
                show(raw_bytes(operands[0]))
            elif op == "TJ":
                for part in operands[0]:
                    if not isinstance(part, (int, float)):
                        show(raw_bytes(part))
            elif op in ("'", '"'):
                tm = tlm = mat_mul((1, 0, 0, 1, 0, -leading), tlm)
                cur = None
                show(raw_bytes(operands[-1]))
            elif op == "Do" and depth < 8:
                try:
                    xo = obj(obj(resources["/XObject"])[operands[0]])
                    if str(xo.get("/Subtype")) == "/Image":
                        pts = [mat_pt(ctm, x, y) for x, y in ((0, 0), (1, 0), (1, 1), (0, 1))]
                        bb = bbox_of([(x - x_off, y_top - y) for x, y in pts])
                        images.append({"bbox": bb})
                    elif str(xo.get("/Subtype")) == "/Form":
                        fm = tuple(float(x) for x in xo.get("/Matrix", IDENT))
                        interpret(xo, obj(xo.get("/Resources", resources)), mat_mul(fm, ctm), depth + 1)
                except Exception:
                    pass

    interpret(page.get_contents(), obj(page.get("/Resources", {})), IDENT, 0)
    return merge_text_chunks(runs), undecoded[0], images


def merge_text_chunks(runs):
    """Some producers place a string glyph by glyph (or in kerning chunks), each with its own text matrix. Chunks
    that follow each other on one baseline with the same height, rotation and colour, each starting no farther
    from the start of the previous chunk than that chunk can be wide, are one run."""
    out = []
    for r in runs:
        p = out[-1] if out else None
        if p is not None and p["colour"] == r["colour"]:
            h = max(p["height"], 1e-9)
            da = abs(p["angle"] - r["angle"]) % 360.0
            a = math.radians(p["angle"])
            # y is down on the page, the text angle is counted with y up
            ux, uy = math.cos(a), -math.sin(a)
            dx, dy = r["x"] - p["_last"][0], r["y"] - p["_last"][1]
            along, across = dx * ux + dy * uy, abs(dx * uy - dy * ux)
            if (
                abs(p["height"] - r["height"]) <= 0.01 * h
                and min(da, 360.0 - da) < 0.5
                and across <= 0.05 * h
                and 0.0 < along <= (len(p["_last_text"]) * 1.05 + 0.45) * h
            ):
                p["text"] += r["text"]
                p["_last"], p["_last_text"] = (r["x"], r["y"]), r["text"]
                continue
        r["_last"], r["_last_text"] = (r["x"], r["y"]), r["text"]
        out.append(r)
    for r in out:
        del r["_last"], r["_last_text"]
    return [r for r in out if r["text"].strip()]


# ------------------------------------------------------------------------------------- frame + mils


def frame_of(vec, mode):
    """Frame of the sheet in page points: the page, the largest axis rectangle, the extent, or x0,y0,x1,y1."""
    if mode == "auto":  # the sheet rectangle when the page has one that fills it, else the page
        pw, ph = vec["page"]
        big = [r for r in vec["rects"] if (r[2] - r[0]) * (r[3] - r[1]) >= 0.9 * pw * ph]
        mode = "rect" if big else "page"
    if mode == "page":
        return (0.0, 0.0, vec["page"][0], vec["page"][1])
    if mode == "rect":
        if not vec["rects"]:
            raise SystemExit("frame 'rect': the page has no axis-aligned rectangle (use page, extent or x0,y0,x1,y1)")
        return max(vec["rects"], key=lambda r: (r[2] - r[0]) * (r[3] - r[1]))
    if mode == "extent":
        pts = [p for s in vec["segments"] for p in (s["p0"], s["p1"])]
        for f in vec["fills"] + vec["curves"]:
            pts += [f["bbox"][:2], f["bbox"][2:]]
        if not pts:
            raise SystemExit("frame 'extent': the page has no vector primitive")
        return bbox_of(pts)
    v = [float(x) for x in mode.split(",")]
    if len(v) != 4:
        raise SystemExit("frame: page | rect | extent | x0,y0,x1,y1 (page points, y down)")
    return tuple(v)


def to_mils(vec, texts, frame, sheet):
    """Map page points to sheet mils (origin top left, y down); `sheet` = (width, height) in mils."""
    fx0, fy0, fx1, fy1 = frame
    sx, sy = sheet[0] / (fx1 - fx0), sheet[1] / (fy1 - fy0)
    sw = math.sqrt(sx * sy)

    def p(q):
        return ((q[0] - fx0) * sx, (q[1] - fy0) * sy)

    def bb(b):
        return p(b[:2]) + p(b[2:])

    return {
        "segments": [{**s, "p0": p(s["p0"]), "p1": p(s["p1"]), "width": s["width"] * sw} for s in vec["segments"]],
        "curves": [
            {**c, "bbox": bb(c["bbox"]), "p0": p(c["p0"]), "p1": p(c["p1"]), "width": c["width"] * sw}
            for c in vec["curves"]
        ],
        "fills": [{**f, "bbox": bb(f["bbox"]), "area": f["area"] * sx * sy} for f in vec["fills"]],
        "images": [{"bbox": bb(i["bbox"])} for i in vec.get("image_boxes", [])],
        "texts": [{**t, "x": p((t["x"], t["y"]))[0], "y": p((t["x"], t["y"]))[1], "height": t["height"] * sy
                   if abs(math.sin(math.radians(t["angle"]))) < 0.5 else t["height"] * sx} for t in texts],
        "scale": (sx, sy),
    }


# --------------------------------------------------------------------------------------- line runs

DOT_LEN = 2.0  # mil: a shorter segment is a dot (its direction is not reliable)
ON_LINE = 0.3  # mil: distance from a line that still counts as "on it"


class Grid:
    def __init__(self, cell):
        self.cell, self.d = max(cell, 1e-6), {}

    def key(self, p):
        return (int(math.floor(p[0] / self.cell)), int(math.floor(p[1] / self.cell)))

    def add(self, p, item):
        self.d.setdefault(self.key(p), []).append(item)

    def near(self, p, rings=1):
        kx, ky = self.key(p)
        for ix in range(kx - rings, kx + rings + 1):
            for iy in range(ky - rings, ky + rings + 1):
                yield from self.d.get((ix, iy), ())


def line_runs(segments, gap_base):
    """Merge collinear segments of one colour and width into runs; -> runs with on / gap lengths."""
    groups = {}
    for s in sorted(segments, key=lambda s: s["width"]):
        placed = False
        for key in groups:
            if key[0] == s["colour"] and abs(key[1] - s["width"]) <= 0.05:
                groups[key].append(s)
                placed = True
                break
        if not placed:
            groups[(s["colour"], s["width"])] = [s]
    runs = []
    for (colour, width), segs in groups.items():
        gap_max = max(gap_base, 2.5 * width)
        n = len(segs)
        parent = list(range(n))

        def find(a):
            while parent[a] != a:
                parent[a] = parent[parent[a]]
                a = parent[a]
            return a

        length = [math.dist(s["p0"], s["p1"]) for s in segs]
        grid = Grid(gap_max)
        for i, s in enumerate(segs):
            grid.add(s["p0"], i)
            grid.add(s["p1"], i)

        def off_line(i, q):
            """Distance of q from the infinite line of the long segment i, and its position along it."""
            a, b = segs[i]["p0"], segs[i]["p1"]
            ux, uy = (b[0] - a[0]) / length[i], (b[1] - a[1]) / length[i]
            dx, dy = q[0] - a[0], q[1] - a[1]
            return abs(dx * uy - dy * ux), dx * ux + dy * uy

        for i in range(n):
            if length[i] < DOT_LEN:
                continue
            for end in (segs[i]["p0"], segs[i]["p1"]):
                for j in set(grid.near(end)):
                    if j == i:
                        continue
                    d0, t0 = off_line(i, segs[j]["p0"])
                    d1, t1 = off_line(i, segs[j]["p1"])
                    # a short dash gives its line only roughly: the allowance grows with the distance from it
                    far0 = max(t0 - length[i], -t0, 0.0)
                    far1 = max(t1 - length[i], -t1, 0.0)
                    if d0 > ON_LINE + 0.02 * far0 or d1 > ON_LINE + 0.02 * far1:
                        continue
                    lo, hi = min(t0, t1), max(t0, t1)
                    gap = max(lo - length[i], 0.0 - hi)  # distance along the line between the two pieces
                    if gap <= gap_max:
                        parent[find(i)] = find(j)
        comps = {}
        for i in range(n):
            comps.setdefault(find(i), []).append(i)
        # dots that joined no dash: rows of at least 3 collinear dots are dotted runs
        lone = [c[0] for c in comps.values() if len(c) == 1 and length[c[0]] < DOT_LEN]
        centre = {i: ((segs[i]["p0"][0] + segs[i]["p1"][0]) / 2, (segs[i]["p0"][1] + segs[i]["p1"][1]) / 2) for i in lone}
        dgrid = Grid(gap_max)
        for i in lone:
            dgrid.add(centre[i], i)
        used = set()
        for i in sorted(lone, key=lambda k: centre[k]):
            if i in used:
                continue
            a = centre[i]
            best = None
            for j in sorted(set(dgrid.near(a)), key=lambda k: math.dist(a, centre[k])):
                if j == i or j in used:
                    continue
                dab = math.dist(a, centre[j])
                if dab < EPS or dab > gap_max:
                    continue
                ux, uy = (centre[j][0] - a[0]) / dab, (centre[j][1] - a[1]) / dab
                row, front = [(0.0, i)], {1: a, -1: a}
                grown = True
                while grown:  # walk both ways along the line, dot by dot
                    grown = False
                    for sign in (1, -1):
                        f = front[sign]
                        cand = None
                        for k in set(dgrid.near(f)):
                            if k in used or any(k == r[1] for r in row):
                                continue
                            dx, dy = centre[k][0] - a[0], centre[k][1] - a[1]
                            t = dx * ux + dy * uy
                            tf = (f[0] - a[0]) * ux + (f[1] - a[1]) * uy
                            if abs(dx * uy - dy * ux) <= ON_LINE and 0 < (t - tf) * sign <= gap_max:
                                if cand is None or abs(t - tf) < abs(cand[0] - tf):
                                    cand = (t, k)
                        if cand:
                            row.append(cand)
                            front[sign] = centre[cand[1]]
                            grown = True
                if len(row) >= 3 and (best is None or len(row) > len(best)):
                    best = row
            if best:
                ids = [k for _, k in best]
                used.update(ids)
                root = find(ids[0])
                for k in ids[1:]:
                    comps[root] += comps.pop(find(k))
                    parent[find(k)] = root
        for ids in comps.values():
            pts = [p for i in ids for p in (segs[i]["p0"], segs[i]["p1"])]
            a = min(pts)
            b = max(pts, key=lambda q: math.dist(a, q))
            a = max(pts, key=lambda q: math.dist(b, q))
            span = math.dist(a, b)
            if span < EPS:
                runs.append({"p0": a, "p1": b, "width": width, "colour": colour, "on": [0.0], "gap": []})
                continue
            ux, uy = (b[0] - a[0]) / span, (b[1] - a[1]) / span
            iv = sorted(
                tuple(sorted(((p[0] - a[0]) * ux + (p[1] - a[1]) * uy for p in (segs[i]["p0"], segs[i]["p1"]))))
                for i in ids
            )
            merged = [list(iv[0])]
            for lo, hi in iv[1:]:
                if lo - merged[-1][1] <= ON_LINE:
                    merged[-1][1] = max(merged[-1][1], hi)
                else:
                    merged.append([lo, hi])
            runs.append(
                {
                    "p0": a,
                    "p1": b,
                    "width": width,
                    "colour": colour,
                    "on": [hi - lo for lo, hi in merged],
                    "gap": [merged[k + 1][0] - merged[k][1] for k in range(len(merged) - 1)],
                }
            )
    return runs


# ------------------------------------------------------------------------------------------ matching


def pair_up(ours, ref, centre, dist, attrs, tol, near, group=None, shift=None):
    """Greedy nearest pairing. -> (matched, differ{attribute: n}, only_ours, only_ref, details)."""
    res = {"matched": 0, "differ": 0, "only_ours": 0, "only_reference": 0, "by_attribute": {}}
    details = []
    grid = Grid(max(near, tol, 1e-6))
    for j, r in enumerate(ref):
        grid.add(centre(r), j)
    cand = []
    for i, o in enumerate(ours):
        for j in set(grid.near(centre(o))):
            r = ref[j]
            if group and group(o) != group(r):
                continue
            d = dist(o, r)
            if d > max(near, tol):
                continue
            diff = attrs(o, r)
            rank = 0 if (d <= tol and not diff) else (1 if d <= tol else 2)
            cand.append((rank, d, i, j, diff))
    cand.sort(key=lambda c: (c[0], c[1], c[2], c[3]))
    used_o, used_r = set(), set()
    for rank, d, i, j, diff in cand:
        if i in used_o or j in used_r:
            continue
        used_o.add(i)
        used_r.add(j)
        if rank == 0:
            res["matched"] += 1
            continue
        reasons = (["position"] if rank == 2 else []) + diff
        res["differ"] += 1
        for a in reasons:
            res["by_attribute"][a] = res["by_attribute"].get(a, 0) + 1
        details.append({"state": "differ", "attributes": reasons, "distance_mil": round(d, 3), "ours": ours[i], "reference": ref[j]})
    if shift:  # typical displacement of the pairs that are not `matched` (ours minus reference)
        moved = [(shift(d["ours"])[0] - shift(d["reference"])[0], shift(d["ours"])[1] - shift(d["reference"])[1]) for d in details]
        if moved:
            res["median_offset_mil"] = [round(median([m[0] for m in moved]), 2), round(median([m[1] for m in moved]), 2)]
    for i, o in enumerate(ours):
        if i not in used_o:
            res["only_ours"] += 1
            details.append({"state": "only-ours", "ours": o})
    for j, r in enumerate(ref):
        if j not in used_r:
            res["only_reference"] += 1
            details.append({"state": "only-reference", "reference": r})
    res["ours"], res["reference"] = len(ours), len(ref)
    return res, details


def median(v):
    v = sorted(v)
    return v[len(v) // 2] if len(v) % 2 else (v[len(v) // 2 - 1] + v[len(v) // 2]) / 2.0


def compare_prims(a, b, t):
    out, details = {}, {}

    def mid(s):
        return ((s["p0"][0] + s["p1"][0]) / 2, (s["p0"][1] + s["p1"][1]) / 2)

    def end_dist(o, r):
        return min(
            max(math.dist(o["p0"], r["p0"]), math.dist(o["p1"], r["p1"])),
            max(math.dist(o["p0"], r["p1"]), math.dist(o["p1"], r["p0"])),
        )

    def same_dash(o, r):
        if len(o["on"]) != len(r["on"]):
            return False
        for on, gap in ((r["on"], r["gap"]), (r["on"][::-1], r["gap"][::-1])):
            if all(abs(x - y) <= t["dash"] for x, y in zip(o["on"], on)) and all(
                abs(x - y) <= t["dash"] for x, y in zip(o["gap"], gap)
            ):
                return True
        return False

    def line_attrs(o, r):
        d = []
        if abs(o["width"] - r["width"]) > t["width"]:
            d.append("width")
        if o["colour"] != r["colour"]:
            d.append("colour")
        if not same_dash(o, r):
            d.append("dash")
        return d

    out["lines"], details["lines"] = pair_up(a["lines"], b["lines"], mid, end_dist, line_attrs, t["pos"], t["near"], shift=mid)

    def bcentre(c):
        return ((c["bbox"][0] + c["bbox"][2]) / 2, (c["bbox"][1] + c["bbox"][3]) / 2)

    def bdist(o, r):
        return max(abs(x - y) for x, y in zip(o["bbox"], r["bbox"]))

    def curve_attrs(o, r):
        d = []
        if abs(o["width"] - r["width"]) > t["width"]:
            d.append("width")
        if o["colour"] != r["colour"]:
            d.append("colour")
        return d

    out["curves"], details["curves"] = pair_up(a["curves"], b["curves"], bcentre, bdist, curve_attrs, t["pos"], t["near"])

    def fill_attrs(o, r):
        d = []
        if o["colour"] != r["colour"]:
            d.append("colour")
        w, h = r["bbox"][2] - r["bbox"][0], r["bbox"][3] - r["bbox"][1]
        if abs(o["area"] - r["area"]) > max(0.02 * r["area"], t["pos"] * 2 * (w + h)):
            d.append("area")
        return d

    out["fills"], details["fills"] = pair_up(a["fills"], b["fills"], bcentre, bdist, fill_attrs, t["pos"], t["near"], shift=bcentre)

    out["images"], details["images"] = pair_up(a["images"], b["images"], bcentre, bdist, lambda o, r: [], t["pos"], t["near"])

    def text_attrs(o, r):
        d = []
        if abs(o["height"] - r["height"]) > t["height"] * r["height"]:
            d.append("height")
        da = abs(o["angle"] - r["angle"]) % 360.0
        if min(da, 360.0 - da) > 1.0:
            d.append("rotation")
        if o["colour"] != r["colour"]:
            d.append("colour")
        return d

    out["texts"], details["texts"] = pair_up(
        a["texts"],
        b["texts"],
        lambda x: (x["x"], x["y"]),
        lambda o, r: math.dist((o["x"], o["y"]), (r["x"], r["y"])),
        text_attrs,
        t["text_pos"],
        t["near_text"],
        group=lambda x: "".join(x["text"].split()),  # blanks are not compared (a producer may drop them)
        shift=lambda x: (x["x"], x["y"]),
    )
    ratios = [d["ours"]["height"] / d["reference"]["height"] for d in details["texts"] if d["state"] == "differ" and d["reference"]["height"] > 0]
    if ratios:
        out["texts"]["median_height_ratio"] = round(median(ratios), 4)
    return out, details


# ----------------------------------------------------------------------------------------- picture diff


def image_diff(ours_pdf, ours_page, ours_frame, ref_pdf, ref_page, ref_frame, dpi=200, tile=100, level=64, share=0.02):
    try:
        from PIL import Image, ImageChops, ImageFilter
    except ImportError:
        return {"skipped": "Pillow is not installed"}
    with tempfile.TemporaryDirectory() as tmp:
        imgs = []
        # the reference is rendered at the resolution that gives its frame the pixel width of ours
        ref_dpi = dpi * (ours_frame[2] - ours_frame[0]) / max(ref_frame[2] - ref_frame[0], 1e-6)
        ref_dpi = max(20.0, min(1200.0, ref_dpi))
        for tag, pdf, page, frame, res in (
            ("o", ours_pdf, ours_page, ours_frame, float(dpi)),
            ("r", ref_pdf, ref_page, ref_frame, ref_dpi),
        ):
            base = os.path.join(tmp, tag)
            subprocess.run(
                ["pdftocairo", "-png", "-r", f"{res:.3f}", "-singlefile", "-f", str(page), "-l", str(page), pdf, base],
                check=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.PIPE,
            )
            im = Image.open(base + ".png").convert("L")
            k = res / 72.0
            box = tuple(int(round(v * k)) for v in frame)
            imgs.append(im.crop(box))
        size = imgs[0].size
        if size[0] < 1 or size[1] < 1:
            return {"skipped": "empty frame"}
        a = imgs[0].filter(ImageFilter.BoxBlur(2))
        b = imgs[1].resize(size, Image.LANCZOS).filter(ImageFilter.BoxBlur(2))
        mask = ImageChops.difference(a, b).point(lambda v: 255 if v > level else 0)
        tiles = changed = 0
        worst = 0.0
        for y in range(0, size[1], tile):
            for x in range(0, size[0], tile):
                t = mask.crop((x, y, min(x + tile, size[0]), min(y + tile, size[1])))
                s = sum(t.histogram()[128:]) / float(t.size[0] * t.size[1])
                tiles += 1
                worst = max(worst, s)
                if s > share:
                    changed += 1
        overall = sum(mask.histogram()[128:]) / float(size[0] * size[1])
        return {
            "dpi": dpi,
            "tile_px": tile,
            "tiles": tiles,
            "tiles_changed": changed,
            "tile_share_limit": share,
            "worst_tile_share": round(worst, 4),
            "changed_pixel_share": round(overall, 5),
        }


# ------------------------------------------------------------------------------------------------- CLI


def load(pdf, page, frame_mode, gap_base):
    vec = read_vectors(pdf, page)
    texts, undecoded, images = read_texts(pdf, page)
    vec["image_boxes"] = images
    frame = frame_of(vec, frame_mode)
    return vec, texts, undecoded, frame


def cmd_compare(a):
    ov, ot, ou, of = load(a.ours, a.page_ours, a.frame_ours, a.dash_gap)
    rv, rt, ru, rf = load(a.reference, a.page_reference, a.frame_reference, a.dash_gap)
    if a.sheet_mil:
        sheet = tuple(float(x) for x in re.split("[x,]", a.sheet_mil))
    else:  # our page is the sheet at its own size
        sheet = (ov["page"][0] * MIL_PER_PT, ov["page"][1] * MIL_PER_PT)
    om = to_mils(ov, ot, of, sheet)
    rm = to_mils(rv, rt, rf, sheet)
    for m in (om, rm):
        m["lines"] = line_runs(m["segments"], a.dash_gap)
    tol = {
        "pos": a.tol_pos,
        "width": a.tol_width,
        "dash": a.tol_dash,
        "height": a.tol_height,
        "text_pos": a.tol_text_pos,
        "near": a.near,
        "near_text": a.near_text,
    }
    classes, details = compare_prims(om, rm, tol)
    aspect_o = (of[2] - of[0]) / (of[3] - of[1])
    aspect_r = (rf[2] - rf[0]) / (rf[3] - rf[1])
    report = {
        "sheet_mil": [round(sheet[0], 1), round(sheet[1], 1)],
        "frame": {"ours": a.frame_ours, "reference": a.frame_reference, "aspect_mismatch": round(abs(aspect_o / aspect_r - 1), 5)},
        "ours_sheet_share_of_page": [round((of[2] - of[0]) / ov["page"][0], 5), round((of[3] - of[1]) / ov["page"][1], 5)],
        "mil_per_pt": {"ours": [round(x, 4) for x in om["scale"]], "reference": [round(x, 4) for x in rm["scale"]]},
        "tolerances": tol,
        "classes": classes,
        "raw_segments": {"ours": len(om["segments"]), "reference": len(rm["segments"])},
        "texts_undecoded": {"ours": ou, "reference": ru},
        "picture": {"skipped": "--no-picture"} if a.no_picture else image_diff(a.ours, a.page_ours, of, a.reference, a.page_reference, rf),
    }
    bad = sum(c["differ"] + c["only_ours"] + c["only_reference"] for c in classes.values())
    report["verdict"] = "SAME" if bad == 0 else "DIFF"
    text = render_report(report, a.label)
    print(text)
    if a.json:
        with open(a.json, "w", encoding="utf-8") as f:
            json.dump(report, f, indent=1)
    if a.report:
        with open(a.report, "w", encoding="utf-8") as f:
            f.write(text + "\n")
    if a.details:
        with open(a.details, "w", encoding="utf-8") as f:
            json.dump(details, f, indent=1)
    return 0 if bad == 0 else 1


def render_report(r, label):
    out = [f"## render gate: {label or 'compare'} - {r['verdict']} (counts only)"]
    out.append(
        f"sheet {r['sheet_mil'][0]} x {r['sheet_mil'][1]} mil; frame ours = {r['frame']['ours']}, reference = "
        f"{r['frame']['reference']}; reference scale {r['mil_per_pt']['reference'][0]} / {r['mil_per_pt']['reference'][1]} "
        f"mil per pt (x / y); frame aspect mismatch {r['frame']['aspect_mismatch']}; our sheet fills "
        f"{r['ours_sheet_share_of_page'][0]} x {r['ours_sheet_share_of_page'][1]} of our page"
    )
    out.append("")
    out.append("| class | ours | reference | matched | differ | only-ours | only-reference | differ by attribute |")
    out.append("|---|---|---|---|---|---|---|---|")
    for name in ("lines", "curves", "fills", "images", "texts"):
        c = r["classes"][name]
        by = ", ".join(f"{k} {v}" for k, v in sorted(c["by_attribute"].items())) or "-"
        out.append(
            f"| {name} | {c['ours']} | {c['reference']} | {c['matched']} | {c['differ']} | {c['only_ours']} | "
            f"{c['only_reference']} | {by} |"
        )
    for name in ("lines", "fills", "texts"):
        c = r["classes"][name]
        if "median_offset_mil" in c:
            extra = f", median height ours / reference {c['median_height_ratio']}" if "median_height_ratio" in c else ""
            out.append(
                f"{name} that differ: median offset ours - reference ({c['median_offset_mil'][0]}, "
                f"{c['median_offset_mil'][1]}) mil (x right, y down){extra}"
            )
    out.append("")
    out.append(
        f"raw stroke segments: ours {r['raw_segments']['ours']}, reference {r['raw_segments']['reference']}; texts not decoded: ours "
        f"{r['texts_undecoded']['ours']}, reference {r['texts_undecoded']['reference']}"
    )
    p = r["picture"]
    if "skipped" in p:
        out.append(f"picture diff: skipped ({p['skipped']})")
    else:
        out.append(
            f"picture diff at {p['dpi']} dpi: {p['tiles_changed']} of {p['tiles']} tiles changed (over "
            f"{p['tile_share_limit'] * 100:.0f} % of a {p['tile_px']} px tile), worst tile {p['worst_tile_share'] * 100:.1f} %, "
            f"all pixels {p['changed_pixel_share'] * 100:.3f} %"
        )
    return "\n".join(out)


def cmd_dump(a):
    vec, texts, undecoded, _ = load(a.file, a.page, "page", 25.0)
    print(
        json.dumps(
            {
                "page_pt": vec["page"],
                "segments": len(vec["segments"]),
                "curves": len(vec["curves"]),
                "fills": len(vec["fills"]),
                "axis_rectangles": len(vec["rects"]),
                "images": len(vec["image_boxes"]),
                "texts": len(texts),
                "texts_undecoded": undecoded,
            }
        )
    )
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(description="Compare our vector PDF of a sheet with a reference PDF (counts only).")
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("compare")
    c.add_argument("ours")
    c.add_argument("reference")
    c.add_argument("--label", default="")
    c.add_argument("--page-ours", type=int, default=1)
    c.add_argument("--page-reference", type=int, default=1)
    c.add_argument("--frame-ours", default="auto", help="auto | page | rect | extent | x0,y0,x1,y1 (auto: the sheet rectangle, else the page)")
    c.add_argument("--frame-reference", default="rect", help="default rect: the largest axis-aligned rectangle")
    c.add_argument("--sheet-mil", default="", help="WIDTHxHEIGHT of the sheet in mils (default: the size of our page)")
    c.add_argument("--tol-pos", type=float, default=1.0, help="mil")
    c.add_argument("--tol-width", type=float, default=1.0, help="mil")
    c.add_argument("--tol-dash", type=float, default=1.0, help="mil, each on / gap length")
    c.add_argument("--tol-height", type=float, default=0.02, help="share of the reference text height")
    c.add_argument("--tol-text-pos", type=float, default=1.0, help="mil, text origin")
    c.add_argument("--near", type=float, default=25.0, help="mil: farther apart = not the same object")
    c.add_argument("--near-text", type=float, default=50.0, help="mil, for texts of the same string")
    c.add_argument("--dash-gap", type=float, default=25.0, help="mil: largest gap inside one dashed run (or 2.5 x width)")
    c.add_argument("--no-picture", action="store_true")
    c.add_argument("--json")
    c.add_argument("--report")
    c.add_argument("--details", help="single primitives incl. text strings - keep next to the document")
    c.set_defaults(fn=cmd_compare)
    d = sub.add_parser("dump")
    d.add_argument("file")
    d.add_argument("--page", type=int, default=1)
    d.set_defaults(fn=cmd_dump)
    a = ap.parse_args(argv)
    try:
        return a.fn(a)
    except subprocess.CalledProcessError as e:
        print(f"pdftocairo failed: {e.stderr.decode(errors='replace').strip()}", file=sys.stderr)
        return 2
    except FileNotFoundError as e:
        print(f"missing file or program: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
