//! Cases from the review of the DC solver: barrels in polygonised holes (real extractor output), the zero of an ideal
//! source, pads on dead copper, small loads, regulator convergence and the rails that must be checked.

use tr_pdn::*;

const MM: f64 = 1e-3;

fn p(x: f64, y: f64) -> Point {
    Point::new(x * MM, y * MM)
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Poly {
    Poly::rect(p(x0, y0), p(x1, y1))
}

fn key(s: &str) -> NetKey {
    NetKey(s.into())
}

fn pad(c: &str, pin: &str, layer: u32, poly: Poly) -> Terminal {
    Terminal {
        soldered: None,
        pad_id: format!("pad:{c}.{pin}"),
        pin: PinRef::new(c, pin),
        contacts: vec![LayerContact {
            layer: LayerIndex(layer),
            poly,
        }],
    }
}

fn dt(net: &str, c: &str, pin: &str) -> DeviceTerminal {
    DeviceTerminal {
        net: key(net),
        pins: vec![PinRef::new(c, pin)],
    }
}

fn net(name: &str, layer: u32, polys: Vec<Poly>, terminals: Vec<Terminal>) -> NetCopper {
    NetCopper {
        net: key(name),
        areas: vec![LayerCopper {
            layer: LayerIndex(layer),
            polys,
        }],
        barrels: vec![],
        terminals,
    }
}

fn problem(layers: Vec<CopperLayer>, nets: Vec<NetCopper>, devices: Vec<Device>) -> DcProblem {
    DcProblem {
        layers,
        nets,
        devices,
        material: Material::annealed_copper(20.0),
        mesh: MeshSettings {
            max_edge_m: 0.5 * MM,
            min_edge_m: 0.01 * MM,
        },
        limits: Limits::default(),
    }
}

fn two_layers() -> Vec<CopperLayer> {
    vec![
        CopperLayer {
            index: LayerIndex(0),
            thickness_m: 35e-6,
            z_m: 1.6 * MM,
        },
        CopperLayer {
            index: LayerIndex(1),
            thickness_m: 35e-6,
            z_m: 0.0,
        },
    ]
}

fn source(v: f64, r_out: f64, pos: DeviceTerminal, neg: DeviceTerminal) -> Device {
    Device {
        id: DeviceId("src".into()),
        kind: DeviceKind::VoltageSource { v, r_out, pos, neg },
    }
}

fn sink(i: f64, pos: DeviceTerminal, neg: DeviceTerminal) -> Device {
    Device {
        id: DeviceId("load".into()),
        kind: DeviceKind::CurrentSink { i, pos, neg },
    }
}

fn pin<'a>(r: &'a DcResult, c: &str, p: &str) -> &'a PinResult {
    r.pins
        .iter()
        .find(|x| x.pin == PinRef::new(c, p))
        .unwrap_or_else(|| panic!("pin {c}.{p} in result"))
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

fn drops<'a>(r: &'a DcResult, net: &str) -> Vec<&'a Violation> {
    r.violations
        .iter()
        .filter(|v| v.kind == ViolationKind::VoltageDrop && v.at.net == key(net))
        .collect()
}

/// Supply strip on top (`hi`, `w` mm wide) and return strip below (`lo`, `w_lo` mm wide), 20 mm long; source pads at
/// the left end (J1), load pads at the right end (U1).
fn rail(v: f64, i: f64, w: f64, w_lo: f64) -> DcProblem {
    let hi = net(
        "hi",
        0,
        vec![rect(0.0, 0.0, 20.0, w)],
        vec![
            pad("J1", "1", 0, rect(0.0, 0.0, 1.0, w)),
            pad("U1", "1", 0, rect(19.0, 0.0, 20.0, w)),
        ],
    );
    let lo = net(
        "lo",
        1,
        vec![rect(0.0, 0.0, 20.0, w_lo)],
        vec![
            pad("J1", "2", 1, rect(0.0, 0.0, 1.0, w_lo)),
            pad("U1", "2", 1, rect(19.0, 0.0, 20.0, w_lo)),
        ],
    );
    problem(
        two_layers(),
        vec![hi, lo],
        vec![
            source(v, 0.0, dt("hi", "J1", "1"), dt("lo", "J1", "2")),
            sink(i, dt("hi", "U1", "1"), dt("lo", "U1", "2")),
        ],
    )
}

/// Layers and nets written by the board extraction (`tr-pdn-extract`, #87) for a 40 × 20 mm board: VDD from pad
/// U1.1 (top) over a 0.5 mm track to vias (drill 0.3 mm, land 0.6 mm) and on the bottom to pad U2.1; GND as a 1 mm
/// track on top between U1.2 and U2.2. The drilled holes are 32-gon polygons whose corners lie 0.3 % outside
/// drill/2 (equal area).
fn extracted(json: &str) -> DcProblem {
    let (layers, nets): (Vec<CopperLayer>, Vec<NetCopper>) =
        serde_json::from_str(json).expect("fixture parses");
    let (vdd, gnd) = (nets[0].net.0.clone(), nets[1].net.0.clone());
    problem(
        layers,
        nets,
        vec![
            source(1.0, 0.0, dt(&vdd, "U1", "1"), dt(&gnd, "U1", "2")),
            sink(1.0, dt(&vdd, "U2", "1"), dt(&gnd, "U2", "2")),
        ],
    )
}

#[test]
fn a_via_from_the_board_extraction_conducts() {
    let pr = extracted(include_str!("fixtures/one_via.json"));
    let r = solve_dc(&pr).expect("the via joins the two layers");
    assert_eq!(r.barrels.len(), 1);
    assert!(rel(r.barrels[0].current, 1.0) < 1e-6, "{:?}", r.barrels);
    // current flows from the top layer down to U2 on the bottom: upper end minus lower end is positive
    assert!(r.barrels[0].voltage_drop > 0.0, "{:?}", r.barrels);
    assert!(rel(pin(&r, "U2", "1").current, 1.0) < 1e-6);
    assert!(r
        .assumptions
        .iter()
        .all(|a| a.code != Assumption::BARREL_NOT_CONNECTED));
}

#[test]
fn parallel_vias_from_the_board_extraction_share_the_current() {
    // the two vias lie mirror-symmetric to the straight path, so each carries half
    let r = solve_dc(&extracted(include_str!("fixtures/two_vias.json"))).expect("solves");
    assert_eq!(r.barrels.len(), 2);
    for b in &r.barrels {
        assert!(rel(b.current, 0.5) < 1e-3, "{:?}", r.barrels);
    }
}

#[test]
fn a_barrel_that_reaches_copper_on_one_layer_only_is_reported() {
    let mut pr = extracted(include_str!("fixtures/one_via.json"));
    // a second via through the GND track, which exists on the top layer only
    pr.nets[1].barrels.push(Barrel {
        id: "via:extra".into(),
        at: p(20.0, 4.0),
        drill_m: 0.3 * MM,
        plating_m: 25e-6,
        from: LayerIndex(0),
        to: LayerIndex(1),
    });
    let r = solve_dc(&pr).expect("solves");
    let a = r
        .assumptions
        .iter()
        .find(|a| a.code == Assumption::BARREL_NOT_CONNECTED)
        .expect("the dangling barrel is reported");
    assert!(a.detail.contains("via:extra"), "{}", a.detail);
}

#[test]
fn the_return_pin_of_an_ideal_source_is_zero_volts() {
    let r = solve_dc(&rail(5.0, 1.0, 2.0, 2.0)).expect("solves");
    assert!(pin(&r, "J1", "2").voltage.abs() < 1e-12, "{:?}", r.pins);
    assert!((pin(&r, "J1", "1").voltage - 5.0).abs() < 1e-9);
    assert!(pin(&r, "U1", "1").voltage < 5.0);
    assert!(pin(&r, "U1", "2").voltage > 0.0);
}

#[test]
fn a_pad_on_copper_without_a_device_has_no_voltage_and_no_violation() {
    let mut pr = rail(5.0, 1.0, 2.0, 2.0);
    pr.nets[0].areas[0].polys.push(rect(30.0, 0.0, 32.0, 2.0));
    pr.nets[0]
        .terminals
        .push(pad("TP1", "1", 0, rect(30.5, 0.5, 31.5, 1.5)));
    pr.limits.max_drop_fraction = Some(0.05);
    let r = solve_dc(&pr).expect("solves");
    assert!(r.pins.iter().all(|x| x.pin.component != "TP1"));
    assert!(r.violations.is_empty(), "{:?}", r.violations);
    let hi = r.rails.iter().find(|x| x.net == key("hi")).expect("rail");
    assert!(hi.worst_drop < 0.01, "{}", hi.worst_drop);
    assert!(r
        .assumptions
        .iter()
        .any(|a| a.code == Assumption::ISLAND_WITHOUT_TERMINAL && a.detail.contains("TP1")));
}

#[test]
fn small_loads_keep_their_accuracy_against_an_ideal_48_v_source() {
    let drop_per_amp = |i: f64| {
        // wide copper: many rows carry the σt·V terms of the ideal source
        let mut pr = rail(48.0, i, 20.0, 20.0);
        pr.mesh.max_edge_m = 0.25 * MM;
        pr.mesh.min_edge_m = 0.005 * MM;
        let r = solve_dc(&pr).expect("solves");
        assert!(
            rel(-pin(&r, "J1", "1").current, i) < 1e-6,
            "source current at {i} A"
        );
        (pin(&r, "J1", "1").voltage - pin(&r, "U1", "1").voltage) / i
    };
    let reference = drop_per_amp(1.0);
    for i in [1e-3, 1e-4, 1e-5] {
        let got = drop_per_amp(i);
        assert!(rel(got, reference) < 1e-6, "{got} vs {reference} at {i} A");
    }
}

/// 48 V ideal source → regulator (ideal output, η = 0.9) → 3.3 V load of `i` amperes.
fn chain(i: f64) -> DcProblem {
    let v48 = net(
        "48v",
        0,
        vec![rect(0.0, 0.0, 20.0, 2.0)],
        vec![
            pad("J1", "1", 0, rect(0.0, 0.0, 1.0, 2.0)),
            pad("U2", "1", 0, rect(19.0, 0.0, 20.0, 2.0)),
        ],
    );
    let v33 = net(
        "3v3",
        0,
        vec![rect(0.0, 5.0, 20.0, 7.0)],
        vec![
            pad("U2", "3", 0, rect(19.0, 5.0, 20.0, 7.0)),
            pad("U1", "1", 0, rect(0.0, 5.0, 1.0, 7.0)),
        ],
    );
    let gnd = net(
        "gnd",
        1,
        vec![rect(0.0, 0.0, 20.0, 7.0)],
        vec![
            pad("J1", "2", 1, rect(0.0, 0.0, 1.0, 2.0)),
            pad("U2", "2", 1, rect(19.0, 0.0, 20.0, 2.0)),
            pad("U2", "4", 1, rect(19.0, 5.0, 20.0, 7.0)),
            pad("U1", "2", 1, rect(0.0, 5.0, 1.0, 7.0)),
        ],
    );
    problem(
        two_layers(),
        vec![v48, v33, gnd],
        vec![
            source(48.0, 0.0, dt("48v", "J1", "1"), dt("gnd", "J1", "2")),
            Device {
                id: DeviceId("reg".into()),
                kind: DeviceKind::Regulator {
                    v_out: 3.3,
                    r_out: 0.0,
                    input: RegulatorInput::Efficiency(0.9),
                    in_pos: dt("48v", "U2", "1"),
                    in_neg: dt("gnd", "U2", "2"),
                    out_pos: dt("3v3", "U2", "3"),
                    out_neg: dt("gnd", "U2", "4"),
                },
            },
            sink(i, dt("3v3", "U1", "1"), dt("gnd", "U1", "2")),
        ],
    )
}

#[test]
fn a_48_to_3v3_regulator_converges_at_any_load() {
    for i in [1.0, 1e-2, 1e-4] {
        let r = solve_dc(&chain(i)).unwrap_or_else(|e| panic!("{i} A: {e}"));
        let v_in = pin(&r, "U2", "1").voltage - pin(&r, "U2", "2").voltage;
        let v_out = pin(&r, "U2", "3").voltage - pin(&r, "U2", "4").voltage;
        let p_in = v_in * pin(&r, "U2", "1").current;
        let p_out = v_out * -pin(&r, "U2", "3").current;
        assert!(
            rel(0.9 * p_in, p_out) < 1e-6,
            "{i} A: {p_in} W in, {p_out} W out"
        );
    }
}

#[test]
fn a_regulator_without_input_voltage_is_an_input_error() {
    let mut pr = chain(1.0);
    if let DeviceKind::Regulator { in_pos, in_neg, .. } = &mut pr.devices[1].kind {
        std::mem::swap(in_pos, in_neg);
    }
    match solve_dc(&pr) {
        Err(PdnError::InvalidInput { field, reason }) => {
            assert_eq!(field, "devices[1]");
            assert!(reason.contains("input"), "{reason}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_net_behind_a_ferrite_is_checked_against_the_limit() {
    // 1 V → net a → 0.1 Ω ferrite → net b → 3 A load: the load sees about 0.67 V
    let a = net(
        "a",
        0,
        vec![rect(0.0, 0.0, 10.0, 4.0)],
        vec![
            pad("J1", "1", 0, rect(0.0, 0.0, 1.0, 4.0)),
            pad("FB1", "1", 0, rect(9.0, 0.0, 10.0, 4.0)),
        ],
    );
    let b = net(
        "b",
        0,
        vec![rect(12.0, 0.0, 22.0, 4.0)],
        vec![
            pad("FB1", "2", 0, rect(12.0, 0.0, 13.0, 4.0)),
            pad("U1", "1", 0, rect(21.0, 0.0, 22.0, 4.0)),
        ],
    );
    let gnd = net(
        "gnd",
        1,
        vec![rect(0.0, 0.0, 22.0, 4.0)],
        vec![
            pad("J1", "2", 1, rect(0.0, 0.0, 1.0, 4.0)),
            pad("U1", "2", 1, rect(21.0, 0.0, 22.0, 4.0)),
        ],
    );
    let mut pr = problem(
        two_layers(),
        vec![a, b, gnd],
        vec![
            source(1.0, 0.0, dt("a", "J1", "1"), dt("gnd", "J1", "2")),
            Device {
                id: DeviceId("fb".into()),
                kind: DeviceKind::Series {
                    r: 0.1,
                    v_drop: 0.0,
                    a: dt("a", "FB1", "1"),
                    b: dt("b", "FB1", "2"),
                },
            },
            sink(3.0, dt("b", "U1", "1"), dt("gnd", "U1", "2")),
        ],
    );
    pr.limits.max_drop_fraction = Some(0.05);
    let r = solve_dc(&pr).expect("solves");
    let rail_b = r.rails.iter().find(|x| x.net == key("b")).expect("rail b");
    assert_eq!(rail_b.nominal, 1.0);
    assert!(rail_b.worst_drop > 0.3, "{}", rail_b.worst_drop);
    assert_eq!(drops(&r, "b").len(), 1, "{:?}", r.violations);
}

#[test]
fn a_negative_source_is_checked_like_its_mirror() {
    let flagged = |v: f64| {
        let mut pr = rail(v, if v > 0.0 { 5.0 } else { -5.0 }, 0.5, 4.0);
        pr.limits.max_drop_fraction = Some(0.01);
        let r = solve_dc(&pr).expect("solves");
        let found = drops(&r, "hi");
        assert_eq!(found.len(), 1, "v = {v}: {:?}", r.violations);
        found[0].value
    };
    let (plus, minus) = (flagged(5.0), flagged(-5.0));
    assert!(rel(minus, plus) < 1e-6, "{minus} vs {plus}");
}

#[test]
fn a_negative_rail_with_pos_on_ground_checks_the_negative_net() {
    // the way a power tree writes VEE: pos = ground, neg = VEE; narrow VEE copper drops about 6 %
    let mut pr = rail(5.0, 3.0, 4.0, 0.1);
    pr.limits.max_drop_fraction = Some(0.05);
    let r = solve_dc(&pr).expect("solves");
    assert_eq!(drops(&r, "lo").len(), 1, "{:?}", r.violations);
}

#[test]
fn the_drop_in_the_return_net_is_checked() {
    let mut pr = rail(5.0, 3.0, 4.0, 0.1);
    pr.limits.max_drop_fraction = Some(0.05);
    let r = solve_dc(&pr).expect("solves");
    let lo = r
        .rails
        .iter()
        .find(|x| x.net == key("lo"))
        .expect("return net is a rail");
    assert_eq!(lo.nominal, 0.0);
    assert!(lo.worst_drop > 0.05 * 5.0, "{}", lo.worst_drop);
    assert_eq!(drops(&r, "lo").len(), 1, "{:?}", r.violations);
}

fn circle(cx: f64, cy: f64, r: f64, n: usize) -> Vec<Point> {
    (0..n)
        .map(|k| {
            let a = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
            p(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

#[test]
fn a_rail_behind_a_regulator_is_measured_from_the_regulators_own_return_pin() {
    // 5 V → regulator at x = 20 → 1 V on VO (2 mm × 18 mm between pads, 4.4 mΩ) → 3 A load at x = 40;
    // the regulator's return pin sits on ground 20 mm away from the source's, over a narrow strip
    let v5 = net(
        "5v",
        0,
        vec![rect(0.0, 0.0, 20.0, 2.0)],
        vec![
            pad("J1", "1", 0, rect(0.0, 0.0, 1.0, 2.0)),
            pad("U2", "1", 0, rect(19.0, 0.0, 20.0, 2.0)),
        ],
    );
    let vo = net(
        "vo",
        0,
        vec![rect(20.0, 5.0, 40.0, 7.0)],
        vec![
            pad("U2", "3", 0, rect(20.0, 5.0, 21.0, 7.0)),
            pad("U1", "1", 0, rect(39.0, 5.0, 40.0, 7.0)),
        ],
    );
    // ground: a 0.5 mm strip from the source to the regulator (its input current lifts the regulator's return
    // pin by about 12 mV), then 21 mm × 7 mm under the regulator and the load
    let ground = Poly::new(vec![
        p(0.0, 0.0),
        p(40.0, 0.0),
        p(40.0, 7.0),
        p(19.0, 7.0),
        p(19.0, 0.5),
        p(0.0, 0.5),
    ]);
    let gnd = net(
        "gnd",
        1,
        vec![ground],
        vec![
            pad("J1", "2", 1, rect(0.0, 0.0, 1.0, 0.5)),
            pad("U2", "2", 1, rect(19.0, 0.0, 20.0, 2.0)),
            pad("U2", "4", 1, rect(20.0, 5.0, 21.0, 7.0)),
            pad("U1", "2", 1, rect(39.0, 5.0, 40.0, 7.0)),
        ],
    );
    let mut pr = problem(
        two_layers(),
        vec![v5, vo, gnd],
        vec![
            source(5.0, 0.0, dt("5v", "J1", "1"), dt("gnd", "J1", "2")),
            Device {
                id: DeviceId("reg".into()),
                kind: DeviceKind::Regulator {
                    v_out: 1.0,
                    r_out: 0.0,
                    input: RegulatorInput::Efficiency(0.9),
                    in_pos: dt("5v", "U2", "1"),
                    in_neg: dt("gnd", "U2", "2"),
                    out_pos: dt("vo", "U2", "3"),
                    out_neg: dt("gnd", "U2", "4"),
                },
            },
            sink(3.0, dt("vo", "U1", "1"), dt("gnd", "U1", "2")),
        ],
    );
    pr.limits.max_drop_fraction = Some(0.01);
    let r = solve_dc(&pr).expect("solves");
    let expected = 3.0 * 9.0 / (5.8e7 * 35e-6);
    let vo = r
        .rails
        .iter()
        .find(|x| x.net == key("vo"))
        .expect("rail vo");
    assert!(
        rel(vo.worst_drop, expected) < 0.05,
        "{} vs {expected}",
        vo.worst_drop
    );
    assert_eq!(drops(&r, "vo").len(), 1, "{:?}", r.violations);
}

#[test]
fn a_barrel_without_a_land_inside_a_loop_of_its_net_joins_nothing() {
    // top: a 20 × 20 mm loop with a 10 × 10 mm opening; the barrel stands in the middle, 5 mm from that copper
    let mut loop_top = rect(0.0, 0.0, 20.0, 20.0);
    loop_top
        .holes
        .push(vec![p(5.0, 5.0), p(5.0, 15.0), p(15.0, 15.0), p(15.0, 5.0)]);
    let mut land = Poly::new(circle(10.0, 10.0, 1.0, 32));
    land.holes.push(circle(10.0, 10.0, 0.15, 32));
    let vdd = NetCopper {
        net: key("vdd"),
        areas: vec![
            LayerCopper {
                layer: LayerIndex(0),
                polys: vec![loop_top],
            },
            LayerCopper {
                layer: LayerIndex(1),
                polys: vec![land],
            },
        ],
        barrels: vec![Barrel {
            id: "via:1".into(),
            at: p(10.0, 10.0),
            drill_m: 0.3 * MM,
            plating_m: 25e-6,
            from: LayerIndex(0),
            to: LayerIndex(1),
        }],
        terminals: vec![
            pad("J1", "1", 0, rect(0.0, 0.0, 1.0, 1.0)),
            pad("U1", "1", 1, rect(10.5, 9.5, 10.9, 10.5)),
        ],
    };
    let gnd = net(
        "gnd",
        1,
        vec![rect(30.0, 0.0, 40.0, 20.0)],
        vec![
            pad("J1", "2", 1, rect(30.0, 0.0, 31.0, 1.0)),
            pad("U1", "2", 1, rect(30.0, 19.0, 31.0, 20.0)),
        ],
    );
    let pr = problem(
        two_layers(),
        vec![vdd, gnd],
        vec![
            source(1.0, 0.0, dt("vdd", "J1", "1"), dt("gnd", "J1", "2")),
            sink(1.0, dt("vdd", "U1", "1"), dt("gnd", "U1", "2")),
        ],
    );
    match solve_dc(&pr) {
        Err(PdnError::Disconnected { net, .. }) => assert_eq!(net, key("vdd")),
        other => panic!("unexpected {other:?}"),
    }
}

/// 900 vias between two 50 × 50 mm planes; run like the other timing tests.
#[test]
#[ignore = "timing measurement, not a functional check"]
fn nine_hundred_vias_are_solved_and_timed() {
    let mut top = rect(0.0, 0.0, 50.0, 50.0);
    let mut bottom = rect(0.0, 0.0, 50.0, 50.0);
    let mut barrels = Vec::new();
    for i in 0..30 {
        for j in 0..30 {
            let (x, y) = (5.0 + 1.4 * i as f64, 5.0 + 1.4 * j as f64);
            top.holes.push(circle(x, y, 0.15, 16));
            bottom.holes.push(circle(x, y, 0.15, 16));
            barrels.push(Barrel {
                id: format!("via:{i}:{j}"),
                at: p(x, y),
                drill_m: 0.3 * MM,
                plating_m: 25e-6,
                from: LayerIndex(0),
                to: LayerIndex(1),
            });
        }
    }
    let vdd = NetCopper {
        net: key("vdd"),
        areas: vec![
            LayerCopper {
                layer: LayerIndex(0),
                polys: vec![top],
            },
            LayerCopper {
                layer: LayerIndex(1),
                polys: vec![bottom],
            },
        ],
        barrels,
        terminals: vec![
            pad("J1", "1", 0, rect(0.0, 0.0, 2.0, 2.0)),
            pad("U1", "1", 1, rect(48.0, 48.0, 50.0, 50.0)),
        ],
    };
    let mut pr = problem(
        two_layers(),
        vec![vdd],
        vec![source(1.0, 0.0, dt("vdd", "J1", "1"), dt("vdd", "U1", "1"))],
    );
    pr.mesh.max_edge_m = 0.5 * MM;
    let start = std::time::Instant::now();
    let r = solve_dc(&pr).expect("solves");
    let nodes: usize = r.fields.iter().map(|f| f.nodes.len()).sum();
    println!(
        "vias 900, nodes {nodes}, time {:.2} s",
        start.elapsed().as_secs_f64()
    );
    assert_eq!(r.barrels.len(), 900);
}

#[test]
fn a_stiff_source_with_a_small_load_conserves_the_load_current() {
    // 48 V behind 1 µΩ, 0.1 mA: the Norton current v / r_out (4.8e7 A) must not set the accuracy
    let mut pr = rail(48.0, 1e-4, 2.0, 4.0);
    if let DeviceKind::VoltageSource { r_out, .. } = &mut pr.devices[0].kind {
        *r_out = 1e-6;
    }
    let r = solve_dc(&pr).expect("solves");
    let supplied = -pin(&r, "J1", "1").current;
    let drawn = pin(&r, "U1", "1").current;
    assert!(
        rel(supplied, drawn) <= 1e-6,
        "source {supplied} A, load {drawn} A"
    );
    let expected = 1e-4 * 0.018 / (5.8e7 * 35e-6 * 0.002);
    let drop = pin(&r, "J1", "1").voltage - pin(&r, "U1", "1").voltage;
    assert!(rel(drop, expected) < 1e-3, "{drop} vs {expected}");
}

#[test]
fn stacked_sources_decide_the_limit_whatever_their_order() {
    // two 5 V sources in series (hi–mid, mid–lo) feed a 1 A load from hi to lo; hi drops 4.43 mV = 0.089 % of 5 V
    let mut pr = rail(5.0, 1.0, 2.0, 4.0);
    let mut mid = pr.nets[0].clone();
    mid.net = key("mid");
    for t in &mut mid.terminals {
        t.pad_id = format!("mid-{}", t.pad_id);
        t.pin.component = format!("mid-{}", t.pin.component);
    }
    pr.nets.push(mid);
    if let DeviceKind::VoltageSource { neg, .. } = &mut pr.devices[0].kind {
        *neg = dt("mid", "mid-J1", "1");
    }
    pr.devices.push(Device {
        id: DeviceId("src2".into()),
        kind: DeviceKind::VoltageSource {
            v: 5.0,
            r_out: 0.0,
            pos: dt("mid", "mid-J1", "1"),
            neg: dt("lo", "J1", "2"),
        },
    });
    pr.limits.max_drop_fraction = Some(0.0007);
    let first = solve_dc(&pr).expect("solves");
    pr.devices.swap(0, 2);
    let second = solve_dc(&pr).expect("solves");
    for r in [&first, &second] {
        let hi = r
            .rails
            .iter()
            .find(|x| x.net == key("hi"))
            .expect("rail hi");
        assert_eq!(hi.nominal, 5.0);
        assert_eq!(drops(r, "hi").len(), 1, "{:?}", r.violations);
    }
    let nominals = |r: &DcResult| {
        r.rails
            .iter()
            .map(|x| (x.net.0.clone(), x.nominal))
            .collect::<Vec<_>>()
    };
    assert_eq!(nominals(&first), nominals(&second));
}

#[test]
fn a_solve_that_cannot_reach_the_load_accuracy_is_not_returned() {
    // 5 V behind 1 MΩ, then 1 nΩ in series, 1 µA load: conductances 1e15 apart
    let mut pr = rail(5.0, 1e-6, 2.0, 2.0);
    pr.nets.push(net(
        "src",
        0,
        vec![rect(0.0, 5.0, 1.0, 6.0)],
        vec![pad("S1", "1", 0, rect(0.0, 5.0, 1.0, 6.0))],
    ));
    if let DeviceKind::VoltageSource { r_out, pos, .. } = &mut pr.devices[0].kind {
        *r_out = 1e6;
        *pos = dt("src", "S1", "1");
    }
    pr.devices.push(Device {
        id: DeviceId("r1".into()),
        kind: DeviceKind::Resistor {
            r: 1e-9,
            a: dt("src", "S1", "1"),
            b: dt("hi", "J1", "1"),
        },
    });
    match solve_dc(&pr) {
        Ok(r) => {
            assert!(r.residual <= 1e-6, "returned with residual {}", r.residual);
            let supplied = -pin(&r, "S1", "1").current;
            assert!(rel(supplied, 1e-6) <= 1e-6, "source supplies {supplied} A");
            // the 1 V sag across r_out is the source's; the load sees 4 V less the copper
            assert!(rel(pin(&r, "U1", "1").voltage - pin(&r, "U1", "2").voltage, 4.0) < 1e-6);
        }
        Err(PdnError::NotConverged { .. }) => {}
        Err(e) => panic!("unexpected {e}"),
    }
}

/// 1 V (`hi`–`mid`) stacked on 48 V (`mid`–`lo`), 1 A from `hi` to `lo`; the 1 V source returns at the far end of
/// `mid`, so `mid` carries the load current over 18 mm of 2 mm copper (4.4 mV). `upper` and `lower` are the ids.
fn stack(upper: &str, lower: &str) -> DcProblem {
    let mut pr = rail(1.0, 1.0, 2.0, 4.0);
    let mut mid = pr.nets[0].clone();
    mid.net = key("mid");
    for t in &mut mid.terminals {
        t.pad_id = format!("mid-{}", t.pad_id);
        t.pin.component = format!("mid-{}", t.pin.component);
    }
    pr.nets.push(mid);
    pr.devices[0].id = DeviceId(upper.into());
    if let DeviceKind::VoltageSource { neg, .. } = &mut pr.devices[0].kind {
        *neg = dt("mid", "mid-U1", "1");
    }
    pr.devices.push(Device {
        id: DeviceId(lower.into()),
        kind: DeviceKind::VoltageSource {
            v: 48.0,
            r_out: 0.0,
            pos: dt("mid", "mid-J1", "1"),
            neg: dt("lo", "J1", "2"),
        },
    });
    pr.limits.max_drop_fraction = Some(0.001);
    pr
}

#[test]
fn a_net_between_stacked_sources_is_judged_in_its_stricter_role_whatever_the_ids() {
    // mid is the 48 V source's output and the 1 V source's return; its 4.4 mV is 0.009 % of 48 V but 0.44 % of the
    // 1 V return, so the return decides: nominal 0, basis 1 V, measured from the 1 V source's return pin
    for (upper, lower) in [("a", "b"), ("b", "a")] {
        let r = solve_dc(&stack(upper, lower)).expect("solves");
        let rail = |n: &str| r.rails.iter().find(|x| x.net == key(n)).expect("rail");
        assert_eq!(
            (rail("hi").nominal, rail("mid").nominal, rail("lo").nominal),
            (1.0, 0.0, 0.0),
            "ids {upper}/{lower}"
        );
        let mid = rail("mid");
        assert_eq!(mid.limit_basis, 1.0);
        assert_eq!(mid.measured_from.len(), 1);
        assert_eq!(mid.measured_from[0].device, DeviceId(upper.into()));
        assert_eq!(mid.measured_from[0].role, RailRole::Return);
        assert!(
            rel(mid.worst_drop, 1.0 * 0.018 / (5.8e7 * 35e-6 * 0.002)) < 0.02,
            "{}",
            mid.worst_drop
        );
        assert_eq!(drops(&r, "hi").len(), 1, "{:?}", r.violations);
        assert_eq!(
            drops(&r, "mid").len(),
            1,
            "ids {upper}/{lower}: {:?}",
            r.violations
        );
    }
}

#[test]
fn a_negative_rail_with_pos_on_ground_is_checked_whatever_the_ids() {
    // 5 V from GND up to VCC and 5 V from VEE up to GND (pos on ground); a 5 A load from GND to VEE over a 2 mm
    // VEE strip drops 22.2 mV, over 0.3 % of 5 V; VCC (0.4 mV) and GND (1.8 mV) stay within it
    for (main, neg) in [("a", "b"), ("b", "a")] {
        let mut pr = rail(5.0, 1.0, 20.0, 20.0);
        pr.nets[0].net = key("vcc");
        pr.nets[1].net = key("gnd");
        pr.nets.push(net(
            "vee",
            0,
            vec![rect(0.0, 30.0, 20.0, 32.0)],
            vec![
                pad("J2", "1", 0, rect(0.0, 30.0, 1.0, 32.0)),
                pad("U2", "1", 0, rect(19.0, 30.0, 20.0, 32.0)),
            ],
        ));
        for t in &mut pr.nets[1].terminals {
            t.contacts[0].poly = rect(0.0, 0.0, 1.0, 20.0);
        }
        pr.nets[1]
            .terminals
            .push(pad("J2", "2", 1, rect(0.0, 0.0, 1.0, 1.0)));
        pr.nets[1]
            .terminals
            .push(pad("U2", "2", 1, rect(19.0, 0.0, 20.0, 1.0)));
        pr.nets[1].terminals[1].contacts[0].poly = rect(19.0, 1.0, 20.0, 20.0);
        pr.nets[1].terminals[0].contacts[0].poly = rect(0.0, 1.0, 1.0, 20.0);
        pr.devices = vec![
            Device {
                id: DeviceId(main.into()),
                kind: DeviceKind::VoltageSource {
                    v: 5.0,
                    r_out: 0.0,
                    pos: dt("vcc", "J1", "1"),
                    neg: dt("gnd", "J1", "2"),
                },
            },
            Device {
                id: DeviceId(neg.into()),
                kind: DeviceKind::VoltageSource {
                    v: 5.0,
                    r_out: 0.0,
                    pos: dt("gnd", "J2", "2"),
                    neg: dt("vee", "J2", "1"),
                },
            },
            sink(1.0, dt("vcc", "U1", "1"), dt("gnd", "U1", "2")),
            Device {
                id: DeviceId("load2".into()),
                ..sink(5.0, dt("gnd", "U2", "2"), dt("vee", "U2", "1"))
            },
        ];
        pr.limits.max_drop_fraction = Some(0.003);
        let r = solve_dc(&pr).expect("solves");
        let vee = r
            .rails
            .iter()
            .find(|x| x.net == key("vee"))
            .expect("rail vee");
        let expected = 5.0 * 0.018 / (5.8e7 * 35e-6 * 0.002);
        assert!(
            rel(vee.worst_drop, expected) < 0.02,
            "ids {main}/{neg}: {} vs {expected}",
            vee.worst_drop
        );
        assert_eq!(
            drops(&r, "vee").len(),
            1,
            "ids {main}/{neg}: {:?}",
            r.violations
        );
        assert!(
            drops(&r, "vcc").is_empty(),
            "ids {main}/{neg}: {:?}",
            r.violations
        );
    }
}

#[test]
fn a_shared_ground_is_judged_against_the_lowest_source_whatever_the_ids() {
    // 1 V on hi and 48 V on mid share ground lo; 1 A on each, 2 A over 18 mm of 4 mm ground = 4.4 mV, which is
    // 0.44 % of 1 V (over the 0.1 % limit) though only 0.009 % of 48 V
    for (one, many) in [("a", "b"), ("b", "a")] {
        let mut pr = stack(one, many);
        if let DeviceKind::VoltageSource { neg, .. } = &mut pr.devices[0].kind {
            *neg = dt("lo", "J1", "2");
        }
        pr.devices.push(Device {
            id: DeviceId("l2".into()),
            ..sink(1.0, dt("mid", "mid-U1", "1"), dt("lo", "U1", "2"))
        });
        let r = solve_dc(&pr).expect("solves");
        let lo = r
            .rails
            .iter()
            .find(|x| x.net == key("lo"))
            .expect("rail lo");
        let expected = 2.0 * 0.018 / (5.8e7 * 35e-6 * 0.004);
        assert_eq!(lo.nominal, 0.0);
        assert!(
            rel(lo.worst_drop, expected) < 0.02,
            "ids {one}/{many}: {} vs {expected}",
            lo.worst_drop
        );
        assert_eq!(
            drops(&r, "lo").len(),
            1,
            "ids {one}/{many}: {:?}",
            r.violations
        );
        assert!(
            drops(&r, "mid").is_empty(),
            "ids {one}/{many}: {:?}",
            r.violations
        );
    }
}

/// Solves `pr` as given and with the device list reversed and every id renamed in the opposite order; the rails and
/// the violations must not change.
fn assert_order_free(pr: &DcProblem) {
    let summary = |r: &DcResult| {
        let mut rails: Vec<_> = r
            .rails
            .iter()
            .map(|x| (x.net.0.clone(), x.nominal, x.worst_drop))
            .collect();
        rails.sort_by(|a, b| a.0.cmp(&b.0));
        let mut viol: Vec<_> = r
            .violations
            .iter()
            .map(|v| (v.at.net.0.clone(), format!("{:?}", v.kind)))
            .collect();
        viol.sort();
        (rails, viol)
    };
    let first = summary(&solve_dc(pr).expect("solves"));
    let mut other = pr.clone();
    other.devices.reverse();
    let n = other.devices.len();
    for (k, d) in other.devices.iter_mut().enumerate() {
        d.id = DeviceId(format!("{:03}-{}", n - k, d.id.0));
    }
    let second = summary(&solve_dc(&other).expect("solves"));
    assert_eq!(first.1, second.1, "violations");
    assert_eq!(first.0.len(), second.0.len());
    for (a, b) in first.0.iter().zip(&second.0) {
        assert_eq!((&a.0, a.1), (&b.0, b.1), "nominal");
        assert!(
            (a.2 - b.2).abs() <= 1e-9 * a.2.abs().max(1e-12),
            "{a:?} vs {b:?}"
        );
    }
}

#[test]
fn reversing_and_renaming_the_devices_changes_no_rail_and_no_verdict() {
    let mut shared = stack("a", "b");
    if let DeviceKind::VoltageSource { neg, .. } = &mut shared.devices[0].kind {
        *neg = dt("lo", "J1", "2");
    }
    shared.devices.push(Device {
        id: DeviceId("l2".into()),
        ..sink(1.0, dt("mid", "mid-U1", "1"), dt("lo", "U1", "2"))
    });
    let mut limited = rail(5.0, 3.0, 4.0, 0.1);
    limited.limits.max_drop_fraction = Some(0.05);
    for pr in [stack("a", "b"), shared, limited, chain(1.0)] {
        assert_order_free(&pr);
    }
}

#[test]
fn a_rail_result_says_what_its_drop_is_judged_against_and_measured_from() {
    // the shared ground of 1 V and 48 V: judged against 1 V and measured from the 1 V source's return pin, under
    // both numberings; the worst drop follows from the fields and the reference alone
    for (one, many) in [("a", "b"), ("b", "a")] {
        let mut pr = stack(one, many);
        if let DeviceKind::VoltageSource { neg, .. } = &mut pr.devices[0].kind {
            *neg = dt("lo", "J1", "2");
        }
        pr.devices.push(Device {
            id: DeviceId("l2".into()),
            ..sink(1.0, dt("mid", "mid-U1", "1"), dt("lo", "U1", "2"))
        });
        let r = solve_dc(&pr).expect("solves");
        for (net, basis) in [("hi", 1.0), ("mid", 48.0), ("lo", 1.0)] {
            let rail = r.rails.iter().find(|x| x.net == key(net)).expect("rail");
            assert_eq!(rail.limit_basis, basis, "{net}");
            // the 1 V and 48 V sources share the return pin J1.2 but not the voltage: only the lowest counts
            let refs: Vec<_> = rail
                .measured_from
                .iter()
                .map(|m| m.device.0.as_str())
                .collect();
            let expected_ref = if net == "mid" { many } else { one };
            assert_eq!(refs, vec![expected_ref], "{net}");
            let m = &rail.measured_from[0];
            assert_eq!(m.terminal.pins, vec![PinRef::new("J1", "2")]);
            assert!((m.voltage - pin(&r, "J1", "2").voltage).abs() < 1e-12);
            let worst = r
                .fields
                .iter()
                .filter(|f| f.net == key(net))
                .flat_map(|f| f.voltage.iter())
                .map(|&u| {
                    if rail.nominal == 0.0 {
                        (u - m.voltage).abs()
                    } else {
                        rail.nominal.signum() * (m.target - (u - m.voltage))
                    }
                })
                .fold(0.0, f64::max);
            assert!(
                (worst - rail.worst_drop).abs() <= 1e-9,
                "{net}: {worst} vs {}",
                rail.worst_drop
            );
        }
    }
}

/// 1 V from J1 over `hi` to a 3 A load, return over a 0.5 mm `lo` strip (53 mV, 5.3 %); a 0 V source (net tie or
/// current probe) joins the separate net `sense` to `lo`.
fn tie_on_ground(v_tie: f64) -> DcProblem {
    let mut pr = rail(1.0, 3.0, 2.0, 0.5);
    pr.nets.push(net(
        "sense",
        1,
        vec![rect(0.0, 10.0, 5.0, 12.0)],
        vec![pad("T1", "1", 1, rect(0.0, 10.0, 1.0, 12.0))],
    ));
    pr.devices.push(Device {
        id: DeviceId("tie".into()),
        ..source(v_tie, 0.0, dt("sense", "T1", "1"), dt("lo", "J1", "2"))
    });
    pr.limits.max_drop_fraction = Some(0.02);
    pr
}

#[test]
fn a_zero_volt_source_on_a_shared_ground_does_not_switch_its_check_off() {
    for v_tie in [0.0, 1e-6, -1e-6] {
        let r = solve_dc(&tie_on_ground(v_tie)).expect("solves");
        let lo = r
            .rails
            .iter()
            .find(|x| x.net == key("lo"))
            .expect("rail lo");
        assert_eq!(lo.limit_basis, 1.0, "tie {v_tie}");
        assert_eq!(drops(&r, "lo").len(), 1, "tie {v_tie}: {:?}", r.violations);
        // the net behind the tie is a rail like a net behind a series part: nominal v_tie, judged against 1 V
        let sense = r
            .rails
            .iter()
            .find(|x| x.net == key("sense"))
            .expect("rail sense");
        assert_eq!(
            (sense.nominal, sense.limit_basis),
            (v_tie, 1.0),
            "tie {v_tie}"
        );
    }
}

#[test]
fn with_only_zero_volt_sources_the_unchecked_nets_are_named() {
    for v in [0.0, 1e-6] {
        let mut pr = rail(v, 1.0, 2.0, 2.0);
        pr.limits.max_drop_fraction = Some(0.01);
        let r = solve_dc(&pr).expect("solves");
        assert!(r.rails.is_empty(), "v {v}: {:?}", r.rails);
        assert!(r.violations.is_empty());
        for net in ["hi", "lo"] {
            assert!(
                r.assumptions
                    .iter()
                    .any(|a| a.code == Assumption::NET_NOT_A_RAIL
                        && a.detail.contains(&format!("net {net}:"))),
                "v {v}, net {net}: {:?}",
                r.assumptions
            );
        }
    }
}

#[test]
fn a_zero_volt_source_changes_no_verdict_under_reordering() {
    assert_order_free(&tie_on_ground(0.0));
}

/// 1 V on `a` (pad J1.1 only), an ideal series part to `b` dropping `v_drop`, and a 0.1 A load at the far end of 18 mm
/// of 2 mm copper on `b` (0.443 mV).
fn behind_series(v_drop: f64) -> DcProblem {
    let a = net(
        "a",
        0,
        vec![rect(0.0, 5.0, 1.0, 7.0)],
        vec![
            pad("J1", "1", 0, rect(0.0, 5.0, 1.0, 7.0)),
            pad("FB1", "1", 0, rect(0.0, 5.0, 1.0, 7.0)),
        ],
    );
    let b = net(
        "b",
        0,
        vec![rect(0.0, 0.0, 20.0, 2.0)],
        vec![
            pad("FB1", "2", 0, rect(0.0, 0.0, 1.0, 2.0)),
            pad("U1", "1", 0, rect(19.0, 0.0, 20.0, 2.0)),
        ],
    );
    let gnd = net(
        "gnd",
        1,
        vec![rect(0.0, 0.0, 20.0, 20.0)],
        vec![
            pad("J1", "2", 1, rect(0.0, 0.0, 1.0, 20.0)),
            pad("U1", "2", 1, rect(19.0, 0.0, 20.0, 20.0)),
        ],
    );
    let mut pr = problem(
        two_layers(),
        vec![a, b, gnd],
        vec![
            source(1.0, 0.0, dt("a", "J1", "1"), dt("gnd", "J1", "2")),
            Device {
                id: DeviceId("fb1".into()),
                kind: DeviceKind::Series {
                    r: 0.0,
                    v_drop,
                    a: dt("a", "FB1", "1"),
                    b: dt("b", "FB1", "2"),
                },
            },
            sink(0.1, dt("b", "U1", "1"), dt("gnd", "U1", "2")),
        ],
    );
    pr.limits.max_drop_fraction = Some(0.05);
    pr
}

#[test]
fn a_rail_of_half_a_millivolt_behind_a_series_part_is_still_a_rail() {
    // 1 V − 0.9995 V = 0.5 mV nominal; 0.443 mV of copper is 88.7 % of it
    let r = solve_dc(&behind_series(0.9995)).expect("solves");
    let b = r.rails.iter().find(|x| x.net == key("b")).expect("rail b");
    let expected = 0.1 * 0.018 / (5.8e7 * 35e-6 * 0.002);
    assert!(rel(b.nominal, 0.0005) < 1e-9, "{}", b.nominal);
    assert!(rel(b.limit_basis, 0.0005) < 1e-9, "{}", b.limit_basis);
    assert!(
        rel(b.worst_drop, expected) < 0.01,
        "{} vs {expected}",
        b.worst_drop
    );
    let v = drops(&r, "b");
    assert_eq!(v.len(), 1, "{:?}", r.violations);
    assert!(rel(v[0].value, expected / 0.0005) < 0.01, "{}", v[0].value);
}

#[test]
fn a_rail_brought_to_exactly_zero_by_a_series_part_is_named_not_passed() {
    let r = solve_dc(&behind_series(1.0)).expect("solves");
    assert!(drops(&r, "b").is_empty());
    assert!(
        r.assumptions
            .iter()
            .any(|a| a.code == Assumption::NET_NOT_A_RAIL && a.detail.contains("net b:")),
        "{:?}",
        r.assumptions
    );
}

#[test]
fn each_source_on_a_net_is_measured_with_its_own_polarity() {
    // +5 V (J1, from lo) and −5 V (U1, from top) both fix hi; a 1 A sink draws from top and feeds hi at K1, next to
    // J1, so the current runs over 17 mm of hi to U1 and back through the −5 V source. The +5 V source carries none;
    // only the −5 V source sees hi lose 4.19 mV of its magnitude (0.084 %)
    let hi = net(
        "hi",
        0,
        vec![rect(0.0, 0.0, 20.0, 2.0)],
        vec![
            pad("J1", "1", 0, rect(0.0, 0.0, 1.0, 2.0)),
            pad("K1", "1", 0, rect(1.0, 0.0, 2.0, 2.0)),
            pad("U1", "1", 0, rect(19.0, 0.0, 20.0, 2.0)),
        ],
    );
    let lo = net(
        "lo",
        1,
        vec![rect(0.0, 0.0, 1.0, 2.0)],
        vec![pad("J1", "2", 1, rect(0.0, 0.0, 1.0, 2.0))],
    );
    let top = net(
        "top",
        1,
        vec![rect(0.0, 5.0, 20.0, 25.0)],
        vec![
            pad("K1", "2", 1, rect(1.0, 5.0, 2.0, 25.0)),
            pad("U1", "2", 1, rect(19.0, 5.0, 20.0, 25.0)),
        ],
    );
    for (pos_id, neg_id) in [("a", "b"), ("b", "a")] {
        let mut pr = problem(
            two_layers(),
            vec![hi.clone(), lo.clone(), top.clone()],
            vec![
                Device {
                    id: DeviceId(pos_id.into()),
                    ..source(5.0, 0.0, dt("hi", "J1", "1"), dt("lo", "J1", "2"))
                },
                Device {
                    id: DeviceId(neg_id.into()),
                    ..source(-5.0, 0.0, dt("hi", "U1", "1"), dt("top", "U1", "2"))
                },
                sink(1.0, dt("top", "K1", "2"), dt("hi", "K1", "1")),
            ],
        );
        pr.limits.max_drop_fraction = Some(0.0005);
        let r = solve_dc(&pr).expect("solves");
        let rail = r
            .rails
            .iter()
            .find(|x| x.net == key("hi"))
            .expect("rail hi");
        let expected = 1.0 * 0.017 / (5.8e7 * 35e-6 * 0.002);
        assert!(
            rel(rail.worst_drop, expected) < 0.03,
            "ids {pos_id}/{neg_id}: {} vs {expected}",
            rail.worst_drop
        );
        assert_eq!(rail.limit_basis, 5.0);
        assert_eq!(
            drops(&r, "hi").len(),
            1,
            "ids {pos_id}/{neg_id}: {:?}",
            r.violations
        );
    }
}

#[test]
fn an_ideal_linear_regulator_whose_warm_start_is_exact_converges() {
    // 12 V behind 1 Ω over an input strip, an ideal linear regulator to 5 V (input current = output current) with
    // its 1 A load on the same pads: the output current is exact, so the last step starts from the exact solution
    let vin = net(
        "vin",
        0,
        vec![rect(0.0, 0.0, 20.0, 2.0)],
        vec![
            pad("J1", "1", 0, rect(0.0, 0.0, 1.0, 2.0)),
            pad("U2", "1", 0, rect(19.0, 0.0, 20.0, 2.0)),
        ],
    );
    let out = net(
        "out",
        0,
        vec![rect(19.0, 5.0, 20.0, 7.0)],
        vec![
            pad("U2", "3", 0, rect(19.0, 5.0, 20.0, 7.0)),
            pad("U1", "1", 0, rect(19.0, 5.0, 20.0, 7.0)),
        ],
    );
    let gnd = net(
        "gnd",
        1,
        vec![rect(0.0, 0.0, 20.0, 7.0)],
        vec![
            pad("J1", "2", 1, rect(0.0, 0.0, 1.0, 2.0)),
            pad("U2", "2", 1, rect(19.0, 0.0, 20.0, 2.0)),
            pad("U2", "4", 1, rect(19.0, 5.0, 20.0, 7.0)),
            pad("U1", "2", 1, rect(19.0, 5.0, 20.0, 7.0)),
        ],
    );
    let pr = problem(
        two_layers(),
        vec![vin, out, gnd],
        vec![
            source(12.0, 1.0, dt("vin", "J1", "1"), dt("gnd", "J1", "2")),
            Device {
                id: DeviceId("reg".into()),
                kind: DeviceKind::Regulator {
                    v_out: 5.0,
                    r_out: 0.0,
                    input: RegulatorInput::Bias(0.0),
                    in_pos: dt("vin", "U2", "1"),
                    in_neg: dt("gnd", "U2", "2"),
                    out_pos: dt("out", "U2", "3"),
                    out_neg: dt("gnd", "U2", "4"),
                },
            },
            sink(1.0, dt("out", "U1", "1"), dt("gnd", "U1", "2")),
        ],
    );
    let r = solve_dc(&pr).expect("solves");
    assert!(r.residual <= 1e-6, "{}", r.residual);
    // 1 A through 1 Ω: the input sits 1 V below 12 V
    assert!((pin(&r, "U2", "1").voltage - pin(&r, "U2", "2").voltage - 11.0).abs() < 0.01);
}

#[test]
fn a_circuit_without_current_is_solved() {
    let mut pr = rail(5.0, 1.0, 2.0, 2.0);
    pr.devices
        .retain(|d| !matches!(d.kind, DeviceKind::CurrentSink { .. }));
    pr.limits.max_drop_fraction = Some(0.01);
    let r = solve_dc(&pr).expect("solves");
    assert!(r.violations.is_empty(), "{:?}", r.violations);
    assert!(
        r.rails.iter().all(|x| x.worst_drop.abs() < 1e-12),
        "{:?}",
        r.rails
    );
}
