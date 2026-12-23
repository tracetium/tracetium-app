//! The case file format (`schema` 1). SI units, Y axis up, layer 0 = top copper.

use serde::{Deserialize, Serialize};

use crate::Shape;

/// One reference case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// Version of the file format.
    pub schema: u32,
    /// Name of the case, equal to its file name.
    pub id: String,
    /// Short title for reports.
    pub title: String,
    /// What the case proves about a solver.
    pub checks: String,
    /// Inputs.
    pub model: Model,
    /// Values or errors a correct solver gives.
    pub expected: Vec<Expected>,
    /// How the values follow from the inputs, one step per entry.
    pub derivation: Vec<String>,
    /// Literature behind the derivation.
    pub references: Vec<String>,
    /// Where the closed form stops being valid.
    pub limits: String,
}

/// Inputs of a case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Model {
    /// Steady current in copper.
    Dc(DcModel),
    /// Impedance over frequency.
    Ac(AcModel),
}

/// Inputs of a DC case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DcModel {
    /// Copper layers from the top.
    pub layers: Vec<LayerInput>,
    /// Conductor material.
    pub material: MaterialInput,
    /// Copper of the nets.
    pub nets: Vec<NetInput>,
    /// Sources, loads and elements between pins.
    pub devices: Vec<DeviceInput>,
    /// Allowed drop as a fraction of the rail voltage; `None` = not checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_drop_fraction: Option<f64>,
}

/// A copper layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerInput {
    /// Position in the stack, 0 = top.
    pub index: u32,
    /// Copper thickness in metres; 0 stands for "not known" in the case about missing data.
    pub thickness_m: f64,
    /// Height of the mid-plane above the bottom of the board in metres.
    pub z_m: f64,
}

/// Conductor material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialInput {
    /// Conductivity at 20 °C in S/m.
    pub sigma_20_s_per_m: f64,
    /// Temperature coefficient of resistance per kelvin.
    pub alpha_per_k: f64,
    /// Copper temperature in °C.
    pub temp_c: f64,
}

/// Copper, barrels and pins of one net.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetInput {
    /// Name of the net, unique in the case.
    pub name: String,
    /// Copper islands before drilling; those of one layer do not touch. [`DcModel::problem`] cuts the holes.
    pub copper: Vec<ShapeOnLayer>,
    /// Vias.
    pub barrels: Vec<BarrelInput>,
    /// Pins and their contact areas, which lie inside the copper.
    pub terminals: Vec<TerminalInput>,
}

/// A shape on a layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeOnLayer {
    /// Layer index.
    pub layer: u32,
    /// The shape.
    pub shape: Shape,
}

/// A plated barrel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarrelInput {
    /// Name of the barrel.
    pub id: String,
    /// Centre in metres.
    pub at: [f64; 2],
    /// Drilled hole diameter in metres, before plating.
    pub drill_m: f64,
    /// Thickness of the plating inside the drilled hole in metres.
    pub plating_m: f64,
    /// Upper layer.
    pub from: u32,
    /// Lower layer.
    pub to: u32,
    /// Outline of the hole in the copper; `None` = the drilled circle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hole: Option<Hole>,
}

/// Outline of a drilled hole that is not drawn as a fine circle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Hole {
    /// Regular polygon with the area of the drilled circle: its corners lie outside of the circle.
    Polygon {
        /// Number of corners.
        corners: u32,
    },
    /// Slot along x with round ends; the barrel then has the drill perimeter / π.
    Slot {
        /// Length over the round ends in metres.
        length_m: f64,
        /// Width in metres.
        width_m: f64,
    },
}

/// A pin on the copper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalInput {
    /// Pin as `component.pin`, e.g. `U1.2`.
    pub pin: String,
    /// Contact areas.
    pub contacts: Vec<ShapeOnLayer>,
}

/// A device between pins (`component.pin`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeviceInput {
    /// Voltage source with an output resistance.
    VoltageSource {
        /// Name.
        id: String,
        /// Positive pins.
        plus: Vec<String>,
        /// Negative pins.
        minus: Vec<String>,
        /// Open-circuit voltage in volts.
        v: f64,
        /// Output resistance in ohms, 0 = ideal.
        r_out_ohm: f64,
    },
    /// Load drawing a constant current from `plus` into `minus`.
    CurrentSink {
        /// Name.
        id: String,
        /// Pins the current is taken from.
        plus: Vec<String>,
        /// Pins the current returns to.
        minus: Vec<String>,
        /// Current in amperes.
        i_a: f64,
    },
    /// Element in series with a rail: current through it from `plus` to `minus` drops `v_drop` plus `r_ohm` times it.
    Series {
        /// Name.
        id: String,
        /// Input pins.
        plus: Vec<String>,
        /// Output pins.
        minus: Vec<String>,
        /// Resistance in ohms.
        r_ohm: f64,
        /// Fixed drop in volts.
        v_drop: f64,
    },
    /// Switching regulator.
    Regulator {
        /// Name.
        id: String,
        /// Input pins.
        input: Vec<String>,
        /// Output pins.
        output: Vec<String>,
        /// Ground pins of the input, and of the output unless that has its own.
        ground: Vec<String>,
        /// Ground pins of an output that is isolated from the input.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output_ground: Option<Vec<String>>,
        /// Output voltage without load in volts.
        v_out: f64,
        /// Output resistance in ohms.
        r_out_ohm: f64,
        /// Power at the output pins / power at the input pins.
        efficiency: f64,
    },
}

/// Inputs of an AC case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcModel {
    /// Branches connected in parallel.
    Parallel(Vec<Branch>),
    /// A pair of planes with ports.
    PlanePair(PlanePair),
    /// A power via beside its ground via.
    ViaPair(ViaPair),
    /// A target impedance to be met with equal capacitors.
    Target(Target),
}

/// A series R-L-C branch (capacitor, or a regulator when `c_f` is `None`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    /// Name.
    pub id: String,
    /// Series resistance in ohms.
    pub r_ohm: f64,
    /// Series inductance in henries.
    pub l_h: f64,
    /// Capacitance in farads; `None` = no capacitor in the branch.
    pub c_f: Option<f64>,
    /// Number of equal branches in parallel.
    pub count: u32,
    /// Via pair that connects the branch, in series with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<ViaPair>,
}

/// Two rectangular planes with open edges, one corner at the origin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanePair {
    /// Size in x and y in metres.
    pub size_m: [f64; 2],
    /// Distance of the planes in metres.
    pub separation_m: f64,
    /// Relative permittivity between the planes.
    pub eps_r: f64,
    /// Loss tangent of the dielectric.
    pub tan_delta: f64,
    /// The planes have no conductor loss.
    pub lossless_conductors: bool,
    /// Points where current enters or voltage is read.
    pub ports: Vec<PlanePort>,
}

/// A point port between the planes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanePort {
    /// Name.
    pub id: String,
    /// Position in metres.
    pub at: [f64; 2],
}

/// Two parallel vias carrying opposite currents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViaPair {
    /// Length of the vias in metres.
    pub length_m: f64,
    /// Distance of the centres in metres.
    pub spacing_m: f64,
    /// Outer diameter of a via in metres.
    pub diameter_m: f64,
}

/// A rail with its allowed ripple and the capacitor offered for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Rail voltage in volts.
    pub rail_v: f64,
    /// Allowed ripple as a fraction of the rail voltage.
    pub ripple_fraction: f64,
    /// Current step of the load in amperes.
    pub step_a: f64,
    /// Lowest and highest frequency of the target in hertz.
    pub band_hz: [f64; 2],
    /// The capacitor to be used.
    pub capacitor: Branch,
}

/// One expected value, or the expected failure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Expected {
    /// A complex value.
    Complex(ComplexValue),
    /// A real value.
    Real(RealValue),
    /// The solver must refuse the case.
    Error(ExpectedError),
}

/// Expected complex value; the tolerance is relative to its magnitude.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComplexValue {
    /// What is measured.
    pub quantity: Quantity,
    /// SI unit.
    pub unit: String,
    /// Real part.
    pub re: f64,
    /// Imaginary part (time factor exp(+jωt)).
    pub im: f64,
    /// Allowed relative deviation.
    pub rel_tol: f64,
}

/// Expected real value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealValue {
    /// What is measured.
    pub quantity: Quantity,
    /// SI unit, `1` for a count.
    pub unit: String,
    /// The value.
    pub value: f64,
    /// Allowed relative deviation.
    pub rel_tol: f64,
    /// Allowed absolute deviation on top, for values that are zero or judged against a larger one.
    #[serde(default)]
    pub abs_tol: f64,
}

/// Expected failure: any of the listed reasons is right.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedError {
    /// Accepted reasons.
    pub error: Vec<ErrorReason>,
}

/// Why a solver must refuse a case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorReason {
    /// Pins that exchange current are on separate islands.
    Disconnected,
    /// A load has no way back to its source.
    NoReturnPath,
    /// Data needed for the computation is missing.
    MissingData,
    /// A value is outside its allowed range.
    InvalidInput,
}

/// What an expected value measures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Quantity {
    /// Voltage of pin `plus` against pin `minus`.
    VoltageBetween {
        /// Pin the voltage is measured at.
        plus: String,
        /// Pin it is measured against.
        minus: String,
    },
    /// Voltage of a pin against the negative pin of the source, which is the zero of the result.
    VoltageAt {
        /// The pin.
        pin: String,
    },
    /// Current from the copper into a pin; negative where the pin feeds the copper.
    PinCurrent {
        /// The pin.
        pin: String,
    },
    /// Worst drop the result reports for a rail.
    RailWorstDrop {
        /// Net name.
        net: String,
    },
    /// 1 when the result reports a drop above the limit on one of the nets, else 0.
    DropOverLimit {
        /// Nets on which the report counts.
        nets: Vec<String>,
    },
    /// 1 when the result lists an assumption with this code, else 0.
    AssumptionReported {
        /// The code.
        code: String,
    },
    /// Magnitude of the current density at a point.
    CurrentDensityAt {
        /// Layer index.
        layer: u32,
        /// Point in metres.
        at: [f64; 2],
    },
    /// Power turned into heat in the copper of a net (barrels not included).
    CopperPower {
        /// Net name.
        net: String,
    },
    /// Largest current in a barrel, never negative.
    BarrelCurrent {
        /// Barrel name.
        barrel: String,
    },
    /// Current into the input pins of a regulator.
    DeviceInputCurrent {
        /// Device name.
        device: String,
    },
    /// Impedance of the parallel branches.
    Impedance {
        /// Frequency in hertz.
        f_hz: f64,
    },
    /// Voltage at port `to` per ampere into port `from`.
    TransferImpedance {
        /// Port the current enters.
        from: String,
        /// Port the voltage is read at.
        to: String,
        /// Frequency in hertz.
        f_hz: f64,
    },
    /// Series resonance of the first branch.
    SeriesResonanceHz,
    /// Frequency of the impedance peak between the resonances of two capacitors.
    AntiresonanceHz,
    /// Capacitance of the plane pair at low frequency.
    PlaneCapacitanceF,
    /// Lowest resonance of the plane pair.
    FirstPlaneResonanceHz,
    /// Inductance of the loop of the via pair.
    LoopInductanceH,
    /// Target impedance of the rail.
    TargetImpedanceOhm,
    /// Smallest number of capacitors that meets the target in the whole band.
    CapacitorCount,
}
