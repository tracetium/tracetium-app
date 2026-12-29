//! Texts on copper layers in the Clearance, Short-Circuit and Un-Routed Net checks: RefEDA takes the box around the
//! text (measured), which reaches one full line width beyond the centre lines.
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use tr_check::copper_text::BoardTexts;
use tr_check::{run_batch, BatchOptions, OnlineState, Violation, ViolationKind};
use tr_geom::model::TextCopper;
use tr_model::units::mil;
use tr_model::{
    Board, BoardBuilder, Contour, Layer, Point, Rect, RuleKind, RuleType, Scope, TextId,
};

const TOP: Layer = Layer::Copper(0);
const LINE: f64 = 6.0;

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn empty() -> BoardBuilder {
    let mut b = Board::builder(2, mil(63.0));
    let far = at(2000.0, 2000.0);
    b.outline(Contour::rect(Rect::new(Point::ORIGIN, far)));
    let short = RuleKind::ShortCircuit { allowed: false };
    b.add_rule("Shorts", 1, Scope::All, Scope::All, short);
    b
}

/// [`empty`] with a Clearance rule of 10 mil as a file of RefEDA stores it.
fn board() -> BoardBuilder {
    let mut b = empty();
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
    b
}

/// A text whose leftmost centre line is at `x`.
fn text(b: &mut BoardBuilder, layer: Layer, s: &str, x: f64) -> TextId {
    let nm = tr_out::geom::nm;
    let origin = tr_out::geom::pt(at(0.0, 1000.0));
    let laid = tr_out::font::layout(s, origin, nm(mil(60.0)), nm(mil(LINE)), 0.0, false);
    let left = laid.strokes.iter().flatten().map(|p| p.x).min().unwrap();
    let t = b.add_text(layer, at(0.0, 1000.0), mil(60.0), s);
    let text = b.text_mut(t).unwrap();
    text.stroke_width = mil(LINE);
    text.position.x = mil(x) - left * 100;
    t
}

/// A 10 mil track past the text, whose right edge is at `x`.
fn track(b: &mut BoardBuilder, x: f64) {
    let net = b.net("SIG");
    let x = x - 5.0;
    b.add_track(TOP, at(x, 900.0), at(x, 1200.0), mil(10.0), Some(net));
}

fn rows(v: Vec<Violation>) -> Vec<(ViolationKind, String, Option<i64>)> {
    let mut v: Vec<_> = v
        .into_iter()
        .map(|v| (v.detail, v.message, v.actual))
        .collect();
    v.sort_by(|a, b| a.1.cmp(&b.1));
    v
}

fn types() -> BTreeSet<RuleType> {
    [RuleType::Clearance, RuleType::ShortCircuit].into()
}

fn batch(b: &Board, types: BTreeSet<RuleType>) -> Vec<(ViolationKind, String, Option<i64>)> {
    let o = BatchOptions {
        types,
        ..BatchOptions::default()
    };
    rows(run_batch(b, &o, &AtomicBool::new(false), &mut |_| {}).violations)
}

#[test]
fn copper_keeps_its_clearance_from_the_box_around_a_text() {
    for (gap, n) in [(9.5, 1), (10.0, 0), (12.0, 0)] {
        let mut b = board();
        track(&mut b, 500.0);
        text(&mut b, TOP, "I", 500.0 + gap + LINE);
        let b = b.build();
        let v = batch(&b, types());
        assert_eq!(v.len(), n, "{gap}: {v:?}");
        assert!(v
            .iter()
            .all(|v| v.0 == ViolationKind::Clearance && (v.2.unwrap() - mil(gap)).abs() < 100));
        assert_eq!(rows(OnlineState::new(&b, &types()).violations()), v);
    }
}

/// Measured: a text has no net, so copper without a net and another text may cross it.
#[test]
fn a_text_and_copper_without_a_net_may_touch() {
    let mut b = board();
    text(&mut b, TOP, "HELLO", 500.0);
    text(&mut b, TOP, "OTHER", 520.0);
    b.add_track(TOP, at(520.0, 900.0), at(520.0, 1200.0), mil(10.0), None);
    let b = b.build();
    assert_eq!(batch(&b, types()), []);
    assert!(OnlineState::new(&b, &types()).violations().is_empty());
}

/// Without a rule record of RefEDA the ink itself counts: half a line width beyond the centre lines.
#[test]
fn a_board_of_another_format_counts_the_ink() {
    for (gap, n) in [(9.5, 1), (10.5, 0)] {
        let mut b = empty();
        let rule = RuleKind::Clearance { gap: mil(10.0) };
        b.add_rule("Clearance", 1, Scope::All, Scope::All, rule);
        track(&mut b, 500.0);
        text(&mut b, TOP, "I", 500.0 + gap + LINE / 2.0);
        assert_eq!(batch(&b.build(), types()).len(), n, "{gap}");
    }
}

#[test]
fn a_text_across_a_track_is_a_short_and_follows_edits() {
    let mut b = board();
    track(&mut b, 520.0);
    let t = text(&mut b, TOP, "HELLO", 500.0);
    b.take_changes();
    let first = b.board().clone();
    let v = batch(&first, types());
    let kinds: Vec<ViolationKind> = v.iter().map(|v| v.0).collect();
    assert_eq!(kinds, [ViolationKind::Clearance, ViolationKind::Short]);
    let mut online = OnlineState::new(&first, &types());
    assert_eq!(rows(online.violations()), v);
    // away from the track, back, hidden, and onto the silkscreen
    let steps: [&dyn Fn(&mut BoardBuilder); 5] = [
        &|b| b.text_mut(t).unwrap().position.x += mil(200.0),
        &|b| b.text_mut(t).unwrap().position.x -= mil(200.0),
        &|b| b.text_mut(t).unwrap().hidden = true,
        &|b| b.text_mut(t).unwrap().hidden = false,
        &|b| b.text_mut(t).unwrap().layer = Layer::Overlay(tr_model::Side::Top),
    ];
    for (step, n) in steps.iter().zip([0, 2, 0, 2, 0]) {
        step(&mut b);
        let changes = b.take_changes();
        online.update(b.board(), Some(&changes), &types());
        let v = batch(b.board(), types());
        assert_eq!(v.len(), n);
        assert_eq!(rows(online.violations()), v);
    }
}

/// The text of a part shows its comment and designator: a new one is as wide as it is written.
#[test]
fn a_text_that_shows_the_comment_of_its_part_follows_it() {
    let mut b = board();
    track(&mut b, 540.0);
    let part = b.add_component("I", "0603", at(500.0, 1000.0), 0.0, tr_model::Side::Top);
    b.component_mut(part).unwrap().comment = "I".into();
    let t = text(&mut b, TOP, "I", 500.0);
    b.text_mut(t).unwrap().component = Some(part);
    for shown in [".Comment", ".Designator"] {
        b.text_mut(t).unwrap().text = shown.into();
        b.take_changes();
        let mut online = OnlineState::new(b.board(), &types());
        assert_eq!(batch(b.board(), types()), [], "{shown}");
        for (value, n) in [("LONG TEXT", 2), ("I", 0)] {
            let part = b.component_mut(part).unwrap();
            match shown {
                ".Comment" => part.comment = value.into(),
                _ => part.designator = value.into(),
            }
            let changes = b.take_changes();
            online.update(b.board(), Some(&changes), &types());
            let v = batch(b.board(), types());
            assert_eq!(v.len(), n, "{shown} {value}");
            assert_eq!(rows(online.violations()), v, "{shown} {value}");
        }
    }
}

/// A rule added in the program to a board of another format does not turn its texts into boxes.
#[test]
fn a_rule_added_to_a_board_of_another_format_changes_no_text() {
    let mut b = board();
    assert_eq!(BoardTexts::of(b.board()).copper, TextCopper::Box);
    let raw = [("RULEKIND", "Width"), ("NAME", "Width")];
    let raw = raw.map(|(k, v)| (k.to_string(), v.to_string()));
    b.add_rule_record(None, raw.to_vec());
    assert_eq!(BoardTexts::of(b.board()).copper, TextCopper::Glyphs);
}

/// The box is wider than the ink, so it is no proof that the pieces of a net are joined.
#[test]
fn a_text_does_not_join_the_pieces_of_a_net() {
    let mut b = board();
    track(&mut b, 510.0);
    track(&mut b, 560.0);
    let open = |b: &Board| batch(b, [RuleType::UnRoutedNet, RuleType::ShortCircuit].into());
    let kinds = |v: Vec<(ViolationKind, String, Option<i64>)>| -> Vec<ViolationKind> {
        v.into_iter().map(|v| v.0).collect()
    };
    assert_eq!(kinds(open(b.board())), [ViolationKind::UnroutedNet]);
    text(&mut b, TOP, "HELLO", 480.0);
    let got = kinds(open(b.board()));
    let shorts = [ViolationKind::Short, ViolationKind::Short];
    assert_eq!(
        got,
        [shorts.as_slice(), &[ViolationKind::UnroutedNet]].concat()
    );
}

/// A rule for the copper of one part also holds for the text of that part (review 295 r1-1).
#[test]
fn a_rule_for_a_part_holds_for_its_text() {
    let mut b = empty();
    for (scope, gap, priority, id) in [
        ("InComponent('R1')", "20mil", "1", "AAAAAAAA"),
        ("All", "10mil", "2", "BBBBBBBB"),
    ] {
        let raw = [
            ("RULEKIND", "Clearance"),
            ("SCOPE1EXPRESSION", scope),
            ("SCOPE2EXPRESSION", "All"),
            ("NAME", id),
            ("ENABLED", "TRUE"),
            ("PRIORITY", priority),
            ("UNIQUEID", id),
            ("GAP", gap),
        ];
        b.add_rule_record(
            None,
            raw.map(|(k, v)| (k.to_string(), v.to_string())).to_vec(),
        );
    }
    track(&mut b, 500.0);
    let part = b.add_component("R1", "0603", at(800.0, 1000.0), 0.0, tr_model::Side::Top);
    let t = text(&mut b, TOP, "I", 500.0 + 15.0 + LINE);
    let mut online = OnlineState::new(b.board(), &types());
    assert_eq!(batch(b.board(), types()), []);
    b.text_mut(t).unwrap().component = Some(part);
    let changes = b.take_changes();
    online.update(b.board(), Some(&changes), &types());
    let v = batch(b.board(), types());
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(
        v[0].0 == ViolationKind::Clearance && (v[0].2.unwrap() - mil(15.0)).abs() < 100,
        "{v:?}"
    );
    assert_eq!(rows(online.violations()), v);
}
