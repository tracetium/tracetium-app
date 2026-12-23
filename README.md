# Tracetium

A PCB and schematic editor that reads and writes the file formats of Altium Designer® – one native program, written in Rust.

| folder | what |
|---|---|
| `tracetium/` | **Tracetium** – cargo workspace: `tr-model` (document model), `tr-ui` (egui + egui_dock), `tracetium` (the binary); more crates per phase |

## Build and run
```
cd tracetium
cargo test --workspace
cargo run --release -p tracetium
```
`tracetium --smoke out.json` opens the real window, renders a few frames and writes a start-up report (used by the install test).

## Contributing
Rules for every contributor and coding agent: [AGENTS.md](AGENTS.md).

## Licence
Tracetium: MIT OR Apache-2.0. Clean room – no source code of GPL/AGPL projects is read, copied or translated.

Altium and Altium Designer are trademarks of Altium Ltd. Tracetium is not affiliated with or endorsed by Altium Ltd.
