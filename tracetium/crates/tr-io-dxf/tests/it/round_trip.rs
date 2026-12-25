//! A board written by File › Export › DXF comes back with the same geometry.
use super::*;
use tr_model::units::{file_len, mil, Coord, Rect};
use tr_model::{Board, Contour, PadShape, Shape, Side};

/// A point of the file grid of a board.
fn g(x: f64, y: f64) -> Point {
    Point::new(file_len(mm(x)), file_len(mm(y)))
}

fn board() -> Board {
    let mut b = Board::builder(4, mm(1.6));
    b.origin(g(7.0, -3.0));
    // an outline with a rounded corner and two cutouts
    let mut c = Contour::rect(Rect::new(g(0.0, 0.0), g(80.0, 60.0)));
    assert!(c.set_edge_arc(1, g(83.0, 30.0)));
    b.outline(c);
    b.add_cutout(Contour::circle(g(20.0, 20.0), file_len(mm(3.0))));
    b.add_cutout(Contour::rect(Rect::new(g(50.0, 10.0), g(60.0, 15.0))));
    let layers = [
        Layer::Copper(0),
        Layer::Copper(2),
        Layer::Copper(3),
        Layer::Overlay(Side::Bottom),
        Layer::Mechanical(1),
    ];
    let mut x = 0x1234_5678_9abc_def1u64;
    let mut rnd = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    for i in 0..400 {
        let l = layers[i % layers.len()];
        let mut at = || g(rnd(80_000) as f64 / 1000.0, rnd(60_000) as f64 / 1000.0);
        let (p, q) = (at(), at());
        let w = file_len(mil(5.0 + rnd(20) as f64));
        b.add_track(l, p, q, w, None);
        let r = file_len(mm(0.2 + rnd(20_000) as f64 / 1000.0));
        let (s, e) = (rnd(3600) as f64 / 10.0, rnd(3600) as f64 / 10.0);
        b.add_arc(l, p, r, s, if i % 9 == 0 { s } else { e }, w, None);
    }
    for (i, l) in layers.into_iter().enumerate() {
        let id = b.add_text(l, g(5.0 * i as f64, 40.0), file_len(mm(1.5)), "Rev 3");
        let t = b.text_mut(id).unwrap();
        t.rotation = 45.0 * i as f64;
        t.mirrored = l.side() == Some(Side::Bottom);
    }
    b.add_smd_pad(
        None,
        "1",
        g(30.0, 30.0),
        Layer::Copper(0),
        PadShape::rect(mm(1.0), mm(2.0)),
        None,
    );
    let ring = Contour::circle(g(40.0, 40.0), file_len(mm(2.0)));
    b.add_region(
        Layer::Copper(0),
        Shape::new(ring),
        tr_model::RegionKind::Copper,
        None,
    );
    b.build()
}

/// The export of `b` read and planned back on the layers of the same names.
fn back(b: &Board) -> Plan {
    let (text, stats) = tr_export::board_dxf(b);
    let d = read(text.as_bytes()).unwrap();
    assert!(
        d.left_out.is_empty() && d.notes.is_empty(),
        "{:?} {:?}",
        d.left_out,
        d.notes
    );
    assert_eq!(d.entities.len(), stats.entities);
    assert_eq!((d.unit, d.unit_named), (Some(Unit::Millimetre), true));
    let mut o = options(&d, Target::None);
    o.at = b.origin();
    for (t, l) in o.targets.iter_mut().zip(&d.layers) {
        *t = match l.name.as_str() {
            "Board Outline" => Target::BoardShape,
            "Holes" => Target::None,
            name => Target::Layer(
                [
                    Layer::Copper(0),
                    Layer::Copper(2),
                    Layer::Copper(3),
                    Layer::Overlay(Side::Bottom),
                    Layer::Mechanical(1),
                ]
                .into_iter()
                .find(|l| b.stackup().layer_name(*l) == name)
                .unwrap_or_else(|| panic!("layer {name}")),
            ),
        };
    }
    let p = plan(&d, &o, &measure);
    assert!(p.left_out.is_empty() && !p.too_many, "{:?}", p.left_out);
    p
}

fn turn(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

#[test]
fn every_track_arc_and_text_of_an_exported_board_comes_back() {
    let b = board();
    let p = back(&b);
    for t in b.tracks().iter() {
        assert!(
            p.tracks
                .iter()
                .any(|q| (q.layer, q.width) == (t.layer, t.width)
                    && (q.start, q.end) == (t.start, t.end)),
            "{t:?}"
        );
    }
    for a in b.arcs().iter() {
        let full = turn(a.start_angle, a.end_angle) == 0.0;
        let close = |v: Coord, w: Coord| (v - w).abs() <= mm(0.0001);
        let same = |q: &&tr_io_dxf::PlannedArc| {
            q.layer == a.layer
                && q.width == a.width
                && close(q.center.x, a.center.x)
                && close(q.center.y, a.center.y)
                && close(q.radius, a.radius)
                && if full {
                    (q.start, q.end) == (0.0, 360.0)
                } else {
                    // the ends of the arc: within 10 nm
                    let off = |d: f64| d.to_radians() * a.radius as f64;
                    off(turn(q.start, a.start_angle)) < 1000.0
                        && off(turn(q.end, a.end_angle)) < 1000.0
                }
        };
        let flat = {
            let sweep = (a.end_angle - a.start_angle).rem_euclid(360.0).to_radians();
            !full && a.radius as f64 * (1.0 - (sweep / 2.0).cos()) < 50_000.0
        };
        if flat {
            let ends = |t: &&tr_io_dxf::PlannedTrack| {
                near(t.start, a.start_point()) && near(t.end, a.end_point())
            };
            assert!(p.tracks.iter().any(|t| ends(&t)), "{a:?}");
        } else {
            assert!(p.arcs.iter().any(|q| same(&q)), "{a:?}");
        }
    }
    for t in b.texts().iter() {
        let same = |q: &tr_io_dxf::PlannedText| {
            (q.layer, q.at, q.height) == (t.layer, t.position, t.height)
                && (q.rotation, q.mirrored) == (t.rotation, t.mirrored)
                && q.text == t.text
        };
        assert_eq!(p.texts.iter().filter(|q| same(q)).count(), 1, "{t:?}");
    }
    // nothing else than the pad (4 lines) and the region (a circle)
    let flat = b.arcs().len() - (p.arcs.len() - 1);
    assert_eq!(p.tracks.len(), b.tracks().len() + 4 + flat);
    assert_eq!(p.texts.len(), b.texts().len());
}

#[test]
fn the_board_shape_and_its_cutouts_come_back() {
    let b = board();
    let s = back(&b).shape.unwrap().unwrap();
    let same = |a: &Contour, b: &Contour| {
        let (a, b) = (a.normalised().ccw(), b.normalised().ccw());
        a.len() == b.len()
            && a.vertices.iter().all(|v| {
                b.vertices.iter().any(|w| {
                    near(v.p, w.p)
                        && match (v.arc, w.arc) {
                            (None, None) => true,
                            (Some(x), Some(y)) => {
                                (x.center - y.center).len() < 10_000.0 && x.ccw == y.ccw
                            }
                            _ => false,
                        }
                })
            })
    };
    assert!(same(&s.outline, b.outline()), "{:?}", s.outline);
    let cutouts: Vec<Contour> = b.board_cutouts().map(|(_, c)| c.clone()).collect();
    assert_eq!(s.cutouts.len(), 2);
    for c in &cutouts {
        assert!(s.cutouts.iter().any(|x| same(x, c)), "{c:?}");
    }
}
