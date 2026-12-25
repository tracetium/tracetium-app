#!/usr/bin/env python3
"""Repo guard (Q-304 step 7): every test that asserts on wall-clock time is named `timing_*`.

CI runs the `timing_*` tests in their own serial step (`--test-threads=1`) and the other tests with `--skip timing_`, so
a timing test without the prefix runs in the parallel step again, where a busy runner turns its limit into a flake.
The serial step (timing.yml) is not a required check: whatever else such a test checks needs a test without the prefix.
A time that comes out of a helper function is not seen here: name the test timing_* yourself.

For every `#[test]` function in the tracked `.rs` files the guard looks at the function body (comments and string
contents removed):
- clock use   = `Instant::now` or `.elapsed()` in the body;
- timing assert = an `assert!` / `assert_eq!` / `assert_ne!` (also `debug_` / `prop_` forms) whose condition, or a
  `panic!` whose arguments, use `.elapsed()` / `Instant` / `duration_since` directly or a variable that got its value
  from one of them (followed through `let`, `=`, `+=` and `.push(...)` until nothing changes).
Findings (exit 1):
1. a timing assert in a test whose name does not start with `timing_`;
2. clock use without a timing assert (only prints a time) in a test that is neither `timing_*` nor in the allow-list;
3. an allow-listed test that has a timing assert (it must be renamed instead);
4. an allow-list line whose test no longer exists.
Allow-list: `tracetium/tools/timing_allow.txt`, one `<repo path>::<test fn>  # reason` per line.

usage: check_timing_names.py [<repo root>] [--allow <file>]
"""
import re
import subprocess
import sys
from pathlib import Path

ASSERT_RE = re.compile(r"\b((?:debug_|prop_)?assert(?:_eq|_ne)?|panic)\s*!\s*[\(\[\{]")
TEST_RE = re.compile(r"#\s*\[\s*test\s*\]")
FN_RE = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)")
CLOCK_RE = re.compile(r"Instant\s*::\s*now|\.\s*elapsed\s*\(")
SOURCE_RE = re.compile(r"Instant\s*::\s*now|\.\s*elapsed\s*\(|\.\s*duration_since\s*\(")
IDENT_RE = re.compile(r"\b[A-Za-z_][A-Za-z0-9_]*\b")
LET_RE = re.compile(r"\blet\s+(?:mut\s+)?(\(?[^=;]*?\)?)\s*(?::[^=;]*)?=(?!=)([^;]*);", re.S)
ASSIGN_RE = re.compile(r"(?<![=!<>+\-*/])\b([A-Za-z_][A-Za-z0-9_]*)\s*(?:\+=|-=|=(?!=))([^;]*);", re.S)
PUSH_RE = re.compile(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*\.\s*(?:push|extend|insert)\s*\(")
KEYWORDS = {"let", "mut", "ref", "_"}


def strip(src: str) -> str:
    """Comments and the contents of string / char literals become spaces; newlines stay (line numbers keep)."""
    out, i, n = [], 0, len(src)
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            out.append(re.sub(r"[^\n]", " ", src[i:j]))
            i = j
        elif (m := re.match(r'b?r(#*)"', src[i:i + 300])) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            end = '"' + m.group(1)
            j = src.find(end, i + m.end())
            j = n if j < 0 else j + len(end)
            out.append('"' + re.sub(r"[^\n]", " ", src[i + 1:j - 1]) + '"')
            i = j
        elif c == '"':
            j = i + 1
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j = min(j + 1, n)
            out.append('"' + re.sub(r"[^\n]", " ", src[i + 1:j - 1]) + '"')
            i = j
        elif c == "'" and (m := re.match(r"'(\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'])'", src[i:i + 16])):
            out.append("' '" + " " * (m.end() - 3))
            i += m.end()
        else:
            out.append(c)
            i += 1
    return "".join(out)


def matching(s: str, i: int) -> int:
    """Index after the bracket that closes the one at s[i]."""
    pairs = {"(": ")", "[": "]", "{": "}"}
    stack = []
    for j in range(i, len(s)):
        if s[j] in pairs:
            stack.append(pairs[s[j]])
        elif stack and s[j] == stack[-1]:
            stack.pop()
            if not stack:
                return j + 1
    return len(s)


def top_args(s: str) -> list:
    """Split the inside of a macro call at top-level commas."""
    args, depth, cur = [], 0, []
    for ch in s:
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
        if ch == "," and depth == 0:
            args.append("".join(cur))
            cur = []
        else:
            cur.append(ch)
    args.append("".join(cur))
    return args


DUR_METHODS = {"as_secs", "as_secs_f64", "as_secs_f32", "as_millis", "as_micros", "as_nanos", "mul_f64", "mul_f32",
               "div_f64", "div_f32", "saturating_sub", "checked_sub", "max", "min", "clone", "iter", "into_iter",
               "copied", "cloned", "sum", "fold", "sort_by", "last", "first", "get", "unwrap", "abs"}
TEXT_MACRO_RE = re.compile(r"\b(?:format|println|eprintln|print|eprint|write|writeln|format_args)\s*!\s*\(")
CMP_RE = re.compile(r"(?<![-=<:])<(?![<-])|(?<![-=>])>(?![>=]?>)")


def drop_text_macros(expr: str) -> str:
    """A time inside format!/println! only names a temp folder or a log line; it is not a measured value."""
    while m := TEXT_MACRO_RE.search(expr):
        k = m.end() - 1
        expr = expr[:m.start()] + " " + expr[matching(expr, k):]
    return expr


def value_use(expr: str, names: set) -> bool:
    """Does expr use a measured time: a source, or a tainted name as a value (not `x.len()`, `x.field`)?"""
    expr = drop_text_macros(expr)
    if SOURCE_RE.search(expr):
        return True
    for m in IDENT_RE.finditer(expr):
        if m.group(0) not in names or expr[:m.start()].rstrip().endswith((".", "::")):
            continue
        rest = expr[m.end():].lstrip()
        if rest.startswith("::") or rest.startswith("!"):
            continue
        if rest.startswith(".") and not rest.startswith(".."):
            meth = re.match(r"\.\s*([A-Za-z_][A-Za-z0-9_]*)", rest)
            if not meth or meth.group(1) not in DUR_METHODS:
                continue
        return True
    return False


def tainted_names(body: str) -> set:
    names = set()
    while True:
        before = len(names)
        for m in LET_RE.finditer(body):
            if value_use(m.group(2), names):
                names.update(t for t in IDENT_RE.findall(m.group(1)) if t not in KEYWORDS)
        for m in ASSIGN_RE.finditer(body):
            if value_use(m.group(2), names):
                names.add(m.group(1))
        for m in PUSH_RE.finditer(body):
            k = body.index("(", m.end() - 1)
            if value_use(body[k:matching(body, k)], names):
                names.add(m.group(1))
        if len(names) == before:
            return names


def panic_condition(body: str, at: int) -> str:
    """Condition of the innermost `if` whose block holds the panic! at `at` ('' when none)."""
    for m in reversed(list(re.finditer(r"\bif\b", body[:at]))):
        brace = body.find("{", m.end())
        if 0 <= brace < at and matching(body, brace) > at:
            return body[m.end():brace]
    return ""


def has_timing_assert(body: str) -> bool:
    names = tainted_names(body)
    for m in ASSERT_RE.finditer(body):
        kind = m.group(1)
        if kind.endswith(("_eq", "_ne")):
            continue
        if kind == "panic":
            cond = panic_condition(body, m.start())
        else:
            k = m.end() - 1
            cond = top_args(body[k + 1:matching(body, k) - 1])[0]
        if CMP_RE.search(drop_text_macros(cond)) and value_use(cond, names):
            return True
    return False


def tests_in(text: str):
    """(name, line, body) of every #[test] function."""
    s = strip(text)
    for m in TEST_RE.finditer(s):
        f = FN_RE.search(s, m.end())
        if not f:
            continue
        brace = s.find("{", f.end())
        if brace < 0:
            continue
        yield f.group(1), s.count("\n", 0, f.start()) + 1, s[brace:matching(s, brace)]


def read_allow(path: Path) -> dict:
    allow = {}
    if path.exists():
        for i, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            key = line.split("#", 1)[0].strip()
            if key:
                allow[key] = i
    return allow


def check(root: Path, allow_file: Path) -> list:
    allow = read_allow(allow_file)
    seen, hits = set(), []
    files = subprocess.run(["git", "ls-files", "*.rs"], cwd=root, capture_output=True, text=True,
                           check=True).stdout.splitlines()
    for rel in files:
        try:
            text = (root / rel).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        if "#[test]" not in text.replace(" ", ""):
            continue
        for name, line, body in tests_in(text):
            key = f"{rel}::{name}"
            listed = key in allow
            seen.add(key)
            timed = name.startswith("timing_")
            if has_timing_assert(body):
                if listed:
                    hits.append(f"{rel}:{line}: {name} asserts on time but is allow-listed – rename it timing_{name}")
                elif not timed:
                    hits.append(f"{rel}:{line}: {name} asserts on time – rename it timing_{name}")
            elif CLOCK_RE.search(body) and not timed and not listed:
                hits.append(f"{rel}:{line}: {name} reads the clock without a timing assert – add "
                            f"`{key}  # <reason>` to {allow_file.name}")
    for key, i in allow.items():
        if key not in seen:
            hits.append(f"{allow_file.name}:{i}: {key} – no such test (remove the line)")
    return hits


def main(argv: list) -> int:
    args = [a for a in argv if not a.startswith("--")]
    allow = Path(__file__).resolve().parent / "timing_allow.txt"
    if "--allow" in argv:
        allow = Path(argv[argv.index("--allow") + 1])
        args.remove(str(argv[argv.index("--allow") + 1]))
    root = Path(args[0] if args else ".").resolve()
    hits = check(root, allow)
    for h in hits:
        print(h)
    print(f"timing names: findings={len(hits)}")
    return 1 if hits else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
