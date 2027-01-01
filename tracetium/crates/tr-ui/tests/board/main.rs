//! tr-ui integration tests: board editing (files board_*.rs).
//!
//! One test binary per group instead of one per file (Q-090): every binary links the whole tr-ui crate, and ~100 of
//! them made the Windows test step exceed its time limit. Add a new test file to the group that fits and list it here.
//! Own binaries on purpose: tests/gpu3d.rs (headless GPU, own CI step), tests/route_budget.rs (timing budget,
//! asserted in release builds – other tests in the same process would load the CPU while it measures),
//! tests/mentions.rs + tests/mention_open.rs (they set tr_render's process-wide mention names, which every project
//! opened by another test resets) and tests/speed_tables.rs (a table of times that is run by hand: other tests in the
//! same process would load the CPU while it measures).
//! Tests in one binary run in parallel threads of ONE process: a test that changes process-wide state (tr_render's
//! set_mentions / set_project_parameters / set_document_colours, environment variables) needs its own binary.

mod board_alt_drag;
mod board_arrange;
mod board_clipboard;
mod board_component_clipboard;
mod board_convert;
mod board_copy_reference;
mod board_cutouts;
mod board_delete_component;
mod board_delete_pads;
mod board_dimension_edit;
mod board_dimension_follow;
mod board_dimension_handles;
mod board_dimension_props;
mod board_duplicate;
mod board_fill_props;
mod board_fill_resize;
mod board_flip;
mod board_flip_selection;
mod board_free_select_move;
mod board_grids;
mod board_guides;
mod board_ids_after_save;
mod board_locked;
mod board_locked_prims;
mod board_measure;
mod board_move_shape;
mod board_origin;
mod board_outline_modes;
mod board_paste_array;
mod board_paste_class;
mod board_paste_special;
mod board_place_dimension;
mod board_place_fill;
mod board_place_image;
mod board_place_polygon;
mod board_place_region;
mod board_place_string;
mod board_polygon_delete;
mod board_polyops;
mod board_pour_edit;
mod board_pour_manager;
mod board_pour_manager_more;
mod board_pour_props;
mod board_pour_state;
mod board_properties;
mod board_q109;
mod board_q126;
mod board_q136;
mod board_region_arc_hole;
mod board_reposition;
mod board_route_menu;
mod board_rq115;
mod board_rq126;
mod board_rq136;
mod board_save_twice;
mod board_select;
mod board_shape;
mod board_string_inplace;
mod board_string_over_track;
mod board_string_props;
mod board_text_repair;
mod board_text_style;
mod board_via_stitching;
mod gerber_x2_origin;
mod outjob_job_file;
mod pour_past_outline;
