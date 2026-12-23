"""Black-box checks of tr-out barcodes (used by tests/barcode.rs only).

  modules <file>   each line `<kind>\t<text as hex>\t<bits>` (tr-out's module bits) – compared with python-barcode
                   (MIT): Code 39 bit-exact against Code39(text, add_checksum=False); Code 128 decoded with
                   python-barcode's own symbol table (start, subset switches, mod-103 check, stop) → text must equal.
  gerber <file.gbr> <module_nm> <kind>...  regions of an unrotated silk layer read by gerbonara (Apache-2.0),
                   grouped into barcodes by y band (one barcode per band, bottom up), bars → module bits → decoded
                   the same way; prints one decoded text per line. <module_nm> may be fractional; kind `-` skips a band.
  gerber_inv <file.gbr> <module_nm> <mid_y_nm> <x0_nm> <x1_nm> <kind>  one inverted barcode (tr-model 0.9.0
                   BarcodeParams::inverted): bars = complement of the dark tiles on the line y = mid_y inside [x0, x1].
"""
import sys

from barcode import Code39
from barcode.charsets import code128 as c128


def decode128(bits):
    assert bits.endswith(c128.STOP + "11"), "stop pattern"
    body = bits[: -len(c128.STOP) - 2]
    assert len(body) % 11 == 0, len(body)
    vals = [c128.CODES.index(body[i : i + 11]) for i in range(0, len(body), 11)]
    start, *rest, check = vals
    s = start + sum((k + 1) * v for k, v in enumerate(rest))
    assert s % 103 == check, ("check", s % 103, check)
    inv = {"A": {v: c for c, v in c128.A.items()}, "B": {v: c for c, v in c128.B.items()}}
    mode = {103: "A", 104: "B", 105: "C"}[start]
    out = ""
    shift = False
    for v in rest:
        if mode == "C":
            if v == 100:
                mode = "B"
            elif v == 101:
                mode = "A"
            else:
                out += "%02d" % v
            continue
        if shift:  # one character from the other letter subset
            out += inv["B" if mode == "A" else "A"][v]
            shift = False
        elif v == 99:
            mode = "C"
        elif v == 98:
            shift = True
        elif mode == "B" and v == 101:
            mode = "A"
        elif mode == "A" and v == 100:
            mode = "B"
        else:
            out += inv[mode][v]
    return out


def decode39(bits):
    ref = {}
    for ch in "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%":
        b = Code39(ch, add_checksum=False).build()[0]
        ref[b[16:-16]] = ch  # strip start + gap and gap + stop
    full = bits
    star = Code39("A", add_checksum=False).build()[0][:16]
    assert full.startswith(star[:-1]) and full.endswith(star[:-1]), "start / stop"
    inner = full[len(star) : -len(star)]
    out = ""
    while inner:
        # one character = 9 elements, then a 1-module gap
        k, seen = 0, 0
        while seen < 9:
            c = inner[k]
            while k < len(inner) and inner[k] == c:
                k += 1
            seen += 1
        out += ref[inner[:k]]
        inner = inner[k + 1 :]
    return out


def decode(kind, bits):
    return decode39(bits) if kind == "Code39" else decode128(bits)


def modules(path):
    bad = 0
    n = 0
    for line in open(path, encoding="utf-8"):
        kind, hexed, bits = line.rstrip("\n").split("\t")
        text = bytes.fromhex(hexed).decode("ascii")
        n += 1
        if kind == "Code39":
            want = Code39(text, add_checksum=False).build()[0]
            if want != bits:
                print("MISMATCH39", repr(text), want, bits)
                bad += 1
        else:
            got = decode128(bits)
            if got != text:
                print("MISMATCH128", repr(text), repr(got))
                bad += 1
    print("checked", n, "bad", bad)


def gerber(path, module, kinds):
    from gerbonara import GerberFile
    from gerbonara.graphic_objects import Region

    g = GerberFile.open(path)
    regs = [o for o in g.objects if isinstance(o, Region)]
    bands = {}
    for r in regs:
        xs = [p[0] for p in r.outline]
        ys = [p[1] for p in r.outline]
        key = round(min(ys), 3)
        bands.setdefault(key, []).append((min(xs), max(xs)))
    mod_mm = module / 1e6
    for (_, bars), kind in zip(sorted(bands.items()), kinds):
        if kind == "-":  # band skipped (another module width)
            continue
        bars.sort()
        bits = ""
        for i, (a, b) in enumerate(bars):
            if i:
                gap = (a - bars[i - 1][1]) / mod_mm
                assert abs(gap - round(gap)) < 1e-3, gap
                bits += "0" * round(gap)
            wid = (b - a) / mod_mm
            assert abs(wid - round(wid)) < 1e-3, wid
            bits += "1" * round(wid)
        print(decode(kind, bits))


def gerber_inv(path, module, mid_y, x0, x1, kind):
    """One inverted barcode: dark tiles = box minus bars. The tiles crossing the line y = mid_y are merged; their
    complement inside [x0, x1] (the bar area, margins excluded) are the bars."""
    from gerbonara import GerberFile
    from gerbonara.graphic_objects import Region

    g = GerberFile.open(path)
    y = mid_y / 1e6
    iv = []
    for r in g.objects:
        if not isinstance(r, Region):
            continue
        xs = [p[0] for p in r.outline]
        ys = [p[1] for p in r.outline]
        if min(ys) < y < max(ys):
            iv.append((min(xs), max(xs)))
    iv.sort()
    merged = []
    for a, b in iv:
        if merged and a <= merged[-1][1] + 1e-7:
            merged[-1][1] = max(merged[-1][1], b)
        else:
            merged.append([a, b])
    lo, hi = x0 / 1e6, x1 / 1e6
    bars, cur = [], lo
    for a, b in merged:
        if a > cur + 1e-7 and a <= hi + 1e-7:
            bars.append((cur, min(a, hi)))
        cur = max(cur, b)
    if cur < hi - 1e-7:
        bars.append((cur, hi))
    mod_mm = module / 1e6
    bits = ""
    for i, (a, b) in enumerate(bars):
        if i:
            gap = (a - bars[i - 1][1]) / mod_mm
            assert abs(gap - round(gap)) < 1e-3, gap
            bits += "0" * round(gap)
        wid = (b - a) / mod_mm
        assert abs(wid - round(wid)) < 1e-3, wid
        bits += "1" * round(wid)
    print(decode(kind, bits))


if __name__ == "__main__":
    if sys.argv[1] == "modules":
        modules(sys.argv[2])
    elif sys.argv[1] == "gerber_inv":
        a = sys.argv
        gerber_inv(a[2], float(a[3]), float(a[4]), float(a[5]), float(a[6]), a[7])
    else:
        gerber(sys.argv[2], float(sys.argv[3]), sys.argv[4:])
