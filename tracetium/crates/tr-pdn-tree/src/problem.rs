//! The devices of a document as the solvers take them ([`tr_pdn::Device`]), in SI units.

use tr_conn::Netlist;
use tr_pdn::{
    Assumption, Device, DeviceId, DeviceTerminal, Material, MeshSettings, NetKey, PdnError, PinRef,
};

use crate::link;
use crate::settings::{
    Copper, Detail, DeviceKind, Limit, Limits, LoadCurrent, Pins, PowerDevice, PowerNet,
    PowerNetwork, RegulatorInput, ASSUMED_TEMPERATURE_MC,
};

/// Turns the document's devices into contract devices, in document order.
///
/// `net_key` gives the key the copper extractor chose for a net. Components take the designator they have in
/// `netlist` now. A load with a current per pin becomes one sink per pin, `<device id>/<pin>`; the return pins of
/// each stay the load's whole return.
///
/// Nothing is guessed: a value, component or net that is missing is a [`PdnError::MissingData`] naming it. Run
/// [`crate::check::check`] first to list all of them.
pub fn devices(
    doc: &PowerNetwork,
    netlist: &Netlist,
    net_key: &dyn Fn(&PowerNet) -> Option<NetKey>,
) -> Result<Vec<Device>, PdnError> {
    let mut out = Vec::new();
    for d in &doc.devices {
        let one = One {
            doc,
            device: d,
            designator: match link::component(netlist, &d.component) {
                Some((c, _)) => &c.designator,
                None => {
                    return Err(missing(format!(
                        "component {} in the schematic",
                        d.component.designator
                    )))
                }
            },
            net_key,
        };
        one.push(&mut out)?;
    }
    Ok(out)
}

/// The document's limits in SI units: fraction of the rail voltage, A/m², A. An estimate counts
/// like a value ([`limit_assumptions`] names it); an emptied limit stays unchecked.
pub fn limits(limits: &Limits) -> tr_pdn::Limits {
    let si = |limit: Limit, per_unit: f64| limit.value().map(|v| v as f64 / per_unit);
    tr_pdn::Limits {
        max_drop_fraction: si(limits.max_drop_ppm, 1e6),
        max_current_density: si(limits.max_current_density, 1.0),
        max_barrel_current: si(limits.max_barrel_current_ua, 1e6),
    }
}

/// Material of the copper at the document's temperature.
pub fn material(copper: &Copper) -> Material {
    let mc = copper.temperature_mc.unwrap_or(ASSUMED_TEMPERATURE_MC);
    Material::annealed_copper(mc as f64 / 1e3)
}

/// Thickness of the copper on hole walls in metres, `None` when it is not given.
pub fn plating(copper: &Copper) -> Option<f64> {
    copper.plating_nm.map(|nm| nm as f64 / 1e9)
}

/// Mesh edges of a choice of detail. The lengths are this crate's own choice (UNVERIFIED on real boards): `Normal`
/// puts four elements across a track of 2 mm.
pub fn mesh(detail: Detail) -> MeshSettings {
    let (max_mm, min_mm) = match detail {
        Detail::Coarse => (1.0, 0.1),
        Detail::Normal => (0.5, 0.05),
        Detail::Fine => (0.25, 0.025),
    };
    MeshSettings {
        max_edge_m: max_mm / 1e3,
        min_edge_m: min_mm / 1e3,
    }
}

/// Code of the assumption of [`copper_assumptions`].
pub const TEMPERATURE_ASSUMED: &str = "copper-temperature";

/// The copper temperature as an assumption while the user has not given one.
pub fn copper_assumptions(copper: &Copper) -> Vec<Assumption> {
    let text = format!(
        "copper at {} °C, no temperature was given; hotter copper has a higher resistance (about 0.4 % per °C)",
        ASSUMED_TEMPERATURE_MC / 1000
    );
    match copper.temperature_mc {
        None => vec![Assumption::new(TEMPERATURE_ASSUMED, text)],
        Some(_) => Vec::new(),
    }
}

/// Code of the assumptions of [`limit_assumptions`].
pub const LIMIT_ESTIMATE: &str = "limit-estimate";

/// One assumption for every limit that is still an estimate, to be shown with the result: a verdict against it is not
/// the user's own.
pub fn limit_assumptions(limits: &Limits) -> Vec<Assumption> {
    limits
        .entries()
        .into_iter()
        .filter(|(_, limit)| limit.is_estimate())
        .map(|(about, limit)| {
            let mut detail = format!("{} is an estimate", about.key);
            // the reason belongs to today's number; an older document may hold another one
            if limit.value() == Some(about.value) {
                detail.push_str(&format!(" ({})", about.reason));
            }
            Assumption::new(LIMIT_ESTIMATE, detail)
        })
        .collect()
}

fn missing(what: String) -> PdnError {
    PdnError::MissingData { what }
}

struct One<'a> {
    doc: &'a PowerNetwork,
    device: &'a PowerDevice,
    designator: &'a str,
    net_key: &'a dyn Fn(&PowerNet) -> Option<NetKey>,
}

impl One<'_> {
    fn terminal(&self, t: &Pins) -> Result<DeviceTerminal, PdnError> {
        let net = self
            .doc
            .net(t.net)
            .ok_or_else(|| missing(format!("net {} in the settings", t.net)))?;
        Ok(DeviceTerminal {
            net: (self.net_key)(net)
                .ok_or_else(|| missing(format!("copper of net {}", net.net)))?,
            pins: t
                .pins
                .iter()
                .map(|p| PinRef::new(self.designator, p))
                .collect(),
        })
    }

    /// `value` counted in `per_unit` parts of the SI unit. A division, so 1 200 000 µV is exactly the `f64` 1.2.
    fn si(&self, value: Option<i64>, per_unit: f64, what: &str) -> Result<f64, PdnError> {
        value
            .map(|v| v as f64 / per_unit)
            .ok_or_else(|| missing(format!("{what} of {}", self.designator)))
    }

    fn push(&self, out: &mut Vec<Device>) -> Result<(), PdnError> {
        let id = self.device.id.to_string();
        let kind = match &self.device.kind {
            DeviceKind::Source {
                v_uv,
                r_out_uohm,
                pos,
                neg,
            } => tr_pdn::DeviceKind::VoltageSource {
                v: self.si(*v_uv, 1e6, "voltage")?,
                r_out: self.si(*r_out_uohm, 1e6, "output resistance")?,
                pos: self.terminal(pos)?,
                neg: self.terminal(neg)?,
            },
            DeviceKind::Regulator {
                v_out_uv,
                r_out_uohm,
                input,
                in_pos,
                in_neg,
                out_pos,
                out_neg,
            } => tr_pdn::DeviceKind::Regulator {
                v_out: self.si(*v_out_uv, 1e6, "output voltage")?,
                r_out: self.si(*r_out_uohm, 1e6, "output resistance")?,
                input: match input {
                    RegulatorInput::Efficiency { ppm } => {
                        tr_pdn::RegulatorInput::Efficiency(self.si(*ppm, 1e6, "efficiency")?)
                    }
                    RegulatorInput::Bias { na } => {
                        tr_pdn::RegulatorInput::Bias(self.si(*na, 1e9, "bias current")?)
                    }
                },
                in_pos: self.terminal(in_pos)?,
                in_neg: self.terminal(in_neg)?,
                out_pos: self.terminal(out_pos)?,
                out_neg: self.terminal(out_neg)?,
            },
            DeviceKind::Load {
                current: LoadCurrent::PerPin(currents),
                pos,
                neg,
            } => {
                for (pin, ua) in currents {
                    let mut one_pin = self.terminal(pos)?;
                    one_pin.pins.retain(|p| p.pin == *pin);
                    out.push(Device {
                        id: DeviceId(format!("{id}/{pin}")),
                        kind: tr_pdn::DeviceKind::CurrentSink {
                            i: self.si(*ua, 1e6, &format!("current of pin {pin}"))?,
                            pos: one_pin,
                            neg: self.terminal(neg)?,
                        },
                    });
                }
                return Ok(());
            }
            DeviceKind::Load {
                current: LoadCurrent::Total(ua),
                pos,
                neg,
            } => tr_pdn::DeviceKind::CurrentSink {
                i: self.si(*ua, 1e6, "current")?,
                pos: self.terminal(pos)?,
                neg: self.terminal(neg)?,
            },
            DeviceKind::Series {
                r_uohm,
                v_drop_uv,
                a,
                b,
            } => tr_pdn::DeviceKind::Series {
                r: self.si(*r_uohm, 1e6, "resistance")?,
                v_drop: self.si(*v_drop_uv, 1e6, "voltage drop")?,
                a: self.terminal(a)?,
                b: self.terminal(b)?,
            },
        };
        out.push(Device {
            id: DeviceId(id),
            kind,
        });
        Ok(())
    }
}
