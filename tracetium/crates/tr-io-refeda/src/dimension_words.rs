//! The words of a dimension: which keys of its record give the prefix, the suffix, the unit and the form of the value.
//! Measured in the reference tool on records of all kinds.

use tr_dim::{Unit, ValueFormat};

/// The value of a key, `None` when the record does not hold it.
pub(crate) type Get<'a> = &'a dyn Fn(&str) -> Option<&'a str>;

/// The words of a text key. RefEDA reads them from the character codes in `<key>UNIV`, or `UNICODE__<key>`, which keep
/// what the code page of the file cannot hold. The plain key counts only in a record without codes; `None` when the
/// record holds none of the three.
pub(crate) fn words(get: Get, key: &str) -> Option<String> {
    let codes = |k: String| {
        let list = get(&k)?.trim();
        if list.is_empty() {
            return Some(String::new());
        }
        list.split(',')
            .map(|c| c.trim().parse().ok().and_then(char::from_u32))
            .collect::<Option<String>>()
    };
    codes(format!("{key}UNIV"))
        .or_else(|| codes(format!("UNICODE__{key}")))
        .or_else(|| get(key).map(str::to_string))
}

/// Prefix or suffix (`key` = `TEXTPREFIX` / `TEXTSUFFIX`) that the dimension with this record shows.
pub fn dimension_affix(rec: &[(String, String)], key: &str) -> String {
    let get = |k: &str| rec.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    words(&get, key).unwrap_or_default()
}

/// How the dimension of this kind shows its value. `mils`: the unit of the board, for an automatic unit.
pub(crate) fn value_format(get: Get, kind: u8, mils: bool) -> ValueFormat {
    let word = |k: &str| get(k).map(str::trim);
    let (unit, short) = match word("TEXTDIMENSIONUNIT") {
        Some("Mils") => (Unit::Mils, "mil"),
        Some("AutomaticUnit") if mils => (Unit::Mils, "mil"),
        Some("Inches") => (Unit::Inches, "in"),
        Some("Centimeters") => (Unit::Centimeters, "cm"),
        Some("Meters") => (Unit::Meters, "m"),
        _ => (Unit::Millimeters, "mm"),
    };
    let form = words(get, "TEXTFORMAT");
    let form = form.as_deref().map(str::trim);
    let after = match (kind, form) {
        (_, Some("")) => None,
        // an angle has only two forms, and always whole degrees
        (2, Some("10")) => Some(String::new()),
        (2, _) => Some("°".into()),
        // the file says "mil" whatever the unit is
        (_, None | Some("10")) => Some(String::new()),
        (_, Some("10mil")) => Some(short.into()),
        (_, Some("10 (mil)")) => Some(format!(" ({short})")),
        _ => None,
    };
    let prefix = match kind {
        // the sign of a diameter cannot be changed
        9 | 10 => "ø ".into(),
        // RefEDA adds this prefix to a radius whose record names none
        3 => words(get, "TEXTPREFIX").unwrap_or_else(|| "R ".into()),
        _ => words(get, "TEXTPREFIX").unwrap_or_default(),
    };
    let suffix = words(get, "TEXTSUFFIX").unwrap_or_default();
    let precision = word("TEXTPRECISION").and_then(|v| v.parse().ok());
    ValueFormat {
        prefix,
        no_value: after.is_none(),
        // the unit of the form stands before the suffix
        suffix: after.unwrap_or_default() + &suffix,
        unit,
        precision: if kind == 2 { 0 } else { precision.unwrap_or(2) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::mm;

    fn shown(kind: u8, keys: &[(&str, &str)]) -> String {
        let get = |k: &str| keys.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
        let f = value_format(&get, kind, true);
        if kind == 2 {
            f.angle(45.678)
        } else {
            f.length(mm(25.4) as f64)
        }
    }

    #[test]
    fn the_form_of_a_length_has_four_values() {
        for (form, unit, want) in [
            ("10", "Millimeters", "25.40"),
            ("10mil", "Millimeters", "25.40mm"),
            ("10 (mil)", "Millimeters", "25.40 (mm)"),
            ("10mil", "Inches", "1.00in"),
            ("10 (mil)", "AutomaticUnit", "1000.00 (mil)"),
            ("", "Millimeters", ""),
            ("10mm", "Millimeters", ""),
        ] {
            let keys = [("TEXTFORMAT", form), ("TEXTDIMENSIONUNIT", unit)];
            for kind in [1, 5, 6] {
                assert_eq!(shown(kind, &keys), want, "{form} {unit}");
            }
        }
        assert_eq!(shown(1, &[]), "25.40");
    }

    #[test]
    fn prefix_and_suffix_stand_around_the_value_and_its_unit() {
        for (form, want) in [
            ("10mil", "a25.40mmb"),
            ("10 (mil)", "a25.40 (mm)b"),
            ("", "ab"),
        ] {
            let keys = [
                ("TEXTFORMAT", form),
                ("TEXTPREFIX", "a"),
                ("TEXTSUFFIX", "b"),
            ];
            assert_eq!(shown(1, &keys), want);
        }
    }

    #[test]
    fn an_angle_is_cut_to_whole_degrees_in_every_form() {
        for (form, want) in [("%d°", "45°"), ("%.1f", "45°"), ("10", "45"), ("", "")] {
            let keys = [("TEXTFORMAT", form), ("TEXTPRECISION", "3")];
            assert_eq!(shown(2, &keys), want, "{form}");
        }
    }

    #[test]
    fn the_character_codes_decide_about_the_prefix_and_the_suffix() {
        let keys = [
            ("TEXTPREFIX", "a"),
            ("TEXTPREFIXUNIV", "76,61"),
            ("TEXTSUFFIX", "b"),
            ("TEXTSUFFIXUNIV", ""),
        ];
        assert_eq!(shown(1, &keys), "L=25.40");
        assert_eq!(shown(3, &keys), "L=25.40");
        assert_eq!(shown(9, &keys), "ø 25.40");
        // without codes, or with damaged ones, the plain key
        let keys = [("TEXTPREFIX", "a"), ("TEXTPREFIXUNIV", "76,x")];
        assert_eq!(shown(1, &keys), "a25.40");
        assert_eq!(shown(3, &[]), "R 25.40");
        let rec = keys.map(|(k, v)| (k.to_string(), v.to_string()));
        assert_eq!(dimension_affix(&rec, "TEXTPREFIX"), "a");
        assert_eq!(dimension_affix(&rec, "TEXTSUFFIX"), "");
    }
}
