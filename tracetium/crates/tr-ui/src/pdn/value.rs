//! Numbers with units as a user types them: `2.5`, `2.5 A`, `350mA`, `10 mOhm`. Stored are whole numbers of a small
//! unit; what does not fit is refused with the reason, never rounded into something else.

/// What a field holds and in which unit it is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// Stored in µV.
    Volt,
    /// Stored in µA.
    Ampere,
    /// Stored in nA (own consumption of a regulator).
    SmallAmpere,
    /// Stored in µΩ.
    Ohm,
    /// Stored in millionths.
    Percent,
    /// Stored in A/m²; a bare number is A/mm².
    Density,
    /// Stored in thousandths of °C.
    Celsius,
    /// A thickness, stored in nm; a bare number is µm.
    Micrometre,
    /// Stored in fF; the unit has to be written.
    Farad,
    /// Stored in fH; the unit has to be written.
    Henry,
    /// Stored in Hz.
    Hertz,
    /// A number without a unit, stored in millionths.
    Plain,
}

impl Unit {
    /// Stored units per unit of a bare number.
    fn scale(self) -> f64 {
        match self {
            Unit::SmallAmpere => 1e9,
            Unit::Percent => 1e4,
            Unit::Celsius | Unit::Micrometre => 1e3,
            Unit::Farad | Unit::Henry => 1e15,
            Unit::Hertz => 1.0,
            _ => 1e6,
        }
    }

    /// Unit words and their factor against a bare number.
    fn words(self) -> &'static [(&'static str, f64)] {
        match self {
            Unit::Volt => &[("V", 1.0), ("mV", 1e-3), ("uV", 1e-6), ("kV", 1e3)],
            Unit::Ampere | Unit::SmallAmpere => {
                &[("A", 1.0), ("mA", 1e-3), ("uA", 1e-6), ("nA", 1e-9)]
            }
            Unit::Ohm => &[
                ("Ohm", 1.0),
                ("mOhm", 1e-3),
                ("uOhm", 1e-6),
                ("kOhm", 1e3),
                ("MOhm", 1e6),
                ("Ω", 1.0),
                ("mΩ", 1e-3),
                ("uΩ", 1e-6),
                ("kΩ", 1e3),
                ("MΩ", 1e6),
                ("R", 1.0),
                ("mR", 1e-3),
            ],
            Unit::Percent => &[("%", 1.0)],
            Unit::Density => &[("A/mm²", 1.0), ("A/mm2", 1.0)],
            Unit::Celsius => &[("°C", 1.0), ("C", 1.0)],
            Unit::Micrometre => &[("um", 1.0), ("mm", 1e3), ("mil", 25.4)],
            Unit::Farad => &[
                ("F", 1.0),
                ("mF", 1e-3),
                ("uF", 1e-6),
                ("nF", 1e-9),
                ("pF", 1e-12),
                ("u", 1e-6),
                ("n", 1e-9),
                ("p", 1e-12),
            ],
            Unit::Henry => &[
                ("H", 1.0),
                ("mH", 1e-3),
                ("uH", 1e-6),
                ("nH", 1e-9),
                ("pH", 1e-12),
                ("u", 1e-6),
                ("n", 1e-9),
                ("p", 1e-12),
            ],
            Unit::Hertz => &[("Hz", 1.0), ("kHz", 1e3), ("MHz", 1e6), ("GHz", 1e9)],
            Unit::Plain => &[],
        }
    }

    fn example(self) -> &'static str {
        match self {
            Unit::Volt => "3.3 V or 500mV",
            Unit::Ampere => "2.5 A or 350mA",
            Unit::SmallAmpere => "5 mA or 30uA",
            Unit::Ohm => "10 mOhm",
            Unit::Percent => "85 %",
            Unit::Density => "30 A/mm²",
            Unit::Celsius => "60 °C",
            Unit::Micrometre => "25 µm",
            Unit::Farad => "100 nF",
            Unit::Henry => "0.4 nH",
            Unit::Hertz => "10 kHz",
            Unit::Plain => "4.2",
        }
    }

    /// What the field takes, for its hover text.
    pub fn hint(self) -> String {
        let bare = match self {
            Unit::Volt => "V",
            Unit::Ampere | Unit::SmallAmpere => "A",
            Unit::Ohm => "Ohm",
            Unit::Percent => "%",
            Unit::Density => "A/mm²",
            Unit::Celsius => "°C",
            Unit::Micrometre => "µm",
            Unit::Hertz => "Hz",
            Unit::Farad | Unit::Henry => return format!("e.g. {}, with its unit", self.example()),
            Unit::Plain => return format!("e.g. {}", self.example()),
        };
        format!(
            "e.g. {}; a number without a unit is in {bare}",
            self.example()
        )
    }

    /// The stored number of a text. `Ok(None)`: the text is empty.
    pub fn parse(self, text: &str) -> Result<Option<i64>, String> {
        let t = text
            .trim()
            .replace(['µ', 'μ'], "u")
            .replace('\u{2126}', "Ω");
        if t.is_empty() {
            return Ok(None);
        }
        let wrong = || format!("\"{}\" is not understood ({})", text.trim(), self.example());
        let end = t
            .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '+' | '-')))
            .unwrap_or(t.len());
        let (number, unit) = t.split_at(end);
        if thousands(number) {
            return Err(format!(
                "{number} can be read in two ways: write {} or {}",
                number.replace(',', ""),
                number.replace(',', ".")
            ));
        }
        let number: f64 = number.replace(',', ".").parse().map_err(|_| wrong())?;
        let unit = unit.trim();
        let factor = match unit {
            // nobody means 100 F by 100
            "" if number != 0.0 && matches!(self, Unit::Farad | Unit::Henry) => {
                return Err(format!(
                    "{} needs its unit, e.g. {}",
                    text.trim(),
                    self.example()
                ))
            }
            "" => 1.0,
            u => {
                // the exact text goes first, then `ohm`, `OHM`, `a`, `v`; but `m` is never read as `M`
                let milli = |t: &str| t.chars().next().filter(|c| matches!(c, 'm' | 'M'));
                let words = self.words();
                let exact = words.iter().find(|(w, _)| *w == u);
                let loose = || {
                    let mut same = words
                        .iter()
                        .filter(|(w, _)| w.eq_ignore_ascii_case(u) && milli(w) == milli(u));
                    let one = same.next()?;
                    same.next().is_none().then_some(one)
                };
                exact.or_else(loose).ok_or_else(wrong)?.1
            }
        };
        let stored = (number * factor * self.scale()).round();
        // every whole number up to 2^53 is exact
        if !stored.is_finite() || stored.abs() > 9_007_199_254_740_992.0 {
            return Err(format!("{} is too large", text.trim()));
        }
        if stored == 0.0 && number != 0.0 {
            return Err(format!("{} is too small", text.trim()));
        }
        Ok(Some(stored as i64))
    }

    /// The text of a stored number, in the largest unit that keeps it above 1.
    pub fn text(self, stored: i64) -> String {
        let v = stored as f64 / self.scale();
        let steps: &[(f64, &str)] = match self {
            Unit::Volt => &[(1.0, "V"), (1e-3, "mV"), (1e-6, "µV")],
            Unit::Ampere | Unit::SmallAmpere => {
                &[(1.0, "A"), (1e-3, "mA"), (1e-6, "µA"), (1e-9, "nA")]
            }
            Unit::Ohm => &[
                (1e6, "MOhm"),
                (1e3, "kOhm"),
                (1.0, "Ohm"),
                (1e-3, "mOhm"),
                (1e-6, "µOhm"),
            ],
            Unit::Percent => &[(1.0, "%")],
            Unit::Density => &[(1.0, "A/mm²")],
            Unit::Celsius => &[(1.0, "°C")],
            Unit::Micrometre => &[(1.0, "µm")],
            Unit::Farad => &[
                (1.0, "F"),
                (1e-3, "mF"),
                (1e-6, "µF"),
                (1e-9, "nF"),
                (1e-12, "pF"),
            ],
            Unit::Henry => &[
                (1.0, "H"),
                (1e-3, "mH"),
                (1e-6, "µH"),
                (1e-9, "nH"),
                (1e-12, "pH"),
            ],
            Unit::Hertz => &[(1e9, "GHz"), (1e6, "MHz"), (1e3, "kHz"), (1.0, "Hz")],
            Unit::Plain => &[(1.0, "")],
        };
        let (factor, unit) = steps
            .iter()
            .find(|(f, _)| v.abs() >= *f)
            .or(steps.iter().find(|(f, _)| *f == 1.0 && v == 0.0))
            .or(steps.last())
            .copied()
            .unwrap_or((1.0, ""));
        let digits = format!("{:.6}", v / factor);
        let digits = digits.trim_end_matches('0').trim_end_matches('.');
        format!("{digits} {unit}").trim_end().to_string()
    }
}

/// `1,000`: a decimal comma or a mark of thousands. `0,350` can only be the first.
fn thousands(number: &str) -> bool {
    let Some((whole, part)) = number.split_once(',') else {
        return false;
    };
    let whole = whole.trim_start_matches(['+', '-']);
    part.len() == 3 && !whole.is_empty() && !whole.starts_with('0')
}

#[cfg(test)]
mod tests {
    use super::Unit;

    #[test]
    fn values_with_and_without_a_unit_are_read() {
        for (unit, text, want) in [
            (Unit::Ampere, "2.5", 2_500_000),
            (Unit::Ampere, "2.5 A", 2_500_000),
            (Unit::Ampere, "350mA", 350_000),
            (Unit::Ampere, "350 ma", 350_000),
            (Unit::Ampere, "20µA", 20),
            (Unit::Ohm, "10 mOhm", 10_000),
            (Unit::Ohm, "10 mohm", 10_000),
            (Unit::Ohm, "1 MOhm", 1_000_000_000_000),
            (Unit::Ohm, "5mΩ", 5_000),
            (Unit::Volt, "-12", -12_000_000),
            (Unit::Volt, "3,3 V", 3_300_000),
            (Unit::Volt, "0,350", 350_000),
            (Unit::Ohm, "5 mr", 5_000),
            (Unit::Ohm, "2 KOHM", 2_000_000_000),
            (Unit::SmallAmpere, "30 uA", 30_000),
            (Unit::Percent, "2.5 %", 25_000),
            (Unit::Density, "30 A/mm²", 30_000_000),
            (Unit::Celsius, "65.5", 65_500),
            (Unit::Micrometre, "25 µm", 25_000),
            (Unit::Micrometre, "1 mil", 25_400),
            (Unit::Farad, "100 nF", 100_000_000),
            (Unit::Farad, "4.7µF", 4_700_000_000),
            (Unit::Farad, "22p", 22_000),
            (Unit::Henry, "0,4 nH", 400_000),
            (Unit::Henry, "0", 0),
            (Unit::Hertz, "1 GHz", 1_000_000_000),
            (Unit::Plain, "4.2", 4_200_000),
            (Unit::Plain, "0.015", 15_000),
        ] {
            assert_eq!(unit.parse(text), Ok(Some(want)), "{text}");
        }
        assert_eq!(Unit::Ampere.parse("  "), Ok(None));
    }

    #[test]
    fn what_is_not_a_value_says_why() {
        for text in ["abc", "2.5 V", "1..2", "A", "2 5 A", "1e400", "NaN", "inf"] {
            let e = Unit::Ampere.parse(text).unwrap_err();
            assert!(e.contains(text), "{e}");
        }
        // a prefix is never read as the other one of the same letter
        for (unit, text) in [
            (Unit::Ohm, "10 MR"),
            (Unit::Volt, "1 MV"),
            (Unit::Ampere, "1 MA"),
            // a bare capacitance is no number of farads
            (Unit::Farad, "100"),
            (Unit::Henry, "0.4"),
            (Unit::Plain, "4 mm"),
        ] {
            assert!(unit.parse(text).is_err(), "{text}");
        }
        let e = Unit::Ampere.parse("1,000 mA").unwrap_err();
        assert!(e.contains("write 1000 or 1.000"), "{e}");
        assert!(Unit::Volt
            .parse("99999999999")
            .unwrap_err()
            .contains("too large"));
        assert!(Unit::Volt
            .parse("0.0000001")
            .unwrap_err()
            .contains("too small"));
    }

    #[test]
    fn a_written_value_reads_back_as_the_same_number() {
        for unit in [
            Unit::Volt,
            Unit::Ampere,
            Unit::SmallAmpere,
            Unit::Ohm,
            Unit::Percent,
            Unit::Density,
            Unit::Celsius,
            Unit::Micrometre,
            Unit::Farad,
            Unit::Henry,
            Unit::Hertz,
            Unit::Plain,
        ] {
            for v in [0, 1, 999, 1_000, 350_000, 3_300_000, 12_000_001, -5_000_000] {
                let text = unit.text(v);
                assert_eq!(unit.parse(&text), Ok(Some(v)), "{unit:?} {text}");
            }
        }
        assert_eq!(Unit::Ampere.text(350_000), "350 mA");
        assert_eq!(Unit::Ohm.text(0), "0 Ohm");
        assert_eq!(Unit::Farad.text(100_000_000), "100 nF");
        assert_eq!(Unit::Plain.text(4_200_000), "4.2");
    }
}
