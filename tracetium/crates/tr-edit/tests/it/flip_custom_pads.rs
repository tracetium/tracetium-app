//! Flipping a part to the bottom side (the board editor's Flip, one undo step) takes its donut pads and its custom
//! copper / paste shapes along: each lands on the bottom layer as the exact mirror image of what it was on top, and
//! Undo puts every value back. Geometry is compared by sampling the drawn area on a 20 µm grid in world coordinates
//! (points within 5 µm of an edge are skipped), so the test does not depend on how the shape is stored.

use tr_edit::BoardEditor;
use tr_model::units::UNITS_PER_MM;
use tr_model::{
    mm, BoardBuilder, ComponentId, Contour, Expansion, Layer, ObjectId, PadId, PadShape, PadStack,
    Point, RegionId, RegionKind, Shape, Side,
};

const COPPER: u8 = 4;
const STEP: i64 = UNITS_PER_MM / 50;
const EDGE: f64 = 0.005 * UNITS_PER_MM as f64;
const TOL: i64 = UNITS_PER_MM / 1000;

/// World polygons (outer + holes, flattened) of a drawn object.
type World = Vec<Vec<(f64, f64)>>;

fn world_of_shape(s: &Shape, at: Point, rot: f64) -> World {
    std::iter::once(&s.outer)
        .chain(s.holes.iter())
        .map(|c| {
            c.flatten(TOL)
                .into_iter()
                .map(|p| {
                    let q = (p + at).rotated(at, rot);
                    (q.x as f64, q.y as f64)
                })
                .collect()
        })
        .collect()
}

fn pad_world(e: &BoardEditor, id: PadId) -> (Layer, World) {
    let p = e.board.pad(id).expect("pad");
    let PadStack::Smd { layer, shape } = &p.stack else {
        panic!("smd pad expected");
    };
    let PadShape::Custom { shape } = shape else {
        panic!("custom pad expected");
    };
    (*layer, world_of_shape(shape, p.position, p.rotation))
}

fn region_world(e: &BoardEditor, id: RegionId) -> (Layer, World) {
    let r = e.board.region(id).expect("region");
    (r.layer, world_of_shape(&r.shape, Point::ORIGIN, 0.0))
}

fn seg_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = dx * dx + dy * dy;
    let t = if l == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l).clamp(0.0, 1.0)
    };
    ((a.0 + t * dx - p.0).powi(2) + (a.1 + t * dy - p.1).powi(2)).sqrt()
}

/// Even-odd coverage; `None` when the point is too close to an edge to decide.
fn covered(w: &World, p: (f64, f64)) -> Option<bool> {
    let mut inside = false;
    for ring in w {
        for k in 0..ring.len() {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            if seg_dist(p, a, b) < EDGE {
                return None;
            }
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
                inside = !inside;
            }
        }
    }
    Some(inside)
}

/// `after` covers exactly the mirror image (about x = `axis`) of what `before` covers; returns the number of
/// covered sample points (so a test can also check the shape is not empty).
fn assert_mirror(before: &World, after: &World, axis: i64, what: &str) -> usize {
    let pts: Vec<(f64, f64)> = before.iter().flatten().copied().collect();
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for &(x, y) in &pts {
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    let pad = (0.3 * UNITS_PER_MM as f64) as i64;
    let (mut hits, mut bad) = (0usize, Vec::new());
    let mut y = y0 as i64 - pad;
    while y <= y1 as i64 + pad {
        let mut x = x0 as i64 - pad;
        while x <= x1 as i64 + pad {
            let p = (x as f64, y as f64);
            let m = ((2 * axis - x) as f64, y as f64);
            if let (Some(a), Some(b)) = (covered(before, p), covered(after, m)) {
                if a {
                    hits += 1;
                }
                if a != b && bad.len() < 5 {
                    bad.push((p, a, b));
                }
            }
            x += STEP;
        }
        y += STEP;
    }
    assert!(
        bad.is_empty(),
        "{what}: the flipped shape is not the mirror image (point, before, after): {bad:?}"
    );
    hits
}

/// An off-centre donut: outer circle r 1 mm around (0.5, 0.2), hole r 0.4 mm around (0.8, 0.2) – neither
/// symmetric about the pad's x nor y axis, so a wrong mirror shows.
fn donut() -> Shape {
    Shape {
        outer: Contour::circle(Point::mm(0.5, 0.2), mm(1.0)),
        holes: vec![Contour::circle(Point::mm(0.8, 0.2), mm(0.4))],
    }
}

/// An L (2 × 2 mm, legs 0.7 mm) at `at`, world coordinates.
fn l_shape(at: Point) -> Shape {
    Shape::new(Contour::from_points(
        [
            (0.0, 0.0),
            (2.0, 0.0),
            (2.0, 0.7),
            (0.7, 0.7),
            (0.7, 2.0),
            (0.0, 2.0),
        ]
        .map(|(x, y)| at + Point::mm(x, y)),
    ))
}

struct Part {
    e: BoardEditor,
    c: ComponentId,
    donut: PadId,
    anchor: PadId,
    /// Custom copper shape of `anchor`, owned by the part.
    copper_owned: RegionId,
    /// Custom copper shape of `anchor` that names only its pad (no component index – how a file may store it).
    copper_by_pad: RegionId,
    paste: RegionId,
}

fn part() -> Part {
    let mut b = BoardBuilder::new(COPPER, mm(1.6));
    let at = Point::mm(20.0, 15.0);
    let c = b.add_component("U1", "CUSTOM", at, 30.0, Side::Top);
    let donut = b.add_smd_pad(
        Some(c),
        "1",
        at + Point::mm(2.0, 1.0),
        Layer::Copper(0),
        PadShape::Custom { shape: donut() },
        None,
    );
    let anchor = b.add_smd_pad(
        Some(c),
        "2",
        at + Point::mm(-3.0, -1.0),
        Layer::Copper(0),
        PadShape::round(mm(0.1)),
        None,
    );
    for (id, rot) in [(donut, 30.0), (anchor, 0.0)] {
        let p = b.pad_mut(id).unwrap();
        p.rotation = rot;
        p.paste_mask = Expansion::Manual(-mm(0.05));
        p.solder_mask = Expansion::Manual(mm(0.1));
    }
    let copper_owned = b.add_region(
        Layer::Copper(0),
        l_shape(at + Point::mm(-3.5, -1.5)),
        RegionKind::Copper,
        None,
    );
    let copper_by_pad = b.add_region(
        Layer::Copper(0),
        l_shape(at + Point::mm(-6.5, -1.5)),
        RegionKind::Copper,
        None,
    );
    let paste = b.add_region(
        Layer::Paste(Side::Top),
        l_shape(at + Point::mm(-3.4, -1.4)),
        RegionKind::Copper,
        None,
    );
    for (id, comp) in [
        (copper_owned, Some(c)),
        (copper_by_pad, None),
        (paste, Some(c)),
    ] {
        let r = b.region_mut(id).unwrap();
        r.component = comp;
        if id != paste {
            r.pad = Some(anchor);
        }
    }
    Part {
        e: BoardEditor::new(b.build()),
        c,
        donut,
        anchor,
        copper_owned,
        copper_by_pad,
        paste,
    }
}

fn flip(p: &mut Part) -> i64 {
    let axis = p.e.board.component(p.c).unwrap().position.x;
    assert!(p.e.flip_by(&[ObjectId::from(p.c)], "Flip"));
    assert_eq!(p.e.board.component(p.c).unwrap().side, Side::Bottom);
    axis
}

#[test]
fn flipping_a_part_mirrors_its_donut_pad_onto_the_bottom_copper() {
    let mut p = part();
    let (l0, before) = pad_world(&p.e, p.donut);
    assert_eq!(l0, Layer::Copper(0));
    let axis = flip(&mut p);
    let (l1, after) = pad_world(&p.e, p.donut);
    assert_eq!(
        l1,
        Layer::Copper(COPPER - 1),
        "donut pad goes to the bottom copper"
    );
    let hits = assert_mirror(&before, &after, axis, "donut pad");
    assert!(hits > 1000, "donut sampled with only {hits} covered points");
    // the hole of the donut stays a hole: its centre is not covered after the flip
    let pad = p.e.board.pad(p.donut).unwrap();
    let hole_world = {
        let q = (Point::mm(0.8, 0.2) + Point::mm(22.0, 16.0)).rotated(Point::mm(22.0, 16.0), 30.0);
        q.mirrored_x(axis)
    };
    assert_eq!(
        covered(&after, (hole_world.x as f64, hole_world.y as f64)),
        Some(false),
        "the donut hole is still open after the flip"
    );
    // mask / paste settings travel with the pad
    assert_eq!(pad.paste_mask, Expansion::Manual(-mm(0.05)));
    assert_eq!(pad.solder_mask, Expansion::Manual(mm(0.1)));
}

#[test]
fn flipping_a_part_mirrors_its_custom_copper_shape_owned_by_the_part() {
    let mut p = part();
    let (_, before) = region_world(&p.e, p.copper_owned);
    let axis = flip(&mut p);
    let (l1, after) = region_world(&p.e, p.copper_owned);
    assert_eq!(l1, Layer::Copper(COPPER - 1));
    assert_eq!(
        p.e.board.region(p.copper_owned).unwrap().pad,
        Some(p.anchor)
    );
    assert!(assert_mirror(&before, &after, axis, "custom copper shape") > 1000);
}

#[test]
fn flipping_a_part_mirrors_a_custom_copper_shape_that_names_only_its_pad() {
    let mut p = part();
    let (_, before) = region_world(&p.e, p.copper_by_pad);
    let axis = flip(&mut p);
    let (l1, after) = region_world(&p.e, p.copper_by_pad);
    assert_eq!(
        l1,
        Layer::Copper(COPPER - 1),
        "the custom shape of a flipped pad stays on the pad's layer"
    );
    assert!(assert_mirror(&before, &after, axis, "custom copper shape (pad link only)") > 1000);
}

#[test]
fn flipping_a_part_mirrors_its_custom_paste_shape_onto_the_bottom_paste() {
    let mut p = part();
    let (_, before) = region_world(&p.e, p.paste);
    let axis = flip(&mut p);
    let (l1, after) = region_world(&p.e, p.paste);
    assert_eq!(
        l1,
        Layer::Paste(Side::Bottom),
        "paste shape goes to the bottom paste"
    );
    assert!(assert_mirror(&before, &after, axis, "custom paste shape") > 1000);
}

#[test]
fn undo_of_the_flip_restores_pads_and_shapes() {
    let mut p = part();
    let board0 = p.e.board.clone();
    flip(&mut p);
    assert_ne!(p.e.board.pad(p.donut), board0.pad(p.donut));
    assert!(p.e.undo());
    for id in [p.donut, p.anchor] {
        assert_eq!(p.e.board.pad(id), board0.pad(id), "pad {id:?} after undo");
    }
    for id in [p.copper_owned, p.copper_by_pad, p.paste] {
        assert_eq!(
            p.e.board.region(id),
            board0.region(id),
            "region {id:?} after undo"
        );
    }
    assert_eq!(p.e.board.component(p.c), board0.component(p.c));
}
