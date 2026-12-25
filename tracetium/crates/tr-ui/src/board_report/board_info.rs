//! The numbers of Reports › Board Information, read from the board model.
use std::collections::{BTreeMap, BTreeSet};

use tr_geom::ratsnest::Line;
use tr_model::units::Rect;
use tr_model::{
    Board, Coord, CopperKind, DielectricKind, HoleKind, Layer, NetId, ObjectId, PadStack,
    PolygonId, PourFill, RegionKind, Side, StackEntry,
};
use tr_out::excellon::{via_span, Span};

use super::table::{area, Cell, Place, Row, Table, Unit};

/// The connections still to route, by net (the lines the board view draws).
pub type Unrouted = BTreeMap<NetId, Vec<Line>>;

/// What the tables are made from.
pub struct Source<'a> {
    pub board: &'a Board,
    pub unrouted: &'a Unrouted,
    /// Pours changed since they were last poured.
    pub modified: &'a BTreeSet<PolygonId>,
    pub unit: Unit,
}

/// The tables of the window, in the order of its tabs.
pub fn tables(s: &Source) -> Vec<Table> {
    let holes = holes(s.board);
    vec![
        general(s, &holes),
        layers(s),
        objects(s.board),
        hole_table(s, &holes),
        connections(s),
        polygons(s),
    ]
}

/// Holes that one drill makes the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Drill {
    diameter: Coord,
    /// Length of a slot, 0 of any other hole.
    slot: Coord,
    square: bool,
    span: Span,
}

#[derive(Default)]
struct Drilled {
    pads: usize,
    vias: usize,
    objects: Vec<ObjectId>,
}

/// The holes the drill files hold: a via outside the layer stack and a hole without a size are not drilled.
fn holes(board: &Board) -> BTreeMap<Drill, Drilled> {
    let mut out: BTreeMap<Drill, Drilled> = BTreeMap::new();
    for v in board.vias().iter().filter(|v| v.hole > 0) {
        let Some((span, _)) = via_span(v, board.copper_count()) else {
            continue;
        };
        let drill = Drill {
            diameter: v.hole,
            slot: 0,
            square: false,
            span,
        };
        let g = out.entry(drill).or_default();
        g.vias += 1;
        g.objects.push(v.id.into());
    }
    for p in board.pads().iter() {
        let Some(h) = p.hole.as_ref().filter(|h| h.diameter > 0) else {
            continue;
        };
        let slot = match h.kind {
            HoleKind::Slot { length, .. } => length,
            _ => 0,
        };
        let drill = Drill {
            diameter: h.diameter,
            slot,
            square: h.kind == HoleKind::Square,
            span: if h.plated { Span::Pth } else { Span::Npth },
        };
        let g = out.entry(drill).or_default();
        g.pads += 1;
        g.objects.push(p.id.into());
    }
    out
}

fn general(s: &Source, holes: &BTreeMap<Drill, Drilled>) -> Table {
    let (b, unit) = (s.board, s.unit);
    let mut t = Table::new("General", &["Property", "Value", "Unit"], "");
    let mut row = |name: &str, value: Cell, unit: &str, place: Option<Place>| {
        t.rows.push(Row {
            cells: vec![Cell::text(name), value, Cell::text(unit)],
            place,
        });
    };
    let cutouts: Vec<_> = b.board_cutouts().collect();
    let outline = b.outline();
    if outline.is_empty() {
        row("Board outline", Cell::text("none"), "", None);
    } else {
        let bbox = outline.bbox();
        let at = || Some(Place::Objects(Vec::new(), bbox));
        let size = bbox.max - bbox.min;
        row("Board width", unit.length(size.x), unit.name(), at());
        row("Board height", unit.length(size.y), unit.name(), at());
        let cut: f64 = cutouts.iter().map(|(_, c)| c.signed_area().abs()).sum();
        let net = (outline.signed_area().abs() - cut).max(0.0);
        row("Board area without cut-outs", area(net), "mm²", at());
    }
    let at = cutouts
        .iter()
        .fold(Rect::EMPTY, |r, (_, c)| r.union(c.bbox()));
    let ids: Vec<ObjectId> = cutouts.iter().map(|(id, _)| *id).collect();
    let place = (!ids.is_empty()).then_some(Place::Objects(ids, at));
    row("Board cut-outs", Cell::count(cutouts.len()), "", place);
    let thickness = unit.length(b.stackup().board_thickness());
    row("Board thickness", thickness, unit.name(), None);
    let copper = Cell::count(b.copper_count().into());
    row("Copper layers", copper, "", None);
    for (name, side) in [
        ("Components on top", Side::Top),
        ("Components on bottom", Side::Bottom),
    ] {
        let on = b.components().iter().filter(|c| c.side == side);
        row(name, Cell::count(on.count()), "", None);
    }
    row("Nets", Cell::count(b.nets().len()), "", None);
    let open: usize = s.unrouted.values().map(Vec::len).sum();
    row("Connections to route", Cell::count(open), "", None);
    let holes_all = holes.values().map(|g| g.objects.len()).sum();
    row("Holes", Cell::count(holes_all), "", None);
    if let Some((d, g)) = holes.first_key_value() {
        let place = Place::Objects(g.objects.clone(), Rect::EMPTY);
        let size = unit.length(d.diameter);
        row("Smallest hole", size, unit.name(), Some(place));
    }
    // the tracks a hatched pour is made of are no route
    let tracks = b.tracks().iter().filter(|t| t.pour.is_none());
    let tracks = tracks.map(|t| (t.width, t.layer, ObjectId::from(t.id)));
    let arcs = b.arcs().iter().map(|a| (a.width, a.layer, a.id.into()));
    let on_copper = tracks.chain(arcs).filter(|x| x.1.is_copper());
    if let Some((width, _, id)) = on_copper.min_by_key(|x| x.0) {
        let place = Place::Objects(vec![id], Rect::EMPTY);
        let width = unit.length(width);
        let name = "Narrowest copper track or arc";
        row(name, width, unit.name(), Some(place));
    }
    t
}

fn layers(s: &Source) -> Table {
    let stack = s.board.stackup();
    let thickness = s.unit.head("Thickness");
    let heads = ["Layer", "Type", &thickness, "Material", "Dk", "Net"];
    let mut t = Table::new("Layers", &heads, "The board has no layers");
    let coat = |i: usize| {
        let c = stack.solder_mask[i].as_ref()?;
        let name = ["Top Solder Mask", "Bottom Solder Mask"][i];
        Some(Row::new(vec![
            Cell::text(name),
            Cell::text("Solder mask"),
            s.unit.length(c.thickness),
            Cell::text(&c.material),
            Cell::default(),
            Cell::default(),
        ]))
    };
    t.rows.extend(coat(0));
    for e in &stack.entries {
        t.rows.push(match e {
            StackEntry::Copper {
                index,
                name,
                kind,
                thickness,
                plane_net,
            } => {
                let kind = match kind {
                    CopperKind::Signal => "Signal",
                    CopperKind::Plane => "Plane",
                };
                let cells = vec![
                    Cell::text(name),
                    Cell::text(kind),
                    s.unit.length(*thickness),
                    Cell::text("Copper"),
                    Cell::default(),
                    Cell::text(plane_net.clone().unwrap_or_default()),
                ];
                Row::at(cells, Place::Layer(Layer::Copper(*index)))
            }
            StackEntry::Dielectric {
                name,
                kind,
                thickness,
                dk,
                material,
                ..
            } => {
                let kind = match kind {
                    DielectricKind::Core => "Core",
                    DielectricKind::Prepreg => "Prepreg",
                    DielectricKind::SolderMask => "Solder mask",
                    DielectricKind::Overlay => "Overlay",
                    DielectricKind::Other => "Dielectric",
                };
                // 1 or less stands for "not in the file"
                let dk = if *dk > 1.0 {
                    Cell::number(*dk, 2)
                } else {
                    Cell::default()
                };
                let cells = vec![
                    Cell::text(name),
                    Cell::text(kind),
                    s.unit.length(*thickness),
                    Cell::text(material),
                    dk,
                    Cell::default(),
                ];
                Row::new(cells)
            }
        });
    }
    t.rows.extend(coat(1));
    for (number, name) in &stack.mechanical {
        let mut cells = vec![Cell::text(name), Cell::text("Mechanical")];
        cells.resize(heads.len(), Cell::default());
        t.rows
            .push(Row::at(cells, Place::Layer(Layer::Mechanical(*number))));
    }
    t
}

fn objects(b: &Board) -> Table {
    let heads = ["Object", "Count", "In components"];
    let mut t = Table::new("Objects", &heads, "");
    let mut row = |name: &str, owned: &mut dyn Iterator<Item = bool>| {
        let (mut all, mut inside) = (0, 0);
        for o in owned {
            all += 1;
            inside += usize::from(o);
        }
        // these never belong to a component
        let single = [
            "Components",
            "Tracks of hatched pours",
            "Polygon pours",
            "Keep-outs",
            "Dimensions",
        ]
        .contains(&name);
        let inside = if single {
            Cell::default()
        } else {
            Cell::count(inside)
        };
        let cells = vec![Cell::text(name), Cell::count(all), inside];
        t.rows.push(Row::new(cells));
    };
    row("Components", &mut b.components().iter().map(|_| false));
    let pads = |smd: bool| {
        b.pads()
            .iter()
            .filter(move |p| matches!(p.stack, PadStack::Smd { .. }) == smd)
            .map(|p| p.component.is_some())
    };
    row("Surface pads", &mut pads(true));
    row("Through pads", &mut pads(false));
    let vias = |through: bool| {
        b.vias()
            .iter()
            .filter(move |v| v.is_through(b.copper_count()) == through)
            .map(|v| v.component.is_some())
    };
    row("Through vias", &mut vias(true));
    row("Blind and buried vias", &mut vias(false));
    let owned = |c: Option<tr_model::ComponentId>| c.is_some();
    let tracks = |poured: bool| {
        b.tracks()
            .iter()
            .filter(move |t| t.pour.is_some() == poured)
            .map(|t| t.component.is_some())
    };
    row("Tracks", &mut tracks(false));
    row("Tracks of hatched pours", &mut tracks(true));
    row("Arcs", &mut b.arcs().iter().map(|x| owned(x.component)));
    row("Fills", &mut b.fills().iter().map(|x| owned(x.component)));
    let regions = b.regions().iter();
    let regions = regions.filter(|r| r.kind != RegionKind::BoardCutout);
    row("Regions", &mut regions.map(|x| owned(x.component)));
    row("Polygon pours", &mut b.polygons().iter().map(|_| false));
    row("Texts", &mut b.texts().iter().map(|x| owned(x.component)));
    row("Keep-outs", &mut b.keepouts().iter().map(|_| false));
    row(
        "3D bodies",
        &mut b.bodies().iter().map(|x| owned(x.component)),
    );
    row("Dimensions", &mut b.dimensions().iter().map(|_| false));
    t
}

fn hole_table(s: &Source, holes: &BTreeMap<Drill, Drilled>) -> Table {
    let (hole, slot) = (s.unit.head("Hole"), s.unit.head("Slot Length"));
    let heads = [
        hole.as_str(),
        "Shape",
        &slot,
        "Plated",
        "Layers",
        "Count",
        "Pads",
        "Vias",
    ];
    let mut t = Table::new("Holes", &heads, "The board has no holes");
    let copper = |i: u8| s.board.stackup().layer_name(Layer::Copper(i));
    for (d, g) in holes {
        let shape = match (d.slot > 0, d.square) {
            (true, _) => "Slot",
            (_, true) => "Square",
            _ => "Round",
        };
        let layers = match d.span {
            Span::Pth | Span::Npth => "Through".to_string(),
            Span::Blind(a, b) | Span::Buried(a, b) => format!("{} – {}", copper(a), copper(b)),
        };
        let cells = vec![
            s.unit.length(d.diameter),
            Cell::text(shape),
            if d.slot > 0 {
                s.unit.length(d.slot)
            } else {
                Cell::default()
            },
            Cell::text(if d.span.plated() { "Yes" } else { "No" }),
            Cell::text(layers),
            Cell::count(g.objects.len()),
            Cell::count(g.pads),
            Cell::count(g.vias),
        ];
        let place = Place::Objects(g.objects.clone(), Rect::EMPTY);
        t.rows.push(Row::at(cells, place));
    }
    t
}

fn connections(s: &Source) -> Table {
    let length = s.unit.head("Distance");
    let heads = ["Net", "From", "To", &length];
    let empty = "Every net is connected";
    let mut t = Table::new("Unrouted", &heads, empty);
    for (net, lines) in s.unrouted {
        let name = s.board.net_name(Some(*net)).unwrap_or_default();
        for l in lines {
            let mut bbox = Rect::EMPTY;
            for p in [l.a, l.b] {
                bbox.include(p);
            }
            let ends = [l.obj_a, l.obj_b].map(ObjectId);
            let cells = vec![
                Cell::text(name),
                Cell::text(object_name(s.board, ends[0])),
                Cell::text(object_name(s.board, ends[1])),
                s.unit.long(l.len()),
            ];
            t.rows
                .push(Row::at(cells, Place::Objects(ends.to_vec(), bbox)));
        }
    }
    t
}

/// How the end of a connection is named: `R1-2`, or the kind of copper and its layer.
fn object_name(b: &Board, id: ObjectId) -> String {
    use tr_model::ObjKind as K;
    let on = |what: &str, l: Layer| format!("{what} on {}", b.stackup().layer_name(l));
    match b.kind_of(id) {
        Some(K::Pad) => {
            let Some(p) = b.pad(tr_model::PadId(id.0)) else {
                return "Pad".into();
            };
            match p.component.and_then(|c| b.component(c)) {
                Some(c) => format!("{}-{}", c.designator, p.name),
                None => format!("Free pad {}", p.name).trim_end().into(),
            }
        }
        Some(K::Track) => b
            .track(tr_model::TrackId(id.0))
            .map_or("Track".into(), |t| on("Track", t.layer)),
        Some(K::Arc) => b
            .arc(tr_model::ArcId(id.0))
            .map_or("Arc".into(), |a| on("Arc", a.layer)),
        Some(K::Via) => "Via".into(),
        Some(K::Polygon) => b
            .polygon(PolygonId(id.0))
            .map_or("Polygon".into(), |p| format!("Polygon {}", p.name)),
        Some(K::Fill) => "Fill".into(),
        Some(K::Region) => "Region".into(),
        _ => "Plane".into(),
    }
}

fn polygons(s: &Source) -> Table {
    let heads = [
        "Name",
        "Layer",
        "Net",
        "Fill",
        "State",
        "Pieces",
        "Outline Area (mm²)",
    ];
    let mut t = Table::new("Polygons", &heads, "The board has no polygon pour");
    for p in s.board.polygons().iter() {
        let state = match &p.fill {
            _ if p.shelved => "Shelved",
            None => "Not poured",
            Some(_) if s.modified.contains(&p.id) => "Modified since the pour",
            Some(f) if f.is_empty() => "Poured, no copper",
            Some(_) => "Poured",
        };
        let fill = match p.settings.fill {
            PourFill::Solid => "Solid",
            PourFill::Hatched { .. } => "Hatched",
            PourFill::None => "Outline only",
        };
        let pieces = p.fill.as_ref().filter(|_| !p.shelved).map_or(0, Vec::len);
        let cells = vec![
            Cell::text(&p.name),
            Cell::text(s.board.stackup().layer_name(p.layer)),
            Cell::text(s.board.net_name(p.net).unwrap_or_default()),
            Cell::text(fill),
            Cell::text(state),
            Cell::count(pieces),
            area(p.outline.signed_area().abs()),
        ];
        let place = Place::Objects(vec![p.id.into()], p.outline.bbox());
        t.rows.push(Row::at(cells, place));
    }
    t
}
