//! tr-mcp integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/ – here
//! tests/export_design.rs and tests/sheet_picture.rs: they compare the pixels of sheet pictures, which tr_render's
//! process-wide project parameters / document paths / images set by other tests change.

mod annotate;
mod assembly;
mod classes;
mod compilemask;
mod connview;
mod dfm;
mod dimensions;
mod directives;
mod drawing;
mod eco;
mod edit;
mod filter;
mod footprint;
mod harness;
mod import_library;
mod kicad;
mod library_symbol;
mod mcad;
mod mcp_drive;
mod noerc_validate;
mod outputs;
mod outputs_agree;
mod parameters;
mod place;
mod polyops;
mod pourprops;
mod pours;
mod power;
mod power_impedance;
mod projopts;
mod route_rules;
mod rules;
mod savedelete;
mod sheetdraw;
mod structure;
mod title_block;
mod wslink;
