"""Patterns of the name and customer-data guards, read from a file OUTSIDE the repository (D-072).

The repository holds no list of personal names, of a listed company or of the local corpus projects – not even
encoded. The guards read them from the file named by the environment variable TR_GUARD_PATTERNS: locally a file kept
in the local workspace, in CI the Actions secret TR_GUARD_PATTERNS written to a temporary file. Without the file, or with a
section the guard needs missing or empty, the guard fails (fail-closed, exit 2) – it never passes by default.

File format: `[section]` headers, then one Python regular expression per line (inline flags such as `(?i)` allowed);
blank lines and lines starting with `#` are skipped. Sections: personal, company, company_bytes, customer.
"""
import os
import re
import sys
from pathlib import Path

ENV = "TR_GUARD_PATTERNS"


def _fail(msg):
    print(f"guard patterns: {msg} – the guard cannot run (fail-closed); set {ENV} to the local pattern file "
          f"(CI: Actions secret {ENV})")
    sys.exit(2)


def parse(text):
    """{section: [pattern text, …]} of a pattern file."""
    out, cur = {}, None
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            cur = line[1:-1].strip().lower()
            out.setdefault(cur, [])
        elif cur is not None:
            out[cur].append(line)
    return out


class Patterns:
    """Compiled patterns of one section; `search` is true when any of them matches."""

    def __init__(self, texts, binary=False):
        self.res = [re.compile(t.encode() if binary else t) for t in texts]

    def search(self, s):
        return any(r.search(s) for r in self.res)


def load(*sections, binary=()):
    """Patterns of the named sections (fails closed when the file or a section is missing / empty)."""
    p = os.environ.get(ENV, "").strip()
    if not p:
        _fail(f"{ENV} is not set")
    f = Path(p)
    if not f.is_file():
        _fail(f"{ENV} names no file")
    try:
        parsed = parse(f.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError) as e:
        _fail(f"the pattern file cannot be read ({type(e).__name__})")
    out = {}
    for s in sections:
        texts = parsed.get(s, [])
        if not texts:
            _fail(f"section [{s}] is missing or empty")
        try:
            out[s] = Patterns(texts, binary=s in binary)
        except re.error as e:
            _fail(f"section [{s}] has an invalid pattern ({e})")
    return out
