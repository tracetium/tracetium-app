#!/usr/bin/env python3
"""drcdiff.py <original drc.json> <saved drc.json> : the tool's own rule check before / after our save

For an edit that leaves every object where it was (saved without a change, or flipped to the other side and
back): the same number of violations per type and the same number of unconnected items.
Prints `EQUAL violations=<n> unconnected=<n>` or `DIFFERENT …`; exit code 1 when different."""
import collections, json, sys


def counts(path):
    d = json.load(open(path, encoding='utf-8'))
    return (collections.Counter(v.get('type', '?') for v in d.get('violations', [])),
            len(d.get('unconnected_items', [])))


a, b = counts(sys.argv[1]), counts(sys.argv[2])
if a == b:
    print(f'EQUAL violations={sum(a[0].values())} unconnected={a[1]}')
    sys.exit(0)
diff = {k: (a[0][k], b[0][k]) for k in set(a[0]) | set(b[0]) if a[0][k] != b[0][k]}
print(f'DIFFERENT per type (original, saved): {diff} unconnected {a[1]} -> {b[1]}')
sys.exit(1)
