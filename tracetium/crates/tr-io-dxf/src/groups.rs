//! The file as pairs of a group code and a value, two lines each, and the letters of its texts.

/// One pair: the code and the value as bytes of the file (without the line end).
pub(crate) type Group<'a> = (i32, &'a [u8]);

/// Reads the pairs of a file one after the other.
pub(crate) struct Groups<'a> {
    data: &'a [u8],
    pos: usize,
    /// Lines read so far.
    pub line: usize,
}

/// The line that should hold a group code does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BadCode {
    pub line: usize,
}

impl<'a> Groups<'a> {
    pub fn new(data: &'a [u8]) -> Groups<'a> {
        // the byte order mark some programs write
        let pos = if data.starts_with(b"\xEF\xBB\xBF") {
            3
        } else {
            0
        };
        Groups { data, pos, line: 0 }
    }

    fn next_line(&mut self) -> Option<&'a [u8]> {
        let rest = self.data.get(self.pos..)?;
        if rest.is_empty() {
            return None;
        }
        let len = rest.iter().position(|b| *b == b'\n');
        let line = len.map_or(rest, |n| &rest[..n]);
        self.pos += len.map_or(rest.len(), |n| n + 1);
        self.line += 1;
        Some(line.strip_suffix(b"\r").unwrap_or(line))
    }

    /// The next pair; `None` at the end of the file (a code without its value is the end too).
    pub fn next(&mut self) -> Option<Result<Group<'a>, BadCode>> {
        loop {
            let code = self.next_line()?;
            let line = self.line;
            let Some(value) = self.next_line() else {
                // blank lines after the last pair are no damage
                return (!code.trim_ascii().is_empty()).then_some(Err(BadCode { line }));
            };
            let Some(code) = whole(code) else {
                return Some(Err(BadCode { line }));
            };
            // 999 = a comment
            if code != 999 {
                return Some(Ok((code, value)));
            }
        }
    }
}

fn whole(v: &[u8]) -> Option<i32> {
    std::str::from_utf8(v.trim_ascii()).ok()?.parse().ok()
}

/// A whole number value.
pub(crate) fn int(v: &[u8]) -> Option<i64> {
    std::str::from_utf8(v.trim_ascii()).ok()?.parse().ok()
}

/// A number value: finite and far below where a sum of a few loses its meaning.
pub(crate) fn number(v: &[u8]) -> Option<f64> {
    let n: f64 = std::str::from_utf8(v.trim_ascii()).ok()?.parse().ok()?;
    (n.is_finite() && n.abs() <= 1e12).then_some(n)
}

/// How the bytes above 127 of a file that is not UTF-8 are meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum CodePage {
    #[default]
    Western,
    CentralEuropean,
}

/// 0x80–0xFF of code page 1252; `\u{FFFD}` = not used.
const WESTERN: &str = "€\u{FFFD}‚ƒ„…†‡ˆ‰Š‹Œ\u{FFFD}Ž\u{FFFD}\u{FFFD}‘’“”•–—˜™š›œ\u{FFFD}žŸ\
\u{A0}¡¢£¤¥¦§¨©ª«¬\u{AD}®¯°±²³´µ¶·¸¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖ×ØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõö÷øùúûüýþÿ";
/// 0x80–0xFF of code page 1250.
const CENTRAL: &str = "€\u{FFFD}‚\u{FFFD}„…†‡\u{FFFD}‰Š‹ŚŤŽŹ\u{FFFD}‘’“”•–—\u{FFFD}™š›śťžź\
\u{A0}ˇ˘Ł¤Ą¦§¨©Ş«¬\u{AD}®Ż°±˛ł´µ¶·¸ąş»Ľ˝ľżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";

/// The letters of a value: UTF-8, else the code page of the file.
pub(crate) fn letters(v: &[u8], page: CodePage) -> String {
    if let Ok(s) = std::str::from_utf8(v) {
        return s.to_string();
    }
    let high = match page {
        CodePage::Western => WESTERN,
        CodePage::CentralEuropean => CENTRAL,
    };
    v.iter()
        .map(|b| match b {
            0..=127 => char::from(*b),
            _ => high
                .chars()
                .nth(usize::from(*b) - 128)
                .unwrap_or(char::REPLACEMENT_CHARACTER),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_code_pages_have_every_high_byte() {
        assert_eq!(WESTERN.chars().count(), 128);
        assert_eq!(CENTRAL.chars().count(), 128);
        let czech = [0x8A, 0xE8, 0xF8, 0x9E, 0xF9, 0xEC];
        assert_eq!(letters(&czech, CodePage::CentralEuropean), "Ščřžůě");
        assert_eq!(letters(&[0xFC, 0xB0, 0xDF], CodePage::Western), "ü°ß");
        assert_eq!(letters("ěš".as_bytes(), CodePage::Western), "ěš");
    }
}
