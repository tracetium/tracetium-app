"""Repo-wide guard (Q-132): the product's previous name never comes back after the rename to Tracetium.

Fails on the previous name (any letter case) in tracked text files, in binary files (as bytes), in tracked paths and in
the messages of commits made since the rename (the commit that added this file and every later one on HEAD).
The frozen legacy/ tree is not in this repository (it stays in the archive repository, not renamed). Allowed are only:
- a line that carries the comment `legacy name, migration only` (the one-time settings / install take-over, Q-132 §5);
- references INTO the frozen legacy/ tree (the Python module name of the legacy oracle the tr-out reference tests run
  as a black box) – ALLOWED below.
A root commit that added this file is checked too (R-Q-140: `<first>^..HEAD` does not exist then); a failing git log
is a hit, never "0 commits checked".
The old name is spelled only through base64 here, so this file passes itself.

usage: check_old_name.py [<repo root>]
"""
import base64
import re
import subprocess
import sys
from pathlib import Path

OLD = base64.b64decode("ZXNlbmNpdW0=").decode()
PAT = re.compile(OLD, re.IGNORECASE)
MARKER = "legacy name, migration only"
# (path regex, line regex, reason): matches the old name inside such a line are allowed
ALLOWED = [
    (r"^tracetium/crates/tr-out/tests/it/reference\.rs$", r'^const LEGACY_MODULE: &str = "' + OLD + r'";',
     "Python module of the frozen legacy/ oracle (archive repository, not renamed – N-058)"),
]
root = Path(sys.argv[1] if len(sys.argv) > 1 else ".").resolve()


def allowed(rel: str, line: str) -> bool:
    if MARKER in line:
        return True
    rest = line
    for prx, lrx, _ in ALLOWED:
        if re.search(prx, rel):
            rest = re.sub(lrx, "", rest, flags=re.IGNORECASE)
    return not PAT.search(rest)


hits = []
files = subprocess.run(["git", "ls-files"], cwd=root, capture_output=True, text=True, check=True).stdout.splitlines()
checked = 0
for rel in files:
    checked += 1
    if PAT.search(rel):
        hits.append(f"old name in path: {rel}")
    try:
        raw = (root / rel).read_bytes()
    except OSError:
        continue
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        if PAT.search(raw.decode("latin-1")):
            hits.append(f"old name in binary file: {rel}")
        continue
    for i, line in enumerate(text.splitlines(), 1):
        if PAT.search(line) and not allowed(rel, line):
            hits.append(f"{rel}:{i}: {line.strip()[:120]}")
# commit messages since the rename: the commit that added this guard and every later one on HEAD
me = Path(__file__).resolve().relative_to(root).as_posix() if Path(__file__).resolve().is_relative_to(root) else None
first = ""
if me:
    first = subprocess.run(["git", "log", "--diff-filter=A", "--format=%H", "-1", "--", me], cwd=root,
                           capture_output=True, text=True).stdout.strip()
commits = 0
if first:
    # the commit that added this guard may be the root commit (tracetium/tracetium's initial import): it has no parent,
    # so the range is everything reachable from HEAD
    parents = subprocess.run(["git", "rev-list", "--parents", "-n", "1", first], cwd=root, capture_output=True,
                             text=True).stdout.split()
    rng = [f"{first}^..HEAD"] if len(parents) > 1 else ["HEAD"]
    proc = subprocess.run(["git", "log", "--format=%H%x1f%B%x1e", *rng], cwd=root, capture_output=True, text=True)
    if proc.returncode != 0:
        hits.append(f"git log of the commits since the rename failed: {proc.stderr.strip()[:200]}")
    for rec in proc.stdout.split("\x1e"):
        if not rec.strip():
            continue
        sha, body = (rec.lstrip("\n").split("\x1f", 1) + [""])[:2]
        commits += 1
        if any(PAT.search(l) and MARKER not in l for l in body.splitlines()):
            hits.append(f"commit {sha[:10]} message has the old name")
print(f"old-name guard: {checked} files, {commits} commits since the rename checked; hits={len(hits)}")
for h in hits[:50]:
    print(h)
sys.exit(1 if hits else 0)
