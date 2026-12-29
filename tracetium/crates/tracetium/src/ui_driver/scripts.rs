//! The ui-script modules that answer for their own names. A new script goes into the `script` function of its module and
//! touches no shared file; only a new module needs its two lines here, in `ui_driver/scripts/`.
//!
//! This file holds nothing but the two lists: `.gitattributes` merges it by keeping the lines of both sides, so two
//! branches that each add a module do not conflict. `cargo fmt` puts the lines back in order after such a merge.
use super::*;

mod assembly_harness_scripts;
mod assembly_mate_scripts;
mod assembly_parts_scripts;
mod assembly_recovery_scripts;
mod assembly_start_scripts;
mod class_scripts;
mod cursor_scripts;
mod dimension_scripts;
mod flip_scripts;
mod footprint_model_scripts;
mod footprint_update_scripts;
mod footprints_scripts;
mod guide_scripts;
mod hierarchy_scripts;
mod image_scripts;
mod kicad3d_scripts;
mod lib_update_scripts;
mod make_pcblib_scripts;
mod manage_variant_scripts;
mod net_colour_scripts;
mod net_highlight_scripts;
mod pad_edit_scripts;
mod pad_scripts;
mod paste_array_scripts;
mod pdn_scripts;
mod port_sheet_scripts;
mod pour_edge_scripts;
mod region_scripts;
mod report_scripts;
mod reposition_scripts;
mod route_scripts;
mod save_scripts;
mod select_scripts;
mod sheet_from_scripts;
mod stitching_scripts;
mod symbol_drawing_scripts;
mod symbol_wizard_scripts;
mod system_text_scripts;
mod wire_scripts;
mod tool_window_scripts;

type Lookup = fn(&str, &str) -> Option<Vec<(String, Step)>>;

/// Every module's lookup. The order has no meaning: each name belongs to one module (tested).
pub(super) const MODULES: &[Lookup] = &[
    assembly_harness_scripts::script,
    assembly_parts_scripts::script,
    assembly_mate_scripts::script,
    assembly_recovery_scripts::script,
    assembly_scripts::script,
    assembly_start_scripts::script,
    cursor_scripts::script,
    design_sync_scripts::script,
    dimension_scripts::script,
    eco_scripts::script,
    footprint_model_scripts::script,
    flip_scripts::script,
    class_scripts::script,
    guide_scripts::script,
    hierarchy_scripts::script,
    image_scripts::script,
    kicad_scripts::script,
    paste_array_scripts::script,
    make_pcblib_scripts::script,
    kicad3d_scripts::script,
    pad_edit_scripts::script,
    pdn_scripts::script,
    net_colour_scripts::script,
    lib_update_scripts::script,
    footprint_update_scripts::script,
    net_highlight_scripts::script,
    manage_variant_scripts::script,
    footprints_scripts::script,
    placetab_scripts::script,
    reposition_scripts::script,
    report_scripts::script,
    region_scripts::script,
    pour_edge_scripts::script,
    port_sheet_scripts::script,
    route_scripts::script,
    pad_scripts::script,
    save_scripts::script,
    wire_scripts::script,
    sheet_from_scripts::script,
    select_scripts::script,
    stitching_scripts::script,
    system_text_scripts::script,
    symbol_drawing_scripts::script,
    symbol_wizard_scripts::script,
    tool_window_scripts::script,
];

pub(super) fn by_name(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    MODULES.iter().find_map(|script| script(name, arg))
}
