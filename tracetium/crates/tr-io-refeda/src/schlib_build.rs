//! A new schematic library made of many components in one write (Q-488, Design › Make Schematic Library). Every
//! component goes through the writer of a single one ([`crate::schlib::add_schlib_component_with_objects`]) with its
//! self-check; one that cannot be stored is left out and named, the others are still written.
use crate::records;
use crate::schlib::{component_with_objects_bytes, header_props, lib_streams, LibEdit};
use tr_model::sch::{Props, SchFont};

/// A component for [`schlib_of_parts`]; `objects` as for [`crate::schlib::add_schlib_component_with_objects`].
#[derive(Debug, Clone)]
pub struct NewPart {
    pub name: String,
    pub description: String,
    pub objects: Vec<LibEdit>,
}

/// The file bytes of a new library, and what was left out.
#[derive(Debug)]
pub struct BuiltLibrary {
    pub bytes: Vec<u8>,
    /// `(index in parts, why)` of every component that is not in the library.
    pub left_out: Vec<(usize, String)>,
}

/// The longest name of a storage in a compound file.
const MAX_NAME: usize = 31;
/// Streams of the library itself: no component's storage can have their name.
const OWN_STREAMS: [&str; 2] = ["FileHeader", "Storage"];

/// Are two component names the same to a library? The file compares storage names in capitals, character by character
/// (so `µ`, the micro sign, and `μ`, the Greek letter, are one).
pub fn same_name(a: &str, b: &str) -> bool {
    let capital = |c: char| {
        let mut u = c.to_uppercase();
        match (u.next(), u.next()) {
            (Some(one), None) => one,
            _ => c,
        }
    };
    a.chars().map(capital).eq(b.chars().map(capital))
}

/// The start of `s` that takes at most `units` UTF-16 units, as a storage name counts them.
fn start_of(s: &str, units: usize) -> String {
    let mut left = units;
    s.chars()
        .take_while(|c| match left.checked_sub(c.len_utf16()) {
            Some(rest) => {
                left = rest;
                true
            }
            None => false,
        })
        .collect()
}

/// `name` as a component can be stored under it: 1 to 31 UTF-16 units, `_` for the characters a storage name cannot
/// hold, and different from every name in `taken` ([`same_name`]), `_2`, `_3` … added when needed.
pub fn storable_name(name: &str, taken: &[String]) -> String {
    let only_dots = name.trim().chars().all(|c| c == '.');
    let clean: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '!' | '|' => '_',
            '.' if only_dots => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let mut clean = start_of(&clean, MAX_NAME);
    if clean.is_empty() {
        clean = "Component".to_string();
    }
    let is_free = |n: &str| {
        !taken.iter().any(|t| same_name(t, n)) && !OWN_STREAMS.iter().any(|t| same_name(t, n))
    };
    if is_free(&clean) {
        return clean;
    }
    let mut n = 2usize;
    loop {
        let suffix = format!("_{n}");
        let name = start_of(&clean, MAX_NAME.saturating_sub(suffix.len())) + &suffix;
        if is_free(&name) {
            return name;
        }
        n += 1;
    }
}

/// A new library with every component of `parts` (names from [`storable_name`]) and the font table `fonts`, which the
/// `FontID` of their texts count in. An error when no component could be stored: a library is never empty.
pub fn schlib_of_parts(parts: &[NewPart], fonts: &[SchFont]) -> crate::Result<BuiltLibrary> {
    let mut left_out = Vec::new();
    let mut listed: Vec<(&NewPart, String)> = Vec::new();
    // the first one gives the streams that are no component
    let mut template: Option<Vec<u8>> = None;
    let mut streams = Vec::new();
    let mut records_total = 0i64;
    for (i, part) in parts.iter().enumerate() {
        // the component alone in a library of its own, written and read back
        let alone =
            component_with_objects_bytes(None, &part.name, &part.description, &part.objects)
                .and_then(|b| Ok((lib_streams(&b)?, b)));
        let (own, bytes) = match alone {
            Ok(v) => v,
            Err(e) => {
                left_out.push((i, e.to_string()));
                continue;
            }
        };
        let count = header_props(&own)?
            .get("PartCount0")
            .unwrap_or("2")
            .to_string();
        let (data, rest): (Vec<_>, Vec<_>) =
            own.into_iter().partition(|(n, _)| n.ends_with("/Data"));
        for (_, d) in &data {
            let n = i64::try_from(records::split_raw(d)?.len()).unwrap_or(i64::MAX);
            records_total = records_total.saturating_add(n);
        }
        listed.push((part, count));
        if template.is_none() {
            template = Some(bytes);
            streams = rest;
        }
        streams.extend(data);
    }
    let Some(template) = template else {
        let why = left_out
            .first()
            .map_or("no components", |(_, e)| e.as_str());
        return Err(crate::Error::Format(format!("nothing to store ({why})")));
    };
    let mut h = with_fonts(&header_props(&streams)?, fonts);
    h.set("Weight", records_total.to_string());
    h.set("CompCount", listed.len().to_string());
    for (n, (part, count)) in listed.iter().enumerate() {
        h.set(&format!("LibRef{n}"), part.name.clone());
        h.set(&format!("CompDescr{n}"), part.description.clone());
        h.set(&format!("PartCount{n}"), count.clone());
    }
    for (s, d) in &mut streams {
        if s == "/FileHeader" {
            *d = records::write_text_record(&h);
        }
    }
    let bytes = records::compound_like_bytes(Some(&template), &streams)?;
    check(&bytes, &streams, listed.len())?;
    Ok(BuiltLibrary { bytes, left_out })
}

/// The header with `fonts` in the place of its own font table (kept when `fonts` is empty).
fn with_fonts(header: &Props, fonts: &[SchFont]) -> Props {
    if fonts.is_empty() {
        return header.clone();
    }
    let mut table = Props::default();
    for f in fonts {
        f.append_to(&mut table);
    }
    let is_font_key = |k: &str| {
        let stem = k.trim_end_matches(|c: char| c.is_ascii_digit());
        k.eq_ignore_ascii_case("FontIdCount")
            || (stem.len() < k.len()
                && [
                    "Size",
                    "Rotation",
                    "Italic",
                    "Bold",
                    "Underline",
                    "FontName",
                ]
                .iter()
                .any(|s| s.eq_ignore_ascii_case(stem)))
    };
    let mut out = Vec::new();
    for (k, v) in &header.0 {
        if k.eq_ignore_ascii_case("FontIdCount") {
            out.append(&mut table.0);
        } else if !is_font_key(k) {
            out.push((k.clone(), v.clone()));
        }
    }
    out.append(&mut table.0);
    Props(out)
}

/// The library reads back with `count` components whose records are the ones checked one by one.
fn check(bytes: &[u8], streams: &[(String, Vec<u8>)], count: usize) -> crate::Result<()> {
    let (back, notes) = crate::schlib::read_schlib_reported(bytes)?;
    let same = back.iter().all(|c| {
        let path = format!("{}/Data", c.storage);
        streams
            .iter()
            .any(|(n, d)| *n == path && *d == c.records.concat())
    });
    if back.len() != count || !same || !notes.is_empty() {
        return Err(crate::Error::Format(format!(
            "self-check failed: {} of {count} components read back {}",
            back.len(),
            notes.join("; ")
        )));
    }
    Ok(())
}

/// Put the new library `bytes` in the place of the file at `path` in one step: the old file stays whole when the new
/// one cannot be written.
pub fn replace_library(path: &std::path::Path, bytes: &[u8]) -> crate::Result<()> {
    let tmp = crate::temp::Temp::beside(path, "SchLib")?;
    std::fs::write(tmp.path(), bytes)?;
    tmp.replace(path)?;
    Ok(())
}
