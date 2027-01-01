//! tr-route — interactive PCB router for Tracetium.
//!
//! Runs on the shared data model `tr-model` (board import / rules / edit export in
//! [`model`]); geometry is lane-local until `tr-geom` lands on main. See `../DESIGN.md`.
//! Clean-room implementation from published literature only.
//!
//! # Editor contract (interactive sessions)
//!
//! [`router::Router`], [`diffpair::PairRouter`], [`drag::DragSession`],
//! [`tune::TuneSession`] and [`diffpair::PairTuneSession`] share one life cycle: `start`,
//! `update(cursor)` once per frame (the preview), `commit()` (one edit transaction) or
//! `cancel()`. Every update is bounded by a frame budget (grid-search expansions, shove work,
//! tuning effort) so that it stays well inside a 16 ms frame; an update that hit its budget is
//! *not settled* (`is_settled() == false`) and the next update at the same cursor continues
//! where it stopped. The settled preview is exactly the result of an unbudgeted update, and
//! `commit()` settles first, so the budget changes latency, never results. An editor that
//! builds a session per frame carries the session's cache (`SearchCache`, `TuneCache`,
//! `PairTuneCache`) to the next frame's session; while a preview is unsettled it requests
//! another frame with the same cursor. A drag update that stopped at its frame work before a
//! result (`DragSettings::frame_work_cap`) shows the last preview until it settles.
//! Look-ahead: the routers' previews list the corners of the route (`Preview::corners`,
//! `PairPreview::corners`); `commit_to(corner)` places exactly the previewed copper up to
//! that corner (never a new route to it) and the editor starts the next session there. The drag
//! target under a grabbed point comes from [`drag::pick_target`] (pair context:
//! [`model::pick_pair_of`]).

#![forbid(unsafe_code)]

pub mod autotune;
pub mod convex;
pub mod diffpair;
pub mod drag;
pub mod follow;
pub mod gen;
pub mod geom;
pub mod gloss;
pub mod glosspair;
pub mod item;
pub mod line;
pub mod loops;
pub mod model;
pub mod net_lengths;
pub mod pairarc;
mod pairwave;
pub mod prof;
pub mod reround;
pub mod router;
pub mod search;
pub mod shove;
pub mod tune;
pub mod walkaround;
pub mod world;
