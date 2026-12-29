//! QUEUE Q-495: what lies under the pointer – only drawn copper counts, the active layer first – and the bright
//! copy of some objects made from the scene that is on the screen.
use std::collections::BTreeSet;
use tr_model::units::{mil, Point, Rect};
use tr_model::{Board, BoardBuilder, Contour, Layer, NetId, ObjectId, PadShape, Shape};
use tr_render::board::{
    build_id_scene, build_net_scene, build_scene, build_scene_ghosted, rebuild_scene, BoardScene,
};
use tr_render::board_hover::HoverIndex;
use tr_render::board_part::{id_scene, net_scene};

const TOP: Layer = Layer::Copper(0);
const BOTTOM: Layer = Layer::Copper(1);

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn area(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::rect(Rect::new(at(x0, y0), at(x1, y1)))
}

struct Made {
    board: Board,
    nets: [NetId; 3],
    track: ObjectId,
    via: ObjectId,
}

/// Net 0: a pad, a via and a pour on both sides of the board with a hole of 40 × 40 mil in its middle and a second area; net 1: a track
/// on the top through that hole and a pour of its own; net 2: a via inside the first pour, a track on the bottom.
fn board() -> Made {
    let mut b = BoardBuilder::new(2, mil(62.0));
    b.outline(area(0.0, 0.0, 1000.0, 1000.0));
    let nets = [b.net("GND"), b.net("SIG"), b.net("CLK")];
    for (layer, name) in [(TOP, "T"), (BOTTOM, "B")] {
        let outline = area(0.0, 0.0, 1000.0, 500.0);
        let mut copper = Shape::new(area(0.0, 0.0, 400.0, 500.0));
        copper.holes = vec![area(180.0, 180.0, 220.0, 220.0)];
        let second = Shape::new(area(420.0, 0.0, 800.0, 500.0));
        let g = b.add_polygon(name, layer, outline, Some(nets[0]), Default::default());
        b.polygon_mut(g).unwrap().fill = Some(vec![copper, second]);
        let own = area(850.0, 0.0, 950.0, 100.0);
        let g = b.add_polygon("S", layer, own.clone(), Some(nets[1]), Default::default());
        b.polygon_mut(g).unwrap().fill = Some(vec![Shape::new(own)]);
    }
    let pad = PadShape::rect(mil(30.0), mil(30.0));
    for layer in [TOP, BOTTOM] {
        b.add_smd_pad(
            None,
            "1",
            at(50.0, 450.0),
            layer,
            pad.clone(),
            Some(nets[0]),
        );
    }
    b.add_via(at(100.0, 450.0), mil(24.0), mil(12.0), Some(nets[0]));
    let track = b.add_track(
        TOP,
        at(190.0, 200.0),
        at(210.0, 200.0),
        mil(4.0),
        Some(nets[1]),
    );
    let via = b.add_via(at(300.0, 300.0), mil(24.0), mil(12.0), Some(nets[2]));
    b.add_track(
        BOTTOM,
        at(300.0, 300.0),
        at(300.0, 900.0),
        mil(10.0),
        Some(nets[2]),
    );
    Made {
        board: b.build(),
        nets,
        track: track.into(),
        via: via.into(),
    }
}

#[test]
fn only_drawn_copper_counts_and_the_active_layer_comes_first() {
    let m = board();
    let index = HoverIndex::new(&m.board);
    let all = |_: Layer| true;
    let look = |p: Point, visible: &dyn Fn(Layer) -> bool, current| {
        index.copper_at(&m.board, p, mil(2.0), visible, current)
    };
    let net = |p, current| look(p, &all, current).and_then(|c| c.net);
    let [gnd, sig, clk] = m.nets;
    assert_eq!(net(at(100.0, 100.0), None), Some(gnd));
    assert_eq!(look(at(200.0, 200.0), &all, None).unwrap().id, m.track);
    // the gap around the track and the one between the two areas of the pour, though inside its outline
    assert_eq!(net(at(200.0, 212.0), None), None);
    assert_eq!(net(at(410.0, 100.0), None), None);
    // a via inside a pour of the active layer
    assert_eq!(look(at(300.0, 300.0), &all, Some(TOP)).unwrap().id, m.via);
    // the pour on top covers the track below it, unless the bottom is the active layer or the top is hidden
    let p = at(300.0, 400.0);
    assert_eq!(net(p, None), Some(gnd));
    assert_eq!(net(p, Some(TOP)), Some(gnd));
    assert_eq!(net(p, Some(BOTTOM)), Some(clk));
    let bottom = |l: Layer| l == BOTTOM;
    let hit = look(p, &bottom, None).and_then(|c| c.net);
    assert_eq!(hit, Some(clk));
    assert_eq!(
        look(at(300.0, 300.0), &bottom, None).unwrap().net,
        Some(clk)
    );
    assert_eq!(look(p, &|_| false, None), None);
    assert_eq!(net(at(900.0, 50.0), None), Some(sig));
}

/// Layer, kind, corners and triangles of every mesh in the drawing order.
fn meshes(s: &BoardScene) -> Vec<String> {
    (s.layers.iter())
        .map(|m| format!("{:?} {:?} {:?} {:?}", m.layer, m.kind, m.pos, m.idx))
        .chain([format!("{:?} {:?}", s.holes.pos, s.holes.idx)])
        .chain([format!("{:?} {}", s.texts, s.bodies.len())])
        .collect()
}

#[test]
fn a_part_with_the_pours_of_the_shown_scene_is_the_same_picture() {
    let m = board();
    let whole = build_scene(&m.board);
    let [gnd, sig, clk] = m.nets;
    let sets: [&[NetId]; 6] = [&[], &[gnd], &[sig], &[clk], &[gnd, clk], &[gnd, sig, clk]];
    for nets in sets {
        let nets = nets.iter().copied().collect();
        let fresh = meshes(&build_net_scene(&m.board, &nets));
        assert_eq!(meshes(&net_scene(&m.board, Some(&whole), &nets)), fresh);
        assert_eq!(meshes(&net_scene(&m.board, None, &nets)), fresh);
    }
    // every pour alone and with the via, then all of them
    let pours: Vec<u64> = m.board.polygons().iter().map(|g| g.id.0).collect();
    let mut sets: Vec<BTreeSet<u64>> = pours.iter().map(|g| [*g, m.via.0].into()).collect();
    sets.extend(pours.iter().map(|g| [*g].into()));
    sets.push(pours.iter().copied().collect());
    for ids in sets {
        let fresh = meshes(&build_id_scene(&m.board, &ids));
        assert_eq!(meshes(&id_scene(&m.board, Some(&whole), &ids)), fresh);
    }
}

#[test]
fn a_scene_without_all_pours_is_not_used() {
    let m = board();
    let first = m.board.polygons().iter().next().unwrap().id;
    let (without, _) = build_scene_ghosted(&m.board, &[first]);
    let nets = [m.nets[0]].into();
    let fresh = meshes(&build_net_scene(&m.board, &nets));
    assert_eq!(meshes(&net_scene(&m.board, Some(&without), &nets)), fresh);
}

/// The first and the last triangle of the pours on the bottom (drawn first: of equal areas the first one is taken).
fn ends(s: &mut BoardScene) -> [&mut [u32]; 2] {
    let kind = Some(tr_render::viewcfg::ObjClass::Polygons);
    let mut on = s.layers.iter_mut();
    let mesh = on.find(|l| l.layer == BOTTOM && l.kind == kind).unwrap();
    let last = mesh.idx.len() - 3;
    let (a, b) = mesh.idx.split_at_mut(last);
    [&mut a[..3], b]
}

/// The scene before the edit is marked: the corners of two triangles are named in another order. The mark is in the
/// new scene where an area was taken over, and gone where it was cut again.
#[test]
fn only_an_area_with_every_corner_the_same_is_not_cut_again() {
    let m = board();
    let mut shown = build_scene(&m.board);
    ends(&mut shown).into_iter().for_each(|t| t.rotate_left(1));
    let mut unchanged = rebuild_scene(&m.board, &[], &shown, &[]).0;
    assert_eq!(ends(&mut unchanged), ends(&mut shown));

    let mut e = BoardBuilder::from_board(m.board.clone());
    let mut pours = m.board.polygons().iter();
    let first = pours.find(|g| g.layer == BOTTOM).unwrap().id;
    let fill = e.polygon_mut(first).unwrap().fill.as_mut().unwrap();
    fill[0].holes[0] = area(180.0, 180.0, 220.0, 221.0);
    let edited = e.build();
    let mut fresh = build_scene(&edited);
    let mut kept = rebuild_scene(&edited, &[], &shown, &[]).0;
    assert_eq!(ends(&mut kept)[0], ends(&mut fresh)[0]);
    let last = ends(&mut kept)[1].to_vec();
    assert_eq!(last, ends(&mut shown)[1]);
    assert_ne!(last, ends(&mut fresh)[1]);
}
