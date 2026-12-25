//! The report of a power analysis: one HTML page of own layout, built from a finished [`DcResult`], the
//! [`DcProblem`] it was solved for and what the caller knows beyond them ([`ReportInfo`]).
//!
//! Nothing is computed again and nothing is written: the caller writes the text to a file when the user asks for a
//! report. The page needs no other file and no network (the map pictures are inside). The same input gives the same
//! bytes; the date stands on a line of its own.
//!
//! The page never says more than the result does: `OK` needs a limit, a limit nobody confirmed is called an estimate
//! wherever a verdict rests on it, and values that are missing or not finite are named so.

#![forbid(unsafe_code)]

mod ac;
mod map;
mod page;
mod text;

pub use map::base64;

use std::collections::BTreeMap;

use tr_pdn::{Assumption, DcProblem, DcResult, NetKey, Point};
use tr_pdn_ac::{Design, DesignInput, Pdn, Sweep, TargetImpedance};

/// Where the value of a limit comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitBasis {
    /// The user entered or confirmed the value.
    Confirmed,
    /// Filled in by the application and not confirmed by the user.
    Estimate {
        /// Why this value, in plain words, from the table the value was taken from; empty when the reason is not known,
        /// e.g. for a number stored by an older version.
        reason: String,
    },
}

/// Where each value of [`tr_pdn::Limits`] comes from. It has no meaning for a limit that is `None` (left empty by the
/// user: not checked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitBases {
    /// Basis of [`tr_pdn::Limits::max_drop_fraction`].
    pub drop: LimitBasis,
    /// Basis of [`tr_pdn::Limits::max_current_density`].
    pub current_density: LimitBasis,
    /// Basis of [`tr_pdn::Limits::max_barrel_current`].
    pub barrel_current: LimitBasis,
}

/// What the page says besides the problem and its result.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportInfo {
    /// Board document name, e.g. `Main.PcbDoc`.
    pub board: String,
    /// Project name; empty = not shown.
    pub project: String,
    /// Date and time of the report as text.
    pub date: String,
    /// Version of the application as text.
    pub version: String,
    /// Name of the chosen mesh detail, e.g. `Normal`.
    pub detail: String,
    /// The board or an input changed after the run.
    pub outdated: bool,
    /// Origin of the board in the coordinates of the problem; places are shown relative to it.
    pub origin: Point,
    /// Display name of each net. A net without an entry is shown by its key.
    pub net_names: BTreeMap<NetKey, String>,
    /// Display name of each copper layer, in the order of [`DcProblem::layers`]. A layer without a name is `L<n>`.
    pub layer_names: Vec<String>,
    /// Where the limits come from.
    pub limits: LimitBases,
    /// The copper temperature is the application's default, not the user's value.
    pub temperature_assumed: bool,
}

/// What stands at the head and the foot of every page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageAbout<'a> {
    pub board: &'a str,
    /// Empty = not shown.
    pub project: &'a str,
    pub date: &'a str,
    pub version: &'a str,
}

impl ReportInfo {
    fn about(&self) -> PageAbout<'_> {
        PageAbout {
            board: &self.board,
            project: &self.project,
            date: &self.date,
            version: &self.version,
        }
    }
}

/// The impedance of one rail seen from one load, for [`html_with_impedance`] and [`impedance_html`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RailImpedance<'a> {
    pub net: &'a NetKey,
    /// Where the impedance is seen from, e.g. the designator of the load.
    pub seen_from: &'a str,
    /// The rail the sweep was calculated for.
    pub pdn: &'a Pdn,
    /// Designators of [`Pdn::capacitors`], in the same order. A missing one is shown as a dash.
    pub capacitor_names: &'a [String],
    pub sweep: &'a Sweep,
    /// What the impedance is compared with, and where that value comes from. `None` = not judged.
    pub target: Option<(TargetImpedance, &'a LimitBasis)>,
    /// A capacitor proposal and the input it was made from.
    pub design: Option<(&'a DesignInput, &'a Design)>,
    /// What had to be assumed to get this rail from the board, one sentence each. Net keys in it are shown as names.
    pub assumptions: &'a [String],
}

/// Said with every result, in the program and on the page, until the calculation was compared with a measured board.
pub const NOT_MEASURED: &str =
    "Beta: checked against hand calculations, not yet against a measured board.";

/// File name of the report of a board: `Power Analysis - <board without extension>.html`.
pub fn file_name(board_doc: &str) -> String {
    format!("Power Analysis - {}.html", stem(board_doc))
}

/// File name of the page with the impedance alone: `Impedance - <board without extension>.html`.
pub fn impedance_file_name(board_doc: &str) -> String {
    format!("Impedance - {}.html", stem(board_doc))
}

/// Name of a board document without folder and extension.
fn stem(board_doc: &str) -> &str {
    let base = board_doc.rsplit(['/', '\\']).next().unwrap_or(board_doc);
    match base.rfind('.') {
        Some(i) if i > 0 => &base[..i],
        _ => base,
    }
}

/// Code of an assumption that tells something about the copper of a net the user should look at.
pub const COPPER_NOTE: &str = "copper-note";

/// Code of an assumption that names pins of a part which the schematic has on another net than the board.
pub const SCHEMATIC_DIFFERS: &str = "schematic-differs";

/// The name of an assumption for the user, from its code; an unknown code is its own name.
pub fn assumption_name(code: &str) -> &str {
    match code {
        Assumption::SLOT_AS_ROUND_BARREL => "Slot calculated as a round hole",
        Assumption::PLATING_DEFAULT => "Hole plating assumed",
        Assumption::ISLAND_WITHOUT_TERMINAL => "Copper without a connected pin",
        Assumption::PIN_CURRENT_SHARED => "Current split over several pins",
        Assumption::BARREL_NOT_CONNECTED => "Via that joins no layers",
        Assumption::NET_NOT_A_RAIL => "Drop not checked",
        Assumption::SHARED_VIA_RING => "Pads on the ring of one via",
        Assumption::NET_SPLIT => "Net in separate pieces",
        "hole-size-as-drilled" => "Hole size taken as drilled",
        "plating-closes-hole" => "Plating fills the hole",
        page::LIMIT_ESTIMATE => "Limit is an estimate",
        COPPER_NOTE => "Copper to look at",
        SCHEMATIC_DIFFERS => "Schematic and board differ",
        other => other,
    }
}

/// The page with the impedance of `rails` alone, for a board without a result of the voltage drop.
pub fn impedance_html(
    about: &PageAbout<'_>,
    rails: &[RailImpedance<'_>],
    left_out: &[String],
) -> String {
    page::impedance_page(about, rails, left_out)
}

/// The report page.
pub fn html(problem: &DcProblem, result: &DcResult, info: &ReportInfo) -> String {
    html_with_impedance(problem, result, info, &[], &[])
}

/// The report page with a section on the impedance of `rails`, in the given order. `left_out` names the
/// nets whose impedance is outdated and not shown. Without any of them it is the page of [`html`].
pub fn html_with_impedance(
    problem: &DcProblem,
    result: &DcResult,
    info: &ReportInfo,
    rails: &[RailImpedance<'_>],
    left_out: &[String],
) -> String {
    page::Page::new(problem, result, info, rails, left_out).build()
}
