//! QUEUE Q-495: a pour with hundreds of round holes, one of them large with a piece of copper of its own in it, is
//! drawn as its copper and nothing else.
use tr_model::units::{mil, Point, Rect};
use tr_model::{BoardBuilder, Contour, Layer, Shape};
use tr_render::board::{build_scene, LayerMesh};
use tr_render::viewcfg::ObjClass;

const SIDE: usize = 20;

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// In how many triangles of `m` the point lies.
fn covered(m: &LayerMesh, p: Point) -> usize {
    let p = [p.x as f64, p.y as f64];
    let side = |a: [f64; 2], b: [f64; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) > 0.0
    };
    (m.idx.chunks_exact(3))
        .filter(|t| {
            let [a, b, c] = [0, 1, 2].map(|k| m.pos[t[k] as usize]);
            side(a, b) == side(b, c) && side(b, c) == side(c, a)
        })
        .count()
}

#[test]
fn a_pour_with_many_round_holes_and_an_island_is_drawn_as_its_copper() {
    let mut b = BoardBuilder::new(2, mil(62.0));
    let border = Contour::rect(Rect::new(at(0.0, 0.0), at(2000.0, 2600.0)));
    b.outline(border.clone());
    let holes = (0..SIDE * SIDE).map(|i| {
        let (x, y) = ((i % SIDE * 100 + 50) as f64, (i / SIDE * 100 + 50) as f64);
        (at(x, y), mil(30.0))
    });
    let round = |(p, r): (Point, i64)| Contour::circle(p, r);
    let mut copper = Shape::new(border.clone());
    copper.holes = holes.map(round).collect();
    let middle = at(1000.0, 2300.0);
    copper.holes.push(round((middle, mil(250.0))));
    let island = Shape::new(round((middle, mil(150.0))));
    let g = b.add_polygon("P", Layer::Copper(0), border, None, Default::default());
    b.polygon_mut(g).unwrap().fill = Some(vec![copper, island]);

    let scene = build_scene(&b.build());
    let mut pours = scene.layers.iter();
    let m = pours.find(|l| l.kind == Some(ObjClass::Polygons)).unwrap();
    // 1 mil on both sides of the edge of a hole, in directions that no corner of its circle lies in
    let around = |c: Point, r: f64, k: i32| {
        let turn = f64::from(k) * 1.0 + 0.3;
        c + Point::new(mil(r * turn.cos()), mil(r * turn.sin()))
    };
    for i in 0..SIDE * SIDE {
        let (x, y) = ((i % SIDE * 100 + 50) as f64, (i / SIDE * 100 + 50) as f64);
        let k = i as i32;
        assert_eq!(covered(m, around(at(x, y), 29.0, k)), 0, "hole {i}");
        assert_eq!(covered(m, around(at(x, y), 31.0, k)), 1, "beside hole {i}");
    }
    for k in 0..6 {
        for (r, copper) in [(20.0, 1), (149.0, 1), (151.0, 0), (249.0, 0), (251.0, 1)] {
            assert_eq!(covered(m, around(middle, r, k)), copper, "{r} mil, {k}");
        }
    }
    assert_eq!(covered(m, at(-1.0, 1000.0)), 0);
    assert_eq!(covered(m, at(1.0, 1003.0)), 1);
}
