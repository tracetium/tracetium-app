//! View Configuration of the board canvas (QUEUE Q-146, P-pcb-0040): layer colours, system colours and the
//! visibility / transparency of each object kind. The UI keeps the configurations (built-in and the user's own,
//! stored in the per-user config folder) and hands the active one to the renderer with [`set_current`] every frame;
//! the board painter, the layer colours and the board picking read it with [`current`]. Outputs (Smart PDF, Gerber,
//! …) never take it: inside [`crate::palette::with_document_colours`] the style is ignored.
//!
//! The style lives in a thread-local: every app (and every UI test) draws and picks on its own thread.

use egui::Color32;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use tr_model::layer::{Layer, Side};

/// Object kinds of the Object Visibility list.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ObjClass {
    Tracks,
    Arcs,
    Pads,
    Vias,
    Fills,
    Regions,
    Polygons,
    /// Polygon cutouts and cavities (outline only).
    Cutouts,
    Dimensions,
    Texts,
    /// 3D bodies in the 2D view (Q-437).
    Bodies,
}

impl ObjClass {
    pub const ALL: [ObjClass; 11] = [
        ObjClass::Tracks,
        ObjClass::Arcs,
        ObjClass::Pads,
        ObjClass::Vias,
        ObjClass::Fills,
        ObjClass::Regions,
        ObjClass::Polygons,
        ObjClass::Cutouts,
        ObjClass::Dimensions,
        ObjClass::Texts,
        ObjClass::Bodies,
    ];
    /// Name in the Object Visibility list.
    pub fn name(self) -> &'static str {
        match self {
            ObjClass::Tracks => "Tracks",
            ObjClass::Arcs => "Arcs",
            ObjClass::Pads => "Pads",
            ObjClass::Vias => "Vias",
            ObjClass::Fills => "Fills",
            ObjClass::Regions => "Regions",
            ObjClass::Polygons => "Polygons",
            ObjClass::Cutouts => "Cutouts",
            ObjClass::Dimensions => "Dimensions",
            ObjClass::Texts => "Texts",
            ObjClass::Bodies => "3D Bodies",
        }
    }
}

/// System colours (items that belong to no layer).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum SysColor {
    Background,
    BoardOutline,
    /// Pad and via holes.
    Holes,
    Selection,
    /// Markers of the design rule check.
    Violations,
}

impl SysColor {
    pub const ALL: [SysColor; 5] = [
        SysColor::Background,
        SysColor::BoardOutline,
        SysColor::Holes,
        SysColor::Selection,
        SysColor::Violations,
    ];
    /// Name in the System Colours list.
    pub fn name(self) -> &'static str {
        match self {
            SysColor::Background => "Board Area Background",
            SysColor::BoardOutline => "Board Line",
            SysColor::Holes => "Pad and Via Holes",
            SysColor::Selection => "Selections",
            SysColor::Violations => "DRC Error Markers",
        }
    }
}

/// Visibility and transparency of one object kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ObjLook {
    pub hidden: bool,
    /// Outline only, no hatch. Only 3D bodies have a measured draft look; every other kind ignores it.
    pub draft: bool,
    /// 0 = solid … 100 = invisible (percent).
    pub transparency: u8,
}

/// One view configuration: what differs from the built-in look. Empty = the default look.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ViewStyle {
    /// Layer colour overrides by [`layer_key`] (RGB).
    pub layer_colors: BTreeMap<String, [u8; 3]>,
    /// System colour overrides (RGB).
    pub system_colors: BTreeMap<SysColor, [u8; 3]>,
    /// Object kinds that are hidden or see-through (a kind absent = shown, solid).
    pub objects: BTreeMap<ObjClass, ObjLook>,
}

impl ViewStyle {
    /// Look of an object kind.
    pub fn look(&self, k: ObjClass) -> ObjLook {
        self.objects.get(&k).copied().unwrap_or_default()
    }
    /// Set the look of an object kind (the default look is not stored).
    pub fn set_look(&mut self, k: ObjClass, l: ObjLook) {
        let l = ObjLook {
            transparency: l.transparency.min(100),
            ..l
        };
        if l == ObjLook::default() {
            self.objects.remove(&k);
        } else {
            self.objects.insert(k, l);
        }
    }
    /// The object kind is drawn and can be picked: not hidden and not fully transparent.
    pub fn shown(&self, k: ObjClass) -> bool {
        let l = self.look(k);
        !l.hidden && l.transparency < 100
    }
    /// Share of its colour an object kind is drawn with (1 = solid).
    pub fn opacity(&self, k: ObjClass) -> f32 {
        1.0 - self.look(k).transparency.min(100) as f32 / 100.0
    }
    /// Layer colour override of `l` on a board with `copper_count` copper layers.
    pub fn layer_color(&self, l: Layer, copper_count: u8) -> Option<Color32> {
        self.layer_colors
            .get(&layer_key(l, copper_count))
            .map(|[r, g, b]| Color32::from_rgb(*r, *g, *b))
    }
    /// System colour override.
    pub fn system(&self, s: SysColor) -> Option<Color32> {
        self.system_colors
            .get(&s)
            .map(|[r, g, b]| Color32::from_rgb(*r, *g, *b))
    }
    /// The built-in "Transparent 2D" configuration: the default look with polygon pours 70 % see-through.
    pub fn transparent_2d() -> ViewStyle {
        let mut s = ViewStyle::default();
        s.set_look(
            ObjClass::Polygons,
            ObjLook {
                hidden: false,
                draft: false,
                transparency: 70,
            },
        );
        s
    }
}

/// Name a layer colour is stored under: the layer's role on the board (Top Layer, Bottom Layer, Mid-Layer 1 …), so a
/// colour set for the bottom layer of a 2-layer board also colours the bottom layer of a 4-layer board.
pub fn layer_key(l: Layer, copper_count: u8) -> String {
    let side = |s: Side| match s {
        Side::Top => "Top",
        Side::Bottom => "Bottom",
    };
    match l {
        Layer::Copper(0) => "Top Layer".into(),
        Layer::Copper(i) if i + 1 == copper_count => "Bottom Layer".into(),
        Layer::Copper(i) => format!("Mid-Layer {i}"),
        Layer::Overlay(s) => format!("{} Overlay", side(s)),
        Layer::Paste(s) => format!("{} Paste", side(s)),
        Layer::SolderMask(s) => format!("{} Solder", side(s)),
        Layer::Mechanical(n) => format!("Mechanical {n}"),
        Layer::KeepOut => "Keep-Out Layer".into(),
        Layer::MultiLayer => "Multi-Layer".into(),
        Layer::DrillGuide => "Drill Guide".into(),
        Layer::DrillDrawing => "Drill Drawing".into(),
    }
}

/// Group of the View Configuration layer list (QUEUE Q-234, owner click-through 2026-11-21 §17). Documented (local
/// reference notes, PCB layer model and mechanical layers): electrical layers; component layers whose objects flip to
/// the partner layer (overlay, solder, paste and the user's Component Layer Pairs, listed above the single mechanical
/// layers); single mechanical layers; the other layers (keep-out, multi-layer, drill drawing / guide).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LayerGroup {
    Signal,
    ComponentPairs,
    Mechanical,
    Other,
}

impl LayerGroup {
    /// Heading of the group in the panel.
    pub fn name(self) -> &'static str {
        match self {
            LayerGroup::Signal => "Signal Layers",
            LayerGroup::ComponentPairs => "Component Layer Pairs",
            LayerGroup::Mechanical => "Mechanical Layers",
            LayerGroup::Other => "Other Layers",
        }
    }
}

/// One row of the layer list: one layer, or the two layers of a pair (top first) sharing the row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerRow {
    pub group: LayerGroup,
    pub layers: Vec<Layer>,
}

/// The rows of the View Configuration layer list for the layers `present` (in their tab order) of a board whose
/// mechanical layer pairs are `mech_pairs` (1-based numbers, `Stackup::mechanical_pairs`): rows ordered by group,
/// within a group in the order of `present`; the top and bottom layer of overlay / solder / paste and both layers of a
/// mechanical pair share one row when both are present. A pair layer whose partner is absent keeps a row of its own in
/// its group (overlay / solder / paste under Component Layer Pairs, a mechanical layer under Mechanical Layers).
pub fn layer_rows(present: &[Layer], mech_pairs: &[(u16, u16)]) -> Vec<LayerRow> {
    let partner = |l: Layer| -> Option<Layer> {
        let flip = |s: Side| match s {
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
        };
        match l {
            Layer::Overlay(s) => Some(Layer::Overlay(flip(s))),
            Layer::Paste(s) => Some(Layer::Paste(flip(s))),
            Layer::SolderMask(s) => Some(Layer::SolderMask(flip(s))),
            Layer::Mechanical(n) => mech_pairs.iter().find_map(|&(a, b)| {
                if a == n && b != n {
                    Some(Layer::Mechanical(b))
                } else if b == n && a != n {
                    Some(Layer::Mechanical(a))
                } else {
                    None
                }
            }),
            _ => None,
        }
    };
    // the first layer of a pair: the top side, or the first number of the pair in `mech_pairs`
    let first = |l: Layer, p: Layer| match (l, p) {
        (Layer::Mechanical(n), Layer::Mechanical(_)) => mech_pairs.iter().any(|&(a, _)| a == n),
        _ => matches!(
            l,
            Layer::Overlay(Side::Top) | Layer::Paste(Side::Top) | Layer::SolderMask(Side::Top)
        ),
    };
    let mut rows: Vec<LayerRow> = Vec::new();
    let mut done: Vec<Layer> = Vec::new();
    for &l in present {
        if done.contains(&l) {
            continue;
        }
        done.push(l);
        let pair = partner(l).filter(|p| present.contains(p));
        let group = match l {
            Layer::Copper(_) => LayerGroup::Signal,
            Layer::Overlay(_) | Layer::Paste(_) | Layer::SolderMask(_) => {
                LayerGroup::ComponentPairs
            }
            Layer::Mechanical(_) if pair.is_some() => LayerGroup::ComponentPairs,
            Layer::Mechanical(_) => LayerGroup::Mechanical,
            Layer::KeepOut | Layer::MultiLayer | Layer::DrillGuide | Layer::DrillDrawing => {
                LayerGroup::Other
            }
        };
        let layers = match pair {
            Some(p) => {
                done.push(p);
                if first(l, p) {
                    vec![l, p]
                } else {
                    vec![p, l]
                }
            }
            None => vec![l],
        };
        rows.push(LayerRow { group, layers });
    }
    // stable: keeps the order of `present` inside a group
    rows.sort_by_key(|r| r.group);
    rows
}

thread_local! {
    static CURRENT: RefCell<Rc<ViewStyle>> = RefCell::new(Rc::new(ViewStyle::default()));
}

/// Make `s` the style this thread draws and picks boards with.
pub fn set_current(s: &ViewStyle) {
    CURRENT.with(|c| {
        if **c.borrow() != *s {
            *c.borrow_mut() = Rc::new(s.clone());
        }
    });
}

/// The style this thread draws boards with – the default look inside an output
/// ([`crate::palette::with_document_colours`]).
pub fn current() -> Rc<ViewStyle> {
    if crate::palette::in_output() {
        return Rc::new(ViewStyle::default());
    }
    CURRENT.with(|c| c.borrow().clone())
}

/// The object kind is drawn and can be picked with the current style.
pub fn shown(k: ObjClass) -> bool {
    current().shown(k)
}

/// System colour of the current style, else `default`.
pub fn system_or(s: SysColor, default: Color32) -> Color32 {
    current().system(s).unwrap_or(default)
}
