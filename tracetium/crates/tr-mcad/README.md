# tr-mcad

Read-only MCAD live-link core for Tracetium (`Q-237`, `MIT OR Apache-2.0`). Other programs reach it with
`tracetium --mcad-snapshot <project> [--out <file.json>] [--models-dir <folder>]` and the MCP tool `get_mcad_snapshot`
(`tr-mcp/src/mcad.rs`); the Fusion add-in is in `tools/mcad`:

- **`snapshot`**: Assembly-shaped [`McadSnapshot`] with `boards: Vec<McadBoardEntry>` (1 identity entry for a single board; multi-board assemblies carry distinct 3D rigid `transform_4x4` matrices compatible with `.TrMbd` `brd_` transforms), board geometry (`BoardSpec` outline, cutouts, round holes, oblong slots, and `thickness_mm`), placed parts with lightweight [`McadModelRef`] (`model_id`, `source_path`, `sha256`, `transform_4x4`, `bbox_mm` — never inlining 3D solids or triangle meshes), visible D-112 placeholders (`unsupported: 3d-model <path>`) and [`McadWarning`] diagnostics, plus `harness_3d: Vec<HarnessSegment3d>` and on-demand STEP export (`export_models_dir`).
- **`source`**: Read-only [`ProjectSource`] for `.PrjPcb` / `.PcbDoc` and `.kicad_pro` / `.kicad_pcb` boards and multi-board assemblies (`.TrMbd`), including `.kicad_pcb` footprint `(model ...)` extraction via `tr_io_kicad::sexpr` + `tr_io_kicad::libtable::expand` (`${KIPRJMOD}` and environment variables) and watched-file enumeration.
- **`diff`**: Structural [`McadDiff`] between two snapshots on save or `git pull` (board geometry/transform changes, added/removed/updated placed parts and 3D models, harness 3D segment changes, and new warnings).
- **`watcher`**: Content-addressed [`ProjectWatcher`] using `(mtime_ns, len)` only as a cheap stat gate and SHA-256 content digest as the change key (`Ok(None)` when bytes are identical after checkout or re-save), with 500 ms default poll interval and 5 × 50 ms partial-write retry (keeping the last good snapshot + SHA-256, emitting one `ParseRetryExhausted` warning, returning `Ok(None)`, and retrying on the next poll when all 5 retries fail).
