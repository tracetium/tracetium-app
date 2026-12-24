//! # tr-fanout – routing commands that work on whole parts, nets or the board (Q-507)
//!
//! * [`fanout`] – a short track and a via for every SMD pad of a component that has a net.
//! * [`unroute`] – which tracks, arcs and vias Un-Route removes, and which locked ones stay.
//!
//! Both only read a board and say what to do; the window makes one undo step of it. Clean room: own design from the
//! public description of what such commands do. How the reference tool places or removes copper in detail was not
//! measured (UNVERIFIED).
#![forbid(unsafe_code)]

pub mod fanout;
pub mod unroute;
