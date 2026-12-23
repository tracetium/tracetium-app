# Tracetium brand & UI system (2026-10-25)

The design pages themselves are not part of the repository. `tokens.json` = every colour as sRGB hex
(oklch values converted). This file = what the app and the installer must implement. **Workspace v2 is the target** for the
main window (v1 = earlier variant, reference only). Character: precise, technical, calm – neutral greys + ONE accent (signal cyan).

## 1. Logo / app icon
- The "T" is one routed trace: a top bar whose ends drop at 45° chamfers, and a stem that ends in a via – the only place
  the accent appears (Q-132: replaced the earlier "E" mark; same grid, stroke, via and tile). Bitmaps: `tools/brand_icons.py`.
- 32-unit grid, trace 2.6, via ring Ø 4.3 stroke 1.8, tile radius 7. ≤ 24 px: pixel-hinted 16-grid version (trace 2 px,
  solid via dot, 1 px tile border). Files: `logo-dark.svg`, `logo-light.svg`, `logo-dark-16.svg`, `logo-light-16.svg`.
- Export set (done): `icons/tracetium-{16,20,24,32,40,48,64,128,256,512}.png` + `icons/tracetium.ico` (16–256; ≤ 24 hinted).
- Wordmark: IBM Plex Sans SemiBold, tracking −1.5 %, text "Tracetium".

## 2. Colour – dark theme (default, Workspace v2)
| token | use | hex |
|---|---|---|
| bg0 | chrome (menu, title, status bar) | #1d1f22 |
| bg1 | panels | #232529 |
| bg2 | raised (inputs, cards) | #2a2c31 |
| bg3 | hover | #34373c |
| ln | divider | #33363b |
| ln2 | border | #44474e |
| tx | text | #eceef0 |
| tx2 | secondary text | #b4b8be |
| tx3 | tertiary / disabled text | #8f939b |
| ac | accent (selection, focus ring, primary button, active tab marker) | #3cc7ce |
| acS | accent soft (selection fill) | accent at 15 % alpha |
| acTx | text on accent | #0a1416 |
| err / wrn / inf / ok | status | #f66d67 / #f3b94c / #73b1e6 / #65c98c |

**Documents keep their own colours (owner 2026-11-07 – overrides the design pages):** the schematic SHEET is drawn with the
document's own sheet / border / object colours (normally a white or light sheet, as in the reference tool) – never re-coloured
by the theme; only the area outside the paper uses the brand canvas grey. The sheet border with reference zones (numbers along
top/bottom, letters along left/right) is drawn when the document has it on. PCB layer colours come from the board's own layer
colour settings when present; the palette in `tokens.json` (`pcb_layers`, `schematic`) is only the fallback for documents
without colour data and for new documents. The brand theme applies to the application chrome (menus, panels, tabs, Active Bar,
Inspector, dialogs).

## 3. Type (logical px; scale with the OS DPI – 4K at 150–200 % = 18–24 device px)
- IBM Plex Sans: 20/600 dialog title · 13/600 panel title, Inspector · 12/400 UI body (menus, tree, table rows) · 10.5/600 SECTION LABEL (caps).
- IBM Plex Mono: 11.5 coordinates (`X 258.000 Y 146.050 mm`) · 10.5 shortcuts, codes, values (`Ctrl+Shift+P`, `ERC-014`, `0.150 mm`).
- ALL numbers, coordinates and codes in monospace so columns line up. Small text ≥ 4.5 : 1 contrast in both themes.
- Fonts: IBM Plex is SIL OFL 1.1 – bundle the TTFs with their OFL licence text (font licence, not a code dependency; note it in
  the licence listing). Owner may veto; fallback = egui default fonts with the same sizes.

## 4. Icons
16 px grid, 1.25 stroke, round joins/caps, `currentColor`. All glyph paths are in `design/TrIcon.dc.html` (move, select, wire,
bus, netlabel, port, power, gnd, part, junction, noerc, text, route, via, polygon, measure, undo, redo, search, zoomfit, grid,
check, layers, cube, folder, proj, filesch, filepcb, filelib, out, chevrons, close/min/max, plus, filter, more, err/wrn/inf,
sun/moon, tune, eye, lock, play, pin). Render them as vector (egui `Shape::path` / tessellated), not bitmaps. Toolbar shows the
shortcut next to the tool name in tooltips (Wire W, Bus B, Net label L, Port O, Power P, Part A, Junction J, No-ERC X, Text T,
Route R, Via V, Polygon P, Measure M, Select S, Layers ⇧S, 2D/3D 3, Run check F7, Fit Ctrl+0) – keep the RefEDA-compatible
keymap where it differs (RefEDA keys win; the design labels are illustrative).

## 5. Components
- Buttons 28 px (small 24): primary = accent fill + acTx text, secondary = bg2 + border ln2, danger, focused (2 px accent ring), disabled.
- Inputs 22–24 px, label left, value monospace with unit (`0.250 mm`), inline error text under the field in err colour
  ("Must be ≥ 0.100 mm (fab minimum)"); segmented controls (Corner mode 45° / 90° / Arc); toggles; search field with icon.
- Toasts bottom-right with an action ("Gerber output written · 14 files – Open folder"; "DRC finished · 1 error, 1 warning – Show").
- Dialogs: title 20/600, body, buttons right (Cancel / primary), Ctrl+Enter = primary.

## 6. Main window – Workspace v2 (see the design page for exact geometry)
- Menu bar: File Edit View Place Design Route Tools Reports Window Help + in the title area a **command palette** field
  "<project> — search commands, parts, nets" (Ctrl+Shift+P).
- Left: Projects / documents panel with a filter field; edge tabs for collapsed panels.
- Centre: document tabs (dot = unsaved), canvas; floating tool strip over the canvas; sheet title block.
- Right: **Inspector** (collapsible) – sections GENERAL / PLACEMENT / PARAMETERS (count) with editable fields; while routing it
  shows net, layer, width, rule, via, clearance, MODE (Walkaround / Push / Ignore), corners (45° / 90° / Arc), LENGTH.
- Bottom: Messages panel (tabs Messages · Compile log · Find results; columns Code, Description, Document, Location (mm), Source; filter).
- Status bar: mode hint ("Wire · Space corner mode · Bksp undo vertex · Esc finish"), X / Y (mm, mono), Grid, Snap, Units, Zoom.
- PCB: layer-set picker (sets + Edit layer sets… + Single layer), 2D / 3D switch, board info chip ("4 layers · 60.00 × 40.00 mm").
- Light theme available (View › Theme); canvases stay dark.

## 7. Windows installer (NSIS) – shown 1:1 in the identity page §05
- `sidebar.bmp` 164 × 314 (Welcome + Finish pages), `header.bmp` 150 × 57 (inner pages): dark tile, logo, "Tracetium",
  "Schematic · PCB · Outputs", version + "x64". Generate the BMPs from the logo SVG at build time or commit them (24-bit BMP).
- Pages and texts: 1 Welcome ("Welcome to Tracetium <ver> Setup" – "This wizard installs Tracetium, an electronics design tool for
  schematics, PCB layout, libraries and fabrication outputs." – "Close other running copies of Tracetium before continuing.
  Click Next to continue."), 2 Install location (Destination folder + Browse…, Create desktop shortcut, optional
  "Open with Tracetium" for the supported design files – NEVER the default handler (existing rule), Install example project),
  3 Progress, 4 Finish ("Completing Tracetium <ver> Setup", Launch Tracetium, Show release notes). Primary button accent-coloured
  where NSIS allows; installer and uninstaller icon = `icons/tracetium.ico`.
- The design mentions own file extensions (.esch/.epcb/.elib/.eproj) – NOT in scope now (the app reads/writes the reference
  formats); only the optional Open-with entries for the formats the app already opens.

## 8. Splash – 640 × 360, 1–3 s while the app starts
Logo + "Tracetium" + "Schematic, PCB layout, libraries and outputs", status line with a step + count and a progress hairline
(accent), version + build, "© 2026 Tracetium Project". Sequence: Starting engine → Loading netlist core → Indexing footprints · n →
Restoring workspace → ≤ 3 s fade out 120 ms → main window. No animation except the hairline, no dismiss button. If start-up is
already < 0.5 s, show no splash (never slow the start down to show it).

## 9. Names
No personal names, no company names in any of this (the design uses "Tracetium Project" as the copyright holder – keep it).
