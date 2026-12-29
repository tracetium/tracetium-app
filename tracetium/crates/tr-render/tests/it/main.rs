//! tr-render integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

mod board_cull;
mod board_hover;
mod board_inventory;
mod body_look;
mod dimensions;
mod directive_look;
mod entry_look;
mod font_styles;
mod harness_look;
mod image_look;
mod inventory;
mod line_ends;
mod line_styles;
mod look_zoo;
mod net_colours;
mod net_label_look;
mod noerc_look;
mod off_sheet_look;
mod own_text_pick;
mod pad_holes;
mod pick_kinds;
mod pin_symbols_look;
mod port_look;
mod pour_many_holes;
mod power_map;
mod power_styles;
mod sheet_cull;
mod special_concat;
mod text;
mod text_frame;
mod text_layout;
mod text_pdf;
mod text_sharp;
mod text_zoom;
mod via_net;
mod viewcfg;
mod wire_box;
