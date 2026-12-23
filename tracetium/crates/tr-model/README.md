# tr-model – Tracetium document model (v0, PCB side)

Pure data + queries, no I/O, no geometry engine (that is `tr-geom`), no undo (that is `tr-edit`). Dependencies: `serde`, and
`getrandom` for the IDs of our own formats (`our_id`).

Our own formats: `our_id` (stable IDs `<kind>_<32 hex>`), `our_json` (strict JSON reader shared by their text forms),
`harness_lib` + `harness_lib_file` (harness library `.TrHlib`, format note `docs/formats/harness-library.md`),
`assembly` + `assembly_file` (multi-board assembly `.TrMbd`, format note `docs/formats/assembly.md`), `assembly_link`
+ `assembly_check` (connector references against a read board; system nets and the assembly check). Text in, text
out – reading and writing the file itself is the caller's job.

## Conventions (stable – changes are announced in CHANGES.md)
| topic | rule |
|---|---|
| length unit | `Coord = i64`, **1 unit = 10 pm**. 1 mm = 1e8, 1 mil = 2 540 000, RefEDA 1e-4 mil = 254 → mm, mil, inch and RefEDA binary values are exact integers. `units::{mm, mil, um, inch, from_refeda, to_refeda, to_mm, to_mil}` |
| products | coordinate × coordinate overflows `i64` beyond ~3 cm × 3 cm-ish areas – use `units::{cross, dot, dist2}` (i128) or f64 |
| axes | X right, **Y up**, absolute board coordinates; `Board::origin()` is only the user origin |
| angles | `f64` degrees, CCW positive, 0° = +X; `units::norm_deg` → [0, 360) |
| copper layers | `Layer::Copper(0)` = top … `Copper(n-1)` = bottom, n = `Stackup::copper_count()`; signal or plane per `Stackup::copper_kind` |
| other layers | `Overlay/Paste/SolderMask(Side)`, `Mechanical(1-based)`, `KeepOut`, `MultiLayer`, `DrillGuide`, `DrillDrawing` |
| component primitives | stored with absolute positions (transform applied), `component: Some(id)` links them; bottom-side components already mirrored |
| arcs | `Arc`: CCW from `start_angle` to `end_angle`; equal angles = full circle. Contour arc edges: `ArcEdge { center, ccw }` from a vertex to the next |
| IDs | one `u64` counter per board for all kinds, typed wrappers (`NetId`, `PadId`, …), never reused after removal; a reader assigns IDs in file order (deterministic) |
| order | every `Store` iterates in ID order (= creation / file order) |

## Objects
`Board` holds: stack-up (`Stackup`: copper + dielectric entries, mechanical layer names), board shape (outline contour + cut-outs),
`Net`, `NetClass`, `DiffPair`, `Component`, `Pad` (`PadStack::Smd` / `Through` top-mid-bottom + per-layer overrides,
`PadShape::Simple` round/rect/rounded/octagon/chamfered with offset or `Custom` shape, `Hole` round/square/slot plated or not,
mask/paste `Expansion`, per-pad clearance and pour connection overrides), `Track`, `Arc`, `Via` (span `from..=to`,
per-layer diameters, tenting), `Fill` (rotated rectangle), `Region` (copper / polygon cut-out / board cut-out), `Polygon`
(outline + `PourSettings` + cached `fill`), `Text`, `Keepout` (layer set, area/track/arc geometry, what it restricts), `Rule`,
`ComponentBody` (3D body: STEP model reference or extruded outline) and the list of `EmbeddedModel`s (0.3.0).

## Rules
`Rule { priority (1 = highest), scope1, scope2, kind }`. Scopes the model evaluates: All, Net, NetClass, DiffPair, Layer,
Component; anything else stays `Scope::Query(raw)` and is skipped by the resolver. Resolvers: `Board::clearance(a, b, layer)`,
`width_rule`, `via_style`, `diff_pair_rule`; without a matching rule `Board::defaults()` applies (10 mil clearance / width,
50/28 mil via).

## Use
```rust
use tr_model::*;
let mut b = Board::builder(2, mm(1.6));
b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
let gnd = b.net("GND");
let u1 = b.add_component("U1", "SOT23", Point::mm(10.0, 10.0), 0.0, Side::Top);
b.add_smd_pad(Some(u1), "1", Point::mm(9.0, 10.0), Layer::Copper(0), PadShape::rect(mm(0.6), mm(0.7)), Some(gnd));
b.add_track(Layer::Copper(0), Point::mm(9.0, 10.0), Point::mm(20.0, 10.0), mm(0.25), Some(gnd));
let board = b.build();
assert_eq!(board.copper_on(0).len(), 2);
```
`BoardBuilder::from_board(board)` continues editing (`*_mut`, `remove`); `take_changes()` drains the edit journal (added /
modified / removed IDs, 0.3.0). `serde` (JSON) round-trips the whole board.

## For the lanes
Lanes never edit this crate. Requests → `lanes/<lane>/MODEL_REQUESTS.md`; the main runner never edits `lanes/` – it answers in
the model notes (this crate) and lists every change in `CHANGES.md`. After READY, changes stay backward compatible or are announced in CHANGES.md first.
