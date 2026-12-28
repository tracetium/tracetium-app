//! Circuits the random test does not cover, and the findings of the third review as fixed cases: a via over a pad
//! edge, a negative linear regulator, a ground cut in two, equal and unequal supplies joined through series parts,
//! a ground judged in both roles, a ground behind a diode, an unloaded regulator, two regulators on one ground pin.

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

fn pin<'a>(r: &'a DcResult, c: &str, p: &str) -> &'a PinResult {
    r.pins
        .iter()
        .find(|x| x.pin == PinRef::new(c, p))
        .unwrap_or_else(|| panic!("pin {c}.{p} in result"))
}
const S: f64 = 5.8e7 * 35e-6;
/// strip net 0..len x 0..w on a layer, pads (c,pin,x0,x1) full width
fn st(name: &str, layer: u32, y: f64, len: f64, w: f64, pads: &[(&str, &str, f64)]) -> NetCopper {
    net(
        name,
        layer,
        vec![rect(0.0, y, len, y + w)],
        pads.iter()
            .map(|&(c, q, x)| pad(c, q, layer, rect(x, y, x + 1.0, y + w)))
            .collect(),
    )
}
fn dev(id: &str, kind: DeviceKind) -> Device {
    Device {
        id: DeviceId(id.into()),
        kind,
    }
}
fn src(id: &str, v: f64, r: f64, a: DeviceTerminal, b: DeviceTerminal) -> Device {
    dev(
        id,
        DeviceKind::VoltageSource {
            v,
            r_out: r,
            pos: a,
            neg: b,
        },
    )
}
fn snk(id: &str, i: f64, a: DeviceTerminal, b: DeviceTerminal) -> Device {
    dev(id, DeviceKind::CurrentSink { i, pos: a, neg: b })
}
#[allow(clippy::too_many_arguments)]
fn reg(
    id: &str,
    v: f64,
    input: RegulatorInput,
    r: f64,
    ip: DeviceTerminal,
    inn: DeviceTerminal,
    op: DeviceTerminal,
    on: DeviceTerminal,
) -> Device {
    dev(
        id,
        DeviceKind::Regulator {
            v_out: v,
            r_out: r,
            input,
            in_pos: ip,
            in_neg: inn,
            out_pos: op,
            out_neg: on,
        },
    )
}
fn lim(mut p: DcProblem) -> DcProblem {
    p.limits.max_drop_fraction = Some(0.03);
    p
}
fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}
fn circ(cx: f64, cy: f64, r: f64) -> Vec<Point> {
    (0..32)
        .rev()
        .map(|k| {
            let a = std::f64::consts::TAU * k as f64 / 32.0;
            p(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}
fn rail_of<'a>(r: &'a DcResult, n: &str) -> &'a RailResult {
    r.rails.iter().find(|q| q.net == key(n)).expect("rail")
}

#[test]
fn a_via_over_a_pad_edge_carries_its_current_into_the_pad_wherever_its_ring_starts() {
    for cx in [0.86, 0.95, 1.0, 1.05, 1.14] {
        for turn in [0, 8, 16, 24] {
            let hole = || {
                let mut q = rect(0.0, 0.0, 20.0, 4.0);
                let mut c = circ(cx, 2.0, 0.15);
                c.rotate_left(turn);
                q.holes.push(c);
                q
            };
            let mut hi = net(
                "hi",
                0,
                vec![hole()],
                vec![pad("L", "1", 0, rect(0.0, 0.0, 1.0, 4.0))],
            );
            hi.areas.push(LayerCopper {
                layer: LayerIndex(1),
                polys: vec![hole()],
            });
            hi.terminals
                .push(pad("J", "1", 1, rect(19.0, 0.0, 20.0, 4.0)));
            hi.barrels.push(Barrel {
                id: "v".into(),
                at: p(cx, 2.0),
                drill_m: 0.3 * MM,
                plating_m: 20e-6,
                from: LayerIndex(0),
                to: LayerIndex(1),
            });
            let lo = st(
                "lo",
                0,
                10.0,
                20.0,
                4.0,
                &[("L", "2", 0.0), ("J", "2", 19.0)],
            );
            let r = solve_dc(&problem(
                two_layers(),
                vec![hi, lo],
                vec![
                    src("s", 5.0, 0.0, dt("hi", "J", "1"), dt("lo", "J", "2")),
                    snk("l", 1.0, dt("hi", "L", "1"), dt("lo", "L", "2")),
                ],
            ))
            .expect("solves");
            assert!(
                (pin(&r, "L", "1").current - 1.0).abs() < 1e-6,
                "x {cx} turn {turn}: {}",
                pin(&r, "L", "1").current
            );
        }
    }
}

#[test]
fn two_pads_on_one_via_ring_are_one_node_and_say_so() {
    // the via sits where pads L.1 and K.1 meet; all of its current is reported on K.1 (first by name) and named
    let mut hi = net(
        "hi",
        0,
        vec![{
            let mut q = rect(0.0, 0.0, 20.0, 4.0);
            q.holes.push(circ(1.0, 2.0, 0.15));
            q
        }],
        vec![
            pad("L", "1", 0, rect(0.0, 0.0, 1.0, 4.0)),
            pad("K", "1", 0, rect(1.0, 0.0, 2.0, 4.0)),
        ],
    );
    hi.areas.push(LayerCopper {
        layer: LayerIndex(1),
        polys: vec![{
            let mut q = rect(0.0, 0.0, 20.0, 4.0);
            q.holes.push(circ(1.0, 2.0, 0.15));
            q
        }],
    });
    hi.terminals
        .push(pad("J", "1", 1, rect(19.0, 0.0, 20.0, 4.0)));
    hi.barrels.push(Barrel {
        id: "v".into(),
        at: p(1.0, 2.0),
        drill_m: 0.3 * MM,
        plating_m: 20e-6,
        from: LayerIndex(0),
        to: LayerIndex(1),
    });
    let lo = st(
        "lo",
        0,
        10.0,
        20.0,
        4.0,
        &[("L", "2", 0.0), ("K", "2", 1.0), ("J", "2", 19.0)],
    );
    let r = solve_dc(&problem(
        two_layers(),
        vec![hi, lo],
        vec![
            src("s", 5.0, 0.0, dt("hi", "J", "1"), dt("lo", "J", "2")),
            snk("l", 0.5, dt("hi", "L", "1"), dt("lo", "L", "2")),
            snk("k", 0.5, dt("hi", "K", "1"), dt("lo", "K", "2")),
        ],
    ))
    .expect("solves");
    let (l, k) = (pin(&r, "L", "1").current, pin(&r, "K", "1").current);
    assert!((l + k - 1.0).abs() < 1e-6, "{l} + {k}");
    assert!(
        r.assumptions
            .iter()
            .any(|a| a.code == Assumption::SHARED_VIA_RING && a.detail.contains("K.1, L.1")),
        "{:?}",
        r.assumptions
    );
}

fn negative_ldo(in_pos_on_ground: bool, input: RegulatorInput) -> Result<DcResult, PdnError> {
    let nets = vec![
        st(
            "nin",
            0,
            0.0,
            20.0,
            4.0,
            &[("J", "1", 0.0), ("U", "I", 19.0)],
        ),
        st(
            "n5",
            0,
            10.0,
            20.0,
            4.0,
            &[("U", "O", 0.0), ("L", "2", 19.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            20.0,
            &[("J", "2", 0.0), ("U", "G", 8.0), ("L", "1", 19.0)],
        ),
    ];
    let (ip, inn) = if in_pos_on_ground {
        (dt("gnd", "U", "G"), dt("nin", "U", "I"))
    } else {
        (dt("nin", "U", "I"), dt("gnd", "U", "G"))
    };
    solve_dc(&problem(
        two_layers(),
        nets,
        vec![
            src("s", -12.0, 0.0, dt("nin", "J", "1"), dt("gnd", "J", "2")),
            reg(
                "r",
                -5.0,
                input,
                0.0,
                ip,
                inn,
                dt("n5", "U", "O"),
                dt("gnd", "U", "G"),
            ),
            snk("l", 1.0, dt("gnd", "L", "1"), dt("n5", "L", "2")),
        ],
    ))
}

#[test]
fn a_negative_linear_regulator_draws_output_plus_quiescent_current() {
    let r = negative_ldo(true, RegulatorInput::Bias(0.1)).expect("solves");
    assert!(
        (pin(&r, "J", "1").current.abs() - 1.1).abs() < 1e-6,
        "{}",
        pin(&r, "J", "1").current
    );
    let r = negative_ldo(true, RegulatorInput::Efficiency(1.0)).expect("solves");
    assert!(
        rel(pin(&r, "J", "1").current.abs(), 5.0 / 12.0) < 1e-3,
        "{}",
        pin(&r, "J", "1").current
    );
}

#[test]
fn a_regulator_whose_in_pos_is_the_negative_input_is_refused_with_the_fix() {
    for input in [RegulatorInput::Bias(0.1), RegulatorInput::Efficiency(1.0)] {
        match negative_ldo(false, input) {
            Err(PdnError::InvalidInput { field, reason }) => {
                assert_eq!(field, "devices[1]");
                assert!(reason.contains("in_pos on ground"), "{reason}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[test]
fn a_ground_cut_in_two_under_a_regulator_is_named() {
    let nets = vec![
        st(
            "vin",
            0,
            0.0,
            20.0,
            4.0,
            &[("J", "1", 0.0), ("U", "I", 19.0)],
        ),
        st(
            "p5",
            0,
            10.0,
            20.0,
            4.0,
            &[("U", "P", 0.0), ("L", "1", 19.0)],
        ),
        net(
            "gnd",
            1,
            vec![rect(0.0, 0.0, 10.0, 4.0), rect(12.0, 0.0, 30.0, 4.0)],
            vec![
                pad("J", "2", 1, rect(0.0, 0.0, 1.0, 4.0)),
                pad("U", "GI", 1, rect(9.0, 0.0, 10.0, 4.0)),
                pad("U", "GO", 1, rect(12.0, 0.0, 13.0, 4.0)),
                pad("L", "2", 1, rect(29.0, 0.0, 30.0, 4.0)),
            ],
        ),
    ];
    let r = solve_dc(&lim(problem(
        two_layers(),
        nets,
        vec![
            src("s", 12.0, 0.0, dt("vin", "J", "1"), dt("gnd", "J", "2")),
            reg(
                "r",
                5.0,
                RegulatorInput::Efficiency(0.9),
                0.0,
                dt("vin", "U", "I"),
                dt("gnd", "U", "GI"),
                dt("p5", "U", "P"),
                dt("gnd", "U", "GO"),
            ),
            snk("l", 1.0, dt("p5", "L", "1"), dt("gnd", "L", "2")),
        ],
    )))
    .expect("solves");
    assert!(
        r.assumptions
            .iter()
            .any(|a| a.code == Assumption::NET_SPLIT && a.detail.contains("net gnd:")),
        "{:?}",
        r.assumptions
    );
}

/// Net x fed from `a` (va) through one series part and from `b` (vb) through one or two.
fn two_feeds(va: f64, vb: f64, extra: bool) -> DcProblem {
    let mut nets = vec![
        st(
            "a",
            0,
            0.0,
            20.0,
            4.0,
            &[("J", "1", 0.0), ("D1", "A", 19.0)],
        ),
        st(
            "b",
            0,
            10.0,
            20.0,
            4.0,
            &[("K", "1", 0.0), ("F", "1", 19.0)],
        ),
        st(
            "bf",
            0,
            20.0,
            20.0,
            4.0,
            &[("F", "2", 0.0), ("D2", "A", 19.0)],
        ),
        st(
            "x",
            0,
            30.0,
            20.0,
            4.0,
            &[("D1", "K", 0.0), ("D2", "K", 5.0), ("L", "1", 19.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            20.0,
            &[("J", "2", 0.0), ("K", "2", 3.0), ("L", "2", 19.0)],
        ),
    ];
    let ser = |id: &str, a, b| {
        dev(
            id,
            DeviceKind::Series {
                r: 0.05,
                v_drop: 0.0,
                a,
                b,
            },
        )
    };
    let mut d = vec![
        src("s", va, 0.0, dt("a", "J", "1"), dt("gnd", "J", "2")),
        src("t", vb, 0.0, dt("b", "K", "1"), dt("gnd", "K", "2")),
        ser("d1", dt("a", "D1", "A"), dt("x", "D1", "K")),
        snk("l", 0.1, dt("x", "L", "1"), dt("gnd", "L", "2")),
    ];
    if extra {
        d.push(ser("f", dt("b", "F", "1"), dt("bf", "F", "2")));
        d.push(ser("d2", dt("bf", "D2", "A"), dt("x", "D2", "K")));
    } else {
        nets.remove(2);
        d.push(ser("d2", dt("b", "F", "1"), dt("x", "D2", "K")));
    }
    problem(two_layers(), nets, d)
}

#[test]
fn a_net_fed_through_series_parts_takes_the_lowest_supply_however_long_its_path() {
    for extra in [false, true] {
        let r = solve_dc(&two_feeds(5.0, 3.3, extra)).expect("solves");
        let x = rail_of(&r, "x");
        assert_eq!(
            (x.nominal, x.limit_basis),
            (3.3, 3.3),
            "extra ferrite {extra}"
        );
        assert_eq!(x.measured_from.len(), 1);
        assert_eq!(x.measured_from[0].device, DeviceId("t".into()));
    }
}

#[test]
fn equal_supplies_joined_through_series_parts_are_both_references() {
    for extra in [false, true] {
        let r = solve_dc(&two_feeds(5.0, 5.0, extra)).expect("solves");
        let x = rail_of(&r, "x");
        assert_eq!(
            (x.nominal, x.limit_basis),
            (5.0, 5.0),
            "extra ferrite {extra}"
        );
        let mut by: Vec<_> = x.measured_from.iter().map(|m| m.device.0.clone()).collect();
        by.sort();
        assert_eq!(by, ["s", "t"]);
        assert!(x.worst_drop >= 0.0);
    }
}

/// +5 V with 24 A over a 1 mm ground strip (0.2009 V at the load), and in `form` 1 a −5 V supply written with
/// `pos` on VEE, in `form` 2 the same supply written with `pos` on ground.
fn ground_rise(form: u32) -> DcProblem {
    let nets = vec![
        st(
            "p5",
            0,
            0.0,
            20.0,
            10.0,
            &[("J", "1", 0.0), ("L", "1", 19.0)],
        ),
        st(
            "vee",
            0,
            20.0,
            20.0,
            10.0,
            &[("J", "3", 0.0), ("K", "2", 19.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            1.0,
            &[("J", "2", 0.0), ("L", "2", 19.0), ("K", "1", 10.0)],
        ),
    ];
    let mut d = vec![
        src("s", 5.0, 0.0, dt("p5", "J", "1"), dt("gnd", "J", "2")),
        snk("l", 24.0, dt("p5", "L", "1"), dt("gnd", "L", "2")),
        snk("k", 0.01, dt("gnd", "K", "1"), dt("vee", "K", "2")),
    ];
    match form {
        1 => d.push(src(
            "n",
            -5.0,
            0.0,
            dt("vee", "J", "3"),
            dt("gnd", "J", "2"),
        )),
        _ => d.push(src("n", 5.0, 0.0, dt("gnd", "J", "2"), dt("vee", "J", "3"))),
    }
    lim(problem(two_layers(), nets, d))
}

#[test]
fn a_ground_that_is_also_a_supply_output_keeps_its_return_limit() {
    let expected = 24.0 * 0.017 / (S * 0.001);
    for form in [1, 2] {
        let r = solve_dc(&ground_rise(form)).expect("solves");
        let g = rail_of(&r, "gnd");
        assert_eq!((g.nominal, g.limit_basis), (0.0, 5.0), "form {form}");
        assert!(
            rel(g.worst_drop, expected) < 0.03,
            "form {form}: {} vs {expected}",
            g.worst_drop
        );
        assert!(
            g.measured_from.iter().all(|m| m.role == RailRole::Return),
            "form {form}"
        );
        let v: Vec<_> = r
            .violations
            .iter()
            .filter(|v| v.at.net == key("gnd"))
            .collect();
        assert_eq!(v.len(), 1, "form {form}: {:?}", r.violations);
    }
}

#[test]
fn a_ground_behind_a_diode_is_judged_against_its_source_both_ways() {
    // 12 V; a 0.3 V diode from the load's ground (gl) back to the source's ground; 2 A over 18 mm of 1 mm gl
    let nets = vec![
        st(
            "v",
            0,
            0.0,
            20.0,
            10.0,
            &[("J", "1", 0.0), ("L", "1", 19.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            4.0,
            &[("J", "2", 0.0), ("D", "K", 2.0)],
        ),
        st(
            "gl",
            1,
            10.0,
            20.0,
            1.0,
            &[("D", "A", 0.0), ("L", "2", 19.0)],
        ),
    ];
    let mut pr = problem(
        two_layers(),
        nets,
        vec![
            src("s", 12.0, 0.0, dt("v", "J", "1"), dt("gnd", "J", "2")),
            dev(
                "d",
                DeviceKind::Series {
                    r: 0.0,
                    v_drop: 0.3,
                    a: dt("gl", "D", "A"),
                    b: dt("gnd", "D", "K"),
                },
            ),
            snk("l", 2.0, dt("v", "L", "1"), dt("gl", "L", "2")),
        ],
    );
    pr.limits.max_drop_fraction = Some(0.001);
    let r = solve_dc(&pr).expect("solves");
    let gl = rail_of(&r, "gl");
    let expected = 2.0 * 0.018 / (S * 0.001);
    assert_eq!(gl.limit_basis, 12.0);
    assert!(
        rel(gl.worst_drop, expected) < 0.03,
        "{} vs {expected}",
        gl.worst_drop
    );
    assert_eq!(
        r.violations
            .iter()
            .filter(|v| v.at.net == key("gl"))
            .count(),
        1,
        "{:?}",
        r.violations
    );
}

#[test]
fn an_unloaded_regulator_next_to_a_loaded_one_converges() {
    let nets = vec![
        st(
            "a",
            0,
            0.0,
            20.0,
            4.0,
            &[("J", "1", 0.0), ("U", "I", 10.0), ("V", "I", 19.0)],
        ),
        st(
            "o",
            0,
            10.0,
            20.0,
            4.0,
            &[("U", "O", 0.0), ("L", "1", 19.0)],
        ),
        st("q", 0, 20.0, 20.0, 4.0, &[("V", "O", 0.0)]),
        st(
            "g",
            1,
            0.0,
            20.0,
            30.0,
            &[
                ("J", "2", 0.0),
                ("U", "G", 10.0),
                ("V", "G", 15.0),
                ("L", "2", 19.0),
            ],
        ),
    ];
    let r = solve_dc(&problem(
        two_layers(),
        nets,
        vec![
            src("s", 12.0, 0.01, dt("a", "J", "1"), dt("g", "J", "2")),
            reg(
                "u",
                5.0,
                RegulatorInput::Bias(0.0),
                1e-3,
                dt("a", "U", "I"),
                dt("g", "U", "G"),
                dt("o", "U", "O"),
                dt("g", "U", "G"),
            ),
            reg(
                "w",
                3.3,
                RegulatorInput::Bias(0.0),
                1e-3,
                dt("a", "V", "I"),
                dt("g", "V", "G"),
                dt("q", "V", "O"),
                dt("g", "V", "G"),
            ),
            snk("l", 2.5, dt("o", "L", "1"), dt("g", "L", "2")),
        ],
    ))
    .expect("solves");
    assert!(
        rel(pin(&r, "J", "1").current.abs(), 2.5) < 1e-6,
        "{}",
        pin(&r, "J", "1").current
    );
}

#[test]
fn two_ideal_regulators_on_one_ground_pin_draw_the_power_of_both() {
    // +5 V 1 A and, written as out_pos = ground, −5 V 2 A from 12 V at efficiency 1: (5 + 10) / 12 = 1.25 A
    let nets = vec![
        st(
            "vin",
            0,
            0.0,
            20.0,
            4.0,
            &[("J", "1", 0.0), ("U", "I", 10.0)],
        ),
        st(
            "p5",
            0,
            10.0,
            20.0,
            4.0,
            &[("U", "P", 0.0), ("L1", "1", 19.0)],
        ),
        st(
            "n5",
            0,
            20.0,
            20.0,
            4.0,
            &[("U", "N", 0.0), ("L2", "2", 19.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            30.0,
            20.0,
            &[
                ("J", "2", 0.0),
                ("U", "G", 10.0),
                ("L1", "2", 20.0),
                ("L2", "1", 25.0),
            ],
        ),
    ];
    let e = RegulatorInput::Efficiency(1.0);
    let r = solve_dc(&problem(
        two_layers(),
        nets,
        vec![
            src("s", 12.0, 0.0, dt("vin", "J", "1"), dt("gnd", "J", "2")),
            reg(
                "r1",
                5.0,
                e,
                0.0,
                dt("vin", "U", "I"),
                dt("gnd", "U", "G"),
                dt("p5", "U", "P"),
                dt("gnd", "U", "G"),
            ),
            reg(
                "r2",
                5.0,
                e,
                0.0,
                dt("vin", "U", "I"),
                dt("gnd", "U", "G"),
                dt("gnd", "U", "G"),
                dt("n5", "U", "N"),
            ),
            snk("l1", 1.0, dt("p5", "L1", "1"), dt("gnd", "L1", "2")),
            snk("l2", 2.0, dt("gnd", "L2", "1"), dt("n5", "L2", "2")),
        ],
    ))
    .expect("solves");
    assert!(
        rel(pin(&r, "J", "1").current.abs(), 1.25) < 1e-3,
        "{}",
        pin(&r, "J", "1").current
    );
}

/// +5 V into a 5 A load returning to AGND, a 0.05 Ω ferrite from AGND to the source's GND; with `ldo`, a 1.8 V
/// regulator from 5 V returns into AGND with a 10 mA load.
fn agnd_behind_ferrite(ldo: bool) -> DcProblem {
    let mut nets = vec![
        st(
            "p5",
            0,
            0.0,
            20.0,
            10.0,
            &[("J", "1", 0.0), ("L", "1", 19.0), ("U", "I", 10.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            10.0,
            &[("J", "2", 0.0), ("F", "2", 2.0)],
        ),
        st(
            "agnd",
            1,
            20.0,
            20.0,
            1.0,
            &[
                ("F", "1", 0.0),
                ("U", "G", 10.0),
                ("L", "2", 19.0),
                ("K", "2", 15.0),
            ],
        ),
    ];
    let mut d = vec![
        src("s", 5.0, 0.0, dt("p5", "J", "1"), dt("gnd", "J", "2")),
        dev(
            "f",
            DeviceKind::Series {
                r: 0.05,
                v_drop: 0.0,
                a: dt("agnd", "F", "1"),
                b: dt("gnd", "F", "2"),
            },
        ),
        snk("l", 5.0, dt("p5", "L", "1"), dt("agnd", "L", "2")),
    ];
    if ldo {
        nets.push(st(
            "v18",
            0,
            30.0,
            20.0,
            2.0,
            &[("U", "O", 10.0), ("K", "1", 15.0)],
        ));
        d.push(reg(
            "u",
            1.8,
            RegulatorInput::Bias(0.0),
            0.0,
            dt("p5", "U", "I"),
            dt("agnd", "U", "G"),
            dt("v18", "U", "O"),
            dt("agnd", "U", "G"),
        ));
        d.push(snk("k", 0.01, dt("v18", "K", "1"), dt("agnd", "K", "2")));
    }
    lim(problem(two_layers(), nets, d))
}

#[test]
fn a_ground_behind_a_ferrite_keeps_its_supply_limit_when_a_regulator_returns_into_it() {
    let (a, b) = (
        solve_dc(&agnd_behind_ferrite(false)).expect("solves"),
        solve_dc(&agnd_behind_ferrite(true)).expect("solves"),
    );
    for (r, what) in [(&a, "without regulator"), (&b, "with regulator")] {
        let g = rail_of(r, "agnd");
        // 5 A through 0.05 Ω plus the strip: over 5 % of 5 V
        assert!(g.worst_drop > 0.25, "{what}: {}", g.worst_drop);
        assert_eq!(g.limit_basis, 5.0, "{what}");
        assert_eq!(g.measured_from[0].device, DeviceId("s".into()), "{what}");
        let v: Vec<_> = r
            .violations
            .iter()
            .filter(|v| v.at.net == key("agnd"))
            .collect();
        assert_eq!(v.len(), 1, "{what}: {:?}", r.violations);
        assert!(v[0].value > 0.05, "{what}: {}", v[0].value);
    }
    assert!(
        rel(
            rail_of(&a, "agnd").worst_drop,
            rail_of(&b, "agnd").worst_drop
        ) < 0.01
    );
}

#[test]
fn a_shared_ground_judges_each_returning_supply_against_its_own_voltage() {
    // 12 V with 1 A and 1.8 V with 10 mA return over one 1 mm ground strip; the 12 V return carries the drop
    let nets = vec![
        st("a", 0, 0.0, 20.0, 4.0, &[("J", "1", 0.0), ("L", "1", 19.0)]),
        st(
            "b",
            0,
            10.0,
            20.0,
            4.0,
            &[("K", "1", 0.0), ("M", "1", 19.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            1.0,
            &[
                ("J", "2", 0.0),
                ("K", "2", 1.0),
                ("L", "2", 19.0),
                ("M", "2", 18.0),
            ],
        ),
    ];
    let mut pr = problem(
        two_layers(),
        nets,
        vec![
            src("s", 12.0, 0.0, dt("a", "J", "1"), dt("gnd", "J", "2")),
            src("t", 1.8, 0.0, dt("b", "K", "1"), dt("gnd", "K", "2")),
            snk("l", 1.0, dt("a", "L", "1"), dt("gnd", "L", "2")),
            snk("m", 0.01, dt("b", "M", "1"), dt("gnd", "M", "2")),
        ],
    );
    pr.limits.max_drop_fraction = Some(0.003);
    let r = solve_dc(&pr).expect("solves");
    let g = rail_of(&r, "gnd");
    // 9.3 mV from either pin; 0.08 % of 12 V, 0.5 % of 1.8 V: the 1.8 V supply decides
    assert_eq!(g.limit_basis, 1.8);
    assert_eq!(g.measured_from.len(), 1);
    assert_eq!(g.measured_from[0].device, DeviceId("t".into()));
    assert_eq!(
        r.violations
            .iter()
            .filter(|v| v.at.net == key("gnd"))
            .count(),
        1,
        "{:?}",
        r.violations
    );
}

#[test]
fn two_supplies_joined_by_a_diode_do_not_judge_each_other() {
    // 5 V and 3.3 V, an ideal 0.3 V diode from 5 V into the 3.3 V rail (it is reverse biased by 1.4 V in its own
    // terms, so it carries no current); neither rail drops
    let nets = vec![
        st("a", 0, 0.0, 20.0, 4.0, &[("J", "1", 0.0), ("D", "A", 19.0)]),
        st(
            "b",
            0,
            10.0,
            20.0,
            4.0,
            &[("K", "1", 0.0), ("D", "K", 19.0), ("L", "1", 10.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            20.0,
            &[("J", "2", 0.0), ("K", "2", 1.0), ("L", "2", 10.0)],
        ),
    ];
    let r = solve_dc(&lim(problem(
        two_layers(),
        nets,
        vec![
            src("s", 5.0, 0.0, dt("a", "J", "1"), dt("gnd", "J", "2")),
            src("t", 3.3, 0.0, dt("b", "K", "1"), dt("gnd", "K", "2")),
            dev(
                "d",
                DeviceKind::Resistor {
                    r: 1e3,
                    a: dt("a", "D", "A"),
                    b: dt("b", "D", "K"),
                },
            ),
            snk("l", 0.1, dt("b", "L", "1"), dt("gnd", "L", "2")),
        ],
    )))
    .expect("solves");
    assert_eq!(
        (rail_of(&r, "a").limit_basis, rail_of(&r, "b").limit_basis),
        (5.0, 3.3)
    );
    assert!(r.violations.is_empty(), "{:?}", r.violations);
}

/// +5 V (J, from lo) and −5 V (U, from top) both fix hi; a series part with `v_drop` from hi (pad F, 17 mm of copper from U)
/// to x, and 1 A from top through a load into x, back through the part, along hi and through the −5 V supply.
fn both_polarities_behind_a_part(v_drop: f64) -> DcProblem {
    let nets = vec![
        st(
            "hi",
            0,
            0.0,
            20.0,
            2.0,
            &[("F", "1", 0.0), ("J", "1", 18.0), ("U", "1", 19.0)],
        ),
        net(
            "lo",
            1,
            vec![rect(18.0, 0.0, 19.0, 2.0)],
            vec![pad("J", "2", 1, rect(18.0, 0.0, 19.0, 2.0))],
        ),
        net(
            "top",
            1,
            vec![rect(0.0, 5.0, 20.0, 25.0)],
            vec![
                pad("U", "2", 1, rect(19.0, 5.0, 20.0, 25.0)),
                pad("K", "2", 1, rect(0.0, 5.0, 1.0, 25.0)),
            ],
        ),
        net(
            "x",
            0,
            vec![rect(0.0, 5.0, 1.0, 7.0)],
            vec![
                pad("F", "2", 0, rect(0.0, 5.0, 1.0, 7.0)),
                pad("K", "1", 0, rect(0.0, 5.0, 1.0, 7.0)),
            ],
        ),
    ];
    let mut pr = problem(
        two_layers(),
        nets,
        vec![
            src("pos", 5.0, 0.0, dt("hi", "J", "1"), dt("lo", "J", "2")),
            src("neg", -5.0, 0.0, dt("hi", "U", "1"), dt("top", "U", "2")),
            dev(
                "f",
                DeviceKind::Series {
                    r: 0.0,
                    v_drop,
                    a: dt("hi", "F", "1"),
                    b: dt("x", "F", "2"),
                },
            ),
            snk("k", 1.0, dt("top", "K", "2"), dt("x", "K", "1")),
        ],
    );
    pr.limits.max_drop_fraction = Some(0.00085);
    pr
}

#[test]
fn behind_a_part_each_supply_of_a_net_keeps_its_own_signed_nominal() {
    // the 17 mm of hi between the pads lift F 4.2 mV above U, which shortens the −5 V supply's view of x by that much and lengthens
    // the +5 V supply's
    let delta = 1.0 * 0.017 / (S * 0.002);
    // v_drop 0.3: x is 4.7 V from +5 V and −5.3 V from −5 V; +5 V decides and sees no shortfall
    let r = solve_dc(&both_polarities_behind_a_part(0.3)).expect("solves");
    let x = rail_of(&r, "x");
    assert!(rel(x.limit_basis, 4.7) < 1e-12, "{}", x.limit_basis);
    let by: Vec<_> = x.measured_from.iter().map(|m| m.device.0.clone()).collect();
    assert_eq!(by, ["pos"]);
    assert!(x.worst_drop < 1e-6, "{}", x.worst_drop);
    assert!(
        r.violations.iter().all(|v| v.at.net != key("x")),
        "{:?}",
        r.violations
    );
    // v_drop −0.3: x is 5.3 V from +5 V and −4.7 V from −5 V; −5 V decides: 4.2 mV is 0.089 % of 4.7 V (and 0.079 % of 5.3 V)
    let r = solve_dc(&both_polarities_behind_a_part(-0.3)).expect("solves");
    let x = rail_of(&r, "x");
    assert!(rel(x.limit_basis, 4.7) < 1e-12, "{}", x.limit_basis);
    let by: Vec<_> = x.measured_from.iter().map(|m| m.device.0.clone()).collect();
    assert_eq!(by, ["neg"]);
    assert!(
        rel(x.worst_drop, delta) < 0.03,
        "{} vs {delta}",
        x.worst_drop
    );
    assert_eq!(
        r.violations.iter().filter(|v| v.at.net == key("x")).count(),
        1,
        "{:?}",
        r.violations
    );
}

/// +5 V, 1 A into AGND behind a 0.05 Ω ferrite to GND; with `ldo`, a 1.2 V regulator from 5 V on AGND with 10 mA
/// back into AGND.
fn ldo_on_agnd(ldo: bool) -> DcProblem {
    let mut nets = vec![
        st(
            "p5",
            0,
            0.0,
            20.0,
            10.0,
            &[("J", "1", 0.0), ("L", "1", 19.0), ("U", "I", 10.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            10.0,
            &[("J", "2", 0.0), ("F", "2", 19.0)],
        ),
        st(
            "agnd",
            1,
            20.0,
            20.0,
            10.0,
            &[
                ("F", "1", 0.0),
                ("L", "2", 10.0),
                ("U", "G", 12.0),
                ("K", "2", 19.0),
            ],
        ),
    ];
    let mut d = vec![
        src("s", 5.0, 0.0, dt("p5", "J", "1"), dt("gnd", "J", "2")),
        snk("l", 1.0, dt("p5", "L", "1"), dt("agnd", "L", "2")),
        dev(
            "f",
            DeviceKind::Series {
                r: 0.05,
                v_drop: 0.0,
                a: dt("agnd", "F", "1"),
                b: dt("gnd", "F", "2"),
            },
        ),
    ];
    if ldo {
        nets.push(st(
            "p12",
            0,
            20.0,
            20.0,
            10.0,
            &[("U", "O", 0.0), ("K", "1", 19.0)],
        ));
        d.push(reg(
            "u",
            1.2,
            RegulatorInput::Bias(0.0),
            0.0,
            dt("p5", "U", "I"),
            dt("agnd", "U", "G"),
            dt("p12", "U", "O"),
            dt("agnd", "U", "G"),
        ));
        d.push(snk("k", 0.01, dt("p12", "K", "1"), dt("agnd", "K", "2")));
    }
    lim(problem(two_layers(), nets, d))
}

#[test]
fn a_regulator_on_a_ground_behind_a_ferrite_puts_no_limit_on_the_main_ground() {
    for ldo in [false, true] {
        let r = solve_dc(&ldo_on_agnd(ldo)).expect("solves");
        // nothing of the regulator returns into GND: GND stays judged against 5 V only, and 1 A in 0.05 Ω is 1 %
        let g = rail_of(&r, "gnd");
        assert_eq!(g.limit_basis, 5.0, "ldo {ldo}");
        assert!(
            g.measured_from
                .iter()
                .all(|m| m.device == DeviceId("s".into())),
            "ldo {ldo}"
        );
        let a = rail_of(&r, "agnd");
        assert_eq!(a.limit_basis, 5.0, "ldo {ldo}");
        assert!(
            rel(a.worst_drop, 0.0513) < 0.02,
            "ldo {ldo}: {}",
            a.worst_drop
        );
        assert!(r.violations.is_empty(), "ldo {ldo}: {:?}", r.violations);
    }
}

#[test]
fn a_ground_reached_through_two_parts_side_by_side_is_judged_alike_whatever_else_is_on_the_board() {
    for (d1, d2) in [(0.3, 0.3), (0.3, 0.31), (0.3, 0.0)] {
        let mut seen = Vec::new();
        for extra in [0usize, 20] {
            let mut nets = vec![
                st(
                    "p",
                    0,
                    0.0,
                    20.0,
                    10.0,
                    &[("J", "1", 0.0), ("L", "1", 19.0)],
                ),
                st(
                    "gin",
                    1,
                    0.0,
                    20.0,
                    10.0,
                    &[("J", "2", 0.0), ("D", "2", 18.0), ("E", "2", 19.0)],
                ),
                st(
                    "gnd",
                    1,
                    20.0,
                    20.0,
                    10.0,
                    &[("D", "1", 0.0), ("E", "1", 1.0), ("L", "2", 19.0)],
                ),
            ];
            let d = vec![
                src("s", 12.0, 0.0, dt("p", "J", "1"), dt("gin", "J", "2")),
                snk("l", 1.0, dt("p", "L", "1"), dt("gnd", "L", "2")),
                dev(
                    "d1",
                    DeviceKind::Series {
                        r: 0.05,
                        v_drop: d1,
                        a: dt("gnd", "D", "1"),
                        b: dt("gin", "D", "2"),
                    },
                ),
                dev(
                    "d2",
                    DeviceKind::Series {
                        r: 0.05,
                        v_drop: d2,
                        a: dt("gnd", "E", "1"),
                        b: dt("gin", "E", "2"),
                    },
                ),
            ];
            for i in 0..extra {
                let k = format!("x{i}");
                nets.push(st(
                    &k,
                    0,
                    40.0 + 3.0 * i as f64,
                    5.0,
                    2.0,
                    &[("X", &format!("{i}"), 0.0)],
                ));
            }
            let r = solve_dc(&lim(problem(two_layers(), nets, d))).expect("solves");
            // the source's own ground: only the copper between its pin and the parts
            let gin = rail_of(&r, "gin");
            assert!(
                gin.worst_drop < 0.001,
                "{d1} {d2} extra {extra}: {}",
                gin.worst_drop
            );
            assert_eq!(gin.measured_from.len(), 1);
            assert!(
                r.violations.iter().all(|v| v.at.net != key("gin")),
                "{:?}",
                r.violations
            );
            let g = rail_of(&r, "gnd");
            seen.push((g.worst_drop, g.measured_from.len(), r.violations.len()));
        }
        assert_eq!(seen[0].1, seen[1].1, "{d1} {d2}");
        assert_eq!(seen[0].2, seen[1].2, "{d1} {d2}");
        assert!(rel(seen[0].0, seen[1].0) < 1e-9, "{d1} {d2}: {seen:?}");
    }
}

#[test]
fn a_ground_behind_a_ferrite_with_a_negative_supply_on_it_reads_alike_however_the_supply_is_written(
) {
    // form 0: +5 V only; form 1: −5 V written pos = VEE, neg = AGND; form 2: the same supply as 5 V, pos = AGND
    for form in 0..3 {
        let nets = vec![
            st(
                "p5",
                0,
                0.0,
                20.0,
                10.0,
                &[("J", "1", 0.0), ("L", "1", 19.0)],
            ),
            st(
                "vee",
                0,
                20.0,
                20.0,
                10.0,
                &[("N", "2", 0.0), ("K", "2", 19.0)],
            ),
            st(
                "gnd",
                1,
                0.0,
                20.0,
                10.0,
                &[("J", "2", 0.0), ("F", "2", 19.0)],
            ),
            st(
                "agnd",
                1,
                20.0,
                20.0,
                10.0,
                &[
                    ("F", "1", 0.0),
                    ("L", "2", 10.0),
                    ("N", "1", 12.0),
                    ("K", "1", 19.0),
                ],
            ),
        ];
        let mut d = vec![
            src("s", 5.0, 0.0, dt("p5", "J", "1"), dt("gnd", "J", "2")),
            snk("l", 5.0, dt("p5", "L", "1"), dt("agnd", "L", "2")),
            dev(
                "f",
                DeviceKind::Series {
                    r: 0.05,
                    v_drop: 0.0,
                    a: dt("agnd", "F", "1"),
                    b: dt("gnd", "F", "2"),
                },
            ),
        ];
        if form == 1 {
            d.push(src(
                "n",
                -5.0,
                0.0,
                dt("vee", "N", "2"),
                dt("agnd", "N", "1"),
            ));
        }
        if form == 2 {
            d.push(src(
                "n",
                5.0,
                0.0,
                dt("agnd", "N", "1"),
                dt("vee", "N", "2"),
            ));
        }
        if form > 0 {
            d.push(snk("k", 0.01, dt("agnd", "K", "1"), dt("vee", "K", "2")));
        }
        let r = solve_dc(&lim(problem(two_layers(), nets, d))).expect("solves");
        // AGND is 0.257 V from the 5 V supply's ground: 5.1 % in every form; GND has only its own copper
        let a = rail_of(&r, "agnd");
        assert!(
            rel(a.worst_drop, 0.2567) < 0.01,
            "form {form}: {}",
            a.worst_drop
        );
        let on: Vec<_> = r.violations.iter().map(|v| v.at.net.0.clone()).collect();
        assert_eq!(on, ["agnd"], "form {form}");
        let g = rail_of(&r, "gnd");
        assert_eq!((g.nominal, g.limit_basis), (0.0, 5.0), "form {form}");
        assert!(g.worst_drop < 0.01, "form {form}: {}", g.worst_drop);
    }
}

#[test]
fn a_rail_behind_a_fuse_that_another_supply_stands_on_keeps_its_own_limit() {
    // 48 V, a 0.01 Ω fuse to f, 5 A from f to ground; a 12 V supply stacked on f with 0.1 A from hi to f
    let nets = vec![
        st(
            "p48",
            0,
            0.0,
            20.0,
            10.0,
            &[("J", "1", 0.0), ("F", "1", 19.0)],
        ),
        st(
            "f",
            0,
            20.0,
            20.0,
            10.0,
            &[
                ("F", "2", 0.0),
                ("T", "2", 1.0),
                ("L", "1", 19.0),
                ("M", "2", 10.0),
            ],
        ),
        st(
            "hi",
            0,
            40.0,
            20.0,
            10.0,
            &[("T", "1", 0.0), ("M", "1", 19.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            10.0,
            &[("J", "2", 0.0), ("L", "2", 19.0)],
        ),
    ];
    let mut pr = problem(
        two_layers(),
        nets,
        vec![
            src("s", 48.0, 0.0, dt("p48", "J", "1"), dt("gnd", "J", "2")),
            dev(
                "fuse",
                DeviceKind::Series {
                    r: 0.01,
                    v_drop: 0.0,
                    a: dt("p48", "F", "1"),
                    b: dt("f", "F", "2"),
                },
            ),
            snk("l", 5.0, dt("f", "L", "1"), dt("gnd", "L", "2")),
            src("t", 12.0, 0.0, dt("hi", "T", "1"), dt("f", "T", "2")),
            snk("m", 0.1, dt("hi", "M", "1"), dt("f", "M", "2")),
        ],
    );
    pr.limits.max_drop_fraction = Some(0.001);
    let r = solve_dc(&pr).expect("solves");
    // the fuse drops 0.05 V: 0.1 % of 48 V; f is judged as 48 V's output behind the fuse as well as 12 V's return,
    // where the 5 A along f moves it about 4 mV (0.03 %)
    let f = rail_of(&r, "f");
    assert!(f.worst_drop > 0.05, "{}", f.worst_drop);
    assert_eq!((f.limit_basis, f.nominal), (48.0, 48.0));
    assert_eq!(
        r.violations.iter().filter(|v| v.at.net == key("f")).count(),
        1,
        "{:?}",
        r.violations
    );
}

/// Net `p`: a 20 × 4 mm strip on top from the source pin at x 0–1 to a through-hole pad of the load at x 18–20,
/// which also has a land on the bottom; a 1 mm barrel with 25 µm plating at (19, 2). The load's lead is soldered on
/// `soldered`; 2 A.
fn through_hole_load(soldered: Option<u32>) -> DcResult {
    let holed = |x0: f64, x1: f64| {
        let mut q = rect(x0, 0.0, x1, 4.0);
        q.holes.push(circ(19.0, 2.0, 0.5));
        q
    };
    let mut lead = pad("L", "1", 0, holed(18.0, 20.0));
    lead.contacts.push(LayerContact {
        layer: LayerIndex(1),
        poly: holed(18.0, 20.0),
    });
    lead.soldered = soldered.map(LayerIndex);
    let mut hot = net(
        "p",
        0,
        vec![holed(0.0, 20.0)],
        vec![pad("J", "1", 0, rect(0.0, 0.0, 1.0, 4.0)), lead],
    );
    hot.areas.push(LayerCopper {
        layer: LayerIndex(1),
        polys: vec![holed(18.0, 20.0)],
    });
    hot.barrels.push(Barrel {
        id: "pad:L.1".into(),
        at: p(19.0, 2.0),
        drill_m: 1.0 * MM,
        plating_m: 25e-6,
        from: LayerIndex(0),
        to: LayerIndex(1),
    });
    let gnd = st(
        "gnd",
        1,
        10.0,
        20.0,
        4.0,
        &[("J", "2", 0.0), ("L", "2", 19.0)],
    );
    solve_dc(&problem(
        two_layers(),
        vec![hot, gnd],
        vec![
            src("s", 5.0, 0.0, dt("p", "J", "1"), dt("gnd", "J", "2")),
            snk("l", 2.0, dt("p", "L", "1"), dt("gnd", "L", "2")),
        ],
    ))
    .expect("solves")
}

#[test]
fn a_lead_soldered_on_the_far_side_takes_its_current_through_the_pad_plating() {
    // wall 1.6 mm long, π (0.5² − 0.475²) mm² in cross-section: R = 1.6e-3 / (5.8e7 · 7.658e-8) = 0.3602 mΩ
    let area = std::f64::consts::PI * (0.5f64.powi(2) - 0.475f64.powi(2)) * MM * MM;
    let r_wall = 1.6 * MM / (5.8e7 * area);
    let r = through_hole_load(Some(1));
    let b = r
        .barrels
        .iter()
        .find(|b| b.id == "pad:L.1")
        .expect("barrel");
    // the whole 2 A goes down the plating, from top (from) to bottom (to): positive
    assert!(rel(b.current, 2.0) < 1e-6, "{}", b.current);
    assert!(
        rel(b.voltage_drop, 2.0 * r_wall) < 1e-6,
        "{} vs {}",
        b.voltage_drop,
        2.0 * r_wall
    );
    assert!(r
        .assumptions
        .iter()
        .all(|a| a.code != Assumption::PAD_PLATING_NOT_CHECKED));
    // the load sees the plating's 0.72 mV more than with its lead on top
    let top = through_hole_load(Some(0));
    let extra = pin(&top, "L", "1").voltage - pin(&r, "L", "1").voltage;
    assert!(
        rel(extra, 2.0 * r_wall) < 1e-3,
        "{extra} vs {}",
        2.0 * r_wall
    );
    // soldered on top, the bottom land carries nothing
    let b = top
        .barrels
        .iter()
        .find(|b| b.id == "pad:L.1")
        .expect("barrel");
    assert!(b.current < 1e-9, "{}", b.current);
}

#[test]
fn a_through_hole_pad_without_its_soldered_layer_is_held_at_one_potential_and_says_so() {
    for soldered in [None, Some(3)] {
        let r = through_hole_load(soldered);
        let a: Vec<_> = r
            .assumptions
            .iter()
            .filter(|a| a.code == Assumption::PAD_PLATING_NOT_CHECKED)
            .collect();
        assert_eq!(a.len(), 1, "{soldered:?}: {:?}", r.assumptions);
        assert!(a[0].detail.contains("L.1"), "{}", a[0].detail);
        // both lands are one node: the plating carries nothing
        let b = r
            .barrels
            .iter()
            .find(|b| b.id == "pad:L.1")
            .expect("barrel");
        assert!(b.current < 1e-9, "{soldered:?}: {}", b.current);
    }
}

/// 12 V and 5 V on GND, a 0.05 Ω ferrite to AGND, a 1 mΩ link to PGND; 5 A from 5 V into PGND, so it passes AGND.
/// With `ldo`, a 3.3 V regulator from 12 V returns into AGND; with `direct`, also 1 mA from 5 V straight into AGND.
fn ground_chain(ldo: bool, direct: bool) -> DcResult {
    let sr = |id: &str, r: f64, a, b| {
        dev(
            id,
            DeviceKind::Series {
                r,
                v_drop: 0.0,
                a,
                b,
            },
        )
    };
    let nets = vec![
        st(
            "p12",
            0,
            0.0,
            60.0,
            10.0,
            &[("V", "1", 0.0), ("L", "9", 5.0), ("U", "I", 50.0)],
        ),
        st(
            "p5",
            0,
            0.0,
            20.0,
            10.0,
            &[("J", "1", 0.0), ("L", "1", 19.0), ("D", "1", 15.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            10.0,
            &[
                ("V", "2", 0.0),
                ("J", "2", 1.0),
                ("L", "8", 5.0),
                ("F", "2", 19.0),
            ],
        ),
        st(
            "agnd",
            1,
            20.0,
            20.0,
            10.0,
            &[
                ("F", "1", 0.0),
                ("T", "2", 10.0),
                ("U", "G", 12.0),
                ("D", "2", 15.0),
                ("K", "2", 19.0),
            ],
        ),
        st(
            "pgnd",
            1,
            40.0,
            20.0,
            10.0,
            &[("T", "1", 0.0), ("L", "2", 19.0)],
        ),
        st(
            "p33",
            0,
            20.0,
            20.0,
            10.0,
            &[("U", "O", 0.0), ("K", "1", 19.0)],
        ),
    ];
    let mut d = vec![
        src("v", 12.0, 0.0, dt("p12", "V", "1"), dt("gnd", "V", "2")),
        src("s", 5.0, 0.0, dt("p5", "J", "1"), dt("gnd", "J", "2")),
        snk("l", 5.0, dt("p5", "L", "1"), dt("pgnd", "L", "2")),
        snk("m", 0.01, dt("p12", "L", "9"), dt("gnd", "L", "8")),
        sr("f", 0.05, dt("agnd", "F", "1"), dt("gnd", "F", "2")),
        sr("t", 0.001, dt("pgnd", "T", "1"), dt("agnd", "T", "2")),
    ];
    if ldo {
        d.push(reg(
            "u",
            3.3,
            RegulatorInput::Bias(0.0),
            0.0,
            dt("p12", "U", "I"),
            dt("agnd", "U", "G"),
            dt("p33", "U", "O"),
            dt("agnd", "U", "G"),
        ));
        d.push(snk("k", 0.01, dt("p33", "K", "1"), dt("agnd", "K", "2")));
    }
    if direct {
        d.push(snk("e", 0.001, dt("p5", "D", "1"), dt("agnd", "D", "2")));
    }
    solve_dc(&lim(problem(two_layers(), nets, d))).expect("solves")
}

#[test]
fn a_ground_the_load_current_passes_on_its_way_keeps_that_supply_s_limit() {
    for (ldo, direct) in [(false, false), (true, false), (true, true)] {
        let r = ground_chain(ldo, direct);
        // AGND 0.257 V and PGND 0.266 V from the 5 V supply's ground: 5.1 % and 5.3 % of 5 V in every form
        for (n, drop) in [("agnd", 0.2567), ("pgnd", 0.2661)] {
            let g = rail_of(&r, n);
            assert_eq!(g.limit_basis, 5.0, "{n} ldo {ldo} direct {direct}");
            assert!(
                rel(g.worst_drop, drop) < 0.01,
                "{n} ldo {ldo} direct {direct}: {}",
                g.worst_drop
            );
        }
        let mut on: Vec<_> = r.violations.iter().map(|v| v.at.net.0.clone()).collect();
        on.sort();
        assert_eq!(on, ["agnd", "pgnd"], "ldo {ldo} direct {direct}");
    }
}

#[test]
fn a_rail_the_load_current_passes_on_its_way_keeps_that_supply_s_limit() {
    // 48 V through 0.5 Ω to mid, through 1 mΩ to load, 5 A from load to ground; a floating 12 V stands on mid
    for floating in [false, true] {
        let sr = |id: &str, r: f64, a, b| {
            dev(
                id,
                DeviceKind::Series {
                    r,
                    v_drop: 0.0,
                    a,
                    b,
                },
            )
        };
        let mut nets = vec![
            st(
                "p48",
                0,
                0.0,
                20.0,
                10.0,
                &[("J", "1", 0.0), ("A", "1", 19.0)],
            ),
            st(
                "mid",
                0,
                20.0,
                20.0,
                10.0,
                &[
                    ("A", "2", 0.0),
                    ("B", "1", 19.0),
                    ("Q", "2", 10.0),
                    ("M", "2", 14.0),
                ],
            ),
            st(
                "load",
                0,
                40.0,
                20.0,
                10.0,
                &[("B", "2", 0.0), ("L", "1", 19.0)],
            ),
            st(
                "gnd",
                1,
                0.0,
                20.0,
                10.0,
                &[("J", "2", 0.0), ("L", "2", 19.0)],
            ),
        ];
        let mut d = vec![
            src("s", 48.0, 0.0, dt("p48", "J", "1"), dt("gnd", "J", "2")),
            snk("l", 5.0, dt("load", "L", "1"), dt("gnd", "L", "2")),
            sr("a", 0.5, dt("p48", "A", "1"), dt("mid", "A", "2")),
            sr("b", 0.001, dt("mid", "B", "1"), dt("load", "B", "2")),
        ];
        if floating {
            nets.push(st(
                "vf",
                0,
                60.0,
                20.0,
                10.0,
                &[("Q", "1", 0.0), ("M", "1", 19.0)],
            ));
            d.push(src("q", 12.0, 0.0, dt("vf", "Q", "1"), dt("mid", "Q", "2")));
            d.push(snk("m", 0.01, dt("vf", "M", "1"), dt("mid", "M", "2")));
        } else {
            nets[1] = st(
                "mid",
                0,
                20.0,
                20.0,
                10.0,
                &[("A", "2", 0.0), ("B", "1", 19.0)],
            );
        }
        let r = solve_dc(&lim(problem(two_layers(), nets, d))).expect("solves");
        // 2.5 V across the 0.5 Ω: 5.2 % of 48 V on mid and on load
        for n in ["mid", "load"] {
            let g = rail_of(&r, n);
            assert_eq!(
                (g.nominal, g.limit_basis),
                (48.0, 48.0),
                "{n} floating {floating}"
            );
            assert!(
                g.worst_drop > 2.5,
                "{n} floating {floating}: {}",
                g.worst_drop
            );
        }
        let mut on: Vec<_> = r.violations.iter().map(|v| v.at.net.0.clone()).collect();
        on.sort();
        assert_eq!(on, ["load", "mid"], "floating {floating}");
    }
}

#[test]
fn a_ground_on_a_longer_path_the_current_also_takes_keeps_that_supply_s_limit() {
    // GND–0.5 Ω–PGND directly and GND–0.05 Ω–AGND–1 mΩ–PGND; 6 A from 5 V into PGND, most of it through AGND
    for ldo in [false, true] {
        let sr = |id: &str, r: f64, a, b| {
            dev(
                id,
                DeviceKind::Series {
                    r,
                    v_drop: 0.0,
                    a,
                    b,
                },
            )
        };
        let nets = vec![
            st(
                "p12",
                0,
                0.0,
                60.0,
                10.0,
                &[("V", "1", 0.0), ("L", "9", 5.0), ("U", "I", 50.0)],
            ),
            st(
                "p5",
                0,
                0.0,
                20.0,
                10.0,
                &[("J", "1", 0.0), ("L", "1", 19.0)],
            ),
            st(
                "gnd",
                1,
                0.0,
                20.0,
                10.0,
                &[
                    ("V", "2", 0.0),
                    ("J", "2", 1.0),
                    ("L", "8", 5.0),
                    ("G", "2", 12.0),
                    ("F", "2", 19.0),
                ],
            ),
            st(
                "agnd",
                1,
                20.0,
                20.0,
                10.0,
                &[
                    ("F", "1", 0.0),
                    ("T", "2", 10.0),
                    ("U", "G", 12.0),
                    ("K", "2", 19.0),
                ],
            ),
            st(
                "pgnd",
                1,
                40.0,
                20.0,
                10.0,
                &[("T", "1", 0.0), ("G", "1", 10.0), ("L", "2", 19.0)],
            ),
            st(
                "p33",
                0,
                20.0,
                20.0,
                10.0,
                &[("U", "O", 0.0), ("K", "1", 19.0)],
            ),
        ];
        let mut d = vec![
            src("v", 12.0, 0.0, dt("p12", "V", "1"), dt("gnd", "V", "2")),
            src("s", 5.0, 0.0, dt("p5", "J", "1"), dt("gnd", "J", "2")),
            snk("l", 6.0, dt("p5", "L", "1"), dt("pgnd", "L", "2")),
            snk("m", 0.01, dt("p12", "L", "9"), dt("gnd", "L", "8")),
            sr("f", 0.05, dt("agnd", "F", "1"), dt("gnd", "F", "2")),
            sr("t", 0.001, dt("pgnd", "T", "1"), dt("agnd", "T", "2")),
            sr("g", 0.5, dt("pgnd", "G", "1"), dt("gnd", "G", "2")),
        ];
        if ldo {
            d.push(reg(
                "u",
                3.3,
                RegulatorInput::Bias(0.0),
                0.0,
                dt("p12", "U", "I"),
                dt("agnd", "U", "G"),
                dt("p33", "U", "O"),
                dt("agnd", "U", "G"),
            ));
            d.push(snk("k", 0.01, dt("p33", "K", "1"), dt("agnd", "K", "2")));
        }
        let r = solve_dc(&lim(problem(two_layers(), nets, d))).expect("solves");
        let a = rail_of(&r, "agnd");
        assert_eq!(a.limit_basis, 5.0, "ldo {ldo}");
        assert!(
            rel(a.worst_drop, 0.2785) < 0.01,
            "ldo {ldo}: {}",
            a.worst_drop
        );
        let mut on: Vec<_> = r.violations.iter().map(|v| v.at.net.0.clone()).collect();
        on.sort();
        assert_eq!(on, ["agnd", "pgnd"], "ldo {ldo}");
    }
}

#[test]
fn a_virtual_ground_between_two_parts_settles_and_keeps_each_end_in_its_own_role() {
    // 10 V, 10 Ω p10–mid and 10 Ω mid–gnd, a floating 3.3 V on mid, 20 mA across each part
    let sr = |id: &str, r: f64, a, b| {
        dev(
            id,
            DeviceKind::Series {
                r,
                v_drop: 0.0,
                a,
                b,
            },
        )
    };
    let nets = vec![
        st(
            "p10",
            0,
            0.0,
            20.0,
            10.0,
            &[("J", "1", 0.0), ("A", "1", 10.0), ("L", "1", 19.0)],
        ),
        st(
            "mid",
            0,
            20.0,
            20.0,
            10.0,
            &[
                ("A", "2", 0.0),
                ("B", "1", 5.0),
                ("L", "2", 10.0),
                ("M", "1", 12.0),
                ("Q", "2", 15.0),
                ("N", "2", 19.0),
            ],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            10.0,
            &[("J", "2", 0.0), ("B", "2", 10.0), ("M", "2", 19.0)],
        ),
        st(
            "vf",
            0,
            60.0,
            20.0,
            10.0,
            &[("Q", "1", 0.0), ("N", "1", 19.0)],
        ),
    ];
    let d = vec![
        src("s", 10.0, 0.0, dt("p10", "J", "1"), dt("gnd", "J", "2")),
        src("q", 3.3, 0.0, dt("vf", "Q", "1"), dt("mid", "Q", "2")),
        snk("n", 0.01, dt("vf", "N", "1"), dt("mid", "N", "2")),
        sr("a", 10.0, dt("p10", "A", "1"), dt("mid", "A", "2")),
        sr("b", 10.0, dt("mid", "B", "1"), dt("gnd", "B", "2")),
        snk("l", 0.02, dt("p10", "L", "1"), dt("mid", "L", "2")),
        snk("m", 0.02, dt("mid", "M", "1"), dt("gnd", "M", "2")),
    ];
    let r = solve_dc(&lim(problem(two_layers(), nets, d))).expect("solves");
    let (p, g) = (rail_of(&r, "p10"), rail_of(&r, "gnd"));
    assert_eq!((p.nominal, p.limit_basis), (10.0, 10.0));
    assert!(p.measured_from.iter().all(|m| m.role == RailRole::Output));
    assert_eq!((g.nominal, g.limit_basis), (0.0, 10.0));
    assert!(g.measured_from.iter().all(|m| m.role == RailRole::Return));
    // only the virtual ground itself, half-way down the 10 V supply, is out of its limit
    let on: Vec<_> = r.violations.iter().map(|v| v.at.net.0.clone()).collect();
    assert_eq!(on, ["mid"]);
}

#[test]
fn a_ring_of_grounds_gives_a_regulator_s_limit_only_to_the_grounds_its_current_takes() {
    // GND–0.05 Ω–AGND–1 mΩ–PGND and GND–0.5 Ω–PGND closing a ring; a 3.3 V regulator on AGND with its 10 mA load
    // returning into PGND, so its current goes AGND–PGND and hardly through GND (0.2 %); 4 A from 5 V into PGND
    let sr = |id: &str, r: f64, a, b| {
        dev(
            id,
            DeviceKind::Series {
                r,
                v_drop: 0.0,
                a,
                b,
            },
        )
    };
    let nets = vec![
        st(
            "p12",
            0,
            0.0,
            60.0,
            10.0,
            &[("V", "1", 0.0), ("L", "9", 5.0), ("U", "I", 50.0)],
        ),
        st(
            "p5",
            0,
            0.0,
            20.0,
            10.0,
            &[("J", "1", 0.0), ("L", "1", 19.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            10.0,
            &[
                ("V", "2", 0.0),
                ("J", "2", 1.0),
                ("L", "8", 5.0),
                ("G", "2", 12.0),
                ("F", "2", 19.0),
            ],
        ),
        st(
            "agnd",
            1,
            20.0,
            20.0,
            10.0,
            &[("F", "1", 0.0), ("T", "2", 10.0), ("U", "G", 12.0)],
        ),
        st(
            "pgnd",
            1,
            40.0,
            20.0,
            10.0,
            &[
                ("T", "1", 0.0),
                ("G", "1", 10.0),
                ("K", "2", 12.0),
                ("L", "2", 19.0),
            ],
        ),
        st(
            "p33",
            0,
            20.0,
            20.0,
            10.0,
            &[("U", "O", 0.0), ("K", "1", 19.0)],
        ),
    ];
    let d = vec![
        src("v", 12.0, 0.0, dt("p12", "V", "1"), dt("gnd", "V", "2")),
        src("s", 5.0, 0.0, dt("p5", "J", "1"), dt("gnd", "J", "2")),
        snk("l", 4.0, dt("p5", "L", "1"), dt("pgnd", "L", "2")),
        snk("m", 0.01, dt("p12", "L", "9"), dt("gnd", "L", "8")),
        sr("f", 0.05, dt("agnd", "F", "1"), dt("gnd", "F", "2")),
        sr("t", 0.001, dt("pgnd", "T", "1"), dt("agnd", "T", "2")),
        sr("g", 0.5, dt("pgnd", "G", "1"), dt("gnd", "G", "2")),
        reg(
            "u",
            3.3,
            RegulatorInput::Bias(0.0),
            0.0,
            dt("p12", "U", "I"),
            dt("agnd", "U", "G"),
            dt("p33", "U", "O"),
            dt("agnd", "U", "G"),
        ),
        snk("k", 0.01, dt("p33", "K", "1"), dt("pgnd", "K", "2")),
    ];
    let mut pr = lim(problem(two_layers(), nets, d));
    // between 0.06 % (GND against 5 V) and 0.09 % (GND against 3.3 V)
    pr.limits.max_drop_fraction = Some(0.00075);
    let r = solve_dc(&pr).expect("solves");
    let g = rail_of(&r, "gnd");
    assert_eq!(g.limit_basis, 5.0);
    assert!(
        g.measured_from
            .iter()
            .all(|m| m.device != DeviceId("u".into())),
        "{:?}",
        g.measured_from
    );
    assert!(
        r.violations.iter().all(|v| v.at.net != key("gnd")),
        "{:?}",
        r.violations
    );
    // the regulator's own grounds keep its limit where it is stricter
    let p = rail_of(&r, "pgnd");
    assert_eq!(p.limit_basis, 5.0);
}

#[test]
fn a_load_with_both_ends_behind_nets_of_other_supplies_keeps_its_supply_s_limit() {
    // 5 V – 0.1 Ω – mp – 1 A – mg – 0.1 Ω – gnd; a floating 1.2 V supply stands on mp and another on mg, each with
    // its own 10 mA load: mp at 4.9 V and mg at 0.1 V, 2 % of 5 V each against a 1 % limit
    let sr = |id: &str, a, b| {
        dev(
            id,
            DeviceKind::Series {
                r: 0.1,
                v_drop: 0.0,
                a,
                b,
            },
        )
    };
    let nets = vec![
        st(
            "p5",
            0,
            0.0,
            20.0,
            10.0,
            &[("J", "1", 0.0), ("A", "1", 19.0)],
        ),
        st(
            "mp",
            0,
            20.0,
            20.0,
            10.0,
            &[
                ("A", "2", 0.0),
                ("L", "1", 19.0),
                ("P", "2", 6.0),
                ("K", "2", 12.0),
            ],
        ),
        st(
            "mg",
            1,
            20.0,
            20.0,
            10.0,
            &[
                ("L", "2", 0.0),
                ("B", "1", 19.0),
                ("Q", "2", 6.0),
                ("M", "2", 12.0),
            ],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            10.0,
            &[("J", "2", 0.0), ("B", "2", 19.0)],
        ),
        st(
            "fp",
            0,
            40.0,
            20.0,
            10.0,
            &[("P", "1", 0.0), ("K", "1", 19.0)],
        ),
        st(
            "fg",
            1,
            40.0,
            20.0,
            10.0,
            &[("Q", "1", 0.0), ("M", "1", 19.0)],
        ),
    ];
    let mut with = vec![
        src("s", 5.0, 0.0, dt("p5", "J", "1"), dt("gnd", "J", "2")),
        sr("a", dt("p5", "A", "1"), dt("mp", "A", "2")),
        snk("l", 1.0, dt("mp", "L", "1"), dt("mg", "L", "2")),
        sr("b", dt("mg", "B", "1"), dt("gnd", "B", "2")),
    ];
    let without = with.clone();
    with.extend([
        src("p", 1.2, 0.0, dt("fp", "P", "1"), dt("mp", "P", "2")),
        snk("k", 0.01, dt("fp", "K", "1"), dt("mp", "K", "2")),
        src("q", 1.2, 0.0, dt("fg", "Q", "1"), dt("mg", "Q", "2")),
        snk("m", 0.01, dt("fg", "M", "1"), dt("mg", "M", "2")),
    ]);
    for (floating, d) in [(false, without), (true, with)] {
        let nets = if floating {
            nets.clone()
        } else {
            vec![
                st(
                    "p5",
                    0,
                    0.0,
                    20.0,
                    10.0,
                    &[("J", "1", 0.0), ("A", "1", 19.0)],
                ),
                st(
                    "mp",
                    0,
                    20.0,
                    20.0,
                    10.0,
                    &[("A", "2", 0.0), ("L", "1", 19.0)],
                ),
                st(
                    "mg",
                    1,
                    20.0,
                    20.0,
                    10.0,
                    &[("L", "2", 0.0), ("B", "1", 19.0)],
                ),
                st(
                    "gnd",
                    1,
                    0.0,
                    20.0,
                    10.0,
                    &[("J", "2", 0.0), ("B", "2", 19.0)],
                ),
            ]
        };
        let mut pr = problem(two_layers(), nets, d);
        pr.limits.max_drop_fraction = Some(0.01);
        let r = solve_dc(&pr).expect("solves");
        for (n, nominal) in [("mp", 5.0), ("mg", 0.0)] {
            let g = rail_of(&r, n);
            assert_eq!(
                (g.nominal, g.limit_basis),
                (nominal, 5.0),
                "floating {floating}, {n}"
            );
            // 0.1 V across the part and a little in the copper
            assert!(
                (g.worst_drop - 0.1).abs() < 0.01,
                "floating {floating}, {n}: {}",
                g.worst_drop
            );
        }
        let mut on: Vec<_> = r.violations.iter().map(|v| v.at.net.0.clone()).collect();
        on.sort();
        on.dedup();
        assert_eq!(on, ["mg", "mp"], "floating {floating}");
    }
}

/// 5 V; its 0.1 A load returns into g16, reached from gnd through 16 stages of two parts side by side, one with no
/// drop and one with 0.1 V / 2^stage (`distinct`, 65 536 paths of equal length with as many sums of drops) or 0 V.
fn sixteen_stages(distinct: bool) -> Result<DcResult, PdnError> {
    staged(distinct, true)
}

fn staged(distinct: bool, limited: bool) -> Result<DcResult, PdnError> {
    staged_tail(distinct, limited, 0)
}

/// [`staged`], and behind g16 a chain of `tail` more ground nets joined by 10 mΩ parts, 1 mA from 5 V into its end.
fn staged_tail(distinct: bool, limited: bool, tail: usize) -> Result<DcResult, PdnError> {
    // 5 V; its 0.1 A load returns into g16, reached from gnd through 16 stages of two parts side by side, one with
    // no drop and one with 0.1 V / 2^stage: 65 536 paths of equal length, each with its own sum of drops
    let mut nets = vec![
        st(
            "p5",
            0,
            0.0,
            20.0,
            4.0,
            &[("J", "1", 0.0), ("L", "1", 19.0), ("M", "1", 10.0)],
        ),
        st(
            "g0",
            1,
            0.0,
            20.0,
            4.0,
            &[("J", "2", 0.0), ("A0", "2", 18.0), ("B0", "2", 19.0)],
        ),
    ];
    let mut d = vec![src("s", 5.0, 0.0, dt("p5", "J", "1"), dt("g0", "J", "2"))];
    for i in 1..=16 {
        let name = format!("g{i}");
        let (a, b) = (format!("A{}", i - 1), format!("B{}", i - 1));
        let mut pads = vec![(a.as_str(), "1", 0.0), (b.as_str(), "1", 1.0)];
        let (na, nb) = (format!("A{i}"), format!("B{i}"));
        if i < 16 {
            pads.push((na.as_str(), "2", 18.0));
            pads.push((nb.as_str(), "2", 19.0));
        } else {
            pads.push(("L", "2", 19.0));
            if tail > 0 {
                pads.push(("T0", "1", 10.0));
            }
        }
        nets.push(st(&name, 1, 6.0 * i as f64, 20.0, 4.0, &pads));
        let prev = format!("g{}", i - 1);
        for (id, drop) in [
            (&a, 0.0),
            (
                &b,
                if distinct {
                    0.1 / f64::powi(2.0, i)
                } else {
                    0.0
                },
            ),
        ] {
            d.push(dev(
                &id.to_lowercase(),
                DeviceKind::Series {
                    r: 0.01,
                    v_drop: drop,
                    a: dt(&name, id, "1"),
                    b: dt(&prev, id, "2"),
                },
            ));
        }
    }
    d.push(snk("l", 0.1, dt("p5", "L", "1"), dt("g16", "L", "2")));
    let mut last = "g16".to_string();
    for k in 1..=tail {
        let name = format!("t{k}");
        let (inp, out) = (format!("T{}", k - 1), format!("T{k}"));
        let mut pads = vec![(inp.as_str(), "2", 0.0)];
        if k < tail {
            pads.push((out.as_str(), "1", 19.0));
        } else {
            pads.push(("M", "2", 19.0));
        }
        nets.push(st(&name, 1, 100.0 + 6.0 * k as f64, 20.0, 4.0, &pads));
        d.push(dev(
            &inp.to_lowercase(),
            DeviceKind::Series {
                r: 0.01,
                v_drop: 0.0,
                a: dt(&last, &inp, "1"),
                b: dt(&name, &inp, "2"),
            },
        ));
        last = name;
    }
    if tail > 0 {
        d.push(snk("m", 0.001, dt("p5", "M", "1"), dt(&last, "M", "2")));
    }
    let pr = problem(two_layers(), nets, d);
    solve_dc(&if limited { lim(pr) } else { pr })
}

#[test]
fn without_a_drop_limit_a_net_with_too_many_references_is_left_unjudged_and_named() {
    let r = staged(true, false).expect("solves without a limit");
    assert!(r.rails.iter().all(|g| g.net != key("g16")));
    assert!(
        r.assumptions
            .iter()
            .any(|a| a.code == Assumption::NET_NOT_A_RAIL
                && a.detail.contains("g16")
                && a.detail.contains("4096")),
        "{:?}",
        r.assumptions
    );
    // the nets before the stages where the references grow past the bound are judged
    assert_eq!(rail_of(&r, "g1").limit_basis, 5.0);
    // the nets behind it take no references from it: unjudged and named too
    let r = staged_tail(true, false, 20).expect("solves without a limit");
    for n in ["t1", "t20"] {
        assert!(r.rails.iter().all(|g| g.net != key(n)), "{n}");
        assert!(
            r.assumptions
                .iter()
                .any(|a| a.code == Assumption::NET_NOT_A_RAIL
                    && a.detail.contains(&format!("net {n}:"))),
            "{n}: {:?}",
            r.assumptions
        );
    }
}

#[test]
fn a_nominal_that_drops_to_zero_is_zero_in_whatever_order_the_drops_come() {
    // 0.3 V less 0.1 V and 0.2 V: −2.7e-17 or −2.0e-17 V in floating point, in either order 0 V
    for drops in [[0.1, 0.2], [0.2, 0.1]] {
        let sr = |id: &str, v_drop: f64, a, b| {
            dev(
                id,
                DeviceKind::Series {
                    r: 0.01,
                    v_drop,
                    a,
                    b,
                },
            )
        };
        let nets = vec![
            st("p", 0, 0.0, 20.0, 4.0, &[("J", "1", 0.0), ("A", "1", 19.0)]),
            st(
                "m",
                0,
                10.0,
                20.0,
                4.0,
                &[("A", "2", 0.0), ("B", "1", 19.0)],
            ),
            st(
                "e",
                0,
                20.0,
                20.0,
                4.0,
                &[("B", "2", 0.0), ("L", "1", 19.0)],
            ),
            st(
                "gnd",
                1,
                0.0,
                20.0,
                4.0,
                &[("J", "2", 0.0), ("L", "2", 19.0)],
            ),
        ];
        let d = vec![
            src("s", 0.3, 0.0, dt("p", "J", "1"), dt("gnd", "J", "2")),
            sr("a", drops[0], dt("p", "A", "1"), dt("m", "A", "2")),
            sr("b", drops[1], dt("m", "B", "1"), dt("e", "B", "2")),
            snk("l", 1e-6, dt("e", "L", "1"), dt("gnd", "L", "2")),
        ];
        let r = solve_dc(&lim(problem(two_layers(), nets, d))).expect("solves");
        let e = rail_of(&r, "e");
        assert_eq!(e.nominal, 0.0, "{drops:?}");
        assert!(
            r.violations.iter().all(|v| v.at.net != key("e")),
            "{drops:?}: {:?}",
            r.violations
        );
        assert!(
            r.assumptions
                .iter()
                .any(|a| a.code == Assumption::NET_NOT_A_RAIL && a.detail.contains("net e:")),
            "{drops:?}: {:?}",
            r.assumptions
        );
    }
}

#[test]
fn timing_too_many_different_drops_on_equal_paths_are_rejected_quickly() {
    let start = std::time::Instant::now();
    let r = sixteen_stages(true);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
    assert!(
        matches!(&r, Err(PdnError::TooManyReferences { .. })),
        "{r:?}"
    );
}

#[test]
fn too_many_different_drops_on_equal_paths_are_rejected_and_equal_ones_are_judged() {
    let r = sixteen_stages(true);
    assert!(
        matches!(&r, Err(PdnError::TooManyReferences { count, .. }) if *count > 4096),
        "{r:?}"
    );
    // the same paths with equal drops are one reference
    let r = sixteen_stages(false).expect("solves");
    let g = rail_of(&r, "g16");
    assert_eq!(g.limit_basis, 5.0);
    assert_eq!(g.measured_from.len(), 1, "{:?}", g.measured_from);
}

/// 12 V; four parts side by side to mid with 0, 1, 2 and 3 V drops (1 Ω, or 100 Ω for the two higher with `weak`),
/// then a 10.9 V part to end, loaded with `amps`
fn shifted(amps: f64, weak: bool) -> DcResult {
    let sr = |id: &str, r: f64, v_drop: f64, a, b| dev(id, DeviceKind::Series { r, v_drop, a, b });
    let nets = vec![
        st(
            "hi",
            0,
            0.0,
            20.0,
            4.0,
            &[
                ("J", "1", 0.0),
                ("A", "1", 4.0),
                ("B", "1", 8.0),
                ("C", "1", 12.0),
                ("D", "1", 16.0),
            ],
        ),
        st(
            "mid",
            0,
            10.0,
            20.0,
            4.0,
            &[
                ("A", "2", 0.0),
                ("B", "2", 4.0),
                ("C", "2", 8.0),
                ("D", "2", 12.0),
                ("T", "1", 19.0),
            ],
        ),
        st(
            "end",
            0,
            20.0,
            20.0,
            4.0,
            &[("T", "2", 0.0), ("L", "1", 19.0)],
        ),
        st(
            "gnd",
            1,
            0.0,
            20.0,
            4.0,
            &[("J", "2", 0.0), ("L", "2", 19.0)],
        ),
    ];
    let mut d = vec![
        src("s", 12.0, 0.0, dt("hi", "J", "1"), dt("gnd", "J", "2")),
        sr("t", 1.0, 10.9, dt("mid", "T", "1"), dt("end", "T", "2")),
        snk("l", amps, dt("end", "L", "1"), dt("gnd", "L", "2")),
    ];
    for (k, (c, v)) in [("A", 0.0), ("B", 1.0), ("C", 2.0), ("D", 3.0)]
        .into_iter()
        .enumerate()
    {
        let r = if weak && k >= 2 { 100.0 } else { 1.0 };
        d.push(sr(
            &c.to_lowercase(),
            r,
            v,
            dt("hi", c, "1"),
            dt("mid", c, "2"),
        ));
    }
    let mut pr = problem(two_layers(), nets, d);
    pr.limits.max_drop_fraction = Some(if weak { 0.01 } else { 2.0 });
    solve_dc(&pr).expect("solves")
}

#[test]
fn a_later_drop_keeps_the_reference_that_ends_nearest_zero() {
    // the four paths end at 1.1, 0.1, −0.9 and −1.9 V: the output's basis is the lowest |nominal|, 0.1 V from the
    // 1 V part, which no choice of the extremes at mid would keep
    for amps in [0.0, 0.1] {
        let r = shifted(amps, false);
        let g = rail_of(&r, "end");
        assert!(
            (g.limit_basis - 0.1).abs() < 1e-9,
            "{amps} A: {}",
            g.limit_basis
        );
        // 12 − 1.5 − amps/4 − 10.9 − amps (the four parts share the current, then 1 Ω) is at or below −0.4 V,
        // more than twice 0.1 V below its basis
        assert!(
            r.violations
                .iter()
                .any(|v| v.kind == ViolationKind::VoltageDrop && v.at.net == key("end")),
            "{amps} A: {:?}",
            r.violations
        );
    }
}

#[test]
fn a_later_drop_after_a_dropped_reference_gives_no_false_violation() {
    // end at (12 + 11 + 0.1 + 0.09 − 0.1) / 2.02 − 10.9 − 0.1 ≈ 0.436 V, above its 0.1 V basis: no drop at all
    let r = shifted(0.1, true);
    let end = pin(&r, "L", "1").voltage;
    let expected = (12.0 + 11.0 + 10.0 / 100.0 + 9.0 / 100.0 - 0.1) / 2.02 - 10.9 - 0.1;
    assert!((end - expected).abs() < 1e-3, "{end} vs {expected}");
    assert!(
        r.violations.iter().all(|v| v.at.net != key("end")),
        "{:?}",
        r.violations
    );
}

/// A 3 × 3 mm pad of p on every layer of `layers` at (19, 2), with `hole` drilled in it and the given barrels of p
/// inside it, its lead soldered on the bottom layer; 2 A from a 5 V source on the top layer to gnd on the bottom.
fn pad_with_barrels(layers: Vec<CopperLayer>, hole: Vec<Point>, barrels: Vec<Barrel>) -> DcResult {
    let bottom = layers.len() as u32 - 1;
    let holed = |x0: f64, x1: f64| {
        let mut q = rect(x0, 0.5, x1, 3.5);
        q.holes.push(hole.clone());
        q
    };
    let mut lead = pad("L", "1", 0, holed(17.5, 20.5));
    for l in 1..=bottom {
        lead.contacts.push(LayerContact {
            layer: LayerIndex(l),
            poly: holed(17.5, 20.5),
        });
    }
    lead.soldered = Some(LayerIndex(bottom));
    let mut hot = net(
        "p",
        0,
        vec![holed(0.0, 20.5)],
        vec![pad("J", "1", 0, rect(0.0, 0.5, 1.0, 3.5)), lead],
    );
    for l in 1..=bottom {
        hot.areas.push(LayerCopper {
            layer: LayerIndex(l),
            polys: vec![holed(17.5, 20.5)],
        });
    }
    hot.barrels = barrels;
    let gnd = net(
        "gnd",
        bottom,
        vec![rect(0.0, 10.0, 20.0, 14.0)],
        vec![
            pad("J", "2", bottom, rect(0.0, 10.0, 1.0, 14.0)),
            pad("L", "2", bottom, rect(19.0, 10.0, 20.0, 14.0)),
        ],
    );
    solve_dc(&problem(
        layers,
        vec![hot, gnd],
        vec![
            src("s", 5.0, 0.0, dt("p", "J", "1"), dt("gnd", "J", "2")),
            snk("l", 2.0, dt("p", "L", "1"), dt("gnd", "L", "2")),
        ],
    ))
    .expect("solves as with the pad at one potential")
}

fn barrel(id: &str, x: f64, drill_mm: f64, from: u32, to: u32) -> Barrel {
    Barrel {
        id: id.into(),
        at: p(x, 2.0),
        drill_m: drill_mm * MM,
        plating_m: 25e-6,
        from: LayerIndex(from),
        to: LayerIndex(to),
    }
}

fn says_plating_not_checked(r: &DcResult) {
    let a: Vec<_> = r
        .assumptions
        .iter()
        .filter(|a| a.code == Assumption::PAD_PLATING_NOT_CHECKED)
        .collect();
    assert_eq!(a.len(), 1, "{:?}", r.assumptions);
    assert!(
        a[0].detail.contains("L.1") && a[0].detail.contains("joins all their layers"),
        "{}",
        a[0].detail
    );
}

#[test]
fn a_pad_whose_overlapping_holes_join_no_barrel_is_held_at_one_potential_and_says_so() {
    // the pad's 1.0 mm hole and a 0.5 mm via 0.6 mm beside it run into one hole that matches neither drill, so
    // neither barrel joins the copper: the soldered bottom layer has no plating to the top
    let hole = circ(19.3, 2.0, 0.85);
    let r = pad_with_barrels(
        two_layers(),
        hole,
        vec![
            barrel("pad:L.1", 19.0, 1.0, 0, 1),
            barrel("via", 19.6, 0.5, 0, 1),
        ],
    );
    says_plating_not_checked(&r);
}

#[test]
fn a_pad_with_only_a_blind_via_short_of_its_soldered_layer_is_held_at_one_potential_and_says_so() {
    // four layers, an unplated 1.0 mm hole, a blind via from layer 0 to 1 a millimetre beside it: nothing joins
    // the soldered bottom layer to the others
    let z = [1.6, 1.1, 0.5, 0.0];
    let layers: Vec<CopperLayer> = z
        .iter()
        .enumerate()
        .map(|(i, &z)| CopperLayer {
            index: LayerIndex(i as u32),
            thickness_m: 35e-6,
            z_m: z * MM,
        })
        .collect();
    let mut hole = circ(19.0, 2.0, 0.5);
    let r = pad_with_barrels(
        layers,
        std::mem::take(&mut hole),
        vec![barrel("via", 20.0, 0.3, 0, 1)],
    );
    says_plating_not_checked(&r);
}

#[test]
fn a_pad_joined_only_by_a_via_elsewhere_is_solved_through_it_and_says_so() {
    // the pad's own barrel meets a hole that matches no drill (as two overlapping holes do), but the bottom land
    // runs on to a via 7 mm away: the 2 A reach the soldered bottom layer through that via
    let hole = || {
        let mut q = rect(17.5, 0.5, 20.5, 3.5);
        q.holes.push(circ(19.3, 2.0, 0.85));
        q
    };
    let strip = |x0: f64| {
        let mut q = rect(x0, 0.5, 20.5, 3.5);
        q.holes.push(circ(19.3, 2.0, 0.85));
        q
    };
    let mut lead = pad("L", "1", 0, hole());
    lead.contacts.push(LayerContact {
        layer: LayerIndex(1),
        poly: hole(),
    });
    lead.soldered = Some(LayerIndex(1));
    let mut hot = net(
        "p",
        0,
        vec![strip(0.0)],
        vec![pad("J", "1", 0, rect(0.0, 0.5, 1.0, 3.5)), lead],
    );
    hot.areas.push(LayerCopper {
        layer: LayerIndex(1),
        polys: vec![strip(11.0)],
    });
    hot.barrels = vec![
        Barrel {
            id: "pad:L.1".into(),
            at: p(19.0, 2.0),
            drill_m: 1.0 * MM,
            plating_m: 25e-6,
            from: LayerIndex(0),
            to: LayerIndex(1),
        },
        Barrel {
            id: "via:far".into(),
            at: p(12.0, 2.0),
            drill_m: 0.3 * MM,
            plating_m: 25e-6,
            from: LayerIndex(0),
            to: LayerIndex(1),
        },
    ];
    let gnd = net(
        "gnd",
        1,
        vec![rect(0.0, 10.0, 20.0, 14.0)],
        vec![
            pad("J", "2", 1, rect(0.0, 10.0, 1.0, 14.0)),
            pad("L", "2", 1, rect(19.0, 10.0, 20.0, 14.0)),
        ],
    );
    let r = solve_dc(&problem(
        two_layers(),
        vec![hot, gnd],
        vec![
            src("s", 5.0, 0.0, dt("p", "J", "1"), dt("gnd", "J", "2")),
            snk("l", 2.0, dt("p", "L", "1"), dt("gnd", "L", "2")),
        ],
    ))
    .expect("solves");
    let far = r.barrels.iter().find(|b| b.id == "via:far").expect("via");
    assert!(rel(far.current, 2.0) < 1e-6, "{}", far.current);
    let a: Vec<_> = r
        .assumptions
        .iter()
        .filter(|a| a.code == Assumption::PAD_PLATING_NOT_CHECKED)
        .collect();
    assert_eq!(a.len(), 1, "{:?}", r.assumptions);
    assert!(
        a[0].detail.contains("L.1") && a[0].detail.contains("no barrel inside the pad"),
        "{}",
        a[0].detail
    );
}
