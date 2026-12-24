//! Random arrangements of a through-hole pad, its hole and vias in and beside it, on two or four layers: with its
//! lead's soldered layer given, the solve never fails where it succeeds without it (a soldered layer may split the
//! pad's layers only where copper and plating join them anyway).

use tr_pdn::*;

const MM: f64 = 1e-3;

fn p(x: f64, y: f64) -> Point {
    Point::new(x * MM, y * MM)
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Poly {
    Poly::rect(p(x0, y0), p(x1, y1))
}

fn circ(cx: f64, cy: f64, r: f64) -> Vec<Point> {
    (0..32)
        .rev()
        .map(|k| {
            let a = k as f64 * std::f64::consts::TAU / 32.0;
            p(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

fn key(s: &str) -> NetKey {
    NetKey(s.into())
}

fn dt(net: &str, c: &str, pin: &str) -> DeviceTerminal {
    DeviceTerminal {
        net: key(net),
        pins: vec![PinRef::new(c, pin)],
    }
}

/// Small deterministic generator (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, p: f64) -> bool {
        (self.next() % 1_000_000) as f64 / 1e6 < p
    }
}

/// How the pad's hole is made.
#[derive(Debug, Clone, Copy)]
enum Hole {
    None,
    Plated,
    Unplated,
}

/// One arrangement: the layers, the pad's land on each (None, 1.8 mm or 3 mm; always 3 mm on top, where its track
/// comes in), the hole, and vias at x 17.9 or 20.1 mm with their first and last layer.
#[derive(Debug, Clone)]
struct Arrangement {
    layers: usize,
    land: Vec<Option<f64>>,
    hole: Hole,
    vias: Vec<(f64, u32, u32)>,
}

fn arrangement(rng: &mut Rng) -> Arrangement {
    let layers = if rng.chance(0.5) { 2 } else { 4 };
    let mut land: Vec<Option<f64>> = (0..layers)
        .map(|_| match rng.below(3) {
            0 => None,
            1 => Some(1.8),
            _ => Some(3.0),
        })
        .collect();
    land[0] = Some(3.0);
    if land.iter().flatten().count() < 2 {
        land[layers - 1] = Some(1.8);
    }
    let hole = match rng.below(3) {
        0 => Hole::None,
        1 => Hole::Plated,
        _ => Hole::Unplated,
    };
    let vias = (0..rng.below(3))
        .map(|_| {
            let x = if rng.chance(0.5) { 17.9 } else { 20.1 };
            let a = rng.below(layers) as u32;
            let mut b = rng.below(layers) as u32;
            if b == a {
                b = if a == 0 { 1 } else { a - 1 };
            }
            (x, a.min(b), a.max(b))
        })
        .collect();
    Arrangement {
        layers,
        land,
        hole,
        vias,
    }
}

fn layers(n: usize) -> Vec<CopperLayer> {
    (0..n)
        .map(|i| CopperLayer {
            index: LayerIndex(i as u32),
            thickness_m: 35e-6,
            z_m: 1.6 * MM * (1.0 - i as f64 / (n - 1) as f64),
        })
        .collect()
}

fn solve(a: &Arrangement, soldered: Option<u32>) -> Result<DcResult, PdnError> {
    let drilled = |mut q: Poly| {
        if !matches!(a.hole, Hole::None) {
            q.holes.push(circ(19.0, 2.0, 0.5));
        }
        q
    };
    let land_poly = |w: f64| {
        drilled(rect(
            19.0 - w / 2.0,
            2.0 - w / 2.0,
            19.0 + w / 2.0,
            2.0 + w / 2.0,
        ))
    };
    let mut areas = Vec::new();
    let mut contacts = Vec::new();
    for (l, w) in a.land.iter().enumerate() {
        let layer = LayerIndex(l as u32);
        let mut polys = Vec::new();
        if l == 0 {
            // the track and the 3 mm land in one piece
            polys.push(drilled(rect(0.0, 0.5, 20.5, 3.5)));
        } else if let Some(w) = w {
            polys.push(land_poly(*w));
        }
        if let Some(w) = w {
            contacts.push(LayerContact {
                layer,
                poly: land_poly(*w),
            });
        }
        // a via's land where the pad's land does not reach it: an island of its own
        for &(x, from, to) in &a.vias {
            let covered = w.is_some_and(|w| (x - 19.0).abs() + 0.15 < w / 2.0);
            if (from as usize..=to as usize).contains(&l) && !covered && l != 0 {
                polys.push(rect(x - 0.15, 1.85, x + 0.15, 2.15));
            }
        }
        if !polys.is_empty() {
            areas.push(LayerCopper { layer, polys });
        }
    }
    let mut barrels = Vec::new();
    if matches!(a.hole, Hole::Plated) {
        barrels.push(Barrel {
            id: "pad:L.1".into(),
            at: p(19.0, 2.0),
            drill_m: 1.0 * MM,
            plating_m: 25e-6,
            from: LayerIndex(0),
            to: LayerIndex(a.layers as u32 - 1),
        });
    }
    for (k, &(x, from, to)) in a.vias.iter().enumerate() {
        barrels.push(Barrel {
            id: format!("via:{k}"),
            at: p(x, 2.0),
            drill_m: 0.2 * MM,
            plating_m: 20e-6,
            from: LayerIndex(from),
            to: LayerIndex(to),
        });
    }
    let hot = NetCopper {
        net: key("p"),
        areas,
        barrels,
        terminals: vec![
            Terminal {
                soldered: None,
                pad_id: "pad:J.1".into(),
                pin: PinRef::new("J", "1"),
                contacts: vec![LayerContact {
                    layer: LayerIndex(0),
                    poly: rect(0.0, 0.5, 1.0, 3.5),
                }],
            },
            Terminal {
                soldered: soldered.map(LayerIndex),
                pad_id: "pad:L.1".into(),
                pin: PinRef::new("L", "1"),
                contacts,
            },
        ],
    };
    let bottom = LayerIndex(a.layers as u32 - 1);
    let ground_pad = |c: &str, x: f64| Terminal {
        soldered: None,
        pad_id: format!("pad:{c}.2"),
        pin: PinRef::new(c, "2"),
        contacts: vec![LayerContact {
            layer: bottom,
            poly: rect(x, 10.0, x + 1.0, 14.0),
        }],
    };
    let gnd = NetCopper {
        net: key("gnd"),
        areas: vec![LayerCopper {
            layer: bottom,
            polys: vec![rect(0.0, 10.0, 20.0, 14.0)],
        }],
        barrels: vec![],
        terminals: vec![ground_pad("J", 0.0), ground_pad("L", 19.0)],
    };
    solve_dc(&DcProblem {
        layers: layers(a.layers),
        nets: vec![hot, gnd],
        devices: vec![
            Device {
                id: DeviceId("s".into()),
                kind: DeviceKind::VoltageSource {
                    v: 5.0,
                    r_out: 0.0,
                    pos: dt("p", "J", "1"),
                    neg: dt("gnd", "J", "2"),
                },
            },
            Device {
                id: DeviceId("l".into()),
                kind: DeviceKind::CurrentSink {
                    i: 1.0,
                    pos: dt("p", "L", "1"),
                    neg: dt("gnd", "L", "2"),
                },
            },
        ],
        material: Material::annealed_copper(20.0),
        mesh: MeshSettings {
            max_edge_m: 0.5 * MM,
            min_edge_m: 0.01 * MM,
        },
        limits: Limits::default(),
    })
}

#[test]
fn a_soldered_layer_never_makes_a_solvable_pad_fail() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut split, mut held, mut skipped) = (0, 0, 0);
    for case in 0..200 {
        let a = arrangement(&mut rng);
        if solve(&a, None).is_err() {
            skipped += 1;
            continue;
        }
        let with: Vec<u32> = (0..a.layers as u32)
            .filter(|&l| a.land[l as usize].is_some())
            .collect();
        for l in with {
            let r = solve(&a, Some(l));
            let r = match r {
                Ok(r) => r,
                Err(e) => panic!("case {case}, soldered on {l}: {e}\n{a:?}"),
            };
            let named = r
                .assumptions
                .iter()
                .any(|x| x.code == Assumption::PAD_PLATING_NOT_CHECKED);
            if named {
                held += 1;
            } else {
                split += 1;
            }
        }
    }
    // the arrangements reach both outcomes, and nearly all solve without a soldered layer
    assert!(split > 20 && held > 20, "split {split}, held {held}");
    assert!(skipped < 20, "{skipped}");
}
