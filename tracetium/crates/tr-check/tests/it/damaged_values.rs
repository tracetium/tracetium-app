//! Places, sizes and limits of a damaged file (QUEUE Q-434): the checks neither panic nor hang, leave out what cannot
//! be used, say so, and find the same in the rest of the board.
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::online::OnlineState;
use tr_check::{run_batch, BatchOptions, BatchResult};
use tr_model::bounds::{LIMIT, REACH};
use tr_model::{
    Board, BoardBuilder, Contour, Hole, Layer, PadShape, Point, PourSettings, RegionKind, RuleKind,
    RuleType, Shape,
};

const TOP: Layer = Layer::Copper(0);
/// Beyond the range: the ends of `i64` (what a huge or infinite number of a text file becomes) and the first value.
const BEYOND: [i64; 4] = [i64::MIN, i64::MAX, LIMIT + 1, -LIMIT - 1];

fn all() -> BatchOptions {
    BatchOptions {
        starved_thermals: Some(50),
        dead_copper: Some(0.0),
        broken_planes: true,
        ..BatchOptions::default()
    }
}

fn batch(b: &Board) -> BatchResult {
    run_batch(b, &all(), &AtomicBool::new(false), &mut |_| {})
}

fn messages(r: &BatchResult) -> Vec<String> {
    r.violations.iter().map(|v| v.message.clone()).collect()
}

type Add = fn(&mut BoardBuilder, Point, i64);

/// One object of every kind at `at` with the size `v`.
const KINDS: [(&str, Add); 9] = [
    ("pad", |b, at, v| {
        let n = b.net("X");
        b.add_smd_pad(None, "1", at, TOP, PadShape::rect(v, v), Some(n));
    }),
    ("pad", |b, at, v| {
        let n = b.net("X");
        b.add_th_pad(
            None,
            "1",
            at,
            PadShape::round(v),
            Hole::round(v, true),
            Some(n),
        );
    }),
    ("track", |b, at, v| {
        let n = b.net("X");
        b.add_track(TOP, Point::ORIGIN, at, v, Some(n));
    }),
    ("arc", |b, at, v| {
        let n = b.net("X");
        b.add_arc(TOP, at, v, 0.0, 90.0, 200 * UM, Some(n));
    }),
    ("via", |b, at, v| {
        let n = b.net("X");
        b.add_via(at, v, v, Some(n));
    }),
    ("fill", |b, at, v| {
        let n = b.net("X");
        b.add_fill(TOP, at, Point::new(v, v), 0.0, Some(n));
    }),
    ("region", |b, at, v| {
        let n = b.net("X");
        let ring = [at, Point::new(v, 0), Point::new(0, v)];
        let s = Shape::new(Contour::from_points(ring));
        b.add_region(TOP, s, RegionKind::Copper, Some(n));
    }),
    ("polygon", |b, at, v| {
        let n = b.net("X");
        let ring = [at, Point::new(v, 0), Point::new(0, v)];
        let settings = PourSettings {
            arc_tolerance: v,
            clearance: Some(v),
            ..PourSettings::default()
        };
        b.add_polygon("P", TOP, Contour::from_points(ring), Some(n), settings);
    }),
    ("text", |b, at, v| {
        b.add_text(Layer::Overlay(tr_model::Side::Top), at, v, "T");
    }),
];

#[test]
fn an_object_beyond_the_range_is_left_out_and_said_and_changes_nothing_else() {
    let sound = batch(&clean_board());
    for (kind, add) in KINDS {
        for v in BEYOND {
            let mut b = BoardBuilder::from_board(clean_board());
            add(&mut b, Point::new(v, v), v);
            let b = b.build();
            let r = batch(&b);
            assert_eq!(messages(&r), messages(&sound), "{kind} {v}");
            let said = format!("1 {kind}(s) left out – a place, size or angle is outside");
            assert!(
                r.warnings.iter().any(|w| w.starts_with(&said)),
                "{kind} {v}: {:?}",
                r.warnings
            );
        }
    }
}

/// As far out and as large as an object is still computed with.
#[test]
fn objects_at_the_ends_of_the_usable_range_do_not_overflow() {
    for (kind, add) in KINDS {
        for sign in [1, -1] {
            let mut b = BoardBuilder::from_board(clean_board());
            let v = sign * REACH / 2;
            // the second corner or the length of a text goes as far again
            add(&mut b, Point::new(v, v), REACH / 10);
            let r = batch(&b.build());
            assert!(
                !r.warnings.iter().any(|w| w.contains("left out")),
                "{kind}: {:?}",
                r.warnings
            );
        }
    }
}

#[test]
fn an_angle_that_is_no_number_is_left_out() {
    let mut b = BoardBuilder::from_board(clean_board());
    let n = b.net("X");
    b.add_arc(TOP, p(5_000, 5_000), MM, f64::NAN, 90.0, 200 * UM, Some(n));
    let r = batch(&b.build());
    assert!(r
        .warnings
        .iter()
        .any(|w| w.starts_with("1 arc(s) left out")));
}

/// Every integer of a rule limit replaced by `v`.
fn with_limits(kind: &RuleKind, v: i64) -> Option<RuleKind> {
    fn walk(x: &mut serde_json::Value, v: i64) {
        match x {
            serde_json::Value::Number(n) if n.is_i64() => *x = v.into(),
            serde_json::Value::Array(a) => a.iter_mut().for_each(|x| walk(x, v)),
            serde_json::Value::Object(o) => o.values_mut().for_each(|x| walk(x, v)),
            _ => {}
        }
    }
    let mut j = serde_json::to_value(kind).ok()?;
    walk(&mut j, v);
    // a kind that counts something in a narrower number has no such value
    serde_json::from_value(j).ok()
}

#[test]
fn a_rule_limit_beyond_the_range_is_held_within_it_and_said() {
    let sound = clean_board();
    let rules: Vec<_> = sound
        .rules()
        .iter()
        .map(|r| (r.id, r.name.clone()))
        .collect();
    let mut tried = 0;
    for (id, name) in rules {
        for v in BEYOND {
            let mut b = BoardBuilder::from_board(sound.clone());
            let r = b.rule_mut(id).unwrap();
            let Some(kind) = with_limits(&r.kind, v) else {
                continue;
            };
            if kind == r.kind {
                continue;
            }
            r.kind = kind;
            let b = b.build();
            let r = batch(&b);
            // a rule without a length (an angle, a percentage) has nothing to hold
            let (_, said) = b.bounded();
            assert!(said.iter().all(|w| r.warnings.contains(w)), "{name} {v}");
            tried += usize::from(!said.is_empty());
        }
    }
    assert!(tried >= 60, "{tried}");
}

#[test]
fn a_damaged_outline_stack_component_and_origin_are_said() {
    let mut b = BoardBuilder::from_board(clean_board());
    let far = Point::new(i64::MAX, i64::MIN);
    b.outline(Contour::from_points([Point::ORIGIN, far, p(1, 1)]));
    b.add_cutout(Contour::from_points([Point::ORIGIN, far, p(1, 1)]));
    let c = b.board().components().iter().next().unwrap().id;
    let c = b.component_mut(c).unwrap();
    (c.position, c.height) = (far, i64::MAX);
    let mut st = b.board().stackup().clone();
    for e in &mut st.entries {
        match e {
            tr_model::StackEntry::Copper { thickness, .. }
            | tr_model::StackEntry::Dielectric { thickness, .. } => *thickness = i64::MAX,
        }
    }
    b.stackup(st);
    let b = b.build();
    let r = batch(&b);
    for what in [
        "Board outline",
        "Board cut-out",
        "Component R1",
        "Layer stack",
    ] {
        assert!(
            r.warnings.iter().any(|w| w.starts_with(what)),
            "{what}: {:?}",
            r.warnings
        );
    }
    let from = tr_check::dfm::span_depth(b.stackup(), 0, 1);
    assert_eq!(from, i64::MAX);
}

#[test]
fn the_online_check_and_the_dfm_check_take_the_same_board() {
    let types: std::collections::BTreeSet<RuleType> = tr_check::online::online_types().collect();
    let sound = OnlineState::new(&clean_board(), &types).violations().len();
    for (kind, add) in KINDS {
        let mut b = BoardBuilder::from_board(clean_board());
        let mut s = OnlineState::new(b.board(), &types);
        b.take_changes();
        add(&mut b, Point::new(i64::MAX, i64::MIN), i64::MAX);
        let changes = b.take_changes();
        s.update(b.board(), Some(&changes), &types);
        assert_eq!(s.violations().len(), sound, "{kind}");
        assert_eq!(
            s.last_rebuild(),
            Some("an object of the board is outside the coordinate range")
        );
        // the damaged object removed: the state follows
        let id = changes
            .iter()
            .find_map(|c| match c {
                tr_model::Change::Added(id, k) if *k != tr_model::ObjKind::Net => Some(*id),
                _ => None,
            })
            .unwrap();
        b.remove(id);
        let changes = b.take_changes();
        s.update(b.board(), Some(&changes), &types);
        assert_eq!(s.violations().len(), sound, "{kind}");
        s.update(b.board(), Some(&[]), &types);
        assert_eq!(s.last_rebuild(), None, "{kind}");

        let mut b = BoardBuilder::from_board(clean_board());
        add(&mut b, Point::new(i64::MAX, i64::MIN), i64::MAX);
        let profile = &tr_check::dfm::bundled_profiles()[0];
        let r = tr_check::dfm::run(&b.build(), profile, &AtomicBool::new(false), &mut |_| {});
        assert!(
            r.notes.iter().any(|n| n.contains("left out")),
            "{kind}: {:?}",
            r.notes
        );
    }
}

#[test]
fn a_pad_beyond_the_range_has_no_exits() {
    for v in BEYOND {
        let mut b = empty_board();
        let n = b.net("A");
        let at = Point::new(v, v);
        let id = b.add_smd_pad(None, "1", at, TOP, PadShape::rect(MM, MM), Some(n));
        let b = b.build();
        let pad = b.pad(id).unwrap();
        assert!(tr_check::padexit::exit_rules(&b, pad).is_none());
    }
}

#[test]
fn fabrication_files_with_places_beyond_the_range() {
    // the line to 5 m, the circle of 2 m radius and the aperture of 10 km are out of reach; the short line is sound
    let top = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.2*%\n%ADD11C,9999999*%\nD10*\n\
        X0Y0D02*\nX5000000000Y0D01*\nX0Y0D02*\nX5000000Y0D01*\nG75*\nG03X5000000Y0I2000000000J0D01*\nD11*\nX0Y0D03*\nM02*\n";
    let drill = "M48\nMETRIC,TZ\nT1C0.3\n%\nT1\nX1.0Y1.0\nX9999999.0Y1.0\nX1.0Y1.0G85X9999999.0Y1.0\nT0\nM30\n";
    let job = r#"{"GeneralSpecs":{"BoardThickness":1e300,"LayerNumber":258}}"#;
    let files = [("a.gtl", top), ("a.drl", drill), ("a.gbrjob", job)]
        .map(|(n, t)| (n.to_string(), t.as_bytes().to_vec()));
    let f = tr_check::fab::read_fab(&files, 1600 * UM).unwrap();
    assert_eq!(f.board.tracks().len(), 1);
    let said = |s: &str| f.notes.iter().any(|n| n.starts_with(s));
    assert!(said("a.gtl: 3 object(s) left out"), "{:?}", f.notes);
    assert!(said("a.drl: 2 object(s) left out"), "{:?}", f.notes);
    assert!(said("No Gerber job file states the board thickness"));
    assert_eq!(f.board.copper_count(), 1);
    // what is left can be computed with
    batch(&f.board);
}
