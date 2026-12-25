//! Online design rule check (spec Q-041 §4.3): the list kept edit by edit equals the batch check of the same
//! board, an edit of copper is handled without a rebuild, everything else rebuilds.
use crate::common;

use common::*;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, OnlineState, Violation, ViolationKind};
use tr_model::{Board, BoardBuilder, Change, Layer, ObjKind, RuleType};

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

fn all_types() -> BTreeSet<RuleType> {
    tr_check::online_types().collect()
}

/// The online types of Q-041. The two tests below that count the rows of every edit were written for these; the
/// Q-052 online types have their own edit tests (tests/online_more.rs) – a track dropped on the board to make a
/// clearance row is also a net antenna.
fn q041_types() -> BTreeSet<RuleType> {
    let later = [
        RuleType::NetAntennae,
        RuleType::SmdToCorner,
        RuleType::SmdEntry,
        RuleType::SilkToSolderMaskClearance,
        RuleType::SilkToSilkClearance,
        RuleType::ComponentClearance,
    ];
    tr_check::online_types()
        .filter(|t| !later.contains(t))
        .collect()
}

/// One committed edit: the new board and its journal.
fn edit(b: &Board, f: impl FnOnce(&mut BoardBuilder)) -> (Board, Vec<Change>) {
    let mut e = BoardBuilder::from_board(b.clone());
    f(&mut e);
    let c = e.take_changes();
    (e.build(), c)
}

fn same(online: &OnlineState, b: &Board, what: &str) {
    let (a, z) = (online.violations(), batch(b, online.types()));
    let texts = |v: &[Violation]| v.iter().map(|x| x.message.clone()).collect::<Vec<_>>();
    assert_eq!(texts(&a), texts(&z), "{what}: messages");
    assert_eq!(a, z, "{what}: violations");
}

#[test]
fn a_new_state_lists_what_the_batch_check_lists() {
    let types = all_types();
    assert!(!types.contains(&RuleType::UnRoutedNet), "batch only");
    for (name, b) in [("clean", clean_board()), ("zoo", zoo_board())] {
        let s = OnlineState::new(&b, &types);
        same(&s, &b, name);
        if name == "clean" {
            assert!(s.is_empty());
        } else {
            // every kind of the zoo except the net in pieces
            let kinds: BTreeSet<ViolationKind> = s.violations().iter().map(|v| v.detail).collect();
            for k in [
                ViolationKind::Short,
                ViolationKind::Clearance,
                ViolationKind::Keepout,
                ViolationKind::BoardEdge,
                ViolationKind::UnconnectedPin,
                ViolationKind::UnpouredPolygon,
                ViolationKind::Width,
                ViolationKind::RoutingLayer,
                ViolationKind::ViaStyle,
                ViolationKind::HoleSize,
                ViolationKind::HoleToHole,
                ViolationKind::AnnularRing,
                ViolationKind::Height,
            ] {
                assert!(kinds.contains(&k), "{k:?} missing");
            }
            assert!(!kinds.contains(&ViolationKind::UnroutedNet));
        }
    }
    // a list of types: only those, and never Un-Routed Net
    let b = zoo_board();
    let only: BTreeSet<RuleType> = [RuleType::Width, RuleType::UnRoutedNet]
        .into_iter()
        .collect();
    let s = OnlineState::new(&b, &only);
    assert_eq!(s.types().iter().collect::<Vec<_>>(), vec![&RuleType::Width]);
    assert_eq!(s.len(), 1);
    same(&s, &b, "width only");
}

#[test]
fn copper_edits_update_without_a_rebuild_and_stay_equal_to_the_batch_check() {
    let types = q041_types();
    let mut b = clean_board();
    let mut s = OnlineState::new(&b, &types);
    assert!(s.is_empty());
    let top = Layer::Copper(0);
    let net_b = b.nets().iter().find(|n| n.name == "B").unwrap().id;
    let track_a = b
        .tracks()
        .iter()
        .find(|t| b.net_name(t.net) == Some("A"))
        .unwrap()
        .id;
    let step = |s: &mut OnlineState, b: &mut Board, what: &str, f: &dyn Fn(&mut BoardBuilder)| {
        let (nb, c) = edit(b, f);
        *b = nb;
        let d = s.update(b, Some(&c), &types);
        same(s, b, what);
        d
    };

    // a track of another net dropped 100 µm beside net A's track: one clearance violation appears
    let mut new_track = None;
    let (nb, c) = edit(&b, |e| {
        new_track = Some(e.add_track(
            top,
            p(6_000, 10_350),
            p(8_000, 10_350),
            250 * UM,
            Some(net_b),
        ));
    });
    b = nb;
    let d = s.update(&b, Some(&c), &types);
    let t = new_track.unwrap();
    assert!(!d.rebuilt, "{:?}", s.last_rebuild());
    assert_eq!((d.removed.len(), d.added.len()), (0, 1), "{d:?}");
    assert_eq!(d.added[0].detail, ViolationKind::Clearance);
    assert!(
        d.added[0]
            .message
            .starts_with("Clearance: 0.100 mm < 0.200 mm"),
        "{}",
        d.added[0].message
    );
    assert_eq!(d.added[0].rule_name, "Clearance");
    same(&s, &b, "track added");

    // moved further away: the violation is gone; moved back: it is there again
    let d = step(&mut s, &mut b, "moved away", &|e| {
        e.translate(t, p(0, 2_000));
    });
    assert!(
        !d.rebuilt && d.added.is_empty() && d.removed.len() == 1,
        "{d:?}"
    );
    assert!(s.is_empty());
    let d = step(&mut s, &mut b, "moved back", &|e| {
        e.translate(t, p(0, -2_000));
    });
    assert!(
        !d.rebuilt && d.added.len() == 1 && d.removed.is_empty(),
        "{d:?}"
    );

    // moved onto the other track: a short (listed first) with the clearance row changed
    let d = step(&mut s, &mut b, "onto the track", &|e| {
        e.translate(t, p(0, -350));
    });
    assert!(!d.rebuilt);
    assert_eq!(s.violations()[0].detail, ViolationKind::Short);

    // made too thin: a width violation of the same object joins
    let d = step(&mut s, &mut b, "thin", &|e| {
        e.track_mut(t).unwrap().width = 100 * UM;
    });
    assert!(!d.rebuilt);
    assert!(s
        .violations()
        .iter()
        .any(|v| v.detail == ViolationKind::Width));

    // removed: everything it caused is gone
    let d = step(&mut s, &mut b, "removed", &|e| {
        e.remove(t);
    });
    assert!(!d.rebuilt && d.added.is_empty(), "{d:?}");
    assert!(s.is_empty(), "{:?}", s.violations());

    // a via with a small hole next to the existing via: hole size, hole to hole; then moved off the board edge
    let mut via = None;
    let (nb, c) = edit(&b, |e| {
        let a = e.board().nets().iter().find(|n| n.name == "A").unwrap().id;
        via = Some(e.add_via(p(5_450, 10_000), 600 * UM, 200 * UM, Some(a)));
    });
    b = nb;
    let d = s.update(&b, Some(&c), &types);
    assert!(!d.rebuilt, "{:?}", s.last_rebuild());
    same(&s, &b, "via added");
    let kinds: BTreeSet<ViolationKind> = s.violations().iter().map(|v| v.detail).collect();
    assert!(
        kinds.contains(&ViolationKind::HoleSize) && kinds.contains(&ViolationKind::HoleToHole),
        "{kinds:?}"
    );
    let via = via.unwrap();
    let d = step(&mut s, &mut b, "via to the edge", &|e| {
        e.translate(via, p(-5_300, 0));
    });
    assert!(!d.rebuilt);
    assert!(s
        .violations()
        .iter()
        .any(|v| v.detail == ViolationKind::BoardEdge));

    // the component moved onto net A's track: its pad of net B shorts it; the journal names component and pads
    let comp = b.components().iter().next().unwrap().id;
    let d = step(&mut s, &mut b, "component moved", &|e| {
        e.translate(comp, p(-3_000, 0));
    });
    assert!(!d.rebuilt, "{:?}", s.last_rebuild());
    assert!(s
        .violations()
        .iter()
        .any(|v| v.detail == ViolationKind::Short));
    let _ = (track_a, ObjKind::Track);
}

#[test]
fn an_unconnected_pin_follows_the_track_that_ends_on_it() {
    let types = all_types();
    let mut b = zoo_board();
    let mut s = OnlineState::new(&b, &types);
    let n0 = s
        .violations()
        .iter()
        .filter(|v| v.detail == ViolationKind::UnconnectedPin)
        .count();
    assert_eq!(n0, 1);
    // a track without a net that ends on the pad of U1: the pin is no longer un-connected
    let mut t = None;
    let (nb, c) = edit(&b, |e| {
        t = Some(e.add_track(
            Layer::Copper(0),
            p(10_000, 25_000),
            p(13_000, 25_000),
            250 * UM,
            None,
        ));
    });
    b = nb;
    let d = s.update(&b, Some(&c), &types);
    assert!(!d.rebuilt, "{:?}", s.last_rebuild());
    same(&s, &b, "track on the pin");
    assert!(
        d.removed
            .iter()
            .any(|v| v.detail == ViolationKind::UnconnectedPin),
        "{d:?}"
    );
    // the track moved away: the pin is un-connected again (the pad itself was not edited)
    let (nb, c) = edit(&b, |e| {
        e.translate(t.unwrap(), p(0, 5_000));
    });
    b = nb;
    let d = s.update(&b, Some(&c), &types);
    assert!(!d.rebuilt);
    same(&s, &b, "track off the pin");
    assert!(
        d.added
            .iter()
            .any(|v| v.detail == ViolationKind::UnconnectedPin),
        "{d:?}"
    );
}

#[test]
fn other_edits_rebuild_and_stay_equal_to_the_batch_check() {
    let types = q041_types();
    let mut b = zoo_board();
    let mut s = OnlineState::new(&b, &types);
    let before = s.len();

    // no journal (undo / redo of a structural edit)
    let (nb, _) = edit(&b, |e| {
        let w = e
            .board()
            .tracks()
            .iter()
            .find(|t| t.width == 100 * UM)
            .unwrap()
            .id;
        e.track_mut(w).unwrap().width = 250 * UM;
    });
    b = nb;
    let d = s.update(&b, None, &types);
    assert!(d.rebuilt && s.last_rebuild().is_some());
    assert_eq!(
        (d.removed.len(), d.added.len()),
        (1, 0),
        "only the width row leaves: {d:?}"
    );
    assert_eq!(d.removed[0].detail, ViolationKind::Width);
    assert_eq!(s.len(), before - 1);
    same(&s, &b, "no journal");

    // a rule edit (not journaled as an object edit): the clearance rule asks for less
    let (nb, c) = edit(&b, |e| {
        let id = e
            .board()
            .rules()
            .iter()
            .find(|r| r.name == "Clearance")
            .unwrap()
            .id;
        e.rule_mut(id).unwrap().kind = tr_model::RuleKind::Clearance { gap: 50 * UM };
    });
    b = nb;
    let d = s.update(&b, Some(&c), &types);
    assert!(d.rebuilt);
    assert!(
        d.removed
            .iter()
            .any(|v| v.detail == ViolationKind::Clearance),
        "{d:?}"
    );
    same(&s, &b, "rule edit");

    // a polygon poured: Modified Polygon leaves
    let (nb, c) = edit(&b, |e| {
        let id = e.board().polygons().iter().next().unwrap().id;
        let outline = e.board().polygon(id).unwrap().outline.clone();
        e.polygon_mut(id).unwrap().fill = Some(vec![tr_model::Shape::new(outline)]);
    });
    b = nb;
    let d = s.update(&b, Some(&c), &types);
    assert!(d.rebuilt);
    assert!(
        d.removed
            .iter()
            .any(|v| v.detail == ViolationKind::UnpouredPolygon),
        "{d:?}"
    );
    same(&s, &b, "polygon poured");

    // a track into the poured copper (stored fill = region pieces of the poured view): fast path, clearance to the pour
    let (nb, c) = edit(&b, |e| {
        let n = e.net("INTO_POUR");
        e.add_track(
            Layer::Copper(0),
            p(18_000, 26_000),
            p(19_900, 26_000),
            200 * UM,
            Some(n),
        );
    });
    b = nb;
    let d = s.update(&b, Some(&c), &types);
    assert!(d.rebuilt, "a new net rebuilds");
    same(&s, &b, "track at the pour");
    let net = b.nets().iter().find(|n| n.name == "INTO_POUR").unwrap().id;
    let t = b.tracks().iter().find(|t| t.net == Some(net)).unwrap().id;
    let (nb, c) = edit(&b, |e| {
        e.translate(t, p(50, 0));
    });
    b = nb;
    let d = s.update(&b, Some(&c), &types);
    assert!(!d.rebuilt, "{:?}", s.last_rebuild());
    same(&s, &b, "track moved at the pour");
    assert!(
        s.violations()
            .iter()
            .any(|v| v.detail == ViolationKind::Clearance
                && v.message.contains("Polygon NOT_POURED")),
        "{:?}",
        s.violations()
            .iter()
            .map(|v| &v.message)
            .collect::<Vec<_>>()
    );

    // the keep-out region moved onto the pad (the 50 µm rule had let the old gap pass); the types changed
    let (nb, c) = edit(&b, |e| {
        let k = e
            .board()
            .regions()
            .iter()
            .find(|r| r.layer == Layer::KeepOut)
            .unwrap()
            .id;
        e.translate(k, p(1_000, 0));
    });
    b = nb;
    let d = s.update(&b, Some(&c), &types);
    assert!(d.rebuilt);
    assert!(
        d.added.iter().any(|v| v.detail == ViolationKind::Keepout),
        "{d:?}"
    );
    same(&s, &b, "keep-out moved");
    let fewer: BTreeSet<RuleType> = types
        .iter()
        .filter(|t| **t != RuleType::Height)
        .cloned()
        .collect();
    let d = s.update(&b, Some(&[]), &fewer);
    assert!(d.rebuilt);
    assert_eq!(d.removed.len(), 1);
    assert_eq!(d.removed[0].detail, ViolationKind::Height);
    same(&s, &b, "types changed");
    // nothing changed: nothing happens
    let d = s.update(&b, Some(&[]), &fewer);
    assert!(!d.rebuilt && d.is_empty());
}

/// A board with an internal plane: the plane copper is computed geometry that follows every drill edit.
#[test]
fn a_plane_layer_follows_the_edits() {
    use tr_model::{CopperKind, StackEntry};
    let types = all_types();
    let mut e = tr_model::Board::builder(4, 1600 * UM);
    e.outline_rect(tr_model::Rect::new(p(0, 0), p(40_000, 30_000)));
    zoo_rules(&mut e);
    let mut st = e.board().stackup().clone();
    for x in st.entries.iter_mut() {
        if let StackEntry::Copper {
            index,
            kind,
            plane_net,
            ..
        } = x
        {
            if *index == 1 {
                *kind = CopperKind::Plane;
                *plane_net = Some("GND".to_string());
            }
        }
    }
    e.stackup(st);
    let (gnd, a) = (e.net("GND"), e.net("A"));
    let top = Layer::Copper(0);
    e.add_via(p(10_000, 10_000), 600 * UM, 300 * UM, Some(gnd));
    let va = e.add_via(p(20_000, 10_000), 600 * UM, 300 * UM, Some(a));
    let t = e.add_track(top, p(20_000, 10_000), p(30_000, 10_000), 250 * UM, Some(a));
    let mut b = e.build();
    assert_ne!(
        tr_geom::plane::plane_mask(&b),
        0,
        "the board has a plane layer"
    );
    let mut s = OnlineState::new(&b, &types);
    same(&s, &b, "plane board");
    let n0 = s.len();
    let mut step = |b: &mut Board, what: &str, f: &dyn Fn(&mut BoardBuilder)| {
        let (nb, c) = edit(b, f);
        *b = nb;
        let d = s.update(b, Some(&c), &types);
        assert!(!d.rebuilt, "{what}: {:?}", s.last_rebuild());
        same(&s, b, what);
        s.len()
    };
    step(&mut b, "via of another net moved", &|e| {
        e.translate(va, p(1_000, 3_000));
    });
    step(&mut b, "track moved", &|e| {
        e.translate(t, p(0, 3_000));
    });
    // a second via of net A 100 µm (hole to hole) beside the first
    let n = step(&mut b, "via added", &|e| {
        e.add_via(p(21_400, 13_000), 600 * UM, 300 * UM, Some(a));
    });
    assert!(n > n0, "hole to hole");
    let n = step(&mut b, "via removed", &|e| {
        e.remove(va);
    });
    // the hole-to-hole row is gone; the track is free on both sides of the second via, which is no end of it
    assert_eq!(n, n0 + 1);
}

/// An object inside a model `Keepout` (a rule area) has no gap to compare: it was found and then left out of the list.
#[test]
fn an_object_in_a_keep_out_area_is_listed_and_follows_the_edits() {
    let top = Layer::Copper(0);
    let types = q041_types();
    let area = |r: tr_model::Rect| {
        tr_model::KeepoutGeom::Area(tr_model::Shape::new(tr_model::Contour::rect(r)))
    };
    let mut e = BoardBuilder::from_board(clean_board());
    let net = e.net("KEPT");
    let ko = e.add_keepout(
        tr_model::LayerSet::One(top),
        area(tr_model::Rect::new(
            p(200_000, 200_000),
            p(204_000, 204_000),
        )),
        tr_model::KeepoutRestrict::default(),
    );
    let across = e.add_track(
        top,
        p(199_000, 202_000),
        p(205_000, 202_000),
        200 * UM,
        Some(net),
    );
    // its round end touches the edge of the area
    e.add_track(
        top,
        p(197_000, 203_000),
        p(199_900, 203_000),
        200 * UM,
        Some(net),
    );
    let mut b = e.build();
    let listed = |v: &[Violation]| -> Vec<(Vec<u64>, String)> {
        v.iter()
            .filter(|v| v.detail == ViolationKind::Keepout)
            .map(|v| (v.objects.iter().map(|o| o.0).collect(), v.message.clone()))
            .collect()
    };
    let want = vec![(
        vec![across.0],
        "Keep-out: Track (KEPT) is inside Keep-out on Top Layer".to_string(),
    )];
    let mut s = OnlineState::new(&b, &types);
    assert_eq!(listed(&s.violations()), want);
    for (d, there) in [(p(0, 10_000), false), (p(0, -10_000), true)] {
        let (next, changes) = edit(&b, |e| assert!(e.translate(across, d)));
        b = next;
        s.update(&b, Some(&changes), &types);
        same(&s, &b, "track moved");
        assert_eq!(!listed(&s.violations()).is_empty(), there);
    }
    let (next, changes) = edit(&b, |e| assert!(e.remove(ko).is_some()));
    s.update(&next, Some(&changes), &types);
    same(&s, &next, "keep-out removed");
    assert!(listed(&s.violations()).is_empty());
}
