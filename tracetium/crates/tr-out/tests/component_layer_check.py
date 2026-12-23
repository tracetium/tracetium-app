"""Gerber X2 component layers read by an independent parser (gerbonara, Apache-2.0; test-only) and compared with
the pick-and-place CSV and the CSV pin list of the same package:
python3 -I component_layer_check.py <package dir> <origin x mm> <origin y mm>
1. one ComponentMain flash (0.3 mm) per PnP row of that side, at PnP X/Y + origin, with .C / .CRot / .CVal / .CFtp
   equal to Designator / Rotation / Value / Footprint;
2. ComponentPin flashes (zero size) carry .C + .P and give, per component, exactly the pins of netlist.csv;
3. ComponentOutline,Body draws carry .C of a placed component; file function per side.
"""
import sys, csv, warnings
from pathlib import Path
warnings.simplefilter("ignore")
from gerbonara import GerberFile

d = Path(sys.argv[1]); ox, oy = float(sys.argv[2]), float(sys.argv[3])
errs = []
def err(m):
    if len(errs) < 40: errs.append(m)

pnp = list(csv.DictReader(open(d / "pick_place.csv", newline="")))
pins = {}
for r in csv.DictReader(open(d / "netlist.csv", newline="")):
    pins.setdefault(r["Designator"], set()).add(r["Pin"])
mains = pin_n = lines = 0
for side, fname, ff in (("Top", "component_top.gbr", "Component,L1,Top"), ("Bottom", "component_bot.gbr", None)):
    text = (d / fname).read_text()
    if ff and f"%TF.FileFunction,{ff}*%" not in text: err(f"{fname}: file function")
    if "%TF.FileFunction,Component,L" not in text: err(f"{fname}: not a component layer")
    g = GerberFile.open(d / fname)
    rows = {r["Designator"]: r for r in pnp if r["Layer"] == side}
    seen, got_pins = set(), {}
    for o in g.objects:
        fn = dict(o.aperture.attrs).get(".AperFunction", ("",)) if hasattr(o, "aperture") else ("",)
        des = o.attrs.get(".C", ("",))[0]
        kind = type(o).__name__
        if kind == "Flash" and fn == ("ComponentMain",):
            mains += 1
            if des in seen: err(f"{des} twice")
            seen.add(des)
            r = rows.get(des)
            if r is None: err(f"{fname}: {des} not in PnP {side}"); continue
            if abs(o.aperture.diameter - 0.3) > 1e-9: err(f"{des}: main aperture {o.aperture.diameter}")
            if abs(o.x - ox - float(r["X"])) > 0.0011 or abs(o.y - oy - float(r["Y"])) > 0.0011:
                err(f"{des}: at {o.x},{o.y} vs PnP {r['X']},{r['Y']}")
            if abs(float(o.attrs[".CRot"][0]) - float(r["Rotation"])) > 0.0011: err(f"{des}: CRot")
            if o.attrs.get(".CVal", ("",))[0] != r["Value"]: err(f"{des}: CVal")
            if o.attrs.get(".CFtp", ("",))[0] != r["Footprint"]: err(f"{des}: CFtp")
        elif kind == "Flash" and fn == ("ComponentPin",):
            pin_n += 1
            if o.aperture.diameter != 0: err(f"{des}: pin aperture")
            p = o.attrs.get(".P")
            if not p or p[0] != des: err(f"pin attrs {o.attrs}"); continue
            got_pins.setdefault(des, set()).add(p[1])
        elif kind == "Line" and fn == ("ComponentOutline", "Body"):
            lines += 1
            if des not in rows: err(f"outline of unplaced {des}")
        else:
            err(f"{fname}: unexpected {kind} {fn}")
    if seen != set(rows): err(f"{fname}: components {sorted(set(rows) ^ seen)[:5]}")
    for des in seen:
        if got_pins.get(des, set()) != pins.get(des, set()):
            err(f"{des}: pins {sorted(got_pins.get(des, set()))[:4]} vs {sorted(pins.get(des, set()))[:4]}")
if lines == 0: err("no body outlines")
if errs:
    print("\n".join(errs)); sys.exit(1)
print(f"OK components={mains} pins={pin_n} outline_lines={lines}")
