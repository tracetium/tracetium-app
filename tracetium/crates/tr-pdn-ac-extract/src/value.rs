//! Capacitance, resistance and inductance as written in a comment or a parameter ("100nF", "4u7", "10 mOhm", "0.4 nH").

use std::borrow::Cow;

/// Unit of a quantity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unit {
    Farad,
    Ohm,
    Henry,
}

/// A quantity read from a text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Reading {
    pub value: f64,
    /// Both the prefix and the unit are written ("100nF", not "100n").
    pub explicit: bool,
}

/// The quantity at the start of `text`; only the first word counts (`10uF 16V`), or the first two when the unit
/// stands apart (`10 uF`). A bare number is no capacitance or inductance: `104` or `0402` means something else on a
/// capacitor. It is a resistance in ohms only when it is the whole text: what follows it may be a unit or a second
/// number that is not understood (`20 milliohms`, `10 - 20 mOhm`).
pub(crate) fn quantity(text: &str, unit: Unit) -> Option<Reading> {
    let text = decimal_comma(text.trim_start())?;
    let mut words = text
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | ',' | ';'))
        .filter(|w| !w.is_empty());
    let first = words.next()?;
    let end = first
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(first.len());
    let (number, mut rest) = first.split_at(end);
    if rest.is_empty() {
        rest = match words.next() {
            Some(w) if !w.contains(|c: char| c.is_ascii_digit()) && scale(w, unit).is_some() => w,
            Some(_) => return None,
            None => "",
        };
    }
    // the prefix may stand for the decimal point: `4u7`, `4u7F`, `0R01`
    let digits = rest
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (head, tail) = rest.split_at(digits);
    let end = tail
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(tail.len());
    let (decimals, suffix) = tail.split_at(end);
    let (factor, prefixed, mut with_unit) = scale(head, unit)?;
    if number.is_empty() && decimals.is_empty() {
        return None;
    }
    if !decimals.is_empty() {
        // `16F18` is a part number, `0R01` a resistance
        if number.contains('.') || with_unit && unit != Unit::Ohm {
            return None;
        }
        if !suffix.is_empty() {
            if with_unit || !is_unit(suffix, unit) {
                return None;
            }
            with_unit = true;
        }
    }
    let mantissa: f64 = if decimals.is_empty() {
        number.parse().ok()?
    } else {
        format!("0{number}.{decimals}").parse().ok()?
    };
    let value = mantissa * factor;
    (value.is_finite() && (prefixed || with_unit || unit == Unit::Ohm)).then_some(Reading {
        value,
        explicit: prefixed && with_unit,
    })
}

/// The text with a decimal comma in its first number written as a point. `None` when the comma may as well separate
/// thousands (`1,000 pF`). A comma after a unit separates words (`10uF,16V`).
fn decimal_comma(text: &str) -> Option<Cow<'_, str>> {
    let digits = |t: &str| t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (whole, rest) = text.split_at(digits(text));
    let Some(after) = rest.strip_prefix(',').filter(|_| !whole.is_empty()) else {
        return Some(text.into());
    };
    match digits(after) {
        0 => Some(text.into()),
        3 if whole != "0" => None,
        _ => Some(format!("{whole}.{after}").into()),
    }
}

fn is_unit(text: &str, unit: Unit) -> bool {
    match unit {
        Unit::Farad => matches!(text, "F" | "f"),
        Unit::Henry => matches!(text, "H" | "h"),
        Unit::Ohm => {
            matches!(text, "R" | "r" | "Ω" | "\u{2126}") || {
                let t = text.to_ascii_lowercase();
                t == "ohm" || t == "ohms"
            }
        }
    }
}

/// Factor of a text of prefix and unit, whether it has a prefix and whether it has the unit. A capital `M` is no
/// prefix: the resistances read here are those of capacitors, and texts in capitals write milliohms as `MOHM`.
fn scale(text: &str, unit: Unit) -> Option<(f64, bool, bool)> {
    let split = text
        .char_indices()
        .map(|(i, _)| i)
        .find(|&i| is_unit(&text[i..], unit));
    let prefix = split.map_or(text, |i| &text[..i]);
    let factor = match (prefix, unit) {
        ("", _) => 1.0,
        ("p" | "P", _) => 1e-12,
        ("n" | "N", _) => 1e-9,
        ("u" | "U" | "µ" | "μ", _) => 1e-6,
        ("m", _) => 1e-3,
        ("k" | "K", Unit::Ohm) => 1e3,
        _ => return None,
    };
    Some((factor, !prefix.is_empty(), split.is_some()))
}

#[cfg(test)]
mod tests {
    use super::{quantity, Unit};

    #[test]
    fn common_ways_to_write_a_value_are_read() {
        for (text, unit, want, explicit) in [
            ("100nF", Unit::Farad, 100e-9, true),
            ("100NF", Unit::Farad, 100e-9, true),
            ("10 µF 16V X5R", Unit::Farad, 10e-6, true),
            ("10uF/16V", Unit::Farad, 10e-6, true),
            ("0.1uF", Unit::Farad, 0.1e-6, true),
            ("4u7", Unit::Farad, 4.7e-6, false),
            ("4u7F", Unit::Farad, 4.7e-6, true),
            ("1p5", Unit::Farad, 1.5e-12, false),
            ("22n", Unit::Farad, 22e-9, false),
            ("1F", Unit::Farad, 1.0, false),
            ("10m", Unit::Ohm, 0.01, false),
            ("10 mOhm", Unit::Ohm, 0.01, true),
            ("0R01", Unit::Ohm, 0.01, false),
            ("R010", Unit::Ohm, 0.01, false),
            ("0.02", Unit::Ohm, 0.02, false),
            ("5mΩ", Unit::Ohm, 0.005, true),
            ("1,5 mOhm", Unit::Ohm, 0.0015, true),
            ("1,5mOhm", Unit::Ohm, 0.0015, true),
            ("0,015", Unit::Ohm, 0.015, false),
            ("0,015 Ohm 5 %", Unit::Ohm, 0.015, false),
            ("10 mOhm @ 100 kHz", Unit::Ohm, 0.01, true),
            ("4,7uF", Unit::Farad, 4.7e-6, true),
            ("4,7 µF, 6,3 V", Unit::Farad, 4.7e-6, true),
            ("10uF,16V", Unit::Farad, 10e-6, true),
            ("4u7,16V", Unit::Farad, 4.7e-6, false),
            ("0.4nH", Unit::Henry, 0.4e-9, true),
            ("0,4 nH", Unit::Henry, 0.4e-9, true),
            ("400p", Unit::Henry, 400e-12, false),
        ] {
            let got = quantity(text, unit).unwrap_or_else(|| panic!("{text} is not read"));
            assert!((got.value / want - 1.0).abs() < 1e-12, "{text}: {got:?}");
            assert_eq!(got.explicit, explicit, "{text}");
        }
    }

    #[test]
    fn other_texts_are_no_value() {
        for text in [
            "",
            "104",
            "0402",
            "C0402C104K",
            "16F1847",
            "10MF",
            "1.5u7",
            "1..2uF",
            "uF",
            "100nH",
            "16V",
            "ž",
            "=Value",
        ] {
            assert_eq!(quantity(text, Unit::Farad), None, "{text}");
        }
        assert_eq!(quantity("0.4", Unit::Henry), None);
        assert_eq!(quantity("1,000 pF", Unit::Farad), None);
    }

    #[test]
    fn a_resistance_that_is_not_understood_completely_is_no_value() {
        for text in [
            "20 milliohms",
            "20 milliohm",
            "10 MOHM",
            "10MOHM",
            "10M",
            "10 MΩ",
            "10 20",
            "10 - 20 mOhm",
            "10-20 mOhm",
            "1 500 mOhm",
            "1,500 mOhm",
            "1,5,2 mOhm",
            "0.02 typ.",
            "0.02 @ 100 kHz",
            "5 %",
            "<20 mOhm",
        ] {
            assert_eq!(quantity(text, Unit::Ohm), None, "{text}");
        }
    }
}
