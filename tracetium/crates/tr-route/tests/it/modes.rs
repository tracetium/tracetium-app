//! The two router-only conflict modes (DESIGN.md §3.98): Stop At First Obstacle and
//! Hug-and-Push, on the dense synthetic board and on hand-built cases.

use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng, MM};
use tr_route::geom::{path_length, Pt};
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::line::CornerMode;
use tr_route::router::{Preview, RouteMode, RouteSettings, Router, ShoveFallback};
use tr_route::world::World;

const CL: i64 = MM / 8;

fn settings(mode: RouteMode, seed: u64) -> RouteSettings {
    let corners = [
        CornerMode::Mitred45 {
            diagonal_first: false,
        },
        CornerMode::Mitred45 {
            diagonal_first: true,
        },
        CornerMode::Ortho90 { x_first: true },
        CornerMode::AnyAngle,
    ];
    RouteSettings {
        mode,
        corner: corners[(seed % 4) as usize],
        arc_radius: if seed.is_multiple_of(3) { MM / 2 } else { 0 },
        shove_fallback: if seed.is_multiple_of(2) {
            ShoveFallback::Limit
        } else {
            ShoveFallback::Walkaround
        },
        width: MM / 5,
        via_layers: (0, 1),
        ..RouteSettings::default()
    }
}

fn settled(r: &mut Router, c: Pt) -> Preview {
    let mut pv = r.update(c).unwrap();
    let mut n = 0;
    while !r.is_settled() {
        n += 1;
        assert!(n < 2000, "no settle");
        pv = r.update(c).unwrap();
    }
    pv
}

fn head_points(pv: &Preview) -> Vec<Pt> {
    let mut out = Vec::new();
    for it in &pv.items {
        if let Shape::Track { a, b, .. } = it.shape {
            if out.is_empty() {
                out.push(a);
            }
            out.push(b);
        }
    }
    out
}

fn key(pv: &Preview) -> (Vec<String>, Vec<String>, Vec<u64>, bool) {
    let k = |it: &Item| format!("{:?}{:?}", it.net, it.shape);
    (
        pv.items.iter().map(k).collect(),
        pv.changed.iter().map(k).collect(),
        pv.removed.clone(),
        pv.reached,
    )
}

fn start_and_cursor(w: &World, cp: &ConstClearance, seed: u64) -> Option<(Pt, u8, NetId, Pt)> {
    let mut rng = Rng::new(seed);
    let p0 = Pt::new(rng.range(2 * MM, 38 * MM), rng.range(2 * MM, 38 * MM));
    let layer = (rng.next_u64() % 2) as u8;
    let net = NetId(10_000 + seed);
    // every other seed a short move (often free), else a long one (crosses copper)
    let reach = if seed.is_multiple_of(2) { 10 * MM } else { MM };
    let c = Pt::new(
        (p0.x + rng.range(-reach, reach)).clamp(MM, 39 * MM),
        (p0.y + rng.range(-reach, reach)).clamp(MM, 39 * MM),
    );
    let mut probe = Router::new(w, cp, settings(RouteMode::Walkaround, seed));
    probe.start(p0, layer, net).ok()?;
    Some((p0, layer, net, c))
}

/// Stop At First Obstacle: the head never collides, nothing is moved, the head is a prefix of
/// the head Ignore mode draws (the proposal), and `reached` tells whether it is all of it.
#[test]
fn stop_at_first_is_a_clean_prefix_of_the_proposal() {
    let w = dense_two_layer(&DenseBoardSpec {
        pads: 120,
        ..DenseBoardSpec::default()
    });
    let cp = ConstClearance(CL);
    let (mut runs, mut cut, mut whole) = (0, 0, 0);
    for seed in 0..200u64 {
        let Some((p0, layer, net, c)) = start_and_cursor(&w, &cp, seed) else {
            continue;
        };
        runs += 1;
        let mut stop = Router::new(&w, &cp, settings(RouteMode::StopAtFirst, seed));
        stop.start(p0, layer, net).unwrap();
        let pv = settled(&mut stop, c);
        assert!(
            pv.changed.is_empty() && pv.removed.is_empty(),
            "seed {seed}: moved copper"
        );
        for it in &pv.items {
            assert!(w.is_clear(it, &cp), "seed {seed}: head collides: {it:?}");
        }
        let mut ign = Router::new(&w, &cp, settings(RouteMode::HighlightCollisions, seed));
        ign.start(p0, layer, net).unwrap();
        let full = settled(&mut ign, c);
        let (hs, hf) = (head_points(&pv), head_points(&full));
        let (ls, lf) = (path_length(&hs), path_length(&hf));
        assert!(ls <= lf + 1.0, "seed {seed}: head longer than the proposal");
        if pv.reached {
            whole += 1;
            assert!(
                full.collisions.is_empty(),
                "seed {seed}: reached but the proposal collides"
            );
            assert_eq!(hs, hf, "seed {seed}: reached head != proposal");
        } else {
            cut += 1;
            assert!(
                !full.collisions.is_empty(),
                "seed {seed}: cut although the proposal is clean"
            );
            // every corner of the cut head but its end is a corner of the proposal
            for p in hs.iter().take(hs.len().saturating_sub(1)) {
                assert!(
                    hf.contains(p),
                    "seed {seed}: corner {p:?} is not on the proposal"
                );
            }
        }
        // same input, same head
        let mut again = Router::new(&w, &cp, settings(RouteMode::StopAtFirst, seed));
        again.start(p0, layer, net).unwrap();
        assert_eq!(
            key(&settled(&mut again, c)),
            key(&pv),
            "seed {seed}: not deterministic"
        );
        // a commit of the cut head is clean too
        if let Ok(tx) = stop.commit() {
            assert!(tx.removed.is_empty());
            for it in &tx.added {
                assert!(
                    w.is_clear(it, &cp),
                    "seed {seed}: committed copper collides"
                );
            }
        }
    }
    eprintln!("stop at first: {runs} runs, {cut} cut, {whole} whole");
    assert!(
        cut >= 40 && whole >= 10,
        "the board must exercise both cases"
    );
}

/// Hug-and-Push: equal to Walkaround whenever Walkaround reaches the cursor (nothing moved),
/// equal to Push otherwise.
#[test]
fn hug_and_push_is_walkaround_when_it_reaches_else_push() {
    let w = dense_two_layer(&DenseBoardSpec {
        pads: 120,
        ..DenseBoardSpec::default()
    });
    let cp = ConstClearance(CL);
    let (mut hugged, mut pushed, mut moved) = (0, 0, 0);
    for seed in 0..200u64 {
        let Some((p0, layer, net, c)) = start_and_cursor(&w, &cp, seed) else {
            continue;
        };
        let run = |mode| {
            let mut r = Router::new(&w, &cp, settings(mode, seed));
            r.start(p0, layer, net).unwrap();
            settled(&mut r, c)
        };
        let hug = run(RouteMode::HugAndPush);
        let walk = run(RouteMode::Walkaround);
        if walk.reached {
            hugged += 1;
            assert_eq!(key(&hug), key(&walk), "seed {seed}: hug != walkaround");
            assert!(hug.changed.is_empty() && hug.removed.is_empty());
        } else {
            pushed += 1;
            let push = run(RouteMode::Shove);
            assert_eq!(key(&hug), key(&push), "seed {seed}: hug != push");
            if !hug.removed.is_empty() {
                moved += 1;
            }
        }
    }
    eprintln!("hug and push: {hugged} hugged, {pushed} pushed ({moved} moved copper)");
    assert!(hugged >= 40, "the board must exercise hugging");
}

/// A track across a corridor closed by locked walls on both sides: walking around cannot
/// reach the other side, pushing can – Hug-and-Push pushes there and only there.
#[test]
fn hug_and_push_pushes_only_where_walking_cannot_reach() {
    let cp = ConstClearance(CL);
    let track = |a: Pt, b: Pt, net: u64, locked: bool| Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a,
            b,
            width: MM / 5,
            layer: 0,
        },
        locked,
    };
    let mut w = World::new(MM);
    // corridor walls (locked) x = 0 and x = 4 mm, y from -10 to 10 mm
    w.insert(track(Pt::new(0, -10 * MM), Pt::new(0, 10 * MM), 1, true));
    w.insert(track(
        Pt::new(4 * MM, -10 * MM),
        Pt::new(4 * MM, 10 * MM),
        2,
        true,
    ));
    // a free track across the corridor at y = 0, from wall to wall (ends 0.6 mm short)
    let across = w.insert(track(
        Pt::new(6 * MM / 10, 0),
        Pt::new(34 * MM / 10, 0),
        3,
        false,
    ));
    let s = RouteSettings {
        width: MM / 5,
        ..RouteSettings::default()
    };
    let run = |mode, cursor: Pt| {
        let mut r = Router::new(&w, &cp, RouteSettings { mode, ..s.clone() });
        r.start(Pt::new(2 * MM, -5 * MM), 0, NetId(9)).unwrap();
        settled(&mut r, cursor)
    };
    // below the crossing track: free way, nothing moves
    let free = run(RouteMode::HugAndPush, Pt::new(2 * MM, -2 * MM));
    assert!(free.reached && free.removed.is_empty() && free.changed.is_empty());
    // just past the crossing track: walking cannot get there (the gaps at the walls are too
    // narrow), the push moves the crossing track
    let cursor = Pt::new(2 * MM, MM / 10);
    let walk = run(RouteMode::Walkaround, cursor);
    assert!(
        !walk.reached,
        "the corridor must be closed for the walkaround"
    );
    let hug = run(RouteMode::HugAndPush, cursor);
    assert!(hug.reached, "hug-and-push reaches by pushing");
    assert_eq!(hug.removed, vec![across]);
    assert!(!hug.changed.is_empty());
    // and Stop At First Obstacle ends in front of it, moving nothing
    let stop = run(RouteMode::StopAtFirst, cursor);
    assert!(!stop.reached && stop.removed.is_empty() && stop.changed.is_empty());
    let end = *head_points(&stop).last().unwrap();
    let gap = (-end.y) as f64 - (MM / 5) as f64; // centre distance minus two half widths
    assert!(
        gap >= CL as f64 && gap <= (CL + MM / 100) as f64,
        "the head stops at the clearance: gap {gap}"
    );
    // a straight approach: the further the cursor, the longer the head, until it stops
    let mut last = 0.0;
    for k in 0..20 {
        let pv = run(
            RouteMode::StopAtFirst,
            Pt::new(2 * MM, -5 * MM + k * MM / 4),
        );
        let l = path_length(&head_points(&pv));
        assert!(l + 1.0 >= last, "head length must not shrink on approach");
        last = l;
    }
}
