//! Run 33: the incremental hole checks (`check_hole_to_hole_of`,
//! `check_annular_ring_of`) equal the full checks restricted to findings that
//! involve one of the given drills, on random dense via / pad boards.

use tr_geom::holes::*;
use tr_geom::shape::*;
use tr_geom::synth::Rng;
use tr_model::*;

#[test]
fn hole_checks_of_ids_equal_filtered_full_checks() {
    let mut r = Rng::new(33);
    for _ in 0..20 {
        let mut b = Board::builder(4, MM * 16 / 10);
        b.outline_rect(Rect::new(Point::new(0, 0), Point::new(10 * MM, 10 * MM)));
        let nets: Vec<NetId> = (0..3).map(|k| b.net(&format!("N{k}"))).collect();
        b.add_rule(
            "h2h",
            2,
            Scope::All,
            Scope::All,
            RuleKind::HoleToHoleClearance {
                gap: r.range(100, 400) * UM,
            },
        );
        b.add_rule(
            "h2h-n0",
            1,
            Scope::Net("N0".into()),
            Scope::All,
            RuleKind::HoleToHoleClearance { gap: 500 * UM },
        );
        b.add_rule(
            "ring",
            1,
            Scope::All,
            Scope::All,
            RuleKind::MinAnnularRing {
                ring: r.range(50, 150) * UM,
            },
        );
        let mut ids = Vec::new();
        for _ in 0..r.range(5, 40) {
            let p = Point::new(r.range(1_000, 9_000) * UM, r.range(1_000, 9_000) * UM);
            let net = (r.range(0, 3) < 3).then(|| nets[r.range(0, 2) as usize]);
            let hole = r.range(150, 400) * UM;
            let dia = hole + r.range(0, 400) * UM;
            let id: ObjectId = if r.range(0, 3) == 0 {
                let from = r.range(0, 2) as u8;
                b.add_via_span(p, dia, hole, from, from + 1, net).into()
            } else if r.range(0, 3) == 0 {
                b.add_th_pad(
                    None,
                    "1",
                    p,
                    PadShape::round(dia),
                    Hole::round(hole, r.range(0, 4) > 0),
                    net,
                )
                .into()
            } else {
                b.add_via(p, dia, hole, net).into()
            };
            ids.push(id.0);
        }
        let board = b.build();
        let drills = drills_of(&board);
        let h2h = check_hole_to_hole(&board);
        let ring = check_annular_ring(&board);
        for _ in 0..5 {
            let mut sel: Vec<u64> = ids.iter().copied().filter(|_| r.range(0, 3) == 0).collect();
            sel.push(999_999); // an id that is no drill (a removed object)
            sel.sort_unstable();
            let want: Vec<_> = h2h
                .iter()
                .filter(|v| sel.binary_search(&v.a).is_ok() || sel.binary_search(&v.b).is_ok())
                .cloned()
                .collect();
            let got = check_hole_to_hole_of(&board, &drills, &sel);
            assert_eq!(format!("{got:?}"), format!("{want:?}"));
            let want: Vec<_> = ring
                .iter()
                .filter(|v| sel.binary_search(&v.a).is_ok())
                .cloned()
                .collect();
            let got = check_annular_ring_of(&board, &drills, &sel);
            assert_eq!(format!("{got:?}"), format!("{want:?}"));
        }
    }
}
