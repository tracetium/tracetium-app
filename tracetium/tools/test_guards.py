#!/usr/bin/env python3
"""Self-test of the repository guards (R-Q-140, review of Q-140 S1-1): each guard is run on a throw-away git repository
that holds a copy of the guards, whose FIRST commit added them (a root commit – like tracetium/tracetium's import), and
then on later commits with a forbidden word in the message. Before R-Q-140 check_old_name.py checked 0 commits on such
a history and check_trademark.py / check_customer_data.py never read commit messages.

The forbidden words are not spelt here: the old product name and the reference tool's name are taken from the guards'
own sources, the customer pattern is a made-up word in a pattern file of the test.
Usage: python3 tracetium/tools/test_guards.py   (exit 1 on a failed check)"""
import base64
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
REPO = TOOLS.parents[1]
GUARDS = ["guard_patterns.py", "check_old_name.py", "check_trademark.py", "check_customer_data.py", "check_names.py"]
OLD = base64.b64decode(re.search(r'b64decode\("([^"]+)"\)', (TOOLS / "check_old_name.py").read_text()).group(1)).decode()
WORD = re.search(r're\.compile\(r"([a-z]+)"', (TOOLS / "check_trademark.py").read_text()).group(1)
FAKE_CUSTOMER = "Zq" + "vorplex"  # not a real project; split so no line of this file is a full match by accident

FAKE_PERSON = "Qx" + "anthor"
FAKE_COMPANY = "Vy" + "mberco"

failures = []


def git(repo, *args):
    subprocess.run(["git", "-c", "user.name=test", "-c", "user.email=test@localhost", *args], cwd=repo, check=True,
                   capture_output=True)


def new_repo(tmp):
    repo = Path(tmp) / "r"
    (repo / "tracetium" / "tools").mkdir(parents=True)
    for g in GUARDS:
        shutil.copy(TOOLS / g, repo / "tracetium" / "tools" / g)
    shutil.copy(REPO / "trademark_allowlist.txt", repo / "trademark_allowlist.txt")
    git(repo, "init", "-q")
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", "initial import (root commit adds the guards)")
    return repo


def commit(repo, msg, path="note.txt", text="x\n"):
    f = repo / path
    f.parent.mkdir(parents=True, exist_ok=True)
    f.write_text(text)
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", msg)


def run(repo, guard, env=None):
    p = subprocess.run([sys.executable, str(repo / "tracetium" / "tools" / guard), str(repo)], cwd=repo,
                       capture_output=True, text=True, env={**os.environ, "GITHUB_ACTIONS": "", **(env or {})})
    return p.returncode, p.stdout


def expect(what, cond, out):
    if not cond:
        failures.append(f"{what}\n{out}")
    print(("ok   " if cond else "FAIL ") + what)


with tempfile.TemporaryDirectory() as tmp:
    repo = new_repo(tmp)
    rc, out = run(repo, "check_old_name.py")
    expect("old name: the root commit that added the guard is checked (1 commit, not 0)",
           rc == 0 and "1 commits since the rename checked" in out, out)
    commit(repo, f"bring back the {OLD.capitalize()} window title")
    rc, out = run(repo, "check_old_name.py")
    expect("old name: a later commit message with the old name fails",
           rc == 1 and "2 commits since the rename checked" in out and "message has the old name" in out, out)

with tempfile.TemporaryDirectory() as tmp:
    repo = new_repo(tmp)
    rc, out = run(repo, "check_trademark.py")
    expect("trademark: a clean history passes", rc == 0 and "commit_hits=0" in out, out)
    commit(repo, f"match the {WORD.capitalize()} dialog")
    rc, out = run(repo, "check_trademark.py")
    expect("trademark: a commit message with the name fails", rc == 1 and "COMMIT  commit" in out, out)

with tempfile.TemporaryDirectory() as tmp:
    repo = new_repo(tmp)
    pat = Path(tmp) / "patterns.txt"
    pat.write_text(f"[customer]\n(?i){FAKE_CUSTOMER}\n")
    env = {"TR_GUARD_PATTERNS": str(pat)}
    rc, out = run(repo, "check_customer_data.py", env)
    expect("customer: a clean history passes", rc == 0 and "findings=0" in out, out)
    commit(repo, f"fix the {FAKE_CUSTOMER.upper()} board outline")
    rc, out = run(repo, "check_customer_data.py", env)
    expect("customer: a commit message with a project name fails",
           rc == 1 and "in the message of commit" in out, out)

with tempfile.TemporaryDirectory() as tmp:
    repo = new_repo(tmp)
    pat = Path(tmp) / "patterns.txt"
    pat.write_text(f"[customer]\n(?i){FAKE_CUSTOMER}\n")
    env = {"TR_GUARD_PATTERNS": str(pat)}
    commit(repo, "add a report", path="tracetium/reports/run.txt")
    rc, out = run(repo, "check_customer_data.py", env)
    expect("customer: a reports/ folder below the root fails", rc == 1 and "CUSTOMER-DATA path" in out, out)

with tempfile.TemporaryDirectory() as tmp:
    repo = new_repo(tmp)
    pat = Path(tmp) / "patterns.txt"
    pat.write_text(f"[customer]\n(?i){FAKE_CUSTOMER}\n")
    env = {"TR_GUARD_PATTERNS": str(pat)}
    blob = b"\x00\xff" + f"/board/{FAKE_CUSTOMER}/top.gbr".encode() + b"\x00\xfe"
    (repo / "data.bin").write_bytes(blob)
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", "add a binary file")
    rc, out = run(repo, "check_customer_data.py", env)
    expect("customer: a project name inside a binary file fails", rc == 1 and "binary file" in out, out)

# check_timing_names.py (Q-304 step 7): a test that asserts on wall-clock time must be named timing_*.
TIMED = ("#[test]\nfn {name}() {{\n    let t0 = std::time::Instant::now();\n    work();\n"
         "    let ms = t0.elapsed().as_secs_f64() * 1e3;\n    assert!(ms < perf::slacked(16.0), \"{{ms}} ms\");\n}}\n")
PRINTED = ("#[test]\nfn {name}() {{\n    let t0 = std::time::Instant::now();\n    let n = work();\n"
           "    eprintln!(\"took {{:?}}\", t0.elapsed());\n    assert!(n > 0, \"// not a clock: {{n}}\");\n}}\n")
TEMPDIR = ("#[test]\nfn {name}() {{\n    let dir = std::env::temp_dir().join(format!(\"t{{}}\", "
           "std::time::Instant::now().elapsed().as_nanos()));\n    let n = count(&dir);\n    assert!(n > 0);\n}}\n")


def timing_case(label, sources, allow, want_rc, want_text=""):
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp) / "r"
        (repo / "tests").mkdir(parents=True)
        for i, src in enumerate(sources):
            (repo / "tests" / f"t{i}.rs").write_text(src)
        git(repo, "init", "-q")
        git(repo, "add", "-A")
        git(repo, "commit", "-q", "-m", "fixture")
        allow_file = Path(tmp) / "allow.txt"
        allow_file.write_text("".join(f"{a}  # fixture\n" for a in allow))
        p = subprocess.run([sys.executable, str(TOOLS / "check_timing_names.py"), str(repo), "--allow", str(allow_file)],
                           capture_output=True, text=True)
        out = p.stdout + p.stderr
        expect(label, p.returncode == want_rc and want_text in out, out)


timing_case("timing: an unrenamed test with a time assert fails", [TIMED.format(name="route_budget")], [], 1,
            "findings=1")
timing_case("timing: the same test named timing_* passes", [TIMED.format(name="timing_route_budget")], [], 0,
            "findings=0")
timing_case("timing: a test that only prints a time fails until allow-listed", [PRINTED.format(name="prints")], [], 1,
            "reads the clock")
timing_case("timing: an allow-listed print-only test passes", [PRINTED.format(name="prints")], ["tests/t0.rs::prints"],
            0, "findings=0")
timing_case("timing: an allow-listed test with a time assert fails", [TIMED.format(name="route_budget")],
            ["tests/t0.rs::route_budget"], 1, "is allow-listed")
timing_case("timing: a stale allow-list line fails", [TIMED.format(name="timing_x")], ["tests/t0.rs::gone"], 1,
            "no such test")
timing_case("timing: a clock used for a temp folder name is not a time assert", [TEMPDIR.format(name="tmp_name")],
            ["tests/t0.rs::tmp_name"], 0, "findings=0")

# check_pr_text.py: names in the title, description or branch name of a pull request.
def pr_case(label, want_rc, want_text, title="Fix the grid", body="Result: WORKS", ref="agent/x/1", event=None, ci=""):
    with tempfile.TemporaryDirectory() as tmp:
        pat = Path(tmp) / "patterns.txt"
        pat.write_text(f"[personal]\n(?i){FAKE_PERSON}\n[company]\n(?i){FAKE_COMPANY}\n[customer]\n(?i){FAKE_CUSTOMER}\n")
        ev = Path(tmp) / "event.json"
        ev.write_text(json.dumps(event or {"pull_request": {"title": title, "body": body, "head": {"ref": ref}}}))
        p = subprocess.run([sys.executable, str(TOOLS / "check_pr_text.py")], capture_output=True, text=True,
                           env={**os.environ, "GITHUB_ACTIONS": ci, "TR_GUARD_PATTERNS": str(pat), "GITHUB_EVENT_PATH": str(ev)})
        out = p.stdout + p.stderr
        named = any(w.lower() in out.lower() for w in (FAKE_PERSON, FAKE_COMPANY, FAKE_CUSTOMER))
        expect(label, p.returncode == want_rc and want_text in out and not named, out)


pr_case("PR text: a clean pull request passes", 0, "hits=0")
pr_case("PR text: an empty description passes", 0, "hits=0", body=None)
pr_case("PR text: a 'Requested by' line with a name fails", 1, "PR description line 2: personal name",
        body=f"<!-- x -->\n_Requested by **{FAKE_PERSON}**_\n\nResult: WORKS")
pr_case("PR text: a company in the title fails", 1, "PR title: company name", title=f"Import for {FAKE_COMPANY}")
pr_case("PR text: a customer project in the branch name fails", 1, "PR branch name: customer name",
        ref=f"agent/x/{FAKE_CUSTOMER.lower()}")
pr_case("PR text: an event without a pull request fails closed", 2, "fail-closed", event={"action": "none"})

pr_case("PR text: a public log gets the number of findings only", 1, "hits=1", title=f"Import for {FAKE_COMPANY}", ci="true")

# check_names.py: commit identities (a merge on the website must pass, a private address must not) and public logs.
NAMES = f"[personal]\n(?i){FAKE_PERSON}\n[company]\n(?i){FAKE_COMPANY}\n[company_bytes]\n(?i){FAKE_COMPANY}\n[customer]\n(?i){FAKE_CUSTOMER}\n"


def identity_case(label, want_rc, want_text, author, author_mail, committer=None, committer_mail=None, text="x\n", ci=""):
    with tempfile.TemporaryDirectory() as tmp:
        repo = new_repo(tmp)
        pat = Path(tmp) / "patterns.txt"
        pat.write_text(NAMES)
        (repo / "note.txt").write_text(text)
        git(repo, "add", "-A")
        who = {"GIT_AUTHOR_NAME": author, "GIT_AUTHOR_EMAIL": author_mail, "GIT_COMMITTER_NAME": committer or author,
               "GIT_COMMITTER_EMAIL": committer_mail or author_mail}
        subprocess.run(["git", "commit", "-q", "-m", "a change"], cwd=repo, check=True, env={**os.environ, **who})
        rc, out = run(repo, "check_names.py", {"TR_GUARD_PATTERNS": str(pat), "GITHUB_ACTIONS": ci})
        expect(label, rc == want_rc and want_text in out and not (ci and "note.txt" in out), out)


NOREPLY = "users.noreply.github.com"
identity_case("names: a change merged on the website passes", 0, "hits=0", "octo", f"123+octo@{NOREPLY}", "GitHub",
              "noreply@github.com")
identity_case("names: a private e-mail address fails", 1, "not a neutral identity", "octo", "octo@example.org")
identity_case("names: a personal name in a no-reply address fails", 1, "author has a personal name", "octo",
              f"123+{FAKE_PERSON}@{NOREPLY}")
identity_case("names: a name in a file is listed locally", 1, "note.txt:1", "octo", f"octo@{NOREPLY}", text=f"{FAKE_PERSON}\n")
identity_case("names: a public log gets the number of findings only", 1, "hits=1", "octo", f"octo@{NOREPLY}",
              text=f"{FAKE_PERSON}\n", ci="true")

print(f"guard self-test: {len(failures)} failed")
sys.exit(1 if failures else 0)
