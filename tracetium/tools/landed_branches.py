#!/usr/bin/env python3
"""Delete the branches of landed pull requests (job `landed-branches`, after a push to `main` and once a day).

Pull requests are squash-merged by a push to `main`, so GitHub's own "delete the branch after a merge" never runs.
A branch is deleted only when all of this holds; every other branch stays, and those that look finished are listed:
- a closed pull request of this repository had the branch as its head, with exactly the commit the branch has now;
- no open pull request has the branch as its head or as its base;
- `main` has the work: it contains the commit itself, or a commit with `(#<number>)` at the end of its first line that
  names the commit in a `Reviewed-head:` line, or to which merging the branch would add nothing.

A deleted branch comes back with: git fetch origin <commit> && git push origin <commit>:refs/heads/<branch>

usage: landed_branches.py <owner/repo> [--delete]   (in a clone with every branch and the whole history; needs `gh`)
"""
import json
import re
import subprocess
import sys

LANDED = re.compile(r"\(#(\d+)\)$")
KEEP = ("main",)


def git(*args, ok=(0,)):
    """Standard output of a git command; None when it ends with a code that is not in `ok`."""
    r = subprocess.run(["git", *args], capture_output=True, text=True)
    return r.stdout.strip() if r.returncode in ok else None


def landed_commits(main):
    """Pull request number -> its commits on `main`, as (commit, reviewed head or None)."""
    found = {}
    log = git("log", "--format=%H%x00%s%x00%(trailers:key=Reviewed-head,valueonly,separator=%x2C)", main)
    for line in log.splitlines():
        commit, subject, reviewed = line.split("\0")
        if m := LANDED.search(subject):
            found.setdefault(int(m[1]), []).append((commit, reviewed or None))
    return found


def has_the_work(commit, reviewed, tip):
    if reviewed:
        return reviewed == tip
    merged = git("merge-tree", "--write-tree", commit, tip)
    return merged is not None and merged == git("rev-parse", commit + "^{tree}")


def sort_branches(repo, branches, pulls, main):
    """(branches to delete, branches that look finished but stay), both as lists of (branch, commit, reason)."""
    landed = landed_commits(main)
    in_use, closed = set(), {}
    for p in pulls:
        own_head = p["head_repo"] == repo
        if p["state"] == "open":
            in_use.add(p["base"])
            if own_head:
                in_use.add(p["head"])
        elif own_head:
            closed.setdefault(p["head"], []).append(p)
    delete, unclear = [], []
    for name, tip in sorted(branches.items()):
        if name in KEEP or name in in_use or name not in closed:
            continue
        same = [p["number"] for p in closed[name] if p["sha"] == tip]
        if not same:
            unclear.append((name, tip, "has commits that its closed pull request did not have"))
        elif git("merge-base", "--is-ancestor", tip, main) is not None:
            delete.append((name, tip, f"#{same[0]}, contained in main"))
        elif n := next((n for n in same for c, r in landed.get(n, []) if has_the_work(c, r, tip)), None):
            delete.append((name, tip, f"#{n}, squashed into main"))
        else:
            unclear.append((name, tip, f"#{same[0]} is closed, but main does not show its work"))
    return delete, unclear


def read_pulls(repo):
    """Every pull request, open and closed. A failed or cut answer is an error, never a shorter list."""
    pulls, page = [], 1
    while True:
        out = subprocess.run(["gh", "api", f"repos/{repo}/pulls?state=all&sort=created&direction=asc&per_page=100&page={page}"],
                             capture_output=True, text=True, check=True).stdout
        rows = json.loads(out)
        pulls += [{"number": p["number"], "state": p["state"], "head": p["head"]["ref"], "sha": p["head"]["sha"],
                   "head_repo": (p["head"]["repo"] or {}).get("full_name"), "base": p["base"]["ref"]} for p in rows]
        if len(rows) < 100:
            return pulls
        page += 1


def delete_branch(name, tip):
    """Deletes the branch only if it still points to `tip`."""
    ref = "refs/heads/" + name
    return git("push", "-q", f"--force-with-lease={ref}:{tip}", "origin", ":" + ref) is not None


def main():
    repo = sys.argv[1]
    really = "--delete" in sys.argv[2:]
    branches = dict(reversed(line.split(" ", 1)) for line in
                    git("for-each-ref", "--format=%(objectname) %(refname:lstrip=3)", "refs/remotes/origin").splitlines())
    branches.pop("HEAD", None)
    delete, unclear = sort_branches(repo, branches, read_pulls(repo), "refs/remotes/origin/main")
    failed = 0
    for name, tip, reason in delete:
        word = "would delete"
        if really:
            gone = delete_branch(name, tip)
            failed += not gone
            word = "deleted" if gone else "NOT deleted"
        print(f"{word} {name} {tip} ({reason})")
    for name, tip, reason in unclear:
        print(f"kept {name} {tip} ({reason})")
    print(f"{len(branches)} branches, {len(delete)} landed, {failed} not deleted, {len(unclear)} kept to look at")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
