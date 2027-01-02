//! tr-out integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

mod barcode;
mod bottom_text;
mod component_layer;
mod consumers;
mod determinism;
mod dimension;
mod edge_cases;
mod fab_package;
mod footprint;
mod gbrjob;
mod gerber_drill;
mod gerbonara;
mod image_compare;
mod ipc2581;
mod ipc2581_custom_pad_openings;
mod ipc2581_keepout;
mod ipc2581_layer_names;
mod ipc2581_npth_pads;
mod ipc2581_stackup;
mod ipc356_measured;
mod mask_from_hole;
mod mask_offset;
mod mask_paste_fills;
mod mirrored_print;
mod net_exports;
mod not_fitted_paste_image;
mod odbpp;
mod odbpp_comp_layers;
mod odbpp_custom_pad_openings;
mod odbpp_full_circle;
mod odbpp_none_net;
mod odbpp_origin;
mod odbpp_part_name;
mod odbpp_rout;
mod odbpp_surface_holes;
mod odbpp_text_surfaces;
mod origin_shift;
mod pad_copper_shift;
mod pdf;
mod pdf_tables;
mod place_point;
mod plain_gerber;
mod pnp_measured_files;
mod pnp_pad_columns;
mod pnp_separator_rotation;
mod pour_holes;
mod profile;
mod pygerber;
mod reference;
mod region_kinds;
mod saved_slots;
mod text;
mod truetype;
mod unused_pads;
