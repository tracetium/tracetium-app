"""Reference comparison (b) for ODB++, at feature level (test-only, standard library only).

Usage: python3 -I reference_odb_check.py <reference job dir> <tr-out job dir>

Both jobs are plain ODB++ directory trees (the reference's own output, run as a black box, and tr-out's .tgz
unpacked). Nothing of the reference's source is read – only its output files.

Compared:
1. matrix: layers paired by (TYPE, side) – side = before / after the signal layers in row order; drill layers by
   TYPE (the reference writes one DRILL layer, tr-out DRILL_PTH + DRILL_NPTH – their union is compared).
2. features per paired layer: P / L / A / S records as multisets – coordinates, resolved symbol (name parsed into
   kind + sizes), rotation / mirror, polarity – numbers within 2 nm (the two writers round sizes differently).
3. profile: surface contours.
4. components per side: CMP position / rotation / mirror / designator; toeprints position / rotation / pin name /
   net name.
5. eda/data: PKG records (name, pitch, box, pins); every net's set of (designator, pin) subnets.
Prints one line per comparison: 'SAME <what>' or 'DIFF <what>: <detail>'. Exit 0 always – the Rust side decides
which differences are known.
"""
import sys, pathlib, re

ref, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
TOL = 2e-6  # mm


def read(p):
    return p.read_text(encoding="utf-8", errors="replace") if p.exists() else ""


def matrix(job):
    rows = []
    for blk in re.findall(r"LAYER \{(.*?)\}", read(job / "matrix/matrix"), re.S):
        kv = dict(l.strip().split("=", 1) for l in blk.strip().splitlines() if "=" in l)
        rows.append((int(kv["ROW"]), kv["TYPE"], kv["NAME"].lower()))
    rows.sort()
    sig = [i for i, (_, t, _) in enumerate(rows) if t in ("SIGNAL", "POWER_GROUND", "MIXED")]
    m = {}
    for i, (_, t, n) in enumerate(rows):
        if t in ("SIGNAL", "POWER_GROUND", "MIXED"):
            key = ("COPPER", sig.index(i))
        elif t == "DRILL":
            key = ("DRILL", 0)
        else:
            key = (t, "top" if sig and i < sig[0] else "bot")
        m.setdefault(key, []).append(n)
    return m


def sym(name):
    """Symbol name -> (kind, sizes...) with sizes in mm (ODB++ standard symbols are in µm in MM jobs)."""
    m = re.fullmatch(r"([a-z_]+?)([0-9.]+(?:x[0-9.]+)*)(?:x(r|c)([0-9.]+))?(?:x([0-9]+))?", name)
    if not m:
        return (name,)
    dims = tuple(float(v) / 1000.0 for v in m.group(2).split("x"))
    extra = (m.group(3), float(m.group(4)) / 1000.0) if m.group(3) else ()
    return (m.group(1),) + dims + extra + ((m.group(5),) if m.group(5) else ())


def features(path):
    syms, feats, surf, cur = {}, [], [], None
    for l in read(path).splitlines():
        l = l.split(";")[0].strip()
        if not l or l[0] == "#" or l.startswith("UNITS") or l.startswith("F "):
            continue
        if l[0] == "$":
            k, v = l[1:].split(" ", 1)
            syms[int(k)] = sym(v.split()[0])
            continue
        if l[0] == "@" or l[0] == "&":
            continue
        t = l.split()
        if t[0] == "P":
            feats.append(("P", float(t[1]), float(t[2]), syms.get(int(t[3])), t[4], " ".join(t[5:7])))
        elif t[0] == "L":
            a, b = (float(t[1]), float(t[2])), (float(t[3]), float(t[4]))
            a, b = min(a, b), max(a, b)  # direction-free
            feats.append(("L",) + a + b + (syms.get(int(t[5])), t[6]))
        elif t[0] == "A":
            feats.append(("A",) + tuple(float(v) for v in t[1:7]) + (syms.get(int(t[7])), t[8], t[10]))
        elif t[0] == "S":
            cur = [t[1]]
        elif t[0] in ("OB", "OS") and cur is not None:
            cur.append((float(t[1]), float(t[2])))
        elif t[0] == "OC" and cur is not None:
            cur.append((float(t[1]), float(t[2]), float(t[3]), float(t[4]), t[5]))
        elif t[0] == "SE" and cur is not None:
            feats.append(("S", tuple(cur)))
            cur = None
    return feats


def close(a, b):
    if isinstance(a, float) and isinstance(b, float):
        return abs(a - b) <= TOL
    if isinstance(a, tuple) and isinstance(b, tuple):
        return len(a) == len(b) and all(close(x, y) for x, y in zip(a, b))
    return a == b


def key(f):
    return repr(tuple(round(v, 4) if isinstance(v, float) else v for v in f))


def multiset_diff(ra, ea):
    """Greedy tolerant matching; returns (only in reference, only in tr-out)."""
    left = sorted(ea, key=key)
    only_r = []
    for f in sorted(ra, key=key):
        for i, g in enumerate(left):
            if close(f, g):
                del left[i]
                break
        else:
            only_r.append(f)
    return only_r, left


def report(what, ra, ea):
    a, b = multiset_diff(ra, ea)
    if not a and not b:
        print(f"SAME {what} ({len(ra)})")
    else:
        kinds = lambda xs: {k: sum(1 for x in xs if x[0] == k) for k in sorted({x[0] for x in xs})}
        print(f"DIFF {what}: ref {len(ra)} tr-out {len(ea)}; only ref {kinds(a)} only tr-out {kinds(b)}; "
              f"e.g. ref {a[:1]} tr-out {b[:1]}")


print(("SAME" if ref.name == out.name else "DIFF") + f" job name {ref.name} / {out.name}")
mr, me = matrix(ref), matrix(out)
for k in sorted(set(mr) | set(me), key=str):
    if k not in mr or k not in me:
        print(f"DIFF layer {k}: ref {mr.get(k)} tr-out {me.get(k)}")
        continue
    fr = [f for n in mr[k] for f in features(ref / f"steps/pcb/layers/{n}/features")]
    fe = [f for n in me[k] for f in features(out / f"steps/pcb/layers/{n}/features")]
    if k[0] == "COMPONENT":
        continue
    report(f"layer {k[0]}:{k[1]}", fr, fe)
# Mask cross check: the reference's mask pads grown by the board's 4 mil mask expansion must equal tr-out's mask.
G = 0.1016


def grow(f, g):
    if f[0] != "P" or not isinstance(f[3], tuple):
        return f
    k, *v = f[3]
    if k == "r":
        s2 = ("r", v[0] + 2 * g)
    elif k in ("rect", "oval") and len(v) == 2:
        s2 = (k, v[0] + 2 * g, v[1] + 2 * g)
    elif k == "rect" and len(v) == 4 and v[2] == "r":
        s2 = ("rect", v[0] + 2 * g, v[1] + 2 * g, "r", v[3] + g)
    else:
        return f
    return f[:3] + (s2,) + f[4:]


for side in ("top", "bot"):
    k = ("SOLDER_MASK", side)
    if k in mr and k in me:
        fr = [grow(f, G) for n in mr[k] for f in features(ref / f"steps/pcb/layers/{n}/features")]
        fe = [f for n in me[k] for f in features(out / f"steps/pcb/layers/{n}/features")]
        report(f"mask {side} = reference + {G} mm", fr, fe)
report("profile", features(ref / "steps/pcb/profile"), features(out / "steps/pcb/profile"))


def eda(job):
    nets, pkgs, cur, net_pins = [], {}, None, {}
    lines = read(job / "steps/pcb/eda/data").splitlines()
    for l in lines:
        l = l.split(";")[0].strip()
        t = l.split()
        if not t:
            continue
        if t[0] == "NET":
            nets.append(t[1])
            net_pins[t[1]] = []
            cur = ("net", t[1])
        elif t[0] == "SNT" and t[1] == "TOP" and cur and cur[0] == "net":
            net_pins[cur[1]].append((t[2], int(t[3]), int(t[4])))
        elif t[0] == "PKG":
            cur = ("pkg", t[1])
            pkgs[t[1]] = [tuple(float(v) for v in t[2:7])]
        elif t[0] == "PIN" and cur and cur[0] == "pkg":
            pkgs[cur[1]].append((t[1], t[2], float(t[3]), float(t[4])))
        elif t[0] in ("NET", "FGR"):
            cur = None
    return nets, pkgs, net_pins


def comps(job, side):
    cs = []
    for l in read(job / f"steps/pcb/layers/comp_+_{side}/components").splitlines():
        t = l.split(";")[0].split()
        if not t:
            continue
        if t[0] == "CMP":
            cs.append({"at": (float(t[2]), float(t[3])), "rot": float(t[4]), "mir": t[5], "ref": t[6],
                       "part": t[7] if len(t) > 7 else "", "pins": []})
        elif t[0] == "TOP" and cs:
            cs[-1]["pins"].append((float(t[2]), float(t[3]), float(t[4]), t[5], int(t[6]), t[8] if len(t) > 8 else ""))
    return cs


nr, pr, npr = eda(ref)
ne, pe, npe = eda(out)
NONE = "$NONE$"
print(("SAME" if (NONE in nr) == (NONE in ne) else "DIFF") + f" no-net convention ($NONE$ net: ref {NONE in nr}, tr-out {NONE in ne})")
nr_, ne_ = [n for n in nr if n != NONE], [n for n in ne if n != NONE]
print(("SAME" if nr_ == ne_ else "DIFF") + f" net names {nr_} / {ne_}")
pk = sorted(set(pr) | set(pe))
bad = [p for p in pk if p not in pr or p not in pe or not close(tuple(pr[p]), tuple(pe[p]))]
print(("SAME" if not bad else "DIFF") + f" packages ({len(pk)})" + (f": {bad}" if bad else ""))

for side in ("top", "bot"):
    cr, ce = comps(ref, side), comps(out, side)
    for cs, nets in ((cr, nr), (ce, ne)):
        for c in cs:
            # `$NONE$` (ODB++'s net of unconnected objects) and net number -1 both mean "no net"
            c["pins"] = [p[:4] + (nets[p[4]] if 0 <= p[4] < len(nets) and nets[p[4]] != "$NONE$" else None, p[5])
                         for p in c["pins"]]
    rr = sorted((c["ref"], c["at"], c["rot"], c["mir"], tuple(c["pins"])) for c in cr)
    ee = sorted((c["ref"], c["at"], c["rot"], c["mir"], tuple(c["pins"])) for c in ce)
    print(("SAME" if close(tuple(rr), tuple(ee)) else "DIFF") + f" components {side} ({len(rr)}/{len(ee)})"
          + ("" if close(tuple(rr), tuple(ee)) else f": ref {rr[:1]} tr-out {ee[:1]}"))
    pr_ = sorted((c["ref"], c["part"]) for c in cr)
    pe_ = sorted((c["ref"], c["part"]) for c in ce)
    print(("SAME" if pr_ == pe_ else "DIFF") + f" part names {side}" + ("" if pr_ == pe_ else f": only ref {sorted(set(pr_) - set(pe_))[:4]} only tr-out {sorted(set(pe_) - set(pr_))[:4]}"))

# subnets per net as (designator, pin name), via the component order of each job (both sides: top first)
def subnets(job, nets, net_pins):
    allc = comps(job, "top") + comps(job, "bot")
    res = {}
    for n, sn in net_pins.items():
        if n == "$NONE$":
            continue
        s = set()
        for side, ci, pi in sn:
            if 0 <= ci < len(allc) and 0 <= pi < len(allc[ci]["pins"]):
                s.add((allc[ci]["ref"], allc[ci]["pins"][pi][5]))
            else:
                s.add(("?", ci, pi))
        res[n] = sorted(s, key=str)
    return res


sr, se = subnets(ref, nr, npr), subnets(out, ne, npe)
print(("SAME" if sr == se else "DIFF") + f" net subnets ({sum(len(v) for v in sr.values())} pins)"
      + ("" if sr == se else f": ref {sr} tr-out {se}"))
print(("SAME" if (ref / "steps/pcb/netlists/cadnet/netlist").exists() == (out / "steps/pcb/netlists/cadnet/netlist").exists() else "DIFF")
      + " cadnet netlist present")
