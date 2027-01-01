# Test fixtures – origin and licence

Everything in this folder was written for the Tracetium tests; nothing comes from a third-party project.
Licence: MIT OR Apache-2.0, like the rest of the repository.

| Folder | What | How it was made |
|---|---|---|
| `demo7/` | two-sheet synthetic project (voltage divider + a child sheet), format version 20230121 (the 7.0 dialect: several lists per line, bare uuids) | written by hand (generator script in the feature notes) |
| `demo10/` | the same project in format version 20260306 (the 10.0 dialect: one list per line, tab indent, quoted uuids) | `demo7/` passed through the other program's command-line tool 10.0.6 (`sch upgrade --force`), run as a black box |
| `probe/` | connectivity probe: nine small cases A–I on one sheet (wire end on the middle of a wire, pin end on the middle of a wire, label on the middle of a wire, crossing with and without a junction, two pin ends on one point, labels on bare pin ends, T with a junction, overlapping collinear wires) | written by hand |
| `busprobe/` | bus probe: a root sheet and six child sheets – bus `A[0..3]` on a sheet pin `B[0..3]`, bus `C[0..3]` on a pin `C[2..3]`, two differently named pins on an unlabelled bus, a group bus `G{X Y}`, a plain same-named bus | written by hand |
| `inst7/` | `demo7/` with the child sheet placed TWICE: a second sheet symbol "Load2" on the root sheet (its pin on a wire labelled VOUT), and two stored placements per symbol of `load.kicad_sch` (R4 / #PWR02 under "Load", R5 / #PWR03 under "Load2") | written by a generator script from `demo7/` (in the feature notes) |
| `inst10/` | the same project in format version 20260306 | both files of `inst7/` passed through the other program's command-line tool 10.0.6 (`sch upgrade --force`), run as a black box |
| `rules.kicad_dru` | design-rule file with comment lines | written by hand |
| `rules_probe/` | clearance probe for the net classes of a project file: one board with six pairs of parallel tracks at known gaps (nets of three classes, copper without a net) and two project files that differ in the board's minimum clearance (0.1 mm, 0.6 mm); `min01_b03.kicad_pro` = `min01.kicad_pro` after this crate's writer set the clearance of class B from 0.2 to 0.3 mm (one value span) | written by a generator script (in the feature notes); the third file by `rules_write::patch` |
| `rules_probe2/` | probe for the board constraints of a project file other than clearance: a track under the minimum width, vias with a small diameter / hole / annular ring, two vias with their holes too close, a track and a via too close to the outline, and one passing case beside each | written by a generator script (in the feature notes) |
| `board9/` | the synthetic board of `board7/` in format version 20241229 (the 9.0 dialect: one list per line, quoted ids, nets by number) | written by a generator script from `board10/` (in the feature notes): the version lines, a numbered net table and numbered net lists, the 10.0-only setup lists taken out; the 9.0.8 tool loads it (rule check 10 findings + 4 unconnected, the same numbers as the 10.0.6 tool on `board10/`) |
| `board10/` | the same board in format version 20260206 (the 10.0 dialect: nets by NAME inside the lists, no net table) | `board7/board.kicad_pcb` passed through the other program's command-line tool 10.0.6 (`pcb upgrade --force`), run as a black box |
| `stackup/` | `board.kicad_pcb`: an empty four-layer board with a layer stack-up (a dielectric of two plies, a locked thickness, a ply without values, unequal copper, solder masks); `job_stackup.json`: the `MaterialStackup` list of the job file the tool makes from it | the board written by hand from the published format documentation; the tool 7.0.11, run as a black box, loads it and saves the layer lists unchanged, except that it writes FR4 / 4.5 / 0.02 into the first ply of `dielectric 3`, which has no values; the list is its own output (it states names, materials and dielectric values, no thicknesses) |
| `rule_areas/` | two boards with rule areas: `kinds` (each restriction alone and all together, layers, blind vias, a hole in an area, areas in footprints), `edges` (objects 200–700 nm inside an area, a round area, a fill older than the areas in it); beside each a `.txt` with what the other program reports | built by a generator script (in the feature notes) through the other program's scripting interface 7.0.11 and saved by it; the `.txt` holds the `items_not_allowed` lines of its rule check of that file, run as a black box, sorted, without positions |
| `libfp/` | three footprint library files read on their own (`tests/lib_file.rs`): `C_0603_v7` (format 20221018, the 7.0 dialect), `SOIC-8_v9` (20241229, one list per line; pin 1 at file y −1.905 proves the Y flip; a 3D model line), `Conn_THT_v10` (20260206: plated round hole, plated slot, unplated mounting hole, a footprint-wide mask margin, a 3D model line) | written by hand from the published format documentation; not loaded in the other program (UNPROVEN that it reads them unchanged) |

Reference results (command-line tool run as a black box, 7.0.11 and 10.0.6): 4 components R1–R4; nets
`/VOUT` = R1.2 R2.1 R3.1 R4.1, `GND` = R2.2 R3.2 R4.2, `VIN` = R1.1; electrical rule check 13 findings in both formats
(power_pin_not_driven 1, isolated_pin_label 1, footprint_link_issues 4, lib_symbol_issues 6, no_connect_dangling 1).

Repeated-sheet reference (`inst7/`, command-line tool 10.0.6, black box): 5 components R1–R5; nets `/VOUT` = R1.2 R2.1
R3.1 R4.1 R5.1, `GND` = R2.2 R3.2 R4.2 R5.2, `VIN` = R1.1; electrical rule check 13 findings (the same five kinds as
`demo7/`), sheets `/`, `/Load/`, `/Load2/`. When the tool saves `load.kicad_sch` (`sch upgrade --force` on the child
alone) the symbol's `Reference` property becomes the reference of the placement listed FIRST in the file (a property
changed to `RX` came back as `R4`; with the two `(path …)` lists swapped it came back as the first listed one again)
and the lists are written sorted by path – the property is a copy, the placements are the truth. The file the
installed application saved after R5 was renamed to R9 in the second placement (one changed line): components R1–R4
and R9, `/VOUT` = … R4.1 R9.1, `GND` = … R4.2 R9.2, rule check 13 findings of the same kinds.

Sheet-pin reference (`tests/sheet_pins.rs` writes these files from `demo7/` and `demo10/` when `TR_KICAD_DUMP` names
a folder; command-line tool 10.0.6, black box – all ten files load): the pin IN slid two grid steps down with its wire
– netlist and rule check as the original (13 findings); the pin deleted – `/VOUT` = R1.2 R2.1 R3.1 (the child's R4 is
cut off), 16 findings; a second pin OUT2 added – the original netlist, 15 findings (the two new ones: the pin has no
label in the child sheet, and is not connected); the pin put on the right side / the symbol made wider – the wire no
longer ends on the pin, R4 cut off. How the tool reads a pin's side: from the ANGLE of its `(at x y angle)` – a pin
written at angle 0 away from the right edge is moved onto the right edge when the tool saves the sheet, 180 onto the
left edge, 270 onto the bottom edge, 90 stays on the top edge; the side word of the pin's text is kept as written.
Shipped 10.0 projects (814 sheet pins): left edge = 180 + `left`, right edge = 0 + `right`, bottom = 270 + `left`; no
pin on a top edge among them.

Probe reference (command-line tool 10.0.6, black box): connected pairs are C (`RC1.1 RC2.1`), D (`RD1.1 RD2.1`),
F (`RF1.2 RF2.1`), G (`RG1.1 RG2.1`), H (`RH1.1 RH2.1`); NOT connected are A (wire end on the middle of a wire),
B (pin end on the middle of a wire), E (crossing without a junction), I (overlapping collinear wires). The 7.0.11
tool reports C, F and G only: it does not let a junction on the middle of a wire join it (its editor splits such
wires when it loads a sheet, so files it writes do not contain the case).

Bus probe reference (7.0.11 and 10.0.6 agree): `A0` = RP0.1 RQ0.1, `A1` = RP1.1 RQ1.1 (pin `B[0..3]` pairs with the
bus by position), `C0` = RS2.1 RT0.1 and the child's C3 with the parent's C1 (pin `C[2..3]` on bus `C[0..3]`: by
position, not by name – the parent's own `C2` stays alone), `D0` = RD0.1 RE0.1, `D1` = RD1.1 RE1.1, `G.X` = RG0.1
RH0.1, `G.Y` = RG1.1 RH1.1, `H0` = RK0.1 RL0.1, `H1` = RK1.1 RL1.1.

The installed-app test (`tools/install_steps.json`, step `kicad_sch`) writes `demo7/` again as its own fixture
lines (pure ASCII: the `µ` of the title block comment is a `u` there) plus a six-line `demo.kicad_pro`; the SHA-256
values in `install_test.sh` / `install_test.ps1` are those of that text.

| Folder | What | How it was made |
|---|---|---|
| `board7/` | synthetic two-layer board, format version 20221018: resistor on the front (at 90°) and on the back (at 180°), a pin header at −90°, a footprint with an unplated and a plated slot at 30°, tracks, an arc, a via, an unfilled zone, an outline of four lines + a corner arc with a round cut-out, texts; `saved_by_app.kicad_pro` = the hand-written project file of the installed-app sample (classes Default / pwr) after the application saved it with the clearance and the track width of class pwr set to 0.7 mm | written by hand; the project file saved by the application's own File › Save |

Board reference (command-line tool 7.0.11 position + drill files, 10.0.6 IPC-D-356 netlist, black box):
position file `R2 10k R_0603 120 −60 180 bottom`, `J1 IN PinHeader_1x02 102.54 −57.46 −90 top`,
`R1 10k R_0603 110 −60 90 top` (H1 is marked "not in position files"); plated holes 0.4 at (118, −64),
1.0 at (100, −57.46) and (102.54, −57.46), slot 0.8 from (128.93, −66.807) to (129.73, −68.193); unplated slot 1.2
from (124.221, −70.45) to (125.779, −69.55); pads → nets R1.1 VIN, R1.2 /VOUT, R2.1 /VOUT, R2.2 GND, J1.1 VIN,
J1.2 GND, H1.1 GND. The installed-app test step `kicad_pcb` writes this board again as its own fixture lines.

Writer reference (`sch_write`, examples `kicad_schedit` + the command-line tool as a black box, run R20261113T1649):
the demo projects of the other program were edited through the model, saved by the patch writer, loaded by the
tool of the same release and its netlist export compared with the expected one –
7.0.11 (19 projects): no edit → 0 lines changed, every file byte for byte; every object moved one grid step →
netlist equal 19/19 (15 626 lists patched); every value changed 19/19 (991); every reference changed 19/19 (one
sheet used twice refused, as designed); every no-connect deleted 19/19; a new label + junction per sheet 19/19.
10.0.6 (35 projects, formats 6.0 … 10.0): no edit 35/35 with the rule check (`sch erc`) equal 35/35; everything
moved → netlist equal 35/35 (103 039 lists), rule check equal 34/35 (the one difference: a directive label, a kind
the model does not hold yet, stayed where it was while its wire moved); values 35/35 (4 544); references 35/35
(14 sheets used several times refused); deletions 35/35; new objects 35/35.
The sheet saved by the installed-app step `kicad_sch` (R4 dragged with its wires): netlist 4 components / 3 nets
equal to the original in 7.0.11 and 10.0.6, rule check 13 findings of the same types in 10.0.6.

Board writer reference (`pcb_write`, examples `kicad_pcbedit` + `kicad_pcbcmp`, the command-line tool as a black
box, run R20261113T1649): every demo board edited with the editor's own operations, saved by the patch writer and
loaded by the tool; its position, drill and (10.0) IPC-D-356 exports of the SAVED board equal the saved board as
this crate reads it, and its position file shows the expected change –
7.0.11 (14 boards): no edit 14/14 byte for byte; every footprint, track, arc and via moved by (1, 0.5) mm 14/14
(17 024 lists, one line each); every footprint a quarter turn 14/14 (773 footprints, 7 222 lines: the footprint's
angle + its pads' and texts' angles); every via deleted 14/14 (1 260); a new track + via + one new value 14/14.
10.0.6 (19 boards, formats 20241030 … 20260206): no edit 19/19; moved 19/19 (85 011 lists); turned 19/19 (4 223
footprints); vias deleted 19/19 (10 342); new track + via + value 19/19.
The board saved by the installed-app step `kicad_pcb` (the via dragged 2 mm with the router, its tracks following):
design rule check of 10.0.6 equal to the original per type (10 findings, 4 unconnected items), the via in the
drill file of 7.0.11 at (118, −66).

Flip reference (a footprint moved to the other side of the board, `pcb_write::flip_footprint`; run R20261114T1444,
`tools/kicad/blackbox.sh` board modes `flip` and `flipback`, the command-line tool as a black box). How the other
program stores a footprint of the back was measured on its demo boards that hold one library footprint on both
sides: the children's y negated, `F.*` ↔ `B.*`, a pad turned by p against its footprint turned by −p, an arc's
start and end swapped, texts with `(justify … mirror)` at 180° minus their angle against the footprint.
7.0.11 (14 boards): every footprint the writer takes flipped – 763 (10 refused by name: a hole off the pad's
middle, a zone / dimension inside the footprint) – the tool loads every saved board, its position file is the
original with the side swapped and the angle 180° − angle, 14/14; of the flipped footprints with a twin on the
other side of the original board 195/195 are written like the twin (`flipcmp.py`); flipped back in a second
session 14/14 give the original position file; the 10.0.6 tool re-saves all 14 flipped boards (`pcb upgrade`).
10.0.6 (19 boards): 4 198 footprints flipped (25 refused by name), 19/19; twins 2 504/2 506 (the two others are
twins edited by hand on the original board, counted apart); `pcb upgrade` 19/19; flipped back 19/19 with the
tool's design rule check equal to the original per type and in the number of unconnected items (19/19; also for
the unedited save, 19/19 – the saved board is checked in a copy of the original's surroundings).
Same run, board mode `moveback` (every footprint, track, track arc and via moved, saved, read again and moved
back): 7.0.11 14/14 and 10.0.6 19/19 files are the original byte for byte (17 024 and 85 011 objects), the rule
check of 10.0.6 equal 19/19; the 10.0.6 tool re-saves the saved board of every mode (`pcb upgrade`, 19/19 each)
and the saved root sheet of the modes none and back (`sch upgrade`, 35/35 each).
8.0.8 (15 boards, the tool's own rule checks now run – the script used to ask `pcb drc --help`, which fails there):
flip 15/15 (1 072 footprints, 10 refused by name, twins 201/201); unedited save, moveback (15 files byte for byte)
and flipback: rule check equal 15/15 each; sheets saved unedited / moved / moved and back: electrical check equal
30/30 each. 9.0.8 (20 boards): flip 20/20 (2 876 footprints, 15 refused by name, twins 1 393/1 393); unedited
save, moveback (20 files byte for byte) and flipback: rule check equal 20/20 each. One 9.0.8 demo board holds the
writing defect `(curved_edges no)filter_ratio 0.9)` (349 times; both tool releases load it): read since
`sexpr::glued_keyword`. One 9.0.8 demo sheet gives another netlist in the 9.0.8 tool than in the 10.0.6 tool (the
same file; a bus member across sheets is three nets or one) – this crate reads it as 10.0.6 does.
The synthetic boards of `tests/save_board.rs` (this fixture with all four footprints flipped; a small board of the
newer dialect with a custom pad, an arc and a cached text outline) load in 10.0.6; the custom pad of the second one
is at 49.7 mm instead of 50.3 mm (footprint at 50) and on the other access side in the IPC-D-356 netlist.
The installed-app step `kicad_flip` writes this board with R1 on the back and R2 on the front.

Rules probe reference (command-line tool 10.0.6, black box, `pcb drc --severity-all`): with the 0.1 mm minimum
3 clearance violations – A1–D1 (class A 0.5 mm, actual 0.4), D2–B3 and no net–B4 (default class 0.3 mm, actual 0.25);
with the 0.6 mm minimum 5 – those three, B1–B2 (0.25) and B1–B5 (0.55), each named "board minimum clearance". The two
tracks without a net (0.25 mm apart) are reported in neither run. `tests/rules.rs` asserts the same pairs from the
project's own check.

Board graphics / zones reference (Q-120 part 4; `tests/save_board_gfx.rs` writes its saved boards when `TR_KICAD_DUMP`
names a folder – 31 files: new graphics of every kind with and without lists to copy, a 6.0-form file, edited arcs /
texts, zones edited / on two layers / new, in the dialects of `board7/`, `board9/`, `board10/`). Black box, run
R20261117T1223: every file loads in every release of the tool that reads its format (gerber export of all layers:
7.0.11, 8.0.8, 9.0.8, 10.0.6 – 74 loads of 74), and the 10.0.6 tool's own re-save of each (`pcb upgrade --force`), read
again by this crate's reader, shows the saved board (`examples/kicad_pcbsame`: 31 of 31) – every new line, arc,
circle, text, filled shape, track arc and zone was understood as it was meant. MEASURED on the way: (1) a zone's
copper comes from its `filled_polygon` lists alone (7.0.11 gerber of a shipped demo board: without them no zone
copper; the word `yes` behind `fill` changes nothing by itself); the tool's own unfilled zones carry no `yes`.
(2) 10.0.6 writes a segment / via without a net as `(net "")`, a ZONE without a net with no `(net …)` list at all, a
zone with a net as `(net "name")` first in the list and no `net_name`. (3) The fill word of a graphic: `solid` /
`none` in the shipped 8.0 boards (format 20240108), `yes` / `no` in the shipped 9.0 boards (20241229) and in 10.0.
(4) 9.0.8 does not load a board with the 10.0 forms `(tenting (front yes) (back yes))` or
`(duplicate_pad_numbers_are_jumpers …)`. (5) 10.0.6 gives a track that ends on a pad of ANOTHER net the pad's net
when it converts numbered nets to names (the fixture's track from R1 pad 1 with the track arc removed) – a test
that removes the track arc must not expect that track's net to survive the tool's re-save.

Library footprints reference (Q-120 part 5; black box, run R20261121T0853, optimized examples). Board mode `library`
of `tools/kicad/blackbox.sh`: every footprint of a demo board whose library file the project's `fp-lib-table`
resolves is placed once more from that FILE beside its original, the board is saved, the tool loads it and its
position / drill / IPC-D-356 files must list every copy beside its original with the original's pads and holes.
7.0.11: 14 boards of 14, 84 footprints placed (15 library files refused: written by release 5); 8.0.8: 15 of 15, 116
placed (13 refused, the same reason); 9.0.8: 20 of 20, 2 419 placed; 10.0.6: 19 of 19, 2 358 placed, and the tool's
own re-save of the saved board (`pcb upgrade`), read by this crate, shows the saved board 18 of 18 (the 19th is not
compared: the tool's re-save of its ORIGINAL already differs for this reader). `examples/kicad_fpcmp` (our list from
the library against the tool's own list of the same footprint on the board): 9.0.8 19 boards, 2 419 footprints with a
library file – 2 077 the same pads, 341 the same copper (a pad of the back side: the turn spelled half a turn apart),
1 differs (a demo board whose pad IS another pad than its library's); 10.0.6 16 boards, 2 358 – 2 097 + 258, and 3
whose board pad stands a nanometre off the library's place (the board says 0.509999 / 0.649999 where the library and
the twins on the same board say 0.51 / 0.65: the board's own rounding); every board saved (19 of 19, 16 of 16).
An OLDER library in a newer board (the 9.0 demo projects with the library files of the 8.0 package put in place of
their own – formats 20210126 … 20240108; for 10.0 the boards first re-saved by the 10.0.6 tool): 9.0.8 10 boards of
10, 10.0.6 10 of 10 with the re-save showing the saved board 10 of 10; 618 footprints placed each, 53 refused (release
5 files and arcs given by an angle, next sentence). MEASURED on the way:
(1) An arc given by centre, end and angle (`(fp_arc (start …) (end …) (angle …))`, library files of format 20210126;
every library file from 20220427 on gives start, middle and end): 7.0.11 and 8.0.8 load a board that holds one (the
8.0 demo package ships such libraries beside its boards), 9.0.8 and 10.0.6 load NO board that holds one – also not a
board whose format line is 20240108; with the arc lists removed the same board loads. `pcb_lib::board_list` refuses
such a file for a board of release 9.0 or newer.
(2) A board footprint may carry `exclude_from_pos_files` where its library file does not (three demo boards): the
copy from the library is in the tool's position file, the original is not – `posdiff.py` takes the original from the
board's own text then.
(3) The 10.0.6 re-save sorts the pads of a footprint: two holes without a name changed places in the list.
`pcb_write::shows` takes the pads of one name by place (`tests/save_board.rs`).
(4) One demo board of 9.0 / 10.0 holds its footprint lists at the line start (no indentation); a list from a library
is written one level deeper there than its neighbours. The tools load it; not changed.
The saved boards of `tests/lib_footprint.rs` and of tr-ui `tests/app/eco_kicad.rs` (`TR_KICAD_DUMP`): the 7.0-dialect
boards (`library_board7`, `eco_swap`) load in 7.0.11, 8.0.8, 9.0.8 and 10.0.6, `library_board9` in 9.0.8 and 10.0.6,
`library_board10` in 10.0.6 – the position files list C7 / C8 / C9 (and R2 as `R_0805` on the back, R3, R4) at the
places, sides and angles the tests ask for, pads, holes and IPC-D-356 rows equal this reader's (0 problems each), and
the pad nets of `eco_swap` are the tool's own netlist of the two sheets (`sch export netlist`, 8 pins of 8, the same
in all four releases). The 10.0.6 re-save shows the three `library_board` files as saved; of `eco_swap` it shows
everything but the net of two tracks: the change order moved R1 pad 1 from VIN to /VOUT and left the old track on it
(copper is never re-netted by a change order), and the tool gives a track that ends on a pad of another net the
pad's net when it re-saves – fact (5) of the paragraph above, not a difference of the saved file.

Fields of a symbol (`tests/it/field_edits.rs`, `TR_KICAD_DUMP`; black box, 7.0.11): the saved root sheets of `demo7`
and `inst7` with a new hidden field `MPN` = `RC-10k` on R1 and with that field renamed to `Part "No"` load; the tool's
netlist (`sch export netlist --format kicadsexpr`) of each equals the netlist of the original project line for line
(date and source path apart) but for the new field, listed in `(fields …)` and as a `(property …)` of R1 with the
name and value saved. The 10.0 sheets (`demo10`, `inst10`) were not run: UNPROVEN in that release.
