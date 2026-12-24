//! QUEUE Q-495: what lies under the pointer – only drawn copper counts, the active layer first – and the copper of one
//! net taken out of the scene that is on the screen.
use tr_model::units::{mil, Point, Rect};
use tr_model::{Board, BoardBuilder, Contour, Layer, NetId, ObjectId, Shape};
use tr_render::board::{build_net_scene, build_scene, BoardScene};
use tr_render::board_hover::HoverIndex;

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

/// Net 0: a pour on both sides of the board with a hole of 40 × 40 mil in its middle and a second area; net 1: a track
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

/// Layer, corners and triangles of every mesh, sorted: the order of the layers is no part of it.
fn meshes(s: &BoardScene) -> Vec<String> {
    let mut v: Vec<String> = (s.layers.iter())
        .map(|m| format!("{:?} {:?} {:?} {:?}", m.layer, m.kind, m.pos, m.idx))
        .collect();
    v.sort();
    v
}

#[test]
fn the_copper_of_a_net_comes_out_of_the_shown_scene() {
    let m = board();
    let index = HoverIndex::new(&m.board);
    let whole = build_scene(&m.board);
    for net in m.nets {
        let part = index.net_scene(&m.board, &whole, net);
        let fresh = build_net_scene(&m.board, &[net].into());
        assert!(!part.layers.is_empty());
        assert_eq!(meshes(&part), meshes(&fresh));
        assert_eq!(part.holes.idx, fresh.holes.idx);
    }
}
