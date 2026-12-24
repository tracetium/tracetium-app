#!/usr/bin/env python3
"""Groups of the ui-script steps of tools/install_steps.json that must run in one worker (QUEUE Q-313 step 1).

install_test.sh runs every step in a row today. To run them in N workers later, steps that share a folder or file under
the out dir must stay together and keep their install_steps.json order. A group is a connected component of steps that
touch the same declared resource (first path component under the out dir):
  project, fresh folders, config_dir, legacy_config_dir, copy_after from / to, fixture paths, patch paths, report,
  uses (reports of earlier steps whose effect on the shared settings the step needs, e.g. Recent Projects),
  and the fixed helper files of the Linux hooks (hook_<script> in install_test.sh).
A project that a step opens but does not write fresh is therefore in the group of the step that writes it.
The group id is the index (0-based, install_steps.json order) of the group's first step - it depends only on the file.

Output: one line per step, in install_steps.json order: `<step index>|<script>|<group id>`.
--shards N (Q-333, desktop.yml runs install_test.ps1 in 2 shards on two machines): a 4th column, the shard of the step
  (-1 = a "linux" step, which install_test.ps1 never runs): groups by their number of Windows steps, largest first (ties:
  lower group id), each to the shard with the fewest steps so far (ties: lower shard). install_shards.ps1 ports this.
--check (exit 1 on a problem, summary on stderr):
  - a step opens a project that no step writes (fresh, fixture, copy_after target) at or before it,
  - a step uses a report that no earlier step writes,
  - a step uses the pre-loop folders of install_test.sh (sample, export_design),
  - a resource ends up in two groups, or two groupings of the same file differ (not deterministic),
  - the 2-shard split of the Windows steps is not a partition of whole groups (a step in no shard or in two, a group
    split across shards).
Usage: install_step_groups.py [--check] [--shards N] [<install_steps.json>]   (default: next to this file)
"""
import json
import os
import sys

# files and folders the hook_<script> functions of install_test.sh write under the out dir
HOOK_RESOURCES = {
    "nodialog": {"fakebin", "nobus", "zenity_called.txt"},
    "openfolder": {"fakebin_of", "openfolder_helper_called.txt", "openfolder_bus.txt", "openfolder_bus.log"},
}
# written by install_test.sh before the step loop; no step may write or read them
PRELOOP = {"sample", "export_design"}


def top(path):
    return path.replace("\\", "/").split("/")[0]


def written(step):
    """Resources a step creates before its ui-script runs or after it (copy_after target)."""
    w = set(step.get("fresh") or [])
    w |= {top(f["path"]) for f in step.get("fixtures") or []}
    if step.get("copy_after"):
        w.add(top(step["copy_after"][1]))
    return w


def resources(step):
    r = written(step)
    for key in ("project", "config_dir", "legacy_config_dir", "documents_dir"):
        if step.get(key):
            r.add(step[key])
    if step.get("copy_after"):
        r.add(top(step["copy_after"][0]))
    r |= {top(p["path"]) for p in step.get("patch") or []}
    r |= set(step.get("uses") or [])
    r.add(step["report"])
    r.add("run_" + os.path.splitext(step["report"])[0] + ".log")
    r |= HOOK_RESOURCES.get(step["script"], set())
    return r


def groups(steps):
    """Group id (index of the group's first step) for every step, in step order."""
    parent = list(range(len(steps)))

    def find(i):
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    owner = {}
    for i, s in enumerate(steps):
        for r in sorted(resources(s)):
            if r in owner:
                a, b = find(owner[r]), find(i)
                parent[max(a, b)] = min(a, b)
            else:
                owner[r] = i
    return [find(i) for i in range(len(steps))]


def shards(steps, ids, n):
    """Shard (0..n-1) of every step for install_test.ps1 -Shards n; -1 for a "linux" step (never run on Windows)."""
    size = {}
    for i, s in enumerate(steps):
        if s.get("platform") != "linux":
            size[ids[i]] = size.get(ids[i], 0) + 1
    load = [0] * n
    shard_of = {}
    for g in sorted(size, key=lambda g: (-size[g], g)):
        best = min(range(n), key=lambda k: (load[k], k))
        shard_of[g] = best
        load[best] += size[g]
    return [-1 if s.get("platform") == "linux" else shard_of[ids[i]] for i, s in enumerate(steps)]


def shard_problems(steps, ids, sh, n):
    """Problems of a shard split: every Windows step in exactly one shard 0..n-1, every group in one shard."""
    problems = []
    group_shard = {}
    for i, s in enumerate(steps):
        k = sh[i]
        if s.get("platform") == "linux":
            if k != -1:
                problems.append(f"Linux-only step {i} '{s['script']}' is in shard {k}")
            continue
        if not (isinstance(k, int) and 0 <= k < n):
            problems.append(f"step {i} '{s['script']}' is in no shard of {n} (got {k})")
            continue
        if group_shard.setdefault(ids[i], k) != k:
            problems.append(f"group {ids[i]} is split across shards {group_shard[ids[i]]} and {k} (step {i} '{s['script']}')")
    return problems


def check(steps, ids):
    problems = []
    seen = set()
    reports = set()
    for i, s in enumerate(steps):
        for u in s.get("uses") or []:
            if u not in reports:
                problems.append(f"step {i} '{s['script']}' uses '{u}', which no earlier step writes")
        reports.add(s["report"])
        seen |= written(s)
        p = s.get("project")
        if p and p not in seen:
            problems.append(f"step {i} '{s['script']}' opens project '{p}' that no step writes at or before it")
        for r in sorted(resources(s) & PRELOOP):
            problems.append(f"step {i} '{s['script']}' uses '{r}', which install_test.sh writes before the step loop")
    where = {}
    for i, s in enumerate(steps):
        for r in resources(s):
            where.setdefault(r, set()).add(ids[i])
    for r in sorted(r for r, g in where.items() if len(g) > 1):
        problems.append(f"resource '{r}' is in groups {sorted(where[r])}")
    if groups(list(steps)) != ids:
        problems.append("two groupings of the same file differ")
    for i, g in enumerate(ids):
        if g > i or ids[g] != g:
            problems.append(f"step {i} '{steps[i]['script']}': group id {g} is not the index of its group's first step")
    problems += shard_problems(steps, ids, shards(steps, ids, 2), 2)
    return problems


def main(argv):
    do_check = "--check" in argv
    rest = [a for a in argv if a != "--check"]
    n_shards = 0
    if "--shards" in rest:
        at = rest.index("--shards")
        n_shards = int(rest[at + 1])
        if n_shards < 1:
            print("install_step_groups: --shards needs a number >= 1", file=sys.stderr)
            return 2
        del rest[at:at + 2]
    path = rest[0] if rest else os.path.join(os.path.dirname(os.path.abspath(__file__)), "install_steps.json")
    with open(path, encoding="utf-8") as h:
        steps = json.load(h)["steps"]
    ids = groups(steps)
    sh = shards(steps, ids, n_shards) if n_shards else None
    for i, s in enumerate(steps):
        print(f"{i}|{s['script']}|{ids[i]}" + (f"|{sh[i]}" if sh else ""))
    if not do_check:
        return 0
    problems = check(steps, ids)
    sizes = {}
    for g in ids:
        sizes[g] = sizes.get(g, 0) + 1
    multi = sorted(g for g, n in sizes.items() if n > 1)
    print(f"install_step_groups: {len(steps)} steps, {len(sizes)} groups, largest {max(sizes.values(), default=0)} steps",
          file=sys.stderr)
    for g in multi:
        print(f"  group {g}: " + " ".join(steps[i]["script"] for i, x in enumerate(ids) if x == g), file=sys.stderr)
    sh2 = shards(steps, ids, 2)
    print("install_step_groups: 2 shards (install_test.ps1 -Shards 2): "
          + ", ".join(f"shard {k} {sh2.count(k)} steps" for k in range(2)), file=sys.stderr)
    for p in problems:
        print("install_step_groups: " + p, file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
