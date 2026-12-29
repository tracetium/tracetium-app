# Tracetium – architecture (D-050, owner 2026-10-30)

One native Rust process (no WebView, no local HTTP server, no sidecar).

## 1. Principles
1. **One process, one executable.** No server, no listening port, no sidecar, no embedded browser, no Python at runtime.
   Background work = threads inside the process. External programs only as optional, user-triggered tools
   (FreeCAD for MCAD round trips, ngspice for simulation) – started on demand, never required to edit.
   The program works without a network. Its only connection: opening Help › Quick Guides… downloads the texts of the
   guides from tracetium.com (docs/guides.md); it can be switched off there and never runs with `--mcp`.
   Encryption is the system's own (on Linux the installed OpenSSL 3 library); no C code is compiled for it.
2. **Rust only.** No C/C++ in the build. A C++ library via FFI only after an owner decision (fallback, e.g. OpenCascade).
3. **Licence: MIT OR Apache-2.0** (dual, Rust convention). Consequences:
   - **Clean room.** Never read, copy or translate source code of GPL/AGPL projects – KiCad (GPL-3), AGPL format libraries,
     LibrePCB, Horizon EDA, gEDA, FreeCAD internals. Allowed: their documentation, published papers/specs, running their
     binaries as black boxes to observe behaviour, comparing outputs.
   - Formats are re-derived from files, format notes and black-box runs of RefEDA. When unsure whether a source is ours: treat it as not ours.
   - Dependencies: MIT / Apache-2.0 / BSD / Zlib / MPL-2.0 / Unicode only; `cargo deny` gate in CI.
   - Fallback (owner): if the clean-room router fails, a GPL-3 route with a translated KiCad router stays possible LATER –
     owner decision only (it would turn the whole project GPL-3).
4. **Checks never run by themselves** (D-049). ERC/DRC only on user command; house rules of a team = optional rule pack, off.
5. **Done = proven in the installed app** (rule 9 / D-048) – headless UI tests drive the real binary.
6. **Trademark (D-041):** the reference EDA tool whose file formats we read/write is called **RefEDA** everywhere (code, crate names, docs, commit messages, reports). Its real name may appear only in the files listed in `trademark_allowlist.txt`; the trademark guard and the sync task refuse anything else.
6a. **Nothing private or person-related in the tree (D-072):** the repository holds no test over private designs or
   their reference outputs and no name of a person, company or private project – tests run on synthetic samples and
   public files only; comparisons against local reference designs live outside the repository. The name and
   private-data guards (`tracetium/tools/check_names.py`, `check_customer_data.py`) are generic scanners: their terms
   come from the file named by `TR_GUARD_PATTERNS` (CI: the Actions secret of that name) and they fail without it.
7. **Performance budgets are tests**: pan/zoom/drag 60 fps (frame p95 < 16 ms) on the largest corpus board/sheet; open
   project < 1 s for schematics; app start < 1 s (cold, no extraction).
8. **Code guidelines:** formatting, lints, errors / untrusted input, colours, IDs and module rules are in `docs/CODE_GUIDELINES.md` (binding).

## 2. Structure (cargo workspace `tracetium/`)
| crate | content |
|---|---|
| `tr-model` | document model: project, schematic (sheets, parts, pins, wires, labels, ports, sheet symbols, harness), PCB (layers, stack-up, pads, tracks, vias, arcs, regions, polygons, rooms, rules), library parts; stable object IDs |
| `tr-edit` | command pattern: every edit = command → undo/redo, transactions (drag = one transaction), dirty tracking |
| `tr-conn` | connectivity / netlist (multi-sheet, hierarchy, harness, variants), incremental |
| `tr-geom` | geometry: R-tree spatial index (`rstar`), polygon booleans / offsets (`i_overlay`), clearance, pour fill |
| `tr-dim` | dimension geometry: lines, arrow heads, texts and handles of the ten board dimension kinds from the values of a record; no file or UI code |
| `tr-io-refeda` | SchDoc / PcbDoc / PrjPcb / SchLib / PcbLib / OutJob / BomDoc read + write via OLE (`cfb`), clean room |
| `tr-io-*` | KiCad, Eagle, PADS, Gerber import; later own open text format (owner decision later) |
| `tr-out` | Gerber X2, NC drill, ODB++, IPC-2581, BOM, pick & place, netlists, reports, vector PDF (`krilla`), DXF |
| `tr-check` | ERC, DRC (on demand); rule packs (house rules = optional data file) |
| `tr-route` | interactive router: walkaround, push & shove, diff pairs, length tuning – clean room |
| `tr-fanout` | Route menu: which tracks, arcs and vias Un-Route removes; stubs with vias for SMD pads (Fanout), every place asked of the online check through `tr_check::fit` |
| `tr-3d` | STEP export of the board assembly (board solid + placed component STEP models, transform only – no CAD kernel); 3D view via `truck` tessellation, mesh cache (glTF) next to the library, FreeCAD conversion as fallback |
| `tr-render` | GPU renderer (`wgpu`): one 2D pipeline for schematic + PCB (instanced primitives, tessellated polygons, text via glyph atlas), layer colours, selection/hover overlays |
| `tr-ui` | `egui` + `egui_dock`: menus, tabs, Projects / Properties / Messages / Navigator / Components panels, dialogs, keyboard + mouse map (RefEDA behaviour, W97 spec) |
| `tr-mcp` | optional Claude MCP server over **stdio** (Claude starts `tracetium --mcp`); never a listening port |
| `tracetium` | the binary |

Threads: UI thread renders and edits the model; jobs (outputs, checks, import, router search) run on a worker pool on a
snapshot of the model and post results back. No global lock held across a frame.

## 3. Testing
- **Oracle tests:** every reader/writer/output is compared with recorded RefEDA reference files and black-box tool runs; reference
  sets built from private designs stay outside this repository.
- **UI tests:** `egui_kittest` (AccessKit tree) drives the real app headless: open project, every sheet draws, drag, wire,
  Ctrl+double-click sheet symbol, menus. Install test: install → launch → same script → uninstall.
- **Budgets:** frame-time and open-time tests on the largest corpus files (CI on Linux, local runner on Windows).
- Private data rules unchanged: corpus never leaves the PC; CI uses synthetic files.

## 4. Packaging
Windows NSIS (+ MSI later), Linux AppImage/deb, macOS dmg (ad-hoc signed until Developer ID). One binary + assets.
Target installer size 20–40 MB (estimate). Build: plain `cargo build --release` + packager (`cargo-packager` or similar).

## 5. Phases (each closes with an installed-app test)
- **R0 Skeleton:** workspace, licence files, `cargo deny`, CI (Linux on GitHub, Windows runner), packaging,
  empty window with docking + menus, install test.
- **R1 View:** open PrjPcb, read all SchDocs + PcbDoc, render every sheet and the board, pan/zoom 60 fps, Projects tree,
  Ctrl+double-click sheet symbol, tabs.
- **R2 Schematic edit:** select, drag (rubber-band wires), wire/bus/label/port/power port/part placement, properties,
  undo/redo, save SchDoc (oracle round trip), Project › Validate (ERC on demand).
- **R3 PCB edit:** select/move, tracks/vias, polygons + pour, DRC on demand, layer stack, router walkaround → push & shove.
- **R4 Outputs:** Gerber/drill/ODB++/IPC-2581/BOM/P&P/PDF vs oracle; OutJob, variants, release.
- **R5 Libraries:** SchLib/PcbLib edit, component DB, library wizard.
- **R6 3D / MCAD / harness / multiboard:** tr-3d, FreeCAD round trip, harness, multiboard, Draftsman.
Parallel lane **L3D** (independent of R1–R3): tr-3d STEP export + truck tessellation spike, own crate, no shared files.
