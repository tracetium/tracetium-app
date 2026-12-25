#!/usr/bin/env python3
"""Self-test of landed_branches.py with real git repositories: which branches it deletes and which it must keep.

usage: test_landed_branches.py   (needs git; run in the CI job `lint`)
"""
import os
import subprocess
import tempfile
from pathlib import Path

import landed_branches as lb

REPO = "owner/repo"


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout.strip()


def commit(name, text, message):
    Path(name).write_text(text)
    git("add", name)
    git("commit", "-q", "-m", message)
    return git("rev-parse", "HEAD")


def branch(name, text, base="base"):
    git("checkout", "-q", "-B", name, base)
    return commit(name.replace("/", "-") + ".txt", text, "work")


def squash(name, message):
    """What a batch does: the change of a branch as one commit on main."""
    git("checkout", "-q", "main")
    git("merge", "-q", "--squash", name)
    git("commit", "-q", "-m", message)


def pull(number, head, sha, state="closed", base="main", repo=REPO):
    return {"number": number, "state": state, "head": head, "sha": sha, "head_repo": repo, "base": base}


def main():
    for k, v in {"NAME": "t", "EMAIL": "t@example.com"}.items():
        os.environ[f"GIT_AUTHOR_{k}"] = os.environ[f"GIT_COMMITTER_{k}"] = v
    with tempfile.TemporaryDirectory() as tmp:
        git("init", "-q", "--bare", "-b", "main", f"{tmp}/origin.git")
        git("clone", "-q", f"{tmp}/origin.git", f"{tmp}/work")
        os.chdir(f"{tmp}/work")
        git("checkout", "-q", "-B", "main")
        commit("shared.txt", "one\n", "start")
        git("branch", "base")
        tips = {n: branch(n, n) for n in ("squashed", "rejected", "moved", "stacked-on", "reopened", "no-pull", "fork", "trailer",
                                          "other-trailer", "title-only")}
        for n, number in {"squashed": 1, "moved": 3, "stacked-on": 4, "reopened": 5, "fork": 7}.items():
            squash(n, f"Work (#{number})")
        git("checkout", "-q", "main")
        # solved by hand: the content differs, the commit names what was reviewed
        commit("trailer.txt", "solved another way", f"Work (#8)\n\nReviewed-head: {tips['trailer']}")
        squash("other-trailer", f"Work (#9)\n\nReviewed-head: {tips['squashed']}")
        commit("later.txt", "x", "Follow-up of (#10) in the text")
        # work on top of a landed branch
        git("checkout", "-q", "moved")
        old = tips["moved"]
        tips["moved"] = commit("more.txt", "more", "more")
        # a batch reaches main as the same commit; a new branch without work points to main as well
        tips["batch"] = tips["fresh"] = git("rev-parse", "main")
        git("branch", "batch", "main")
        tips["main"] = commit_on_main = tips["batch"]
        pulls = [
            pull(1, "squashed", tips["squashed"]), pull(2, "rejected", tips["rejected"]), pull(3, "moved", old),
            pull(4, "stacked-on", tips["stacked-on"]), pull(40, "child", "0" * 40, "open", base="stacked-on"),
            pull(5, "reopened", tips["reopened"]), pull(50, "reopened", tips["reopened"], "open"),
            pull(7, "fork", tips["fork"], repo="someone/repo"), pull(8, "trailer", tips["trailer"]),
            pull(9, "other-trailer", tips["other-trailer"]), pull(10, "title-only", tips["title-only"]),
            pull(11, "batch", tips["batch"]), pull(12, "main", commit_on_main), pull(13, "gone", "1" * 40),
        ]
        delete, unclear = lb.sort_branches(REPO, tips, pulls, "main")
        assert [d[0] for d in delete] == ["batch", "squashed", "trailer"], delete
        assert [u[0] for u in unclear] == ["moved", "other-trailer", "rejected", "title-only"], unclear

        # the branch got a new commit between the check and the deletion: it stays
        git("push", "-q", "origin", "squashed", "moved")
        assert lb.delete_branch("squashed", tips["squashed"])
        assert not lb.delete_branch("moved", old)
        assert git("ls-remote", "--heads", "origin").split() == [tips["moved"], "refs/heads/moved"]
        os.chdir("/")
    print("landed_branches.py: ok")


if __name__ == "__main__":
    main()
