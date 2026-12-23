"""Gerber-format drill files vs the Excellon set, both parsed by gerbonara (Apache-2.0).

usage: gerber_drill_check.py DIR   – every *.drl in DIR must have a *.gbr twin with the same holes (position,
diameter) and slots (end points, diameter); every Gerber drill aperture carries a drill .AperFunction.
Prints per-file counts; exit 1 on the first difference.
"""
import sys
from collections import Counter
from pathlib import Path

from gerbonara import ExcellonFile, GerberFile

DRILL_FUNCS = {"ViaDrill", "ComponentDrill", "MechanicalDrill"}


def nm(v):
    return round(v * 1e6)


def key(o, d):
    t = type(o).__name__
    if t == "Flash":
        return ("F", nm(o.x), nm(o.y), d)
    if t == "Line":
        a, b = (nm(o.x1), nm(o.y1)), (nm(o.x2), nm(o.y2))
        return ("L", *min(a, b), *max(a, b), d)
    raise SystemExit(f"unexpected object {t}")


def main():
    d = Path(sys.argv[1])
    bad = 0
    for drl in sorted(d.glob("*.drl")):
        gbr = drl.with_suffix(".gbr")
        ex = ExcellonFile.open(drl)
        g = GerberFile.open(gbr)
        a = Counter(key(o, nm(o.aperture.diameter)) for o in ex.objects)
        b = Counter()
        funcs = Counter()
        for o in g.objects:
            b[key(o, nm(o.aperture.diameter))] += 1
            fn = dict(o.aperture.attrs or {}).get(".AperFunction")
            fn = fn[0] if isinstance(fn, (tuple, list)) else fn
            if fn not in DRILL_FUNCS:
                print(f"{gbr.name}: aperture without drill function: {fn!r}")
                bad = 1
            funcs[fn] += 1
        if a != b:
            print(f"{drl.name} vs {gbr.name}: {sum((a - b).values())} only in Excellon, "
                  f"{sum((b - a).values())} only in Gerber; e.g. {list((a - b).items())[:2]} / {list((b - a).items())[:2]}")
            bad = 1
        print(gbr.name, sum(b.values()), ",".join(f"{k}={v}" for k, v in sorted(funcs.items())))
    sys.exit(bad)


main()
