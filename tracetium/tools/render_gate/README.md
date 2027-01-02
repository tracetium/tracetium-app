# render gate – picture compare of a sheet (local tool)

`render_gate.py` compares OUR vector PDF of a schematic sheet (File › Smart PDF: one page = the sheet at true scale)
with a reference PDF of the same sheet written by another program, and prints counts only.

Not part of the application and not run by CI: a developer tool for the machine that holds the reference exports.
Needs `pdftocairo` (poppler), Python 3 with `pypdf`; `Pillow` for the picture diff.

```
python3 render_gate.py compare ours.pdf reference.pdf --label <name> [--json out.json] [--report out.md]
python3 render_gate.py dump file.pdf
python3 selftest.py
```

## What is compared
Both pages become primitive lists in sheet mils (origin top left):

| class | primitive | attributes checked (default tolerance) |
|---|---|---|
| lines | a run of collinear stroke segments of one colour and width; a dashed line is ONE run with its on / gap lengths, whether the file holds single dashes or a dash array | end points (1 mil), width (1 mil), colour (exact, 8 bit), dash: number of dashes and every on / gap length (1 mil) |
| curves | a stroked Bezier chain (arc, circle, ellipse) | bounding box (1 mil), width, colour |
| fills | a filled region | bounding box (1 mil), colour, area (2 %) |
| images | a placed picture | bounding box (1 mil) |
| texts | a text run of the page | string (exact), origin (1 mil), height (2 %), rotation (1°), colour |

Each primitive is paired with the nearest one of the other side (lines / curves / fills / images within 25 mil,
texts of the same string within 50 mil) and counted as `matched`, `differ` (with the attribute; farther than the
position tolerance = `position`), `only-ours` or `only-reference`. Exit code 0 = no difference, 1 = differences,
2 = a file or program is missing.

The picture diff is the coarse net: both pages rendered at 200 dpi into the same pixel frame, blurred by 5 px (a
half-pixel shift is no change), a tile of 100 px counts as changed when more than 2 % of its pixels differ.

## Frame
The reference page is usually fitted into a paper size, with its own x and y scale. Each side has a frame that is
mapped onto the sheet: `--frame-ours page` (default, true scale) and `--frame-reference rect` (default: the largest
axis-aligned rectangle of the page = the sheet area); `extent` or `x0,y0,x1,y1` (page points, y down) when a page
has no such rectangle. `--sheet-mil WxH` gives the sheet size when our side is not at true scale.

## Limits (not checked)
- Glyph shapes and text widths (the picture diff sees them only coarsely); text of a font without a simple
  encoding is counted as "not decoded" and left out.
- Clipping, transparency, line caps and joins; the order in which objects are drawn.
- A curve is compared by its box, not point by point.
- `--details` writes the single primitives with their text strings: keep that file where the document may be.

## Self-test
`selftest.py` writes two synthetic pages of the same picture the way two different producers would (true scale
with single dashes / fitted into A4 with a dash array, a split solid line, `re` rectangles) – all `matched` – and
then breaks one look at a time: dash drawn solid, width, position, fill colour, text height, a moved picture, a
missing object, an extra block. Every case has to be reported in its class with its attribute.

## Local nightly (`nightly.sh`, `nightly.py`)
The nightly runs the sheet and board inventory of a local corpus (two static test binaries built from test sources
that stay on the machine with the corpus) and compares the counts with a stored baseline; nothing else leaves the run
than counts. RED when a row has a silent object the baseline does not list as known (pattern + reason), a known silent
row grows, a row has more placeholders or fewer drawn objects, a row with any object disappears, more files are unreadable,
or an inventory output stops before its end (every total row and the `test result:` line; a failed test has both). Rows that got better are listed; a new baseline is stored on purpose, never by the nightly itself.

```
TR_GATE_CORPUS=<corpus> TR_GATE_CORPUS_VAR=<variable the binaries read> TR_GATE_SHEET_BIN=<bin> TR_GATE_BOARD_BIN=<bin> TR_GATE_BASELINE=BASELINE.json \
  TR_GATE_OUT=<dir> [TR_GATE_STATUS=STATUS.md] [TR_GATE_INJECT=<row key>] sh nightly.sh
python3 nightly.py baseline --sheet sheet_counts.txt --board board_counts.txt --out BASELINE.json \
  --known-silent 'board/3D body/*=<reason>' [--from OLD_BASELINE.json]
python3 nightly_selftest.py
```
Row keys: `sheet/sheet/record <n>`, `sheet/library/record <n>`, `board/<kind>/<layer>`. `TR_GATE_INJECT` adds one
silent object to a row (dry run of the RED path). Exit codes 0 GREEN, 1 RED, 2 an input is missing or has no rows.
