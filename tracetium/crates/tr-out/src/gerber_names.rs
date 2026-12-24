//! File names of the Gerber set: today's descriptive ones (`copper_l1.gbr`, the default) or `<base>.GTL`, `<base>.GBL`,
//! `<base>.G1` … – the usual extensions, by which readers without X2 support tell the layers (Q-435).
//!
//! What is known of such a reader was measured on a CAM editor with 102 file names: it lower-cases the name, turns
//! spaces into underscores and tries the layer types in a fixed order; the first type with one of its parts ANYWHERE in
//! the name wins, the extension has no priority. So a base name that holds such a part spoils the layers of the whole
//! set: [`misleading_parts`] finds them. Internal planes are written positive and get `.G<n>` like every inner layer
//! (`.GP<n>` is taken for a negative plane).

use tr_model::{Board, Side};

use crate::image::OutLayer;

/// How the Gerber files are called.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum GerberNames {
    /// `copper_l1.gbr`, `mask_top.gbr`, … (see [`crate::gerber_layers`]).
    #[default]
    Layers,
    /// `<base>.GTL`, `<base>.GTS`, …; make it with [`GerberNames::with_extensions`].
    Extensions { base: String },
}

impl GerberNames {
    /// The usual extensions behind `base`, the name of the board. Path separators in it become underscores; an empty
    /// one is replaced by `board`.
    pub fn with_extensions(base: &str) -> GerberNames {
        let base = base.trim().replace(['/', '\\'], "_");
        let base = if base.is_empty() {
            "board".into()
        } else {
            base
        };
        GerberNames::Extensions { base }
    }

    /// File name of `layer` on a board with `copper` layers.
    pub fn file_name(&self, layer: OutLayer, copper: u8) -> String {
        match self {
            GerberNames::Layers => described(layer),
            GerberNames::Extensions { base } => format!("{base}.{}", extension(layer, copper)),
        }
    }

    /// The mechanical layer whose file is called `name`.
    pub(crate) fn mechanical_layer(&self, name: &str) -> Option<u16> {
        let number = match self {
            GerberNames::Layers => name.strip_prefix("mech_")?.strip_suffix(".gbr")?,
            GerberNames::Extensions { base } => {
                name.strip_prefix(base.as_str())?.strip_prefix(".GM")?
            }
        };
        number.parse().ok()
    }

    /// Is `name` a Gerber or drill file of a set written with these names?
    pub(crate) fn is_fabrication_file(&self, board: &Board, name: &str) -> bool {
        name.ends_with(".gbr")
            || name.ends_with(".drl")
            || self.mechanical_layer(name).is_some()
            || crate::gerber_layers_named(board, self)
                .iter()
                .any(|(_, n)| n == name)
    }
}

fn side(s: Side) -> &'static str {
    match s {
        Side::Top => "top",
        Side::Bottom => "bot",
    }
}

fn described(layer: OutLayer) -> String {
    match layer {
        OutLayer::Copper(i) => format!("copper_l{}.gbr", u16::from(i) + 1),
        OutLayer::Mask(s) => format!("mask_{}.gbr", side(s)),
        OutLayer::Paste(s) => format!("paste_{}.gbr", side(s)),
        OutLayer::Silk(s) => format!("silk_{}.gbr", side(s)),
        OutLayer::Profile => "profile.gbr".into(),
        OutLayer::DrillMap => "drillmap.gbr".into(),
        OutLayer::DrillGuide => "drillguide.gbr".into(),
        OutLayer::Mechanical(n) => format!("mech_{n}.gbr"),
    }
}

/// The usual extension of `layer`, upper case, on a board with `copper` layers.
fn extension(layer: OutLayer, copper: u8) -> String {
    let of = |s: Side, kind: char| match s {
        Side::Top => format!("GT{kind}"),
        Side::Bottom => format!("GB{kind}"),
    };
    match layer {
        OutLayer::Copper(0) => "GTL".into(),
        OutLayer::Copper(i) if i + 1 == copper => "GBL".into(),
        OutLayer::Copper(i) => format!("G{i}"),
        OutLayer::Mask(s) => of(s, 'S'),
        OutLayer::Paste(s) => of(s, 'P'),
        OutLayer::Silk(s) => of(s, 'O'),
        OutLayer::Profile => "GKO".into(),
        OutLayer::DrillMap => "GD1".into(),
        OutLayer::DrillGuide => "GG1".into(),
        OutLayer::Mechanical(n) => format!("GM{n}"),
    }
}

/// Parts of a file name that decide the layer type before the extension of at least one file of the set is reached
/// (`.g` = an extension inside the base name). `out`, a part of the board outline, is no danger: only mechanical
/// layers come after it.
const PARTS: [&str; 13] = [
    "top.", "bottom", "comp", "art", "signal", "internal", "gnd", "ground", "silk", "mask", "sm",
    "paste", ".g",
];

/// Parts of the base name `base` by which a reader that goes by names takes files for another layer: `desktop` →
/// `top.`, `compact` → `comp`. Empty = the extensions decide.
pub fn misleading_parts(base: &str) -> Vec<&'static str> {
    // the dot of the extension follows the base name
    let name = format!("{}.", base.to_lowercase());
    PARTS.into_iter().filter(|p| name.contains(p)).collect()
}

/// The extensions of inner layers of a board with `copper` layers that such a reader does not take for copper: it
/// knows `.G1` to `.G6` and those that begin like them (`.G10`).
pub fn unknown_inner_extensions(copper: u8) -> Vec<String> {
    (1..copper.saturating_sub(1))
        .filter(|i| (7..=9).contains(i))
        .map(|i| format!(".{}", extension(OutLayer::Copper(i), copper)))
        .collect()
}
