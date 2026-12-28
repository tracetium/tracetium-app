# Power analysis: user interface

Status: design for the integration step (Q-415, part PDN-5; built by PDN-6). Nothing here exists in the application yet:
every statement is a PROPOSAL, UNPROVEN until its acceptance test passes.
Baseline: the data contract of `tr-pdn` (Q-411) and the conventions of Tools › DFM Check… (`tr-ui/src/dfm.rs`).

An engineer opens a board and wants to know: *does every load get enough voltage, and where is the copper too thin?*
The answer must be reachable without a manual, in at most five actions on a board whose power source and loads are
already known, and without a surprise: nothing runs by itself (D-049), nothing is written into the design files (D-106).

## 1. Scope

| First version (DC) | Later | Not planned here |
|---|---|---|
| panel with rails, sources, loads, limits | capacitors proposed at places the board does not have | signal integrity |
| voltage map and current density map | impedance of planes with slots, of more than one plane pair | full-wave 3D |
| current arrows, probe | heat of the copper fed back into its temperature | thermal simulation |
| tables of pins, vias, rails, violations | comparison of two runs, what-if edits | automatic changes of copper |
| report file, MCP tools | map in the 3D view | |
| impedance over frequency against a target, proposal of capacitors (section 3.10), MCP tools for both | | package and die of the load |

Release (maintainer, 2026-12-23): Nightly first; part of a public release only after a check on a real board.

Colours of the first version follow the theme; a user-defined colour scale is later work.

## 2. The way through the task

1. Open a board. **Tools › Power Analysis…** opens the *Power Analysis* panel (docked right, beside Properties).
2. **Rails**: tick the nets to analyse. The panel proposes nets and says why; a proposal is never ticked on its name alone.
3. **Sources and loads**: for each ticked net the pins with their role and current.
4. **Limits**: filled in with estimates (section 3.4), marked as such until the user confirms or changes them.
5. **Run Analysis**. The map appears on the board, the tables fill, the worst place is one click away.

The panel shows these as a step strip `1 Rails – 2 Sources and Loads – 3 Limits – 4 Results`. A step with missing data
carries a warning mark; the next useful button is the highlighted one. Every step can be opened at any time.

## 3. Elements and acceptance

Check kinds: **K** = `egui_kittest` test in `tr-ui` (labels as written here), **S** = permanent ui-script `pdn` in both
install tests, on a synthetic board (section 6). A label in `code` is the exact accessible name.

### 3.1 Entry

| Id | Element | Acceptance |
|---|---|---|
| E1 | `Power Analysis…` in the Tools menu, after DFM Check… | K: without a board the item is listed, disabled, hover text `Open a board first`. S: File › Open Project… › board › Tools › `Power Analysis…` shows the panel |
| E2 | `Panels › Power Analysis` in the View menu, not in the default layout | K: the item toggles the panel; Window › Reset Layout removes it |
| E3 | `Analyse Power of This Net…` in the right-click menu of a track, pad, via or pour with a net | K: opens the panel with that net ticked; disabled with a reason on an object without a net |
| E4 | `Clear Power Map` in the Tools menu | K: disabled with a reason without a result; removes map, arrows, markers and Messages rows, keeps the inputs |
| E5 | File › New › `Power Analysis Setup…` | K: asks for the board when the project has several, then shows the panel with an empty setup; disabled with a reason without a project that has a board |
| E6 | File › Open › `Power Analysis Setup…`, and a double-click on the `.TrPdn` file in the Projects panel | K: both open the board of the setup and the panel; a setup whose board is missing says so and offers `Choose Board…` |
| E7 | The Start page lists `.TrPdn` files among the recent documents | K: the entry does the same as E6 |

### 3.2 Rails

| Id | Element | Acceptance |
|---|---|---|
| R1 | Table: tick box, `Net`, `Role` (Supply / Return), `Voltage`, `Why` | K: a net proposed by its net class shows that reason; a net named `VCC` without any other reason is unticked and says `Name only - please confirm` |
| R2 | `Add Net…` with a searchable net list | K: typing part of a name filters the list; Enter ticks the first hit |
| R3 | Empty table: text `No power nets chosen` and the button `Add Net…` | K: both present on a board without proposals |
| R4 | A supply without a return net blocks the run and offers `Choose Return Net…` | K: `Run Analysis` disabled, hover text names the net; choosing a return net enables it |

### 3.3 Sources and loads

| Id | Element | Acceptance |
|---|---|---|
| D1 | Tree supply → regulator → load, one row per device: `Device`, `Kind`, `Pins`, `Value` | K: a three-level test project shows the levels in this order |
| D2 | Kind is a list: `Voltage Source`, `Load`, `Resistor`, `Series Element`, `Regulator`, `Ignored` | K: changing the kind changes the input fields (volts and ohms, amperes, ohms, …) |
| D3 | Values accept units: `2.5`, `2.5 A`, `350mA`, `10 mOhm` | K: `350mA` is stored as 0.35 A; `abc` keeps the old value and shows why |
| D4 | A load without a current is marked `Current missing`; it is never assumed to be 0 | K: `Run Analysis` disabled while a ticked rail has such a load, hover text names it |
| D5 | Total of the loads and capability of the source below each rail | K: the total follows an edit at once |
| D6 | Click a row = select its pins on the board; click a pin on the board = its row | K: selection both ways |
| D7 | Right-click menu of a row: `Select on Board`, `Set Current…`, `Ignore Device` | K: all three present and working |
| D8 | Edits are one undo step each, title shows `*` until saved; saved in our own file beside the project (`.TrPdn`) | S: set a current, File › Save, close, reopen: the value is there and the board file has the same bytes as before |

### 3.4 Limits and physical data

| Id | Element | Acceptance |
|---|---|---|
| L1 | `Allowed drop` 2.5 % of the rail voltage, `Allowed current density` 30 A/mm², `Allowed via current` 0.8 A; each filled in at first and marked `Estimate` | K: a new setup holds these three values with the mark; typing a value or `Confirm` removes the mark of that field only |
| L1a | Hover text of the mark: where the estimate comes from (table below); `Reset to Estimate` in the field's right-click menu | K: the hover text names the source; the reset brings value and mark back |
| L1b | An emptied field = not checked | K: no violation of that kind, its state is `No limit` |
| L1c | The own file keeps whether a limit is an estimate or the user's | K: save and open again keeps the marks |
| L2 | `Copper temperature` (°C) | K: 20 is shown at first together with the word `assumed`; a changed value reaches the problem |
| L3 | Copper thickness per layer, read from the layer stack, not editable here; button `Layer Stack…` | K: a layer without thickness blocks the run, names the layer and offers the button |
| L4 | `Via plating` (µm): from the design, else to be entered | K: missing plating blocks the run only when a via carries current on a ticked net |
| L5 | `Detail`: Coarse / Normal / Fine | K: the choice changes the mesh settings of the problem |

Where the estimates come from (chosen by the maintainer's decision of 2026-12-23 that the fields are not empty; the
values are a proposal and no substitute for the data sheet of the load):

| Limit | Estimate | Reason |
|---|---|---|
| Drop | 2.5 % | Typical allowed voltage variation at the pins of a processor in the TI application report [SPRAC76G](https://www.ti.com/lit/pdf/SPRAC76), section 4, which calls it generic. Half of a ±5 % supply tolerance; the rest is left for the source and for ripple |
| Current density | 30 A/mm² | IPC-2221 fit I = k · ΔT^0.44 · A^0.725 (A in mil²), inner layer k = 0.024, ΔT = 10 °C: a 1 mm wide, 35 µm thick track may carry 1.2 A = 34 A/mm², rounded down. An outer layer (k = 0.048) allows twice as much. Wide copper heats up at a lower density: 10 mm gives 18 A/mm² inside, so a wide plane that is full of current needs a lower limit |
| Via current | 0.8 A | The same fit, inner layer, for the wall of a 0.3 mm drilled hole with 25 µm plating (0.0216 mm²): 0.84 A, rounded down. A larger via carries more: 0.5 mm gives 1.25 A |

The constants are those of the public [trace width calculator](https://www.digikey.com/zh/resources/conversion-calculators/conversion-calculator-pcb-trace-width).
The estimates live in one table in the code, with these reasons as text, so that panel, report and MCP tools say the same.

### 3.5 Run

| Id | Element | Acceptance |
|---|---|---|
| X1 | `Run Analysis`, the primary button; works on a snapshot on a worker thread | K: the window answers input during a run; two runs of the same input give equal results |
| X2 | Progress in the panel and the status bar: `Copper`, `Mesh`, `Solve`, `Tables`; `Cancel` and Esc | K: after `Cancel` the previous result is still shown |
| X3 | Errors in the user's words, with the way out | K: one test per error: `P3V3: J1.1 and U1.1 are not joined by copper` with `Show Gap`; `U1: no way back to the source`; `P3V3: reached through series elements with too many different voltage drops …`; `The calculation did not converge` with `Try Coarse Detail` |
| X4 | A change of the board or an input after the run marks the result `Outdated` (map dimmed, `Run Again`) | K: moving a track sets the mark, Undo to the analysed state removes it |

### 3.6 Map on the board

| Id | Element | Acceptance |
|---|---|---|
| M1 | Switch `Off` / `Voltage` / `Drop` / `Current Density` at the top of the panel | K: each choice is a radio button with its state readable; `Off` draws the plain board |
| M2 | Only the analysed copper is coloured, the rest of the board is dimmed; one layer at a time, following the current layer; `All Layers` shows them in drawing order | K: the scene holds map triangles for the current layer only. S: screenshot |
| M3 | Colour scale with 5 labelled steps and unit, in a corner of the board view; range `Auto` or fixed low / high | K: labels equal the range; a fixed range survives a new run |
| M4 | Colours: one ordered scale from dark to light, readable with colour vision deficiency; copper above a limit is hatched as well, so colour is never the only sign | K: brightness rises from step to step; the hatch is present exactly on triangles above the limit |
| M5 | Interpolation: voltage is smooth between mesh nodes, current density is flat per triangle (that is what is computed) | K: node colours for voltage, one colour per triangle for density |
| M6 | The highest density often sits in a sharp corner and grows with a finer mesh; the scale therefore ends at the 99.5th percentile, the true maximum is in the table with the note `Peak at a corner depends on Detail` | K: one triangle with an extreme value does not change the scale |

The scale is a new group in `tr-render/src/palette.rs` (G14). Map drawing goes into its own module there, the panel into
`tr-ui/src/pdn.rs` (G22).

### 3.7 Arrows and probe

| Id | Element | Acceptance |
|---|---|---|
| A1 | `Current Arrows` tick box; direction of the current, one arrow per screen cell of about 40 px, length by density | K: at any zoom the number of arrows stays below the screen cells; on a straight strip all point along it |
| A2 | Vias carry a mark `up` / `down` with their current | K: the sign follows the solved direction |
| P1 | Pointer over analysed copper: `P3V3 – Top – 3.287 V – drop 13 mV – 8.4 A/mm²` in the status bar | K: the values equal the solved ones at that point; outside copper the text is absent |
| P2 | `Probe` tool: a click pins a label; a second click also gives the difference `A–B` | K: two pinned points show their difference; Esc leaves the tool, `Clear Probes` removes them |

### 3.8 Tables

One tab each; a click on a column head sorts, a double-click jumps to the place on the board and selects the object.

| Id | Table | Columns | Acceptance |
|---|---|---|---|
| T1 | `Rails` | net, drop in mV and %, state, nominal, worst voltage, copper loss, where | K: worst rail first |
| T2 | `Pins` | device, pin, net, voltage, drop, current into the pin | K: sorted by drop; sum of the source currents equals the sum of the loads |
| T3 | `Vias` | via, net, layers, current, voltage across, state; the hole of a component pin is `not checked`, the current in its wall is not known | K: a via above the limit is first and marked |
| T4 | `Violations` | kind, net, value, limit, place | K: same rows as in Messages; a limit that is an estimate is shown as `2.5 % (estimate)`; with all three fields emptied the table says `No limits set` with the button `Set Limits` |
| T5 | `Assumptions` | what was assumed and why | K: 20 °C and every limit that is still an estimate appear here |
| T6 | Right-click menu: `Jump to Place`, `Copy Row`, `Copy Table` | | K: `Copy Table` gives tab-separated text with a header |

State texts are `OK`, `Over limit`, `No limit`; against an estimate `OK (estimate)` and `Over limit (estimate)`. `OK` never appears
without a limit.

### 3.9 Report

| Id | Element | Acceptance |
|---|---|---|
| O1 | `Write Report…` writes `Project Outputs for <project>/Power Analysis - <board>.html` | S: the file exists and holds the worst rail; without a result the button is disabled with a reason |
| O2 | Content in this order: result per rail, violations, picture of each map, tables, inputs, limits with the words `Estimate - change it to the value of your design` where the user did not confirm them, assumptions, detail and residual, version | K: all headings present; the words appear for each unconfirmed limit and only there; the same result gives the same bytes apart from the date line |
| O3 | A result that is `Outdated` is named so in the first line | K |

### 3.10 Impedance

`Impedance` stands after the steps of the strip, as it needs only step 1: how large is the impedance the load sees between
10 kHz and 1 GHz, and where is it above the target? The planes, vias and capacitors come from the board
(`tr-pdn-ac-extract`), the numbers from `tr-pdn-ac`. The input is kept per supply in the `.TrPdn` file.

| Id | Element | Acceptance |
|---|---|---|
| Z1 | Lists `Supply`, `Return`, `Load`, `Seen from` (when the load reaches the planes through several vias) | S: the load is chosen from the parts that are on both nets |
| Z2 | `Calculate Impedance` reads the board, then calculates; on the worker thread, with `Cancel` and Esc | K: the same numbers as the calculation alone; far below the resonances the numbers of the parts in parallel, worked out in the test; a cancelled run gives nothing |
| Z3 | A value neither the board nor the user gives (ESR, ESL, loss tangent, output of a regulator) is `missing`, named at the button, and there is no curve | K: both missing values of the test are named; S: the button is off until they are typed |
| Z4 | Capacitors with equal values and equal evidence share one set of fields; the reason why they are capacitors stands under their names; the tick leaves a part out; a part that only its designator calls a capacitor is asked about; a place without a part is not calculated | K: C2 to C4 together, C5 not fitted; one value for three parts is one Undo step |
| Z5 | Chart with logarithmic axes: curve, peaks (filled) and dips (open), target line, shaded frequencies above the target; the pointer reads the nearest point. Below it in words: highest value, bands above the target, resonances, cautions of the calculation | S: `Above the target of 82.5 mOhm from 10 kHz to 169.8 kHz` |
| Z6 | `Target`: voltage (from step 2 when empty), ripple, current step. Without them the curve is drawn and not judged | K: another target does not make the result outdated |
| Z7 | A change of the board or a value marks the result `Outdated`; the board is read again only when it or what is read from it changed | K |
| Z8 | `Capacitor Proposal`: free places (parts that are not fitted, and parts the user has unticked), parts of the rail with all values known, `Add Part` for others with name, capacitance, ESR and ESL; `Propose Capacitors` on the worker thread | K: the same choice as the search of `tr-pdn-ac` alone; a missing value, target or place is named; a cancelled search gives nothing. S: 10 µF at C5 brings the rail below 82.5 mOhm from 100 kHz to 2 MHz |
| Z9 | The proposal says per capacitor its resonance and the worst place before and after it, what was tried and not needed, and from which frequency no part at these places can help. A target that is not reached is said, never as proof that there is no solution. The chart shows the rail with the proposal dashed | K: board and setup are the same before and after |
| Z10 | `Write Report…` writes `Project Outputs for <project>/Impedance - <board>.html` with every rail whose result fits: chart, bands above the target, parts, proposal, assumptions, formulas. The page of section 3.9 holds the same section. An outdated rail is not written; Messages names it | K, S: the file exists and holds the proposal; without a result of now the button is disabled |
| Z11 | A new result scrolls to the chart; drawing the panel never changes the setup | K |
| Z12 | A rail whose impedance is outdated is named in the report instead of shown; a proposal says what it does not check | K |

Limits of the model, said beside the button: the supply and the return are one pair of planes, taken as a rectangle of the
same area; other layers, slots, and the package and die of the load are not in it.

## 4. MCP tools

Names and answers follow `docs/mcp.md`: board coordinates in mm, one undo step per change, plain words for errors.

| Tool | What it does | Same as in the window | Acceptance (K, through the MCP session) |
|---|---|---|---|
| `power_get_setup` | rails, devices, limits, proposals with their reason, which limits are estimates, what is still missing | the panel, steps 1 to 3 | a board without setup answers with proposals and an empty rail list |
| `power_set_setup` | sets rails, devices and limits; only what is named changes | editing the panel | one undo step; an unknown net or pin is refused by name, nothing changes |
| `power_get_impedance` | input, missing values and results of a rail, outdated ones marked | Impedance part (section 3.10) | reading makes no setup and no step |
| `power_set_impedance` | changes the input of a rail; only what is named changes | its fields | one undo step; an unknown name is refused, nothing changes |
| `power_run_impedance` | reads the board and calculates; the answer comes when the worker is done | Calculate Impedance | the numbers of the panel; a missing value is named and nothing is calculated; a cancel is told |
| `power_propose_capacitors` | the capacitor proposal with reasons | Propose Capacitors | the proposal of the panel; board and setup stay as they are |
| `power_analyse` | runs the DC analysis, returns rails, violations, assumptions and the worst 20 pins and vias | Run Analysis | same numbers as the panel; missing data is an error that lists every missing item |
| `power_result` | more rows of a table, or voltage and density at a point | tables, probe | `outdated: true` after a change of the board |
| `power_show_map` | shows a map on a layer, so that the picture tool can look at it | map switch | the panel shows the chosen map |

`power_analyse`, `power_result` and `power_show_map` do not exist yet. `power_analyse` runs only on request, like the
button. A reply never calls a rail good when no limit is set, and it says when the verdict rests on an estimate.

## 5. Texts that protect the user

- Beside every result: `DC only - no ripple, no noise, no heating by the current itself`.
- With every result, in the panel and in the report, until a measured board has confirmed the calculation:
  `Beta: checked against hand calculations, not yet against a measured board.`
- Every assumption of the extractor and the solver (default plating, slots as round holes, islands without a pin, current
  split over several pins) is a row of T5 in plain words; the panel shows their number beside the result.
- Accuracy: no percentage is promised in the window until the reference cases (`tr-pdn-cases`) pass on the shipped solver.

## 6. Test board and script

Synthetic board `sample_pdn`: two layers, 35 µm; connector J1 (3.3 V, ground), load U1 with two supply pins, a 2 mm track of
50 mm, a layer change with four vias, a ground pour. It has the geometry of the cases `dc-supply-loop` and `dc-via-row`,
so the expected drop is known from `tr-pdn-cases`.

In tests it is `tr_pdn_cases::sample_board`; as a file it is `Power/Power.PcbDoc` of the sample folder
(`tracetium --write-sample`). A test compares the two.

Script `pdn` (both install tests): File › Open Project by Path… → open the board → Tools › `Power Analysis…` → tick `P3V3`,
return `GND` → J1 a Voltage Source of `3.3 V`, U1 a Load of `2 A`, `Via plating` `25 µm` → `Run Analysis` → `Current Density`
→ table `Rails`, double-click → `Write Report…` → File › Save. Checks: both drops in the report within 1 % of the stored
values, setup file present, board file not written.
A second script `pdnerr` deletes the ground pour (deleting the track is not enough: U1 has a second supply pin), runs again
and expects the sentence of X3 and `Show Gap`; after Undo the first result fits again.
A third script `pdnsch` runs on `PowerSheets/PowerSheets.PrjPcb`, the same board with a schematic of two sheets: the
power ports give the nets (`Tick 2 Proposed`), the pins of type Power give the load, the drops are the same.
A fourth script `pdnz` runs on `PowerPlanes/PowerPlanes.PrjPcb`: 40 mm x 20 mm of `P3V3` over `GND`, regulator U2, load U1,
C1 of 10 µF, C2 to C4 of 100 nF and C5, which is not fitted. It goes through section 3.10 from the first reading, which
names the missing values, to the curve and the saved setup.

With a schematic the pins of a part and their nets come from there, the copper from the board. Where the two differ:

- a pad that the board has on an analysed net and the schematic elsewhere carries no current; T5 names it under
  `Schematic and board differ`,
- a pin that the schematic has on an analysed net and the board elsewhere, or a part the board does not have under that
  designator, gives no result; the sentence names the pin,
- a net the board does not have keeps `Run Analysis` off; the sentence beside it names the net.

A pad without a name belongs to no pin, with or without a schematic: it carries no current and T5 names it under
`Copper to look at`.

## 7. Usability review of this design

Reviewed on paper with the desktop UX procedure (G27); it is repeated on the running application.

| # | Finding | Gate | Severity | Answer in the design |
|---|---|---|---|---|
| 1 | A user looks for this in Tools, in the net's menu or in Reports | D1 | major | E1, E3; the report button is in the panel, a Reports entry is not needed |
| 2 | Empty rail table leaves the user stuck | D2 | blocker | R3 |
| 3 | Item missing without a board | D4 | blocker | E1 listed and disabled with a reason |
| 4 | Rows without a context menu | D5 | blocker | D7, T6 |
| 5 | Several steps, no hint which is next | D7 | blocker | step strip, missing data named at the button |
| 6 | An old map on a changed board misleads | visibility of state | major | X4 |
| 7 | `OK` without a limit, or against a limit nobody confirmed, reads as approval | match with the user's world | major | states `No limit` and `OK (estimate)` |
| 8 | Red to green scale fails with colour vision deficiency | accessibility | major | M4 |

Repeated on the running application (window 1280 × 800, panel docked beside Properties, about 220 points wide):

| # | Finding | Gate | Severity | Answer |
|---|---|---|---|---|
| 9 | The fields for voltage and current lay right of the panel's edge; the footer asked for a value nobody saw | recognition over recall | blocker | in a narrow panel the pins and each field have lines of their own |
| 10 | The marks and buttons of the limits and the reason of a proposed net were cut off the same way | visibility of state | major | they stand below their field or net in a narrow panel |
| 11 | After the source was added the list of parts folded and nothing said that a load is needed | D7 | major | the list stays open and the text asks for a Load |
| 12 | A new part needs a value at once, its field had to be looked for | flexibility | minor | its first field takes the keyboard |
| 13 | A net named `P3V3` was not proposed | match with the user's world | major | a sign written as the letter P or N is read |
| 14 | `Drop in %` pushes `State` out of sight in a narrow panel | visibility of state | minor | open: scroll or widen the panel; a row over a limit is red |

The setup is a file of its own beside the project (`.TrPdn`, Q-413), so gate D3 (File › New / Open) applies: E5 to E7.

## 8. Order of work for the integration

1. Panel with steps 1 to 3, own file, undo (E, R, D, L).
2. Run, errors, tables, Messages (X, T).
3. Map, scale, probe (M, P), then arrows (A).
4. Report and MCP tools (O, section 4), scripts `pdn` and `pdnerr` in both install tests.

Each step is usable alone; step 2 already answers the question of the first section in numbers.

## 9. Decided and open

Decided by the maintainer on 2026-12-23: Nightly first, a public release after a check on a real board; limits are filled in
with estimates. Open: the three values in section 3.4 are a proposal.
