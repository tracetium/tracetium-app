//! Per object-kind clearance tables (tr-model 0.12.0 `RuleKind::ClearanceObjects`, RefEDA's
//! `OBJECTCLEARANCES`): a pair's gap replaces the rule's gap for that pair of object kinds,
//! drills are "Hole" objects of their own (pad drills imported as items, a via's drill sits its
//! ring inside the via), and the resolver otherwise agrees with `Board::clearance_between`.

use tr_model::{mm, Board, BoardBuilder, Hole, Layer, PadShape, Point, Rect, RuleKind, Scope};
use tr_route::geom::{dist_point_seg, Pt};
use tr_route::item::{ClearanceProvider, Item, ItemId, Shape};
use tr_route::model::{has_hole_pairs, import, update, BoardRules};
use tr_route::router::{RouteMode, RouteSettings, Router};
use tr_route::world::World;

fn base_builder() -> BoardBuilder {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
    b
}

/// A plain 0.15 mm rule with a table entry `(a, b, gap)`, both as the reader emits them.
fn add_rule_with_table(b: &mut BoardBuilder, pairs: Vec<(&str, &str, i64)>) {
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: mm(0.15) },
    );
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::ClearanceObjects {
            pairs: pairs
                .into_iter()
                .map(|(a, b, g)| (a.to_string(), b.to_string(), g))
                .collect(),
        },
    );
}

fn violations(w: &World, cp: &dyn ClearanceProvider) -> Vec<(ItemId, ItemId)> {
    let mut v = Vec::new();
    for it in w.iter() {
        for o in w.colliding(it, cp) {
            if it.id < o {
                v.push((it.id, o));
            }
        }
    }
    v
}

/// Board: a plated pad with a thin ring (land 0.8 mm, drill 0.6 mm) in the middle of the
/// straight path of a 0.2 mm track whose centre line passes 0.7 mm from the pad centre.
fn thin_ring_board(table: bool) -> (Board, tr_model::NetId) {
    let mut b = base_builder();
    let n1 = b.net("N1");
    let n2 = b.net("N2");
    if table {
        add_rule_with_table(&mut b, vec![("Track", "Hole", mm(0.5))]);
    } else {
        b.add_rule(
            "Clearance",
            1,
            Scope::All,
            Scope::All,
            RuleKind::Clearance { gap: mm(0.15) },
        );
    }
    b.add_th_pad(
        None,
        "1",
        Point::mm(20.0, 15.0),
        PadShape::round(mm(0.8)),
        Hole::round(mm(0.6), true),
        Some(n2),
    );
    (b.build(), n1)
}

/// Track ↔ hole gap of the table: the track edge stays ≥ drill radius + 0.5 mm from the pad
/// centre (the land alone needs 0.4 + 0.15 mm); without the table the straight line is legal.
#[test]
fn track_keeps_the_hole_gap_of_the_table() {
    let (board, n1) = thin_ring_board(true);
    assert!(has_hole_pairs(&board));
    let w = import(&board);
    assert!(w.pad_drills());
    assert_eq!(w.iter().filter(|it| w.is_drill(it.id)).count(), 1);
    let cp = BoardRules::with_overrides(&board, &w);
    assert!(cp.has_kind_tables());
    assert!(cp.max_clearance() >= mm(0.5));
    let mut settings = RouteSettings::from_rules(&board, Some(n1), 0, RouteMode::Walkaround);
    settings.width = mm(0.2);
    let mut r = Router::new(&w, &cp, settings.clone());
    r.start(Point::mm(5.0, 14.3), 0, n1).unwrap();
    let pv = r.update(Point::mm(35.0, 14.3)).unwrap();
    assert!(pv.reached);
    let tx = r.commit().unwrap();
    let mut w2 = w.clone();
    for it in &tx.added {
        w2.insert(it.clone());
    }
    assert!(violations(&w2, &cp).is_empty());
    let pc: Pt = Point::mm(20.0, 15.0);
    let min_d = tx
        .added
        .iter()
        .filter_map(|it| match it.shape {
            Shape::Track { a, b, width, .. } => Some(dist_point_seg(pc, a, b) - width as f64 / 2.0),
            _ => None,
        })
        .fold(f64::MAX, f64::min);
    assert!(min_d >= (mm(0.3) + mm(0.5)) as f64 - 2.0, "gap {min_d}");

    // plain rule: the drill is no item of its own and the straight line is legal
    let (plain, n1) = thin_ring_board(false);
    let w = import(&plain);
    assert!(!w.pad_drills());
    assert_eq!(w.iter().filter(|it| w.is_drill(it.id)).count(), 0);
    let cp = BoardRules::with_overrides(&plain, &w);
    assert!(!cp.has_kind_tables());
    let mut r = Router::new(&w, &cp, settings);
    r.start(Point::mm(5.0, 14.3), 0, n1).unwrap();
    let pv = r.update(Point::mm(35.0, 14.3)).unwrap();
    assert!(
        pv.reached && pv.items.len() == 1,
        "straight under the plain rule"
    );
}

/// A via's drill lies its ring inside the via: required gap = max(via gap, hole gap − ring),
/// with the session's via hole for new vias and the stored hole for imported ones.
#[test]
fn via_drill_gap_subtracts_the_ring() {
    let mut b = base_builder();
    let n1 = b.net("N1");
    let n2 = b.net("N2");
    add_rule_with_table(&mut b, vec![("Track", "Hole", mm(0.5))]);
    let v = b.add_via(Point::mm(10.0, 10.0), mm(0.8), mm(0.4), Some(n2));
    let board = b.build();
    let w = import(&board);
    let mut settings = RouteSettings::from_rules(&board, Some(n1), 0, RouteMode::Walkaround);
    settings.via_hole = mm(0.3);
    let cp = BoardRules::for_session(&board, &w, &settings, &[tr_route::item::net_of(Some(n1))]);
    let track = Item {
        id: 0,
        net: tr_route::item::net_of(Some(n1)),
        shape: Shape::Track {
            a: Point::mm(1.0, 1.0),
            b: Point::mm(2.0, 1.0),
            width: mm(0.2),
            layer: 0,
        },
        locked: false,
    };
    // imported via: ring (0.8 − 0.4) / 2 = 0.2 → 0.5 − 0.2 = 0.3 mm
    let imported = w.get(v.0).unwrap().clone();
    assert_eq!(cp.clearance(&imported, &track), mm(0.3));
    // new via 0.6 / 0.3 (assumed drill: the larger of the session's 0.3 and the board's 0.4):
    // ring 0.1 → 0.4 mm
    let new_via = Item {
        id: 1 << 50,
        net: tr_route::item::net_of(Some(n2)),
        shape: Shape::Via {
            p: Point::mm(5.0, 5.0),
            diameter: mm(0.6),
            layers: (0, 1),
        },
        locked: false,
    };
    assert_eq!(cp.clearance(&new_via, &track), mm(0.4));
    assert_eq!(cp.clearance(&track, &new_via), mm(0.4));
    // a fat ring: the via's own 0.15 mm gap wins
    let fat = Item {
        shape: Shape::Via {
            p: Point::mm(5.0, 5.0),
            diameter: mm(1.6),
            layers: (0, 1),
        },
        ..new_via.clone()
    };
    assert_eq!(cp.clearance(&fat, &track), mm(0.15));
    // via ↔ via: both drills, but no Hole–Hole / Via–Hole pair → the rule gap
    let other = Item {
        net: tr_route::item::net_of(Some(n1)),
        ..new_via.clone()
    };
    assert_eq!(cp.clearance(&other, &imported), mm(0.15));
}

/// Kind pairs replace the rule gap in both orders; kinds without a pair keep the rule gap;
/// a table of a lower-priority rule never applies to a pair a higher rule resolves.
#[test]
fn kind_pairs_replace_the_winning_rules_gap() {
    let mut b = base_builder();
    let hv = b.net("HV");
    let n1 = b.net("N1");
    b.add_net_class("HighVoltage", vec![hv]);
    b.add_rule(
        "hv",
        1,
        Scope::NetClass("HighVoltage".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(1.0) },
    );
    b.add_rule(
        "hv",
        1,
        Scope::NetClass("HighVoltage".into()),
        Scope::All,
        RuleKind::ClearanceObjects {
            pairs: vec![("SMDPad".into(), "Track".into(), mm(2.0))],
        },
    );
    add_rule_with_table(&mut b, vec![("Track", "SMDPad", mm(0.3))]);
    // both rules sit at priority 1: the hv rule was added first (lower id) and wins
    let pad_hv = b.add_smd_pad(
        None,
        "1",
        Point::mm(10.0, 10.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        Some(hv),
    );
    let pad_n1 = b.add_smd_pad(
        None,
        "2",
        Point::mm(20.0, 10.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        Some(n1),
    );
    let t_hv = b.add_track(
        Layer::Copper(0),
        Point::mm(1.0, 20.0),
        Point::mm(5.0, 20.0),
        mm(0.2),
        Some(hv),
    );
    let t_n1 = b.add_track(
        Layer::Copper(0),
        Point::mm(1.0, 25.0),
        Point::mm(5.0, 25.0),
        mm(0.2),
        Some(n1),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::with_overrides(&board, &w);
    let item_of = |o: tr_model::ObjectId| {
        w.iter()
            .find(|it| w.origin(it.id) == Some(o))
            .unwrap()
            .clone()
    };
    let (p_hv, p_n1) = (item_of(pad_hv.into()), item_of(pad_n1.into()));
    let (t_hv, t_n1) = (item_of(t_hv.into()), item_of(t_n1.into()));
    // HV track ↔ N1 pad and HV pad ↔ N1 track: the hv rule's SMDPad–Track pair (both orders)
    assert_eq!(cp.clearance(&t_hv, &p_n1), mm(2.0));
    assert_eq!(cp.clearance(&p_n1, &t_hv), mm(2.0));
    assert_eq!(cp.clearance(&p_hv, &t_n1), mm(2.0));
    // HV track ↔ N1 track: hv rule, no Track–Track pair → its gap
    assert_eq!(cp.clearance(&t_hv, &t_n1), mm(1.0));
    // pad ↔ pad: hv rule gap
    assert_eq!(cp.clearance(&p_hv, &p_n1), mm(1.0));
    assert!(cp.max_clearance() >= mm(2.0));
}

/// Without a matching pair the per-kind resolver gives exactly `Board::clearance_between` on
/// a board with net-class, component and kind-query scopes and pad overrides.
#[test]
fn resolver_agrees_with_the_model_without_matching_pairs() {
    let mut b = base_builder();
    let nets: Vec<_> = (0..4).map(|i| b.net(&format!("N{i}"))).collect();
    b.add_net_class("Wide", vec![nets[1]]);
    let comp = b.add_component("U1", "FP", Point::mm(30.0, 20.0), 0.0, tr_model::Side::Top);
    b.add_rule(
        "wide",
        2,
        Scope::NetClass("Wide".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(0.6) },
    );
    b.add_rule(
        "pads",
        3,
        Scope::Query("IsPad".into()),
        Scope::Query("IsVia".into()),
        RuleKind::Clearance { gap: mm(0.45) },
    );
    b.add_rule(
        "u1",
        1,
        Scope::Component("U1".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(0.35) },
    );
    b.add_rule(
        "raw",
        1,
        Scope::Query("HasFootprint('X') and IsPad".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(3.0) },
    );
    add_rule_with_table(&mut b, vec![("Text", "Text", mm(9.0))]);
    for (i, n) in nets.iter().enumerate() {
        let x = 4.0 + 8.0 * i as f64;
        b.add_track(
            Layer::Copper((i % 2) as u8),
            Point::mm(x, 2.0),
            Point::mm(x, 8.0),
            mm(0.2),
            Some(*n),
        );
        b.add_via(Point::mm(x, 10.0), mm(0.6), mm(0.3), Some(*n));
        b.add_arc(
            Layer::Copper(0),
            Point::mm(x, 16.0),
            mm(1.0),
            0.0,
            90.0,
            mm(0.2),
            Some(*n),
        );
        let p = b.add_smd_pad(
            (i == 2).then_some(comp),
            "1",
            Point::mm(x, 22.0),
            Layer::Copper(0),
            PadShape::round(mm(1.0)),
            Some(*n),
        );
        if i == 3 {
            b.pad_mut(p).unwrap().clearance = Some(mm(0.7));
        }
        b.add_th_pad(
            None,
            "2",
            Point::mm(x, 26.0),
            PadShape::round(mm(1.2)),
            Hole::round(mm(0.7), true),
            Some(*n),
        );
    }
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::with_overrides(&board, &w);
    assert!(cp.has_kind_tables());
    let items: Vec<&Item> = w.iter().filter(|it| w.origin(it.id).is_some()).collect();
    let mut checked = 0;
    for a in &items {
        for b2 in &items {
            if a.net == b2.net {
                continue;
            }
            let (Some(oa), Some(ob)) = (w.origin(a.id), w.origin(b2.id)) else {
                continue;
            };
            let layer = match (&a.shape, &b2.shape) {
                (Shape::Track { layer, .. } | Shape::Poly { layer, .. }, _)
                | (_, Shape::Track { layer, .. } | Shape::Poly { layer, .. }) => *layer,
                _ => 0,
            };
            let want = board.clearance_between(oa, ob, Layer::Copper(layer));
            assert_eq!(cp.clearance(a, b2), want, "{oa:?} {ob:?} on {layer}");
            checked += 1;
        }
    }
    assert!(checked > 300, "{checked}");
}

/// An edit that adds a "Hole" table changes which items exist: the incremental update refuses
/// it (full re-import), and the re-import has the pad drills.
#[test]
fn hole_table_edit_needs_a_full_import() {
    let mut b = base_builder();
    let n = b.net("N");
    b.add_th_pad(
        None,
        "1",
        Point::mm(20.0, 15.0),
        PadShape::round(mm(1.2)),
        Hole::round(mm(0.7), true),
        Some(n),
    );
    let board = b.build();
    let mut w = import(&board);
    assert!(!w.pad_drills());
    let mut bb = BoardBuilder::from_board(board);
    bb.take_changes();
    add_rule_with_table(&mut bb, vec![("Hole", "Track", mm(0.4))]);
    let changes = bb.take_changes();
    let after = bb.build();
    assert!(!update(&mut w, &after, &changes));
    let w = import(&after);
    assert!(w.pad_drills());
    assert_eq!(w.iter().filter(|it| w.is_drill(it.id)).count(), 1);
    // a table without a Hole pair keeps the incremental path
    let mut bb = BoardBuilder::from_board(after.clone());
    bb.take_changes();
    bb.add_rule(
        "x",
        5,
        Scope::All,
        Scope::All,
        RuleKind::ClearanceObjects {
            pairs: vec![("Track".into(), "Via".into(), mm(0.2))],
        },
    );
    let changes = bb.take_changes();
    let after2 = bb.build();
    let mut w2 = import(&after);
    assert!(update(&mut w2, &after2, &changes));
}

/// Slot and offset drills follow the pad: a capsule per layer along the slot, centred at the
/// rotated offset (plated pad on a board with a "Hole" table, so the drill is imported).
#[test]
fn slotted_drill_is_a_capsule() {
    let mut b = base_builder();
    let n = b.net("N");
    add_rule_with_table(&mut b, vec![("Track", "Hole", mm(0.4))]);
    let h = Hole {
        kind: tr_model::HoleKind::Slot {
            length: mm(3.0),
            rotation: 0.0,
        },
        offset: Point::mm(1.0, 0.0),
        ..Hole::round(mm(1.0), true)
    };
    let p = b.add_th_pad(
        None,
        "1",
        Point::mm(20.0, 15.0),
        PadShape::round(mm(4.0)),
        h,
        Some(n),
    );
    b.pad_mut(p).unwrap().rotation = 90.0;
    let board = b.build();
    let w = import(&board);
    let drills: Vec<&Item> = w.iter().filter(|it| w.is_drill(it.id)).collect();
    assert_eq!(drills.len(), 2, "one capsule per copper layer");
    for d in drills {
        let Shape::Track { a, b, width, .. } = d.shape else {
            panic!("slot is a capsule: {:?}", d.shape)
        };
        assert_eq!(width, mm(1.0));
        // pad rotated 90°: offset (1, 0) → (0, 1); the slot runs along y, 3 mm end to end
        let mid = Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2);
        assert!(
            (mid.x - mm(20.0)).abs() <= 1 && (mid.y - mm(16.0)).abs() <= 1,
            "{mid:?}"
        );
        assert!((a.x - b.x).abs() <= 1 && ((a.y - b.y).abs() - mm(2.0)).abs() <= 2);
    }
}

/// Dense 2-layer board whose clearance rule has a 2× gap for every kind ↔ "Hole" pair, with
/// 40 thin-ring through pads; generator copper that violates the table is dropped until the
/// board is clean. Returns (board, rule clearance, hole gap).
fn hole_table_board() -> (Board, i64, i64) {
    use tr_route::gen::{dense_two_layer_board, DenseBoardSpec, Rng, MM};
    let spec = DenseBoardSpec {
        pitch: 2 * MM,
        fill_percent: 40,
        vias: 60,
        pads: 20,
        seed: 7,
        ..DenseBoardSpec::default()
    };
    let c = spec.clearance;
    let hole_gap = 2 * c;
    let mut b = BoardBuilder::from_board(dense_two_layer_board(&spec));
    let kinds = [
        "Arc", "Track", "SMDPad", "THPad", "Via", "Fill", "Poly", "Region",
    ];
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: c },
    );
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::ClearanceObjects {
            pairs: kinds
                .iter()
                .map(|k| (k.to_string(), "Hole".to_string(), hole_gap))
                .collect(),
        },
    );
    let mut rng = Rng::new(77);
    for i in 0..40 {
        let n = b.net(&format!("TH{i}"));
        b.add_th_pad(
            None,
            "1",
            Pt::new(rng.range(2 * MM, 38 * MM), rng.range(2 * MM, 38 * MM)),
            PadShape::round(MM * 9 / 10),
            Hole::round(MM * 7 / 10, true),
            Some(n),
        );
    }
    let mut board = b.build();
    // drop copper that violates the table, until the board is clean
    loop {
        let w = import(&board);
        let cp = BoardRules::with_overrides(&board, &w);
        let v = violations(&w, &cp);
        if v.is_empty() {
            break;
        }
        let mut bb = BoardBuilder::from_board(board.clone());
        let mut gone = std::collections::BTreeSet::new();
        for (x, y) in v {
            // keep the through pads (added last): drop the generator copper
            let o = [w.origin(x), w.origin(y)].into_iter().flatten().min();
            if let Some(o) = o {
                if gone.insert(o) {
                    bb.remove(o);
                }
            }
        }
        board = bb.build();
    }
    let n_drills = board.pads().iter().filter(|p| p.hole.is_some()).count();
    assert!(n_drills >= 20, "{n_drills} through pads left");
    (board, c, hole_gap)
}

/// Applies `edit` to `bn`, re-imports and asserts the board is clean for the per-kind
/// resolver; then the independent check: every track / arc / via of `nets` keeps the table
/// gap to every drill (pad and via holes) of another net. Returns the board after the edit,
/// the number of new vias of `nets` and of tight copper–drill pairs (within one clearance of
/// the gap).
fn apply_and_check_drills(
    bn: &Board,
    edit: &tr_route::model::ModelEdit,
    nets: &[tr_model::NetId],
    hole_gap: i64,
    c: i64,
    what: &str,
) -> (Board, usize, usize) {
    let mut bb = BoardBuilder::from_board(bn.clone());
    tr_route::model::apply(edit, &mut bb);
    let after = bb.build();
    let w2 = import(&after);
    let cp2 = BoardRules::with_overrides(&after, &w2);
    let v = violations(&w2, &cp2);
    assert!(v.is_empty(), "{what}: {v:?}");
    let ours = |n: Option<tr_model::NetId>| n.is_some_and(|n| nets.contains(&n));
    let drills: Vec<(Pt, i64)> = after
        .pads()
        .iter()
        .filter(|p| !ours(p.net))
        .filter_map(|p| p.hole.map(|h| (p.position, h.diameter)))
        .chain(
            after
                .vias()
                .iter()
                .filter(|v| !ours(v.net))
                .map(|v| (v.position, v.hole)),
        )
        .collect();
    let (mut vias, mut tight) = (0, 0usize);
    for t in after.tracks().iter().filter(|t| ours(t.net)) {
        for &(p, h) in &drills {
            let d = dist_point_seg(p, t.start, t.end) - (t.width + h) as f64 / 2.0;
            assert!(
                d >= hole_gap as f64 - 2.0,
                "{what}: track {d} from a drill {p:?} {h} {t:?}"
            );
            if d < (hole_gap + c) as f64 {
                tight += 1;
            }
        }
    }
    for a in after.arcs().iter().filter(|a| ours(a.net)) {
        for &(p, h) in &drills {
            // conservative: distance to the arc's circle where the drill's angle lies inside
            // the sweep, else to the nearer end point
            let r = a.radius as f64;
            let (dx, dy) = ((p.x - a.center.x) as f64, (p.y - a.center.y) as f64);
            let ang = dy.atan2(dx).to_degrees().rem_euclid(360.0);
            let s = a.start_angle.rem_euclid(360.0);
            let sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
            let inside = (ang - s).rem_euclid(360.0) <= sweep;
            let d_c = if inside {
                ((dx * dx + dy * dy).sqrt() - r).abs()
            } else {
                let end = |deg: f64| {
                    let t = deg.to_radians();
                    let q = (
                        a.center.x as f64 + r * t.cos(),
                        a.center.y as f64 + r * t.sin(),
                    );
                    ((q.0 - p.x as f64).powi(2) + (q.1 - p.y as f64).powi(2)).sqrt()
                };
                end(a.start_angle).min(end(a.end_angle))
            };
            let d = d_c - (a.width + h) as f64 / 2.0;
            assert!(
                d >= hole_gap as f64 - 5.0,
                "{what}: arc {d} from a drill {p:?} {h}"
            );
        }
    }
    for v in after.vias().iter().filter(|v| ours(v.net)) {
        vias += 1;
        for &(p, h) in &drills {
            let d = tr_model::units::dist2(p, v.position) as f64;
            let d = d.sqrt() - (v.diameter + h) as f64 / 2.0;
            assert!(d >= hole_gap as f64 - 2.0, "{what}: via {d} from a drill");
        }
        // the via's own drill ↔ other nets' tracks and via rings
        for t in after.tracks().iter().filter(|t| !ours(t.net)) {
            let d = dist_point_seg(v.position, t.start, t.end) - (t.width + v.hole) as f64 / 2.0;
            assert!(
                d >= hole_gap as f64 - 2.0,
                "{what}: via drill {d} from a track {t:?}"
            );
        }
        for o in after.vias().iter().filter(|o| !ours(o.net)) {
            let d = (tr_model::units::dist2(o.position, v.position) as f64).sqrt()
                - (o.diameter + v.hole) as f64 / 2.0;
            assert!(
                d >= hole_gap as f64 - 2.0,
                "{what}: via drill {d} from a via"
            );
        }
    }
    (after, vias, tight)
}

/// Router sessions (shove / walkaround, layer changes with vias) on a dense board whose
/// clearance rule has a 2× gap for every kind ↔ "Hole" pair and thin-ring through pads: every
/// commit, applied and re-imported, is clean for the per-kind resolver, and an independent
/// distance check of the new copper against every drill (pad and via holes) holds the table gap.
#[test]
fn hole_gap_fuzz_commits_are_clean() {
    use tr_route::gen::{Rng, MM};
    use tr_route::model::to_model_edit;
    let (board, c, hole_gap) = hole_table_board();
    let (mut commits, mut vias, mut tight) = (0, 0, 0usize);
    for seed in 0..40u64 {
        let mut rng = Rng::new(90_000 + seed);
        let mut b2 = BoardBuilder::from_board(board.clone());
        let net = b2.net(&format!("R{seed}"));
        let bn = b2.build();
        let w = import(&bn);
        let mode = if seed % 2 == 0 {
            RouteMode::Shove
        } else {
            RouteMode::Walkaround
        };
        let settings = RouteSettings::from_rules(&bn, Some(net), 0, mode);
        let cp = BoardRules::for_session(&bn, &w, &settings, &[tr_route::item::net_of(Some(net))]);
        let mut r = Router::new(&w, &cp, settings.clone());
        let p0 = Pt::new(rng.range(2 * MM, 38 * MM), rng.range(2 * MM, 38 * MM));
        if r.start(p0, 0, tr_route::item::net_of(Some(net))).is_err() {
            continue;
        }
        let mut cur = p0;
        for step in 0..5 {
            let c = Pt::new(
                (cur.x + rng.range(-8 * MM, 8 * MM)).clamp(MM, 39 * MM),
                (cur.y + rng.range(-8 * MM, 8 * MM)).clamp(MM, 39 * MM),
            );
            if r.update(c).is_ok_and(|p| p.reached) {
                cur = c;
            }
            if step == 2 && rng.chance(60) {
                let _ = r.switch_layer(1);
            }
        }
        let Ok(tx) = r.commit() else { continue };
        commits += 1;
        let edit = to_model_edit(&tx, &w, settings.via_hole);
        let (_, v, t) =
            apply_and_check_drills(&bn, &edit, &[net], hole_gap, c, &format!("seed {seed}"));
        vias += v;
        tight += t;
    }
    eprintln!(
        "hole-gap fuzz: {commits} commits clean, {vias} new vias, {tight} tight track–drill pairs"
    );
    assert!(commits >= 20, "{commits}");
}

/// The hole-gap fuzz for the other sessions on the same table board: diff-pair routing
/// (walkaround / shove, via pairs on a layer change), single-track length tuning of a routed
/// track (walkaround and shoving meanders) and pair tuning of a routed pair. Every commit,
/// applied and re-imported, is clean for the per-kind resolver and keeps the table gap to every
/// drill in the independent check.
#[test]
fn hole_gap_fuzz_pairs_and_tuning() {
    use tr_route::diffpair::{
        pair_meander_settings, PairMode, PairRouter, PairStyle, PairTuneSession, PairVia,
    };
    use tr_route::gen::{Rng, MM};
    use tr_route::item::net_of;
    use tr_route::model::to_model_edit;
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::{MeanderSettings, MeanderStyle, TuneSession, TuneStatus};
    let (board, c, hole_gap) = hole_table_board();
    // thin via ring (0.05 mm): the drill's hole gap minus the ring exceeds the via gap, so a
    // pair via near other copper is placed by its drill
    let via_hole = MM / 2;
    let via = PairVia {
        diameter: MM * 6 / 10,
        layers: (0, 1),
    };
    let mut st = Stats::default();
    for seed in 0..30u64 {
        let mut rng = Rng::new(95_000 + seed);
        let mut b2 = BoardBuilder::from_board(board.clone());
        let (np, nn) = (b2.net(&format!("P{seed}")), b2.net(&format!("N{seed}")));
        let bn = b2.build();
        let w = import(&bn);
        let style = PairStyle {
            net_p: net_of(Some(np)),
            net_n: net_of(Some(nn)),
            width: MM * 15 / 100,
            gap: MM * 2 / 10,
            layer: 0,
            max_uncoupled: 2 * MM,
        };
        let cp = BoardRules::with_overrides(&bn, &w).new_via_hole(via_hole);
        let mut pr = PairRouter::new(&w, &cp, style);
        pr.mode = if seed % 2 == 0 {
            PairMode::Shove
        } else {
            PairMode::Walkaround
        };
        let h = style.pitch() / 2;
        let c0 = Pt::new(rng.range(3 * MM, 37 * MM), rng.range(3 * MM, 37 * MM));
        pr.start(Pt::new(c0.x, c0.y + h), Pt::new(c0.x, c0.y - h));
        let mut cur = c0;
        for step in 0..4 {
            let q = Pt::new(
                (cur.x + rng.range(-10 * MM, 10 * MM)).clamp(2 * MM, 38 * MM),
                (cur.y + rng.range(-10 * MM, 10 * MM)).clamp(2 * MM, 38 * MM),
            );
            if pr.update(q).is_some_and(|r| r.reached && r.clean) {
                cur = q;
            }
            if step == 1 && rng.chance(50) && pr.switch_layer(1, via).is_ok() {
                st.layer_changes += 1;
            }
        }
        st.pair_sessions += 1;
        let Some(tx) = pr.commit() else { continue };
        st.pair_commits += 1;
        let edit = to_model_edit(&tx, &w, via_hole);
        let (after, v, t) = apply_and_check_drills(
            &bn,
            &edit,
            &[np, nn],
            hole_gap,
            c,
            &format!("pair seed {seed}"),
        );
        st.vias += v;
        st.tight += t;
        // pair tuning of the committed pair: grab its longest P track, drag along it
        let w2 = import(&after);
        let cp2 = BoardRules::with_overrides(&after, &w2).new_via_hole(via_hole);
        let Some((id, a, b)) = longest_track(&w2, style.net_p) else {
            continue;
        };
        let mut ms = pair_meander_settings(&style, MeanderStyle::Accordion);
        ms.max_amplitude = 2 * MM;
        let mut ts = PairTuneSession::new(&w2, &cp2, style, ms, 0.0);
        ts.shove = (seed % 3 == 0).then(ShoveSettings::default);
        if ts.start(id, a).is_err() {
            continue;
        }
        let (lp, ln) = ts.base_lengths().unwrap();
        let extra = if ts.shove.is_some() { 15.0 } else { 4.0 };
        ts.target = (lp + ln) / 2.0 + extra * MM as f64;
        if ts.update(b).is_err() {
            continue;
        }
        let Ok(r) = ts.settle() else { continue };
        st.pair_tunes += 1;
        st.pair_tune_reached += usize::from(r.status == TuneStatus::Reached);
        st.pair_tune_shoved += usize::from(r.shoved_chains > 0);
        let Some(tx) = ts.commit() else { continue };
        st.pair_tune_commits += 1;
        let edit = to_model_edit(&tx, &w2, via_hole);
        let (_, _, t) = apply_and_check_drills(
            &after,
            &edit,
            &[np, nn],
            hole_gap,
            c,
            &format!("pair tune seed {seed}"),
        );
        st.tight += t;
    }
    // single tracks: route, commit, then tune the committed track
    for seed in 0..30u64 {
        let mut rng = Rng::new(97_000 + seed);
        let mut b2 = BoardBuilder::from_board(board.clone());
        let net = b2.net(&format!("T{seed}"));
        let bn = b2.build();
        let w = import(&bn);
        let settings = RouteSettings::from_rules(&bn, Some(net), 0, RouteMode::Walkaround);
        let cp = BoardRules::for_session(&bn, &w, &settings, &[net_of(Some(net))]);
        let mut r = Router::new(&w, &cp, settings.clone());
        let p0 = Pt::new(rng.range(3 * MM, 37 * MM), rng.range(3 * MM, 37 * MM));
        if r.start(p0, 0, net_of(Some(net))).is_err() {
            continue;
        }
        let mut cur = p0;
        for _ in 0..3 {
            let q = Pt::new(
                (cur.x + rng.range(-12 * MM, 12 * MM)).clamp(2 * MM, 38 * MM),
                (cur.y + rng.range(-12 * MM, 12 * MM)).clamp(2 * MM, 38 * MM),
            );
            if r.update(q).is_ok_and(|p| p.reached) {
                cur = q;
            }
        }
        let Ok(tx) = r.commit() else { continue };
        let edit = to_model_edit(&tx, &w, settings.via_hole);
        let (after, _, _) =
            apply_and_check_drills(&bn, &edit, &[net], hole_gap, c, &format!("track {seed}"));
        let w2 = import(&after);
        let cp2 = BoardRules::with_overrides(&after, &w2).new_via_hole(settings.via_hole);
        let Some((id, a, b)) = longest_track(&w2, net_of(Some(net))) else {
            continue;
        };
        let mut ms = MeanderSettings::for_track(settings.width, c);
        ms.max_amplitude = 2 * MM;
        let mut ts = TuneSession::new(&w2, &cp2, ms, 0.0);
        ts.shove = (seed % 2 == 0).then(ShoveSettings::default);
        if ts.start(id, a).is_err() {
            continue;
        }
        let extra = if ts.shove.is_some() { 20.0 } else { 5.0 };
        ts.target = ts.base_length().unwrap() + extra * MM as f64;
        if ts.update(b).is_err() {
            continue;
        }
        let Ok(r) = ts.settle() else { continue };
        st.tunes += 1;
        st.tune_reached += usize::from(r.result.status == TuneStatus::Reached);
        st.tune_shoved += usize::from(r.shoved_chains > 0);
        let Some(tx) = ts.commit() else { continue };
        st.tune_commits += 1;
        let edit = to_model_edit(&tx, &w2, settings.via_hole);
        let (_, _, t) =
            apply_and_check_drills(&after, &edit, &[net], hole_gap, c, &format!("tune {seed}"));
        st.tight += t;
    }
    eprintln!("hole-gap fuzz, pairs and tuning: {st:?}");
    assert!(st.pair_commits >= 10, "{st:?}");
    assert!(st.pair_tune_commits >= 5, "{st:?}");
    assert!(st.tune_commits >= 10, "{st:?}");
}

#[derive(Debug, Default)]
struct Stats {
    pair_sessions: usize,
    pair_commits: usize,
    layer_changes: usize,
    vias: usize,
    pair_tunes: usize,
    pair_tune_commits: usize,
    pair_tune_reached: usize,
    pair_tune_shoved: usize,
    tunes: usize,
    tune_commits: usize,
    tune_reached: usize,
    tune_shoved: usize,
    tight: usize,
}

/// The longest straight track of `net` in `w`: (id, start, end).
fn longest_track(w: &World, net: tr_route::item::NetId) -> Option<(ItemId, Pt, Pt)> {
    w.iter()
        .filter(|it| it.net == net && !it.locked)
        .filter_map(|it| match it.shape {
            Shape::Track { a, b, .. } => Some((tr_model::units::dist2(a, b), it.id, a, b)),
            _ => None,
        })
        .max_by_key(|t| (t.0, std::cmp::Reverse(t.1)))
        .map(|t| (t.1, t.2, t.3))
}

/// Pair vias by their drill: a pair routed towards a foreign track ends at a sweep of
/// distances from it and changes layer there. The via ring is thin (0.05 mm), so the table's
/// via-drill gap minus the ring (0.2 mm) exceeds the via gap (0.125 mm): whenever the via pair
/// is placed, its drills keep the hole gap to the track (independent check), and the sweep has
/// both placed and refused (or moved) via pairs.
#[test]
fn pair_vias_keep_the_drill_gap() {
    use tr_route::diffpair::{PairRouter, PairStyle, PairVia};
    use tr_route::gen::MM;
    use tr_route::item::net_of;
    use tr_route::model::to_model_edit;
    let c = MM / 8;
    let hole_gap = 2 * c;
    let mut b = base_builder();
    let (np, nn, g) = (b.net("P"), b.net("N"), b.net("G"));
    add_rule_with_table(
        &mut b,
        ["Arc", "Track", "SMDPad", "THPad", "Via"]
            .into_iter()
            .map(|k| (k, "Hole", hole_gap))
            .collect(),
    );
    // the rule of add_rule_with_table is 0.15 mm; the sweep only needs hole gap − ring > it
    let x_track = 25 * MM;
    b.add_track(
        Layer::Copper(0),
        Point::new(x_track, MM),
        Point::new(x_track, 29 * MM),
        MM / 5,
        Some(g),
    );
    b.add_track(
        Layer::Copper(1),
        Point::new(x_track, MM),
        Point::new(x_track, 29 * MM),
        MM / 5,
        Some(g),
    );
    let board = b.build();
    let w = import(&board);
    let via_hole = MM / 2;
    let cp = BoardRules::with_overrides(&board, &w).new_via_hole(via_hole);
    let style = PairStyle {
        net_p: net_of(Some(np)),
        net_n: net_of(Some(nn)),
        width: MM * 15 / 100,
        gap: MM * 2 / 10,
        layer: 0,
        max_uncoupled: 2 * MM,
    };
    let via = PairVia {
        diameter: MM * 6 / 10,
        layers: (0, 1),
    };
    let h = style.pitch() / 2;
    let (mut placed, mut refused, mut min_gap) = (0, 0, f64::MAX);
    for k in 0..40 {
        let end = x_track - MM / 2 - k * MM / 50;
        let mut pr = PairRouter::new(&w, &cp, style);
        pr.start(Pt::new(5 * MM, 15 * MM + h), Pt::new(5 * MM, 15 * MM - h));
        if !pr
            .update(Pt::new(end, 15 * MM))
            .is_some_and(|r| r.reached && r.clean)
        {
            continue;
        }
        if pr.switch_layer(1, via).is_err() {
            refused += 1;
            continue;
        }
        // continue on the other layer, away from the track
        let _ = pr.update(Pt::new(end - 2 * MM, 20 * MM));
        let Some(tx) = pr.commit() else {
            eprintln!("k {k}: no commit");
            continue;
        };
        let edit = to_model_edit(&tx, &w, via_hole);
        let (after, nv, _) =
            apply_and_check_drills(&board, &edit, &[np, nn], hole_gap, c, &format!("k {k}"));
        assert_eq!(nv, 2, "k {k}: a via pair");
        placed += 1;
        for v in after.vias() {
            let d = (v.position.x - x_track).abs() as f64 - (v.hole + MM / 5) as f64 / 2.0;
            min_gap = min_gap.min(d);
        }
    }
    eprintln!(
        "pair via sweep: {placed} placed, {refused} refused, closest drill–track {:.3} mm",
        min_gap / MM as f64
    );
    assert!(
        placed >= 5 && min_gap < (hole_gap + c / 2) as f64,
        "{placed} {min_gap}"
    );
}

/// Run 36 (DESIGN §3.49): `PairSessionSettings` ties a pair session's rules, placed via pairs
/// and exported drills together. On a board whose via style asks for a 0.5 mm drill but which
/// has no via yet, rules built from the settings (`BoardRules::for_pair_session`) keep every
/// placed via pair's drill ≥ the "Hole" gap from a foreign track; rules built the old way
/// (`with_overrides` without `new_via_hole`, the editor's pair frame today) assume a 0-drill
/// for new vias and place pairs whose exported drill violates the gap – the case
/// MODEL_REQUESTS #19 asks the editor to fix.
#[test]
fn pair_session_settings_keep_the_drill_gap() {
    use tr_model::rules::Range3;
    use tr_route::diffpair::{PairRouter, PairStyle};
    use tr_route::gen::MM;
    use tr_route::item::net_of;
    use tr_route::model::PairSessionSettings;
    let c = MM / 8;
    let hole_gap = 2 * c;
    let mut b = base_builder();
    let (np, nn, g) = (b.net("P"), b.net("N"), b.net("G"));
    add_rule_with_table(
        &mut b,
        ["Arc", "Track", "SMDPad", "THPad", "Via"]
            .into_iter()
            .map(|k| (k, "Hole", hole_gap))
            .collect(),
    );
    let r3 = |v| Range3 {
        min: v,
        preferred: v,
        max: v,
    };
    b.add_rule(
        "RoutingVias",
        1,
        Scope::All,
        Scope::All,
        RuleKind::ViaStyle {
            diameter: r3(MM * 6 / 10),
            hole: r3(MM / 2),
        },
    );
    let x_track = 25 * MM;
    for l in 0..2 {
        b.add_track(
            Layer::Copper(l),
            Point::new(x_track, MM),
            Point::new(x_track, 29 * MM),
            MM / 5,
            Some(g),
        );
    }
    let board = b.build();
    assert!(board.vias().is_empty());
    let w = import(&board);
    let mut s = PairSessionSettings::from_rules(&board, Some(np));
    assert_eq!(
        (s.via_diameter, s.via_hole, s.via_layers),
        (MM * 6 / 10, MM / 2, (0, 1))
    );
    s.reround_arcs = false;
    assert!(!s.exports_arcs());
    let style = PairStyle {
        net_p: net_of(Some(np)),
        net_n: net_of(Some(nn)),
        width: MM * 15 / 100,
        gap: MM * 2 / 10,
        layer: 0,
        max_uncoupled: 2 * MM,
    };
    let h = style.pitch() / 2;
    // one sweep of the pair's layer change towards the track; returns (placed, closest
    // exported drill–track edge distance) and checks every commit when `check`
    let sweep = |cp: &BoardRules, check: bool| -> (u32, f64) {
        let (mut placed, mut min_gap) = (0, f64::MAX);
        for k in 0..40 {
            let end = x_track - MM / 2 - k * MM / 50;
            let mut pr = PairRouter::new(&w, cp, style);
            pr.apply(&s);
            pr.start(Pt::new(5 * MM, 15 * MM + h), Pt::new(5 * MM, 15 * MM - h));
            if !pr
                .update(Pt::new(end, 15 * MM))
                .is_some_and(|r| r.reached && r.clean)
            {
                continue;
            }
            if pr.switch_layer(1, s.via()).is_err() {
                continue;
            }
            let _ = pr.update(Pt::new(end - 2 * MM, 20 * MM));
            let Some(tx) = pr.commit() else { continue };
            let edit = s.to_model_edit(&tx, &w);
            let new_vias: Vec<_> = edit
                .added
                .iter()
                .filter_map(|n| match n {
                    tr_route::model::NewCopper::Via { position, hole, .. } => {
                        Some((*position, *hole))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(new_vias.len(), 2, "k {k}: a via pair");
            assert!(
                new_vias.iter().all(|v| v.1 == MM / 2),
                "k {k}: exported drill"
            );
            if check {
                apply_and_check_drills(&board, &edit, &[np, nn], hole_gap, c, &format!("k {k}"));
            }
            placed += 1;
            for (p, hole) in new_vias {
                let d = (p.x - x_track).abs() as f64 - (hole + MM / 5) as f64 / 2.0;
                min_gap = min_gap.min(d);
            }
        }
        (placed, min_gap)
    };
    let tied = BoardRules::for_pair_session(&board, &w, &s, &style);
    let (placed, min_gap) = sweep(&tied, true);
    let old = BoardRules::with_overrides(&board, &w);
    let (placed_old, min_gap_old) = sweep(&old, false);
    eprintln!(
        "pair session settings: {placed} placed, closest drill–track {:.3} mm; untied rules: \
         {placed_old} placed, closest {:.3} mm (gap {:.3} mm)",
        min_gap / MM as f64,
        min_gap_old / MM as f64,
        hole_gap as f64 / MM as f64
    );
    assert!(placed >= 5, "{placed}");
    assert!(min_gap >= hole_gap as f64 - 2.0, "{min_gap}");
    assert!(
        min_gap < (hole_gap + c / 2) as f64,
        "sweep reaches the gap: {min_gap}"
    );
    // the untied rules place closer pairs whose exported drills break the gap
    assert!(placed_old > placed, "{placed_old} vs {placed}");
    assert!(min_gap_old < hole_gap as f64 - 2.0, "{min_gap_old}");
    // after `apply` a via larger than the session's is refused, the session's one is placed
    let far = Pt::new(x_track - 4 * MM, 15 * MM);
    let mut big = s.via();
    big.diameter += MM / 10;
    for (via, ok) in [(big, false), (s.via(), true)] {
        let mut pr = PairRouter::new(&w, &tied, style);
        pr.apply(&s);
        pr.start(Pt::new(5 * MM, 15 * MM + h), Pt::new(5 * MM, 15 * MM - h));
        assert!(pr.update(far).is_some_and(|r| r.reached && r.clean));
        let res = pr.switch_layer(1, via);
        assert_eq!(res.is_ok(), ok, "via {:?}: {:?}", via, res.err());
        if !ok {
            assert_eq!(res.err(), Some(tr_route::diffpair::PairError::ViaBlocked));
        }
    }
    // without `apply` the router keeps accepting any via (old callers)
    let mut pr = PairRouter::new(&w, &tied, style);
    pr.start(Pt::new(5 * MM, 15 * MM + h), Pt::new(5 * MM, 15 * MM - h));
    assert!(pr.update(far).is_some_and(|r| r.reached && r.clean));
    assert!(pr.switch_layer(1, big).is_ok());
}

/// Run 49: pair tuning that must shove its neighbours, with through-pad drills right behind
/// them (the hole gap is twice the clearance). A straight pair between two parallel single
/// tracks too close for any meander; locked through pads a little beyond the tracks. Every
/// commit – pair and shoved neighbours – keeps the table gap to every drill (independent check)
/// and the per-kind resolver finds the board clean; most cases shove.
#[test]
fn pair_tune_shoves_neighbours_past_drills() {
    use tr_route::diffpair::{pair_meander_settings, PairStyle, PairTuneSession};
    use tr_route::gen::MM;
    use tr_route::item::net_of;
    use tr_route::model::to_model_edit;
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::{MeanderStyle, TuneStatus};
    let c = mm(0.15);
    let hole_gap = 2 * c;
    let (mut cases, mut commits, mut shoved, mut reached, mut tight) = (0, 0, 0, 0, 0);
    for (k, &(d, pad_off, extra)) in [
        (0.75, 1.0, 3.0),
        (0.75, 1.2, 5.0),
        (0.8, 1.1, 4.0),
        (0.8, 1.4, 6.0),
        (0.9, 1.0, 4.0),
        (0.9, 1.3, 6.0),
        (1.0, 1.2, 5.0),
        (1.0, 1.5, 8.0),
        (0.75, 0.8, 4.0),
        (0.8, 0.85, 6.0),
        (0.9, 0.8, 5.0),
        (1.0, 0.9, 8.0),
    ]
    .iter()
    .enumerate()
    {
        let mut b = Board::builder(2, mm(1.6));
        b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
        b.add_rule(
            "Clearance",
            1,
            Scope::All,
            Scope::All,
            RuleKind::Clearance { gap: c },
        );
        b.add_rule(
            "Clearance",
            1,
            Scope::All,
            Scope::All,
            RuleKind::ClearanceObjects {
                pairs: ["Arc", "Track", "SMDPad", "THPad", "Via"]
                    .iter()
                    .map(|k| (k.to_string(), "Hole".to_string(), hole_gap))
                    .collect(),
            },
        );
        let (np, nn) = (b.net("P"), b.net("N"));
        let style = PairStyle {
            net_p: net_of(Some(np)),
            net_n: net_of(Some(nn)),
            width: MM * 15 / 100,
            gap: MM * 2 / 10,
            layer: 0,
            max_uncoupled: 2 * MM,
        };
        let h = style.pitch() / 2;
        let y0 = mm(15.0);
        b.add_track(
            Layer::Copper(0),
            Pt::new(mm(5.0), y0 + h),
            Pt::new(mm(35.0), y0 + h),
            style.width,
            Some(np),
        );
        b.add_track(
            Layer::Copper(0),
            Pt::new(mm(5.0), y0 - h),
            Pt::new(mm(35.0), y0 - h),
            style.width,
            Some(nn),
        );
        let mut neighbours = vec![np, nn];
        for side in [1i64, -1] {
            let n = b.net(&format!("S{side}"));
            neighbours.push(n);
            let y = y0 + side * mm(d);
            b.add_track(
                Layer::Copper(0),
                Pt::new(mm(6.0), y),
                Pt::new(mm(34.0), y),
                mm(0.2),
                Some(n),
            );
            // through pads behind the track, staggered per side
            for i in 0..6 {
                let x = mm(8.0 + 4.5 * i as f64 + if side > 0 { 0.0 } else { 2.2 });
                let tn = b.net(&format!("TH{side}_{i}"));
                b.add_th_pad(
                    None,
                    "1",
                    Pt::new(x, y + side * mm(pad_off)),
                    PadShape::round(MM * 9 / 10),
                    Hole::round(MM * 7 / 10, true),
                    Some(tn),
                );
            }
        }
        let board = b.build();
        let w = import(&board);
        let cp = BoardRules::with_overrides(&board, &w);
        assert!(violations(&w, &cp).is_empty(), "case {k}: start not clean");
        let Some((id, a, e)) = longest_track(&w, style.net_p) else {
            panic!("case {k}: no P track")
        };
        let mut ms = pair_meander_settings(&style, MeanderStyle::Accordion);
        ms.max_amplitude = 2 * MM;
        let mut ts = PairTuneSession::new(&w, &cp, style, ms, 0.0);
        ts.shove = Some(ShoveSettings::default());
        ts.start(id, a).expect("start");
        let (lp, ln) = ts.base_lengths().unwrap();
        ts.target = (lp + ln) / 2.0 + extra * MM as f64;
        cases += 1;
        ts.update(e).expect("update");
        let r = ts.settle().expect("settle").clone();
        shoved += usize::from(r.shoved_chains > 0);
        reached += usize::from(r.status == TuneStatus::Reached);
        let Some(tx) = ts.commit() else { continue };
        commits += 1;
        let edit = to_model_edit(&tx, &w, MM / 2);
        let (_, _, t) = apply_and_check_drills(
            &board,
            &edit,
            &neighbours,
            hole_gap,
            c,
            &format!("case {k} (d {d}, pads {pad_off}, +{extra})"),
        );
        tight += t;
    }
    eprintln!(
        "pair tune shove past drills: {cases} cases, {commits} commits, {reached} reached, \
         {shoved} shoved, {tight} tight copper–drill pairs"
    );
    assert_eq!(commits, cases);
    assert!(shoved >= cases / 2, "{shoved}/{cases} shoved");
}

/// Rules for one layer, a component class, a differential pair class and one net only: the router takes the gap the
/// board check takes, with and without a table on the board.
#[test]
fn rules_scoped_to_a_layer_or_a_class_give_the_router_their_gap() {
    for table in [false, true] {
        let mut b = base_builder();
        let nets: Vec<_> = (0..4).map(|k| b.net(&format!("N{k}"))).collect();
        b.add_diff_pair("D", nets[2], nets[3]);
        b.add_diff_pair_class("Fast", vec!["D".into()], false);
        let u1 = b.add_component("U1", "QFN", Point::mm(20.0, 15.0), 0.0, tr_model::Side::Top);
        b.add_component_class("Power", vec!["U1".into()], false);
        let q = |s: &str| Scope::Query(s.into());
        let own_net = b.add_rule(
            "Own net",
            1,
            Scope::All,
            Scope::All,
            RuleKind::Clearance { gap: mm(0.05) },
        );
        b.rule_mut(own_net).unwrap().net_scope = tr_model::NetScope::SameNet;
        for (k, (scope, gap)) in [
            (q("InComponentClass('Power')"), 0.6),
            (Scope::DiffPairClass("Fast".into()), 0.5),
            (q("IsTrack And OnLayer('Bottom Layer')"), 0.4),
        ]
        .into_iter()
        .enumerate()
        {
            let kind = RuleKind::Clearance { gap: mm(gap) };
            b.add_rule(&format!("R{k}"), k as u32 + 2, scope, Scope::All, kind);
        }
        if table {
            b.add_rule(
                "Own net",
                1,
                Scope::All,
                Scope::All,
                RuleKind::ClearanceObjects {
                    pairs: vec![("Via".into(), "Via".into(), mm(0.7))],
                },
            );
        }
        b.add_rule(
            "Rest",
            9,
            Scope::All,
            Scope::All,
            RuleKind::Clearance { gap: mm(0.2) },
        );
        let mut track = |layer: u8, net: usize, y: f64| {
            let (from, to) = (Point::mm(5.0, y), Point::mm(10.0, y));
            b.add_track(Layer::Copper(layer), from, to, mm(0.2), Some(nets[net]))
        };
        let top = [track(0, 0, 5.0), track(0, 1, 6.0), track(0, 2, 7.0)];
        let bottom = [track(1, 0, 5.0), track(1, 1, 6.0)];
        let part = track(0, 3, 8.0);
        b.track_mut(part).unwrap().component = Some(u1);
        let board = b.build();
        let w = import(&board);
        let cp = BoardRules::with_overrides(&board, &w);
        assert_eq!(cp.has_kind_tables(), table);
        let item = |t: tr_model::TrackId| {
            w.iter()
                .find(|i| w.origin(i.id).is_some_and(|o| o.0 == t.0))
                .unwrap()
        };
        let gap = |x, y| cp.clearance(item(x), item(y));
        assert_eq!(gap(top[0], top[1]), mm(0.2), "table {table}");
        assert_eq!(gap(bottom[0], bottom[1]), mm(0.4), "table {table}");
        assert_eq!(gap(top[0], top[2]), mm(0.5), "table {table}");
        assert_eq!(gap(top[0], part), mm(0.6), "table {table}");
    }
}
