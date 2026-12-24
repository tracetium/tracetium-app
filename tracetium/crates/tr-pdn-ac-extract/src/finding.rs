//! What the extraction noticed and the user should know before trusting a result.

use std::fmt;

/// Which of the two nets of the rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NetRole {
    Supply,
    Return,
}

impl fmt::Display for NetRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Supply => "supply",
            Self::Return => "return",
        })
    }
}

/// A property of the dielectric between the planes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DielectricValue {
    Permittivity,
    LossTangent,
}

/// A value of a capacitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartValue {
    Capacitance,
    Esr,
    Esl,
}

impl fmt::Display for PartValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Capacitance => "capacitance",
            Self::Esr => "ESR",
            Self::Esl => "ESL",
        })
    }
}

/// Why a pad has no usable connection to its plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Connection {
    /// The component has no pad on the net.
    NoPad,
    /// The copper of the component side leads to no via that reaches the plane.
    NoVia,
    /// The pad lies on the layer of its plane but does not touch it.
    BesidePlane,
    /// The pad lies between the two planes.
    BetweenPlanes,
    /// The supply pad and the return pad are on different layers.
    TwoSides,
    /// The supply via and the return via touch: spacing and diameter in metres.
    ViasOverlap { spacing_m: f64, diameter_m: f64 },
    /// The via lies outside the facing copper, or that copper is smaller than the via. Place on the board in metres.
    OffPlane { x_m: f64, y_m: f64 },
}

impl fmt::Display for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPad => write!(f, "it has no pad on the net"),
            Self::NoVia => write!(
                f,
                "no via that reaches the plane is connected on the component side"
            ),
            Self::BesidePlane => write!(f, "the pad does not touch the plane on its layer"),
            Self::BetweenPlanes => write!(f, "the pad lies between the planes"),
            Self::TwoSides => write!(f, "its supply and return pads are on different layers"),
            Self::ViasOverlap {
                spacing_m,
                diameter_m,
            } => write!(
                f,
                "its vias are {:.3} mm apart with a diameter of {:.3} mm",
                spacing_m * 1e3,
                diameter_m * 1e3
            ),
            Self::OffPlane { x_m, y_m } => write!(
                f,
                "the via at ({:.3}, {:.3}) mm is not on the facing copper of the planes",
                x_m * 1e3,
                y_m * 1e3
            ),
        }
    }
}

/// Something that is missing from the result or limits it.
#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    /// A finding about the copper of one of the nets.
    Copper {
        net: NetRole,
        finding: tr_pdn_extract::Finding,
    },
    /// The stack-up does not state a value of a dielectric between the planes, so there is no plane model.
    MissingDielectric {
        /// Name of the dielectric in the stack-up.
        layer: String,
        value: DielectricValue,
    },
    /// Other copper of the two nets that faces each other and is not part of the plane pair, when it adds
    /// at least 1 % to the capacitance of the pair.
    OtherFacingCopper {
        /// Copper layer of the supply net, copper layer of the return net, area in m².
        pairs: Vec<(u8, u8, f64)>,
    },
    /// A load, regulator or capacitor that is left out, or a net of it that has no port.
    NotConnected {
        designator: String,
        net: NetRole,
        why: Connection,
    },
    /// A part between the two nets that could be a capacitor, but nothing except its designator says so. Left out.
    MaybeCapacitor {
        designator: String,
        /// The text where a capacitance was expected.
        text: String,
    },
    /// A capacitor that also joins other nets (an array, a feed-through part). Left out.
    MoreThanTwoNets { designator: String },
    /// A capacitor without a value it needs. It is not part of [`crate::AcInput::pdn`].
    MissingValue {
        designator: String,
        value: PartValue,
    },
    /// The comment and the parameters of a capacitor state different values; none is used.
    ConflictingValue {
        designator: String,
        value: PartValue,
        texts: Vec<String>,
    },
    /// A capacitor marked as not fitted. Its place is listed by [`crate::AcInput::sites`].
    NotFitted { designator: String },
    /// The caller stated values for a part that is no capacitor of this rail.
    UnusedValues { designator: String },
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Copper { net, finding } => write!(f, "{net} net: {finding}"),
            Self::MissingDielectric { layer, value } => write!(
                f,
                "the stack-up has no {} for {layer}",
                match value {
                    DielectricValue::Permittivity => "relative permittivity",
                    DielectricValue::LossTangent => "loss tangent",
                }
            ),
            Self::OtherFacingCopper { pairs } => {
                write!(
                    f,
                    "more copper of the two nets faces each other and is not modelled:"
                )?;
                for (i, (s, r, a)) in pairs.iter().enumerate() {
                    let comma = if i > 0 { "," } else { "" };
                    write!(f, "{comma} {:.3} mm² on copper layers {s} and {r}", a * 1e6)?;
                }
                Ok(())
            }
            Self::NotConnected {
                designator,
                net,
                why,
            } => write!(
                f,
                "{designator} has no usable connection to the {net} plane: {why}"
            ),
            Self::MaybeCapacitor { designator, text } => write!(
                f,
                "{designator} may be a capacitor, but \"{text}\" is no capacitance; it is left out"
            ),
            Self::MoreThanTwoNets { designator } => write!(
                f,
                "capacitor {designator} joins more than two nets; it is left out"
            ),
            Self::MissingValue { designator, value } => {
                write!(f, "capacitor {designator} has no {value}")
            }
            Self::ConflictingValue {
                designator,
                value,
                texts,
            } => write!(
                f,
                "capacitor {designator} has several values for its {value}: {}",
                texts.join(", ")
            ),
            Self::NotFitted { designator } => {
                write!(f, "capacitor {designator} is marked as not fitted")
            }
            Self::UnusedValues { designator } => write!(
                f,
                "values are stated for {designator}, which is no capacitor of this rail"
            ),
        }
    }
}
