# RefEDA PcbDoc SmartUnions (format note)

Clean room: derived only from our own files and RefEDA round-trip results (oracle R20261106T2009_RT1c). Code:
`src/smartunion.rs` (reader + writer rule), model: `tr_model::SmartUnion`, `Track::union_index`, `Arc::union_index`.

## Streams

| stream | layout |
|---|---|
| `SmartUnions/Header` | `u32` record count |
| `SmartUnions/Data` | repeated `u32 len` + `\|KEY=VALUE\|…` text (Latin-1, NUL-terminated), one record per union |
| `UnionNames/Header` | `u32` (1 on the files seen) |
| `UnionNames/Data` | `u32 count`, then per entry `u32 union index`, `u32 byte length`, UTF-16LE name incl. NUL |

## Union record keys

Common primitive keys first (`SELECTION`, `LAYER`, `LOCKED`, `POLYGONOUTLINE`, `USERROUTED`, `KEEPOUT`), then
`UNIONINDEX` (the value member records carry), parameters, `UNIONTYPE`, `FUNIONINDEX` (= `UNIONINDEX` on the files seen).
Keys may REPEAT inside one record – a type-9 record carries `X1` / `Y1` twice – so the reader keeps the raw pair list in
file order (`SmartUnion::params`), not a map.

Union types seen: `2` (several per board on a large board; not interpreted) and `9`.

### Type 9 – parametric rectangle (name "Rectangles")

| key | meaning |
|---|---|
| `X1`, `Y1`, `X2`, `Y2` | outer corners of the rectangle, length with unit (`"1234.5678mil"`) |
| `ROTATION` | `" 0.00000000000000E+0000"` form |
| `LINEWIDTH` | line width, plain integer in 1e-4 mil |
| `CORNERMODE` | 1 = rounded (fillet) corners on the file seen |
| `CHAMFERFILLETSIZE` | corner radius, 1e-4 mil |
| `PLACEHOLDERX/Y`, `PRIMITIVESLOCKED`, `ALIGNMENT`, `MIRROR`, `HOLDASPECTRATIO` | not interpreted |

Members on the file seen: 4 tracks + 4 arcs (one layer), the outer edge of the drawn lines lying on the rectangle:
straight track centrelines at `X1 + w/2`, `X2 - w/2`, `Y1 + w/2`, `Y2 - w/2` (w = `LINEWIDTH`), ending `r` before the
corners (r = `CHAMFERFILLETSIZE`), arcs of radius r centred `w/2 + r` inside each corner. RefEDA regenerates the
members within 1–2 internal units of the stored values.

## Member index in primitive records

`u32` union index (0 = none) in the binary record body (after `type u8 | u32 len`):

| stream | body offset |
|---|---|
| `Tracks6/Data` | 36 (found by diffing a byte-edited copy: changing only this field + the coordinates moved the track out of the union) |
| `Arcs6/Data` | 48 |

Other primitive kinds: not mapped yet.

## RefEDA behaviour (oracle RT1c)

- Type-9 members are REBUILT from the union parameters on load: changing only `X2` moved the right side members.
- A member whose record was moved and given union index 0 is kept as a free primitive, but the union still regenerates
  the original member set → a duplicate. Detaching one member is not enough.
- The board shape (`Board6`) does not follow the union.

## Writer rule (`plan_union_fixes`)

On save, for each type-9 union whose member tracks / arcs differ from the file as read:

1. all members moved by the same vector, nothing else changed → `Translate`: every `X1`/`X2` (resp. `Y1`/`Y2`)
   occurrence in the record moves by the vector; members keep their index;
2. anything else (one member moved, a member deleted, width changed, …) → `Detach`: every member record of that union
   gets union index 0, the union record is dropped from `SmartUnions/Data` and `SmartUnions/Header` is decremented.
   `UnionNames` is left untouched.

New track / arc records written by the writer always carry union index 0.

Status: both variants are UNVERIFIED by RefEDA (round-trip probe R20261106T2308_RT1d pending): open without dialog,
no regenerated duplicates, an empty `SmartUnions/Data` stream with header 0, and a `UnionNames` entry without a union.
