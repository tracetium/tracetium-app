"""Black-box check of tr-out's IPC-2581C document (test-only).

Usage: python3 -I ipc2581_check.py <dir>   (dir holds ipc2581.xml, the Gerber/drill set and pick_place.csv)

1. XML well-formed (stdlib parser), root namespace + revision.
2. Reference integrity: every LayerRef / layerRef / StandardPrimitiveRef / LineDescRef / packageRef / StepRef /
   BomRef / PinRef / Span resolves; Content lists exactly the CadData layers.
3. Geometry: per layer, pads / lines / arcs / contours of the IPC-2581 LayerFeature against the objects gerbonara
   (Apache-2.0, independent reader) reads from the matching Gerber file: equal objects, and equal area where the two
   formats use other objects for the same copper (image_compare.py). Drill layers: counts and exact nm sums.
4. Components: positions and rotations equal pick_place.csv (+ Datum); every package pin transformed by its
   component's Xform lands on that component's pad (PinRef) on the component layer (<= 2 um).
5. BOM: every RefDes is a component; quantities add up; populate=false exactly for parts missing from the PnP.
Prints 'OK <summary>' or the list of problems (exit 1).
"""
import sys, pathlib, csv, math, re, warnings
sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).parent))
import xml.etree.ElementTree as ET
warnings.simplefilter("ignore")
from gerbonara import GerberFile, ExcellonFile
from gerbonara.utils import MM
import image_compare

NS = "{http://webstds.ipc.org/2581}"
d = pathlib.Path(sys.argv[1])
root = ET.parse(d / "ipc2581.xml").getroot()
errs = []
def err(m):
    if len(errs) < 40: errs.append(m)

def nm(v): return int(round(float(v) * 1_000_000))
def T(tag): return NS + tag
def all_(tag): return root.iter(T(tag))

if root.tag != T("IPC-2581") or root.get("revision") != "C":
    err(f"root {root.tag} rev {root.get('revision')}")
order = [c.tag.replace(NS, "") for c in root]
if order != ["Content", "LogisticHeader", "HistoryRecord", "Bom", "Ecad"]:
    err(f"top-level order {order}")

# ---- 2. integrity
layers = {l.get("name"): l for l in root.find(T("Ecad")).find(T("CadData")).findall(T("Layer"))}
content = root.find(T("Content"))
content_layers = [l.get("name") for l in content.findall(T("LayerRef"))]
if sorted(content_layers) != sorted(layers): err("Content LayerRef != CadData layers")
if len(set(layers)) != len(layers): err("duplicate layer names")
prims = {e.get("id") for e in content.find(T("DictionaryStandard")).findall(T("EntryStandard"))}
lines = {e.get("id"): nm(e.find(T("LineDesc")).get("lineWidth")) for e in content.find(T("DictionaryLineDesc"))}
step = root.find(T("Ecad")).find(T("CadData")).find(T("Step"))
packages = {p.get("name"): p for p in step.findall(T("Package"))}
comps = {c.get("refDes"): c for c in step.findall(T("Component"))}
if len(comps) != len(step.findall(T("Component"))): err("duplicate refDes")
for r in all_("StandardPrimitiveRef"):
    if r.get("id") not in prims: err(f"undefined primitive {r.get('id')}")
for r in all_("LineDescRef"):
    if r.get("id") not in lines: err(f"undefined line desc {r.get('id')}")
for tag in ("LayerFeature", "Component", "RefDes"):
    for e in all_(tag):
        if e.get("layerRef") not in layers: err(f"{tag} layerRef {e.get('layerRef')}")
for s in all_("Span"):
    for a in ("fromLayer", "toLayer"):
        if s.get(a) not in layers: err(f"Span {a}")
for tag in ("Component", "RefDes"):
    for e in all_(tag):
        if e.get("packageRef") not in packages: err(f"{tag} packageRef {e.get('packageRef')}")
for r in content.findall(T("StepRef")) + [x for x in all_("BomHeader") for x in x.findall(T("StepRef"))]:
    if r.get("name") != step.get("name"): err("StepRef")
boms = {b.get("name") for b in root.findall(T("Bom"))}
for r in content.findall(T("BomRef")):
    if r.get("name") not in boms: err("BomRef")
pins_of = {name: {p.get("number") for p in pk.findall(T("Pin"))} for name, pk in packages.items()}
for pr in all_("PinRef"):
    c = comps.get(pr.get("componentRef"))
    if c is None: err(f"PinRef component {pr.get('componentRef')}"); continue
    if pr.get("pin") not in pins_of[c.get("packageRef")]: err(f"PinRef pin {pr.get('componentRef')}.{pr.get('pin')}")

# ---- 3. geometry vs gerbonara
def gerber_name(lname, ncu):
    # layers are named after the board's layers – map by function / side / stack position
    l = layers.get(lname)
    if l is None: return None
    f, side = l.get("layerFunction"), l.get("side")
    sd = "top" if side == "TOP" else "bot"
    if f in ("SIGNAL", "PLANE"):
        cu = [k for k, v in layers.items() if v.get("layerFunction") in ("SIGNAL", "PLANE")]
        return f"copper_l{cu.index(lname) + 1}.gbr"
    pre = {"SOLDERMASK": "mask_", "PASTEMASK": "paste_", "LEGEND": "silk_"}.get(f)
    if pre and side in ("TOP", "BOTTOM"): return pre + sd + ".gbr"
    if f == "DRILL":
        # drill guide of a copper pair: every drill set with that span (through: plated + non-plated files)
        sp = l.find(T("Span"))
        if sp is None: err(f"{lname}: drill layer without Span"); return None
        cu = [k for k, v in layers.items() if v.get("layerFunction") in ("SIGNAL", "PLANE")]
        a, b = cu.index(sp.get("fromLayer")) + 1, cu.index(sp.get("toLayer")) + 1
        if (a, b) == (1, len(cu)): return ["drill_pth.drl", "drill_npth.drl"]
        return [f"drill_l{a}_l{b}.drl"]
    return None

ncu = sum(1 for l in layers.values() if l.get("layerFunction") in ("SIGNAL", "PLANE"))
feats = {lf.get("layerRef"): lf for lf in step.findall(T("LayerFeature"))}

def poly_pts(p):
    v = [(nm(e.get("x")), nm(e.get("y"))) for e in p]
    return v[:-1] if len(v) > 1 and v[0] == v[-1] else v

def ipc_stats(lf):
    s = dict(flash=0, line=0, arc=0, arc_cw=0, region=0, region_pts=0, sum=0, clear=0)
    if lf is None: return s
    for st in lf.findall(T("Set")):
        if st.get("polarity") == "NEGATIVE":
            s["clear"] += len(st.findall(T("Pad"))) + len(st.findall(T("Features")))
        for p in st.findall(T("Pad")):
            loc = p.find(T("Location")); s["flash"] += 1; s["sum"] += nm(loc.get("x")) + nm(loc.get("y"))
        for h in st.findall(T("Hole")):
            s["flash"] += 1; s["sum"] += nm(h.get("x")) + nm(h.get("y"))
        for sl in st.findall(T("SlotCavity")):
            # slot -> the two end points (Excellon G85 / routed line), reconstructed from centre, length, rotation
            loc = sl.find(T("Location")); ov = sl.find(T("Oval")); xf = sl.find(T("Xform"))
            a = math.radians(float(xf.get("rotation", "0")) if xf is not None else 0.0)
            half = (float(ov.get("width")) - float(ov.get("height"))) / 2
            cx, cy = float(loc.get("x")), float(loc.get("y"))
            s["line"] += 1
            s["sum"] += nm(cx - half * math.cos(a)) + nm(cy - half * math.sin(a)) + nm(cx + half * math.cos(a)) + nm(cy + half * math.sin(a))
        for f in st.findall(T("Features")):
            for e in f:
                t = e.tag.replace(NS, "")
                if t == "Line":
                    a = (nm(e.get("startX")), nm(e.get("startY"))); b = (nm(e.get("endX")), nm(e.get("endY")))
                    if a == b: s["flash"] += 1; s["sum"] += a[0] + a[1]
                    else: s["line"] += 1; s["sum"] += sum(a) + sum(b)
                elif t == "Arc":
                    sx, sy, ex, ey = (nm(e.get(k)) for k in ("startX", "startY", "endX", "endY"))
                    cx, cy = nm(e.get("centerX")), nm(e.get("centerY"))
                    s["arc"] += 1; s["sum"] += sx + sy + ex + ey + (cx - sx) + (cy - sy)
                    s["arc_cw"] += e.get("clockwise") == "true"
                elif t == "Contour":
                    pts = poly_pts(e.find(T("Polygon")))
                    s["region"] += 1; s["region_pts"] += len(pts); s["sum"] += sum(x + y for x, y in pts)
    return s

def is_fill(o):
    # a copper fill is a solid rectangle flash (Conductor / NonConductor, no pad or via) and a contour here
    if not image_compare.is_solid_rect_flash(o): return False
    f = dict(o.aperture.attrs or {}).get(".AperFunction")
    return bool(f) and f[0] in ("Conductor", "NonConductor")

def ipc_objects(lf):
    out = []
    for st in lf.findall(T("Set")) if lf is not None else []:
        dark = st.get("polarity") != "NEGATIVE"
        for p in st.findall(T("Pad")):
            loc = p.find(T("Location")); out.append(("F", nm(loc.get("x")), nm(loc.get("y")), dark))
        for f in st.findall(T("Features")):
            for e in f:
                t = e.tag.replace(NS, "")
                w = lines[e.find(T("LineDescRef")).get("id")] if t in ("Line", "Arc") else 0
                at = lambda *ks: tuple(nm(e.get(k)) for k in ks)
                if t == "Line": out.append(("L", *at("startX", "startY", "endX", "endY"), w, dark))
                elif t == "Arc": out.append(("A", *at("startX", "startY", "endX", "endY", "centerX", "centerY"), e.get("clockwise") == "true", w, dark))
                elif t == "Contour":
                    pts = []
                    for q in e.find(T("Polygon")):
                        v = (nm(q.get("x")), nm(q.get("y")))
                        if q.get("centerX") is None: pts.append(v)
                        else: pts += image_compare.flat_arc(pts[-1], v, (nm(q.get("centerX")), nm(q.get("centerY"))), q.get("clockwise") == "true")
                    out.append(("R", [pts[:-1] if pts[0] == pts[-1] else pts], dark))
                else: err(f"unexpected feature {t}")
    return out

def gb_stats(path):
    s = dict(flash=0, line=0, arc=0, arc_cw=0, region=0, region_pts=0, sum=0, clear=0)
    f = (ExcellonFile if path.suffix == ".drl" else GerberFile).open(path)
    for o in f.objects:
        t = type(o).__name__
        s["clear"] += not getattr(o, "polarity_dark", True)
        if t == "Flash": s["flash"] += 1; s["sum"] += nm(o.x) + nm(o.y)
        elif t == "Line": s["line"] += 1; s["sum"] += nm(o.x1) + nm(o.y1) + nm(o.x2) + nm(o.y2)
        elif t == "Arc": s["arc_cw"] += bool(o.clockwise); s["arc"] += 1; s["sum"] += nm(o.x1) + nm(o.y1) + nm(o.x2) + nm(o.y2) + nm(o.cx) + nm(o.cy)
        elif t == "Region":
            pts = list(o.outline)
            if len(pts) > 1 and pts[0] == pts[-1]: pts = pts[:-1]
            s["region"] += 1; s["region_pts"] += len(pts); s["sum"] += sum(nm(x) + nm(y) for x, y in pts)
    return s

# pad shapes: rotated primitive extent (analytic) vs gerbonara's flash bounding box at the same position
dict_std = {e.get("id"): e[0] for e in content.find(T("DictionaryStandard")).findall(T("EntryStandard"))}
def prim_extent(e, rot):
    t = e.tag.replace(NS, ""); a = math.radians(rot); c, s_ = abs(math.cos(a)), abs(math.sin(a))
    box = lambda w, h: (w * c + h * s_, w * s_ + h * c)
    if t == "Circle": d_ = float(e.get("diameter")); return (d_, d_)
    if t == "Donut": d_ = float(e.get("outerDiameter")); return (d_, d_)
    if t == "RectCenter": return box(float(e.get("width")), float(e.get("height")))
    if t == "Oval":
        w, h = float(e.get("width")), float(e.get("height")); m = min(w, h)
        bw, bh = box(w - m, h - m); return (bw + m, bh + m)
    if t == "RectRound":
        w, h, r = float(e.get("width")), float(e.get("height")), float(e.get("radius"))
        bw, bh = box(w - 2 * r, h - 2 * r); return (bw + 2 * r, bh + 2 * r)
    if t == "Contour":
        assert rot == 0
        pts = [(float(q.get("x")), float(q.get("y"))) for q in e.find(T("Polygon"))]
        xs, ys = [q[0] for q in pts], [q[1] for q in pts]; return (max(xs) - min(xs), max(ys) - min(ys))
    raise ValueError(t)
def pad_boxes_ipc(lf):
    out = {}
    if lf is None: return out
    for st in lf.findall(T("Set")):
        for p in st.findall(T("Pad")):
            loc = p.find(T("Location")); xf = p.find(T("Xform"))
            rot = float(xf.get("rotation", "0")) if xf is not None else 0.0
            w, h = prim_extent(dict_std[p.find(T("StandardPrimitiveRef")).get("id")], rot)
            out.setdefault((nm(loc.get("x")), nm(loc.get("y"))), []).append((w, h))
    return out
def pad_boxes_gb(path):
    out = {}
    for o in GerberFile.open(path).objects:
        if type(o).__name__ == "Flash" and not is_fill(o):
            (x0, y0), (x1, y1) = o.bounding_box(MM)
            out.setdefault((nm(o.x), nm(o.y)), []).append((x1 - x0, y1 - y0))
    return out
pad_box_checks = 0
for lname in layers:
    g = gerber_name(lname, ncu)
    if g is None or isinstance(g, list) or not g.endswith(".gbr") or lname == "BOARD_OUTLINE": continue
    a, b = pad_boxes_ipc(feats.get(lname)), pad_boxes_gb(d / g)
    if sorted(a) != sorted(b): err(f"{lname}: pad positions differ"); continue
    for k in a:
        for (w1, h1), (w2, h2) in zip(sorted(a[k]), sorted(b[k])):
            pad_box_checks += 1
            if abs(w1 - w2) > 0.002 or abs(h1 - h2) > 0.002:
                err(f"{lname} pad at {k}: ipc extent ({w1:.4f},{h1:.4f}) gerber ({w2:.4f},{h2:.4f})")

checked = objects = area_rows = 0; compared = set()
for lname, l in layers.items():
    g = gerber_name(lname, ncu)
    if g is None: continue
    if isinstance(g, list):
        # drill guide: union of the drill files of the pair; plating split checked via platingStatus
        files = [d / x for x in g if (d / x).exists()]
        compared.update(p.name for p in files)
        if not files and feats.get(lname) is not None: err(f"no drill file {g} for {lname}"); continue
        a, b = ipc_stats(feats.get(lname)), dict(flash=0, line=0, arc=0, arc_cw=0, region=0, region_pts=0, sum=0, clear=0)
        for p in files:
            for k, v in gb_stats(p).items(): b[k] += v
        npth = d / "drill_npth.drl"
        if "drill_npth.drl" in g and npth.exists():
            lf = feats.get(lname)
            nonp = 0 if lf is None else sum(1 for st in lf.findall(T("Set")) for h in list(st.findall(T("Hole"))) + list(st.findall(T("SlotCavity"))) if h.get("platingStatus") == "NONPLATED")
            gn = gb_stats(npth)
            if nonp != gn["flash"] + gn["line"]: err(f"{lname}: NONPLATED holes {nonp} vs drill_npth.drl {gn['flash'] + gn['line']}")
        if a != b: err(f"{lname} vs {g}: ipc {a} gerbonara {b}")
        checked += 1; objects += a["flash"] + a["line"]
        continue
    path = d / g
    if not path.exists(): err(f"no file {g} for {lname}"); continue
    compared.add(g)
    a, b = ipc_stats(feats.get(lname)), gb_stats(path)
    if l.get("layerFunction") == "BOARD_OUTLINE" and feats.get(lname) is None:
        err("outline layer without features")
    # pours and fills are the objects with two forms, on copper only
    why, scanned = image_compare.compare(
        ipc_objects(feats.get(lname)), image_compare.gerber_objects(path, is_fill), "R" if g.startswith("copper_") else "")
    if why: err(f"{lname} vs {g}: {why}; ipc {a} gerbonara {b}")
    area_rows += scanned
    checked += 1; objects += a["flash"] + a["line"] + a["arc"] + a["region"]
# no layer of the board and no drill file may be missing in the document
for p in sorted(d.iterdir()):
    if re.fullmatch(r"(copper|mask|paste|silk)_\w+\.gbr|drill_\w+\.drl", p.name) and p.name not in compared: err(f"{p.name}: no layer of the document has it")
# profile polygon vs profile Gerber strokes: vertex count = stroke count
prof = step.find(T("Profile"))
nsteps = sum(len(p) - 1 for p in list(prof))
gp = gb_stats(d / "profile.gbr")
# full circles are one PolyStepCurve here but two Gerber arcs
full = sum(1 for p in prof if len(p) == 2 and p[1].tag == T("PolyStepCurve"))
if nsteps + full != gp["line"] + gp["arc"]: err(f"profile steps {nsteps}+{full} vs gerber strokes {gp}")

# ---- 4. components vs PnP, package pins vs pads
datum = step.find(T("Datum")); dx, dy = float(datum.get("x")), float(datum.get("y"))
pnp = {r["Designator"]: r for r in csv.DictReader(open(d / "pick_place.csv", newline=""))}
pad_at = {}
for lname, lf in feats.items():
    for st in lf.findall(T("Set")):
        for p in st.findall(T("Pad")):
            pr = p.find(T("PinRef"))
            if pr is not None:
                loc = p.find(T("Location"))
                pad_at[(lname, pr.get("componentRef"), pr.get("pin"))] = (float(loc.get("x")), float(loc.get("y")))
pin_checks = 0
for ref, c in comps.items():
    loc = c.find(T("Location")); xf = c.find(T("Xform"))
    cx, cy = float(loc.get("x")), float(loc.get("y"))
    rot = float(xf.get("rotation", "0")) if xf is not None else 0.0
    mir = xf is not None and xf.get("mirror") == "true"
    if (layers[c.get("layerRef")].get("side") == "BOTTOM") != mir: err(f"{ref}: mirror vs layer")
    if ref in pnp:
        r = pnp[ref]
        if abs(cx - dx - float(r["X"])) > 6e-5 or abs(cy - dy - float(r["Y"])) > 6e-5: err(f"{ref}: position vs PnP")
        # RefEDA's IPC-2581 (R20261103T0407): a bottom part at P&P rotation θ has Xform rotation 180 - θ
        want = (180.0 - float(r["Rotation"])) if mir else float(r["Rotation"])
        if abs(((rot - want) + 180) % 360 - 180) > 6e-4: err(f"{ref}: rotation vs PnP")
        if (r["Layer"] == "Bottom") != mir: err(f"{ref}: side vs PnP")
    a = math.radians(rot)
    for pin in packages[c.get("packageRef")].findall(T("Pin")):
        pl = pin.find(T("Location")); x, y = float(pl.get("x")), float(pl.get("y"))
        # rotate first, then mirror X (RefEDA's Xform order), then translate
        rx, ry = x * math.cos(a) - y * math.sin(a), x * math.sin(a) + y * math.cos(a)
        if mir: rx = -rx
        bx = cx + rx; by = cy + ry
        key = (c.get("layerRef"), ref, pin.get("number"))
        if key not in pad_at: continue
        px, py = pad_at[key]
        # pins with the same number (e.g. several "EP" pads) - any matching pad is fine
        if math.hypot(px - bx, py - by) > 0.002:
            same = [v for k, v in pad_at.items() if k[:2] == key[:2] and k[2] == key[2]]
            if not any(math.hypot(qx - bx, qy - by) <= 0.002 for qx, qy in same):
                err(f"{ref}.{pin.get('number')}: package pin -> ({bx:.4f},{by:.4f}) pad ({px:.4f},{py:.4f})")
        pin_checks += 1

# ---- 5. BOM
bom = root.find(T("Bom")); seen = set(); qty = 0
for it in bom.findall(T("BomItem")):
    refs = it.findall(T("RefDes")); qty += int(it.get("quantity"))
    if int(it.get("quantity")) != len(refs): err("BomItem quantity")
    for r in refs:
        n = r.get("name")
        if n not in comps or n in seen: err(f"BOM RefDes {n}")
        seen.add(n)
        if (r.get("populate") == "true") != (n in pnp): err(f"{n}: populate vs PnP")
if seen != set(comps): err("BOM does not cover every component")

if errs:
    print("\n".join(errs)); sys.exit(1)
print(f"OK layers={checked} objects={objects} components={len(comps)} packages={len(packages)} "
      f"pin_checks={pin_checks} pad_box_checks={pad_box_checks} area_rows={area_rows} prims={len(prims)} lines={len(lines)} bom_items={len(bom.findall(T('BomItem')))}")
