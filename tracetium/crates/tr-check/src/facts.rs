//! Facts about every board object for the rule-scope query language ([`tr_model::query`]).
//!
//! One row per pad, via, track, arc, fill, region, polygon pour, text and component, in ascending object id.
//! [`BoardFacts::with_facts`] hands the row out as [`tr_model::query::Facts`]; a fact this version cannot give stays
//! `None` there, so a query that needs it evaluates to "not evaluated" – never to a silent false.

use std::collections::HashMap;
use tr_model::query::Facts;
use tr_model::{
    Board, ComponentId, Coord, Layer, NetId, ObjKind, ObjectId, PadStack, RegionKind, Side,
};

/// One board object as the query language sees it.
#[derive(Debug, Clone)]
pub struct ObjRow {
    pub id: ObjectId,
    pub obj_kind: ObjKind,
    /// Query kind word: "Pad" (through-hole), "SMDPad", "Via", "Track", "Arc", "Fill", "Region", "Cutout",
    /// "BoardCutout", "Polygon", "Text", "Component".
    pub kind: &'static str,
    pub net: Option<NetId>,
    pub component: Option<ComponentId>,
    pub layer: Option<Layer>,
    /// Copper span of a multi-layer object (inclusive stack indices).
    pub span: Option<(u8, u8)>,
    /// `Designator-Pad` of a component pad, the bare pad name of a free pad.
    pub pad_name: Option<String>,
    /// Name of the polygon pour (polygon rows only).
    pub polygon: Option<String>,
    /// The primitive is part of a pour's fill (`polygon_fill` flag) – its owner is not known.
    pub in_fill: bool,
    pub keepout: bool,
    pub locked: bool,
    pub width: Option<Coord>,
    pub hole: Option<Coord>,
    pub via_size: Option<Coord>,
}

/// All rows of a board + the name tables the facts borrow from.
pub struct BoardFacts<'b> {
    board: &'b Board,
    rows: Vec<ObjRow>,
    index: HashMap<u64, u32>,
    net_classes: HashMap<NetId, Vec<&'b str>>,
    net_pins: HashMap<NetId, u32>,
    comp_pins: HashMap<ComponentId, u32>,
    /// Layer names of the copper stack, by index.
    copper_names: Vec<String>,
    layer_names: HashMap<Layer, String>,
    /// Classes by designator / by pair name, and the classes without a list of members.
    component_classes: HashMap<&'b str, Vec<&'b str>>,
    diff_pair_classes: HashMap<&'b str, Vec<&'b str>>,
    unlisted_component_classes: Vec<&'b str>,
    unlisted_diff_pair_classes: Vec<&'b str>,
}

fn blank_row(id: ObjectId, obj_kind: ObjKind, kind: &'static str) -> ObjRow {
    ObjRow {
        id,
        obj_kind,
        kind,
        net: None,
        component: None,
        layer: None,
        span: None,
        pad_name: None,
        polygon: None,
        in_fill: false,
        keepout: false,
        locked: false,
        width: None,
        hole: None,
        via_size: None,
    }
}

fn pad_row(board: &Board, n: u8, p: &tr_model::Pad) -> ObjRow {
    let smd = p.is_smd();
    let mut r = blank_row(
        p.id.into(),
        ObjKind::Pad,
        if smd { "SMDPad" } else { "Pad" },
    );
    r.net = p.net;
    r.component = p.component;
    match &p.stack {
        PadStack::Smd { layer, .. } => r.layer = Some(*layer),
        PadStack::Through { .. } => {
            r.layer = Some(Layer::MultiLayer);
            r.span = Some((0, n.saturating_sub(1)));
        }
    }
    r.pad_name = Some(match p.component.and_then(|c| board.component(c)) {
        Some(c) => format!("{}-{}", c.designator, p.name),
        None => p.name.clone(),
    });
    r.keepout = p.flags.keepout;
    r.locked = p.flags.locked;
    r.hole = Some(p.hole.as_ref().map_or(0, |h| h.diameter));
    r
}

fn via_row(v: &tr_model::Via) -> ObjRow {
    let mut r = blank_row(v.id.into(), ObjKind::Via, "Via");
    r.net = v.net;
    r.layer = Some(Layer::MultiLayer);
    r.span = Some((v.from.min(v.to), v.from.max(v.to)));
    r.keepout = v.flags.keepout;
    r.locked = v.flags.locked;
    r.hole = Some(v.hole);
    r.via_size = Some(v.diameter);
    // a via of a footprint belongs to its component like the component's pads (Q-096 phase 5)
    r.component = v.component;
    r
}

fn track_row(t: &tr_model::Track) -> ObjRow {
    let mut r = blank_row(t.id.into(), ObjKind::Track, "Track");
    (r.net, r.component, r.layer) = (t.net, t.component, Some(t.layer));
    (r.keepout, r.locked, r.in_fill) = (t.flags.keepout, t.flags.locked, t.flags.polygon_fill);
    r.width = Some(t.width);
    r
}

fn arc_row(a: &tr_model::Arc) -> ObjRow {
    let mut r = blank_row(a.id.into(), ObjKind::Arc, "Arc");
    (r.net, r.component, r.layer) = (a.net, a.component, Some(a.layer));
    (r.keepout, r.locked, r.in_fill) = (a.flags.keepout, a.flags.locked, a.flags.polygon_fill);
    r.width = Some(a.width);
    r
}

fn fill_row(f: &tr_model::Fill) -> ObjRow {
    let mut r = blank_row(f.id.into(), ObjKind::Fill, "Fill");
    (r.net, r.component, r.layer) = (f.net, f.component, Some(f.layer));
    (r.keepout, r.locked, r.in_fill) = (f.flags.keepout, f.flags.locked, f.flags.polygon_fill);
    r
}

fn region_row(g: &tr_model::Region) -> ObjRow {
    let kind = match g.kind {
        RegionKind::Copper => "Region",
        RegionKind::PolygonCutout => "Cutout",
        RegionKind::BoardCutout => "BoardCutout",
        RegionKind::Cavity => "Cavity",
        RegionKind::Named => "NamedRegion",
    };
    let mut r = blank_row(g.id.into(), ObjKind::Region, kind);
    (r.net, r.component, r.layer) = (g.net, g.component, Some(g.layer));
    (r.keepout, r.locked, r.in_fill) = (g.flags.keepout, g.flags.locked, g.flags.polygon_fill);
    r
}

fn polygon_row(p: &tr_model::Polygon) -> ObjRow {
    let mut r = blank_row(p.id.into(), ObjKind::Polygon, "Polygon");
    (r.net, r.layer) = (p.net, Some(p.layer));
    (r.keepout, r.locked) = (p.flags.keepout, p.flags.locked);
    r.polygon = Some(p.name.clone());
    r
}

fn text_row(t: &tr_model::Text) -> ObjRow {
    let mut r = blank_row(t.id.into(), ObjKind::Text, "Text");
    (r.component, r.layer) = (t.component, Some(t.layer));
    (r.keepout, r.locked) = (t.flags.keepout, t.flags.locked);
    r.width = Some(t.stroke_width);
    r
}

fn component_row(n: u8, c: &tr_model::Component) -> ObjRow {
    let mut r = blank_row(c.id.into(), ObjKind::Component, "Component");
    r.component = Some(c.id);
    r.layer = Some(Layer::Copper(match c.side {
        Side::Top => 0,
        Side::Bottom => n.saturating_sub(1),
    }));
    r.locked = c.locked;
    r
}

impl<'b> BoardFacts<'b> {
    pub fn build(board: &'b Board) -> BoardFacts<'b> {
        let n = board.copper_count();
        let mut rows: Vec<ObjRow> = Vec::new();
        let mut net_pins: HashMap<NetId, u32> = HashMap::new();
        let mut comp_pins: HashMap<ComponentId, u32> = HashMap::new();
        for p in board.pads().iter() {
            if let Some(net) = p.net {
                *net_pins.entry(net).or_default() += 1;
            }
            if let Some(c) = p.component {
                *comp_pins.entry(c).or_default() += 1;
            }
            rows.push(pad_row(board, n, p));
        }
        rows.extend(board.vias().iter().map(via_row));
        rows.extend(board.tracks().iter().map(track_row));
        rows.extend(board.arcs().iter().map(arc_row));
        rows.extend(board.fills().iter().map(fill_row));
        rows.extend(board.regions().iter().map(region_row));
        rows.extend(board.polygons().iter().map(polygon_row));
        rows.extend(board.texts().iter().map(text_row));
        rows.extend(board.components().iter().map(|c| component_row(n, c)));
        Self::finish(board, rows, net_pins, comp_pins)
    }

    /// The rows of the objects `ids` only (objects that are no row – nets, rules, ids the board does not have – are
    /// left out), with the same facts [`BoardFacts::build`] gives them: the online check asks about the handful of
    /// objects an edit touched without reading the whole board again. The pin counts are counted for the nets and
    /// components of these rows.
    pub fn build_for(board: &'b Board, ids: &[ObjectId]) -> BoardFacts<'b> {
        use tr_model::{ArcId, FillId, PadId, PolygonId, RegionId, TextId, TrackId, ViaId};
        let n = board.copper_count();
        let mut seen = std::collections::HashSet::new();
        let mut rows: Vec<ObjRow> = Vec::new();
        for id in ids.iter().filter(|id| seen.insert(id.0)) {
            let raw = id.0;
            let row = match board.kind_of(*id) {
                Some(ObjKind::Pad) => board.pad(PadId(raw)).map(|p| pad_row(board, n, p)),
                Some(ObjKind::Via) => board.via(ViaId(raw)).map(via_row),
                Some(ObjKind::Track) => board.track(TrackId(raw)).map(track_row),
                Some(ObjKind::Arc) => board.arc(ArcId(raw)).map(arc_row),
                Some(ObjKind::Fill) => board.fill(FillId(raw)).map(fill_row),
                Some(ObjKind::Region) => board.region(RegionId(raw)).map(region_row),
                Some(ObjKind::Polygon) => board.polygon(PolygonId(raw)).map(polygon_row),
                Some(ObjKind::Text) => board.texts().get(TextId(raw)).map(text_row),
                Some(ObjKind::Component) => board
                    .component(ComponentId(raw))
                    .map(|c| component_row(n, c)),
                _ => None,
            };
            rows.extend(row);
        }
        let mut net_pins: HashMap<NetId, u32> = rows
            .iter()
            .filter_map(|r| r.net)
            .map(|net| (net, 0))
            .collect();
        let mut comp_pins: HashMap<ComponentId, u32> = rows
            .iter()
            .filter_map(|r| r.component)
            .map(|c| (c, 0))
            .collect();
        if !net_pins.is_empty() || !comp_pins.is_empty() {
            for p in board.pads().iter() {
                if let Some(k) = p.net.and_then(|net| net_pins.get_mut(&net)) {
                    *k += 1;
                }
                if let Some(k) = p.component.and_then(|c| comp_pins.get_mut(&c)) {
                    *k += 1;
                }
            }
        }
        Self::finish(board, rows, net_pins, comp_pins)
    }

    fn finish(
        board: &'b Board,
        mut rows: Vec<ObjRow>,
        net_pins: HashMap<NetId, u32>,
        comp_pins: HashMap<ComponentId, u32>,
    ) -> BoardFacts<'b> {
        let n = board.copper_count();
        rows.sort_by_key(|r| r.id.0);
        let index = rows
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.0, i as u32))
            .collect();
        let mut net_classes: HashMap<NetId, Vec<&'b str>> = HashMap::new();
        for c in board.net_classes().iter() {
            for net in &c.nets {
                net_classes.entry(*net).or_default().push(c.name.as_str());
            }
        }
        let copper_names = (0..n)
            .map(|i| board.stackup().layer_name(Layer::Copper(i)))
            .collect();
        let mut layer_names: HashMap<Layer, String> = HashMap::new();
        for r in &rows {
            if let Some(l) = r.layer {
                layer_names
                    .entry(l)
                    .or_insert_with(|| board.stackup().layer_name(l));
            }
        }
        BoardFacts {
            board,
            rows,
            index,
            net_classes,
            net_pins,
            comp_pins,
            copper_names,
            layer_names,
            component_classes: board.component_class_map(),
            diff_pair_classes: board.diff_pair_class_map(),
            unlisted_component_classes: board.unlisted_component_class_names(),
            unlisted_diff_pair_classes: board.unlisted_diff_pair_class_names(),
        }
    }

    pub fn board(&self) -> &'b Board {
        self.board
    }
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub fn rows(&self) -> &[ObjRow] {
        &self.rows
    }
    pub fn row(&self, i: usize) -> &ObjRow {
        &self.rows[i]
    }
    /// Row index of an object (`None`: not a row – nets, rules, keep-out records …).
    pub fn index_of(&self, id: impl Into<ObjectId>) -> Option<usize> {
        self.index.get(&id.into().0).map(|i| *i as usize)
    }

    /// Run `f` with the query facts of row `i`.
    pub fn with_facts<R>(&self, i: usize, f: impl FnOnce(&Facts) -> R) -> R {
        let r = &self.rows[i];
        let b = self.board;
        let comp = r.component.and_then(|c| b.component(c));
        let no_classes: Vec<&str> = Vec::new();
        let classes = r
            .net
            .and_then(|n| self.net_classes.get(&n))
            .unwrap_or(&no_classes);
        // layers the object has a shape on: its span for a multi-layer object, else its own layer
        let exists: Vec<&str> = match (r.span, r.layer) {
            (Some((a, z)), _) => (a..=z)
                .filter_map(|i| self.copper_names.get(i as usize).map(String::as_str))
                .collect(),
            (None, Some(l)) => self
                .layer_names
                .get(&l)
                .map(String::as_str)
                .into_iter()
                .collect(),
            _ => Vec::new(),
        };
        let net_name = b.net_name(r.net);
        let name = match r.obj_kind {
            ObjKind::Pad => r.pad_name.as_deref(),
            ObjKind::Polygon => r.polygon.as_deref(),
            ObjKind::Component => comp.map(|c| c.designator.as_str()),
            _ => None,
        };
        let component_classes = comp
            .and_then(|c| self.component_classes.get(c.designator.as_str()))
            .unwrap_or(&no_classes);
        let pair = r.net.and_then(|n| b.diff_pair_of(n));
        let diff_pair_classes = pair
            .and_then(|d| self.diff_pair_classes.get(d.name.as_str()))
            .unwrap_or(&no_classes);
        let facts = Facts {
            net: net_name,
            net_classes: classes,
            component: comp.map(|c| c.designator.as_str()),
            diff_pair: pair.map(|d| d.name.as_str()),
            kind: Some(r.kind),
            layer: r.layer,
            copper_count: Some(b.copper_count()),
            layer_name: r
                .layer
                .and_then(|l| self.layer_names.get(&l))
                .map(String::as_str),
            exists_on: Some(&exists),
            footprint: comp.map(|c| c.footprint.as_str()),
            component_classes: Some(component_classes),
            unlisted_component_classes: &self.unlisted_component_classes,
            unlisted_diff_pair_classes: &self.unlisted_diff_pair_classes,
            pad_name: r.pad_name.as_deref(),
            // pad classes are not in the model yet: unknown
            pad_classes: None,
            polygon: match (r.obj_kind, r.in_fill) {
                (ObjKind::Polygon, _) => Some(r.polygon.as_deref()),
                (_, true) => None,
                _ => Some(None),
            },
            diff_pair_classes: Some(diff_pair_classes),
            keepout: Some(r.keepout),
            locked: Some(r.locked),
            name,
            width: r.width,
            hole: r.hole,
            via_size: r.via_size,
            net_pin_count: r.net.map(|n| self.net_pins.get(&n).copied().unwrap_or(0)),
            comp_pin_count: r
                .component
                .map(|c| self.comp_pins.get(&c).copied().unwrap_or(0)),
            ext: None,
        };
        f(&facts)
    }

    /// Run `f` with the query facts of the net `net` itself: it has a name, classes and a pair, and none of what a
    /// primitive has.
    pub fn with_net_facts<R>(&self, net: NetId, f: impl FnOnce(&Facts) -> R) -> R {
        let no_classes: Vec<&str> = Vec::new();
        let name = self.board.net_name(Some(net));
        let pair = self.board.diff_pair_of(net);
        let diff_pair_classes = pair
            .and_then(|d| self.diff_pair_classes.get(d.name.as_str()))
            .unwrap_or(&no_classes);
        f(&Facts {
            net: name,
            net_classes: self.net_classes.get(&net).unwrap_or(&no_classes),
            diff_pair: pair.map(|d| d.name.as_str()),
            diff_pair_classes: Some(diff_pair_classes),
            unlisted_component_classes: &self.unlisted_component_classes,
            unlisted_diff_pair_classes: &self.unlisted_diff_pair_classes,
            kind: Some("Net"),
            layer_name: Some(""),
            copper_count: Some(self.board.copper_count()),
            exists_on: Some(&[]),
            polygon: Some(None),
            keepout: Some(false),
            locked: Some(false),
            name,
            net_pin_count: Some(self.net_pins.get(&net).copied().unwrap_or(0)),
            ..Facts::default()
        })
    }

    /// Short description of an object for messages: `Track`, `Pad C12-1`, `Via`, `Polygon GND_L1`, `Component U3`.
    pub fn describe(&self, id: ObjectId) -> String {
        let Some(i) = self.index_of(id) else {
            return "Object".into();
        };
        let r = &self.rows[i];
        match r.obj_kind {
            ObjKind::Pad => format!("Pad {}", r.pad_name.as_deref().unwrap_or("")),
            ObjKind::Polygon => format!("Polygon {}", r.polygon.as_deref().unwrap_or("")),
            ObjKind::Component => format!(
                "Component {}",
                r.component
                    .and_then(|c| self.board.component(c))
                    .map_or("", |c| c.designator.as_str())
            ),
            ObjKind::Region if r.kind != "Region" => "Cutout".into(),
            k => format!("{k:?}"),
        }
        .trim_end()
        .to_string()
    }
}
