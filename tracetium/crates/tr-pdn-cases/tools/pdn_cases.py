#!/usr/bin/env python3
"""Reference values of the power network cases in ../cases (Python standard library only).

    python3 pdn_cases.py            check: stored values against the closed forms, then against a second method
    python3 pdn_cases.py --write    store the closed-form values in the case files

The inputs (geometry, material, devices) are read from the case files, so a value cannot belong to another geometry.
Closed forms: the `derivation` of each case. Second methods: finite differences for the two-dimensional fields,
nodal analysis for the strips with devices, numeric integration, a boundary method for the via pair, a double sum for
the planes. This script shares no code with the solvers it is a reference for. Exit code 1 on any deviation.
"""
import cmath
import json
import math
import sys
from pathlib import Path

CASES = Path(__file__).resolve().parent.parent / "cases"
MU0 = 1.25663706127e-6
EPS0 = 8.8541878188e-12
C0 = 299792458.0
PI = math.pi


# ---------------------------------------------------------------- reading a case

def key(quantity):
    return json.dumps(quantity, sort_keys=True)


def dv(plus, minus):
    return key({"voltage_between": {"plus": plus, "minus": minus}})


def barrel_a(b):
    """Outer radius of a barrel; the drill is the drilled hole, the plating lies inside it."""
    return b["drill_m"] / 2


class Dc:
    """Inputs of a DC case."""

    def __init__(self, case):
        m = case["model"]["dc"]
        mat = m["material"]
        self.sigma = mat["sigma_20_s_per_m"] / (1 + mat["alpha_per_k"] * (mat["temp_c"] - 20.0))
        self.layers = {la["index"]: la for la in m["layers"]}
        self.nets = {n["name"]: n for n in m["nets"]}
        self.devices = {d["id"]: d for d in m["devices"]}
        self.pins = {t["pin"]: t["contacts"][0] for n in m["nets"] for t in n["terminals"]}

    def sheet(self, layer=0):
        """Sheet conductance sigma t in siemens."""
        return self.sigma * self.layers[layer]["thickness_m"]

    def t(self, layer=0):
        return self.layers[layer]["thickness_m"]

    def copper(self, net, i=0):
        return self.nets[net]["copper"][i]["shape"]

    def contact(self, pin):
        return self.pins[pin]["shape"]

    def strip_r(self, net, a, b):
        """Resistance of a straight horizontal strip between the facing edges of two contacts."""
        (_, y0, _, y1) = self.copper(net)["rect"]
        ra, rb = sorted((self.contact(a)["rect"], self.contact(b)["rect"]))
        return (rb[0] - ra[2]) / ((y1 - y0) * self.sheet(self.pins[a]["layer"]))

    def barrel_r(self, b, top=None, bottom=None):
        """Resistance of a barrel between two layers, its ends unless given."""
        top, bottom = b["from"] if top is None else top, b["to"] if bottom is None else bottom
        area = PI * (barrel_a(b) ** 2 - (barrel_a(b) - b["plating_m"]) ** 2)
        length = abs(self.layers[top]["z_m"] - self.layers[bottom]["z_m"])
        return length / (self.sigma * area)

    def barrels(self):
        return [b for n in self.nets.values() for b in n["barrels"]]


# ---------------------------------------------------------------- closed forms, DC

def density(case):
    return [e["quantity"]["current_density_at"] for e in case["expected"]
            if "current_density_at" in e.get("quantity", {})]


def jkey(j):
    return key({"current_density_at": j})


def dc_strip(case):
    p = Dc(case)
    i = p.devices["I1"]["i_a"]
    r = p.strip_r("P", "J1.1", "U1.1")
    y = p.copper("P")["rect"]
    out = {dv("J1.1", "U1.1"): i * r, key({"copper_power": {"net": "P"}}): i * i * r}
    for j in density(case):
        out[jkey(j)] = i / ((y[3] - y[1]) * p.t())
    return out


def dc_annulus(case):
    p = Dc(case)
    i = p.devices["I1"]["i_a"]
    a, b = p.contact("J1.1")["ring"]["r_out"], p.contact("U1.1")["ring"]["r_in"]
    out = {dv("J1.1", "U1.1"): i * math.log(b / a) / (2 * PI * p.sheet())}
    for j in density(case):
        out[jkey(j)] = i / (2 * PI * math.hypot(*j["at"]) * p.t())
    return out


def dc_arc(case):
    p = Dc(case)
    i = p.devices["I1"]["i_a"]
    s = p.copper("P")["arc_track"]
    ln = math.log(s["r_out"] / s["r_in"])
    out = {dv("J1.1", "U1.1"): i * (PI / 2) / (p.sheet() * ln)}
    for j in density(case):
        out[jkey(j)] = i / (p.t() * math.hypot(*j["at"]) * ln)
    return out


CORNER = 1 - 2 * math.log(2) / PI


def step_squares(k):
    return ((k * k + 1) / k * math.log((k + 1) / (k - 1)) - 2 * math.log(4 * k / (k * k - 1))) / PI


def corner_dims(p):
    a, b = p.contact("J1.1")["rect"], p.contact("U1.1")["rect"]
    w = a[2] - a[0]
    return w, b[1] - a[3], b[0] - a[2]


def dc_corner(case):
    p = Dc(case)
    w, l1, l2 = corner_dims(p)
    return {dv("J1.1", "U1.1"): p.devices["I1"]["i_a"] * (l1 / w + l2 / w + CORNER) / p.sheet()}


def step_dims(p):
    a, b = p.contact("J1.1")["rect"], p.contact("U1.1")["rect"]
    xs = sorted({q[0] for q in p.copper("P")["polygon"]})
    return a[3] - a[1], b[3] - b[1], xs[1] - a[2], b[0] - xs[1]


def dc_step(case):
    p = Dc(case)
    w1, w2, l1, l2 = step_dims(p)
    sq = l1 / w1 + l2 / w2 + step_squares(w2 / w1)
    return {dv("J1.1", "U1.1"): p.devices["I1"]["i_a"] * sq / p.sheet()}


def dc_plate(case):
    p = Dc(case)
    return {dv("D.1", "C.1"): p.devices["I1"]["i_a"] * math.log(2) / (PI * p.sheet())}


def dc_barrel(case):
    p = Dc(case)
    i, b = p.devices["I1"]["i_a"], p.barrels()[0]
    r = p.barrel_r(b, p.pins["J1.1"]["layer"], p.pins["U1.1"]["layer"])
    for pin in ("J1.1", "U1.1"):
        rb = p.contact(pin)["ring"]["r_in"]
        r += math.log(rb / barrel_a(b)) / (2 * PI * p.sheet(p.pins[pin]["layer"]))
    return {dv("J1.1", "U1.1"): i * r, key({"barrel_current": {"barrel": b["id"]}}): i}


def slot_edge(length, width, n):
    """n points evenly spaced along the edge of a slot with round ends, centred on the origin, along x."""
    r, half = width / 2, (length - width) / 2
    total = 4 * half + 2 * PI * r
    points = []
    for k in range(n):
        s = (k + 0.5) / n * total
        side = 1
        if s >= total / 2:
            s, side = s - total / 2, -1
        if s < 2 * half:
            x, y = half - s, r
        else:
            a = PI / 2 + (s - 2 * half) / r
            x, y = -half + r * math.cos(a), r * math.sin(a)
        points.append(complex(side * x, side * y))
    return points, total / n


def slot_ln(slot, outer):
    """ln(outer circle / effective radius) of a slot: R = that / (2 pi sigma t)."""
    points, step = slot_edge(slot["length_m"], slot["width_m"], 160)

    def g(z, w):
        # line charge at w inside the earthed circle; evenly spaced points see themselves at step / (2 pi), which is
        # exact for a circle
        near = abs(z - w) if z != w else step / (2 * PI)
        return math.log(abs(outer - z * w.conjugate() / outer) / near)
    charge = sum(linear_solve([[g(z, w) for w in points] for z in points], [1.0] * len(points)))
    return 1 / charge


def dc_slot(case):
    p = Dc(case)
    i, b = p.devices["I1"]["i_a"], p.barrels()[0]
    r = p.barrel_r(b)
    for pin in ("J1.1", "U1.1"):
        ln = slot_ln(b["hole"]["slot"], p.contact(pin)["ring"]["r_in"])
        r += ln / (2 * PI * p.sheet(p.pins[pin]["layer"]))
    return {dv("J1.1", "U1.1"): i * r, key({"barrel_current": {"barrel": b["id"]}}): i}


def via_cell_squares(x, pitch, a):
    """Resistance times sigma t of one cell, from a contact at distance x to the wall of the via."""
    return x / pitch - math.log(2 * PI * a / pitch) / (2 * PI) - (PI * a / pitch) ** 2 / (2 * PI)


def dc_via_row(case):
    p = Dc(case)
    i, bs = p.devices["I1"]["i_a"], p.barrels()
    n, a = len(bs), barrel_a(bs[0])
    pitch = bs[1]["at"][1] - bs[0]["at"][1]
    x0 = bs[0]["at"][0] - p.contact("J1.1")["rect"][2]
    x1 = p.contact("U1.1")["rect"][0] - bs[0]["at"][0]
    r = via_cell_squares(x0, pitch, a) / p.sheet(0) + via_cell_squares(x1, pitch, a) / p.sheet(1) + p.barrel_r(bs[0])
    out = {dv("J1.1", "U1.1"): i * r / n}
    for b in bs:
        out[key({"barrel_current": {"barrel": b["id"]}})] = i / n
    return out


def sample_branches(p):
    """Lengths of the sample board: the track, the row up to and behind the vias, and the ground."""
    x0, x1 = (p.contact(q)["drilled_rect"]["rect"][2] for q in ("J1.1", "J1.2"))
    row = [b for b in p.barrels() if b["id"].startswith("V")]
    x_via, u1, u2 = row[0]["at"][0], p.contact("U1.1")["rect"], p.contact("U1.2")["rect"]
    gnd = p.contact("U1.3")["drilled_rect"]["rect"]
    track = (u1[0] - x0) / ((u1[3] - u1[1]) * p.sheet(0))
    ground = (gnd[0] - x1) / ((gnd[3] - gnd[1]) * p.sheet(1))
    return track, row, x_via - x0, u2[0] - x_via, ground


def sample_values(p, drop, currents, ground_r, row):
    """Expected values from the drop of the supply and the currents of the two supply pins."""
    i = p.devices["U1"]["i_a"]
    out = {dv("J1.1", "U1.1"): drop, key({"rail_worst_drop": {"net": "P3V3"}}): drop,
           dv("U1.3", "J1.2"): i * ground_r, dv("U1.1", "U1.3"): p.devices["PS1"]["v"] - drop - i * ground_r}
    for pin, c in zip(("U1.1", "U1.2"), currents):
        out[key({"pin_current": {"pin": pin}})] = c
    for b in row:
        out[key({"barrel_current": {"barrel": b["id"]}})] = currents[1] / len(row)
    return out


def dc_sample(case):
    p = Dc(case)
    i = p.devices["U1"]["i_a"]
    r_a, row, x0, x1, ground_r = sample_branches(p)
    pitch, a = row[1]["at"][1] - row[0]["at"][1], barrel_a(row[0])
    cell = via_cell_squares(x0, pitch, a) / p.sheet(1) + via_cell_squares(x1, pitch, a) / p.sheet(0)
    r_b = (cell + p.barrel_r(row[0])) / len(row)
    r = r_a * r_b / (r_a + r_b)
    return sample_values(p, i * r, (i * r / r_a, i * r / r_b), ground_r, row)


def dc_bus(case):
    p = Dc(case)
    n = sum(d["type"] == "current_sink" for d in p.devices.values())
    drop, power, out, prev = 0.0, 0.0, {}, "J1.1"
    for k in range(1, n + 1):
        i = sum(p.devices[f"I{m}"]["i_a"] for m in range(k, n + 1))
        r = p.strip_r("P", prev, f"U{k}.1")
        drop += i * r
        power += i * i * r
        prev = f"U{k}.1"
        out[dv("J1.1", prev)] = drop
    out[key({"copper_power": {"net": "P"}})] = power
    return out


def dc_supply(case):
    p = Dc(case)
    s, i = p.devices["PS1"], p.devices["U1"]["i_a"]
    r1, r2 = p.strip_r("P3V3", "J1.1", "U1.1"), p.strip_r("GND", "J1.2", "U1.2")
    v = s["v"] - i * s["r_out_ohm"]
    return {dv("J1.1", "J1.2"): v, dv("U1.1", "U1.2"): v - i * (r1 + r2),
            dv("J1.1", "U1.1"): i * r1, dv("U1.2", "J1.2"): i * r2,
            key({"copper_power": {"net": "P3V3"}}): i * i * r1, key({"copper_power": {"net": "GND"}}): i * i * r2}


def dc_loop(case):
    """One source, supply strips joined by at most one series element, one load, one ground strip."""
    p = Dc(case)
    s, i = p.devices["PS1"], p.devices["U1"]["i_a"]
    out, drop, at = {}, i * s["r_out_ohm"], "J1.1"
    out[key({"voltage_at": {"pin": "J1.2"}})] = 0.0
    out[key({"voltage_at": {"pin": at}})] = s["v"] - drop
    if "D1" in p.devices:
        d = p.devices["D1"]
        first = i * p.strip_r("P5V", at, "D1.1")
        across = d["v_drop"] + d["r_ohm"] * i
        out[dv(at, "D1.1")], out[dv("D1.1", "D1.2")] = first, across
        drop += first + across
        at = "D1.2"
    net = "P5V_F" if "D1" in p.devices else "P3V3"
    last, ground = i * p.strip_r(net, at, "U1.1"), i * p.strip_r("GND", "J1.2", "U1.2")
    out[dv(at, "U1.1")], out[dv("U1.2", "J1.2")] = last, ground
    out[key({"voltage_at": {"pin": "U1.1"}})] = s["v"] - drop - last
    out[key({"voltage_at": {"pin": "U1.2"}})] = ground
    out[dv("U1.1", "U1.2")] = s["v"] - drop - last - ground
    out[key({"pin_current": {"pin": "J1.1"}})] = -i
    out[key({"pin_current": {"pin": "U1.1"}})] = i
    out[key({"rail_worst_drop": {"net": net}})] = last
    out[key({"copper_power": {"net": net}})] = i * last
    limit = case["model"]["dc"].get("max_drop_fraction")
    for e in case["expected"]:
        q = e["quantity"]
        if limit is not None and "drop_over_limit" in q:
            # the verdict must be the same for the copper of one net alone and for the whole way from the source
            allowed = limit * s["v"]
            total = drop + last + ground
            alone = max(last, ground)
            if (alone > allowed) != (total > allowed):
                raise ValueError(f"{case['id']}: the verdict depends on what the drop is measured from")
            out[key(q)] = float(total > allowed)
    return out


def dc_negative(case):
    p = Dc(case)
    volts, i = abs(p.devices["PS1"]["v"]), p.devices["U1"]["i_a"]
    rail, ground = i * p.strip_r("VEE", "J1.1", "U1.1"), i * p.strip_r("GND", "J1.2", "U1.2")
    allowed = case["model"]["dc"]["max_drop_fraction"] * volts
    if (rail > allowed) != (rail + ground > allowed):
        raise ValueError(f"{case['id']}: the verdict depends on what the drop is measured from")
    out = {dv("U1.2", "U1.1"): volts - rail - ground, dv("U1.1", "J1.1"): rail,
           key({"drop_over_limit": {"nets": ["VEE", "GND"]}}): float(rail > allowed),
           key({"rail_worst_drop": {"net": "VEE"}}): rail, key({"rail_worst_drop": {"net": "GND"}}): ground}
    # against VEE at the source first, then shifted to the return pin of the source
    against_vee = {"J1.1": 0.0, "U1.1": rail, "U1.2": volts - ground, "J1.2": volts}
    zero = against_vee[p.devices["PS1"]["minus"][0]]
    out.update({key({"voltage_at": {"pin": q}}): v - zero for q, v in against_vee.items()})
    return out


def dc_not_joined(case):
    """V2 is the only connection of the layers."""
    i = Dc(case).devices["I1"]["i_a"]
    return {key({"barrel_current": {"barrel": "V2"}}): i,
            key({"assumption_reported": {"code": "barrel-not-connected"}}): 1.0}


def verdicts(case, drops):
    """Answers about the drop limit from {net: (drop, nominal voltage)}."""
    limit = case["model"]["dc"]["max_drop_fraction"]
    return {key(e["quantity"]): float(any(drops[n][0] > limit * drops[n][1]
                                          for n in e["quantity"]["drop_over_limit"]["nets"]))
            for e in case["expected"] if "drop_over_limit" in e["quantity"]}


def dc_stages(case):
    """A source and one or more regulators one behind the other on a common ground strip, one load at the end."""
    p = Dc(case)
    net_of = {t["pin"]: n["name"] for n in p.nets.values() for t in n["terminals"]}
    regulators = [d for d in p.devices.values() if d["type"] == "regulator"]
    load = next(d for d in p.devices.values() if d["type"] == "current_sink")
    s = p.devices["PS1"]
    # one stage: open voltage, output resistance, output pin, ground pin, efficiency
    stages = [(s["v"], s["r_out_ohm"], s["plus"][0], s["minus"][0], None)]
    stages += [(d["v_out"], d["r_out_ohm"], d["output"][0], d["ground"][0], d["efficiency"]) for d in regulators]
    ends = [(d["input"][0], d["ground"][0]) for d in regulators] + [(load["plus"][0], load["minus"][0])]
    current, need = [0.0] * len(stages), 0.0
    for k in range(len(stages) - 1, -1, -1):
        v, r_out, pin, gnd, eta = stages[k]
        r = r_out + p.strip_r(net_of[pin], pin, ends[k][0]) + p.strip_r("GND", gnd, ends[k][1])
        last = k == len(stages) - 1
        current[k] = load["i_a"] if last else 2 * need / (v + math.sqrt(v * v - 4 * r * need))
        if eta:
            need = (v - r_out * current[k]) * current[k] / eta
    out, drops, ground = {}, {}, 0.0
    for (v, r_out, pin, gnd, _), (end, end_gnd), i in zip(stages, ends, current):
        drop = i * p.strip_r(net_of[pin], pin, end)
        out[key({"voltage_at": {"pin": gnd}})] = ground
        out[key({"voltage_at": {"pin": pin}})] = ground + v - r_out * i
        out[key({"voltage_at": {"pin": end}})] = ground + v - r_out * i - drop
        out[key({"rail_worst_drop": {"net": net_of[pin]}})] = drop
        drops[net_of[pin]] = (drop, v)
        ground += i * p.strip_r("GND", gnd, end_gnd)
    for d, i in zip(regulators, current[:-1]):
        out[key({"device_input_current": {"device": d["id"]}})] = i
    out.update(verdicts(case, drops))
    return out


def dc_stacked(case):
    """PS2 stands on the far end of the rail of PS1; the load runs from the upper rail to the ground."""
    p = Dc(case)
    a, b, i = p.devices["PS1"]["v"], p.devices["PS2"]["v"], p.devices["U1"]["i_a"]
    mid, top = i * p.strip_r("MID", "J1.1", "J2.2"), i * p.strip_r("TOP", "J2.1", "U1.1")
    volts = {"J1.2": 0.0, "J1.1": a, "J2.2": a - mid, "J2.1": a - mid + b, "U1.1": a - mid + b - top,
             "U1.2": i * p.strip_r("GND", "J1.2", "U1.2")}
    out = {key({"voltage_at": {"pin": q}}): v for q, v in volts.items()}
    out.update({key({"rail_worst_drop": {"net": "MID"}}): mid, key({"rail_worst_drop": {"net": "TOP"}}): top})
    answer = verdicts(case, {"MID": (mid, a), "TOP": (top, b)})
    if answer != verdicts(case, {"MID": (mid, a), "TOP": (top, a + b)}):
        raise ValueError(f"{case['id']}: the verdict depends on the nominal voltage of TOP")
    out.update(answer)
    return out


def dc_isolated(case):
    p = Dc(case)
    s, u, i = p.devices["PS1"], p.devices["U1"], p.devices["U2"]["i_a"]
    r_supply, r_gnd = p.strip_r("P12V", "J1.1", "U1.1"), p.strip_r("GND", "J1.2", "U1.2")
    vo = u["v_out"] - u["r_out_ohm"] * i
    need = vo * i / u["efficiency"]
    r = s["r_out_ohm"] + r_supply + r_gnd
    i_in = 2 * need / (s["v"] + math.sqrt(s["v"] ** 2 - 4 * r * need))
    source = s["v"] - i_in * s["r_out_ohm"]
    volts = {"J1.2": 0.0, "J1.1": source, "U1.1": source - i_in * r_supply, "U1.2": i_in * r_gnd,
             "U1.4": 0.0, "U1.3": vo, "U2.1": vo - i * p.strip_r("P5V", "U1.3", "U2.1"),
             "U2.2": i * p.strip_r("GND_ISO", "U1.4", "U2.2")}
    out = {key({"voltage_at": {"pin": q}}): v for q, v in volts.items()}
    out[key({"device_input_current": {"device": "U1"}})] = i_in
    return out


def dc_regulator(case):
    p = Dc(case)
    s, u, i = p.devices["PS1"], p.devices["U1"], p.devices["U2"]["i_a"]
    r_in = p.strip_r("P5V", "J1.1", "U1.1") + p.strip_r("GND", "J1.2", "U1.2")
    r_gnd = p.strip_r("GND", "U1.2", "U2.2")
    vo = u["v_out"] - u["r_out_ohm"] * i
    r = s["r_out_ohm"] + r_in
    need = vo * i / u["efficiency"]
    i_in = 2 * need / (s["v"] + math.sqrt(s["v"] ** 2 - 4 * r * need))
    return {key({"device_input_current": {"device": "U1"}}): i_in, dv("U1.1", "U1.2"): s["v"] - i_in * r,
            dv("U1.3", "U1.2"): vo, dv("U2.1", "U2.2"): vo - i * (p.strip_r("P1V2", "U1.3", "U2.1") + r_gnd),
            dv("U2.2", "U1.2"): i * r_gnd, dv("J1.1", "U1.1"): i_in * p.strip_r("P5V", "J1.1", "U1.1")}


# ---------------------------------------------------------------- closed forms, AC

def zkey(f):
    return key({"impedance": {"f_hz": f}})


def frequencies(case):
    return [next(iter(e["quantity"].values()))["f_hz"] for e in case["expected"]
            if isinstance(e["quantity"], dict)]


def pair_l(v):
    return MU0 * v["length_m"] / PI * math.acosh(v["spacing_m"] / v["diameter_m"])


def branch_l(b):
    return b["l_h"] + (pair_l(b["mount"]) if "mount" in b else 0.0)


def branch_z(b, f):
    w = 2 * PI * f
    x = w * branch_l(b) - (1 / (w * b["c_f"]) if b["c_f"] else 0.0)
    return complex(b["r_ohm"], x) / b["count"]


def parallel_z(bs, f):
    return 1 / sum(1 / branch_z(b, f) for b in bs)


def golden_max(fn, lo, hi):
    g = (math.sqrt(5) - 1) / 2
    for _ in range(200):
        a, b = hi - g * (hi - lo), lo + g * (hi - lo)
        lo, hi = (lo, b) if fn(a) > fn(b) else (a, hi)
    return (lo + hi) / 2


def series_f0(b):
    return 1 / (2 * PI * math.sqrt(branch_l(b) * b["c_f"]))


def ac_parallel(case):
    bs = case["model"]["ac"]["parallel"]
    out = {zkey(f): parallel_z(bs, f) for f in frequencies(case)}
    out[key("series_resonance_hz")] = series_f0(bs[0]) if bs[0]["c_f"] else None
    if len(bs) == 2 and all(b["c_f"] for b in bs):
        lo, hi = sorted(series_f0(b) for b in bs)
        out[key("antiresonance_hz")] = golden_max(lambda f: abs(parallel_z(bs, f)), lo * 1.01, hi / 1.01)
    return out


def planes(case):
    p = case["model"]["ac"]["plane_pair"]
    (a, b), ports = p["size_m"], {q["id"]: q["at"] for q in p["ports"]}
    return p, a, b, ports["A"], ports["B"]


def wave_k2(p, f):
    return (2 * PI * f) ** 2 * MU0 * EPS0 * p["eps_r"] * complex(1, -p["tan_delta"])


def cosh_ratio(k, x1, x2, a):
    """cosh(k x1) cosh(k (a - x2)) / (k sinh(k a)) for x1 <= x2, without overflow."""
    def c(u):
        return 1 + cmath.exp(-2 * k * u)
    return cmath.exp(k * (x1 - x2)) * c(x1) * c(a - x2) / (2 * k * (1 - cmath.exp(-2 * k * a)))


def transfer_z(case, f):
    p, a, b, pa, pb = planes(case)
    k2, total = wave_k2(p, f), 0
    x1, x2 = sorted((pa[0], pb[0]))
    for n in range(0, 200):
        kn = n * PI / b
        term = cosh_ratio(cmath.sqrt(kn * kn - k2), x1, x2, a) * math.cos(kn * pa[1]) * math.cos(kn * pb[1])
        total += term * (2 if n else 1) / b
    return 2j * PI * f * MU0 * p["separation_m"] * total


def ac_planes(case):
    p, a, b, _, _ = planes(case)
    out = {key({"transfer_impedance": {"from": "A", "to": "B", "f_hz": f}}): transfer_z(case, f)
           for f in frequencies(case)}
    out[key("plane_capacitance_f")] = EPS0 * p["eps_r"] * a * b / p["separation_m"]
    out[key("first_plane_resonance_hz")] = C0 / (2 * max(a, b) * math.sqrt(p["eps_r"]))
    return out


def ac_via_pair(case):
    return {key("loop_inductance_h"): pair_l(case["model"]["ac"]["via_pair"])}


def ac_target(case):
    t = case["model"]["ac"]["target"]
    z = t["rail_v"] * t["ripple_fraction"] / t["step_a"]
    worst = max(abs(branch_z(t["capacitor"], f)) for f in t["band_hz"])
    return {key("target_impedance_ohm"): z, key("capacitor_count"): math.ceil(worst / z)}


CLOSED = {
    "dc-strip": dc_strip, "dc-strip-hot": dc_strip, "dc-annulus": dc_annulus, "dc-arc-90": dc_arc,
    "dc-corner": dc_corner, "dc-width-step": dc_step, "dc-plate-4-corners": dc_plate,
    "dc-barrel-coaxial": dc_barrel, "dc-via-row": dc_via_row, "dc-sample-board": dc_sample, "dc-bus-5-loads": dc_bus,
    "dc-supply-loop": dc_supply, "dc-regulator-chain": dc_regulator, "dc-regulator-1a": dc_regulator,
    "dc-regulator-10ma": dc_regulator, "dc-barrel-polygon-hole": dc_barrel, "dc-slot-hole": dc_slot,
    "dc-via-row-polygon-holes": dc_via_row,
    "dc-limit-remote-ground": dc_stages, "dc-limit-two-regulators": dc_stages, "dc-limit-stacked-sources": dc_stacked,
    "dc-via-through-cutout": dc_barrel, "dc-barrel-not-joined": dc_not_joined, "dc-isolated-regulator": dc_isolated,
    "dc-ideal-source": dc_loop, "dc-unconnected-pad": dc_loop, "dc-small-load": dc_loop, "dc-small-load-1ma": dc_loop,
    "dc-series-element": dc_loop, "dc-limit-behind-series": dc_loop, "dc-limit-behind-series-met": dc_loop,
    "dc-limit-negative-rail": dc_negative, "dc-limit-negative-source": dc_negative,
    "dc-limit-ground": dc_loop, "dc-limit-ground-met": dc_loop,
    "ac-capacitor": ac_parallel, "ac-antiresonance": ac_parallel, "ac-ten-capacitors": ac_parallel,
    "ac-regulator-capacitor": ac_parallel, "ac-mounted-capacitor": ac_parallel,
    "ac-planes-capacitance": ac_planes, "ac-planes-transfer": ac_planes,
    "ac-via-pair": ac_via_pair, "ac-target": ac_target,
}


# ---------------------------------------------------------------- second methods

def solve_grid(nx, ny, inside, contact):
    """Potentials of a sheet of square cells (sheet conductance 1) by band elimination.

    inside(i, j) says whether a cell is copper; contact(i, j) gives the fixed potential of a contact cell or None.
    The contact boundary is the face of the cell, hence twice the conductance there. Returns (potential, current)
    functions: the potential of a cell and the current leaving a contact cell set."""
    fixed = {(i, j): contact(i, j) for i in range(nx) for j in range(ny) if inside(i, j)}
    free = [c for c, v in fixed.items() if v is None]
    number = {c: n for n, c in enumerate(free)}
    band = ny + 1
    rows, rhs = [], []

    def links(i, j):
        for c in ((i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)):
            if c in fixed:
                yield c, 1.0 if fixed[c] is None and fixed[(i, j)] is None else 2.0

    for n, (i, j) in enumerate(free):
        row, b = [0.0] * (band + 1), 0.0
        for c, g in links(i, j):
            row[0] += g
            if fixed[c] is None:
                if number[c] > n:
                    row[number[c] - n] = -g
            else:
                b += g * fixed[c]
        rows.append(row)
        rhs.append(b)
    for n, row in enumerate(rows):
        for d in range(1, min(band, len(rows) - n - 1) + 1):
            if row[d]:
                q = row[d] / row[0]
                target = rows[n + d]
                target[:band + 1 - d] = [x - q * y for x, y in zip(target, row[d:])]
                rhs[n + d] -= q * rhs[n]
    x = [0.0] * len(rows)
    for n in range(len(rows) - 1, -1, -1):
        row = rows[n]
        x[n] = (rhs[n] - sum(g * v for g, v in zip(row[1:], x[n + 1:n + 1 + band]))) / row[0]

    def potential(i, j):
        v = fixed[(i, j)]
        return x[number[(i, j)]] if v is None else v

    def current(level):
        return sum(g * (level - potential(*c)) for cell, v in fixed.items() if v == level
                   for c, g in links(*cell) if fixed[c] is None)
    return potential, current


def grid_squares(nx, ny, inside, contact):
    """Resistance in squares between the contacts at potential 1 and 0."""
    return 1 / solve_grid(nx, ny, inside, contact)[1](1.0)


def fd_corner(case):
    p = Dc(case)
    w, l1, l2 = corner_dims(p)
    n = 24
    a, b = round(l1 / w * n), round(l2 / w * n)
    sq = grid_squares(b + n + 1, a + n + 1, lambda i, j: i < n or j > a,
                      lambda i, j: 1.0 if j == 0 else 0.0 if i == b + n else None)
    return {dv("J1.1", "U1.1"): p.devices["I1"]["i_a"] * sq / p.sheet()}, 2e-3


def fd_step(case):
    p = Dc(case)
    w1, w2, l1, l2 = step_dims(p)
    n = 20
    h = w1 / n
    m1, m2, wide = round(l1 / h), round(l2 / h), round(w2 / h)
    sq = grid_squares(m1 + m2 + 2, wide, lambda i, j: j < n or i > m1,
                      lambda i, j: 1.0 if i == 0 else 0.0 if i == m1 + m2 + 1 else None)
    return {dv("J1.1", "U1.1"): p.devices["I1"]["i_a"] * sq / p.sheet()}, 2e-3


def fd_plate(case):
    p = Dc(case)
    side = p.copper("P")["rect"][2]
    n = round(side / p.contact("A.1")["rect"][2])
    ends = {(0, 0): 1.0, (n - 1, 0): 0.0}
    v, current = solve_grid(n, n, lambda i, j: True, lambda i, j: ends.get((i, j)))
    r = (v(0, n - 1) - v(n - 1, n - 1)) / current(1.0)
    return {dv("D.1", "C.1"): p.devices["I1"]["i_a"] * r / p.sheet()}, 2e-3


def fd_row_r(p, bs, parts):
    """Resistance of a row of vias by one half cell (mirror walls), 3 pitches long, then the rest of the strip in
    squares; `parts` = (length, layer) of the strip on both sides of the vias."""
    a, pitch = barrel_a(bs[0]), bs[1]["at"][1] - bs[0]["at"][1]
    n = 40
    h = pitch / 2 / n
    left, dead = 6 * n, 3 * n

    def contact(i, j):
        if i == 0:
            return 1.0
        return 0.0 if math.hypot(i - 1 + 0.5 - left, j + 0.5) * h < a else None
    sq = grid_squares(left + dead + 1, n, lambda i, j: True, contact) / 2
    r = p.barrel_r(bs[0])
    for x, layer in parts:
        r += (sq + x / pitch - 3) / p.sheet(layer)
    return r / len(bs)


def fd_via_row(case):
    p = Dc(case)
    bs = p.barrels()
    x0 = bs[0]["at"][0] - p.contact("J1.1")["rect"][2]
    x1 = p.contact("U1.1")["rect"][0] - bs[0]["at"][0]
    return {dv("J1.1", "U1.1"): p.devices["I1"]["i_a"] * fd_row_r(p, bs, ((x0, 0), (x1, 1)))}, 2e-3


def fd_sample(case):
    """The row of vias from the grid; both branches as one circuit with the pins of the load at one voltage."""
    p = Dc(case)
    r_a, row, x0, x1, ground_r = sample_branches(p)
    r_b = fd_row_r(p, row, ((x0, 1), (x1, 0)))
    # unknowns: current of the track, current of the row, drop
    i_a, i_b, drop = linear_solve([[r_a, 0.0, -1.0], [0.0, r_b, -1.0], [1.0, 1.0, 0.0]],
                                  [0.0, 0.0, p.devices["U1"]["i_a"]])
    return sample_values(p, drop, (i_a, i_b), ground_r, row), 2e-3


def fd_slot(case):
    """A quarter of the disc on a square grid; the outer circle is nearer than in the case and the rest is added."""
    p = Dc(case)
    b = p.barrels()[0]
    slot = b["hole"]["slot"]
    r, half = slot["width_m"] / 2, (slot["length_m"] - slot["width_m"]) / 2
    n, outer = 110, 4 * r
    h = outer / n

    def contact(i, j):
        x, y = (i + 0.5) * h, (j + 0.5) * h
        if math.hypot(max(x - half, 0.0), y) < r:
            return 1.0
        return 0.0 if math.hypot(x, y) > outer else None
    # a cell belongs to a contact when its centre does, so the contact edge is right on average only
    near = grid_squares(n + 1, n + 1, lambda i, j: True, contact) / 4
    # the outer circle was at 4 r; it is an equipotential of the whole field to about (half / outer)^4
    whole = near * 2 * PI + math.log(p.contact("J1.1")["ring"]["r_in"] / outer)
    r_total = p.barrel_r(b) + whole / (2 * PI) * (1 / p.sheet(0) + 1 / p.sheet(1))
    return {dv("J1.1", "U1.1"): p.devices["I1"]["i_a"] * r_total}, 1e-2


def midpoint(fn, a, b, n=20000):
    h = (b - a) / n
    return h * math.fsum(fn(a + (k + 0.5) * h) for k in range(n))


def int_annulus(case):
    p = Dc(case)
    a, b = p.contact("J1.1")["ring"]["r_out"], p.contact("U1.1")["ring"]["r_in"]
    r = midpoint(lambda x: 1 / (2 * PI * x * p.sheet()), a, b)
    return {dv("J1.1", "U1.1"): p.devices["I1"]["i_a"] * r}, 1e-5


def int_arc(case):
    p = Dc(case)
    s = p.copper("P")["arc_track"]
    g = midpoint(lambda x: p.sheet() / (PI / 2 * x), s["r_in"], s["r_out"])
    return {dv("J1.1", "U1.1"): p.devices["I1"]["i_a"] / g}, 1e-5


def int_barrel(case):
    p = Dc(case)
    b = p.barrels()[0]
    a = barrel_a(b)
    rb = p.contact("J1.1")["ring"]["r_in"]
    disc = midpoint(lambda x: 1 / (2 * PI * x * p.sheet()), a, rb, 100000)
    top, bottom = (p.layers[p.pins[q]["layer"]]["z_m"] for q in ("J1.1", "U1.1"))
    wall = midpoint(lambda x: 2 * PI * x, a - b["plating_m"], a)
    r = 2 * disc + abs(top - bottom) / (p.sigma * wall)
    return {dv("J1.1", "U1.1"): p.devices["I1"]["i_a"] * r}, 1e-5


def linear_solve(m, b):
    """Gaussian elimination with partial pivoting."""
    n = len(b)
    a = [row[:] + [v] for row, v in zip(m, b)]
    for c in range(n):
        best = max(range(c, n), key=lambda r: abs(a[r][c]))
        a[c], a[best] = a[best], a[c]
        for r in range(c + 1, n):
            q = a[r][c] / a[c][c]
            if q:
                a[r] = [x - q * y for x, y in zip(a[r], a[c])]
    x = [0.0] * n
    for r in range(n - 1, -1, -1):
        x[r] = (a[r][n] - sum(a[r][k] * x[k] for k in range(r + 1, n))) / a[r][r]
    return x


def output_ground(d):
    return d.get("output_ground", d["ground"])[0]


def reference_pins(p, pins, joined):
    """The return pin of the first source or regulator output of each circuit: the zero of its voltages."""
    circuit = {q: q for q in pins}
    for a, b in joined:
        old, new = circuit[a], circuit[b]
        circuit = {q: new if c == old else c for q, c in circuit.items()}
    refs = {}
    for d in p.devices.values():
        if d["type"] in ("voltage_source", "regulator"):
            q = d["minus"][0] if d["type"] == "voltage_source" else output_ground(d)
            refs.setdefault(circuit[q], q)
    return list(refs.values())


def nodal(case):
    """Nodal analysis of straight strips with devices: neighbouring contacts of a strip are joined by its resistance."""
    p = Dc(case)
    pins = [q for q in p.pins if not q.startswith("TP")]
    at = {q: n for n, q in enumerate(pins)}
    pieces = []
    for net in p.nets.values():
        # a pin that no device uses and that lies beside the strip is not part of it
        used = [t["pin"] for t in net["terminals"] if not t["pin"].startswith("TP")]
        order = sorted(used, key=lambda q: p.contact(q)["rect"][0])
        pieces += [(net["name"], a, b, p.strip_r(net["name"], a, b)) for a, b in zip(order, order[1:])]
    joined = [(a, b) for _, a, b, _ in pieces]
    joined += [(d["plus"][0], d["minus"][0]) for d in p.devices.values()
               if d["type"] in ("voltage_source", "series", "resistor")]
    joined += [(d["output"][0], output_ground(d)) for d in p.devices.values() if d["type"] == "regulator"]
    refs = reference_pins(p, pins, joined)
    v, i_in = [1.0] * len(pins), {}
    for _ in range(60):
        m = [[0.0] * len(pins) for _ in pins]
        b = [0.0] * len(pins)

        def conductance(x, y, g):
            for q, s in ((x, y), (y, x)):
                m[at[q]][at[q]] += g
                m[at[q]][at[s]] -= g

        def inject(x, i):
            b[at[x]] += i
        for _, x, y, r in pieces:
            conductance(x, y, 1 / r)
        for d in p.devices.values():
            if d["type"] == "current_sink":
                inject(d["plus"][0], -d["i_a"])
                inject(d["minus"][0], d["i_a"])
            elif d["type"] == "voltage_source":
                r_out = d["r_out_ohm"] or 1e-9  # an ideal source
                conductance(d["plus"][0], d["minus"][0], 1 / r_out)
                inject(d["plus"][0], d["v"] / r_out)
                inject(d["minus"][0], -d["v"] / r_out)
            elif d["type"] == "series":
                conductance(d["plus"][0], d["minus"][0], 1 / d["r_ohm"])
                inject(d["plus"][0], d["v_drop"] / d["r_ohm"])
                inject(d["minus"][0], -d["v_drop"] / d["r_ohm"])
            else:
                vi, vo, g = d["input"][0], d["output"][0], d["ground"][0]
                r_out = d["r_out_ohm"] or 1e-7  # an ideal output
                og = output_ground(d)
                conductance(vo, og, 1 / r_out)
                inject(vo, d["v_out"] / r_out)
                inject(og, -d["v_out"] / r_out)
                out = v[at[vo]] - v[at[og]]
                i_out = (d["v_out"] - out) / r_out
                v_in = v[at[vi]] - v[at[g]]
                i = out * i_out / d["efficiency"] / v_in if v_in else 0.0  # first pass: no voltages yet
                i_in[d["id"]] = i
                inject(vi, -i)
                inject(g, i)
        for ref in (at[q] for q in refs):
            m[ref] = [float(k == ref) for k in range(len(pins))]
            b[ref] = 0.0
        v = linear_solve(m, b)
    out = {dv(x, y): v[at[x]] - v[at[y]] for x in pins for y in pins}
    for net in p.nets:
        out[key({"copper_power": {"net": net}})] = sum(
            (v[at[x]] - v[at[y]]) ** 2 / r for name, x, y, r in pieces if name == net)
    out.update({key({"device_input_current": {"device": d}}): i for d, i in i_in.items()})
    fed = [(d.get("plus") or d["output"])[0] for d in p.devices.values()
           if d["type"] in ("voltage_source", "regulator")]
    for name, x, y, _ in pieces:
        # a strip between a feeding pin and one other pin: its drop is the voltage between them
        if sum(n == name for n, *_ in pieces) == 1 and (x in fed or y in fed):
            out[key({"rail_worst_drop": {"net": name}})] = abs(v[at[x]] - v[at[y]])
    for x in pins:
        out[key({"pin_current": {"pin": x}})] = sum(
            (v[at[b if x == a else a]] - v[at[x]]) / r for _, a, b, r in pieces if x in (a, b))
    out.update({key({"voltage_at": {"pin": x}}): v[at[x]] for x in pins})
    # rounding: a drop is a difference of voltages that carry about 16 digits
    small = min(d["i_a"] for d in p.devices.values() if d["type"] == "current_sink") < 0.1
    return out, 1e-3 if small else 1e-6


def planes_double_sum(case):
    p, a, b, pa, pb = planes(case)
    out = {}
    size = 700
    cx = [math.cos(m * PI * pa[0] / a) * math.cos(m * PI * pb[0] / a) * (2 if m else 1) for m in range(size)]
    cy = [math.cos(n * PI * pa[1] / b) * math.cos(n * PI * pb[1] / b) * (2 if n else 1) for n in range(size)]
    for f in frequencies(case):
        k2, total = wave_k2(p, f), 0
        for m in range(size):
            km = (m * PI / a) ** 2 - k2
            # triangular weights make the slowly converging tail harmless
            wm = cx[m] * (1 - m / size)
            total += wm * sum(cy[n] * (1 - n / size) / (km + (n * PI / b) ** 2) for n in range(size))
        z = 2j * PI * f * MU0 * p["separation_m"] / (a * b) * total
        out[key({"transfer_impedance": {"from": "A", "to": "B", "f_hz": f}})] = z
    return out, 5e-3


def via_pair_boundary(case):
    """Capacitance per length of the two cylinders from line charges on their surfaces; L C = mu0 eps0."""
    v = case["model"]["ac"]["via_pair"]
    r, s, n = v["diameter_m"] / 2, v["spacing_m"], 60
    ring = [(r * math.cos(2 * PI * (k + 0.5) / n), r * math.sin(2 * PI * (k + 0.5) / n)) for k in range(n)]
    own = r / n  # a circle of n equal line charges has the potential of a ring when the own distance is r / n

    def g(x, y, u, w):
        d = math.hypot(x - u, y - w)
        return -math.log(d if d > 1e-12 else own) / (2 * PI)
    # the second cylinder carries the mirrored, opposite charge
    m = [[g(x, y, u, w) - g(x, y, s - u, w) for u, w in ring] for x, y in ring]
    charge = sum(linear_solve(m, [0.5] * n))
    return {key("loop_inductance_h"): MU0 * v["length_m"] / charge}, 1e-3


def lossless_antiresonance(case):
    a, b = case["model"]["ac"]["parallel"]
    c = a["c_f"] * b["c_f"] / (a["c_f"] + b["c_f"])
    return {key("antiresonance_hz"): 1 / (2 * PI * math.sqrt((a["l_h"] + b["l_h"]) * c))}, 1e-2


def scan_target(case):
    """Counts up until every point of a dense frequency sweep meets the target."""
    t = case["model"]["ac"]["target"]
    lo, hi = t["band_hz"]
    z = [abs(branch_z(t["capacitor"], lo * (hi / lo) ** (k / 5000))) for k in range(5001)]
    n = 1
    while max(z) / n > t["rail_v"] * t["ripple_fraction"] / t["step_a"]:
        n += 1
    return {key("capacitor_count"): n}, 0.0


SECOND = {
    "dc-strip": nodal, "dc-strip-hot": nodal, "dc-annulus": int_annulus, "dc-arc-90": int_arc,
    "dc-corner": fd_corner, "dc-width-step": fd_step, "dc-plate-4-corners": fd_plate,
    "dc-barrel-coaxial": int_barrel, "dc-via-row": fd_via_row, "dc-sample-board": fd_sample, "dc-bus-5-loads": nodal,
    "dc-supply-loop": nodal, "dc-regulator-chain": nodal, "dc-regulator-1a": nodal, "dc-regulator-10ma": nodal,
    "dc-barrel-polygon-hole": int_barrel, "dc-slot-hole": fd_slot, "dc-via-row-polygon-holes": fd_via_row,
    "dc-limit-remote-ground": nodal, "dc-limit-two-regulators": nodal, "dc-limit-stacked-sources": nodal,
    "dc-via-through-cutout": int_barrel, "dc-isolated-regulator": nodal,
    "dc-ideal-source": nodal, "dc-unconnected-pad": nodal, "dc-small-load": nodal, "dc-small-load-1ma": nodal,
    "dc-series-element": nodal,
    "dc-limit-behind-series": nodal, "dc-limit-behind-series-met": nodal, "dc-limit-ground": nodal,
    "dc-limit-negative-rail": nodal, "dc-limit-negative-source": nodal,
    "dc-limit-ground-met": nodal,
    "ac-antiresonance": lossless_antiresonance, "ac-planes-capacitance": planes_double_sum,
    "ac-planes-transfer": planes_double_sum, "ac-via-pair": via_pair_boundary, "ac-target": scan_target,
}


# ---------------------------------------------------------------- main

def stored(e):
    return complex(e["re"], e["im"]) if "re" in e else e["value"]


def off(a, b):
    return abs(a - b) / abs(b) if b else abs(a)


def main():
    write = sys.argv[1:] == ["--write"]
    bad = 0
    for path in sorted(CASES.glob("*.json")):
        case = json.loads(path.read_text(encoding="utf-8"))
        if any("error" in e for e in case["expected"]):
            print(f"ok    {case['id']}: expected error, no value")
            continue
        exact = CLOSED[case["id"]](case)
        if write:
            for e in case["expected"]:
                v = exact[key(e["quantity"])]
                if "re" in e:
                    e["re"], e["im"] = v.real, v.imag
                else:
                    e["value"] = v
            path.write_text(json.dumps(case, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
        second, limit = SECOND[case["id"]](case) if case["id"] in SECOND else ({}, 0.0)
        worst, checked = 0.0, 0
        for e in case["expected"]:
            k = key(e["quantity"])
            if off(stored(e), exact[k]) > 1e-9:
                bad += 1
                print(f"WRONG {case['id']} {k}: stored {stored(e)}, closed form {exact[k]}")
            if k in second:
                checked += 1
                worst = max(worst, off(second[k], exact[k]))
                if off(second[k], exact[k]) > limit:
                    bad += 1
                    print(f"WRONG {case['id']} {k}: closed form {exact[k]}, second method {second[k]}")
        print(f"ok    {case['id']}: {len(case['expected'])} values, {checked} by a second method, "
              f"largest difference {worst:.1e} (limit {limit:.0e})")
    print("FAILED" if bad else "all cases agree")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
