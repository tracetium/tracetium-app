//! tr-ui integration tests: everything else (application, schematic, panels, outputs).
//!
//! One test binary per group instead of one per file (Q-090): every binary links the whole tr-ui crate, and ~100 of
//! them made the Windows test step exceed its time limit. Add a new test file to the group that fits and list it here.
//! Own binaries on purpose: tests/gpu3d.rs (headless GPU, own CI step), tests/route_budget.rs (timing budget,
//! asserted in release builds – other tests in the same process would load the CPU while it measures),
//! tests/mentions.rs + tests/mention_open.rs (they set tr_render's process-wide mention names, which every project
//! opened by another test resets) and tests/speed_tables.rs (a table of times that is run by hand: other tests in the
//! same process would load the CPU while it measures).
//! tests/activebar.rs also owns its process: unrelated sheet-font requests must not
//! consume the toolbar harness's immediate-repaint settling budget.
//! Tests in one binary run in parallel threads of ONE process: a test that changes process-wide state (tr_render's
//! set_mentions / set_project_parameters / set_document_colours, environment variables) needs its own binary.

mod add_document;
mod add_new_kinds;
mod annotate;
mod area_select;
mod area_select_lib;
mod arrow_nudge;
mod assembly_3d;
mod assembly_canvas;
mod assembly_check;
mod assembly_connect;
mod assembly_doc;
mod assembly_props;
mod auto_junctions_ui;
mod autosave;
mod autosave_kicad;
mod back_sync;
mod board_layers_q227;
mod board_undrawn_q227;
mod close_commands;
mod close_prompt;
mod compile_mask_q119;
mod connections;
mod connections_q093;
mod connections_q123;
mod context_menu_q178;
mod create_lib_symbol;
mod cross_map;
mod cross_probe;
mod cross_select;
mod ctrl_drag;
mod dfm;
mod dialogs_close;
mod directives;
mod dock_drop;
mod draft_close;
mod draft_open;
mod draw_order_of;
mod drc_dialog;
mod drc_options;
mod eco;
mod eco_kicad;
mod editor_beta;
mod entry_sync;
mod filter_query_q124;
mod find_similar;
mod find_text;
mod footprint_new_pad_designator;
mod fpwizard;
mod free_documents;
mod gestures;
mod harness_lib_doc;
mod harness_mate;
mod import_footprint;
mod import_symbol;
mod inplace_labels;
mod inspector;
mod keymap;
mod layer_sets;
mod layout;
mod library_comment;
mod location_links;
mod mcp_guide;
mod messages_jump;
mod messages_panel;
mod middle_click_tab;
mod modified_flag;
mod multi_props;
mod native_windows;
mod new_footprint_library;
mod new_library_q354;
mod new_project_browse;
mod new_project_description;
mod new_project_template;
mod noerc_symbol;
mod online_drc;
mod order;
mod palette;
mod param_manager;
mod params_grid;
mod pin_placement;
mod pin_properties;
mod place_sheet_entry;
mod placement_multi_part;
mod placement_part_keys;
mod placement_tab;
mod placement_tab_board;
mod placement_tab_draw;
mod placement_tab_part;
mod placement_tab_shape;
mod placement_tab_sheet;
mod placement_tab_wire;
mod pnp_variants_reference;
mod power_port_styles;
mod prjend;
mod project_windows;
mod properties;
mod recent_all;
mod recent_docs;
mod refused_value;
mod refused_value_board;
mod replace_text;
mod rule_value_connect;
mod rules_editor;
mod save_after_delete;
mod save_all;
mod save_as;
mod save_as_browse;
mod sch_clipboard;
mod select_connected;
mod select_physical;
mod selection_filter;
mod sheet_align;
mod sheet_duplicate;
mod sheet_page;
mod sheet_snap;
mod statusbar;
mod sync_options;
mod text_bench;
mod text_frame_edit;
mod text_frame_props;
mod text_string_props;
mod titleblock;
mod toast;
mod ui;
mod undo_links_q178;
mod unsupported_kinds;
mod vertex_edit;
mod view3d;
mod viewcfg_q146;
mod viewcfg_tab_q232;
mod wire_modes;
mod wizard_spec;
mod wslink;
mod zoom;
