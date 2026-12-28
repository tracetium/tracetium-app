//! The Q-052 checks of the online design rule check (spec Q-052 §4.12): Net Antennae, SMD To Corner, SMD Entry,
//! Silk To Solder Mask Clearance, Silk To Silk Clearance and Component Clearance follow the edits without a rebuild
//! and list, after every edit, exactly what the batch check lists for the same board.
use crate::common;

use common::*;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, OnlineDelta, OnlineState, Violation, ViolationKind};
use tr_model::{
    Board, BoardBuilder, Change, ComponentId, Layer, PadShape, RuleKind, RuleType, Scope, Side,
    TextId, TrackId,
};

const TOP: Layer = Layer::Copper(0);
const SILK: Layer = Layer::Overlay(Side::Top);

fn batch(b: &Board, types: &BTreeSet<RuleType>) -> Vec<Violation> {
    run_batch(
        b,
        &BatchOptions {
            types: types.clone(),
            stop_after: 0,
            polygon_necks: false,
            starved_thermals: None,
            drilled_smt_pads: false,
            zero_hole_pads: false,
            broken_planes: false,
            dead_copper: None,
            angle_tolerance: 0.0,
            parallel: false,
        },
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .violations
}

fn types() -> BTreeSet<RuleType> {
    tr_check::online_types().collect()
}

fn same(online: &OnlineState, b: &Board, what: &str) {
    let (a, z) = (online.violations(), batch(b, online.types()));
    let texts = |v: &[Violation]| v.iter().map(|x| x.message.clone()).collect::<Vec<_>>();
    assert_eq!(texts(&a), texts(&z), "{what}: messages");
    assert_eq!(a, z, "{what}: violations");
}

/// One committed edit on the state: never a rebuild, and the list equals the batch check afterwards.
fn step(
    s: &mut OnlineState,
    b: &mut Board,
    what: &str,
    f: impl FnOnce(&mut BoardBuilder),
) -> OnlineDelta {
    let mut e = BoardBuilder::from_board(b.clone());
    f(&mut e);
    let c: Vec<Change> = e.take_changes();
    *b = e.build();
    let d = s.update(b, Some(&c), &types());
    assert!(!d.rebuilt, "{what}: rebuilt – {:?}", s.last_rebuild());
    same(s, b, what);
    d
}

/// An edit that the online check answers with a rebuild (a pad or a component comes or goes): still equal.
fn step_rebuilt(
    s: &mut OnlineState,
    b: &mut Board,
    what: &str,
    f: impl FnOnce(&mut BoardBuilder),
) -> OnlineDelta {
    let mut e = BoardBuilder::from_board(b.clone());
    f(&mut e);
    let c: Vec<Change> = e.take_changes();
    *b = e.build();
    let d = s.update(b, Some(&c), &types());
    assert!(d.rebuilt, "{what}: expected a rebuild");
    same(s, b, what);
    d
}

fn kinds(v: &[Violation]) -> Vec<ViolationKind> {
    v.iter().map(|x| x.detail).collect()
}

fn rule(b: &mut BoardBuilder, name: &str, kind: RuleKind) {
    b.add_rule(name, 1, Scope::All, Scope::All, kind);
}

#[test]
fn the_six_types_are_online_and_the_three_heavy_ones_are_not() {
    let t = types();
    for ty in [
        RuleType::NetAntennae,
        RuleType::SmdToCorner,
        RuleType::SmdEntry,
        RuleType::SilkToSolderMaskClearance,
        RuleType::SilkToSilkClearance,
        RuleType::ComponentClearance,
    ] {
        assert!(t.contains(&ty), "{ty:?}");
    }
    for ty in [
        RuleType::MinimumSolderMaskSliver,
        RuleType::SmdToPlane,
        RuleType::DiffPairsRouting,
        RuleType::UnRoutedNet,
        RuleType::AcuteAngle,
        RuleType::SmdNeckDown,
    ] {
        assert!(!t.contains(&ty), "{ty:?}");
    }
}

/// Two pads of net A joined by a straight track; rules: antennae 0, SMD to corner 1 mm, SMD entry (ends only).
fn routed_board() -> (Board, TrackId) {
    let mut b = empty_board();
    rule(&mut b, "Antennae", RuleKind::NetAntennae { tolerance: 0 });
    rule(&mut b, "Corner", RuleKind::SmdToCorner { distance: MM });
    rule(
        &mut b,
        "Entry",
        RuleKind::SmdEntry {
            any_angle: false,
            corner: false,
            side: false,
        },
    );
    let a = b.net("A");
    b.net("B");
    for x in [10_000, 20_000] {
        b.add_smd_pad(
            None,
            "P",
            p(x, 10_000),
            TOP,
            PadShape::rect(MM, MM),
            Some(a),
        );
    }
    let t = b.add_track(TOP, p(10_000, 10_000), p(20_000, 10_000), 200 * UM, Some(a));
    (b.build(), t)
}

#[test]
fn net_antennae_follow_the_tracks_of_the_edited_net() {
    let (mut b, _) = routed_board();
    let a = b.nets().iter().next().unwrap().id;
    let mut s = OnlineState::new(&b, &types());
    assert!(s.is_empty());
    // a stub from the body of the track: one antenna
    let mut stub = None;
    let d = step(&mut s, &mut b, "stub", |e| {
        stub = Some(e.add_track(TOP, p(15_000, 10_000), p(15_000, 13_000), 200 * UM, Some(a)));
    });
    assert_eq!(kinds(&d.added), [ViolationKind::NetAntenna], "{d:?}");
    assert!(d.removed.is_empty());
    let stub = stub.unwrap();
    // longer: the same row with another length
    let d = step(&mut s, &mut b, "longer", |e| {
        e.track_mut(stub).unwrap().end = p(15_000, 14_000);
    });
    assert_eq!((d.removed.len(), d.added.len()), (1, 1), "{d:?}");
    assert_eq!(d.added[0].actual, Some(4 * MM));
    // a pad of the net under the open end: connected
    let mut pad = None;
    let d = step_rebuilt(&mut s, &mut b, "pad on the end", |e| {
        pad = Some(e.add_smd_pad(
            None,
            "T",
            p(15_000, 14_000),
            TOP,
            PadShape::rect(MM, MM),
            Some(a),
        ));
    });
    assert_eq!((d.removed.len(), d.added.len()), (1, 0), "{d:?}");
    assert!(s.is_empty());
    // the pad moved off the end: open again; the stub deleted: nothing left
    let d = step(&mut s, &mut b, "pad moved off", |e| {
        e.translate(pad.unwrap(), p(3_000, 0));
    });
    assert_eq!(kinds(&d.added), [ViolationKind::NetAntenna], "{d:?}");
    let d = step(&mut s, &mut b, "stub deleted", |e| {
        e.remove(stub);
    });
    assert_eq!((d.removed.len(), d.added.len()), (1, 0), "{d:?}");
    assert!(s.is_empty());
    // a loose track of net B is an antenna of B; given to net A it is an antenna of A (one row leaves, one comes)
    let nb = b.nets().iter().find(|n| n.name == "B").unwrap().id;
    let mut loose = None;
    let d = step(&mut s, &mut b, "a track of another net", |e| {
        loose = Some(e.add_track(
            TOP,
            p(30_000, 20_000),
            p(35_000, 20_000),
            200 * UM,
            Some(nb),
        ));
    });
    assert_eq!(kinds(&d.added), [ViolationKind::NetAntenna], "{d:?}");
    assert_eq!(d.added[0].nets, ["B"]);
    let d = step(&mut s, &mut b, "the track changes its net", |e| {
        e.track_mut(loose.unwrap()).unwrap().net = Some(a);
    });
    assert_eq!((d.removed.len(), d.added.len()), (1, 1), "{d:?}");
    assert_eq!(d.added[0].nets, ["A"]);
    assert_eq!(s.len(), 1);
}

#[test]
fn smd_to_corner_and_smd_entry_follow_the_track_at_the_pad() {
    let (mut b, t) = routed_board();
    let a = b.nets().iter().next().unwrap().id;
    let mut s = OnlineState::new(&b, &types());
    assert!(s.is_empty());
    // the track bends 0.3 mm outside the first pad (rule: 1 mm): the route becomes pad – bend – up – pad
    let mut leg = None;
    let d = step_rebuilt(&mut s, &mut b, "bend close to the pad", |e| {
        e.track_mut(t).unwrap().end = p(10_800, 10_000);
        leg = Some(e.add_track(
            TOP,
            p(10_800, 10_000),
            p(20_000, 10_000 + 9_200),
            200 * UM,
            Some(a),
        ));
        e.add_smd_pad(
            None,
            "Q",
            p(20_000, 19_200),
            TOP,
            PadShape::rect(MM, MM),
            Some(a),
        );
    });
    assert!(
        d.added
            .iter()
            .any(|v| v.detail == ViolationKind::SmdToCorner),
        "{d:?}"
    );
    let corner = d
        .added
        .iter()
        .find(|v| v.detail == ViolationKind::SmdToCorner)
        .unwrap();
    assert_eq!(corner.actual, Some(300 * UM));
    // the bend moved 2 mm out: far enough
    let d = step(&mut s, &mut b, "bend moved out", |e| {
        e.track_mut(t).unwrap().end = p(12_500, 10_000);
        e.track_mut(leg.unwrap()).unwrap().start = p(12_500, 10_000);
    });
    assert!(
        d.removed
            .iter()
            .any(|v| v.detail == ViolationKind::SmdToCorner)
            && d.added
                .iter()
                .all(|v| v.detail != ViolationKind::SmdToCorner),
        "{d:?}"
    );
    // the leg arrives at pad Q at an angle: SMD Entry was listed since the first edit and leaves when it is square
    assert!(s
        .violations()
        .iter()
        .any(|v| v.detail == ViolationKind::SmdEntry));
    let d = step(&mut s, &mut b, "square entry", |e| {
        e.track_mut(leg.unwrap()).unwrap().end = p(12_500, 19_200);
        e.add_track(TOP, p(12_500, 19_200), p(20_000, 19_200), 200 * UM, Some(a));
    });
    assert!(
        d.removed
            .iter()
            .any(|v| v.detail == ViolationKind::SmdEntry),
        "{d:?}"
    );
    assert!(s.is_empty(), "{:?}", s.violations());
    // turning the pad under the track makes the same exit a side exit... of a square pad: still an end
    step(&mut s, &mut b, "pad turned", |e| {
        let q = e.board().pads().iter().last().unwrap().id;
        e.pad_mut(q).unwrap().rotation = 90.0;
    });
    assert!(s.is_empty());
}

/// A two-pad component with its designator text and an outline line of its own on the silkscreen.
fn part(b: &mut BoardBuilder, name: &str, x: i64, y: i64) -> (ComponentId, TextId) {
    let c = b.add_component(name, "0603", p(x, y), 0.0, Side::Top);
    b.component_mut(c).unwrap().height = MM;
    for (n, dx) in [("1", -600), ("2", 600)] {
        b.add_smd_pad(
            Some(c),
            n,
            p(x + dx, y),
            TOP,
            PadShape::rect(800 * UM, 800 * UM),
            None,
        );
    }
    let line = b.add_track(
        SILK,
        p(x - 1_000, y + 700),
        p(x + 1_000, y + 700),
        100 * UM,
        None,
    );
    b.track_mut(line).unwrap().component = Some(c);
    let t = b.add_text(SILK, p(x - 600, y + 1_200), MM, name);
    b.text_mut(t).unwrap().component = Some(c);
    (c, t)
}

fn surface_board() -> (Board, [(ComponentId, TextId); 2], TextId) {
    let mut b = empty_board();
    rule(
        &mut b,
        "Mask",
        RuleKind::SolderMaskExpansion { expansion: 50 * UM },
    );
    rule(
        &mut b,
        "SilkMask",
        RuleKind::SilkToSolderMask { gap: 100 * UM },
    );
    rule(&mut b, "SilkSilk", RuleKind::SilkToSilk { gap: 100 * UM });
    rule(
        &mut b,
        "Parts",
        RuleKind::ComponentClearance {
            gap: 300 * UM,
            vertical_gap: 0,
            mode: 0,
            show_distances: false,
        },
    );
    let r1 = part(&mut b, "R1", 10_000, 10_000);
    let r2 = part(&mut b, "R2", 20_000, 10_000);
    let free = b.add_text(SILK, p(30_000, 30_000), MM, "REV A");
    (b.build(), [r1, r2], free)
}

#[test]
fn silk_checks_follow_texts_lines_and_pads() {
    let (mut b, [(r1, t1), _], free) = surface_board();
    let mut s = OnlineState::new(&b, &types());
    assert!(s.is_empty(), "{:?}", s.violations());
    // the free text dragged onto pad 1 of R1: ink on the opening (and on the component's own line and text)
    let d = step(&mut s, &mut b, "text onto a pad", |e| {
        e.text_mut(free).unwrap().position = p(9_000, 9_700);
    });
    assert!(
        d.added
            .iter()
            .any(|v| v.detail == ViolationKind::SilkToMask)
            && d.removed.is_empty(),
        "{d:?}"
    );
    let before = s.len();
    // the string changes: the rows are made again with the new name
    let d = step(&mut s, &mut b, "text renamed", |e| {
        e.text_mut(free).unwrap().text = "X".into();
    });
    assert_eq!(d.removed.len(), before, "{d:?}");
    assert!(
        d.added.iter().all(|v| v.message.contains("Text \"X\"")),
        "{d:?}"
    );
    // away again
    let d = step(&mut s, &mut b, "text away", |e| {
        e.text_mut(free).unwrap().position = p(30_000, 30_000);
    });
    assert!(d.added.is_empty() && !d.removed.is_empty(), "{d:?}");
    assert!(s.is_empty());
    // a silk line drawn through R1's designator: Silk To Silk; the pad under it is 0.5 mm below – no mask row
    let mut line = None;
    let d = step(&mut s, &mut b, "line through a text", |e| {
        line = Some(e.add_track(SILK, p(9_000, 11_700), p(11_500, 11_700), 100 * UM, None));
    });
    assert_eq!(kinds(&d.added), [ViolationKind::SilkToSilk], "{d:?}");
    // the text hidden: nothing to measure; shown again: back
    let d = step(&mut s, &mut b, "text hidden", |e| {
        e.text_mut(t1).unwrap().hidden = true;
    });
    assert_eq!((d.removed.len(), d.added.len()), (1, 0), "{d:?}");
    let d = step(&mut s, &mut b, "text shown", |e| {
        e.text_mut(t1).unwrap().hidden = false;
    });
    assert_eq!(kinds(&d.added), [ViolationKind::SilkToSilk], "{d:?}");
    // the line moved to the copper layer: no silkscreen any more
    let d = step(&mut s, &mut b, "line to copper", |e| {
        e.track_mut(line.unwrap()).unwrap().layer = TOP;
    });
    assert!(
        d.removed
            .iter()
            .any(|v| v.detail == ViolationKind::SilkToSilk),
        "{d:?}"
    );
    assert!(s
        .violations()
        .iter()
        .all(|v| v.detail != ViolationKind::SilkToSilk));
    step(&mut s, &mut b, "line deleted", |e| {
        e.remove(line.unwrap());
    });
    assert!(s.is_empty(), "{:?}", s.violations());
    // a via dropped under R1's own line: its opening touches the ink
    let d = step(&mut s, &mut b, "via under a line", |e| {
        e.add_via(p(10_000, 10_900), 500 * UM, 250 * UM, None);
    });
    assert!(
        d.added
            .iter()
            .any(|v| v.detail == ViolationKind::SilkToMask),
        "{d:?}"
    );
    // the whole component moves away from the via: its line goes with it
    let d = step(&mut s, &mut b, "component moved", |e| {
        e.translate(r1, p(0, 5_000));
    });
    assert!(d.added.is_empty() && !d.removed.is_empty(), "{d:?}");
    assert!(s.is_empty(), "{:?}", s.violations());
}

#[test]
fn component_clearance_follows_the_components() {
    let (mut b, [(r1, _), (r2, _)], _) = surface_board();
    let mut s = OnlineState::new(&b, &types());
    assert!(s.is_empty());
    // R2 moved beside R1: the boxes (pads and own silk line, 2.1 mm wide) end up 0.1 mm apart
    let d = step(&mut s, &mut b, "moved beside", |e| {
        e.translate(r2, p(-7_800, 0));
    });
    let rows: Vec<&Violation> = d
        .added
        .iter()
        .filter(|v| v.detail == ViolationKind::ComponentClearance)
        .collect();
    assert_eq!(rows.len(), 1, "{d:?}");
    assert!(
        rows[0]
            .message
            .starts_with("Component Clearance: Component R1 to Component R2 0.100 mm < 0.300 mm"),
        "{}",
        rows[0].message
    );
    // the other one moved away by the same edit kind; back; then only a pad of R2 moves towards R1
    let d = step(&mut s, &mut b, "the other moved away", |e| {
        e.translate(r1, p(-1_000, 0));
    });
    assert!(d
        .removed
        .iter()
        .any(|v| v.detail == ViolationKind::ComponentClearance));
    assert!(s
        .violations()
        .iter()
        .all(|v| v.detail != ViolationKind::ComponentClearance));
    let d = step(&mut s, &mut b, "a pad of R2 moved", |e| {
        let pad = e.board().pads_of(r2).next().unwrap().id;
        e.translate(pad, p(-1_000, 0));
    });
    assert!(
        d.added
            .iter()
            .any(|v| v.detail == ViolationKind::ComponentClearance),
        "{d:?}"
    );
    // R2's own silk line deleted and R2 deleted with everything it owns
    step(&mut s, &mut b, "own line deleted", |e| {
        let line = e
            .board()
            .tracks()
            .iter()
            .find(|t| t.component == Some(r2))
            .unwrap()
            .id;
        e.remove(line);
    });
    let mut e = BoardBuilder::from_board(b.clone());
    let parts: Vec<tr_model::ObjectId> = e
        .board()
        .pads_of(r2)
        .map(|p| p.id.into())
        .chain(
            e.board()
                .texts()
                .iter()
                .filter(|t| t.component == Some(r2))
                .map(|t| t.id.into()),
        )
        .collect();
    for o in parts {
        e.remove(o);
    }
    e.remove(r2);
    let c = e.take_changes();
    b = e.build();
    // a component that goes is a rebuild (as before Q-052) – the list still equals the batch check
    s.update(&b, Some(&c), &types());
    same(&s, &b, "component deleted");
    assert!(s
        .violations()
        .iter()
        .all(|v| v.detail != ViolationKind::ComponentClearance));
}

/// A deterministic pseudo-random walk of edits over tracks, texts, pads and components.
#[test]
fn a_walk_of_random_edits_stays_equal_to_the_batch_check() {
    let (b0, [(r1, t1), (r2, t2)], free) = surface_board();
    let mut e = BoardBuilder::from_board(b0);
    rule(&mut e, "Antennae", RuleKind::NetAntennae { tolerance: 0 });
    rule(&mut e, "Corner", RuleKind::SmdToCorner { distance: MM });
    rule(
        &mut e,
        "Entry",
        RuleKind::SmdEntry {
            any_angle: false,
            corner: false,
            side: false,
        },
    );
    let (na, nb) = (e.net("A"), e.net("B"));
    let pads: Vec<tr_model::PadId> = e.board().pads().iter().map(|p| p.id).collect();
    for (i, pad) in pads.iter().enumerate() {
        e.pad_mut(*pad).unwrap().net = Some(if i % 2 == 0 { na } else { nb });
    }
    let mut tracks = vec![
        e.add_track(TOP, p(9_400, 10_000), p(9_400, 8_000), 200 * UM, Some(na)),
        e.add_track(TOP, p(9_400, 8_000), p(19_400, 8_000), 200 * UM, Some(na)),
        e.add_track(TOP, p(19_400, 8_000), p(19_400, 10_000), 200 * UM, Some(na)),
        e.add_track(
            TOP,
            p(10_600, 10_000),
            p(20_600, 10_000),
            200 * UM,
            Some(nb),
        ),
    ];
    let silk_line = e.add_track(SILK, p(14_000, 12_000), p(16_000, 12_000), 100 * UM, None);
    let mut b = e.build();
    let mut s = OnlineState::new(&b, &types());
    same(&s, &b, "start");
    // the two components start close enough for their clearance to come and go
    step(&mut s, &mut b, "R2 beside R1", |e| {
        e.translate(r2, p(-7_400, 0));
    });
    let mut seed: u64 = 0x5DEECE66D;
    let mut rnd = |n: i64| -> i64 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as i64).rem_euclid(n)
    };
    let mut seen: BTreeSet<ViolationKind> = BTreeSet::new();
    for i in 0..120 {
        let what = rnd(9);
        let d = p(rnd(9) * 300 - 1_200, rnd(9) * 300 - 1_200);
        let pick = rnd(1000) as usize;
        let name = format!("edit {i} kind {what}");
        match what {
            0 => drop(step(&mut s, &mut b, &name, |e| {
                e.translate([r1, r2][pick % 2], d);
            })),
            1 => drop(step(&mut s, &mut b, &name, |e| {
                e.translate([t1, t2, free][pick % 3], d);
            })),
            2 => drop(step(&mut s, &mut b, &name, |e| {
                e.translate(silk_line, d);
            })),
            3 => {
                let t = tracks[pick % tracks.len()];
                drop(step(&mut s, &mut b, &name, |e| {
                    if pick.is_multiple_of(2) {
                        let x = e.track_mut(t).unwrap();
                        x.end = x.end + d;
                    } else {
                        e.translate(t, d);
                    }
                }));
            }
            4 => {
                let from = b.track(tracks[pick % tracks.len()]).unwrap().end;
                let net = b.track(tracks[pick % tracks.len()]).unwrap().net;
                let mut new = None;
                step(&mut s, &mut b, &name, |e| {
                    new = Some(e.add_track(TOP, from, from + d, 200 * UM, net));
                });
                tracks.push(new.unwrap());
            }
            5 if tracks.len() > 2 => {
                let t = tracks.swap_remove(pick % tracks.len());
                drop(step(&mut s, &mut b, &name, |e| {
                    e.remove(t);
                }));
            }
            6 => drop(step(&mut s, &mut b, &name, |e| {
                let t = [t1, t2, free][pick % 3];
                let x = e.text_mut(t).unwrap();
                x.rotation = (pick % 4) as f64 * 90.0;
                x.height = (800 + (pick % 5) as i64 * 100) * UM;
            })),
            7 => drop(step(&mut s, &mut b, &name, |e| {
                let c = [r1, r2][pick % 2];
                e.component_mut(c).unwrap().height = (pick % 4) as i64 * MM;
                let pad = e.board().pads_of(c).nth(pick % 2).unwrap().id;
                e.pad_mut(pad).unwrap().rotation = (pick % 2) as f64 * 90.0;
            })),
            _ => drop(step(&mut s, &mut b, &name, |e| {
                e.add_via(
                    p(8_000 + rnd(14) * 1_000, 8_000 + rnd(6) * 1_000),
                    500 * UM,
                    250 * UM,
                    Some(na),
                );
            })),
        }
        seen.extend(s.violations().iter().map(|v| v.detail));
    }
    // the walk really went through the checks
    for k in [
        ViolationKind::NetAntenna,
        ViolationKind::SmdEntry,
        ViolationKind::SilkToMask,
        ViolationKind::SilkToSilk,
        ViolationKind::ComponentClearance,
    ] {
        assert!(seen.contains(&k), "{k:?} never listed: {seen:?}");
    }
}

/// Timing on a synthetic board (not a budget test: run by hand with `--release -- --ignored --nocapture`): 400
/// two-pad parts with texts and outline lines, 100 nets of 60 tracks each.
#[test]
#[ignore = "timing printout, run by hand in release"]
fn timing_of_one_edit_on_a_larger_synthetic_board() {
    let mut e = BoardBuilder::from_board(surface_board().0);
    rule(&mut e, "Antennae", RuleKind::NetAntennae { tolerance: 0 });
    rule(&mut e, "Corner", RuleKind::SmdToCorner { distance: MM });
    let mut texts = Vec::new();
    let mut parts = Vec::new();
    for i in 0..400i64 {
        let (c, t) = part(
            &mut e,
            &format!("C{i}"),
            5_000 + (i % 20) * 2_600,
            40_000 + (i / 20) * 2_600,
        );
        parts.push(c);
        texts.push(t);
    }
    let mut some_track = None;
    for n in 0..100i64 {
        let net = e.net(&format!("N{n}"));
        for k in 0..60i64 {
            let y = 100_000 + n * 500;
            let t = e.add_track(
                TOP,
                p(k * 1_000, y),
                p((k + 1) * 1_000, y),
                200 * UM,
                Some(net),
            );
            some_track.get_or_insert(t);
        }
    }
    let mut b = e.build();
    let t0 = std::time::Instant::now();
    let mut s = OnlineState::new(&b, &types());
    println!(
        "build: {:.1} ms, {} rows",
        t0.elapsed().as_secs_f64() * 1e3,
        s.len()
    );
    let mut worst = [0.0f64; 3];
    for i in 0..30 {
        let which = i % 3;
        let mut ed = BoardBuilder::from_board(b.clone());
        match which {
            0 => drop(ed.translate(texts[i * 7 % texts.len()], p(100, 0))),
            1 => drop(ed.translate(parts[i * 11 % parts.len()], p(0, 100))),
            _ => drop(ed.translate(some_track.unwrap(), p(0, 10))),
        }
        let c = ed.take_changes();
        b = ed.build();
        let d = s.update(&b, Some(&c), &types());
        assert!(!d.rebuilt);
        worst[which] = worst[which].max(s.last_micros() / 1e3);
    }
    println!(
        "worst update: text {:.2} ms, component {:.2} ms, track {:.2} ms",
        worst[0], worst[1], worst[2]
    );
    same(&s, &b, "after the timed edits");
}

/// Q-520 (measured): a track over a named region (`KIND=2`) of another net is a clearance violation and a short
/// circuit like over a solid one; on the Keep-Out layer a clearance violation; with the keep-out flag nothing, where a
/// solid one is a clearance violation. The online check follows the region and its moves without a rebuild.
#[test]
fn a_track_over_a_named_region() {
    use tr_model::{mm, Contour, Point, Rect, RegionKind, Shape};
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
    let (a, other) = (b.net("A"), b.net("B"));
    rule(&mut b, "Clearance", RuleKind::Clearance { gap: mm(0.254) });
    let short = RuleKind::ShortCircuit { allowed: false };
    rule(&mut b, "ShortCircuit", short);
    b.add_track(
        TOP,
        Point::mm(5.0, 10.0),
        Point::mm(25.0, 10.0),
        mm(0.2),
        Some(a),
    );
    let square = Shape::new(Contour::rect(Rect::new(
        Point::mm(10.0, 8.0),
        Point::mm(14.0, 12.0),
    )));
    let id = b.add_region(TOP, square, RegionKind::Copper, None);
    let base = b.build();
    let types: BTreeSet<RuleType> = [RuleType::Clearance, RuleType::ShortCircuit].into();
    let over = |layer, keepout, kind, net| {
        let mut e = BoardBuilder::from_board(base.clone());
        let r = e.region_mut(id).unwrap();
        (r.layer, r.flags.keepout, r.kind, r.net) = (layer, keepout, kind, net);
        let v = batch(&e.build(), &types);
        v.iter()
            .filter_map(|x| x.rule_type.clone())
            .collect::<BTreeSet<_>>()
    };
    let clearance = BTreeSet::from([RuleType::Clearance]);
    let ko = Layer::KeepOut;
    for (layer, keepout, net, solid, named) in [
        // (measured: a short circuit too, which our check reports only between two nets)
        (TOP, false, None, &clearance, &clearance),
        (TOP, false, Some(other), &types, &types),
        (TOP, true, None, &clearance, &BTreeSet::new()),
        (ko, false, None, &clearance, &clearance),
        (ko, true, None, &clearance, &BTreeSet::new()),
    ] {
        let what = format!("{layer:?} {keepout} {net:?}");
        assert_eq!(
            over(layer, keepout, RegionKind::Copper, net),
            *solid,
            "{what}"
        );
        assert_eq!(
            over(layer, keepout, RegionKind::Named, net),
            *named,
            "{what}"
        );
    }

    let mut e = BoardBuilder::from_board(base.clone());
    e.region_mut(id).unwrap().kind = RegionKind::Named;
    let mut b = e.build();
    let mut s = OnlineState::new(&b, &self::types());
    let found = s.violations().len();
    assert!(found > 0);
    step(&mut s, &mut b, "moved away", |b| {
        b.translate(id, Point::mm(0.0, 10.0));
    });
    assert_eq!(s.violations().len(), 0);
    step(&mut s, &mut b, "moved back", |b| {
        b.translate(id, Point::mm(0.0, -10.0));
    });
    assert_eq!(s.violations().len(), found);
}
