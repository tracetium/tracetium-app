//! Places, sizes and limits of a damaged file (QUEUE Q-434): the checks neither panic nor hang, leave out what cannot
//! be used, say so, and find the same in the rest of the board.
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::online::OnlineState;
use tr_check::{run_batch, BatchOptions, BatchResult};
use tr_model::bounds::{LIMIT, REACH};
use tr_model::{
    ArcEdge, Board, BoardBuilder, Contour, Hole, Layer, PadShape, Point, PourSettings, RegionKind,
    RuleKind, RuleType, Scope, Shape,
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
        for v in [REACH / 2, -REACH / 2, LIMIT / 2, -LIMIT / 2] {
            let mut b = BoardBuilder::from_board(clean_board());
            // the second corner or the length of a text goes as far again
            add(&mut b, Point::new(v, v), v.abs() / 5);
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
    // the line to 5 m, the circle of 2 m radius and the aperture of 5 m are out of reach; the short line is sound
    let top = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.2*%\n%ADD11C,5000*%\nD10*\n\
        X0Y0D02*\nX5000000000Y0D01*\nX0Y0D02*\nX5000000Y0D01*\nG75*\nG03X5000000Y0I2000000000J0D01*\nD11*\nX0Y0D03*\nM02*\n";
    let drill =
        "M48\nMETRIC,TZ\nT1C0.3\n%\nT1\nX1.0Y1.0\nX5000.0Y1.0\nX1.0Y1.0G85X5000.0Y1.0\nT0\nM30\n";
    let job = r#"{"GeneralSpecs":{"BoardThickness":1e300,"LayerNumber":258}}"#;
    let files = [("a.gtl", top), ("a.drl", drill), ("a.gbrjob", job)]
        .map(|(n, t)| (n.to_string(), t.as_bytes().to_vec()));
    let f = tr_check::fab::read_fab(&files, 1600 * UM).unwrap();
    assert_eq!(f.board.tracks().len(), 1);
    let said = |s: &str| f.notes.iter().any(|n| n.starts_with(s));
    assert!(
        said("a.gtl: 3 object(s) farther than 1 m from the origin"),
        "{:?}",
        f.notes
    );
    assert!(
        said("a.drl: 2 object(s) farther than 1 m from the origin"),
        "{:?}",
        f.notes
    );
    assert!(said("No Gerber job file states the board thickness"));
    assert_eq!(f.board.copper_count(), 1);
    // what is left can be computed with
    batch(&f.board);
}

/// A sound board `off` from the origin with one fault of each kind; `flat`: its lower edge and one track are arcs of
/// 6.25 m radius, whose centres lie farther out than a board file can store.
fn board_at(off: i64, flat: bool) -> Board {
    let mut b = empty_board();
    let at = |x: f64, y: f64| Point::new(off + tr_model::mm(x), off + tr_model::mm(y));
    let mut outline = Contour::from_points([at(0., 0.), at(100., 0.), at(100., 50.), at(0., 50.)]);
    if flat {
        // 100 mm wide, 0.2 mm deep
        let (sag, r) = (0.2, 100.0 * 100.0 / (8.0 * 0.2) + 0.1);
        outline.vertices[0].arc = Some(ArcEdge {
            center: at(50.0, r - sag),
            ccw: true,
        });
    }
    b.outline(outline);
    let edge = RuleKind::BoardOutlineClearance { gap: 500 * UM };
    b.add_rule("E", 1, Scope::All, Scope::All, edge);
    let gap = RuleKind::Clearance { gap: 200 * UM };
    b.add_rule("C", 1, Scope::All, Scope::All, gap);
    let (n1, n2) = (b.net("A"), b.net("B"));
    // too near to the edge, and two tracks 0.1 mm apart
    b.add_track(TOP, at(10., 0.4), at(20., 0.4), 200 * UM, Some(n1));
    b.add_track(TOP, at(10., 10.), at(20., 10.), 200 * UM, Some(n1));
    b.add_track(TOP, at(10., 10.3), at(20., 10.3), 200 * UM, Some(n2));
    if flat {
        // 20 mm of a circle, across a track of another net
        let half = (10.0f64 / 6250.0).to_degrees();
        let ends = (270.0 - half, 270.0 + half);
        let (c, r) = (at(70., 6270.), tr_model::mm(6250.0));
        b.add_arc(TOP, c, r, ends.0, ends.1, 200 * UM, Some(n1));
        b.add_track(TOP, at(70., 15.), at(70., 25.), 200 * UM, Some(n2));
    }
    // a pour of two squares with a neck of 0.1 mm
    let neck = [
        (40., 5.),
        (45., 5.),
        (45., 9.),
        (46., 9.),
        (46., 5.),
        (51., 5.),
        (51., 10.),
        (46., 10.),
        (46., 9.1),
        (45., 9.1),
        (45., 10.),
        (40., 10.),
    ];
    let ring = Contour::from_points(neck.map(|(x, y)| at(x, y)));
    let settings = PourSettings {
        min_neck: 200 * UM,
        ..PourSettings::default()
    };
    let id = b.add_polygon("P", TOP, ring.clone(), Some(n1), settings);
    b.polygon_mut(id).unwrap().fill = Some(vec![Shape::new(ring)]);
    // a region whose rings cross, so that its area is looked at by the polygon engine
    let bow = [at(80., 5.), at(85., 10.), at(85., 5.), at(80., 10.)];
    let bow = Shape::new(Contour::from_points(bow));
    b.add_region(TOP, bow, RegionKind::Copper, Some(n1));
    b.build()
}

fn faults(r: &BatchResult) -> Vec<(tr_check::ViolationKind, String)> {
    r.violations
        .iter()
        .map(|v| (v.detail, v.message.clone()))
        .collect()
}

/// A sound board anywhere in the space of a board file is checked like the same board at the origin.
#[test]
fn a_sound_board_far_from_the_origin_is_checked() {
    let types: std::collections::BTreeSet<RuleType> = tr_check::online::online_types().collect();
    let profile = &tr_check::dfm::bundled_profiles()[0];
    let dfm = |b: &Board| {
        let r = tr_check::dfm::run(b, profile, &AtomicBool::new(false), &mut |_| {});
        let found: Vec<_> = r
            .findings
            .iter()
            .map(|f| f.violation.message.clone())
            .collect();
        let copper: Vec<_> = r.copper.iter().map(|c| (c.1 * 1e3).round()).collect();
        assert!(copper[0] > 0.0);
        (found, r.notes, copper)
    };
    let near = board_at(0, false);
    let (want, want_dfm) = (batch(&near), dfm(&near));
    let kinds: Vec<_> = faults(&want).into_iter().map(|f| f.0).collect();
    use tr_check::ViolationKind as K;
    for k in [K::Clearance, K::BoardEdge, K::Neck] {
        assert!(kinds.contains(&k), "{k:?}: {kinds:?}");
    }
    let online = OnlineState::new(&near, &types).violations().len();
    assert!(online >= 2);
    // 2.54 m: the corner of the space a board file offers for drawing
    for off in [1_000 * MM, 1_270 * MM, 2_540 * MM, -1_270 * MM] {
        let b = board_at(off, false);
        let r = batch(&b);
        assert_eq!(faults(&r), faults(&want), "{off}");
        let moved = |v: &[tr_check::Violation], d: i64| -> Vec<_> {
            v.iter().map(|v| (v.at.x - d, v.at.y - d)).collect()
        };
        assert_eq!(
            moved(&r.violations, off),
            moved(&want.violations, 0),
            "{off}"
        );
        assert!(
            !r.warnings.iter().any(|w| w.contains("range")),
            "{:?}",
            r.warnings
        );
        assert_eq!(dfm(&b), want_dfm, "{off}");
        let s = OnlineState::new(&b, &types);
        assert_eq!(s.violations().len(), online, "{off}");
        assert!(s.left_out().is_empty());
    }
}

/// The centre of a flat arc may lie anywhere: what counts is the drawn part.
#[test]
fn flat_arcs_of_the_outline_and_the_copper_are_checked() {
    let types: std::collections::BTreeSet<RuleType> = tr_check::online::online_types().collect();
    for off in [0, 1_270 * MM] {
        let b = board_at(off, true);
        let r = batch(&b);
        assert!(
            !r.warnings.iter().any(|w| w.contains("range")),
            "{:?}",
            r.warnings
        );
        use tr_check::ViolationKind as K;
        let count = |k: K| r.violations.iter().filter(|v| v.detail == k).count();
        assert_eq!(count(K::BoardEdge), 1, "{off}: {:?}", messages(&r));
        // the arc crosses the track of the other net 20 mm above the lower edge
        let hit = r.violations.iter().find(|v| {
            matches!(v.detail, K::Clearance | K::Short) && (v.at.x - off - 70 * MM).abs() < MM
        });
        let hit = hit.unwrap_or_else(|| panic!("{off}: {:?}", messages(&r)));
        assert!((hit.at.y - off - 20 * MM).abs() < MM);
        assert!(OnlineState::new(&b, &types).left_out().is_empty());
    }
}

/// What the online check leaves out is said as in the batch check.
#[test]
fn the_online_check_says_what_it_leaves_out() {
    let types: std::collections::BTreeSet<RuleType> = tr_check::online::online_types().collect();
    let mut b = BoardBuilder::from_board(clean_board());
    b.add_track(TOP, Point::ORIGIN, Point::new(i64::MAX, 0), MM, None);
    let s = OnlineState::new(&b.build(), &types);
    let said = "1 track(s) left out – a place, size or angle is outside the coordinate range";
    assert_eq!(s.left_out(), [said]);
}

#[test]
fn a_flat_arc_of_a_fabrication_file_is_read() {
    // 20 mm of a circle of 6.25 m radius
    let top = "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n%ADD10C,0.200000*%\nD10*\nG75*\n\
        X60000000Y20000000D02*\nG03*\nX80000000Y20000000I10000000J6250000000D01*\nM02*\n";
    let files = [("a.gtl".to_string(), top.as_bytes().to_vec())];
    let f = tr_check::fab::read_fab(&files, 1600 * UM).unwrap();
    assert_eq!(f.board.arcs().len(), 1, "{:?}", f.notes);
    assert!(
        !f.notes.iter().any(|n| n.contains("farther than")),
        "{:?}",
        f.notes
    );
}

/// The reader keeps what lies within 1 m of the origin: every check of the files can compute with it.
#[test]
fn fabrication_files_at_the_end_of_the_reach_are_checked() {
    let head = "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.2*%\n%ADD11C,1.5*%\n";
    let top = format!(
        "%TF.FileFunction,Copper,L1,Top*%\n{head}D10*\nX-999000000Y-999000000D02*\nX999000000Y999000000D01*\n\
        D11*\nX999000000Y999000000D03*\nX-999000000Y999000000D03*\nM02*\n"
    );
    let mask = format!(
        "%TF.FileFunction,Soldermask,Top*%\n{head}D11*\nX999000000Y999000000D03*\nX-999000000Y999000000D03*\nM02*\n"
    );
    let edge = format!(
        "%TF.FileFunction,Profile,NP*%\n{head}D10*\nX-999900000Y-999900000D02*\nX999900000Y-999900000D01*\n\
        X999900000Y999900000D01*\nX-999900000Y999900000D01*\nX-999900000Y-999900000D01*\nM02*\n"
    );
    let drill = "M48\nMETRIC,TZ\nT1C0.3\n%\nT1\nX999.0Y999.0\nT0\nM30\n".to_string();
    let files = [
        ("a.gtl", top),
        ("a.gts", mask),
        ("a.gko", edge),
        ("a.drl", drill),
    ]
    .map(|(n, t)| (n.to_string(), t.into_bytes()));
    let f = tr_check::fab::read_fab(&files, 1600 * UM).unwrap();
    assert!(!f.board.tracks().is_empty() && !f.board.outline().is_empty());
    for p in tr_check::dfm::bundled_profiles() {
        tr_check::fab::run_fab(&f, &p, &AtomicBool::new(false), &mut |_| {});
    }
    batch(&f.board);
}

/// One object too large for the polygon engine wherever it lies, but within the range of a board file.
#[test]
fn objects_of_over_two_metres_do_not_stop_a_check() {
    let types: std::collections::BTreeSet<RuleType> = tr_check::online::online_types().collect();
    let profile = &tr_check::dfm::bundled_profiles()[0];
    let big = 2_500 * MM;
    let ring =
        |r: [(i64, i64); 4]| Shape::new(Contour::from_points(r.map(|(x, y)| Point::new(x, y))));
    let flat = ring([(0, 0), (big, 0), (big, MM), (0, MM)]);
    let crossed = ring([(0, 0), (big, MM), (big, 0), (0, MM)]);
    let r = 950 * MM;
    type Case<'a> = (&'a str, Box<dyn Fn(&mut BoardBuilder) + 'a>);
    let cases: Vec<Case> = vec![
        ("SMD pad", Box::new(|b| KINDS[0].1(b, Point::ORIGIN, big))),
        ("pad", Box::new(|b| KINDS[1].1(b, Point::ORIGIN, big))),
        ("via", Box::new(|b| KINDS[4].1(b, Point::ORIGIN, big))),
        (
            "region",
            Box::new(|b| {
                b.add_region(TOP, flat.clone(), RegionKind::Copper, None);
            }),
        ),
        (
            "crossed region",
            Box::new(|b| {
                b.add_region(TOP, crossed.clone(), RegionKind::Copper, None);
            }),
        ),
        (
            "pour",
            Box::new(|b| {
                let set = PourSettings {
                    min_neck: MM / 5,
                    ..PourSettings::default()
                };
                let id = b.add_polygon("P", TOP, flat.outer.clone(), None, set);
                b.polygon_mut(id).unwrap().fill = Some(vec![flat.clone()]);
            }),
        ),
        // the ends lie near the origin, the arc reaches 1.9 m away
        (
            "arc",
            Box::new(|b| {
                b.add_arc(TOP, Point::new(-r, 0), r, 1.0, 359.0, 200 * UM, None);
            }),
        ),
    ];
    for (name, add) in &cases {
        let mut b = BoardBuilder::from_board(clean_board());
        add(&mut b);
        let b = b.build();
        let said = batch(&b).warnings;
        assert!(
            !said.iter().any(|w| w.contains("left out")),
            "{name}: {said:?}"
        );
        assert!(OnlineState::new(&b, &types).left_out().is_empty(), "{name}");
        let d = tr_check::dfm::run(&b, profile, &AtomicBool::new(false), &mut |_| {});
        let copper = d
            .notes
            .iter()
            .filter(|n| n.starts_with("Copper share of "))
            .count();
        assert!(copper >= 1, "{name}: {:?}", d.notes);
        if *name == "pour" {
            assert!(said
                .iter()
                .any(|w| w.starts_with("Polygon P: larger than 2 m")));
        }
    }
}

/// The starved-thermal option pours again: a track with a negative width beyond the reach stopped it.
#[test]
fn a_far_track_of_negative_width_does_not_stop_the_starved_thermals() {
    let mut b = BoardBuilder::from_board(zoo_board());
    let n = b.net("X");
    let (a, e) = (p(1_073_741, -1_073_741), p(100, 2_147_000));
    b.add_track(TOP, a, e, -LIMIT, Some(n));
    let r = batch(&b.build());
    assert!(r
        .warnings
        .iter()
        .any(|w| w.starts_with("Starved thermals: ")));
}

/// A hole, a drill or a corner the box of an object does not show; the object is left out or checked, never a stop.
#[test]
fn parts_far_outside_their_object_do_not_stop_a_check() {
    let types: std::collections::BTreeSet<RuleType> = tr_check::online::online_types().collect();
    let profile = &tr_check::dfm::bundled_profiles()[0];
    let square = |c: i64, h: i64| {
        let at = |x: i64, y: i64| Point::new(c + x * h, c + y * h);
        Contour::from_points([at(-1, -1), at(1, -1), at(1, 1), at(-1, 1)])
    };
    let holed = |hole: Contour| Shape {
        outer: square(5 * MM, MM),
        holes: vec![hole],
    };
    let none = || Contour { vertices: vec![] };
    type Case<'a> = (String, Box<dyn Fn(&mut BoardBuilder) + 'a>);
    let mut cases: Vec<Case> = Vec::new();
    let far = [1_500 * MM, 3_000 * MM, LIMIT - 2 * MM];
    let shapes = far
        .iter()
        .map(|f| (format!("hole at {f}"), holed(square(*f, MM))))
        .chain([
            ("empty hole".into(), holed(none())),
            ("empty".into(), Shape::new(none())),
        ]);
    for (name, s) in shapes {
        let t = s.clone();
        cases.push((
            format!("custom pad, {name}"),
            Box::new(move |b| {
                let at = Point::new(5 * MM, 5 * MM);
                let shape = PadShape::Custom { shape: t.clone() };
                b.add_smd_pad(None, "1", at, TOP, shape, None);
                // poured again by the starved-thermal option
                let set = PourSettings::default();
                b.add_polygon("Q", TOP, square(5 * MM, 4 * MM), None, set);
            }),
        ));
        let t = s.clone();
        cases.push((
            format!("keepout, {name}"),
            Box::new(move |b| {
                let geom = tr_model::KeepoutGeom::Area(t.clone());
                b.add_keepout(tr_model::LayerSet::AllCopper, geom, Default::default());
                let set = PourSettings::default();
                b.add_polygon("Q", TOP, square(5 * MM, 4 * MM), None, set);
            }),
        ));
        for kind in [
            RegionKind::Copper,
            RegionKind::PolygonCutout,
            RegionKind::BoardCutout,
            RegionKind::Cavity,
        ] {
            let t = s.clone();
            cases.push((
                format!("{kind:?} region, {name}"),
                Box::new(move |b| {
                    b.add_region(TOP, t.clone(), kind, None);
                    let set = PourSettings::default();
                    b.add_polygon("Q", TOP, square(5 * MM, 4 * MM), None, set);
                }),
            ));
        }
        cases.push((
            format!("pour, {name}"),
            Box::new(move |b| {
                let set = PourSettings {
                    min_neck: MM / 5,
                    ..PourSettings::default()
                };
                let id = b.add_polygon("P", TOP, square(5 * MM, 2 * MM), None, set);
                b.polygon_mut(id).unwrap().fill = Some(vec![s.clone()]);
            }),
        ));
    }
    for f in far {
        for d in [MM, -2 * f] {
            cases.push((
                format!("drill {d} moved by {f}"),
                Box::new(move |b| {
                    let mut hole = Hole::round(d, true);
                    hole.offset = Point::new(f, 0);
                    let at = Point::new(5 * MM, 5 * MM);
                    b.add_th_pad(None, "1", at, PadShape::round(2 * MM), hole, None);
                }),
            ));
        }
    }
    let mut stopped = Vec::new();
    for planes in [false, true] {
        for (name, add) in &cases {
            let mut b = BoardBuilder::from_board(clean_board());
            if planes {
                let mut st = b.board().stackup().clone();
                for e in &mut st.entries {
                    if let tr_model::StackEntry::Copper { kind, .. } = e {
                        *kind = tr_model::CopperKind::Plane;
                        break;
                    }
                }
                b.stackup(st);
            }
            add(&mut b);
            let b = b.build();
            let run = |what: &str, f: &dyn Fn()| {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
                r.err().map(|_| format!("{what}: {name}, planes {planes}"))
            };
            stopped.extend(run("batch", &|| drop(batch(&b))));
            stopped.extend(run("online", &|| drop(OnlineState::new(&b, &types))));
            stopped.extend(run("DFM", &|| {
                drop(tr_check::dfm::run(
                    &b,
                    profile,
                    &AtomicBool::new(false),
                    &mut |_| {},
                ))
            }));
        }
    }
    assert!(stopped.is_empty(), "{stopped:#?}");
}

/// The copper share asked for on its own takes a damaged board too.
#[test]
fn the_copper_share_of_a_damaged_board_is_said_not_computed() {
    for v in BEYOND {
        let mut b = BoardBuilder::from_board(clean_board());
        let ring = [(0, 0), (v, 0), (v, v), (0, v)].map(|(x, y)| Point::new(x, y));
        b.outline(Contour::from_points(ring));
        let mut notes = Vec::new();
        assert!(tr_check::fab::copper_coverage(&b.build(), &mut notes).is_empty());
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].starts_with("Board outline left out"), "{notes:?}");
        // a far object on a sound board is left out, the share of the rest stays
        let mut b = BoardBuilder::from_board(clean_board());
        KINDS[2].1(&mut b, Point::new(v, v), v);
        let (mut notes, mut none) = (Vec::new(), Vec::new());
        let share = tr_check::fab::copper_coverage(&b.build(), &mut notes);
        let sound = tr_check::fab::copper_coverage(&clean_board(), &mut none);
        assert_eq!(share, sound);
        assert_eq!((notes.len(), none.len()), (1, 0), "{notes:?}");
    }
}
