//! The length tuning pattern a [`SmartUnion`] record describes: one net (type 4) or a
//! differential pair (type 8). A view made on demand: the record itself stays the ordered key list of the union, so
//! reading a pattern changes nothing in a saved file.
//!
//! Key names and value forms are the measured ones (tr-io-refeda `docs/smartunion.md`). What this view does not
//! interpret is listed in [`TuningPattern::other`], what it cannot read in [`TuningPattern::problems`].

use crate::board::{Board, SmartUnion};
use crate::ids::NetId;
use crate::units::{from_refeda, mil, mm, Coord, Point};
use std::collections::BTreeMap;

/// What a pattern tunes, by the names in its record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunedObject {
    Net(String),
    /// `other_net` = the second net of the pair (the record names only this one).
    Pair {
        pair: String,
        other_net: Option<String>,
    },
}

/// The form of the meander (`MODE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuningShape {
    Accordion,
    Trombone,
    Sawtooth,
}

/// How the corners of the meander are made (`STYLE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuningCorners {
    MiteredLines,
    Rounded,
}

/// Where the target length comes from (`TARGETLENGTHMODE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuningTarget {
    /// A length typed by the user.
    Manual(Coord),
    /// The length rules of the board; the number beside it is not a target.
    FromRules,
}

/// One piece of copper as the record repeats it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TuningCopper {
    Track {
        start: Point,
        end: Point,
        width: Option<Coord>,
    },
    /// Angles in degrees, counter-clockwise from `start_angle` to `end_angle`, as in the arc records of the file.
    Arc {
        center: Point,
        radius: Coord,
        start_angle: f64,
        end_angle: f64,
        width: Option<Coord>,
    },
}

/// A length tuning pattern ([`SmartUnion::tuning`]). An absent key is `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct TuningPattern {
    /// Union index the tracks and arcs of the pattern carry.
    pub union: u32,
    /// `None` = the record names nothing (also in `problems`).
    pub tuned: Option<TunedObject>,
    pub shape: Option<TuningShape>,
    pub corners: Option<TuningCorners>,
    pub target: Option<TuningTarget>,
    /// Stop at the target length instead of filling the box.
    pub clip_to_target: Option<bool>,
    /// From the axis (a pair: from the straight line of the outer track) to the centre line of the peak.
    pub amplitude: Option<Coord>,
    /// Space between the legs, edge to edge.
    pub gap: Option<Coord>,
    pub gap_increment: Option<Coord>,
    /// The box the pattern may fill.
    pub outline: Vec<Point>,
    pub axis: Option<(Point, Point)>,
    /// The tracks the pattern replaced; of a pair: of its first net.
    pub replaced: Vec<TuningCopper>,
    /// The replaced tracks of the other net of a pair.
    pub replaced_other: Vec<TuningCopper>,
    /// The copper of the pattern; of a pair: of its first net.
    pub copper: Vec<TuningCopper>,
    /// The copper of the other net of a pair.
    pub copper_other: Vec<TuningCopper>,
    /// Keys this view does not interpret, in file order.
    pub other: Vec<(String, String)>,
    /// What the record says and this view cannot read, one sentence each.
    pub problems: Vec<String>,
}

impl SmartUnion {
    /// Type 4: length tuning of one net.
    pub const TUNING_NET: u32 = 4;
    /// Type 8: length tuning of a differential pair.
    pub const TUNING_PAIR: u32 = 8;

    /// The tuning pattern this union is; `None` = a union of another type.
    pub fn tuning(&self) -> Option<TuningPattern> {
        matches!(self.kind, Self::TUNING_NET | Self::TUNING_PAIR).then(|| read(self))
    }
}

impl TuningPattern {
    /// The nets of the pattern, the positive one of a pair first: those of its copper on the board, and where that
    /// does not tell (a pattern too small to draw anything) those the record names.
    pub fn nets(&self, board: &Board) -> Vec<NetId> {
        let mut nets: Vec<NetId> = Vec::new();
        let tracks = board.tracks().iter().map(|t| (t.union_index, t.net));
        let arcs = board.arcs().iter().map(|a| (a.union_index, a.net));
        for (_, net) in tracks
            .chain(arcs)
            .filter(|(u, _)| *u == self.union && *u != 0)
        {
            nets.extend(net.filter(|n| !nets.contains(n)));
        }
        let by_name = |name: &str| board.net_by_name(name).map(|n| n.id);
        match &self.tuned {
            Some(TunedObject::Net(name)) if nets.is_empty() => nets.extend(by_name(name)),
            Some(TunedObject::Pair { pair, other_net }) => {
                if nets.len() < 2 {
                    let named = board.diff_pairs().iter().find(|p| p.name == *pair);
                    let of_pair = named.into_iter().flat_map(|p| [p.positive, p.negative]);
                    let other = other_net.as_deref().and_then(by_name);
                    for n in of_pair.chain(other) {
                        if !nets.contains(&n) {
                            nets.push(n);
                        }
                    }
                }
                if let Some(p) = nets.first().and_then(|n| board.diff_pair_of(*n)) {
                    nets.sort_by_key(|n| *n != p.positive);
                }
            }
            _ => {}
        }
        nets
    }
}

/// The lists of copper of a record: replaced and new, each for both nets of a pair.
const LISTS: [&str; 4] = ["LINEOTHER", "LINE", "ACCLISTOTHER", "ACCLIST"];

/// The fields of one piece of copper: its angles and its lengths.
const ANGLES: [&str; 2] = ["A1", "A2"];
const LENGTHS: [&str; 8] = ["X1", "Y1", "X2", "Y2", "X", "Y", "R", "WIDTH"];

/// `ACCLIST12.X1`, `ACCLIST12X1` → (place of the list in [`LISTS`], 12, `X1`). A pair writes the dot, one net does not.
/// `None` also for a field no piece of copper has, so that such a key does not make a piece.
fn list_key(key: &str) -> Option<(usize, u32, &str)> {
    LISTS.iter().enumerate().find_map(|(list, name)| {
        let rest = key.strip_prefix(name)?;
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let (number, field) = rest.split_at(digits);
        let field = field.strip_prefix('.').unwrap_or(field);
        let known = ANGLES.contains(&field) || LENGTHS.contains(&field);
        known.then_some((list, number.parse().ok()?, field))
    })
}

/// `VX3` / `VY3` → (3, is it Y).
fn corner_key(key: &str) -> Option<(u32, bool)> {
    let (number, y) = match key.strip_prefix("VX") {
        Some(n) => (n, false),
        None => (key.strip_prefix("VY")?, true),
    };
    number
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| number.parse().ok())?
        .map(|n| (n, y))
}

/// `12.5mil`, `0.3mm` or a bare number in 1/10000 mil; `None` = not a length the file format can hold.
fn length(text: &str) -> Option<Coord> {
    let t = text.trim();
    let (number, unit): (&str, fn(f64) -> Coord) = if let Some(n) = t.strip_suffix("mil") {
        (n, mil)
    } else if let Some(n) = t.strip_suffix("mm") {
        (n, mm)
    } else {
        (t, |v| from_refeda(v.round() as i64))
    };
    // the first bound keeps the conversion itself in range, the second is the 32 bits of a file length
    let v = number.trim().parse::<f64>().ok()?;
    let c = (v.abs() <= i32::MAX as f64).then(|| unit(v))?;
    (c.abs() <= from_refeda(i32::MAX as i64)).then_some(c)
}

/// A value of the file in a sentence: quoted and cut short.
fn quoted(value: &str) -> String {
    let mut short: String = value.chars().take(24).collect();
    if short.len() < value.len() {
        short.push('…');
    }
    format!("{short:?}")
}

fn number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The fields of one piece of copper, as far as they were read.
#[derive(Default)]
struct Piece {
    lengths: BTreeMap<&'static str, Coord>,
    angles: [Option<f64>; 2],
}

impl Piece {
    /// Take one field; `None` = no field of a piece, `Some(false)` = one that cannot be read.
    fn take(&mut self, field: &str, value: &str) -> Option<bool> {
        if let Some(k) = ANGLES.iter().position(|a| *a == field) {
            let v = number(value);
            self.angles[k] = self.angles[k].or(v);
            return Some(v.is_some());
        }
        let name = LENGTHS.into_iter().find(|n| *n == field)?;
        let v = length(value);
        if let Some(v) = v {
            self.lengths.entry(name).or_insert(v);
        }
        Some(v.is_some())
    }

    fn copper(&self) -> Option<TuningCopper> {
        let l = |name| self.lengths.get(name).copied();
        let width = l("WIDTH");
        if let Some(radius) = l("R") {
            return Some(TuningCopper::Arc {
                center: Point::new(l("X")?, l("Y")?),
                radius,
                start_angle: self.angles[0]?,
                end_angle: self.angles[1]?,
                width,
            });
        }
        Some(TuningCopper::Track {
            start: Point::new(l("X1")?, l("Y1")?),
            end: Point::new(l("X2")?, l("Y2")?),
            width,
        })
    }
}

/// The single keys this view reads (the first value of each counts).
const KEYS: [&str; 17] = [
    "TUNEDOBJECT",
    "TUNEDOBJECTDIFFPAIR",
    "OTHERNETNAME",
    "MODE",
    "STYLE",
    "TARGETLENGTHMODE",
    "TARGETLENGTH",
    "CLIPTOTARGETLENGTH",
    "AMPLITUDE",
    "GAP",
    "GAPINCREMENT",
    "SX",
    "SY",
    "EX",
    "EY",
    "UNIONINDEX",
    "UNIONTYPE",
];

fn read(u: &SmartUnion) -> TuningPattern {
    let mut problems: Vec<String> = Vec::new();
    let mut other = Vec::new();
    let mut lists: [BTreeMap<u32, Piece>; 4] = Default::default();
    let mut corners: BTreeMap<u32, [Option<Coord>; 2]> = BTreeMap::new();
    for (key, value) in &u.params {
        let read = if let Some((list, n, field)) = list_key(key) {
            lists[list].entry(n).or_default().take(field, value)
        } else if let Some((n, y)) = corner_key(key) {
            let v = length(value);
            let at = &mut corners.entry(n).or_default()[usize::from(y)];
            *at = at.or(v);
            Some(v.is_some())
        } else {
            KEYS.contains(&key.as_str()).then_some(true)
        };
        match read {
            Some(true) => {}
            Some(false) => problems.push(format!("{key} {} is not a number", quoted(value))),
            None => other.push((key.clone(), value.clone())),
        }
    }

    // a key without a value is not the same as no key: the reader of the board is told
    let blank = |key: &&str| u.param(key).is_some_and(|v| v.trim().is_empty());
    let blanks = KEYS.iter().copied().filter(blank);
    problems.extend(blanks.map(|key| format!("{key} has no value")));
    let text = |key: &str| u.param(key).map(str::trim).filter(|v| !v.is_empty());
    let mut len = |key: &str| {
        let v = text(key)?;
        let c = length(v);
        if c.is_none() {
            problems.push(format!("{key} {} is not a length", quoted(v)));
        }
        c
    };
    let (amplitude, gap, gap_increment) = (len("AMPLITUDE"), len("GAP"), len("GAPINCREMENT"));
    let axis = match [len("SX"), len("SY"), len("EX"), len("EY")] {
        [Some(sx), Some(sy), Some(ex), Some(ey)] => Some((Point::new(sx, sy), Point::new(ex, ey))),
        _ => None,
    };
    let manual = match text("TARGETLENGTHMODE") {
        Some("0") => len("TARGETLENGTH"),
        _ => None,
    };
    let ends = ["SX", "SY", "EX", "EY"].map(|key| u.param(key).is_some());
    if ends.contains(&true) && ends.contains(&false) {
        problems.push("its axis is incomplete".into());
    }
    let target = match text("TARGETLENGTHMODE") {
        None => None,
        Some("0") => {
            if u.param("TARGETLENGTH").is_none() {
                problems.push("a typed target length without its value".into());
            }
            manual.map(TuningTarget::Manual)
        }
        Some("2") => Some(TuningTarget::FromRules),
        Some(v) => {
            problems.push(format!("unknown source of the target length {}", quoted(v)));
            None
        }
    };
    let shape = match text("MODE") {
        None => None,
        Some("0") => Some(TuningShape::Accordion),
        Some("1") => Some(TuningShape::Trombone),
        Some("2") => Some(TuningShape::Sawtooth),
        Some(v) => {
            problems.push(format!("unknown pattern mode {}", quoted(v)));
            None
        }
    };
    let style = match text("STYLE") {
        None => None,
        Some("0") => Some(TuningCorners::MiteredLines),
        Some("2") => Some(TuningCorners::Rounded),
        Some(v) => {
            problems.push(format!("unknown corner style {}", quoted(v)));
            None
        }
    };
    let clip_to_target = match text("CLIPTOTARGETLENGTH") {
        None => None,
        Some("TRUE") => Some(true),
        Some("FALSE") => Some(false),
        Some(v) => {
            problems.push(format!(
                "CLIPTOTARGETLENGTH {} is not TRUE or FALSE",
                quoted(v)
            ));
            None
        }
    };
    let owned = |key: &str| text(key).map(str::to_string);
    let pair = u.kind == SmartUnion::TUNING_PAIR;
    let name = ["TUNEDOBJECT", "TUNEDOBJECTDIFFPAIR"][usize::from(pair)];
    let tuned = if pair {
        owned(name).map(|pair| TunedObject::Pair {
            pair,
            other_net: owned("OTHERNETNAME"),
        })
    } else {
        owned(name).map(TunedObject::Net)
    };
    if u.param(name).is_none() {
        problems.push("the net or pair it tunes is not named".into());
    }
    let mut outline = Vec::new();
    for (n, c) in corners {
        match c {
            [Some(x), Some(y)] => outline.push(Point::new(x, y)),
            _ => problems.push(format!("corner {n} of its box is incomplete")),
        }
    }
    let mut k = 0;
    let [replaced_other, replaced, copper_other, copper] = lists.map(|pieces| {
        let name = LISTS[k];
        k += 1;
        let mut out = Vec::new();
        for (n, piece) in pieces {
            match piece.copper() {
                Some(c) => out.push(c),
                None => problems.push(format!("{name}{n} is incomplete")),
            }
        }
        out
    });
    TuningPattern {
        union: u.index,
        tuned,
        shape,
        corners: style,
        target,
        clip_to_target,
        amplitude,
        gap,
        gap_increment,
        outline,
        axis,
        replaced,
        replaced_other,
        copper,
        copper_other,
        other,
        problems,
    }
}
