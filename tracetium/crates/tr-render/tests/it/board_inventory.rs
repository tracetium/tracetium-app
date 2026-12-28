//! QUEUE Q-227: the board inventory – every stored object of a board gets one verdict from the code the canvas
//! draws with, so an object the 2D view has no shape for is counted instead of vanishing.
use tr_model::layer::{Layer, LayerSet, Side};
use tr_model::units::{mm, Point, Rect};
use tr_model::{
    BoardBuilder, BodyModel, Contour, Dimension, Hole, HoleKind, KeepoutGeom, KeepoutRestrict,
    PadShape, PadShapeKind, PourSettings, RegionKind, Shape,
};
use tr_render::board_inventory::{inventory, BoardItem, BoardKind};
use tr_render::Verdict;

fn square(x: f64, y: f64, side: f64) -> Contour {
    Contour::rect(Rect::new(Point::mm(x, y), Point::mm(x + side, y + side)))
}

fn round(d: f64) -> PadShape {
    PadShape::Simple {
        kind: PadShapeKind::Round,
        size_x: mm(d),
        size_y: mm(d),
        offset: Point::ORIGIN,
    }
}

/// Ids of the objects the tests ask about.
struct Zoo {
    board: tr_model::Board,
    hidden_text: u64,
    empty_text: u64,
    shelved: u64,
    unpoured: u64,
    poured: u64,
    keepout: u64,
    body: u64,
    bare_body: u64,
}

/// A two-layer board with one object of every [`BoardKind`] on a layer the 2D view lists, plus the cases the file
/// itself hides (a hidden text, a text without a string, a shelved pour) and a pour without copper.
fn zoo() -> Zoo {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(100.0, 80.0)));
    let top = Layer::Copper(0);
    let net = b.net("N1");
    let c = b.add_component("U1", "FP", Point::mm(10.0, 10.0), 0.0, Side::Top);
    b.add_track(
        top,
        Point::mm(1.0, 1.0),
        Point::mm(5.0, 1.0),
        mm(0.2),
        Some(net),
    );
    b.add_arc(top, Point::mm(10.0, 5.0), mm(2.0), 0.0, 90.0, mm(0.2), None);
    b.add_via(Point::mm(15.0, 5.0), mm(0.8), mm(0.4), Some(net));
    b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(20.0, 5.0),
        top,
        round(1.0),
        Some(net),
    );
    b.add_th_pad(
        Some(c),
        "2",
        Point::mm(25.0, 5.0),
        round(1.6),
        Hole {
            diameter: mm(0.8),
            kind: HoleKind::Round,
            plated: true,
            offset: Point::ORIGIN,
            tol_plus: 0,
            tol_minus: 0,
        },
        None,
    );
    b.add_fill(top, Point::mm(30.0, 5.0), Point::mm(33.0, 7.0), 0.0, None);
    for (i, kind) in [
        RegionKind::Copper,
        RegionKind::PolygonCutout,
        RegionKind::BoardCutout,
        RegionKind::Cavity,
        RegionKind::Named,
    ]
    .into_iter()
    .enumerate()
    {
        let s = Shape::new(square(40.0 + 6.0 * i as f64, 5.0, 4.0));
        b.add_region(top, s, kind, None);
    }
    b.add_cutout(square(76.0, 5.0, 4.0));
    let settings = PourSettings::default();
    let poured = b.add_polygon("P1", top, square(5.0, 20.0, 10.0), Some(net), settings);
    b.polygon_mut(poured).unwrap().fill = Some(vec![Shape::new(square(5.0, 20.0, 10.0))]);
    let shelved = b.add_polygon("P2", top, square(20.0, 20.0, 10.0), None, settings);
    {
        let p = b.polygon_mut(shelved).unwrap();
        p.shelved = true;
        p.fill = None;
    }
    let unpoured = b.add_polygon("P3", top, square(35.0, 20.0, 10.0), None, settings);
    b.polygon_mut(unpoured).unwrap().fill = None;
    b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(5.0, 40.0),
        mm(1.0),
        "TEXT",
    );
    let hidden_text = b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(5.0, 44.0),
        mm(1.0),
        "H",
    );
    b.text_mut(hidden_text).unwrap().hidden = true;
    let empty_text = b.add_text(Layer::Overlay(Side::Top), Point::mm(5.0, 48.0), mm(1.0), "");
    b.push_dimension(Dimension {
        measured: Vec::new(),
        arcs: Vec::new(),
        more_texts: Vec::new(),
        layer: Layer::Mechanical(1),
        kind: 1,
        lines: vec![tr_model::DimLine {
            start: Point::mm(5.0, 60.0),
            end: Point::mm(25.0, 60.0),
            width: mm(0.1),
        }],
        text: None,
    });
    let keepout = b.add_keepout(
        LayerSet::One(top),
        KeepoutGeom::Area(Shape::new(square(50.0, 40.0, 8.0))),
        KeepoutRestrict::default(),
    );
    let body = b.add_body(
        Some(c),
        Layer::Mechanical(1),
        Side::Top,
        BodyModel::Extruded,
        Point::mm(10.0, 10.0),
        [0.0; 3],
        0,
    );
    b.body_mut(body).unwrap().outline = square(8.0, 8.0, 4.0);
    let bare_body = b.add_body(
        Some(c),
        Layer::Mechanical(1),
        Side::Top,
        BodyModel::Extruded,
        Point::mm(10.0, 10.0),
        [0.0; 3],
        0,
    );
    Zoo {
        board: b.build(),
        hidden_text: hidden_text.0,
        empty_text: empty_text.0,
        shelved: shelved.0,
        unpoured: unpoured.0,
        poured: poured.0,
        keepout: keepout.0,
        body: body.0,
        bare_body: bare_body.0,
    }
}

#[test]
fn every_object_of_every_kind_gets_one_verdict() {
    let z = zoo();
    let inv = inventory(&z.board);
    for k in BoardKind::ALL {
        let r = inv.of_kind(k);
        let n = r.drawn + r.placeholder + r.container + r.hidden + r.silent;
        assert!(n > 0, "the zoo has an object of kind {}", k.name());
    }
    let b = &z.board;
    let stored = b.components().len()
        + b.tracks().len()
        + b.arcs().len()
        + b.vias().len()
        + b.pads().len()
        + b.fills().len()
        + b.regions().len()
        + b.shape().cutouts.len()
        + b.polygons().len()
        + b.texts().len()
        + b.dimensions().len()
        + b.keepouts().len()
        + b.bodies().len();
    assert_eq!(inv.objects(), stored, "one verdict per stored object");
    let per_row: usize = inv
        .rows
        .iter()
        .map(|r| r.drawn + r.placeholder + r.container + r.hidden + r.silent)
        .sum();
    assert_eq!(per_row, stored, "the rows count every object once");
}

#[test]
fn drawn_kinds_are_drawn_and_file_hidden_objects_are_hidden() {
    let z = zoo();
    let inv = inventory(&z.board);
    for k in [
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
        BoardKind::Dimension,
    ] {
        let r = inv.of_kind(k);
        assert!(r.drawn > 0 && r.silent == 0, "{}: {r:?}", k.name());
    }
    assert_eq!(inv.of_kind(BoardKind::Pad).drawn, 2, "SMD and through pad");
    assert_eq!(inv.of_kind(BoardKind::BoardCutout).drawn, 2, "both homes");
    let c = inv.of_kind(BoardKind::Component);
    assert_eq!((c.container, c.silent), (1, 0));
    let v = |id| inv.verdict(BoardItem::Object(id));
    assert_eq!(v(z.poured), Some(Verdict::Drawn));
    assert_eq!(v(z.shelved), Some(Verdict::Hidden), "a shelved pour");
    assert_eq!(v(z.hidden_text), Some(Verdict::Hidden), "hidden flag");
    assert_eq!(v(z.empty_text), Some(Verdict::Hidden), "no string");
    let t = inv.of_kind(BoardKind::Text);
    assert_eq!((t.drawn, t.hidden, t.silent), (1, 2, 0));
}

/// A copper region stored with all its points on one line has no area: nothing can show, and the file says so.
#[test]
fn a_region_without_area_is_hidden_by_the_file() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(50.0, 50.0)));
    let line = Contour::from_points([
        Point::mm(5.0, 5.0),
        Point::mm(5.9, 5.0),
        Point::mm(5.4, 5.0),
        Point::mm(5.0, 5.0),
    ]);
    let flat = b.add_region(Layer::Copper(0), Shape::new(line), RegionKind::Copper, None);
    let real = b.add_region(
        Layer::Copper(0),
        Shape::new(square(10.0, 10.0, 2.0)),
        RegionKind::Copper,
        None,
    );
    let flat_fill = b.add_fill(
        Layer::Copper(0),
        Point::mm(20.0, 5.0),
        Point::mm(20.0, 9.0),
        0.0,
        None,
    );
    let inv = inventory(&b.build());
    assert_eq!(
        inv.verdict(BoardItem::Object(flat.0)),
        Some(Verdict::Hidden)
    );
    assert_eq!(inv.verdict(BoardItem::Object(real.0)), Some(Verdict::Drawn));
    assert_eq!(
        inv.verdict(BoardItem::Object(flat_fill.0)),
        Some(Verdict::Hidden)
    );
    assert_eq!(inv.silent(), 0);
}

/// The objects the 2D view makes no shape for today. The list is exact on purpose: an object that starts to be
/// drawn (or to be shown as a placeholder) must leave it, and a new silent case must not appear unnoticed.
/// Since phase 5c the keepout object and the pour without copper are shown as placeholders; since Q-437 a 3D body is
/// drawn by the outline the file stores. A body stored without an outline is the one silent case left.
#[test]
fn objects_without_a_shape_are_counted_silent() {
    let z = zoo();
    let inv = inventory(&z.board);
    let v = |id| inv.verdict(BoardItem::Object(id));
    assert_eq!(v(z.body), Some(Verdict::Drawn), "3D body in the 2D view");
    assert_eq!(v(z.bare_body), Some(Verdict::Silent), "no outline stored");
    assert_eq!(inv.silent_kinds(), vec![(BoardKind::Body, 1)]);
    assert_eq!(inv.silent_items(), vec![BoardItem::Object(z.bare_body)]);
}

/// Phase 5c: an object without a look is never dropped silently – the scene shows a placeholder for a keepout
/// object and for a pour without copper, and the inventory says `placeholder`.
#[test]
fn objects_without_a_look_are_shown_as_placeholders() {
    use tr_render::board::{PLACEHOLDER_KEEPOUT, PLACEHOLDER_POUR};
    let z = zoo();
    let inv = inventory(&z.board);
    let v = |id| inv.verdict(BoardItem::Object(id));
    assert_eq!(v(z.keepout), Some(Verdict::Placeholder), "keepout object");
    assert_eq!(
        v(z.unpoured),
        Some(Verdict::Placeholder),
        "a pour without copper"
    );
    assert_eq!(v(z.poured), Some(Verdict::Drawn));
    assert_eq!(
        v(z.shelved),
        Some(Verdict::Hidden),
        "a shelved pour is hidden by the file"
    );
    assert_eq!(inv.placeholders(), 2);
    assert_eq!(
        inv.placeholder_kinds(),
        vec![(PLACEHOLDER_POUR, 1), (PLACEHOLDER_KEEPOUT, 1)]
    );
    assert_eq!(inv.first_placeholder(), Some(BoardItem::Object(z.unpoured)));
    // the scene the canvas paints holds exactly these two, each on its object's layer and first vertex
    let scene = tr_render::board::build_scene(&z.board);
    let got: Vec<(u64, Layer, Point, String)> = scene
        .placeholders
        .iter()
        .map(|p| (p.id, p.layer, p.at, p.label()))
        .collect();
    let top = Layer::Copper(0);
    assert_eq!(
        got,
        vec![
            (
                z.unpoured,
                top,
                square(35.0, 20.0, 10.0).flatten(mm(0.005))[0],
                "unsupported: polygon pour without copper".to_string()
            ),
            (
                z.keepout,
                top,
                square(50.0, 40.0, 8.0).flatten(mm(0.005))[0],
                "unsupported: keepout".to_string()
            ),
        ]
    );
    // a partial scene (a net / a selection drawn over the dimmed board) repeats no placeholder
    let ids: std::collections::BTreeSet<u64> = [z.unpoured, z.keepout].into_iter().collect();
    assert!(tr_render::board::build_id_scene(&z.board, &ids)
        .placeholders
        .is_empty());
}

/// A pour that was poured and got no copper (an empty fill) shows nothing either: the same placeholder. Once it has
/// copper the placeholder is gone.
#[test]
fn a_pour_poured_to_nothing_is_a_placeholder_until_it_has_copper() {
    let z = zoo();
    let mut b = BoardBuilder::from_board(z.board.clone());
    let id = tr_model::PolygonId(z.unpoured);
    b.polygon_mut(id).unwrap().fill = Some(Vec::new());
    let board = b.build();
    let inv = inventory(&board);
    assert_eq!(
        inv.verdict(BoardItem::Object(z.unpoured)),
        Some(Verdict::Placeholder)
    );
    let mut b = BoardBuilder::from_board(board);
    b.polygon_mut(id).unwrap().fill = Some(vec![Shape::new(square(35.0, 20.0, 10.0))]);
    let board = b.build();
    let inv = inventory(&board);
    assert_eq!(
        inv.verdict(BoardItem::Object(z.unpoured)),
        Some(Verdict::Drawn)
    );
    assert_eq!(inv.placeholders(), 1, "the keepout object alone");
    assert_eq!(tr_render::board::build_scene(&board).placeholders.len(), 1);
}

/// The gate's test hook: a drawn kind judged as not drawn is silent (no picture changes).
#[test]
fn the_test_hook_makes_a_drawn_kind_silent() {
    let z = zoo();
    let inv = tr_render::board_inventory::inventory_with(&z.board, Some(BoardKind::Track));
    assert_eq!(
        inv.silent_kinds(),
        vec![(BoardKind::Track, 1), (BoardKind::Body, 1)]
    );
    assert_eq!(inv.placeholders(), 2);
    assert_eq!(BoardKind::from_name("track"), Some(BoardKind::Track));
    assert_eq!(BoardKind::from_name("3D body"), Some(BoardKind::Body));
    assert_eq!(BoardKind::from_name("Track"), None);
}

/// A track on every layer the model can name.
fn track_per_layer() -> (tr_model::Board, Vec<Layer>) {
    let mut b = BoardBuilder::new(4, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(100.0, 80.0)));
    let mut st = b.board().stackup().clone();
    st.mechanical = vec![(1, "Mechanical 1".into())];
    b.stackup(st);
    let layers = vec![
        Layer::Copper(0),
        Layer::Copper(1),
        Layer::Copper(2),
        Layer::Copper(3),
        Layer::Overlay(Side::Top),
        Layer::Overlay(Side::Bottom),
        Layer::Paste(Side::Top),
        Layer::Paste(Side::Bottom),
        Layer::SolderMask(Side::Top),
        Layer::SolderMask(Side::Bottom),
        Layer::Mechanical(1),
        Layer::Mechanical(7),
        Layer::KeepOut,
        Layer::MultiLayer,
        Layer::DrillGuide,
        Layer::DrillDrawing,
    ];
    for (i, l) in layers.iter().enumerate() {
        let y = 2.0 + i as f64 * 2.0;
        b.add_track(*l, Point::mm(2.0, y), Point::mm(20.0, y), mm(0.2), None);
    }
    (b.build(), layers)
}

/// A track on every layer the model can name is in the 2D scene (phase 5b: Paste, Solder Mask, Drill Guide, Drill
/// Drawing and a mechanical layer the stack-up does not name were not listed – a track there could never be seen).
#[test]
fn primitives_per_layer() {
    let (board, layers) = track_per_layer();
    let inv = inventory(&board);
    let silent: Vec<Layer> = inv
        .rows
        .iter()
        .filter(|r| r.kind == BoardKind::Track && r.silent > 0)
        .filter_map(|r| r.layer)
        .collect();
    assert_eq!(silent, vec![], "every layer with a track is in the scene");
    let t = inv.of_kind(BoardKind::Track);
    assert_eq!((t.drawn, t.silent), (16, 0));
    assert_eq!(inv.rows.len(), layers.len(), "one row per layer");
}

/// Every kind of primitive brings its layer into the scene, not only tracks.
#[test]
fn every_primitive_kind_lists_its_layer() {
    let paste = Layer::Paste(Side::Top);
    let mask = Layer::SolderMask(Side::Bottom);
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(100.0, 80.0)));
    let arc = b.add_arc(
        paste,
        Point::mm(10.0, 5.0),
        mm(2.0),
        0.0,
        90.0,
        mm(0.2),
        None,
    );
    let fill = b.add_fill(mask, Point::mm(30.0, 5.0), Point::mm(33.0, 7.0), 0.0, None);
    let region = b.add_region(
        Layer::Paste(Side::Bottom),
        Shape::new(square(40.0, 5.0, 4.0)),
        RegionKind::Copper,
        None,
    );
    let pad = b.add_smd_pad(
        None,
        "1",
        Point::mm(20.0, 5.0),
        Layer::SolderMask(Side::Top),
        round(1.0),
        None,
    );
    let pour = b.add_polygon(
        "P1",
        Layer::Mechanical(9),
        square(5.0, 20.0, 10.0),
        None,
        PourSettings::default(),
    );
    b.polygon_mut(pour).unwrap().fill = Some(vec![Shape::new(square(5.0, 20.0, 10.0))]);
    let board = b.build();
    let inv = inventory(&board);
    for id in [arc.0, fill.0, region.0, pad.0, pour.0] {
        assert_eq!(inv.verdict(BoardItem::Object(id)), Some(Verdict::Drawn));
    }
    assert_eq!(inv.silent(), 0);
}

/// A board or footprint made from nothing: both overlays can be drawn on, the layers without an object stay away.
#[test]
fn an_empty_board_offers_its_copper_and_both_overlays() {
    let board = BoardBuilder::new(2, mm(1.6)).build();
    let scene = tr_render::board::build_scene(&board);
    assert_eq!(
        scene.present_layers(),
        [
            Layer::Copper(0),
            Layer::Copper(1),
            Layer::Overlay(Side::Top),
            Layer::Overlay(Side::Bottom),
        ]
    );
}

/// What the user gets: the layers are offered (layer tabs, View Configuration) in the tab order, the ones that
/// were off by default stay off, and the scene holds each layer once, drawn from the bottom of the board up.
#[test]
fn layers_with_objects_are_offered_and_keep_their_default() {
    use tr_render::board::{build_scene, visible_by_default};
    let (board, _) = track_per_layer();
    let scene = build_scene(&board);
    let (top, bottom) = (Side::Top, Side::Bottom);
    assert_eq!(
        scene.present_layers(),
        vec![
            Layer::Copper(0),
            Layer::Copper(1),
            Layer::Copper(2),
            Layer::Copper(3),
            Layer::Overlay(top),
            Layer::Overlay(bottom),
            Layer::Paste(top),
            Layer::Paste(bottom),
            Layer::SolderMask(top),
            Layer::SolderMask(bottom),
            Layer::Mechanical(1),
            Layer::Mechanical(7),
            Layer::DrillGuide,
            Layer::KeepOut,
            Layer::DrillDrawing,
            Layer::MultiLayer,
        ]
    );
    let off: Vec<Layer> = scene
        .present_layers()
        .into_iter()
        .filter(|l| !visible_by_default(*l))
        .collect();
    assert_eq!(
        off,
        vec![
            Layer::Paste(top),
            Layer::Paste(bottom),
            Layer::SolderMask(top),
            Layer::SolderMask(bottom),
            Layer::DrillGuide,
            Layer::DrillDrawing,
        ],
        "off until the user switches them on"
    );
    let drawn: Vec<Layer> = scene.layers.iter().map(|m| m.layer).collect();
    assert_eq!(
        drawn,
        vec![
            Layer::Mechanical(1),
            Layer::Mechanical(7),
            Layer::DrillDrawing,
            Layer::DrillGuide,
            Layer::Overlay(bottom),
            Layer::SolderMask(bottom),
            Layer::Paste(bottom),
            Layer::Copper(3),
            Layer::Copper(2),
            Layer::Copper(1),
            Layer::Copper(0),
            Layer::MultiLayer,
            Layer::Paste(top),
            Layer::SolderMask(top),
            Layer::Overlay(top),
            Layer::KeepOut,
        ],
        "bottom to top, one mesh per layer (one object kind each)"
    );
    assert_eq!(scene.primitives, 16, "each track once");
}

/// A dimension on a layer the scene lists anyway (here Top Overlay) does not list that layer a second time: the
/// track beside it is tessellated once.
#[test]
fn a_dimension_layer_is_listed_once() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(50.0, 50.0)));
    let l = Layer::Overlay(Side::Top);
    b.add_track(l, Point::mm(2.0, 2.0), Point::mm(20.0, 2.0), mm(0.2), None);
    b.push_dimension(Dimension {
        measured: Vec::new(),
        arcs: Vec::new(),
        more_texts: Vec::new(),
        layer: l,
        kind: 1,
        lines: vec![tr_model::DimLine {
            start: Point::mm(5.0, 10.0),
            end: Point::mm(25.0, 10.0),
            width: mm(0.1),
        }],
        text: None,
    });
    let board = b.build();
    let scene = tr_render::board::build_scene(&board);
    let tracks: Vec<usize> = scene
        .layers
        .iter()
        .filter(|m| m.layer == l && m.kind == Some(tr_render::viewcfg::ObjClass::Tracks))
        .map(|m| m.idx.len())
        .collect();
    assert_eq!(tracks.len(), 1, "one track mesh on the layer");
    assert_eq!(
        scene.primitives, 2,
        "the track and the dimension, once each"
    );
    assert_eq!(inventory(&board).silent(), 0);
}

/// An object on a copper layer beyond the stack-up's count is still shown.
#[test]
fn a_copper_layer_beyond_the_stack_up_is_listed() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(50.0, 50.0)));
    let l = Layer::Copper(5);
    let t = b.add_track(l, Point::mm(2.0, 2.0), Point::mm(20.0, 2.0), mm(0.2), None);
    let board = b.build();
    let inv = inventory(&board);
    assert_eq!(inv.verdict(BoardItem::Object(t.0)), Some(Verdict::Drawn));
    let scene = tr_render::board::build_scene(&board);
    assert!(scene.present_layers().contains(&l));
}

/// The inventory is made by the canvas scene builder: what it calls drawn is in the scene the canvas paints.
#[test]
fn the_inventory_and_the_scene_agree() {
    let z = zoo();
    let inv = inventory(&z.board);
    let scene = tr_render::board::build_scene(&z.board);
    // texts: the scene lists every text without the hidden flag; the painter skips the one without a string
    let with_string = scene.texts[..scene.dim_text_start]
        .iter()
        .filter(|t| !t.5.is_empty())
        .count();
    assert_eq!(inv.of_kind(BoardKind::Text).drawn, with_string);
    // two board cut-outs behind the outline itself
    assert_eq!(
        scene.outline.len(),
        1 + inv.of_kind(BoardKind::BoardCutout).drawn
    );
    // the sample board of the application: nothing of it is silent
    let dir = std::env::temp_dir().join(format!("tr-render-q227-board-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let pcb = prj.parent().unwrap().join("Demo.PcbDoc");
    let board = tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).unwrap().0;
    let inv = inventory(&board);
    assert!(inv.objects() > 0);
    assert_eq!(
        inv.silent_kinds(),
        vec![],
        "the sample board has no silent object"
    );
}
