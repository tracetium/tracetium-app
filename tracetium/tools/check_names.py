"""Repo-wide guard (RUNBOOK rule 8): no personal names in tracked text files or in commit authors / messages, and the
listed companies (RUNBOOK §0.3, D-063) in nothing that leaves the PC – text files, binary files (as bytes), paths
and commit messages. The patterns are not in the repository, not even encoded (D-072): they are read from the file named
by TR_GUARD_PATTERNS (sections personal, company, company_bytes; tools/guard_patterns.py) and the guard fails without it."""
import os, subprocess, sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from guard_patterns import load, report  # noqa: E402

_p = load("personal", "company", "company_bytes", binary=("company_bytes",))
PERSONAL, COMPANY, COMPANY_BYTES = _p["personal"], _p["company"], _p["company_bytes"]
root = Path(sys.argv[1] if len(sys.argv) > 1 else ".").resolve()
hits = []
for rel in subprocess.run(["git", "ls-files"], cwd=root, capture_output=True, text=True).stdout.splitlines():
    f = root / rel
    if PERSONAL.search(rel):
        hits.append(f"name in path: {rel}")
    if COMPANY.search(rel):
        hits.append(f"company in path: {rel}")
    try:
        raw = f.read_bytes()
    except Exception:
        continue
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        if COMPANY_BYTES.search(raw):
            hits.append(f"company in binary file: {rel}")
        continue
    for i, line in enumerate(text.splitlines(), 1):
        if PERSONAL.search(line):
            hits.append(f"{rel}:{i}")
        if COMPANY.search(line):
            hits.append(f"{rel}:{i} company")
# Commit authors, committers and messages of every ref (RUNBOOK rule 8; audit F-E06: four 2026-10-25 commits carried a
# personal identity and this guard only looked at tracked files). Needs the full history: CI checks out with fetch-depth 0.
ALLOWED_EMAIL = "arthurkingsfield@users.noreply.github.com"
NEUTRAL_EMAILS = {ALLOWED_EMAIL, "noreply@anthropic.com", "noreply@github.com"}
# GitHub's own no-reply form of any account (`name@…` or `<id>+name@…`): what a merge on the website writes. The account
# name in it is still checked against the personal patterns.
NEUTRAL_DOMAIN = "users.noreply.github.com"
# History the owner kept (decision 2026-11-03: not rewritten, RUNBOOK rule 8) – SHA prefixes, one per line, in
# tracetium/tools/names_known_commits.txt; a second argument (comma-separated prefixes) adds more.
known_file = Path(__file__).with_name("names_known_commits.txt")
KNOWN_BAD = {l.split("#")[0].strip() for l in known_file.read_text().splitlines()} if known_file.exists() else set()
KNOWN_BAD |= set(sys.argv[2].split(",")) if len(sys.argv) > 2 else set()
KNOWN_BAD.discard("")
# Commit messages that named the company before D-063 (2026-11-13; history not rewritten, owner decision) – own list,
# tracetium/tools/company_known_commits.txt; skipped only for the company check of the message.
company_file = Path(__file__).with_name("company_known_commits.txt")
KNOWN_COMPANY = {l.split("#")[0].strip() for l in company_file.read_text().splitlines()} if company_file.exists() else set()
KNOWN_COMPANY.discard("")
# HEAD's history = what is published on main (lane branches are merged into it by the sync task; their pre-rewrite
# side histories are not part of main). TR_NAMES_ALL_REFS=1 scans every ref instead.
revs = ["--all"] if os.environ.get("TR_NAMES_ALL_REFS") == "1" else ["HEAD"]
proc = subprocess.run(["git", "log", *revs, "--format=%H%x1f%an%x1f%ae%x1f%cn%x1f%ce%x1f%B%x1e"], cwd=root,
                      capture_output=True, text=True)
if proc.returncode != 0:
    hits.append(f"git log failed: {proc.stderr.strip()[:200]}")
log = proc.stdout
shallow = subprocess.run(["git", "rev-parse", "--is-shallow-repository"], cwd=root, capture_output=True, text=True).stdout.strip()
if shallow == "true":
    hits.append("shallow clone: commit identities cannot be checked (CI needs fetch-depth: 0)")
for rec in log.split("\x1e"):
    if not rec.strip():
        continue
    sha, an, ae, cn, ce, body = (rec.lstrip("\n").split("\x1f", 5) + [""] * 6)[:6]
    if any(sha.startswith(k) for k in KNOWN_BAD if k):
        continue
    for label, val in (("author", f"{an} <{ae}>"), ("committer", f"{cn} <{ce}>")):
        if PERSONAL.search(val):
            hits.append(f"commit {sha[:10]} {label} has a personal name")
    for label, mail in (("author", ae), ("committer", ce)):
        dom = mail.lower().split("@")[-1]
        if mail.lower() not in NEUTRAL_EMAILS and dom != NEUTRAL_DOMAIN and not (dom.endswith((".local", "localhost")) or dom in ("local", "localhost")):
            hits.append(f"commit {sha[:10]} {label} e-mail is not a neutral identity: {dom}")
    if PERSONAL.search(body):
        hits.append(f"commit {sha[:10]} message has a personal name")
    if COMPANY.search(body) and not any(sha.startswith(k) for k in KNOWN_COMPANY):
        hits.append(f"commit {sha[:10]} message names the company")
print(f"files + {log.count(chr(0x1e))} commits checked ({len(KNOWN_BAD)} kept commits skipped); hits={len(hits)}")
report(hits, 50)
sys.exit(1 if hits else 0)
