"""Plane semantics through an independent reader (test-only): gerbonara (Apache-2.0) parses copper_l2.gbr and
renders it to SVG; this script point-samples that SVG (painter's order; circles, M/L paths filled or stroked with
round caps) and prints the colour at each probe: python3 -I plane_svg_probe.py <gbr> x,y x,y ...
"""
import sys, math, re, warnings
import xml.etree.ElementTree as ET
warnings.simplefilter("ignore")
from gerbonara import GerberFile

svg = ET.fromstring(str(GerberFile.open(sys.argv[1]).to_svg()))
NS = "{http://www.w3.org/2000/svg}"
els = [e for e in svg.iter() if e.tag in (NS + "circle", NS + "path")]

def path_pts(d):
    t = re.findall(r"[ML]|-?[\d.]+(?:e-?\d+)?", d)
    pts, i = [], 0
    while i < len(t):
        if t[i] in "ML":
            pts.append((float(t[i + 1]), float(t[i + 2]))); i += 3
        else:
            raise ValueError(f"unsupported path {d}")
    return pts

def seg_dist(p, a, b):
    ax, ay = a; bx, by = b; px, py = p
    dx, dy = bx - ax, by - ay; l2 = dx * dx + dy * dy
    t = 0 if l2 == 0 else max(0, min(1, ((px - ax) * dx + (py - ay) * dy) / l2))
    return math.hypot(px - ax - t * dx, py - ay - t * dy)

def inside_poly(p, pts):
    x, y = p; c = False
    for i in range(len(pts)):
        (x1, y1), (x2, y2) = pts[i], pts[(i + 1) % len(pts)]
        if (y1 > y) != (y2 > y) and x < x1 + (y - y1) * (x2 - x1) / (y2 - y1): c = not c
    return c

def colour(p):
    col = "white"
    for e in els:
        if e.tag == NS + "circle":
            if math.hypot(p[0] - float(e.get("cx")), p[1] - float(e.get("cy"))) <= float(e.get("r")):
                col = e.get("fill")
        else:
            pts = path_pts(e.get("d"))
            if e.get("fill") not in (None, "none") and inside_poly(p, pts): col = e.get("fill")
            if e.get("stroke") not in (None, "none"):
                w = float(e.get("stroke-width"))
                if any(seg_dist(p, pts[i], pts[i + 1]) <= w / 2 for i in range(len(pts) - 1)): col = e.get("stroke")
    return col

print(" ".join(colour(tuple(map(float, a.split(","))))[0] for a in sys.argv[2:]))
