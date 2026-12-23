//! Run 88: where a limit bisection stops new copper at first contact with copper that cannot
//! give way, the stop keeps `SNAP_MARGIN` (3 nm) above the clearance, so the editor's
//! file-grid snap (≤ 1.3 nm per coordinate) cannot take it under the rule. Found by the tr-geom
//! oracle at 9000 seeds (router "pads" seed 4035: a limited via 0.35 nm short of a rotated
//! pad after the snap; drag seed 5040: a segment pushing two free vias stopped 0.19 nm short
//! of a pad after the snap).

use tr_model::mm;
use tr_route::drag::{drag_segment, DragSettings};
use tr_route::geom::{dist_seg_seg, Pt};
use tr_route::item::{ConstClearance, Item, NetId, Shape, SNAP_MARGIN};
use tr_route::router::{RouteMode, RouteSettings, Router, ShoveFallback};
use tr_route::world::World;

const W: i64 = 20_000_000;
const CL: i64 = 12_500_000;

fn track(a: Pt, b: Pt, net: u64) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a,
            b,
            width: W,
            layer: 0,
        },
        locked: false,
    }
}

fn via(p: Pt, net: u64, locked: bool) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Via {
            p,
            diameter: mm(0.6),
            layers: (0, 1),
        },
        locked,
    }
}

/// Edge-to-edge gap between a new item and a via disc at `p` (diameter 0.6 mm).
fn gap_to_via(it: &Item, p: Pt) -> f64 {
    let r = mm(0.6) as f64 / 2.0;
    match it.shape {
        Shape::Track { a, b, width, .. } => dist_seg_seg(a, b, p, p) - width as f64 / 2.0 - r,
        Shape::Via { p: q, diameter, .. } => dist_seg_seg(q, q, p, p) - diameter as f64 / 2.0 - r,
        _ => f64::INFINITY,
    }
}

/// A segment dragged into a locked via (plain stop, and with free vias pushed ahead of it)
/// stops at least `SNAP_MARGIN` above the clearance, over many cursor positions.
#[test]
fn drag_stops_keep_the_snap_margin_from_fixed_copper() {
    let y0 = mm(10.0);
    let fixed_at = Pt::new(mm(15.0) + 1_234, mm(12.0) + 777);
    let mut stopped = 0;
    for push in [false, true] {
        let mut w = World::new(mm(1.0));
        let path = [
            Pt::new(0, y0),
            Pt::new(mm(4.0), y0),
            Pt::new(mm(26.0), y0),
            Pt::new(mm(30.0), y0),
        ];
        let ids: Vec<_> = path
            .windows(2)
            .map(|s| w.insert(track(s[0], s[1], 1)))
            .collect();
        w.insert(via(fixed_at, 2, true));
        if push {
            // free vias between the segment and the locked one: pushed along by the motion
            w.insert(via(Pt::new(mm(8.0) + 311, mm(11.0)), 3, false));
            w.insert(via(Pt::new(mm(22.0) - 517, mm(11.0)), 4, false));
        }
        let cp = ConstClearance(CL);
        for k in 0..120 {
            let cursor = Pt::new(mm(15.0), mm(12.5) + k * 9_973);
            let r = drag_segment(&w, &cp, ids[1], cursor, &DragSettings::default()).unwrap();
            if r.applied <= 0.0 || r.applied >= 1.0 {
                continue;
            }
            stopped += 1;
            for it in &r.added {
                let g = gap_to_via(it, fixed_at);
                assert!(
                    g >= (CL + SNAP_MARGIN) as f64 - 2.0,
                    "push {push} k {k}: gap {g} to the locked via, applied {}",
                    r.applied
                );
            }
        }
    }
    assert!(stopped >= 200, "too few limited drags: {stopped}");
}

/// A via placed by `switch_layer` in Shove mode with the Limit fallback, next to a locked via:
/// the head is shortened until the new via keeps `SNAP_MARGIN` above the clearance.
#[test]
fn limited_vias_keep_the_snap_margin_from_fixed_copper() {
    let fixed_at = Pt::new(mm(20.0) + 4_321, mm(10.6) + 99);
    let mut w = World::new(mm(1.0));
    w.insert(via(fixed_at, 2, true));
    let cp = ConstClearance(CL);
    let settings = RouteSettings {
        mode: RouteMode::Shove,
        shove_fallback: ShoveFallback::Limit,
        ..RouteSettings::default()
    };
    let mut limited = 0;
    for k in 0..150 {
        let mut r = Router::new(&w, &cp, settings.clone());
        r.start(Pt::new(0, mm(10.0)), 0, NetId(1)).unwrap();
        let cursor = Pt::new(mm(19.8) + k * 7_919, mm(10.0));
        r.update(cursor).unwrap();
        if r.switch_layer(1).is_err() {
            continue;
        }
        let tx = r.commit().unwrap();
        for it in &tx.added {
            if let Shape::Via { p, .. } = it.shape {
                limited += (p.x < cursor.x) as usize;
                let g = gap_to_via(it, fixed_at);
                assert!(
                    g >= (CL + SNAP_MARGIN) as f64 - 2.0,
                    "k {k}: new via {g} from the locked via"
                );
            }
        }
    }
    assert!(limited >= 100, "too few limited vias: {limited}");
}
