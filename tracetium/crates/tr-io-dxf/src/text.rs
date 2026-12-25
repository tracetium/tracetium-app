//! The words of a text without the control sequences of the format.

/// `%%d`, `%%c`, `%%p`, `%%nnn` and `\U+XXXX`, used by both kinds of text.
pub(crate) fn plain(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < c.len() {
        if let Some((ch, used)) = special(&c[i..]) {
            out.extend(ch);
            i += used;
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

/// A sequence at the start of `c`: the letter it stands for (`None` = a switch without one) and its length.
fn special(c: &[char]) -> Option<(Option<char>, usize)> {
    if c.starts_with(&['%', '%']) {
        return match c.get(2)?.to_ascii_lowercase() {
            'd' => Some((Some('°'), 3)),
            'c' => Some((Some('Ø'), 3)),
            'p' => Some((Some('±'), 3)),
            '%' => Some((Some('%'), 3)),
            // underline, overline, strike through
            'u' | 'o' | 'k' => Some((None, 3)),
            _ => {
                let code: String = c.get(2..5)?.iter().collect();
                let code: u32 = code.parse().ok()?;
                Some((char::from_u32(code).filter(|c| !c.is_control()), 5))
            }
        };
    }
    if c.starts_with(&['\\', 'U', '+']) || c.starts_with(&['\\', 'u', '+']) {
        let code: String = c.get(3..7)?.iter().collect();
        let code = u32::from_str_radix(&code, 16).ok()?;
        return Some((char::from_u32(code).filter(|c| !c.is_control()), 7));
    }
    None
}

/// The lines of a paragraph text: `\P` ends a line, font, height, colour and the other switches are left out.
pub(crate) fn paragraph(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let mut lines = vec![String::new()];
    let mut i = 0;
    while i < c.len() {
        let mut put = |ch: char| {
            if let Some(l) = lines.last_mut() {
                l.push(ch);
            }
        };
        if let Some((ch, used)) = special(&c[i..]) {
            if let Some(ch) = ch {
                put(ch);
            }
            i += used;
            continue;
        }
        match (c[i], c.get(i + 1)) {
            ('\\', Some('P' | 'X' | 'N')) => {
                lines.push(String::new());
                i += 2;
            }
            ('\\', Some('~')) => {
                put(' ');
                i += 2;
            }
            ('\\', Some(e @ ('\\' | '{' | '}'))) => {
                put(*e);
                i += 2;
            }
            // switches without a value
            ('\\', Some('L' | 'l' | 'O' | 'o' | 'K' | 'k')) => i += 2,
            // a stacked fraction: its two parts, `^` and `#` are read as `/`
            ('\\', Some('S')) => {
                let end = value_end(&c, i + 2);
                for ch in &c[i + 2..end.0] {
                    match ch {
                        '^' | '#' => put('/'),
                        ch => put(*ch),
                    }
                }
                i = end.1;
            }
            // switches with a value up to `;`
            ('\\', Some('A' | 'C' | 'c' | 'F' | 'f' | 'H' | 'Q' | 'T' | 'W' | 'p')) => {
                i = value_end(&c, i + 2).1;
            }
            ('{' | '}', _) => i += 1,
            ('^', Some('I')) => {
                put(' ');
                i += 2;
            }
            ('^', Some('J')) => {
                lines.push(String::new());
                i += 2;
            }
            ('^', Some(' ')) => {
                put('^');
                i += 2;
            }
            (ch, _) => {
                put(ch);
                i += 1;
            }
        }
    }
    lines
}

/// The value of a switch that starts at `from`: where it ends and where the text goes on. A value without its `;` is
/// no value.
fn value_end(c: &[char], from: usize) -> (usize, usize) {
    let from = from.min(c.len());
    match c[from..].iter().position(|ch| *ch == ';') {
        Some(n) => (from + n, from + n + 1),
        None => (from, from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_sequences_become_letters() {
        assert_eq!(plain("%%c3.2 %%p0.1 90%%d 5%%%"), "Ø3.2 ±0.1 90° 5%");
        assert_eq!(plain("%%uRev%%u \\U+010D %%065"), "Rev č A");
        // a sequence that is cut off stays as it is
        assert_eq!(plain("a%%"), "a%%");
        assert_eq!(plain("\\U+01"), "\\U+01");
    }

    #[test]
    fn a_paragraph_loses_its_formatting_and_keeps_its_lines() {
        assert_eq!(
            paragraph("{\\fArial|b0|i0;Hole} \\H2.5x;\\C1;M3\\PLine\\~2 \\S1/2; \\\\ \\{x\\}"),
            ["Hole M3", "Line 2 1/2 \\ {x}"]
        );
        assert_eq!(paragraph("\\S1^2;"), ["1/2"]);
        // cut off
        assert_eq!(paragraph("abc\\H2"), ["abc2"]);
        assert_eq!(paragraph("abc\\"), ["abc\\"]);
        assert_eq!(paragraph(""), [""]);
    }
}
