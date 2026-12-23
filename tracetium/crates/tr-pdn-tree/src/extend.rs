//! Continues the power nets of a document through series parts (fuse, inductor, bead, net tie, jumper, resistor near
//! zero) it does not describe yet.

use tr_conn::{natural, CompiledComponent, Netlist};
use tr_model::our_id::{IdSource, OurId};

use crate::link;
use crate::propose::{resistance, series_part, Options, SeriesKind};
use crate::settings::{ComponentRef, DeviceKind, NetRole, Pins, PowerNetwork};

/// A series part that leads from a power net of the document to another net.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extension {
    pub component: ComponentRef,
    pub part: SeriesKind,
    /// The net of the document and the part's pins on it.
    pub from: (String, Vec<String>),
    /// The net on the other side, in the document or not.
    pub to: (String, Vec<String>),
    /// Resistance in µΩ where the part's value says it (resistors only).
    pub r_uohm: Option<i64>,
}

/// The series parts the document could be continued through, in natural designator order. Parts that already are a
/// device and nets the user refused are left out. Call again after [`apply`] to go one part further.
pub fn extensions(doc: &PowerNetwork, netlist: &Netlist, options: &Options) -> Vec<Extension> {
    let described: Vec<&str> = doc
        .devices
        .iter()
        .filter_map(|d| link::component(netlist, &d.component))
        .map(|(c, _)| c.designator.as_str())
        .collect();
    let role = |net: &str| doc.nets.iter().find(|n| n.net == net).map(|n| n.role);
    let mut out: Vec<Extension> = netlist
        .components
        .iter()
        .filter(|c| !described.contains(&c.designator.as_str()))
        .filter_map(|c| {
            let (part, [a, b]) = series_part(c, options)?;
            let (from, to) = match (role(a), role(b)) {
                (Some(NetRole::NotPower), _) | (_, Some(NetRole::NotPower)) => return None,
                (Some(_), _) => (a, b),
                (None, Some(_)) => (b, a),
                (None, None) => return None,
            };
            Some(Extension {
                component: ComponentRef {
                    designator: c.designator.clone(),
                    source_key: Some(c.uid_path.clone()),
                },
                part,
                from: (from.to_string(), pins_on(c, from)),
                to: (to.to_string(), pins_on(c, to)),
                r_uohm: (part == SeriesKind::Resistor)
                    .then(|| resistance(c))
                    .flatten()
                    // a series resistor is near zero by definition, far inside the range
                    .map(|ohms| (ohms * 1e6).round() as i64),
            })
        })
        .collect();
    out.sort_by(|x, y| natural(&x.component.designator, &y.component.designator));
    out
}

/// Pins of a component on a net.
pub(crate) fn pins_on(c: &CompiledComponent, net: &str) -> Vec<String> {
    c.pins
        .iter()
        .filter(|(_, n)| n.as_deref() == Some(net))
        .map(|(pin, _)| pin.clone())
        .collect()
}

/// Adds the part as a series device and the net on its other side with the role of the net it continues. Returns the
/// ID of the device, or `None` (nothing changed) when the document no longer has the net.
pub fn apply(doc: &mut PowerNetwork, e: &Extension, ids: &mut dyn IdSource) -> Option<OurId> {
    let from = doc.nets.iter().find(|n| n.net == e.from.0)?;
    let (from, role) = (from.id, from.role);
    let to = match doc.nets.iter().find(|n| n.net == e.to.0) {
        Some(n) => n.id,
        None => doc.set_net(&e.to.0, role, ids),
    };
    let kind = DeviceKind::Series {
        r_uohm: e.r_uohm,
        v_drop_uv: Some(0),
        a: Pins {
            net: from,
            pins: e.from.1.clone(),
        },
        b: Pins {
            net: to,
            pins: e.to.1.clone(),
        },
    };
    Some(doc.add_device(e.component.clone(), kind, ids))
}
