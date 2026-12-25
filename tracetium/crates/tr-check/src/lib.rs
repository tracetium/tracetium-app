//! # tr-check – design rule checks on demand (ARCHITECTURE §2, D-049: nothing here runs by itself)
//!
//! * [`facts`] – what the rule-scope query language can ask about every board object ([`facts::BoardFacts`]).
//! * [`ruleset`] – the board's rules compiled once: every scope parsed and evaluated for every object into bit
//!   sets, so "which rule applies to this object / pair" is a priority-ordered bit test ([`ruleset::RuleSet`]).
//! * [`violation`] – one violation type for every check, with its own message text ([`violation::Violation`]).
//! * [`batch`] – the batch design rule check: the geometric checks of tr-geom plus the simple scans of this crate,
//!   per rule type, cancellable, with a summary that never hides a type ([`batch::run_batch`]).
//! * [`copper`] – the report options Report Broken Planes and Report Dead Copper (Q-074).
//! * [`more`] – the checks added by Q-052: net antennae and the SMD entry / corner / plane rules.
//! * [`surface`] – the Q-052 checks of the board surface: silkscreen to mask / to silkscreen, mask slivers,
//!   component clearance.
//! * [`online`] – the same list kept current edit by edit, for the online check behind its switch
//!   ([`online::OnlineState`]).
//! * [`fit`] – does new copper fit: the online check asked by the commands that place copper by themselves.
//! * [`dfm`] – the manufacturability check (QUEUE Q-118): the board against a maker profile, on the same engines
//!   ([`dfm::run`]).
//! * [`fab`] / [`fab_view_data`] – fabrication files read back: into a board for that check, and as a set of layers
//!   to look at, query and measure.
//! * [`library`] – the Component Rule Check of symbols and footprints in libraries ([`library::check_symbol`]).
//! * [`report`] – the report page of a finished batch check ([`report::html`]).
//!
//! Clean room: written from the reference documentation, file observations and own design (no third-party source).
#![forbid(unsafe_code)]

pub mod batch;
mod body_side;
pub mod copper;
pub mod copper_text;
pub mod dfm;
pub mod dfm_report;
pub mod fab;
pub mod fab_view_data;
pub mod facts;
pub mod fit;
pub mod library;
pub mod more;
pub mod online;
pub mod padexit;
pub mod past_outline;
pub mod report;
pub mod ruleset;
pub mod surface;
pub mod violation;

pub use batch::{
    checked_types, drc_violations, pour_view, run_batch, starved_thermal_findings, BatchOptions,
    BatchResult, Progress, TypeState, TypeSummary,
};
pub use facts::BoardFacts;
pub use online::{online_types, online_types_of, OnlineDelta, OnlineState};
pub use ruleset::{RuleSet, ScopeIssue};
pub use violation::{Severity, Violation, ViolationKind};
