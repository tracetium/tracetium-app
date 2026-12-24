//! Excellon / XNC drill file reader (header `M48 … %`, tools `T<n>C<d>`, hits, `G85` slots and routed slots
//! `G00 … M15 G01 … M16`), with the X2 attributes the XNC format carries in comments (`; #@! TF.FileFunction,…`,
//! `; #@! TA.AperFunction,…`).

use std::collections::BTreeMap;

use crate::{coordinate, length, unescape, Notes, MAX_DIGITS};
use tr_model::{units, Coord, Point};

#[derive(Debug, Clone, PartialEq)]
pub struct DrillTool {
    /// `None` = the file selects the tool but states no usable diameter for it (e.g. its header is missing).
    pub diameter: Option<Coord>,
    /// `TA.AperFunction` comment before the tool (e.g. "Plated,PTH,ViaDrill").
    pub function: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DrillHit {
    Drill { tool: u32, at: Point },
    Slot { tool: u32, a: Point, b: Point },
}

impl DrillHit {
    pub fn tool(&self) -> u32 {
        match self {
            DrillHit::Drill { tool, .. } | DrillHit::Slot { tool, .. } => *tool,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrillFile {
    /// `TF.FileFunction` fields joined by `,` (e.g. "Plated,1,4,PTH").
    pub file_function: Option<String>,
    /// `;TYPE=PLATED` / `;TYPE=NON_PLATED` comment, when the file states only one of the two.
    pub header_plated: Option<bool>,
    /// Every tool the file defines or drills with: each hit's tool is in here.
    pub tools: BTreeMap<u32, DrillTool>,
    pub hits: Vec<DrillHit>,
    pub notes: Notes,
}

impl DrillFile {
    /// Plated (`Some(true)`), non-plated (`Some(false)`) or unknown, from the file function alone
    /// (see also [`DrillFile::header_plated`]).
    pub fn plated(&self) -> Option<bool> {
        let f = self.file_function.as_deref()?;
        if f.starts_with("NonPlated") {
            Some(false)
        } else if f.starts_with("Plated") {
            Some(true)
        } else {
            None
        }
    }
    /// 1-based copper span `(from, to)` of the file function.
    pub fn span(&self) -> Option<(u8, u8)> {
        let f: Vec<&str> = self.file_function.as_deref()?.split(',').collect();
        Some((f.get(1)?.parse().ok()?, f.get(2)?.parse().ok()?))
    }
}

/// Units and number format in force, and what of them the file has stated.
struct Fmt {
    unit: Coord,
    int: u32,
    dec: u32,
    /// leading zeros present (`LZ`) = trailing zeros omitted
    lz: bool,
    units_stated: bool,
    /// the number of digits is stated (`;FILE_FORMAT=4:4`, `000.000`)
    digits_stated: bool,
    /// the digits come from a format comment, which a later unit statement does not take back
    digits_of_file: bool,
    /// which zeros are left out is stated (`LZ` / `TZ`)
    zeros_stated: bool,
    /// a number was read whose value depends on something not stated
    guessed: bool,
    /// coordinates count from the previous position (G91, ICI)
    incremental: bool,
    /// the file moved its zero point (G92, G93): later coordinates are not those of the board
    zero_moved: bool,
}

/// The coordinates of a statement.
enum Xy {
    /// It has neither X nor Y.
    Absent,
    /// A number is unreadable or out of range, an omitted axis has no known previous value, or the coordinates are
    /// not absolute ones.
    Bad,
    At(Point),
}

impl Fmt {
    fn metric(&self) -> bool {
        self.unit == units::UNITS_PER_MM
    }

    fn set_units(&mut self, metric: bool) {
        self.unit = if metric {
            units::UNITS_PER_MM
        } else {
            units::UNITS_PER_INCH
        };
        self.units_stated = true;
        if !self.digits_stated {
            (self.int, self.dec) = if metric { (3, 3) } else { (2, 4) };
        }
    }

    /// The digits before and after the decimal point, from a comment: `FILE_FORMAT=4:4` or `FORMAT={3:3/ …}`.
    fn format_comment(&mut self, c: &str) {
        let Some(v) = c
            .strip_prefix("FILE_FORMAT=")
            .or_else(|| c.strip_prefix("FORMAT={"))
        else {
            return;
        };
        let v = v.split('/').next().unwrap_or(v);
        let digits = |s: &str| -> Option<u32> {
            let n = s.trim().parse().ok()?;
            (n as usize <= MAX_DIGITS).then_some(n)
        };
        if let Some((Some(a), Some(b))) = v.split_once(':').map(|(a, b)| (digits(a), digits(b))) {
            if a + b > 0 {
                (self.int, self.dec) = (a, b);
                (self.digits_stated, self.digits_of_file) = (true, true);
            }
        }
    }

    /// `METRIC` / `INCH` with its options (`LZ` / `TZ`, a digit pattern such as `000.000`).
    fn unit_statement(&mut self, l: &str) {
        self.digits_stated = self.digits_of_file;
        self.set_units(l.starts_with("METRIC"));
        for p in l.split(',').skip(1).map(str::trim) {
            match p {
                "LZ" | "TZ" => {
                    self.lz = p == "LZ";
                    self.zeros_stated = true;
                }
                _ => {
                    let Some((a, b)) = p.split_once('.') else {
                        continue;
                    };
                    let zeros = |s: &str| s.len() <= MAX_DIGITS && s.bytes().all(|c| c == b'0');
                    if zeros(a) && zeros(b) {
                        (self.int, self.dec) = (a.len() as u32, b.len() as u32);
                        self.digits_stated = true;
                    }
                }
            }
        }
    }

    /// Does the value of `num` depend on a format the file has not stated? A decimal point or zero never does, and
    /// a number with all its digits has no zeros left out.
    fn is_guess(&self, num: &str) -> bool {
        let digits = num.bytes().filter(u8::is_ascii_digit).count();
        let full = digits == (self.int + self.dec) as usize;
        !num.contains('.')
            && num.bytes().any(|b| matches!(b, b'1'..=b'9'))
            && !(self.digits_stated && (self.zeros_stated || full))
    }

    /// X / Y of a statement (modal: a missing axis keeps the previous value).
    fn xy(&mut self, l: &str, prev: Option<Point>) -> Xy {
        let mut guessed = false;
        let mut axis = |name: char, prev: Option<Coord>| -> Option<Coord> {
            let Some(i) = l.find(name) else {
                return prev;
            };
            let r = &l[i + 1..];
            let end = r
                .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
                .unwrap_or(r.len());
            let num = &r[..end];
            let v = coordinate(num, self.int, self.dec, self.lz, self.unit)?;
            guessed |= self.is_guess(num);
            Some(v)
        };
        if !l.contains(['X', 'Y']) {
            return Xy::Absent;
        }
        if self.incremental || self.zero_moved {
            return Xy::Bad;
        }
        let xy = (axis('X', prev.map(|p| p.x)), axis('Y', prev.map(|p| p.y)));
        self.guessed |= guessed;
        match xy {
            (Some(x), Some(y)) => Xy::At(Point::new(x, y)),
            _ => Xy::Bad,
        }
    }

    /// `T<n>C<d>` with other parameters between: tool number and diameter (`None` = no usable diameter).
    fn tool_definition(&self, t: &str) -> Option<(u32, Option<Coord>)> {
        let c = t.find('C')?;
        let digits = |s: &str, dot: bool| -> String {
            s.chars()
                .take_while(|c| c.is_ascii_digit() || (dot && *c == '.'))
                .collect()
        };
        let n = digits(t, false).parse().ok()?;
        let d = digits(&t[c + 1..], true).parse().ok()?;
        Some((n, length(d, self.unit).filter(|d| *d > 0)))
    }
}

/// Tools without a diameter that get a note of their own; the rest share one.
const TOOL_NOTES: usize = 50;

/// Read an Excellon drill file. A file without a header (or without units / number format) is read as inch, 2.4,
/// trailing zeros kept, and a note says so; so does a file whose numbers need a digit count or a zero mode it does not
/// state. Hits after a switch to incremental coordinates or a moved zero point are left out with a note; hits of a tool without a diameter are kept ([`DrillTool::diameter`]).
pub fn read_excellon(bytes: &[u8]) -> DrillFile {
    const INCREMENTAL: &str = "incremental drill coordinates (G91 / ICI) are not read";
    const BAD: &str =
        "drill coordinates missing, unreadable, not absolute or beyond 10 m (not read)";
    let text = String::from_utf8_lossy(bytes);
    let mut f = DrillFile::default();
    let mut fmt = Fmt {
        unit: units::UNITS_PER_INCH,
        int: 2,
        dec: 4,
        lz: false,
        units_stated: false,
        digits_stated: false,
        digits_of_file: false,
        zeros_stated: false,
        guessed: false,
        incremental: false,
        zero_moved: false,
    };
    let (mut plated, mut non_plated) = (false, false);
    let mut header = false;
    let mut pending_fn: Option<String> = None;
    let mut tool: Option<u32> = None;
    // positions: `None` after an unreadable coordinate
    let mut cur = Some(Point::ORIGIN);
    let mut route_start: Option<Point> = None;
    let mut routing = false;
    let mut route_at = Some(Point::ORIGIN);

    for raw in text.lines() {
        let l = raw.trim();
        if l.is_empty() {
            continue;
        }
        if let Some(c) = l.strip_prefix(';') {
            let c = c.trim();
            if let Some(a) = c.strip_prefix("#@!") {
                let a = a.trim();
                if let Some(v) = a.strip_prefix("TF.FileFunction,") {
                    f.file_function = Some(unescape(v));
                } else if let Some(v) = a.strip_prefix("TA.AperFunction,") {
                    pending_fn = Some(unescape(v));
                }
            } else if let Some(v) = c.strip_prefix("TYPE=") {
                plated |= v.trim() == "PLATED";
                non_plated |= v.trim() == "NON_PLATED";
            } else {
                fmt.format_comment(c);
            }
            continue;
        }
        if l == "M48" {
            header = true;
            continue;
        }
        if l.starts_with("METRIC") || l.starts_with("INCH") {
            fmt.unit_statement(l);
            continue;
        }
        if l == "M71" || l == "M72" {
            fmt.set_units(l == "M71");
            continue;
        }
        if l.starts_with("ICI") {
            fmt.incremental = !l.ends_with("OFF");
            if fmt.incremental {
                f.notes.add(INCREMENTAL);
            }
            continue;
        }
        if header {
            if l == "%" || l == "M95" {
                header = false;
                continue;
            }
            if let Some((n, diameter)) = l.strip_prefix('T').and_then(|t| fmt.tool_definition(t)) {
                let function = pending_fn.take();
                f.tools.insert(n, DrillTool { diameter, function });
            }
            // FMAT, VER … carry nothing the reader needs
            continue;
        }
        // body
        if l == "M30" || l == "M00" {
            break;
        }
        if l == "%" {
            continue;
        }
        if let Some(t) = l.strip_prefix('T') {
            if t.chars().all(|c| c.is_ascii_digit()) {
                match t.parse::<u32>() {
                    Ok(n) => tool = (n != 0).then_some(n),
                    Err(_) => {
                        tool = None;
                        f.notes.add("tool number not readable");
                    }
                }
            } else if let Some((n, diameter)) = fmt.tool_definition(t) {
                // a tool definition in the body (older files)
                let function = pending_fn.take();
                f.tools.insert(n, DrillTool { diameter, function });
                tool = Some(n);
            }
            continue;
        }
        if l == "G05" || l == "G90" || l == "M17" {
            routing = false;
            fmt.incremental &= l != "G90";
            continue;
        }
        if l == "G91" {
            fmt.incremental = true;
            f.notes.add(INCREMENTAL);
            continue;
        }
        if let Some(rest) = l.strip_prefix("G92").or_else(|| l.strip_prefix("G93")) {
            // zero set to where it already is changes nothing
            let same = matches!(fmt.xy(rest, Some(Point::ORIGIN)), Xy::At(Point::ORIGIN));
            if !same {
                fmt.zero_moved = true;
                f.notes.add("moved zero point (G92 / G93) is not read");
            }
            continue;
        }
        if l == "M15" {
            routing = true;
            route_start = route_at;
            continue;
        }
        if l == "M16" {
            routing = false;
            route_start = None;
            continue;
        }
        if let Some(rest) = l.strip_prefix("G00") {
            match fmt.xy(rest, cur) {
                Xy::Absent => {}
                Xy::Bad => {
                    f.notes.add(BAD);
                    (route_at, cur) = (None, None);
                }
                Xy::At(p) => (route_at, cur) = (Some(p), Some(p)),
            }
            continue;
        }
        if let Some(rest) = l.strip_prefix("G01") {
            let to = match fmt.xy(rest, route_at) {
                Xy::Absent => continue,
                Xy::Bad => {
                    f.notes.add(BAD);
                    None
                }
                Xy::At(p) => Some(p),
            };
            if routing {
                match (tool, route_start, to) {
                    (Some(tool), Some(a), Some(b)) => f.hits.push(DrillHit::Slot { tool, a, b }),
                    (_, _, None) => {}
                    _ => f.notes.add("routed slot without a tool or a start point"),
                }
                route_start = to;
            }
            (route_at, cur) = (to, to);
            continue;
        }
        if l.starts_with("G02") || l.starts_with("G03") {
            f.notes.add("routed arcs (G02 / G03) are not read");
            continue;
        }
        if let Some(i) = l.find("G85") {
            let a = match fmt.xy(&l[..i], cur) {
                Xy::At(p) => Some(p),
                _ => None,
            };
            let b = match fmt.xy(&l[i + 3..], a) {
                Xy::At(p) => Some(p),
                _ => None,
            };
            match (tool, a, b) {
                (Some(tool), Some(a), Some(b)) => f.hits.push(DrillHit::Slot { tool, a, b }),
                _ => f.notes.add("slot (G85) without a tool or coordinates"),
            }
            cur = b;
            continue;
        }
        if l.contains(['X', 'Y']) && !is_plain_hit(l) {
            // repeats (R3X2.0), pattern offsets (M02X…), codes joined with a position: the tool ends up elsewhere
            f.notes
                .add("drill statement with other codes beside its coordinates is not read");
            (cur, route_at) = (None, None);
            continue;
        }
        match fmt.xy(l, cur) {
            Xy::At(at) => {
                match tool {
                    Some(tool) => f.hits.push(DrillHit::Drill { tool, at }),
                    None => f.notes.add("hit without a selected tool"),
                }
                cur = Some(at);
            }
            Xy::Bad => {
                f.notes.add(BAD);
                cur = None;
            }
            Xy::Absent => {
                if !(l.starts_with('G') || l.starts_with('M')) {
                    f.notes.add("drill statement not read");
                }
            }
        }
    }
    if fmt.guessed || (!fmt.units_stated && !(f.hits.is_empty() && f.tools.is_empty())) {
        f.notes.add(format!(
            "units / format assumed ({}, {}.{} {})",
            if fmt.metric() { "mm" } else { "inch" },
            fmt.int,
            fmt.dec,
            if fmt.lz { "LZ" } else { "TZ" }
        ));
    }
    if plated && non_plated {
        f.notes
            .add("plated and non-plated tools in one file are not told apart");
    } else if plated || non_plated {
        f.header_plated = Some(plated);
    }
    note_unknown_tools(&mut f);
    f
}

/// Only X / Y with their numbers.
fn is_plain_hit(l: &str) -> bool {
    l.chars()
        .all(|c| c.is_ascii_digit() || matches!(c, 'X' | 'Y' | '.' | '-' | '+' | ' '))
}

/// Put every tool a hit uses into the tool table and note the tools without a diameter, one note each.
fn note_unknown_tools(f: &mut DrillFile) {
    let mut unknown: BTreeMap<u32, usize> = BTreeMap::new();
    for h in &f.hits {
        let t = f.tools.entry(h.tool()).or_insert(DrillTool {
            diameter: None,
            function: None,
        });
        if t.diameter.is_none() {
            *unknown.entry(h.tool()).or_default() += 1;
        }
    }
    let hits = |n: usize| if n == 1 { "hit" } else { "hits" };
    for (t, n) in unknown.iter().take(TOOL_NOTES) {
        f.notes
            .add(format!("tool T{t} diameter unknown ({n} {})", hits(*n)));
    }
    if unknown.len() > TOOL_NOTES {
        let n: usize = unknown.values().skip(TOOL_NOTES).sum();
        f.notes.add(format!(
            "{} more tools with an unknown diameter ({n} {})",
            unknown.len() - TOOL_NOTES,
            hits(n)
        ));
    }
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn integer_formats() {
        // inch, leading zeros kept (trailing omitted), 2.4: X015 → 01.5000
        let d = b"M48\nINCH,LZ\nT1C0.0236\n%\nT1\nX015Y-0025\nM30\n";
        let f = read_excellon(d);
        assert_eq!(
            f.hits,
            vec![DrillHit::Drill {
                tool: 1,
                at: Point::new(units::inch(1.5), units::inch(-0.25))
            }]
        );
        // metric, trailing zeros kept (leading omitted), 3.3: X1500 → 1.500 mm
        let d = b"M48\nMETRIC,TZ\nT01C0.30\n%\nT01\nX1500Y250\nY500\nM30\n";
        let f = read_excellon(d);
        assert_eq!(f.hits.len(), 2);
        assert_eq!(
            f.hits[1],
            DrillHit::Drill {
                tool: 1,
                at: Point::new(units::mm(1.5), units::mm(0.5))
            }
        );
        assert_eq!(f.tools[&1].diameter, Some(units::mm(0.3)));
        // the file says which zeros it keeps, not how many digits its numbers have
        assert_eq!(f.notes.lines(), ["units / format assumed (mm, 3.3 TZ)"]);
    }

    #[test]
    fn the_stated_digits_set_the_scale() {
        let one = |head: &str, hit: &str| {
            let f = read_excellon(format!("M48\n{head}\nT1C0.3\n%\nT1\n{hit}\nM30\n").as_bytes());
            assert_eq!(f.hits.len(), 1, "{head}");
            let DrillHit::Drill { at, .. } = f.hits[0] else {
                panic!("{head}: not a hole");
            };
            (at, f.notes.lines().join("|"))
        };
        let none = String::new;
        let mm = (Point::mm(12.0, 34.5), none());
        assert_eq!(one(";FILE_FORMAT=4:4\nMETRIC,LZ", "X0012Y00345"), mm);
        assert_eq!(one("METRIC,LZ\n;FILE_FORMAT=4:4", "X0012Y00345"), mm);
        assert_eq!(one("METRIC,LZ,0000.0000", "X0012Y00345"), mm);
        assert_eq!(
            one(
                "; FORMAT={4:4/ absolute / metric / x}\nMETRIC,TZ",
                "X120000Y345000"
            ),
            mm
        );
        let inch = Point::new(units::inch(1.2), units::inch(1.0));
        assert_eq!(
            one(";FILE_FORMAT=2:5\nINCH,TZ", "X120000Y100000"),
            (inch, none())
        );
        // digits not stated: read with the usual ones, and said so
        let assumed = "units / format assumed (mm, 3.3 LZ)".to_string();
        assert_eq!(
            one("METRIC,LZ", "X0012Y0345"),
            (Point::mm(1.2, 34.5), assumed.clone())
        );
        for no_digits in ["-:-", "a:b", "99:4", "0:0", "4", "4:4:4", "-1:4"] {
            let head = format!(";FILE_FORMAT={no_digits}\nMETRIC,LZ");
            assert_eq!(one(&head, "X0012Y0").1, assumed, "{no_digits}");
        }
        // zero mode not stated: only a number with left out zeros needs it
        let f44 = ";FILE_FORMAT=4:4\nMETRIC";
        assert_eq!(one(f44, "X00120000Y00345000"), mm);
        assert_eq!(
            one(f44, "X120000Y0").1,
            "units / format assumed (mm, 4.4 TZ)"
        );
        assert_eq!(one("METRIC", "X0Y0").1, "");
    }

    #[test]
    fn statements_that_are_no_plain_hit_are_noted_and_left_out() {
        let read = |body: &str| {
            let f = read_excellon(format!("M48\nMETRIC\nT1C0.3\n%\nT1\n{body}\nM30\n").as_bytes());
            (f.hits, f.notes.lines().join("|"))
        };
        let at = |x: f64, y: f64| drill(1, units::mm(x), units::mm(y));
        for s in ["R3X2.0", "M02X10.0Y0", "G81X9.0Y9.0", "X5.0Y5.0R3X2.0"] {
            let (hits, notes) = read(&format!("X1.0Y1.0\n{s}\nX3.0\nX4.0Y4.0"));
            // X3.0 alone needs the Y the statement before it left unknown
            assert_eq!(hits, [at(1.0, 1.0), at(4.0, 4.0)], "{s}");
            assert!(notes.contains("other codes beside"), "{s}: {notes}");
        }
        for (s, note) in [
            ("G93X5.0Y5.0", "moved zero"),
            ("G91", "incremental"),
            ("ICI,ON", "incremental"),
        ] {
            let (hits, notes) = read(&format!("X1.0Y1.0\n{s}\nX2.0Y2.0\nX1.0Y1.0G85X3.0Y1.0"));
            assert_eq!(hits, [at(1.0, 1.0)], "{s}");
            assert!(notes.contains(note), "{s}: {notes}");
        }
        // back to absolute coordinates; a zero point set to where it is
        assert_eq!(read("G91\nX2.0Y2.0\nG90\nX4.0Y4.0").0, [at(4.0, 4.0)]);
        assert_eq!(
            read("G93X0Y0\nICI,OFF\nX4.0Y4.0"),
            (vec![at(4.0, 4.0)], String::new())
        );
        let f = read_excellon(b"M48\nMETRIC\nICI,ON\nT1C0.3\n%\nT1\nX1.0Y1.0\nM30\n");
        assert!(f.hits.is_empty() && !f.notes.is_empty());
    }

    #[test]
    fn the_header_states_plated_or_not() {
        let read = |c: &str| read_excellon(format!("M48\n{c}\nMETRIC\n%\nM30\n").as_bytes());
        assert_eq!(read(";TYPE=PLATED").header_plated, Some(true));
        assert_eq!(read(";TYPE=NON_PLATED").header_plated, Some(false));
        assert_eq!(read(";TYPE=OTHER").header_plated, None);
        let both = read(";TYPE=PLATED\n;TYPE=NON_PLATED");
        assert_eq!((both.header_plated, both.notes.0.len()), (None, 1));
    }

    #[test]
    fn g85_slot() {
        let d = b"M48\nMETRIC\nT2C1.0\n%\nT2\nX1.0Y1.0G85X3.0Y1.0\nM30\n";
        let f = read_excellon(d);
        assert_eq!(
            f.hits,
            vec![DrillHit::Slot {
                tool: 2,
                a: Point::mm(1.0, 1.0),
                b: Point::mm(3.0, 1.0)
            }]
        );
    }

    fn drill(tool: u32, x: Coord, y: Coord) -> DrillHit {
        DrillHit::Drill {
            tool,
            at: Point::new(x, y),
        }
    }

    #[test]
    fn a_file_without_header_keeps_its_hits_and_says_what_was_assumed() {
        let f = read_excellon(b"G05\nT1\nX1.0Y2.0\nX3.0\nT2\nX0100Y0200\nM30\n");
        assert_eq!(
            f.hits,
            vec![
                drill(1, units::inch(1.0), units::inch(2.0)),
                drill(1, units::inch(3.0), units::inch(2.0)),
                drill(2, units::inch(0.01), units::inch(0.02)),
            ]
        );
        assert_eq!(f.tools.len(), 2);
        assert!(f.tools.values().all(|t| t.diameter.is_none()));
        assert_eq!(
            f.notes.lines(),
            [
                "tool T1 diameter unknown (2 hits)",
                "tool T2 diameter unknown (1 hit)",
                "units / format assumed (inch, 2.4 TZ)",
            ]
        );
    }

    #[test]
    fn an_assumed_number_format_is_noted_only_when_a_number_needs_it() {
        let notes = |s: &str| read_excellon(s.as_bytes()).notes.lines().join("|");
        // units stated, every coordinate with its decimal point: nothing is assumed
        assert_eq!(notes("M48\nMETRIC\nT1C0.3\n%\nT1\nX1.0Y1.0\nM30\n"), "");
        assert_eq!(notes("M48\nM71\nT1C0.3\n%\nT1\nX1.0Y1.0\nM30\n"), "");
        assert_eq!(
            notes("M48\nMETRIC,TZ,0000.00\nT1C0.3\n%\nT1\nX100Y100\nM30\n"),
            ""
        );
        assert_eq!(
            notes("M48\nMETRIC\nT1C0.3\n%\nT1\nX1000Y1000\nM30\n"),
            "units / format assumed (mm, 3.3 TZ)"
        );
        assert_eq!(
            notes("M48\nT1C0.03\n%\nT1\nX1.0Y1.0\nM30\n"),
            "units / format assumed (inch, 2.4 TZ)"
        );
    }

    #[test]
    fn a_unit_code_in_the_header_sets_the_units() {
        let f = read_excellon(b"M48\nM71\nT1C0.3\n%\nT1\nX1.5Y2.0\nM30\n");
        assert_eq!(f.hits, vec![drill(1, units::mm(1.5), units::mm(2.0))]);
        assert_eq!(f.tools[&1].diameter, Some(units::mm(0.3)));
    }

    #[test]
    fn unreadable_coordinates_are_noted_and_never_replaced() {
        let head = "M48\nMETRIC\nT1C0.3\n%\nT1\n";
        // the second hit is out of range; the third has only an X and would need the lost Y
        let s = format!("{head}X1.0Y1.0\nX2.0Y99999999999.0\nX3.0\nX4.0Y4.0\nM30\n");
        let f = read_excellon(s.as_bytes());
        assert_eq!(
            f.hits,
            vec![
                drill(1, units::mm(1.0), units::mm(1.0)),
                drill(1, units::mm(4.0), units::mm(4.0)),
            ]
        );
        assert_eq!(
            f.notes.lines(),
            ["drill coordinates missing, unreadable, not absolute or beyond 10 m (not read) (2×)"]
        );
        // a slot whose end is lost
        let s = format!("{head}G00X1.0Y1.0\nM15\nG01X-Y1.0\nG01X5.0Y5.0\nG01X6.0\nM16\nM30\n");
        let f = read_excellon(s.as_bytes());
        assert_eq!(
            f.hits,
            vec![DrillHit::Slot {
                tool: 1,
                a: Point::mm(5.0, 5.0),
                b: Point::mm(6.0, 5.0)
            }]
        );
        assert_eq!(f.notes.0.len(), 2, "{:?}", f.notes);
    }

    #[test]
    fn huge_numbers_of_a_damaged_file_are_no_overflow() {
        let nines = "9".repeat(38);
        for s in [
            format!(
                "M48\nMETRIC,LZ,{}.{}\nT1C{nines}\n%\nT1\nX{nines}Y1\nM30\n",
                "0".repeat(99),
                "0".repeat(99)
            ),
            format!("T{nines}\nX1.0Y1.0\nM30\n"),
            format!("M48\nINCH,TZ\nT1C0\n%\nT1\nX{nines}G85X-{nines}Y{nines}\nX1Y1\nM30\n"),
        ] {
            assert!(!read_excellon(s.as_bytes()).notes.is_empty(), "{s}");
        }
    }

    #[test]
    fn many_unknown_tools_share_one_note() {
        let mut s = String::from("M48\nMETRIC\n%\n");
        for t in 1..=60 {
            s.push_str(&format!("T{t}\nX1.0Y{t}.0\n"));
        }
        let f = read_excellon(s.as_bytes());
        assert_eq!((f.hits.len(), f.tools.len()), (60, 60));
        assert_eq!(f.notes.0.len(), TOOL_NOTES + 1);
        assert!(f
            .notes
            .0
            .contains_key("10 more tools with an unknown diameter (10 hits)"));
    }
}
