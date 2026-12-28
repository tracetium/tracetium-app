//! A pour keeps its clearance from the box around a text on its layer (measured in RefEDA), so a board poured here has
//! no Clearance row with the text.
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, ViolationKind};
use tr_model::units::mil;
use tr_model::{
    Board, BoardBuilder, Contour, Layer, Point, PourSettings, Rect, RuleKind, Scope, Side,
};

const TOP: Layer = Layer::Copper(0);

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// A GND pour over the whole board and a text "I" 60 mil high on `layer` in it.
fn board(layer: Layer) -> (Board, tr_model::PolygonId) {
    let mut b: BoardBuilder = Board::builder(2, mil(63.0));
    let all = |m: f64| Contour::rect(Rect::new(at(m, m), at(2000.0 - m, 2000.0 - m)));
    b.outline(all(0.0));
    // a rule of the file, which makes the box of a text count
    let raw = [
        ("RULEKIND", "Clearance"),
        ("SCOPE1EXPRESSION", "All"),
        ("SCOPE2EXPRESSION", "All"),
        ("NAME", "Clearance"),
        ("ENABLED", "TRUE"),
        ("PRIORITY", "1"),
        ("UNIQUEID", "AAAAAAAA"),
        ("GAP", "10mil"),
    ];
    let raw = raw.map(|(k, v)| (k.to_string(), v.to_string()));
    b.add_rule_record(None, raw.to_vec());
    let short = RuleKind::ShortCircuit { allowed: false };
    b.add_rule("Shorts", 1, Scope::All, Scope::All, short);
    let gnd = b.net("GND");
    let keep = PourSettings {
        remove_dead_copper: false,
        ..PourSettings::default()
    };
    let pour = b.add_polygon("GND", TOP, all(50.0), Some(gnd), keep);
    let t = b.add_text(layer, at(1000.0, 1000.0), mil(60.0), "I");
    b.text_mut(t).unwrap().stroke_width = mil(6.0);
    (b.build(), pour)
}

fn rows(b: &Board) -> usize {
    let r = run_batch(
        b,
        &BatchOptions::default(),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    let kinds = [ViolationKind::Clearance, ViolationKind::Short];
    r.violations
        .iter()
        .filter(|v| kinds.contains(&v.detail))
        .count()
}

#[test]
fn a_pour_leaves_the_clearance_around_a_copper_text() {
    let holes = |layer| {
        let (b, pour) = board(layer);
        let (b, _) = tr_ui::repour(&b, Some(&[pour]));
        assert_eq!(rows(&b), 0, "{layer:?}");
        let fill = b.polygon(pour).unwrap().fill.clone().unwrap();
        assert_eq!(fill.len(), 1);
        fill[0].holes.iter().map(|h| h.bbox()).collect::<Vec<_>>()
    };
    assert!(holes(Layer::Overlay(Side::Top)).is_empty());
    let hole = holes(TOP);
    assert_eq!(hole.len(), 1);
    // the centre lines of the glyph, one line width and the clearance on every side
    let nm = tr_out::geom::nm;
    let origin = tr_out::geom::pt(at(1000.0, 1000.0));
    let laid = tr_out::font::layout("I", origin, nm(mil(60.0)), nm(mil(6.0)), 0.0, false);
    let line = laid.strokes.iter().flatten();
    let mut ink = Rect::EMPTY;
    for p in line {
        let q = Point::new(p.x * 100, p.y * 100);
        ink = ink.union(Rect::new(q, q));
    }
    let want = ink.inflate(mil(16.0));
    for (got, want) in [
        (hole[0].min.x, want.min.x),
        (hole[0].min.y, want.min.y),
        (hole[0].max.x, want.max.x),
        (hole[0].max.y, want.max.y),
    ] {
        assert!((got - want).abs() < mil(0.1), "{got} {want}");
    }
}

/// Copper poured before the text was put there is reported.
#[test]
fn a_text_put_into_poured_copper_is_reported() {
    let (b, pour) = board(Layer::Overlay(Side::Top));
    let (b, _) = tr_ui::repour(&b, Some(&[pour]));
    let mut b = BoardBuilder::from_board(b);
    let t = b.board().texts().iter().next().unwrap().id;
    b.text_mut(t).unwrap().layer = TOP;
    assert_eq!(rows(&b.build()), 2, "a Clearance and a Short-Circuit row");
}
