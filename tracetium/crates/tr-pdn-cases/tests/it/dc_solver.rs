//! The DC solver of `tr-pdn` against every DC case: the expected values, the refused cases, and what the result says
//! about the rails.
//!
//! The expected values are closed forms checked by a second method (`tools/pdn_cases.py`). A deviation is a fault of
//! the solver or of the mesh, never a reason to change a value of a case.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use tr_pdn::{solve_dc, DcResult, MeshSettings, PdnError, ViolationKind};
use tr_pdn_cases::{all, compare_dc, compare_error, Case, DcModel, Model};

/// The tolerances of the cases hold for this mesh. `dc-via-through-cutout` is 1.0 % off with edges of 0.5 mm.
const MESH: MeshSettings = MeshSettings {
    max_edge_m: 2.5e-4,
    min_edge_m: 2e-5,
};

struct Solved {
    case: Case,
    model: DcModel,
    answer: Result<DcResult, PdnError>,
}

/// Every DC case with the answer of the solver, computed once for all tests of this file.
fn solved() -> &'static [Solved] {
    static SOLVED: OnceLock<Vec<Solved>> = OnceLock::new();
    SOLVED.get_or_init(|| {
        let cases: Vec<(Case, DcModel)> = all()
            .expect("every case file parses")
            .into_iter()
            .filter_map(|c| match c.model.clone() {
                Model::Dc(m) => Some((c, m)),
                Model::Ac(_) => None,
            })
            .collect();
        let next = AtomicUsize::new(0);
        let work = || {
            let mut done = Vec::new();
            while let Some((case, model)) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                let answer = solve_dc(&model.problem(MESH));
                let (case, model) = (case.clone(), model.clone());
                done.push(Solved {
                    case,
                    model,
                    answer,
                });
            }
            done
        };
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        std::thread::scope(|s| {
            let workers: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
            let done = workers.into_iter().map(|w| w.join().expect("no panic"));
            done.flatten().collect()
        })
    })
}

fn results() -> impl Iterator<Item = (&'static Solved, &'static DcResult)> {
    let ok = |s: &'static Solved| s.answer.as_ref().ok().map(|r| (s, r));
    solved().iter().filter_map(ok)
}

#[test]
fn the_solver_gives_the_expected_values_and_refuses_what_has_no_answer() {
    assert!(solved().len() >= 40, "{} DC cases", solved().len());
    let bad: Vec<String> = solved()
        .iter()
        .flat_map(|s| match &s.answer {
            Ok(result) => compare_dc(&s.case, result),
            Err(error) => compare_error(&s.case, error).into_iter().collect(),
        })
        .map(|d| d.to_string())
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A map or a report works out the drop of any place from the references of the rail. It has to come to the same worst
/// drop as the solver, and nowhere to a larger one.
#[test]
fn the_worst_drop_of_a_rail_follows_from_its_references_and_the_field() {
    let mut rails = 0;
    for (s, result) in results() {
        for rail in &result.rails {
            let what = format!("{} {}", s.case.id, rail.net.0);
            let nodes = result.fields.iter().filter(|f| f.net == rail.net);
            let drops: Option<Vec<f64>> = nodes
                .flat_map(|f| &f.voltage)
                .map(|u| rail.drop_at(*u))
                .collect();
            let drops = drops.unwrap_or_else(|| panic!("{what}: no reference"));
            let worst = drops.into_iter().fold(0.0, f64::max);
            let off = (worst - rail.worst_drop).abs();
            assert!(off <= 1e-9 * rail.limit_basis, "{what}: {worst} {rail:?}");
            rails += 1;
        }
    }
    assert!(rails >= 40, "{rails} rails");
}

#[test]
fn a_drop_is_reported_exactly_where_it_is_over_the_limit_of_its_rail() {
    let (mut over, mut met) = (0, 0);
    for (s, result) in results() {
        let limit = s.model.problem(MESH).limits.max_drop_fraction;
        for rail in &result.rails {
            let reported = result
                .violations
                .iter()
                .any(|v| v.kind == ViolationKind::VoltageDrop && v.at.net == rail.net);
            let too_much = limit.is_some_and(|f| rail.worst_drop > f * rail.limit_basis);
            assert_eq!(reported, too_much, "{} {rail:?}", s.case.id);
            if limit.is_some() {
                *(if too_much { &mut over } else { &mut met }) += 1;
            }
        }
    }
    assert!(over >= 5 && met >= 5, "{over} over the limit, {met} met");
}

/// (case, net, nominal voltage, voltage the limit is a share of), from the source voltages of the cases by the rules of
/// [`tr_pdn::RailResult`].
const RAILS: &[(&str, &str, f64, f64)] = &[
    ("dc-ideal-source", "P3V3", 3.3, 3.3),
    ("dc-ideal-source", "GND", 0.0, 3.3),
    // behind a diode of 0.3 V; the return keeps the voltage of the source
    ("dc-series-element", "P5V_F", 4.7, 4.7),
    ("dc-series-element", "GND", 0.0, 5.0),
    // the lowest supply of the three that return into the ground
    ("dc-limit-two-regulators", "P12V", 12.0, 12.0),
    ("dc-limit-two-regulators", "GND", 0.0, 1.0),
    ("dc-limit-negative-source", "VEE", -5.0, 5.0),
    ("dc-limit-negative-source", "GND", 0.0, 5.0),
    ("dc-isolated-regulator", "GND", 0.0, 12.0),
    ("dc-isolated-regulator", "GND_ISO", 0.0, 5.0),
    ("dc-limit-stacked-sources", "TOP", 3.3, 3.3),
];

#[test]
fn every_rail_names_the_voltage_its_limit_is_a_share_of() {
    for (case, net, nominal, basis) in RAILS {
        let (_, result) = results()
            .find(|(s, _)| s.case.id == *case)
            .unwrap_or_else(|| panic!("no result of {case}"));
        let rail = result.rails.iter().find(|r| r.net.0 == *net);
        let rail = rail.unwrap_or_else(|| panic!("{case}: no rail {net}"));
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(near(rail.nominal, *nominal), "{case} {rail:?}");
        assert!(near(rail.limit_basis, *basis), "{case} {rail:?}");
    }
}
