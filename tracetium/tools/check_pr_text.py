"""Pull request guard (AGENTS.md hard rule 2): no personal, company or private-project name in the title, the
description or the branch name of a pull request. The other guards read only files and commits, so a name in a
description passed them. The patterns are not in the repository (D-072): they are read from the file named by
TR_GUARD_PATTERNS (tools/guard_patterns.py) and the guard fails without it (exit 2).

The text comes from the event file of the workflow run (GITHUB_EVENT_PATH), never from the command line or the workflow
source, so nothing in a description can be run as a shell command. A finding names the place and the kind of name, not
the name itself; in an Actions run only the number of findings is printed.
Usage: python3 tracetium/tools/check_pr_text.py [event.json]"""
import json
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from guard_patterns import load, report  # noqa: E402

SECTIONS = ("personal", "company", "customer")
patterns = load(*SECTIONS)
event = sys.argv[1] if len(sys.argv) > 1 else os.environ.get("GITHUB_EVENT_PATH", "")
try:
    pr = json.loads(Path(event).read_text(encoding="utf-8"))["pull_request"]
    texts = [("title", pr["title"] or ""), ("branch name", pr["head"]["ref"] or "")]
    texts += [(f"description line {i}", line) for i, line in enumerate((pr["body"] or "").splitlines(), 1)]
except (OSError, ValueError, KeyError, TypeError) as e:
    print(f"pull request text: the event file cannot be read ({type(e).__name__}) – the guard cannot run (fail-closed)")
    sys.exit(2)
hits = [f"PR {place}: {section} name" for place, text in texts for section in SECTIONS if patterns[section].search(text)]
report(hits, 50)
print(f"pull request text: {len(texts)} lines checked; hits={len(hits)}")
sys.exit(1 if hits else 0)
