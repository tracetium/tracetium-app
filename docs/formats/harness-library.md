# Harness library file (`.TrHlib`), version 1

Tracetium's own file for connector knowledge used by harness and multi-board work: connector **families**,
cable-side mating parts (**housings**) with the parts they mate with, crimp **contacts**, and the table
**board connector MPN → family**. Board connectors stay in their original libraries and are only read; a connector
read from a board gets its family from this table, so nothing is ever written next to an original file.

Code: `tr-model::harness_lib` (model, invariants) and `tr-model::harness_lib_file` (reader / writer).
Status: model and file, the library document in the app, the lookups (Properties › HARNESS) and the read-only MCP
tools `harness_library_summary`, `connector_family`, `mating_parts` and `contact_options` (docs/mcp.md).

## Text form
- UTF-8 JSON, LF line ends, 2 spaces of indent, a final newline. The writer always produces the same bytes for the
  same library: keys in the order below, every list of objects and every list of IDs sorted by ID.
- The reader also accepts any order of keys and lists, CR LF line ends and a leading byte order mark.
- Integers only. Lengths in the engine unit (1 = 10 pm, so 2.54 mm = 254000000), wire cross-sections in µm²
  (0.5 mm² = 500000), currents in mA. AWG is never stored; the app shows it next to mm² from the gauge definition
  d = 0.127 mm · 92^((36 − n)/39).
- IDs: `<kind>_<32 lowercase hex digits>`, minted once when the object is created and never changed (not by edit,
  undo, save, reload or reordering); a copy gets a new ID. Kinds: `hlb` library, `fam` family, `hsg` housing,
  `ctc` contact, `bmp` board-MPN row.

## Keys
Top level: `format` (`"tracetium-harness-library"`), `version` (1), `id` (`hlb_…`), `name`, `families`, `housings`,
`contacts`, `board_mpns`.

| list | keys (written in this order) |
|---|---|
| `families` | `id`, `name`, `maker`, `pitch`, `rows` (1–4), `keying` (list of variant names, `[]` = none), `source`, `note` |
| `housings` | `id`, `mpn`, `maker`, `family` (`fam_…` or `null`), `role`, `positions`, `rows`, `keying` (one variant of the family or `""`), `contacts` (list of `ctc_…`), `mates` (list of MPNs, as entered), `source` |
| `contacts` | `id`, `mpn`, `maker`, `families` (list of `fam_…`), `gender` (`pin` / `socket` / `null`), `wire_min`, `wire_max` (µm²), `insulation_min`, `insulation_max` (length), `plating` (`Sn` / `Au` / `Ag` / `other` / `null`), `rating_ma`, `source` |
| `board_mpns` | `id`, `mpn`, `maker` (`""` = any maker), `family`, `role`, `positions`, `rows`, `keying`, `source` |

`role` is `plug`, `receptacle`, `header`, `b2b` or `null`. `source` says where the values come from (datasheet title
and revision, a URL, or "measured").

## Starter library
The release carries a small starter library, `tracetium/assets/harness-starter/Starter.TrHlib` (empty until the
data steps of QUEUE Q-264 add rows). Its rows follow stricter rules than a user's library, checked by
`tr-model/tests/it/harness_starter.rs` over every `.TrHlib` in that folder:
- `source` of every row is `<document title and revision>, <https URL>, retrieved YYYY-MM-DD` – the public maker
  document the values were read from, and the day it was read (a real date, not in the future).
- A value not read from that document is not entered; a row whose required values the document does not give stays
  out. No row is incomplete. Every row names its maker (no any-maker board rows); no maker or MPN is a placeholder.
- Only facts (MPNs, dimensions, ratings) are entered, never copied tables, drawings or text.
- The file is in the writer's canonical form (the writer's output is byte-equal to it); IDs are minted once and never
  changed, and no ID is used twice across the shipped files.
- Every `mates` entry is an MPN of a housing or board row of the starter library; every housing lists at least one
  contact, and each of its contacts lists the housing's family; every board MPN has at least one housing that the
  compatibility lookup below offers (verified or suggestion).

## What the reader rejects
Each error names the JSON path (for example `housings[3].family`, index in file order) and the line; the reader
never panics and checks sizes before it spends memory (16 MiB, 1 000 000 entries per list, nesting depth 8).
- a different `format`, a `version` other than 1 (a newer file says so);
- unknown, repeated or missing keys; a value of the wrong type; a number with a fraction or an exponent; a negative or
  too large number;
- an ID of the wrong form or kind, the same ID twice, a reference to a family or contact that is not in the library,
  the same reference twice in one list;
- `wire_min > wire_max`, `insulation_min > insulation_max`, `rows` outside 1–4, `positions` not divisible by `rows`;
- a keying that is not a variant of the referenced family, an empty or repeated variant name;
- two rows of one table with the same maker and MPN (MPNs compare without white space and case, makers trimmed and
  without case; rows with an empty MPN are not compared); two families with the same name.

## Incomplete rows
A row with a required value still empty – no name / MPN, no `source`, no family, no role, `positions` 0, no
gender / plating, `wire_max` or `insulation_max` 0, no pitch – is work in progress: it is read and written back
unchanged, listed with the missing values, and skipped by the lookups. An empty `source` is therefore not an error
of the file.

## Editing in the application
File › New › Harness Library… asks for a name and a folder and writes `<name>.TrHlib` (an empty library) at once;
File › Open Harness Library… (or Open Project by Path… with a `.TrHlib` path) opens one. The library is a document tab
of its own – no project is needed – with the four tables Families, Housings, Contacts and Board MPNs:
- "Add <row>" appends a row and opens its first cell; Tab / Shift+Tab take the typed value and move to the next /
  previous cell, Enter takes it and ends, Esc drops it (the old value stays). Opening a cell selects its value, so
  typing replaces it. A click on a cell opens it; a click on the row number selects the row (Delete asks once).
- The new row and everything typed into it until Enter / Esc are one undo step (Ctrl+Z removes the whole row); every
  later change of a cell is one step; a paste of tab-separated lines adds one row per line in ONE step (a line that
  does not fit refuses the whole paste).
- Cell values: lengths with a unit (`2.54mm`, `100mil`, a bare number is mm); wire range in mm² (`0.2-0.5`, shown with
  the nearest AWG); insulation range as lengths (`1.0-1.6mm`); current `3A` / `3000mA`; families, contacts and mates
  as comma-separated names / MPNs; the Family cell lists the library's families and "New family…".
- A value the file could not hold (a structural error above) is refused in the cell with the reason; a row with a
  required value missing is allowed and shown red with the missing values in its Status column.
- Ctrl+S writes only that file; closing a modified library (Ctrl+F4, ×, exit) asks Save / Don't Save / Cancel.

## Libraries in use and lookups
Tools › Preferences… › Harness Libraries holds the ordered list of `.TrHlib` files in use (path field + Add Library,
Move Up / Move Down / Remove per row; user scope, nothing is written into a project or next to a board) and the
component parameters searched for a board connector's MPN (default `MPN`, `Manufacturer Part Number`, `Part Number`,
in this order; the maker comes from `Manufacturer`). A listed file that is missing or unreadable is one Messages
warning; the lookups continue with the other libraries. Rows with a required value missing are skipped (with a note).
- **Board connector → family**: the first non-empty MPN parameter, compared in the normalized form (case and white
  space ignored), is looked up in the `board_mpns` tables in list order – the first library wins, a later one holding
  the same MPN is named in a note. A row with an empty maker matches any maker; a row with a maker never matches a
  component of another maker. When the footprint's pads (distinct designators) differ from the row's positions, a
  warning names both numbers. No MPN or no row → "unknown family" with the reason.
- **Compatibility** of two connectors: *verified* when one names the other's MPN in its `mates`; *suggestion* when
  both have the same family (the same ID, or families of two libraries with the same name), roles that mate
  (plug↔header, plug↔receptacle, receptacle↔header, b2b↔b2b – never header↔header or plug↔plug), the same positions,
  rows and keying; otherwise *incompatible* with the first failing condition in that order as the reason.
- **Contact filter**: for a housing and a wire (cross-section, insulation diameter) the housing's contacts whose wire
  and insulation ranges hold the wire, both bounds included, the mate's plating first, then the highest rating; a
  contact of another plating than the mate carries a mixed-plating warning; each rejected contact has its reason. No
  cross-section is recommended.
- Properties of a selected board component show a HARNESS section when at least one library is listed: family, MPN
  (and the parameter it came from), role, positions, and the mating housings marked verified / suggestion.
- MCP (`tracetium --mcp`, read-only): `connector_family` / `mating_parts` give the same lookup for a board component
  of the open project, `contact_options` the contact filter for a housing and a wire, `harness_library_summary` the
  content of one library. The libraries in use are the open assembly's own list first, then the Preferences list;
  a path from the client is read only when it is in that list or inside the open project's folder.
