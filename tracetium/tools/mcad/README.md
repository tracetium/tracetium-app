# Mechanical design programs

- **SolidCraft:** the live link is part of Tracetium: Assembly or Tools › Live Link to SolidCraft…. It installs the plugin
  `crates/tr-solidcraft-plugin` into SolidCraft, places boards and assemblies in the open design and updates them after a
  save. A board or part moved in SolidCraft and a board cut there are offered in the same window; nothing changes in
  Tracetium until the offer is accepted, and nothing is written until the document is saved. Holes and cutouts made in
  SolidCraft are not taken over yet. `solidcraft_plugin.sh` builds the plugin package; a program built with `TRACETIUM_SOLIDCRAFT_PLUGIN=<package>`
  carries it.
- **Fusion:** Tools › Live Link to Fusion… installs the add-in below.

# Boards from Tracetium in Fusion

The add-in `tracetium_fusion_live` shows the boards of a Tracetium project or multi-board assembly in a Fusion design and
updates them after every save. The project is only read; changes made in Fusion do not go back.

**State: UNPROVEN in Fusion.** It is written from the public API reference and tested against a stand-in for that API
(`test_fusion_live.py`). Reports from real use are welcome as issues.

## Install

In Tracetium choose Tools › Live Link to Fusion… › **Install Add-In**, then start Fusion again. The same window updates
and removes it. It is put into the folder `Autodesk/FusionAddins` of the user, which Fusion searches at its start.

## Use

The panel Utilities › Add-Ins has three new buttons:

- **Link Tracetium Boards…** asks for an assembly (`.TrMbd`), a project (`.PrjPcb`, `.kicad_pro`) or a board (`.PcbDoc`,
  `.kicad_pcb`) and shows its boards in the open design. The first time it also asks where Tracetium is, unless it is in
  the usual place. The design remembers the project.
- **Update Tracetium Boards** reads the project again without a change.
- **Unlink Tracetium Boards** stops following the project. The boards stay in the design.

After you save in Tracetium the design follows within a few seconds:

- A board moved in the assembly moves in Fusion. Nothing is imported again.
- A board with another outline, hole, part or model is replaced inside its component `Board <name>`. The component
  stays; joints to faces inside the old board have to be set again, and anything you added inside that component is
  removed with the old board. Put your own parts beside it.
- A board removed from the assembly is removed. Boards that did not change are not touched.
- While a Fusion command is open, or another workspace than Design, the update waits until you are back.
- A board whose file cannot be read stays as it was, and a message names it. The others are updated.

What was updated, and models that are missing, is written to Fusion's Text Commands window. If a file cannot be read, one
message says so and the boards stay as they were.

## Other mechanical design programs

The add-in is a thin layer over a command any program can call:

```
tracetium --mcad-snapshot <project> --out snapshot.json --models-dir <folder>
```

`snapshot.json` has the boards with outline, holes, parts and placement in mm. `files` names the STEP file of each board
(`board:<board_id>`), `transform_4x4` is where the board stands in the assembly, and `watched_files` are the files whose
change gives a new snapshot. The folder of STEP files is written first and the JSON last, as a whole.
