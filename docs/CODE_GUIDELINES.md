# Code guidelines (binding for every contributor and coding agent)

Scope: all Rust code in `tracetium/` (desktop workspace). `firmware/` and the web repository follow the same rules where they apply.
Standard: **rustfmt defaults + the clippy default lint set with `-D warnings` + the Rust API Guidelines** (naming, common traits,
errors as values). The rules below add only project facts on top of that standard. `clippy::pedantic` is not enabled.

Each rule: `G<n>` – the rule – why – how it is checked. Check kinds: `auto: <test / guard / lint>` = enforced by CI today;
`auto (planned)` = enforcement lands with the next guideline step, until then `review`; `review` = the reviewer checks it with the G26 list.
Existing code that breaks a rule is grandfathered; a change never makes it worse (ceilings may only shrink). Mass refactors are separate queue rows.

## Formatting (G1–G3)
- **G1** `cargo fmt --all` with the workspace configuration (`tracetium/rustfmt.toml`, stable options only, edition = workspace edition 2021).
  Why: zero diff noise between agents. Check: `auto: cargo fmt --all --check` (CI) with the committed `tracetium/rustfmt.toml`.
- **G2** Comment and doc lines ≤ 120 characters; no commented-out code. Why: readable diffs. Check: `review`.
- **G3** English in code, identifiers, comments, commit messages and PR texts. Why: one language for all contributors. Check: `review`.

## Lints (G4–G8)
- **G4** No warnings: `cargo clippy --workspace --all-targets -- -D warnings`. Why: warnings hide real bugs. Check: `auto: clippy (CI)`.
- **G5** Every crate opts into the shared lint table (`[workspace.lints]` in `tracetium/Cargo.toml`, `[lints] workspace = true` in each crate).
  Why: one lint policy, not 22. Check: `auto: tests/code_guidelines.rs` (crate tracetium).
- **G6** `unsafe` is denied workspace-wide. Code that needs it puts `#[allow(unsafe_code)]` on the smallest item (never crate-wide) and a
  `// SAFETY:` comment directly above each `unsafe` block stating why the invariants hold. Why: unsafe stays rare, local and justified.
  Check: `auto: clippy` (`unsafe_code = "deny"`, `clippy::undocumented_unsafe_blocks`); today crates with `#![forbid(unsafe_code)]` /
  `#![deny(unsafe_code)]` keep it.
- **G7** A new `#[allow(clippy::…)]` (or any other `allow`) carries a one-line reason comment on the same item; prefer fixing the lint.
  Existing `too_many_arguments` / `type_complexity` allows are grandfathered. Why: every suppression is a decision someone can review. Check: `review`.
- **G8** No `clippy.toml` threshold changes and no new crate-level `allow`s. Why: thresholds silently raised hide growth. Check: `review`.

## Errors and untrusted input (G9–G12)
Untrusted input = any file opened by the user, clipboard, drag & drop, network, MCP requests, environment, command line.
- **G9** Readers of untrusted input return `Result` with the crate's own error enum (hand-written `pub enum …Error`, the existing style;
  no new `anyhow` / `thiserror` dependency without a decision). Why: callers decide how to report. Check: `review`.
- **G10** No `unwrap` / `expect` / unchecked indexing / narrowing `as` casts on values read from input; use `get`, `try_from`, checked
  arithmetic. Why: a malformed file must never crash the app. Check: `review` + fuzz targets of the readers.
- **G11** Never pre-allocate or loop from an untrusted count without capping it against the remaining record / file length.
  Why: a corrupt count must not exhaust memory. Check: `review` + fuzz.
- **G12** A malformed record becomes an error or a Messages warning – never a panic, never silently dropped. An object kind the app
  cannot draw is a visible placeholder `unsupported: <kind>` plus a Messages warning. `unwrap` / `expect` stay fine in tests and on
  invariants the code itself just established, written as `expect("<why it holds>")`. Why: users see what was not handled. Check: `review`.

## Colours (G13–G15)
- **G13** Chrome and status colours come only from `tr_ui::theme::Palette` (`tracetium/crates/tr-ui/src/theme.rs`), whose values derive from
  the brand tokens `tracetium/assets/brand/tokens.json`. Why: one source for the look and for themes. Check: `auto: theme.rs test
  chrome_and_status_colours_use_semantic_tokens`.
- **G14** Canvas colours (layers, selection, highlights on the sheet / board) come from `tracetium/crates/tr-render/src/palette.rs`
  or from the opened file's own colours. Why: canvas and chrome evolve separately. Check: `review` (+ G13 test for tr-ui sources).
- **G15** A literal colour anywhere else is allowed only in the four categories `token-def`, `design-layer`, `user-color`, `canvas-overlay`
  and only with an entry in `COLOR_GUARD_EXCEPTIONS` (theme.rs). Why: exceptions stay listed and countable. Check: `auto: G13 test`.

## UI texts (G16)
- **G16** User-facing strings follow the UI text catalogue spec (`docs/features/ui-text-catalogue.md`, queue item Q-201) once it is merged;
  until the maintainer decides, that catalogue is a proposal and this file adds no text rules of its own. Always: no competing EDA tool is
  named in user-facing text – file formats by extension only (e.g. "Open .kicad_pro project"); the reference tool is "RefEDA" (AGENTS.md).
  Check: `auto: trademark guard` + `review`.

## IDs (G17–G20)
- **G17** Runtime object IDs use the typed wrappers of `tr_model::ids`; they live for one session and are never written to files.
  Why: no accidental persistence of volatile IDs. Check: `review`.
- **G18** IDs in our own file formats come from `tr_model::our_id::mint` only – never a counter or a hand-built value; a copied object
  gets a new ID. Why: stable, collision-free IDs across edits and merges. Check: `auto: our_id compile_fail doctest` + `review`.
- **G19** IDs read from imported files are kept verbatim and written back unchanged; never re-minted. Why: round trips stay lossless.
  Check: `review` + round-trip tests of the readers / writers.
- **G20** No new ID scheme without a recorded maintainer decision. Why: IDs are part of the file format contract. Check: `review`.

## Module structure (G21–G25)
- **G21** Crate boundaries follow ARCHITECTURE.md §2. UI-side crates are `tr-ui`, `tr-render`, `tr-mcp` and the binary `tracetium`;
  every other crate is an engine crate and never depends on them or on `egui`. `tr-model` depends on no other `tr-*` crate.
  Why: engine logic stays testable headless and reusable by MCP / CLI. Check: `auto: tests/code_guidelines.rs` (dependency test over the manifests).
- **G22** A new window, dialog or panel goes into its own module `tracetium/crates/tr-ui/src/<name>.rs`, not into `lib.rs`; a new
  ui-script goes into the `script` function of its module under `tracetium/crates/tracetium/src/ui_driver/`, not into `ui_driver.rs`;
  a new module goes into `ui_driver/scripts/` and gets its two lines in `ui_driver/scripts.rs`.
  Why: the two largest files are the main merge-conflict source. Check: `review`.
- **G23** No new source file over 3 000 lines; an existing larger file stays under its ceiling in `tests/code_guidelines.rs` (measured
  size rounded up to the next 100; `ui_driver.rs` and tr-ui `lib.rs` have headroom for the G22 appends). A ceiling may only be lowered;
  a file that hits it is split into modules. Why: reviewable units. Check: `auto: tests/code_guidelines.rs`.
- **G24** Public items have at least one `///` line saying what they are for (not how). Why: the crate docs are the API map. Check: `review`.
- **G25** Tests are named after the behaviour they prove (`opening_a_sheet_keeps_hidden_pins_hidden`), never after tracker ids, tools or
  people; a failing test is never weakened, skipped or deleted (AGENTS.md rule 4). Why: test names are the living spec. Check: `review`.

## UI discoverability (G27)
- **G27** Every user-reachable function is findable and finishable without the manual, by an engineer who knows other EDA tools but not ours:
  every action is a button or menu item (a sentence telling the user where to go is never the only way); every empty state carries the
  button that fills it; every own document type has File › New › <type>… and File › Open <type>… and is listed on the Start page; a menu
  that depends on the active document stays listed with its items disabled and a hover text saying why and what to do; rows, tree nodes
  and canvas objects have a right-click menu with their actions; the permanent ui-script of a new UI path starts from the Start page or the
  File menu, never from a direct command. Why: a function users cannot find does not exist for them (owner click-through of 0.8.83).
  Check: `review` with the desktop UX review procedure in `.claude/skills/desktop-ux-review/SKILL.md` (its D-gates are blockers) + the ui-script.

## Review checklist (G26)
- **G26** Every reviewer runs this list on the changed lines and cites the G-number in each finding (e.g. `G10: schdoc.rs:71 unwrap on input`):
  1. G1 / G4 – fmt and clippy clean (CI green on the head)?
  2. G6 – any new `unsafe`: item-level allow + `// SAFETY:` comment?
  3. G7 / G8 – any new `allow`: reason comment, no crate-level allow, no threshold change?
  4. G9–G11 – input paths: `Result`, no unwrap / index / cast on input, counts capped?
  5. G12 – malformed or unsupported data reported (error / Messages / placeholder), nothing silently dropped?
  6. G13–G15 – colours from Palette / canvas palette, or a listed exception?
  7. G16 – user texts: catalogue spec followed, no competing tool named?
  8. G17–G20 – IDs: typed runtime IDs, `mint` for our formats, imported IDs verbatim, no new scheme?
  9. G21–G23 – crate direction kept, new UI in its own module, no file grows past its ceiling?
  10. G24 / G25 – public items documented, tests named by behaviour, no test weakened?
  11. G27 – a user-reachable change: desktop UX review run (D-gates fixed), action is a button / menu item, empty states have their button,
      own documents in File › New / Open, document menus disabled with a reason, right-click menus, ui-script starts from Start page / File?
