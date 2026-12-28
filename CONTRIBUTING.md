# Contributing

Bug reports and small pull requests are welcome. For anything larger open an issue first, so that nobody works twice.

## Before you start
- **Clean room:** do not open, copy or translate source code of GPL / AGPL programs (KiCad, LibrePCB, Horizon EDA, gEDA, FreeCAD). Their documentation and their programs run as black boxes are fine.
- **Licence:** a contribution is made under MIT OR Apache-2.0, the licence of the project.
- **No private data:** no names of people, customers or companies you work for, no private design files, no screenshots of them. Everything here is public at once. Use a small synthetic file.

## Build and test
Linux needs these packages (Ubuntu names): `libxkbcommon-dev libssl-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev`. The compiler version comes from `rust-toolchain.toml`.
```
cd tracetium
cargo run --release -p tracetium
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
tools/ci_cargo_test.sh      # all tests except timing_*, which need a quiet machine
```
Kinds of tests, where a new one goes, how to run one and what `timing_*` means: [docs/testing.md](docs/testing.md).

## Pull requests
- One change per pull request, with a test that fails without it. Never skip or weaken a failing test.
- Say what you proved and how: WORKS, BROKEN or UNPROVEN.
- The first run of an outside contributor waits for the maintainer's approval. A pull request from a fork gets no secrets, so a part of the checks runs only when the maintainer takes it over.
- The maintainer applies accepted changes to `main` as one commit; the pull request is then closed with a link to it.

Code style: [docs/CODE_GUIDELINES.md](docs/CODE_GUIDELINES.md). Rules for coding agents: [AGENTS.md](AGENTS.md). Security problems: [SECURITY.md](SECURITY.md).
