# Assembly file (`.TrMbd`) – format version 1

Status: the document model, the reader and the writer exist (`tr-model`: `our_id`, `assembly`, `assembly_file`),
with undo / redo of the edits (`tr-edit`). The application creates, opens, edits and saves the file (see "In the
application" below) – the Assembly menu, the Add Board Project window and the Projects panel included. Three
installed-application tests run these steps: `mbnew` (new assembly, two board entries, undo / redo, save, reopen),
`mbconnect` (Import Connectors, Connect Direct on two selected connectors, the pin map changed in its pick
lists, undo / redo, save, reopen with the same pairs) and `mbcheck` (Check Assembly on a prepared assembly with
exactly one finding of each kind, read from Messages row by row; the files are only read).

The block view (boards as blocks, connectors as ports, connections as lines) exists in the model only: the
stored block place, its undo step and the computed layout (`tr-model`: `assembly_view`; see "Block view"). The
window does not draw it yet – UNPROVEN in the application.

An assembly describes a system of several boards. It is a small text file of our own format that only
**references** board projects in their own formats (`.PrjPcb`, `.kicad_pro`); those projects are read, never
written. The assembly stores which boards take part and where they sit, which connectors of those boards are
used, and which connectors are joined, pin by pin. Nets, pin names and net names are **not** stored: they are
read from the boards every time.

## Stable IDs

Every object has an ID of the form `<kind>_<32 lowercase hex digits>` (128 random bits):

| prefix | object |
|---|---|
| `asm` | the assembly document |
| `brd` | a board entry |
| `con` | a reference to a connector on a board |
| `cnx` | a connection |
| `hin` | a harness of the assembly (refers to a harness file) |
| `mpt` | a mechanical part |
| `mcn` | a connector of a mechanical part |

- An ID is made once, when the object is created, and never changes – not by editing, moving, undo / redo,
  saving, reloading or reordering the file. A copy of an object gets a new ID.
- IDs are random, not counted, so two branches of one file can be merged without renumbering.
- The form cannot be confused with the IDs of imported files (8 upper case letters, dashed UUIDs) or with
  plain numbers; the reader accepts nothing else in an ID field, and only the kind the field requires.

## Canonical text

The file is one JSON object, always written the same way, so equal documents give equal bytes and a change
shows as a small difference in version control:

- UTF-8 without a byte order mark, LF line ends, 2 spaces of indent, a final newline;
- keys in the fixed order shown below (the optional `block` of a board entry comes last in its entry);
- `boards`, `connectors`, `connections` sorted by ID;
- `pins` and `pin_map` in pin order: runs of digits compare as numbers (`2` before `10`, `A2` before `A10`),
  everything else byte by byte;
- lists of plain values on one line, lists of objects and of pairs one entry per line;
- only integers – a number with a fraction or an exponent is never written and never accepted.

```json
{
  "format": "tracetium-assembly",
  "version": 1,
  "id": "asm_e65f073cd213517948802a2f667f2a6e",
  "name": "Demo",
  "boards": [
    {
      "id": "brd_762d5772c5427ff8eb27dbc93914dae5",
      "designator": "MB1",
      "project": "main/Main.PrjPcb",
      "board": "Main.PcbDoc",
      "transform": {
        "origin": [0, 0, 2000000000],
        "rotation": [
          [1000000000, 0, 0],
          [0, -1000000000, 0],
          [0, 0, -1000000000]
        ]
      },
      "side_up": "top"
    }
  ],
  "connectors": [
    {
      "id": "con_65567921572fa01b53ee3479065d8244",
      "board": "brd_762d5772c5427ff8eb27dbc93914dae5",
      "designator": "J1",
      "source_key": null,
      "pins": ["1", "2", "3", "10"]
    }
  ],
  "connections": [
    {
      "id": "cnx_1723b0dd875d38560591ae3875a26298",
      "kind": "harness",
      "a": "con_65567921572fa01b53ee3479065d8244",
      "b": null,
      "pin_map": []
    }
  ]
}
```

## Fields

| field | meaning |
|---|---|
| `format` | always `tracetium-assembly` |
| `version` | format version, `1` |
| `id`, `name` | the document's own ID and its display name (not empty) |
| `harness_libraries` | optional: harness libraries (`.TrHlib`) of this assembly, paths relative to the assembly file, `/` between folders, in the order the user set (not sorted); written only when not empty |
| `boards[].designator` | user text, unique in the assembly; new entries get `MB1`, `MB2`, … |
| `boards[].project` | the board project, path relative to the assembly file, `/` between folders |
| `boards[].board` | the board document inside that project, relative as the project lists it, `/` between folders |
| `boards[].transform.origin` | position of the board origin, X / Y / Z, integers in units of 10 pm (1 mm = 100 000 000) |
| `boards[].transform.rotation` | rotation matrix, row by row, entries are integers ×1e9; `p_assembly = rotation · p_board + origin` |
| `boards[].side_up` | `top` or `bottom`: which side of the board faces up; a summary of `transform.rotation` (see "Placement in space") |
| `boards[].block` | optional: `[x, y]`, where the user put this board's block in the block view (see "Block view"); written only for a placed block |
| `connectors[].board` | the board entry (`brd_…`) the connector is on |
| `connectors[].designator` | the component's designator on its board when the reference was last resolved |
| `connectors[].source_key` | the board file's own identity of the component when the file has one, else `null` |
| `connectors[].pins` | the connector's pin numbers when the reference was last resolved; no pin twice |
| `connections[].kind` | `direct` (board to board) or `harness` |
| `connections[].a`, `.b` | connector references (`con_…`); `direct` needs two different ones, `harness` has `b: null`: an older way to mark a connector that a cable goes to, which joins nothing; the list `harnesses` takes its place |
| `connections[].pin_map` | pairs `[pin of a, pin of b]`; no pair twice |
| `harnesses` | optional: the cable harnesses (see "Harnesses"); written only when there is one |
| `parts` | optional: the mechanical parts (see "Mechanical parts"); written only when there is one |

Integers are stored instead of decimal numbers so that a placement written and read back is exactly the same.
A rotation must be a rotation: entries within ±1e9, rows of length 1 and at right angles within 1e-6, no mirror.

## Harness libraries of the assembly

`harness_libraries` lists the harness libraries the assembly brings with it. The lookups for this assembly
(connector family, mating housings, contacts) use them **first**, in the listed order, and then the libraries of
Preferences › Harness Libraries; a Preferences entry naming the same file as an assembly entry is read only once,
in the assembly's place. Without the key only the Preferences list is used. The key is written after `name` on
one line, e.g. `"harness_libraries": ["libs/connectors.TrHlib", "../shared/common.TrHlib"],`; absent and `[]`
mean the same. The reader refuses a path that is not relative, uses `\`, is empty or is listed twice.

## Harnesses

A cable harness has a file of its own, `.TrHar` ([harness.md](harness.md)), which knows nothing about boards. The
assembly refers to it. `harnesses` is a list after the ones above, sorted by ID; without it a file is
byte for byte what earlier programs wrote. A program older than this key refuses a file that holds it.

```json
    {
      "id": "hin_464d29cb0fbde7d146baf81ef4d01eb2",
      "designator": "W1",
      "file": "cables/Power.TrHar",
      "ends": [
        ["hcn_2a8e80d0bea7e5b71420e7b229e50edf", "con_1b6178a12e90715db248943e0d9d2495"]
      ],
      "routes": [
        {
          "between": ["hcn_2a8e80d0bea7e5b71420e7b229e50edf", "hcn_435e0c66ba169dbd13b49d65d1086da1"],
          "via": [
            [1500000000, 0, 2000000000]
          ]
        }
      ]
    }
```

- `designator`: unique among the harnesses; new ones get `W1`, `W2`, … `file`: relative to the assembly file, `/`
  between folders. Two entries may refer to one file (two equal cables).
- `ends`: pairs `[connector of the harness, connector reference]`, sorted. The reference is a connector of a board
  (`con_…`) or of a mechanical part (`mcn_…`). An end that is not plugged in is absent. A connector reference takes at
  most one end of an entry. Pin 3 of the harness connector is pin 3 of the board
  connector.
- `routes`: the way of the cable in the space of the assembly. All wires between two connectors of the harness run
  together; `via` lists the points they pass between the two connectors, X / Y / Z in the file's length unit, from the
  first connector of `between` (the smaller ID) to the second, at most 10 000 points within ±10 m. Between two of
  them the program finds the way itself, as it does for the whole cable without an entry or with `[]`.
- Removing a connector reference, a board or a mechanical part pulls the harness out; the harness stays. Plugging an end somewhere else
  forgets the routes of that end.
- Check Assembly reads the wires as it reads pin maps: nets joined through a cable become one system net, also through
  wires that meet in one pin of the harness. It reports a harness file that is not read, an end that is not in the
  file any more, a wired connector that is not plugged in (a warning), a pin the board connector does not have, and a
  connector used by a direct connection and a cable or by two cables. Routes are not part of the check.
- In the application: Assembly › Connect with Harness (also in the menu of a port or a connection of the block view)
  writes a new file `Harnesses/W1.TrHar` beside the assembly for the two selected connectors, never over a file that is
  there, and adds the entry with both ends plugged in. The wires join equal pin numbers and are named after the board
  nets. On a selected direct connection the harness takes its place with the same pin map. One undo step; the file
  stays. Add Harness File… takes an existing file, Remove Harness (Del) takes the entry out and leaves the file. The
  Harnesses table lists them. For the selected one (`tr-ui::assembly_harness_edit`) the tab shows its designator, the
  length of its wires, its connectors (where each is plugged in, housing, maker, contacts) and its wires with the nets
  they reach. Signal, colour, cross-section, diameter, length, part and note are typed in the table; a value typed into
  a selected wire goes to all selected ones. Add Wire and Remove Wires change the list. Each change is one undo step
  of the tab.
- Lengths: the column 3D way tells how long each wire is in the 3D view, from connector to connector; a wire that is
  shorter is marked. Take Lengths from 3D makes these the lengths of the selected wires, else of all, with an addition
  for the ends (20 mm unless another is typed), rounded up to whole millimetres. A file used twice takes the longer
  way. The 3D view has to have laid the cables of the assembly as it is now.
- Assembly › Wire List (`tr-ui::assembly_wire_list`) writes `Project Outputs for <assembly>/Wire List/<assembly> Wire
  List.csv`, a line for each wire of each entry, and `<assembly> Harness Parts.csv`: housings, a contact for every
  cavity with a wire, parts at free ends and the metres of each wire. UTF-8, commas, CRLF.
- Save writes the changed harness files and then the assembly. A harness file that another program changed since it
  was read is not written over: Save says so and writes nothing. Reload Boards reads the harness files again, except
  while the tab has changes of a harness that are not saved. Other open assemblies that use the file take the saved one.
- In the 3D view (`tr-ui::assembly_cables`, `tr-model::assembly_tubes`, `tr-3d::route`): every wire is drawn in its
  colour from pin to pin. A wire is as thick as its `diameter`; else as its `area` with 0.3 mm of insulation; else
  1.6 mm. The cable keeps 0.5 mm from boards, parts and other cables. It leaves a connector at the top, or at a side
  when there is no room above. Cables with points are laid first, then the thick ones. They are laid again after every
  change of the boards. When there is no way, the cable is drawn straight on and a line under the view names it.
- By hand (`tr-ui::assembly_route`): select the harness; a double-click on its cable in the 3D view adds a point, a
  drag moves it in the plane of the screen, right-click › Remove Route Point takes it out. Properties lists the points
  with X, Y and Z. Each change is one undo step. The cable rounds its corners, so it passes close to a point.

## Mechanical parts

A chassis, a bracket, a battery: a STEP file (`.step`, `.stp`) that is on no board. `parts` is the last list of the
file, sorted by ID; without it a file is byte for byte what earlier programs wrote. A program older than this key
refuses a file that holds it. The STEP file is only read, its lengths are taken in millimetres.

```json
    {
      "id": "mpt_2093024ca55f1bcf0aacc09348ead078",
      "designator": "Diffuser 2",
      "file": "mechanics/diffuser.step",
      "transform": {
        "origin": [0, 0, 0],
        "rotation": [
          [1000000000, 0, 0],
          [0, 1000000000, 0],
          [0, 0, 1000000000]
        ]
      },
      "colour": null,
      "opacity": 100
    }
```

- `designator`: unique among the parts; a new part is named after its file, a second one from the same file gets `2`
  after the name. `file`: relative to the assembly file, `/` between folders. Two entries may refer to one file.
- `transform`: as for a board, `p_assembly = rotation · p_file + origin`.
- `colour`: `#rrggbb` (sRGB) for the whole part, or `null` = the colours in the file. `opacity`: 1 to 100 percent.
- In the application: Assembly › Add Mechanical Part… lists the STEP files in the folder of the assembly; a new part is
  placed as the selected part is, so files drawn around one origin fit together at once. Properties give a part its
  name, file, colour, opacity and placement, each one undo step. The 3D view draws it, a click on it selects it, and
  the search for collisions and the ways of the cables take it as they take a board. A file that is not there is
  named under the view and in the table; the entry stays.
- `connectors`: optional, the last key of a part, in the order they were added: the places where a cable ends at the part – the lead of a
  battery, the tags of a motor. Written only when there is one; a program older than this key refuses the file.

```json
      "connectors": [
        {
          "id": "mcn_90217a2ec14c6efec79370fa0ebfe345",
          "designator": "J1",
          "pins": ["1", "2"],
          "at": [-3264000000, -2365000000, 1376000000],
          "out": [1000000000, 0, 0]
        }
      ]
```

  - `designator`: unique in the part, new ones get `J1`, `J2`, … `pins`: no pin twice, in pin order; a new one has `1` and `2`.
  - `at`: where the cable ends, X / Y / Z in the coordinates of the STEP file; `out`: the direction in which the cable
    leaves, a vector of length 1, entries ×1e9, in the same coordinates. Both move and turn with the part.
  - `places`: optional, written only when there is one; a program older than this key refuses the file. Rows
    `[pin, [X, Y, Z]]` in pin order: where the wire of that pin ends, in the coordinates of the STEP file, e.g. on its
    own tag of a motor. At most one row for a pin of `pins`. The cable still ends at `at`; from there the wire goes to
    its place, also in the lengths taken from 3D. The other wires end side by side at `at`. What lies between `at` and
    a place is not looked at in the search for collisions.
  - A connector of a part has no nets and takes no direct connection. Check Assembly reports a wire that names a pin it
    does not have; a wire that ends at it joins no net there.
  - In the application (`tr-ui::assembly_part_connectors`): Properties of the part › Add Connector, then a click on the
    part in the 3D view. The cable ends at the clicked place and leaves at right angles to the surface. A click beside
    the part is refused, Escape stops. Name, pins, place and direction can be typed, Place in 3D View takes another
    click, Remove pulls a cable out. Wire places lists the pins: Place Wire takes a click on the part, then X, Y and Z
    can be typed, Clear lets the wire end at the connector again. The Connectors table lists it below those of the boards; Connect with Harness and
    the column Plugged into take it. Each change is one undo step.

## Block view (view-only data)

The block view is a second picture of the same document: every board entry is a block, the connector references
of the assembly are ports on the left or right edge of their block, a `direct` connection is a line from port to
port and a `harness` connection a line from its port to a stub. An entry of `harnesses` is a thicker line with its
designator, from every port it is plugged into. The file keeps exactly one thing for it:

- `boards[].block` = `[x, y]`: the top-left corner of the block, X to the right, Y **down**, integers in the
  file's length unit (10 pm), each within ±10 m. The application writes places on a 2.54 mm grid; the reader
  accepts any integer in the range.
- The key is optional and stands last in its board entry, e.g. `"side_up": "top",` then
  `"block": [5080000000, 0]`. It is written only for a block the user has placed. Absent = not placed; `null` is
  not accepted in its place. A file without any `block` key is byte for byte what earlier programs wrote, and the
  `version` stays `1`. A program older than this key refuses a file that holds it (unknown key, with line and
  field) instead of dropping the places silently.
- A block without a stored place gets an automatic one: one row in designator order (`MB2` before `MB10`), the
  first block at `[0, 0]` – or right of the right-most placed block – with 20.32 mm between blocks. More than three
  blocks of which none has a stored place stand in columns around the board joined to most others. Moving a block
  is one Undo step (`Move Block MB1`); the first move also stores the automatic places of the blocks that had
  none, so no block shifts because another one was placed. A board entry added later starts without a place.
- Everything else is computed and never stored: a block is 30.48 mm wide and as high as the ports of its fuller
  edge need (5.08 mm per port under a 5.08 mm title, at least 15.24 mm) – the corner is stored so that a block
  that gets more ports grows down and does not move; a port with a direct connection sits on the edge that faces
  the block of its mate, any other port on the edge that faces the other blocks; ports of one edge are in
  designator order.
- Dropping a port on a port joins the two connectors with the ordinary Connect Direct (same default pin map, one
  Undo step). A drop is stricter than the menu command: it is refused, with the reason, when the two ports are on
  the same board entry or when one of them already has a direct connection.

The place says nothing about the board itself or about its position in space (`transform`).

## Placement in space

`boards[].transform` places a board in the space of the assembly: `p_assembly = rotation · p_board + origin`.
Board coordinates are those of the board file (X to the right, Y up as the board editor shows them, Z out of the top
side); the assembly's space is right-handed with Z up.

- `origin` is where the board's own origin lies, integers in units of 10 pm. The application sets values within
  ±10 000 mm per axis.
- `rotation` is a rotation matrix, row by row, integers ×1e9 (1.0 = `1000000000`). The reader accepts a matrix
  whose rows have length 1 and are at right angles within 1e-6 and that does not mirror.
- A turn by 90° about an axis of the assembly (through the board's origin, counter-clockwise seen from the positive
  end of the axis) moves and negates rows of the matrix and computes nothing: about X the rows become
  `[row1, −row3, row2]`, about Y `[row3, row2, −row1]`, about Z `[−row2, row1, row3]`. Four such turns give the same
  integers again, and a placement made only of them holds nothing but `0` and `±1000000000`.
- The application also shows the rotation as three angles in degrees: the board is turned about X first, then about
  Y, then about Z (`rotation = Rz · Ry · Rx`). An angle that is a whole number of quarter turns gives exact entries;
  any other entry is rounded to 1e-9. Read back from a matrix, the angles about X and Z are in (−180°, 180°] and the
  one about Y in [−90°, 90°]; at ±90° about Y the angle about Z is given as 0. Angles are never stored.
- `side_up` is `bottom` when the board's own +Z points down in the assembly (`rotation[2][2]` negative), else `top`
  (a board standing on its edge counts as `top`). The application writes it that way with every change of the
  placement; the placement itself is the matrix alone, and a file whose `side_up` says otherwise is read as it is.
- In the application the placement is edited in the Properties panel of a selected board entry (a row of Boards
  or a block; also Assembly › Board Placement… and right-click a block › Placement…), section Placement: `X`, `Y`,
  `Z` (millimetres shown; a typed value may carry a unit, a bare number is millimetres; within ±10 000 mm),
  `Rotation X`, `Rotation Y`, `Rotation Z` in degrees with a `−90°` and a `+90°` button each (the exact quarter
  turn above), `Side up` (read-only) and Reset Placement (origin 0, no rotation). Each change is one undo step. A
  typed angle sets the matrix from the three angles shown. A text that is not a number, or a place out of range,
  changes nothing: it stays in its field with the reason under it and in the status bar. With `Stop at Collisions`
  (on after opening, not stored) a board sent along an axis into another board stops in front of it, and a turn
  into another board is refused; the panel names the two parts. The line under the 3D view lists every collision of
  the assembly, also every cable that finds no free way, with what it runs into or `no free way`; a cable stops no board, it is laid again
  around it. Overlaps up to 0.1 mm count as touching, and two connectors joined by a Direct connection may be
  inside each other. The placement is not part of what Check Assembly looks at – placing a board does not make the
  last check old.
- Assembly › Put on Connected Board (also in the menu of a block or a board in 3D, and the button "Put on MB1" in
  Properties) works the placement out from the direct connections of the selected board to another one, as one undo
  step. Only `transform` and `side_up` change:
  - The joined pins lie over each other as well as a turn in the plane allows (least squares over all connections
    between the two boards, no scaling). A turn within 0.01° of a quarter turn is stored as that quarter turn, the
    place is rounded to 1 µm. Pins that then are more than 1 mm apart are refused with the measured distance.
  - The sides that carry the connectors face each other. A through-hole connector may point to the other side
    than its file says. The sides are chosen for all connections between the two boards together: the ones with the
    most pins over each other, and among equals the ones the files give. A connection whose pins then do not lie
    over each other is named.
  - The gap between the boards is the greatest height of the joined connectors. When neither board file gives a
    height, it is 10 mm and the application says that this is a guess.
  - The other board stays where it is, also when it is turned. Wires and harness connections place nothing.

- Assembly › Export STEP (also a button of the tab and File › Export › Assembly STEP) writes the boards as one STEP
  AP214 file, `Project Outputs for <assembly>/STEP/<assembly>.step` beside the assembly: the root product is the
  assembly, each board entry a sub-assembly instance named by its designator (`MB1`) at the placement above, in it
  the board solid and every part by its own designator. The board files are read from the disk. A board that cannot
  be read, the parts without a 3D model, and the holes and cut-outs the board solid cannot have (over the board edge
  or over another hole) are named in Messages, the first five per board entry, the rest counted. How a particular
  mechanical CAD shows the names is UNPROVEN; OpenCascade reads names and places as written.
  The mechanical parts stand beside the boards, each named by its designator (`Chassis`, for a STEP file with several
  root products also `Chassis (2)`), in the colour the assembly gives them; the opacity is only for the 3D view. A
  part whose STEP file cannot be used is named in Messages. Cables are not in the file; Messages name them.
- Assembly › Assembly BOM (also a button of the tab and Reports › Assembly BOM) writes one bill of materials for all
  boards, `Project Outputs for <assembly>/BOM/<assembly> BOM.csv` and `.xlsx`. Every part is named with its board
  (`MB1:R5`); parts with the same value, footprint and parameters are one line, as in the bill of materials of one
  board, and a board that is in the assembly twice counts twice. The projects are read from the disk, without a
  variant (Messages say so when a project has variants). Parts of the schematic without a footprint are listed for
  the board; in a project with several boards they are only named in Messages, because the schematic does not say
  which board they are for. A mechanical part is a line with the
  name of its STEP file, parts of one file together; files of the same name in different folders are told apart by
  their path. A cable is listed as its housings (`W1:P1`), named contacts
  (`W1:P1.3`) and wires (`W1:wire 2`, with colour, area and length); equal wires of equal length are one line. The
  cables are taken as the open tab has them, a cable whose file cannot be read is named in Messages.

Example: a board 20 mm above the origin, turned half a turn about X (its bottom side up):
`"origin": [0, 0, 2000000000]`, `"rotation": [[1000000000, 0, 0], [0, -1000000000, 0], [0, 0, -1000000000]]`,
`"side_up": "bottom"`.

## Reading

The reader checks the whole file before anything is replaced; a problem is reported with the line and – except
for text that is not JSON or is over a limit – the field, and nothing is loaded. It accepts keys and list entries
in any order, CR LF line ends and a leading byte order mark (the next save writes the canonical form). It refuses:

- text that is not JSON, text after the document;
- unknown keys, a key written twice, a missing key, a value of the wrong type;
- an ID of the wrong form or kind, an ID used twice;
- a connector on a board entry that is not in the file, a connection to a connector that is not in the file;
- a board designator used twice, an empty name / designator / pin number, control characters in texts,
  a path that is not relative or uses `\`;
- a matrix that is not a rotation;
- a `block` that is not a list of two integers, or lies outside ±10 m;
- a `version` newer than the program knows (and versions below 1);
- more than 16 MiB, more than 1 000 000 entries in one list, more than 4 000 000 values, nesting deeper than 8.

Whether pins of a pin map exist, whether pin counts match and similar questions are **not** reasons to refuse a
file – they are findings of the assembly check, which runs only on command.

## Connector references and a board that changed

A connector reference stores what the board said about the component when the reference was made or last
resolved; the board file stays the source of truth.

- `source_key` is the board file's own identity of the placed component: for a `.PcbDoc` the path of schematic
  unique ids the component was transferred from, for a `.kicad_pcb` the footprint's `path`. A component placed by
  hand has none (`null`).
- `pins` are the names of the component's pads, each once; pads without a name are left out.
- The components offered as connectors of a board are those with the parameter `System` = `Connector` (name and
  value compared without case). A board that marks none offers the components whose designator starts with `J`,
  `P`, `X`, `CN`, `CON` or `CONN` followed by a digit. The likely ones are ticked at first, each with the reason
  beside it (`tr-model`, module `assembly_connector`): a footprint name or comment that names a connector, or a
  designator other than `P` / `X` on a component with two or more pins. A name that says crystal, jumper, test point,
  fiducial or mounting hole keeps the component unticked. Nothing is imported before Import is pressed.
- When a board is read again, each reference of that board is looked up by `source_key` first (exactly one
  component with that key; when the file repeats the key, the one that also has the stored designator), then by
  `designator` (exactly one component with it). A reference found gets the component's designator, key and pins –
  a renamed connector is followed and reported (`J3 is now J5 on MB2`). A reference that matches nothing, or
  several components, is **unresolved**: it stays in the file unchanged together with its connections, and is
  reported. Unresolved is a state of the open document, not a field of the file.
- A reload never rewrites a pin map. A connector in two direct connections, a pin in two pairs and a mapped pin
  the connector no longer has are kept as stored (findings of the assembly check).

Status of the application: the rules above are implemented in the model and its undo history (import of
connector references, connect / disconnect, pin map edit, update after a reload – each one Undo step) and in the
assembly tab (see "In the application": Connectors, Connections, pin map, Import Connectors, Reload Boards).

## System nets and the check (computed, never stored)

The file stores no nets. They are computed from the boards as read now (`tr-model`, module `assembly_check`) and
shown by Assembly › Check Assembly, View › System Nets and the MCP tools `assembly_summary` / `assembly_check`
(see "In the application"):

- A connector reference is looked up on its board as in a reload (source key first, then designator).
- A **system net** is the set of board nets joined through the pin maps of the `direct` connections. Members read
  `MB1:GND`; the name of a system net is its first member in alphabetical order. A pin without a net joins nothing;
  a `harness` connection joins nothing in version 1.
- The check returns findings, each with a severity and the row it points at:

| Finding | Severity | Text |
|---|---|---|
| board not read | error | `MB2: <reason>` |
| connector not on its board | error | `MB2:J3 is not on the board any more` |
| two references to one component | error | `MB1:J1 is referenced 2 times` |
| connector in several direct connections | error | `MB1:J1 is used by 2 direct connections` |
| pin counts differ | warning | `MB1:J1 – MB2:J1: pin count differs (A 3 / B 4)` |
| pair names a pin its connector does not have | error | `MB1:J1 – MB2:J1: pair 4-4: MB1:J1 has no pin 4` |
| one pin in several pairs | error | `MB1:J1 – MB2:J1: pin 2 of MB2:J1 is in 2 pairs` |
| net names differ across a pair | info | `MB1:J1 – MB2:J1: pair 1-2: net names differ (GND / 0V)` |
| two named nets of one board in one system net | error | `system net MB1:+5V joins +5V and GND of MB1` |

A board file has no mark for a power net. The last finding therefore looks at **named** nets: every net whose name
is not one a tool generates for an unnamed net (`Net<designator>_<pin>`, `Net-(…)`, `unconnected-(…)`).

## In the application

- File › New › Multi-board Assembly… (also the Start page's Create Assembly… and File › New › Project… › Multi-board)
  creates `<location>/<name>/<name>.TrMbd` (folder optional, as for a board project) holding an empty assembly, saved
  at once, and opens it as a document tab `<name>.TrMbd`. The first two open the Create Project window locked to an
  assembly (no type row). No file of the original multi-board format is ever written; opening one is refused with a
  pointer to File › New › Multi-board Assembly….
- File › Open Multi-board Assembly… (also the Start page's Open Assembly…) shows the system open dialog filtered to
  `.TrMbd`; without one (or in a ui-script) a window with a path field, Browse… off with the reason. File › Open
  Project… / Open Project by Path…, drag and drop and the command line open a `.TrMbd` as its own tab too.
  An open board project stays open; the assembly is not a member of it. A file the reader refuses (incl. a newer
  `version`) opens nothing and the reader's text (line, field) is the message.
- The tab shows the Boards table – Designator, Project, Board, Status. Adding a board project reads that project
  (only reads it) to list its board documents; the entry stores the project path relative to the folder of the
  `.TrMbd` (`/`, `..` where needed; another drive cannot be referenced) and the board document as the project lists
  it. The same project may be added more than once. Status is `ok` or, in red, `board project missing: <path>` /
  `board document not in the project: <doc>`; the entry always stays in the file. Status is read again at open and
  after an edit – there is no file watcher.
- The menu Assembly is listed while an assembly tab is the active document: Add Board Project…, Remove Board (the
  selected row), Reload Boards (reads the board projects again, refreshes Status, one Messages line). Add Board
  Project… is the application's own window: a path field and below it the sub-folders and board project files
  (`.PrjPcb`, `.kicad_pro`) of the folder the path points into – a click takes the row, Up goes one folder up. A
  project that lists several board documents shows them to pick one; one that lists none is refused with the reason.
- The Projects panel lists every open assembly in its folder Free Documents (with the open harness libraries), as a
  node of its own, `<name>.TrMbd` (`*` while modified; its folder beside it when two have the same name), with its
  board entries below as `MB1  Main.PrjPcb › Main.PcbDoc` (red when the project or the board document is missing).
  A click brings the assembly tab to the front and selects that row. The rows are read-only; a board is not opened
  from there. Right-click on the assembly › Close closes it, Close All on the folder every document in it. Window ›
  Close Documents and Close All include them, the project's own close commands do not.
- The designator is edited in its cell (Enter commits, Esc cancels; an empty or used name is refused there). Delete
  removes the selected entry with its connectors and connections. Every edit is one Undo step named in Edit › Undo /
  Redo; IDs survive undo and redo; undoing back to the saved state makes the document unmodified again.
- Ctrl+S / File › Save / Save All write only the `.TrMbd`, never a board file. Closing a modified tab or the
  application asks Save / Don't Save / Cancel.
- Auto save and recovery (Tools › Preferences… › Auto Save, 2 minutes by default). A modified assembly is copied to
  `.tracetium-recovery/<name>.TrMbd` beside it, with or without an open board project; the user's file is untouched.
  The copy goes when the assembly is saved, undone to its saved state or closed, and at a normal end of the program.
  A copy left by a crash is offered in Recover Documents when the assembly is opened: Restore puts it in place (the
  replaced file is kept as `<name>.TrMbd.before-restore` in that folder), Discard deletes it, Later keeps it.
  Before the first new copy a kept or unreadable one is renamed to `<name>.TrMbd.kept` (Messages name the file).
- Connectors. The board document of every board entry is read (only read) when the assembly is opened, when a
  board is added and on Reload Boards. Assembly › Import Connectors… lists, per board entry, the components
  offered as connectors (rule above) with a tick box, the footprint and comment, and the reason each – marked and
  likely connectors are ticked; on a board that has connectors in the assembly already only marked ones are. A
  component that already is a connector of the assembly is greyed. Show all components lists every other component
  with pins too (a cable may end on a motor or a battery), with a field to find one. Import adds the ticked ones (one Undo step per
  board entry). The Connectors table shows Connector (`MB1:J1`), Pins and Status: `ok`,
  `changed on the board (<what>) – Reload Boards updates it`, in red `not on the board any more`, or `board not
  read`. Opening an assembly never modifies it: a difference to the board is shown in Status, and Reload Boards
  stores it (one Undo step `Update Connectors <board>`, one Messages line per change). A board that cannot be read
  changes nothing and reports nothing about its connectors.
- Open Board Project (a click on the project name in the Boards table, the right-click menu of a board there, in the
  block view and in the Projects panel, a double-click in the Projects panel, or the Assembly menu) opens the project
  of a board with that board in front. It replaces the open project after the usual question about unsaved documents;
  the assembly stays open.
- Connections. A click selects a connector, Ctrl+click adds a second one; Assembly › Connect Direct joins the two
  with the default pin map (equal pin numbers). The Connections table shows Connection (`MB1:J1 – MB2:J1`), Kind
  and Pairs. Under it the pin map of the selected direct connection: Pin A, Net A, Pin B, Net B – one row per pin
  of A; the Pin B cell is a pick list of B's pins (`–` = not connected), each change one Undo step. Assistive
  technology reads a cell as `Pin B of <pin of A>` with the joined pin as its value. The net
  names are read from the two boards and are not stored. Assembly › Disconnect and Remove Connector (or Delete on
  the selected row) remove a connection, or a connector with its connections. Removing a board entry that has
  connectors asks first.
- Check and system nets. Assembly › Check Assembly (also a button of the tab) runs the check above on command only,
  on the assembly as the tab holds it and its boards as read last (Reload Boards reads them again). Messages get one
  summary line – `Check Assembly Sys.TrMbd: 3 errors, 4 info – 2 boards, 2 connections, 2 system nets` – and one row
  per finding; the jump of a row (double-click, Enter, F3) selects the board entry, connector, connection, pin pair
  or system net it is about. The tab keeps `Last check: …` and says when the assembly changed since. View › System
  Nets (a tick box of the tab too) lists the system nets with their members. The check changes nothing: no undo
  step, no file written.
- MCP (`tracetium --mcp`, read-only): `assembly_summary` returns the boards, connectors and connections with their
  statuses and pin maps, and for every board its placement (`origin_mm`, `rotation` as the 3 × 3 matrix of
  numbers, `rotation_deg` as the three angles, `side_up`); `assembly_check` returns the findings – `kind` is one of `missing_board`,
  `unresolved_connector`, `duplicate_reference`, `connector_in_several_connections`, `pin_count_differs`,
  `mapped_pin_missing`, `pin_in_several_pairs`, `net_names_differ`, `power_nets_joined` (the rows of the table
  above, in that order), with `severity`, the sentence and the row it is about – and the system nets. Both read the
  assembly open in the window (unsaved edits included) or, given the path of a `.TrMbd` file, that file from the
  disk without opening it; neither touches Messages or the tab.
