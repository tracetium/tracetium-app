//! The bounded clearance distance (`dist::core_dist_below`, run 21) changes
//! no result: on random boards with pour fills (indexed areas) and arcs,
//! `check_board` and the connectivity's short pairs equal a brute-force
//! reference that evaluates the full `core_dist` for every candidate pair.

use tr_geom::board::GeomBoard;
use tr_geom::conn::Connectivity;
use tr_geom::dist::{core_dist, core_witness};
use tr_geom::drc::{check_board, check_board_par, ClearanceRule, Violation};
use tr_geom::index::{LayerId, ObjId};
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::shape::*;
use tr_geom::synth::{generate, with_arcs, GenSpec, Rng};
use tr_model::*;

/// `drc::check_pair` before run 21 (full distance, then the comparison).
fn reference_pair(
    g: &GeomBoard,
    l: LayerId,
    a: ObjId,
    b: ObjId,
    rule: &dyn ClearanceRule,
) -> Option<Violation> {
    let (oa, ob) = (g.get(a)?, g.get(b)?);
    let (pa, pb) = (oa.part_on(l)?, ob.part_on(l)?);
    let req = match rule.required(oa, ob, l) {
        Some(r) => r,
        None if pa.npth || pb.npth => {
            if pa.npth && pb.npth {
                return None;
            }
            let (h, c) = if pa.npth { (oa, ob) } else { (ob, oa) };
            rule.required(&h.rule_view_no_net(), c, l)?
        }
        None => return None,
    };
    if pa.npth && pb.npth {
        return None;
    }
    let (ca, cb) = (&pa.core, &pb.core);
    let raw = core_dist(ca, cb) - ca.r - cb.r;
    (raw < req as f64 - 1e-6).then(|| Violation {
        layer: l,
        a,
        b,
        actual: raw.max(0.0),
        required: req,
        at: core_witness(ca, cb),
    })
}

fn reference(g: &GeomBoard, rule: &dyn ClearanceRule) -> Vec<Violation> {
    let mut out = Vec::new();
    for l in 0..g.n_layers {
        let mut v = Vec::new();
        g.index.candidate_pairs(l, rule.max_rule(), |a, b| {
            v.extend(reference_pair(g, l, a, b, rule))
        });
        v.sort_by_key(|x| (x.a, x.b));
        out.extend(v);
    }
    out
}

/// Touching different-net pairs with the full distance (`conn::touch_on` before run 21).
fn reference_shorts(g: &GeomBoard) -> Vec<(LayerId, ObjId, ObjId)> {
    let mut out = Vec::new();
    for l in 0..g.n_layers {
        g.index.candidate_pairs(l, 0, |a, b| {
            let (oa, ob) = (g.get(a).unwrap(), g.get(b).unwrap());
            if oa.net.is_none() || ob.net.is_none() || oa.net == ob.net {
                return;
            }
            let (Some(pa), Some(pb)) = (oa.part_on(l), ob.part_on(l)) else {
                return;
            };
            if pa.npth || pb.npth {
                return;
            }
            if core_dist(&pa.core, &pb.core) <= pa.core.r + pb.core.r {
                out.push((l, a.min(b), a.max(b)));
            }
        });
    }
    out.sort_unstable_by_key(|p| (p.1, p.2, p.0));
    out
}

#[test]
fn bounded_distance_equals_the_full_distance_on_random_boards_with_pours() {
    let mut r = Rng::new(2121);
    let (mut pour_pairs, mut viol, mut shorts) = (0usize, 0usize, 0usize);
    for seed in 0..8u64 {
        let spec = GenSpec {
            n_layers: 2,
            size: 25 * MM,
            pads: 150,
            tracks: 500,
            vias: 40,
            nets: 30,
            seed: 100 + seed,
        };
        let s = with_arcs(generate(&spec), 60, seed);
        let gnd = s.gnd;
        let mut b = BoardBuilder::from_board(s.board);
        b.add_rule(
            "all",
            3,
            Scope::All,
            Scope::All,
            RuleKind::Clearance {
                gap: r.range(100, 250) * UM,
            },
        );
        b.add_rule(
            "gnd",
            2,
            Scope::Net("GND".into()),
            Scope::All,
            RuleKind::Clearance {
                gap: r.range(150, 300) * UM,
            },
        );
        let zone = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(24 * MM, 24 * MM)));
        for l in 0..2u8 {
            // a GND pour, and on odd seeds a second-net pour overlapping it (polygon vs polygon pairs)
            b.add_polygon(
                "GND",
                Layer::Copper(l),
                zone.clone(),
                Some(gnd),
                PourSettings::default(),
            );
            if seed % 2 == 1 {
                let n = b.board().net_by_name("N3").unwrap().id;
                let z = Contour::rect(Rect::new(
                    Point::new(5 * MM, 5 * MM),
                    Point::new(12 * MM, 11 * MM),
                ));
                b.add_polygon(
                    "N3",
                    Layer::Copper(l),
                    z,
                    Some(n),
                    PourSettings {
                        priority: 1,
                        ..PourSettings::default()
                    },
                );
            }
        }
        let _ = b.take_changes();
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let mut cache = PourCache::new(5 * MM);
        cache.pour_all(&mut g, &mut b, &rule);
        // squeeze the rule so that pours violate too (pour fills are cut by the old rule)
        let tight = Tighter(&rule);
        for rl in [&rule as &(dyn ClearanceRule + Sync), &tight] {
            let want = reference(&g, rl);
            assert_eq!(check_board(&g, rl), want, "seed {seed}");
            assert_eq!(check_board_par(&g, rl), want, "seed {seed} (parallel)");
            viol += want.len();
            pour_pairs += want
                .iter()
                .filter(|v| {
                    [v.a, v.b]
                        .iter()
                        .any(|id| g.get(*id).unwrap().parts[0].core.edges.is_some())
                })
                .count();
        }
        let (_, got) = Connectivity::build_with_shorts(&g);
        let want = reference_shorts(&g);
        assert_eq!(got, want, "seed {seed}: shorts");
        shorts += want.len();
    }
    assert!(
        pour_pairs > 50 && viol > 500 && shorts > 10,
        "{pour_pairs} pour violations, {viol} violations, {shorts} shorts"
    );
}

/// The model rule plus 60 µm (so fills poured with the model rule violate).
struct Tighter<'a>(&'a ModelClearance);
impl ClearanceRule for Tighter<'_> {
    fn required(
        &self,
        a: &tr_geom::board::Obj,
        b: &tr_geom::board::Obj,
        l: LayerId,
    ) -> Option<Coord> {
        self.0.required(a, b, l).map(|v| v + 60 * UM)
    }
    fn max_rule(&self) -> Coord {
        self.0.max_rule() + 60 * UM
    }
}
