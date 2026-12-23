"""Customer-data guard (RUNBOOK §0.2, D-072): nothing derived from the local corpus is tracked in the repository.

Fails (exit 1) when a tracked path has a directory reports/, oracle/, corpus/, out/ or secrets/ (at any depth), when a
tracked path names a corpus project, when a tracked file spells one (text files as text, binary files in their
printable ASCII runs of 6 or more characters – a short pattern matches random bytes of fonts and images) or when the message of a commit on HEAD does (R-Q-140). The project names are not in the repository: they are read from
the file named by TR_GUARD_PATTERNS (section customer; tools/guard_patterns.py) and the guard fails without it (exit 2).
A failing git command is a finding, never a pass.
Usage: python tracetium/tools/check_customer_data.py [repo root]"""
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from guard_patterns import load  # noqa: E402

CUSTOMER = load("customer")["customer"]
FORBIDDEN_DIRS = ("reports", "oracle", "corpus", "out", "secrets")
RUNS = re.compile(rb"[\x20-\x7e]{6,}")  # printable text inside a binary file

root = Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).resolve().parents[2])
files = subprocess.run(["git", "ls-files", "-z"], cwd=root, capture_output=True, text=True,
                       check=True).stdout.split("\0")
files = [f for f in files if f]
bad = []
for rel in files:
    if any(d in FORBIDDEN_DIRS for d in rel.split("/")[:-1]):
        bad.append(f"CUSTOMER-DATA path  {rel}")
        continue
    if CUSTOMER.search(rel):
        bad.append(f"CUSTOMER-DATA name in path  {rel}")
        continue
    try:
        raw = (root / rel).read_bytes()
    except OSError:
        continue
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        if any(CUSTOMER.search(m.group(0).decode("ascii")) for m in RUNS.finditer(raw)):
            bad.append(f"CUSTOMER-DATA name in binary file  {rel}")
        continue
    for i, line in enumerate(text.splitlines(), 1):
        if CUSTOMER.search(line):
            bad.append(f"CUSTOMER-DATA name in text  {rel}:{i}")
# commit messages of HEAD's history (what is published on main); needs the full history (CI: fetch-depth 0)
proc = subprocess.run(["git", "log", "HEAD", "--format=%H%x1f%B%x1e"], cwd=root, capture_output=True, text=True)
if proc.returncode != 0:
    bad.append(f"git log failed: {proc.stderr.strip()[:200]}")
commits = 0
for rec in proc.stdout.split("\x1e"):
    if not rec.strip():
        continue
    sha, body = (rec.lstrip("\n").split("\x1f", 1) + [""])[:2]
    commits += 1
    if CUSTOMER.search(body):
        bad.append(f"CUSTOMER-DATA name in the message of commit {sha[:10]}")
for b in bad[:100]:
    print(b)
print(f"tracked={len(files)} commits={commits} findings={len(bad)}")
sys.exit(1 if bad else 0)
