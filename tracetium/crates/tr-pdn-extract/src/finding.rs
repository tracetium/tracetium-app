//! What the extraction noticed about the copper of a net.

use std::fmt;

use tr_model::{ObjectId, PadId, PolygonId};
use tr_pdn::{LayerIndex, Point};

/// Something about the net's copper that the user should know before trusting a result.
#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    /// Copper joined to no pad of the net. It stays in the areas; no current can flow through it.
    Island {
        /// Pieces of the island, one entry per piece: layer and area in m².
        pieces: Vec<(LayerIndex, f64)>,
        /// A corner of the first piece.
        at: Point,
    },
    /// The pads of the net lie on several pieces of copper that nothing joins: one list of pads per piece.
    SplitNet {
        /// Pads of each connected part, ordered by id.
        parts: Vec<Vec<PadId>>,
    },
    /// A polygon pour of the net has no stored fill, so it contributes no copper.
    NotPoured {
        /// The pour.
        polygon: PolygonId,
        /// Its name.
        name: String,
        /// Its layer.
        layer: LayerIndex,
        /// It is shelved on purpose, not just waiting for a pour.
        shelved: bool,
    },
    /// An object of the net that has no copper area (zero width or size, or a layer the board does not have).
    NoCopper {
        /// The object.
        object: ObjectId,
    },
    /// A pad of the net without copper on any layer; no device can be attached to it.
    PadWithoutCopper {
        /// The pad.
        pad: PadId,
    },
    /// A plated hole that joins no two layers although the board has several.
    NoBarrel {
        /// The via or pad.
        object: ObjectId,
    },
    /// Copper outside the board outline or in a cut-out was cut off.
    OffBoard {
        /// Layer of the copper.
        layer: LayerIndex,
        /// Removed area in m².
        area_m2: f64,
    },
    /// Copper without a net touches the net (e.g. a net tie); it is not part of the areas.
    UnnettedCopper {
        /// The touching object.
        object: ObjectId,
    },
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Island { pieces, at } => write!(
                f,
                "copper island without a pad near ({:.3}, {:.3}) mm, {:.3} mm² in {} piece(s)",
                at.x * 1e3,
                at.y * 1e3,
                pieces.iter().map(|p| p.1).sum::<f64>() * 1e6,
                pieces.len()
            ),
            Self::SplitNet { parts } => write!(
                f,
                "the pads of the net lie on {} parts that no copper joins",
                parts.len()
            ),
            Self::NotPoured {
                name,
                layer,
                shelved,
                ..
            } => write!(
                f,
                "polygon {name} on copper layer {} is {}; its copper is missing",
                layer.0,
                if *shelved { "shelved" } else { "not poured" }
            ),
            Self::NoCopper { object } => write!(f, "object {} has no copper area", object.0),
            Self::PadWithoutCopper { pad } => write!(f, "pad {} has no copper", pad.0),
            Self::NoBarrel { object } => {
                write!(f, "plated hole {} joins no two copper layers", object.0)
            }
            Self::OffBoard { layer, area_m2 } => write!(
                f,
                "{:.3} mm² of copper on layer {} lies outside the board and was cut off",
                area_m2 * 1e6,
                layer.0
            ),
            Self::UnnettedCopper { object } => write!(
                f,
                "object {} touches the net but carries no net; its copper is not included",
                object.0
            ),
        }
    }
}
