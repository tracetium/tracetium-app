//! Turns the inputs of a DC case into the contract types of `tr-pdn`.

use tr_pdn::{
    Barrel, CopperLayer, DcProblem, Device, DeviceId, DeviceKind, DeviceTerminal, LayerContact,
    LayerCopper, LayerIndex, Limits, Material, MeshSettings, NetCopper, NetKey, PinRef, Point,
    Poly, RegulatorInput, Terminal,
};

use crate::shape::circle;
use crate::{BarrelInput, DcModel, DeviceInput, Hole, NetInput, ARC_CORNERS};

/// Contract form of a pin written as `component.pin`.
pub(crate) fn pin_ref(pin: &str) -> PinRef {
    let (component, number) = pin.split_once('.').unwrap_or((pin, ""));
    PinRef::new(component, number)
}

impl DcModel {
    /// The case as a problem for a solver; the mesh is the caller's choice, the only limit is that of the case.
    pub fn problem(&self, mesh: MeshSettings) -> DcProblem {
        DcProblem {
            layers: self
                .layers
                .iter()
                .map(|l| CopperLayer {
                    index: LayerIndex(l.index),
                    thickness_m: l.thickness_m,
                    z_m: l.z_m,
                })
                .collect(),
            nets: self.nets.iter().map(net_copper).collect(),
            devices: self.devices.iter().map(|d| self.device(d)).collect(),
            material: Material {
                sigma_20: self.material.sigma_20_s_per_m,
                alpha: self.material.alpha_per_k,
                temp_c: self.material.temp_c,
            },
            mesh,
            limits: Limits {
                max_drop_fraction: self.max_drop_fraction,
                ..Limits::default()
            },
        }
    }

    /// Name of the net a pin lies on.
    pub fn net_of(&self, pin: &str) -> Option<&str> {
        let on = |n: &&NetInput| n.terminals.iter().any(|t| t.pin == pin);
        self.nets.iter().find(on).map(|n| n.name.as_str())
    }

    /// Pins of one side of a device. A pin without a pad goes to the first net, where a solver must miss it.
    fn side(&self, pins: &[String]) -> DeviceTerminal {
        let known = pins.iter().find_map(|p| self.net_of(p));
        let net = known.or(self.nets.first().map(|n| n.name.as_str()));
        DeviceTerminal {
            net: NetKey(net.unwrap_or_default().to_string()),
            pins: pins.iter().map(|p| pin_ref(p)).collect(),
        }
    }

    fn device(&self, d: &DeviceInput) -> Device {
        let (id, kind) = match d {
            DeviceInput::VoltageSource {
                id,
                plus,
                minus,
                v,
                r_out_ohm,
            } => (
                id,
                DeviceKind::VoltageSource {
                    v: *v,
                    r_out: *r_out_ohm,
                    pos: self.side(plus),
                    neg: self.side(minus),
                },
            ),
            DeviceInput::CurrentSink {
                id,
                plus,
                minus,
                i_a,
            } => (
                id,
                DeviceKind::CurrentSink {
                    i: *i_a,
                    pos: self.side(plus),
                    neg: self.side(minus),
                },
            ),
            DeviceInput::Series {
                id,
                plus,
                minus,
                r_ohm,
                v_drop,
            } => (
                id,
                DeviceKind::Series {
                    r: *r_ohm,
                    v_drop: *v_drop,
                    a: self.side(plus),
                    b: self.side(minus),
                },
            ),
            DeviceInput::Regulator {
                id,
                input,
                output,
                ground,
                output_ground,
                v_out,
                r_out_ohm,
                efficiency,
            } => (
                id,
                DeviceKind::Regulator {
                    v_out: *v_out,
                    r_out: *r_out_ohm,
                    input: RegulatorInput::Efficiency(*efficiency),
                    in_pos: self.side(input),
                    in_neg: self.side(ground),
                    out_pos: self.side(output),
                    out_neg: self.side(output_ground.as_ref().unwrap_or(ground)),
                },
            ),
        };
        Device {
            id: DeviceId(id.clone()),
            kind,
        }
    }
}

/// Cuts the drilled hole of a barrel into the copper it passes: into the polygon of each layer whose outline holds
/// the whole hole, unless the barrel stands in an opening of that polygon.
fn cut_hole(areas: &mut [LayerCopper], b: &BarrelInput) {
    let r = b.drill_m / 2.0;
    let mut hole = match b.hole {
        None => circle(b.at, r, ARC_CORNERS),
        Some(Hole::Polygon { corners }) => {
            let n = usize::try_from(corners).unwrap_or(ARC_CORNERS);
            let step = std::f64::consts::TAU / n as f64;
            circle(b.at, r * (step / step.sin()).sqrt(), n)
        }
        Some(Hole::Slot { length_m, width_m }) => {
            let half = (length_m - width_m) / 2.0;
            circle(b.at, width_m / 2.0, ARC_CORNERS)
                .into_iter()
                .map(|p| Point::new(p.x + half.copysign(p.x - b.at[0]), p.y))
                .collect()
        }
    };
    hole.reverse();
    let passed = |a: &&mut LayerCopper| (b.from..=b.to).contains(&a.layer.0);
    for area in areas.iter_mut().filter(passed) {
        let at = Point::new(b.at[0], b.at[1]);
        let around = |p: &&mut Poly| {
            hole.iter().all(|q| ring_contains(&p.outer, *q))
                && !p.holes.iter().any(|h| ring_contains(h, at))
        };
        if let Some(poly) = area.polys.iter_mut().find(around) {
            poly.holes.push(hole.clone());
        }
    }
}

/// Even-odd test of a point against a ring.
fn ring_contains(ring: &[Point], p: Point) -> bool {
    let next = ring.iter().cycle().skip(1);
    let crossings = ring.iter().zip(next).filter(|(a, b)| {
        (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x)
    });
    crossings.count() % 2 == 1
}

fn net_copper(n: &NetInput) -> NetCopper {
    let mut areas: Vec<LayerCopper> = Vec::new();
    for c in &n.copper {
        let layer = LayerIndex(c.layer);
        match areas.iter_mut().find(|a| a.layer == layer) {
            Some(a) => a.polys.push(c.shape.poly()),
            None => areas.push(LayerCopper {
                layer,
                polys: vec![c.shape.poly()],
            }),
        }
    }
    for b in &n.barrels {
        cut_hole(&mut areas, b);
    }
    NetCopper {
        net: NetKey(n.name.clone()),
        areas,
        barrels: n
            .barrels
            .iter()
            .map(|b| Barrel {
                id: b.id.clone(),
                at: Point::new(b.at[0], b.at[1]),
                drill_m: b.drill_m,
                plating_m: b.plating_m,
                from: LayerIndex(b.from),
                to: LayerIndex(b.to),
            })
            .collect(),
        terminals: n
            .terminals
            .iter()
            .map(|t| Terminal {
                soldered: None,
                pad_id: t.pin.clone(),
                pin: pin_ref(&t.pin),
                contacts: t
                    .contacts
                    .iter()
                    .map(|c| LayerContact {
                        layer: LayerIndex(c.layer),
                        poly: c.shape.poly(),
                    })
                    .collect(),
            })
            .collect(),
    }
}
