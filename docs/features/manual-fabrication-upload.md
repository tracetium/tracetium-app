# Manual fabrication upload

Status: proposed specification; implementation and maker eligibility UNPROVEN.
This is the documentation-only first step of Q-219. No runtime behavior changes.
The contract is a saved fabrication ZIP with nearby manual instructions. The
application never opens a browser, visits a URL, uploads files or places an order.

## Existing behavior and scope

Baseline inspected: main 64b6bc4, including Q-149 (249fd28). File > Fabrication Outputs > Order PCB opens
`tracetium/crates/tr-ui/src/order.rs`. It saves a deterministic ZIP under the
project output directory. `tr-out/src/fab_package.rs` supplies `gerber/` (layers,
drill and job file), `assembly/bom.csv` and `assembly/pick_place.csv`; the dialog
adds `manifest.json`. These files are the existing package, not a maker adapter.
The current dialog builds from a snapshot on a worker thread (`Job { from, rx }`)
and offers board or compiled-schematic BOM sources. Q-149 has landed; its worker,
BOM selection and existing tests are the baseline for step 2.

Q-219 changes guidance only. No archive member, manifest key, export format,
writer, sidecar, DFM limit or project property changes. No account, quote,
payment, order tracking, MCP or source-design upload support is included.

## Gates before code

1. Fable or Opus reviews the current specification PR head and passes it.
2. Q-149 prerequisite met on main (249fd28). Step 2 retains its existing tests
   and rechecks worker, BOM source and invalidation interfaces against current
   main. Extend their input identity as specified below; replan if scope changes.
3. The owner approves an explicit maker list and ordering, and at least one maker
   has evidence that the unchanged combined ZIP is accepted for the described
   service. Documentation support and an actual upload result are distinct.
   Only confirmed, approved makers may be selectable. None remains the default.
4. The Claude main runner records ONE integration NEXT row for permanent driver
   scripts and paired installed tests. Its identifier is recorded in Q-219's
   evidence before step 2. This is a maintainer integration request, not sync work.

If no maker qualifies, stop after this specification. Save Package continues to
exist unchanged. Seek an owner decision through the authorized maintainer about
another documented maker or a separately scoped output change; do not silently
introduce a Gerber-only archive, extract files, flatten folders or change exports.

## Candidate research and proposed list

Checked 2026-11-22 using official public documentation only; no files uploaded,
accounts used or orders submitted. Proposed research order: JLCPCB, then PCBWay.
This order is a proposal for owner review, not an approved product list.

| Candidate / service | Documented inputs | Existing combined ZIP decision |
| --- | --- | --- |
| JLCPCB bare boards | Gerber archive input; accompanying descriptions do not replace ordering settings. Exact Gerber/drill format and archive requirements remain UNVERIFIED from the retained sources. | UNVERIFIED: retained documentation does not confirm our exact formats, nested directory layout or complete archive. Not yet selectable. |
| JLCPCB assembly | Separate BOM and placement uploads after Gerber input; maker-specific columns and matching are required. | Rejected for an assembly claim in this scope: our generic CSV files are not established maker adapters. |
| PCBWay assembly | RS-274X copper, silkscreen and paste; CSV or spreadsheet BOM; centroid position/orientation/side data. | UNVERIFIED: the file-type list does not establish acceptance of our combined ZIP or CSV schema. Not yet selectable. |

Sources (paraphrased; checked date above):

- [JLCPCB ordering instructions](https://jlcpcb.com/help/article/instructions-for-ordering),
  sections on attachments and fabrication settings: order parameters must be set
  on the site; accompanying descriptions do not replace those settings.
- [JLCPCB assembly file checklist](https://jlcpcb.com/blog/files-needed-for-pcb-assembly):
  Gerber archive first, then separate BOM and placement input.
- [PCBWay assembly file requirements](https://www.pcbway.com/assembly-file-requirements.html):
  layer files, BOM and centroid are different assembly inputs.

No accepted makers yet: implementation gate 3 remains closed. Compatibility
evidence must name the exact synthetic package layout, service and result, with
URL/date or a permitted maintainer verification report. No production or private
design is needed. Vendor promises about capabilities are not a DFM pass.
The currently considered JLCPCB quote entry is `https://jlcpcb.com/quote`.
Direct retrieval was unavailable during research,
so this is UNVERIFIED as a frozen product URL. Verify its current canonical HTTPS
destination before approval; never embed tracking, referral or design parameters.
No PCBWay upload URL is frozen until its service and archive eligibility qualify.

## User interaction after the gates pass

Keep the current window, board parameters, quantity, BOM source, file list,
Save All, Save Package, overwrite behavior and errors. The window remains
resizable within the document area. No new document or panel is introduced.
Exception to preserving current behavior: step 2 must clear `saved` on every
package-input change. Today's `saved: Option<PathBuf>` retains its last success
path across those changes; that stale success display must not be preserved.

Add a labelled Maker choice with None first, followed only by the approved list
in approved order. None shows generic manual-upload advice without a URL.
The maker choice belongs to this open dialog only: close by any route discards
it; reopen, project replacement, board replacement and process restart reset it
to None. It is never persisted in project files or user preferences. Variant,
quantity and BOM changes retain the choice but invalidate the saved-package claim.
It is never inferred from the DFM profile.

Show the selected maker's service, static HTTPS URL as selectable plain text,
and Copy URL. It must not be an egui hyperlink. Copy URL copies exactly that
URL; it neither writes the project nor opens anything. Show visible focus,
normal Tab navigation and a tooltip explaining the copy action. Enter or Space
on Copy URL copies only; on the maker control it selects only. Otherwise preserve
the existing Enter-to-Save behavior when no field/control consumes the key.
Esc, Close and the window cross close the window without an upload or launch.
No Open, Visit, Send or Upload action is added.

Place guidance in the same window directly beside/below the saved ZIP path.
Before a successful save label it "Package not saved for these settings."
Preview advice may describe the future manual steps but cannot claim a file is
ready. Only successful completion of the current save shows `Saved: <zip path>`
and the saved-package instructions. Maker changes update advice without changing
the saved state or archive. None must still permit saving entirely offline.

For a qualified bare-board maker the guide must tell the user to copy the URL,
paste it into their own browser, choose the displayed saved ZIP at the maker's
Gerber archive input, review detected layers, outline, holes and dimensions,
set thickness, quantity and other manufacturing options, and confirm the order
themselves. The variant is the one displayed with the package. Say that the
manifest does not configure the maker's order and the package is not a DFM or
assembly approval. Maker-specific input labels are frozen with the eligible URL;
do not imply that embedded BOM or placement files place an assembly order.

## Saved-state transitions

The saved claim is tied to project identity, board identity and revision, saved
state, variant, quantity, BOM source and any other package-building input Q-149
uses, including compiled BOM/project parameters. Compare actual package inputs,
not just equal document names across different projects.
Q-149's current `BuiltFrom = (revision, dirty, variant, quantity, BomSource)`
does not include project or board identity, compiled BOM contents or project
parameters. Step 2 must extend the dialog-local build identity to cover these
inputs, use it to reject stale worker results, and clear `saved` whenever any
input changes, before painting a saved path or ready instructions. This is
dialog state only; no persistent ID, manifest or writer change is authorized.

| Event | Required saved claim and save action |
| --- | --- |
| Open/reopen window | No saved claim; maker None. Build/preview follows Q-149. |
| Maker changes | Keep current saved claim; guidance changes; no rebuild or write. |
| Any package input changes, board becomes dirty, project/board replaced | Clear saved claim immediately, before painting guidance; revalidate/rebuild as appropriate. Reset maker on project/board replacement. |
| Worker building, including a stale worker completion | No saved claim; Building the package; UI Save disabled. Never accept a stale result as the current package. |
| Ready but not saved | Preview only; Save enabled only under existing clean-board rules. |
| Current save succeeds | Current path and manual guide; existing toast/Messages evidence preserved. |
| Build/save fails, including overwrite/rename failure | No saved claim for that attempt; visible existing error; no success toast. A previously written file may remain on disk but is not advertised as the new package. |
| Close, project close or restart | Discard dialog guidance state; do not alter any saved ZIP. |

## Acceptance and verification matrix

All runtime rows below are requirements, currently UNPROVEN. Use only original
synthetic boards with deterministic inputs, never private projects in public tests.

| ID | Test and required observation | Evidence owner |
| --- | --- | --- |
| A1 | None and each approved maker: correct service, static URL and instructions at the saved path; every unqualified maker absent. | Codex kittest; Claude installed script |
| A2 | No project/no board: existing menu disabled. Clean board offline with None and every maker: Save works. Dirty board: reason and refusal; Save All restores eligibility. | Both |
| A3 | Same inputs saved with None, each maker, back to None and repeated saves: byte-identical ZIPs including member order, timestamps, manifest bytes and hashes. Maker changes issue no write. Retain existing ZIP tests. | Codex kittest and file readback |
| A4 | Save success then each input change in the transition table: saved path/ready instructions disappear; rebuild/save reflects only the latest inputs. Include project replacement with equal document names, compiled BOM/parameter changes and in-flight stale worker completion. | Both, with worker kittest |
| A5 | Save success then deterministic write/overwrite failure and build failure: no new success claim/toast; error visible, retry succeeds with current inputs. | Both |
| A6 | Copy URL: exact clipboard output, no open_url platform command; keyboard Tab/Enter/Space never both copies/selects and saves. Ordinary Enter still saves; Esc/Close/cross close. Resize and visible focus retain readable URL/path/advice. | Codex kittest; Claude installed UX |
| A7 | Close/reopen, board/project replacement, restart: maker None and no old saved claim. Variant/quantity/BOM changes retain maker only. No preference/project field is written. | Both |
| A8 | Entire UI sequence emits zero external URL commands. Installed process with outbound access unavailable saves/copies/closes successfully; collect attempted network/process-launch evidence, not just a no-connection success result. Existing unrelated Open folder toast action is not exercised. | Codex platform-output assertions; Claude installed instrumentation |

## File ownership and completion

Step 2 may change `tracetium/crates/tr-ui/src/order.rs`, a private adjacent
`order_upload.rs` if necessary, and `tracetium/crates/tr-ui/tests/app/order.rs`.
Step 3 changes driver support only in `tracetium/crates/tracetium/src/ui_driver.rs`
(confirm location after rebase). Permanent script definitions in
`tracetium/tools/install_steps.json`, `install_test.sh` and `install_test.ps1`
are exclusively Claude-owned. The integration row must arrange paired test
entries in the same commit as each other and coordinate the driver-dependent
change; Codex does not touch these files. Nothing here grants a protected-file
exception. A path/interface outside this scope needs a revised plan and review.

Code steps require formatting, workspace Clippy/tests, four publication guards
and installed-test parity. Check the Windows build worker and target-GC rules
before compiling. No build is needed for this documentation-only step.
Writer changes are out of scope; any proposed writer change requires replan and
the stricter two-family review plus differential-test gate. Q-219 remains DOING
until all acceptance and installed Linux/Windows evidence exist. Each step is
one PR, reviewed at its current head by Fable or Opus; this document is not proof
of implemented behavior or maker acceptance.
