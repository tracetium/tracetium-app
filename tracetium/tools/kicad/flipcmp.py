#!/usr/bin/env python3
"""flipcmp.py <original.kicad_pcb> <saved.kicad_pcb> : is a footprint flipped by our writer written the way the
other program writes a footprint of that side?

The reference is the ORIGINAL board itself: where it holds the same library footprint on both sides, every such
footprint that our save moved to the other side must now look like one of the original's footprints of that
side - pads (place, angle against the footprint, size, layers, outline of a custom pad) and graphics (points, arcs
with their start / middle / end in that order, layer). The footprint's own place and angle, ids, nets and text
strings are left out; a rectangle and its four-corner polygon count as the same thing (the other program turns
one into the other).
Texts are counted, not required (they are moved by hand, and fields added by a later release of the other program
stay on the front): `texts_equal` = also every text's layer and mirrored state equal, `texts_placed_equal` = also
every text's place, angle and anchor.
Two drawings under one library name (the pads' names / shapes / sizes or the number of graphics per kind and layer
differ – nothing a flip changes) are not twins: such a footprint is counted as `other_drawing` and not compared.
A footprint that was edited by hand on the original board (its pads / graphics differ from every other footprint
of that library name on its own side, three or more there) has no twin on the other side: counted as
`hand_edited`, not as different.
Prints `flipcmp: compared=<n> equal=<n> different=<n> hand_edited=<n> other_drawing=<n> texts_equal=<n>
texts_placed_equal=<n>`;
exit code 1 when different > 0."""
import re, sys, collections

TOK = re.compile(r'\s*(\(|\)|"(?:[^"\\]|\\.)*"|[^\s()]+)')


def parse(s):
    # a writing defect of some 9.0 release (the tool itself loads such a board): `)filter_ratio 0.9)` stands for
    # `)(filter_ratio 0.9)`
    s = re.sub(r'\)filter_ratio ([0-9.]+)\)', r')(filter_ratio \1)', s)
    st = [[]]
    for m in TOK.finditer(s):
        t = m.group(1)
        if t == '(':
            st.append([])
        elif t == ')':
            x = st.pop()
            st[-1].append(x)
        else:
            st[-1].append(t)
    return st[0][0]


def ch(n, name):
    return [c for c in n if isinstance(c, list) and c and c[0] == name]


def one(n, name):
    c = ch(n, name)
    return c[0] if c else None


def num(v):
    r = round(float(v), 4)
    return 0.0 if r == 0 else r


def pt(n):
    return (num(n[1]), num(n[2]))


def ang(n):
    a = one(n, 'at')
    try:
        return float(a[3]) if a and len(a) > 3 else 0.0
    except ValueError:
        return 0.0


def uq(s):
    return s.strip('"')


def layer(n):
    l = one(n, 'layer')
    return uq(l[1]) if l else ''


def shape(c):
    """one graphic list as a comparable value"""
    h = c[0][3:]
    if h == 'line':
        return ('poly', frozenset([pt(one(c, 'start')), pt(one(c, 'end'))]))
    if h == 'rect':
        (x1, y1), (x2, y2) = pt(one(c, 'start')), pt(one(c, 'end'))
        return ('poly', frozenset([(x1, y1), (x1, y2), (x2, y1), (x2, y2)]))
    if h == 'poly':
        return ('poly', frozenset(pt(p) for p in one(c, 'pts')[1:] if isinstance(p, list) and p[0] == 'xy'))
    if h == 'circle':
        return ('circle', pt(one(c, 'center')), pt(one(c, 'end')))
    if h == 'arc':
        return ('arc', pt(one(c, 'start')), pt(one(c, 'mid')), pt(one(c, 'end')))
    return (h,)


def canon(fp):
    A = ang(fp)
    strict, tl, texts = collections.Counter(), collections.Counter(), collections.Counter()
    for c in fp[2:]:
        if not isinstance(c, list):
            continue
        h = c[0]
        if h == 'pad':
            rel = round((ang(c) - A) % 360, 3)
            custom = one(c, 'primitives')
            if not custom:
                rel = rel % 180   # every other pad shape that is flipped here looks the same after a half turn
            prims = tuple(sorted(repr(shape(g)) for g in custom[1:] if isinstance(g, list) and g[0].startswith('gr_'))) if custom else ()
            size = one(c, 'size')
            strict[('pad', uq(c[1]), c[2], c[3], pt(one(c, 'at')), rel, pt(size) if size else None,
                    tuple(sorted(uq(x) for x in (one(c, 'layers') or [0])[1:])), prims)] += 1
        elif h in ('fp_line', 'fp_rect', 'fp_poly', 'fp_circle', 'fp_arc'):
            strict[('g', layer(c)) + shape(c)] += 1
        elif h in ('fp_text', 'property') and one(c, 'at'):
            e = one(c, 'effects')
            j = one(e, 'justify') if e else None
            words = set(j[1:]) if j else set()
            mirror = 'mirror' in words
            key = c[1] if h == 'fp_text' else 'property ' + uq(c[1])
            if key in ('reference', 'value', 'property Reference', 'property Value'):
                key = key.split()[-1].lower()
            tl[(key, layer(c), mirror)] += 1
            rel = round((ang(c) - A) % 360, 3)
            hz = 'left' if 'left' in words else 'right' if 'right' in words else ''
            vt = 'top' if 'top' in words else 'bottom' if 'bottom' in words else ''
            if rel >= 180:   # a half turn = the opposite corner as the anchor
                rel -= 180
                hz = {'left': 'right', 'right': 'left'}.get(hz, '')
                vt = {'top': 'bottom', 'bottom': 'top'}.get(vt, '')
            texts[(key, layer(c), mirror, pt(one(c, 'at')), rel, hz, vt)] += 1
    return strict, tl, texts


def drawing(strict):
    """what a flip cannot change: the pads' names, kinds, shapes and sizes; how many graphics of which kind lie on
    which layer (side letter left out)"""
    sig = collections.Counter()
    for k, n in strict.items():
        if k[0] == 'pad':
            sig[('pad', k[1], k[2], k[3], k[6], len(k[8]))] += n
        else:
            kind = k[2] if k[2] != 'poly' else 'poly%d' % len(k[3])
            sig[('g', k[1][2:] if k[1][:2] in ('F.', 'B.') else k[1], kind)] += n
    return sig


def ident(fp):
    u = one(fp, 'uuid') or one(fp, 'tstamp')
    return uq(u[1]) if u else None


def side(fp):
    return layer(fp)[:1]


def main():
    orig = parse(open(sys.argv[1], encoding='utf-8').read())
    saved = parse(open(sys.argv[2], encoding='utf-8').read())
    by_lib = collections.defaultdict(lambda: {'F': [], 'B': []})
    for fp in ch(orig, 'footprint'):
        by_lib[fp[1]][side(fp)].append(fp)
    saved_by_id = {ident(fp): fp for fp in ch(saved, 'footprint')}
    compared = equal = different = hand = other = texts_equal = texts_placed = 0
    for lib, v in sorted(by_lib.items()):
        if not (v['F'] and v['B']):
            continue
        refs = {s: [canon(fp) for fp in v[s]] for s in 'FB'}
        for s in 'FB':
            for fp in v[s]:
                now = saved_by_id.get(ident(fp))
                if now is None or side(now) == s:
                    continue   # deleted, or not flipped by the save
                strict, tl, texts = canon(now)
                want = [w for w in refs[side(now)] if drawing(w[0]) == drawing(strict)]
                if not want:
                    other += 1
                    continue
                compared += 1
                if any(strict == w[0] for w in want):
                    equal += 1
                    if any(strict == w[0] and tl == w[1] for w in want):
                        texts_equal += 1
                    if any(strict == w[0] and tl == w[1] and texts == w[2] for w in want):
                        texts_placed += 1
                elif len(v[s]) >= 3 and sum(1 for w in refs[s] if w[0] == canon(fp)[0]) == 1:
                    hand += 1
                else:
                    different += 1
                    if '-v' in sys.argv:
                        best = min(want, key=lambda w: sum(((strict - w[0]) + (w[0] - strict)).values()))
                        print('DIFFERENT', lib, ident(fp), 'ours only:', list((strict - best[0]).items())[:3],
                              'theirs only:', list((best[0] - strict).items())[:3])
    print(f'flipcmp: compared={compared} equal={equal} different={different} hand_edited={hand} other_drawing={other} texts_equal={texts_equal} texts_placed_equal={texts_placed}')
    return 1 if different else 0


if __name__ == '__main__':
    sys.exit(main())
