//! Catalogue of design-rule types (since 0.23.0, Q-041 phase 2): one [`RuleType`] per rule kind of the reference
//! tool with its file spelling (`RULEKIND`), display name, category, arity and ordinal.
//!
//! Sources: the `Rules6` records of the local corpus (40 kinds; the u16 in front of every record is the kind's
//! ordinal – it equals the position in the reference scripting enum for every kind 0…51 that occurs, which also gives
//! the ordinals of the newer kinds 52…65) and the scripting enum of the reference documentation for the kinds
//! without a corpus sample. Length (3) and Matched Lengths (4) have no corpus sample but were measured in
//! RefEDA (N-046, `rules_zoo.PcbDoc`: records DEF_3, DEF_4, ML_TOL_123, u16 type 3 / 4). Parallel Segment (1), Daisy
//! Chain Stub Length (5, file spelling `StubLength`), Maximum Via Count (18), Acute Angle (21) and SMD Neck-Down (47)
//! have no corpus sample either: their spelling is the `RULEKIND` of the factory record measured in RefEDA
//! (`rule_factory`, DEF_<n>, Q-299). A type without a sample or a measurement has `kind: None` – its file spelling
//! and keys are UNVERIFIED and it is never written.

use serde::{Deserialize, Serialize};

/// Category of the rules editor tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RuleCategory {
    Electrical,
    Routing,
    Smt,
    Mask,
    Plane,
    Testpoint,
    Manufacturing,
    HighSpeed,
    Placement,
    SignalIntegrity,
}

impl RuleCategory {
    pub const ALL: [RuleCategory; 10] = [
        RuleCategory::Electrical,
        RuleCategory::Routing,
        RuleCategory::Smt,
        RuleCategory::Mask,
        RuleCategory::Plane,
        RuleCategory::Testpoint,
        RuleCategory::Manufacturing,
        RuleCategory::HighSpeed,
        RuleCategory::Placement,
        RuleCategory::SignalIntegrity,
    ];
    pub fn name(self) -> &'static str {
        match self {
            RuleCategory::Electrical => "Electrical",
            RuleCategory::Routing => "Routing",
            RuleCategory::Smt => "SMT",
            RuleCategory::Mask => "Mask",
            RuleCategory::Plane => "Plane",
            RuleCategory::Testpoint => "Testpoint",
            RuleCategory::Manufacturing => "Manufacturing",
            RuleCategory::HighSpeed => "High Speed",
            RuleCategory::Placement => "Placement",
            RuleCategory::SignalIntegrity => "Signal Integrity",
        }
    }
}

/// What Tracetium does with rules of a type (the DRC dialog shows it; never pretend a check exists).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleUse {
    /// A design-rule check evaluates it (tr-geom / tr-check).
    Checked,
    /// Configuration: read, edited and saved; pour, outputs or the router take their values from it.
    Config,
    /// Read, kept and saved, but no check yet ("not checked in this version").
    NotYet,
}

macro_rules! rule_types {
    ($( $v:ident = $ord:expr, $kind:expr, $name:expr, $cat:ident, $binary:expr, $use:ident; )*) => {
        /// A design-rule type. `Unknown` = a `RULEKIND` this version has no entry for (kept and written back unchanged).
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum RuleType {
            $($v,)*
            Unknown(String),
        }

        /// The catalogue in ordinal order.
        pub const RULE_TYPES: &[RuleTypeInfo] = &[
            $(RuleTypeInfo {
                ty: RuleType::$v,
                ordinal: $ord,
                kind: $kind,
                name: $name,
                category: RuleCategory::$cat,
                binary: $binary,
                usage: RuleUse::$use,
            },)*
        ];
    };
}

/// One row of [`RULE_TYPES`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleTypeInfo {
    pub ty: RuleType,
    /// Ordinal: the u16 in front of the type's `Rules6` records (corpus) = position in the reference scripting enum.
    pub ordinal: u8,
    /// `RULEKIND` spelling of the file; `None` = no corpus sample (UNVERIFIED – such rules are read as `Unknown`).
    pub kind: Option<&'static str>,
    /// Display name.
    pub name: &'static str,
    pub category: RuleCategory,
    /// Two scopes (first / second object). From the reference documentation, not measurable on files (every record
    /// stores both scope keys).
    pub binary: bool,
    pub usage: RuleUse,
}

rule_types! {
    Clearance = 0, Some("Clearance"), "Clearance", Electrical, true, Checked;
    ParallelSegment = 1, Some("ParallelSegment"), "Parallel Segment", HighSpeed, true, NotYet;
    Width = 2, Some("Width"), "Width", Routing, false, Checked;
    Length = 3, Some("Length"), "Length", HighSpeed, false, NotYet;
    MatchedLengths = 4, Some("MatchedLengths"), "Matched Lengths", HighSpeed, false, NotYet;
    DaisyChainStubLength = 5, Some("StubLength"), "Daisy Chain Stub Length", HighSpeed, false, NotYet;
    PlaneConnect = 6, Some("PlaneConnect"), "Power Plane Connect Style", Plane, false, Config;
    RoutingTopology = 7, Some("RoutingTopology"), "Routing Topology", Routing, false, Config;
    RoutingPriority = 8, Some("RoutingPriority"), "Routing Priority", Routing, false, Config;
    RoutingLayers = 9, Some("RoutingLayers"), "Routing Layers", Routing, false, Checked;
    RoutingCorners = 10, Some("RoutingCorners"), "Routing Corners", Routing, false, Config;
    RoutingVias = 11, Some("RoutingVias"), "Routing Via Style", Routing, false, Checked;
    PlaneClearance = 12, Some("PlaneClearance"), "Power Plane Clearance", Plane, false, Config;
    SolderMaskExpansion = 13, Some("SolderMaskExpansion"), "Solder Mask Expansion", Mask, false, Config;
    PasteMaskExpansion = 14, Some("PasteMaskExpansion"), "Paste Mask Expansion", Mask, false, Config;
    ShortCircuit = 15, Some("ShortCircuit"), "Short-Circuit", Electrical, true, Checked;
    UnRoutedNet = 16, Some("UnRoutedNet"), "Un-Routed Net", Electrical, false, Checked;
    ViasUnderSmd = 17, Some("ViasUnderSMD"), "Vias Under SMD", HighSpeed, false, NotYet;
    MaximumViaCount = 18, Some("MaximumViaCount"), "Maximum Via Count", HighSpeed, false, NotYet;
    MinimumAnnularRing = 19, Some("MinimumAnnularRing"), "Minimum Annular Ring", Manufacturing, false, Checked;
    PolygonConnect = 20, Some("PolygonConnect"), "Polygon Connect Style", Plane, true, Config;
    AcuteAngle = 21, Some("AcuteAngle"), "Acute Angle", Manufacturing, false, Checked;
    RoomDefinition = 22, None, "Room Definition", Placement, false, NotYet;
    SmdToCorner = 23, Some("SMDToCorner"), "SMD To Corner", Smt, false, Checked;
    ComponentClearance = 24, Some("ComponentClearance"), "Component Clearance", Placement, true, Checked;
    ComponentOrientations = 25, None, "Component Orientations", Placement, false, NotYet;
    PermittedLayers = 26, None, "Permitted Layers", Placement, false, NotYet;
    NetsToIgnore = 27, None, "Nets To Ignore", Placement, false, NotYet;
    SignalStimulus = 28, None, "Signal Stimulus", SignalIntegrity, false, NotYet;
    OvershootFallingEdge = 29, None, "Overshoot - Falling Edge", SignalIntegrity, false, NotYet;
    OvershootRisingEdge = 30, None, "Overshoot - Rising Edge", SignalIntegrity, false, NotYet;
    UndershootFallingEdge = 31, None, "Undershoot - Falling Edge", SignalIntegrity, false, NotYet;
    UndershootRisingEdge = 32, None, "Undershoot - Rising Edge", SignalIntegrity, false, NotYet;
    Impedance = 33, None, "Impedance", SignalIntegrity, false, NotYet;
    SignalTopValue = 34, None, "Signal Top Value", SignalIntegrity, false, NotYet;
    SignalBaseValue = 35, None, "Signal Base Value", SignalIntegrity, false, NotYet;
    FlightTimeRisingEdge = 36, None, "Flight Time - Rising Edge", SignalIntegrity, false, NotYet;
    FlightTimeFallingEdge = 37, None, "Flight Time - Falling Edge", SignalIntegrity, false, NotYet;
    LayerStack = 38, None, "Layer Stack", SignalIntegrity, false, NotYet;
    SlopeRisingEdge = 39, None, "Slope - Rising Edge", SignalIntegrity, false, NotYet;
    SlopeFallingEdge = 40, None, "Slope - Falling Edge", SignalIntegrity, false, NotYet;
    SupplyNets = 41, Some("SupplyNets"), "Supply Nets", SignalIntegrity, false, Config;
    HoleSize = 42, Some("HoleSize"), "Hole Size", Manufacturing, false, Checked;
    FabricationTestpoint = 43, Some("FabricationTestpoint"), "Fabrication Testpoint Style", Testpoint, false, Config;
    FabricationTestPointUsage = 44, Some("FabricationTestPointUsage"), "Fabrication Testpoint Usage", Testpoint, false, Config;
    UnConnectedPin = 45, Some("UnConnectedPin"), "Un-Connected Pin", Electrical, false, Checked;
    SmdToPlane = 46, Some("SMDToPlane"), "SMD To Plane", Smt, false, Checked;
    SmdNeckDown = 47, Some("SMDNeckDown"), "SMD Neck-Down", Smt, false, Checked;
    LayerPairs = 48, Some("LayerPairs"), "Layer Pairs", Manufacturing, false, NotYet;
    FanoutControl = 49, Some("FanoutControl"), "Fanout Control", Routing, false, Config;
    Height = 50, Some("Height"), "Height", Placement, false, Checked;
    DiffPairsRouting = 51, Some("DiffPairsRouting"), "Differential Pairs Routing", Routing, false, Checked;
    HoleToHoleClearance = 52, Some("HoleToHoleClearance"), "Hole To Hole Clearance", Manufacturing, true, Checked;
    MinimumSolderMaskSliver = 53, Some("MinimumSolderMaskSliver"), "Minimum Solder Mask Sliver", Manufacturing, true, Checked;
    SilkToSolderMaskClearance = 54, Some("SilkToSolderMaskClearance"), "Silk To Solder Mask Clearance", Manufacturing, true, Checked;
    SilkToSilkClearance = 55, Some("SilkToSilkClearance"), "Silk To Silk Clearance", Manufacturing, true, Checked;
    NetAntennae = 56, Some("NetAntennae"), "Net Antennae", Manufacturing, false, Checked;
    AssemblyTestpoint = 57, Some("AssemblyTestpoint"), "Assembly Testpoint Style", Testpoint, false, Config;
    AssemblyTestPointUsage = 58, Some("AssemblyTestPointUsage"), "Assembly Testpoint Usage", Testpoint, false, Config;
    SilkToBoardRegionClearance = 59, Some("SilkToBoardRegionClearance"), "Silk To Board Region Clearance", Manufacturing, true, NotYet;
    SmdEntry = 60, Some("SMDEntry"), "SMD Entry", Smt, false, Checked;
    ModifiedPolygon = 62, Some("UnpouredPolygon"), "Modified Polygon", Electrical, false, Checked;
    BoardOutlineClearance = 63, Some("BoardOutlineClearance"), "Board Outline Clearance", Manufacturing, true, Checked;
    Creepage = 65, Some("Creepage"), "Creepage Distance", Electrical, true, NotYet;
}

impl RuleType {
    /// Type of a `RULEKIND` spelling (exact, as the files write it); anything else = `Unknown`.
    pub fn from_kind(kind: &str) -> RuleType {
        RULE_TYPES
            .iter()
            .find(|t| t.kind == Some(kind))
            .map_or_else(|| RuleType::Unknown(kind.to_string()), |t| t.ty.clone())
    }
    /// Type of a record ordinal.
    pub fn from_ordinal(ordinal: u8) -> Option<RuleType> {
        RULE_TYPES
            .iter()
            .find(|t| t.ordinal == ordinal)
            .map(|t| t.ty.clone())
    }
    /// Catalogue row (`None` for `Unknown`).
    pub fn info(&self) -> Option<&'static RuleTypeInfo> {
        RULE_TYPES.iter().find(|t| &t.ty == self)
    }
    /// Display name (the kind text itself for `Unknown`).
    pub fn display_name(&self) -> &str {
        match self {
            RuleType::Unknown(k) => k,
            t => t.info().map_or("", |i| i.name),
        }
    }
    /// The keys of this type were seen in files, so its rules can be created and edited.
    pub fn verified(&self) -> bool {
        self.info().is_some_and(|i| i.kind.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_is_ordered_and_unique() {
        assert!(RULE_TYPES.windows(2).all(|w| w[0].ordinal < w[1].ordinal));
        let mut kinds: Vec<_> = RULE_TYPES.iter().filter_map(|t| t.kind).collect();
        assert_eq!(
            kinds.len(),
            47,
            "the 40 kinds of the corpus + 3, 4 (N-046) and 1, 5, 18, 21, 47 (factory records, Q-299) measured in RefEDA"
        );
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds.len(), 47);
        let mut names: Vec<_> = RULE_TYPES.iter().map(|t| t.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), RULE_TYPES.len());
    }

    #[test]
    fn lookups() {
        assert_eq!(RuleType::from_kind("ViasUnderSMD"), RuleType::ViasUnderSmd);
        assert_eq!(
            RuleType::from_kind("UnpouredPolygon"),
            RuleType::ModifiedPolygon
        );
        assert_eq!(
            RuleType::from_kind("viasundersmd"),
            RuleType::Unknown("viasundersmd".into())
        );
        assert_eq!(
            RuleType::from_ordinal(63),
            Some(RuleType::BoardOutlineClearance)
        );
        assert_eq!(RuleType::from_ordinal(61), None);
        assert!(RuleType::Width.verified() && !RuleType::LayerStack.verified());
        // Q-299: spellings of the factory records, not the enum names
        assert_eq!(
            RuleType::from_kind("StubLength"),
            RuleType::DaisyChainStubLength
        );
        assert_eq!(RuleType::from_kind("SMDNeckDown"), RuleType::SmdNeckDown);
        assert_eq!(
            RuleType::from_kind("DaisyChainStubLength"),
            RuleType::Unknown("DaisyChainStubLength".into())
        );
        for t in [
            RuleType::ParallelSegment,
            RuleType::DaisyChainStubLength,
            RuleType::MaximumViaCount,
            RuleType::AcuteAngle,
            RuleType::SmdNeckDown,
        ] {
            assert!(t.verified(), "{t:?}");
        }
        assert!(RuleType::Length.verified() && RuleType::MatchedLengths.verified());
        assert_eq!(
            RuleType::from_kind("MatchedLengths"),
            RuleType::MatchedLengths
        );
        assert_eq!(RuleType::from_ordinal(3), Some(RuleType::Length));
        assert_eq!(RuleType::Unknown("X".into()).display_name(), "X");
        assert_eq!(
            RuleType::Creepage.info().unwrap().category.name(),
            "Electrical"
        );
        for c in RuleCategory::ALL {
            assert!(RULE_TYPES.iter().any(|t| t.category == c));
        }
    }
}
