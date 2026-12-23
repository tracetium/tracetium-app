//! Manufacturability check (DFM, QUEUE Q-118): the board against what a PCB maker's process can build.
//!
//! The design rule check says whether a board keeps its own rules; this check says whether a maker can build it.
//! A [`Profile`] holds the limits of one maker process. [`run`] builds a CHECK BOARD – the snapshot with the rules of
//! the checked types replaced by the profile's limits, scope All – runs the engines of the batch check on it and
//! adds the scans no rule type has (aspect ratio, mask opening, silkscreen line width and text height). The result
//! uses the one finding type of this crate ([`Violation`]). Nothing runs by itself (D-049), nothing leaves the
//! process, the board is never modified and stored pours are checked as stored.
//!
//! Severity: beyond the profile's minimum = [`Severity::Error`] (the maker cannot build it); between the minimum
//! and the recommended value = [`Severity::Warning`]; acid traps and copper islands are yield risks the maker
//! still builds = always a Warning. A limit the profile does not have is NOT checked and the
//! summary says so.
//!
//! Clean room: own design on top of this crate's checks; limits are data (`assets/dfm-profiles/*.json`).

use crate::batch::{pour_tolerance, poured_board, run_batch, BatchOptions, Ctx, Progress};
use crate::facts::BoardFacts;
use crate::ruleset::RuleSet;
use crate::violation::{
    f64_against_limit, fmt_f64_trim, mm_pair, mm_text, Severity, Violation, ViolationKind,
};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use tr_geom::check::{Finding, FindingKind, WIDTH_SLACK};
use tr_geom::model::{gid, neck_width, pour_tol};
use tr_geom::neck::{BlockSites, FillCells, NeckSite, BLOCK_PITCH};
use tr_geom::pour::THIN_PIECE_SPAN;
use tr_geom::tiled::par_map;
use tr_model::{
    Board, BoardBuilder, Coord, Font, Layer, ObjectId, PadStack, Point, PolygonId, Range3, RuleId,
    RuleKind, RuleType, Scope, Side,
};

/// The checks of phase 1, in report order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DfmCheck {
    TrackWidth,
    Clearance,
    AnnularRing,
    Drill,
    AspectRatio,
    HoleToHole,
    CopperToEdge,
    CopperSliver,
    AcidTrap,
    CopperIsland,
    MaskBridge,
    MaskOpening,
    SilkOverPad,
    SilkLineWidth,
    SilkTextHeight,
}

impl DfmCheck {
    pub const ALL: [DfmCheck; 15] = [
        DfmCheck::TrackWidth,
        DfmCheck::Clearance,
        DfmCheck::AnnularRing,
        DfmCheck::Drill,
        DfmCheck::AspectRatio,
        DfmCheck::HoleToHole,
        DfmCheck::CopperToEdge,
        DfmCheck::CopperSliver,
        DfmCheck::AcidTrap,
        DfmCheck::CopperIsland,
        DfmCheck::MaskBridge,
        DfmCheck::MaskOpening,
        DfmCheck::SilkOverPad,
        DfmCheck::SilkLineWidth,
        DfmCheck::SilkTextHeight,
    ];

    /// Name in lists, messages and the MCP result.
    pub fn name(self) -> &'static str {
        match self {
            DfmCheck::TrackWidth => "Track width",
            DfmCheck::Clearance => "Copper clearance",
            DfmCheck::AnnularRing => "Annular ring",
            DfmCheck::Drill => "Drill size",
            DfmCheck::AspectRatio => "Hole aspect ratio",
            DfmCheck::HoleToHole => "Hole to hole",
            DfmCheck::CopperToEdge => "Copper to board edge",
            DfmCheck::CopperSliver => "Copper sliver",
            DfmCheck::AcidTrap => "Acid trap",
            DfmCheck::CopperIsland => "Copper island",
            DfmCheck::MaskBridge => "Solder mask bridge",
            DfmCheck::MaskOpening => "Solder mask opening",
            DfmCheck::SilkOverPad => "Silkscreen over pad",
            DfmCheck::SilkLineWidth => "Silkscreen line width",
            DfmCheck::SilkTextHeight => "Silkscreen text height",
        }
    }

    /// Key of the limit in a profile file.
    pub fn key(self) -> &'static str {
        match self {
            DfmCheck::TrackWidth => "track_width",
            DfmCheck::Clearance => "clearance",
            DfmCheck::AnnularRing => "annular_ring",
            DfmCheck::Drill => "drill",
            DfmCheck::AspectRatio => "aspect_ratio",
            DfmCheck::HoleToHole => "hole_to_hole",
            DfmCheck::CopperToEdge => "copper_to_edge",
            DfmCheck::CopperSliver => "copper_sliver",
            DfmCheck::AcidTrap => "acute_angle_deg",
            DfmCheck::CopperIsland => "copper_islands",
            DfmCheck::MaskBridge => "mask_bridge",
            DfmCheck::MaskOpening => "mask_expansion",
            DfmCheck::SilkOverPad => "silk_to_pad",
            DfmCheck::SilkLineWidth => "silk_line_width",
            DfmCheck::SilkTextHeight => "silk_text_height",
        }
    }

    /// What the check looks at, one sentence (hover texts, tool descriptions).
    pub fn what(self) -> &'static str {
        match self {
            DfmCheck::TrackWidth => "tracks and arcs on copper thinner than the maker etches",
            DfmCheck::Clearance => "copper of different nets closer than the maker keeps apart",
            DfmCheck::AnnularRing => "the land left around the hole of a via or a through pad",
            DfmCheck::Drill => "holes smaller or larger than the maker drills",
            DfmCheck::AspectRatio => {
                "plated holes too deep for their diameter (board thickness ÷ hole)"
            }
            DfmCheck::HoleToHole => "the wall-to-wall distance of two holes",
            DfmCheck::CopperToEdge => "copper too close to the board outline or a cut-out",
            DfmCheck::CopperSliver => "poured copper narrower than the maker keeps on the board",
            DfmCheck::AcidTrap => {
                "copper that meets at a sharp angle (etchant stays in the corner)"
            }
            DfmCheck::CopperIsland => "poured copper that is connected to nothing",
            DfmCheck::MaskBridge => "the solder mask web between two openings",
            DfmCheck::MaskOpening => "how far a mask opening reaches beyond its pad",
            DfmCheck::SilkOverPad => "silkscreen ink on or too near a mask opening",
            DfmCheck::SilkLineWidth => {
                "silkscreen lines and text strokes thinner than the maker prints"
            }
            DfmCheck::SilkTextHeight => "silkscreen text lower than stays readable",
        }
    }
}

/// A length limit: `min` = what the maker can build, `recommended` = what it asks for when there is room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    pub min: Coord,
    pub recommended: Option<Coord>,
    /// The value was not checked against the maker's current public page.
    pub unverified: bool,
}

impl Limit {
    /// The value the engine checks against: the larger of the two.
    pub fn checked(&self) -> Coord {
        self.recommended.unwrap_or(self.min).max(self.min)
    }
}

/// A plain number limit (aspect ratio, angle).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number {
    pub value: f64,
    pub unverified: bool,
}

/// The limits of a profile; `None` = the profile says nothing, the check is not run.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Limits {
    pub track_width: Option<Limit>,
    pub clearance: Option<Limit>,
    pub annular_ring: Option<Limit>,
    /// Via-only annular ring: when present, [`Limits::annular_ring`] applies to through pads and this to vias.
    pub via_annular_ring: Option<Limit>,
    pub drill: Option<Limit>,
    /// The largest hole the maker drills (with [`Limits::drill`]).
    pub drill_max: Option<Coord>,
    /// Largest board thickness ÷ hole diameter of a plated hole.
    pub aspect_ratio: Option<Number>,
    pub hole_to_hole: Option<Limit>,
    pub copper_to_edge: Option<Limit>,
    pub copper_sliver: Option<Limit>,
    /// Smallest angle between two pieces of copper that meet, degrees.
    pub acute_angle_deg: Option<Number>,
    pub copper_islands: bool,
    pub mask_bridge: Option<Limit>,
    pub mask_expansion: Option<Limit>,
    pub silk_to_pad: Option<Limit>,
    pub silk_line_width: Option<Limit>,
    pub silk_text_height: Option<Limit>,
}

impl Limits {
    fn length(&self, c: DfmCheck) -> Option<Limit> {
        match c {
            DfmCheck::TrackWidth => self.track_width,
            DfmCheck::Clearance => self.clearance,
            DfmCheck::AnnularRing => self.annular_ring,
            DfmCheck::Drill => self.drill,
            DfmCheck::HoleToHole => self.hole_to_hole,
            DfmCheck::CopperToEdge => self.copper_to_edge,
            DfmCheck::CopperSliver => self.copper_sliver,
            DfmCheck::MaskBridge => self.mask_bridge,
            DfmCheck::MaskOpening => self.mask_expansion,
            DfmCheck::SilkOverPad => self.silk_to_pad,
            DfmCheck::SilkLineWidth => self.silk_line_width,
            DfmCheck::SilkTextHeight => self.silk_text_height,
            DfmCheck::AspectRatio | DfmCheck::AcidTrap | DfmCheck::CopperIsland => None,
        }
    }

    /// Is the check run with these limits?
    pub fn has(&self, c: DfmCheck) -> bool {
        match c {
            DfmCheck::AspectRatio => self.aspect_ratio.is_some(),
            DfmCheck::AcidTrap => self.acute_angle_deg.is_some(),
            DfmCheck::CopperIsland => self.copper_islands,
            DfmCheck::AnnularRing => self.annular_ring.is_some() || self.via_annular_ring.is_some(),
            _ => self.length(c).is_some(),
        }
    }

    /// The limit of a check as texts for a grid: (minimum, recommended, unverified). `None` = not checked.
    pub fn texts(&self, c: DfmCheck) -> Option<(String, String, bool)> {
        match c {
            DfmCheck::AspectRatio => self.aspect_ratio.map(|n| {
                (
                    format!("{} : 1 at most", fmt_f64_trim(n.value, 2)),
                    String::new(),
                    n.unverified,
                )
            }),
            DfmCheck::AcidTrap => self.acute_angle_deg.map(|n| {
                (
                    format!("{}° at least", fmt_f64_trim(n.value, 2)),
                    String::new(),
                    n.unverified,
                )
            }),
            DfmCheck::CopperIsland => self
                .copper_islands
                .then(|| ("none allowed".to_string(), String::new(), false)),
            DfmCheck::AnnularRing => match (self.annular_ring, self.via_annular_ring) {
                (Some(pad), Some(via)) => Some((
                    format!("{} (pad) / {} (via)", mm_text(pad.min), mm_text(via.min)),
                    match (pad.recommended, via.recommended) {
                        (Some(p), Some(v)) => {
                            format!("{} (pad) / {} (via)", mm_text(p), mm_text(v))
                        }
                        (Some(p), None) => format!("{} (pad)", mm_text(p)),
                        (None, Some(v)) => format!("{} (via)", mm_text(v)),
                        (None, None) => String::new(),
                    },
                    pad.unverified || via.unverified,
                )),
                (Some(pad), None) => Some((
                    mm_text(pad.min),
                    pad.recommended.map(mm_text).unwrap_or_default(),
                    pad.unverified,
                )),
                (None, Some(via)) => Some((
                    mm_text(via.min),
                    via.recommended.map(mm_text).unwrap_or_default(),
                    via.unverified,
                )),
                (None, None) => None,
            },
            _ => self.length(c).map(|l| {
                let mut min = mm_text(l.min);
                if c == DfmCheck::Drill {
                    if let Some(max) = self.drill_max {
                        min = format!("{min} … {}", mm_text(max));
                    }
                }
                (
                    min,
                    l.recommended.map(mm_text).unwrap_or_default(),
                    l.unverified,
                )
            }),
        }
    }
}

/// What one maker process can build.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// Stable id (`jlcpcb-2l`): what a tool call and the remembered choice name.
    pub id: String,
    pub name: String,
    pub process: String,
    /// Copper layer counts the process is for.
    pub copper_layers: Vec<u8>,
    /// Finished board thicknesses the process offers, millimetres (informative).
    pub thickness_mm: Vec<f64>,
    /// Date (`YYYY-MM-DD`) the values were last checked against the maker's public page; `None` = never.
    pub verified: Option<String>,
    /// The maker's public page that lists what its process can build (`https://…`); where to check the values.
    pub capability_page: Option<String>,
    pub note: String,
    pub limits: Limits,
    /// Read from the user's folder (not bundled).
    pub user: bool,
}

impl Profile {
    /// `JLCPCB – standard 2-layer`.
    pub fn title(&self) -> String {
        format!("{} – {}", self.name, self.process)
    }

    /// Does any limit lack verification (or the whole profile a date)?
    pub fn unverified(&self) -> bool {
        self.verified.is_none()
            || DfmCheck::ALL
                .iter()
                .any(|c| self.limits.texts(*c).is_some_and(|t| t.2))
    }

    /// One sentence on how far the values can be trusted.
    pub fn trust_text(&self) -> String {
        match (&self.verified, self.unverified()) {
            (Some(d), false) => format!("limits checked against the maker's public page on {d}"),
            (Some(d), true) => format!(
                "limits checked against the maker's public page on {d}, some values not verified"
            ),
            (None, _) => {
                "limits NOT verified against the maker's current public page – check them before ordering"
                    .to_string()
            }
        }
    }

    /// Read a profile from its JSON text. The error is one sentence a user can act on.
    pub fn from_json(text: &str) -> Result<Profile, String> {
        let raw: RawProfile = serde_json::from_str(text).map_err(|e| e.to_string())?;
        raw.check()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLimit {
    min: Option<f64>,
    max: Option<f64>,
    recommended: Option<f64>,
    #[serde(default)]
    unverified: bool,
    /// The public page the value was checked against (`https://…`); only on a checked value.
    #[serde(default)]
    source: Option<String>,
    /// The date (`YYYY-MM-DD`) the value was checked against `source`.
    #[serde(default)]
    checked: Option<String>,
    /// The page's own words for the value (informative).
    #[serde(default)]
    #[allow(dead_code)]
    quote: Option<String>,
}

/// Is `d` a date `YYYY-MM-DD`?
fn is_date(d: &str) -> bool {
    d.len() == 10
        && d.chars().enumerate().all(|(i, c)| match i {
            4 | 7 => c == '-',
            _ => c.is_ascii_digit(),
        })
}

/// Is `u` a web address `https://…` without spaces?
fn is_https(u: &str) -> bool {
    let rest = u.strip_prefix("https://").unwrap_or("");
    !rest.is_empty() && !u.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Where a value was checked (D-078): `source` and `checked` come together, never on an `unverified` value.
fn provenance(key: &str, r: &RawLimit) -> Result<(), String> {
    match (&r.source, &r.checked) {
        (None, None) => Ok(()),
        (Some(_), Some(_)) if r.unverified => Err(format!(
            "{key}: an \"unverified\" value has no \"source\" / \"checked\""
        )),
        (Some(u), Some(d)) => {
            if !is_https(u) {
                Err(format!(
                    "{key}.source \"{u}\": expected a web address starting with https://"
                ))
            } else if !is_date(d) {
                Err(format!("{key}.checked \"{d}\": expected a date YYYY-MM-DD"))
            } else {
                Ok(())
            }
        }
        _ => Err(format!(
            "{key}: \"source\" and \"checked\" are given together"
        )),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLimits {
    track_width: Option<RawLimit>,
    clearance: Option<RawLimit>,
    annular_ring: Option<RawLimit>,
    via_annular_ring: Option<RawLimit>,
    drill: Option<RawLimit>,
    aspect_ratio: Option<RawLimit>,
    hole_to_hole: Option<RawLimit>,
    copper_to_edge: Option<RawLimit>,
    copper_sliver: Option<RawLimit>,
    acute_angle_deg: Option<RawLimit>,
    #[serde(default)]
    copper_islands: bool,
    mask_bridge: Option<RawLimit>,
    mask_expansion: Option<RawLimit>,
    silk_to_pad: Option<RawLimit>,
    silk_line_width: Option<RawLimit>,
    silk_text_height: Option<RawLimit>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProfile {
    id: String,
    name: String,
    process: String,
    copper_layers: Vec<u8>,
    #[serde(default)]
    thickness_mm: Vec<f64>,
    #[serde(default)]
    verified: Option<String>,
    #[serde(default)]
    capability_page: Option<String>,
    #[serde(default)]
    note: String,
    limits: RawLimits,
}

/// A length limit of the file: `min` required, ≥ 0 and ≤ 100 mm; `recommended` ≥ `min`; `max` only where `with_max`.
fn length(
    key: &str,
    r: Option<RawLimit>,
    with_max: bool,
) -> Result<(Option<Limit>, Option<Coord>), String> {
    let Some(r) = r else {
        return Ok((None, None));
    };
    provenance(key, &r)?;
    let sane = |what: &str, v: f64| -> Result<Coord, String> {
        if v.is_finite() && (0.0..=100.0).contains(&v) {
            Ok(tr_model::units::mm(v))
        } else {
            Err(format!(
                "{key}.{what} = {v}: expected millimetres from 0 to 100"
            ))
        }
    };
    let min = sane(
        "min",
        r.min.ok_or_else(|| format!("{key}: \"min\" is missing"))?,
    )?;
    let recommended = r.recommended.map(|v| sane("recommended", v)).transpose()?;
    if recommended.is_some_and(|v| v < min) {
        return Err(format!("{key}: \"recommended\" is smaller than \"min\""));
    }
    let max = match (r.max, with_max) {
        (Some(v), true) => {
            let v = sane("max", v)?;
            if v < min {
                return Err(format!("{key}: \"max\" is smaller than \"min\""));
            }
            Some(v)
        }
        (Some(_), false) => return Err(format!("{key}: \"max\" has no meaning for this limit")),
        (None, _) => None,
    };
    Ok((
        Some(Limit {
            min,
            recommended,
            unverified: r.unverified,
        }),
        max,
    ))
}

/// A number limit of the file: exactly the key `bound` ("min" or "max"), within `range`.
fn number(
    key: &str,
    r: Option<RawLimit>,
    bound: &str,
    range: std::ops::RangeInclusive<f64>,
) -> Result<Option<Number>, String> {
    let Some(r) = r else {
        return Ok(None);
    };
    provenance(key, &r)?;
    let (v, other) = if bound == "max" {
        (r.max, r.min)
    } else {
        (r.min, r.max)
    };
    if other.is_some() || r.recommended.is_some() {
        return Err(format!(
            "{key}: only \"{bound}\" and \"unverified\" are allowed"
        ));
    }
    let v = v.ok_or_else(|| format!("{key}: \"{bound}\" is missing"))?;
    if !v.is_finite() || !range.contains(&v) {
        return Err(format!(
            "{key}.{bound} = {v}: expected {} to {}",
            range.start(),
            range.end()
        ));
    }
    Ok(Some(Number {
        value: v,
        unverified: r.unverified,
    }))
}

impl RawProfile {
    fn check(self) -> Result<Profile, String> {
        let id_ok = !self.id.is_empty()
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !id_ok {
            return Err(format!(
                "id \"{}\": use lower-case letters, digits and '-'",
                self.id
            ));
        }
        if self.name.trim().is_empty() || self.process.trim().is_empty() {
            return Err("\"name\" and \"process\" must not be empty".into());
        }
        if self.copper_layers.is_empty() || self.copper_layers.iter().any(|n| *n == 0 || *n > 64) {
            return Err(
                "\"copper_layers\": list the layer counts the process is for (1 … 64)".into(),
            );
        }
        if let Some(d) = &self.verified {
            if !is_date(d) {
                return Err(format!(
                    "verified \"{d}\": expected a date YYYY-MM-DD or null"
                ));
            }
        }
        if let Some(u) = &self.capability_page {
            if !is_https(u) {
                return Err(format!(
                    "capability_page \"{u}\": expected a web address starting with https:// or null"
                ));
            }
        }
        let r = self.limits;
        let (drill, drill_max) = length("drill", r.drill, true)?;
        let limits = Limits {
            track_width: length("track_width", r.track_width, false)?.0,
            clearance: length("clearance", r.clearance, false)?.0,
            annular_ring: length("annular_ring", r.annular_ring, false)?.0,
            via_annular_ring: length("via_annular_ring", r.via_annular_ring, false)?.0,
            drill,
            drill_max,
            aspect_ratio: number("aspect_ratio", r.aspect_ratio, "max", 1.0..=100.0)?,
            hole_to_hole: length("hole_to_hole", r.hole_to_hole, false)?.0,
            copper_to_edge: length("copper_to_edge", r.copper_to_edge, false)?.0,
            copper_sliver: length("copper_sliver", r.copper_sliver, false)?.0,
            acute_angle_deg: number("acute_angle_deg", r.acute_angle_deg, "min", 1.0..=179.0)?,
            copper_islands: r.copper_islands,
            mask_bridge: length("mask_bridge", r.mask_bridge, false)?.0,
            mask_expansion: length("mask_expansion", r.mask_expansion, false)?.0,
            silk_to_pad: length("silk_to_pad", r.silk_to_pad, false)?.0,
            silk_line_width: length("silk_line_width", r.silk_line_width, false)?.0,
            silk_text_height: length("silk_text_height", r.silk_text_height, false)?.0,
        };
        Ok(Profile {
            id: self.id,
            name: self.name.trim().to_string(),
            process: self.process.trim().to_string(),
            copper_layers: self.copper_layers,
            thickness_mm: self.thickness_mm,
            verified: self.verified,
            capability_page: self.capability_page,
            note: self.note,
            limits,
            user: false,
        })
    }
}

/// The profile files that come with the application (name, text), in list order.
const BUNDLED: [(&str, &str); 8] = [
    (
        "jlcpcb-2l.json",
        include_str!("../../../assets/dfm-profiles/jlcpcb-2l.json"),
    ),
    (
        "jlcpcb-4l.json",
        include_str!("../../../assets/dfm-profiles/jlcpcb-4l.json"),
    ),
    (
        "pcbway-2l.json",
        include_str!("../../../assets/dfm-profiles/pcbway-2l.json"),
    ),
    (
        "pcbway-4l.json",
        include_str!("../../../assets/dfm-profiles/pcbway-4l.json"),
    ),
    (
        "nextpcb-2l.json",
        include_str!("../../../assets/dfm-profiles/nextpcb-2l.json"),
    ),
    (
        "nextpcb-4l.json",
        include_str!("../../../assets/dfm-profiles/nextpcb-4l.json"),
    ),
    (
        "aisler-2l.json",
        include_str!("../../../assets/dfm-profiles/aisler-2l.json"),
    ),
    (
        "aisler-4l.json",
        include_str!("../../../assets/dfm-profiles/aisler-4l.json"),
    ),
];

/// The bundled profiles. They are part of the build; a file that does not parse is a build defect and a unit test
/// fails on it – here such a file is left out instead of stopping the application.
pub fn bundled_profiles() -> Vec<Profile> {
    BUNDLED
        .iter()
        .filter_map(|(_, text)| Profile::from_json(text).ok())
        .collect()
}

/// Names and texts of the bundled profile files (tests).
pub fn bundled_files() -> &'static [(&'static str, &'static str)] {
    &BUNDLED
}

/// The bundled profiles plus the `*.json` files of `user_dir` (when given and present): a user profile whose id
/// repeats a bundled one replaces it. Second value: one line per file that could not be used (`<path>: <reason>`).
pub fn load_profiles(user_dir: Option<&std::path::Path>) -> (Vec<Profile>, Vec<String>) {
    let mut list = bundled_profiles();
    let mut problems = Vec::new();
    let Some(dir) = user_dir else {
        return (list, problems);
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (list, problems);
    };
    let mut files: Vec<std::path::PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();
    for path in files {
        let parsed = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| Profile::from_json(&t));
        match parsed {
            Ok(mut p) => {
                p.user = true;
                match list.iter_mut().find(|x| x.id == p.id) {
                    Some(slot) if !slot.user => *slot = p,
                    Some(_) => problems.push(format!(
                        "{}: the id \"{}\" is used by another file of the folder",
                        path.display(),
                        p.id
                    )),
                    None => list.push(p),
                }
            }
            Err(e) => problems.push(format!("{}: {e}", path.display())),
        }
    }
    (list, problems)
}

/// One finding: the check it belongs to and the place, objects, values and message in the crate's finding type.
#[derive(Debug, Clone, PartialEq)]
pub struct DfmFinding {
    pub check: DfmCheck,
    pub violation: Violation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Checked,
    /// The profile has no limit for the check: it was not run.
    NoLimit,
    /// Fabrication files cannot give what the check needs (legend text heights: texts are strokes there).
    NotInFiles,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckSummary {
    pub check: DfmCheck,
    pub state: CheckState,
    /// The limit as text (minimum, recommended); empty when not checked.
    pub limit: (String, String),
    pub errors: usize,
    pub warnings: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DfmResult {
    /// Errors first, then by check, layer and place.
    pub findings: Vec<DfmFinding>,
    /// One row per check of [`DfmCheck::ALL`].
    pub summary: Vec<CheckSummary>,
    /// What the user must know to trust the result (layer count outside the profile, unverified limits, things a
    /// check could not look at).
    pub notes: Vec<String>,
    /// The run was cancelled: the result is incomplete and must not be shown.
    pub cancelled: bool,
    /// Copper balance (R5 phase 3, information): copper index → share of the board area its copper covers, %.
    pub copper: Vec<(u8, f64)>,
}

impl DfmResult {
    pub fn errors(&self) -> usize {
        self.count(Severity::Error)
    }
    pub fn warnings(&self) -> usize {
        self.count(Severity::Warning)
    }
    fn count(&self, s: Severity) -> usize {
        self.findings
            .iter()
            .filter(|f| f.violation.severity == s)
            .count()
    }
    /// Names of the checks that ran / did not run (the profile has no limit).
    pub fn checked_names(&self, state: CheckState) -> Vec<&'static str> {
        self.summary
            .iter()
            .filter(|s| s.state == state)
            .map(|s| s.check.name())
            .collect()
    }
}

/// Rule types whose rules on the check board are the profile's, never the board's own.
const LIMIT_TYPES: [RuleType; 9] = [
    RuleType::Width,
    RuleType::Clearance,
    RuleType::MinimumAnnularRing,
    RuleType::HoleSize,
    RuleType::HoleToHoleClearance,
    RuleType::BoardOutlineClearance,
    RuleType::AcuteAngle,
    RuleType::MinimumSolderMaskSliver,
    RuleType::SilkToSolderMaskClearance,
];

/// The check board: `board` with the rules of [`LIMIT_TYPES`] replaced by the limits of `l` (scope All, one rule
/// per type the profile has a limit for; the annular-ring type gets two kind-scoped rules when a via limit is
/// present). Every other rule stays – mask expansion, polygon connect and the like shape geometry. Second value: the
/// rule types to run.
pub fn check_board(board: &Board, l: &Limits) -> (Board, BTreeSet<RuleType>) {
    let own: Vec<RuleId> = board
        .rules()
        .iter()
        .filter(|r| !r.is_derived() && LIMIT_TYPES.contains(&r.rule_type()))
        .map(|r| r.id)
        .collect();
    let mut b = BoardBuilder::from_board(board.clone());
    for id in own {
        b.remove_rule(id);
    }
    let mut types = BTreeSet::new();
    let mut add =
        |b: &mut BoardBuilder, c: DfmCheck, ty: RuleType, kind: RuleKind, scope: Scope| {
            b.add_rule(&format!("DFM {}", c.name()), 1, scope, Scope::All, kind);
            types.insert(ty);
        };
    if let Some(x) = l.track_width {
        let w = x.checked();
        add(
            &mut b,
            DfmCheck::TrackWidth,
            RuleType::Width,
            RuleKind::Width {
                width: Range3 {
                    min: w,
                    preferred: w,
                    max: tr_model::units::mm(10_000.0),
                },
            },
            Scope::All,
        );
    }
    if let Some(x) = l.clearance {
        add(
            &mut b,
            DfmCheck::Clearance,
            RuleType::Clearance,
            RuleKind::Clearance { gap: x.checked() },
            Scope::All,
        );
    }
    if let Some(x) = l.annular_ring {
        // with a via limit the PTH ring rule is scoped to through pins; the via value is a second rule. Without
        // one, a single All-scope rule covers pads and vias alike (as before Q-244).
        let scope = if l.via_annular_ring.is_some() {
            Scope::Query("IsThruPin".into())
        } else {
            Scope::All
        };
        add(
            &mut b,
            DfmCheck::AnnularRing,
            RuleType::MinimumAnnularRing,
            RuleKind::MinAnnularRing { ring: x.checked() },
            scope,
        );
    }
    if let Some(x) = l.via_annular_ring {
        add(
            &mut b,
            DfmCheck::AnnularRing,
            RuleType::MinimumAnnularRing,
            RuleKind::MinAnnularRing { ring: x.checked() },
            Scope::Query("IsVia".into()),
        );
    }
    if let Some(x) = l.drill {
        add(
            &mut b,
            DfmCheck::Drill,
            RuleType::HoleSize,
            RuleKind::HoleSize {
                min: x.checked(),
                max: l.drill_max.unwrap_or(0),
            },
            Scope::All,
        );
    }
    if let Some(x) = l.hole_to_hole {
        add(
            &mut b,
            DfmCheck::HoleToHole,
            RuleType::HoleToHoleClearance,
            RuleKind::HoleToHoleClearance { gap: x.checked() },
            Scope::All,
        );
    }
    if let Some(x) = l.copper_to_edge {
        add(
            &mut b,
            DfmCheck::CopperToEdge,
            RuleType::BoardOutlineClearance,
            RuleKind::BoardOutlineClearance { gap: x.checked() },
            Scope::All,
        );
    }
    if let Some(x) = l.acute_angle_deg {
        add(
            &mut b,
            DfmCheck::AcidTrap,
            RuleType::AcuteAngle,
            RuleKind::AcuteAngle {
                min_angle_deg: x.value,
                tracks_only: false,
            },
            Scope::All,
        );
    }
    if let Some(x) = l.mask_bridge {
        add(
            &mut b,
            DfmCheck::MaskBridge,
            RuleType::MinimumSolderMaskSliver,
            RuleKind::MinSolderMaskSliver { width: x.checked() },
            Scope::All,
        );
    }
    if let Some(x) = l.silk_to_pad {
        add(
            &mut b,
            DfmCheck::SilkOverPad,
            RuleType::SilkToSolderMaskClearance,
            RuleKind::SilkToSolderMask { gap: x.checked() },
            Scope::All,
        );
    }
    if l.copper_islands {
        // the dead-copper report rides on the connectivity of the Un-Routed Net check
        types.insert(RuleType::UnRoutedNet);
    }
    (b.build(), types)
}

/// The DFM check a violation of the engine belongs to; `None` = not a manufacturability finding (a keep-out, an
/// open net, copper without a net …).
fn check_of(v: &Violation) -> Option<DfmCheck> {
    Some(match v.detail {
        ViolationKind::Width => DfmCheck::TrackWidth,
        ViolationKind::Clearance => DfmCheck::Clearance,
        ViolationKind::AnnularRing => DfmCheck::AnnularRing,
        ViolationKind::HoleSize => DfmCheck::Drill,
        ViolationKind::HoleToHole => DfmCheck::HoleToHole,
        ViolationKind::BoardEdge => DfmCheck::CopperToEdge,
        ViolationKind::Neck => DfmCheck::CopperSliver,
        ViolationKind::AcuteAngle => DfmCheck::AcidTrap,
        // an island of a pour or a plane (has a net); free copper without a net is the designer's business
        ViolationKind::DeadCopper if !v.nets.is_empty() => DfmCheck::CopperIsland,
        ViolationKind::MaskSliver => DfmCheck::MaskBridge,
        ViolationKind::SilkToMask => DfmCheck::SilkOverPad,
        _ => return None,
    })
}

/// The limit an engine violation is checked against. The annular-ring check is the one limit that can differ by
/// object kind: a via finding uses the via limit, a pad finding the PTH limit; either limit missing falls back to
/// the other. Every other check has a single limit ([`Limits::length`]).
fn limit_for(check: DfmCheck, l: &Limits, v: &Violation, c: &Ctx) -> Option<Limit> {
    if check != DfmCheck::AnnularRing {
        return l.length(check);
    }
    let is_via = v
        .objects
        .first()
        .and_then(|&id| c.board.via(tr_model::ViaId(id.0)))
        .is_some();
    if is_via {
        l.via_annular_ring.or(l.annular_ring)
    } else {
        l.annular_ring.or(l.via_annular_ring)
    }
}

/// Rewrite the compared `(old_a, old_r)` pair in an engine violation message to `(new_a, new_r)`.
/// Anchors at known pair separators first so an equal mm text in an earlier object description stays untouched;
/// otherwise requires `old_a` before `old_r` (taking the last `old_a` before `old_r`).
/// Returns `None` if neither pattern matches, so callers never update `v.required` out of sync with the message.
fn rewrite_mm_pair(
    rest: &str,
    old_a: &str,
    old_r: &str,
    new_a: &str,
    new_r: &str,
) -> Option<String> {
    for sep in [" < ", " > ", " wide, minimum "] {
        let needle = format!("{old_a}{sep}{old_r}");
        if let Some(pos) = rest.find(&needle) {
            let mut out = String::with_capacity(rest.len() + new_a.len() + new_r.len());
            out.push_str(&rest[..pos]);
            out.push_str(new_a);
            out.push_str(sep);
            out.push_str(new_r);
            out.push_str(&rest[pos + needle.len()..]);
            return Some(out);
        }
    }
    let mut search_from = 0;
    while let Some(rel_r) = rest[search_from..].find(old_r) {
        let pos_r = search_from + rel_r;
        if let Some(pos_a) = rest[..pos_r].rfind(old_a) {
            let mut out = String::with_capacity(rest.len() + new_a.len() + new_r.len());
            out.push_str(&rest[..pos_a]);
            out.push_str(new_a);
            out.push_str(&rest[pos_a + old_a.len()..pos_r]);
            out.push_str(new_r);
            out.push_str(&rest[pos_r + old_r.len()..]);
            return Some(out);
        }
        search_from = pos_r + old_r.len();
    }
    None
}

/// Give an engine violation its DFM wording and severity: the message starts with the check's name instead of
/// the rule type's. The engine ran with the larger of minimum and recommended: a measured value that reaches the
/// minimum is a Warning; an Error names the minimum as its limit.
fn finish(check: DfmCheck, mut v: Violation, l: &Limits, c: &Ctx) -> DfmFinding {
    let mut rest = match v.message.split_once(": ") {
        Some((_, rest)) => rest.to_string(),
        None => v.message.clone(),
    };
    v.rule_name = format!("DFM {}", check.name());
    v.severity = Severity::Error;
    let mut tail = String::new();
    if let (Some(lim), Some(actual), Some(required)) =
        (limit_for(check, l, &v, c), v.actual, v.required)
    {
        if actual < required && lim.recommended.is_some() {
            if actual + WIDTH_SLACK >= lim.min {
                v.severity = Severity::Warning;
                tail = warn_tail(Severity::Warning, &lim);
            } else if required != lim.min {
                let (old_a, old_r) = mm_pair(actual, required);
                let (new_a, new_r) = mm_pair(actual, lim.min);
                if let Some(rewritten) = rewrite_mm_pair(&rest, &old_a, &old_r, &new_a, &new_r) {
                    rest = rewritten;
                    v.required = Some(lim.min);
                } else {
                    debug_assert!(
                        false,
                        "DFM {check:?}: rewrite_mm_pair missed ({old_a}, {old_r}) in {rest:?}"
                    );
                }
            }
        }
    }
    if matches!(check, DfmCheck::AcidTrap | DfmCheck::CopperIsland) {
        // a yield risk, not a limit of the process: the maker builds it
        v.severity = Severity::Warning;
    }
    if check == DfmCheck::HoleToHole {
        // a hole is in every layer: the finding belongs to none (its marker stays when a layer is hidden)
        let on = c.layer_text(v.layer);
        if !on.is_empty() {
            rest = rest.replacen(&on, "", 1);
        }
        v.layer = None;
    }
    v.message = format!("{}: {rest}{tail}", check.name());
    DfmFinding {
        check,
        violation: v,
    }
}

/// Run the manufacturability check of `board` against `profile` (a snapshot: nothing is modified). `cancel` is
/// looked at between the steps; `progress` is called at the start of every step.
pub fn run(
    board: &Board,
    profile: &Profile,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> DfmResult {
    let l = &profile.limits;
    let mut res = DfmResult::default();
    const STEPS: usize = 9;
    macro_rules! step {
        ($n:expr, $what:expr) => {
            progress(Progress {
                step: $n,
                steps: STEPS,
                what: $what,
            });
            if cancel.load(Ordering::Relaxed) {
                res.cancelled = true;
                return res;
            }
        };
    }

    step!(1, "Profile limits");
    let (cb, types) = check_board(board, l);
    let n = board.copper_count();
    if !profile.copper_layers.contains(&n) {
        let list: Vec<String> = profile
            .copper_layers
            .iter()
            .map(|x| x.to_string())
            .collect();
        res.notes.push(format!(
            "The profile \"{}\" is for {}-layer boards; this board has {n} copper layer(s) – the limits may not apply",
            profile.title(),
            list.join(" / ")
        ));
    }
    if profile.unverified() {
        let page = profile
            .capability_page
            .as_deref()
            .map(|u| format!(" ({u})"))
            .unwrap_or_default();
        res.notes.push(format!(
            "{}: {}{page}",
            profile.title(),
            profile.trust_text()
        ));
    }

    let facts = BoardFacts::build(&cb);
    let rules = RuleSet::compile(&facts);
    let (_, owner) = poured_board(&cb);
    let ctx = Ctx {
        board: &cb,
        facts: &facts,
        rules: &rules,
        owner: &owner,
        arc_tol: pour_tolerance(&cb),
    };
    let mut found: Vec<DfmFinding> = Vec::new();
    // steps 2–7: the batch engine on the check board (its own six steps)
    let opts = BatchOptions {
        types,
        stop_after: 0,
        polygon_necks: false,
        starved_thermals: None,
        drilled_smt_pads: false,
        zero_hole_pads: false,
        broken_planes: false,
        dead_copper: l.copper_islands.then_some(0.0),
        parallel: true,
    };
    let batch = run_batch(&cb, &opts, cancel, &mut |p| {
        progress(Progress {
            step: 1 + p.step,
            steps: STEPS,
            what: p.what,
        })
    });
    if batch.cancelled {
        res.cancelled = true;
        return res;
    }
    for w in &batch.warnings {
        // scope problems cannot happen (every DFM rule is scope All except the two kind-scoped annular-ring
        // rules, whose IsThruPin / IsVia queries parse and evaluate for every object); keep what a check could not
        // evaluate
        if !w.contains("not ticked") {
            res.notes.push(w.clone());
        }
    }
    found.extend(
        batch
            .violations
            .into_iter()
            .filter_map(|v| check_of(&v).map(|c| finish(c, v, l, &ctx))),
    );

    // the ring of a via or through pad is measured on every copper layer: one row per hole, its smallest ring
    let mut rings: std::collections::HashMap<Vec<ObjectId>, usize> =
        std::collections::HashMap::new();
    let mut kept: Vec<DfmFinding> = Vec::with_capacity(found.len());
    for f in found {
        if f.check != DfmCheck::AnnularRing {
            kept.push(f);
            continue;
        }
        match rings.get(&f.violation.objects) {
            Some(i) => {
                if f.violation.actual < kept[*i].violation.actual {
                    kept[*i] = f;
                }
            }
            None => {
                rings.insert(f.violation.objects.clone(), kept.len());
                kept.push(f);
            }
        }
    }
    let mut found = kept;

    step!(8, "Copper slivers");
    if let Some(x) = l.copper_sliver {
        let limit = x.checked();
        // the neck threshold comes from the board's own rules ("Obey Rules"), which the check board does not have
        let pours: Vec<(PolygonId, Coord)> = board
            .polygons()
            .iter()
            .map(|p| (p.id, neck_width(board, p)))
            .collect();
        let slivers = par_map(pours.len(), |i| {
            sliver_of(&cb, pours[i].0, limit, pours[i].1)
        });
        for f in slivers.into_iter().flatten() {
            if let Some(v) = ctx.finding(&f) {
                found.push(finish(DfmCheck::CopperSliver, v, l, &ctx));
            }
        }
    }

    step!(9, "Holes, mask openings and silkscreen");
    found.extend(aspect_ratio(&ctx, l));
    found.extend(mask_openings(&ctx, l));
    found.extend(silk_sizes(&ctx, l));
    res.copper = crate::fab::copper_coverage(board);

    found.sort_by(|a, b| key(a).cmp(&key(b)));
    for c in DfmCheck::ALL {
        let of = |s: Severity| {
            found
                .iter()
                .filter(|f| f.check == c && f.violation.severity == s)
                .count()
        };
        let texts = l.texts(c);
        res.summary.push(CheckSummary {
            check: c,
            state: if texts.is_some() {
                CheckState::Checked
            } else {
                CheckState::NoLimit
            },
            limit: texts.map(|t| (t.0, t.1)).unwrap_or_default(),
            errors: of(Severity::Error),
            warnings: of(Severity::Warning),
        });
    }
    res.findings = found;
    res
}

fn key(f: &DfmFinding) -> (Severity, DfmCheck, Option<Layer>, Coord, Coord, &str) {
    let v = &f.violation;
    (
        v.severity,
        f.check,
        v.layer,
        v.at.x,
        v.at.y,
        v.message.as_str(),
    )
}

/// The thinnest place of a polygon's poured copper that is narrower than `limit`, less a band of twice the pour's
/// arc tolerance IN TOTAL (0.15 mm at the default 0.0127 mm: below 0.1246 mm is reported). The band is there because
/// the pour rounds its arcs with chords.
///
/// One kind of copper gets the wider band of the pour's own neck search, four times the tolerance: a small piece on
/// its own ([`is_small_piece`]) in a polygon that removes necks up to `limit` itself (`poured_neck`, the threshold on
/// the user's own board). The pour drops a piece only below that same wider band, so pouring again would not remove
/// the finding. Bridges, dead ends and long strips get no wider band: an edit, an import or an older pour leaves them
/// (our own pour a short dead end at most, rarely).
fn sliver_of(b: &Board, id: PolygonId, limit: Coord, poured_neck: Coord) -> Option<Finding> {
    let p = b.polygon(id)?;
    let Layer::Copper(layer) = p.layer else {
        return None;
    };
    // the tolerance comes from the file: from a quarter of the limit up the bands do not change any more, and a damaged
    // value must neither overflow them nor count real copper as noise
    let tol = pour_tol(p.settings.arc_tolerance).min(limit / 4);
    let fill = p.fill.as_ref().filter(|f| !f.is_empty() && limit > 0)?;
    let cells = FillCells::of_model_fill(fill, tol);
    let narrower = |width: Coord| BlockSites::new(&cells, width, tol, BLOCK_PITCH).sites;
    let mut sites = narrower(sliver_search_width(limit, tol));
    if poured_neck >= limit && sites.iter().any(|s| is_small_piece(s, limit)) {
        let thin = narrower(limit);
        sites.retain(|s| {
            !is_small_piece(s, limit) || thin.iter().any(|t| t.bbox.intersects(&s.bbox))
        });
    }
    let s = sites.iter().min_by_key(|s| (s.thickness, s.at.x, s.at.y))?;
    Some(Finding {
        kind: FindingKind::Neck,
        layer: Some(layer),
        objs: vec![gid(id)],
        nets: p.net.into_iter().collect(),
        actual: s.thickness as f64,
        required: limit,
        at: s.at,
    })
}

/// Is the site a whole piece of copper without contact to wider copper, small enough for the pour to have judged it
/// as a piece (`tr_geom::pour::drop_thin_pieces`)?
fn is_small_piece(s: &NeckSite, limit: Coord) -> bool {
    let (w, h) = (s.bbox.max.x - s.bbox.min.x, s.bbox.max.y - s.bbox.min.y);
    s.contacts == 0 && w.max(h) <= THIN_PIECE_SPAN * (limit / 2)
}

/// The width to ask `tr_geom::neck` for so that it reports copper narrower than `limit - 2 * tol`. That search
/// accepts a band of `4 * tol` below the width it is given ([`tr_geom::neck::check_radius`]), but always finds copper
/// narrower than half of it. For limits under `6 * tol` this half takes over; the result then keeps the threshold at
/// `limit - 2 * tol`, and at half the limit from `4 * tol` down.
fn sliver_search_width(limit: Coord, tol: Coord) -> Coord {
    (limit + 2 * tol).min(2 * limit - 4 * tol).max(limit)
}

/// Severity of a value that must be at least the limit; `None` = fine.
fn too_small(v: Coord, lim: &Limit) -> Option<(Severity, Coord)> {
    if v + WIDTH_SLACK < lim.min {
        Some((Severity::Error, lim.min))
    } else if lim.recommended.is_some_and(|r| v + WIDTH_SLACK < r) {
        Some((Severity::Warning, lim.checked()))
    } else {
        None
    }
}

fn warn_tail(sev: Severity, lim: &Limit) -> String {
    if sev == Severity::Warning {
        format!(
            " – the maker can build it (minimum {}), below the recommended value",
            mm_text(lim.min)
        )
    } else {
        String::new()
    }
}

#[allow(clippy::too_many_arguments)]
fn own(
    c: &Ctx,
    check: DfmCheck,
    sev: Severity,
    layer: Option<Layer>,
    id: ObjectId,
    actual: Coord,
    required: Coord,
    at: Point,
    message: String,
) -> DfmFinding {
    let nets = c
        .facts
        .index_of(id)
        .and_then(|i| c.board.net_name(c.facts.row(i).net))
        .map(str::to_string)
        .into_iter()
        .collect();
    let mut v = c.violation(
        None,
        ViolationKind::Manufacturing,
        layer,
        &[id.0],
        Some(actual),
        Some(required),
        at,
        nets,
        message,
    );
    v.severity = sev;
    v.rule_name = format!("DFM {}", check.name());
    DfmFinding {
        check,
        violation: v,
    }
}

/// **Hole aspect ratio**: drilled depth ÷ hole diameter of every plated hole: a via or plated pad hole that goes
/// through the board (depth = board thickness; a slot by its width), and a blind or buried via (depth = the stack
/// from the top of its first copper layer to the bottom of its last – Q-151).
fn aspect_ratio(c: &Ctx, l: &Limits) -> Vec<DfmFinding> {
    let Some(max) = l.aspect_ratio else {
        return Vec::new();
    };
    let b = c.board;
    let thickness = b.stackup().thickness();
    if thickness <= 0 {
        return Vec::new();
    }
    let n = b.copper_count();
    let mut out = Vec::new();
    let mut one = |id: ObjectId, hole: Coord, depth: Coord, at: Point, what: &str| {
        // the smallest hole the ratio allows at this depth
        let need = (depth as f64 / max.value).ceil() as Coord;
        if hole > 0 && depth > 0 && hole + WIDTH_SLACK < need {
            let ratio = depth as f64 / hole as f64;
            let (ratio_s, lim_s) = f64_against_limit(ratio, max.value, 1, 6);
            out.push(own(
                c,
                DfmCheck::AspectRatio,
                Severity::Error,
                None,
                id,
                hole,
                need,
                at,
                format!(
                    "{}: {ratio_s} : 1 ({} {what} ÷ {} hole) > {lim_s} : 1 at {}",
                    DfmCheck::AspectRatio.name(),
                    mm_text(depth),
                    mm_text(hole),
                    c.text(id.0)
                ),
            ));
        }
    };
    for v in b.vias().iter() {
        if v.is_through(n) {
            one(v.id.into(), v.hole, thickness, v.position, "board");
        } else {
            let (from, to) = (v.from.min(v.to), v.from.max(v.to));
            let depth = span_depth(b.stackup(), from, to);
            let what = format!("deep L{}–L{}", from + 1, to + 1);
            one(v.id.into(), v.hole, depth, v.position, &what);
        }
    }
    for p in b.pads().iter() {
        if let Some(h) = p.hole.as_ref().filter(|h| h.plated) {
            one(p.id.into(), h.diameter, thickness, p.position, "board");
        }
    }
    out
}

/// Thickness of the stack from the top of copper `from` to the bottom of copper `to` (copper and the dielectrics
/// between them).
pub fn span_depth(st: &tr_model::Stackup, from: u8, to: u8) -> Coord {
    let mut inside = false;
    let mut depth = 0;
    for e in &st.entries {
        match e {
            tr_model::StackEntry::Copper {
                index, thickness, ..
            } => {
                if *index == from {
                    inside = true;
                }
                if inside {
                    depth += thickness;
                }
                if *index == to {
                    break;
                }
            }
            tr_model::StackEntry::Dielectric { thickness, .. } => {
                if inside {
                    depth += thickness;
                }
            }
        }
    }
    depth
}

/// **Solder mask opening**: every pad with an opening on a side whose opening grows the pad by less than the
/// limit (a negative growth = mask on the pad). A tented pad has no opening and is not a finding.
fn mask_openings(c: &Ctx, l: &Limits) -> Vec<DfmFinding> {
    let Some(lim) = l.mask_expansion else {
        return Vec::new();
    };
    let b = c.board;
    let last = b.copper_count().saturating_sub(1);
    let mut out = Vec::new();
    for p in b.pads().iter() {
        let sides: &[Side] = match &p.stack {
            PadStack::Smd {
                layer: Layer::Copper(0),
                ..
            } => &[Side::Top],
            PadStack::Smd {
                layer: Layer::Copper(i),
                ..
            } if *i == last => &[Side::Bottom],
            PadStack::Smd { .. } => &[],
            PadStack::Through { .. } => &[Side::Top, Side::Bottom],
        };
        for side in sides {
            let Some(e) = b.mask_expansion_on(p, *side) else {
                continue;
            };
            if let Some((sev, need)) = too_small(e, &lim) {
                let layer = Some(Layer::SolderMask(*side));
                let id: ObjectId = p.id.into();
                let (e_s, need_s) = mm_pair(e, need);
                out.push(own(
                    c,
                    DfmCheck::MaskOpening,
                    sev,
                    layer,
                    id,
                    e,
                    need,
                    p.position,
                    format!(
                        "{}: the opening grows the pad by {e_s} < {need_s} at {}{}{}",
                        DfmCheck::MaskOpening.name(),
                        c.text(id.0),
                        c.layer_text(layer),
                        warn_tail(sev, &lim)
                    ),
                ));
            }
        }
    }
    out
}

/// **Silkscreen line width** and **text height**: tracks, arcs and shown texts on a silkscreen layer. The stroke
/// width is looked at for stroke-font texts only (a TrueType text has no stroke; a barcode has its own modules).
fn silk_sizes(c: &Ctx, l: &Limits) -> Vec<DfmFinding> {
    let b = c.board;
    let mut out = Vec::new();
    let silk = |layer: Layer| matches!(layer, Layer::Overlay(_));
    if let Some(lim) = l.silk_line_width {
        let mut line = |id: ObjectId, layer: Layer, w: Coord, at: Point, what: &str| {
            if let Some((sev, need)) = too_small(w, &lim) {
                let (w_s, need_s) = mm_pair(w, need);
                out.push(own(
                    c,
                    DfmCheck::SilkLineWidth,
                    sev,
                    Some(layer),
                    id,
                    w,
                    need,
                    at,
                    format!(
                        "{}: {w_s} < {need_s} at {what}{}{}",
                        DfmCheck::SilkLineWidth.name(),
                        c.layer_text(Some(layer)),
                        warn_tail(sev, &lim)
                    ),
                ));
            }
        };
        for t in b.tracks().iter().filter(|t| silk(t.layer)) {
            let at = Point::new((t.start.x + t.end.x) / 2, (t.start.y + t.end.y) / 2);
            line(t.id.into(), t.layer, t.width, at, "a silkscreen line");
        }
        for a in b.arcs().iter().filter(|a| silk(a.layer)) {
            line(a.id.into(), a.layer, a.width, a.center, "a silkscreen arc");
        }
        for t in b.texts().iter().filter(|t| silk(t.layer) && !t.hidden) {
            if t.font == Font::Stroke && !t.text.trim().is_empty() {
                line(
                    t.id.into(),
                    t.layer,
                    t.stroke_width,
                    t.position,
                    &format!("the strokes of text \"{}\"", short(&t.text)),
                );
            }
        }
    }
    if let Some(lim) = l.silk_text_height {
        for t in b.texts().iter().filter(|t| silk(t.layer) && !t.hidden) {
            if matches!(t.font, Font::Barcode { .. }) || t.text.trim().is_empty() {
                continue;
            }
            if let Some((sev, need)) = too_small(t.height, &lim) {
                let layer = Some(t.layer);
                let (h_s, need_s) = mm_pair(t.height, need);
                out.push(own(
                    c,
                    DfmCheck::SilkTextHeight,
                    sev,
                    layer,
                    t.id.into(),
                    t.height,
                    need,
                    t.position,
                    format!(
                        "{}: {h_s} < {need_s} at text \"{}\"{}{}",
                        DfmCheck::SilkTextHeight.name(),
                        short(&t.text),
                        c.layer_text(layer),
                        warn_tail(sev, &lim)
                    ),
                ));
            }
        }
    }
    out
}

/// A text for a message: at most 24 characters.
fn short(s: &str) -> String {
    if s.chars().count() > 24 {
        format!("{}…", s.chars().take(23).collect::<String>())
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::rewrite_mm_pair;

    #[test]
    fn rewrite_mm_pair_anchors_at_comparison_not_earlier_object_text() {
        let rest = "Pad (0.100 mm) to Track 0.100 mm < 0.200 mm on Top Layer";
        let got = rewrite_mm_pair(rest, "0.100 mm", "0.200 mm", "0.1000 mm", "0.1002 mm");
        assert_eq!(
            got.as_deref(),
            Some("Pad (0.100 mm) to Track 0.1000 mm < 0.1002 mm on Top Layer")
        );

        let with_rec_in_obj = "Pad (0.200 mm) to Track 0.100 mm < 0.200 mm on Top Layer";
        let got_rec = rewrite_mm_pair(
            with_rec_in_obj,
            "0.100 mm",
            "0.200 mm",
            "0.1000 mm",
            "0.1002 mm",
        );
        assert_eq!(
            got_rec.as_deref(),
            Some("Pad (0.200 mm) to Track 0.1000 mm < 0.1002 mm on Top Layer")
        );
    }

    #[test]
    fn rewrite_mm_pair_handles_polygon_neck_wording() {
        let rest = "copper 0.100 mm wide, minimum 0.200 mm in Polygon";
        let got = rewrite_mm_pair(rest, "0.100 mm", "0.200 mm", "0.1000 mm", "0.1002 mm");
        assert_eq!(
            got.as_deref(),
            Some("copper 0.1000 mm wide, minimum 0.1002 mm in Polygon")
        );
    }

    #[test]
    fn rewrite_mm_pair_returns_none_when_comparison_pair_is_absent() {
        let no_pair = "Pad 0.500 mm has no match";
        assert_eq!(
            rewrite_mm_pair(no_pair, "0.100 mm", "0.200 mm", "0.1000 mm", "0.1002 mm"),
            None
        );
        let only_req = "0.200 mm of land without actual first";
        assert_eq!(
            rewrite_mm_pair(only_req, "0.100 mm", "0.200 mm", "0.1000 mm", "0.1002 mm"),
            None
        );
        let obj_only_rec = "Pad (0.200 mm) to Track failed";
        assert_eq!(
            rewrite_mm_pair(
                obj_only_rec,
                "0.100 mm",
                "0.200 mm",
                "0.1000 mm",
                "0.1002 mm"
            ),
            None
        );
    }
}
