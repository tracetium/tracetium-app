//! Cancelling a running computation from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A flag that asks a running [`crate::solve_dc_cancellable`] to stop. Clones share the flag: keep one, hand one to
/// the thread that computes, and call [`CancelToken::cancel`] when the result is no longer wanted. The computation
/// then returns [`crate::PdnError::Cancelled`] at its next check, within one step of its iterative solver or one
/// mesh of a copper layer.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A token that is not cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks every computation holding a clone of this token to stop. It cannot be undone.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether [`CancelToken::cancel`] was called on this token or a clone of it.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use crate::solve::solve_with;
    use crate::*;

    const MM: f64 = 1e-3;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Poly {
        Poly::rect(Point::new(x0 * MM, y0 * MM), Point::new(x1 * MM, y1 * MM))
    }

    fn net(name: &str, layer: u32, pads: [(&str, f64); 2]) -> NetCopper {
        NetCopper {
            net: NetKey(name.into()),
            areas: vec![LayerCopper {
                layer: LayerIndex(layer),
                polys: vec![rect(0.0, 0.0, 20.0, 4.0)],
            }],
            barrels: vec![],
            terminals: pads
                .iter()
                .map(|&(c, x)| Terminal {
                    soldered: None,
                    pad_id: format!("{c}-{name}"),
                    pin: PinRef::new(c, name),
                    contacts: vec![LayerContact {
                        layer: LayerIndex(layer),
                        poly: rect(x, 0.0, x + 1.0, 4.0),
                    }],
                })
                .collect(),
        }
    }

    fn dt(net: &str, c: &str) -> DeviceTerminal {
        DeviceTerminal {
            net: NetKey(net.into()),
            pins: vec![PinRef::new(c, net)],
        }
    }

    fn problem() -> DcProblem {
        let layer = |i: u32, z: f64| CopperLayer {
            index: LayerIndex(i),
            thickness_m: 35e-6,
            z_m: z * MM,
        };
        DcProblem {
            layers: vec![layer(0, 1.6), layer(1, 0.0)],
            nets: vec![
                net("p", 0, [("J", 0.0), ("L", 19.0)]),
                net("g", 1, [("J", 0.0), ("L", 19.0)]),
            ],
            devices: vec![
                Device {
                    id: DeviceId("s".into()),
                    kind: DeviceKind::VoltageSource {
                        v: 5.0,
                        r_out: 0.0,
                        pos: dt("p", "J"),
                        neg: dt("g", "J"),
                    },
                },
                Device {
                    id: DeviceId("l".into()),
                    kind: DeviceKind::CurrentSink {
                        i: 1.0,
                        pos: dt("p", "L"),
                        neg: dt("g", "L"),
                    },
                },
            ],
            material: Material::annealed_copper(20.0),
            mesh: MeshSettings {
                max_edge_m: 2.0 * MM,
                min_edge_m: 0.04 * MM,
            },
            limits: Limits::default(),
        }
    }

    #[test]
    fn a_cancel_after_the_last_numerical_step_still_ends_in_cancelled() {
        let pr = problem();
        // how often a whole solve asks, and on which ask the result assembly starts (the numerics are done then)
        let asks = Cell::new(0usize);
        let whole = solve_with(&pr, &|| {
            asks.set(asks.get() + 1);
            false
        });
        assert!(whole.is_ok());
        let total = asks.get();
        assert!(total > 4, "{total}");
        // a cancel that arrives at any of the asks, the last ones included (in and after the result assembly),
        // ends in Cancelled and never in a finished result
        for at in 1..=total {
            let n = Cell::new(0usize);
            let r = solve_with(&pr, &|| {
                n.set(n.get() + 1);
                n.get() >= at
            });
            assert!(
                matches!(r, Err(PdnError::Cancelled)),
                "cancel at ask {at} of {total}: {r:?}"
            );
        }
    }

    /// 12 V and a chain of `count` 1 Ω parts, each net after a part loaded with a little current: one supply whose
    /// roles cross many parts, so the role judgement has work of its own
    fn chain(count: usize) -> DcProblem {
        let mut pr = problem();
        let names: Vec<String> = (0..=count).map(|k| format!("n{k}")).collect();
        pr.nets = std::iter::once(net("g", 1, [("J", 0.0), ("L", 19.0)]))
            .chain(names.iter().enumerate().map(|(k, n)| {
                let mut c = net(n, 0, [("A", 0.0), ("B", 19.0)]);
                for a in &mut c.areas {
                    a.polys = vec![rect(0.0, 6.0 * k as f64, 20.0, 6.0 * k as f64 + 4.0)];
                }
                for (t, x) in c.terminals.iter_mut().zip([0.0, 19.0]) {
                    t.contacts[0].poly = rect(x, 6.0 * k as f64, x + 1.0, 6.0 * k as f64 + 4.0);
                }
                c
            }))
            .collect();
        let pin = |net: &str, c: &str| DeviceTerminal {
            net: NetKey(net.into()),
            pins: vec![PinRef::new(c, net)],
        };
        pr.nets[0].terminals.clear();
        let mut ground_pads = Vec::new();
        let mut devices = vec![Device {
            id: DeviceId("s".into()),
            kind: DeviceKind::VoltageSource {
                v: 12.0,
                r_out: 0.0,
                pos: pin("n0", "A"),
                neg: DeviceTerminal {
                    net: NetKey("g".into()),
                    pins: vec![PinRef::new("S", "g")],
                },
            },
        }];
        ground_pads.push(("S".to_string(), 0.0));
        for k in 0..count {
            let (a, b) = (format!("n{k}"), format!("n{}", k + 1));
            devices.push(Device {
                id: DeviceId(format!("r{k}")),
                kind: DeviceKind::Series {
                    r: 1.0,
                    v_drop: 0.0,
                    a: pin(&a, "B"),
                    b: pin(&b, "A"),
                },
            });
            let lc = format!("L{k}");
            devices.push(Device {
                id: DeviceId(format!("l{k}")),
                kind: DeviceKind::CurrentSink {
                    i: 1e-4,
                    pos: pin(&b, "B"),
                    neg: DeviceTerminal {
                        net: NetKey("g".into()),
                        pins: vec![PinRef::new(&lc, "g")],
                    },
                },
            });
            ground_pads.push((lc, 0.2 + 18.0 * (k + 1) as f64 / count as f64));
        }
        let g = &mut pr.nets[0];
        for a in &mut g.areas {
            a.polys = vec![rect(-2.0, -10.0, 20.0, -6.0)];
        }
        for (c, x) in ground_pads {
            g.terminals.push(Terminal {
                soldered: None,
                pad_id: format!("{c}-g"),
                pin: PinRef::new(&c, "g"),
                contacts: vec![LayerContact {
                    layer: LayerIndex(1),
                    poly: rect(x - 0.1, -10.0, x + 0.1, -6.0),
                }],
            });
        }
        pr.devices = devices;
        pr
    }

    #[test]
    fn a_cancel_during_the_role_judgement_stops_it_at_its_next_ask() {
        let pr = chain(40);
        let inside = Cell::new(0usize);
        let whole = solve_with(&pr, &|| {
            if crate::solve::JUDGING.with(|j| j.get()) {
                inside.set(inside.get() + 1);
            }
            false
        });
        assert!(whole.is_ok(), "{whole:?}");
        // the judgement asks while it works, not only before and after it
        assert!(inside.get() > 40, "{}", inside.get());
        // cancelled at its first ask inside, the solve asks once more and ends
        let cancelled = Cell::new(false);
        let after = Cell::new(0usize);
        let r = solve_with(&pr, &|| {
            if cancelled.get() {
                after.set(after.get() + 1);
                return true;
            }
            if crate::solve::JUDGING.with(|j| j.get()) {
                cancelled.set(true);
            }
            false
        });
        assert!(matches!(r, Err(PdnError::Cancelled)), "{r:?}");
        assert_eq!(after.get(), 1);
    }
}
