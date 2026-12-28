# Harness file (`.TrHar`), version 1

One cable harness in a file of its own: its connectors, their cavities and the wires between them. The file knows
nothing about boards, so the same harness can be used in several assemblies. Which connector of the harness plugs into
which connector of a board, and the way the cable takes in space, belong to the assembly.

Code: `tr-model::harness` (model, invariants) and `tr-model::harness_file` (reader / writer).
Status: the application makes the file (Assembly › Connect with Harness) and shows its wires in the assembly; it does
not edit it yet.

## Text form
The rules of the harness library file ([harness-library.md](harness-library.md)): UTF-8 JSON, LF, 2 spaces of indent,
a final newline, integers only, one canonical text per document; the reader also accepts any order of keys and lists,
CR LF and a leading byte order mark.
- Lengths are in the engine unit (1 = 10 pm, 1 mm = 100000000), cross-sections in µm² (0.35 mm² = 350000).
- Every key is always written. An empty text and the number 0 mean "not given"; nothing is assumed for them.
- `connectors` and `wires` are sorted by ID. `pins` keep the user's order, the order of the cavities.
- IDs have the form `<kind>_<32 lowercase hex digits>` and never change. Kinds: `hrn` harness, `hcn` connector of the
  harness, `wir` wire. A copy gets new IDs.

## Keys
Top level: `format` (`"tracetium-harness"`), `version` (1), `id` (`hrn_…`), `name` (not empty), `length`, `note`,
`connectors`, `wires`.

| key | meaning |
|---|---|
| `length` | length of every wire that has none of its own |
| `connectors[].designator` | user text, unique in the harness, e.g. `P1` |
| `connectors[].mpn`, `.maker` | the housing on the cable; not checked against a harness library |
| `connectors[].pins` | the cavities: `number` (no number twice), `contact` and `contact_maker` = the crimp contact in it |
| `wires[].from`, `.to` | `[connector, pin]`, e.g. `["hcn_…", "3"]`, or for a free end the part on it, `{"mpn": "…", "maker": "…"}` (a ring terminal, a ferrule; both empty: stripped or tinned); `note` says what a free end goes to. At least one end is on a connector |
| `wires[].signal` | what runs through the wire, for the wire list; the nets of the boards are never read from it |
| `wires[].colour` | the insulation as the user names it: `red`, `white/blue` |
| `wires[].mpn`, `.maker` | the wire itself |
| `wires[].area`, `.diameter`, `.length` | cross-section of the conductor; outer diameter with the insulation; length of this wire |
| `note` | free text |

Example of a wire:

```json
    {
      "id": "wir_acfdc9fe9affdb10576b51543082a63d",
      "from": ["hcn_add8b887abce54f84fbf81ee56df92c3", "1"],
      "to": ["hcn_5248ccae1cd968319951534c1e7fc7bd", "1"],
      "signal": "5V",
      "colour": "red",
      "mpn": "",
      "maker": "",
      "area": 350000,
      "diameter": 140000000,
      "length": 0,
      "note": ""
    }
```

## What the reader rejects
Each error names the JSON path and the line; the reader never panics and checks sizes before it spends memory (16 MiB,
1 000 000 entries per list, nesting depth 8).
- a different `format`, a newer `version`, unknown, repeated or missing keys, a value of the wrong type;
- an ID of the wrong form or kind, or used twice; a designator used twice; a pin listed twice or empty;
- a wire end on a connector or a pin that the harness does not have; both ends free; both ends on one pin;
- an area over 1000 mm², a diameter over 1 m, a length over 1 km, a negative number, a number with a fraction;
- a control character in a text.

Later kinds of data – twisted pairs, shields, splices, branches – come as new lists; what is above stays.

Allowed: several wires on one pin (a double crimp), a wire between two pins of one connector (a bridge), a connector
without wires.
