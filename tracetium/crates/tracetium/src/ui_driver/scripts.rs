//! The ui-script modules that answer for their own names. A new script goes into the `script` function of its module and
//! touches no shared file; only a new module needs its two lines here, in `ui_driver/scripts/`.
//!
//! This file holds nothing but the two lists: `.gitattributes` merges it by keeping the lines of both sides, so two
//! branches that each add a module do not conflict. `cargo fmt` puts the lines back in order after such a merge.
use super::*;

mod guide_scripts;
mod net_colour_scripts;
mod net_highlight_scripts;
mod save_scripts;

type Lookup = fn(&str, &str) -> Option<Vec<(String, Step)>>;

/// Every module's lookup. The order has no meaning: each name belongs to one module (tested).
pub(super) const MODULES: &[Lookup] = &[
    assembly_scripts::script,
    design_sync_scripts::script,
    eco_scripts::script,
    guide_scripts::script,
    kicad_scripts::script,
    net_colour_scripts::script,
    net_highlight_scripts::script,
    placetab_scripts::script,
    save_scripts::script,
];

pub(super) fn by_name(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    MODULES.iter().find_map(|script| script(name, arg))
}
