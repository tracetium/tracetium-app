# Native harness project: draft internal contract

Status: DRAFT / SCHEMA UNLOCKED. Q-238 step 1 of 9; specification only.
No harness implementation or installed behavior is claimed. Runtime: UNPROVEN.

The first version of the file is decided: `docs/formats/harness.md` (`.TrHar`, connectors and wires, no geometry).
Splices, drawing layout, BOM overrides and current or voltage-drop values are not in it yet.

This contract describes an editable harness in our own format. It does not choose
an extension, serialization grammar, field names, ID representation, or dependency
API. The terms and example labels below are conceptual, not serialized records.
Step 2 must align with approved Q-215 identity and Q-216 library specifications,
then lock a complete synthetic fixture and byte-level schema for review before code.

## Ownership and external requirements

The harness owns connector instances, their cavities, wires, splices, net names,
drawing layout, physical values and manual BOM rows/overrides with provenance.
Imported boards, schematics and original libraries remain read-only. No IDs or
sidecars are written alongside them. Original-format harness import/export, PDF,
MCAD, automatic topology, sizing and the generator/wizard are outside this step.

| Dependency | Harness requirement; representation deliberately undecided |
| --- | --- |
| Q-215 | Persistent project/document/component identity; board-pin reference combines that identity and the pin designator. Bare pin numbers, MPNs, paths and display labels cannot identify an object. |
| Q-215 | Cross-project resolution distinguishes missing target, changed target and ambiguous target; Save As preserves the same targets. Never silently fall back to matching a label or MPN. |
| Q-216 | Versioned library item, family, connector, cavity and contact references; revision change must be inspectable without silently rebinding saved instances. |
| Q-236 | Harness authoring is available with imported-document editors ON and OFF; view remains available in both. Until the switch merges, validate the default build and repeat both modes afterward. Incompatibility requires replanning. |

Saved external references and saved/manual display values survive resolution
failure. A missing component, changed library revision or unavailable library is
visible as unresolved, with the saved target and reason in Properties/Messages.
Resolving or accepting a revision change is an explicit user transaction. It must
not erase overrides, change endpoints, or reassign a contact without confirmation.
The external resolver API and persisted reference forms belong to Q-215/Q-216.

## Internal graph and transactions

Each harness-owned object has stable identity in its document, independent of its
array position, designator, net name and geometry. IDs are assigned on creation,
never by serialization. Reorder, move, rename, save/reopen and undo/redo preserve
identity; undo restores the same objects, not newly allocated substitutes.

- A connector owns an ordered set of cavities. A cavity has its own identity and
  a human-readable label; the label is not its identity. Board-pin association is
  an optional external reference, separate from the cavity's internal identity.
- A wire has exactly two typed endpoints, each targeting an existing cavity or
  splice. A splice is a junction with identity; coincident drawing coordinates
  alone never join wires. A polyline bend is layout, not an electrical junction.
- Layout belongs to the harness. Rotating/mirroring a connector or editing a wire
  path cannot renumber cavities, exchange endpoints or rewrite external targets.
- Deleting a referenced cavity, connector or splice refuses with incident wires
  listed until the user explicitly chooses a transaction that removes the affected
  wires too. No dangling internal endpoint may become a committed model state.
- Copy allocates new IDs for copied objects and remaps all endpoints inside the
  copied set atomically. If any incident wire endpoint is outside that set, refuse
  that copy with the missing objects listed; do not invent a dangling stub. External
  targets remain unchanged. Duplicated external associations are design-check input.
- An invalid or canceled edit commits nothing. Placement, wire creation, deletion,
  copy/paste and multi-property changes each form one undoable transaction.
  Undo/redo includes graph, layout, manual values and provenance together.
- Dirty state compares against the saved model, including overrides and layout;
  undo back to that saved state clears it. Selection and viewport alone are not
  model changes. Saving never rewrites IDs or manufactures edits.

## Physical values and editable BOM

Absence is distinct from zero. Every populated engineering value carries its
source and reason; no silent default current, length, gauge or contact is allowed.
Manual entry is a source: preserve the user's stated origin/reason alongside it.
Never invent manufacturer ratings or copy unlicensed reference tables.

The final schema must represent, or explicitly reserve a versioned addition for,
these R9 requirements before it is locked:

| Value | Semantic requirement |
| --- | --- |
| Wire cross-section | Physical area in mm², or a chosen AWG-series entry with its series identity; no implicit conversion table. |
| Wire length | Physical length, separate from drawn polyline length. |
| Current | RMS and peak separately; manual source or simulation scenario/result provenance. |
| Allowed drop | Explicit unit and basis: absolute voltage or percentage with its nominal voltage. |
| Insulation diameter | Physical diameter, independent of wire area and display stroke width. |
| Chosen crimp contact | Q-216 item/revision reference, with selection reason/source and saved display values. |
| Wizard report | Later generator inputs, suggestions, decisions, reasons and conflicts saved within the project. No wizard in Q-238 step 1. |

Use fixed physical units and deterministic finite numeric representations in the
final schema; their scales, bounds, rounding and conversion policy are step-2
decisions. Reject non-finite/out-of-range structural numeric values. Unknown
physical data stays absent; absence is not an implicit design-check pass.

BOM supports explicit manual rows, per-field overrides and user-controlled
consolidation. Retain the derived value/source separately from the override and
its reason. Refreshing library/source data updates the derived proposal, never
silently the effective manual value. Removing an override is an explicit undoable
action. Rows must retain contributing object identities so consolidation cannot
lose traceability. Actual BOM serialization and grouping keys wait for step 2.

## Structural refusal versus design checks

Structural validation always runs on open, before replacing the live document:
invalid syntax, unsupported version, unknown fields, duplicate object IDs,
wrong-kind/dangling internal endpoints and invalid numeric encodings are errors.
Parse into a candidate, validate completely, then replace state once. Error means
the previous document, dirty state and bytes stay intact. Bound input sizes and
counts before allocation; step 2 must specify limits and duplicate-key policy.
Unavailable external targets are preserved unresolved, not discarded as corruption.

Design checks run only on an explicit command. Examples: unwired cavities,
incompatible connector families, duplicate board-pin associations, conflicting net
names, contact/gauge/insulation limits and absent sizing inputs. Open, paint, save
and background resolution must not start these checks. Structural validity is not
a claim of electrical compatibility or adequate wire sizing.

## Codec, save and recovery requirements

Equal logical models produce equal bytes: UTF-8/LF, one canonical ordering,
explicit fixed units, deterministic numeric spelling and escaping. Unordered
collections sort by stable identity; intentional cavity/path order remains data.
Serialization creates no IDs, timestamps, machine-specific absolute paths or
derived transient status. Exact ordering, schema/version and encoding await step 2.

Save prepares and validates complete bytes before touching the destination. Write
to an adjacent temporary file, flush it, then atomically replace the destination;
never truncate the old file first. Unsupported replace/flush, permissions, full
disk or cancellation report failure, preserve old destination bytes and dirty
state, and keep the in-memory draft available. Do not claim atomicity on a storage
backend that cannot provide it. Recovery files use the same validated codec and
cannot overwrite the original without an explicit save.

Save As computes relative reference locations for the new base while preserving
target identity. Failure to represent a target is an error, not silent retargeting.
Only successful replacement changes the current location and saved baseline.
Canceling save/close/recovery leaves drafts and external files unchanged. Closing
a dirty document offers Save / Don't save / Cancel; failed save keeps it open.

## Own symbol design and UX inventory

These are our documented symbols, not imitations of reference drawings. Connector:
outlined rectangle with readable designator; cavity: small outlined terminal circle
with its label at the connector edge; wire: polyline joining endpoints; splice:
filled junction disc. An unjoined crossing has no junction disc. An unresolved
association adds a visible marker and textual reason without hiding its object.
Final dimensions, hit targets and zoom behavior are step-2 UI design decisions.
Unsupported future kinds require a labeled placeholder and Messages warning.

| Surface | Interaction acceptance for later UI steps |
| --- | --- |
| Harness document tab | Opens in the document area; pan/zoom, select/window/extend/filter, visible focus; close by tab controls and Ctrl+F4. View operations never mutate the graph. |
| Projects / Properties / Messages | Dock/float/resize/redock, reset layout, multiple monitors; panels default to sides. Read-only dependency values are identified; own values editable, mixed values shown explicitly. Unresolved Messages locate the object. |
| Connector/cavity/wire/splice | Place with Tab properties, rotate/mirror where meaningful, Esc cancel; move/snap, wire vertex handles, double-click Properties, text edit, delete, copy/paste/duplicate. Every supported edit is undoable and survives reopen. |
| BOM | Keyboard-accessible rows; add manual row, override/reset field, consolidate with provenance preserved; cancel has no effects. |
| Lifecycle dialogs | Visible Tab order/focus, Enter default, Esc cancel, clear errors, tooltips on icon buttons. New/open/save/Save As/close/recovery preserve drafts on cancellation/failure. |

Physical length is never inferred from drawing layout. Changing theme changes
chrome, not saved drawing colors. All supported own-format editing paths must be
tested in Q-236 ON/OFF builds. This inventory is future acceptance, not UI evidence.

## Internal acceptance examples (no external schema fixtures)

All objects below are synthetic conceptual labels, not encoded IDs or format keys.

1. Two connectors A and B each have cavities 1 and 2. Wire W joins A/1 to B/1;
   net name is SUPPLY. Rename B and reorder the connectors: W still joins the same
   cavities. Save/reopen preserves graph, order, layout and object identity.
2. Add splice S and wires from A/2 and B/2 to S. Moving S moves its drawing point;
   crossing W without an endpoint does not join W. Deleting S refuses unless both
   incident wires are explicitly included; undo restores all original IDs.
3. Copy A, B and W together: new objects/endpoints are internally remapped, originals
   unchanged. Copy only A with W refuses because B/1 is outside the copied set.
4. BOM derived value changes from CONTACT-A to CONTACT-B while a manual override
   CONTACT-M is active: effective CONTACT-M and its reason remain. Reset and undo
   restore derived/manual states without losing either source.
5. Duplicate an ID or target a nonexistent splice in a candidate file: open refuses
   before replacing the current dirty model. An unwired valid cavity opens normally;
   its design finding appears only after an explicit check command.
6. Serialize equivalent models built in different insertion orders: bytes equal;
   read-write-read preserves semantic equality. Golden bytes and failure injections
   for write/flush/replace/cancel are specified in step 2, executed in codec step 4.
7. Save As fails or is canceled: destination old bytes, open path, reference targets
   and dirty model unchanged. Successful Save As changes the base, never targets.

Examples involving external identity/revision resolution wait for Q-215/Q-216
approved specifications; none here defines their IDs, reference shape or API.

## Gates and evidence

Step 1 acceptance is this reviewable internal contract: graph invariants, physical
value inventory, BOM provenance, unconditional structural validation, command-only
design checks, codec/save rules, own symbols, UX inventory and internal examples.
No implementation tests, runtime claims or locked external fixtures are required.

Step 2 requires Fable/Opus-PASS Q-215 and Q-216 specifications. It must choose the
schema/extension, exact units/limits, fixtures, external API alignment and precise
code-file scope. Confirm shared UI files and merge order with Q-215/Q-236 there.
Final spec needs Fable/Opus PASS before code; steps 3+ require reviewed dependency
code merges. Codec review covers author family plus Fable/Opus and the critical-path
differential evidence: canonical golden bytes plus read-write-read equality for
the locked synthetic fixture, not comparison to an invented reference format.

The own queue row must carry: needs one [claude] NEXT integration row for paired
install tests and install_steps.json, assigned by the Claude main runner. Record
the row ID before step 3; if absent then, mark Q-238 BLOCKED with that exact reason.
The PR request alone is not a handoff. Installed Linux/Windows UI evidence belongs
to that row; the external author does not edit installers or dispatch builds.

WORKS: specification artifact only, subject to independent review.
UNPROVEN: model, IO, UI, ON/OFF behavior, atomic replacement and installed behavior.
