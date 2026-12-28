//! Stable IDs of the objects in **our own file formats** (the assembly file, the harness library, the harness
//! document and the power network document).
//!
//! Text form: `<kind>_<32 lowercase hex digits>` – a kind prefix of 2–4 lowercase letters and 128 random bits,
//! e.g. `brd_0123456789abcdef0123456789abcdef`. The form cannot be mistaken for an ID of an imported file (8 upper
//! case letters, a dashed 8-4-4-4-12 UUID) or for an engine runtime ID (an integer): [`parse`] accepts nothing else.
//!
//! Contract:
//! * an ID is minted **once**, when its object is created, by [`mint`] – the only way to make a new one;
//! * it is stored in the file and never changes: not by edit, move, undo / redo, save, reload or a new order in the
//!   file; it is not handed out again after its object is deleted (128 random bits);
//! * a copy of an object gets a newly minted ID;
//! * engine runtime IDs ([`crate::ObjectId`] and the typed wrappers) stay per session and are never written to our
//!   files.
//!
//! Random and not a counter, so that two branches of one file can be merged without renumbering.
//!
//! An [`OurId`] has no public constructor – this does not compile:
//! ```compile_fail
//! use tr_model::our_id::{IdKind, OurId};
//! let forged = OurId { kind: IdKind::Board, bits: 1 };
//! ```
//! while minting and parsing do:
//! ```
//! use tr_model::our_id::{self, IdKind, OurId, SeededIds};
//! let id: OurId = our_id::mint(IdKind::Board, &mut SeededIds::new(1));
//! assert_eq!(our_id::parse(&id.to_string()), Ok(id));
//! assert_eq!(id.kind(), IdKind::Board);
//! ```

use std::cmp::Ordering;
use std::fmt;

/// What an [`OurId`] names. The prefix is part of the stored text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum IdKind {
    /// `asm` – an assembly document.
    Assembly,
    /// `brd` – a board entry of an assembly.
    Board,
    /// `con` – a connector reference of an assembly.
    Connector,
    /// `cnx` – a connection of an assembly.
    Connection,
    /// `hlb` – a harness library document.
    HarnessLibrary,
    /// `fam` – a connector family of a harness library.
    Family,
    /// `hsg` – a cable-side mating part (housing) of a harness library.
    Housing,
    /// `ctc` – a crimp contact of a harness library.
    Contact,
    /// `bmp` – a row of the board-connector MPN table of a harness library.
    BoardMpn,
    /// `pdn` – a power network settings document.
    PowerNetwork,
    /// `prl` – a power net (rail or return) of a power network document.
    PowerRail,
    /// `pdv` – a device (source, regulator, load, series part) of a power network document.
    PowerDevice,
    /// `hrn` – a harness document.
    Harness,
    /// `hcn` – a connector of a harness.
    HarnessConnector,
    /// `wir` – a wire of a harness.
    Wire,
    /// `hin` – a harness of an assembly (an entry that refers to a harness document).
    HarnessUse,
    /// `mpt` – a mechanical part of an assembly (an entry that refers to a STEP file).
    PartUse,
    /// `mcn` – a connector of a mechanical part: a place a cable of a harness ends at.
    PartConnector,
}

impl IdKind {
    /// Every kind known to this version.
    pub const ALL: [IdKind; 18] = [
        IdKind::Assembly,
        IdKind::Board,
        IdKind::Connector,
        IdKind::Connection,
        IdKind::HarnessLibrary,
        IdKind::Family,
        IdKind::Housing,
        IdKind::Contact,
        IdKind::BoardMpn,
        IdKind::PowerNetwork,
        IdKind::PowerRail,
        IdKind::PowerDevice,
        IdKind::Harness,
        IdKind::HarnessConnector,
        IdKind::Wire,
        IdKind::HarnessUse,
        IdKind::PartUse,
        IdKind::PartConnector,
    ];

    /// The prefix written before the underscore.
    pub const fn prefix(self) -> &'static str {
        match self {
            IdKind::Assembly => "asm",
            IdKind::Board => "brd",
            IdKind::Connector => "con",
            IdKind::Connection => "cnx",
            IdKind::HarnessLibrary => "hlb",
            IdKind::Family => "fam",
            IdKind::Housing => "hsg",
            IdKind::Contact => "ctc",
            IdKind::BoardMpn => "bmp",
            IdKind::PowerNetwork => "pdn",
            IdKind::PowerRail => "prl",
            IdKind::PowerDevice => "pdv",
            IdKind::Harness => "hrn",
            IdKind::HarnessConnector => "hcn",
            IdKind::Wire => "wir",
            IdKind::HarnessUse => "hin",
            IdKind::PartUse => "mpt",
            IdKind::PartConnector => "mcn",
        }
    }

    /// The kind of a prefix; `None` for a prefix this version does not know.
    pub fn from_prefix(prefix: &str) -> Option<IdKind> {
        IdKind::ALL.into_iter().find(|k| k.prefix() == prefix)
    }
}

/// A stable ID of an object in one of our file formats. Made only by [`mint`] (new object) and [`parse`] (reader).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct OurId {
    kind: IdKind,
    bits: u128,
}

impl OurId {
    pub fn kind(self) -> IdKind {
        self.kind
    }
}

/// Same order as the text form (prefix, then the hex digits), so a list sorted by ID is sorted in the file too.
impl Ord for OurId {
    fn cmp(&self, other: &OurId) -> Ordering {
        self.kind
            .prefix()
            .cmp(other.kind.prefix())
            .then(self.bits.cmp(&other.bits))
    }
}

impl PartialOrd for OurId {
    fn partial_cmp(&self, other: &OurId) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for OurId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}_{:032x}", self.kind.prefix(), self.bits)
    }
}

impl fmt::Debug for OurId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Where the 128 random bits of a new ID come from.
pub trait IdSource {
    fn next_bits(&mut self) -> u128;
}

/// The operating system's random source – what the application uses.
///
/// Panics when the operating system cannot deliver random bytes (no ID can be made then).
#[derive(Debug, Clone, Copy, Default)]
pub struct OsIds;

impl IdSource for OsIds {
    fn next_bits(&mut self) -> u128 {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("the operating system random source failed");
        u128::from_le_bytes(bytes)
    }
}

/// A reproducible source for tests and samples: the same seed gives the same IDs, so the same files.
/// Never use it for a document a user keeps.
#[derive(Debug, Clone)]
pub struct SeededIds {
    state: u64,
}

impl SeededIds {
    pub fn new(seed: u64) -> SeededIds {
        SeededIds { state: seed }
    }

    /// One step of the splitmix64 sequence (a bijection of a counter: 2^64 different outputs in a row).
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

impl IdSource for SeededIds {
    fn next_bits(&mut self) -> u128 {
        let high = self.next_u64() as u128;
        let low = self.next_u64() as u128;
        (high << 64) | low
    }
}

/// Makes the ID of a newly created object. The one function that creates IDs.
pub fn mint(kind: IdKind, source: &mut dyn IdSource) -> OurId {
    OurId {
        kind,
        bits: source.next_bits(),
    }
}

/// Why a text is not one of our IDs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdError {
    /// Not `<prefix>_<32 lowercase hex digits>`.
    Form,
    /// The form is right but this version does not know the prefix.
    UnknownKind,
    /// A valid ID of another kind than the place requires.
    WrongKind { expected: IdKind, found: IdKind },
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdError::Form => {
                write!(f, "not of the form <kind>_<32 lowercase hex digits>")
            }
            IdError::UnknownKind => write!(f, "unknown kind prefix"),
            IdError::WrongKind { expected, found } => write!(
                f,
                "is a '{}' ID where a '{}' ID is required",
                found.prefix(),
                expected.prefix()
            ),
        }
    }
}

impl std::error::Error for IdError {}

/// Reads an ID from its text form. Accepts only `<known prefix>_<32 lowercase hex digits>`.
pub fn parse(text: &str) -> Result<OurId, IdError> {
    let (prefix, hex) = text.split_once('_').ok_or(IdError::Form)?;
    let prefix_ok =
        (2..=4).contains(&prefix.len()) && prefix.bytes().all(|b| b.is_ascii_lowercase());
    let hex_ok = hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !prefix_ok || !hex_ok {
        return Err(IdError::Form);
    }
    let kind = IdKind::from_prefix(prefix).ok_or(IdError::UnknownKind)?;
    let bits = u128::from_str_radix(hex, 16).map_err(|_| IdError::Form)?;
    Ok(OurId { kind, bits })
}

/// [`parse`], and the ID must be of `kind`.
pub fn parse_kind(text: &str, kind: IdKind) -> Result<OurId, IdError> {
    let id = parse(text)?;
    if id.kind != kind {
        return Err(IdError::WrongKind {
            expected: kind,
            found: id.kind,
        });
    }
    Ok(id)
}
