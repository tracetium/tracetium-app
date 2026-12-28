#!/usr/bin/env python3
"""Proof of the shard split of the Windows installed-app test (QUEUE Q-333).

desktop.yml runs install_test.ps1 -Shard k -Shards 2 on two machines; install_shards.ps1 picks the steps of a shard.
Checks, for the real tools/install_steps.json:
  1. install_step_groups.shards() for N = 1, 2, 3: every Windows step in exactly one shard 0..N-1, every "linux" step in
     none, no group split across shards, the step counts of the shards differ by at most the largest group;
  2. when a PowerShell is on PATH (powershell.exe on Windows, pwsh elsewhere): install_shards.ps1 gives exactly the same
     group id and shard for every step as the Python file (N = 1, 2, 3), and Merge-InstallShards accepts a correct
     2-shard split and names a step run twice, a step not run, a step in the wrong shard, a file written by two shards
     an unfinished shard and one of an older run or of another installer. Without a PowerShell part 2 is reported as SKIPPED (exit stays 0 only with --allow-skip).
Usage: test_install_shards.py [--allow-skip]
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import install_step_groups as g  # noqa: E402


def load_steps():
    with open(os.path.join(HERE, "install_steps.json"), encoding="utf-8") as h:
        return json.load(h)["steps"]


def python_part(steps):
    problems = []
    ids = g.groups(steps)
    sizes = {}
    for i, s in enumerate(steps):
        if s.get("platform") != "linux":
            sizes[ids[i]] = sizes.get(ids[i], 0) + 1
    for n in (1, 2, 3):
        sh = g.shards(steps, ids, n)
        problems += [f"N={n}: {p}" for p in g.shard_problems(steps, ids, sh, n)]
        counts = [sh.count(k) for k in range(n)]
        n_win = len([s for s in steps if s.get("platform") != "linux"])
        if sum(counts) != n_win:
            problems.append(f"N={n}: shards hold {sum(counts)} steps, install_steps.json has {n_win} Windows steps")
        if max(counts) - min(counts) > max(sizes.values()):
            problems.append(f"N={n}: unbalanced shards {counts} (largest group {max(sizes.values())})")
        print(f"python N={n}: shard step counts {counts}")
    return problems


def powershell():
    for exe in ("powershell", "pwsh"):
        p = shutil.which(exe)
        if p:
            return p
    return None


def run_ps(ps, script):
    r = subprocess.run([ps, "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script],
                       capture_output=True, text=True, encoding="utf-8", errors="replace")
    if r.returncode != 0:
        raise RuntimeError(f"PowerShell failed ({r.returncode}): {r.stderr.strip()[-2000:]}")
    return r.stdout


def ps_quote(path):
    return "'" + path.replace("'", "''") + "'"


def powershell_part(ps, steps):
    problems = []
    shards_ps1 = ps_quote(os.path.join(HERE, "install_shards.ps1"))
    steps_json = ps_quote(os.path.join(HERE, "install_steps.json"))
    head = (f". {shards_ps1}; $st = (Get-Content -Raw {steps_json} | ConvertFrom-Json).steps; ")
    out = run_ps(ps, head + "$ids = Get-InstallStepGroups $st; "
                 "foreach ($n in 1, 2, 3) { $sh = Get-InstallStepShards $st $n; "
                 "for ($i = 0; $i -lt $st.Count; $i++) { \"$n|$i|$($ids[$i])|$($sh[$i])\" } }")
    got = {}
    for ln in out.splitlines():
        if ln.strip():
            n, i, gid, k = (int(x) for x in ln.strip().split("|"))
            got[(n, i)] = (gid, k)
    ids = g.groups(steps)
    for n in (1, 2, 3):
        sh = g.shards(steps, ids, n)
        diff = [i for i in range(len(steps)) if got.get((n, i)) != (ids[i], sh[i])]
        if diff:
            i = diff[0]
            problems.append(f"N={n}: install_shards.ps1 differs from install_step_groups.py at {len(diff)} steps, first "
                            f"step {i} '{steps[i]['script']}': ps {got.get((n, i))} python {(ids[i], sh[i])}")
        else:
            print(f"powershell N={n}: same groups and shards as python for all {len(steps)} steps")
    problems += merge_cases(ps, head, steps, ids)
    return problems


TICKS = 638_000_000_000_000_000  # 2022-09-28 22:13:20 UTC in .NET ticks
IDENTITY = {"run": "77", "commit": "c0ffee", "installer": "AB12"}


def write_shard(root, k, n, names, complete=True, files=(), identity=None):
    d = os.path.join(root, f"install-test-Windows-shard-{k}")
    os.makedirs(os.path.join(d, "logs"), exist_ok=True)
    with open(os.path.join(d, f"shard_{k}.json"), "w", encoding="utf-8") as h:
        json.dump({"shard": k, "shards": n, "steps": names, "missing": [], "focus_steals": [], "complete": complete,
                   "uninstalled": True, "machine": "test", "seconds": 1, "last_step": "",
                   "out": f"X:\\runner{k}\\out", "empty_dirs": [f"empty{k}"],
                   "file_times": [f"{TICKS + k}|.tracetium-recovery\\{k}.txt"], **(identity or IDENTITY)}, h)
    os.makedirs(os.path.join(d, ".tracetium-recovery"))
    with open(os.path.join(d, ".tracetium-recovery", f"{k}.txt"), "w", encoding="utf-8") as h:
        h.write("hidden folder")
    with open(os.path.join(d, "steps.log"), "w", encoding="utf-8") as h:
        h.write(f"shard {k} line\n")
    with open(os.path.join(d, "logs", "01_x.out.log"), "w", encoding="utf-8") as h:
        h.write("x")
    with open(os.path.join(d, "old_name_uninstalled.txt"), "w", encoding="utf-8") as h:
        h.write("removed /S")
    for f in files:
        with open(os.path.join(d, f), "w", encoding="utf-8") as h:
            h.write(str(k))


def merge_cases(ps, head, steps, ids):
    problems = []
    sh = g.shards(steps, ids, 2)
    win = [s["script"] for s in steps if s.get("platform") != "linux"]
    part = [[s["script"] for i, s in enumerate(steps) if sh[i] == k] for k in range(2)]
    first0, first1 = part[0][0], part[1][0]
    cases = {
        # name: (shard 0 steps, shard 1 steps, shard 1 complete, extra files per shard, expected problem substrings)
        "correct": (part[0], part[1], True, ([f"ui_script_{first0}.json"], [f"ui_script_{first1}.json"]), []),
        "twice": (part[0] + [first1], part[1], True, ((), ()), [f"step {first1} ran 2 times"]),
        "not run": (part[0][1:], part[1], True, ((), ()), [f"step {first0} ran in no shard"]),
        "wrong shard": (part[0][1:], part[1] + [first0], True, ((), ()), [f"step {first0} ran in shard 1, its group belongs to shard 0"]),
        "collision": (part[0], part[1], True, (["same.json"], ["same.json"]), ["file same.json was written by shard 0 and shard 1"]),
        "unfinished": (part[0], part[1][:3], False, ((), ()), ["shard 1 did not finish its steps"]),
        # a kept workspace: shard 1's folder is the complete output of an older run / of another installer
        "older run": (part[0], part[1], True, ((), ()), ["shard 1 is not of this run: run '76', expected '77'",
                                                         "shard 1 is not of this run: commit 'old', expected 'c0ffee'"]),
        "other installer": (part[0], part[1], True, ((), ()), ["shard 1 is not of this run: installer 'CD34', expected 'AB12'"]),
        "no identity": (part[0], part[1], True, ((), ()), ["shard 1 is not of this run: run '', expected '77'"]),
    }
    shard1_identity = {"older run": {**IDENTITY, "run": "76", "commit": "old"},
                       "other installer": {**IDENTITY, "installer": "CD34"}, "no identity": {"note": "an older report"}}
    expect = "([ordered]@{ " + "; ".join(f"{k} = '{v}'" for k, v in IDENTITY.items()) + " })"
    for name, (s0, s1, c1, files, want) in cases.items():
        before = len(problems)
        root = tempfile.mkdtemp(prefix="q333-")
        try:
            src, out = os.path.join(root, "shards"), os.path.join(root, "out")
            write_shard(src, 0, 2, s0, True, files[0])
            write_shard(src, 1, 2, s1, c1, files[1], shard1_identity.get(name))
            res = run_ps(ps, head + f"$r = Merge-InstallShards {ps_quote(src)} {ps_quote(out)} $st {expect}; "
                         "$r.problems | ForEach-Object { \"P|$_\" }; \"O|\" + ($r.outs -join ';'); \"F|\" + (@(Get-ChildItem -Recurse -File -Force "
                         f"{ps_quote(out)} | ForEach-Object {{ $_.FullName.Substring({len(out) + 1}) }}) -join ';')")
            got = [ln[2:] for ln in res.splitlines() if ln.startswith("P|")]
            files_out = next((ln[2:] for ln in res.splitlines() if ln.startswith("F|")), "").split(";")
            if not want and got:
                problems.append(f"merge case '{name}': unexpected problems {got}")
            for w in want:
                if not any(w in p for p in got):
                    problems.append(f"merge case '{name}': no problem saying '{w}' (got {got})")
            if name == "correct":
                with open(os.path.join(out, "steps.log"), encoding="utf-8") as h:
                    if h.read().split() != "shard 0 line shard 1 line".split():
                        problems.append("merge case 'correct': steps.log is not shard 0 then shard 1")
                for f in (f"ui_script_{first0}.json", f"ui_script_{first1}.json", "logs\\shard0\\01_x.out.log",
                          "logs\\shard1\\01_x.out.log", "shard_0.json", "shard_1.json"):
                    if f not in files_out and f.replace("\\", "/") not in files_out:
                        problems.append(f"merge case 'correct': {f} missing in the merged out dir ({files_out})")
                for k in range(2):
                    if not os.path.isdir(os.path.join(out, f"empty{k}")):
                        problems.append(f"merge case 'correct': the empty folder of shard {k} was not made again")
                    if not os.path.isfile(os.path.join(out, ".tracetium-recovery", f"{k}.txt")):
                        problems.append(f"merge case 'correct': the hidden folder of shard {k} was not copied")
                    # the artifact gave the file a new time, the merge restores the one of the shard's machine
                    at = os.path.getmtime(os.path.join(out, ".tracetium-recovery", f"{k}.txt"))
                    if abs(at - (TICKS / 10_000_000 - 62_135_596_800)) > 1:
                        problems.append(f"merge case 'correct': the file of shard {k} has the time {at}")
                if "O|X:\\runner0\\out;X:\\runner1\\out" not in res.splitlines():
                    problems.append("merge case 'correct': the shards' own out folders are not returned")
                if "old_name_uninstalled.txt" in files_out:
                    problems.append("merge case 'correct': a shard's old_name_uninstalled.txt was copied")
            print(f"powershell merge case '{name}': {'ok' if len(problems) == before else 'FAILED'}")
        finally:
            shutil.rmtree(root, ignore_errors=True)
    assert len(win) == len(part[0]) + len(part[1])
    return problems


def main(argv):
    steps = load_steps()
    problems = python_part(steps)
    ps = powershell()
    if ps:
        problems += powershell_part(ps, steps)
    else:
        print("test_install_shards: SKIPPED the PowerShell part (no powershell / pwsh on PATH)")
        if "--allow-skip" not in argv:
            problems.append("no PowerShell on PATH - the PowerShell part was not run (pass --allow-skip to accept)")
    for p in problems:
        print("test_install_shards: " + p, file=sys.stderr)
    print("test_install_shards: " + ("FAILED" if problems else "OK"))
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
