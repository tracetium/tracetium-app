#!/usr/bin/env python3
"""Self-test of render_gate.py on synthetic PDFs written here (no document of anybody is involved).

"ours" is a true-scale page (page = sheet). The "reference" shows the same sheet the way another producer
would write it: fitted into an A4 page with slightly different x / y scales, the dashed line as a dash
array, the solid line in two touching pieces, rectangles by `re`. Expected: everything `matched`.
Then one look is broken at a time and the gate has to name it.

Run: python3 selftest.py      exit 0 = all cases as expected. Needs pdftocairo and pypdf (Pillow for the picture case).
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
SHEET = (6000.0, 4000.0)  # mils


def write_pdf(path, page_w, page_h, content):
    body = content.encode("latin-1")
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        (
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_w:.4f} {page_h:.4f}] /Contents 4 0 R "
            "/Resources << /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >> >>"
        ).encode(),
        b"<< /Length " + str(len(body)).encode() + b" >>\nstream\n" + body + b"\nendstream",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        b"<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 "
        b"/Length 4 >>\nstream\n\x40\x80\x80\x40\nendstream",
    ]
    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for i, o in enumerate(objs, 1):
        offsets.append(len(out))
        out += f"{i} 0 obj\n".encode() + o + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objs) + 1}\n".encode() + b"0000000000 65535 f \n"
    for off in offsets:
        out += f"{off:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    with open(path, "wb") as f:
        f.write(out)


def circle(cx, cy, r):
    k = 0.5522847498 * r
    return (
        f"{cx + r} {cy} m {cx + r} {cy + k} {cx + k} {cy + r} {cx} {cy + r} c "
        f"{cx - k} {cy + r} {cx - r} {cy + k} {cx - r} {cy} c {cx - r} {cy - k} {cx - k} {cy - r} {cx} {cy - r} c "
        f"{cx + k} {cy - r} {cx + r} {cy - k} {cx + r} {cy} c S\n"
    )


def scene(producer, broken=None):
    """Content stream in sheet mils (y up); `producer` = 'ours' | 'other'; `broken` = the look to break."""
    w, h = SHEET
    c = ["1 J 1 j\n"]
    other = producer == "other"
    # sheet background + border (the frame)
    c.append("1 0.988 0.973 rg\n" + (f"0 0 {w} {h} re f\n" if other else f"0 0 m {w} 0 l {w} {h} l 0 {h} l h f\n"))
    c.append(f"0 0 0 RG 10 w 0 0 m {w} 0 l {w} {h} l 0 {h} l h S\n")
    # solid line (other: two touching pieces)
    y = 3500 + (5 if broken == "position" else 0)
    if other:
        c.append(f"0 0 1 RG 10 w 500 {y} m 1400 {y} l S 1400 {y} m 2500 {y} l S\n")
    else:
        c.append(f"0 0 1 RG 10 w 500 {y} m 2500 {y} l S\n")
    # dashed line: 8 dashes of 30 on / 20 gap (ours: single segments; other: a dash array)
    if broken == "dash":
        c.append("0 0 1 RG 10 w 500 3200 m 880 3200 l S\n")
    elif other:
        c.append("0 0 1 RG 10 w [30 20] 0 d 500 3200 m 880 3200 l S [] 0 d\n")
    else:
        c.append("0 0 1 RG 10 w " + " ".join(f"{500 + 50 * k} 3200 m {530 + 50 * k} 3200 l S" for k in range(8)) + "\n")
    # dotted line: 12 round dots 20 apart
    c.append("0 0 1 RG 10 w " + " ".join(f"{500 + 20 * k} 2900 m {500 + 20 * k} 2900 l S" for k in range(12)) + "\n")
    # diagonal dashed line (dash-dot), single segments on both sides
    import math

    ux, uy = math.cos(math.radians(30)), math.sin(math.radians(30))
    parts, pos = [], 0.0
    for k in range(6):
        for on, gap in ((36.0, 18.0), (0.7, 18.0)):
            parts.append(
                f"{3000 + ux * pos:.3f} {2000 + uy * pos:.3f} m {3000 + ux * (pos + on):.3f} {2000 + uy * (pos + on):.3f} l S"
            )
            pos += on + gap
    c.append("0.5 0 0 RG 6 w " + " ".join(parts) + "\n")
    # wide line
    c.append(f"0 0 0 RG {30 if broken != 'width' else 20} w 500 2600 m 2500 2600 l S\n")
    # fills
    col = "1 1 0.69" if broken != "colour" else "1 0.9 0.69"
    c.append(f"{col} rg " + ("3000 3000 800 500 re f\n" if other else "3000 3000 m 3800 3000 l 3800 3500 l 3000 3500 l h f\n"))
    c.append("0.502 0 0 rg 4200 3000 m 4600 3000 l 4400 3400 l h f\n")
    # circle
    if broken != "missing":
        c.append("0 0 1 RG 10 w " + circle(1500, 1500, 300))
    # texts
    size = 100 if broken != "height" else 105
    if other:  # glyph by glyph / in chunks, each with its own text matrix (Helvetica advances in em)
        x = 500.0
        c.append("0 0 0.502 rg ")
        for chunk, adv in (("N", 0.722), ("ET", 0.667 + 0.611), ("_", 0.556), ("A", 0.667)):
            c.append(f"BT /F1 {size} Tf 1 0 0 1 {x:.3f} 800 Tm ({chunk}) Tj ET ")
            x += adv * size
        c.append("\n")
    else:
        c.append(f"0 0 0.502 rg BT /F1 {size} Tf 1 0 0 1 500 800 Tm (NET_A) Tj ET\n")
    c.append("0.502 0 0 rg BT /F1 100 Tf 0 1 -1 0 2500 800 Tm (VCC) Tj ET\n")
    # a placed picture
    c.append(f"q 400 0 0 300 {4600 + (40 if broken == 'image' else 0)} 1500 cm /Im1 Do Q\n")
    if broken == "block":
        c.append("0 0 0 rg 4500 500 1000 1000 re f\n")
    return "".join(c)


def make(path, producer, broken=None):
    body = scene(producer, broken)
    w, h = SHEET
    if producer == "ours":
        k = 0.072
        f = 0.9985  # the sheet a little smaller than its page, as a fitted view may leave it
        write_pdf(path, w * k, h * k, f"{k * f} 0 0 {k * f} {w * k * (1 - f) / 2:.4f} 0 cm\n{body}")
    else:  # fitted into A4 landscape, x / y scales a little different, an offset
        sx, sy = 0.13000, 0.13004
        write_pdf(path, 842.0, 595.0, f"q {sx} 0 0 {sy} 31 37.5 cm\n{body}Q\n")


CASES = [
    # name, broken look, expected {class: {state: n}}, expected attribute
    ("equal", None, {}, None),
    ("dash drawn solid", "dash", {"lines": {"differ": 1}}, ("lines", "dash")),
    ("width", "width", {"lines": {"differ": 1}}, ("lines", "width")),
    ("moved 5 mil", "position", {"lines": {"differ": 1}}, ("lines", "position")),
    ("fill colour", "colour", {"fills": {"differ": 1}}, ("fills", "colour")),
    ("text height 5 %", "height", {"texts": {"differ": 1}}, ("texts", "height")),
    ("picture moved 40 mil", "image", {"images": {"only_ours": 1, "only_reference": 1}}, None),
    ("object missing", "missing", {"curves": {"only_ours": 1}}, None),
    ("extra block", "block", {"fills": {"only_reference": 1}}, None),
]


def main():
    for prog in ("pdftocairo",):
        if not shutil.which(prog):
            print(f"SKIP: {prog} is not installed")
            return 0
    try:
        import pypdf  # noqa: F401
    except ImportError:
        print("SKIP: pypdf is not installed")
        return 0
    failed = 0
    with tempfile.TemporaryDirectory() as tmp:
        ours = os.path.join(tmp, "ours.pdf")
        make(ours, "ours")
        for name, broken, expect, attr in CASES:
            ref = os.path.join(tmp, "ref.pdf")
            js = os.path.join(tmp, "r.json")
            make(ref, "other", broken)
            p = subprocess.run(
                [sys.executable, os.path.join(HERE, "render_gate.py"), "compare", ours, ref, "--json", js, "--label", name],
                capture_output=True,
                text=True,
            )
            if p.returncode not in (0, 1):
                print(f"FAIL {name}: exit {p.returncode}\n{p.stderr}")
                failed += 1
                continue
            r = json.load(open(js))
            problems = []
            for cls, c in r["classes"].items():
                for state in ("differ", "only_ours", "only_reference"):
                    want = expect.get(cls, {}).get(state, 0)
                    if c[state] != want:
                        problems.append(f"{cls}.{state} = {c[state]}, expected {want}")
                if c["matched"] + c["differ"] + c["only_ours"] != c["ours"]:
                    problems.append(f"{cls}: counts do not add up")
            if attr and r["classes"][attr[0]]["by_attribute"] != {attr[1]: 1}:
                problems.append(f"attribute = {r['classes'][attr[0]]['by_attribute']}, expected {attr[1]}")
            if (p.returncode == 0) != (not expect):
                problems.append(f"exit code {p.returncode}")
            want_classes = {"lines": 9, "curves": 1, "fills": 3, "images": 1, "texts": 2}
            for cls, n in want_classes.items():
                if r["classes"][cls]["ours"] != n:
                    problems.append(f"{cls}: ours has {r['classes'][cls]['ours']} primitives, expected {n}")
            pic = r["picture"]
            if "skipped" not in pic:
                if broken is None and pic["tiles_changed"] != 0:
                    problems.append(f"picture: {pic['tiles_changed']} tiles changed on equal input")
                if broken == "block" and pic["tiles_changed"] < 1:
                    problems.append("picture: the extra block changed no tile")
            if problems:
                failed += 1
                print(f"FAIL {name}: " + "; ".join(problems))
                print(p.stdout)
            else:
                note = "" if "skipped" not in pic else f" (picture skipped: {pic['skipped']})"
                print(f"ok   {name}{note}")
    print(f"render gate self-test: {len(CASES) - failed} of {len(CASES)} cases as expected")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
