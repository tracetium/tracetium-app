# English UI text catalogue

Status: specification and candidate inventory only (Q-201 step 1, D-126).
Baseline: `b6ad75b9df9423b495fa99fd3db74b578c9e4a5d`.
This document is the source of truth for catalogue policy; other feature specs,
including Q-221, reference it rather than define another policy.

## Result and boundaries

One compiled English catalogue in `tracetium/crates/tr-ui/src/text.rs` owns
application-authored UI captions and presentation formatters. Typed semantic keys
and typed formatter arguments make unknown keys a compilation error. There is no
runtime language file, process, translation service or wording redesign.
Equal spelling does not imply equal meaning: a menu action and an electrical
property can need distinct keys. Preserve every existing English byte, punctuation,
shortcut, plural branch, numeric precision and unit. Preserve accessibility text
alongside visible labels. Do not concatenate translated-looking fragments around
user data; one formatter owns the complete sentence and its opaque arguments.

Step 1 changes only this document and JSON shards under
`tracetium/crates/tr-ui/tests/ui_text_manifest/`. No production code, dependency,
workspace configuration, installer, workflow or existing test changes are included.
Later migrations cover tr-ui and inventoried binary presentation code, including
`tracetium/crates/tracetium/src/ui_driver.rs` only for permanent verification.
The renderer is inventoried but exempt from migration under D-126. It never
depends on tr-ui. Exported files, writers, model algorithms and protocols are out
of scope. A future renderer catalogue would need separate authorization.

## Ownership and exceptions

| Text source | Policy |
| --- | --- |
| Menus, buttons, tooltips, dialogs, panels, status, accessibility | Catalogue key or typed formatter |
| Application-authored Messages prose | Catalogue wrapper with structured arguments; preserve severity/targets |
| Design/user text, document names, paths, expressions, imported diagnostics | Opaque arguments; never translate, normalize or interpret braces/newlines |
| Property/record names, serialized fields, MCP schemas, generated identifiers | Protocol/data exception; do not rename |
| Action IDs, egui IDs, selectors, keyboard routing | Identity exception; preserve focus, drafts and automation selectors |
| Legal notice | Existing approved source `tr-ui/src/notice.rs`; no second copy |
| Script fixtures, assertions, generated sample text | Test-support exception; expected UI labels track unchanged output |
| Renderer overlays, unresolved markers and sheet-zone labels | D-126 renderer exception; distinguish document-derived text |
| D-112 unsupported-kind labels and Messages warnings | Frozen exception specified below |

Exceptions are specific statements/functions or `(file, function/region, category)`
entries with nonempty reasons. An inline `ui-text-exempt: reason` can apply to the
statement or enclosing function. No file-wide migration waiver and no file:line
identity. Reject orphaned/stale markers, missing reasons and unreviewed exceptions.
The initial candidate categories are discovery hints, NOT approved exceptions.
In particular, `inventory.rs` also has non-placeholder strings requiring review.

### Frozen unsupported-kind contract

Keep these source literals and outputs byte-exact, including English suffixes:

* `tr-render/src/board.rs`: `format!("unsupported: {}", self.what)`;
  `PLACEHOLDER_KEEPOUT = "keepout"`, `PLACEHOLDER_POUR = "polygon pour without copper"`.
  Outputs include `unsupported: keepout` and `unsupported: polygon pour without copper`.
* `tr-render/src/sheet.rs`, `placeholder_label`: `format!("unsupported: record {}", kind.record())`.
  This implements the documented `unsupported: record {n}` output.
* `tr-ui/src/inventory.rs`, `placeholder_text`:
  `record {r} × {c}`, joined with `, `;
  `[Warning] {file}: 1 object of an unsupported kind is shown as a placeholder ({list})`;
  `[Warning] {file}: {n} objects of an unsupported kind are shown as placeholders ({list})`.

Board suffix phrases and these warning templates are justified frozen exceptions,
not catalogue keys in this plan. Test anchors remain unmodified:
`tr-render/tests/board_inventory.rs` (both board captions),
`tr-render/tests/inventory.rs` (sheet placeholders),
`tr-ui/tests/app/unsupported_kinds.rs` (including the literal
`[Warning] Top.SchDoc: 2 objects of an unsupported kind are shown as placeholders (record 97 × 1, record 98 × 1)`).
The permanent installed ui-script assertion in
`tracetium/src/ui_driver.rs:31154` at the baseline asserts that same Messages
line byte-exact and must also remain unmodified (line is an evidence anchor,
not manifest identity).
No renaming of kind/record data or weakening of render-gate assertions.

## Generated inventory

`index.json` names all 103 source shards at this baseline: every Rust source in
tr-ui/src, tr-render/src and the binary src, including source files with zero
literals. Names encode the source path with `/` replaced by `__`. Sorted UTF-8
JSON with a final LF, ASCII escapes and no timestamps makes generation idempotent.
Each discovery shard records source SHA-256, category counts and sorted records keyed by
`(source, region, category, literal_sha256)` with an occurrence count. The digest
covers the exact Rust literal token, including escapes/raw delimiters; it is not
a hash of runtime rendered output. Identical tokens in one region aggregate.
There are no source line numbers or copied literal payloads in the manifest.
Source SHA-256 and discovery counts are provenance only, never ratchet inputs.
Region identity combines enclosing module/impl/trait signature digests and the
function name/signature digest; module-scope literals use `module`. Signature
changes require review/regeneration; unrelated line shifts do not change entries.

Measured candidate occurrences (NOT a count of owned UI messages):

| Category | Occurrences |
| --- | ---: |
| Presentation candidates | 2,754 |
| Indirect format candidates | 1,699 |
| Unclassified literals | 3,635 |
| File-name heuristic: all literals in files named inventory.rs | 37 |
| Legal source | 1 |
| Script/test support in binary driver, smoke and focus helpers | 17,309 |
| Total | 25,435 |

Historical direct-call regex from Q-177 section 6: 991 tr-ui hits versus the
earlier 942. That comparison uses the historical prefix before `#[cfg(test)]`;
it is only a lower bound and can include internal strings. The full candidate
lexer resumes after inline test items and records excluded test-literal counts.

Temporary generation command for this PR: `python <temporary-inventory.py>
--root <repository-root> --baseline b6ad75b9df9423b495fa99fd3db74b578c9e4a5d`.
Root defaults to the current directory; the tool has no machine-specific path.
`--output <directory>` optionally writes an isolated reproduction. The baseline
argument is verified against every inventoried source before writing provenance.
The exact temporary tool is retained locally with the run's
review evidence; its SHA-256 is recorded in `index.json`. It is intentionally not
committed. Permanent step-2 command (not implemented by this PR):
`cargo run -p tr-ui --example ui_text_inventory -- --write` from `tracetium/`.
The same command with `--check` must be read-only and enforce only the ratchet
projection defined below, not byte equality with the discovery shards.

The temporary lexer skips nested block/line comments, recognizes escaped,
multiline, raw/hash-delimited, byte/C string tokens and character literals,
matches balanced token delimiters, excludes inline `cfg(test)`/`test` items and
resumes afterward. Nearest preceding 20 tokens assign discovery categories;
all other strings remain unclassified. This deliberately includes false
positives such as IDs, filenames and logging text. It does not resolve dataflow,
macros, generated includes, complex cfg predicates or dynamic strings. It is not
a semantic parser and does not establish complete sink coverage.

Manual cross-checks: `closecmd.rs::label` supplies indirect kind labels and
`close_all_caption` formats a caption; `messages.rs` combines authored prose
and opaque message bodies; `inventory.rs::placeholder_text` owns frozen warning
templates. Menu arrays, RichText, window constructors, accessibility and
format/macro calls need semantic classification, even when the string is remote
from its eventual sink. Binary native-dialog captions/filters must be separated
from CLI usage, script selectors and diagnostics. Renderer board/sheet placeholder
paths above are traced by the literal source/test anchors in this document,
not by manifest categories. `frozen-placeholder-review` is only the file-name
heuristic shown in the table: it does not tag all frozen fingerprints and is
not an approved exemption. Sheet-zone/document labels remain exempt.

Before step 2, classify every candidate in the affected scopes as owned UI,
opaque/protocol/identity, test support or reasoned exception. Review indirect
producers and no-literal consumers together. Record sink anchors and unresolved
coverage in the revised manifest; zero candidates alone never proves closure.
The local classification evidence accompanying the revised plan must list each
entry's repository-relative file, readable enclosing function/region, exact Rust
literal token text, fingerprint, classification, reason and sink anchor at a
pinned source SHA. Reviewers must be able to map every hash without rerunning a
private tool. A Fable/Opus PASS of that evidence is required before step 2.

## Ratchet and verification design

Step 2 adds an independent Rust scanner module, example generator and regular
cargo integration test in tr-ui. No dependency on the Q-200 scanner or new crate.
`cargo test --workspace` and generator `--check` execute the same read-only
ratchet. Compare only classified owned-UI fingerprints/occurrences and per-file
raw budgets, plus migrated-zero regions and validated reasoned exceptions.
Never compare source_sha256, total discovery counts, or fingerprints of
opaque/protocol/identity, legal, renderer-exempt or test-support entries.
Retain discovery metadata for explicit inventory refresh/review only; ordinary
non-UI edits and unrelated line shifts require no shard regeneration.

In an unmigrated scope, a NEW literal defaults to a new owned-UI entry only
when matched by a presentation-sink pattern or a reviewed indirect-producer
rule. It consumes the file's raw budget AND must match a baseline fingerprint;
unused budget cannot admit a new fingerprint. Other new literals stay discovery
candidates outside enforcement, pending semantic review; never claim this catches
all indirect UI text. The reviewed classification lists producer rules and gaps.
In a migrated production scope, every new raw literal fails unless a catalogue
reference or a validated `ui-text-exempt` covers it; identity/opaque/protocol
uses need such an explicit exception too. Test-support scopes remain excluded.
New source files default to unmigrated, with zero raw-owned budget; new sink
matches fail and unrecognized literals require discovery review before closure.

Per-file owned raw sink counts cannot increase. Removal lowers the baseline in
the same PR. Migrated regions lock at zero immediately; an equal-count literal
replacement is still a new fingerprint and fails. Raw additions use catalogue
keys. Regeneration may update reviewed movement/classification and provenance;
it cannot accept new owned fingerprints, raise budgets or unlock migrated regions.
Parallel non-UI edits to one source therefore do not churn its shard header;
actual UI inventory changes still require review and may need conflict resolution.

Failure diagnostics name source and region, offending category/fingerprint and:
`Use a catalogue key for new UI text. For reviewed inventory movement or an
approved exception, run cargo run -p tr-ui --example ui_text_inventory -- --write
and commit the affected shard.` The generator refuses baseline increases or
nonzero migrated scopes without an explicitly reviewed policy change.

Scanner fixtures must exercise raw/escaped/multiline strings, nested comments,
char/lifetime ambiguity, macro/menu-array indirection, nested cfg(test), production
after test items, duplicate literals, stale exceptions and unrelated line shifts.
Enforcement tests must fail on same-count replacement, new direct/indirect owned
sink matches in unmigrated/new files, and every unexempt new raw literal in
migrated production regions. They must pass unrelated source/hash drift and new
non-UI discovery literals in unmigrated scopes, distinguish test-support scopes,
reject stale exceptions, and prove deterministic regeneration twice.
No existing test is weakened.

Formatter tests compare old/new bytes for empty, singular/plural, disabled/error,
units, precision and shortcuts. Opaque Unicode/braces/newlines survive unchanged.
Existing UI selectors and focused text/numeric drafts must survive cancel/save,
undo/redo and reopen. Evidence identifies actual runs, not source-only expectations.

## Proposed migration map and gates

This is a proposed grouping, NOT permission to start unnumbered migration PRs:

| Group | Inventoried sources / purpose |
| --- | --- |
| Infrastructure | new tr-ui text/scanner/generator/tests, manifest classifications |
| Shell and navigation | lib.rs menu/document/status regions, palette, activebar, windows, layout |
| Project and lifecycle | adddoc, newproject, closecmd, saveas, wslink, autosave |
| Panels and dialogs | messages, complinks, dfm, rules_editor, viewcfg, view3d and remaining tr-ui shards |
| Editing and route presentation | properties regions, grids, placement/board helpers, route/hud and route messages |
| Binary presentation and closure | main/native dialog wrappers and ui_driver verification; script data exempt |
| Renderer | all tr-render shards inventoried as justified D-126 exceptions; no migration |

After spec PASS, revise `reviews/Q-201.plan.md` with a finite numbered list and
known final n, exact files/regions and classified key counts. Each migration batch
has at most 100 new keys AND at most three source files (each lib.rs region counts
as a file), one run and one PR. Fable/Opus must PASS that numbered list before
step 2. Rebase, regenerate and diff the inventory on each current main; splits
or overflow require another reviewed plan before code. Do not infer batch sizes
from the candidate totals above.

Request ONE Claude integration row through Q-201 evidence and runner handoff;
actual integration ID is UNASSIGNED at this step. It owns paired installer edits,
install_steps.json registration, existing installed-suite runs on every code PR
head and the catalogue rule in AE ARCHITECTURE.md / ux-baseline.md. That rule must
land before step 2 merges; the real row ID must be recorded before step 2 starts.
The external runner does not edit those protected/shared files.

Every code PR requires fmt, workspace Clippy/tests, guards and installer parity.
Permanent synthetic binary coverage eventually traverses shell/panel/dialog/status
and opaque text/save/reopen. Existing installed-suite evidence must name the exact
head before LINUX-OK; final script wiring is one paired Claude commit with Linux
and Windows installed proof. Runtime/installed behaviour is UNPROVEN in step 1.
Step-1 acceptance: scoped spec and deterministic shards, frozen contracts and
counts recorded, review conditions addressed, guards green, independent spec review
requested. No application behaviour or final catalogue completeness is claimed.
