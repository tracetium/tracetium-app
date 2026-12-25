//! The multi-board assembly: a small document of OUR format that only **references** board projects in their own
//! formats and never writes into them. It holds the board entries (with their placement), references to connectors
//! on those boards, and the connections between connectors with their pin maps.
//!
//! Nothing a board file already says is stored here (nets, pin names, net names): those are read from the boards on
//! every load. Every object carries a stable [`OurId`] ([`crate::our_id`]).
//!
//! The text form of the document is in [`crate::assembly_file`] ([`Assembly::to_text`], [`Assembly::from_text`]).
//!
//! Invariants (kept by the methods that add and restore objects, re-checked by [`Assembly::validate`] and before
//! every write, because the plain fields of an entry can be edited freely):
//! * IDs are unique and of the right kind; board designators are unique;
//! * a connector reference names an existing board entry; a connection names existing connector references;
//! * a `Direct` connection has two different ends, a `Harness` connection has only end `a` (the harness end is added
//!   by the harness project);
//! * pin lists and pin maps hold no entry twice and are kept in one canonical order;
//! * the assembly's own harness libraries are relative paths, none listed twice, kept in the order the user gave;
//! * a harness entry ([`crate::assembly_harness`]) is plugged only into existing connector references;
//! * a mechanical part ([`crate::assembly_part`]) names a relative path and stands in a rotated place, not a mirrored one;
//! * a stored block place ([`BoardEntry::block`]) lies within ±[`BLOCK_LIMIT`].

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};

use crate::our_id::{self, IdKind, IdSource, OurId};
use crate::units::Coord;

/// A rotation matrix entry of 1.0 as stored: entries are integers ×1e9, so a transform round-trips exactly.
pub const ROTATION_ONE: i64 = 1_000_000_000;

/// Largest deviation of a row product from the exact value (×1e18) that still counts as a rotation: 1e-6.
const ROTATION_TOLERANCE: i128 = 1_000_000_000_000;

/// Largest distance of a stored block place from the origin of the block view, per axis: 10 m.
pub const BLOCK_LIMIT: Coord = 10_000 * crate::units::UNITS_PER_MM;

/// `Err(reason)` unless `at` is a place the block view accepts (both axes within ±[`BLOCK_LIMIT`]).
pub fn check_block(at: [Coord; 2]) -> Result<(), String> {
    if at.iter().any(|v| v.unsigned_abs() > BLOCK_LIMIT as u64) {
        return Err(format!("a coordinate is outside ±{BLOCK_LIMIT}"));
    }
    Ok(())
}

/// Placement of a board in the assembly: `p_assembly = rotation · p_board + origin`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transform {
    /// Position of the board's origin, internal units (10 pm), X / Y / Z.
    pub origin: [Coord; 3],
    /// Rotation matrix, row by row, entries ×[`ROTATION_ONE`].
    pub rotation: [[i64; 3]; 3],
}

impl Transform {
    pub const IDENTITY: Transform = Transform {
        origin: [0, 0, 0],
        rotation: [
            [ROTATION_ONE, 0, 0],
            [0, ROTATION_ONE, 0],
            [0, 0, ROTATION_ONE],
        ],
    };

    /// `Err(reason)` unless the matrix is a rotation: entries within ±1.0, rows of length 1 and at right angles
    /// (within 1e-6), not a mirror.
    pub fn check(&self) -> Result<(), String> {
        let r = &self.rotation;
        if r.iter()
            .flatten()
            .any(|v| v.unsigned_abs() > ROTATION_ONE as u64)
        {
            return Err(format!("an entry is outside ±{ROTATION_ONE}"));
        }
        let wide = |row: usize, col: usize| r[row][col] as i128;
        for i in 0..3 {
            for j in i..3 {
                let dot: i128 = (0..3).map(|k| wide(i, k) * wide(j, k)).sum();
                let exact = if i == j {
                    ROTATION_ONE as i128 * ROTATION_ONE as i128
                } else {
                    0
                };
                if (dot - exact).abs() > ROTATION_TOLERANCE {
                    return Err(if i == j {
                        format!("row {} does not have length 1", i + 1)
                    } else {
                        format!("rows {} and {} are not at a right angle", i + 1, j + 1)
                    });
                }
            }
        }
        let det = wide(0, 0) * (wide(1, 1) * wide(2, 2) - wide(1, 2) * wide(2, 1))
            - wide(0, 1) * (wide(1, 0) * wide(2, 2) - wide(1, 2) * wide(2, 0))
            + wide(0, 2) * (wide(1, 0) * wide(2, 1) - wide(1, 1) * wide(2, 0));
        if det <= 0 {
            return Err("the matrix mirrors (determinant is not +1)".to_string());
        }
        Ok(())
    }

    /// The placement turned by `quarters` × 90° about an axis of the assembly that runs through the board's origin
    /// (positive = counter-clockwise seen from the axis' positive end). Exact: rows are moved and negated, no entry
    /// is computed, so four quarter turns give the same matrix again. The origin stays.
    pub fn quarter_turned(&self, axis: Axis, quarters: i32) -> Transform {
        let mut r = self.rotation;
        let neg = |row: [i64; 3]| [-row[0], -row[1], -row[2]];
        for _ in 0..quarters.rem_euclid(4) {
            r = match axis {
                Axis::X => [r[0], neg(r[2]), r[1]],
                Axis::Y => [r[2], r[1], neg(r[0])],
                Axis::Z => [neg(r[1]), r[0], r[2]],
            };
        }
        Transform {
            origin: self.origin,
            rotation: r,
        }
    }

    /// The rotation matrix of three angles in degrees: the board is turned about the assembly's X axis first, then
    /// about Y, then about Z (`rotation = Rz · Ry · Rx`). An angle that is a whole number of quarter turns gives
    /// exact entries (0 and ±1.0); any other entry is rounded to the stored 1e-9. `Err` for an angle that is not
    /// a finite number.
    pub fn rotation_of_angles(degrees: [f64; 3]) -> Result<[[i64; 3]; 3], String> {
        if let Some(k) = degrees.iter().position(|a| !a.is_finite()) {
            return Err(format!(
                "the angle about {} is not a number",
                Axis::ALL[k].as_str()
            ));
        }
        let [(sx, cx), (sy, cy), (sz, cz)] = degrees.map(sin_cos_degrees);
        let m = [
            [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
            [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
            [-sy, cy * sx, cy * cx],
        ];
        Ok(m.map(|row| row.map(|v| (v * ROTATION_ONE as f64).round() as i64)))
    }

    /// The angles in degrees about X, Y and Z whose [`Transform::rotation_of_angles`] is this rotation, each in
    /// (−180, 180], the one about Y in [−90, 90]. A board standing so that the angle about Y is ±90° has no single
    /// answer; the angle about Z is then given as 0. An angle within 1e-6° of a whole quarter turn is given as
    /// that quarter turn.
    pub fn angles(&self) -> [f64; 3] {
        let r = self
            .rotation
            .map(|row| row.map(|v| v as f64 / ROTATION_ONE as f64));
        // cosine of the angle about Y; below 1e-7 the stored 1e-9 entries no longer tell X from Z
        let level = r[2][1].hypot(r[2][2]);
        let (x, y, z) = if level > 1e-7 {
            (
                r[2][1].atan2(r[2][2]),
                (-r[2][0]).atan2(level),
                r[1][0].atan2(r[0][0]),
            )
        } else if r[2][0] < 0.0 {
            (r[0][1].atan2(r[1][1]), std::f64::consts::FRAC_PI_2, 0.0)
        } else {
            ((-r[0][1]).atan2(r[1][1]), -std::f64::consts::FRAC_PI_2, 0.0)
        };
        [x, y, z].map(|a| {
            let d = a.to_degrees();
            let quarter = (d / 90.0).round() * 90.0;
            let d = if (d - quarter).abs() < 1e-6 {
                quarter
            } else {
                d
            };
            if d <= -180.0 {
                180.0
            } else {
                d + 0.0 // −0.0 reads as 0.0
            }
        })
    }

    /// Which side of the board faces up (+Z of the assembly): the bottom side when the board's own +Z points
    /// down, else the top side (a board standing on its edge counts as top up).
    pub fn side_up(&self) -> SideUp {
        if self.rotation[2][2] < 0 {
            SideUp::Bottom
        } else {
            SideUp::Top
        }
    }

    /// Where the point `p` of the board (millimetres, board coordinates) is in the assembly, millimetres.
    pub fn apply_mm(&self, p: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|i| {
            let row = self.rotation[i];
            (0..3)
                .map(|k| row[k] as f64 / ROTATION_ONE as f64 * p[k])
                .sum::<f64>()
                + self.origin[i] as f64 / crate::units::UNITS_PER_MM as f64
        })
    }
}

/// Largest distance of a board's origin from the origin of the assembly the application sets, per axis: 10 m.
pub const PLACEMENT_LIMIT: Coord = 10_000 * crate::units::UNITS_PER_MM;

/// `Err(reason)` unless `origin` is a place the application sets (every axis within ±[`PLACEMENT_LIMIT`]).
pub fn check_origin(origin: [Coord; 3]) -> Result<(), String> {
    if origin
        .iter()
        .any(|v| v.unsigned_abs() > PLACEMENT_LIMIT as u64)
    {
        return Err("it has to be placed within ±10 000 mm of the assembly's origin".to_string());
    }
    Ok(())
}

/// An axis of the assembly's space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    pub const fn as_str(self) -> &'static str {
        match self {
            Axis::X => "X",
            Axis::Y => "Y",
            Axis::Z => "Z",
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }
}

/// Sine and cosine of an angle in degrees; exactly 0 and ±1 at whole quarter turns.
fn sin_cos_degrees(degrees: f64) -> (f64, f64) {
    let turned = degrees.rem_euclid(360.0);
    if turned == 0.0 {
        (0.0, 1.0)
    } else if turned == 90.0 {
        (1.0, 0.0)
    } else if turned == 180.0 {
        (0.0, -1.0)
    } else if turned == 270.0 {
        (-1.0, 0.0)
    } else {
        turned.to_radians().sin_cos()
    }
}

impl Default for Transform {
    fn default() -> Transform {
        Transform::IDENTITY
    }
}

/// Which side of the board faces up in the assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SideUp {
    #[default]
    Top,
    Bottom,
}

impl SideUp {
    pub const fn as_str(self) -> &'static str {
        match self {
            SideUp::Top => "top",
            SideUp::Bottom => "bottom",
        }
    }

    pub fn from_text(text: &str) -> Option<SideUp> {
        match text {
            "top" => Some(SideUp::Top),
            "bottom" => Some(SideUp::Bottom),
            _ => None,
        }
    }
}

/// How two connectors are joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionKind {
    /// Board to board: connector `a` mates connector `b`.
    Direct,
    /// Through a harness: only end `a` is stored here.
    Harness,
}

impl ConnectionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            ConnectionKind::Direct => "direct",
            ConnectionKind::Harness => "harness",
        }
    }

    pub fn from_text(text: &str) -> Option<ConnectionKind> {
        match text {
            "direct" => Some(ConnectionKind::Direct),
            "harness" => Some(ConnectionKind::Harness),
            _ => None,
        }
    }
}

/// One board of the assembly: a reference to a board document of a board project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardEntry {
    id: OurId,
    /// User text, unique in the assembly, e.g. `MB1`.
    pub designator: String,
    /// The board project, relative to the assembly file, `/` separators.
    pub project: String,
    /// The board document inside that project, relative as the project lists it, `/` separators.
    pub board: String,
    pub transform: Transform,
    pub side_up: SideUp,
    /// Where the user put this board's block in the block view ([`crate::assembly_view`]): the top-left corner,
    /// X to the right, Y down, internal units. `None` = never placed – the view gives it an automatic place.
    /// View-only: it says nothing about the board or its placement in space.
    pub block: Option<[Coord; 2]>,
}

impl BoardEntry {
    pub fn id(&self) -> OurId {
        self.id
    }
}

/// A reference to one connector (a component) of a board entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorRef {
    id: OurId,
    board: OurId,
    /// The component's designator on its board when the reference was last resolved.
    pub designator: String,
    /// The board file's own identity of that component, when the file has one (survives a designator change).
    pub source_key: Option<String>,
    pins: Vec<String>,
}

impl ConnectorRef {
    pub fn id(&self) -> OurId {
        self.id
    }

    /// The board entry the connector is on.
    pub fn board(&self) -> OurId {
        self.board
    }

    /// Pin numbers read from the board when the reference was last resolved, in [`pin_order`].
    pub fn pins(&self) -> &[String] {
        &self.pins
    }

    /// Replaces the pin list (any order; stored in [`pin_order`]). A pin named twice or an unusable pin text is
    /// an error and changes nothing.
    pub fn set_pins(&mut self, pins: &[&str]) -> Result<(), AssemblyError> {
        self.pins = canonical_pins(pins).map_err(|fault| fault.at("connectors", None))?;
        Ok(())
    }

    /// What the reference stores about its component.
    pub fn state(&self) -> ConnectorState {
        ConnectorState {
            designator: self.designator.clone(),
            source_key: self.source_key.clone(),
            pins: self.pins.clone(),
        }
    }

    /// Replaces designator, source key and pins together (a reload of the board, undo of it). Everything is
    /// checked first: an unusable text or a pin named twice is an error and changes nothing.
    pub fn set_state(&mut self, state: &ConnectorState) -> Result<(), AssemblyError> {
        let place = |fault: Fault| fault.at("connectors", Some(self.id));
        check_text(&state.designator)
            .map_err(|why| place(Fault::new(ErrorKind::Value, "designator", why)))?;
        if let Some(key) = state.source_key.as_deref() {
            check_text(key)
                .map_err(|why| place(Fault::new(ErrorKind::Value, "source_key", why)))?;
        }
        let pins: Vec<&str> = state.pins.iter().map(String::as_str).collect();
        let pins = canonical_pins(&pins).map_err(place)?;
        self.designator = state.designator.clone();
        self.source_key = state.source_key.clone();
        self.pins = pins;
        Ok(())
    }
}

/// What a connector reference stores about the component it means: read from the board when the reference was
/// made or last resolved ([`crate::assembly_link`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorState {
    pub designator: String,
    pub source_key: Option<String>,
    /// Pin numbers (any order; a reference keeps them in [`pin_order`]).
    pub pins: Vec<String>,
}

/// One connection of the assembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    id: OurId,
    kind: ConnectionKind,
    a: OurId,
    b: Option<OurId>,
    pin_map: Vec<(String, String)>,
}

impl Connection {
    pub fn id(&self) -> OurId {
        self.id
    }

    pub fn kind(&self) -> ConnectionKind {
        self.kind
    }

    /// Connector reference of end A.
    pub fn a(&self) -> OurId {
        self.a
    }

    /// Connector reference of end B: always `Some` for `Direct`, always `None` for `Harness`.
    pub fn b(&self) -> Option<OurId> {
        self.b
    }

    /// Pairs (pin of A, pin of B), ordered by [`pin_order`] of the A pin, then of the B pin.
    pub fn pin_map(&self) -> &[(String, String)] {
        &self.pin_map
    }

    /// Replaces the pin map (any order). A pair named twice or an unusable pin text is an error and changes
    /// nothing. Whether the pins exist on the connectors is not checked here – that is a finding of the assembly
    /// check, not a broken document.
    pub fn set_pin_map(&mut self, pairs: &[(&str, &str)]) -> Result<(), AssemblyError> {
        self.pin_map = canonical_pin_map(pairs).map_err(|fault| fault.at("connections", None))?;
        Ok(())
    }
}

/// What is wrong with an assembly document or its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The text is not the JSON subset the file uses.
    Syntax,
    /// A value has the wrong JSON type (e.g. a number with a fraction where an integer is required).
    Type,
    /// A value of the right type that the format does not allow.
    Value,
    /// A required field is absent.
    Missing,
    /// A field the format does not know.
    UnknownField,
    /// A field written twice in one object.
    DuplicateField,
    /// A text that is not one of our IDs, or an ID of the wrong kind.
    Id,
    /// Two objects with one ID.
    DuplicateId,
    /// A reference to an object that is not in the document.
    UnknownReference,
    /// The object cannot be removed while others refer to it.
    Referenced,
    /// A format version this program cannot read.
    Version,
    /// The file or one of its lists is larger than the reader accepts.
    TooLarge,
}

/// An error of the assembly model or of its reader: which field, where in the file, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssemblyError {
    pub kind: ErrorKind,
    /// Path of the field, e.g. `boards[1].transform.rotation[0][2]`; empty for the document itself.
    pub field: String,
    /// 1-based line of the file; `None` when the error does not come from a file.
    pub line: Option<u32>,
    pub message: String,
}

impl fmt::Display for AssemblyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "line {line}: ")?;
        }
        if !self.field.is_empty() {
            write!(f, "{}: ", self.field)?;
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for AssemblyError {}

/// An invariant an entry breaks, before it is placed (list, index, line) by the caller.
#[derive(Debug)]
pub(crate) struct Fault {
    pub kind: ErrorKind,
    /// Field of the entry (may be nested, e.g. `transform.rotation`); empty for the entry itself.
    pub field: &'static str,
    pub message: String,
}

impl Fault {
    pub(crate) fn new(kind: ErrorKind, field: &'static str, message: impl Into<String>) -> Fault {
        Fault {
            kind,
            field,
            message: message.into(),
        }
    }

    /// The error for an entry of `list` (named by its ID when known), outside a file.
    pub(crate) fn at(self, list: &str, id: Option<OurId>) -> AssemblyError {
        let mut field = match id {
            Some(id) => format!("{list}[{id}]"),
            None => list.to_string(),
        };
        if !self.field.is_empty() {
            if !field.is_empty() {
                field.push('.');
            }
            field.push_str(self.field);
        }
        AssemblyError {
            kind: self.kind,
            field,
            line: None,
            message: self.message,
        }
    }
}

/// The order pin numbers are stored in: runs of digits compare as numbers (`2` before `10`, `A2` before `A10`),
/// everything else byte by byte; texts that differ only in leading zeros are ordered byte by byte.
pub fn pin_order(a: &str, b: &str) -> Ordering {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let run = |s: &[u8], from: usize| {
                let end = from + s[from..].iter().take_while(|c| c.is_ascii_digit()).count();
                let zeros = s[from..end].iter().take_while(|c| **c == b'0').count();
                (from + zeros, end)
            };
            let (xs, xe) = run(x, i);
            let (ys, ye) = run(y, j);
            let by_value = (xe - xs)
                .cmp(&(ye - ys))
                .then_with(|| x[xs..xe].cmp(&y[ys..ye]));
            if by_value != Ordering::Equal {
                return by_value;
            }
            i = xe;
            j = ye;
        } else {
            if x[i] != y[j] {
                return x[i].cmp(&y[j]);
            }
            i += 1;
            j += 1;
        }
    }
    (x.len() - i).cmp(&(y.len() - j)).then_with(|| a.cmp(b))
}

/// `Err(reason)` for a text the file must not hold in a name, designator, pin number or key.
pub(crate) fn check_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Err("must not be empty".to_string());
    }
    if text.chars().any(char::is_control) {
        return Err("must not contain control characters".to_string());
    }
    Ok(())
}

/// `Err(reason)` unless `path` is a relative path with `/` separators.
pub(crate) fn check_path(path: &str) -> Result<(), String> {
    check_text(path)?;
    if path.contains('\\') {
        return Err("must use '/' between folders, not '\\'".to_string());
    }
    if path.split('/').any(str::is_empty) {
        return Err("must be a relative path without empty parts".to_string());
    }
    if path
        .split('/')
        .next()
        .is_some_and(|first| first.contains(':'))
    {
        return Err("must be a relative path (no drive or scheme)".to_string());
    }
    Ok(())
}

/// The checked harness library list, order kept: every path relative with `/`, none twice.
pub(crate) fn harness_library_list(paths: &[&str]) -> Result<Vec<String>, Fault> {
    let mut list: Vec<String> = Vec::with_capacity(paths.len());
    let mut seen = BTreeSet::new();
    for path in paths {
        check_path(path).map_err(|why| {
            Fault::new(
                ErrorKind::Value,
                "harness_libraries",
                format!("a harness library path {why}"),
            )
        })?;
        if !seen.insert(*path) {
            return Err(Fault::new(
                ErrorKind::Value,
                "harness_libraries",
                format!("harness library '{path}' is listed twice"),
            ));
        }
        list.push((*path).to_string());
    }
    Ok(list)
}

/// `path` with `.` dropped and `name/..` folded, without looking at the disk (used only to tell equal paths).
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(part);
                }
            }
            _ => out.push(part),
        }
    }
    out
}

fn canonical_pins(pins: &[&str]) -> Result<Vec<String>, Fault> {
    let mut list: Vec<String> = Vec::with_capacity(pins.len());
    for pin in pins {
        check_text(pin)
            .map_err(|why| Fault::new(ErrorKind::Value, "pins", format!("a pin number {why}")))?;
        list.push((*pin).to_string());
    }
    list.sort_by(|a, b| pin_order(a, b));
    if let Some(pair) = list.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(Fault::new(
            ErrorKind::Value,
            "pins",
            format!("pin '{}' is listed twice", pair[0]),
        ));
    }
    Ok(list)
}

fn canonical_pin_map(pairs: &[(&str, &str)]) -> Result<Vec<(String, String)>, Fault> {
    let mut list: Vec<(String, String)> = Vec::with_capacity(pairs.len());
    for (a, b) in pairs {
        for pin in [a, b] {
            check_text(pin).map_err(|why| {
                Fault::new(ErrorKind::Value, "pin_map", format!("a pin number {why}"))
            })?;
        }
        list.push(((*a).to_string(), (*b).to_string()));
    }
    list.sort_by(|p, q| pin_order(&p.0, &q.0).then_with(|| pin_order(&p.1, &q.1)));
    if let Some(pair) = list.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(Fault::new(
            ErrorKind::Value,
            "pin_map",
            format!("the pair '{}' – '{}' is listed twice", pair[0].0, pair[0].1),
        ));
    }
    Ok(list)
}

/// A multi-board assembly document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assembly {
    id: OurId,
    /// Display name of the assembly.
    pub name: String,
    /// Harness libraries (`.TrHlib`) of this assembly, relative to the assembly file, in the user's order.
    /// Empty = only the libraries of Preferences.
    harness_libraries: Vec<String>,
    boards: BTreeMap<OurId, BoardEntry>,
    connectors: BTreeMap<OurId, ConnectorRef>,
    connections: BTreeMap<OurId, Connection>,
    /// See [`crate::assembly_harness`].
    pub(crate) harnesses: BTreeMap<OurId, crate::assembly_harness::HarnessUse>,
    /// See [`crate::assembly_part`].
    pub(crate) parts: BTreeMap<OurId, crate::assembly_part::PartUse>,
    /// Connector of a mechanical part → its part.
    pub(crate) part_connectors: BTreeMap<OurId, OurId>,
}

impl Assembly {
    /// A new, empty assembly with a freshly minted document ID.
    pub fn new(name: &str, ids: &mut dyn IdSource) -> Result<Assembly, AssemblyError> {
        Assembly::with_id(our_id::mint(IdKind::Assembly, ids), name)
            .map_err(|fault| fault.at("", None))
    }

    /// An empty assembly with a known document ID (the reader's entry).
    pub(crate) fn with_id(id: OurId, name: &str) -> Result<Assembly, Fault> {
        check_text(name).map_err(|why| Fault::new(ErrorKind::Value, "name", why))?;
        Ok(Assembly {
            id,
            name: name.to_string(),
            harness_libraries: Vec::new(),
            boards: BTreeMap::new(),
            connectors: BTreeMap::new(),
            connections: BTreeMap::new(),
            harnesses: BTreeMap::new(),
            parts: BTreeMap::new(),
            part_connectors: BTreeMap::new(),
        })
    }

    /// The document's own ID (`asm_…`).
    pub fn id(&self) -> OurId {
        self.id
    }

    /// The assembly's own harness libraries, relative to the assembly file, in the user's order.
    pub fn harness_libraries(&self) -> &[String] {
        &self.harness_libraries
    }

    /// Replaces the assembly's harness library list (order kept as given). Refused – nothing changed – when a
    /// path is not relative, uses `\`, or is listed twice.
    pub fn set_harness_libraries(&mut self, paths: &[&str]) -> Result<(), AssemblyError> {
        let list = harness_library_list(paths).map_err(|fault| fault.at("", None))?;
        self.harness_libraries = list;
        Ok(())
    }

    /// The reader's entry for a list already checked by [`harness_library_list`].
    pub(crate) fn put_harness_libraries(&mut self, list: Vec<String>) {
        self.harness_libraries = list;
    }

    /// The harness libraries the lookups of this assembly use, in lookup order: the assembly's own list first
    /// (resolved against `assembly_dir`, the folder of the `.TrMbd` file), then the Preferences list. A
    /// Preferences entry that names a file already listed by the assembly is left out, so every file is read once.
    pub fn harness_libraries_in_use(
        &self,
        assembly_dir: &Path,
        preferences: &[String],
    ) -> Vec<String> {
        let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
        let mut out = Vec::new();
        let own = self.harness_libraries.iter().map(|rel| {
            let mut full = assembly_dir.to_path_buf();
            for part in rel.split('/') {
                full.push(part);
            }
            full
        });
        let prefs = preferences.iter().map(PathBuf::from);
        for path in own.chain(prefs) {
            if seen.insert(lexical(&path)) {
                out.push(path.to_string_lossy().to_string());
            }
        }
        out
    }

    /// Board entries in ID order.
    pub fn boards(&self) -> impl Iterator<Item = &BoardEntry> {
        self.boards.values()
    }

    pub fn board(&self, id: OurId) -> Option<&BoardEntry> {
        self.boards.get(&id)
    }

    /// For edits of the plain fields; [`Assembly::validate`] tells whether the result is still a valid document.
    pub fn board_mut(&mut self, id: OurId) -> Option<&mut BoardEntry> {
        self.boards.get_mut(&id)
    }

    /// Connector references in ID order.
    pub fn connectors(&self) -> impl Iterator<Item = &ConnectorRef> {
        self.connectors.values()
    }

    pub fn connector(&self, id: OurId) -> Option<&ConnectorRef> {
        self.connectors.get(&id)
    }

    pub fn connector_mut(&mut self, id: OurId) -> Option<&mut ConnectorRef> {
        self.connectors.get_mut(&id)
    }

    /// Connections in ID order.
    pub fn connections(&self) -> impl Iterator<Item = &Connection> {
        self.connections.values()
    }

    pub fn connection(&self, id: OurId) -> Option<&Connection> {
        self.connections.get(&id)
    }

    pub fn connection_mut(&mut self, id: OurId) -> Option<&mut Connection> {
        self.connections.get_mut(&id)
    }

    /// The designator a new board entry gets: `MB<n>` with the smallest free n ≥ 1.
    pub fn next_board_designator(&self) -> String {
        let used: BTreeSet<&str> = self
            .boards
            .values()
            .map(|b| b.designator.as_str())
            .collect();
        (1u64..)
            .map(|n| format!("MB{n}"))
            .find(|name| !used.contains(name.as_str()))
            .unwrap_or_default()
    }

    /// Adds a board entry with a new ID, the next free designator, the identity transform and the top side up.
    pub fn add_board(
        &mut self,
        ids: &mut dyn IdSource,
        project: &str,
        board: &str,
    ) -> Result<OurId, AssemblyError> {
        let entry = BoardEntry {
            id: our_id::mint(IdKind::Board, ids),
            designator: self.next_board_designator(),
            project: project.to_string(),
            board: board.to_string(),
            transform: Transform::IDENTITY,
            side_up: SideUp::Top,
            block: None,
        };
        let id = entry.id;
        self.restore_board(entry)?;
        Ok(id)
    }

    /// Takes a board entry out. Refused while a connector reference names it.
    pub fn remove_board(&mut self, id: OurId) -> Result<BoardEntry, AssemblyError> {
        let users: Vec<&str> = self
            .connectors
            .values()
            .filter(|c| c.board == id)
            .map(|c| c.designator.as_str())
            .collect();
        if !users.is_empty() {
            return Err(Fault::new(
                ErrorKind::Referenced,
                "",
                format!("connector references still use it: {}", users.join(", ")),
            )
            .at("boards", Some(id)));
        }
        self.boards.remove(&id).ok_or_else(|| {
            Fault::new(ErrorKind::UnknownReference, "", "no such board entry")
                .at("boards", Some(id))
        })
    }

    /// Puts back an entry taken out by [`Assembly::remove_board`] – the same object with the same ID (undo).
    pub fn restore_board(&mut self, entry: BoardEntry) -> Result<(), AssemblyError> {
        let id = entry.id;
        self.insert_board(entry)
            .map_err(|fault| fault.at("boards", Some(id)))
    }

    /// Adds a reference to the connector `designator` of the board entry `board`.
    pub fn add_connector(
        &mut self,
        ids: &mut dyn IdSource,
        board: OurId,
        designator: &str,
        source_key: Option<&str>,
        pins: &[&str],
    ) -> Result<OurId, AssemblyError> {
        let entry = ConnectorRef::build(
            our_id::mint(IdKind::Connector, ids),
            board,
            designator,
            source_key,
            pins,
        )
        .map_err(|fault| fault.at("connectors", None))?;
        let id = entry.id;
        self.restore_connector(entry)?;
        Ok(id)
    }

    /// Takes a connector reference out. Refused while a connection names it or a harness is plugged into it.
    pub fn remove_connector(&mut self, id: OurId) -> Result<ConnectorRef, AssemblyError> {
        let users = self
            .connections
            .values()
            .filter(|c| c.a == id || c.b == Some(id))
            .count();
        if users > 0 {
            return Err(Fault::new(
                ErrorKind::Referenced,
                "",
                format!("{users} connection(s) still use it"),
            )
            .at("connectors", Some(id)));
        }
        if let Some(h) = self
            .harnesses
            .values()
            .find(|h| h.ends().values().any(|c| *c == id))
        {
            return Err(Fault::new(
                ErrorKind::Referenced,
                "",
                format!("harness {} is plugged into it", h.designator),
            )
            .at("connectors", Some(id)));
        }
        self.connectors.remove(&id).ok_or_else(|| {
            Fault::new(
                ErrorKind::UnknownReference,
                "",
                "no such connector reference",
            )
            .at("connectors", Some(id))
        })
    }

    /// Puts back an entry taken out by [`Assembly::remove_connector`] (undo).
    pub fn restore_connector(&mut self, entry: ConnectorRef) -> Result<(), AssemblyError> {
        let id = entry.id;
        self.insert_connector(entry)
            .map_err(|fault| fault.at("connectors", Some(id)))
    }

    /// Joins two connectors board to board. The pin map starts 1:1: every pin number both connectors have is
    /// paired with itself.
    pub fn connect_direct(
        &mut self,
        ids: &mut dyn IdSource,
        a: OurId,
        b: OurId,
    ) -> Result<OurId, AssemblyError> {
        let shared: Vec<(&str, &str)> = match (self.connectors.get(&a), self.connectors.get(&b)) {
            (Some(ca), Some(cb)) => ca
                .pins
                .iter()
                .filter(|pin| cb.pins.contains(pin))
                .map(|pin| (pin.as_str(), pin.as_str()))
                .collect(),
            _ => Vec::new(),
        };
        let entry = Connection::build(
            our_id::mint(IdKind::Connection, ids),
            ConnectionKind::Direct,
            a,
            Some(b),
            &shared,
        )
        .map_err(|fault| fault.at("connections", None))?;
        let id = entry.id;
        self.restore_connection(entry)?;
        Ok(id)
    }

    /// Marks connector `a` as joined through a harness (the harness end is added by the harness project).
    pub fn connect_harness(
        &mut self,
        ids: &mut dyn IdSource,
        a: OurId,
    ) -> Result<OurId, AssemblyError> {
        let entry = Connection::build(
            our_id::mint(IdKind::Connection, ids),
            ConnectionKind::Harness,
            a,
            None,
            &[],
        )
        .map_err(|fault| fault.at("connections", None))?;
        let id = entry.id;
        self.restore_connection(entry)?;
        Ok(id)
    }

    pub fn remove_connection(&mut self, id: OurId) -> Result<Connection, AssemblyError> {
        self.connections.remove(&id).ok_or_else(|| {
            Fault::new(ErrorKind::UnknownReference, "", "no such connection")
                .at("connections", Some(id))
        })
    }

    /// Puts back an entry taken out by [`Assembly::remove_connection`] (undo).
    pub fn restore_connection(&mut self, entry: Connection) -> Result<(), AssemblyError> {
        let id = entry.id;
        self.insert_connection(entry)
            .map_err(|fault| fault.at("connections", Some(id)))
    }

    /// Checks every invariant of the document (module text). `Ok` means [`Assembly::to_text`] will succeed.
    pub fn validate(&self) -> Result<(), AssemblyError> {
        check_text(&self.name)
            .map_err(|why| Fault::new(ErrorKind::Value, "name", why).at("", None))?;
        let own: Vec<&str> = self.harness_libraries.iter().map(String::as_str).collect();
        harness_library_list(&own).map_err(|fault| fault.at("", None))?;
        let mut designators = BTreeSet::new();
        for entry in self.boards.values() {
            let place = |fault: Fault| fault.at("boards", Some(entry.id));
            entry
                .value_fault()
                .map_or(Ok(()), |fault| Err(place(fault)))?;
            if !designators.insert(entry.designator.as_str()) {
                return Err(place(duplicate_designator(&entry.designator)));
            }
        }
        for entry in self.connectors.values() {
            self.connector_fault(entry)
                .map_or(Ok(()), |fault| Err(fault.at("connectors", Some(entry.id))))?;
        }
        for entry in self.connections.values() {
            self.connection_fault(entry)
                .map_or(Ok(()), |fault| Err(fault.at("connections", Some(entry.id))))?;
        }
        self.validate_harnesses()?;
        self.validate_parts()
    }

    /// Adds a board entry whose designator the caller already knows to be free (the reader keeps its own set).
    pub(crate) fn insert_board_unique(&mut self, entry: BoardEntry) -> Result<(), Fault> {
        if let Some(fault) = entry.value_fault() {
            return Err(fault);
        }
        if self.boards.contains_key(&entry.id) {
            return Err(duplicate_id(entry.id));
        }
        self.boards.insert(entry.id, entry);
        Ok(())
    }

    fn insert_board(&mut self, entry: BoardEntry) -> Result<(), Fault> {
        if self
            .boards
            .values()
            .any(|other| other.designator == entry.designator)
        {
            return Err(duplicate_designator(&entry.designator));
        }
        self.insert_board_unique(entry)
    }

    pub(crate) fn insert_connector(&mut self, entry: ConnectorRef) -> Result<(), Fault> {
        if let Some(fault) = self.connector_fault(&entry) {
            return Err(fault);
        }
        if self.connectors.contains_key(&entry.id) {
            return Err(duplicate_id(entry.id));
        }
        self.connectors.insert(entry.id, entry);
        Ok(())
    }

    pub(crate) fn insert_connection(&mut self, entry: Connection) -> Result<(), Fault> {
        if let Some(fault) = self.connection_fault(&entry) {
            return Err(fault);
        }
        if self.connections.contains_key(&entry.id) {
            return Err(duplicate_id(entry.id));
        }
        self.connections.insert(entry.id, entry);
        Ok(())
    }

    fn connector_fault(&self, entry: &ConnectorRef) -> Option<Fault> {
        if !self.boards.contains_key(&entry.board) {
            return Some(Fault::new(
                ErrorKind::UnknownReference,
                "board",
                format!("no board entry {} in this assembly", entry.board),
            ));
        }
        if let Err(why) = check_text(&entry.designator) {
            return Some(Fault::new(ErrorKind::Value, "designator", why));
        }
        if let Some(Err(why)) = entry.source_key.as_deref().map(check_text) {
            return Some(Fault::new(ErrorKind::Value, "source_key", why));
        }
        None
    }

    fn connection_fault(&self, entry: &Connection) -> Option<Fault> {
        let missing = |field: &'static str, id: OurId| {
            Fault::new(
                ErrorKind::UnknownReference,
                field,
                format!("no connector reference {id} in this assembly"),
            )
        };
        if !self.connectors.contains_key(&entry.a) {
            return Some(missing("a", entry.a));
        }
        match (entry.kind, entry.b) {
            (ConnectionKind::Direct, None) => Some(Fault::new(
                ErrorKind::Value,
                "b",
                "a direct connection needs a second connector",
            )),
            (ConnectionKind::Direct, Some(b)) if b == entry.a => Some(Fault::new(
                ErrorKind::Value,
                "b",
                "a connector cannot be connected to itself",
            )),
            (ConnectionKind::Direct, Some(b)) if !self.connectors.contains_key(&b) => {
                Some(missing("b", b))
            }
            (ConnectionKind::Harness, Some(_)) => Some(Fault::new(
                ErrorKind::Value,
                "b",
                "a harness connection stores only end a in this format version",
            )),
            _ => None,
        }
    }
}

fn duplicate_id(id: OurId) -> Fault {
    Fault::new(ErrorKind::DuplicateId, "id", format!("{id} is used twice"))
}

fn duplicate_designator(designator: &str) -> Fault {
    Fault::new(
        ErrorKind::Value,
        "designator",
        format!("board designator '{designator}' is used twice"),
    )
}

impl BoardEntry {
    /// An entry as a file states it (the reader's entry; IDs come from [`our_id::parse_kind`]).
    pub(crate) fn build(
        id: OurId,
        designator: &str,
        project: &str,
        board: &str,
        transform: Transform,
        side_up: SideUp,
        block: Option<[Coord; 2]>,
    ) -> BoardEntry {
        BoardEntry {
            id,
            designator: designator.to_string(),
            project: project.to_string(),
            board: board.to_string(),
            transform,
            side_up,
            block,
        }
    }

    /// What is wrong with the entry on its own (not looking at other entries).
    fn value_fault(&self) -> Option<Fault> {
        if self.id.kind() != IdKind::Board {
            return Some(Fault::new(ErrorKind::Id, "id", "not a board entry ID"));
        }
        if let Err(why) = check_text(&self.designator) {
            return Some(Fault::new(ErrorKind::Value, "designator", why));
        }
        if let Err(why) = check_path(&self.project) {
            return Some(Fault::new(ErrorKind::Value, "project", why));
        }
        if let Err(why) = check_path(&self.board) {
            return Some(Fault::new(ErrorKind::Value, "board", why));
        }
        if let Err(why) = self.transform.check() {
            return Some(Fault::new(ErrorKind::Value, "transform.rotation", why));
        }
        if let Some(Err(why)) = self.block.map(check_block) {
            return Some(Fault::new(ErrorKind::Value, "block", why));
        }
        None
    }
}

impl ConnectorRef {
    pub(crate) fn build(
        id: OurId,
        board: OurId,
        designator: &str,
        source_key: Option<&str>,
        pins: &[&str],
    ) -> Result<ConnectorRef, Fault> {
        if id.kind() != IdKind::Connector {
            return Err(Fault::new(
                ErrorKind::Id,
                "id",
                "not a connector reference ID",
            ));
        }
        Ok(ConnectorRef {
            id,
            board,
            designator: designator.to_string(),
            source_key: source_key.map(str::to_string),
            pins: canonical_pins(pins)?,
        })
    }
}

impl Connection {
    pub(crate) fn build(
        id: OurId,
        kind: ConnectionKind,
        a: OurId,
        b: Option<OurId>,
        pin_map: &[(&str, &str)],
    ) -> Result<Connection, Fault> {
        if id.kind() != IdKind::Connection {
            return Err(Fault::new(ErrorKind::Id, "id", "not a connection ID"));
        }
        Ok(Connection {
            id,
            kind,
            a,
            b,
            pin_map: canonical_pin_map(pin_map)?,
        })
    }
}
