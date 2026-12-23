//! Design Rule Checker options of a board (Q-041 phase 5, spec §3.1): which rule types the Online and the Batch check
//! look at, and the report options. The source is ONE record of the board file (`Design Rule Checker Options6`), kept
//! here as its ordered key / value pairs; every getter is a view of the record and every setter writes the record's
//! key, so options nobody touched are written back byte for byte and unknown keys survive.
//!
//! Facts measured on five reference boards (key names and value forms only): booleans are `TRUE` / `FALSE`,
//! `MAXVIOLATIONCOUNT` and `MINSTARVEDCOPPERPERCENT` are plain integers, `DEADCOPPERMINAREA` is a decimal number,
//! `RULESETTOCHECK` (batch) and `ONLINERULESETTOCHECK` are comma lists of rule-kind ordinals in ascending order
//! without repeats. That these ordinals are the same numbers as the ordinals in front of the rule records
//! ([`crate::RuleTypeInfo::ordinal`]) is a hypothesis the files support (e.g. Un-Routed Net 16 is in the batch list
//! only, Routing Layers 9 and Routing Via Style 11 in the online list only) but UNVERIFIED against the reference; the
//! lists also hold ordinals this version cannot name (64 and 67 seen). Therefore a setter only ever adds or removes
//! the ordinal of the type it was called for and leaves every other number where it is.

use crate::rule_types::RuleType;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Which of the two check lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrcList {
    Online,
    Batch,
}

impl DrcList {
    pub fn key(self) -> &'static str {
        match self {
            DrcList::Online => "ONLINERULESETTOCHECK",
            DrcList::Batch => "RULESETTOCHECK",
        }
    }
}

/// The on / off report options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrcFlag {
    CreateReportFile,
    CreateViolations,
    SubNetDetails,
    VerifyShortingCopper,
    ReportDrilledSmtPads,
    ReportZeroHoleMultilayerPads,
    InternalPlaneWarnings,
    ReportBrokenPlanes,
    ReportDeadCopper,
    ReportStarvedThermals,
}

impl DrcFlag {
    pub const ALL: [DrcFlag; 10] = [
        DrcFlag::CreateReportFile,
        DrcFlag::CreateViolations,
        DrcFlag::SubNetDetails,
        DrcFlag::VerifyShortingCopper,
        DrcFlag::ReportDrilledSmtPads,
        DrcFlag::ReportZeroHoleMultilayerPads,
        DrcFlag::InternalPlaneWarnings,
        DrcFlag::ReportBrokenPlanes,
        DrcFlag::ReportDeadCopper,
        DrcFlag::ReportStarvedThermals,
    ];
    /// Record key.
    pub fn key(self) -> &'static str {
        match self {
            DrcFlag::CreateReportFile => "DOMAKEDRCFILE",
            DrcFlag::CreateViolations => "DOMAKEDRCERRORLIST",
            DrcFlag::SubNetDetails => "DOSUBNETDETAILS",
            DrcFlag::VerifyShortingCopper => "VERIFYSHORTINGCOPPER",
            DrcFlag::ReportDrilledSmtPads => "REPORTDRILLEDSMTPADS",
            DrcFlag::ReportZeroHoleMultilayerPads => "REPORTINVALIDMULTILAYERPADS",
            DrcFlag::InternalPlaneWarnings => "INTERNALPLANEWARNINGS",
            DrcFlag::ReportBrokenPlanes => "REPORTBROKENPLANES",
            DrcFlag::ReportDeadCopper => "REPORTDEADCOPPER",
            DrcFlag::ReportStarvedThermals => "REPORTSTARVEDTHERMALS",
        }
    }
    /// Label of the option in the dialog.
    pub fn label(self) -> &'static str {
        match self {
            DrcFlag::CreateReportFile => "Create Report File",
            DrcFlag::CreateViolations => "Create Violations",
            DrcFlag::SubNetDetails => "Sub-Net Details",
            DrcFlag::VerifyShortingCopper => "Verify Shorting Copper",
            DrcFlag::ReportDrilledSmtPads => "Report Drilled SMT Pads",
            DrcFlag::ReportZeroHoleMultilayerPads => "Report Multilayer Pads with 0 size Hole",
            DrcFlag::InternalPlaneWarnings => "Internal Plane Warnings",
            DrcFlag::ReportBrokenPlanes => "Report Broken Planes",
            DrcFlag::ReportDeadCopper => "Report Dead Copper larger than",
            DrcFlag::ReportStarvedThermals => "Report Starved Thermal Connections",
        }
    }
    /// Value when the board has no options record or the key is missing (the values every measured board stores).
    pub fn default_value(self) -> bool {
        true
    }
}

/// Listing limit when the record has none (the reference's own default).
pub const DEFAULT_STOP_AFTER: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrcOptions {
    /// The record as read, in file order (`RECORD=DesignRuleCheckerOptions` first). Empty = the board has no options
    /// record: getters give the defaults, and nothing can be stored in the file.
    pub raw: Vec<(String, String)>,
}

fn ordinals_of(text: &str) -> Vec<u16> {
    text.split(',')
        .filter_map(|t| t.trim().parse::<u16>().ok())
        .collect()
}

impl DrcOptions {
    pub fn from_record(raw: Vec<(String, String)>) -> DrcOptions {
        DrcOptions { raw }
    }

    /// The board file carries an options record (so edits can be saved into it).
    pub fn in_file(&self) -> bool {
        !self.raw.is_empty()
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.raw
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    pub fn flag(&self, f: DrcFlag) -> bool {
        match self.value(f.key()) {
            Some(v) => v.eq_ignore_ascii_case("TRUE"),
            None => f.default_value(),
        }
    }

    /// Set an on / off option; returns whether the record changed (never without a record).
    pub fn set_flag(&mut self, f: DrcFlag, on: bool) -> bool {
        if !self.in_file() || self.flag(f) == on && self.value(f.key()).is_some() {
            return false;
        }
        crate::rule_record::set_key(&mut self.raw, f.key(), if on { "TRUE" } else { "FALSE" })
    }

    /// How many violations a run lists ("Stop when n violations found"); counting is never limited by it.
    pub fn stop_after(&self) -> usize {
        self.value("MAXVIOLATIONCOUNT")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(DEFAULT_STOP_AFTER)
    }

    pub fn set_stop_after(&mut self, n: usize) -> bool {
        if !self.in_file() || self.stop_after() == n && self.value("MAXVIOLATIONCOUNT").is_some() {
            return false;
        }
        crate::rule_record::set_key(&mut self.raw, "MAXVIOLATIONCOUNT", &n.to_string())
    }

    /// Minimum share of connected spokes in percent below which a thermal relief is "starved".
    pub fn starved_percent(&self) -> u32 {
        self.value("MINSTARVEDCOPPERPERCENT")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(50)
    }

    /// "Report Dead Copper larger than": the smallest island that is reported, in square internal units. The record
    /// stores `DEADCOPPERMINAREA` in square RefEDA units (1/10000 mil); every measured board stores 10000000000 =
    /// 100 sq mil, which is also the reference's documented default and the value without a record.
    pub fn dead_copper_min_area(&self) -> f64 {
        let refeda = self
            .value("DEADCOPPERMINAREA")
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(1.0e10);
        let k = crate::units::from_refeda(1) as f64;
        refeda * k * k
    }

    /// Every ordinal of the list as stored (known or not), file order.
    pub fn ordinals(&self, list: DrcList) -> Vec<u16> {
        self.value(list.key()).map(ordinals_of).unwrap_or_default()
    }

    /// Whether `ty` is ticked in the list. `None` = unknown: the board has no options record, or the type has no
    /// ordinal this version knows.
    pub fn ticked(&self, list: DrcList, ty: &RuleType) -> Option<bool> {
        let ord = ty.info()?.ordinal as u16;
        self.in_file().then(|| self.ordinals(list).contains(&ord))
    }

    /// The rule types ticked in the list (those this version can name).
    pub fn types(&self, list: DrcList) -> BTreeSet<RuleType> {
        self.ordinals(list)
            .into_iter()
            .filter_map(|o| u8::try_from(o).ok().and_then(RuleType::from_ordinal))
            .collect()
    }

    /// Ordinals in the list this version cannot name – kept exactly as they are.
    pub fn unknown(&self, list: DrcList) -> Vec<u16> {
        self.ordinals(list)
            .into_iter()
            .filter(|o| {
                u8::try_from(*o)
                    .ok()
                    .and_then(RuleType::from_ordinal)
                    .is_none()
            })
            .collect()
    }

    /// Tick / untick `ty` in the list: only that type's ordinal is added (at its ascending position) or removed; all
    /// other numbers keep their place. `false` = nothing stored: no options record, no known ordinal, or no change.
    pub fn set_ticked(&mut self, list: DrcList, ty: &RuleType, on: bool) -> bool {
        let Some(ord) = ty.info().map(|i| i.ordinal as u16) else {
            return false;
        };
        if !self.in_file() {
            return false;
        }
        let mut v = self.ordinals(list);
        let has = v.contains(&ord);
        if has == on {
            return false;
        }
        if on {
            let at = v.iter().position(|o| *o > ord).unwrap_or(v.len());
            v.insert(at, ord);
        } else {
            v.retain(|o| *o != ord);
        }
        let text = v
            .iter()
            .map(|o| o.to_string())
            .collect::<Vec<_>>()
            .join(",");
        crate::rule_record::set_key(&mut self.raw, list.key(), &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(batch: &str, online: &str) -> DrcOptions {
        let kv = |k: &str, v: &str| (k.to_string(), v.to_string());
        DrcOptions::from_record(vec![
            kv("RECORD", "DesignRuleCheckerOptions"),
            kv("DOMAKEDRCFILE", "TRUE"),
            kv("DOSUBNETDETAILS", "FALSE"),
            kv("MAXVIOLATIONCOUNT", "5000"),
            kv("RULESETTOCHECK", batch),
            kv("ONLINERULESETTOCHECK", online),
            kv("SOMETHINGNEW", "x y"),
        ])
    }

    #[test]
    fn views_of_the_record() {
        let o = rec("0,2,15,16,64,67", "0,9,11");
        assert!(o.in_file());
        assert!(o.flag(DrcFlag::CreateReportFile));
        assert!(!o.flag(DrcFlag::SubNetDetails));
        assert!(o.flag(DrcFlag::ReportDeadCopper), "missing key = default");
        assert_eq!(o.stop_after(), 5000);
        let sq_mil = crate::units::mil(1.0) as f64 * crate::units::mil(1.0) as f64;
        assert!(
            (o.dead_copper_min_area() / sq_mil - 100.0).abs() < 1e-9,
            "missing key = 100 sq mil"
        );
        let mut d = o.clone();
        d.raw
            .push(("DEADCOPPERMINAREA".into(), "2500000000.000000".into()));
        assert!((d.dead_copper_min_area() / sq_mil - 25.0).abs() < 1e-9);
        assert_eq!(o.ticked(DrcList::Batch, &RuleType::Clearance), Some(true));
        assert_eq!(
            o.ticked(DrcList::Batch, &RuleType::RoutingLayers),
            Some(false)
        );
        assert_eq!(
            o.ticked(DrcList::Online, &RuleType::RoutingLayers),
            Some(true)
        );
        assert_eq!(
            o.ticked(DrcList::Online, &RuleType::UnRoutedNet),
            Some(false)
        );
        assert_eq!(o.unknown(DrcList::Batch), [64, 67]);
        assert!(o.types(DrcList::Batch).contains(&RuleType::ShortCircuit));
        assert_eq!(o.types(DrcList::Batch).len(), 4);
    }

    #[test]
    fn a_toggle_moves_only_its_own_ordinal() {
        let mut o = rec("0,2,15,16,64,67", "0,9,11");
        let before = o.clone();
        assert!(
            !o.set_ticked(DrcList::Batch, &RuleType::Clearance, true),
            "no change"
        );
        assert_eq!(o, before);
        assert!(o.set_ticked(DrcList::Batch, &RuleType::RoutingLayers, true));
        assert_eq!(o.value("RULESETTOCHECK"), Some("0,2,9,15,16,64,67"));
        assert!(o.set_ticked(DrcList::Batch, &RuleType::ShortCircuit, false));
        assert_eq!(o.value("RULESETTOCHECK"), Some("0,2,9,16,64,67"));
        assert!(o.set_ticked(DrcList::Online, &RuleType::BoardOutlineClearance, true));
        assert_eq!(o.value("ONLINERULESETTOCHECK"), Some("0,9,11,63"));
        // undo the three toggles: the record is the original again, unknown key and key order included
        o.set_ticked(DrcList::Batch, &RuleType::RoutingLayers, false);
        o.set_ticked(DrcList::Batch, &RuleType::ShortCircuit, true);
        o.set_ticked(DrcList::Online, &RuleType::BoardOutlineClearance, false);
        assert_eq!(o, before);
        // flags and the limit
        assert!(o.set_flag(DrcFlag::SubNetDetails, true));
        assert!(!o.set_flag(DrcFlag::SubNetDetails, true));
        assert!(o.set_stop_after(100));
        assert_eq!(o.stop_after(), 100);
        assert_eq!(
            o.raw.len(),
            before.raw.len(),
            "no key added for existing ones"
        );
        assert_eq!(o.raw.last().unwrap().0, "SOMETHINGNEW");
    }

    #[test]
    fn without_a_record_nothing_is_stored_and_defaults_apply() {
        let mut o = DrcOptions::default();
        assert!(!o.in_file());
        assert_eq!(o.stop_after(), DEFAULT_STOP_AFTER);
        assert!(o.flag(DrcFlag::CreateViolations));
        assert_eq!(o.ticked(DrcList::Batch, &RuleType::Clearance), None);
        assert!(!o.set_ticked(DrcList::Batch, &RuleType::Clearance, true));
        assert!(!o.set_flag(DrcFlag::CreateReportFile, false));
        assert!(!o.set_stop_after(1));
        assert!(o.raw.is_empty());
        // a type without a known ordinal cannot be stored either
        let mut o = rec("0", "0");
        assert!(!o.set_ticked(DrcList::Batch, &RuleType::Unknown("X".into()), true));
        assert_eq!(
            o.ticked(DrcList::Batch, &RuleType::Unknown("X".into())),
            None
        );
    }
}
