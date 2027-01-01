//! Readers of fabrication files (QUEUE Q-151): Gerber layer files (RS-274X with X2 attributes) and Excellon / XNC
//! drill files, read into plain data in board units (`tr_model::Coord`, 1/100 nm).
//!
//! Clean room: written from the public Ucamco Gerber Layer Format Specification and the XNC / Excellon format
//! descriptions; no other reader's source was looked at. The readers never fail on a construct they do not know:
//! they skip it and say so in `notes` (one line per kind with a count), so a caller can tell the user what was not
//! read.

pub mod excellon;
pub mod gerber;
pub mod macros;

use tr_model::{units, Coord};

pub use excellon::{read_excellon, DrillFile, DrillHit, DrillTool};
pub use gerber::{read_gerber, Aperture, GObj, GShape, Image, Template};

/// A note counter: kind → count, rendered as "<kind> (<n>×)".
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Notes(pub std::collections::BTreeMap<String, usize>);

impl Notes {
    pub fn add(&mut self, what: impl Into<String>) {
        *self.0.entry(what.into()).or_default() += 1;
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// One sentence per kind.
    pub fn lines(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|(k, n)| {
                if *n == 1 {
                    k.clone()
                } else {
                    format!("{k} ({n}×)")
                }
            })
            .collect()
    }
}

/// Largest coordinate or size (either sign) the readers accept: 10 m, the range of our own writer. A value beyond it is
/// a damaged file; keeping it out also keeps every later sum of coordinates far away from an overflow.
pub const MAX_COORD: Coord = 10_000 * units::UNITS_PER_MM;

/// Most digits before or after the decimal point a number format can state.
const MAX_DIGITS: usize = 9;

/// A length in file units → board units; `None` when it is not a number or beyond [`MAX_COORD`].
fn length(v: f64, unit: Coord) -> Option<Coord> {
    let c = v * unit as f64;
    // a NaN fails the comparison
    (c.abs() <= MAX_COORD as f64).then(|| c.round() as Coord)
}

/// A coordinate as both formats write it: a decimal number, or digits with an implied decimal point (`dec` decimals;
/// `trailing_omitted` = the digits are the leading ones of `int + dec`). `None` when it is not readable or beyond
/// [`MAX_COORD`].
fn coordinate(s: &str, int: u32, dec: u32, trailing_omitted: bool, unit: Coord) -> Option<Coord> {
    let s = s.trim();
    if s.contains('.') {
        return length(s.parse().ok()?, unit);
    }
    let (neg, digits) = match s.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut v: i128 = digits.parse().ok()?;
    if trailing_omitted {
        let missing = ((int + dec) as usize).saturating_sub(digits.len());
        v = v.checked_mul(10i128.checked_pow(u32::try_from(missing).ok()?)?)?;
    }
    let den = 10i128.checked_pow(dec)?;
    let v = v.checked_mul(i128::from(unit))?.checked_add(den / 2)?;
    let r = Coord::try_from(v / den).ok()?;
    (r <= MAX_COORD).then_some(if neg { -r } else { r })
}

/// A name from a file, short enough for a note.
fn short(s: &str) -> String {
    if s.chars().count() <= 40 {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(40).collect::<String>())
    }
}

/// Is `bytes` an Excellon drill file? Either it starts with `M48` (after blank lines / comments), or it is the body of
/// one whose header is missing: drill statements up to a hit of a selected tool, and an end of program (`M30` / `M00`).
pub fn looks_like_excellon(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    head.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with(';'))
        .is_some_and(|l| l.starts_with("M48"))
        || is_headerless_excellon(bytes)
}

fn is_headerless_excellon(bytes: &[u8]) -> bool {
    let tail = String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(256)..]);
    let end = tail.lines().map(str::trim).rfind(|l| !l.is_empty());
    if !end.is_some_and(|l| l == "M30" || l == "M00") {
        return false;
    }
    let mut tool = false;
    for raw in bytes.split(|b| *b == b'\n') {
        let Ok(l) = std::str::from_utf8(raw).map(str::trim) else {
            return false;
        };
        if l.is_empty() || l == "%" || l.starts_with(';') {
            continue;
        }
        // every drill statement is a letter with a number, or a unit statement; Gerber words end with `*`
        let mut c = l.chars();
        let (first, second) = (c.next(), c.next());
        let word = matches!(first, Some('T' | 'X' | 'Y' | 'G' | 'M' | 'R' | 'F' | 'S'))
            && second.is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'));
        if l.contains('*')
            || !(word
                || ["METRIC", "INCH", "FMAT", "ICI"]
                    .iter()
                    .any(|k| l.starts_with(k)))
        {
            return false;
        }
        if first == Some('T') {
            tool = true;
        } else if tool && l.contains(['X', 'Y']) {
            return true;
        }
    }
    false
}

/// Decode the `\uXXXX` / `\UXXXXXXXX` escapes of an attribute field (spec 5.1).
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.char_indices().peekable();
    let b = s.as_bytes();
    while let Some((i, c)) = it.next() {
        if c == '\\' && i + 1 < b.len() && (b[i + 1] == b'u' || b[i + 1] == b'U') {
            let n = if b[i + 1] == b'u' { 4 } else { 8 };
            if let Some(hex) = s.get(i + 2..i + 2 + n) {
                if let Some(ch) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                    for _ in 0..n + 1 {
                        it.next();
                    }
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn coordinates_of_both_zero_modes_and_beyond_the_range() {
        let mm = units::UNITS_PER_MM;
        assert_eq!(coordinate("1500", 3, 3, false, mm), Some(units::mm(1.5)));
        assert_eq!(coordinate("-0015", 3, 3, true, mm), Some(units::mm(-1.5)));
        assert_eq!(coordinate("+2.25", 3, 3, true, mm), Some(units::mm(2.25)));
        assert_eq!(coordinate("10000.0", 3, 3, false, mm), Some(MAX_COORD));
        for bad in ["", "-", "1-2", "1.2.3", "10000.1", "-10000.1", "."] {
            assert_eq!(coordinate(bad, 3, 3, false, mm), None, "{bad}");
        }
        let long = "9".repeat(38);
        assert_eq!(coordinate(&long, 3, 6, false, mm), None);
        assert_eq!(coordinate(&"9".repeat(500), 3, 6, true, mm), None);
        // the last number whose product with the unit fits: rounding must not carry it over the end
        for unit in [mm, units::inch(1.0)] {
            let last = i128::MAX / i128::from(unit);
            for (n, dec) in [(last, 6), (last, 9), (last, 38), (last + 1, 9)] {
                let r = coordinate(&n.to_string(), 3, dec, false, unit);
                assert!(r.is_none_or(|r| r <= MAX_COORD), "{n} / {dec}");
                assert!(dec == 38 || r.is_none(), "{n} / {dec}");
            }
        }
        assert_eq!(length(f64::NAN, mm), None);
        assert_eq!(length(f64::INFINITY, mm), None);
    }

    #[test]
    fn a_drill_file_is_recognised_with_and_without_its_header() {
        for yes in [
            "; comment\n\nM48\nMETRIC\n%\nM30\n",
            "G05\nT1\nX1.0Y2.0\nM30\n",
            "%\nG90\nT01\nX0100Y0200\nX0300\nT0\nM30",
            "METRIC,TZ\nT1C0.3\n%\nT1\nX1.0\nM30\n",
        ] {
            assert!(looks_like_excellon(yes.as_bytes()), "{yes}");
        }
        for no in [
            "",
            "M30\n",
            "G05\nT1\nM30\n",
            "G05\nT1\nX1.0Y2.0\n",
            "X1.0Y2.0\nM30\n",
            "%FSLAX46Y46*%\nD10*\nX0Y0D03*\nM30\n",
            "G04 T1*\nX1Y1D03*\nM00\n",
            "T1\nTotal X\nM30\n",
            "Designator,X,Y\nT1,X1,Y2\nM30\n",
        ] {
            assert!(!looks_like_excellon(no.as_bytes()), "{no}");
        }
        assert!(!looks_like_excellon(b"T1\nX\xff\nM30\n"));
    }

    #[test]
    fn unescape_fields() {
        assert_eq!(super::unescape("A\\u002CB\\u002AC"), "A,B*C");
        assert_eq!(super::unescape("plain\\x"), "plain\\x");
        assert_eq!(super::unescape("\\u00e9t\\U0001F600"), "ét😀");
    }
}
