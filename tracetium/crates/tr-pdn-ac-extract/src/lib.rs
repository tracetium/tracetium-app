//! Impedance input read from a board: supply net + return net → the plane pair, the ports of the load and the
//! regulators and the connection of every capacitor, as `tr-pdn-ac` takes them.
//!
//! Conventions:
//! - **Plane pair.** The stored copper of both nets (after drilling, from `tr-pdn-extract`) is intersected layer by
//!   layer. Areas of other copper between two layers shield them; tracks, pads and vias between them do not. The pair
//!   is the connected facing piece with the largest area / separation; everything else that faces is listed in
//!   [`AcInput::other_facing`].
//! - **Rectangle.** [`tr_pdn_ac::PlanePair`] is a rectangle, so the piece becomes one of equal area with the side ratio
//!   of its bounding box. Clearance holes count as missing area. Places are scaled with it ([`PlaneFit::to_plane`]).
//!   [`PlaneFit::mismatch`] says how much of the area lies elsewhere.
//! - **Port.** The via that crosses the dielectric of the pair: the one of the net whose plane is farther from the
//!   component. The connection between the pins of the load and the planes is not part of the result.
//! - **Mount.** Per side the via with the shortest way along the copper of the component side, measured from the edge
//!   of the pad to the centre of the via. Every trace piece counts with its own width.
//! - **Missing values are never guessed.** A permittivity up to 1 and a loss tangent of 0 are what readers store for
//!   "not in the file", so both count as missing unless the caller states them ([`Dielectric`]).
//! - **Capacitors** are recognised by [`Evidence`]; a designator alone is not enough.
//!
//! Not covered: more than one plane pair, several vias per capacitor side, a connection that changes layers on its way
//! to the plane, the shape of a plane beyond its area.
//!
//! Nothing is left out silently: see [`Finding`] and [`AcInput::assumptions`].

#![forbid(unsafe_code)]

mod error;
mod extract;
mod finding;
mod parts;
mod plane;
mod route;
mod value;

pub use error::AcExtractError;
pub use extract::{extract, AcInput, AcRequest, BoardCapacitor, BoardPort, Dielectric, PartValues};
pub use finding::{Connection, DielectricValue, Finding, NetRole, PartValue};
pub use parts::Evidence;
pub use plane::PlaneFit;
