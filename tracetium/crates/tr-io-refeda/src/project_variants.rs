//! Editing the assembly variants of a project file (`[ProjectVariantN]` sections, QUEUE Q-494): add, copy, rename and
//! remove a variant, fit or leave out a part, give a part another parameter value. Pure text functions – every line
//! that a change does not concern stays byte for byte, also keys this program does not know.
//!
//! What is written follows measured files of the reference tool: the keys and their order in a new section, a new
//! `UniqueId` for a new variant and for a copy, a copy in front of its source, numbers without a gap after a removal, the
//! sections behind the documents, one row for a part of several gates, a `Kind=0` row for a fitted part with other values
//! (`AlternatePart` = its own Comment, empty without one) with the parameter rows right behind it, and that a part left
//! out changes only its `Kind`, so its values are back when it is fitted again. Alternate parts (`Kind=2`) are read and
//! kept, never made or changed.
//!
//! Our choice: `CurrentVariant` follows a renamed variant (the reference tool drops the line). UNVERIFIED: the link of a
//! part of a repeated sheet, and of a part of more than two gates.

use crate::project::{line_end, numbered};
use std::ops::Range;

/// The part a variant row is written for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VariantPart {
    pub designator: String,
    /// `\<sheet symbol unique id>…\<part unique id>`.
    pub uid_path: String,
}

/// A line without its end, blanks and a byte order mark – as the reader sees it.
fn seen(raw: &str) -> &str {
    raw.trim().trim_start_matches('\u{feff}')
}

/// `<prefix>N` of `<prefix>N=value`, with the value.
fn row<'a>(raw: &'a str, prefix: &str) -> Option<(u32, &'a str)> {
    let (k, v) = seen(raw).split_once('=')?;
    let n = k.strip_prefix(prefix)?;
    let digits = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| n.parse().ok()).flatten().map(|n| (n, v))
}

/// The value of `name` in `name=value|name=value` (without regard to capital letters, as the reader).
fn field<'a>(fields: &'a str, name: &str) -> Option<&'a str> {
    fields
        .split('|')
        .filter_map(|f| f.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v)
}

/// `fields` with the values of `set` put in: a field that is there keeps its place and the way its name is written,
/// one that is not there goes to the end. Fields this program does not know stay as they are.
fn patch(fields: &str, set: &[(&str, &str)]) -> String {
    let mut done = vec![false; set.len()];
    let mut out: Vec<String> = fields
        .split('|')
        .map(|f| {
            let Some((k, _)) = f.split_once('=') else {
                return f.to_string();
            };
            match set.iter().position(|(n, _)| k.eq_ignore_ascii_case(n)) {
                Some(i) if !done[i] => {
                    done[i] = true;
                    format!("{k}={}", set[i].1)
                }
                _ => f.to_string(),
            }
        })
        .collect();
    let missing = set.iter().zip(done).filter(|(_, d)| !d);
    out.extend(missing.map(|((n, v), _)| format!("{n}={v}")));
    out.join("|")
}

/// `<prefix>N=` with a number N that does not fit into a row number: the reader sees that row, the editor cannot
/// number it.
fn too_high(raw: &str, prefix: &str) -> bool {
    let n = seen(raw)
        .split_once('=')
        .and_then(|(k, _)| k.strip_prefix(prefix));
    n.is_some_and(|n| {
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_err()
    })
}

/// The project text by lines, each with its line end.
struct Lines {
    lines: Vec<String>,
    eol: &'static str,
}

impl Lines {
    fn new(text: &str) -> Lines {
        Lines {
            lines: text.split_inclusive('\n').map(str::to_string).collect(),
            eol: line_end(text),
        }
    }

    fn text(self) -> String {
        self.lines.concat()
    }

    /// Put a line in front of line `at`.
    fn insert(&mut self, at: usize, content: &str) {
        if let Some(prev) = at.checked_sub(1).and_then(|i| self.lines.get_mut(i)) {
            if !prev.ends_with('\n') {
                prev.push_str(self.eol);
            }
        }
        self.lines.insert(at, format!("{content}{}", self.eol));
    }

    /// Replace the content of a line; what stands around it (blanks, line end) stays.
    fn replace(&mut self, at: usize, content: &str) {
        let raw = &self.lines[at];
        let old = seen(raw);
        let from = raw.find(old).unwrap_or(0);
        self.lines[at] = format!("{}{content}{}", &raw[..from], &raw[from + old.len()..]);
    }

    /// The lines of each `[<base>N]` section, header included, blank lines at its end left out.
    fn sections(&self, base: &str) -> Vec<(u32, Range<usize>)> {
        let mut out: Vec<(u32, Range<usize>)> = Vec::new();
        let mut open: Option<(u32, usize)> = None;
        let end = |from: usize, to: usize| {
            let blank = |l: &&String| l.trim().is_empty();
            from..to - self.lines[from..to].iter().rev().take_while(blank).count()
        };
        for (i, raw) in self.lines.iter().enumerate() {
            let line = seen(raw);
            if !line.starts_with('[') {
                continue;
            }
            if let Some((n, from)) = open.take() {
                out.push((n, end(from, i)));
            }
            let sec = line.trim_matches(|c| c == '[' || c == ']');
            if numbered(sec, base) {
                let n = sec[base.len()..].parse().unwrap_or(u32::MAX);
                open = Some((n, i));
            }
        }
        if let Some((n, from)) = open {
            out.push((n, end(from, self.lines.len())));
        }
        out
    }

    /// Put a variant section in front of line `at`, set apart by blank lines when the file does so.
    fn insert_section(&mut self, mut at: usize, n: u32, body: &[String]) {
        let blank = self.lines.iter().any(|x| x.trim().is_empty());
        if blank && at > 0 && !self.lines[at - 1].trim().is_empty() {
            self.insert(at, "");
            at += 1;
        }
        self.insert(at, &format!("[ProjectVariant{n}]"));
        for line in body {
            at += 1;
            self.insert(at, line);
        }
        if blank && self.lines.get(at + 1).is_some_and(|x| !x.trim().is_empty()) {
            self.insert(at + 1, "");
        }
    }

    fn variant(&self, index: usize) -> Result<Range<usize>, String> {
        let all = self.sections("ProjectVariant");
        let r = all.get(index).map(|(_, r)| r.clone());
        r.ok_or_else(|| "the project file has no such variant any more".to_string())
    }

    /// Set `<key>=<value>` of a section: the line that is there, else a new one in front of line `at`.
    fn set_key(&mut self, sec: &Range<usize>, key: &str, value: &str, at: usize) {
        let new = format!("{key}={value}");
        let is = |raw: &String| seen(raw).split_once('=').is_some_and(|(k, _)| k == key);
        match self.lines[sec.clone()].iter().position(is) {
            Some(i) if seen(&self.lines[sec.start + i]) != new => self.replace(sec.start + i, &new),
            Some(_) => {}
            None => self.insert(at, &new),
        }
    }

    /// The highest number of the `<prefix>N` rows of a section.
    fn highest(&self, sec: &Range<usize>, prefix: &str) -> u32 {
        let rows = self.lines[sec.clone()].iter();
        rows.filter_map(|l| row(l, prefix))
            .map(|(n, _)| n)
            .max()
            .unwrap_or(0)
    }

    /// The line after the last `<prefix>N` row of a section.
    fn after_rows(&self, sec: &Range<usize>, prefix: &str) -> Option<usize> {
        let rows = &self.lines[sec.clone()];
        let last = rows.iter().rposition(|l| row(l, prefix).is_some())?;
        Some(sec.start + last + 1)
    }

    /// The line after `<key>=…` of a section.
    fn after_key(&self, sec: &Range<usize>, key: &str) -> Option<usize> {
        let is = |l: &String| seen(l).split_once('=').is_some_and(|(k, _)| k == key);
        let at = self.lines[sec.clone()].iter().position(is)?;
        Some(sec.start + at + 1)
    }

    /// A section whose rows can be edited: a number stands for one row only (else it is a damaged file, and the row
    /// that would change is not known), and every number fits (else a row the reader sees could not be changed).
    fn sound(&self, index: usize) -> Result<Range<usize>, String> {
        let sec = self.variant(index)?;
        for p in ["Variation", "ParamVariation", "ParamDesignator"] {
            if let Some(raw) = self.lines[sec.clone()].iter().find(|l| too_high(l, p)) {
                let key = seen(raw).split_once('=').map_or("", |(k, _)| k);
                return Err(format!(
                    "the project file has a row {key} in this variant, a number too high to change"
                ));
            }
            let mut seen = std::collections::BTreeSet::new();
            let rows = self.lines[sec.clone()].iter().filter_map(|l| row(l, p));
            if let Some((n, _)) = rows.into_iter().find(|(n, _)| !seen.insert(*n)) {
                return Err(format!(
                    "the project file has two rows {p}{n} in this variant"
                ));
            }
        }
        Ok(sec)
    }

    /// Take the rows with number `n` of `prefixes` out of a section and close the gap.
    fn remove_rows(&mut self, index: usize, prefixes: &[&str], n: u32) -> Result<(), String> {
        let sec = self.variant(index)?;
        for i in sec.rev() {
            for p in prefixes {
                match row(&self.lines[i], p).map(|(k, _)| k) {
                    Some(k) if k == n => {
                        self.lines.remove(i);
                        break;
                    }
                    Some(k) if k > n => {
                        let v = row(&self.lines[i], p).map_or("", |(_, v)| v);
                        let new = format!("{p}{}={v}", k - 1);
                        self.replace(i, &new);
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Write the count of `<prefix>N` rows after a change.
    fn recount(&mut self, index: usize, count_key: &str, prefix: &str) -> Result<(), String> {
        let sec = self.variant(index)?;
        let n = self.highest(&sec, prefix).to_string();
        self.set_key(&sec, count_key, &n, sec.end);
        Ok(())
    }

    /// The numbers and values of the `VariationN` rows of a part.
    fn variations(&self, sec: &Range<usize>, designator: &str) -> Vec<(u32, String)> {
        let rows = self.lines[sec.clone()].iter();
        rows.filter_map(|l| row(l, "Variation"))
            .filter(|(_, v)| field(v, "Designator") == Some(designator))
            .map(|(n, v)| (n, v.to_string()))
            .collect()
    }

    /// The value the parameter rows give a parameter of a part.
    fn param_value(&self, sec: &Range<usize>, designator: &str, name: &str) -> Option<String> {
        let mine = self.param_rows(sec, designator, Some(name));
        let mut rows = self.lines[sec.clone()].iter();
        let v = rows.find_map(|l| row(l, "ParamVariation").filter(|(n, _)| mine.contains(n)))?;
        field(v.1, "VariantValue").map(str::to_string)
    }

    /// The numbers of the parameter rows of a part: all, or those of one parameter.
    fn param_rows(&self, sec: &Range<usize>, designator: &str, name: Option<&str>) -> Vec<u32> {
        let rows = &self.lines[sec.clone()];
        rows.iter()
            .filter_map(|l| row(l, "ParamDesignator"))
            .filter(|(_, d)| *d == designator)
            .map(|(n, _)| n)
            .filter(|n| {
                name.is_none()
                    || rows
                        .iter()
                        .filter_map(|l| row(l, "ParamVariation"))
                        .any(|(k, v)| k == *n && field(v, "ParameterName") == name)
            })
            .collect()
    }
}

/// Text that fits into one line of the project file.
fn one_line(what: &str, s: &str) -> Result<(), String> {
    match s.chars().any(char::is_control) {
        true => Err(format!(
            "{what} may not hold a line break or a control character"
        )),
        false => Ok(()),
    }
}

/// Text that fits between the `|` of a row.
fn one_field(what: &str, s: &str) -> Result<(), String> {
    one_line(what, s)?;
    match s.contains('|') {
        true => Err(format!("{what} may not hold the character |")),
        false => Ok(()),
    }
}

/// Is `name` a name variant `index` (None = a new one) can have? Names are unique without regard to capital letters:
/// the current variant and the outputs find a variant by its name (our choice).
pub fn check_name(text: &str, index: Option<usize>, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a variant needs a name".into());
    }
    one_line("the name of a variant", name)?;
    if name.eq_ignore_ascii_case("[No Variations]") {
        return Err("[No Variations] is the project without a variant".into());
    }
    let same = |v: &crate::project::ProjectVariant| v.name.to_lowercase() == name.to_lowercase();
    let taken = crate::project::parse_variants(text)
        .iter()
        .enumerate()
        .any(|(i, v)| Some(i) != index && same(v));
    match taken {
        true => Err(format!("there is a variant \"{name}\" already")),
        false => Ok(name.to_string()),
    }
}

/// Put a new section behind the last variant, else behind the last document (a file must not end with a document
/// section, and a project of the reference tool has its variants there), else at the end.
fn append_section(l: &mut Lines, body: &[String]) -> Result<(), String> {
    let all = l.sections("ProjectVariant");
    let highest = all.iter().map(|(n, _)| *n).max().unwrap_or(0);
    let n = highest.checked_add(1).ok_or(HIGH)?;
    let after = all
        .last()
        .or(l.sections("Document").last())
        .map(|(_, r)| r.end);
    l.insert_section(after.unwrap_or(l.lines.len()), n, body);
    Ok(())
}

const HIGH: &str = "a variant of this project file has a number that is too high";

/// Project text with one more variant, in which every part is fitted. `id` = its new unique id.
pub fn add_variant(text: &str, name: &str, id: &str) -> Result<String, String> {
    let name = check_name(text, None, name)?;
    let mut l = Lines::new(text);
    let body = [
        format!("UniqueId={id}"),
        format!("Description={name}"),
        "AllowFabrication=0".to_string(),
        "ParameterCount=0".to_string(),
        "VariationCount=0".to_string(),
        "ParamVariationCount=0".to_string(),
    ];
    append_section(&mut l, &body)?;
    Ok(l.text())
}

/// Project text with a copy of variant `index` in front of it; the numbers from there on move up by one. `id` = the
/// new unique id of the copy.
pub fn copy_variant(text: &str, index: usize, name: &str, id: &str) -> Result<String, String> {
    let name = check_name(text, None, name)?;
    let mut l = Lines::new(text);
    let sec = l.variant(index)?;
    let mut body: Vec<String> = l.lines[sec.start + 1..sec.end]
        .iter()
        .map(|raw| raw.trim_end_matches(['\r', '\n']).to_string())
        .collect();
    let (mut named, mut known) = (false, false);
    for line in &mut body {
        let Some((k, _)) = line.trim().split_once('=') else {
            continue;
        };
        if k == "Description" {
            (*line, named) = (format!("{k}={name}"), true);
        } else if k.eq_ignore_ascii_case("UniqueId") {
            (*line, known) = (format!("{k}={id}"), true);
        }
    }
    if !named {
        body.insert(0, format!("Description={name}"));
    }
    if !known {
        body.insert(0, format!("UniqueId={id}"));
    }
    let all = l.sections("ProjectVariant");
    let number = all[index].0;
    for (n, r) in all.iter().filter(|(n, _)| *n >= number) {
        let up = n.checked_add(1).ok_or(HIGH)?;
        l.replace(r.start, &format!("[ProjectVariant{up}]"));
    }
    l.insert_section(sec.start, number, &body);
    Ok(l.text())
}

/// Let `CurrentVariant` of `[Design]` follow variant `old`: its new name, or no line when it is gone.
fn follow_current(l: &mut Lines, old: &str, new: Option<&str>) {
    let mut design = false;
    for i in 0..l.lines.len() {
        let line = seen(&l.lines[i]);
        if line.starts_with('[') {
            design = line.eq_ignore_ascii_case("[Design]");
        } else if design && line.split_once('=') == Some(("CurrentVariant", old)) {
            match new {
                Some(n) => l.replace(i, &format!("CurrentVariant={n}")),
                None => drop(l.lines.remove(i)),
            }
            return;
        }
    }
}

fn name_of(text: &str, index: usize) -> String {
    let all = crate::project::parse_variants(text);
    all.into_iter()
        .nth(index)
        .map(|v| v.name)
        .unwrap_or_default()
}

/// Project text with variant `index` renamed.
pub fn rename_variant(text: &str, index: usize, name: &str) -> Result<String, String> {
    let name = check_name(text, Some(index), name)?;
    let mut l = Lines::new(text);
    let sec = l.variant(index)?;
    l.set_key(&sec, "Description", &name, sec.start + 1);
    follow_current(&mut l, &name_of(text, index), Some(&name));
    Ok(l.text())
}

/// Project text without variant `index`; the variants behind it move up by one number.
pub fn remove_variant(text: &str, index: usize) -> Result<String, String> {
    let mut l = Lines::new(text);
    let mut sec = l.variant(index)?;
    let all = l.sections("ProjectVariant");
    let gone = all[index].0;
    let twice = all.iter().filter(|(n, _)| *n == gone).count() > 1;
    for (n, r) in &all {
        if !twice && *n > gone && *n != u32::MAX {
            l.replace(r.start, &format!("[ProjectVariant{}]", n - 1));
        }
    }
    // the blank lines behind the section go with it
    while l.lines.get(sec.end).is_some_and(|x| x.trim().is_empty()) {
        sec.end += 1;
    }
    l.lines.drain(sec);
    follow_current(&mut l, &name_of(text, index), None);
    Ok(l.text())
}

/// Project text with a part fitted or not fitted in variant `index`; the values it has there stay. A part with an
/// alternate part is refused.
pub fn set_fitted(
    text: &str,
    index: usize,
    part: &VariantPart,
    fitted: bool,
) -> Result<String, String> {
    let des = check_part(part)?;
    let mut l = Lines::new(text);
    let sec = l.sound(index)?;
    let rows = l.variations(&sec, des);
    refuse_unknown(&rows, des)?;
    let out = rows.iter().any(|(_, v)| field(v, "Kind") == Some("1"));
    if out != fitted {
        return Ok(text.to_string());
    }
    let own = l.param_value(&sec, des, "Comment").unwrap_or_default();
    match (fitted, l.param_rows(&sec, des, None).is_empty()) {
        (true, true) => remove_variations(&mut l, index, des)?,
        (true, false) => put_variation(&mut l, index, part, 0, &own, false)?,
        (false, _) => put_variation(&mut l, index, part, 1, &own, false)?,
    }
    read_back(l, index, |v| v.not_fitted.contains(des) != fitted)
}

fn check_part(part: &VariantPart) -> Result<&str, String> {
    let des = part.designator.as_str();
    one_field("a designator", des)?;
    one_field("a unique id", &part.uid_path)?;
    if des.is_empty() || des.trim() != des {
        return Err("a part without a designator cannot vary".into());
    }
    Ok(des)
}

/// Only rows of a part that is fitted with other values (`Kind=0`) or left out (`Kind=1`) are changed: an alternate
/// part, a kind this program does not know or a row without one would be turned into another state.
fn refuse_unknown(rows: &[(u32, String)], des: &str) -> Result<(), String> {
    for (_, v) in rows {
        match field(v, "Kind") {
            Some("0" | "1") => {}
            Some("2") => return Err(format!("{des} has an alternate part in this variant")),
            Some(k) => {
                return Err(format!(
                    "{des} has a row of kind {k} in this variant, which this program cannot change"
                ))
            }
            None => {
                return Err(format!(
                "{des} has a row without a kind in this variant, which this program cannot change"
            ))
            }
        }
    }
    Ok(())
}

/// Take the `VariationN` rows of a part away.
fn remove_variations(l: &mut Lines, index: usize, des: &str) -> Result<(), String> {
    let mut rows: Vec<u32> = l
        .variations(&l.variant(index)?, des)
        .iter()
        .map(|r| r.0)
        .collect();
    if rows.is_empty() {
        return Ok(());
    }
    rows.sort_unstable();
    for n in rows.into_iter().rev() {
        l.remove_rows(index, &["Variation"], n)?;
    }
    l.recount(index, "VariationCount", "Variation")
}

/// Take the parameter rows of a part away: all, or those of one parameter.
fn remove_params(l: &mut Lines, index: usize, des: &str, name: Option<&str>) -> Result<(), String> {
    let mut rows = l.param_rows(&l.variant(index)?, des, name);
    if rows.is_empty() {
        return Ok(());
    }
    rows.sort_unstable();
    for n in rows.into_iter().rev() {
        l.remove_rows(index, &["ParamVariation", "ParamDesignator"], n)?;
    }
    l.recount(index, "ParamVariationCount", "ParamDesignator")
}

/// Write the `VariationN` row of a part: in the one it has only its `Kind` (and `AlternatePart` when `name_it`), the
/// other fields stay; else a new row behind the last one.
fn put_variation(
    l: &mut Lines,
    index: usize,
    part: &VariantPart,
    kind: u8,
    alternate: &str,
    name_it: bool,
) -> Result<(), String> {
    let sec = l.variant(index)?;
    let (des, uid) = (&part.designator, &part.uid_path);
    let content = |n: u32| {
        format!(
            "Variation{n}=Designator={des}|UniqueId={uid}|Kind={kind}|AlternatePart={alternate}"
        )
    };
    if let Some((n, old)) = l.variations(&sec, des).first() {
        let kind = kind.to_string();
        let mut set = vec![("Kind", kind.as_str())];
        if name_it {
            set.push(("AlternatePart", alternate));
        }
        let new = format!("Variation{n}={}", patch(old, &set));
        let is = |raw: &String| row(raw, "Variation").is_some_and(|(k, _)| k == *n);
        if let Some(i) = l.lines[sec.clone()].iter().position(is) {
            if seen(&l.lines[sec.start + i]) != new {
                l.replace(sec.start + i, &new);
            }
        }
        return Ok(());
    }
    let n = next(l.highest(&sec, "Variation"))?;
    let at = l
        .after_rows(&sec, "Variation")
        .max(l.after_rows(&sec, "ParamDesignator"))
        .or_else(|| l.after_key(&sec, "VariationCount"))
        .unwrap_or(sec.end);
    l.insert(at, &content(n));
    l.recount(index, "VariationCount", "Variation")
}

/// The changed text, when the reader finds in it what was asked for.
fn read_back(
    l: Lines,
    index: usize,
    ok: impl Fn(&crate::project::ProjectVariant) -> bool,
) -> Result<String, String> {
    let text = l.text();
    let all = crate::project::parse_variants(&text);
    match all.get(index).is_some_and(ok) {
        true => Ok(text),
        false => Err("the rows of this variant are damaged".into()),
    }
}

fn next(highest: u32) -> Result<u32, String> {
    highest
        .checked_add(1)
        .ok_or_else(|| "a row of this variant has a number that is too high".to_string())
}

/// Project text with the value a parameter of a part has in variant `index`; None = the value of the schematic. A part
/// that is not fitted or has an alternate part is refused.
pub fn set_parameter(
    text: &str,
    index: usize,
    part: &VariantPart,
    name: &str,
    value: Option<&str>,
) -> Result<String, String> {
    let des = check_part(part)?;
    one_field("the name of a parameter", name)?;
    if name.is_empty() || name.contains('=') || name.trim() != name {
        return Err("a parameter needs a name without the character =".into());
    }
    let value = value.map(str::trim);
    one_field("a value", value.unwrap_or_default())?;
    let mut l = Lines::new(text);
    let sec = l.sound(index)?;
    let rows = l.variations(&sec, des);
    refuse_unknown(&rows, des)?;
    if rows.iter().any(|(_, v)| field(v, "Kind") == Some("1")) {
        return Err(format!("{des} is not fitted in this variant"));
    }
    let of = |t: &str| -> Option<String> {
        let all = crate::project::parse_variants(t);
        all.get(index)?.params.get(des)?.get(name).cloned()
    };
    if of(text).as_deref() == value {
        return Ok(text.to_string());
    }
    match value {
        Some(value) => {
            if rows.is_empty() {
                let own = l.param_value(&sec, des, "Comment").unwrap_or_default();
                put_variation(&mut l, index, part, 0, &own, true)?;
            }
            put_param(&mut l, index, des, name, value)?;
        }
        None => remove_params(&mut l, index, des, Some(name))?,
    }
    // the row of the part goes with its last value, and names the Comment it has here
    let sec = l.variant(index)?;
    if l.param_rows(&sec, des, None).is_empty() {
        remove_variations(&mut l, index, des)?;
    } else if name == "Comment" {
        put_variation(&mut l, index, part, 0, value.unwrap_or_default(), true)?;
    }
    read_back(l, index, |v| {
        let own = v.params.get(des).and_then(|p| p.get(name));
        own.map(String::as_str) == value
    })
}

/// Write a parameter row pair: in the one that is there only its `VariantValue`, the other fields stay; else a new pair
/// behind the last one.
fn put_param(
    l: &mut Lines,
    index: usize,
    des: &str,
    name: &str,
    value: &str,
) -> Result<(), String> {
    let sec = l.variant(index)?;
    let rows = l.param_rows(&sec, des, Some(name));
    let content = |n: u32| format!("ParamVariation{n}=ParameterName={name}|VariantValue={value}");
    if !rows.is_empty() {
        for i in sec {
            if let Some((n, old)) = row(&l.lines[i], "ParamVariation") {
                if rows.contains(&n) {
                    let new = format!(
                        "ParamVariation{n}={}",
                        patch(old, &[("VariantValue", value)])
                    );
                    if seen(&l.lines[i]) != new {
                        l.replace(i, &new);
                    }
                }
            }
        }
        return Ok(());
    }
    // behind the other values of the part, else behind its row
    let is = |raw: &String| {
        row(raw, "ParamDesignator").is_some_and(|(_, d)| d == des)
            || row(raw, "Variation").is_some_and(|(_, v)| field(v, "Designator") == Some(des))
    };
    let last = l.lines[sec.clone()].iter().rposition(is);
    let at = last.map_or(sec.end, |i| sec.start + i + 1);
    // the pairs count in the order of the file; a file with another order gets the next free number
    let number = |raw: &String| {
        row(raw, "ParamVariation")
            .or(row(raw, "ParamDesignator"))
            .map(|(n, _)| n)
    };
    let before = l.lines[sec.start..at]
        .iter()
        .filter_map(number)
        .max()
        .unwrap_or(0);
    let behind = l.lines[at..sec.end].iter().filter_map(number).min();
    let highest = l
        .highest(&sec, "ParamVariation")
        .max(l.highest(&sec, "ParamDesignator"));
    next(highest)?;
    let n = match behind {
        Some(b) if before < b => {
            for i in at..sec.end {
                for p in ["ParamVariation", "ParamDesignator"] {
                    if let Some((k, v)) = row(&l.lines[i], p) {
                        let up = format!("{p}{}={v}", k + 1);
                        l.replace(i, &up);
                        break;
                    }
                }
            }
            before + 1
        }
        _ => highest + 1,
    };
    l.insert(at, &content(n));
    l.insert(at + 1, &format!("ParamDesignator{n}={des}"));
    l.recount(index, "ParamVariationCount", "ParamDesignator")
}

/// Project text without any row of a part in variant `index` (a part that is not in the design any more).
pub fn forget_part(text: &str, index: usize, designator: &str) -> Result<String, String> {
    let mut l = Lines::new(text);
    l.sound(index)?;
    remove_variations(&mut l, index, designator)?;
    remove_params(&mut l, index, designator, None)?;
    Ok(l.text())
}
