//! What became of every object of a board in the 2D view (QUEUE Q-227, the board half of the sheet inventory in
//! [`crate::sheet`]): one [`Verdict`] per stored object, counted per object kind and layer.
//!
//! The verdicts come from the scene builder itself ([`crate::board::build_scene`] – the code the canvas draws
//! with), which is asked which objects it made a shape for. The whole board is judged with every layer shown: a
//! layer the user switched off is the user's choice, not a hole of the painter.
use crate::board::{scene_of, shown_text, SceneTrace};
use crate::sheet::Verdict;
use tr_model::layer::{Layer, LayerSet};
use tr_model::{Board, RegionKind};

/// The object kinds of a board the inventory lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BoardKind {
    Track,
    Arc,
    Via,
    Pad,
    Fill,
    Region,
    PolygonCutout,
    BoardCutout,
    Cavity,
    NamedRegion,
    Polygon,
    Text,
    Dimension,
    Keepout,
    Body,
    Component,
}

impl BoardKind {
    pub const ALL: [BoardKind; 16] = [
        BoardKind::Track,
        BoardKind::Arc,
        BoardKind::Via,
        BoardKind::Pad,
        BoardKind::Fill,
        BoardKind::Region,
        BoardKind::PolygonCutout,
        BoardKind::BoardCutout,
        BoardKind::Cavity,
        BoardKind::NamedRegion,
        BoardKind::Polygon,
        BoardKind::Text,
        BoardKind::Dimension,
        BoardKind::Keepout,
        BoardKind::Body,
        BoardKind::Component,
    ];
    /// The kind with the report name `name`.
    pub fn from_name(name: &str) -> Option<BoardKind> {
        BoardKind::ALL.iter().copied().find(|k| k.name() == name)
    }
    /// Name in reports.
    pub fn name(self) -> &'static str {
        match self {
            BoardKind::Track => "track",
            BoardKind::Arc => "arc",
            BoardKind::Via => "via",
            BoardKind::Pad => "pad",
            BoardKind::Fill => "fill",
            BoardKind::Region => "region",
            BoardKind::PolygonCutout => "polygon cutout",
            BoardKind::BoardCutout => "board cutout",
            BoardKind::Cavity => "cavity",
            BoardKind::NamedRegion => "named region",
            BoardKind::Polygon => "polygon pour",
            BoardKind::Text => "text",
            BoardKind::Dimension => "dimension",
            BoardKind::Keepout => "keepout",
            BoardKind::Body => "3D body",
            BoardKind::Component => "component",
        }
    }
    /// Why a kind has no graphics of its own (`None` = it has).
    pub fn container_reason(self) -> Option<&'static str> {
        match self {
            BoardKind::Component => Some("its picture is its pads, tracks, arcs, texts and bodies"),
            BoardKind::Track
            | BoardKind::Arc
            | BoardKind::Via
            | BoardKind::Pad
            | BoardKind::Fill
            | BoardKind::Region
            | BoardKind::PolygonCutout
            | BoardKind::BoardCutout
            | BoardKind::Cavity
            | BoardKind::NamedRegion
            | BoardKind::Polygon
            | BoardKind::Text
            | BoardKind::Dimension
            | BoardKind::Keepout
            | BoardKind::Body => None,
        }
    }
}

/// Counts of one object kind on one layer (`layer` = `None`: the kind is not bound to one layer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardInventoryRow {
    pub kind: BoardKind,
    pub layer: Option<Layer>,
    pub drawn: usize,
    pub placeholder: usize,
    pub container: usize,
    pub hidden: usize,
    pub silent: usize,
}

/// One judged object: a stored object by its raw id, or a dimension by its index (dimensions have no object id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BoardItem {
    Object(u64),
    Dimension(usize),
}

/// What became of every object of a board when the whole board is drawn (QUEUE Q-227).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoardInventory {
    /// One row per kind and layer present, ordered by kind, then layer.
    pub rows: Vec<BoardInventoryRow>,
    /// Every object with its kind and verdict.
    pub verdicts: Vec<(BoardItem, BoardKind, Verdict)>,
    /// The objects shown as a placeholder with what the placeholder says ([`crate::board::BoardPlaceholder::what`]),
    /// in scene order.
    pub placeholder_items: Vec<(BoardItem, &'static str)>,
}

impl BoardInventory {
    pub fn objects(&self) -> usize {
        self.verdicts.len()
    }
    pub fn silent(&self) -> usize {
        self.rows.iter().map(|r| r.silent).sum()
    }
    pub fn placeholders(&self) -> usize {
        self.rows.iter().map(|r| r.placeholder).sum()
    }
    /// What the placeholders say, each with its count, in the order of first appearance.
    pub fn placeholder_kinds(&self) -> Vec<(&'static str, usize)> {
        let mut v: Vec<(&'static str, usize)> = Vec::new();
        for (_, what) in &self.placeholder_items {
            match v.iter_mut().find(|x| x.0 == *what) {
                Some(x) => x.1 += 1,
                None => v.push((what, 1)),
            }
        }
        v
    }
    /// The first object shown as a placeholder.
    pub fn first_placeholder(&self) -> Option<BoardItem> {
        self.placeholder_items.first().map(|x| x.0)
    }
    /// The objects with the verdict [`Verdict::Silent`].
    pub fn silent_items(&self) -> Vec<BoardItem> {
        self.verdicts
            .iter()
            .filter(|x| x.2 == Verdict::Silent)
            .map(|x| x.0)
            .collect()
    }
    pub fn verdict(&self, item: BoardItem) -> Option<Verdict> {
        self.verdicts.iter().find(|x| x.0 == item).map(|x| x.2)
    }
    /// The counts of a kind over all its layers.
    pub fn of_kind(&self, kind: BoardKind) -> BoardInventoryRow {
        let mut t = BoardInventoryRow {
            kind,
            layer: None,
            drawn: 0,
            placeholder: 0,
            container: 0,
            hidden: 0,
            silent: 0,
        };
        for r in self.rows.iter().filter(|r| r.kind == kind) {
            t.drawn += r.drawn;
            t.placeholder += r.placeholder;
            t.container += r.container;
            t.hidden += r.hidden;
            t.silent += r.silent;
        }
        t
    }
    /// The kinds with at least one silent object, with their silent counts.
    pub fn silent_kinds(&self) -> Vec<(BoardKind, usize)> {
        BoardKind::ALL
            .iter()
            .map(|k| (*k, self.of_kind(*k).silent))
            .filter(|x| x.1 > 0)
            .collect()
    }
}

/// Sort key of a layer inside a kind (top copper first, then the other layers in a fixed order).
fn layer_rank(l: Option<Layer>) -> (u8, u16) {
    use tr_model::layer::Side;
    match l {
        None => (0, 0),
        Some(Layer::Copper(i)) => (1, i as u16),
        Some(Layer::Overlay(s)) => (2, (s == Side::Bottom) as u16),
        Some(Layer::Paste(s)) => (3, (s == Side::Bottom) as u16),
        Some(Layer::SolderMask(s)) => (4, (s == Side::Bottom) as u16),
        Some(Layer::Mechanical(n)) => (5, n),
        Some(Layer::DrillGuide) => (6, 0),
        Some(Layer::KeepOut) => (7, 0),
        Some(Layer::DrillDrawing) => (8, 0),
        Some(Layer::MultiLayer) => (9, 0),
    }
}

/// A filled shape whose stored outline spans no area (all its points on one horizontal or vertical line, or one
/// point): the file gives it nothing to show, like a text without a string.
fn no_area(r: tr_model::units::Rect) -> bool {
    r.max.x <= r.min.x || r.max.y <= r.min.y
}

/// The inventory of `board`: the scene of the whole board is built by the canvas code and every stored object gets
/// one [`Verdict`]. `Hidden` is given only where the file itself says that nothing shows: a text with the hidden
/// flag or without a string, a shelved pour, a fill or region whose outline spans no area. An object without a
/// shape that the scene shows as a placeholder (a keepout object, a pour without copper) is `Placeholder`; any other
/// object the 2D view made no shape for is `Silent`.
pub fn inventory(board: &Board) -> BoardInventory {
    inventory_with(board, None)
}

/// [`inventory`] with the gate's own test hook: the objects of the kind `undrawn` that are drawn are judged as not
/// drawn (verdict only – no picture changes), so a script can prove that a silent board object is reported.
pub fn inventory_with(board: &Board, undrawn: Option<BoardKind>) -> BoardInventory {
    let mut trace = SceneTrace::default();
    let scene = scene_of(board, None, &[], &Default::default(), Some(&mut trace));
    use BoardItem::Object as O;
    // (item, kind, layer, the file hides it, a shape was made)
    let mut items: Vec<(BoardItem, BoardKind, Option<Layer>, bool, bool)> = Vec::new();
    let drew = |id: u64| trace.ids.contains(&id);
    for x in board.components().iter() {
        items.push((O(x.id.0), BoardKind::Component, None, false, false));
    }
    for x in board.tracks().iter() {
        let l = Some(x.layer);
        items.push((O(x.id.0), BoardKind::Track, l, false, drew(x.id.0)));
    }
    for x in board.arcs().iter() {
        let l = Some(x.layer);
        items.push((O(x.id.0), BoardKind::Arc, l, false, drew(x.id.0)));
    }
    for x in board.vias().iter() {
        let l = Some(Layer::MultiLayer);
        items.push((O(x.id.0), BoardKind::Via, l, false, drew(x.id.0)));
    }
    for x in board.pads().iter() {
        let l = match &x.stack {
            tr_model::PadStack::Smd { layer, .. } => *layer,
            _ => Layer::MultiLayer,
        };
        items.push((O(x.id.0), BoardKind::Pad, Some(l), false, drew(x.id.0)));
    }
    for x in board.fills().iter() {
        let l = Some(x.layer);
        let flat = no_area(x.contour().bbox());
        items.push((O(x.id.0), BoardKind::Fill, l, flat, drew(x.id.0)));
    }
    for x in board.regions().iter() {
        let kind = match x.kind {
            RegionKind::Copper => BoardKind::Region,
            RegionKind::PolygonCutout => BoardKind::PolygonCutout,
            RegionKind::BoardCutout => BoardKind::BoardCutout,
            RegionKind::Cavity => BoardKind::Cavity,
            RegionKind::Named => BoardKind::NamedRegion,
        };
        let flat = no_area(x.shape.bbox());
        items.push((O(x.id.0), kind, Some(x.layer), flat, drew(x.id.0)));
    }
    for (id, _) in board.shape().cutouts.iter() {
        items.push((O(id.0), BoardKind::BoardCutout, None, false, drew(id.0)));
    }
    for x in board.polygons().iter() {
        let l = Some(x.layer);
        items.push((O(x.id.0), BoardKind::Polygon, l, x.shelved, drew(x.id.0)));
    }
    for x in board.texts().iter() {
        // the scene lists the texts without the hidden flag and the painter skips an empty string: a text with a
        // string is drawn, one without is hidden by the file
        let empty = shown_text(board, x).is_empty();
        let l = Some(x.layer);
        items.push((O(x.id.0), BoardKind::Text, l, x.hidden || empty, true));
    }
    for (i, x) in board.dimensions().iter().enumerate() {
        let shown = trace.dims.contains(&i) || x.texts().any(|t| !t.text.is_empty());
        let l = Some(x.layer);
        items.push((
            BoardItem::Dimension(i),
            BoardKind::Dimension,
            l,
            false,
            shown,
        ));
    }
    for x in board.keepouts().iter() {
        let l = match &x.layers {
            LayerSet::One(l) => Some(*l),
            _ => None,
        };
        items.push((O(x.id.0), BoardKind::Keepout, l, false, drew(x.id.0)));
    }
    for x in board.bodies().iter() {
        let l = Some(x.layer);
        items.push((O(x.id.0), BoardKind::Body, l, false, drew(x.id.0)));
    }
    let mut inv = BoardInventory::default();
    let mut rows: std::collections::BTreeMap<(BoardKind, (u8, u16)), BoardInventoryRow> =
        Default::default();
    for (item, kind, layer, hidden, drawn) in items {
        let placeholder = match item {
            BoardItem::Object(id) => trace.placeholders.contains(&id),
            BoardItem::Dimension(_) => false,
        };
        let v = if kind.container_reason().is_some() {
            Verdict::Container
        } else if hidden {
            Verdict::Hidden
        } else if drawn && undrawn != Some(kind) {
            Verdict::Drawn
        } else if placeholder {
            Verdict::Placeholder
        } else {
            Verdict::Silent
        };
        let row = rows
            .entry((kind, layer_rank(layer)))
            .or_insert(BoardInventoryRow {
                kind,
                layer,
                drawn: 0,
                placeholder: 0,
                container: 0,
                hidden: 0,
                silent: 0,
            });
        match v {
            Verdict::Drawn => row.drawn += 1,
            Verdict::Placeholder => row.placeholder += 1,
            Verdict::Container => row.container += 1,
            Verdict::Hidden => row.hidden += 1,
            Verdict::Silent => row.silent += 1,
        }
        inv.verdicts.push((item, kind, v));
    }
    inv.rows = rows.into_values().collect();
    inv.placeholder_items = scene
        .placeholders
        .iter()
        .filter(|p| inv.verdict(BoardItem::Object(p.id)) == Some(Verdict::Placeholder))
        .map(|p| (BoardItem::Object(p.id), p.what))
        .collect();
    inv
}
