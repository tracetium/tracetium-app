//! Text helpers of the page: escaping and numbers with a unit.

/// What a value that is not a finite number is shown as.
pub(crate) const NOT_AVAILABLE: &str = "not available";

/// Text for HTML content and quoted attributes. Control characters, which HTML does not allow, become U+FFFD.
pub(crate) fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            '\n' | '\r' | '\t' => o.push(' '),
            c if c.is_control() => o.push('\u{fffd}'),
            c => o.push(c),
        }
    }
    o
}

/// Decimal exponent of a finite, non-zero number after rounding to `digits` significant digits. Read from the
/// number's text, so it does not depend on the platform's `log10`.
fn exponent(x: f64, digits: usize) -> i32 {
    format!("{x:.*e}", digits.saturating_sub(1))
        .split_once('e')
        .and_then(|(_, e)| e.parse().ok())
        .unwrap_or(0)
}

/// `x` with `decimals` places, never as "-0.00".
pub(crate) fn fixed(x: f64, decimals: usize) -> String {
    let s = format!("{x:.decimals$}");
    match s.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|b| b == b'0' || b == b'.') => rest.to_string(),
        _ => s,
    }
}

/// `x` with about `digits` significant digits, without an exponent (at most 9 places).
fn significant(x: f64, digits: usize) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let places = i32::try_from(digits).unwrap_or(3) - 1 - exponent(x, digits);
    fixed(x, usize::try_from(places.clamp(0, 9)).unwrap_or(0))
}

/// `x · factor` with a unit, or [`NOT_AVAILABLE`].
pub(crate) fn quantity(x: f64, factor: f64, unit: &str) -> String {
    with_digits(x * factor, 4, unit)
}

fn with_digits(v: f64, digits: usize, unit: &str) -> String {
    if v.is_finite() {
        format!("{} {unit}", significant(v, digits))
    } else {
        NOT_AVAILABLE.into()
    }
}

/// Like [`quantity`] for a value somebody entered: more digits, but without the zeros at the end (`0.8 A`, not
/// `0.8000 A`).
pub(crate) fn given(x: f64, factor: f64, unit: &str) -> String {
    let text = with_digits(x * factor, 6, unit);
    match text.split_once(' ') {
        Some((n, u)) if n.contains('.') => {
            format!("{} {u}", n.trim_end_matches('0').trim_end_matches('.'))
        }
        _ => text,
    }
}

/// `x` in the SI unit `unit` with the prefix that fits it (`2.200 µF`), or [`NOT_AVAILABLE`].
pub(crate) fn si(x: f64, unit: &str) -> String {
    let (factor, prefix) = prefix(x);
    quantity(x, factor, &format!("{prefix}{unit}"))
}

/// Like [`si`] for a value somebody entered, see [`given`].
pub(crate) fn si_given(x: f64, unit: &str) -> String {
    let (factor, prefix) = prefix(x);
    given(x, factor, &format!("{prefix}{unit}"))
}

/// Factor and prefix for a value in an SI unit.
fn prefix(x: f64) -> (f64, &'static str) {
    if x == 0.0 || !x.is_finite() {
        return (1.0, "");
    }
    match exponent(x, 4) {
        ..=-10 => (1e12, "p"),
        -9..=-7 => (1e9, "n"),
        -6..=-4 => (1e6, "µ"),
        -3..=-1 => (1e3, "m"),
        0..=2 => (1.0, ""),
        3..=5 => (1e-3, "k"),
        6..=8 => (1e-6, "M"),
        9.. => (1e-9, "G"),
    }
}

/// Volts with four places (0.1 mV).
pub(crate) fn volts(v: f64) -> String {
    if v.is_finite() {
        format!("{} V", fixed(v, 4))
    } else {
        NOT_AVAILABLE.into()
    }
}

/// A fraction as a percentage.
pub(crate) fn percent(fraction: f64) -> String {
    quantity(fraction, 100.0, "%")
}

/// Labels of `n` evenly spaced values from `lo` to `hi`, with enough places to tell the steps apart.
pub(crate) fn step_labels(lo: f64, hi: f64, n: usize) -> Vec<String> {
    let last = n.saturating_sub(1).max(1) as f64;
    let step = (hi - lo) / last;
    let places = if step > 0.0 && step.is_finite() {
        usize::try_from((1 - exponent(step, 2)).clamp(0, 9)).unwrap_or(0)
    } else {
        3
    };
    (0..n)
        .map(|i| fixed(lo + step * i as f64, places))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_and_control_characters_do_not_reach_the_page() {
        assert_eq!(
            esc("<a href=\"x\">'&\u{0}\n"),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;\u{fffd} "
        );
    }

    #[test]
    fn numbers_keep_their_significant_digits_and_never_show_minus_zero() {
        assert_eq!(quantity(0.012_345_6, 1e3, "mV"), "12.35 mV");
        assert_eq!(quantity(9.999_96, 1.0, "A"), "10.00 A");
        assert_eq!(quantity(0.0, 1.0, "A"), "0 A");
        assert_eq!(quantity(f64::NAN, 1.0, "A"), NOT_AVAILABLE);
        assert_eq!(volts(-0.000_001), "0.0000 V");
        assert_eq!(percent(0.025), "2.500 %");
        assert_eq!(given(30e6, 1e-6, "A/mm²"), "30 A/mm²");
        assert_eq!(given(0.8, 1.0, "A"), "0.8 A");
        assert_eq!(given(1.234_56, 1.0, "A"), "1.23456 A");
        assert_eq!(given(100.0, 1e3, "mV"), "100000 mV");
        assert_eq!(given(f64::NAN, 1.0, "A"), NOT_AVAILABLE);
    }

    #[test]
    fn the_prefix_follows_the_rounded_value() {
        assert_eq!(si(0.0825, "Ω"), "82.50 mΩ");
        assert_eq!(si(999_999.0, "Hz"), "1.000 MHz");
        assert_eq!(si(-2.5e-10, "H"), "-250.0 pH");
        assert_eq!(si(0.0, "F"), "0 F");
        assert_eq!(si(f64::INFINITY, "Hz"), NOT_AVAILABLE);
        assert_eq!(si_given(100e-9, "F"), "100 nF");
        assert_eq!(si_given(4.7e-6, "F"), "4.7 µF");
        assert_eq!(si_given(1e9, "Hz"), "1 GHz");
    }

    #[test]
    fn labels_of_a_narrow_range_differ() {
        assert_eq!(
            step_labels(3.284, 3.3, 5),
            ["3.2840", "3.2880", "3.2920", "3.2960", "3.3000"]
        );
        assert_eq!(step_labels(0.0, 40.0, 5), ["0", "10", "20", "30", "40"]);
    }
}
