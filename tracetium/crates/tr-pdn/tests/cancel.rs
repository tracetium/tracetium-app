//! Cancelling a DC solve: a cancelled token stops it with its own error, an untouched one changes nothing.

use std::time::{Duration, Instant};

use tr_pdn::*;

const T: f64 = 35e-6;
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

/// A plane between two corner pads, meshed with edges of `edge_mm`; `strips` more nets on the bottom layer.
fn plane(edge_mm: f64, strips: usize) -> DcProblem {
    let mut nets = vec![NetCopper {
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
    }];
    let mut devices = vec![ideal_source(
        "v",
        1.0,
        dt("p", "J1", "1"),
        dt("p", "J2", "1"),
    )];
    for k in 0..strips {
        let y = 5.0 * k as f64;
        let name = format!("s{k}");
        let c = format!("K{k}");
        nets.push(NetCopper {
            net: key(&name),
            areas: vec![LayerCopper {
                layer: LayerIndex(1),
                polys: vec![rect(0.0, y, 100.0, y + 2.0)],
            }],
            barrels: vec![],
            terminals: vec![
                pad(&format!("{c}a"), &c, "1", 1, rect(0.0, y, 1.0, y + 2.0)),
                pad(&format!("{c}b"), &c, "2", 1, rect(99.0, y, 100.0, y + 2.0)),
            ],
        });
        devices.push(ideal_source(
            &format!("v{k}"),
            1.0,
            dt(&name, &c, "1"),
            dt(&name, &c, "2"),
        ));
    }
    problem(nets, devices, edge_mm)
}

#[test]
fn a_token_cancelled_before_the_start_stops_the_solve() {
    let token = CancelToken::new();
    token.cancel();
    assert!(token.is_cancelled());
    assert_eq!(
        solve_dc_cancellable(&plane(0.265, 0), &token),
        Err(PdnError::Cancelled)
    );
    assert_eq!(
        PdnError::Cancelled.to_string(),
        "the computation was cancelled"
    );
}

#[test]
fn timing_a_token_cancelled_before_the_start_stops_at_once() {
    let token = CancelToken::new();
    token.cancel();
    let start = Instant::now();
    assert_eq!(
        solve_dc_cancellable(&plane(0.265, 0), &token),
        Err(PdnError::Cancelled)
    );
    assert!(
        start.elapsed() < Duration::from_millis(100),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn an_untouched_token_gives_the_result_of_solve_dc() {
    let pr = plane(4.0, 3);
    let token = CancelToken::new();
    assert_eq!(solve_dc_cancellable(&pr, &token), solve_dc(&pr));
    assert!(!token.is_cancelled());
}

/// Solve a large plane and sixteen more nets to mesh, far more work than the 50 ms before another thread cancels it.
/// Returns the result and the time from the cancel to the return.
fn solve_cancelled_while_it_runs() -> (Result<DcResult, PdnError>, Duration) {
    let pr = plane(0.265, 16);
    let token = CancelToken::new();
    let other = token.clone();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        other.cancel();
        Instant::now()
    });
    let r = solve_dc_cancellable(&pr, &token);
    let done = Instant::now();
    let cancelled_at = stopper.join().expect("joins");
    (r, done.saturating_duration_since(cancelled_at))
}

#[test]
fn a_token_cancelled_from_another_thread_ends_a_running_solve() {
    // a solve that ignores the cancel gives a result here
    assert_eq!(solve_cancelled_while_it_runs().0, Err(PdnError::Cancelled));
}

/// It ends within about one step (here the mesh of one layer) after the cancel.
#[test]
fn timing_a_running_solve_ends_soon_after_the_cancel() {
    let (r, late) = solve_cancelled_while_it_runs();
    assert_eq!(r, Err(PdnError::Cancelled));
    println!("returned {late:?} after the cancel");
    assert!(late < Duration::from_secs(30), "{late:?}");
}
