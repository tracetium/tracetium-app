//! tr-geom — Tracetium geometry core (LGEO lane).
//!
//! Works on the shared document model `tr-model` (units: 1 = 10 pm, Y up):
//! [`model`] turns a model board into per-layer shapes ([`board::GeomBoard`],
//! kept in an R*-tree [`index`]), [`dist`] gives exact-enough distances,
//! [`boolean`] polygon booleans / offsets, [`pour`] / [`tiled`] copper pour,
//! [`drc`] clearance checking. See `lanes/lgeo/DESIGN.md`.
#![forbid(unsafe_code)]

pub mod board;
pub(crate) mod board_edge;
pub mod boolean;
pub mod check;
pub mod conn;
mod conn_pieces;
mod contours;
pub mod diag;
pub mod dist;
pub mod drc;
pub mod edgegrid;
pub mod full_width;
pub mod hatch;
pub mod holes;
pub mod index;
mod keepout_overlap;
mod land_connect;
pub mod model;
mod moved_spokes;
pub mod neck;
mod neck_tip;
mod other_objects;
pub mod outline_ops;
pub mod plane;
pub mod pour;
mod pour_edge;
mod pour_kinds;
pub mod prof;
mod range;
pub mod ratsnest;
pub mod routed;
pub mod shape;
mod spoke_block;
pub mod spokes;
pub mod stored;
pub mod synth;
pub mod tiled;
mod tip_ends;
pub mod unused;
