"""Independent black-box reader for tr-out test output (gerbonara, Apache-2.0). Test-only.

Usage: python3 -I gerbonara_check.py <dir>  -> one line per file:
  name flash line arc region region_pts sum with_net with_pin apfunc1;apfunc2;...
Sums are of coordinates in integer nm (rounded), so they compare exactly with the Rust model.
"""
import sys, pathlib, warnings
warnings.simplefilter("ignore")
from gerbonara import GerberFile, ExcellonFile

def nm(v):
    return int(round(v * 1_000_000))

out = {}
for p in sorted(pathlib.Path(sys.argv[1]).iterdir()):
    r = {"flash": 0, "line": 0, "arc": 0, "region": 0, "region_pts": 0, "sum": 0, "with_net": 0, "with_pin": 0, "clear": 0, "apfunc": []}
    if p.suffix == ".gbr":
        f = GerberFile.open(p)
        for o in f.objects:
            assert o.unit.shorthand == "mm", o.unit
            t = type(o).__name__
            if t == "Flash":
                r["flash"] += 1; r["sum"] += nm(o.x) + nm(o.y)
                if isinstance(o.attrs, dict) and o.attrs.get(".P"): r["with_pin"] += 1
            elif t == "Line":
                r["line"] += 1; r["sum"] += nm(o.x1) + nm(o.y1) + nm(o.x2) + nm(o.y2)
            elif t == "Arc":
                r["arc"] += 1; r["sum"] += nm(o.x1) + nm(o.y1) + nm(o.x2) + nm(o.y2)
                r["sum"] += nm(o.cx) + nm(o.cy)  # centre offsets I,J relative to start
            elif t == "Region":
                r["region"] += 1; pts = list(o.outline)
                if len(pts) > 1 and pts[0] == pts[-1]: pts = pts[:-1]
                r["region_pts"] += len(pts); r["sum"] += sum(nm(x) + nm(y) for x, y in pts)
            if not o.polarity_dark: r["clear"] += 1
            attrs = o.attrs if isinstance(o.attrs, dict) else {}
            if ".N" in attrs: r["with_net"] += 1
            ap = getattr(o, "aperture", None)
            fn = dict(ap.attrs).get(".AperFunction") if ap is not None and ap.attrs else None
            if fn and ",".join(fn) not in r["apfunc"]: r["apfunc"].append(",".join(fn))
    elif p.suffix == ".drl":
        f = ExcellonFile.open(p)
        for o in f.objects:
            t = type(o).__name__
            if t == "Flash":
                r["flash"] += 1; r["sum"] += nm(o.x) + nm(o.y)
            elif t == "Line":
                r["line"] += 1; r["sum"] += nm(o.x1) + nm(o.y1) + nm(o.x2) + nm(o.y2)
    else:
        continue
    r["apfunc"].sort()
    out[p.name] = r
for name, r in out.items():
    print(name, *(r[k] for k in ("flash", "line", "arc", "region", "region_pts", "sum", "with_net", "with_pin", "clear")),
          ";".join(r["apfunc"]) or "-")
