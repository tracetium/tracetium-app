#!/usr/bin/env python3
"""Local nightly of the render gate: inventory counts of a corpus vs a stored baseline (counts only).

Input = the stdout of two local inventory runs over a corpus that never leaves its machine:
  * the sheet inventory  (sections "## <title>", rows "| <record> | drawn | placeholder | container | hidden | silent |")
  * the board inventory  (rows "<kind> | <layer> | drawn | placeholder | container | hidden | silent", up to "-- by kind")
Neither output carries file names; this tool reads and writes counts only.

Verdict RED when, against the baseline:
  * a row has a silent object that the baseline does not list as known (pattern + reason), or a known silent row grows;
  * a row has more placeholders or fewer drawn objects than before, or a row with any object disappeared;
  * more unreadable files than before; an inventory output has no end (its program died or stopped in the middle);
    or an input cannot be read (exit 2).
Everything else is GREEN; rows that got better are listed so that a runner can store a new baseline on purpose.

  nightly.py report   --sheet S.txt --board B.txt --baseline BASELINE.json --out report.md
                      [--json counts.json] [--status STATUS.md] [--date ISO] [--inject-silent KEY]
  nightly.py baseline --sheet S.txt --board B.txt --out BASELINE.json [--known-silent 'PATTERN=reason' ...]
                      [--from OLD_BASELINE.json]   (keeps the known-silent list of the old baseline)
Exit codes: 0 GREEN, 1 RED, 2 an input is missing or has no rows.
"""
import argparse
import datetime
import fnmatch
import json
import re
import sys

COLS = ("drawn", "placeholder", "container", "hidden", "silent")
SECTION_SHORT = (("sheets", "sheet"), ("library", "library"))


class InputError(Exception):
    pass


def missing_end(text, totals_wanted):
    """What a complete inventory output has and `text` does not (None = complete).

    A failed test prints its counts first and is complete. A killed or aborted program never prints the result line of
    the test run; a test that panics while it counts prints that line, but not the total of every table.
    """
    lines = text.splitlines()
    totals_found = sum(1 for ln in lines if ln.strip().strip("|").split("|")[0].strip().lower() == "total")
    if totals_found < totals_wanted:
        return f"{totals_found} of {totals_wanted} total rows"
    if not any(ln.startswith("test result: ") for ln in lines):
        return "no test result line"
    return None


def _ints(cells):
    return [int(c) for c in cells]


def parse_sheet(text):
    """Sheet inventory stdout -> ({key: [5 counts]}, {"unreadable": n})."""
    rows, meta, section = {}, {}, None
    for line in text.splitlines():
        m = re.search(r"unreadable (\d+)", line)
        if m and line.startswith("files:"):
            meta["unreadable"] = int(m.group(1))
        if line.startswith("## "):
            title = line[3:].strip().lower()
            section = next((short for word, short in SECTION_SHORT if title.startswith(word)), title.split()[0])
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if section and line.startswith("|") and len(cells) == 6 and cells[0].isdigit():
            rows[f"sheet/{section}/record {cells[0]}"] = _ints(cells[1:])
    if not rows:
        raise InputError("sheet inventory: no rows (not the stdout of the sheet inventory?)")
    meta.setdefault("unreadable", 0)
    return rows, meta


def parse_board(text):
    """Board inventory stdout -> ({key: [5 counts]}, {"unreadable": n})."""
    rows, meta = {}, {}
    for line in text.splitlines():
        m = re.match(r"boards (\d+) unreadable (\d+)", line)
        if m:
            meta["unreadable"] = int(m.group(2))
            continue
        if line.startswith("-- by kind"):
            break
        cells = [c.strip() for c in line.split("|")]
        if len(cells) == 7 and cells[0] != "kind" and all(c.isdigit() for c in cells[2:]):
            rows[f"board/{cells[0]}/{cells[1]}"] = _ints(cells[2:])
    if not rows:
        raise InputError("board inventory: no rows (not the stdout of the board inventory?)")
    meta.setdefault("unreadable", 0)
    return rows, meta


def read(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError as e:
        raise InputError(f"cannot read {path}: {e.strerror}") from e


def collect(sheet_path, board_path):
    srows, smeta = parse_sheet(read(sheet_path))
    brows, bmeta = parse_board(read(board_path))
    rows = dict(srows)
    rows.update(brows)
    return {"rows": rows, "unreadable": {"sheet": smeta["unreadable"], "board": bmeta["unreadable"]}}


def incomplete(sheet_path, board_path):
    """-> {"sheet" / "board": what its output misses} (empty = both programs ran to their end)."""
    ends = {"sheet": missing_end(read(sheet_path), len(SECTION_SHORT)), "board": missing_end(read(board_path), 1)}
    return {side: why for side, why in ends.items() if why}


def known_reason(key, known):
    for pattern, reason in known.items():
        if fnmatch.fnmatchcase(key, pattern):
            return reason
    return None


def compare(cur, base, cut=None):
    """-> (reds, betters, knowns): lists of text lines (counts only); `cut` = the result of `incomplete`."""
    cut = cut or {}
    reds, betters, knowns = [], [], []
    for side, why in cut.items():
        reds.append(f"{side} inventory: output incomplete ({why}), its rows are not proven")
    known = base.get("known_silent", {})
    brows = base.get("rows", {})
    for key in sorted(set(cur["rows"]) | set(brows)):
        now = cur["rows"].get(key)
        old = brows.get(key)
        if now is None:
            # (an output that stops early lost its rows for one reason: that is one red line above)
            if sum(old) > 0 and key.split("/")[0] not in cut:
                had = ", ".join(f"{name} {n}" for name, n in zip(COLS, old) if n > 0)
                reds.append(f"{key}: row gone (before: {had})")
            continue
        d, p, _c, _h, s = now
        od, op, _oc, _oh, os_ = old if old is not None else (0, 0, 0, 0, 0)
        reason = known_reason(key, known)
        if s > 0:
            if reason is None:
                reds.append(f"{key}: silent {s} (not a known silent row)")
            elif s > os_:
                reds.append(f"{key}: silent {os_} -> {s} (known: {reason}, but more than the baseline)")
            else:
                knowns.append(f"{key}: silent {s} – known: {reason}")
        if p > op:
            reds.append(f"{key}: placeholder {op} -> {p}")
        if d < od:
            reds.append(f"{key}: drawn {od} -> {d}")
        if old is not None and (s < os_ or p < op or d > od):
            betters.append(f"{key}: drawn {od} -> {d}, placeholder {op} -> {p}, silent {os_} -> {s}")
    for side in ("sheet", "board"):
        n, o = cur["unreadable"][side], base.get("unreadable", {}).get(side, 0)
        if n > o:
            reds.append(f"{side} files unreadable {o} -> {n}")
    return reds, betters, knowns


def totals(rows, prefix):
    t = [0] * 5
    for key, c in rows.items():
        if key.startswith(prefix):
            t = [a + b for a, b in zip(t, c)]
    return dict(zip(COLS, t))


def status_line(verdict, date, cur, known, n_reds, report_name):
    s, b = totals(cur["rows"], "sheet/"), totals(cur["rows"], "board/")
    k = sum(c[4] for key, c in cur["rows"].items() if known_reason(key, known) is not None)
    lib = totals(cur["rows"], "sheet/library/")
    return (
        f"render_gate: {verdict} {date} sheets silent {s['silent'] - lib['silent']} placeholder "
        f"{s['placeholder'] - lib['placeholder']}, library silent {lib['silent']}, boards silent {b['silent']} "
        f"placeholder {b['placeholder']}; known silent {k}; red rows {n_reds} – {report_name}"
    )


def write_status(path, line):
    try:
        with open(path, encoding="utf-8") as f:
            lines = f.read().splitlines()
    except FileNotFoundError:
        lines = []
    out = [line if ln.startswith("render_gate:") else ln for ln in lines]
    if line not in out:
        out.append(line)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(out) + "\n")


def table(rows, prefix):
    out = ["| row | drawn | placeholder | container | hidden | silent |", "|---|---|---|---|---|---|"]
    for key in sorted(k for k in rows if k.startswith(prefix)):
        out.append("| " + key[len(prefix):] + " | " + " | ".join(str(v) for v in rows[key]) + " |")
    t = totals(rows, prefix)
    out.append("| **total** | " + " | ".join(str(t[c]) for c in COLS) + " |")
    return out


def cmd_report(a):
    cur = collect(a.sheet, a.board)
    if a.inject_silent:
        row = cur["rows"].setdefault(a.inject_silent, [0, 0, 0, 0, 0])
        row[4] += 1
    try:
        base = json.loads(read(a.baseline))
    except json.JSONDecodeError as e:
        raise InputError(f"baseline {a.baseline}: {e}") from e
    reds, betters, knowns = compare(cur, base, incomplete(a.sheet, a.board))
    verdict = "RED" if reds else "GREEN"
    date = a.date or datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%MZ")
    report_name = a.out.replace("\\", "/").split("/")[-1]
    line = status_line(verdict, date, cur, base.get("known_silent", {}), len(reds), report_name)
    md = [f"# render gate nightly {date}: {verdict}", "", "Counts only (no file names). " + line, ""]
    if a.inject_silent:
        md += [f"DRY RUN: one silent object injected into `{a.inject_silent}`.", ""]
    md += ["## Red rows", ""] + ([f"- {r}" for r in reds] or ["none"]) + [""]
    md += ["## Known silent rows (baseline list with reason)", ""] + ([f"- {k}" for k in knowns] or ["none"]) + [""]
    md += ["## Better than the baseline (store a new baseline on purpose)", ""]
    md += ([f"- {b}" for b in betters] or ["none"]) + [""]
    md += [f"Unreadable files: sheets {cur['unreadable']['sheet']}, boards {cur['unreadable']['board']}", ""]
    for title, prefix in (("Sheets", "sheet/sheet/"), ("Library components", "sheet/library/"), ("Boards", "board/")):
        md += [f"## {title}", ""] + table(cur["rows"], prefix) + [""]
    with open(a.out, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(md))
    if a.json:
        with open(a.json, "w", encoding="utf-8", newline="\n") as f:
            json.dump(cur, f, indent=1, sort_keys=True)
    if a.status:
        write_status(a.status, line)
    print(line)
    return 1 if reds else 0


def cmd_baseline(a):
    cur = collect(a.sheet, a.board)
    for side, why in incomplete(a.sheet, a.board).items():
        raise InputError(f"{side} inventory: output incomplete ({why}), not stored as a baseline")
    known = {}
    if a.from_baseline:
        known.update(json.loads(read(a.from_baseline)).get("known_silent", {}))
    for item in a.known_silent or []:
        pattern, sep, reason = item.partition("=")
        if not sep or not reason.strip():
            raise InputError(f"--known-silent needs PATTERN=reason, got {item!r}")
        known[pattern.strip()] = reason.strip()
    cur["known_silent"] = known
    with open(a.out, "w", encoding="utf-8", newline="\n") as f:
        json.dump(cur, f, indent=1, sort_keys=True)
    print(f"baseline: {len(cur['rows'])} rows, {len(known)} known silent patterns -> {a.out}")
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("report")
    b = sub.add_parser("baseline")
    for p in (r, b):
        p.add_argument("--sheet", required=True)
        p.add_argument("--board", required=True)
        p.add_argument("--out", required=True)
    r.add_argument("--baseline", required=True)
    r.add_argument("--json")
    r.add_argument("--status")
    r.add_argument("--date")
    r.add_argument("--inject-silent", metavar="KEY")
    b.add_argument("--known-silent", action="append", metavar="PATTERN=reason")
    b.add_argument("--from", dest="from_baseline")
    a = ap.parse_args(argv)
    try:
        return cmd_report(a) if a.cmd == "report" else cmd_baseline(a)
    except InputError as e:
        print(f"render_gate nightly: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
