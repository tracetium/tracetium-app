//! The changes the panel makes, each one undo step of the setup.

use tr_model::our_id::{IdSource, OurId};
use tr_pdn_tree::edit::{self, Part};
use tr_pdn_tree::impedance::ImpedanceInput;
use tr_pdn_tree::settings::{
    ComponentRef, Detail, DeviceKind, Limit, LoadCurrent, NetRole, PowerNetwork, RegulatorInput,
    LIMIT_ESTIMATES,
};

use super::setup::Basis;

/// A number of a device.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Field {
    /// Voltage of a source or output voltage of a regulator.
    Voltage,
    OutputResistance,
    MaxCurrent,
    Efficiency,
    OwnConsumption,
    Current,
    PinCurrent(String),
    Resistance,
    Drop,
}

/// Which of the three limits, in the order of [`LIMIT_ESTIMATES`].
pub type LimitIndex = usize;

/// One change of a setup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Take nets in, or give them another role.
    Take(Vec<(String, NetRole)>),
    /// Take a net out.
    Drop(String),
    AddPart(ComponentRef, OurId, Part),
    SetPart(OurId, Part),
    Swap(OurId),
    Ignore(ComponentRef),
    Unignore(ComponentRef),
    /// Take an ignored component back as this kind.
    TakeBack(ComponentRef, Part),
    Value(OurId, Field, Option<i64>),
    /// The current of a load for each pin, or for the whole load.
    PerPin(OurId, bool),
    /// A regulator that loses its current times the voltage difference, or one with an efficiency.
    Linear(OurId, bool),
    Limit(LimitIndex, Limit),
    Temperature(Option<i64>),
    Plating(Option<i64>),
    Detail(Detail),
    /// The impedance input of its supply net, whole.
    Impedance(Box<ImpedanceInput>),
}

impl Change {
    /// The text of the undo step.
    pub fn what(&self) -> &'static str {
        match self {
            Change::Take(_) => "Tick Net",
            Change::Drop(_) => "Untick Net",
            Change::AddPart(..) => "Add Device",
            Change::SetPart(..) | Change::TakeBack(..) => "Change Kind",
            Change::Swap(_) => "Swap Sides",
            Change::Ignore(_) => "Ignore Device",
            Change::Unignore(_) => "Take Device Back",
            Change::Value(..) | Change::PerPin(..) | Change::Linear(..) => "Change Value",
            Change::Limit(..) => "Change Limit",
            Change::Temperature(_) => "Change Copper Temperature",
            Change::Plating(_) => "Change Via Plating",
            Change::Detail(_) => "Change Detail",
            Change::Impedance(_) => "Change Impedance Input",
        }
    }

    /// Makes the change, or says why it is not possible.
    pub fn apply(
        self,
        doc: &mut PowerNetwork,
        basis: &Basis,
        ids: &mut dyn IdSource,
    ) -> Result<(), String> {
        let netlist = &basis.netlist;
        match self {
            Change::Take(nets) => {
                for (net, role) in nets {
                    edit::take_net(doc, netlist, &net, role, ids)?;
                }
            }
            Change::Drop(net) => {
                let proposed = basis.proposals.nets.iter().any(|p| p.net == net);
                edit::drop_net(doc, &net, proposed);
            }
            // the net behind a series part comes in with it, and that net has loads too
            Change::AddPart(c, net, part) => {
                edit::add_part(doc, netlist, &c, net, part, ids)?;
                edit::add_loads(doc, netlist, ids);
            }
            Change::SetPart(id, part) => {
                edit::change_part(doc, netlist, id, part, ids)?;
                edit::add_loads(doc, netlist, ids);
            }
            Change::Swap(id) => {
                edit::swap_sides(doc, id);
            }
            Change::Ignore(c) => edit::ignore(doc, netlist, &c),
            Change::Unignore(c) => {
                edit::unignore(doc, netlist, &c);
                edit::add_loads(doc, netlist, ids);
            }
            Change::TakeBack(c, part) => {
                edit::unignore(doc, netlist, &c);
                let all = edit::candidates(doc, netlist);
                let place = all.iter().find(|x| x.component == c).map(|x| x.net);
                let net = place
                    .ok_or_else(|| format!("{} is on none of the ticked nets", c.designator))?;
                edit::add_part(doc, netlist, &c, net, part, ids)?;
                edit::add_loads(doc, netlist, ids);
            }
            Change::Value(id, field, value) => set_value(doc, id, &field, value),
            Change::PerPin(id, per_pin) => {
                if let Some(DeviceKind::Load { current, pos, .. }) = kind_mut(doc, id) {
                    *current = match (per_pin, &*current) {
                        (true, LoadCurrent::Total(_)) => LoadCurrent::PerPin(
                            pos.pins.iter().map(|p| (p.clone(), None)).collect(),
                        ),
                        (false, LoadCurrent::PerPin(pins)) => {
                            let sum = |sum: i64, ua: Option<i64>| Some(sum.saturating_add(ua?));
                            LoadCurrent::Total(pins.iter().try_fold(0, |s, (_, ua)| sum(s, *ua)))
                        }
                        (_, same) => same.clone(),
                    };
                }
            }
            Change::Linear(id, linear) => {
                if let Some(DeviceKind::Regulator { input, .. }) = kind_mut(doc, id) {
                    if linear != matches!(input, RegulatorInput::Bias { .. }) {
                        *input = match linear {
                            true => RegulatorInput::Bias { na: None },
                            false => RegulatorInput::Efficiency { ppm: None },
                        };
                    }
                }
            }
            Change::Limit(i, limit) => {
                let l = &mut doc.limits;
                let fields = [
                    &mut l.max_drop_ppm,
                    &mut l.max_current_density,
                    &mut l.max_barrel_current_ua,
                ];
                if let Some(f) = fields.into_iter().nth(i) {
                    *f = limit;
                }
            }
            Change::Temperature(v) => doc.copper.temperature_mc = v,
            Change::Plating(v) => doc.copper.plating_nm = v,
            Change::Detail(d) => doc.detail = d,
            Change::Impedance(new) => {
                match doc.impedance.iter_mut().find(|i| i.supply == new.supply) {
                    Some(i) => *i = *new,
                    None => doc.impedance.push(*new),
                }
            }
        }
        Ok(())
    }
}

/// The limit a new setup starts with.
pub fn estimate(i: LimitIndex) -> Limit {
    LIMIT_ESTIMATES
        .get(i)
        .map_or(Limit::Off, |e| Limit::Estimate(e.value))
}

fn kind_mut(doc: &mut PowerNetwork, id: OurId) -> Option<&mut DeviceKind> {
    let d = doc.devices.iter_mut().find(|d| d.id == id)?;
    Some(&mut d.kind)
}

/// The stored value of a field; the outer `None`: the device has no such field.
pub fn value(kind: &DeviceKind, most: Option<i64>, field: &Field) -> Option<Option<i64>> {
    Some(match (kind, field) {
        (DeviceKind::Source { .. } | DeviceKind::Regulator { .. }, Field::MaxCurrent) => most,
        (DeviceKind::Source { v_uv, .. }, Field::Voltage) => *v_uv,
        (DeviceKind::Regulator { v_out_uv, .. }, Field::Voltage) => *v_out_uv,
        (
            DeviceKind::Source { r_out_uohm, .. } | DeviceKind::Regulator { r_out_uohm, .. },
            Field::OutputResistance,
        ) => *r_out_uohm,
        (
            DeviceKind::Regulator {
                input: RegulatorInput::Efficiency { ppm },
                ..
            },
            Field::Efficiency,
        ) => *ppm,
        (
            DeviceKind::Regulator {
                input: RegulatorInput::Bias { na },
                ..
            },
            Field::OwnConsumption,
        ) => *na,
        (
            DeviceKind::Load {
                current: LoadCurrent::Total(ua),
                ..
            },
            Field::Current,
        ) => *ua,
        (
            DeviceKind::Load {
                current: LoadCurrent::PerPin(pins),
                ..
            },
            Field::PinCurrent(pin),
        ) => pins.iter().find(|(p, _)| p == pin)?.1,
        (DeviceKind::Series { r_uohm, .. }, Field::Resistance) => *r_uohm,
        (DeviceKind::Series { v_drop_uv, .. }, Field::Drop) => *v_drop_uv,
        _ => return None,
    })
}

fn set_value(doc: &mut PowerNetwork, id: OurId, field: &Field, new: Option<i64>) {
    let Some(d) = doc.devices.iter_mut().find(|d| d.id == id) else {
        return;
    };
    if *field == Field::MaxCurrent && d.kind.delivers() {
        d.max_current_ua = new;
        return;
    }
    let place = match (&mut d.kind, field) {
        (DeviceKind::Source { v_uv, .. }, Field::Voltage) => v_uv,
        (DeviceKind::Regulator { v_out_uv, .. }, Field::Voltage) => v_out_uv,
        (
            DeviceKind::Source { r_out_uohm, .. } | DeviceKind::Regulator { r_out_uohm, .. },
            Field::OutputResistance,
        ) => r_out_uohm,
        (
            DeviceKind::Regulator {
                input: RegulatorInput::Efficiency { ppm },
                ..
            },
            Field::Efficiency,
        ) => ppm,
        (
            DeviceKind::Regulator {
                input: RegulatorInput::Bias { na },
                ..
            },
            Field::OwnConsumption,
        ) => na,
        (
            DeviceKind::Load {
                current: LoadCurrent::Total(ua),
                ..
            },
            Field::Current,
        ) => ua,
        (
            DeviceKind::Load {
                current: LoadCurrent::PerPin(pins),
                ..
            },
            Field::PinCurrent(pin),
        ) => match pins.iter_mut().find(|(p, _)| p == pin) {
            Some((_, ua)) => ua,
            None => return,
        },
        (DeviceKind::Series { r_uohm, .. }, Field::Resistance) => r_uohm,
        (DeviceKind::Series { v_drop_uv, .. }, Field::Drop) => v_drop_uv,
        _ => return,
    };
    *place = new;
}
