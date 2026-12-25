//! DC solver against analytical results (textbook resistance formulas) and its error paths.

use std::f64::consts::PI;
use std::time::Instant;

use tr_pdn::*;

const SIGMA: f64 = 5.8e7;
const T: f64 = 35e-6;
const MM: f64 = 1e-3;

fn p(x: f64, y: f64) -> Point {
    Point::new(x * MM, y * MM)
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Poly {
    Poly::rect(p(x0, y0), p(x1, y1))
}

fn circle(cx: f64, cy: f64, r: f64, n: usize, ccw: bool) -> Vec<Point> {
    let mut v: Vec<Point> = (0..n)
        .map(|k| {
            let a = 2.0 * PI * k as f64 / n as f64;
            p(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    if !ccw {
        v.reverse();
    }
    v
}

fn key(s: &str) -> NetKey {
    NetKey(s.into())
}

fn pad(id: &str, c: &str, pin: &str, layer: u32, poly: Poly) -> Terminal {
    Terminal {
        soldered: None,
        pad_id: id.into(),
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

fn layers() -> Vec<CopperLayer> {
    vec![
        CopperLayer {
            index: LayerIndex(0),
            thickness_m: T,
            z_m: 1.6 * MM,
        },
        CopperLayer {
            index: LayerIndex(1),
            thickness_m: T,
            z_m: 0.0,
        },
    ]
}

fn problem(nets: Vec<NetCopper>, devices: Vec<Device>, max_edge_mm: f64) -> DcProblem {
    DcProblem {
        layers: layers(),
        nets,
        devices,
        material: Material::annealed_copper(20.0),
        mesh: MeshSettings {
            max_edge_m: max_edge_mm * MM,
            min_edge_m: max_edge_mm * MM / 50.0,
        },
        limits: Limits::default(),
    }
}

fn ideal_source(id: &str, v: f64, pos: DeviceTerminal, neg: DeviceTerminal) -> Device {
    Device {
        id: DeviceId(id.into()),
        kind: DeviceKind::VoltageSource {
            v,
            r_out: 0.0,
            pos,
            neg,
        },
    }
}

fn pin_v(r: &DcResult, c: &str, pin: &str) -> f64 {
    r.pins
        .iter()
        .find(|x| x.pin == PinRef::new(c, pin))
        .map(|x| x.voltage)
        .expect("pin in result")
}

fn pin_i(r: &DcResult, c: &str, pin: &str) -> f64 {
    r.pins
        .iter()
        .find(|x| x.pin == PinRef::new(c, pin))
        .map(|x| x.current)
        .expect("pin in result")
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

/// Strip 20 × 2 mm, pads over the first and last millimetre; 1 V ideal source between the pads.
fn strip(max_edge_mm: f64) -> DcProblem {
    let net = NetCopper {
        net: key("p"),
        areas: vec![LayerCopper {
            layer: LayerIndex(0),
            polys: vec![rect(0.0, 0.0, 20.0, 2.0)],
        }],
        barrels: vec![],
        terminals: vec![
            pad("a", "J1", "1", 0, rect(0.0, 0.0, 1.0, 2.0)),
            pad("b", "J2", "1", 0, rect(19.0, 0.0, 20.0, 2.0)),
        ],
    };
    problem(
        vec![net],
        vec![ideal_source(
            "v",
            1.0,
            dt("p", "J1", "1"),
            dt("p", "J2", "1"),
        )],
        max_edge_mm,
    )
}

#[test]
fn a_straight_strip_has_its_analytical_resistance() {
    let r = solve_dc(&strip(0.5)).expect("solves");
    let expected = 18.0 * MM / (SIGMA * T * 2.0 * MM);
    let i = pin_i(&r, "J1", "1").abs();
    assert!(
        rel(1.0 / i, expected) < 1e-3,
        "R = {} vs {expected}",
        1.0 / i
    );
    assert!(r.residual < 1e-9);
}

#[test]
fn the_current_into_the_copper_equals_the_current_out_of_it() {
    let r = solve_dc(&strip(0.5)).expect("solves");
    let a = pin_i(&r, "J1", "1");
    let b = pin_i(&r, "J2", "1");
    assert!((a + b).abs() <= 1e-6 * a.abs(), "{a} + {b}");
}

#[test]
fn current_density_in_a_strip_is_uniform_and_matches_i_over_area() {
    let r = solve_dc(&strip(0.5)).expect("solves");
    let i = pin_i(&r, "J1", "1").abs();
    let expected = i / (2.0 * MM * T);
    let f = &r.fields[0];
    let mut checked = 0;
    for (t, j) in f.triangles.iter().zip(&f.current_density) {
        let cx = t.iter().map(|&k| f.nodes[k as usize].x).sum::<f64>() / 3.0;
        if cx > 2.0 * MM && cx < 18.0 * MM {
            let mag = (j[0] * j[0] + j[1] * j[1]).sqrt();
            assert!(rel(mag, expected) < 1e-3, "{mag} vs {expected}");
            checked += 1;
        }
    }
    assert!(checked > 50);
}

#[test]
fn a_square_sheet_measured_by_van_der_pauw_gives_the_sheet_resistance() {
    // Four small contacts at the corners of a 20 mm square; current A -> B, voltage across D, C.
    // van der Pauw (Philips Res. Rep. 13, 1958): R_AB,CD = R_s ln 2 / π for the square by symmetry.
    let s = 0.1;
    let net = NetCopper {
        net: key("p"),
        areas: vec![LayerCopper {
            layer: LayerIndex(0),
            polys: vec![rect(0.0, 0.0, 20.0, 20.0)],
        }],
        barrels: vec![],
        terminals: vec![
            pad("a", "A", "1", 0, rect(0.0, 0.0, s, s)),
            pad("b", "B", "1", 0, rect(20.0 - s, 0.0, 20.0, s)),
            pad("c", "C", "1", 0, rect(20.0 - s, 20.0 - s, 20.0, 20.0)),
            pad("d", "D", "1", 0, rect(0.0, 20.0 - s, s, 20.0)),
        ],
    };
    let sink = Device {
        id: DeviceId("i".into()),
        kind: DeviceKind::CurrentSink {
            i: 1.0,
            pos: dt("p", "B", "1"),
            neg: dt("p", "A", "1"),
        },
    };
    let mut pr = problem(vec![net], vec![sink], 0.5);
    pr.mesh.min_edge_m = 0.002 * MM;
    let r = solve_dc(&pr).expect("solves");
    let v = pin_v(&r, "D", "1") - pin_v(&r, "C", "1");
    let expected = 2f64.ln() / (PI * SIGMA * T);
    assert!(
        rel(v.abs(), expected) < 0.01,
        "R = {} vs {expected}",
        v.abs()
    );
    // probes carry no current
    assert!(pin_i(&r, "C", "1").abs() < 1e-9);
}

fn annulus(max_edge_mm: f64) -> DcProblem {
    let (a, b, n) = (1.0, 5.0, 256);
    let copper = Poly {
        outer: circle(0.0, 0.0, b, n, true),
        holes: vec![circle(0.0, 0.0, a, n, false)],
    };
    let inner_pad = Poly::new(circle(0.0, 0.0, a * 1.0005, n, true));
    let outer_pad = Poly {
        outer: circle(0.0, 0.0, b * 1.01, n, true),
        holes: vec![circle(0.0, 0.0, b * 0.9995, n, false)],
    };
    let net = NetCopper {
        net: key("p"),
        areas: vec![LayerCopper {
            layer: LayerIndex(0),
            polys: vec![copper],
        }],
        barrels: vec![],
        terminals: vec![
            pad("in", "J1", "1", 0, inner_pad),
            pad("out", "J2", "1", 0, outer_pad),
        ],
    };
    problem(
        vec![net],
        vec![ideal_source(
            "v",
            1.0,
            dt("p", "J1", "1"),
            dt("p", "J2", "1"),
        )],
        max_edge_mm,
    )
}

fn annulus_expected() -> f64 {
    // radial conduction in a thin annulus: R = ln(b/a) / (2π σ t), with the pad edges as effective radii
    (5.0f64 * 0.9995 / (1.0 * 1.0005)).ln() / (2.0 * PI * SIGMA * T)
}

#[test]
fn an_annulus_has_its_analytical_radial_resistance() {
    let r = solve_dc(&annulus(0.25)).expect("solves");
    let res = 1.0 / pin_i(&r, "J1", "1").abs();
    assert!(
        rel(res, annulus_expected()) < 0.01,
        "R = {res} vs {}",
        annulus_expected()
    );
}

#[test]
fn refining_the_mesh_moves_the_result_towards_the_analytical_value() {
    let err = |h: f64| {
        let r = solve_dc(&annulus(h)).expect("solves");
        rel(1.0 / pin_i(&r, "J1", "1").abs(), annulus_expected())
    };
    let (coarse, fine) = (err(1.0), err(0.25));
    assert!(fine <= coarse, "coarse {coarse}, fine {fine}");
    assert!(fine < 0.01);
}

/// Top strip J1 -> TP1 (x 0..20 mm), N barrels inside TP1 / TP2, bottom strip TP2 -> J2 (x 19..39 mm).
fn two_layers(n: usize) -> DcProblem {
    let barrels = (0..n)
        .map(|k| Barrel {
            id: format!("via-{k}"),
            at: p(19.5, 0.25 + 1.5 * k as f64 / n.max(1) as f64),
            drill_m: 0.3 * MM,
            plating_m: 25e-6,
            from: LayerIndex(0),
            to: LayerIndex(1),
        })
        .collect();
    let net = NetCopper {
        net: key("p"),
        areas: vec![
            LayerCopper {
                layer: LayerIndex(0),
                polys: vec![rect(0.0, 0.0, 20.0, 2.0)],
            },
            LayerCopper {
                layer: LayerIndex(1),
                polys: vec![rect(19.0, 0.0, 39.0, 2.0)],
            },
        ],
        barrels,
        terminals: vec![
            pad("j1", "J1", "1", 0, rect(0.0, 0.0, 1.0, 2.0)),
            pad("tp1", "TP1", "1", 0, rect(19.0, 0.0, 20.0, 2.0)),
            pad("tp2", "TP2", "1", 1, rect(19.0, 0.0, 20.0, 2.0)),
            pad("j2", "J2", "1", 1, rect(38.0, 0.0, 39.0, 2.0)),
        ],
    };
    problem(
        vec![net],
        vec![ideal_source(
            "v",
            1.0,
            dt("p", "J1", "1"),
            dt("p", "J2", "1"),
        )],
        0.5,
    )
}

#[test]
fn two_layers_joined_by_n_barrels_have_strips_plus_parallel_barrels_resistance() {
    let strip = 18.0 * MM / (SIGMA * T * 2.0 * MM);
    let (r, t) = (0.15 * MM, 25e-6);
    let barrel = 1.6 * MM / (SIGMA * PI * (r * r - (r - t) * (r - t)));
    for n in [1usize, 4] {
        let res = solve_dc(&two_layers(n)).expect("solves");
        let total = 1.0 / pin_i(&res, "J1", "1").abs();
        let expected = 2.0 * strip + barrel / n as f64;
        assert!(
            rel(total, expected) < 0.01,
            "N = {n}: R = {total} vs {expected}"
        );
        let sum: f64 = res.barrels.iter().map(|b| b.current).sum();
        assert!(rel(sum, 1.0 / total) < 1e-6, "barrel currents {sum}");
    }
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let a = serde_json::to_vec(&solve_dc(&two_layers(4)).expect("solves")).expect("json");
    let b = serde_json::to_vec(&solve_dc(&two_layers(4)).expect("solves")).expect("json");
    assert_eq!(a, b);
}

#[test]
fn a_load_on_a_separate_copper_island_is_reported_as_disconnected() {
    let net = NetCopper {
        net: key("p"),
        areas: vec![LayerCopper {
            layer: LayerIndex(0),
            polys: vec![rect(0.0, 0.0, 5.0, 2.0), rect(10.0, 0.0, 15.0, 2.0)],
        }],
        barrels: vec![],
        terminals: vec![
            pad("a", "J1", "1", 0, rect(0.0, 0.0, 1.0, 2.0)),
            pad("b", "U1", "1", 0, rect(14.0, 0.0, 15.0, 2.0)),
        ],
    };
    let gnd = NetCopper {
        net: key("g"),
        areas: vec![LayerCopper {
            layer: LayerIndex(1),
            polys: vec![rect(0.0, 0.0, 15.0, 2.0)],
        }],
        barrels: vec![],
        terminals: vec![
            pad("c", "J1", "2", 1, rect(0.0, 0.0, 1.0, 2.0)),
            pad("d", "U1", "2", 1, rect(14.0, 0.0, 15.0, 2.0)),
        ],
    };
    let devices = vec![
        ideal_source("v", 3.3, dt("p", "J1", "1"), dt("g", "J1", "2")),
        Device {
            id: DeviceId("load".into()),
            kind: DeviceKind::CurrentSink {
                i: 1.0,
                pos: dt("p", "U1", "1"),
                neg: dt("g", "U1", "2"),
            },
        },
    ];
    match solve_dc(&problem(vec![net, gnd], devices, 0.5)) {
        Err(PdnError::Disconnected { net, pins }) => {
            assert_eq!(net, key("p"));
            assert!(pins.contains(&PinRef::new("U1", "1")));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_load_whose_return_net_reaches_no_source_has_no_return_path() {
    let p_net = NetCopper {
        net: key("p"),
        areas: vec![LayerCopper {
            layer: LayerIndex(0),
            polys: vec![rect(0.0, 0.0, 15.0, 2.0)],
        }],
        barrels: vec![],
        terminals: vec![
            pad("a", "J1", "1", 0, rect(0.0, 0.0, 1.0, 2.0)),
            pad("b", "U1", "1", 0, rect(14.0, 0.0, 15.0, 2.0)),
        ],
    };
    let g1 = NetCopper {
        net: key("g1"),
        areas: vec![LayerCopper {
            layer: LayerIndex(1),
            polys: vec![rect(0.0, 0.0, 2.0, 2.0)],
        }],
        barrels: vec![],
        terminals: vec![pad("c", "J1", "2", 1, rect(0.0, 0.0, 1.0, 2.0))],
    };
    let g2 = NetCopper {
        net: key("g2"),
        areas: vec![LayerCopper {
            layer: LayerIndex(1),
            polys: vec![rect(13.0, 0.0, 15.0, 2.0)],
        }],
        barrels: vec![],
        terminals: vec![pad("d", "U1", "2", 1, rect(14.0, 0.0, 15.0, 2.0))],
    };
    let devices = vec![
        ideal_source("v", 3.3, dt("p", "J1", "1"), dt("g1", "J1", "2")),
        Device {
            id: DeviceId("load".into()),
            kind: DeviceKind::CurrentSink {
                i: 1.0,
                pos: dt("p", "U1", "1"),
                neg: dt("g2", "U1", "2"),
            },
        },
    ];
    match solve_dc(&problem(vec![p_net, g1, g2], devices, 0.5)) {
        Err(PdnError::NoReturnPath { device }) => assert_eq!(device, DeviceId("load".into())),
        other => panic!("unexpected {other:?}"),
    }
}

/// 5 V source -> regulator (3.3 V, efficiency 0.8) -> 2 A load; ground is one common plane on the bottom layer.
fn regulator_problem(input: RegulatorInput) -> DcProblem {
    let v5 = NetCopper {
        net: key("5v"),
        areas: vec![LayerCopper {
            layer: LayerIndex(0),
            polys: vec![rect(0.0, 0.0, 20.0, 2.0)],
        }],
        barrels: vec![],
        terminals: vec![
            pad("a", "J1", "1", 0, rect(0.0, 0.0, 1.0, 2.0)),
            pad("b", "U2", "1", 0, rect(19.0, 0.0, 20.0, 2.0)),
        ],
    };
    let v33 = NetCopper {
        net: key("3v3"),
        areas: vec![LayerCopper {
            layer: LayerIndex(0),
            polys: vec![rect(0.0, 5.0, 20.0, 7.0)],
        }],
        barrels: vec![],
        terminals: vec![
            pad("c", "U2", "3", 0, rect(19.0, 5.0, 20.0, 7.0)),
            pad("d", "U1", "1", 0, rect(0.0, 5.0, 1.0, 7.0)),
        ],
    };
    let gnd = NetCopper {
        net: key("gnd"),
        areas: vec![LayerCopper {
            layer: LayerIndex(1),
            polys: vec![rect(0.0, 0.0, 20.0, 7.0)],
        }],
        barrels: vec![],
        terminals: vec![
            pad("e", "J1", "2", 1, rect(0.0, 0.0, 1.0, 2.0)),
            pad("f", "U2", "2", 1, rect(19.0, 0.0, 20.0, 2.0)),
            pad("g", "U2", "4", 1, rect(19.0, 5.0, 20.0, 7.0)),
            pad("h", "U1", "2", 1, rect(0.0, 5.0, 1.0, 7.0)),
        ],
    };
    let devices = vec![
        ideal_source("src", 5.0, dt("5v", "J1", "1"), dt("gnd", "J1", "2")),
        Device {
            id: DeviceId("reg".into()),
            kind: DeviceKind::Regulator {
                v_out: 3.3,
                r_out: 0.0,
                input,
                in_pos: dt("5v", "U2", "1"),
                in_neg: dt("gnd", "U2", "2"),
                out_pos: dt("3v3", "U2", "3"),
                out_neg: dt("gnd", "U2", "4"),
            },
        },
        Device {
            id: DeviceId("load".into()),
            kind: DeviceKind::CurrentSink {
                i: 2.0,
                pos: dt("3v3", "U1", "1"),
                neg: dt("gnd", "U1", "2"),
            },
        },
    ];
    problem(vec![v5, v33, gnd], devices, 0.5)
}

#[test]
fn a_switching_regulator_draws_output_power_over_efficiency() {
    let r = solve_dc(&regulator_problem(RegulatorInput::Efficiency(0.8))).expect("solves");
    let v_in = pin_v(&r, "U2", "1") - pin_v(&r, "U2", "2");
    let v_out = pin_v(&r, "U2", "3") - pin_v(&r, "U2", "4");
    let i_in = pin_i(&r, "U2", "1");
    let i_out = -pin_i(&r, "U2", "3");
    assert!(rel(i_out, 2.0) < 1e-6, "output current {i_out}");
    assert!(
        rel(v_in * i_in * 0.8, v_out * i_out) < 1e-6,
        "{v_in} * {i_in} vs {v_out} * {i_out}"
    );
    assert!(rel(-pin_i(&r, "J1", "1"), i_in) < 1e-6);
    let rail = r
        .rails
        .iter()
        .find(|x| x.net == key("3v3"))
        .expect("3v3 rail");
    assert!(rail.worst_drop > 0.0);
}

#[test]
fn a_linear_regulator_draws_output_plus_bias_current() {
    let r = solve_dc(&regulator_problem(RegulatorInput::Bias(0.005))).expect("solves");
    assert!(
        rel(pin_i(&r, "U2", "1"), 2.005) < 1e-6,
        "{}",
        pin_i(&r, "U2", "1")
    );
}

#[test]
fn limits_report_the_drop_and_density_violations() {
    let mut pr = regulator_problem(RegulatorInput::Bias(0.0));
    pr.limits = Limits {
        max_drop_fraction: Some(1e-6),
        max_current_density: Some(1.0),
        max_barrel_current: None,
    };
    let r = solve_dc(&pr).expect("solves");
    assert!(r
        .violations
        .iter()
        .any(|v| v.kind == ViolationKind::VoltageDrop));
    assert!(r
        .violations
        .iter()
        .any(|v| v.kind == ViolationKind::CurrentDensity));
}

/// Timing on a large mesh; run with `cargo test -p tr-pdn --release -- --ignored --nocapture`.
#[test]
#[ignore = "timing measurement, not a functional check"]
fn a_plane_with_over_200k_nodes_is_solved_and_timed() {
    let net = NetCopper {
        net: key("p"),
        areas: vec![LayerCopper {
            layer: LayerIndex(0),
            polys: vec![rect(0.0, 0.0, 100.0, 80.0)],
        }],
        barrels: vec![],
        terminals: vec![
            pad("a", "J1", "1", 0, rect(0.0, 0.0, 2.0, 2.0)),
            pad("b", "J2", "1", 0, rect(98.0, 78.0, 100.0, 80.0)),
        ],
    };
    let pr = problem(
        vec![net],
        vec![ideal_source(
            "v",
            1.0,
            dt("p", "J1", "1"),
            dt("p", "J2", "1"),
        )],
        0.265,
    );
    let start = Instant::now();
    let r = solve_dc(&pr).expect("solves");
    let nodes: usize = r.fields.iter().map(|f| f.nodes.len()).sum();
    println!(
        "nodes {nodes}, time {:.2} s, residual {:e}",
        start.elapsed().as_secs_f64(),
        r.residual
    );
    assert!(nodes > 200_000);
}
