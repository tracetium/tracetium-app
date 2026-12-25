//! Copper of a board net as input of the power delivery network analysis: `Board` + net → [`tr_pdn::NetCopper`].
//!
//! What counts as copper of a net: tracks, arcs, pads (custom pad shapes included), via lands, fills, copper regions,
//! polygon pours by their **stored** fill (nothing is re-poured) and negative planes of the net. Unused inner pad
//! shapes that the outputs leave out are left out here too.
//!
//! Conventions on top of the contract of `tr-pdn`:
//! - Areas are the copper **after drilling**: every drill, plated or not, is a hole in the polygons. A barrel meets
//!   the copper at the edge of its hole.
//! - Copper outside the board outline or inside a cut-out is cut off (castellated pads), and reported.
//! - [`Barrel::drill_m`] of a slot or square hole is the diameter of the round hole with the same wall length; the
//!   extraction lists that as an assumption.
//! - The board does not say whether hole sizes are drilled or finished; they are taken as drilled, and the
//!   extraction lists that as an assumption.
//! - A through-hole pad of a component contacts every layer it has copper on, and its lead is taken as soldered on
//!   the copper layer farthest from the component ([`Terminal::soldered`], listed as an assumption): the current to
//!   the other layers flows through the pad's plating, which the solver checks like a via. A pad without a component
//!   has no lead and contacts its uppermost copper only; its barrel carries the current like a via.
//! - Pieces that only meet in a point are reported as not connected. Their polygons share that vertex, so a mesh that
//!   merges equal points still carries current through it.
//! - The board model holds no plating thickness, so the caller states it ([`Plating`]).
//! - Copper texts carry no net and are not part of any net's copper.
//!
//! Nothing is left out silently: see [`Finding`].
//!
//! [`Barrel::drill_m`]: tr_pdn::Barrel::drill_m
//! [`Terminal::soldered`]: tr_pdn::Terminal::soldered

#![forbid(unsafe_code)]

mod copper;
mod extract;
mod finding;
mod stack;

pub use extract::{barrel_id, net_key, pad_id, ExtractOptions, Extraction, Extractor, Plating};
pub use finding::Finding;
pub use stack::copper_layers;
