//! tr-model bridge: import, rule-driven clearance, settings from rules, and the full
//! route → commit → tr-model edit → rebuilt board round trip.

use tr_model::{
    mm, Board, BoardBuilder, Hole, Layer, PadShape, Point, Range3, Rect, RuleKind, Scope,
};
use tr_route::gen::{bus_board_model, BusBoardSpec, MM};
use tr_route::geom::{dist_point_seg, Pt, PtExt};
use tr_route::item::{ClearanceProvider, ItemId, Shape};
use tr_route::model::{apply, import, to_model_edit, BoardRules, NewCopper};
use tr_route::reround::reround_arcs;
use tr_route::router::{RouteMode, RouteSettings, Router};
use tr_route::world::World;

/// All clearance violations between distinct items (O(n) spatial queries).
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

fn base_builder() -> BoardBuilder {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
    b
}

#[test]
fn import_keeps_ids_and_encloses_pads() {
    let mut b = base_builder();
    let n1 = b.net("N1");
    let n2 = b.net("N2");
    let t = b.add_track(
        Layer::Copper(0),
        Point::mm(1.0, 1.0),
        Point::mm(5.0, 1.0),
        mm(0.2),
        Some(n1),
    );
    let v = b.add_via(Point::mm(5.0, 1.0), mm(0.6), mm(0.3), Some(n1));
    let pad = b.add_smd_pad(
        None,
        "1",
        Point::mm(10.0, 10.0),
        Layer::Copper(1),
        PadShape::rect(mm(1.0), mm(0.5)),
        Some(n2),
    );
    b.pad_mut(pad).unwrap().rotation = 30.0;
    let th = b.add_th_pad(
        None,
        "2",
        Point::mm(20.0, 10.0),
        PadShape::round(mm(1.2)),
        Hole::round(mm(0.7), true),
        None,
    );
    let arc = b.add_arc(
        Layer::Copper(0),
        Point::mm(30.0, 20.0),
        mm(3.0),
        0.0,
        90.0,
        mm(0.25),
        Some(n2),
    );
    let board = b.build();
    let w = import(&board);

    let ti = w.get(t.0).expect("track keeps its id");
    assert!(matches!(ti.shape, Shape::Track { layer: 0, .. }) && !ti.locked && ti.net == n1);
    assert_eq!(w.origin(t.0), Some(t.into()));
    assert!(matches!(
        w.get(v.0).unwrap().shape,
        Shape::Via { layers: (0, 1), .. }
    ));

    // SMD pad: one locked convex polygon on layer 1 – the rotated rectangle itself (exact up to
    // vertex rounding), not an enclosing capsule
    let pads: Vec<_> = w
        .iter()
        .filter(|i| w.origin(i.id) == Some(pad.into()))
        .collect();
    assert_eq!(pads.len(), 1);
    let Shape::Poly { ref pts, r, layer } = pads[0].shape else {
        panic!("{:?}", pads[0].shape)
    };
    assert_eq!(layer, 1);
    assert!(pads[0].locked);
    assert_eq!(pts.len(), 4);
    assert!(r <= 1);
    for (sx, sy) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
        let c = Pt::new(mm(0.5 * sx), mm(0.25 * sy)).rotated(Pt::new(0, 0), 30.0)
            + Point::mm(10.0, 10.0);
        assert!(
            pts.iter().any(|q| q.dist(c) <= 2.0),
            "corner {c:?} not a vertex of {pts:?}"
        );
        assert!(pads[0].core_dist_point(c) <= 1.0, "corner outside");
    }
    // a point just outside the long edge is outside (the old capsule enclosed it)
    let out = Pt::new(0, mm(0.3)).rotated(Pt::new(0, 0), 30.0) + Point::mm(10.0, 10.0);
    assert!(pads[0].core_dist_point(out) > mm(0.04) as f64);
    // through pad: one capsule per copper layer
    assert_eq!(
        w.iter()
            .filter(|i| w.origin(i.id) == Some(th.into()))
            .count(),
        2
    );
    // arc: several movable chords (the arc is not locked), widened by the chord tolerance
    let chords: Vec<_> = w
        .iter()
        .filter(|i| w.origin(i.id) == Some(arc.into()))
        .collect();
    assert!(chords.len() >= 8 && chords.iter().all(|c| !c.locked));
}

#[test]
fn board_rules_drive_clearance_and_settings() {
    let mut b = base_builder();
    let hv = b.net("HV");
    let sig = b.net("SIG");
    let other = b.net("OTHER");
    b.add_net_class("HighVoltage", vec![hv]);
    b.add_rule(
        "hv",
        1,
        Scope::NetClass("HighVoltage".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(1.0) },
    );
    b.add_rule(
        "w",
        1,
        Scope::Net("SIG".into()),
        Scope::All,
        RuleKind::Width {
            width: Range3::fixed(mm(0.3)),
        },
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(1.0, 1.0),
        Point::mm(9.0, 1.0),
        mm(0.2),
        Some(hv),
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(1.0, 2.0),
        Point::mm(9.0, 2.0),
        mm(0.2),
        Some(other),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    assert_eq!(cp.max_clearance(), mm(1.0));
    let items: Vec<_> = w.iter().cloned().collect();
    assert_eq!(cp.clearance(&items[0], &items[1]), mm(1.0));
    assert_eq!(cp.clearance(&items[0], &items[0]), 0);
    // 1 mm apart edge-to-edge 0.8 mm < 1.0 mm required → violation under the rules
    assert_eq!(violations(&w, &cp).len(), 1);

    let s = RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Walkaround);
    assert_eq!(s.width, mm(0.3));
    assert_eq!(s.via_diameter, board.defaults().via_diameter);
    assert_eq!(s.via_layers, (0, 1));
}

/// Walkaround respects the 1 mm HV rule, and the committed edit applied to the board gives a
/// clean board under the same rules.
#[test]
fn walkaround_commit_round_trip_is_clean_under_rules() {
    let mut b = base_builder();
    let hv = b.net("HV");
    let sig = b.net("SIG");
    b.add_net_class("HighVoltage", vec![hv]);
    b.add_rule(
        "hv",
        1,
        Scope::NetClass("HighVoltage".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(1.0) },
    );
    // HV wall across the direct path, on both layers via a through via
    b.add_track(
        Layer::Copper(0),
        Point::mm(10.0, 5.0),
        Point::mm(10.0, 20.0),
        mm(0.3),
        Some(hv),
    );
    b.add_via(Point::mm(10.0, 22.0), mm(0.8), mm(0.4), Some(hv));
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let settings = RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Walkaround);
    let mut r = Router::new(&w, &cp, settings.clone());
    r.start(Pt::new(mm(3.0), mm(12.0)), 0, sig).unwrap();
    let pv = r.update(Pt::new(mm(18.0), mm(12.0))).unwrap();
    assert!(pv.reached, "walkaround reaches the target");
    r.switch_layer(1).unwrap();
    r.update(Pt::new(mm(25.0), mm(12.0))).unwrap();
    let tx = r.commit().unwrap();
    let edit = to_model_edit(&tx, &w, settings.via_hole);
    assert!(edit.removed.is_empty());
    assert!(edit
        .added
        .iter()
        .any(|c| matches!(c, NewCopper::Via { from: 0, to: 1, .. })));

    let mut bb = BoardBuilder::from_board(board.clone());
    let new_ids = apply(&edit, &mut bb);
    assert_eq!(new_ids.len(), edit.added.len());
    let after = bb.build();
    assert_eq!(
        after.tracks().len() + after.vias().len(),
        board.tracks().len() + board.vias().len() + edit.added.len()
    );
    let w2 = import(&after);
    let cp2 = BoardRules::new(&after);
    assert!(
        violations(&w2, &cp2).is_empty(),
        "{:?}",
        violations(&w2, &cp2)
    );
    assert!(after
        .tracks()
        .iter()
        .filter(|t| t.net == Some(sig))
        .all(|t| t.width == settings.width));
}

/// Shove on the tr-model bus board: removed ids are board track ids, and the rebuilt board
/// has the same number of nets, no violations, and every bus net still connected end to end.
#[test]
fn shove_commit_round_trip_is_clean() {
    let s = BusBoardSpec {
        tracks: 12,
        ..BusBoardSpec::default()
    };
    let mut bb = BoardBuilder::from_board(bus_board_model(&s));
    let head_net = bb.net("HEAD");
    let board = bb.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let settings = RouteSettings::from_rules(&board, Some(head_net), 0, RouteMode::Shove);
    assert_eq!(settings.width, s.width);
    let mut r = Router::new(&w, &cp, settings.clone());
    r.start(Pt::new(10 * MM, s.y_top + 3 * MM), 0, head_net)
        .unwrap();
    let pv = r
        .update(Pt::new(30 * MM, s.y_top - 6 * s.pitch() - s.pitch() / 2))
        .unwrap();
    assert!(pv.shove_fallback.is_none(), "{:?}", pv.shove_fallback);
    let tx = r.commit().unwrap();
    let edit = to_model_edit(&tx, &w, settings.via_hole);
    assert!(
        edit.removed.len() >= 3 * 7 && edit.removed.len().is_multiple_of(3),
        "whole chains of ≥ 7 bus nets pushed, got {}",
        edit.removed.len()
    );
    for id in &edit.removed {
        assert!(
            board.track(tr_model::TrackId(id.0)).is_some(),
            "removed id is a board track"
        );
    }
    let mut bb = BoardBuilder::from_board(board.clone());
    apply(&edit, &mut bb);
    let after = bb.build();
    let w2 = import(&after);
    let cp2 = BoardRules::new(&after);
    assert!(violations(&w2, &cp2).is_empty());
    // every bus net still runs from x0 to x1 as one chain of segments
    for i in 0..s.tracks {
        let net = after.net_by_name(&format!("B{i}")).unwrap().id;
        let segs: Vec<_> = after
            .tracks()
            .iter()
            .filter(|t| t.net == Some(net))
            .collect();
        let ends = |x: i64| {
            segs.iter()
                .filter(|t| t.start.x == x || t.end.x == x)
                .count()
        };
        assert_eq!((ends(s.x0), ends(s.x1)), (1, 1), "net B{i} keeps both ends");
        let mut deg = std::collections::BTreeMap::new();
        for t in &segs {
            *deg.entry(t.start).or_insert(0) += 1;
            *deg.entry(t.end).or_insert(0) += 1;
        }
        assert_eq!(
            deg.values().filter(|d| **d == 1).count(),
            2,
            "net B{i} is one open chain"
        );
    }
}

/// A shoved board via keeps its drill in the exported edit; the rebuilt board is clean.
#[test]
fn shoved_via_keeps_its_hole() {
    let mut b = base_builder();
    let sig = b.net("SIG");
    let other = b.net("OTHER");
    let v = b.add_via(Point::mm(20.0, 10.4), mm(0.5), mm(0.35), Some(other));
    b.add_track(
        Layer::Copper(0),
        Point::mm(20.0, 10.4),
        Point::mm(20.0, 16.0),
        mm(0.2),
        Some(other),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let mut settings = RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Shove);
    settings.width = mm(0.2);
    let mut r = Router::new(&w, &cp, settings.clone());
    r.start(Point::mm(2.0, 10.0), 0, sig).unwrap();
    let pv = r.update(Point::mm(35.0, 10.0)).unwrap();
    assert!(pv.shove_fallback.is_none(), "{:?}", pv.shove_fallback);
    let tx = r.commit().unwrap();
    let edit = to_model_edit(&tx, &w, settings.via_hole);
    assert!(edit.removed.contains(&v.into()));
    let holes: Vec<_> = edit
        .added
        .iter()
        .filter_map(|c| {
            if let NewCopper::Via { hole, .. } = c {
                Some(*hole)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(holes, vec![mm(0.35)]);
    let mut bb = BoardBuilder::from_board(board);
    apply(&edit, &mut bb);
    let after = bb.build();
    let w2 = import(&after);
    assert!(violations(&w2, &BoardRules::new(&after)).is_empty());
}

/// Run 67: a shoved via is removed and re-added – the new via keeps the old one's pad stack
/// (per-layer diameters), solder-mask expansion, tenting and flags, not the defaults / the mask
/// rule; a via the router places follows the mask rule's tenting (tr-model 0.17.0).
#[test]
fn shoved_via_keeps_its_attributes_and_new_vias_follow_the_mask_rule() {
    let mut b = base_builder();
    let sig = b.net("SIG");
    let other = b.net("OTHER");
    let mask = b.add_rule(
        "mask",
        1,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion {
            expansion: mm(0.05),
        },
    );
    b.rule_mut(mask).unwrap().tenting = Some((true, true));
    let v = b.add_via(Point::mm(20.0, 10.4), mm(0.5), mm(0.3), Some(other));
    {
        let via = b.via_mut(v).unwrap();
        via.per_layer.insert(1, mm(0.45));
        via.solder_mask = tr_model::Expansion::Manual(mm(0.07));
        via.tented_top = false;
        via.tented_bottom = false;
    }
    b.add_track(
        Layer::Copper(0),
        Point::mm(20.0, 10.4),
        Point::mm(20.0, 16.0),
        mm(0.2),
        Some(other),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let mut settings = RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Shove);
    settings.width = mm(0.2);
    let mut r = Router::new(&w, &cp, settings.clone());
    r.start(Point::mm(2.0, 10.0), 0, sig).unwrap();
    let pv = r.update(Point::mm(30.0, 10.0)).unwrap();
    assert!(pv.shove_fallback.is_none(), "{:?}", pv.shove_fallback);
    r.switch_layer(1).unwrap();
    r.update(Point::mm(36.0, 10.0)).unwrap();
    let tx = r.commit().unwrap();
    let edit = to_model_edit(&tx, &w, settings.via_hole);
    assert!(edit.removed.contains(&v.into()));
    let replaced: Vec<_> = edit
        .added
        .iter()
        .filter_map(|c| match c {
            NewCopper::Via { replaces, .. } => Some(*replaces),
            _ => None,
        })
        .collect();
    assert_eq!(replaced.len(), 2, "{replaced:?}");
    assert!(replaced.contains(&Some(v)) && replaced.contains(&None));
    let mut bb = BoardBuilder::from_board(board.clone());
    apply(&edit, &mut bb);
    let after = bb.build();
    let (moved, placed): (Vec<_>, Vec<_>) = after.vias().iter().partition(|x| x.net == Some(other));
    let (moved, placed) = (moved[0], placed[0]);
    let old = board.via(v).unwrap();
    assert_ne!(moved.position, old.position, "the via was shoved");
    assert_eq!(moved.hole, old.hole);
    assert_eq!(moved.diameter, old.diameter);
    assert_eq!(moved.per_layer, old.per_layer);
    assert_eq!(moved.solder_mask, old.solder_mask);
    assert_eq!((moved.tented_top, moved.tented_bottom), (false, false));
    assert_eq!(moved.flags, old.flags);
    assert_eq!(placed.net, Some(sig));
    assert_eq!((placed.tented_top, placed.tented_bottom), (true, true));
    assert!(placed.per_layer.is_empty());
    let w2 = import(&after);
    assert!(violations(&w2, &BoardRules::new(&after)).is_empty());
}

/// Keep-outs are obstacles: an area keep-out (boundary walls) and a track keep-out on one layer.
#[test]
fn keepouts_block_routing() {
    use tr_model::{Contour, KeepoutGeom, KeepoutRestrict, LayerSet, Shape as MShape};
    let mut b = base_builder();
    let sig = b.net("SIG");
    let area = MShape::new(Contour::rect(Rect::new(
        Point::mm(10.0, 5.0),
        Point::mm(16.0, 20.0),
    )));
    b.add_keepout(
        LayerSet::AllCopper,
        KeepoutGeom::Area(area),
        KeepoutRestrict::default(),
    );
    b.add_keepout(
        LayerSet::One(Layer::Copper(1)),
        KeepoutGeom::Track {
            start: Point::mm(25.0, 0.0),
            end: Point::mm(25.0, 30.0),
            width: mm(0.5),
        },
        KeepoutRestrict::default(),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let s = RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Walkaround);
    let mut r = Router::new(&w, &cp, s.clone());
    r.start(Point::mm(3.0, 12.0), 0, sig).unwrap();
    let pv = r.update(Point::mm(22.0, 12.0)).unwrap();
    assert!(pv.reached);
    let inside = |p: &Point| p.x > mm(10.0) && p.x < mm(16.0) && p.y > mm(5.0) && p.y < mm(20.0);
    let mut pts = Vec::new();
    for it in &pv.items {
        if let Shape::Track { a, b, .. } = it.shape {
            pts.push(a);
            pts.push(b);
        }
    }
    assert!(pts.iter().all(|p| !inside(p)), "route avoids the area");
    // layer 1: the track keep-out at x = 25 mm is a wall the route has to stop at
    let mut r = Router::new(&w, &cp, s);
    r.start(Point::mm(22.0, 12.0), 1, sig).unwrap();
    let pv = r.update(Point::mm(28.0, 12.0)).unwrap();
    assert!(!pv.reached, "the wall spans the board on layer 1");
}

#[test]
fn eps_eff_from_stackup() {
    let b = Board::builder(4, mm(1.6)).build();
    let inner = tr_route::model::eps_eff(&b, 1, mm(0.2));
    let outer = tr_route::model::eps_eff(&b, 0, mm(0.2));
    let bottom = tr_route::model::eps_eff(&b, 3, mm(0.2));
    assert!((inner - 4.5).abs() < 1e-9, "stripline εeff = εr: {inner}");
    assert!(
        outer > 2.75 && outer < 4.5,
        "microstrip between (εr+1)/2 and εr: {outer}"
    );
    assert!((outer - bottom).abs() < 1e-9, "symmetric stack");
    // wider track on the same dielectric: more field in the substrate
    assert!(tr_route::model::eps_eff(&b, 0, mm(1.0)) > outer);
}

/// Two plies between the outer copper and its plane: the whole distance counts, the plies act in series. The expected
/// value is written out by hand for 0.1 mm of εr 4 and 0.2 mm of εr 5.
#[test]
fn eps_eff_takes_every_ply_down_to_the_next_copper() {
    let mut b = Board::builder(2, mm(1.6));
    let mut st = tr_model::Stackup::simple(2, mm(1.6));
    let ply = |d: f64, dk: f64| tr_model::StackEntry::Dielectric {
        name: String::new(),
        kind: tr_model::DielectricKind::Prepreg,
        thickness: mm(d),
        dk,
        df: 0.02,
        material: String::new(),
    };
    st.entries.splice(1..2, [ply(0.1, 4.0), ply(0.2, 5.0)]);
    b.stackup(st);
    let b = b.build();
    let er = 0.3 / (0.1 / 4.0 + 0.2 / 5.0);
    let want = (er + 1.0) / 2.0 + (er - 1.0) / 2.0 / (1.0f64 + 12.0 * 0.3 / 0.6).sqrt();
    for layer in [0, 1] {
        let got = tr_route::model::eps_eff(&b, layer, mm(0.6));
        assert!((got - want).abs() < 1e-9, "layer {layer}: {got} != {want}");
    }
}

/// A file without a permittivity gives εr 1 in the model; the delay is then that of the fallback 4.5, not of air.
#[test]
fn eps_eff_of_a_dielectric_without_a_value_is_the_fallback() {
    let simple = Board::builder(4, mm(1.6)).build();
    let mut b = Board::builder(4, mm(1.6));
    let mut st = simple.stackup().clone();
    for e in &mut st.entries {
        if let tr_model::StackEntry::Dielectric { dk, .. } = e {
            *dk = 1.0;
        }
    }
    b.stackup(st);
    let unset = b.build();
    for layer in 0..4 {
        let eps = |b: &Board| tr_route::model::eps_eff(b, layer, mm(0.2));
        assert_eq!(eps(&unset), eps(&simple), "layer {layer}");
    }
}

/// Arc corners: the preview carries chords + arcs; the export emits tr-model arcs (no chords);
/// the rebuilt board is clean and the copper is connected (arc ends meet the legs).
#[test]
fn arc_corners_export_as_model_arcs() {
    let mut b = base_builder();
    let sig = b.net("SIG");
    let gnd = b.net("GND");
    b.add_via(Point::mm(15.0, 14.0), mm(0.6), mm(0.3), Some(gnd));
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let mut s = RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Walkaround);
    s.arc_radius = mm(1.0);
    let mut r = Router::new(&w, &cp, s.clone());
    r.start(Point::mm(3.0, 3.0), 0, sig).unwrap();
    let pv = r.update(Point::mm(25.0, 12.0)).unwrap();
    assert!(pv.reached);
    assert!(!pv.arcs.is_empty(), "corner rounded");
    let tx = r.commit().unwrap();
    let edit = to_model_edit(&tx, &w, s.via_hole);
    let arcs = edit
        .added
        .iter()
        .filter(|c| matches!(c, NewCopper::Arc { .. }))
        .count();
    let tracks = edit
        .added
        .iter()
        .filter(|c| matches!(c, NewCopper::Track { .. }))
        .count();
    assert_eq!(arcs, tx.arcs.len());
    assert!(tracks < tx.added.len(), "chords were dropped");
    let mut bb = BoardBuilder::from_board(board);
    apply(&edit, &mut bb);
    let after = bb.build();
    assert_eq!(after.arcs().len(), arcs);
    let w2 = import(&after);
    assert!(violations(&w2, &BoardRules::new(&after)).is_empty());
    // every arc end coincides (± 2 units) with a track end of the net
    for a in after.arcs() {
        for p in [a.start_point(), a.end_point()] {
            let near = after
                .tracks()
                .iter()
                .filter(|t| t.net == Some(sig))
                .any(|t| {
                    [t.start, t.end]
                        .iter()
                        .any(|q| (q.x - p.x).abs() <= 2 && (q.y - p.y).abs() <= 2)
                });
            assert!(near, "arc end {p:?} is connected");
        }
    }
}

/// Arc corners in shove mode (rounded head pushes) and with a via hugging the inner corner
/// (arc reduced or dropped): always clean.
#[test]
fn arc_corners_stay_clean_in_all_modes() {
    let mut b = base_builder();
    let sig = b.net("SIG");
    let other = b.net("OTHER");
    // a free track the rounded head has to push, and a via inside the corner of the L
    b.add_track(
        Layer::Copper(0),
        Point::mm(10.0, 6.0),
        Point::mm(30.0, 6.0),
        mm(0.2),
        Some(other),
    );
    b.add_via(Point::mm(18.6, 4.4), mm(0.6), mm(0.3), Some(other));
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    for mode in [RouteMode::Walkaround, RouteMode::Shove] {
        let mut s = RouteSettings::from_rules(&board, Some(sig), 0, mode);
        s.arc_radius = mm(2.0);
        let mut r = Router::new(&w, &cp, s.clone());
        r.start(Point::mm(5.0, 3.0), 0, sig).unwrap();
        let pv = r.update(Point::mm(20.0, 12.0)).unwrap();
        let tx = r.commit().unwrap();
        let mut bb = BoardBuilder::from_board(board.clone());
        apply(&to_model_edit(&tx, &w, s.via_hole), &mut bb);
        let after = bb.build();
        let w2 = import(&after);
        assert!(
            violations(&w2, &BoardRules::new(&after)).is_empty(),
            "{mode:?}: {:?}",
            pv.shove_fallback
        );
    }
}

/// Per-pad clearance override (MODEL_REQUESTS #13 workaround): `BoardRules::with_overrides`
/// raises the clearance to the pad's override, the walkaround keeps it, plain rules do not.
#[test]
fn pad_clearance_override_is_kept() {
    let mut b = base_builder();
    let n1 = b.net("N1");
    let n2 = b.net("N2");
    let pad = b.add_smd_pad(
        None,
        "1",
        Point::mm(20.0, 15.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        Some(n2),
    );
    b.pad_mut(pad).unwrap().clearance = Some(mm(1.0));
    let board = b.build();
    let w = import(&board);
    let plain = BoardRules::new(&board);
    let cp = BoardRules::with_overrides(&board, &w);
    assert_eq!(cp.override_count(), 1);
    assert!(cp.max_clearance() >= mm(1.0));
    // a straight track 1.4 mm below the pad centre passes < 1 mm from the pad edge: fine under
    // the rules, a violation with the override
    let mut r = Router::new(
        &w,
        &cp,
        RouteSettings::from_rules(&board, Some(n1), 0, RouteMode::Walkaround),
    );
    r.start(Point::mm(5.0, 13.6), 0, n1).unwrap();
    let pv = r.update(Point::mm(35.0, 13.6)).unwrap();
    assert!(pv.reached);
    let tx = r.commit().unwrap();
    let mut w2 = w.clone();
    for it in &tx.added {
        w2.insert(it.clone());
    }
    assert!(
        violations(&w2, &cp).is_empty(),
        "walkaround kept the override"
    );
    // the routed track detours: it is farther than override + half width from the pad centre
    let pc: Pt = Point::mm(20.0, 15.0);
    let min_d = tx
        .added
        .iter()
        .filter_map(|it| match it.shape {
            Shape::Track { a, b, width, .. } => Some(dist_point_seg(pc, a, b) - width as f64 / 2.0),
            _ => None,
        })
        .fold(f64::MAX, f64::min);
    assert!(min_d >= (mm(0.5) + mm(1.0)) as f64 - 2.0, "gap {min_d}");
    // the straight line would be fine under the plain rules
    let mut r = Router::new(
        &w,
        &plain,
        RouteSettings::from_rules(&board, Some(n1), 0, RouteMode::Walkaround),
    );
    r.start(Point::mm(5.0, 13.6), 0, n1).unwrap();
    let pv = r.update(Point::mm(35.0, 13.6)).unwrap();
    assert!(
        pv.reached && pv.items.len() == 1,
        "straight under plain rules"
    );
}

/// Exact rectangular pads: a track fits straight between two rectangular pads spaced for
/// exactly `width + 2·clearance` (+10 µm); the old enclosing capsules (√2 × the short side)
/// blocked this gap.
#[test]
fn track_fits_between_rect_pads() {
    let mut b = base_builder();
    let n1 = b.net("N1");
    let n2 = b.net("N2");
    let board0 = b.clone().build();
    let cl = board0.defaults().clearance;
    let w = board0.width_rule(Some(n1), Layer::Copper(0)).preferred;
    let hx = mm(0.15);
    let x = w / 2 + cl + hx + mm(0.01);
    for (k, sx) in [-1i64, 1].into_iter().enumerate() {
        b.add_smd_pad(
            None,
            if k == 0 { "1" } else { "2" },
            Point::new(mm(20.0) + sx * x, mm(15.0)),
            Layer::Copper(0),
            PadShape::rect(2 * hx, mm(1.5)),
            Some(n2),
        );
    }
    let board = b.build();
    let world = import(&board);
    let cp = BoardRules::with_overrides(&board, &world);
    let mut r = Router::new(
        &world,
        &cp,
        RouteSettings::from_rules(&board, Some(n1), 0, RouteMode::Walkaround),
    );
    r.start(Point::mm(20.0, 10.0), 0, n1).unwrap();
    let pv = r.update(Point::mm(20.0, 20.0)).unwrap();
    assert!(pv.reached && pv.collisions.is_empty());
    assert_eq!(
        pv.items.len(),
        1,
        "straight between the pads: {:?}",
        pv.items
    );
    let tx = r.commit().unwrap();
    let mut w2 = world.clone();
    for it in &tx.added {
        w2.insert(it.clone());
    }
    assert!(violations(&w2, &cp).is_empty());
    // 20 µm closer pads: the straight track would violate, the router detours or stops
    let mut b = base_builder();
    let n1 = b.net("N1");
    let n2 = b.net("N2");
    for sx in [-1i64, 1] {
        b.add_smd_pad(
            None,
            "1",
            Point::new(mm(20.0) + sx * (x - mm(0.02)), mm(15.0)),
            Layer::Copper(0),
            PadShape::rect(2 * hx, mm(1.5)),
            Some(n2),
        );
    }
    let board = b.build();
    let world = import(&board);
    let cp = BoardRules::new(&board);
    let mut r = Router::new(
        &world,
        &cp,
        RouteSettings::from_rules(&board, Some(n1), 0, RouteMode::Walkaround),
    );
    r.start(Point::mm(20.0, 10.0), 0, n1).unwrap();
    let pv = r.update(Point::mm(20.0, 20.0)).unwrap();
    assert!(pv.items.len() > 1 || !pv.reached, "must not pass straight");
}

/// Drag session (editor API): drag the middle of the top bus track down with shove, commit
/// one transaction, export to tr-model, rebuilt board clean; cancel leaves nothing; a track
/// is refused as a via target.
#[test]
fn drag_session_commit_round_trip_is_clean() {
    use tr_route::drag::{DragError, DragSession, DragSettings, DragTarget};
    let s = BusBoardSpec {
        tracks: 8,
        ..BusBoardSpec::default()
    };
    let board = bus_board_model(&s);
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let top = board.net_by_name("B0").unwrap().id;
    // the B0 segment under x = 30 mm
    let seg = w
        .iter()
        .find(|it| {
            it.net == top
                && matches!(it.shape, Shape::Track { a, b, .. }
                    if a.x.min(b.x) < 30 * MM && a.x.max(b.x) > 30 * MM)
        })
        .map(|it| it.id)
        .unwrap();
    let mut ds = DragSession::new(&w, &cp, DragSettings::default());
    ds.start(DragTarget::Segment(seg)).unwrap();
    let cursor = Pt::new(30 * MM, s.y_top - 3 * s.pitch());
    let pv = ds.update(cursor).unwrap().clone();
    assert!(pv.applied > 0.99, "{pv:?}");
    assert!(pv.removed.len() > 3, "neighbours shoved");
    let tx = ds.commit().expect("one transaction");
    assert!(!ds.is_dragging());
    let edit = to_model_edit(&tx, &w, mm(0.3));
    let mut bb = BoardBuilder::from_board(board.clone());
    apply(&edit, &mut bb);
    let after = bb.build();
    assert!(violations(&import(&after), &BoardRules::new(&after)).is_empty());
    // cancel: nothing to commit
    ds.start(DragTarget::Segment(seg)).unwrap();
    ds.update(cursor).unwrap();
    ds.cancel();
    assert!(ds.commit().is_none());
    // a via target that is not a via
    assert_eq!(ds.start(DragTarget::Via(seg)), Err(DragError::NotAVia(seg)));
}

/// Length rule (tr-model 0.4.0) → tuner target: a chain tuned to `length_target` lands inside
/// the rule's window.
#[test]
fn length_rule_drives_tuning_target() {
    use tr_route::model::length_target;
    use tr_route::tune::{tune_chain, MeanderSettings, TuneStatus};
    let mut b = base_builder();
    let n1 = b.net("N1");
    let n2 = b.net("N2");
    b.add_rule(
        "len",
        1,
        Scope::Net("N1".into()),
        Scope::All,
        RuleKind::Length {
            min: mm(25.0),
            max: mm(26.0),
        },
    );
    let t = b.add_track(
        Layer::Copper(0),
        Point::mm(5.0, 15.0),
        Point::mm(25.0, 15.0),
        mm(0.2),
        Some(n1),
    );
    let board = b.build();
    assert_eq!(length_target(&board, n2), None);
    let target = length_target(&board, n1).unwrap();
    assert_eq!(target, mm(25.5) as f64);
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let ms = MeanderSettings::for_track(mm(0.2), cp.max_clearance());
    let r = tune_chain(&w, &cp, t.0, target, &ms).expect("movable chain");
    assert!(
        matches!(r.result.status, TuneStatus::Reached),
        "{:?}",
        r.result.status
    );
    let len: f64 = r
        .added
        .iter()
        .map(|it| match it.shape {
            Shape::Track { a, b, .. } => a.dist(b),
            _ => 0.0,
        })
        .sum();
    assert!(
        len >= mm(25.0) as f64 && len <= mm(26.0) as f64,
        "tuned length {len}"
    );
}

/// MatchedLengths (tr-model 0.4.0) → group, window and tuner target; arcs count exactly;
/// a `Length` rule narrows the window; tuning the shortest net lands inside the window.
#[test]
fn matched_lengths_rule_drives_tuning_target() {
    use tr_route::model::{matched_group, routed_length, tuning_target, tuning_window};
    use tr_route::tune::{tune_chain, MeanderSettings, TuneStatus};
    let mut b = base_builder();
    let a = b.net("D0");
    let c = b.net("D1");
    let d = b.net("D2");
    let other = b.net("CLK");
    b.add_net_class("DDR", vec![a, c, d]);
    b.add_rule(
        "match",
        2,
        Scope::NetClass("DDR".into()),
        Scope::All,
        RuleKind::MatchedLengths { tolerance: mm(1.0) },
    );
    let ta = b.add_track(
        Layer::Copper(0),
        Point::mm(5.0, 5.0),
        Point::mm(25.0, 5.0),
        mm(0.2),
        Some(a),
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(5.0, 15.0),
        Point::mm(27.0, 15.0),
        mm(0.2),
        Some(c),
    );
    // D2: 20 mm straight + a quarter arc of r = 2 mm (π mm) → ≈ 23.14 mm, the longest
    b.add_track(
        Layer::Copper(0),
        Point::mm(5.0, 25.0),
        Point::mm(25.0, 25.0),
        mm(0.2),
        Some(d),
    );
    b.add_arc(
        Layer::Copper(0),
        Point::mm(25.0, 23.0),
        mm(2.0),
        0.0,
        90.0,
        mm(0.2),
        Some(d),
    );
    b.add_track(
        Layer::Copper(1),
        Point::mm(5.0, 10.0),
        Point::mm(30.0, 10.0),
        mm(0.2),
        Some(other),
    );
    let board = b.build();
    let ld = routed_length(&board, d);
    assert!((ld - (mm(20.0) as f64 + std::f64::consts::PI * mm(1.0) as f64)).abs() < 2.0);
    let g = matched_group(&board, a).expect("group");
    assert_eq!(g.nets, vec![a, c, d]);
    assert_eq!(g.tolerance, mm(1.0));
    assert_eq!(matched_group(&board, other), None);
    assert_eq!(tuning_window(&board, other), None);
    let (lo, hi) = tuning_window(&board, a).unwrap();
    assert!((hi - ld).abs() < 1e-6 && (hi - lo - mm(1.0) as f64).abs() < 1e-6);
    // D2 (longest) is inside its window: nothing to do
    assert_eq!(tuning_target(&board, d), None);
    let target = tuning_target(&board, a).unwrap();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let ms = MeanderSettings::for_track(mm(0.2), cp.max_clearance());
    let r = tune_chain(&w, &cp, ta.0, target, &ms).expect("movable chain");
    assert!(
        matches!(r.result.status, TuneStatus::Reached),
        "{:?}",
        r.result.status
    );
    let len: f64 = r
        .added
        .iter()
        .map(|it| match it.shape {
            Shape::Track { a, b, .. } => a.dist(b),
            _ => 0.0,
        })
        .sum();
    assert!(len >= lo && len <= hi, "tuned {len} not in [{lo}, {hi}]");
    // a Length rule on D0 narrows the window (intersection); disjoint → Length wins
    let mut b2 = BoardBuilder::from_board(board.clone());
    b2.add_rule(
        "len",
        1,
        Scope::Net("D0".into()),
        Scope::All,
        RuleKind::Length {
            min: mm(22.5),
            max: mm(30.0),
        },
    );
    let board2 = b2.build();
    let (lo2, hi2) = tuning_window(&board2, a).unwrap();
    assert_eq!(lo2, mm(22.5) as f64);
    assert!((hi2 - ld).abs() < 1e-6);
    let mut b3 = BoardBuilder::from_board(board.clone());
    b3.add_rule(
        "len",
        1,
        Scope::Net("D0".into()),
        Scope::All,
        RuleKind::Length {
            min: mm(28.0),
            max: mm(29.0),
        },
    );
    assert_eq!(
        tuning_window(&b3.build(), a),
        Some((mm(28.0) as f64, mm(29.0) as f64))
    );
}

/// Non-convex fixed copper is exact (convex pieces): an L-shaped copper region and an L-shaped
/// custom pad leave their notch free (the old bounding shapes blocked it), their arms block;
/// a keep-out area with a hole blocks its ring (also a start inside it) but not the hole.
#[test]
fn nonconvex_regions_pads_and_keepouts_are_exact() {
    use tr_model::{Contour, KeepoutGeom, KeepoutRestrict, LayerSet, RegionKind, Shape as MShape};
    let mut b = base_builder();
    let sig = b.net("SIG");
    let gnd = b.net("GND");
    let l_shape = |o: Point, s: f64| {
        let p = |x: f64, y: f64| Point::new(o.x + mm(x * s), o.y + mm(y * s));
        Contour::from_points([
            p(0.0, 0.0),
            p(10.0, 0.0),
            p(10.0, 2.0),
            p(2.0, 2.0),
            p(2.0, 10.0),
            p(0.0, 10.0),
        ])
    };
    b.add_region(
        Layer::Copper(0),
        MShape::new(l_shape(Point::mm(2.0, 2.0), 1.0)),
        RegionKind::Copper,
        Some(gnd),
    );
    // custom pad on layer 1, pad frame centred, rotated 90°: the L opens towards -x / +y
    let pad = b.add_smd_pad(
        None,
        "1",
        Point::mm(20.0, 10.0),
        Layer::Copper(1),
        PadShape::Custom {
            shape: MShape::new(l_shape(Point::mm(-3.0, -3.0), 0.6)),
        },
        Some(gnd),
    );
    b.pad_mut(pad).unwrap().rotation = 90.0;
    let mut area = MShape::new(Contour::rect(Rect::new(
        Point::mm(25.0, 15.0),
        Point::mm(37.0, 27.0),
    )));
    area.holes.push(Contour::rect(Rect::new(
        Point::mm(28.0, 18.0),
        Point::mm(34.0, 24.0),
    )));
    b.add_keepout(
        LayerSet::AllCopper,
        KeepoutGeom::Area(area),
        KeepoutRestrict::default(),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let width = mm(0.2);
    let hits = |a: Point, bb: Point, layer: u8| {
        let it = tr_route::item::Item {
            id: 0,
            net: sig,
            shape: Shape::Track {
                a,
                b: bb,
                width,
                layer,
            },
            locked: false,
        };
        !w.colliding(&it, &cp).is_empty()
    };
    // region: notch (x, y in 4..12) free, arm (y 2..4) blocks
    assert!(
        !hits(Point::mm(6.0, 10.0), Point::mm(10.0, 6.0), 0),
        "region notch"
    );
    assert!(
        hits(Point::mm(8.0, 1.0), Point::mm(8.0, 5.0), 0),
        "region arm"
    );
    assert!(
        !hits(Point::mm(8.0, 1.0), Point::mm(8.0, 5.0), 1),
        "other layer"
    );
    // custom pad: unrotated L spans pad x,y in -3..3 with arms 1.2 wide along -x and -y edges;
    // rotated 90° CCW the arms lie along +x (x 1.8..3) and -y (y -3..-1.8)
    let at = |x: f64, y: f64| Point::new(mm(20.0) + mm(x), mm(10.0) + mm(y));
    assert!(!hits(at(-1.5, 1.0), at(0.0, -0.5), 1), "pad notch");
    assert!(hits(at(2.4, -4.0), at(2.4, 4.0), 1), "pad arm along +x");
    assert!(hits(at(-4.0, -2.4), at(4.0, -2.4), 1), "pad arm along -y");
    // keep-out: hole free, ring blocks, start inside the ring refused
    assert!(
        !hits(Point::mm(29.0, 21.0), Point::mm(33.0, 21.0), 0),
        "keep-out hole"
    );
    assert!(
        hits(Point::mm(26.0, 21.0), Point::mm(26.5, 21.0), 0),
        "keep-out ring"
    );
    let mut r = Router::new(
        &w,
        &cp,
        RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Walkaround),
    );
    assert!(
        r.start(Point::mm(26.0, 16.0), 0, sig).is_err(),
        "start in ring"
    );
    // walkaround out of the hole: blocked by the ring on every side
    r.start(Point::mm(31.0, 21.0), 0, sig).unwrap();
    let pv = r.update(Point::mm(31.0, 29.0)).unwrap();
    assert!(!pv.reached, "the ring encloses the hole");
    // the routed notch path is straight
    let mut r = Router::new(
        &w,
        &cp,
        RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Walkaround),
    );
    r.start(Point::mm(6.0, 10.0), 0, sig).unwrap();
    let pv = r.update(Point::mm(10.0, 10.0)).unwrap();
    assert!(pv.reached && pv.items.len() == 1, "{:?}", pv.items);
}

/// Imported arcs can be shoved: an arc corner (committed by the router with arc corners) is
/// pushed by a new head; the moved arc becomes its chord polyline at the arc's width, the
/// rebuilt board is clean and still connected.
#[test]
fn imported_arcs_are_shoved() {
    let mut b = base_builder();
    let sig = b.net("SIG");
    let other = b.net("OTHER");
    let board0 = b.build();
    // 1) an L with a rounded corner
    let w0 = import(&board0);
    let cp0 = BoardRules::new(&board0);
    let mut s = RouteSettings::from_rules(&board0, Some(other), 0, RouteMode::Walkaround);
    s.arc_radius = mm(2.0);
    let mut r = Router::new(&w0, &cp0, s.clone());
    r.start(Point::mm(5.0, 10.0), 0, other).unwrap();
    r.update(Point::mm(25.0, 25.0)).unwrap();
    let tx = r.commit().unwrap();
    let mut bb = BoardBuilder::from_board(board0);
    apply(&to_model_edit(&tx, &w0, s.via_hole), &mut bb);
    let board = bb.build();
    assert_eq!(board.arcs().len(), 1);
    let arc = board.arcs().iter().next().unwrap().clone();
    // 2) a head straight through the arc's bulge, in shove mode
    let w = import(&board);
    let cp = BoardRules::new(&board);
    assert!(violations(&w, &cp).is_empty());
    let mid = arc.point_at((arc.start_angle + arc.end_angle) / 2.0);
    let mut s2 = RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Shove);
    s2.corner = tr_route::line::CornerMode::AnyAngle;
    s2.reround_arcs = false; // first the plain chord polyline export
    let mut r = Router::new(&w, &cp, s2.clone());
    // from inside the L's corner region diagonally out through the arc
    let dir = (
        (mid.x - arc.center.x) as f64 / arc.radius as f64,
        (mid.y - arc.center.y) as f64 / arc.radius as f64,
    );
    let from = Point::new(
        arc.center.x - (dir.0 * mm(1.0) as f64) as i64,
        arc.center.y - (dir.1 * mm(1.0) as f64) as i64,
    );
    let to = Point::new(
        mid.x + (dir.0 * mm(0.3) as f64) as i64,
        mid.y + (dir.1 * mm(0.3) as f64) as i64,
    );
    r.start(from, 0, sig).unwrap();
    let pv = r.update(to).unwrap();
    assert!(
        pv.reached && pv.shove_fallback.is_none(),
        "{:?}",
        pv.shove_fallback
    );
    let tx = r.commit().unwrap();
    let edit = to_model_edit(&tx, &w, s2.via_hole);
    assert!(edit.removed.contains(&arc.id.into()), "the arc was moved");
    // moved chords come back at the arc's width
    assert!(edit.added.iter().any(|c| matches!(c,
        NewCopper::Track { width, net, .. } if *width == arc.width && *net == Some(other))));
    let board_before = board.clone();
    let mut bb = BoardBuilder::from_board(board.clone());
    apply(&edit, &mut bb);
    let after = bb.build();
    assert_eq!(after.arcs().len(), 0);
    assert!(violations(&import(&after), &BoardRules::new(&after)).is_empty());
    // 3) re-rounded: the moved chord polyline gets arcs again (kept arc pieces + tangent arcs
    // at the new corners), at the arc's own width; clean, connected, deterministic
    let rr = reround_arcs(&tx, &w, &cp);
    assert_eq!(rr, reround_arcs(&tx, &w, &cp));
    assert_eq!(rr, reround_arcs(&rr, &w, &cp), "idempotent");
    // the router does the same itself (default `reround_arcs`), preview == commit
    let mut s3 = s2.clone();
    s3.reround_arcs = true;
    let mut r3 = Router::new(&w, &cp, s3);
    r3.start(from, 0, sig).unwrap();
    let pv3 = r3.update(to).unwrap();
    let tx3 = r3.commit().unwrap();
    assert_eq!(tx3, rr);
    let mut pv_arcs = pv3.arcs.clone();
    let mut tx_arcs = tx3.arcs.clone();
    pv_arcs.sort_by_key(|a| (a.arc.start.x, a.arc.start.y));
    tx_arcs.sort_by_key(|a| (a.arc.start.x, a.arc.start.y));
    assert_eq!(pv_arcs, tx_arcs, "preview shows the re-rounded arcs");
    assert!(!rr.arcs.is_empty(), "shoved arc re-rounded");
    let edit = to_model_edit(&rr, &w, s2.via_hole);
    let mut bb = BoardBuilder::from_board(board_before);
    apply(&edit, &mut bb);
    let after = bb.build();
    eprintln!(
        "re-rounded shoved arc: {} arcs, {} tracks of the net",
        after.arcs().len(),
        after
            .tracks()
            .iter()
            .filter(|t| t.net == Some(other))
            .count()
    );
    assert!(!after.arcs().is_empty());
    for a in after.arcs() {
        assert_eq!(a.width, arc.width);
        assert!(a.radius > 0);
    }
    assert!(violations(&import(&after), &BoardRules::new(&after)).is_empty());
    // every arc end meets (± 2 µm) a track or another arc of the net
    let ends: Vec<Point> = after
        .tracks()
        .iter()
        .filter(|t| t.net == Some(other))
        .flat_map(|t| [t.start, t.end])
        .chain(
            after
                .arcs()
                .iter()
                .flat_map(|a| [a.start_point(), a.end_point()]),
        )
        .collect();
    for a in after.arcs() {
        for p in [a.start_point(), a.end_point()] {
            let n = ends
                .iter()
                .filter(|q| tr_model::units::dist2(**q, p) <= ((2 * MM / 1000) as i128).pow(2))
                .count();
            assert!(n >= 2, "arc end {p:?} is connected");
        }
    }
}

/// Re-rounding fuzz: a board with rounded L corners (tracks + tangent arcs, several radii);
/// random shove heads through them. Every commit is re-rounded: deterministic, the rebuilt
/// board is clean, every arc keeps its width and both of its ends stay connected.
#[test]
fn reround_fuzz_on_rounded_corners() {
    use tr_route::gen::Rng;
    let mut b = base_builder();
    let sig = b.net("SIG");
    let mut lnets = Vec::new();
    let w0 = mm(0.2);
    // 3 × 2 rounded Ls, 12 mm × 13 mm cells
    for i in 0..3 {
        for j in 0..2 {
            let net = b.net(&format!("L{i}{j}"));
            lnets.push(net);
            let (x0, y) = (MM * (2 + 13 * i), MM * (3 + 13 * j));
            let x1 = x0 + 9 * MM;
            let r = MM * (1 + (i + j) % 3);
            let y2 = y + 10 * MM;
            b.add_track(
                Layer::Copper(0),
                Point::new(x0, y),
                Point::new(x1 - r, y),
                w0,
                Some(net),
            );
            b.add_arc(
                Layer::Copper(0),
                Point::new(x1 - r, y + r),
                r,
                270.0,
                360.0,
                w0,
                Some(net),
            );
            b.add_track(
                Layer::Copper(0),
                Point::new(x1, y + r),
                Point::new(x1, y2),
                w0,
                Some(net),
            );
        }
    }
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    assert!(violations(&w, &cp).is_empty());
    let (mut moved, mut rounded, mut arcs_total) = (0, 0, 0);
    for seed in 0..80u64 {
        let mut rng = Rng::new(7000 + seed);
        // aim at a random arc's bulge from inside its corner
        let a = board
            .arcs()
            .iter()
            .nth(rng.range(0, 6) as usize)
            .unwrap()
            .clone();
        let ang = rng.range(275, 355) as f64;
        let mid = a.point_at(ang);
        let (dx, dy) = (
            (mid.x - a.center.x) as f64 / a.radius as f64,
            (mid.y - a.center.y) as f64 / a.radius as f64,
        );
        let back = rng.range(MM / 2, 2 * MM) as f64;
        let ahead = rng.range(MM / 10, MM) as f64;
        let from = Point::new(
            a.center.x - (dx * back) as i64,
            a.center.y - (dy * back) as i64,
        );
        let to = Point::new(mid.x + (dx * ahead) as i64, mid.y + (dy * ahead) as i64);
        let mut s = RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Shove);
        if seed % 2 == 0 {
            s.corner = tr_route::line::CornerMode::AnyAngle;
        }
        let mut r = Router::new(&w, &cp, s.clone());
        if r.start(from, 0, sig).is_err() {
            continue;
        }
        let Ok(pv) = r.update(to) else { continue };
        if !pv.reached || pv.shove_fallback.is_some() {
            continue;
        }
        let Ok(tx) = r.commit() else { continue };
        // the router's commit is already re-rounded (default setting); idempotent
        let rr = reround_arcs(&tx, &w, &cp);
        assert_eq!(rr, tx, "seed {seed}: not idempotent");
        let edit = to_model_edit(&rr, &w, s.via_hole);
        if !edit.removed.contains(&a.id.into()) {
            continue;
        }
        moved += 1;
        let mut bb = BoardBuilder::from_board(board.clone());
        apply(&edit, &mut bb);
        let after = bb.build();
        let v = violations(&import(&after), &BoardRules::new(&after));
        assert!(
            v.is_empty(),
            "seed {seed}: re-rounded board not clean: {v:?}"
        );
        let n = a.net;
        let narcs = after.arcs().iter().filter(|x| x.net == n).count();
        if narcs > 0 {
            rounded += 1;
            arcs_total += narcs;
        }
        let ends: Vec<Point> = after
            .tracks()
            .iter()
            .filter(|t| t.net == n)
            .flat_map(|t| [t.start, t.end])
            .chain(
                after
                    .arcs()
                    .iter()
                    .filter(|x| x.net == n)
                    .flat_map(|x| [x.start_point(), x.end_point()]),
            )
            .collect();
        for x in after.arcs().iter().filter(|x| x.net == n) {
            assert_eq!(x.width, w0, "seed {seed}");
            for p in [x.start_point(), x.end_point()] {
                let k = ends
                    .iter()
                    .filter(|q| tr_model::units::dist2(**q, p) <= ((2 * MM / 1000) as i128).pow(2))
                    .count();
                assert!(k >= 2, "seed {seed}: arc end {p:?} dangling");
            }
        }
    }
    eprintln!("reround fuzz: {moved} shoved arcs, {rounded} re-rounded ({arcs_total} arcs)");
    assert!(moved >= 20, "too few shoved arcs: {moved}");
    assert!(rounded * 10 >= moved * 8, "re-rounded {rounded}/{moved}");
}

/// Drag + re-rounding: a 45° segment inside a rounded corner is dragged outwards and shoves
/// the arc; the drag session's preview carries the re-rounded arcs, the commit is clean and
/// exports arcs at the arc's width with connected ends.
#[test]
fn dragged_segment_shoves_and_rerounds_an_arc() {
    use tr_route::drag::{DragSession, DragSettings, DragTarget};
    use tr_route::model::item_of;
    let mut b = base_builder();
    let a_net = b.net("A");
    let b_net = b.net("B");
    let w0 = mm(0.2);
    let r = 3 * MM;
    let (x1, y0) = (25 * MM, 5 * MM);
    let c = Point::new(x1 - r, y0 + r);
    b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y0),
        Point::new(x1 - r, y0),
        w0,
        Some(a_net),
    );
    b.add_arc(Layer::Copper(0), c, r, 270.0, 360.0, w0, Some(a_net));
    b.add_track(
        Layer::Copper(0),
        Point::new(x1, y0 + r),
        Point::new(x1, 25 * MM),
        w0,
        Some(a_net),
    );
    // 45° segment (direction (1, 1)) 1.2 mm inside the arc's middle
    let k = std::f64::consts::FRAC_1_SQRT_2;
    let d = (r - mm(1.2)) as f64;
    let m = Point::new(c.x + (k * d) as i64, c.y - (k * d) as i64);
    let h = MM as f64 * k;
    let seg = b.add_track(
        Layer::Copper(0),
        Point::new(m.x - h as i64, m.y - h as i64),
        Point::new(m.x + h as i64, m.y + h as i64),
        w0,
        Some(b_net),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    assert!(violations(&w, &cp).is_empty());
    let arc_id = board.arcs().iter().next().unwrap().id;
    let mut ds = DragSession::new(&w, &cp, DragSettings::default());
    ds.start(DragTarget::Segment(item_of(seg))).unwrap();
    let to = Point::new(
        m.x + (k * mm(1.4) as f64) as i64,
        m.y - (k * mm(1.4) as f64) as i64,
    );
    let pv = ds.update(to).unwrap().clone();
    assert!(pv.applied > 0.99, "{pv:?}");
    assert!(!pv.arcs.is_empty(), "preview carries the re-rounded arcs");
    let tx = ds.commit().unwrap();
    assert_eq!(tx.arcs, pv.arcs);
    let edit = to_model_edit(&tx, &w, mm(0.3));
    assert!(edit.removed.contains(&arc_id.into()), "the arc was shoved");
    let mut bb = BoardBuilder::from_board(board.clone());
    apply(&edit, &mut bb);
    let after = bb.build();
    assert!(violations(&import(&after), &BoardRules::new(&after)).is_empty());
    let arcs: Vec<_> = after
        .arcs()
        .iter()
        .filter(|x| x.net == Some(a_net))
        .collect();
    assert!(!arcs.is_empty());
    let ends: Vec<Point> = after
        .tracks()
        .iter()
        .filter(|t| t.net == Some(a_net))
        .flat_map(|t| [t.start, t.end])
        .chain(arcs.iter().flat_map(|x| [x.start_point(), x.end_point()]))
        .collect();
    for x in &arcs {
        assert_eq!(x.width, w0);
        for p in [x.start_point(), x.end_point()] {
            let n = ends
                .iter()
                .filter(|q| tr_model::units::dist2(**q, p) <= ((2 * MM / 1000) as i128).pow(2))
                .count();
            assert!(n >= 2, "arc end {p:?} dangling");
        }
    }
    eprintln!("drag re-rounding: {} arcs", arcs.len());
}

/// A stricter `IsArc` rule: new router tracks resolve as `Track` + `Arc` (conservative, they
/// may be exported as arcs) unless the session exports no arcs
/// (`new_tracks_may_be_arcs(false)`); vias and imported tracks are unaffected.
#[test]
fn arc_rule_for_new_tracks_follows_the_session() {
    use tr_route::item::{Item, NetId as RNet};
    let mut b = base_builder();
    let n1 = b.net("N1");
    let n2 = b.net("N2");
    b.add_rule(
        "arcs",
        1,
        Scope::Query("IsArc".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(0.4) },
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(5.0, 5.0),
        Point::mm(15.0, 5.0),
        mm(0.2),
        Some(n2),
    );
    let board = b.build();
    let world = import(&board);
    let imported = world.iter().find(|it| it.net == n2).unwrap().clone();
    let base = board.defaults().clearance;
    assert!(base < mm(0.4));
    let new_track = |net: RNet| Item {
        id: 9_999_999,
        net,
        shape: Shape::Track {
            a: Point::mm(5.0, 6.0),
            b: Point::mm(15.0, 6.0),
            width: mm(0.2),
            layer: 0,
        },
        locked: false,
    };
    let t = new_track(n1);
    let conservative = BoardRules::with_overrides(&board, &world);
    assert_eq!(conservative.clearance(&t, &imported), mm(0.4));
    let straight = BoardRules::with_overrides(&board, &world).new_tracks_may_be_arcs(false);
    assert_eq!(straight.clearance(&t, &imported), base);
    assert_eq!(straight.clearance(&imported, &t), base);
    let s = RouteSettings {
        arc_radius: 0,
        reround_arcs: false,
        ..RouteSettings::default()
    };
    assert!(!s.exports_arcs());
    assert!(
        RouteSettings::default().exports_arcs(),
        "re-rounding is on by default"
    );
}

/// Exact per-item kinds (`NewTrackKinds::PerItem`, `BoardRules::for_session`): only tracks of
/// the session's arc nets and moved copies of imported arc chords keep the stricter `IsArc`
/// rule; every other new track is a `Track`.
#[test]
fn per_item_arc_rule_for_new_tracks() {
    use tr_route::item::{Item, NetId as RNet};
    use tr_route::model::NewTrackKinds;
    let mut b = base_builder();
    let n1 = b.net("N1");
    let n2 = b.net("N2");
    let n3 = b.net("N3");
    b.add_rule(
        "arcs",
        1,
        Scope::Query("IsArc".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(0.4) },
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(5.0, 5.0),
        Point::mm(15.0, 5.0),
        mm(0.2),
        Some(n2),
    );
    b.add_arc(
        Layer::Copper(0),
        Point::mm(20.0, 20.0),
        mm(3.0),
        0.0,
        90.0,
        mm(0.25),
        Some(n3),
    );
    let board = b.build();
    let world = import(&board);
    let imported = world.iter().find(|it| it.net == n2).unwrap().clone();
    let chord = world
        .iter()
        .find(|it| it.net == n3 && world.origin(it.id).is_some_and(|o| o.0 != it.id))
        .expect("imported arc chord")
        .clone();
    let base = board.defaults().clearance;
    assert!(base < mm(0.4));
    let new_track = |net: RNet, width| Item {
        id: 9_999_999,
        net,
        shape: Shape::Track {
            a: Point::mm(5.0, 6.0),
            b: Point::mm(15.0, 6.0),
            width,
            layer: 0,
        },
        locked: false,
    };
    let Shape::Track { width: cw, .. } = chord.shape else {
        panic!("chord is a track")
    };
    let routed = new_track(n1, mm(0.2));
    let victim = new_track(n3, mm(0.2)); // straight copy of another net
    let chord_copy = Item {
        id: 9_999_998,
        ..new_track(n3, cw)
    };
    let per_item = |chord_copies| {
        BoardRules::with_overrides(&board, &world).new_tracks(NewTrackKinds::PerItem {
            arc_nets: vec![n1],
            chord_copies,
        })
    };
    let cp = per_item(true);
    assert_eq!(cp.clearance(&routed, &imported), mm(0.4));
    assert_eq!(cp.clearance(&victim, &imported), base);
    assert_eq!(cp.clearance(&imported, &victim), base);
    assert_eq!(cp.clearance(&chord_copy, &imported), mm(0.4));
    // the imported chord itself is an arc object
    assert_eq!(cp.clearance(&chord, &imported), mm(0.4));
    let cp = per_item(false);
    assert_eq!(cp.clearance(&chord_copy, &imported), base);
    // `for_session` from the settings
    let s = |arc_radius, reround_arcs| RouteSettings {
        arc_radius,
        reround_arcs,
        ..RouteSettings::default()
    };
    let cp = BoardRules::for_session(&board, &world, &s(0, false), &[n1]);
    assert_eq!(cp.clearance(&routed, &imported), base);
    assert_eq!(cp.clearance(&chord_copy, &imported), base);
    let cp = BoardRules::for_session(&board, &world, &s(mm(0.5), false), &[n1]);
    assert_eq!(cp.clearance(&routed, &imported), mm(0.4));
    assert_eq!(cp.clearance(&victim, &imported), base);
    assert_eq!(cp.clearance(&chord_copy, &imported), base);
    let cp = BoardRules::for_session(&board, &world, &s(0, true), &[n1]);
    assert_eq!(cp.clearance(&routed, &imported), base);
    assert_eq!(cp.clearance(&chord_copy, &imported), mm(0.4));
    // `for_pair_session` (run 36): both member nets are arc nets when the pair rounds corners
    let ps = |arc_radius, reround_arcs| tr_route::model::PairSessionSettings {
        arc_radius,
        reround_arcs,
        ..Default::default()
    };
    let style = tr_route::diffpair::PairStyle {
        net_p: n1,
        net_n: n2,
        width: mm(0.15),
        gap: mm(0.2),
        layer: 0,
        max_uncoupled: mm(2.0),
    };
    let member_n = new_track(n2, mm(0.2));
    let foreign = new_track(n3, mm(0.3));
    let cp = BoardRules::for_pair_session(&board, &world, &ps(0, false), &style);
    assert_eq!(cp.clearance(&routed, &imported), base);
    assert_eq!(cp.clearance(&member_n, &foreign), base);
    assert_eq!(cp.clearance(&chord_copy, &imported), base);
    let cp = BoardRules::for_pair_session(&board, &world, &ps(mm(0.5), false), &style);
    assert_eq!(cp.clearance(&routed, &imported), mm(0.4));
    assert_eq!(cp.clearance(&member_n, &foreign), mm(0.4));
    assert_eq!(cp.clearance(&victim, &imported), base);
    assert_eq!(cp.clearance(&chord_copy, &imported), base);
    let cp = BoardRules::for_pair_session(&board, &world, &ps(0, true), &style);
    assert_eq!(cp.clearance(&routed, &imported), base);
    assert_eq!(cp.clearance(&chord_copy, &imported), mm(0.4));
    // the conservative default is unchanged
    let cp = BoardRules::with_overrides(&board, &world);
    assert_eq!(cp.clearance(&victim, &imported), mm(0.4));
}

/// A tune session on a track – imported arc – track corner (same net, layer and width) spans
/// the arc (run 30): the chain continues over the arc's chord items, the arc counts with its
/// true length, the commit gives the untouched arc back as an arc of the original circle at
/// the arc's width, the exported copper is as long as the tuner says, connected, clean for the
/// router and for tr-geom, and deterministic. Started on the arc itself: the same chain.
#[test]
fn tune_session_spans_an_imported_arc_corner() {
    use tr_geom::drc::check_board;
    use tr_geom::model::{from_model, ModelClearance};
    use tr_route::model::item_of;
    use tr_route::tune::{MeanderSettings, TuneSession, TuneStatus};
    let mut b = base_builder();
    let a_net = b.net("A");
    let w0 = mm(0.2);
    let r = 3 * MM;
    let (x1, y0) = (25 * MM, 5 * MM);
    let c = Point::new(x1 - r, y0 + r);
    let t0 = b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y0),
        Point::new(x1 - r, y0),
        w0,
        Some(a_net),
    );
    b.add_arc(Layer::Copper(0), c, r, 270.0, 360.0, w0, Some(a_net));
    b.add_track(
        Layer::Copper(0),
        Point::new(x1, y0 + r),
        Point::new(x1, 25 * MM),
        w0,
        Some(a_net),
    );
    let board = b.build();
    let arc_id = board.arcs().iter().next().unwrap().id;
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let true_len = 17.0 * MM as f64 * 2.0 + r as f64 * std::f64::consts::FRAC_PI_2;
    // a chord item of the arc
    let chord = w
        .iter()
        .find(|it| w.origin(it.id) == Some(arc_id.into()))
        .unwrap()
        .id;
    for arcs in [false, true] {
        let mut ms = MeanderSettings::for_track(w0, mm(0.2));
        ms.arcs = arcs;
        let run = || {
            let mut ts = TuneSession::new(&w, &cp, ms, 0.0);
            ts.start(item_of(t0), Pt::new(8 * MM, y0)).unwrap();
            let base = ts.base_length().unwrap();
            ts.target = base + 3.0 * MM as f64;
            let r = ts.update(Pt::new(x1, 22 * MM)).unwrap().clone();
            (base, r, ts.commit().unwrap())
        };
        let (base, res, tx) = run();
        assert!(
            (base - true_len).abs() < tr_model::units::UNITS_PER_UM as f64,
            "arcs {arcs}: base {base} vs {true_len} – the chain must span the arc"
        );
        // started on the arc's chord: the same chain
        let mut ts = TuneSession::new(&w, &cp, ms, 0.0);
        ts.start(chord, Pt::new(x1, y0)).unwrap();
        assert!(
            (ts.base_length().unwrap() - base).abs() < 1.0,
            "arcs {arcs}"
        );
        assert_eq!(res.result.status, TuneStatus::Reached, "arcs {arcs}");
        let (_, _, tx2) = run();
        assert_eq!(format!("{tx:?}"), format!("{tx2:?}"), "deterministic");
        let edit = to_model_edit(&tx, &w, mm(0.3));
        assert!(edit.removed.contains(&arc_id.into()), "arcs {arcs}");
        let mut bb = BoardBuilder::from_board(board.clone());
        apply(&edit, &mut bb);
        let after = bb.build();
        assert!(violations(&import(&after), &BoardRules::new(&after)).is_empty());
        let v = check_board(&from_model(&after), &ModelClearance::new(&after));
        assert!(v.is_empty(), "arcs {arcs}: tr-geom finds {v:?}");
        // the original arc is back (whole: the meanders sit on the legs), at its width
        let kept: Vec<_> = after
            .arcs()
            .iter()
            .filter(|x| {
                x.net == Some(a_net)
                    && (x.center.x - c.x).abs() <= 2
                    && (x.center.y - c.y).abs() <= 2
                    && (x.radius - r).abs() <= 2
            })
            .collect();
        assert_eq!(kept.len(), 1, "arcs {arcs}: {:?}", after.arcs());
        assert_eq!(kept[0].width, w0);
        // exported length of net A == the tuner's length (± 1 µm), within the tolerance
        let len: f64 = after
            .tracks()
            .iter()
            .filter(|t| t.net == Some(a_net))
            .map(|t| t.start.dist(t.end))
            .chain(
                after
                    .arcs()
                    .iter()
                    .filter(|x| x.net == Some(a_net))
                    .map(|x| {
                        (x.end_angle - x.start_angle).rem_euclid(360.0).to_radians()
                            * x.radius as f64
                    }),
            )
            .sum();
        assert!(
            (len - res.result.length).abs() < tr_model::units::UNITS_PER_UM as f64,
            "arcs {arcs}: exported {len} vs tuned {}",
            res.result.length
        );
        assert!((len - (base + 3.0 * MM as f64)).abs() <= ms.tolerance);
        // connected: every copper end meets another one except the two chain ends
        let ends: Vec<Point> = after
            .tracks()
            .iter()
            .filter(|t| t.net == Some(a_net))
            .flat_map(|t| [t.start, t.end])
            .chain(
                after
                    .arcs()
                    .iter()
                    .filter(|x| x.net == Some(a_net))
                    .flat_map(|x| [x.start_point(), x.end_point()]),
            )
            .collect();
        let lone = ends
            .iter()
            .filter(|p| ends.iter().filter(|q| q.dist(**p) <= 2.0).count() < 2)
            .count();
        assert_eq!(lone, 2, "arcs {arcs}");
    }
}

/// One-shot `tune_chain` across an imported arc corner (run 33): the chain spans the arc and
/// the lengths are as exported – after `reround_arcs` gives the chord run back as the arc, the
/// copper is as long as `result.length` (± 1 µm) and on target (before, the arc's chords were
/// counted as straight – at the default arc tolerance that is below 1 nm, so this guards the
/// accounting and the re-rounding path rather than a visible error).
#[test]
fn tune_chain_counts_spanned_arcs_as_exported() {
    use tr_route::model::item_of;
    use tr_route::router::Transaction;
    use tr_route::tune::{tune_chain, MeanderSettings, TuneStatus};
    let mut b = base_builder();
    let a_net = b.net("A");
    let w0 = mm(0.2);
    let r = 3 * MM;
    let (x1, y0) = (25 * MM, 5 * MM);
    let c = Point::new(x1 - r, y0 + r);
    let t0 = b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y0),
        Point::new(x1 - r, y0),
        w0,
        Some(a_net),
    );
    b.add_arc(Layer::Copper(0), c, r, 270.0, 360.0, w0, Some(a_net));
    b.add_track(
        Layer::Copper(0),
        Point::new(x1, y0 + r),
        Point::new(x1, 25 * MM),
        w0,
        Some(a_net),
    );
    let board = b.build();
    let arc_id = board.arcs().iter().next().unwrap().id;
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let true_len = 17.0 * MM as f64 * 2.0 + r as f64 * std::f64::consts::FRAC_PI_2;
    for arcs in [false, true] {
        let mut ms = MeanderSettings::for_track(w0, mm(0.2));
        ms.arcs = arcs;
        let target = true_len + 3.0 * MM as f64;
        let t = tune_chain(&w, &cp, item_of(t0), target, &ms).unwrap();
        assert_eq!(t.result.status, TuneStatus::Reached, "arcs {arcs}");
        let tx = Transaction {
            added: t.added.clone(),
            removed: t.removed.clone(),
            arcs: t.arcs.clone(),
            ..Default::default()
        };
        let tx = tr_route::reround::reround_arcs(&tx, &w, &cp);
        let edit = to_model_edit(&tx, &w, mm(0.3));
        assert!(edit.removed.contains(&arc_id.into()), "arcs {arcs}");
        let mut bb = BoardBuilder::from_board(board.clone());
        apply(&edit, &mut bb);
        let after = bb.build();
        assert!(violations(&import(&after), &BoardRules::new(&after)).is_empty());
        let len: f64 = after
            .tracks()
            .iter()
            .filter(|t| t.net == Some(a_net))
            .map(|t| t.start.dist(t.end))
            .chain(
                after
                    .arcs()
                    .iter()
                    .filter(|x| x.net == Some(a_net))
                    .map(|x| {
                        (x.end_angle - x.start_angle).rem_euclid(360.0).to_radians()
                            * x.radius as f64
                    }),
            )
            .sum();
        assert!(
            (len - t.result.length).abs() < tr_model::units::UNITS_PER_UM as f64,
            "arcs {arcs}: exported {len} vs tuned {}",
            t.result.length
        );
        assert!(
            (len - target).abs() <= ms.tolerance,
            "arcs {arcs}: {len} vs {target}"
        );
    }
}

/// A pair tune session on a coupled pair whose corner is a pair of concentric imported arcs
/// (run 32): both member chains continue over their arc's chord items, the arcs count with
/// their true lengths, the commit gives each untouched arc back as an arc of its original
/// circle at the arc's width, the exported member lengths are the session's (± 1 µm) and reach
/// the target, the board is clean for the router and for tr-geom, and the result is
/// deterministic. Started on the partner's arc chord: the same pair.
#[test]
fn pair_tune_session_spans_imported_arc_corners() {
    use tr_geom::drc::check_board;
    use tr_geom::model::{from_model, ModelClearance};
    use tr_route::diffpair::{pair_meander_settings, PairStyle, PairTuneSession};
    use tr_route::model::item_of;
    use tr_route::tune::{MeanderStyle, TuneStatus};
    let mut b = base_builder();
    let np = b.net("D_P");
    let nn = b.net("D_N");
    let (w0, gap) = (mm(0.15), mm(0.3));
    let pitch = w0 + gap;
    let r = 3 * MM;
    let (x1, y0) = (25 * MM, 5 * MM);
    let c = Point::new(x1 - r, y0 + r);
    // P outside (radius r), N inside (radius r − pitch), same centre
    let t0 = b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y0),
        Point::new(x1 - r, y0),
        w0,
        Some(np),
    );
    b.add_arc(Layer::Copper(0), c, r, 270.0, 360.0, w0, Some(np));
    b.add_track(
        Layer::Copper(0),
        Point::new(x1, y0 + r),
        Point::new(x1, 25 * MM),
        w0,
        Some(np),
    );
    b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y0 + pitch),
        Point::new(x1 - r, y0 + pitch),
        w0,
        Some(nn),
    );
    b.add_arc(Layer::Copper(0), c, r - pitch, 270.0, 360.0, w0, Some(nn));
    b.add_track(
        Layer::Copper(0),
        Point::new(x1 - pitch, y0 + r),
        Point::new(x1 - pitch, 25 * MM),
        w0,
        Some(nn),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    assert!(
        violations(&w, &cp).is_empty(),
        "the pair is clean before tuning"
    );
    let quarter = std::f64::consts::FRAC_PI_2;
    let true_p = 17.0 * MM as f64 * 2.0 + r as f64 * quarter;
    let true_n = 17.0 * MM as f64 * 2.0 + (r - pitch) as f64 * quarter;
    let arc_n = board.arcs().iter().find(|a| a.net == Some(nn)).unwrap().id;
    let chord_n = w
        .iter()
        .find(|it| w.origin(it.id) == Some(arc_n.into()))
        .unwrap()
        .id;
    let st = PairStyle {
        net_p: np,
        net_n: nn,
        width: w0,
        gap,
        layer: 0,
        max_uncoupled: 2 * MM,
    };
    for arcs in [false, true] {
        let mut ms = pair_meander_settings(&st, MeanderStyle::Accordion);
        ms.arcs = arcs;
        let run = || {
            let mut ts = PairTuneSession::new(&w, &cp, st, ms, 0.0);
            ts.start(item_of(t0), Pt::new(8 * MM, y0)).unwrap();
            let base = ts.base_lengths().unwrap();
            ts.target = (base.0 + base.1) / 2.0 + 3.0 * MM as f64;
            ts.update(Pt::new(x1, 22 * MM)).unwrap();
            let r = ts.settle().unwrap().clone();
            (base, r, ts.commit().unwrap())
        };
        let (base, res, tx) = run();
        let um = tr_model::units::UNITS_PER_UM as f64;
        assert!(
            (base.0 - true_p).abs() < um && (base.1 - true_n).abs() < um,
            "arcs {arcs}: base {base:?} vs {true_p} / {true_n} – the chains must span the arcs"
        );
        // started on the partner's arc chord: the same pair (members swapped)
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, 0.0);
        ts.start(chord_n, Pt::new(x1 - pitch, y0 + r)).unwrap();
        let b2 = ts.base_lengths().unwrap();
        assert!(
            (b2.0 - base.1).abs() < 1.0 && (b2.1 - base.0).abs() < 1.0,
            "arcs {arcs}: {b2:?} vs {base:?}"
        );
        assert_eq!(res.status, TuneStatus::Reached, "arcs {arcs}");
        assert!(res.bumps > 0);
        let (_, _, tx2) = run();
        assert_eq!(format!("{tx:?}"), format!("{tx2:?}"), "deterministic");
        let edit = to_model_edit(&tx, &w, mm(0.3));
        let mut bb = BoardBuilder::from_board(board.clone());
        apply(&edit, &mut bb);
        let after = bb.build();
        assert!(violations(&import(&after), &BoardRules::new(&after)).is_empty());
        let v = check_board(&from_model(&after), &ModelClearance::new(&after));
        assert!(v.is_empty(), "arcs {arcs}: tr-geom finds {v:?}");
        // both original arcs back on their circles at their width (the meanders sit on the
        // legs: they are whole)
        for (net, rad) in [(np, r), (nn, r - pitch)] {
            let kept: Vec<_> = after
                .arcs()
                .iter()
                .filter(|x| {
                    x.net == Some(net)
                        && (x.center.x - c.x).abs() <= 2
                        && (x.center.y - c.y).abs() <= 2
                        && (x.radius - rad).abs() <= 2
                })
                .collect();
            assert_eq!(kept.len(), 1, "arcs {arcs}: {:?}", after.arcs());
            assert_eq!(kept[0].width, w0);
        }
        // exported member lengths == the session's (± 1 µm); the mean reaches the target
        let len = |net| -> f64 {
            after
                .tracks()
                .iter()
                .filter(|t| t.net == Some(net))
                .map(|t| t.start.dist(t.end))
                .chain(after.arcs().iter().filter(|x| x.net == Some(net)).map(|x| {
                    (x.end_angle - x.start_angle).rem_euclid(360.0).to_radians() * x.radius as f64
                }))
                .sum()
        };
        let (lp, ln) = (len(np), len(nn));
        assert!(
            (lp - res.lengths.0).abs() < um && (ln - res.lengths.1).abs() < um,
            "arcs {arcs}: exported {lp} / {ln} vs tuned {:?}",
            res.lengths
        );
        let mean0 = (base.0 + base.1) / 2.0;
        assert!(((lp + ln) / 2.0 - (mean0 + 3.0 * MM as f64)).abs() <= ms.tolerance);
        // connected: every copper end of a member meets another one except its two chain ends
        for net in [np, nn] {
            let ends: Vec<Point> = after
                .tracks()
                .iter()
                .filter(|t| t.net == Some(net))
                .flat_map(|t| [t.start, t.end])
                .chain(
                    after
                        .arcs()
                        .iter()
                        .filter(|x| x.net == Some(net))
                        .flat_map(|x| [x.start_point(), x.end_point()]),
                )
                .collect();
            let lone = ends
                .iter()
                .filter(|p| ends.iter().filter(|q| q.dist(**p) <= 2.0).count() < 2)
                .count();
            assert_eq!(lone, 2, "arcs {arcs}");
        }
    }
}

/// Locked free tracks (tr-model 0.14.1 reads `PrimFlags::locked` from files) are never pushed:
/// the same shove that moves ≥ 7 bus chains in `shove_commit_round_trip_is_clean` removes no
/// locked track, and the committed board stays clean. The tracks are locked in the model
/// (`BoardBuilder::track_mut` → `PrimFlags::locked`), so the import path is covered too.
#[test]
fn locked_tracks_stay_under_shove() {
    let s = BusBoardSpec {
        tracks: 12,
        ..BusBoardSpec::default()
    };
    let src = bus_board_model(&s);
    let free: Vec<_> = src
        .tracks()
        .iter()
        .filter(|t| t.component.is_none())
        .map(|t| t.id)
        .collect();
    let mut bb = BoardBuilder::from_board(src);
    for id in &free {
        bb.track_mut(*id).unwrap().flags.locked = true;
    }
    let head_net = bb.net("HEAD");
    let board = bb.build();
    let w = import(&board);
    let locked: Vec<_> = w
        .iter()
        .filter(|it| {
            matches!(it.shape, Shape::Track { .. }) && it.locked && w.origin(it.id).is_some()
        })
        .map(|it| it.id)
        .collect();
    assert!(locked.len() >= 3 * s.tracks, "bus tracks imported locked");
    let cp = BoardRules::new(&board);
    let settings = RouteSettings::from_rules(&board, Some(head_net), 0, RouteMode::Shove);
    let mut r = Router::new(&w, &cp, settings.clone());
    r.start(Pt::new(10 * MM, s.y_top + 3 * MM), 0, head_net)
        .unwrap();
    let _ = r.update(Pt::new(30 * MM, s.y_top - 6 * s.pitch() - s.pitch() / 2));
    let tx = r.commit().unwrap();
    let edit = to_model_edit(&tx, &w, settings.via_hole);
    for id in &locked {
        let origin = w.origin(*id).unwrap();
        assert!(
            !edit.removed.contains(&origin),
            "locked track {id} was pushed"
        );
    }
    let mut bb = BoardBuilder::from_board(board.clone());
    apply(&edit, &mut bb);
    let after = bb.build();
    let w2 = import(&after);
    let cp2 = BoardRules::new(&after);
    assert!(violations(&w2, &cp2).is_empty());
}

/// tr-model 0.18.0: members of a parametric SmartUnion (type 9) are rebuilt by RefEDA from the
/// union parameters, so the router imports them locked (never shoved / dragged); members of
/// other union kinds and unknown indices stay movable.
#[test]
fn parametric_union_members_import_locked() {
    use tr_model::{SmartUnion, TrackId};
    let mut b = base_builder();
    let n = b.net("N");
    let mk = |b: &mut BoardBuilder, y: f64| {
        b.add_track(
            Layer::Copper(0),
            Point::mm(2.0, y),
            Point::mm(8.0, y),
            mm(0.2),
            Some(n),
        )
    };
    let t_rect = mk(&mut b, 2.0);
    let t_other = mk(&mut b, 4.0);
    let t_unknown = mk(&mut b, 6.0);
    let t_plain = mk(&mut b, 8.0);
    let a_rect = b.add_arc(
        Layer::Copper(0),
        Point::mm(20.0, 10.0),
        mm(3.0),
        0.0,
        90.0,
        mm(0.2),
        Some(n),
    );
    b.track_mut(t_rect).unwrap().union_index = 3;
    b.track_mut(t_other).unwrap().union_index = 5;
    b.track_mut(t_unknown).unwrap().union_index = 7;
    b.arc_mut(a_rect).unwrap().union_index = 3;
    let su = |index, kind| SmartUnion {
        index,
        kind,
        name: String::new(),
        params: Vec::new(),
    };
    b.set_smart_unions(vec![su(3, SmartUnion::RECTANGLE), su(5, 2)]);
    let board = b.build();
    let w = import(&board);
    let locked_of = |raw: u64| -> Vec<bool> {
        w.iter()
            .filter(|it| w.origin(it.id).is_some_and(|o| o.0 == raw))
            .map(|it| it.locked)
            .collect()
    };
    let one = |id: TrackId| locked_of(id.0);
    assert_eq!(one(t_rect), vec![true]);
    assert_eq!(one(t_other), vec![false]);
    assert_eq!(one(t_unknown), vec![false]);
    assert_eq!(one(t_plain), vec![false]);
    let chords = locked_of(a_rect.0);
    assert!(!chords.is_empty() && chords.iter().all(|&l| l));
    assert!(tr_route::model::union_rebuilt(&board, 3));
    assert!(!tr_route::model::union_rebuilt(&board, 0));
    assert!(!tr_route::model::union_rebuilt(&board, 5));
}

/// Q-095: a via adds the stack distance between the outermost two layers its net's tracks use
/// there (half of each end copper + everything between); a stub via adds nothing; the tuning
/// window and target measure the signal length (tracks + arcs + vias).
#[test]
fn via_length_is_the_stack_between_the_layers_a_via_connects() {
    use tr_route::model::{routed_length, signal_length, via_length};
    // 4 copper layers of 35 µm in 1.6 mm: dielectrics (1.6 − 0.14) / 3 each
    let mut b = Board::builder(4, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
    let n = b.net("SIG");
    let stub = b.net("STUB");
    b.add_track(
        Layer::Copper(0),
        Point::mm(5.0, 5.0),
        Point::mm(15.0, 5.0),
        mm(0.2),
        Some(n),
    );
    b.add_via(Point::mm(15.0, 5.0), mm(0.6), mm(0.3), Some(n));
    // the inner layer 2 (index 2) goes on from the via – top → layer 3 of 4
    b.add_track(
        Layer::Copper(2),
        Point::mm(15.0, 5.0),
        Point::mm(25.0, 5.0),
        mm(0.2),
        Some(n),
    );
    // a stub via: only the top track ends there
    b.add_track(
        Layer::Copper(0),
        Point::mm(5.0, 20.0),
        Point::mm(15.0, 20.0),
        mm(0.2),
        Some(stub),
    );
    b.add_via(Point::mm(15.0, 20.0), mm(0.6), mm(0.3), Some(stub));
    let board = b.build();
    let cu = tr_model::units::um(35.0) as f64;
    let diel = (mm(1.6) as f64 - 4.0 * cu) / 3.0;
    let want = cu / 2.0 + diel + cu + diel + cu / 2.0;
    let v = via_length(&board, n);
    assert!((v - want).abs() < 2.0, "via length {v} want {want}");
    assert!((signal_length(&board, n) - routed_length(&board, n) - want).abs() < 2.0);
    assert!((routed_length(&board, n) - mm(20.0) as f64).abs() < 2.0);
    assert_eq!(via_length(&board, stub), 0.0);
    assert_eq!(signal_length(&board, stub), routed_length(&board, stub));
}
