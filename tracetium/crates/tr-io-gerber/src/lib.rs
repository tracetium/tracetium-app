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

/// Is `bytes` an Excellon drill file (starts with `M48` after blank lines / comments)?
pub fn looks_like_excellon(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(&bytes[..bytes.len().min(4096)])
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with(';'))
        .is_some_and(|l| l.starts_with("M48"))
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
    #[test]
    fn unescape_fields() {
        assert_eq!(super::unescape("A\\u002CB\\u002AC"), "A,B*C");
        assert_eq!(super::unescape("plain\\x"), "plain\\x");
        assert_eq!(super::unescape("\\u00e9t\\U0001F600"), "ét😀");
    }
}
