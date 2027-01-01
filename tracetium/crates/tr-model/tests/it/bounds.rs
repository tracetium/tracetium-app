//! The range a check computes in (QUEUE Q-434).
use tr_model::bounds::{clamp, fits, reachable, LIMIT, REACH};
use tr_model::units::UNITS_PER_MM as MM;
use tr_model::{
    mm, ArcEdge, Board, BoardBuilder, Contour, CopperKind, Layer, ObjectId, Point, PourSettings,
    Rect, RuleKind, Scope, Side, StackEntry,
};

const TOP: Layer = Layer::Copper(0);

fn board() -> BoardBuilder {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::new(mm(50.0), mm(40.0))));
    b.add_track(TOP, Point::ORIGIN, Point::new(mm(1.0), 0), mm(0.2), None);
    b
}

#[test]
fn every_length_and_float_of_a_value_is_looked_at() {
    assert!(fits(&(LIMIT, -LIMIT, 1.5, "text", Some(u64::MAX))));
    for v in [LIMIT + 1, -LIMIT - 1, i64::MIN, i64::MAX] {
        assert!(!fits(&v), "{v}");
        assert!(!fits(&vec![(0i64, Some([0, v]))]), "{v}");
        assert_eq!(clamp(v), LIMIT * v.signum());
    }
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(!fits(&[Some(v)]), "{v}");
    }
}

#[test]
fn a_sound_board_is_lent_and_not_copied() {
    let b = board().build();
    let (c, said) = b.bounded();
    assert!(matches!(c, std::borrow::Cow::Borrowed(_)));
    assert!(said.is_empty());
}

/// Exactly up to the limit an object is kept, one unit further it is left out, with its own width counted. Plane
/// layers need the polygon engine: there the limit is its reach.
#[test]
fn the_reach_counts_the_copper_and_not_only_the_place() {
    let w = mm(0.2);
    let edges = [(LIMIT, false), (REACH, true)];
    for (planes, x, kept) in edges.into_iter().flat_map(|(max, planes)| {
        [
            (planes, max - w / 2, true),
            (planes, max - w / 2 + 1, false),
        ]
    }) {
        for x in [x, -x] {
            let mut b = board();
            if planes {
                let mut st = b.board().stackup().clone();
                if let Some(StackEntry::Copper { kind, .. }) = st.entries.last_mut() {
                    *kind = CopperKind::Plane;
                }
                b.stackup(st);
            }
            let t = b.add_track(TOP, Point::ORIGIN, Point::new(x, 0), w, None);
            let b = b.build();
            let (c, said) = b.bounded();
            assert_eq!(c.track(t).is_some(), kept, "{x}");
            assert_eq!(said.is_empty(), kept, "{x}");
            let why = said.iter().any(|s| s.contains("plane layers"));
            assert_eq!(why, planes && !kept, "{said:?}");
            assert_eq!(b.object_fits(ObjectId(t.0)), kept, "{x}");
            assert_eq!(c.tracks().iter().count(), 1 + usize::from(kept));
        }
    }
    assert!(reachable(Rect::EMPTY));
}

/// A flat arc has its centre far outside the board; its copper is on it.
#[test]
fn a_flat_arc_with_a_far_centre_is_kept() {
    let r = mm(6_250.0);
    let mut b = board();
    let flat = b.add_arc(TOP, Point::new(0, -r), r, 89.9, 90.1, mm(0.2), None);
    // the same as an edge of the board
    let mut outline = b.board().outline().clone();
    outline.vertices[0].arc = Some(ArcEdge {
        center: Point::new(mm(25.0), r),
        ccw: true,
    });
    b.outline(outline.clone());
    // the same circle whole reaches 12 m down
    let whole = b.add_arc(TOP, Point::new(0, -r), r, 0.0, 360.0, mm(0.2), None);
    let b = b.build();
    let (c, said) = b.bounded();
    assert!(c.arc(flat).is_some());
    assert!(c.arc(whole).is_none());
    assert_eq!(*c.outline(), outline);
    assert_eq!(
        said,
        ["1 arc(s) left out – a place, size or angle is outside the coordinate range"]
    );
}

/// A long note of many lines is not taken for an object as long as all its characters in one line.
#[test]
fn a_long_note_is_kept() {
    let mut b = board();
    let note = vec!["a line of a note on the board"; 100].join("\n");
    let t = b.add_text(Layer::Overlay(Side::Top), Point::ORIGIN, mm(2.0), &note);
    let b = b.build();
    assert!(b.bounded().0.texts().iter().any(|x| x.id == t));
}

#[test]
fn a_rule_limit_is_held_and_the_rule_named() {
    let mut b = board();
    let gap = |k: &RuleKind| match k {
        RuleKind::Clearance { gap } => Some(*gap),
        _ => None,
    };
    let far = RuleKind::Clearance { gap: i64::MAX };
    let id = b.add_rule("Clearance", 1, Scope::All, Scope::All, far);
    let b = b.build();
    let (c, said) = b.bounded();
    let held = c.rules().iter().find(|r| r.id == id).unwrap();
    assert_eq!(gap(&held.kind), Some(mm(100.0)));
    assert_eq!(said.len(), 1);
    assert!(said[0].starts_with("Rule Clearance: "), "{said:?}");
}

/// A damaged pour setting is held and named; the pour, its outline and its copper stay.
#[test]
fn a_damaged_pour_setting_is_held_and_the_pour_kept() {
    for v in [i64::MIN, i64::MAX, LIMIT + 1] {
        let mut b = board();
        let ring = Contour::from_points([Point::ORIGIN, Point::new(MM, 0), Point::new(0, MM)]);
        let settings = PourSettings {
            arc_tolerance: v,
            min_neck: v,
            clearance: Some(v),
            ..PourSettings::default()
        };
        let id = b.add_polygon("GND", TOP, ring.clone(), None, settings);
        let b = b.build();
        assert!(!b.object_fits(ObjectId(id.0)));
        let (c, said) = b.bounded();
        let p = c.polygons().get(id).unwrap();
        let held = MM * 100 * v.signum();
        assert_eq!(p.outline, ring);
        assert_eq!(
            (p.settings.arc_tolerance, p.settings.min_neck),
            (held, held)
        );
        assert_eq!(p.settings.clearance, Some(held));
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("Polygon GND: "), "{said:?}");
    }
}

/// A negative size of a damaged file must not shrink the box of an object until it seems to lie in the range.
#[test]
fn a_negative_size_does_not_hide_an_object_out_of_reach() {
    let far = Point::new(REACH + MM, 0);
    for size in [-MM, -REACH, -LIMIT] {
        let mut b = board();
        let track = b.add_track(TOP, far, Point::new(0, REACH + MM), size, None);
        let arc = b.add_arc(TOP, far, 10 * MM, 0.0, 359.0, size, None);
        let turned = b.add_arc(TOP, far, size, 0.0, 90.0, MM, None);
        let via = b.add_via(far, size, size, None);
        let shape = tr_model::PadShape::rect(size, size);
        let pad = b.add_smd_pad(None, "1", far, TOP, shape, None);
        let near = b.add_track(TOP, Point::ORIGIN, Point::new(MM, 0), size, None);
        let b = b.build();
        let (c, said) = b.within_reach();
        assert!(c.track(track).is_none(), "{size}");
        assert!(c.arc(arc).is_none() && c.arc(turned).is_none(), "{size}");
        assert!(c.via(via).is_none() && c.pad(pad).is_none(), "{size}");
        assert!(c.track(near).is_some(), "{size}");
        assert_eq!(said.len(), 4, "{said:?}");
    }
}

/// The box of an arc with any numbers: no overflow.
#[test]
fn the_box_of_an_arc_of_a_damaged_file_does_not_overflow() {
    let ends = [i64::MIN, -LIMIT, 0, LIMIT, i64::MAX];
    for c in ends {
        for r in ends {
            for w in ends {
                for sweep in [
                    (0.0, 360.0),
                    (30.0, 10.0),
                    (f64::NAN, 90.0),
                    (0.0, f64::INFINITY),
                ] {
                    let mut b = board();
                    let id = b.add_arc(TOP, Point::new(c, c), r, sweep.0, sweep.1, w, None);
                    let b = b.build();
                    let a = b.arc(id).unwrap();
                    assert!(!a.drawn_bbox().is_empty());
                }
            }
        }
    }
}
