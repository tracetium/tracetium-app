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
