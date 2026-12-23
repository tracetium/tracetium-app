"""Reference comparison (b) for IPC-2581: the frozen reference's IPC-2581 (from its `release` package, run as a black
box) and tr-out's IPC-2581 of the same PcbDoc, compared at feature level.  Only the two OUTPUT files are read
(stdlib XML parser) – never the reference's writer source.

usage: reference_ipc_check.py <reference.xml> <tr-out.xml>

stdout, one line per comparison:  SAME <what> (<count>)  |  DIFF <what>: <details>
Normalisation: lengths in mm rounded to 1 um (both writers print 1e-6 mm artefacts of the file's 1e-4 mil grid);
a land's standard primitive is resolved from the dictionary to (kind, sizes); a pad / pin / component `Xform`
rotation of 90 / 270 deg swaps width and height of rectangular lands, rotation is dropped for circles and kept
(mod 180 for rectangles) otherwise.  Layers are matched by (layerFunction, side), not by name.
"""

import sys
import xml.etree.ElementTree as ET
from collections import Counter


def tag(e):
    return e.tag.split("}")[-1]


def kids(e, name):
    return [c for c in e if tag(c) == name]


def kid(e, name):
    for c in e:
        if tag(c) == name:
            return c
    return None


def mm(v):
    return round(float(v), 3)


def units_factor(u):
    return {"MILLIMETER": 1.0, "MICRON": 0.001, "INCH": 25.4, "MILS": 0.0254}.get(u or "MILLIMETER", 1.0)


class Doc:
    def __init__(self, path):
        self.root = ET.parse(path).getroot()
        self.prims = {}
        for d in self.root.iter():
            if tag(d) == "DictionaryStandard":
                k = units_factor(d.get("units"))
                for ent in kids(d, "EntryStandard"):
                    self.prims[ent.get("id")] = self.shape(ent[0], k)
        cad = next(e for e in self.root.iter() if tag(e) == "CadData")
        self.layers = {}
        for L in kids(cad, "Layer"):
            self.layers[L.get("name")] = (L.get("layerFunction"), L.get("side"))
        self.step = kid(cad, "Step")

    @staticmethod
    def shape(s, k):
        t = tag(s)
        g = lambda a: round(float(s.get(a, 0)) * k, 3)  # noqa: E731
        if t == "Circle":
            return ("circle", g("diameter"))
        if t == "RectRound":
            return ("rectround", g("width"), g("height"), g("radius"))
        if t == "RectCenter":
            return ("rect", g("width"), g("height"))
        if t == "RectCham":
            return ("rectcham", g("width"), g("height"), g("chamfer"))
        if t == "Oval":
            return ("oval", g("width"), g("height"))
        if t == "Contour":
            return ("contour",)
        return (t,)

    def land(self, e, extra_rot=0.0):
        """(shape, rotation) of a Pad / Pin element."""
        ref = kid(e, "StandardPrimitiveRef")
        shp = self.prims.get(ref.get("id"), ("?",)) if ref is not None else ("inline",)
        x = kid(e, "Xform")
        rot = (float(x.get("rotation", 0)) if x is not None else 0.0) + extra_rot
        return norm_rot(shp, rot)


def norm_rot(shp, rot):
    rot = rot % 360.0
    if shp[0] == "circle":
        return shp, 0.0
    if len(shp) >= 3 and shp[0] in ("rect", "rectround", "rectcham", "oval"):
        r = rot % 180.0
        if abs(r - 90.0) < 1e-6:
            shp = (shp[0], shp[2], shp[1]) + tuple(shp[3:])
            r = 0.0
        return shp, round(r if abs(r) > 1e-6 and abs(r - 180.0) > 1e-6 else 0.0, 2)
    return shp, round(rot, 2)


def loc(e):
    L = kid(e, "Location")
    return (mm(L.get("x")), mm(L.get("y"))) if L is not None else (0.0, 0.0)


def layer_features(doc):
    for lf in kids(doc.step, "LayerFeature"):
        yield lf.get("layerRef"), lf


def copper_pads(doc):
    """(function, side) of signal layers -> Counter of (x, y, shape, rot, net, comp, pin)."""
    out = {}
    for name, lf in layer_features(doc):
        fs = doc.layers.get(name)
        if not fs or fs[0] not in ("SIGNAL", "CONDUCTOR", "PLANE", "MIXED"):
            continue
        c = out.setdefault(fs, Counter())
        for st in kids(lf, "Set"):
            net = st.get("net") or ""
            for p in kids(st, "Pad"):
                pr = kid(p, "PinRef")
                shp, rot = doc.land(p)
                comp, pin = (pr.get("componentRef"), pr.get("pin")) if pr is not None else ("", "")
                c[(*loc(p), shp, rot, net, comp, pin)] += 1
    return out


def holes(doc):
    c = Counter()
    for name, lf in layer_features(doc):
        fs = doc.layers.get(name)
        if not fs or fs[0] != "DRILL":
            continue
        for h in lf.iter():
            if tag(h) == "Hole":
                c[(mm(h.get("x")), mm(h.get("y")), mm(h.get("diameter")), h.get("platingStatus"))] += 1
    return c


def components(doc):
    out = {}
    for cmp_ in kids(doc.step, "Component"):
        x = kid(cmp_, "Xform")
        rot = float(x.get("rotation", 0)) if x is not None else 0.0
        mirror = (x.get("mirror", "false") == "true") if x is not None else False
        side = doc.layers.get(cmp_.get("layerRef"), (None, cmp_.get("layerRef")))[1]
        out[cmp_.get("refDes")] = (cmp_.get("packageRef"), side, *loc(cmp_), round(rot % 360.0, 2), mirror)
    return out


def packages(doc):
    out = {}
    for p in kids(doc.step, "Package"):
        pins = []
        for pin in kids(p, "Pin"):
            shp, rot = doc.land(pin)
            pins.append((pin.get("number"), *loc(pin), shp, rot, pin.get("type")))
        out[p.get("name")] = sorted(pins)
    return out


def profile_bbox(doc):
    pr = kid(doc.step, "Profile")
    xs, ys = [], []
    for e in pr.iter():
        if tag(e) in ("PolyBegin", "PolyStepSegment", "PolyStepCurve"):
            xs.append(float(e.get("x")))
            ys.append(float(e.get("y")))
    return (mm(min(xs)), mm(min(ys)), mm(max(xs)), mm(max(ys))) if xs else None


def report(what, a, b, n=None):
    if a == b:
        print(f"SAME {what} ({n if n is not None else (len(a) if hasattr(a, '__len__') else 1)})")
        return
    if isinstance(a, Counter) and isinstance(b, Counter):
        ra, rb = a - b, b - a
        print(f"DIFF {what}: ref {sum(a.values())} tr-out {sum(b.values())}; only ref {sorted(ra)[:3]} "
              f"only tr-out {sorted(rb)[:3]}")
    elif isinstance(a, dict) and isinstance(b, dict):
        ks = sorted(set(a) | set(b))
        bad = [(k, a.get(k), b.get(k)) for k in ks if a.get(k) != b.get(k)]
        print(f"DIFF {what}: {len(bad)} of {len(ks)} differ, e.g. {bad[:2]}")
    else:
        print(f"DIFF {what}: ref {a} tr-out {b}")


def main():
    r, e = Doc(sys.argv[1]), Doc(sys.argv[2])
    sig = lambda d: sorted(fs for fs in d.layers.values() if fs[0] == "SIGNAL")  # noqa: E731
    report("signal layers", sig(r), sig(e))
    for role in ("SOLDERMASK", "PASTEMASK", "LEGEND"):
        f = lambda d: sorted(fs for fs in d.layers.values() if fs[0] == role)  # noqa: E731
        report(f"{role.lower()} layers", f(r), f(e))
    rp, ep = copper_pads(r), copper_pads(e)
    for fs in sorted(set(rp) | set(ep)):
        report(f"pads {fs[1]}", rp.get(fs, Counter()), ep.get(fs, Counter()), sum(rp.get(fs, Counter()).values()))
    rn = sorted({(k[4], k[5], k[6]) for c in rp.values() for k in c if k[5]})
    en = sorted({(k[4], k[5], k[6]) for c in ep.values() for k in c if k[5]})
    report("pin nets", rn, en)
    rh, eh = holes(r), holes(e)
    report("holes", rh, eh, sum(rh.values()))
    report("components", components(r), components(e))
    report("packages", packages(r), packages(e))
    parts = lambda d: {c.get("refDes"): c.get("part") for c in kids(d.step, "Component")}  # noqa: E731
    pr_, pe_ = parts(r), parts(e)
    if all(v is None for v in pr_.values()):
        # the reference writes no Component@part; tr-out writes the library reference (else the comment)
        print(f"NOTE part names: reference has none, tr-out {sorted(set(pe_.values()))[:4]}")
    else:
        report("part names", pr_, pe_)
    report("profile bbox", profile_bbox(r), profile_bbox(e))


if __name__ == "__main__":
    main()
