//! From the board to the input of the impedance calculation.

use std::collections::{BTreeMap, BTreeSet};

use tr_geom::dist::core_of;
use tr_geom::holes::{drills_of, Drill};
use tr_geom::shape::UM;
use tr_model::{Board, Component, ComponentId, Layer, NetId, Pad, PadStack, Side, StackEntry};
use tr_pdn::{Assumption, CopperLayer, Material};
use tr_pdn_ac::{
    microstrip_inductance_per_m, Capacitor, Mount, Pdn, PlacedCapacitor, PlacedRegulator, Port,
    Site, Spreading,
};
use tr_pdn_extract::{ExtractOptions, Extractor, Plating};

use crate::error::AcExtractError;
use crate::finding::{Connection, Finding, NetRole, PartValue};
use crate::parts::{self, recognise, Evidence, Recognised, CAPACITANCE};
use crate::plane::{facing, fit, gap_m, net_layers, piece_with, PlaneFit};
use crate::route::{NetView, Route, Segment, Via};
use crate::value::Unit;

/// Area error of the rectangle below this is polygon rounding.
const EXACT_RECTANGLE: f64 = 1e-3;

/// Facing copper beside the pair is a finding from this share of the pair's area / separation. The lands and tracks of
/// every board are below it; [`AcInput::other_facing`] lists them all.
const OTHER_SHARE: f64 = 0.01;

/// A via at the edge of the facing copper may be this far outside it (1 mm): its clearance hole opens the edge.
const EDGE_CLEARANCE: f64 = 1000.0 * UM as f64;

/// Values of the dielectric between the planes stated by the user. They replace those of the stack-up.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Dielectric {
    pub eps_r: Option<f64>,
    pub loss_tangent: Option<f64>,
}

/// Values of one capacitor stated by the user. They replace what its texts say.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PartValues {
    /// Capacitance under operating conditions (DC bias, temperature, ageing).
    pub c_f: Option<f64>,
    pub esr_ohm: Option<f64>,
    pub esl_h: Option<f64>,
}

/// What to read from the board.
#[derive(Debug, Clone, PartialEq)]
pub struct AcRequest {
    pub supply: NetId,
    pub ret: NetId,
    /// The component whose supply is examined.
    pub load: Option<ComponentId>,
    pub regulators: Vec<ComponentId>,
    /// Copper of the planes; only its conductivity is used.
    pub material: Material,
    pub dielectric: Dielectric,
    /// Values by designator. A part named here counts as a capacitor.
    pub parts: BTreeMap<String, PartValues>,
}

/// A via that joins the load or a regulator to the planes.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardPort {
    pub component: ComponentId,
    pub designator: String,
    /// Pads that reach the planes through this via.
    pub pins: Vec<String>,
    /// The via in the coordinates of the rectangle.
    pub port: Port,
    /// The via on the board, in metres.
    pub at_m: (f64, f64),
}

/// A capacitor between the two nets.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardCapacitor {
    pub component: ComponentId,
    pub designator: String,
    /// Why the part is taken as a capacitor. Never empty.
    pub evidence: Vec<Evidence>,
    /// `false`: marked as not fitted, its place is free.
    pub fitted: bool,
    /// Capacitance; the nominal value when it comes from the texts of the part.
    pub c_f: Option<f64>,
    pub esr_ohm: Option<f64>,
    pub esl_h: Option<f64>,
    /// The via that crosses the dielectric of the plane pair.
    pub port: Port,
    /// Connection inductance, without the ESL of the part.
    pub mount_l_h: f64,
    /// The dimensions behind [`BoardCapacitor::mount_l_h`]. The via diameter is the geometric mean of both vias; the
    /// trace width is the one width that gives the inductance of all trace pieces. `None` when the component side
    /// itself carries one of the planes: then only the trace of the other net counts.
    pub mount: Option<Mount>,
}

impl BoardCapacitor {
    /// The capacitor for the calculation; `None` when it is not fitted or lacks a value.
    pub fn placed(&self) -> Option<PlacedCapacitor> {
        if !self.fitted {
            return None;
        }
        Some(PlacedCapacitor {
            part: Capacitor {
                name: self.designator.clone(),
                c_f: self.c_f?,
                esr_ohm: self.esr_ohm?,
                esl_h: self.esl_h?,
            },
            port: self.port,
            mount_l_h: self.mount_l_h,
        })
    }
}

/// The impedance input of one rail.
#[derive(Debug, Clone, PartialEq)]
pub struct AcInput {
    pub plane: PlaneFit,
    /// Vias of the load, ordered by pin. Empty when no load was named or none is connected.
    pub load: Vec<BoardPort>,
    /// Vias of the regulators, ordered by component and pin.
    pub regulators: Vec<BoardPort>,
    /// Ordered by designator.
    pub capacitors: Vec<BoardCapacitor>,
    /// All facing copper that is not in the pair: supply layer, return layer, area in m².
    pub other_facing: Vec<(u8, u8, f64)>,
    pub findings: Vec<Finding>,
    /// What the numbers rest on besides the board.
    pub assumptions: Vec<Assumption>,
}

impl AcInput {
    /// The rail seen from the via `load`, with the regulators the caller describes. Capacitors without all their values
    /// are not in it; each has a [`Finding::MissingValue`] or [`Finding::ConflictingValue`].
    pub fn pdn(
        &self,
        load: usize,
        regulators: Vec<PlacedRegulator>,
    ) -> Result<Pdn, AcExtractError> {
        let missing = |what: &str| AcExtractError::Incomplete { what: what.into() };
        let pair = self.plane.pair();
        let observe = self.load.get(load);
        Ok(Pdn {
            spreading: Spreading::Planes(
                pair.ok_or_else(|| missing("a value of the dielectric between the planes"))?,
            ),
            observe: observe.ok_or_else(|| missing("the via of the load"))?.port,
            regulators,
            capacitors: self
                .capacitors
                .iter()
                .filter_map(BoardCapacitor::placed)
                .collect(),
        })
    }

    /// Free places for a capacitor design: the capacitors marked as not fitted.
    pub fn sites(&self) -> Vec<Site> {
        self.capacitors
            .iter()
            .filter(|c| !c.fitted)
            .map(|c| Site {
                name: c.designator.clone(),
                port: c.port,
                mount_l_h: c.mount_l_h,
            })
            .collect()
    }
}

/// Reads the impedance input of the rail `request.supply` / `request.ret` from `board`.
pub fn extract(board: &Board, request: &AcRequest) -> Result<AcInput, AcExtractError> {
    check(board, request)?;
    let extractor = Extractor::new(board)?;
    let layers = extractor.layers();
    let geom = tr_geom::unused::from_model_resolved(board);
    let mut findings = Vec::new();
    let mut copper = |net, role| -> Result<_, AcExtractError> {
        // The plating only shapes the barrels, which are not used here: any value gives the same areas.
        let opts = ExtractOptions {
            plating: Plating::Given(1e-6),
        };
        let e = extractor.extract(net, &opts)?;
        findings.extend(
            e.findings
                .into_iter()
                .map(|finding| Finding::Copper { net: role, finding }),
        );
        Ok(net_layers(&e.copper.areas))
    };
    let supply = copper(request.supply, NetRole::Supply)?;
    let ret = copper(request.ret, NetRole::Return)?;

    let name = |net| board.net_name(Some(net)).unwrap_or("?").to_string();
    let nothing = || AcExtractError::NoFacingCopper {
        supply: name(request.supply),
        ret: name(request.ret),
    };
    let mut pair = facing(board, &geom, layers, &supply, &ret).ok_or_else(nothing)?;
    let other_facing = std::mem::take(&mut pair.others);
    if pair.other_share >= OTHER_SHARE {
        findings.push(Finding::OtherFacingCopper {
            pairs: other_facing.clone(),
        });
    }
    let sigma = request.material.sigma();
    let plane = fit(
        board,
        layers,
        &pair,
        sigma,
        &request.dielectric,
        &mut findings,
    )
    .ok_or_else(nothing)?;
    let piece = |cu: &BTreeMap<u8, _>, l: u8| cu.get(&l).and_then(|s| piece_with(s, &pair.piece));
    let supply_piece = piece(&supply, pair.supply).ok_or_else(nothing)?;
    let return_piece = piece(&ret, pair.ret).ok_or_else(nothing)?;

    let drills = drills_of(board);
    let drills: BTreeMap<u64, &Drill> = drills.iter().map(|d| (d.id, d)).collect();
    let view = |net, layer, shape| NetView::new(board, &geom, &drills, net, layer, shape);
    let mut reader = Reader {
        board,
        layers,
        plane: &plane,
        facing: core_of(&closed(&pair.piece), UM),
        supply: view(request.supply, pair.supply, &supply_piece),
        ret: view(request.ret, pair.ret, &return_piece),
        findings,
        used: Used::default(),
    };
    let load: Vec<BoardPort> = request
        .load
        .iter()
        .flat_map(|id| reader.ports(*id))
        .collect();
    let regulators: Vec<BoardPort> = request
        .regulators
        .iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .flat_map(|id| reader.ports(*id))
        .collect();
    let capacitors = reader.capacitors(request);
    let Reader { findings, used, .. } = reader;
    let ports = !request.regulators.is_empty() || request.load.is_some();
    let assumptions = assumptions(board, &plane, pair.between, layers, &used, ports);
    Ok(AcInput {
        plane,
        load,
        regulators,
        capacitors,
        other_facing,
        findings,
        assumptions,
    })
}

/// The area inside the outer ring.
fn closed(piece: &tr_geom::boolean::Shapes) -> tr_geom::shape::Shape {
    let outer = piece.iter().flatten().next().into_iter().flatten();
    tr_geom::shape::Shape::Polygon(tr_geom::shape::Poly {
        outer: outer.map(|q| tr_geom::boolean::pt(*q)).collect(),
        holes: Vec::new(),
    })
}

fn check(board: &Board, r: &AcRequest) -> Result<(), AcExtractError> {
    if r.supply == r.ret {
        return Err(AcExtractError::SameNet);
    }
    for id in r.load.iter().chain(&r.regulators) {
        if board.component(*id).is_none() {
            return Err(AcExtractError::UnknownComponent { id: id.0 });
        }
    }
    let bad = |what: String, value: f64| Err(AcExtractError::InvalidInput { what, value });
    let sigma = r.material.sigma();
    if !(sigma.is_finite() && sigma > 0.0) {
        return bad("the copper conductivity".into(), sigma);
    }
    if let Some(e) = r.dielectric.eps_r.filter(|e| !(e.is_finite() && *e >= 1.0)) {
        return bad("the relative permittivity".into(), e);
    }
    let negative = |v: &f64| !(v.is_finite() && *v >= 0.0);
    if let Some(t) = r.dielectric.loss_tangent.filter(negative) {
        return bad("the loss tangent".into(), t);
    }
    let not_positive = |v: &f64| !(v.is_finite() && *v > 0.0);
    for (designator, v) in &r.parts {
        for (what, value) in [
            (PartValue::Capacitance, v.c_f.filter(not_positive)),
            (PartValue::Esr, v.esr_ohm.filter(not_positive)),
            (PartValue::Esl, v.esl_h.filter(negative)),
        ] {
            if let Some(value) = value {
                return bad(format!("the {what} of {designator}"), value);
            }
        }
    }
    Ok(())
}

/// What the result rests on, collected while reading.
#[derive(Default)]
struct Used {
    vias: bool,
    mounts: bool,
    nominal: bool,
    shaped_holes: BTreeSet<u64>,
    moved: BTreeSet<String>,
    most_moved: f64,
    through_area: Vec<String>,
    on_plane_layer: Vec<String>,
    /// Component sides (copper layers) with a capacitor connection that runs down to the nearer plane.
    mount_sides: BTreeSet<u8>,
}

struct Reader<'a> {
    board: &'a Board,
    layers: &'a [CopperLayer],
    plane: &'a PlaneFit,
    /// The facing copper with its holes closed: a via that passes the nearer plane has a clearance hole there.
    facing: tr_geom::dist::Core,
    supply: NetView<'a>,
    ret: NetView<'a>,
    findings: Vec<Finding>,
    used: Used,
}

impl<'a> Reader<'a> {
    fn view(&mut self, role: NetRole) -> &mut NetView<'a> {
        match role {
            NetRole::Supply => &mut self.supply,
            NetRole::Return => &mut self.ret,
        }
    }

    fn role(&self, net: Option<NetId>) -> Option<NetRole> {
        let net = net?;
        if net == self.supply.net {
            Some(NetRole::Supply)
        } else if net == self.ret.net {
            Some(NetRole::Return)
        } else {
            None
        }
    }

    /// The copper layer a pad is soldered on.
    fn layer_of(&self, c: &Component, pad: &Pad) -> Option<u8> {
        match (&pad.stack, c.side) {
            (
                PadStack::Smd {
                    layer: Layer::Copper(l),
                    ..
                },
                _,
            ) => Some(*l),
            (PadStack::Smd { .. }, _) => None,
            (PadStack::Through { .. }, Side::Top) => Some(0),
            (PadStack::Through { .. }, Side::Bottom) => self.board.copper_count().checked_sub(1),
        }
    }

    /// Seen from `layer`: the net with the nearer plane and the net whose via crosses the pair. `None` between the
    /// planes.
    fn near_far(&self, layer: u8) -> Option<(NetRole, NetRole)> {
        let (s, r) = (self.plane.supply_layer, self.plane.return_layer);
        if layer > s.min(r) && layer < s.max(r) {
            return None;
        }
        Some(if layer.abs_diff(s) < layer.abs_diff(r) {
            (NetRole::Supply, NetRole::Return)
        } else {
            (NetRole::Return, NetRole::Supply)
        })
    }

    fn not_connected(&mut self, c: &Component, net: NetRole, why: Connection) {
        self.findings.push(Finding::NotConnected {
            designator: c.designator.clone(),
            net,
            why,
        });
    }

    /// The via as a port of the rectangle. A port has to lie completely on it, so one at the edge is moved inwards.
    fn port(&mut self, via: &Via, designator: &str) -> Result<Port, Connection> {
        let off = Connection::OffPlane {
            x_m: via.x_m,
            y_m: via.y_m,
        };
        let hole = self.supply.drills.get(&via.object).ok_or(off)?;
        let reach = (hole.core.r + self.facing.r + EDGE_CLEARANCE).next_up();
        tr_geom::dist::core_dist_below(&hole.core, &self.facing, reach).ok_or(off)?;

        let radius_m = via.diameter_m / 2.0;
        // the line source of tr-pdn-ac is wider than the via along x: w = r·e^(3/2)
        let half = radius_m * 1.5f64.exp() / 2.0 * (1.0 + 1e-9);
        let (a, b) = (self.plane.a_m, self.plane.b_m);
        if a < 2.0 * half || b < 2.0 * half {
            return Err(off);
        }
        let (x, y) = self.plane.to_plane(via.x_m, via.y_m);
        let (x_m, y_m) = (x.clamp(half, a - half), y.clamp(half, b - half));
        let moved = (x - x_m).hypot(y - y_m);
        if moved > 0.0 {
            self.used.moved.insert(designator.to_string());
            self.used.most_moved = self.used.most_moved.max(moved);
        }
        Ok(Port { x_m, y_m, radius_m })
    }

    /// The vias that join `id` to the planes.
    fn ports(&mut self, id: ComponentId) -> Vec<BoardPort> {
        let board = self.board;
        let Some(c) = board.component(id) else {
            return Vec::new();
        };
        let mut out: BTreeMap<u64, BoardPort> = BTreeMap::new();
        let mut pads: Vec<&Pad> = board.pads_of(id).collect();
        pads.sort_by_key(|p| p.id);
        let (mut found, mut why) = ([false; 2], None);
        // the net of the nearer plane gives no port, but the load needs it: one pad that reaches the plane is enough
        let (mut near_reached, mut near_why) = ([false; 2], [None; 2]);
        for pad in pads {
            let Some((role, layer)) = self.role(pad.net).zip(self.layer_of(c, pad)) else {
                continue;
            };
            found[role as usize] = true;
            let Some((_, far)) = self.near_far(layer) else {
                why = why.or(Some((role, Connection::BetweenPlanes)));
                continue;
            };
            if role != far {
                let k = role as usize;
                if !near_reached[k] {
                    let open = self.near_open(role, pad, layer);
                    near_reached[k] = open.is_none();
                    near_why[k] = near_why[k].or(open);
                }
                continue;
            }
            let route = self.view(role).route(pad, layer);
            let port = match &route {
                Some(r) => self.port(&r.via, &c.designator),
                None => Err(Connection::NoVia),
            };
            match (route, port) {
                (Some(r), Ok(port)) => {
                    self.note_via(&r.via);
                    out.entry(r.via.object)
                        .or_insert_with(|| BoardPort {
                            component: id,
                            designator: c.designator.clone(),
                            pins: Vec::new(),
                            port,
                            at_m: (r.via.x_m, r.via.y_m),
                        })
                        .pins
                        .push(pad.name.clone());
                }
                (_, Err(e)) => why = why.or(Some((role, e))),
                (None, Ok(_)) => {}
            }
        }
        for role in [NetRole::Supply, NetRole::Return] {
            if !found[role as usize] {
                self.not_connected(c, role, Connection::NoPad);
            }
        }
        if let Some((role, why)) = why {
            self.not_connected(c, role, why);
        }
        for role in [NetRole::Supply, NetRole::Return] {
            if let (false, Some(why)) = (near_reached[role as usize], near_why[role as usize]) {
                self.not_connected(c, role, why);
            }
        }
        let mut ports: Vec<BoardPort> = out.into_values().collect();
        ports.sort_by(|a, b| a.pins.cmp(&b.pins));
        ports
    }

    /// Why `pad` does not reach the plane nearest to it; `None` when it does.
    fn near_open(&mut self, role: NetRole, pad: &Pad, layer: u8) -> Option<Connection> {
        let view = self.view(role);
        if view.plane_layer == layer {
            (!view.on_plane(pad)).then_some(Connection::BesidePlane)
        } else {
            view.route(pad, layer)
                .is_none()
                .then_some(Connection::NoVia)
        }
    }

    fn note_via(&mut self, via: &Via) {
        self.used.vias = true;
        if !via.round {
            self.used.shaped_holes.insert(via.object);
        }
    }

    fn capacitors(&mut self, request: &AcRequest) -> Vec<BoardCapacitor> {
        let board = self.board;
        let mut parts: Vec<&Component> = board.components().iter().collect();
        parts.sort_by(|a, b| (&a.designator, a.id).cmp(&(&b.designator, b.id)));
        let mut unused: BTreeSet<&str> = request.parts.keys().map(String::as_str).collect();
        let mut out = Vec::new();
        for c in parts {
            let nets: BTreeSet<NetId> = board.pads_of(c.id).filter_map(|p| p.net).collect();
            if !(nets.contains(&request.supply) && nets.contains(&request.ret)) {
                continue;
            }
            let stated = request.parts.get(&c.designator);
            let evidence = match recognise(c, stated.is_some()) {
                Recognised::Capacitor(evidence) => evidence,
                Recognised::Maybe => {
                    if nets.len() == 2 {
                        self.findings.push(Finding::MaybeCapacitor {
                            designator: c.designator.clone(),
                            text: parts::value_text(c),
                        });
                    }
                    continue;
                }
                Recognised::No => continue,
            };
            unused.remove(c.designator.as_str());
            if nets.len() > 2 {
                self.findings.push(Finding::MoreThanTwoNets {
                    designator: c.designator.clone(),
                });
                continue;
            }
            out.extend(self.capacitor(c, evidence, stated));
        }
        self.findings
            .extend(unused.into_iter().map(|d| Finding::UnusedValues {
                designator: d.to_string(),
            }));
        out
    }

    fn capacitor(
        &mut self,
        c: &Component,
        evidence: Vec<Evidence>,
        stated: Option<&PartValues>,
    ) -> Option<BoardCapacitor> {
        let fitted = !parts::not_fitted(c);
        if !fitted {
            self.findings.push(Finding::NotFitted {
                designator: c.designator.clone(),
            });
        }
        let connection = match self.connection(c) {
            Ok(connection) => connection,
            Err((role, why)) => {
                self.not_connected(c, role, why);
                return None;
            }
        };
        self.used.mounts = true;
        let stated = stated.copied().unwrap_or_default();
        let mut value = |what, given: Option<f64>, names: &[Option<&str>], unit| {
            given.or_else(|| self.part_value(c, fitted, what, names, unit))
        };
        let c_f = value(
            PartValue::Capacitance,
            stated.c_f,
            &CAPACITANCE,
            Unit::Farad,
        );
        let esr_ohm = value(PartValue::Esr, stated.esr_ohm, &[Some("ESR")], Unit::Ohm);
        let esl_h = value(PartValue::Esl, stated.esl_h, &[Some("ESL")], Unit::Henry);
        self.used.nominal |= fitted && c_f.is_some() && stated.c_f.is_none();
        Some(BoardCapacitor {
            component: c.id,
            designator: c.designator.clone(),
            evidence,
            fitted,
            c_f,
            esr_ohm,
            esl_h,
            port: connection.port,
            mount_l_h: connection.inductance_h,
            mount: connection.mount,
        })
    }

    /// A value from the texts of the part. Zero is no value: no capacitor has an ESR or an ESL of zero.
    fn part_value(
        &mut self,
        c: &Component,
        fitted: bool,
        value: PartValue,
        names: &[Option<&str>],
        unit: Unit,
    ) -> Option<f64> {
        let readings = parts::readings(c, names, unit);
        let designator = c.designator.clone();
        let finding = match &readings[..] {
            [(_, r)] if r.value > 0.0 => return Some(r.value),
            [] | [_] => Finding::MissingValue { designator, value },
            _ => Finding::ConflictingValue {
                designator,
                value,
                texts: readings.into_iter().map(|(text, _)| text).collect(),
            },
        };
        // a part that is not there needs no values
        if fitted {
            self.findings.push(finding);
        }
        None
    }

    /// The connection of a two-net part to both planes.
    fn connection(&mut self, c: &Component) -> Result<Joined, (NetRole, Connection)> {
        let board = self.board;
        let mut pads: [Vec<(&Pad, u8)>; 2] = [Vec::new(), Vec::new()];
        for pad in board.pads_of(c.id) {
            if let Some((role, layer)) = self.role(pad.net).zip(self.layer_of(c, pad)) {
                pads[role as usize].push((pad, layer));
            }
        }
        let [supply, ret] = &mut pads;
        for list in [&mut *supply, &mut *ret] {
            list.sort_by_key(|(p, _)| p.id);
        }
        let Some(&(_, layer)) = supply.first() else {
            return Err((NetRole::Supply, Connection::NoPad));
        };
        if ret.is_empty() {
            return Err((NetRole::Return, Connection::NoPad));
        }
        if supply.iter().chain(ret.iter()).any(|(_, l)| *l != layer) {
            return Err((NetRole::Return, Connection::TwoSides));
        }
        let (near, far) = self
            .near_far(layer)
            .ok_or((NetRole::Supply, Connection::BetweenPlanes))?;
        let on_plane = self.view(near).plane_layer == layer;
        let far_way = self.shortest(far, &pads[far as usize], layer)?;
        let near_way = if on_plane {
            let view = self.view(near);
            if !pads[near as usize].iter().any(|(p, _)| view.on_plane(p)) {
                return Err((near, Connection::BesidePlane));
            }
            None
        } else {
            Some(self.shortest(near, &pads[near as usize], layer)?)
        };
        let port = self
            .port(&far_way.via, &c.designator)
            .map_err(|e| (far, e))?;
        let (inductance_h, mount) =
            join(self.layers, layer, self.plane, &far_way, near_way.as_ref())
                .map_err(|e| (far, e))?;

        for way in std::iter::once(&far_way).chain(&near_way) {
            self.note_via(&way.via);
        }
        if on_plane {
            self.used.on_plane_layer.push(c.designator.clone());
        } else {
            self.used.mount_sides.insert(layer);
        }
        if far_way.through_area || near_way.is_some_and(|w| w.through_area) {
            self.used.through_area.push(c.designator.clone());
        }
        Ok(Joined {
            port,
            inductance_h,
            mount,
        })
    }

    fn shortest(
        &mut self,
        role: NetRole,
        pads: &[(&Pad, u8)],
        layer: u8,
    ) -> Result<Route, (NetRole, Connection)> {
        let view = self.view(role);
        pads.iter()
            .filter_map(|(p, _)| view.route(p, layer))
            .min_by(|a, b| a.length_m().total_cmp(&b.length_m()))
            .ok_or((role, Connection::NoVia))
    }
}

/// Port and inductance of a capacitor connection.
struct Joined {
    port: Port,
    inductance_h: f64,
    mount: Option<Mount>,
}

/// The connection inductance of the two ways. `near`: `None` when the component side carries that plane itself.
fn join(
    layers: &[CopperLayer],
    layer: u8,
    plane: &PlaneFit,
    far: &Route,
    near: Option<&Route>,
) -> Result<(f64, Option<Mount>), Connection> {
    let Some(near) = near else {
        // no via loop before the pair; the trace of the other net runs over its plane
        return Ok((traces(&far.segments, plane.separation_m), None));
    };
    let (s, r) = (plane.supply_layer, plane.return_layer);
    let nearest = if layer.abs_diff(s) < layer.abs_diff(r) {
        s
    } else {
        r
    };
    let depth_m = gap_m(layers, layer, nearest).ok_or(Connection::BetweenPlanes)?;
    let spacing_m = (far.via.x_m - near.via.x_m).hypot(far.via.y_m - near.via.y_m);
    let via_diameter_m = (far.via.diameter_m * near.via.diameter_m).sqrt();
    if spacing_m <= (far.via.diameter_m + near.via.diameter_m) / 2.0 {
        return Err(Connection::ViasOverlap {
            spacing_m,
            diameter_m: via_diameter_m,
        });
    }
    let segments: Vec<Segment> = far.segments.iter().chain(&near.segments).copied().collect();
    let mount = Mount {
        depth_m,
        via_diameter_m,
        via_spacing_m: spacing_m,
        trace_length_m: segments.iter().map(|s| s.length_m).sum(),
        trace_width_m: one_width(&segments, depth_m),
    };
    let inductance_h = mount
        .inductance_h()
        .map_err(|_| Connection::BetweenPlanes)?;
    Ok((inductance_h, Some(mount)))
}

/// Σ length · L'(width). Lengths, widths and heights are positive, so the relation always has a value.
fn traces(segments: &[Segment], height_m: f64) -> f64 {
    segments
        .iter()
        .filter_map(|s| Some(s.length_m * microstrip_inductance_per_m(s.width_m, height_m).ok()?))
        .sum()
}

/// The width that gives all pieces together the inductance they have with their own widths; 0 without a trace.
fn one_width(segments: &[Segment], height_m: f64) -> f64 {
    let widths = || segments.iter().map(|s| s.width_m);
    let Some((mut lo, mut hi)) = widths().reduce(f64::min).zip(widths().reduce(f64::max)) else {
        return 0.0;
    };
    let want = traces(segments, height_m);
    let length_m: f64 = segments.iter().map(|s| s.length_m).sum();
    // the inductance falls with the width; 60 halvings reach the resolution of f64
    for _ in 0..60 {
        if lo == hi {
            break;
        }
        let width_m = (lo + hi) / 2.0;
        let one = [Segment { length_m, width_m }];
        if traces(&one, height_m) > want {
            lo = width_m;
        } else {
            hi = width_m;
        }
    }
    (lo + hi) / 2.0
}

/// The stack-up equals the one a new board starts with. Readers keep it when they find no stack-up in the file.
fn default_stackup(board: &Board) -> bool {
    let default = tr_model::Stackup::simple(board.copper_count(), board.stackup().thickness());
    let entries = &board.stackup().entries;
    entries.len() == default.entries.len()
        && entries.iter().zip(&default.entries).all(|pair| match pair {
            (StackEntry::Copper { thickness: a, .. }, StackEntry::Copper { thickness: b, .. }) => {
                a == b
            }
            (
                StackEntry::Dielectric {
                    thickness: a,
                    dk: ka,
                    df: fa,
                    ..
                },
                StackEntry::Dielectric {
                    thickness: b,
                    dk: kb,
                    df: fb,
                    ..
                },
            ) => (a - b).abs() <= 1 && ka == kb && fa == fb,
            _ => false,
        })
}

fn assumptions(
    board: &Board,
    plane: &PlaneFit,
    between: bool,
    layers: &[CopperLayer],
    used: &Used,
    ports: bool,
) -> Vec<Assumption> {
    let mut out = Vec::new();
    let mut add = |code: &str, detail: String| out.push(Assumption::new(code, detail));
    if plane.mismatch > EXACT_RECTANGLE {
        add(
            "plane-as-rectangle",
            format!(
                "The facing copper of {:.1} mm² is taken as a rectangle of {:.2} mm × {:.2} mm with the same area. Area \
                 error: {:.1} % of the copper lies outside the rectangle. Distances on the plane count {:.1} % shorter \
                 than they are.",
                plane.a_m * plane.b_m * 1e6,
                plane.a_m * 1e3,
                plane.b_m * 1e3,
                plane.mismatch * 100.0,
                (1.0 - plane.scale) * 100.0
            ),
        );
    }
    let thickness = |l: u8| {
        let layer = layers.iter().find(|c| c.index.0 == u32::from(l));
        layer.map_or(0.0, |c| c.thickness_m)
    };
    let (ts, tr) = (thickness(plane.supply_layer), thickness(plane.return_layer));
    if ts != tr {
        add(
            "plane-copper-thickness",
            format!(
                "The planes are {:.1} µm and {:.1} µm thick; both are taken as {:.1} µm, which keeps their total \
                 resistance.",
                ts * 1e6,
                tr * 1e6,
                plane.copper_m * 1e6
            ),
        );
    }
    if between {
        add(
            "copper-between-planes",
            format!(
                "Copper layers lie between the planes on layers {} and {}. Their areas are cut out of the pair; their \
                 tracks, pads and vias are not looked at.",
                plane.supply_layer, plane.return_layer
            ),
        );
    }
    if default_stackup(board) {
        add(
            "stack-up-is-the-default",
            "The stack-up equals the one every new board starts with. If the board file states none, thicknesses, \
             permittivity and loss tangent are not those of this board."
                .into(),
        );
    }
    if used.mounts {
        add(
            "mount-one-via",
            "Each capacitor side counts with its nearest via only; more vias per pad lower the real inductance.".into(),
        );
    }
    let (upper, lower) = (
        plane.supply_layer.min(plane.return_layer),
        plane.supply_layer.max(plane.return_layer),
    );
    for &side in &used.mount_sides {
        let over: Vec<String> = if side < upper {
            side + 1..upper
        } else {
            lower + 1..side
        }
        .map(|l| l.to_string())
        .collect();
        if !over.is_empty() {
            add(
                "copper-above-planes",
                format!(
                    "Between the capacitors on layer {side} and the nearer plane lie the copper layers {}. They are not \
                     looked at: the connections count with the whole depth down to the plane. A plane on one of these \
                     layers lowers the real inductance.",
                    over.join(", ")
                ),
            );
        }
    }
    if ports {
        add(
            "load-connection-not-included",
            "The traces and vias between the planes and the pins of the load, and of every regulator, are not in the \
             result; the impedance is that at the planes."
                .into(),
        );
    }
    if used.vias {
        add(
            "hole-size-as-drilled",
            "The hole sizes of the board are taken as drilled diameters. If they are finished diameters, the vias are \
             wider by twice the plating and their inductance is lower."
                .into(),
        );
    }
    if !used.shaped_holes.is_empty() {
        add(
            Assumption::SLOT_AS_ROUND_BARREL,
            format!(
                "{} slot or square hole(s) are modelled as round barrels with the same wall length.",
                used.shaped_holes.len()
            ),
        );
    }
    if !used.moved.is_empty() {
        let moved: Vec<&str> = used.moved.iter().map(String::as_str).collect();
        add(
            "port-moved-from-edge",
            format!(
                "The vias of {} lie at the edge of the plane and are moved inwards by up to {:.2} mm, because the plane \
                 model needs them completely on the rectangle.",
                moved.join(", "),
                used.most_moved * 1e3
            ),
        );
    }
    if !used.through_area.is_empty() {
        add(
            "mount-through-area",
            format!(
                "Between the pads and the vias of {} the current flows through a copper area. It is taken as a straight \
                 trace as wide as the pad; the real inductance is lower unless the area is cut there.",
                used.through_area.join(", ")
            ),
        );
    }
    if !used.on_plane_layer.is_empty() {
        add(
            "mount-on-plane-layer",
            format!(
                "{} sit on the layer of one of the planes. Only the trace of the other net up to its via counts as \
                 connection inductance.",
                used.on_plane_layer.join(", ")
            ),
        );
    }
    if used.nominal {
        add(
            "capacitance-nominal",
            "Capacitances read from the board are nominal values. DC bias, temperature and ageing lower those of class 2 \
             ceramics."
                .into(),
        );
    }
    out
}
