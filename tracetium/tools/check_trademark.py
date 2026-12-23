"""CI guard (D-041): no tracked file NAME contains the reference tool's name, no file mentions it outside
trademark_allowlist.txt (path | reason) – text files as text, binary files as latin-1 bytes – and no message of a commit
on HEAD does (R-Q-140). Elsewhere the neutral term "RefEDA" is used. Exit 1 on any finding (a failing git log too).
Usage: python3 tracetium/tools/check_trademark.py [repo root]"""
import re
import subprocess
import sys
from pathlib import Path

WORD = re.compile(r"altium", re.I)

root = Path(sys.argv[1] if len(sys.argv) > 1 else ".").resolve()
files = subprocess.run(["git", "ls-files"], cwd=root, capture_output=True, text=True, check=True).stdout.splitlines()
allow = {}
for line in (root / "trademark_allowlist.txt").read_text(encoding="utf-8").splitlines():
    line = line.strip()
    if line and not line.startswith("#"):
        path, _, why = line.partition("|")
        allow[path.strip()] = why.strip()
names = [f for f in files if WORD.search(f)]
content = {}
for f in files:
    if f in allow:
        continue
    try:
        raw = (root / f).read_bytes()
    except OSError:
        continue
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        text = raw.decode("latin-1")  # binary data: searched as bytes
    bad = [i for i, l in enumerate(text.splitlines(), 1) if WORD.search(l)]
    if bad:
        content[f] = bad
# commit messages of HEAD's history (what is published on main); needs the full history (CI: fetch-depth 0)
proc = subprocess.run(["git", "log", "HEAD", "--format=%H%x1f%B%x1e"], cwd=root, capture_output=True, text=True)
msgs = []
if proc.returncode != 0:
    msgs.append(f"git log failed: {proc.stderr.strip()[:200]}")
commits = 0
for rec in proc.stdout.split("\x1e"):
    if not rec.strip():
        continue
    sha, body = (rec.lstrip("\n").split("\x1f", 1) + [""])[:2]
    commits += 1
    if WORD.search(body):
        msgs.append(f"commit {sha[:10]} message")
for f in names:
    print(f"NAME  {f}")
for f, lines in content.items():
    print(f"TEXT  {f}: lines {lines[:12]}")
for m in msgs:
    print(f"COMMIT  {m}")
print(f"names={len(names)} files_with_text={len(content)} allowlisted={len(allow)} commits={commits} "
      f"commit_hits={len(msgs)}")
sys.exit(1 if names or content or msgs else 0)
