# Testing

How the tests of this repository are organised, where a new test goes, how to run one, and what the `timing_*` names
mean. Everything below describes files that exist in the repository; paths are relative to the repository root
unless they start inside `tracetium/` (the Cargo workspace, where every `cargo` command is run).

## Quick reference

```
cd tracetium
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
tools/ci_cargo_test.sh                                   # all tests except timing_* (what CI runs)
cargo test -p tr-geom                                    # every test of one crate
cargo test -p tr-geom --test it                          # one integration test binary of a crate
cargo test -p tr-geom --test it flip                     # only tests whose path contains "flip"
cargo test -p tr-geom --lib                              # only the unit tests inside src/
cargo test -p tr-geom --test timing -- timing_ --test-threads=1   # the wall-clock tests, one at a time
```

`tools/ci_cargo_test.sh` is a bash script; on Windows without bash the same run is
`cargo test --workspace --no-fail-fast -- --skip timing_`.

## Kinds of tests

### Unit tests (`src/**`, `#[cfg(test)] mod tests`)
Small tests next to the code they prove, in every crate. Use them for a private function or a single module. Run with
`cargo test -p <crate> --lib`.

### Integration tests (`tests/it/`)
Most crates have one integration test binary per crate: the files live in `crates/<crate>/tests/it/` and are listed as
`mod <file>;` in `tests/it/main.rs`. One binary instead of one per file keeps the link time down (every binary links
the whole crate; hundreds of them made the Windows test step slow). Shared helpers live in `tests/common/` and are
pulled in with `#[path = "../common/<file>.rs"]`. Run with `cargo test -p <crate> --test it`.

### Tests with their own binary (`tests/<name>.rs`)
A test file directly in `tests/` is its own binary. That is on purpose only when the test must own its process:

- it changes process-wide state (environment variables, global setters such as tr-render's mention names, which other
  tests in the same process would reset), e.g. `tr-ui/tests/mentions.rs`, `tr-ui/tests/mention_open.rs`;
- it measures time and other tests in the same process would load the CPU, e.g. `tr-ui/tests/route_budget.rs`
  (asserted in a release build) and `tr-ui/tests/speed_tables.rs` (a table run by hand, see below);
- it needs a GPU (`tr-ui/tests/gpu3d.rs`, see below).

The file comment at the top of each such file says why it is separate.

### Application tests of tr-ui (`tr-ui/tests/app/`, `board/`, `route/`)
The user interface is tested headless with `egui_kittest`: a test builds a `Harness` around the application, clicks,
types and reads what the window shows. tr-ui splits these tests into three binaries by topic: `app` (application,
schematic, panels, outputs), `board` (board editing, files `board_*.rs`) and `route` (interactive router and tuning,
files `route_*.rs`). Add a new file to the group that fits and list it in that group's `main.rs`. Run e.g.
`cargo test -p tr-ui --test app add_document`.

### GPU tests (`tr-ui/tests/gpu3d.rs`)
The 3D view on a headless wgpu device. Every test is skipped with a note when the machine has no wgpu adapter or when
`TR_SKIP_GPU_TESTS` is set; the desktop workflow sets it for the main test step and runs this binary in its own step
(`cargo test -p tr-ui --test gpu3d -- --nocapture --skip timing_`), so a hanging driver fails only that step. The tests
take a lock and run one at a time.

### Stored reference outputs ("golden" files)
Some tests compare with output that the repository stores, and rewrite it only when asked:

- `tr-ui/tests/golden3d/sample_board.txt`: the 3D views of the sample board. A deliberate change of the 3D look:
  `TR_UPDATE_GOLDEN3D=1 cargo test -p tr-ui --test gpu3d sample_board`, and the commit says why.
- `tr-model/tests/data/`: e.g. `harness_lib_v1.TrHlib`, rewritten by `TR_BLESS=1` in `harness_lib.rs`.

A stored output is a regression baseline of our own program, not a proof that it matches another tool.

### Independent checks (oracles and black-box readers)
Where a result can be computed another way, a test compares with that and shares no code with the code it checks:

- an oracle written in the test, e.g. `tr-pdn/tests/random_circuits.rs` solves random small circuits with its own nodal
  analysis;
- independent readers of our output files, e.g. the Python scripts in `tr-out/tests/*.py` (gerbonara, pygerber and
  others) run as black boxes by the tests in `tr-out/tests/it/`. They are skipped when Python or the package is
  missing, unless the matching variable is set (`TR_OUT_REQUIRE_GERBONARA=1`, `TR_OUT_REQUIRE_PYGERBER=1`,
  `TR_OUT_REQUIRE_PDFTOOLS=1`) – set it when you need the check to run;
- `crates/xcheck-lout` (package `tr-geom-xcheck-lout`): a test-only crate that compares tr-geom's plane copper with a
  plane Gerber image.

AGENTS.md lists the critical paths (exporters, writers, readers, checks) that need such a differential or independent
test.

### Seeded random tests
Tests that generate many inputs use a fixed seed and a small default number of seeds, so a normal run is repeatable and
quick. A longer local run raises the number through a variable, e.g. `TR_ROUTE_FUZZ_SEEDS` (with `TR_ROUTE_FUZZ_FIRST`
to replay one failing seed) in tr-route, `TR_GEOM_FUZZ_SEEDS` in tr-geom.

### Damaged input
Readers must not panic on a broken file (docs/CODE_GUIDELINES.md G12). `tr-io-refeda/tests/damaged_board.rs` and
`damaged_schematic.rs` change one field of one record at a time (generator in `tests/damaged/mod.rs`) and check that
the reader ends, stays within a memory limit and reports what it cannot use.

### Look zoo (`tr-render/tests/it/look_zoo.rs`)
One synthetic object per fixed look bug (an object drawn wrong, not drawn, or drawn although the file hides it) with
the attributes the fix promises. Every such fix adds one entry to `cases()` (AGENTS.md, definition of done).

### Code guideline tests (`crates/tracetium/tests/code_guidelines.rs`)
Mechanical checks of docs/CODE_GUIDELINES.md: the shared lint table (G5), the crate dependency direction (G21) and the
source file size ceilings (G23). They run with `cargo test -p tracetium --test code_guidelines`.

### wasm32 ABI test
`tr-tools-wasm/tests/abi.rs` also runs on `wasm32-wasip1` under wasmtime in CI (job `wasm` of
`.github/workflows/rust.yml`).

### Installed-app tests (ui-scripts)
The installed program is driven through its real window: `tracetium --ui-script <name> <report.json>` moves the
pointer, clicks and types through the window's accessibility tree (`crates/tracetium/src/ui_driver.rs` and
`src/ui_driver/`). The steps are defined once in `tracetium/tools/install_steps.json`; `tools/install_test.sh`
(Linux `.deb`) and `tools/install_test.ps1` (Windows installer) install the package, run every step and check the
saved files. `tools/check_install_parity.py` fails when the two scripts disagree. These files are shared hot files:
only the maintainers' lane changes them (AGENTS.md, Lanes); an outside pull request that needs a new step says so.
They run in `.github/workflows/desktop.yml` after the installers are built.

### Repository guards (Python)
Scripts in `tracetium/tools/` that check the tree, not the program: `check_trademark.py`, `check_old_name.py`,
`check_install_parity.py`, `check_timing_names.py`, and the name / customer-data guards whose patterns are not part of
the repository. `test_guards.py` proves the guards themselves on small synthetic inputs. They need Python 3; run them
from the repository root, e.g. `python3 tracetium/tools/check_trademark.py .`.

### Local tools (not run on every change)
- `tracetium/tools/kicad/blackbox.sh`: reads and saves the projects of a folder with tr-io-kicad and lets the other
  program's command-line tool load them and compare its exports (run as a black box only; never linked or shipped).
  It runs in the `kicad` job of `rust.yml` only when started by hand, and never turns the workflow red.
- `tracetium/tools/render_gate/`: compares our sheet PDF with a reference PDF; see its README.md.
- `tr-ui/tests/speed_tables.rs`: a normal run takes the small sizes and checks only results; the time table is
  `TR_SPEED_TABLES=full cargo test --release -p tr-ui --test speed_tables -- --nocapture --test-threads=1`.

## Where a new test goes

| What you prove | Where |
|---|---|
| a private function or one module | unit test in the same file (`#[cfg(test)] mod tests`) |
| behaviour through the crate's public API | a file in `crates/<crate>/tests/it/`, listed in `tests/it/main.rs` |
| something a user does in the window | a file in `tr-ui/tests/app/`, `board/` or `route/`, listed in that `main.rs` |
| a limit on wall-clock time | a test named `timing_*` (see below); in a crate with `tests/timing/`, list the file there |
| a fixed look bug | one entry in `tr-render/tests/it/look_zoo.rs` |
| a reported bug | a test that replays the reported sequence and fails without the fix |
| a test that changes process-wide state | its own file directly in `tests/`, with a file comment saying why |

Name a test after the behaviour it proves (`opening_a_sheet_keeps_hidden_pins_hidden`), never after a tracker id, a tool
or a person (G25). Use small synthetic data made in code or stored next to the test – no private design files. A
failing test is never weakened, skipped or deleted (AGENTS.md rule 4).

## What `timing_*` means

A test whose name starts with `timing_` asserts on wall-clock time (for example "a frame takes less than 16 ms").
Such a test fails on a busy machine although the code is fine, so it is kept apart:

- **Not in the normal run.** `tools/ci_cargo_test.sh` runs `cargo test --workspace -- --skip timing_`; the CI
  workflows do not run the `timing_*` tests at all (`rust.yml`: "Wall-clock (timing_*) tests: on a quiet machine,
  not here"). Run them yourself on a quiet machine, one at a time:
  `cargo test -p <crate> -- timing_ --test-threads=1` (add `--release` where the test says it is measured in a release
  build, e.g. `tr-ui/tests/route_budget.rs`).
- **Own binary where the crate has one.** tr-3d, tr-check, tr-geom, tr-mcp, tr-out and tr-route have
  `tests/timing/main.rs`: a new file with a `timing_*` test is listed there instead of in `tests/it/main.rs`
  (`cargo test -p <crate> --test timing -- timing_ --test-threads=1`). Elsewhere `timing_*` tests sit in the normal
  binaries (e.g. tr-ui's `app` group, unit tests in `tr-3d/src/facemesh.rs`) and are found by the name filter.
- **The name can be checked.** `tracetium/tools/check_timing_names.py` looks at every `#[test]` function and reports
  one that asserts on `Instant::now`, `.elapsed()` or `duration_since` (directly or through a variable) without the
  `timing_` prefix. A test that only reads the clock without asserting on it (prints a time, makes a unique folder
  name, bounds a poll loop) is listed with its reason in `tracetium/tools/timing_allow.txt`
  (`<repo path>::<test fn>  # reason`). Run it from the repository root: `python3 tracetium/tools/check_timing_names.py .`
  No workflow runs it yet and it still reports older tests, so it ends with an error on a clean checkout: look only
  for the tests you added or changed.
- **Slack factor.** Time budgets are written as measured on a normal machine. A machine that sets the variable
  `TR_PERF_SLACK` multiplies them by that factor, clamped to 1–4 (`tr-geom/tests/common/perf.rs`, `tr_3d::perf`);
  the test jobs of `rust.yml` and `desktop.yml` set `2`. A new budget goes through these helpers (`perf::budget` /
  `perf::slacked` of the shared `perf.rs`, `tr_3d::perf::budget_ms`) instead of a bare number.

## What CI runs

- `.github/workflows/rust.yml` on every push to `main` and every pull request: `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`, `tools/ci_cargo_test.sh` on Linux, the wasm32 ABI test,
  `cargo deny`, and on `main` the repository guards.
- `.github/workflows/pr-guards.yml` on every pull request: the repository guards on the tree and on the pull request
  text, and the ui-script grouping checks.
- `.github/workflows/desktop.yml` (started by hand or by another workflow): `tools/ci_cargo_test.sh` on Windows and
  Linux, the GPU step, the installers and the installed-app tests.

`tools/ci_cargo_test.sh` uses `--no-fail-fast` and runs up to 12 failing tests once more, alone; the step passes only
when they pass then, and each retried test is named in a warning. A real regression fails both times.
