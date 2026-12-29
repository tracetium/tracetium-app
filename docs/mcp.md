# Tracetium as an MCP server

Tracetium can be driven by a chat assistant through the Model Context Protocol (MCP). The chat client starts the
program itself; Tracetium opens its normal window, so you watch every change the assistant makes, can keep working by
hand, and can undo any step with Ctrl+Z.

- One program. `tracetium --mcp` is the application and the server at once – no background service, no network port,
  no helper program. The client talks to it over the program's standard input / output.
- Nothing runs unless you start Tracetium with `--mcp`.

Status: a schematic can be drawn from nothing and edited (project, documents, parts, wires, net labels, power ports,
ports, junctions, No ERC marks, moving, deleting, text changes, annotation, validation, save, undo); a board can be
read, checked and exported, and the assistant can place free pads, vias and tracks on it, route a connection with
the interactive router (around obstacles or pushing them, with vias), change a design rule and the snap grid, and
move, turn or flip its components; it can transfer the schematic to the board through the change list, define the
board shape and pour copper; it can look at a picture of any sheet or board and point you at objects. The list below
is what works today.

## Adding the server to a chat client

Any client that can start a local MCP server over stdio works. The entry is the same everywhere – a command and its
arguments:

```json
{
  "mcpServers": {
    "tracetium": {
      "command": "tracetium",
      "args": ["--mcp"]
    }
  }
}
```

- Windows: use the full path of the installed `tracetium.exe` as `command` (right-click the Tracetium shortcut ›
  Open file location shows it); in JSON every backslash is written twice.
- Linux (.deb): `tracetium` is on the PATH.
- To open a project at start add its path: `"args": ["--mcp", "D:\\Projects\\Amplifier\\Amplifier.PrjPcb"]`
  (a KiCad project works the same way: the path of its `.kicad_pro` file).
- Clients with a command line usually take the same thing as `<client> mcp add tracetium -- tracetium --mcp`.

### Where the assistant may create projects

`create_project` creates new projects only in Tracetium's own projects folder, `<Documents>/Tracetium/Projects`
(Windows: your Documents folder, also when it was moved; Linux: the Documents folder of `xdg-user-dirs`, else
`~/Documents`; created the first time a project goes into it). Without a location the project goes there. To let the
assistant create projects in another folder too, add `--mcp-root` with that folder to the arguments – it may be
repeated:

```json
"args": ["--mcp", "--mcp-root", "D:\\Work\\Boards"]
```

A folder outside these is refused with the code `not_allowed`; the answer names the folder to add. A project that is
already open (from anywhere) can still be edited and saved, and the Create Project window of the program is not
limited.

After the client connects, the window title says `Tracetium – assistant connected`. When the client ends, the window
stays open (`assistant disconnected`) so unsaved work is never lost; close it like any window.

## Tools

Sheet coordinates are in mil (x to the right, y up, origin at the bottom-left corner of the sheet); board coordinates
are in mm. `document` is the document's path as the project lists it, or simply its file name.

| Tool | What it does | Same as in the window |
|---|---|---|
| `create_project` | creates an empty project in the projects folder (or a folder allowed with `--mcp-root`) and opens it | File › New › Project… |
| `add_document` | adds a blank schematic sheet or board (in memory until saved) | Projects › Add New to Project |
| `get_status` | project, documents (modified? saved?), active document, next undo / redo step, what the app waits for | – |
| `open_project` | opens a project file (`.PrjPcb` or a KiCad `.kicad_pro`), its folder or one of its documents | File › Open Project by Path |
| `open_document` | shows a document as a tab | double-click in Projects |
| `get_sheet` | objects of a schematic sheet: parts with designator, comment, parameters and pin positions, wires, labels, ports, directives with their parameters … | – |
| `get_board` | board summary, components with pads, nets and their parameter list, nets (with their classes and differential pair), tracks, vias, pads, polygons, regions (solid copper, pour cutouts, board cutouts), texts, dimensions (with the value each shows), classes (net, component and differential pair classes with members), differential pairs | – |
| `list_parts` | every part on the schematic sheets, with the component classes the design gives it | the list of Tools › Annotation › Annotate Schematics |
| `list_nets` | nets of the compiled schematics with their pins, the net classes and the differential pair the directives give them, and what cannot be transferred (`class_warnings`); or the nets of a board | the compilation of Project › Validate |
| `export_design` | everything a design review needs in one answer: the `design.json` data of `tracetium --export-design` (parts with parameters and DNP variants, every pin with its net, nets, sheets with title-block facts, texts and No-ERC markers); the sheet PNG tiles only from the command line | the compilation of Project › Validate, the sheet painter |
| `get_mcad_snapshot` | the boards of a project or a multi-board assembly for a mechanical design program, in mm: outline, holes, thickness, place of each board, parts with height and 3D models; read from the saved files, at most 256 KiB per answer (`board` and `offset` ask for the rest); a board outside the allowed folders gives `not_allowed`, a library or 3D model outside them and the KiCad model folders is not opened and named in `warnings` | `tracetium --mcad-snapshot` |
| `get_rules` | design rules of a board, each with the values of its Constraints form | Design › Rules |
| `get_messages` | lines of the Messages panel with the objects they point to | Messages panel |
| `assembly_summary` | a multi-board assembly (`.TrMbd`): boards with their status and placement in space (`origin_mm`, `rotation`, `rotation_deg`, `side_up`), connectors with pins and status, connections with their pin maps – of the assembly open in the window, or of a `.TrMbd` file by path (read from the disk, nothing opens) | the tables of the assembly tab |
| `assembly_check` | the findings of the assembly check (kind, severity, sentence, the row each is about) and the system nets (board nets joined through the pin maps); reads only – Messages and the tab stay as they are | Assembly › Check Assembly, View › System Nets |
| `harness_library_summary` | a harness library (`.TrHlib`): id, name, rows per table, families, incomplete rows, and whether / where it is in the list of libraries in use; reads only a library in use or a `.TrHlib` inside the open project's folder (any other path: `not_allowed`) | the harness library tab |
| `connector_family` | the family of a board component of the open project from the board MPN tables of the libraries in use (the open assembly's own list first, then Preferences): MPN and the parameter it came from, family, library, role, positions – or "unknown family" with the reason; `not_read` names listed files that could not be read | Properties › HARNESS of a board component |
| `mating_parts` | every housing of the libraries in use judged against that connector: verified / suggestion (offered) / incompatible with the first failing condition and the reason | Mating housings in Properties › HARNESS |
| `contact_options` | the crimp contacts of a housing (by MPN) that take a wire (cross-section in µm², insulation diameter in mm – both required, no default gauge), with a mixed-plating warning against `mate_plating`, and the reason for every contact that does not fit | – (the contact filter of the harness libraries) |
| `power_get_setup` | the setup of the power analysis of a board: rails with their nominal voltage and the current their loads draw, sources, regulators, loads and series parts with their pins and values, limits (which ones are only estimates, and why), copper data; what is still missing or no longer fits the design; and the nets that look like power nets, each with its reasons | the Power Analysis panel, steps 1 to 3 (not in the menus of this version) |
| `power_set_setup` | changes that setup: rails, devices, ignored components, limits, copper data, detail. Only what is named changes, one call is one undo step | editing that panel |
| `power_get_impedance` | the impedance of a supply rail: the input (return, load, regulators, dielectric, target, capacitor values – which come from the board and which from you), what is missing, and the last results: highest value, frequency ranges above the target, resonances, cautions, whether they are outdated | the Impedance part of the Power Analysis panel |
| `power_set_impedance` | changes that input; only what is named changes, one call is one undo step | editing that part |
| `power_run_impedance` | reads the planes and capacitors from the board and calculates; a value nobody gave is named and nothing is calculated | Calculate Impedance |
| `power_propose_capacitors` | searches which capacitors at free places of the board bring the rail below its target, with the reason for each; changes nothing | Propose Capacitors |
| `validate` | compiles the schematics and runs the electrical rules check | Project › Validate PCB Project |
| `add_existing_document` | adds a document file that already exists (a sheet, a board, a library) to the project | Projects › Add Existing to Project… |
| `list_library_parts` | components of a schematic library (.SchLib / .IntLib) | the list of Place › Part… |
| `list_footprints` | footprints of the project's footprint libraries: name, description, pads | the footprint list of a library document |
| `footprint_wizard` | an IPC-7351B footprint (Chip, MELF, SOIC, SOT-23, QFN, QFP) from package dimensions into the project's footprint library – a project without one gets `<project>.PcbLib` | Tools › IPC Compliant Footprint Wizard… › Finish |
| `set_footprint` | changes the footprint a part goes to the board with; `update_pcb` then exchanges it on the board | Properties › Footprint of a part |
| `create_symbol` | a new part in a schematic library of the project: body rectangle, pins (number, name, type, side), designator prefix, footprint link; a project without a .SchLib gets `<project>.SchLib` | SCH Library › Add, then drawing the part |
| `import_library_items` | a footprint file (`.kicad_mod`) becomes a footprint of the project's footprint library, or the symbols of a symbol library file (`.kicad_sym`) become parts of its schematic library; the file can lie anywhere and is only read; a project without the library gets `<project>.PcbLib` / `<project>.SchLib`; what could not be taken over is listed in the answer | – (no menu yet) |
| `set_footprint_model` | a STEP file becomes the 3D model of a footprint of the project's footprint library, with its offset and turns; or the 3D bodies of the footprint are taken away; a footprint without a height, or with the height of the replaced model, gets the height of the new one; written at once | PCB Library › 3D Model… |
| `update_footprints` | lists the parts of a board whose library footprint has changed (pads, drawing, 3D model) and gives them the new one, one undo step | Tools › Update Footprints From Libraries… |
| `place_part` | places a library component: position, rotation, mirror, designator, comment; returns its pin points | Place › Part |
| `place_wire` | one wire through the given vertices | Place › Wire |
| `place_net_label` | a net label on a wire | Place › Net Label |
| `place_power_port` | a power port (name, style, direction) | Place › Power Port |
| `place_off_sheet_connector` | an Off Sheet Connector (name, style Left / Right, direction): joins connectors and ports of its name on other sheets, never net labels or power ports | Place › Off Sheet Connector |
| `place_port` | a port (connects sheets by name) | Place › Port |
| `place_bus` | one bus line through the given vertices | Place › Bus |
| `place_bus_entry` | the short 45° line that joins a wire to a bus (four directions) | Place › Bus Entry |
| `place_text` | one line of free text – a note, it connects nothing | Place › Text String |
| `place_text_frame` | a rectangle holding a text of several lines; border, colours, fill and alignment can be given at once (not filled unless asked, so it hides nothing under it) | Place › Text Frame |
| `fill_title_block` | puts the texts `=Title`, `=DocumentNumber`, `=Revision`, `=SheetNumber`, `=SheetTotal` and `=DrawnBy` into the fields of the Standard title block of a sheet (not ANSI), as a sheet template holds them; each shows the sheet or project parameter of that name. Fields that already have a text are left alone, so a second call adds nothing; the answer lists the parameters that have no value yet | Place › Text String, once per field |
| `place_sheet_symbol` | a sheet symbol with its designator and the file name of the child sheet; the answer says whether the project has that sheet | Place › Sheet Symbol |
| `draw_line` | a drawn line through the given vertices, any angle – a picture, not a wire | Place › Drawing Tools › Line |
| `draw_polygon` | a closed drawn shape, filled or not | Place › Drawing Tools › Polygon |
| `draw_rectangle` | a drawn rectangle between two corners, filled or not | Place › Drawing Tools › Rectangle |
| `draw_ellipse` | a drawn ellipse or circle, filled or not | Place › Drawing Tools › Ellipse |
| `draw_arc` | a drawn arc (centre, radius, start and end angle; equal angles = a full circle) | Place › Drawing Tools › Arc |
| `place_junction` | a manual junction where crossing wires must connect | Place › Junction |
| `place_no_erc` | a No ERC mark on a pin left open on purpose | Place › Directives › Generic No ERC |
| `place_directive` | a Parameter Set directive (net class of the net or bus it stands on) or a Differential Pair directive (two of them, on nets named `…_P` / `…_N`, make a pair; optional pair class); the answer names the net it stands on | Place › Directives › Parameter Set / Differential Pair |
| `place_compile_mask` | a compile mask: a rectangle that hides what lies wholly inside it from the compiler – such parts, wires and net names are in no net, are not checked and do not reach the board; the answer lists what it hides (`get_sheet` and `list_parts` mark hidden objects with `masked`) | Place › Directives › Compile Mask |
| `set_compile_mask` | collapses a compile mask (disabled, hides nothing) or makes it active again | Properties › Collapsed of a compile mask |
| `move_objects` | moves objects of a sheet (mil) or a board (mm) by an offset; a pad of a component moves only with it (`not_moved`) | dragging the selection |
| `delete_objects` | deletes objects of a document – one undo step brings them back | Delete key |
| `set_text` | changes a net label, power port, port name, text, or a part's designator / comment / parameter | editing in place (F2) |
| `set_text_frame` | changes the look of one or more text frames: border on / off, border colour and width, fill on / off and fill colour, text colour, alignment, word wrap, clip to area (a border colour or width alone also turns the border on) | Properties of a text frame (Border, Border Colour, Border Width, Fill, Fill Colour, Text Colour, Alignment, Word Wrap, Clip to Area) |
| `set_parameter` | adds a parameter to a part, changes its value or shows / hides it on the sheet, or removes it; a parameter `ClassName` puts the part into the component class of that name (it reaches the board with `update_pcb`) | Properties › Parameters of a part (Add, the value, Visible, ✕) |
| `select` | selects objects and zooms onto them so you see what the assistant talks about | double-click on a Messages line |
| `filter` | finds objects with an expression of the Filter panel's query language, e.g. `(ObjectKind = 'Pad') And (Net = 'GND')`; selects them, zooms onto them, masks or dims the rest; `clear` ends a masked result | Filter panel › Apply Filter, Clear Filter (Shift+C) |
| `list_filter_keywords` | the keywords of that language: object attributes, PCB functions, system functions | Query Helper window |
| `update_pcb` | compares the schematics with a board and lists the changes (dry run), or validates and executes them: footprints placed beside the board, designators, comments, nets and the pins on them, classes and differential pairs the schematic names (read them back with `get_board` part classes / differential_pairs) | Design › Update PCB Document (Engineering Change Order: Validate Changes, Execute Changes) |
| `place_string` | a text string on a board layer (overlay, copper, mechanical …): height, stroke width, rotation, mirrored | Place › String |
| `place_arc` | an arc or circle line about a centre | Place › Arc (Center) |
| `place_fill` | a solid rectangle on a layer (copper, keep-out, solder mask …) | Place › Fill |
| `place_region` | a solid region with a closed outline; on copper with a net | Place › Solid Region |
| `place_dimension` | a linear dimension between two points of a board (horizontal or vertical), with the dimension line where you say; the answer carries the value it shows | Place › Dimension › Linear |
| `place_pad` | a free round through-hole pad on a board, e.g. a mounting hole | Place › Pad |
| `place_via` | a through via; size from the design rules unless given | Place › Via |
| `place_track` | straight track segments on a copper layer; width from the design rules unless given | Place › Track |
| `route_track` | routes a track from one point to another on a copper layer: around obstacles (or pushing / ignoring them), inside the width and clearance rules, optionally ending with a via to the next layer | Place › Interactive Routing |
| `move_component` | moves, turns (by any angle) or flips a board component by its designator | the component's Properties |
| `set_rule` | changes one existing design rule: on / off, scopes, the values of its Constraints form, its priority among the rules of its type, its name | Design › Rules… › Apply |
| `add_rule` | creates a design rule of a type (a copy of the type's last rule, then name, scopes, values, priority) | Design › Rules… › New Rule |
| `delete_rule` | deletes a design rule by its name | Design › Rules… › Delete Rule |
| `set_grid` | the step of the board's global snap grid (mm or mil) | G menu, Ctrl+Shift+G |
| `set_board_shape` | replaces the board shape by the outline through the given corners; lists what is now outside | Design › Board Shape › Redefine Board Shape |
| `place_polygon_pour` | a solid copper pour on a copper layer and net, filled at once by the board's rules | Place › Polygon Pour |
| `place_cutout` | a polygon pour cutout on a copper layer (the pours of that layer leave no copper there) or a board cutout (a hole through the board); the pours it reaches are poured again in the same step | Place › Polygon Pour Cutout, Design › Board Shape › Define Board Cutout |
| `repour` | pours again: all pours, the given ones, the modified ones, or the ones named by the last rule check | Tools › Polygon Pours › Repour … |
| `set_polygon_pour` | sets the fields of the Properties form of polygon pours: net, layer, name and Auto Naming, fill mode (solid, hatched, outline only) with track width, grid and hatch mode, Pour Over, dead copper, islands, necks (typed or from the Width rule), arc approximation, Locked, Ignore On-Line DRC, Shelve / Restore – one undo step per field | Properties panel of the selected pours |
| `set_pour_order` | which polygon pour gets the copper where two overlap: to the front or the back of its layer, or directly before / after another pour | Edit › Move › Bring To Front / Send To Back (Of) |
| `set_net` | a board net's Connection Color, Hide Connections and Remove Loops | Net Actions › Edit Net… |
| `set_connections` | shows or hides connection lines: all, the nets named, or the nets of the components named | View › Connections ; Net / Component Actions › Show / Hide Nets |
| `measure_distance` | the distance between two board points with its X and Y parts in mm and mil, drawn on the board until cleared | Reports › Measure Distance |
| `convert_selection` | the centre lines of tracks and arcs become the outline of a polygon pour, a copper region, a polygon pour cutout, a board cutout or the board shape | Tools › Convert › Create … from Selected Primitives, Design › Board Shape › Define Board Shape from Selected Objects |
| `slice_polygon_pour` | a line cuts the polygon pours of a layer it crosses into separate pours; a dry run only says what would be cut | Place › Slice Polygon Pour |
| `combine_polygons` | overlapping polygon pours of one layer become one pour (the first named is kept) | Polygon Actions › Combine Selected Polygons |
| `subtract_polygon` | takes the outline of one polygon pour out of another | Polygon Actions › Subtract Polygons From Selected |
| `explode_polygons` | the poured copper of polygon pours becomes free regions; the pours are removed | Polygon Actions › Explode Selected Polygons To Free Primitives |
| `move_board_shape` | moves the board outline with its board cutouts, optionally turned in quarter turns and mirrored; nothing else moves | Design › Board Shape › Move Board Shape |
| `annotate` | numbers the designators (quiet), resets them, or forces a new numbering; mode update works like the Annotate window: order of processing, per-sheet start index and suffix, a dry run that returns the proposal | Tools › Annotation (the commands and Annotate Schematics…) |
| `get_project_options` | the project's class generation options (net classes for buses, a net class per component, component classes from `ClassName`, net classes from directives, a component class per sheet), its own differential pair suffixes, its ERC connection matrix (report level per pair of pin / port / sheet entry types) the Error Reporting report mode of each violation type the compile checks, the project parameters and the multi-channel designator format, the net identifier scope, whether ports and sheet entries name nets and whether power ports go before net labels and higher sheets before lower ones, whether local nets get their sheet number | Project › Project Options… |
| `set_project_options` | ticks or unticks those options, adds or removes suffix pairs, sets connection matrix cells (All Off / Warning / Error / Fatal, then single cells with their mirror), sets Error Reporting report modes (all, then single types), removes, adds or changes project parameters, sets the multi-channel designator format, the net identifier scope, whether ports and sheet entries name nets and whether power ports go before net labels and higher sheets before lower ones, whether local nets get their sheet number, presses Set To Installation Defaults on a tab, then OK – written into the project file at once (not an undo step; the answer holds the old values) | Project › Project Options…, OK |
| `number_sheets` | reads or sets the sheet number, document number and sheet count of the schematic sheets; numbers them along the hierarchy | Tools › Annotation › Number Schematic Sheets |
| `run_drc` | batch design rule check of a board: counts per rule type, the first 100 violations with objects and position | Tools › Design Rule Check › Run |
| `get_violations` | the violations the last check of a board left behind, in pages or for one rule type – nothing runs again | the violation markers and the Messages rows of that check |
| `list_dfm_profiles` | the maker profiles the DFM check can run with (bundled: JLCPCB, PCBWay, NextPCB, AISLER, each 2- and 4-layer; and your own JSON files), each with its limits, the maker's capability page and whether the limits were verified; the bundled profiles hold each maker's standard process only (a check its page does not state is not in the profile and is not run) – for a special board (finer lines, thicker copper, other finish) check the maker's capability page and copy the profile into the user profile folder | the Profile box of Tools › DFM Check… |
| `dfm_check` | checks a board against a maker profile: copper, drill, solder mask and silkscreen limits; errors (beyond the minimum) and warnings (below the recommended value), each with objects and position, plus the copper balance; with `files_folder` it checks the Gerber / drill / job files of that folder instead (what the maker receives; findings without objects); offline; in the window it answers when the check is done, the window keeps drawing | Tools › DFM Check… › Run DFM Check (Check: The board design / Fabrication files in a folder) |
| `get_drc_options` | the checker options of a board: report options, how many violations are listed, which rule types are ticked for the batch and the online check | Tools › Design Rule Check… (both pages) |
| `set_drc_options` | ticks or unticks rule types for the batch / online check, sets the listing limit and the report options | the same window and its OK button |
| `generate_outputs` | Gerber X2 + NC drill, pick and place, BOM, ODB++, IPC-2581, test points, drill drawing, board PDF, DXF, STEP, netlist, Smart PDF of the whole project | File › Fabrication / Assembly Outputs, Reports, Export |
| `get_image` | PNG of a sheet or board (whole document or a region) cut from the window's own picture | what you see in the window |
| `save` | saves one document or all modified ones; a new document gets its file name | File › Save / Save All |
| `undo`, `redo` | takes back / repeats the last change of a document | Edit › Undo / Redo |

Every answer has a short sentence and the same facts as structured data. An error is one sentence that says what to
do, with a code: `no_project`, `unknown_document`, `wrong_document_kind`, `not_found`, `outside_project`, `not_allowed`,
`busy`, `invalid`, `failed`.

A project linked to a Workspace of the reference tool (its project file names a managed project) is opened and
saved as usual, but `open_project` and the first `save` of the session answer a `warning`: saving into a Workspace
working copy can conflict with the reference tool's synchronisation, so work on a copy. The window shows the same
warning (when the project opens, and before the first save you start yourself, with Save Anyway / Cancel). A copy
of such a folder carries the same mark, so the warning also appears for copies.

## KiCad projects

`open_project` also takes a KiCad project (`.kicad_pro`, or its folder, or one of its `.kicad_sch` / `.kicad_pcb`
files); the answer says `format: kicad`. The same tools then read its sheets, parts, nets and board, run the checks,
make the outputs and take pictures. Edits are saved back into the project's own files, in the format version they
already have, with everything untouched kept as it was.

Not every edit can be written to those files yet. The rule the assistant can rely on:

- A tool whose change the file cannot hold still makes the change – you see it in the window and undo takes it
  back – but its answer carries `cannot_save` with the document and the reason, in the words File › Save uses.
  `get_status` repeats the reason for every such document.
- `save` then refuses that document with the same reason and leaves its file exactly as it was. Undo the step (or
  the steps) named in the reason and the document can be saved again.
- Saved today: moving, turning and editing what is on a sheet (values, references, labels), new wires, labels,
  junctions and no-connect marks, new parts (see below); on a board moved parts, tracks and vias, new tracks and
  vias, new copper pours. Not saved yet, among others: new power ports, Off Sheet Connectors and sheet ports placed by
  `place_power_port` / `place_off_sheet_connector` / `place_port`.
- `add_document` adds a blank sheet `Sheet<n>.kicad_sch` with its sheet symbol on the root sheet, or the board
  `<project>.kicad_pcb` when the project has none. The name is fixed, so `save` takes it without `file_name`; a new
  sheet and its root sheet are written together. Until then nothing is on disk.
- Parts come from the libraries Place › Part… offers on a KiCad sheet: `list_library_parts` lists them – "Symbols of
  this sheet" (what the sheet file already embeds) and the symbol libraries of the project's `sym-lib-table` that are
  found and switched on – and the symbols of one of them. `place_part` takes a symbol by its `library:Symbol` name;
  `save` writes it into the sheet's own file and embeds a library symbol the sheet did not hold yet, once. A power
  symbol of a library (`power: true` in the list) is placed the same way.
- Design rules of a KiCad board are the net classes and board constraints of the project file. `set_rule` changes
  their values (a class's clearance, track width, via size, …) and `save` writes each changed value into the
  `.kicad_pro` file, touching nothing else. A change that file has no place for (switching a rule off, another
  scope) is refused at once with the reason, and nothing changes.
- Lengths given to the tools land on the nanometre grid of these files (0.3 mm is written as 0.3).
- `create_project` always makes a `.PrjPcb` project; a KiCad project is opened, not created.
- While the other program has a sheet or board open (its lock file lies beside the document), saving that document
  is refused until it is closed there.
- Outputs go to `Project Outputs for <project>` inside the KiCad project's folder, like for any project.

## Limits – what the assistant cannot do

- **Only inside the open project's folder.** Files are written only there; a new document is saved under a plain file
  name in the project folder. No tool deletes or renames a file, and an existing file is never overwritten by a first
  save or by creating a project. Creating a project is the one write elsewhere: a new project file in the folder you
  name. Libraries are only read, from wherever they are – except that `create_symbol` and `import_library_items` add parts to a .SchLib and
  `footprint_wizard` and `import_library_items` add footprints to a library inside the project folder, and
  `set_footprint_model` changes the 3D model of one.
- **New library parts are simple.** `create_symbol` writes a part into a .SchLib inside the project folder at once
  (undo does not take it back): one body rectangle and its pins on the 100-mil grid, the designator, the comment and the
  footprint link – only records known from original library files. A footprint
  no project footprint library holds is not linked (warned too), and an existing file that is not a project document
  is never overwritten. A part made without a comment shows its name as the comment once it is placed. Parts with several sub-parts, other graphics and parameter tables come later.
- **Imported library items keep what the library can hold.** `import_library_items` takes from a `.kicad_mod` the pads
  (position, shape, size, hole, layers), lines, arcs and rectangles on top copper, top overlay, fab and courtyard; from
  a `.kicad_sym` the first unit of each symbol: pins (their ends on the 10-mil grid), rectangles, lines, polygons,
  circles and arcs, the designator prefix, the Value as the part's comment, the description, and the footprint link when a footprint library of the
  project holds that footprint. What is not taken over is listed in the answer, never dropped silently: from a
  footprint back-side and other layers, texts, filled polygons and 3D models; from a symbol further units, the
  alternate body style, texts and pin shapes (hidden pins are written visible, with a warning). A name the library
  already has is refused (footprint) or skipped (part), nothing is overwritten; a file of a newer format version or
  over 16 MB is refused with the reason. There is no undo step for it.
- **On the sheet only.** A part, wire, label, port or power port is refused when its position lies outside the sheet.
- **Sheet symbols come without entries.** `place_sheet_symbol` draws the symbol with its two texts; new sheet
  entries cannot be placed yet, by a tool or in the window. While no sheet symbol of the project has entries, nets join across the sheets by name
  (net labels, ports and power ports of the same name), so a design split over several sheets still connects. A bus
  is a drawing aid here: the signals are joined by the net labels on the wires that leave it.
- **Sheet drawings connect nothing.** `draw_line`, `draw_polygon`, `draw_rectangle`, `draw_ellipse` and `draw_arc`
  make pictures for the reader (a box around a block, an arrow, a divider). A drawn line that touches two pins does
  not join them – only `place_wire` does. Line width (smallest, small, medium, large) and fill are those of the
  window's paused tool unless the call names them; a call does not change what your own next drawing gets. An
  ellipse, and the whole circle an arc is part of, must lie on the sheet. `draw_line` can end in an arrow, a tail, a
  circle or a square (`start_shape`, `end_shape`, `shape_size`).
- **What is left to route.** `get_board` with part `connections` lists the connection lines the window draws:
  every pair of points of a net that copper does not join yet, and `to_route` – 0 means the board is routed.
  Hiding lines (`set_net`, `set_connections`) changes the picture only: hidden lines stay in that list, marked,
  and a rule check still reports the net.
- **A measurement is not part of the board.** `measure_distance` draws its overlay in the window and writes the
  result to Messages; nothing is saved and there is no undo step. The points are taken exactly as given.
- **Objects, never files.** `delete_objects` removes objects from a document as one undo step; on a board only
  what the board editor itself can delete (free tracks, arcs, vias, free pads, fills, strings, copper regions,
  pours) – components stay. Locked board objects are not moved; unlock them yourself first.
- **Drawings are placed as given too.** `place_string`, `place_arc`, `place_fill` and `place_region` put the object
  on the layer you name, exactly where you say: nothing is pushed aside and no rule is checked. Copper placed this
  way (a string, a fill or a region on a copper layer) is seen by `run_drc`; only a region gets a net. A straight
  line on a mechanical or overlay layer cannot be placed yet (the track tool works on copper); arcs, fills, regions
  and strings can.
- **Tracks are placed as given.** `place_track` and `place_via` push nothing aside and check no rule – ask the
  assistant to run `run_drc` afterwards. Board positions are stored on the file's own grid (0.0001 mil).
- **The router decides the path, not the end result.** `route_track` leads one piece of track between two points
  with the window's own router and its rules; when it finds no way, nothing is placed and the answer says how far it
  got. It does not route a whole board by itself, and it does not tell whether the net is complete – `run_drc` does.
  Polygon pours are not obstacles for the router: a track of another net laid through a pour touches its copper
  until the pour is poured again.
- **The transfer is all or nothing.** `update_pcb` executes the changes only when every enabled one
  passes its check; otherwise nothing changes and the failing rows are named. Rows are left out by number, together
  with the name of the list a dry run returned – a list that changed in the meantime is refused. The parts must be
  annotated first, and each part needs a footprint that one of the project's footprint libraries (or the library
  file the part names) holds. New components are put beside the board outline for you or the assistant to move.
  `list_footprints` shows the footprints the project's libraries hold, `set_footprint` gives a part another one and
  `add_existing_document` brings a library file into the project.
  A part deleted on the sheet is removed from the board by the same transfer (its pins leave their nets, a net
  left without pins goes, the footprint goes), and a changed footprint is exchanged; the saved board file no longer
  holds them. When the schematic has far fewer parts than the board, the removals are proposed switched off and
  the answer says so – they run only when the assistant switches them on by number. On a board file holding
  something the removal cannot handle, such a row fails its check and names the reason. A net with a single pin
  is transferred when a net label, power port, Off Sheet Connector or a port that no sheet entry joins is on it;
  with Allow Single Pin Nets every visible pin has a net.
- **Pours start solid and straight-edged.** `place_polygon_pour` makes a solid pour with straight edges and the
  default settings; a new pour removes dead copper, so a pour that reaches no pad or via of its net has no copper.
  `set_polygon_pour` then changes its settings like the Properties panel does (each field is one undo step, and
  `get_board` with part `polygons` reads them back). The board file cannot hold every state yet: an outline-only
  pour with arc edges makes `save` refuse the board and say why – set the value back or undo before saving. Arcs in the outline, the outline's corners and the pour order
  stay in the window. Copper placed after a pour is avoided only after `repour`.
- **Cutouts have straight edges.** `place_cutout` makes a polygon pour cutout or a board cutout from corners; the
  pours around it follow in the same undo step – also when the cutout is later moved or deleted with
  `move_objects` / `delete_objects` (when you switched automatic repour off, the answer lists the pours that wait
  for `repour` instead). Arc edges, reshaping by handles and changing a region's kind stay in the window.
- **Pours and shapes from a drawing.** `convert_selection` needs tracks or arcs whose ends meet in a closed
  outline; an outline with a gap is refused with the place of the open end (the window's question is not opened –
  the assistant may ask for the outer boundary of the copper instead with `outer_edges`). The source tracks stay on
  the board. A pour made this way has no net and Fill Mode None: give it a net and a fill in its Properties – a
  pour with that fill mode cannot be saved yet. `slice_polygon_pour`, `combine_polygons` and `subtract_polygon`
  give outlines with straight edges (arcs become chords); a hole in a result becomes a polygon pour cutout. Each
  command is one undo step that also pours the pours again. `explode_polygons` cannot be reversed except by undo:
  the regions no longer follow the rules.
- **Annotation with a configuration.** `annotate` with mode `update` sets the Annotate window's configuration
  (order of processing, location, Complete Existing Packages, Replace Sub-Parts and, per sheet, include / scope /
  sheet order / start index / suffix), makes the proposal and writes it – one undo step per changed sheet. With
  `dry_run` it only returns the proposal and stores nothing. Without it the configuration is stored as the window
  stores it when it closes: the quiet command uses it from then on, and a .PrjPcb project file keeps it. Matching
  Options, designator locks and leaving out single rows of the change order stay in the window.
- **A new board shape moves nothing.** `set_board_shape` replaces the outline (straight edges) and reports the
  objects left outside it; it never moves or deletes them. Rigid-flex boards (several board regions) are refused.
  Saving a board with a new shape starts that board's undo history again.
  `move_board_shape` moves the outline together with its board cutouts and likewise leaves everything else where
  it is.
- **Adding a document is written at once.** `add_existing_document` puts one more line into the project file
  straight away – undo does not take it back. The file itself is neither copied nor changed. A sheet, a board or
  an output job is accepted only from inside the project folder; a library may lie anywhere, because libraries are
  only read.
- **New footprints come from the wizard and are written at once.** `footprint_wizard` computes the footprint with
  the IPC Compliant Footprint Wizard window's own maths – the same input gives the same pads as the window – and
  writes it into the library straight away, like the window's Finish: no save is needed and there is no undo step.
  Only the wizard's families are made (Chip, MELF, SOIC / SOP, the 3-pin SOT-23, QFN, QFP); other packages, imperial
  size names (0805 …) and 3D models from files are not. The footprint goes into the library you name or the
  project's first `.PcbLib` (the answer names the one used); a name the library already has is refused, and a
  library outside the project folder is never written. A project without footprint library gets a new
  `<project>.PcbLib` in the project folder, added to the project file at once; a KiCad project gets none. The new
  library file starts from a synthetic empty-library layout that has not yet been checked in the reference tool
  (UNPROVEN until measured there) – it reads back in Tracetium before it replaces anything.
- **Project options are written at once.** `set_project_options` is the OK of Project › Project Options…: the
  changed options go straight into the project file – no save is needed and undo does not take them back; the
  answer's `before` holds the old values. Options of rooms and structure classes this version does not act on
  are shown (`kept_only`) and never changed. A KiCad project keeps its classes in its own
  project file: both tools answer with the window's sentence.
- **Rules are applied whole.** `set_rule` changes one rule (values, scopes, enabled, its place among the rules of
  its type, its name), `add_rule` creates one and `delete_rule` removes one – each as the Apply of the Rules editor:
  one undo step, and a change that would leave a rule invalid (a minimum above its maximum, a scope that cannot be
  read, a name another rule has) is refused and nothing is written. A new rule starts as a copy of the type's
  lowest-priority rule; a rule type the board has no rule of can be created only for Clearance and Hole Size. When
  the last rule of a type is deleted, nothing limits what it limited. A changed rule is checked only when
  `run_drc` is called.
- **Rule check: the board's own options.** `run_drc` checks the rule types ticked for the batch check on that
  board (`get_drc_options`). `set_drc_options` changes the ticks the window lets you change – a rule type the
  application does not check yet, or one the board file cannot hold, is refused with the reason and nothing is
  changed. The options are saved with the board and a change is one undo step. `get_violations` reads the result of
  the last check; it does not know about edits made after that check – run `run_drc` again after changing the board.
  A board file without an options record is checked with the defaults and its options cannot be changed.
- **You see every call.** After each tool call the status bar shows `Assistant: <tool> – <result>` for five seconds.
- **The setup of the power analysis asks, it does not guess.** `power_get_setup` proposes nets with the reason for each;
  `name_only` marks those that only have a telling name. Nothing gets into the setup until `power_set_setup` names it, a
  value nobody gave is `null` and stands in `missing`, and a rail with an open load has a current of `at_least_a`, never
  a total. A limit is an `estimate` until you change or confirm it. An unknown net, component or pin is refused by its
  name and nothing changes. A net that devices are on leaves the setup only together with them. Values are plain numbers
  in the unit of their name (`current_a`: 0.35, not "350mA"). The setup is a file of its own beside the project
  (`<board>.TrPdn`); no design file is changed, and its undo steps are its own: `save`, `undo` and `redo` take that name
  (`setup_document`) as their `document`. `save` without a document saves it too, and `open_project` / `create_project`
  are refused while it has unsaved changes. These two tools compute nothing: the voltage drop analysis has no tool yet.
- **The impedance tools show the same numbers as the panel.** `power_run_impedance` never starts with a value missing:
  the first run reads the board and names what is not there (ESR, ESL, loss tangent …), `null` is "not given". `from_user`
  tells your values from those of the board, `evidence` why a part was taken as a capacitor. After a change of the board
  or of a value the old result stays, marked `outdated`. The calculation runs beside the window and Esc or `Cancel`
  there ends it; the tool then answers with an error. A proposal is a text: package and voltage rating are not checked,
  and neither the board nor the setup is changed. `model` and `beta` say what the numbers leave out. When
  `power_set_setup` takes a supply out, its impedance input goes too and `impedance_dropped` names it.
- **Every change is one undo step.** A tool that changes a document makes exactly one step in that document's undo
  history, with the same name the menu command gives it (annotation: one step per changed sheet). Saving a file cannot be undone – work on a copy of anything
  you cannot recreate.
- **Saving a board can renumber it.** When objects were added to a board or deleted from it, saving the `.PcbDoc`
  reads the board anew: the ids of its objects change, the selection is cleared and the board's undo history
  starts again. The assistant reads the ids again with `get_board` after `save`.
- **A filter is yours to change.** `filter` writes its expression into the Filter panel and presses Apply Filter:
  you see the expression there, it is in the panel's history, and a masked result ends with Shift+C. It changes
  the selection and the view only. A misspelt keyword matches nothing – the answer names it and the closest
  known keyword.
- **Your questions stay yours.** While the window shows a question or an open dialog (unsaved changes, Save As,
  Create Project, a running placement or routing tool …) the tools that change documents answer `busy` and name what
  the window is waiting for. A tool never answers a question for you and never discards unsaved work.
- **Checks run only on request.** Nothing is validated in the background; the assistant calls `validate`.
- **No network.** The server has no port and makes no connection; it does not sign in anywhere and has no access to
  any vendor's cloud workspace. Use projects stored as ordinary files.
- **Outputs go to the outputs folder.** Generated files are written to `Project Outputs for <project>` inside the
  project folder, replacing earlier outputs of the same name, exactly like the menu commands.
- **Pictures are what the window shows.** `get_image` brings the document to the front and changes its zoom; the
  picture is never larger than the window draws it, so a bigger window gives a sharper picture. A minimised window
  gives no picture.
- **Sizes.** One request line up to 4 MiB; lists are returned in pages of at most 1000 items; pictures are 400 to
  2000 pixels wide.

## Troubleshooting

- The client reports invalid messages: something else is writing to the program's standard output. Start
  `tracetium --mcp` directly, not through a wrapper script that merges error output into standard output.
- A tool answers `busy`: look at the Tracetium window and finish or close what it shows.
- The client shows no tools: check the path in `command` by running `tracetium --version` in a terminal.
