# Tracetium

A PCB and schematic editor that reads and writes the file formats of Altium Designer® – one native program, written in Rust.

| folder | what |
|---|---|
| `tracetium/` | **Tracetium** – cargo workspace: `tr-model` (document model), `tr-ui` (egui + egui_dock), `tracetium` (the binary); more crates per phase |

Status: a prototype for Windows and Linux, licensed MIT OR Apache-2.0.

## Build and run
Linux packages: see [CONTRIBUTING.md](CONTRIBUTING.md).
```
cd tracetium
cargo run --release -p tracetium
tools/ci_cargo_test.sh      # the tests, without the timing_* ones that need a quiet machine
```
`tracetium --smoke out.json` opens the real window, renders a few frames and writes a start-up report (used by the install test).

## Contributing
How to build, test and send a change: [CONTRIBUTING.md](CONTRIBUTING.md). Rules for coding agents: [AGENTS.md](AGENTS.md). Security problems: [SECURITY.md](SECURITY.md).

## Licence
Tracetium: MIT OR Apache-2.0. Clean room – no source code of GPL/AGPL projects is read, copied or translated.

Altium and Altium Designer are trademarks of Altium Ltd. Tracetium is not affiliated with or endorsed by Altium Ltd.
