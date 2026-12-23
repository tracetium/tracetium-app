//! Structural checks of a [`DcProblem`] before any solver runs.

use std::collections::BTreeSet;

use crate::contract::ring_area;
use crate::{DcProblem, DeviceKind, LayerIndex, NetCopper, PdnError, Point, Poly, RegulatorInput};

impl DcProblem {
    /// Checks that the problem is structurally sound: finite and positive physical values, existing layers,
    /// unique ids, device pins that have pads on their nets. Returns the first problem found.
    ///
    /// It does not check copper connectivity; that needs the mesh and is reported by the solver as
    /// [`PdnError::Disconnected`].
    pub fn validate(&self) -> Result<(), PdnError> {
        self.validate_layers()?;
        self.validate_material_and_mesh()?;
        self.validate_limits()?;
        let mut net_keys = BTreeSet::new();
        for (n, net) in self.nets.iter().enumerate() {
            if !net_keys.insert(&net.net) {
                return Err(PdnError::DuplicateId {
                    kind: "net",
                    id: net.net.0.clone(),
                });
            }
            self.validate_net(n, net)?;
        }
        self.validate_devices()
    }

    fn validate_layers(&self) -> Result<(), PdnError> {
        if self.layers.is_empty() {
            return Err(PdnError::MissingData {
                what: "copper layers of the stack-up".into(),
            });
        }
        for (i, layer) in self.layers.iter().enumerate() {
            let field = |name: &str| format!("layers[{i}].{name}");
            if usize::try_from(layer.index.0).ok() != Some(i) {
                return Err(invalid(
                    field("index"),
                    "layers must be listed in index order starting at 0",
                ));
            }
            positive(layer.thickness_m, &field("thickness_m"))?;
            finite(layer.z_m, &field("z_m"))?;
            if i > 0 && layer.z_m >= self.layers[i - 1].z_m {
                return Err(invalid(
                    field("z_m"),
                    "layer heights must fall strictly with the index (layer 0 is the top)",
                ));
            }
        }
        Ok(())
    }

    fn validate_material_and_mesh(&self) -> Result<(), PdnError> {
        positive(self.material.sigma_20, "material.sigma_20")?;
        finite(self.material.alpha, "material.alpha")?;
        finite(self.material.temp_c, "material.temp_c")?;
        if !(self.material.sigma().is_finite() && self.material.sigma() > 0.0) {
            return Err(invalid(
                "material.temp_c",
                "conductivity at this temperature is not positive",
            ));
        }
        positive(self.mesh.max_edge_m, "mesh.max_edge_m")?;
        positive(self.mesh.min_edge_m, "mesh.min_edge_m")?;
        if self.mesh.min_edge_m > self.mesh.max_edge_m {
            return Err(invalid("mesh.min_edge_m", "larger than mesh.max_edge_m"));
        }
        Ok(())
    }

    fn validate_limits(&self) -> Result<(), PdnError> {
        let l = &self.limits;
        for (v, name) in [
            (l.max_drop_fraction, "limits.max_drop_fraction"),
            (l.max_current_density, "limits.max_current_density"),
            (l.max_barrel_current, "limits.max_barrel_current"),
        ] {
            if let Some(v) = v {
                positive(v, name)?;
            }
        }
        Ok(())
    }

    fn layer(&self, layer: LayerIndex, field: impl FnOnce() -> String) -> Result<(), PdnError> {
        let exists = usize::try_from(layer.0).is_ok_and(|i| i < self.layers.len());
        if exists {
            Ok(())
        } else {
            Err(PdnError::UnknownLayer {
                field: field(),
                layer,
            })
        }
    }

    fn validate_net(&self, n: usize, net: &NetCopper) -> Result<(), PdnError> {
        let mut layers = BTreeSet::new();
        for (a, area) in net.areas.iter().enumerate() {
            let at = format!("nets[{n}].areas[{a}]");
            self.layer(area.layer, || format!("{at}.layer"))?;
            if !layers.insert(area.layer) {
                return Err(invalid(
                    format!("{at}.layer"),
                    "a net has at most one area entry per layer",
                ));
            }
            for (p, poly) in area.polys.iter().enumerate() {
                check_poly(poly, &format!("{at}.polys[{p}]"))?;
            }
        }
        let mut barrels = BTreeSet::new();
        for (b, barrel) in net.barrels.iter().enumerate() {
            let at = format!("nets[{n}].barrels[{b}]");
            if !barrels.insert(&barrel.id) {
                return Err(PdnError::DuplicateId {
                    kind: "barrel",
                    id: barrel.id.clone(),
                });
            }
            check_point(barrel.at, &format!("{at}.at"))?;
            positive(barrel.drill_m, &format!("{at}.drill_m"))?;
            positive(barrel.plating_m, &format!("{at}.plating_m"))?;
            if barrel.plating_m * 2.0 > barrel.drill_m {
                return Err(invalid(
                    format!("{at}.plating_m"),
                    "plating closes the hole; more than half the drill",
                ));
            }
            self.layer(barrel.from, || format!("{at}.from"))?;
            self.layer(barrel.to, || format!("{at}.to"))?;
            if barrel.from >= barrel.to {
                return Err(invalid(
                    format!("{at}.to"),
                    "a barrel must span at least two layers, from < to",
                ));
            }
        }
        let mut pads = BTreeSet::new();
        for (t, term) in net.terminals.iter().enumerate() {
            let at = format!("nets[{n}].terminals[{t}]");
            if !pads.insert(&term.pad_id) {
                return Err(PdnError::DuplicateId {
                    kind: "pad",
                    id: term.pad_id.clone(),
                });
            }
            if term.contacts.is_empty() {
                return Err(PdnError::MissingData {
                    what: format!("{at}: pad {} has no contact patch", term.pad_id),
                });
            }
            for (c, contact) in term.contacts.iter().enumerate() {
                self.layer(contact.layer, || format!("{at}.contacts[{c}].layer"))?;
                check_poly(&contact.poly, &format!("{at}.contacts[{c}].poly"))?;
            }
        }
        Ok(())
    }

    fn validate_devices(&self) -> Result<(), PdnError> {
        let mut ids = BTreeSet::new();
        for (d, dev) in self.devices.iter().enumerate() {
            let at = format!("devices[{d}]");
            if !ids.insert(&dev.id) {
                return Err(PdnError::DuplicateId {
                    kind: "device",
                    id: dev.id.0.clone(),
                });
            }
            match &dev.kind {
                DeviceKind::VoltageSource { v, r_out, .. } => {
                    finite(*v, &format!("{at}.v"))?;
                    non_negative(*r_out, &format!("{at}.r_out"))?;
                }
                DeviceKind::CurrentSink { i, .. } => finite(*i, &format!("{at}.i"))?,
                DeviceKind::Resistor { r, .. } => positive(*r, &format!("{at}.r"))?,
                DeviceKind::Series { r, v_drop, .. } => {
                    non_negative(*r, &format!("{at}.r"))?;
                    finite(*v_drop, &format!("{at}.v_drop"))?;
                }
                DeviceKind::Regulator {
                    v_out,
                    r_out,
                    input,
                    ..
                } => {
                    finite(*v_out, &format!("{at}.v_out"))?;
                    non_negative(*r_out, &format!("{at}.r_out"))?;
                    match input {
                        RegulatorInput::Efficiency(e) => {
                            positive(*e, &format!("{at}.input"))?;
                            if *e > 1.0 {
                                return Err(invalid(format!("{at}.input"), "efficiency above 1"));
                            }
                        }
                        RegulatorInput::Bias(i) => non_negative(*i, &format!("{at}.input"))?,
                    }
                }
            }
            for term in dev.kind.terminals() {
                let Some(net) = self.nets.iter().find(|n| n.net == term.net) else {
                    return Err(PdnError::UnknownNet {
                        device: dev.id.clone(),
                        net: term.net.clone(),
                    });
                };
                if term.pins.is_empty() {
                    return Err(PdnError::MissingData {
                        what: format!("{at}: a terminal on net {} lists no pins", term.net.0),
                    });
                }
                for pin in &term.pins {
                    if !net.terminals.iter().any(|t| &t.pin == pin) {
                        return Err(PdnError::MissingData {
                            what: format!(
                                "{at}: pin {}.{} has no pad on net {}",
                                pin.component, pin.pin, term.net.0
                            ),
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

fn invalid(field: impl Into<String>, reason: &str) -> PdnError {
    PdnError::InvalidInput {
        field: field.into(),
        reason: reason.into(),
    }
}

fn finite(v: f64, field: &str) -> Result<(), PdnError> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(invalid(field, "not a finite number"))
    }
}

fn positive(v: f64, field: &str) -> Result<(), PdnError> {
    finite(v, field)?;
    if v > 0.0 {
        Ok(())
    } else {
        Err(invalid(field, "must be greater than zero"))
    }
}

fn non_negative(v: f64, field: &str) -> Result<(), PdnError> {
    finite(v, field)?;
    if v >= 0.0 {
        Ok(())
    } else {
        Err(invalid(field, "must not be negative"))
    }
}

fn check_point(p: Point, field: &str) -> Result<(), PdnError> {
    finite(p.x, field)?;
    finite(p.y, field)
}

fn check_ring(ring: &[Point], field: &str) -> Result<(), PdnError> {
    if ring.len() < 3 {
        return Err(invalid(field, "a ring needs at least 3 points"));
    }
    for (i, p) in ring.iter().enumerate() {
        check_point(*p, &format!("{field}[{i}]"))?;
    }
    if ring_area(ring) == 0.0 {
        return Err(invalid(field, "ring has zero area"));
    }
    Ok(())
}

fn check_poly(poly: &Poly, field: &str) -> Result<(), PdnError> {
    check_ring(&poly.outer, &format!("{field}.outer"))?;
    for (h, hole) in poly.holes.iter().enumerate() {
        check_ring(hole, &format!("{field}.holes[{h}]"))?;
    }
    if poly.area_m2() <= 0.0 {
        return Err(invalid(field, "holes cover the whole outer ring"));
    }
    Ok(())
}
