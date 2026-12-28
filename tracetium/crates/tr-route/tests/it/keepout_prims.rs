//! Keep-out primitives (run 68): tr-io-refeda delivers a file's keep-outs as ordinary
//! primitives, not `Keepout` objects – tracks / arcs / fills / regions on the Keep-Out layer
//! restrict every copper layer, copper primitives with the keep-out flag their own layer. The
//! router imports them as locked net-less obstacles with the clearance rules of a net-less
//! object, never shoves them and never exports them.

use tr_model::shape::{Contour, Shape as MShape};
use tr_model::{
    mm, Board, BoardBuilder, Change, Layer, ObjKind, Point, Rect, RegionKind, RuleKind, Scope,
};
use tr_route::geom::{Pt, PtExt};
use tr_route::item::{ClearanceProvider, Item, Shape, NO_NET};
use tr_route::model::{import, is_keepout_obj, to_model_edit, update, BoardRules};
use tr_route::router::{RouteMode, RouteSettings, Router};
use tr_route::world::World;

struct Ids {
    region: tr_model::RegionId,
    wall: tr_model::TrackId,
    fill: tr_model::FillId,
    arc: tr_model::ArcId,
}

fn board() -> (BoardBuilder, Ids) {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
    b.net("SIG");
    b.net("GND");
    b.add_rule(
        "all",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: mm(0.15) },
    );
    b.add_rule(
        "gnd",
        1,
        Scope::Net("GND".into()),
        Scope::All,
        RuleKind::Clearance { gap: mm(1.0) },
    );
    // Keep-Out layer region: both copper layers
    let sq = Contour::rect(Rect::new(Point::mm(10.0, 5.0), Point::mm(16.0, 20.0)));
    let region = b.add_region(Layer::KeepOut, MShape::new(sq), RegionKind::Copper, None);
    // keep-out flagged copper track across the board on layer 1 only
    let wall = b.add_track(
        Layer::Copper(1),
        Point::mm(25.0, 0.5),
        Point::mm(25.0, 29.5),
        mm(0.3),
        None,
    );
    b.track_mut(wall).unwrap().flags.keepout = true;
    // Keep-Out layer fill and arc
    let fill = b.add_fill(
        Layer::KeepOut,
        Point::mm(30.0, 5.0),
        Point::mm(34.0, 8.0),
        0.0,
        None,
    );
    let arc = b.add_arc(
        Layer::KeepOut,
        Point::mm(32.0, 22.0),
        mm(3.0),
        0.0,
        360.0,
        mm(0.2),
        None,
    );
    let _ = b.take_changes();
    (
        b,
        Ids {
            region,
            wall,
            fill,
            arc,
        },
    )
}

fn layers_of(w: &World, o: impl Into<tr_model::ObjectId>) -> Vec<u8> {
    let o = o.into();
    let mut v: Vec<u8> = w
        .iter()
        .filter(|it| w.origin(it.id) == Some(o))
        .map(|it| match it.shape {
            Shape::Track { layer, .. } | Shape::Poly { layer, .. } => layer,
            Shape::Via { layers, .. } => layers.0,
        })
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

#[test]
fn keepout_primitives_are_locked_netless_obstacles_on_their_layers() {
    let (b, ids) = board();
    let board = b.board();
    let w = import(board);
    assert_eq!(layers_of(&w, ids.region), vec![0, 1]);
    assert_eq!(layers_of(&w, ids.wall), vec![1]);
    assert_eq!(layers_of(&w, ids.fill), vec![0, 1]);
    assert_eq!(layers_of(&w, ids.arc), vec![0, 1]);
    for o in [
        ids.region.into(),
        ids.wall.into(),
        ids.fill.into(),
        ids.arc.into(),
    ] {
        assert!(is_keepout_obj(board, o));
        for it in w.iter().filter(|it| w.origin(it.id) == Some(o)) {
            assert!(it.locked, "{o:?} locked");
            assert_eq!(it.net, NO_NET, "{o:?} net-less");
        }
    }
}

#[test]
fn keepout_primitives_block_routing_and_keep_the_rule_clearance() {
    let (b, ids) = board();
    let board = b.board();
    let sig = board.net_by_name("SIG").unwrap().id;
    let gnd = board.net_by_name("GND").unwrap().id;
    let w = import(board);
    let cp = BoardRules::new(board);
    // the clearance of a net-less object: 1 mm for GND, 0.15 mm for SIG
    let ko = w
        .iter()
        .find(|it| w.origin(it.id) == Some(ids.region.into()))
        .unwrap()
        .clone();
    let probe = |net| Item {
        id: u64::MAX / 2,
        net,
        shape: Shape::Track {
            a: Pt::new(0, 0),
            b: Pt::new(mm(1.0), 0),
            width: mm(0.2),
            layer: 0,
        },
        locked: false,
    };
    assert_eq!(cp.clearance(&probe(gnd), &ko), mm(1.0));
    assert_eq!(cp.clearance(&probe(sig), &ko), mm(0.15));
    let inside = |p: &Pt| p.x > mm(10.0) && p.x < mm(16.0) && p.y > mm(5.0) && p.y < mm(20.0);
    for net in [sig, gnd] {
        let s = RouteSettings::from_rules(board, Some(net), 0, RouteMode::Walkaround);
        let mut r = Router::new(&w, &cp, s);
        r.start(Point::mm(3.0, 12.0), 0, net).unwrap();
        let pv = r.update(Point::mm(22.0, 12.0)).unwrap();
        assert!(pv.reached, "around the region on layer 0");
        for it in &pv.items {
            if let Shape::Track { a, b, .. } = it.shape {
                assert!(
                    !inside(&a) && !inside(&b),
                    "route avoids the keep-out region"
                );
            }
            assert!(
                w.colliding(it, &cp).is_empty(),
                "preview clear of every obstacle incl. keep-outs"
            );
        }
    }
    // layer 1: the flagged track is a wall; layer 0 passes under it
    let s = RouteSettings::from_rules(board, Some(sig), 0, RouteMode::Walkaround);
    let mut r = Router::new(&w, &cp, s.clone());
    r.start(Point::mm(22.0, 25.0), 1, sig).unwrap();
    assert!(!r.update(Point::mm(28.0, 25.0)).unwrap().reached);
    let mut r = Router::new(&w, &cp, s);
    r.start(Point::mm(22.0, 25.0), 0, sig).unwrap();
    assert!(r.update(Point::mm(28.0, 25.0)).unwrap().reached);
}

#[test]
fn shove_never_moves_or_exports_a_keepout_primitive() {
    let (b, ids) = board();
    let board = b.board();
    let sig = board.net_by_name("SIG").unwrap().id;
    let w = import(board);
    let cp = BoardRules::new(board);
    let s = RouteSettings::from_rules(board, Some(sig), 0, RouteMode::Shove);
    let mut r = Router::new(&w, &cp, s.clone());
    r.start(Point::mm(22.0, 25.0), 1, sig).unwrap();
    let _ = r.update(Point::mm(28.0, 25.0)).unwrap();
    let tx = r.commit().unwrap();
    let edit = to_model_edit(&tx, &w, s.via_hole);
    assert!(
        !edit.removed.contains(&ids.wall.into()),
        "the keep-out wall is not shoved"
    );
    for it in tx.added.iter().chain(tx.modified.iter()) {
        assert!(w.colliding(it, &cp).is_empty());
    }
}

#[test]
fn incremental_update_follows_keepout_primitive_edits() {
    let (mut b, ids) = board();
    let mut w = import(b.board());
    // move the region, un-flag the wall (now ordinary net-less copper on layer 1), delete
    // the fill
    b.translate(ids.region, Point::mm(2.0, 0.0));
    b.track_mut(ids.wall).unwrap().flags.keepout = false;
    b.remove(ids.fill);
    let mut ch = b.take_changes();
    // flag edits go through `track_mut`, which may not journal: record them explicitly
    if !ch
        .iter()
        .any(|c| matches!(c, Change::Modified(id, _) if *id == ids.wall.into()))
    {
        ch.push(Change::Modified(ids.wall.into(), ObjKind::Track));
    }
    assert!(update(&mut w, b.board(), &ch));
    let full = import(b.board());
    let canon = |w: &World| {
        let mut v: Vec<String> = w
            .iter()
            .map(|it| {
                format!(
                    "{:?}|{:?}|{}|{:?}",
                    w.origin(it.id),
                    it.net,
                    it.locked,
                    it.shape
                )
            })
            .collect();
        v.sort();
        v
    };
    assert_eq!(canon(&w), canon(&full));
    assert!(!is_keepout_obj(b.board(), ids.wall.into()));
    let wall: Vec<&Item> = w
        .iter()
        .filter(|it| w.origin(it.id) == Some(ids.wall.into()))
        .collect();
    assert_eq!(wall.len(), 1);
    assert!(!wall[0].locked, "an ordinary track again");
    assert!(layers_of(&w, ids.fill).is_empty());
}

/// Per object-kind tables: a keep-out region resolves as kind "Region" without a net.
#[test]
fn keepout_primitive_uses_the_kind_table_entry() {
    let (mut b, ids) = board();
    b.add_rule(
        "gnd",
        1,
        Scope::Net("GND".into()),
        Scope::All,
        RuleKind::ClearanceObjects {
            pairs: vec![("Track".into(), "Region".into(), mm(0.5))],
        },
    );
    let board = b.board();
    let gnd = board.net_by_name("GND").unwrap().id;
    let w = import(board);
    let cp = BoardRules::with_overrides(board, &w).new_tracks_may_be_arcs(false);
    assert!(cp.has_kind_tables());
    let ko = w
        .iter()
        .find(|it| w.origin(it.id) == Some(ids.region.into()))
        .unwrap();
    let fill = w
        .iter()
        .find(|it| w.origin(it.id) == Some(ids.fill.into()))
        .unwrap();
    let probe = Item {
        id: u64::MAX / 2,
        net: gnd,
        shape: Shape::Track {
            a: Pt::new(0, 0),
            b: Pt::new(mm(1.0), 0),
            width: mm(0.2),
            layer: 0,
        },
        locked: false,
    };
    assert_eq!(
        cp.clearance(&probe, ko),
        mm(0.5),
        "table entry Track–Region"
    );
    assert_eq!(
        cp.clearance(&probe, fill),
        mm(1.0),
        "no entry for Fill: rule gap"
    );
}

/// Editor keep-outs restricting one object kind only: a tracks-only keep-out lets vias in, a
/// vias-only keep-out lets tracks through (run 68; both were walls for everything before).
#[test]
fn kind_restricted_keepouts_ignore_the_other_kind() {
    use tr_model::{KeepoutGeom, KeepoutRestrict, LayerSet};
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
    let sig = b.net("SIG");
    let area = |x0: f64| {
        KeepoutGeom::Area(MShape::new(Contour::rect(Rect::new(
            Point::mm(x0, 5.0),
            Point::mm(x0 + 6.0, 25.0),
        ))))
    };
    let only = |tracks: bool, vias: bool| KeepoutRestrict {
        tracks,
        vias,
        ..KeepoutRestrict::default()
    };
    b.add_keepout(LayerSet::AllCopper, area(5.0), only(true, false));
    b.add_keepout(LayerSet::AllCopper, area(15.0), only(false, true));
    b.add_keepout(LayerSet::AllCopper, area(25.0), only(true, true));
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let track = |x: f64| Item {
        id: u64::MAX / 2,
        net: sig,
        shape: Shape::Track {
            a: Pt::new(mm(x), mm(15.0)),
            b: Pt::new(mm(x + 1.0), mm(15.0)),
            width: mm(0.2),
            layer: 0,
        },
        locked: false,
    };
    let via = |x: f64| Item {
        id: u64::MAX / 2,
        net: sig,
        shape: Shape::Via {
            p: Pt::new(mm(x), mm(15.0)),
            diameter: mm(0.6),
            layers: (0, 1),
        },
        locked: false,
    };
    // tracks-only area at x 5…11
    assert!(!w.colliding(&track(7.0), &cp).is_empty());
    assert!(w.colliding(&via(8.0), &cp).is_empty());
    // vias-only area at x 15…21
    assert!(w.colliding(&track(17.0), &cp).is_empty());
    assert!(!w.colliding(&via(18.0), &cp).is_empty());
    // both
    assert!(!w.colliding(&track(27.0), &cp).is_empty());
    assert!(!w.colliding(&via(28.0), &cp).is_empty());
    // a route on layer 0 crosses the vias-only area straight
    let s = RouteSettings::from_rules(&board, Some(sig), 0, RouteMode::Walkaround);
    let mut r = Router::new(&w, &cp, s);
    r.start(Point::mm(13.0, 15.0), 0, sig).unwrap();
    let pv = r.update(Point::mm(23.0, 15.0)).unwrap();
    assert!(pv.reached);
    let len: f64 = pv
        .items
        .iter()
        .map(|it| match it.shape {
            Shape::Track { a, b, .. } => a.dist(b),
            _ => 0.0,
        })
        .sum();
    assert!(len < mm(10.1) as f64, "straight through, length {len}");
}

/// Q-520: a track over a named region is a rule violation like over a solid one (measured), so the router goes around
/// it, as copper and as a keep-out.
#[test]
fn a_named_region_is_an_obstacle_like_a_solid_one() {
    let (mut b, ids) = board();
    for (layer, keepout, want) in [
        (Layer::KeepOut, false, vec![0, 1]),
        (Layer::Copper(0), true, vec![0]),
        (Layer::Copper(0), false, vec![0]),
    ] {
        for kind in [RegionKind::Copper, RegionKind::Named] {
            let r = b.region_mut(ids.region).unwrap();
            (r.kind, r.layer, r.flags.keepout) = (kind, layer, keepout);
            let world = import(b.board());
            assert_eq!(layers_of(&world, ids.region), want, "{kind:?} {layer:?}");
        }
    }
}
