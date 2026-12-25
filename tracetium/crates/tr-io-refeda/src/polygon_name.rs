//! The `NAME` of a polygon pour record (`Polygons6`). Boards hold it in two forms: the text itself
//! (`NAME=GND_L02`) or its characters as comma-separated codes (`NAME=71,78,68` = "GND"). RefEDA reads the first and
//! writes the second on every save (measured: it turned our `NAME=Top Layer-GND` into the codes). We write the text
//! where it can be read in only one way, and the codes for every other name.

/// The name held by the value `raw` of the key. A list of numbers that are no printable characters is a plain text
/// ("12" is a name, not a form feed).
pub(crate) fn decode(raw: &str) -> String {
    let units: Option<Vec<u16>> = raw.split(',').map(|c| c.trim().parse().ok()).collect();
    units
        .and_then(|u| String::from_utf16(&u).ok())
        .filter(|name| !name.chars().any(char::is_control))
        .unwrap_or_else(|| raw.to_string())
}

/// The value of the key for `name`: always bytes of the ASCII range. An empty name is stored as an empty value – RefEDA
/// writes pours without a name.
pub(crate) fn encode(name: &str) -> crate::Result<String> {
    if name.contains('|') || name.chars().any(char::is_control) {
        return Err(crate::Error::Format(format!(
            "the polygon name {name:?} may not contain '|' or a control character"
        )));
    }
    if name.is_ascii() && decode(name) == name {
        return Ok(name.to_string());
    }
    let units: Vec<String> = name.encode_utf16().map(|u| u.to_string()).collect();
    Ok(units.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_read_from_its_text_and_from_its_character_codes() {
        for (raw, name) in [
            ("GND_L02_P000", "GND_L02_P000"),
            ("71,78,68", "GND"),
            (
                "77,105,100,45,76,97,121,101,114,32,49,45,71,78,68",
                "Mid-Layer 1-GND",
            ),
            ("", ""),
            ("12", "12"),
            ("1,2", "1,2"),
            ("71,,68", "71,,68"),
            ("71,70000", "71,70000"),
            ("71,55296", "71,55296"), // half of a surrogate pair is no character
        ] {
            assert_eq!(decode(raw), name, "{raw}");
        }
    }

    #[test]
    fn every_name_is_read_back_as_it_was_written() {
        for (name, raw) in [
            ("GND", "GND"),
            ("", ""),
            ("12", "12"),
            ("50", "53,48"), // the plain text would be read as the character "2"
            ("71,78", "55,49,44,55,56"),
            ("Zemní", "90,101,109,110,237"),
            ("měď", "109,283,271"),
            ("\u{1F600}", "55357,56832"),
        ] {
            assert_eq!(encode(name).unwrap(), raw, "{name}");
            assert_eq!(decode(raw), name);
        }
        assert!(encode("a|b").is_err());
        assert!(encode("a\nb").is_err());
    }
}
