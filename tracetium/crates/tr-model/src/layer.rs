//! Layers and the layer stack-up.
//!
//! Copper layers are numbered **0 = top … n-1 = bottom** ([`Layer::Copper`]); the number of copper layers comes from
//! the [`Stackup`]. A copper layer is either a signal layer or a plane (negative) layer – see [`CopperKind`]. RefEDA's
//! "Mid-Layer k" and "Internal Plane k" both map to `Copper(i)` in stack order.

use crate::units::Coord;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Side {
    Top,
    Bottom,
}

impl Side {
    pub fn flip(self) -> Side {
        match self {
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
        }
    }
}

/// A board layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Layer {
    /// Copper layer by stack index (0 = top).
    Copper(u8),
    /// Silkscreen.
    Overlay(Side),
    /// Solder paste (stencil).
    Paste(Side),
    /// Solder mask (openings are positive).
    SolderMask(Side),
    /// Mechanical layer, 1-based like RefEDA (Mechanical 1 … ).
    Mechanical(u16),
    /// Keep-out layer (RefEDA's dedicated keep-out layer).
    KeepOut,
    /// All copper layers (through-hole pads, vias).
    MultiLayer,
    DrillGuide,
    DrillDrawing,
}

impl Layer {
    pub fn is_copper(self) -> bool {
        matches!(self, Layer::Copper(_))
    }
    /// The layer's side for side-bound non-copper layers.
    pub fn side(self) -> Option<Side> {
        match self {
            Layer::Overlay(s) | Layer::Paste(s) | Layer::SolderMask(s) => Some(s),
            _ => None,
        }
    }
    /// Mirror the layer to the other side of a board with `copper_count` copper layers (bottom-side placement). A
    /// copper layer below the last one of this board (a copy from a board with more layers, Q-479) counts as the last.
    pub fn flipped(self, copper_count: u8) -> Layer {
        match self {
            Layer::Copper(i) if copper_count > 0 => {
                Layer::Copper((copper_count - 1).saturating_sub(i))
            }
            Layer::Overlay(s) => Layer::Overlay(s.flip()),
            Layer::Paste(s) => Layer::Paste(s.flip()),
            Layer::SolderMask(s) => Layer::SolderMask(s.flip()),
            l => l,
        }
    }
    /// Default display name (RefEDA style for 2+ copper layers: Top Layer / Mid-Layer k / Bottom Layer).
    pub fn default_name(self, copper_count: u8) -> String {
        match self {
            Layer::Copper(0) => "Top Layer".into(),
            Layer::Copper(i) if i + 1 == copper_count => "Bottom Layer".into(),
            Layer::Copper(i) => format!("Mid-Layer {}", i),
            Layer::Overlay(Side::Top) => "Top Overlay".into(),
            Layer::Overlay(Side::Bottom) => "Bottom Overlay".into(),
            Layer::Paste(Side::Top) => "Top Paste".into(),
            Layer::Paste(Side::Bottom) => "Bottom Paste".into(),
            Layer::SolderMask(Side::Top) => "Top Solder".into(),
            Layer::SolderMask(Side::Bottom) => "Bottom Solder".into(),
            Layer::Mechanical(n) => format!("Mechanical {}", n),
            Layer::KeepOut => "Keep-Out Layer".into(),
            Layer::MultiLayer => "Multi-Layer".into(),
            Layer::DrillGuide => "Drill Guide".into(),
            Layer::DrillDrawing => "Drill Drawing".into(),
        }
    }
}

/// Set of layers an object applies to (pads, keepouts, rules).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LayerSet {
    One(Layer),
    /// Every copper layer.
    AllCopper,
    /// Copper span from..=to (blind/buried vias), stack indices.
    CopperSpan {
        from: u8,
        to: u8,
    },
    List(Vec<Layer>),
}

impl LayerSet {
    pub fn contains(&self, l: Layer, copper_count: u8) -> bool {
        match self {
            LayerSet::One(x) => *x == l || (*x == Layer::MultiLayer && l.is_copper()),
            LayerSet::AllCopper => matches!(l, Layer::Copper(i) if i < copper_count),
            LayerSet::CopperSpan { from, to } => {
                let (a, b) = (*from.min(to), *from.max(to));
                matches!(l, Layer::Copper(i) if i >= a && i <= b)
            }
            LayerSet::List(v) => v.contains(&l),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CopperKind {
    /// Positive copper (tracks, pours).
    Signal,
    /// Negative plane layer: copper everywhere except anti-pads / split lines.
    Plane,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DielectricKind {
    Core,
    Prepreg,
    SolderMask,
    Overlay,
    Other,
}

/// One entry of the physical stack, top to bottom.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StackEntry {
    Copper {
        /// Stack index = `Layer::Copper(index)`.
        index: u8,
        name: String,
        kind: CopperKind,
        thickness: Coord,
        /// Net of a plane layer (e.g. GND), by name.
        plane_net: Option<String>,
    },
    Dielectric {
        name: String,
        kind: DielectricKind,
        thickness: Coord,
        /// Relative permittivity.
        dk: f64,
        /// Loss tangent.
        df: f64,
        material: String,
    },
}

/// The board's layer stack-up and layer names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stackup {
    /// Physical stack top → bottom (copper + dielectrics, optionally solder mask / overlay entries).
    pub entries: Vec<StackEntry>,
    /// Mechanical layers in use with their names (1-based number, name).
    pub mechanical: Vec<(u16, String)>,
    /// Plane pull-back from the board edge per plane copper index (since 0.5.0, LOUT request 16a; RefEDA layer
    /// property "Pullback distance"). Missing entry = [`Stackup::DEFAULT_PULLBACK`] – use [`Stackup::plane_pullback`].
    #[serde(default)]
    pub plane_pullback: std::collections::BTreeMap<u8, Coord>,
    /// Mechanical layer pairs (1-based numbers, e.g. Top / Bottom Courtyard; RefEDA Board6 `MECHPAIRnL1/L2`).
    /// RefEDA's IPC-2581 export lists the partner of a listed mechanical layer even when it is not enabled.
    #[serde(default)]
    pub mechanical_pairs: Vec<(u16, u16)>,
    /// Names of mechanical layers known to the file but not in [`Stackup::mechanical`] (disabled layers).
    #[serde(default)]
    pub mechanical_names: std::collections::BTreeMap<u16, String>,
    /// Layer type of a mechanical layer as the file names it (1-based number → kind text; QUEUE Q-122): RefEDA
    /// Board6 `LAYER<56+k>MECHKIND` / `V9_*_LAYERk_MECHKIND` (`CourtyardTop`, `CourtyardBottom`, `AssemblyTop`,
    /// `ComponentOutlineTop`, …); KiCad `F.CrtYd` / `B.CrtYd`. Use [`Stackup::courtyard_layer`].
    #[serde(default)]
    pub mechanical_kinds: std::collections::BTreeMap<u16, String>,
    /// Solder-mask coating per side (`[top, bottom]`) from the RefEDA layer stack (V9 stack entry with dielectric
    /// type 3). Kept apart from [`Stackup::entries`] so board thickness, 3D and dielectric lists stay copper +
    /// dielectrics; RefEDA's IPC-2581 `Stackup` counts it (overall thickness incl. both coats – oracle refout, 3 boards).
    #[serde(default)]
    pub solder_mask: [Option<MaskCoat>; 2],
    /// The thickness of the finished board as the source file states it, apart from its layers (KiCad's general
    /// board thickness, solder mask included). `None` = the file states none. Use [`Stackup::board_thickness`].
    #[serde(default)]
    pub finished_thickness: Option<Coord>,
}

/// εr of a dielectric whose source file states none: no solid has 1.
pub const UNSET_DK: f64 = 1.0;
/// Loss tangent of a dielectric whose source file states none: no real material has 0.
pub const UNSET_DF: f64 = 0.0;

/// The relative permittivity stored as `dk` when it is a real one, `None` when it is not set ([`UNSET_DK`]) or
/// damaged. What leaves the program (files, tables) shows a value only then.
pub fn known_dk(dk: f64) -> Option<f64> {
    (dk.is_finite() && dk > UNSET_DK).then_some(dk)
}

/// The loss tangent stored as `df` when it is a real one, as [`known_dk`].
pub fn known_df(df: f64) -> Option<f64> {
    (df.is_finite() && df > UNSET_DF).then_some(df)
}

/// A solder-mask coating of one board side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaskCoat {
    pub thickness: Coord,
    pub material: String,
}

impl Stackup {
    /// RefEDA's default plane pull-back (20 mil).
    pub const DEFAULT_PULLBACK: Coord = 20 * crate::units::UNITS_PER_MIL;

    /// Pull-back of the plane on copper `index` (default 20 mil when the file stores none).
    pub fn plane_pullback(&self, index: u8) -> Coord {
        self.plane_pullback
            .get(&index)
            .copied()
            .unwrap_or(Self::DEFAULT_PULLBACK)
    }

    /// A plain stack with `n` copper layers (35 µm), FR-4 dielectrics splitting `total` evenly.
    pub fn simple(n: u8, total: Coord) -> Stackup {
        let mut entries = Vec::new();
        let cu = crate::units::um(35.0);
        let diel = if n > 1 {
            (total - cu * n as Coord) / (n as Coord - 1)
        } else {
            total - cu
        };
        for i in 0..n {
            entries.push(StackEntry::Copper {
                index: i,
                name: Layer::Copper(i).default_name(n),
                kind: CopperKind::Signal,
                thickness: cu,
                plane_net: None,
            });
            if i + 1 < n {
                entries.push(StackEntry::Dielectric {
                    name: format!("Dielectric {}", i + 1),
                    kind: if i % 2 == 0 {
                        DielectricKind::Core
                    } else {
                        DielectricKind::Prepreg
                    },
                    thickness: diel,
                    dk: 4.5,
                    df: 0.02,
                    material: "FR-4".into(),
                });
            }
        }
        Stackup {
            plane_pullback: Default::default(),
            entries,
            mechanical: vec![(1, "Mechanical 1".into())],
            mechanical_pairs: Vec::new(),
            mechanical_names: Default::default(),
            mechanical_kinds: Default::default(),
            solder_mask: [None, None],
            finished_thickness: None,
        }
    }

    /// Solder-mask coating of side `s`, if the source file stores one.
    pub fn solder_mask_coat(&self, s: Side) -> Option<&MaskCoat> {
        self.solder_mask[match s {
            Side::Top => 0,
            Side::Bottom => 1,
        }]
        .as_ref()
    }

    /// The courtyard-type mechanical layer of board side `s` (layer type `CourtyardTop` / `CourtyardBottom`), the
    /// lowest number when several carry the type.
    pub fn courtyard_layer(&self, s: Side) -> Option<u16> {
        let want = match s {
            Side::Top => "courtyardtop",
            Side::Bottom => "courtyardbottom",
        };
        self.mechanical_kinds
            .iter()
            .find(|(_, k)| k.trim().eq_ignore_ascii_case(want))
            .map(|(n, _)| *n)
    }

    pub fn copper_count(&self) -> u8 {
        self.entries
            .iter()
            .filter(|e| matches!(e, StackEntry::Copper { .. }))
            .count() as u8
    }

    pub fn copper(&self, index: u8) -> Option<&StackEntry> {
        self.entries
            .iter()
            .find(|e| matches!(e, StackEntry::Copper { index: i, .. } if *i == index))
    }

    pub fn copper_kind(&self, index: u8) -> Option<CopperKind> {
        match self.copper(index) {
            Some(StackEntry::Copper { kind, .. }) => Some(*kind),
            _ => None,
        }
    }

    /// Display name of a layer (stack names for copper, mechanical names, defaults otherwise).
    pub fn layer_name(&self, l: Layer) -> String {
        match l {
            Layer::Copper(i) => match self.copper(i) {
                Some(StackEntry::Copper { name, .. }) => name.clone(),
                _ => l.default_name(self.copper_count()),
            },
            Layer::Mechanical(n) => self
                .mechanical
                .iter()
                .find(|(k, _)| *k == n)
                .map(|(_, s)| s.clone())
                .or_else(|| self.mechanical_names.get(&n).cloned())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| l.default_name(0)),
            _ => l.default_name(self.copper_count()),
        }
    }

    /// The thickness a manufacturer is told: the finished thickness of the source file, else the sum of the layers.
    /// Geometry (3D, depth of holes) uses [`Stackup::thickness`].
    pub fn board_thickness(&self) -> Coord {
        self.finished_thickness.unwrap_or_else(|| self.thickness())
    }

    /// Total thickness of all entries.
    pub fn thickness(&self) -> Coord {
        self.entries
            .iter()
            .map(|e| match e {
                StackEntry::Copper { thickness, .. } | StackEntry::Dielectric { thickness, .. } => {
                    *thickness
                }
            })
            .sum()
    }

    /// Copper layers in stack order.
    pub fn copper_layers(&self) -> impl Iterator<Item = Layer> + '_ {
        (0..self.copper_count()).map(Layer::Copper)
    }
}
