//! HugNPush while sliding (DESIGN.md §3.104, Q-102): the dragged copper hugs an obstacle while the cursor is at most
//! one hug zone (the track width) past the first contact, and pushes it beyond that.

use tr_route::drag::{drag_segment, DragSettings};
use tr_route::gen::MM;
use tr_route::geom::Pt;
use tr_route::item::{ConstClearance, Item, ItemId, NetId, Shape};
use tr_route::router::RouteMode;
use tr_route::world::World;

const W: i64 = MM / 5;
const CL: i64 = MM / 8;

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

fn board() -> (World, Vec<ItemId>, ItemId) {
    let mut w = World::new(MM);
    let p = [
        Pt::new(0, 0),
        Pt::new(0, 2 * MM),
        Pt::new(10 * MM, 2 * MM),
        Pt::new(10 * MM, 0),
    ];
    let ids: Vec<ItemId> = p
        .windows(2)
        .map(|s| w.insert(track(s[0], s[1], 1)))
        .collect();
    // a route of another net above the middle segment, between two locked vias
    let q = [
        Pt::new(MM, 6 * MM),
        Pt::new(3 * MM, 4 * MM),
        Pt::new(7 * MM, 4 * MM),
        Pt::new(9 * MM, 6 * MM),
    ];
    let o: Vec<ItemId> = q
        .windows(2)
        .map(|s| w.insert(track(s[0], s[1], 2)))
        .collect();
    for p in [q[0], q[3]] {
        w.insert(Item {
            id: 0,
            net: NetId(2),
            shape: Shape::Via {
                p,
                diameter: MM / 2,
                layers: (0, 1),
            },
            locked: true,
        });
    }
    (w, ids, o[1])
}

fn settings(mode: RouteMode) -> DragSettings {
    DragSettings {
        mode,
        ..DragSettings::default()
    }
}

#[test]
fn hug_n_push_hugs_first_and_pushes_beyond_the_hug_zone() {
    let (w, ids, other) = board();
    let cp = ConstClearance(CL);
    // first contact of the middle segment: y = 4 mm − width − clearance
    let contact = 4 * MM - W - CL;
    // a little past the contact (half a width): the copper hugs the obstacle, which stays
    let near = Pt::new(5 * MM, contact + W / 2);
    let hug = drag_segment(&w, &cp, ids[1], near, &settings(RouteMode::HugAndPush)).unwrap();
    let stop = drag_segment(&w, &cp, ids[1], near, &settings(RouteMode::Walkaround)).unwrap();
    assert!(hug.applied < 1.0);
    assert!(!hug.removed.contains(&other), "the obstacle is not pushed");
    assert_eq!(hug.added, stop.added);
    // past the hug zone (two widths): exactly the Push result
    let far = Pt::new(5 * MM, contact + 2 * W);
    let hug = drag_segment(&w, &cp, ids[1], far, &settings(RouteMode::HugAndPush)).unwrap();
    let push = drag_segment(&w, &cp, ids[1], far, &settings(RouteMode::Shove)).unwrap();
    assert!(
        hug.removed.contains(&other),
        "{:?} {}",
        push.removed,
        push.applied
    );
    assert_eq!(hug.added, push.added);
    assert_eq!(hug.removed, push.removed);
    // nothing in the way: the full motion, like every mode
    let free = Pt::new(5 * MM, MM);
    let hug = drag_segment(&w, &cp, ids[1], free, &settings(RouteMode::HugAndPush)).unwrap();
    assert_eq!(hug.applied, 1.0);
}
