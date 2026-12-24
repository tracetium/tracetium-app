#!/usr/bin/env python3
"""Self-test of nightly.py on synthetic inventory outputs written here (no document of anybody is involved).

Run: python3 nightly_selftest.py      exit 0 = every case as expected.
"""
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
TOOL = os.path.join(HERE, "nightly.py")

SHEET = """running 1 test
files: schematic sheets 3, libraries 1, unreadable {unreadable}; library paints 4; undecoded-record notes 0
## sheets (*.SchDoc)
documents 3 | with a placeholder 1 | objects 120
| record | drawn | placeholder | container | hidden | silent |
|---|---|---|---|---|---|
| 1 | 0 | 0 | 10 | 0 | 0 |
| 2 | {drawn2} | 0 | 0 | 5 | 0 |
| 209 | 0 | {ph209} | 0 | 0 | 0 |
| total | 40 | 1 | 10 | 5 | 0 |
## library components (*.SchLib / *.IntLib, every part and display mode)
documents 4 | with a placeholder 0 | objects 20
| record | drawn | placeholder | container | hidden | silent |
|---|---|---|---|---|---|
| 2 | 12 | 0 | 0 | 0 | {libsilent} |
| total | 12 | 0 | 0 | 0 | 0 |
test corpus_inventory_has_no_silent_object ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
"""

BOARD = """running 1 test
boards 2 unreadable 0 objects 70 boards-with-silent 1
kind | layer | drawn | placeholder | container | hidden | silent
track | Copper(0) | {track} | 0 | 0 | 0 | 0
polygon pour | Overlay(Bottom) | 0 | 1 | 0 | 0 | 0
3D body | Mechanical(3) | 0 | 0 | 0 | 0 | {body}
component | - | 0 | 0 | 7 | 0 | 0
-- by kind
track | * | 50 | 0 | 0 | 0 | 0
TOTAL | * | 50 | 1 | 7 | 0 | 8
-- reader skipped records (message x count)
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
"""

BASE = dict(unreadable=0, drawn2=40, ph209=1, libsilent=0, track=50, body=8)


def write(d, name, text):
    p = os.path.join(d, name)
    with open(p, "w", encoding="utf-8") as f:
        f.write(text)
    return p


def run(*args):
    r = subprocess.run([sys.executable, TOOL, *args], capture_output=True, text=True)
    return r.returncode, r.stdout + r.stderr


def main():
    failures = []
    with tempfile.TemporaryDirectory() as d:
        s0 = write(d, "s0.txt", SHEET.format(**BASE))
        b0 = write(d, "b0.txt", BOARD.format(**BASE))
        base = os.path.join(d, "BASELINE.json")
        rc, out = run("baseline", "--sheet", s0, "--board", b0, "--out", base,
                      "--known-silent", "board/3D body/*=2D look not measured yet")
        if rc != 0:
            failures.append(f"baseline: rc {rc}: {out}")
        stored = json.load(open(base, encoding="utf-8"))
        if stored["rows"].get("board/3D body/Mechanical(3)") != [0, 0, 0, 0, 8] or \
                stored["rows"].get("sheet/sheet/record 209") != [0, 1, 0, 0, 0] or \
                stored["rows"].get("sheet/library/record 2") != [12, 0, 0, 0, 0] or \
                any("total" in k.lower() or "/*" in k for k in stored["rows"]):
            failures.append(f"baseline rows parsed wrong: {sorted(stored['rows'])}")

        cases = [
            # name, changes, inject, expected rc, text that must be in the report
            ("same counts", {}, None, 0, "Red rows\n\nnone"),
            ("injected silent kind", {}, "board/track/Copper(0)", 1, "board/track/Copper(0): silent 1 (not a known"),
            ("injected silent new kind", {}, "sheet/sheet/record 97", 1, "sheet/sheet/record 97: silent 1"),
            ("known silent grows", {"body": 9}, None, 1, "silent 8 -> 9 (known"),
            ("known silent shrinks", {"body": 7}, None, 0, "Better than the baseline"),
            ("library silent", {"libsilent": 1}, None, 1, "sheet/library/record 2: silent 1"),
            ("fewer drawn", {"drawn2": 39}, None, 1, "sheet/sheet/record 2: drawn 40 -> 39"),
            ("more placeholders", {"ph209": 2}, None, 1, "record 209: placeholder 1 -> 2"),
            ("unreadable sheet file", {"unreadable": 1}, None, 1, "sheet files unreadable 0 -> 1"),
            ("more drawn is better", {"track": 51}, None, 0, "board/track/Copper(0): drawn 50 -> 51"),
        ]
        for i, (name, change, inject, want_rc, want_text) in enumerate(cases):
            v = dict(BASE, **change)
            s = write(d, f"s{i}.txt", SHEET.format(**v))
            b = write(d, f"b{i}.txt", BOARD.format(**v))
            rep = os.path.join(d, f"r{i}.md")
            status = write(d, f"STATUS{i}.md", "lock: free\nrender_gate: OLD\nother: x\n")
            args = ["report", "--sheet", s, "--board", b, "--baseline", base, "--out", rep, "--status", status,
                    "--date", "2026-01-01T00:00Z"]
            if inject:
                args += ["--inject-silent", inject]
            rc, out = run(*args)
            text = open(rep, encoding="utf-8").read() if os.path.exists(rep) else ""
            st = open(status, encoding="utf-8").read().splitlines()
            verdict = "RED" if want_rc else "GREEN"
            ok = rc == want_rc and want_text in text and len(st) == 3 and st[0] == "lock: free" \
                and st[1].startswith(f"render_gate: {verdict} 2026-01-01T00:00Z") and st[2] == "other: x"
            print(f"{'ok  ' if ok else 'FAIL'} {name}: rc {rc}")
            if not ok:
                failures.append(f"{name}: rc {rc} (want {want_rc}); status {st}; output {out.strip()[:300]}")

        # the board row that the baseline holds as known shows up in its own section, the status line gets appended
        fresh = os.path.join(d, "fresh_STATUS.md")
        rc, out = run("report", "--sheet", s0, "--board", b0, "--baseline", base, "--out", os.path.join(d, "k.md"),
                      "--status", fresh)
        k = open(os.path.join(d, "k.md"), encoding="utf-8").read()
        okk = rc == 0 and "board/3D body/Mechanical(3): silent 8 – known: 2D look not measured yet" in k \
            and open(fresh, encoding="utf-8").read().startswith("render_gate: GREEN")
        print(f"{'ok  ' if okk else 'FAIL'} known silent listed + status appended: rc {rc}")
        if not okk:
            failures.append("known silent section / appended status line")

        # a row that is gone: red for whatever objects it had, green only when it had none
        def gone(name, row, want_rc, want_text, known=""):
            stored_rows = json.load(open(base, encoding="utf-8"))
            stored_rows["rows"][name] = row
            if known:
                stored_rows["known_silent"][name] = known
            b1 = write(d, "gone.json", json.dumps(stored_rows))
            rep = os.path.join(d, "gone.md")
            rc, _ = run("report", "--sheet", s0, "--board", b0, "--baseline", b1, "--out", rep)
            ok = rc == want_rc and want_text in open(rep, encoding="utf-8").read()
            print(f"{'ok  ' if ok else 'FAIL'} row gone {row}: rc {rc}")
            if not ok:
                failures.append(f"row gone {row}: rc {rc} (want {want_rc})")

        gone("board/arc/Copper(0)", [3, 0, 0, 0, 0], 1, "board/arc/Copper(0): row gone (before: drawn 3)")
        gone("board/arc/Copper(0)", [0, 2, 0, 0, 0], 1, "board/arc/Copper(0): row gone (before: placeholder 2)")
        gone("board/arc/Copper(0)", [0, 0, 0, 0, 4], 1, "row gone (before: silent 4)", known="not measured yet")
        gone("board/arc/Copper(0)", [0, 0, 5, 1, 0], 1, "row gone (before: container 5, hidden 1)")
        gone("board/arc/Copper(0)", [0, 0, 0, 0, 0], 0, "Red rows\n\nnone")

        # an inventory program that died in the middle: every place its output can stop at, once it has a row
        sheet, board = SHEET.format(**BASE), BOARD.format(**BASE)
        cuts = [("sheet", sheet, i) for i in range(7, len(sheet.splitlines()))]
        cuts += [("board", board, i) for i in range(4, len(board.splitlines()))]
        for side, full, n in cuts:
            part = write(d, "cut.txt", "\n".join(full.splitlines()[:n]) + "\n")
            pair = ["--sheet", part if side == "sheet" else s0, "--board", part if side == "board" else b0]
            rep = os.path.join(d, "cut.md")
            rc, _ = run("report", *pair, "--baseline", base, "--out", rep)
            rcb, _ = run("baseline", *pair, "--out", os.path.join(d, "cut.json"))
            text = open(rep, encoding="utf-8").read()
            ok = (rc, rcb) == (1, 2) and f"{side} inventory: output incomplete" in text and "row gone" not in text
            if not ok or n == len(full.splitlines()) - 1:
                print(f"{'ok  ' if ok else 'FAIL'} {side} output cut after line {n}: rc {rc}, as baseline rc {rcb}")
            if not ok:
                failures.append(f"{side} output cut after line {n}: rc {rc} (want 1), baseline rc {rcb} (want 2)")
        # a panic while the board is counted: the test run ends with its result line, the table without its total
        part = write(d, "panic.txt", "\n".join(board.splitlines()[:4] + board.splitlines()[-1:]) + "\n")
        rep = os.path.join(d, "panic.md")
        rc, _ = run("report", "--sheet", s0, "--board", part, "--baseline", base, "--out", rep)
        ok = rc == 1 and "output incomplete (0 of 1 total rows)" in open(rep, encoding="utf-8").read()
        print(f"{'ok  ' if ok else 'FAIL'} panic while counting: rc {rc}")
        if not ok:
            failures.append(f"panic while counting: rc {rc} (want 1)")

        # inputs that are not inventory outputs
        junk = write(d, "junk.txt", "error: could not open\n")
        for name, args in (
            ("missing file", ["--sheet", os.path.join(d, "nope.txt"), "--board", b0]),
            ("no sheet rows", ["--sheet", junk, "--board", b0]),
            ("no board rows", ["--sheet", s0, "--board", junk]),
        ):
            rc, out = run("report", *args, "--baseline", base, "--out", os.path.join(d, "x.md"))
            ok = rc == 2
            print(f"{'ok  ' if ok else 'FAIL'} {name}: rc {rc}")
            if not ok:
                failures.append(f"{name}: rc {rc} (want 2): {out.strip()[:200]}")
        rc, out = run("baseline", "--sheet", s0, "--board", b0, "--out", os.path.join(d, "y.json"),
                      "--known-silent", "board/*")
        if rc != 2:
            failures.append(f"known-silent without a reason accepted: rc {rc}")
        print(f"{'ok  ' if rc == 2 else 'FAIL'} known silent without a reason refused: rc {rc}")

    if failures:
        print("\n".join(["", "FAILURES:"] + failures))
        return 1
    print("nightly self-test: all cases as expected")
    return 0


if __name__ == "__main__":
    sys.exit(main())
