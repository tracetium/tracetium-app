//! A pad whose copper stands beside its hole, in the manufacturing files. The centres of the copper were measured in
//! the Gerber files of the reference tool (mil, against the hole): copper, solder mask and paste stand at the hole +
//! the shift turned by the angle of the pad; the hole and the opening around it on an inner plane stay where the pad
//! is.
use tr_model::units::{mil, mm};
use tr_model::{
    Board, CopperKind, Hole, Layer, PadShape, PadShapeKind, Point, Rect, Side, StackEntry, Stackup,
};
use tr_out::geom::Pt;
use tr_out::gerber::Prim;
use tr_out::image::{layer_image, OutLayer};

type Mils = (f64, f64);

/// (shift, angle, centre of the copper)
const MEASURED: [(Mils, f64, Mils); 11] = [
    ((15.0, 7.0), 0.0, (15.0, 7.0)),
    ((-12.0, 9.0), 0.0, (-12.0, 9.0)),
    ((11.0, -6.0), 0.0, (11.0, -6.0)),
    ((-13.0, -8.0), 0.0, (-13.0, -8.0)),
    ((15.0, 7.0), 30.0, (9.49, 13.56)),
    ((-12.0, 9.0), 30.0, (-14.89, 1.80)),
    ((15.0, 7.0), 90.0, (-7.0, 15.0)),
    ((6.0, -11.0), 30.0, (10.70, -6.53)),
    // flipped: y of the shift turned round, angle 180° − θ
    ((15.0, -7.0), 180.0, (-15.0, 7.0)),
    ((15.0, -7.0), 150.0, (-9.49, 13.56)),
    ((-12.0, -9.0), 150.0, (14.89, 1.80)),
];

fn at(k: usize) -> Point {
    Point::new(mil(500.0 + 300.0 * k as f64), mil(500.0))
}

/// Pad k has the shift and the angle of row k; `smd` pads lie on the top, the others have a hole.
fn board(smd: bool) -> Board {
    let mut b = Board::builder(4, mm(1.6));
    let mut st = Stackup::simple(4, mm(1.6));
    if let StackEntry::Copper {
        kind, plane_net, ..
    } = &mut st.entries[2]
    {
        *kind = CopperKind::Plane;
        *plane_net = Some("GND".into());
    }
    b.stackup(st);
    b.outline_rect(Rect::new(
        Point::ORIGIN,
        Point::new(mil(4500.0), mil(1000.0)),
    ));
    b.net("GND");
    let sig = b.net("SIG");
    for (k, ((x, y), angle, _)) in MEASURED.into_iter().enumerate() {
        let shape = PadShape::Simple {
            kind: PadShapeKind::Rect,
            size_x: mil(100.0),
            size_y: mil(60.0),
            offset: Point::new(mil(x), mil(y)),
        };
        let name = k.to_string();
        let id = if smd {
            b.add_smd_pad(None, &name, at(k), Layer::Copper(0), shape, Some(sig))
        } else {
            let hole = Hole::round(mil(24.0), true);
            b.add_th_pad(None, &name, at(k), shape, hole, Some(sig))
        };
        b.pad_mut(id).unwrap().rotation = angle;
    }
    b.build()
}

fn flashes(b: &Board, layer: OutLayer) -> Vec<Pt> {
    let image = layer_image(b, layer);
    let of = |p: &Prim| match p {
        Prim::Flash { at, .. } => Some(*at),
        _ => None,
    };
    image.prims.iter().filter_map(of).collect()
}

/// Every flash of `layer` stands at `want` against its hole, to the 0.01 mil of the measurement.
fn assert_at(b: &Board, layer: OutLayer, want: impl Fn(usize) -> Mils) {
    let got = flashes(b, layer);
    assert_eq!(got.len(), MEASURED.len(), "{layer:?}");
    for (k, p) in got.iter().enumerate() {
        let hole = at(k);
        let (x, y) = want(k);
        let off = |got: i64, hole: i64, want: f64| (got - tr_out::geom::nm(hole + mil(want))).abs();
        assert!(
            off(p.x, hole.x, x) <= 260 && off(p.y, hole.y, y) <= 260,
            "{layer:?} row {k}: {p:?}, hole {hole:?}, copper {x} / {y}"
        );
    }
}

#[test]
fn copper_mask_and_paste_stand_where_the_reference_tool_puts_them() {
    let copper = |k: usize| MEASURED[k].2;
    let b = board(false);
    for l in [0, 2, 3] {
        assert_at(&b, OutLayer::Copper(l), copper);
    }
    for side in [Side::Top, Side::Bottom] {
        assert_at(&b, OutLayer::Mask(side), copper);
    }
    let b = board(true);
    assert_at(&b, OutLayer::Copper(0), copper);
    assert_at(&b, OutLayer::Mask(Side::Top), copper);
    assert_at(&b, OutLayer::Paste(Side::Top), copper);
}

#[test]
fn the_hole_and_its_opening_on_a_plane_stay_at_the_pad() {
    let b = board(false);
    assert!(tr_out::plane::plane_net(&b, 1).is_some());
    assert_at(&b, OutLayer::Copper(1), |_| (0.0, 0.0));
    let set = tr_out::fabrication_set(&b, &Default::default());
    let drill = set.iter().find(|f| f.name == "drill_pth.drl").unwrap();
    let text = String::from_utf8_lossy(&drill.bytes).into_owned();
    let holes: Vec<(f64, f64)> = text
        .lines()
        .filter_map(|l| l.strip_prefix('X')?.split_once('Y'))
        .map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap()))
        .collect();
    assert_eq!(holes.len(), MEASURED.len());
    for (k, (x, y)) in holes.into_iter().enumerate() {
        let want = (0.0254 * (500.0 + 300.0 * k as f64), 12.7);
        assert!(
            (x - want.0).abs() < 1e-6 && (y - want.1).abs() < 1e-6,
            "{k}"
        );
    }
}

/// The stored outline of a pad (a chamfered rectangle, a drawn shape) already holds the shift, measured on a pad turned
/// by 30°: copper is made from the outline as it is, the shift of the pad is not added again.
#[test]
fn a_stored_outline_is_not_shifted_again() {
    let mut b = tr_model::BoardBuilder::from_board(board(true));
    let outline = Rect::new(Point::mil(480.0, 490.0), Point::mil(560.0, 540.0));
    let first = b.board().pads().iter().next().unwrap().id;
    let shape = tr_model::Shape::new(tr_model::Contour::rect(outline));
    let copper = tr_model::RegionKind::Copper;
    let r = b.add_region(Layer::Copper(0), shape, copper, None);
    b.region_mut(r).unwrap().pad = Some(first);
    let b = b.build();
    let mut want = [
        (outline.min.x, outline.min.y),
        (outline.min.x, outline.max.y),
        (outline.max.x, outline.min.y),
        (outline.max.x, outline.max.y),
    ]
    .map(|(x, y)| tr_out::geom::pt(Point::new(x, y)));
    want.sort_unstable_by_key(|p| (p.x, p.y));
    let image = layer_image(&b, OutLayer::Copper(0));
    assert_eq!(image.apertures.outlines.len(), 1, "one drawn pad");
    let foot = tr_out::geom::pt(at(0));
    let mut copper: Vec<Pt> = image.apertures.outlines[0][0]
        .iter()
        .map(|p| *p + foot)
        .collect();
    copper.sort_unstable_by_key(|p| (p.x, p.y));
    assert_eq!(copper, want);
    assert_eq!(flashes(&b, OutLayer::Copper(0))[0], foot);
}
