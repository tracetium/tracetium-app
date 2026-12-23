//! Resistance as written in a component comment ("0R", "0R01", "R010", "10m", "4k7", "0.01 Ohm").

/// The resistance in ohms, `None` when the text does not start with a resistance. Only the first word counts, so
/// `10m 1% 2512` reads as 10 mΩ.
///
/// A bare number is read as ohms. An imperial size code such as `0603` therefore reads as 603 Ω, which is harmless
/// here: callers look for values near zero.
pub(crate) fn ohms(text: &str) -> Option<f64> {
    let mut words = text
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | ',' | ';'))
        .filter(|w| !w.is_empty());
    let first = words.next()?;
    let (number, rest) = split_number(first);
    // the unit may stand apart: `0.01 Ohm`, `10 mOhm`
    let unit = if rest.is_empty() && !number.is_empty() {
        words.next().filter(|w| scale(w).is_some()).unwrap_or("")
    } else {
        rest
    };
    // the unit letter may stand for the decimal point: `4k7`, `0R01`, `R010`
    let (unit, decimals) = match unit.find(|c: char| c.is_ascii_digit()) {
        Some(i) => unit.split_at(i),
        None => (unit, ""),
    };
    if number.is_empty() && decimals.is_empty()
        || !decimals.bytes().all(|b| b.is_ascii_digit())
        || !decimals.is_empty() && number.contains('.')
    {
        return None;
    }
    let mantissa: f64 = if decimals.is_empty() {
        number.parse().ok()?
    } else {
        format!("0{number}.{decimals}").parse().ok()?
    };
    Some(mantissa * scale(unit)?)
}

fn split_number(word: &str) -> (&str, &str) {
    let end = word
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(word.len());
    word.split_at(end)
}

/// Factor of a unit text. `m` is milli and `M` is mega; everything else ignores case.
fn scale(unit: &str) -> Option<f64> {
    let prefix = [
        "Ohms", "ohms", "Ohm", "ohm", "OHM", "Ω", "\u{2126}", "R", "r",
    ]
    .iter()
    .find_map(|s| unit.strip_suffix(s))
    .unwrap_or(unit);
    match prefix {
        "" => Some(1.0),
        "u" | "µ" | "μ" => Some(1e-6),
        "m" => Some(1e-3),
        "k" | "K" => Some(1e3),
        "M" => Some(1e6),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::ohms;

    #[test]
    fn common_ways_to_write_a_resistance_are_read() {
        for (text, want) in [
            ("0", 0.0),
            ("0R", 0.0),
            ("0 Ohm", 0.0),
            ("0R01", 0.01),
            ("R010", 0.01),
            ("10m", 0.01),
            ("10mR 1% 2512", 0.01),
            ("0.01Ω", 0.01),
            ("5 mOhm", 0.005),
            ("4k7", 4700.0),
            ("1M", 1e6),
            ("100", 100.0),
            ("2.2k/1%", 2200.0),
        ] {
            let got = ohms(text).unwrap_or_else(|| panic!("{text} is not read"));
            assert!((got - want).abs() <= want * 1e-12, "{text}: {got}");
        }
    }

    #[test]
    fn other_texts_are_no_resistance() {
        for text in [
            "", "R", "DNP", "100nF", "1..2", "1.5k7", "BLM18PG", "=Value", "ž",
        ] {
            assert_eq!(ohms(text), None, "{text}");
        }
    }
}
