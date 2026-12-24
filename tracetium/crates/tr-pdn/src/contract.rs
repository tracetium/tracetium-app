//! Contract types shared by the extractor, the power tree, the DC solver and the reference cases.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// A point in board coordinates, in metres (Y axis up).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// X coordinate in metres.
    pub x: f64,
    /// Y coordinate in metres.
    pub y: f64,
}

impl Point {
    /// Creates a point from coordinates in metres.
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Index of a copper layer in [`DcProblem::layers`]; 0 is the top copper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LayerIndex(pub u32);

/// Opaque, stable key of a net, chosen by the extractor (never just the net's display name).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NetKey(pub String);

/// Stable identifier of a device in a [`DcProblem`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DeviceId(pub String);

/// One copper layer of the stack-up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopperLayer {
    /// Position in the stack, 0 = top copper; equals the layer's place in [`DcProblem::layers`].
    pub index: LayerIndex,
    /// Copper thickness in metres.
    pub thickness_m: f64,
    /// Height of the layer's mid-plane (middle of the copper thickness, not its top face) above the bottom face of
    /// the board, in metres. Falls strictly with the index: layer 0 (top) is the highest, no two layers share a
    /// height ([`DcProblem::validate`] refuses equal or rising heights, since a barrel segment needs a length).
    pub z_m: f64,
}

/// A simple polygon with holes, in metres. Rings are closed implicitly (last point is not repeated).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Poly {
    /// Outer boundary, counter-clockwise.
    pub outer: Vec<Point>,
    /// Holes, clockwise, each inside `outer`.
    pub holes: Vec<Vec<Point>>,
}

impl Poly {
    /// Creates a polygon without holes.
    pub fn new(outer: Vec<Point>) -> Self {
        Self {
            outer,
            holes: Vec::new(),
        }
    }

    /// Axis-aligned rectangle from two opposite corners, counter-clockwise.
    pub fn rect(a: Point, b: Point) -> Self {
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
        Self::new(vec![
            Point::new(x0, y0),
            Point::new(x1, y0),
            Point::new(x1, y1),
            Point::new(x0, y1),
        ])
    }

    /// Copper area in square metres: area of the outer ring minus the areas of the holes (orientation ignored).
    pub fn area_m2(&self) -> f64 {
        ring_area(&self.outer).abs() - self.holes.iter().map(|h| ring_area(h).abs()).sum::<f64>()
    }
}

/// Signed shoelace area of a ring (positive when counter-clockwise).
pub(crate) fn ring_area(ring: &[Point]) -> f64 {
    let n = ring.len();
    if n < 3 {
        return 0.0;
    }
    let mut twice = 0.0;
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        twice += a.x * b.y - b.x * a.y;
    }
    twice / 2.0
}

/// The merged copper of one net on one layer. Polygons of one layer do not overlap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerCopper {
    /// Layer the copper lies on.
    pub layer: LayerIndex,
    /// Disjoint polygons of copper, as left after drilling: every drilled hole (via, plated or unplated pad hole)
    /// is a hole in the polygon whose edge is the drilled diameter.
    pub polys: Vec<Poly>,
}

/// A plated barrel joining copper layers: a via or a plated through hole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Barrel {
    /// Stable identifier of the via or pad (from the board, R12 IDs).
    pub id: String,
    /// Centre of the barrel in metres.
    pub at: Point,
    /// Drilled hole diameter in metres (before plating, not the finished hole). The plated wall lies inside it: the
    /// wall is the annulus from
    /// `drill_m / 2 - plating_m` to `drill_m / 2`, and the copper of [`LayerCopper::polys`] ends at `drill_m / 2`.
    ///
    /// Where the barrel meets the copper: on each layer, the barrel belongs to the polygon hole that contains `at`
    /// and matches the drill, and it joins the copper along that hole's edge. A hole matches when its perimeter / π
    /// is within 5 % of `drill_m`: `tr-pdn-extract` writes drilled holes as equal-area polygons (32 corners: perimeter
    /// 0.2 % above the circle's) and slots with `drill_m` = perimeter / π, so a drilled hole of any polygon down to
    /// six corners (5 %) matches, while a cut-out, an anti-pad or a loop of copper around a barrel without a land
    /// on that layer does not (the barrel then joins nothing there). A polygonised circle or a slot may lie a little inside or
    /// outside `drill_m / 2` (an extractor may keep the hole's area or its perimeter); consumers must not find the
    /// joint by testing the distance to `drill_m / 2`. Where no hole contains `at` (solid copper, no land drilled),
    /// the barrel joins the copper around `at`. A barrel that reaches copper of its net on fewer than two layers
    /// joins nothing; solvers report it with [`Assumption::BARREL_NOT_CONNECTED`] and never drop it silently.
    /// A slot or other non-round hole is given as a round barrel of the same perimeter (`drill_m = perimeter / π`,
    /// keeping the wall cross-section) and reported with [`Assumption::SLOT_AS_ROUND_BARREL`].
    pub drill_m: f64,
    /// Plating thickness of the barrel wall in metres. The board model has no plating thickness: the extractor
    /// takes it as input and fails with [`crate::PdnError::MissingData`] without it; a value chosen by the user as a
    /// default is reported with [`Assumption::PLATING_DEFAULT`].
    pub plating_m: f64,
    /// Upper end of the barrel (smaller layer index).
    pub from: LayerIndex,
    /// Lower end of the barrel (larger layer index). The barrel joins every layer from `from` to `to` on which the net
    /// has copper at the barrel; a segment between two such layers has the length
    /// `|z_m(upper) - z_m(lower)|`, the distance between the layers' copper mid-planes.
    pub to: LayerIndex,
}

/// A component pin, by designator and pin designator.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PinRef {
    /// Component designator, e.g. `U1`.
    pub component: String,
    /// Pin designator, e.g. `7` or `VDD`.
    pub pin: String,
}

impl PinRef {
    /// Creates a pin reference.
    pub fn new(component: impl Into<String>, pin: impl Into<String>) -> Self {
        Self {
            component: component.into(),
            pin: pin.into(),
        }
    }
}

/// Copper of a pad through which current enters or leaves a net.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerContact {
    /// Layer of the contact patch.
    pub layer: LayerIndex,
    /// Contact patch in metres.
    pub poly: Poly,
}

/// A place where current enters the copper of a net: one pad of a component pin.
///
/// Each contact patch is equipotential (an ideal conductor laid on the copper), not a uniform current density; all
/// patches of one terminal, and all pins of one [`DeviceTerminal`], are at one potential. A terminal that no device
/// uses is a probe: the solver still reports its voltage in [`PinResult`] (with zero current).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Terminal {
    /// Stable identifier of the pad (from the board, R12 IDs).
    pub pad_id: String,
    /// The component pin the pad belongs to.
    pub pin: PinRef,
    /// Contact patches, one per copper layer the pad touches.
    pub contacts: Vec<LayerContact>,
    /// Layer where the component's lead is soldered, for a through-hole pad (contacts on several layers around a
    /// [`Barrel`] of its net). With it, the device connects on that layer's contact only and the current reaches the
    /// other layers through the pad's plating, which is checked like a via barrel. Without it, all contacts are held
    /// at one potential, the plating carries no current, and the solver names such pads in a
    /// [`Assumption::PAD_PLATING_NOT_CHECKED`] entry. The same holds where the barrels inside the pad do not join
    /// every layer of it to the soldered one (overlapping holes that match no drill, a blind via that ends short of
    /// the soldered layer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soldered: Option<LayerIndex>,
}

/// Everything a solver needs to know about the copper of one net.
///
/// Copper islands that carry no terminal stay in `areas`; the extractor reports them (code
/// [`Assumption::ISLAND_WITHOUT_TERMINAL`]) and the solver leaves them out of the linear system (they carry no current),
/// so they never make the system singular.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetCopper {
    /// Key of the net.
    pub net: NetKey,
    /// Merged copper per layer.
    pub areas: Vec<LayerCopper>,
    /// Vias and plated holes of the net.
    pub barrels: Vec<Barrel>,
    /// Pads where devices connect.
    pub terminals: Vec<Terminal>,
}

impl NetCopper {
    /// Identifiers of the plated holes inside a pad that touches several layers and is held at one potential: its
    /// soldered layer is not given, or `result` names the pad under [`Assumption::PAD_PLATING_NOT_CHECKED`]. The
    /// component's pin joins these layers in the model, so the current in the wall of such a hole is not known: the
    /// result has 0 A there. A pad whose soldered layer the solve used has its plating solved like a via.
    pub fn pin_holes(&self, result: &DcResult) -> BTreeSet<&str> {
        let within = |b: &Barrel, ring: &[Point]| {
            let between = |v: f64, of: fn(&Point) -> f64| {
                ring.iter().any(|q| of(q) <= v) && ring.iter().any(|q| of(q) >= v)
            };
            between(b.at.x, |q| q.x) && between(b.at.y, |q| q.y)
        };
        let held = |t: &Terminal| {
            let tag = format!("({})", t.pad_id);
            t.soldered.is_none()
                || result.assumptions.iter().any(|a| {
                    a.code == Assumption::PAD_PLATING_NOT_CHECKED && a.detail.contains(&tag)
                })
        };
        let pads = || {
            self.terminals
                .iter()
                .filter(move |t| t.contacts.len() > 1 && held(t))
        };
        let filled =
            |b: &&Barrel| pads().any(|t| t.contacts.iter().any(|c| within(b, &c.poly.outer)));
        let holes = self.barrels.iter().filter(filled);
        holes.map(|b| b.id.as_str()).collect()
    }
}

/// Connection of a device to a net: one or more pins. All pads of these pins are at one potential (see
/// [`Terminal`]); how the device current splits over them follows from the copper and is reported per pad in
/// [`PinResult`] (assumption [`Assumption::PIN_CURRENT_SHARED`]), never as an equal share.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceTerminal {
    /// Net the pins belong to.
    pub net: NetKey,
    /// Pins of the device on that net; each must match a [`Terminal`] of the net.
    pub pins: Vec<PinRef>,
}

/// Input side model of a voltage regulator.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum RegulatorInput {
    /// Switching regulator: input power = output power / efficiency (0 < efficiency ≤ 1).
    Efficiency(f64),
    /// Linear regulator: input current = output current + quiescent bias current in amperes.
    Bias(f64),
}

/// What a device does electrically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeviceKind {
    /// Ideal source `v` volts behind output resistance `r_out` ohms, from `neg` to `pos`.
    VoltageSource {
        /// Open-circuit voltage in volts.
        v: f64,
        /// Output resistance in ohms (0 = ideal).
        r_out: f64,
        /// Positive terminal.
        pos: DeviceTerminal,
        /// Negative (return) terminal.
        neg: DeviceTerminal,
    },
    /// Constant current `i` amperes drawn from `pos` and returned into `neg`.
    CurrentSink {
        /// Current in amperes.
        i: f64,
        /// Terminal the current is drawn from.
        pos: DeviceTerminal,
        /// Terminal the current returns into.
        neg: DeviceTerminal,
    },
    /// Resistor of `r` ohms between `a` and `b`.
    Resistor {
        /// Resistance in ohms.
        r: f64,
        /// First terminal.
        a: DeviceTerminal,
        /// Second terminal.
        b: DeviceTerminal,
    },
    /// Series element (ferrite, shunt, diode) modelled as resistance `r` plus fixed drop `v_drop` from `a` to `b`.
    Series {
        /// Resistance in ohms.
        r: f64,
        /// Fixed voltage drop in volts in the direction `a` → `b`.
        v_drop: f64,
        /// Input terminal.
        a: DeviceTerminal,
        /// Output terminal.
        b: DeviceTerminal,
    },
    /// Voltage regulator: output `v_out` volts behind `r_out` ohms, input current from the [`RegulatorInput`] model.
    Regulator {
        /// Output voltage in volts.
        v_out: f64,
        /// Output resistance in ohms.
        r_out: f64,
        /// Input side model.
        input: RegulatorInput,
        /// Positive input terminal: the input voltage `in_pos − in_neg` must be positive (≥ 1 mV), so a regulator
        /// on a negative rail has `in_pos` on ground and `in_neg` on the negative rail; otherwise the solve fails
        /// with [`PdnError::InvalidInput`]. A linear regulator ([`RegulatorInput::Bias`]) draws |output current| +
        /// quiescent current, whatever the sign of `v_out`.
        in_pos: DeviceTerminal,
        /// Input return terminal.
        in_neg: DeviceTerminal,
        /// Positive output terminal.
        out_pos: DeviceTerminal,
        /// Output return terminal.
        out_neg: DeviceTerminal,
    },
}

impl DeviceKind {
    /// All terminals of the device, in declaration order.
    pub fn terminals(&self) -> Vec<&DeviceTerminal> {
        match self {
            Self::VoltageSource { pos, neg, .. } | Self::CurrentSink { pos, neg, .. } => {
                vec![pos, neg]
            }
            Self::Resistor { a, b, .. } | Self::Series { a, b, .. } => vec![a, b],
            Self::Regulator {
                in_pos,
                in_neg,
                out_pos,
                out_neg,
                ..
            } => vec![in_pos, in_neg, out_pos, out_neg],
        }
    }
}

/// A device of the power tree attached to the copper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    /// Stable identifier, unique in the problem.
    pub id: DeviceId,
    /// Electrical behaviour and terminals.
    pub kind: DeviceKind,
}

/// Conductor material of the copper.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Material {
    /// Conductivity at 20 °C in S/m.
    pub sigma_20: f64,
    /// Temperature coefficient of resistance per kelvin.
    pub alpha: f64,
    /// Copper temperature in °C used for the solve.
    pub temp_c: f64,
}

impl Material {
    /// Annealed copper per the International Annealed Copper Standard (IEC 60028): σ = 5.8e7 S/m at 20 °C,
    /// α = 0.00393 /K.
    pub fn annealed_copper(temp_c: f64) -> Self {
        Self {
            sigma_20: 5.8e7,
            alpha: 0.003_93,
            temp_c,
        }
    }

    /// Conductivity at [`Material::temp_c`] in S/m: σ20 / (1 + α (T − 20)).
    pub fn sigma(&self) -> f64 {
        self.sigma_20 / (1.0 + self.alpha * (self.temp_c - 20.0))
    }
}

/// Mesh controls for the solver.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MeshSettings {
    /// Largest element edge in metres.
    pub max_edge_m: f64,
    /// Smallest element edge in metres (refinement near terminals and barrels stops here).
    pub min_edge_m: f64,
}

/// Limits checked after the solve; `None` = not checked (no invented defaults).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Limits {
    /// Largest allowed voltage drop as a fraction of the rail voltage (0.03 = 3 %).
    pub max_drop_fraction: Option<f64>,
    /// Largest allowed current density in copper, A/m², compared with the peak of the triangles. At a re-entrant
    /// (inner) corner the exact density is unbounded, so that peak grows as the mesh is refined: judge a violation
    /// there by its area, not by the single peak value.
    pub max_current_density: Option<f64>,
    /// Largest allowed current through one barrel, A.
    pub max_barrel_current: Option<f64>,
}

/// A complete DC problem: copper, devices, material, mesh and limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DcProblem {
    /// Copper layers, ordered by index starting at 0.
    pub layers: Vec<CopperLayer>,
    /// Copper of every net in the analysis.
    pub nets: Vec<NetCopper>,
    /// Sources, loads and series elements.
    pub devices: Vec<Device>,
    /// Conductor material.
    pub material: Material,
    /// Mesh controls.
    pub mesh: MeshSettings,
    /// Limits to report violations against.
    pub limits: Limits,
}

/// A place on the board: net, layer and point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Location {
    /// Net of the place.
    pub net: NetKey,
    /// Layer of the place.
    pub layer: LayerIndex,
    /// Point in metres.
    pub at: Point,
}

/// Solved field of one net on one layer: a triangle mesh with node voltages and element current densities.
///
/// Zero of all absolute voltages (here, in [`PinResult::voltage`] and wherever else a result gives a potential):
/// the return pin (`neg`, or `out_neg` of a regulator) of the first source or regulator output in
/// [`DcProblem::devices`] order whose return lies in that circuit. A circuit is the copper and devices joined by
/// copper, barrels, resistors, series parts and sources; a regulator's input and output are not joined (it is
/// isolating as far as the solver knows). So: one source → 0 V on its return pin, a negative source gives
/// negative voltages, several sources on a common ground → 0 V on the first one's return pin on that ground;
/// separate (isolated) grounds each have their own 0 V, at the first such return pin in their circuit, and
/// voltages of two isolated circuits must not be compared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerField {
    /// Net of the field.
    pub net: NetKey,
    /// Layer of the field.
    pub layer: LayerIndex,
    /// Mesh nodes in metres.
    pub nodes: Vec<Point>,
    /// Triangles as indices into `nodes`, counter-clockwise.
    pub triangles: Vec<[u32; 3]>,
    /// Voltage of each node in volts.
    pub voltage: Vec<f64>,
    /// Current density vector of each triangle in A/m² (x, y).
    pub current_density: Vec<[f64; 2]>,
}

/// Solved values at one pad ([`Terminal`]) of the analysed nets, whether a device uses it or not; a pad without a
/// device is a probe with zero current. A pin with several pads has one entry per pad.
///
/// A pad on copper that is joined to no device (an island, or a net no device touches) has no defined voltage: it
/// gets no entry here, is listed in an [`Assumption::ISLAND_WITHOUT_TERMINAL`] entry, and takes no part in
/// [`RailResult`] or [`Violation`]s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PinResult {
    /// The pin.
    pub pin: PinRef,
    /// Net of the pin.
    pub net: NetKey,
    /// Voltage of the pin, volts: of its contacts, which are one node; for a through-hole pad whose soldered layer
    /// is used ([`Terminal::soldered`]), of its contact on that layer, where the lead joins the copper (its other
    /// layers sit lower or higher by the drop in the plating).
    pub voltage: f64,
    /// Current flowing from the copper into the pin, amperes (negative = out of the pin into the copper).
    pub current: f64,
}

/// Solved values of one barrel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarrelResult {
    /// Identifier of the barrel ([`Barrel::id`]).
    pub id: String,
    /// Net of the barrel.
    pub net: NetKey,
    /// Largest current in any segment of the barrel, amperes. Always a positive magnitude (≥ 0), whatever the
    /// direction of flow; [`Limits::max_barrel_current`] is compared with it.
    pub current: f64,
    /// Voltage difference between the barrel's two ends, volts, with sign: voltage at the upper end ([`Barrel::from`])
    /// minus voltage at the lower end ([`Barrel::to`]); positive when current flows downwards. Unlike `current` and
    /// [`RailResult::worst_drop`] it is not a magnitude.
    pub voltage_drop: f64,
}

/// Summary of one rail.
///
/// Every net whose potential the ideal sources fix is a rail, decided by the circuit, never by the order or the
/// ids of the devices. A net can be judged in two roles, and is checked against the stricter of them:
/// - as an output: the net on the output side (`pos`, `out_pos`) of a voltage source or regulator of at least
///   1 mV, with that device's `v` (`v_out`) as nominal, measured from the device's own return pin;
/// - as a return: the net on the return side (`neg`, `out_neg`) of one, with a nominal of 0 V, measured from the
///   return pin of every device that returns into it, each judged against that device's own |voltage|; the
///   reference with the largest fraction decides (and gives `limit_basis`).
///
/// A ground that is the return of +5 V and, written as `pos` = ground and `neg` = VEE, also the output of a −5 V
/// supply holds both roles: its rise against the +5 V return pin counts however the −5 V supply is written. Of the
/// two, the role whose worst drop is the larger fraction of its basis decides the result (an output on equal
/// terms).
///
/// Behind series parts (ferrite, shunt, diode) each source or regulator output hands on both its roles, less the
/// parts' `v_drop`, along the paths of fewest parts (a loop of parts adds nothing, so unrelated nets cannot change
/// a verdict). A role crosses into every net with no source or regulator on it. Into a net that has one it crosses
/// only on the way of this supply's current, where it carries at least 1 % of it (estimated through the series parts
/// alone, each net one node, with 1 A sent between the supply's net and that net; a ground beside a ring that the
/// current hardly takes keeps out): a return on any path of parts from the supply's return net to a net
/// where a consumer of this supply ends (an analog ground behind a ferrite, and a
/// power ground behind that, keep the limit of the supply whose load current passes them, even with a regulator on
/// them and a shorter direct path beside them, while the main ground takes nothing from that regulator); an output
/// on any path of parts from the supply's output net to a net where a consumer of it starts (48 V through a fuse to a
/// net that another supply stands on, and on to the load), never into or through another supply's output (two
/// supplies joined by a diode do not judge each other). A consumer of a supply is a load, resistor or regulator input
/// with one end reached through parts from the supply's output and the other from its return, whatever sources stand
/// on the way (a load whose two ends both carry a floating supply of their own still keeps its supply's limit on
/// both), and it starts at the end with fewer parts to the output. Paths of equal length with different `v_drop`s
/// each keep their own reference (later parts shift them all, so any of them can end up deciding); equal ones are one,
/// and a net that takes more than 4096 different ones from one supply is rejected with [`crate::PdnError::TooManyReferences`] when a drop
/// limit is given; without one, that net and the nets reached from it are left unjudged and named in a
/// [`Assumption::NET_NOT_A_RAIL`] entry. A nominal within 1 nV of 0 is 0 (12 V less 12 V of drops, in any order). An output behind parts is a rail of its own nominal, however small, and each
/// supply keeps its own signed nominal to the end: of several, those of the lowest |nominal| decide (+5 V and −5 V
/// on one net behind a 0.3 V part are 4.7 V and −5.3 V, and the 4.7 V side decides). A return behind parts stays a
/// return, judged against the voltage of its own supply (not the diode's). Where references tie (devices of equal
/// |voltage|, or paths of equal length), the drop is the worst measured from any of them, each in its own
/// polarity, so neither ids nor order can change a verdict. A source or regulator output below 1 mV (a net tie or current probe) fixes
/// a potential but feeds no rail: it joins its two nets like a series part with `v_drop` = its voltage, so 1 µV
/// behaves like 0 V. A net with no voltage of at least 1 mV to be judged against is no rail and is named in a
/// [`Assumption::NET_NOT_A_RAIL`] entry: the check is never skipped in silence. Nominal voltages take the ideal
/// values only (`v`, `v_out`, minus `v_drop` of series parts), never the drops across `r_out` or series
/// resistance; a source with `v < 0` gives a negative nominal. A net that no source fixes (e.g. behind a resistor)
/// is no rail and is listed in an assumption.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RailResult {
    /// Net of the rail.
    pub net: NetKey,
    /// Nominal voltage of the rail (see above), volts.
    pub nominal: f64,
    /// Worst voltage drop on the rail, volts. Always a positive magnitude (≥ 0), whatever the sign of the rail:
    /// voltages are measured against the return pin of the source or regulator output that feeds the rail (not a
    /// global zero, so a ground shift between that pin and another source does not hide or add a drop); the drop
    /// is the largest shortfall of that voltage, in magnitude, at any point of the net's copper, against the voltage
    /// the source or regulator delivers at its own pins (its `r_out` sag is not counted, the copper and series parts
    /// are); for a return net (nominal 0) the largest |voltage| away from that return pin. Compared with
    /// [`Limits::max_drop_fraction`] times |nominal| (for a return net, the lowest |voltage| of the sources and
    /// regulators returning into it).
    pub worst_drop: f64,
    /// Where the worst drop occurs.
    pub worst_at: Location,
    /// Power dissipated in the rail's copper, watts.
    pub copper_power: f64,
    /// Voltage the drop is judged against, volts (≥ 0): [`Limits::max_drop_fraction`] times this is the limit.
    /// |nominal| for a rail, for a return net the lowest |voltage| of the sources and regulators returning into it.
    /// A report or map reads it from here rather than working it out again.
    #[serde(default)]
    pub limit_basis: f64,
    /// What the voltages of `worst_drop` are measured from: the return terminal of each source or regulator output
    /// that decides the rail (several only where devices of equal |voltage| tie; the drop is then the worst over
    /// them). A place at voltage `u` has, with `rel = u − reference.voltage`, the drop `target − rel` for an output
    /// reference (sign as `target`: `rel − target` for a negative one) and `|rel − target|` for a return reference.
    #[serde(default)]
    pub measured_from: Vec<RailReference>,
}

/// A return terminal a rail's drop is measured from (see [`RailResult::measured_from`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RailReference {
    /// Source or regulator whose return terminal it is.
    pub device: DeviceId,
    /// That terminal (`neg` of a source, `out_neg` of a regulator).
    pub terminal: DeviceTerminal,
    /// Voltage of the terminal in the result's zero (see [`LayerField`]), volts.
    pub voltage: f64,
    /// Voltage the device delivers between its output and this terminal, volts (after `r_out`); 0 for a return
    /// net. A net behind a series part has it less the part's `v_drop`.
    pub target: f64,
    /// Which role of the rail this reference judges (see [`RailResult`]).
    #[serde(default)]
    pub role: RailRole,
}

impl RailReference {
    /// Voltage a place without any drop has, in the result's zero, volts.
    pub fn no_drop(&self) -> f64 {
        self.voltage + self.target
    }

    /// Drop at a place with voltage `u`, volts; positive = voltage lost (for a return net the deviation either way).
    pub fn drop_at(&self, u: f64) -> f64 {
        let lost = self.no_drop() - u;
        match self.role {
            RailRole::Output => lost * self.target.signum(),
            RailRole::Return => lost.abs(),
        }
    }
}

impl RailResult {
    /// Drop at a place of the rail with voltage `u`, volts, counted as [`RailResult::worst_drop`] is: the largest over
    /// [`RailResult::measured_from`]. `None` when the result names no reference.
    pub fn drop_at(&self, u: f64) -> Option<f64> {
        let drops = self.measured_from.iter().map(|r| r.drop_at(u));
        drops.reduce(f64::max)
    }

    /// Voltage of a place against the return its drop is measured from, volts, for a place with voltage `u` in the
    /// result's zero. With several references it is the one with the largest drop. `None` when the result names none.
    pub fn voltage_at(&self, u: f64) -> Option<f64> {
        let worst = |a: &&RailReference, b: &&RailReference| a.drop_at(u).total_cmp(&b.drop_at(u));
        let from = self.measured_from.iter().max_by(worst)?;
        Some(u - from.voltage)
    }
}

/// Role in which a rail is judged (see [`RailResult`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RailRole {
    /// The output of a source or regulator (or a net behind one): the drop is the shortfall of the delivered
    /// voltage.
    #[default]
    Output,
    /// The return of sources or regulators (or a net behind one): the drop is the deviation either way.
    Return,
}

/// Which limit a violation breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViolationKind {
    /// [`Limits::max_drop_fraction`].
    VoltageDrop,
    /// [`Limits::max_current_density`].
    CurrentDensity,
    /// [`Limits::max_barrel_current`].
    BarrelCurrent,
}

/// A place where a result exceeds a limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Violation {
    /// Broken limit.
    pub kind: ViolationKind,
    /// Where it is broken.
    pub at: Location,
    /// Solved value, in the limit's unit.
    pub value: f64,
    /// The limit, in the same unit.
    pub limit: f64,
}

/// An assumption the computation made that the user should know about (e.g. a default plating thickness).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assumption {
    /// Short machine-readable code, e.g. [`Assumption::PIN_CURRENT_SHARED`].
    pub code: String,
    /// Human-readable explanation.
    pub detail: String,
}

impl Assumption {
    /// A slot or non-round plated hole was modelled as a round barrel of equal perimeter.
    pub const SLOT_AS_ROUND_BARREL: &'static str = "slot-as-round-barrel";
    /// A barrel plating thickness was not known and the user's default was used.
    pub const PLATING_DEFAULT: &'static str = "plating-default";
    /// A copper island of the net touches no terminal; it is shown but carries no current.
    pub const ISLAND_WITHOUT_TERMINAL: &'static str = "island-without-terminal";
    /// The current of a device terminal with several pins was split over its pads by the solve, not given per pin.
    pub const PIN_CURRENT_SHARED: &'static str = "pin-current-shared";
    /// A barrel reaches copper of its net on fewer than two layers, so it carries no current.
    pub const BARREL_NOT_CONNECTED: &'static str = "barrel-not-connected";
    /// A net with devices that no ideal source fixes (no rail); its voltage drop is not checked against limits.
    pub const NET_NOT_A_RAIL: &'static str = "net-not-a-rail";
    /// Several pads touch the ring of one via: they are one node, the via's current is reported on the first of
    /// them by pin name and the split between them is not defined.
    pub const SHARED_VIA_RING: &'static str = "shared-via-ring";
    /// A net's copper falls into separate pieces that each carry device terminals (for example a ground cut under a
    /// regulator); the pieces are joined only through the devices, as drawn.
    pub const NET_SPLIT: &'static str = "net-split";
    /// Through-hole pads whose soldered layer cannot be used ([`Terminal::soldered`]): it is not given, the pad has
    /// no contact on it, or no plating or copper of the net joins every layer of the pad to it. All their contacts
    /// are held at one potential and the current in their plating is not compared with [`Limits::max_barrel_current`].
    /// Also named: pads whose layers are joined, but by no barrel inside the pad (its own hole matches no drill), so
    /// the current between them goes through the net's copper and barrels elsewhere.
    pub const PAD_PLATING_NOT_CHECKED: &'static str = "pad-plating-not-checked";

    /// Creates an assumption from one of the codes above (or a new one) and an explanation.
    pub fn new(code: &str, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: detail.into(),
        }
    }
}

/// Result of a DC solve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DcResult {
    /// Fields per net and layer.
    pub fields: Vec<LayerField>,
    /// Values per device pin.
    pub pins: Vec<PinResult>,
    /// Values per barrel.
    pub barrels: Vec<BarrelResult>,
    /// Summary per rail.
    pub rails: Vec<RailResult>,
    /// Exceeded limits.
    pub violations: Vec<Violation>,
    /// Assumptions made.
    pub assumptions: Vec<Assumption>,
    /// Final relative residual of the linear solve (‖b − Ax‖ / ‖b‖).
    pub residual: f64,
}
