//! Lookups over harness libraries (Q-216 phase 3, spec §5.4–§5.6): pure functions over library data – no UI, no
//! file access, no invented value.
//!
//! * [`board_lookup`] – a board connector (its parameters, read from an original board that is never written) →
//!   its row of a `board_mpns` table → [`ConnectorFacts`] (family, role, positions, rows, keying);
//! * [`compatibility`] – two connector facts → verified (an explicit mate), suggestion (the family rule) or
//!   incompatible with the first failing condition as the reason; [`mating_parts`] applies it to every housing;
//! * [`contact_options`] – a housing and a wire → the crimp contacts whose wire and insulation ranges hold it,
//!   with the reason for every contact that does not fit.
//!
//! Libraries are given in the order of use (the first one wins when two hold the same MPN). Rows with a required
//! value missing ([`HarnessLibrary::incomplete`]) are skipped, and the skip is reported as a note.

use std::collections::BTreeSet;
use std::fmt;

use crate::harness_lib::{
    normalize_mpn, BoardMpn, Contact, HarnessLibrary, Housing, Plating, Role,
};
use crate::our_id::OurId;

/// Component parameters searched for the board connector MPN, in this order (spec §5.4, ASSUMPTION N-080 (2)).
pub const DEFAULT_MPN_PARAMS: [&str; 3] = ["MPN", "Manufacturer Part Number", "Part Number"];

/// Component parameter holding the maker.
pub const MAKER_PARAM: &str = "Manufacturer";

/// A library in use: the name it is shown by (its file name) and its content.
#[derive(Debug, Clone, Copy)]
pub struct LibRef<'a> {
    pub name: &'a str,
    pub lib: &'a HarnessLibrary,
}

/// What a connector is, as far as mating goes – of a housing or of a board connector found in a `board_mpns` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorFacts {
    pub mpn: String,
    pub maker: String,
    pub family: Option<OurId>,
    /// Name of the family (families of two libraries are the same family when their names are equal).
    pub family_name: String,
    pub role: Option<Role>,
    pub positions: u32,
    pub rows: u32,
    pub keying: String,
    /// MPNs this connector mates with explicitly (a board-MPN row has none).
    pub mates: Vec<String>,
}

fn family_name(lib: &HarnessLibrary, id: Option<OurId>) -> String {
    id.and_then(|f| lib.family(f))
        .map(|f| f.name.clone())
        .unwrap_or_default()
}

impl ConnectorFacts {
    pub fn of_housing(lib: &HarnessLibrary, h: &Housing) -> ConnectorFacts {
        ConnectorFacts {
            mpn: h.mpn.clone(),
            maker: h.maker.clone(),
            family: h.family,
            family_name: family_name(lib, h.family),
            role: h.role,
            positions: h.positions,
            rows: h.rows,
            keying: h.keying.clone(),
            mates: h.mates.clone(),
        }
    }

    pub fn of_board_mpn(lib: &HarnessLibrary, b: &BoardMpn) -> ConnectorFacts {
        ConnectorFacts {
            mpn: b.mpn.clone(),
            maker: b.maker.clone(),
            family: b.family,
            family_name: family_name(lib, b.family),
            role: b.role,
            positions: b.positions,
            rows: b.rows,
            keying: b.keying.clone(),
            mates: Vec::new(),
        }
    }

    fn same_family(&self, other: &ConnectorFacts) -> bool {
        match (self.family, other.family) {
            (Some(a), Some(b)) if a == b => true,
            (Some(_), Some(_)) => {
                let (a, b) = (
                    self.family_name.trim().to_lowercase(),
                    other.family_name.trim().to_lowercase(),
                );
                !a.is_empty() && a == b
            }
            _ => false,
        }
    }

    fn mates_with(&self, other: &ConnectorFacts) -> bool {
        let mpn = normalize_mpn(&other.mpn);
        !mpn.is_empty() && self.mates.iter().any(|m| normalize_mpn(m) == mpn)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// §5.4 board connector → family

/// The `board_mpns` row a board connector was found in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardMatch {
    /// Index of the library in the list given to [`board_lookup`].
    pub library: usize,
    pub library_name: String,
    pub row: OurId,
    pub facts: ConnectorFacts,
}

/// Result of [`board_lookup`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BoardLookup {
    /// The MPN as read from the component (empty when no parameter held one) and the parameter it came from.
    pub mpn: String,
    pub mpn_param: String,
    pub maker: String,
    /// `None` = unknown family; [`BoardLookup::reason`] says why.
    pub found: Option<BoardMatch>,
    pub reason: String,
    /// Things the user should check (the footprint's pad count differs from the table, …).
    pub warnings: Vec<String>,
    /// Information (an incomplete row skipped, the same MPN in a later library, …).
    pub notes: Vec<String>,
}

/// Looks a board connector up in the `board_mpns` tables of `libs` (spec §5.4).
///
/// `params` are the component's parameters (names compare case-insensitively); the MPN is the first non-empty value
/// of the names in `mpn_params`, the maker the value of [`MAKER_PARAM`]. A table row with an empty maker matches any
/// maker; a row with a maker matches a component without one, and a component of another maker never. Inside one
/// library a row of the component's own maker comes before an any-maker row; across libraries the first library wins.
/// `pad_positions` = the number of positions read from the footprint's pads – a difference to the table is a warning,
/// the table value is not trusted silently.
pub fn board_lookup<'p>(
    libs: &[LibRef<'_>],
    params: impl IntoIterator<Item = (&'p str, &'p str)>,
    mpn_params: &[String],
    pad_positions: Option<u32>,
) -> BoardLookup {
    let params: Vec<(&str, &str)> = params.into_iter().collect();
    let value = |name: &str| {
        params
            .iter()
            .find(|(k, v)| k.trim().eq_ignore_ascii_case(name.trim()) && !v.trim().is_empty())
            .map(|(_, v)| v.trim().to_string())
    };
    let mut out = BoardLookup::default();
    for name in mpn_params {
        if let Some(v) = value(name) {
            out.mpn = v;
            out.mpn_param = name.clone();
            break;
        }
    }
    out.maker = value(MAKER_PARAM).unwrap_or_default();
    if out.mpn.is_empty() {
        out.reason = if mpn_params.is_empty() {
            "no parameter is set to hold the connector MPN (Preferences › Harness Libraries)"
                .to_string()
        } else {
            format!(
                "the component has no MPN: {} empty or missing",
                mpn_params
                    .iter()
                    .map(|p| format!("parameter \"{p}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        return out;
    }
    if libs.is_empty() {
        out.reason = "no harness library is in use".to_string();
        return out;
    }
    let mpn = normalize_mpn(&out.mpn);
    let maker = out.maker.trim().to_lowercase();
    for (li, l) in libs.iter().enumerate() {
        let incomplete: BTreeSet<OurId> = l.lib.incomplete().into_iter().map(|r| r.id).collect();
        let mut best: Option<(bool, &BoardMpn)> = None;
        for (ri, b) in l.lib.board_mpns.iter().enumerate() {
            if normalize_mpn(&b.mpn) != mpn {
                continue;
            }
            let row_maker = b.maker.trim().to_lowercase();
            let exact = !row_maker.is_empty() && row_maker == maker;
            if !row_maker.is_empty() && !maker.is_empty() && !exact {
                continue;
            }
            if incomplete.contains(&b.id) {
                out.notes.push(format!(
                    "board_mpns[{ri}] \"{}\" of {} matches but is incomplete – skipped",
                    b.mpn, l.name
                ));
                continue;
            }
            if best.is_none_or(|(e, _)| exact && !e) {
                best = Some((exact, b));
            }
        }
        let Some((_, b)) = best else { continue };
        if let Some(first) = &out.found {
            out.notes.push(format!(
                "\"{}\" is also in {}; {} is listed first and wins",
                out.mpn, l.name, first.library_name
            ));
            continue;
        }
        out.found = Some(BoardMatch {
            library: li,
            library_name: l.name.to_string(),
            row: b.id,
            facts: ConnectorFacts::of_board_mpn(l.lib, b),
        });
    }
    match &out.found {
        None => {
            out.reason = format!(
                "the MPN \"{}\" (parameter \"{}\") is not in the board MPN table of {}",
                out.mpn,
                out.mpn_param,
                if libs.len() == 1 {
                    libs[0].name.to_string()
                } else {
                    format!("any of the {} harness libraries in use", libs.len())
                }
            );
        }
        Some(m) => {
            if let Some(n) = pad_positions {
                if n != m.facts.positions {
                    out.warnings.push(format!(
                        "the footprint has {n} pads, the harness library says {} positions – check the row of \"{}\" in {}",
                        m.facts.positions, m.facts.mpn, m.library_name
                    ));
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// §5.5 compatibility

/// The first condition of the family rule two connectors fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mismatch {
    Family,
    Role,
    Positions,
    Rows,
    Keying,
}

/// Outcome of [`compatibility`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Compat {
    /// One side names the other in its `mates`.
    Verified,
    /// Same family, complementary roles, same positions, rows and keying.
    Suggestion,
    Incompatible(Mismatch),
}

impl Compat {
    /// Verified or suggestion – offered to the user.
    pub fn offered(self) -> bool {
        !matches!(self, Compat::Incompatible(_))
    }

    pub fn word(self) -> &'static str {
        match self {
            Compat::Verified => "verified",
            Compat::Suggestion => "suggestion",
            Compat::Incompatible(_) => "incompatible",
        }
    }
}

/// Roles that mate: plug↔header, plug↔receptacle, receptacle↔header, b2b↔b2b. header↔header and plug↔plug never.
pub fn roles_mate(a: Role, b: Role) -> bool {
    use Role::*;
    matches!(
        (a, b),
        (Plug, Header)
            | (Header, Plug)
            | (Plug, Receptacle)
            | (Receptacle, Plug)
            | (Receptacle, Header)
            | (Header, Receptacle)
            | (B2b, B2b)
    )
}

/// Compatibility of two connectors (spec §5.5).
pub fn compatibility(a: &ConnectorFacts, b: &ConnectorFacts) -> Compat {
    if a.mates_with(b) || b.mates_with(a) {
        return Compat::Verified;
    }
    if !a.same_family(b) {
        return Compat::Incompatible(Mismatch::Family);
    }
    match (a.role, b.role) {
        (Some(x), Some(y)) if roles_mate(x, y) => {}
        _ => return Compat::Incompatible(Mismatch::Role),
    }
    if a.positions != b.positions {
        return Compat::Incompatible(Mismatch::Positions);
    }
    if a.rows != b.rows {
        return Compat::Incompatible(Mismatch::Rows);
    }
    if a.keying != b.keying {
        return Compat::Incompatible(Mismatch::Keying);
    }
    Compat::Suggestion
}

fn role_word(r: Option<Role>) -> &'static str {
    r.map(Role::as_str).unwrap_or("(none)")
}

fn or_none(s: &str) -> &str {
    if s.is_empty() {
        "(none)"
    } else {
        s
    }
}

/// The reason of an outcome, in words, naming the values of both sides.
pub fn compat_reason(c: Compat, a: &ConnectorFacts, b: &ConnectorFacts) -> String {
    match c {
        Compat::Verified => {
            if a.mates_with(b) {
                format!("{} lists {} as a mate", a.mpn, b.mpn)
            } else {
                format!("{} lists {} as a mate", b.mpn, a.mpn)
            }
        }
        Compat::Suggestion => format!(
            "same family \"{}\", {}↔{}, {} positions in {} row(s), keying {}",
            a.family_name,
            role_word(a.role),
            role_word(b.role),
            a.positions,
            a.rows,
            or_none(&a.keying)
        ),
        Compat::Incompatible(m) => match m {
            Mismatch::Family => format!(
                "family: \"{}\" ≠ \"{}\"",
                or_none(&a.family_name),
                or_none(&b.family_name)
            ),
            Mismatch::Role => format!(
                "role: {} and {} do not mate",
                role_word(a.role),
                role_word(b.role)
            ),
            Mismatch::Positions => format!("positions: {} ≠ {}", a.positions, b.positions),
            Mismatch::Rows => format!("rows: {} ≠ {}", a.rows, b.rows),
            Mismatch::Keying => format!("keying: {} ≠ {}", or_none(&a.keying), or_none(&b.keying)),
        },
    }
}

/// A housing of a library judged against a connector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MateOption {
    pub library: usize,
    pub library_name: String,
    pub housing: OurId,
    pub mpn: String,
    pub maker: String,
    pub compat: Compat,
    pub reason: String,
}

/// [`compatibility`] of `with` and every complete housing of `libs`: verified first, then suggestions, then the
/// incompatible ones; inside each group by library order, then MPN. A housing with the same normalized MPN as one of
/// an earlier library is left out (the first library wins).
pub fn mating_parts(libs: &[LibRef<'_>], with: &ConnectorFacts) -> Vec<MateOption> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (li, l) in libs.iter().enumerate() {
        let incomplete: BTreeSet<OurId> = l.lib.incomplete().into_iter().map(|r| r.id).collect();
        for h in &l.lib.housings {
            if incomplete.contains(&h.id) {
                continue;
            }
            if !seen.insert((h.maker.trim().to_lowercase(), normalize_mpn(&h.mpn))) {
                continue;
            }
            let facts = ConnectorFacts::of_housing(l.lib, h);
            let compat = compatibility(&facts, with);
            out.push(MateOption {
                library: li,
                library_name: l.name.to_string(),
                housing: h.id,
                mpn: h.mpn.clone(),
                maker: h.maker.clone(),
                compat,
                reason: compat_reason(compat, &facts, with),
            });
        }
    }
    out.sort_by(|a, b| {
        (a.compat, a.library, normalize_mpn(&a.mpn)).cmp(&(
            b.compat,
            b.library,
            normalize_mpn(&b.mpn),
        ))
    });
    out
}

/// The first complete housing with this MPN (normalized) in library order.
pub fn find_housing<'a>(libs: &[LibRef<'a>], mpn: &str) -> Option<(usize, &'a Housing)> {
    let mpn = normalize_mpn(mpn);
    if mpn.is_empty() {
        return None;
    }
    libs.iter().enumerate().find_map(|(li, l)| {
        l.lib
            .housings
            .iter()
            .find(|h| normalize_mpn(&h.mpn) == mpn)
            .map(|h| (li, h))
    })
}

// ---------------------------------------------------------------------------------------------------------------
// §5.6 contact filter

/// A wire to crimp: cross-section in µm² and insulation diameter in the engine unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wire {
    pub area_um2: u64,
    pub insulation: i64,
}

/// A contact that takes the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactFit {
    pub id: OurId,
    pub mpn: String,
    pub maker: String,
    pub plating: Option<Plating>,
    pub rating_ma: u32,
    /// Set when the plating differs from the mate's (mixed plating).
    pub warning: Option<String>,
}

/// A contact of the housing that does not take the wire, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactRejected {
    pub id: OurId,
    pub mpn: String,
    pub reason: String,
}

/// Result of [`contact_options`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContactOptions {
    pub fits: Vec<ContactFit>,
    pub rejected: Vec<ContactRejected>,
    /// Why the list of fits is empty (empty when something fits).
    pub reason: String,
}

/// µm² as mm² for messages (3 decimals, trailing zeros dropped).
pub fn mm2_text(area_um2: u64) -> String {
    let s = format!("{:.3}", area_um2 as f64 / 1e6);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s} mm²")
}

/// A length as mm for messages (3 decimals, trailing zeros dropped).
pub fn mm_text(len: i64) -> String {
    let s = format!("{:.3}", crate::units::to_mm(len));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s} mm")
}

/// The contacts of `housing` (of `lib`) whose wire and insulation ranges hold `wire` – both bounds included – sorted
/// by plating equal to `mate_plating` first, then by current rating (highest first), then MPN (spec §5.6). A
/// contact of another plating than the mate carries a mixed-plating warning. No cross-section is recommended here.
pub fn contact_options(
    lib: &HarnessLibrary,
    housing: &Housing,
    wire: Wire,
    mate_plating: Option<Plating>,
) -> ContactOptions {
    let incomplete: BTreeSet<OurId> = lib.incomplete().into_iter().map(|r| r.id).collect();
    let mut out = ContactOptions::default();
    for cid in &housing.contacts {
        let Some(c) = lib.contacts.iter().find(|c| c.id == *cid) else {
            continue;
        };
        if let Some(reason) = reject(c, wire, incomplete.contains(&c.id)) {
            out.rejected.push(ContactRejected {
                id: c.id,
                mpn: c.mpn.clone(),
                reason,
            });
            continue;
        }
        let warning = match (mate_plating, c.plating) {
            (Some(m), Some(p)) if m != p => Some(format!(
                "mixed plating: {} contact against a {} mate",
                p.as_str(),
                m.as_str()
            )),
            _ => None,
        };
        out.fits.push(ContactFit {
            id: c.id,
            mpn: c.mpn.clone(),
            maker: c.maker.clone(),
            plating: c.plating,
            rating_ma: c.rating_ma,
            warning,
        });
    }
    out.fits.sort_by(|a, b| {
        let same = |f: &ContactFit| mate_plating.is_some() && f.plating == mate_plating;
        same(b)
            .cmp(&same(a))
            .then(b.rating_ma.cmp(&a.rating_ma))
            .then(normalize_mpn(&a.mpn).cmp(&normalize_mpn(&b.mpn)))
    });
    if out.fits.is_empty() {
        out.reason = if housing.contacts.is_empty() {
            format!("the housing {} lists no contacts", housing.mpn)
        } else {
            format!(
                "none of the {} contacts of {} takes a {} wire with {} insulation",
                housing.contacts.len(),
                housing.mpn,
                mm2_text(wire.area_um2),
                mm_text(wire.insulation)
            )
        };
    }
    out
}

fn reject(c: &Contact, wire: Wire, incomplete: bool) -> Option<String> {
    if incomplete {
        return Some("the contact row is incomplete".to_string());
    }
    if wire.area_um2 < c.wire_min {
        return Some(format!(
            "wire {} is below the contact's minimum {}",
            mm2_text(wire.area_um2),
            mm2_text(c.wire_min)
        ));
    }
    if wire.area_um2 > c.wire_max {
        return Some(format!(
            "wire {} is above the contact's maximum {}",
            mm2_text(wire.area_um2),
            mm2_text(c.wire_max)
        ));
    }
    if wire.insulation < c.insulation_min {
        return Some(format!(
            "insulation {} is below the contact's minimum {}",
            mm_text(wire.insulation),
            mm_text(c.insulation_min)
        ));
    }
    if wire.insulation > c.insulation_max {
        return Some(format!(
            "insulation {} is above the contact's maximum {}",
            mm_text(wire.insulation),
            mm_text(c.insulation_max)
        ));
    }
    None
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Mismatch::Family => "family",
            Mismatch::Role => "role",
            Mismatch::Positions => "positions",
            Mismatch::Rows => "rows",
            Mismatch::Keying => "keying",
        })
    }
}
