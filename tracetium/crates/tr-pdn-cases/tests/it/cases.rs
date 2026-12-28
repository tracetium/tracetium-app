//! The case set is complete and sound, and the comparison accepts a right answer and refuses a wrong one.

use std::collections::BTreeSet;

use tr_pdn::{
    Assumption, BarrelResult, DcResult, DeviceId, LayerField, LayerIndex, Location, MeshSettings,
    NetKey, PdnError, PinRef, PinResult, Point, Poly, RailResult, Violation, ViolationKind,
};
use tr_pdn_cases::{
    all, compare_dc, compare_error, Case, DcModel, Expected, Model, Quantity, CASE_FILES,
};

const MESH: MeshSettings = MeshSettings {
    max_edge_m: 5e-4,
    min_edge_m: 2e-5,
};

fn cases() -> Vec<Case> {
    all().expect("every case file parses")
}

fn case(id: &str) -> Case {
    let found = cases().into_iter().find(|c| c.id == id);
    found.unwrap_or_else(|| panic!("no case {id}"))
}

fn dc(case: &Case) -> Option<&DcModel> {
    match &case.model {
        Model::Dc(m) => Some(m),
        Model::Ac(_) => None,
    }
}

fn expects_error(case: &Case) -> bool {
    case.expected
        .iter()
        .any(|e| matches!(e, Expected::Error(_)))
}

#[test]
fn every_case_file_is_listed_and_named_by_its_id() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("cases");
    let files: BTreeSet<String> = std::fs::read_dir(dir)
        .expect("cases/ is readable")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let listed: BTreeSet<String> = CASE_FILES
        .iter()
        .map(|(id, _)| format!("{id}.json"))
        .collect();
    assert_eq!(files, listed);
    for (c, (id, _)) in cases().iter().zip(CASE_FILES) {
        assert_eq!(&c.id, id);
        assert_eq!(c.schema, 1);
    }
}

#[test]
fn every_case_has_a_derivation_and_usable_tolerances() {
    let (mut dc_values, mut ac_values) = (0, 0);
    for c in cases() {
        assert!(!c.derivation.is_empty(), "{}", c.id);
        assert!(!c.expected.is_empty(), "{}", c.id);
        assert!(expects_error(&c) || !c.references.is_empty(), "{}", c.id);
        for e in &c.expected {
            let (size, tol) = match e {
                // a zero needs an absolute tolerance, or none when it is a yes / no answer
                Expected::Real(v) if v.value == 0.0 => {
                    let yes_no = matches!(
                        v.quantity,
                        Quantity::DropOverLimit { .. } | Quantity::AssumptionReported { .. }
                    );
                    assert!(yes_no || v.abs_tol > 0.0, "{}: {e:?}", c.id);
                    continue;
                }
                Expected::Real(v) => (v.value.abs(), v.rel_tol),
                Expected::Complex(v) => (v.re.hypot(v.im), v.rel_tol),
                Expected::Error(x) => {
                    assert!(!x.error.is_empty(), "{}", c.id);
                    continue;
                }
            };
            assert!(size.is_finite() && size > 0.0, "{}: {e:?}", c.id);
            assert!((0.0..=0.05).contains(&tol), "{}: {e:?}", c.id);
        }
        match (&c.model, expects_error(&c)) {
            (Model::Dc(_), false) => dc_values += 1,
            (Model::Ac(_), false) => ac_values += 1,
            _ => {}
        }
    }
    assert!(dc_values >= 8, "{dc_values} DC cases");
    assert!(ac_values >= 4, "{ac_values} AC cases");
}

/// Even-odd test of a point against all rings of a polygon.
fn inside(poly: &Poly, p: Point) -> bool {
    let rings = std::iter::once(&poly.outer).chain(&poly.holes);
    let mut hit = false;
    for ring in rings {
        for (k, a) in ring.iter().enumerate() {
            let b = ring[(k + 1) % ring.len()];
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                hit = !hit;
            }
        }
    }
    hit
}

/// (case, barrel, layer) where the barrel stands in an opening of the copper and touches none.
const IN_AN_OPENING: &[(&str, &str, u32)] = &[
    ("dc-barrel-not-joined", "V1", 0),
    ("dc-via-through-cutout", "V1", 0),
    ("err-barrel-in-loop", "V1", 0),
];

#[test]
fn contacts_lie_on_copper_and_vias_are_drilled_through_it() {
    for c in cases() {
        let Some(m) = dc(&c) else { continue };
        for net in &m.problem(MESH).nets {
            let on_copper = |layer: LayerIndex, p: Point| {
                net.areas
                    .iter()
                    .filter(|a| a.layer == layer)
                    .flat_map(|a| &a.polys)
                    .filter(|poly| inside(poly, p))
                    .count()
                    == 1
            };
            for t in &net.terminals {
                for k in &t.contacts {
                    let ring = &k.poly.outer;
                    assert!(k.poly.area_m2() > 0.0, "{} {:?}", c.id, t.pin);
                    // each corner moved a little into the contact
                    for (n, p) in ring.iter().enumerate() {
                        let a = ring[(n + ring.len() - 1) % ring.len()];
                        let b = ring[(n + 1) % ring.len()];
                        let (dx, dy) = (a.x + b.x - 2.0 * p.x, a.y + b.y - 2.0 * p.y);
                        let s = 1e-7 / dx.hypot(dy);
                        let q = Point::new(p.x + s * dx, p.y + s * dy);
                        assert!(on_copper(k.layer, q), "{} {:?} {q:?}", c.id, t.pin);
                    }
                }
            }
            for b in &net.barrels {
                // in y, where a slot along x is narrower than its equivalent circle
                let beside = Point::new(b.at.x, b.at.y + b.drill_m / 2.0 * 1.01);
                for layer in [b.from, b.to] {
                    let open = IN_AN_OPENING.contains(&(c.id.as_str(), b.id.as_str(), layer.0));
                    assert_eq!(on_copper(layer, beside), !open, "{} {}", c.id, b.id);
                    assert!(!on_copper(layer, b.at), "{}: {} is not drilled", c.id, b.id);
                }
            }
        }
    }
}

#[test]
fn polygons_of_round_shapes_have_the_area_of_the_shape() {
    use std::f64::consts::PI;
    let area = |id: &str| {
        let c = case(id);
        let m = dc(&c).expect("a DC case");
        m.nets[0].copper[0].shape.poly().area_m2()
    };
    let near = |a: f64, b: f64| assert!((a / b - 1.0).abs() < 1e-4, "{a} {b}");
    near(area("dc-barrel-coaxial"), PI * 5.1e-3 * 5.1e-3);
    near(
        area("dc-annulus"),
        PI * (12.05e-3_f64.powi(2) - 1.95e-3_f64.powi(2)),
    );
    near(area("err-barrel-in-loop"), 20e-3 * 20e-3 - 18e-3 * 18e-3);
    let ends = 2.0 * 1e-3 * 1e-4;
    near(area("dc-arc-90"), PI / 4.0 * (36e-6 - 25e-6) + ends);
}

#[test]
fn the_contract_accepts_the_solvable_cases_and_names_missing_data() {
    for c in cases() {
        let Some(m) = dc(&c) else { continue };
        match m.problem(MESH).validate() {
            // islands are found by the solver, not by the structural check
            Ok(()) => assert!(
                !["err-no-thickness", "err-pin-without-pad"].contains(&c.id.as_str()),
                "{} passed",
                c.id
            ),
            Err(e) => assert_eq!(compare_error(&c, &e), None),
        }
    }
}

/// The exact answer of `dc-strip`: a linear voltage and a uniform current density on a mesh of two triangles.
fn strip_answer(current: f64) -> DcResult {
    let (sigma, t, w) = (5.8e7, 35e-6, 2e-3);
    let j = current / (w * t);
    let v = |x: f64| 1.0 - j / sigma * x;
    let nodes: Vec<Point> = Poly::rect(Point::new(0.0, 0.0), Point::new(0.05, w)).outer;
    let pin = |component: &str, voltage, current| PinResult {
        pin: PinRef::new(component, "1"),
        net: NetKey("P".into()),
        voltage,
        current,
    };
    DcResult {
        fields: vec![LayerField {
            net: NetKey("P".into()),
            layer: LayerIndex(0),
            voltage: nodes.iter().map(|p| v(p.x)).collect(),
            nodes,
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            current_density: vec![[j, 0.0]; 2],
        }],
        pins: vec![pin("J1", v(0.0), -current), pin("U1", v(0.05), current)],
        barrels: Vec::new(),
        rails: Vec::new(),
        violations: Vec::new(),
        assumptions: Vec::new(),
        residual: 0.0,
    }
}

#[test]
fn the_comparison_accepts_the_exact_answer_and_refuses_one_two_percent_off() {
    let c = case("dc-strip");
    assert_eq!(compare_dc(&c, &strip_answer(1.0)), Vec::new());
    let off = compare_dc(&c, &strip_answer(1.02));
    assert_eq!(off.len(), 3, "voltage, density and power: {off:?}");
    assert_eq!(compare_dc(&c, &strip_answer(f64::NAN)).len(), 3);
}

#[test]
fn values_missing_in_the_result_are_deviations() {
    let mut empty = strip_answer(1.0);
    empty.fields.clear();
    empty.pins.clear();
    let c = case("dc-strip");
    assert_eq!(compare_dc(&c, &empty).len(), c.expected.len());
    // a mesh that refers to a node it does not have gives no value instead of a panic
    let mut broken = strip_answer(1.0);
    broken.fields[0].triangles[0] = [0, 1, 99];
    assert_eq!(compare_dc(&c, &broken).len(), 2);
}

#[test]
fn barrel_currents_and_regulator_inputs_are_read_from_the_result() {
    let mut r = strip_answer(1.0);
    r.barrels.push(BarrelResult {
        id: "V1".into(),
        net: NetKey("P".into()),
        current: 1.0,
        voltage_drop: 0.0,
    });
    let wrong = compare_dc(&case("dc-barrel-coaxial"), &r);
    assert!(wrong.iter().all(|d| !d.what.contains("BarrelCurrent")));
    // a barrel current is a size: the same value with a sign is wrong
    r.barrels[0].current = -1.0;
    let wrong = compare_dc(&case("dc-barrel-coaxial"), &r);
    assert!(wrong.iter().any(|d| d.what.contains("BarrelCurrent")));

    let c = case("dc-regulator-chain");
    let want = c.expected.iter().find_map(|e| match e {
        Expected::Real(v) if matches!(v.quantity, Quantity::DeviceInputCurrent { .. }) => {
            Some(v.value)
        }
        _ => None,
    });
    r.pins[1].current = want.expect("the case gives the input current");
    let wrong = compare_dc(&c, &r);
    assert!(wrong.iter().all(|d| !d.what.contains("DeviceInputCurrent")));
}

#[test]
fn polygon_holes_keep_the_drilled_area_and_have_corners_outside_the_drill() {
    let c = case("dc-barrel-polygon-hole");
    let m = dc(&c).expect("a DC case").problem(MESH);
    let (net, r) = (&m.nets[0], m.nets[0].barrels[0].drill_m / 2.0);
    for a in &net.areas {
        let hole = &a.polys[0].holes[0];
        assert_eq!(hole.len(), 32);
        let area = Poly::new(hole.clone()).area_m2();
        assert!((area / (std::f64::consts::PI * r * r) - 1.0).abs() < 1e-9);
        assert!(hole.iter().all(|p| p.x.hypot(p.y) > 1.003 * r));
    }
}

#[test]
fn a_reported_drop_is_judged_by_its_net_and_the_limit_reaches_the_problem() {
    let (over, met) = (
        case("dc-limit-behind-series"),
        case("dc-limit-behind-series-met"),
    );
    let limit = |c: &Case| dc(c).and_then(|m| m.problem(MESH).limits.max_drop_fraction);
    assert_eq!((limit(&over), limit(&met)), (Some(0.01), Some(0.03)));
    let verdict = |c: &Case, r: &DcResult| {
        let all = compare_dc(c, r);
        all.iter().any(|d| d.what.contains("DropOverLimit"))
    };
    let mut r = strip_answer(1.0);
    assert!(verdict(&over, &r), "a missing alarm is a deviation");
    assert!(!verdict(&met, &r));
    let at = |net: &str| Location {
        net: NetKey(net.into()),
        layer: LayerIndex(0),
        at: Point::new(0.0, 0.0),
    };
    r.violations.push(Violation {
        kind: ViolationKind::VoltageDrop,
        at: at("P5V"),
        value: 0.02,
        limit: 0.01,
    });
    assert!(verdict(&over, &r), "the alarm is on another net");
    r.violations[0].at = at("P5V_F");
    assert!(!verdict(&over, &r));
    assert!(verdict(&met, &r), "a false alarm is a deviation");
}

#[test]
fn a_barrel_in_an_opening_of_the_copper_drills_only_the_copper_it_meets() {
    let c = case("err-barrel-in-loop");
    let p = dc(&c).expect("a DC case").problem(MESH);
    let holes = |layer: u32| -> usize {
        let areas = p.nets[0].areas.iter();
        areas
            .filter(|a| a.layer == LayerIndex(layer))
            .flat_map(|a| &a.polys)
            .map(|poly| poly.holes.len())
            .sum()
    };
    assert_eq!((holes(0), holes(1)), (1, 1));
}

#[test]
fn a_missing_assumption_is_a_deviation() {
    let c = case("dc-barrel-not-joined");
    let missed = |r: &DcResult| {
        let all = compare_dc(&c, r);
        all.iter().any(|d| d.what.contains("AssumptionReported"))
    };
    let mut r = strip_answer(1.0);
    r.assumptions.clear();
    assert!(missed(&r));
    r.assumptions.push(Assumption {
        code: "another-code".into(),
        detail: String::new(),
    });
    assert!(missed(&r));
    r.assumptions[0].code = Assumption::BARREL_NOT_CONNECTED.into();
    assert!(!missed(&r));
}

#[test]
fn absolute_voltages_and_the_worst_drop_of_a_rail_are_judged() {
    let c = case("dc-ideal-source");
    let mut r = strip_answer(1.0);
    // the whole result shifted: the supply is zero and the ground at -3.3 V
    r.pins[0].pin = PinRef::new("J1", "1");
    r.pins[0].voltage = 0.0;
    r.pins[1].pin = PinRef::new("J1", "2");
    r.pins[1].voltage = -3.3;
    assert_eq!(compare_dc(&c, &r).len(), 4);
    r.pins[0].voltage = 3.3;
    r.pins[1].voltage = 0.0;
    assert_eq!(
        compare_dc(&c, &r).len(),
        2,
        "only the load pins are missing"
    );

    let c = case("dc-unconnected-pad");
    r.rails.push(RailResult {
        net: NetKey("P3V3".into()),
        nominal: 3.3,
        worst_drop: 3.3,
        worst_at: Location {
            net: NetKey("P3V3".into()),
            layer: LayerIndex(0),
            at: Point::new(1.5e-3, 6.5e-3),
        },
        copper_power: 0.0,
        limit_basis: 3.3,
        measured_from: Vec::new(),
    });
    let bad = compare_dc(&c, &r);
    assert!(bad.iter().any(|d| d.what.contains("RailWorstDrop")));
}

#[test]
fn only_the_named_reason_passes_an_error_case() {
    let c = case("err-split-copper");
    let right = PdnError::Disconnected {
        net: NetKey("P3V3".into()),
        pins: vec![PinRef::new("J1", "1"), PinRef::new("U1", "1")],
    };
    let wrong = PdnError::NotConverged {
        iterations: 1,
        residual: 1.0,
    };
    assert_eq!(compare_error(&c, &right), None);
    assert!(compare_error(&c, &wrong).is_some());
    assert_eq!(compare_dc(&c, &strip_answer(1.0)).len(), 1, "it must fail");
    // a solvable case may not be refused
    let refused = PdnError::NoReturnPath {
        device: DeviceId("I1".into()),
    };
    assert!(compare_error(&case("dc-strip"), &refused).is_some());
}

#[test]
fn complex_values_are_judged_by_magnitude_and_phase() {
    let c = case("ac-capacitor");
    let e = &c.expected[0];
    let Expected::Complex(v) = e else {
        panic!("an impedance is complex")
    };
    assert_eq!(e.deviation(v.re, v.im), None);
    assert!(e.deviation(v.re, -v.im).is_some());
    assert!(e.deviation(v.re, v.im * 1.02).is_some());
}
