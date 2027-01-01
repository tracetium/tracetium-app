//! # tr-pdn-tree – the power tree of a design (R15, part PDN-3)
//!
//! * [`propose`] – which nets of the compiled schematic look like power nets, each with the reasons. A proposal is
//!   for the user to accept: nothing here decides that a net is a power net, and a net name alone never makes a
//!   proposal more than [`propose::Confidence::Weak`].
//! * [`settings`] – the user's own document beside the project: the power nets and the sources, regulators, loads and
//!   series parts on them; [`settings_file`] is its text form (`.TrPdn`).
//! * [`tree`] – the tree the document describes: source, regulators, loads, with the series parts in between.
//! * [`extend`] – power nets continued through a series part the document does not have yet.
//! * [`edit`] – changes of the document as a user makes them: take a net in or out, change what a component is.
//! * [`impedance`] – what the user states for the impedance over frequency of a rail, a part of the document.
//! * [`rail`] – nominal voltages against the return and the current each rail has to carry.
//! * [`check`] – what is missing or no longer fits the compiled schematic, before a computation is started.
//! * [`problem`] – the document's devices in the form the solvers take ([`tr_pdn::Device`]).
//!
//! Clean room: written from the project's own specification and the documented behaviour of tr-conn.
//!
//! Licence: MIT OR Apache-2.0.
#![forbid(unsafe_code)]

pub mod check;
pub mod edit;
pub mod extend;
pub mod impedance;
mod link;
pub mod problem;
pub mod propose;
pub mod rail;
pub mod settings;
pub mod settings_file;
pub mod tree;
mod value;
