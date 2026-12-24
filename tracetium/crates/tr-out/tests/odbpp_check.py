"""Black-box check of tr-out's ODB++ job (test-only).

Usage: python3 -I odbpp_check.py <dir>   (dir holds <job>.tgz, the Gerber/drill set and pick_place.csv)

The .tgz is opened with the Python standard library (tarfile/gzip), the text records are parsed here, and:
1. structure: misc/info, matrix (every layer has steps/pcb/layers/<name>/features), stephdr, profile, eda/data;
   every symbol / attribute index used is declared; user symbols exist under symbols/.
2. geometry: per layer, P / L / A / S records against the objects gerbonara (Apache-2.0) reads from the matching
   Gerber file: equal objects, and equal area where the two formats use other objects for the same image, texts and
   pours (image_compare.py); drill layers: counts and exact nm sums. Every pad's symbol extent (rotated) equals
   gerbonara's flash bounding box at the same position.
3. surfaces: islands clockwise, holes counter-clockwise, every contour closed.
4. eda/data: every FID points at an existing copper / plated-drill feature, no feature twice; pin subnets point at
   P records; via subnets: copper pads and the drill hit at one point; plated holes referenced as FID H (count
   printed; holes of free pads and no-net vias stay unreferenced).
5. components: CMP position / rotation / side = pick_place.csv (+ datum); toeprints sit on a pad of that
   side's outer copper; package pins (eda PKG) transformed by the CMP = toeprints (<= 2 um).
Prints 'OK <summary>' or the problems (exit 1).
"""
import sys, pathlib, tarfile, csv, math, re, warnings
sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).parent))
warnings.simplefilter("ignore")
from gerbonara import GerberFile, ExcellonFile
from gerbonara.utils import MM
import image_compare

d = pathlib.Path(sys.argv[1])
tgz = next(d.glob("*.tgz"))
files = {}
with tarfile.open(tgz, "r:gz") as t:
    for m in t.getmembers():
        if m.isfile(): files[m.name] = t.extractfile(m).read().decode("utf-8")
job = tgz.stem
errs = []
def err(m):
    if len(errs) < 40: errs.append(m)
def nm(v): return int(round(float(v) * 1_000_000))
def get(p):
    k = f"{job}/{p}"
    if k not in files: err(f"missing {p}"); return ""
    return files[k]

info = dict(l.split("=", 1) for l in get("misc/info").splitlines() if "=" in l)
if info.get("UNITS") != "MM" or info.get("ODB_VERSION_MAJOR") != "8": err(f"info {info}")
matrix = []
for blk in re.findall(r"LAYER \{(.*?)\}", get("matrix/matrix"), re.S):
    kv = dict(l.strip().split("=", 1) for l in blk.strip().splitlines())
    matrix.append(kv)
names = [m["NAME"].lower() for m in matrix]
if sorted(int(m["ROW"]) for m in matrix) != list(range(1, len(matrix) + 1)): err("matrix rows")
for nme in names:
    if f"{job}/steps/pcb/layers/{nme}/features" not in files: err(f"no features for {nme}")
hdr = dict(l.split("=", 1) for l in get("steps/pcb/stephdr").splitlines() if "=" in l)

def parse_features(text, where):
    syms, attrs, feats = {}, {}, []
    lines = text.splitlines()
    if not lines or lines[0] != "UNITS=MM": err(f"{where}: units")
    i = 0
    while i < len(lines):
        l = lines[i]; i += 1
        if not l or l.startswith("#") or l.startswith("UNITS"): continue
        if l[0] == "$": k, v = l[1:].split(" ", 1); syms[int(k)] = v; continue
        if l[0] == "@": k, v = l[1:].split(" ", 1); attrs[int(k)] = v; continue
        rec, _, at = l.partition(";")
        f = rec.split()
        for a in filter(None, at.split(",")):
            if int(a.split("=")[0]) not in attrs: err(f"{where}: undeclared attribute {a}")
        if f[0] == "S":
            polys = []
            while lines[i] != "SE":
                ob = lines[i].split(); i += 1
                if ob[0] != "OB": err(f"{where}: expected OB, got {ob}"); break
                pts = [(nm(ob[1]), nm(ob[2]))]; segs = []
                while lines[i] != "OE":
                    s = lines[i].split(); i += 1
                    if s[0] == "OS": segs.append((nm(s[1]), nm(s[2]), None))
                    elif s[0] == "OC": segs.append((nm(s[1]), nm(s[2]), (nm(s[3]), nm(s[4]), s[5] == "Y")))
                    else: err(f"{where}: bad contour record {s}")
                i += 1
                if not segs or segs[-1][:2] != pts[0]: err(f"{where}: open contour")
                polys.append((ob[3], pts[0], segs))
            i += 1
            feats.append(("S", polys, f[1]))
        else:
            if f[0] in "PLA":
                si = int(f[3] if f[0] == "P" else (f[5] if f[0] == "L" else f[7]))
                if si not in syms: err(f"{where}: undeclared symbol {si}")
            pol = {"P": f[4] if len(f) > 4 else "P", "L": f[6] if len(f) > 6 else "P", "A": f[8] if len(f) > 8 else "P"}.get(f[0], "P")
            names = ",".join(attrs.get(int(a.split("=")[0]), "?") + ("=" + a.split("=")[1] if "=" in a else "") for a in filter(None, at.split(",")))
            feats.append((f[0], f, pol, names))
    return syms, feats

def area2(start, segs):
    a = 0.0; p = start
    for x, y, arc in segs:
        a += p[0] * y - x * p[1]
        if arc:
            cx, cy, cw = arc
            sx, sy, ex, ey = p[0] - cx, p[1] - cy, x - cx, y - cy
            th = math.atan2(sx * ey - sy * ex, sx * ex + sy * ey)
            if not cw and th <= 0: th += 2 * math.pi
            if cw and th >= 0: th -= 2 * math.pi
            a += (sx * sx + sy * sy) * (th - math.sin(th))
        p = (x, y)
    return a

def sym_extent(name, rot_cw):
    a = math.radians(rot_cw); c, s = abs(math.cos(a)), abs(math.sin(a))
    box = lambda w, h: (w * c + h * s, w * s + h * c)
    m = re.fullmatch(r"r([\d.]+)", name)
    if m: v = float(m[1]) / 1000; return (v, v)
    m = re.fullmatch(r"donut_r([\d.]+)x([\d.]+)", name)
    if m: v = float(m[1]) / 1000; return (v, v)
    m = re.fullmatch(r"s([\d.]+)", name)
    if m: v = float(m[1]) / 1000; return box(v, v)
    m = re.fullmatch(r"rect([\d.]+)x([\d.]+)xr([\d.]+)", name)
    if m:
        w, h, r = (float(x) / 1000 for x in m.groups()); bw, bh = box(w - 2 * r, h - 2 * r); return (bw + 2 * r, bh + 2 * r)
    m = re.fullmatch(r"rect([\d.]+)x([\d.]+)", name)
    if m: return box(float(m[1]) / 1000, float(m[2]) / 1000)
    m = re.fullmatch(r"oval([\d.]+)x([\d.]+)", name)
    if m:
        w, h = float(m[1]) / 1000, float(m[2]) / 1000; mm_ = min(w, h); bw, bh = box(w - mm_, h - mm_); return (bw + mm_, bh + mm_)
    k = f"{job}/symbols/{name}/features"
    if k not in files: err(f"unknown symbol {name}"); return (0, 0)
    _, fs = parse_features(files[k], name)
    xs, ys = [], []
    for _, polys, *_ in fs:
        for typ, st, segs in polys:
            if typ != "I": continue
            for x, y, _a in [(st[0], st[1], None)] + segs: xs.append(x / 1e6); ys.append(y / 1e6)
    assert rot_cw == 0
    return (max(xs) - min(xs), max(ys) - min(ys))

def gerber_name(m):
    # ODB++ layer names follow the stack-up (RefEDA style since R20261104T0908) – map by matrix TYPE / row / span
    lname, t = m["NAME"].lower(), m["TYPE"]
    if t in ("SIGNAL", "POWER_GROUND"): return f"copper_l{copper_order.index(lname) + 1}.gbr"
    pre = {"SOLDER_MASK": "mask_", "SOLDER_PASTE": "paste_", "SILK_SCREEN": "silk_"}.get(t)
    if pre: return pre + ("top" if int(m["ROW"]) < first_cu_row else "bot") + ".gbr"
    if t == "DRILL":
        if "non-plated" in lname: return "drill_npth.drl"
        a, b = m["START_NAME"].lower(), m["END_NAME"].lower()
        if a not in copper_order or b not in copper_order: return None
        a, b = copper_order.index(a) + 1, copper_order.index(b) + 1
        return "drill_pth.drl" if (a, b) == (1, len(copper_order)) else f"drill_l{a}_l{b}.drl"
    return None

def odb_stats(fs):
    s = dict(flash=0, line=0, arc=0, arc_cw=0, region=0, region_pts=0, sum=0, clear=0)
    for k, f, pol, *_ in fs:
        s["clear"] += (pol == "N") * (len(f) if k == "S" else 1)
        # a hole contour of a dark surface is what the Gerber writes as a clear region (split pour holes)
        if k == "S" and pol == "P": s["clear"] += sum(typ == "H" for typ, *_ in f)
        if k == "P": s["flash"] += 1; s["sum"] += nm(f[1]) + nm(f[2])
        elif k == "L":
            a, b = (nm(f[1]), nm(f[2])), (nm(f[3]), nm(f[4]))
            if a == b: s["flash"] += 1; s["sum"] += sum(a)
            else: s["line"] += 1; s["sum"] += sum(a) + sum(b)
        elif k == "A":
            sx, sy, ex, ey, cx, cy = (nm(v) for v in f[1:7])
            s["arc"] += 1; s["sum"] += sx + sy + ex + ey + (cx - sx) + (cy - sy)
            s["arc_cw"] += f[-1] == "Y"
        elif k == "S":
            for typ, st, segs in f:
                s["region"] += 1; s["region_pts"] += len(segs); s["sum"] += sum(x + y for x, y, _ in segs)
    return s

def odb_objects(syms, fs):
    # lines and arcs are drawn with a round symbol r<um>
    def width(i):
        m = re.fullmatch(r"r([\d.]+)", syms[int(i)])
        if not m: err(f"line symbol {syms[int(i)]}"); return 0
        return int(round(float(m[1]) * 1000))
    out = []
    for k, f, pol, *_ in fs:
        dark = pol == "P"
        if k == "P": out.append(("F", nm(f[1]), nm(f[2]), dark))
        elif k == "L": out.append(("L", *(nm(v) for v in f[1:5]), width(f[5]), dark))
        elif k == "A": out.append(("A", *(nm(v) for v in f[1:7]), f[-1] == "Y", width(f[7]), dark))
        else:
            rings = []
            for typ, st, segs in f:
                pts = [st]
                for x, y, arc in segs:
                    pts += image_compare.flat_arc(pts[-1], (x, y), arc[:2], arc[2]) if arc else [(x, y)]
                rings.append(pts[:-1])
            out.append(("R", rings, dark))
    return out

# the job writes every board-space coordinate relative to the board origin (datum 0, like RefEDA's own ODB++
# export) while the Gerber / Excellon reference is absolute: `origin` (written by the test, "x y" in mm) moves the
# reference into the job's frame, so both sides are compared in the same coordinates
_o = (d / "origin").read_text().split() if (d / "origin").exists() else ["0", "0"]
OX, OY = nm(_o[0]), nm(_o[1])
def X(v): return nm(v) - OX
def Y(v): return nm(v) - OY

# unconnected inner lands the writer leaves out of ODB++ (RefEDA's form) but the Gerber keeps: (file, x, y) → kind,
# exported by the test from tr_out::unused::odb_unconnected_on_layer – only a flash at that point with the matching
# aperture function (ViaPad / ComponentPad) is dropped from the Gerber side
DROPPED = {}
if (d / "odb_dropped").exists():
    for l in (d / "odb_dropped").read_text().splitlines():
        g, x, y, k = l.split()
        DROPPED[(g, int(x), int(y))] = "ViaPad" if k == "via" else "ComponentPad"

def dropped(name, o):
    if type(o).__name__ != "Flash" or not DROPPED: return False
    want = DROPPED.get((name, nm(o.x), nm(o.y)))
    ap = getattr(o, "aperture", None)
    fn = dict(ap.attrs).get(".AperFunction") if ap is not None and ap.attrs else None
    return bool(want and fn and fn[0] == want)

def gb_stats(path):
    s = dict(flash=0, line=0, arc=0, arc_cw=0, region=0, region_pts=0, sum=0, clear=0); boxes = {}
    f = (ExcellonFile if path.suffix == ".drl" else GerberFile).open(path)
    for o in f.objects:
        t = type(o).__name__
        s["clear"] += not getattr(o, "polarity_dark", True)
        if dropped(path.name, o): continue
        if t == "Flash":
            s["flash"] += 1; s["sum"] += X(o.x) + Y(o.y)
            if path.suffix == ".gbr":
                (x0, y0), (x1, y1) = o.bounding_box(MM); boxes.setdefault((X(o.x), Y(o.y)), []).append((x1 - x0, y1 - y0))
        elif t == "Line": s["line"] += 1; s["sum"] += X(o.x1) + Y(o.y1) + X(o.x2) + Y(o.y2)
        elif t == "Arc": s["arc_cw"] += bool(o.clockwise); s["arc"] += 1; s["sum"] += X(o.x1) + Y(o.y1) + X(o.x2) + Y(o.y2) + nm(o.cx) + nm(o.cy)  # cx/cy: offsets from the start point (frame-free)
        elif t == "Region":
            pts = list(o.outline)
            if len(pts) > 1 and pts[0] == pts[-1]: pts = pts[:-1]
            s["region"] += 1; s["region_pts"] += len(pts); s["sum"] += sum(X(x) + Y(y) for x, y in pts)
    return s, boxes

ncu = sum(1 for m in matrix if m["TYPE"] in ("SIGNAL", "POWER_GROUND"))
copper_order = [m["NAME"].lower() for m in matrix if m["TYPE"] in ("SIGNAL", "POWER_GROUND")]
first_cu_row = min((int(m["ROW"]) for m in matrix if m["TYPE"] in ("SIGNAL", "POWER_GROUND")), default=0)
parsed = {}
checked = objects = box_checks = area_rows = 0
for m in matrix:
    lname = m["NAME"].lower()
    syms, fs = parse_features(files.get(f"{job}/steps/pcb/layers/{lname}/features", "UNITS=MM"), lname)
    parsed[lname] = (syms, fs)
    for k, f, *_ in fs:
        if k == "S":
            for typ, st, segs in f:
                a = area2(st, segs)
                if (typ == "I") != (a < 0): err(f"{lname}: {typ} contour orientation (area {a})")
    g = gerber_name(m)
    if g is None: continue
    if m["TYPE"] == "DRILL":
        a, b = m["START_NAME"].lower(), m["END_NAME"].lower()
        if a not in copper_order or b not in copper_order: err(f"{lname}: drill span {a}-{b}")
    a = odb_stats(fs); b, boxes = gb_stats(d / g)
    if g.endswith(".drl"):
        if a != b: err(f"{lname} vs {g}: odb {a} gerbonara {b}")
    else:
        # a text is one surface here and strokes or glyph regions in the Gerber file, a pour one surface with holes
        kept = lambda o: not dropped(g, o)
        why, scanned = image_compare.compare(odb_objects(syms, fs), image_compare.gerber_objects(d / g, lambda o: False, OX, OY, kept), "LR")
        if why: err(f"{lname} vs {g}: {why}; odb {a} gerbonara {b}")
        area_rows += scanned
    checked += 1; objects += a["flash"] + a["line"] + a["arc"] + a["region"]
    if g.endswith(".gbr"):
        mine = {}
        for k, f, *_ in fs:
            if k != "P": continue
            rot = float(f[7]) if f[6] == "8" else 0.0
            mine.setdefault((nm(f[1]), nm(f[2])), []).append(sym_extent(syms[int(f[3])], rot))
        if sorted(mine) != sorted(boxes): err(f"{lname}: pad positions differ")
        else:
            for k in mine:
                for (w1, h1), (w2, h2) in zip(sorted(mine[k]), sorted(boxes[k])):
                    box_checks += 1
                    if abs(w1 - w2) > 0.002 or abs(h1 - h2) > 0.002: err(f"{lname} pad {k}: ({w1:.4f},{h1:.4f}) vs ({w2:.4f},{h2:.4f})")

# profile
_, prof = parse_features(get("steps/pcb/profile"), "profile")
nsteps = 0
for k, f, *_ in prof:
    for typ, st, segs in f:
        if (typ == "I") != (area2(st, segs) < 0): err("profile orientation")
        nsteps += len(segs) + (1 if len(segs) == 1 and segs[0][2] else 0)  # full circle = 2 Gerber arcs
gp, _ = gb_stats(d / "profile.gbr")
if nsteps != gp["line"] + gp["arc"]: err(f"profile {nsteps} vs gerber {gp}")

# eda/data
eda = get("steps/pcb/eda/data").splitlines()
lyr = next(l for l in eda if l.startswith("LYR")).split()[1:]
plated_drills = [m["NAME"].lower() for m in matrix if m["TYPE"] == "DRILL" and "non-plated" not in m["NAME"].lower()]
drills = [m["NAME"].lower() for m in matrix if m["TYPE"] == "DRILL"]
# LYR names every matrix layer except the component layers (RefEDA's export): copper, all drill layers (plated and
# unplated), then paste / mask, then the rest (overlays, dielectrics, …), each group in matrix order
mp = [m["NAME"].lower() for m in matrix if m["TYPE"] in ("SOLDER_PASTE", "SOLDER_MASK")]
rest = [m["NAME"].lower() for m in matrix if m["TYPE"] not in ("SIGNAL", "POWER_GROUND", "DRILL", "SOLDER_PASTE", "SOLDER_MASK", "COMPONENT")]
want_lyr = copper_order + drills + mp + rest
if lyr != want_lyr: err(f"LYR {lyr} vs {want_lyr}")
hole_fids = 0; pkg_ct = 0; ct_pts = []
seen = set(); fids = 0; nets = []; pkgs = []; vias_fid = 0; last_via_snt = None; via_xy = None
cur_snt = None
for l in eda:
    f = l.split()
    if not f: continue
    if f[0] == "NET": nets.append(f[1]); cur_snt = None
    elif f[0] == "SNT": cur_snt = f
    elif f[0] == "FID":
        li, fi = int(f[2]), int(f[3]); fids += 1
        fs = parsed[lyr[li]][1]
        if fi >= len(fs): err(f"FID {l} out of range"); continue
        if (li, fi) in seen: err(f"FID twice {l}")
        seen.add((li, fi))
        # H = a drill feature, on drill layers only; on the unplated drill layer only from a pin (TOP) subnet: the
        # hole of an unplated-hole pad joins that pad's subnet (RefEDA's export), never a via / trace / plane subnet
        if (f[1] == "H") != (lyr[li] in drills): err(f"FID type vs layer: {l}")
        if f[1] == "H" and lyr[li] not in plated_drills and not (cur_snt and cur_snt[1] == "TOP"):
            err(f"unplated hole FID outside a pin subnet: {l}")
        if f[1] == "H":
            hole_fids += 1
            r = fs[fi][1]
            xy = (r[1], r[2]) if r[0] == "P" else (f"{(float(r[1]) + float(r[3])) / 2:.6f}", None)
            if cur_snt and cur_snt[1] == "VIA" and (r[0] != "P" or xy != via_xy):
                err(f"via drill FID not at the via pads: {l} {xy} {via_xy}")
            continue
        if cur_snt and cur_snt[1] == "TOP" and fs[fi][0] != "P": err(f"pin FID not a pad: {l}")
        if cur_snt and cur_snt[1] == "VIA":
            vias_fid += 1
            if fs[fi][0] != "P" or ".pad_usage=1" not in fs[fi][3]:
                err(f"via FID not a via pad: {l}")
            xy = (fs[fi][1][1], fs[fi][1][2])
            if cur_snt is not last_via_snt: last_via_snt = cur_snt; via_xy = xy
            elif xy != via_xy: err(f"via subnet pads at different points: {l}")
    elif f[0] == "PKG": pkgs.append({"name": f[1], "pins": {}})
    elif f[0] == "OB" and pkgs: ct_pts = [(float(f[1]), float(f[2]))]
    elif f[0] == "OS" and pkgs: ct_pts.append((float(f[1]), float(f[2])))
    elif f[0] == "OE" and pkgs:
        if len(ct_pts) < 4 or ct_pts[0] != ct_pts[-1]: err(f"package {pkgs[-1]['name']}: open CT contour")
        a = sum(x1 * y2 - x2 * y1 for (x1, y1), (x2, y2) in zip(ct_pts, ct_pts[1:]))
        if a >= 0: err(f"package {pkgs[-1]['name']}: CT island not clockwise")
        pkg_ct += 1
    elif f[0] == "PIN": pkgs[-1]["pins"].setdefault(f[1], []).append((float(f[3]), float(f[4])))
if fids < 100: err(f"too few FIDs {fids}")
if vias_fid < 50: err(f"too few via-subnet FIDs {vias_fid}")
if hole_fids < 50: err(f"too few hole FIDs {hole_fids}")
if pkg_ct < 1: err("no package body outline (CT)")

# components
pnp = {r["Designator"]: r for r in csv.DictReader(open(d / "pick_place.csv", newline=""))}
dx, dy = float(hdr["X_DATUM"]), float(hdr["Y_DATUM"])
pad_pos = {}
for side, lname in (("top", copper_order[0]), ("bot", copper_order[-1])):
    pad_pos[side] = {(nm(f[1]), nm(f[2])) for k, f, *_ in parsed[lname][1] if k == "P"}
# mounting holes without copper: their toeprint is the NPTH hit
npth = {(nm(f[1]), nm(f[2])) for k, f, *_ in next((parsed[m["NAME"].lower()] for m in matrix if m["TYPE"] == "DRILL" and "non-plated" in m["NAME"].lower()), ({}, []))[1] if k == "P"}
ncomp = pin_checks = 0
mx_names = {m["NAME"].lower() for m in matrix}
for side in ("top", "bot"):
    # a side without components has no comp_+_<side> layer (RefEDA's form); its file must then be absent too
    if f"comp_+_{side}" not in mx_names:
        if f"{job}/steps/pcb/layers/comp_+_{side}/components" in files: err(f"comp_+_{side} file without matrix row")
        continue
    txt = get(f"steps/pcb/layers/comp_+_{side}/components")
    cmp_ = None
    for l in txt.splitlines():
        f = l.split()
        if not f or f[0].startswith("#"): continue
        if f[0] == "CMP":
            ncomp += 1
            pk, x, y, rot, mir, ref = int(f[1]), float(f[2]), float(f[3]), float(f[4]), f[5] == "Y", f[6]
            cmp_ = (pk, x, y, rot, mir, ref)
            # RefEDA's form (oracle R20261103T2107): mirror field N on both layers – comp_+_bot itself implies the mirror
            if mir: err(f"{ref}: mirror flag")
            if ref in pnp:
                r = pnp[ref]
                if abs(x - dx - float(r["X"])) > 6e-5 or abs(y - dy - float(r["Y"])) > 6e-5: err(f"{ref}: position vs PnP")
                # packages are library footprints: top CMP rotation (clockwise) = −P&P; bottom = P&P + 180 (RefEDA's own
                # ODB++ export, oracle R20261103T2107)
                got = rot if side == "bot" else -rot
                want = float(r["Rotation"]) + (180.0 if side == "bot" else 0.0)
                if abs(((got - want) + 180) % 360 - 180) > 6e-4: err(f"{ref}: rotation vs PnP")
                if (r["Layer"] == "Bottom") != (side == "bot"): err(f"{ref}: side vs PnP")
        elif f[0] == "TOP":
            pk, cx, cy, rot, mir, ref = cmp_
            tx, ty, name = float(f[2]), float(f[3]), f[8]
            if (nm(tx), nm(ty)) not in pad_pos[side] | npth:
                err(f"{ref}.{name}: toeprint not on a pad")
            a = math.radians(-rot); ok = False
            for px, py in pkgs[pk]["pins"].get(name, []):
                # bottom: rotate clockwise, then mirror X about the component point (RefEDA, oracle R20261103T2107)
                rx = px * math.cos(a) - py * math.sin(a); ry = px * math.sin(a) + py * math.cos(a)
                if side == "bot": rx = -rx
                bx = cx + rx; by = cy + ry
                ok |= math.hypot(bx - tx, by - ty) <= 0.002
            if not ok: err(f"{ref}.{name}: package pin does not land on toeprint")
            pin_checks += 1
if ncomp == 0: err("no components")

if errs:
    print("\n".join(errs)); sys.exit(1)
print(f"OK layers={checked} objects={objects} box_checks={box_checks} area_rows={area_rows} fids={fids} pkg_ct={pkg_ct} hole_fids={hole_fids}/{sum(len(parsed[x][1]) for x in plated_drills)} nets={len(nets)} "
      f"packages={len(pkgs)} components={ncomp} pin_checks={pin_checks} files={len(files)}")
