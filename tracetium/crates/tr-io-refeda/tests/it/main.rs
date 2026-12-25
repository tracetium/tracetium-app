//! tr-io-refeda integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

mod assoc_dimension;
mod back_annotation;
mod blank_docs;
mod board_cutout_read;
mod board_origin;
mod board_shape_write;
mod circle_turn;
mod component_copy;
mod connection_lines;
mod delete_listed;
mod delete_pads;
mod dimension_kinds;
mod dimension_objects;
mod drc_options_write;
mod eco_bodies;
mod eco_library_shapes;
mod eco_remove;
mod eco_write;
mod electrical_grid;
mod generated_io;
mod grids_pads_write;
mod keepout_restrictions;
mod mm_round_trip;
mod moved_relief_conductors;
mod net_switches;
mod nets_classes_write;
mod new_dimension;
mod new_library_bytes;
mod new_object_defaults;
mod outjob;
mod own_connect;
mod pad_copper_shift;
mod pad_via_mask_records;
mod pad_via_masks_round_trip;
mod paste_switch;
mod pcb_write;
mod pcblib;
mod pin_wire_mm_grid;
mod polygon_closing_vertex;
mod polygon_delete;
mod polygon_hatch_tracks;
mod polygon_shelve_pour_over;
mod probe_rules;
mod region_arcs;
mod region_cavity;
mod region_malformed;
mod removed_component_reliefs;
mod robust_helpers;
mod roundtrip;
mod rule_fields_round_trip;
mod rules_write;
mod sample_files;
mod schdoc;
mod schlib;
mod sheet_page;
mod smartunion;
mod source_link;
mod temp_files;
mod text_flags_write;
mod text_second_place;
mod through_hole_paste;
mod track_mm_round_trip;
