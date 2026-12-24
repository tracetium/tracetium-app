//! The sample board against the case that describes the same copper by hand.

use std::collections::BTreeMap;

use tr_model::{Board, NetId};
use tr_pdn::{DcProblem, MeshSettings, NetCopper, Point, Poly};
use tr_pdn_cases::{all, sample_board, Case, DcModel, Expected, Model, Quantity, SAMPLE_CASE};
use tr_pdn_extract::{ExtractOptions, Extraction, Extractor, Plating};

const MESH: MeshSettings = MeshSettings {
    max_edge_m: 1e-3,
    min_edge_m: 1e-4,
};

fn case(id: &str) -> Case {
    let cases = all().expect("every case file parses");
    cases.into_iter().find(|c| c.id == id).expect("a known id")
}

fn model(c: &Case) -> &DcModel {
    match &c.model {
        Model::Dc(m) => m,
        _ => panic!("{} is no DC case", c.id),
    }
}

fn by_hand() -> DcProblem {
    model(&case(SAMPLE_CASE)).problem(MESH)
}

fn extract(b: &Board, net: &str) -> Extraction {
    let id: NetId = b.nets().iter().find(|n| n.name == net).expect("a net").id;
    let x = Extractor::new(b).expect("a complete board");
    let given = ExtractOptions {
        plating: Plating::Given(25e-6),
    };
    x.extract(id, &given).expect("copper of the net")
}

/// (name of the net, copper by hand, extracted copper)
fn both() -> Vec<(String, NetCopper, NetCopper)> {
    let b = sample_board();
    let nets = by_hand().nets.into_iter();
    nets.map(|n| {
        let e = extract(&b, &n.net.0);
        assert!(e.findings.is_empty(), "{:?}", e.findings);
        (n.net.0.clone(), n, e.copper)
    })
    .collect()
}

/// Area, first moments and bounding box: equal for equal copper, whatever the order of its corners.
fn measures(polys: &[&Poly]) -> [f64; 7] {
    let mut m = [0.0, 0.0, 0.0, f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let mut ring = |r: &[Point], sign: f64| {
        let next = r.iter().cycle().skip(1);
        let twice: f64 = r.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum();
        let turn = sign * twice.signum();
        for (a, b) in r.iter().zip(r.iter().cycle().skip(1)) {
            let c = turn * (a.x * b.y - b.x * a.y);
            m[0] += c / 2.0;
            m[1] += c * (a.x + b.x) / 6.0;
            m[2] += c * (a.y + b.y) / 6.0;
            m[3] = m[3].min(a.x);
            m[4] = m[4].min(a.y);
            m[5] = m[5].max(a.x);
            m[6] = m[6].max(a.y);
        }
    };
    for p in polys {
        ring(&p.outer, 1.0);
        for h in &p.holes {
            ring(h, -1.0);
        }
    }
    m
}

fn assert_same_copper(what: &str, by_hand: &[&Poly], extracted: &[&Poly]) {
    let (a, b) = (measures(by_hand), measures(extracted));
    for k in 0..3 {
        assert!((b[k] / a[k] - 1.0).abs() < 1e-3, "{what}: {a:?} {b:?}");
    }
    for k in 3..7 {
        assert!((b[k] - a[k]).abs() < 1e-7, "{what}: {a:?} {b:?}");
    }
}

#[test]
fn the_board_has_the_copper_of_the_case_on_every_layer() {
    for (net, hand, extracted) in both() {
        let layers = |n: &NetCopper| n.areas.iter().map(|a| a.layer).collect::<Vec<_>>();
        assert_eq!(layers(&hand), layers(&extracted), "{net}");
        for (a, b) in hand.areas.iter().zip(&extracted.areas) {
            let what = format!("{net} layer {}", a.layer.0);
            assert_eq!(a.polys.len(), b.polys.len(), "{what}");
            let holes = |p: &[Poly]| p.iter().map(|q| q.holes.len()).sum::<usize>();
            assert_eq!(holes(&a.polys), holes(&b.polys), "{what}");
            let (a, b): (Vec<_>, Vec<_>) = (a.polys.iter().collect(), b.polys.iter().collect());
            assert_same_copper(&what, &a, &b);
        }
    }
}

#[test]
fn the_board_has_the_vias_and_plated_holes_of_the_case() {
    for (net, hand, extracted) in both() {
        assert_eq!(hand.barrels.len(), extracted.barrels.len(), "{net}");
        for a in &hand.barrels {
            let near = |q: &Point| (q.x - a.at.x).hypot(q.y - a.at.y) < 1e-9;
            let b = extracted.barrels.iter().find(|b| near(&b.at));
            let b = b.unwrap_or_else(|| panic!("{net}: nothing at {}", a.id));
            assert!((a.drill_m - b.drill_m).abs() < 1e-9, "{net} {}", a.id);
            assert_eq!((a.plating_m, a.from, a.to), (b.plating_m, b.from, b.to));
        }
    }
}

#[test]
fn the_board_has_the_pins_of_the_case_with_the_same_contacts() {
    for (net, hand, extracted) in both() {
        let contacts = |n: &NetCopper| {
            let mut m: BTreeMap<_, Vec<Poly>> = BTreeMap::new();
            for t in &n.terminals {
                for c in &t.contacts {
                    let at = m.entry((t.pin.clone(), c.layer)).or_default();
                    at.push(c.poly.clone());
                }
            }
            m
        };
        let (a, b) = (contacts(&hand), contacts(&extracted));
        assert!(
            a.keys().eq(b.keys()),
            "{net}: {:?} {:?}",
            a.keys(),
            b.keys()
        );
        for (pin, polys) in &a {
            let (x, y): (Vec<_>, Vec<_>) = (polys.iter().collect(), b[pin].iter().collect());
            let what = format!("{net} {pin:?}");
            assert_same_copper(&what, &x, &y);
        }
    }
}

#[test]
fn the_board_has_the_layers_of_the_case_and_makes_a_valid_problem() {
    let b = sample_board();
    let x = Extractor::new(&b).expect("a complete board");
    let mut problem = by_hand();
    let (hand, layers) = (problem.layers.clone(), x.layers().to_vec());
    let rise = |l: &[tr_pdn::CopperLayer]| l[0].z_m - l[1].z_m;
    assert_eq!((hand.len(), layers.len()), (2, 2));
    assert!((rise(&hand) - rise(&layers)).abs() < 1e-12);
    for (a, b) in hand.iter().zip(&layers) {
        assert!((a.thickness_m - b.thickness_m).abs() < 1e-12);
    }
    problem.layers = layers;
    // the devices name the nets of the case
    problem.nets = both()
        .into_iter()
        .map(|(_, hand, extracted)| NetCopper {
            net: hand.net,
            ..extracted
        })
        .collect();
    assert_eq!(problem.validate(), Ok(()));
}

/// Resistance from pin J1.1 to pin U1.1 stored in a case with the given load current.
fn stored_r(id: &str, amperes: f64) -> f64 {
    stored(id, "J1.1", "U1.1") / amperes
}

fn stored(id: &str, from: &str, to: &str) -> f64 {
    let c = case(id);
    let found = c.expected.iter().find_map(|e| match e {
        Expected::Real(v) => match &v.quantity {
            Quantity::VoltageBetween { plus, minus } if plus == from && minus == to => {
                Some(v.value)
            }
            _ => None,
        },
        _ => None,
    });
    found.expect("a stored voltage")
}

#[test]
fn the_drop_of_the_board_follows_from_the_two_cases_it_is_made_of() {
    let track = stored_r("dc-supply-loop", 2.0);
    let vias = stored_r("dc-via-row", 8.0);
    let drop = 2.0 * track * vias / (track + vias);
    let on_board = stored(SAMPLE_CASE, "J1.1", "U1.1");
    assert!((on_board / drop - 1.0).abs() < 1e-9, "{on_board} {drop}");
    let ground = stored("dc-supply-loop", "U1.2", "J1.2");
    let on_board = stored(SAMPLE_CASE, "U1.3", "J1.2");
    assert!((on_board / ground - 1.0).abs() < 1e-9);
}
