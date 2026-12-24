#!/usr/bin/env python3
"""Parity guard for the installed-app tests (QUEUE Q-003 / Q-005, process audit 2026-11-10 #4).

tools/install_steps.json is the ONE definition of the ui-script steps; install_test.sh (Linux .deb, rust.yml) and
install_test.ps1 (Windows NSIS, desktop.yml) both run it in a loop and keep only their checks of the saved files.
Windows is what testers get, and a step added to only one script has broken the Windows build more than once.
Fails (exit 1) when
  - install_steps.json is malformed (unknown keys, duplicate script names, a fixture outside the step's samples),
  - either script runs a ui-script itself (`--ui-script <name>` literal) – except install_test.sh's hook_<name>
    functions, which exist exactly for the steps marked "platform": "linux",
  - either script writes fixture files into a sample folder itself (they belong in install_steps.json),
  - a step's report is not checked by install_test.sh, or (unless "linux") not by install_test.ps1,
  - a script checks a ui_script_*.json report that no step writes,
  - assets/nsis/installer.nsi reads an option with ${GetOptions} that is a prefix of another option of the installer or
    of install_test.ps1's installer call (GetOptions matches prefixes: "/R" = run the app also matched "/REMOVEOLD",
    Q-141) – such options are read with TrExactOption.
Comment lines are ignored. Runs in the rust.yml guards step; the main runner runs it before every commit.
Usage: check_install_parity.py [<tracetium dir>]   (default: the folder above this file)
"""
import json
import os
import re
import sys

STEP_KEYS = {"script", "report", "project", "fresh", "fixtures", "config_dir", "copy_after", "platform", "note", "timeout_s", "legacy_config_dir", "patch", "documents_dir", "uses"}


def code_lines(text):
    return [ln for ln in text.splitlines() if not ln.lstrip().startswith("#")]


def sh_hooks(text):
    """name -> body lines of each hook_<name>() { ... } function (closing brace at column 0)."""
    hooks, cur = {}, None
    for ln in text.splitlines():
        m = re.match(r"^hook_([A-Za-z0-9_]+)\(\) \{$", ln)
        if m:
            cur = m.group(1)
            hooks[cur] = []
        elif cur is not None and ln == "}":
            cur = None
        elif cur is not None:
            hooks[cur].append(ln)
    return hooks


def check(steps_doc, sh_text, ps_text):
    """Returns (problems, summary)."""
    problems = []
    steps = steps_doc.get("steps") or []
    if not steps:
        problems.append("install_steps.json has no steps")
    if not isinstance(steps_doc.get("timeout_s"), int) or steps_doc["timeout_s"] <= 0:
        problems.append("install_steps.json: timeout_s must be a positive integer")
    names = [s.get("script") for s in steps]
    for n in sorted({n for n in names if names.count(n) > 1}):
        problems.append(f"install_steps.json: script '{n}' is defined more than once")
    linux = set()
    for s in steps:
        n = s.get("script")
        for k in sorted(set(s) - STEP_KEYS):
            problems.append(f"install_steps.json: step '{n}' has unknown key '{k}'")
        if not n or not s.get("report", "").endswith(".json") or not isinstance(s.get("fresh"), list):
            problems.append(f"install_steps.json: step '{n}' needs script, report (*.json) and fresh (list)")
        if "timeout_s" in s and (not isinstance(s["timeout_s"], int) or s["timeout_s"] <= 0):
            problems.append(f"install_steps.json: step '{n}' timeout_s must be a positive integer")
        if s.get("platform") not in (None, "linux"):
            problems.append(f"install_steps.json: step '{n}' platform must be absent or \"linux\"")
        if s.get("platform") == "linux":
            linux.add(n)
            if not s.get("note"):
                problems.append(f"install_steps.json: Linux-only step '{n}' needs a note saying why")
        own = set(s.get("fresh") or []) | ({s["project"]} if s.get("project") else set())
        # Q-132: the previous product name's config folder of the step is its own folder too
        own |= {s["legacy_config_dir"]} if s.get("legacy_config_dir") else set()
        for pt in s.get("patch") or []:
            ok = pt.get("path", "").split("/")[0] in own and all(isinstance(pt.get(k), str) for k in ("find", "replace"))
            if not ok or len(pt.get("find") or "") != len(pt.get("replace") or "") or not pt.get("find"):
                problems.append(f"install_steps.json: step '{n}' patch {pt.get('path')} is not a same-length find / replace in its own sample folder")
        for fx in s.get("fixtures") or []:
            if fx.get("path", "").split("/")[0] not in own or not isinstance(fx.get("lines"), list):
                problems.append(f"install_steps.json: step '{n}' fixture {fx.get('path')} is not in its own sample folder")

    sh_code, ps_code = code_lines(sh_text), code_lines(ps_text)
    hooks = sh_hooks(sh_text)
    hook_lines = {ln for body in hooks.values() for ln in body}
    for name in sorted(set(hooks) - linux):
        problems.append(f"install_test.sh has hook_{name} but step '{name}' is not marked \"platform\": \"linux\"")
    for name in sorted(linux - set(hooks)):
        problems.append(f"Linux-only step '{name}' has no hook_{name} function in install_test.sh")
    for ln in sh_code:
        for name in re.findall(r"--ui-script\s+([A-Za-z0-9_]+)", ln):
            if ln not in hook_lines or name not in linux:
                problems.append(f"install_test.sh runs ui-script '{name}' itself – define it in install_steps.json")
        if re.search(r'>\s*"\$out/sample_[A-Za-z0-9_]+/', ln):
            problems.append(f"install_test.sh writes a fixture file itself – put it in install_steps.json: {ln.strip()[:120]}")
    for ln in ps_code:
        for name in re.findall(r'"--ui-script"\s*,\s*"([A-Za-z0-9_]+)"', ln):
            problems.append(f"install_test.ps1 runs ui-script '{name}' itself – define it in install_steps.json")
        if re.search(r"Set-Content\s+-Path\s+\(Join-Path\s+\$sample", ln):
            problems.append(f"install_test.ps1 writes a fixture file itself – put it in install_steps.json: {ln.strip()[:120]}")

    reports = {s.get("report"): s.get("script") for s in steps}
    sh_refs = set(re.findall(r"ui_script[A-Za-z0-9_]*\.json", "\n".join(sh_code)))
    ps_refs = set(re.findall(r"ui_script[A-Za-z0-9_]*\.json", "\n".join(ps_code)))
    for rep, n in sorted(reports.items(), key=lambda x: str(x[1])):
        if rep not in sh_refs:
            problems.append(f"step '{n}': install_test.sh never checks its report {rep}")
        if n not in linux and rep not in ps_refs:
            problems.append(f"step '{n}': install_test.ps1 never checks its report {rep}")
    for rep in sorted((sh_refs | ps_refs) - set(reports)):
        problems.append(f"a script checks {rep} but no step in install_steps.json writes it")
    summary = (f"steps={len(steps)} (Linux-only {len(linux)}), checked by sh={len(sh_refs & set(reports))} "
               f"ps1={len(ps_refs & set(reports))}, fixture files {sum(len(s.get('fixtures') or []) for s in steps)}")
    return problems, summary


def nsis_prefix_problems(nsi_text, ps_text):
    """Options read with ${GetOptions} that are a proper prefix of another known option (Q-141)."""
    read = re.findall(r'\$\{GetOptions\}\s+\$CMDLINE\s+"(/[A-Za-z_]+)', nsi_text)
    exact = re.findall(r'Push\s+"(/[A-Za-z_]+)"\s*\n\s*Call\s+TrExactOption', nsi_text)
    passed = []
    for ln in code_lines(ps_text):
        if "Invoke-Installer" in ln or "Start-Process -FilePath $Installer" in ln:
            passed += re.findall(r'"(/[A-Za-z_]+)', ln)
    known = {o.upper() for o in read + exact + passed}
    problems = []
    for o in sorted(set(read)):
        longer = sorted(k for k in known if k != o.upper() and k.startswith(o.upper()))
        if longer:
            problems.append(f"installer.nsi reads {o} with GetOptions, which also matches {', '.join(longer)} – use TrExactOption")
    return problems


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
    tools = os.path.join(root, "tools")
    with open(os.path.join(tools, "install_steps.json"), encoding="utf-8") as f:
        steps_doc = json.load(f)
    with open(os.path.join(tools, "install_test.sh"), encoding="utf-8") as f:
        sh_text = f.read()
    with open(os.path.join(tools, "install_test.ps1"), encoding="utf-8-sig") as f:
        ps_text = f.read()
    problems, summary = check(steps_doc, sh_text, ps_text)
    nsi = os.path.join(root, "assets", "nsis", "installer.nsi")
    if os.path.exists(nsi):
        with open(nsi, encoding="utf-8") as f:
            problems += nsis_prefix_problems(f.read(), ps_text)
    for p in problems:
        print(f"::error title=install test parity::{p}")
    print(f"install test parity: {summary}; problems={len(problems)}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
