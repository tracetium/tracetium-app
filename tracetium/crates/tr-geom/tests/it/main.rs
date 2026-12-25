//! tr-geom integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

#[path = "../common/blocks.rs"]
mod blocks;
#[path = "../common/copper.rs"]
mod copper_gen;
#[path = "../common/opening.rs"]
mod opening;

mod auto_spokes;
mod block_edit;
mod boolean_props;
mod bounded_dist;
mod check_all;
mod clearance_outline;
mod custom_pad;
mod degenerate;
mod degenerate_model;
mod diag;
mod far_shapes;
mod fill_splice;
mod flip;
mod hatched_pours;
mod hole_kinds;
mod holes_of;
mod huge_rule_values;
mod index_regress;
mod keepout_drc;
mod keepout_prims;
mod keepout_restrictions;
mod licences;
mod model_adapter;
mod model_rules;
mod neck;
mod neck_blocks;
mod neck_corner_loss;
mod neck_fuse;
mod neck_props;
mod neck_tiled;
mod online_props;
mod outline_hole_properties;
mod plane_props;
mod pour_board_edge;
mod pour_pieces;
mod pour_props;
mod pour_rule_cases;
mod pour_thin_pieces;
mod props;
mod refeda_probes;
mod refeda_probes_relief;
mod relief_shape;
mod routed_degenerate;
mod same_net_pours;
mod stored;
mod text;
mod text_box;
mod thermal_rotated;
mod thin_piece_exempt;
mod unnetted_pin_shorts;
mod whole_spokes;
mod window_local;
