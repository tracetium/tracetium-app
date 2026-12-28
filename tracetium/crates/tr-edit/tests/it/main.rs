//! tr-edit integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

mod arc_turn;
mod assembly;
mod auto_junctions;
mod auto_texts;
mod board_clip;
mod dimension_follow;
mod drag_hotspot_snap;
mod drag_kinds;
mod drag_loop_wire;
mod draw_order;
mod edit;
mod ellipse_turn;
mod flip_custom_pads;
mod hotspot_snap;
mod junctions_move_undo;
mod keep_connections;
mod library_update;
mod ortho;
mod resize;
mod rotate_any;
mod sheet_entry;
mod slanted_lines;
mod turn_sheet_symbol;
mod undo_move_every_kind;
mod versions_board;
mod versions_sheet;
mod wire_location;
mod wire_vertex;
mod wiring;
