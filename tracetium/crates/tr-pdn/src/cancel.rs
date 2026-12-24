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
}
