//! The `UNICODE__` keys of the text records of a board (nets, classes, differential pairs, components, rules).
//!
//! Measured on a board the reference tool saved (net, class with two members, component, clearance rule): a value with
//! a character outside ASCII keeps an approximation in its own key (Windows-1252, `Ř` stored as `R`) and the real text
//! in `UNICODE__<key>` as decimal character codes with commas. Such a record starts AND ends with `UNICODE=EXISTS`,
//! the `UNICODE__` keys stand right before the last one; a record with ASCII values only has none of them. The order of
//! the `UNICODE__` keys follows no rule that was found, the file's own order is kept.
//!
//! Licence: MIT OR Apache-2.0.

use crate::records::{cp1252, cp1252_encode, parse_props, PropsView};
use tr_model::sch::Props;

type Pairs = Vec<(String, String)>;

const MARK: &str = "UNICODE";
const PREFIX: &str = "UNICODE__";

/// The text of a comma list of UTF-16 codes; `None` when it is not one or holds a NUL (which would end the record).
pub(crate) fn decode(codes: &str) -> Option<String> {
    let units: Vec<u16> = (codes.split(','))
        .map(|n| n.trim().parse::<u16>().ok().filter(|n| *n != 0))
        .collect::<Option<_>>()?;
    String::from_utf16(&units).ok()
}

pub(crate) fn encode(text: &str) -> String {
    let codes: Vec<String> = text.encode_utf16().map(|u| u.to_string()).collect();
    codes.join(",")
}

/// `kv` with every `UNICODE__<key>` value put in the place of the value of `<key>` and the `UNICODE` keys gone. A
/// record with a list that cannot be read, or without the key it belongs to, stays as it is.
fn merged(kv: Pairs) -> Pairs {
    let mut out: Pairs = Vec::with_capacity(kv.len());
    let mut real: Pairs = Vec::new();
    for (k, v) in &kv {
        match k.strip_prefix(PREFIX) {
            Some(key) => match decode(v) {
                Some(text) => real.push((key.to_string(), text)),
                None => return kv,
            },
            None if k == MARK => {}
            None => out.push((k.clone(), v.clone())),
        }
    }
    if real.is_empty() {
        return kv;
    }
    let mut at: std::collections::HashMap<String, usize> = Default::default();
    for (i, (k, _)) in out.iter().enumerate() {
        at.entry(k.clone()).or_insert(i);
    }
    for (key, text) in real {
        match at.get(&key) {
            Some(i) => out[*i].1 = text,
            None => return kv,
        }
    }
    out
}

/// The properties of a board text record as the file means them.
pub(crate) fn props(body: &[u8]) -> Props {
    Props(merged(parse_props(body).0))
}

/// [`props`] borrowed from `body`: only a record with a `UNICODE__` key is decoded into strings of its own.
pub(crate) fn view(body: &[u8]) -> PropsView<'_> {
    let v = PropsView::parse(body);
    if v.has_key_from(PREFIX) {
        PropsView::of_owned(Props(merged(v.into_props().0)))
    } else {
        v
    }
}

/// Key / value pairs of a text record body as the file means them; unlike [`props`] it keeps a key without a value.
pub(crate) fn pairs(body: &[u8]) -> Pairs {
    merged(stored(body))
}

/// Key / value pairs of a text record body as they are stored.
fn stored(body: &[u8]) -> Pairs {
    let end = body.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let text: String = body[..end].iter().map(|&b| cp1252(b)).collect();
    text.split('|')
        .filter(|s| !s.is_empty())
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (k.to_string(), v.to_string()),
            None => (kv.to_string(), String::new()),
        })
        .collect()
}

/// The body (`|K=V…` + NUL) of a record that means `kv`. `old` is the body the record had (empty for a new record): a
/// value that did not change keeps the bytes and the `UNICODE__` key it has there.
pub(crate) fn body(old: &[u8], kv: &[(String, String)]) -> crate::Result<Vec<u8>> {
    let err = |m: String| Err(crate::Error::Format(m));
    let old = stored(old);
    let was = merged(old.clone());
    let first = |list: &[(String, String)]| -> std::collections::HashMap<String, String> {
        let pairs = list.iter().rev();
        pairs.map(|(k, v)| (k.clone(), v.clone())).collect()
    };
    let (raw, meant) = (first(&old), first(&was));
    let mut lists: Pairs = Vec::new();
    let mut out: Vec<u8> = Vec::new();
    for (k, v) in kv {
        if k.contains(['|', '=', '\0']) || !k.chars().all(|c| cp1252_encode(c).is_some()) {
            return err(format!("{k}: not a key the board file can store"));
        }
        let kept = raw.get(k).filter(|_| meant.get(k) == Some(v));
        let list = format!("{PREFIX}{k}");
        if kept.map_or(!v.is_ascii(), |_| raw.contains_key(&list)) {
            lists.push((list, encode(v)));
        }
        let shown = kept.unwrap_or(v);
        if shown.contains(['|', '\0']) {
            return err(format!(
                "{k}: the board file cannot store a value with the character '|' or NUL"
            ));
        }
        out.push(b'|');
        out.extend(k.chars().chain(['=']).map(byte));
        out.extend(shown.chars().map(byte));
    }
    if !lists.is_empty() {
        if kv.iter().any(|(k, _)| k == MARK || k.starts_with(PREFIX)) {
            return err(
                "a record with a character code list that cannot be read is not changed".into(),
            );
        }
        let place = |key: &str| old.iter().position(|(k, _)| k == key).unwrap_or(old.len());
        lists.sort_by_key(|(k, _)| place(k));
        let mut marked = format!("|{MARK}=EXISTS").into_bytes();
        marked.append(&mut out);
        for (k, v) in lists {
            marked.push(b'|');
            marked.extend(k.chars().map(byte));
            marked.push(b'=');
            marked.extend(v.bytes());
        }
        marked.extend(format!("|{MARK}=EXISTS").bytes());
        out = marked;
    }
    out.push(0);
    Ok(out)
}

fn byte(c: char) -> u8 {
    cp1252_encode(c).unwrap_or(b'?')
}

/// Set `key` of a record text (with or without its closing NUL) to `value`; `None` removes the key. A `%UTF8%` copy of
/// the old value goes, it would win on reading.
pub(crate) fn set(text: &mut Vec<u8>, key: &str, value: Option<&str>) -> crate::Result<()> {
    let mut kv = pairs(text);
    let copy = |k: &str| {
        let of = k.strip_prefix("%UTF8%");
        of.is_some_and(|k| k.eq_ignore_ascii_case(key))
    };
    kv.retain(|(k, _)| !copy(k));
    let at = (kv.iter()).position(|(k, _)| k.eq_ignore_ascii_case(key));
    match (at, value) {
        (Some(i), Some(v)) => kv[i].1 = v.to_string(),
        (Some(i), None) => drop(kv.remove(i)),
        (None, Some(v)) => kv.push((key.to_string(), v.to_string())),
        (None, None) => {}
    }
    let closed = text.last() == Some(&0);
    *text = body(text, &kv)?;
    if !closed {
        text.pop();
    }
    Ok(())
}

/// Empties `key` of a record text when its real text stands in a copy (`UNICODE__` or `%UTF8%`): a value written to the
/// key alone would lose against the copy on reading.
pub(crate) fn without_copy(text: &mut Vec<u8>, key: &str) -> crate::Result<()> {
    let has = |prefix: &str| {
        let copy = format!("|{prefix}{key}=").into_bytes();
        text.windows(copy.len()).any(|w| w == copy)
    };
    if has(PREFIX) || has("%UTF8%") {
        set(text, key, Some(""))?;
    }
    Ok(())
}

/// Where a new `|KEY=value` of a record text (with or without its closing NUL) is put: after its last key, in a record
/// with `UNICODE__` keys in front of the first of them - they and the closing `UNICODE=EXISTS` stay the last keys.
pub(crate) fn place_of_new_key(text: &[u8]) -> usize {
    let end = text.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let keys = &text[..end];
    let list = format!("|{PREFIX}").into_bytes();
    if let Some(at) = keys.windows(list.len()).position(|w| w == list) {
        return at;
    }
    let close = format!("|{MARK}=EXISTS").into_bytes();
    if keys.len() > close.len() && keys.starts_with(&close) && keys.ends_with(&close) {
        return end - close.len();
    }
    end
}

/// The records of a stream of text records.
pub(crate) fn text_records(data: &[u8]) -> Vec<Props> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= data.len() {
        let n = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let end = (i + 4).saturating_add(n).min(data.len());
        out.push(props(&data[i + 4..end]));
        i = end;
    }
    out
}

/// [`text_records`] borrowed from `data`, for streams whose records are only looked up.
pub(crate) fn text_views(data: &[u8]) -> Vec<PropsView<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= data.len() {
        let n = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let end = (i + 4).saturating_add(n).min(data.len());
        out.push(view(&data[i + 4..end]));
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{place_of_new_key, props, view};

    #[test]
    fn a_view_reads_a_record_as_its_properties() {
        let records: [&[u8]; 6] = [
            b"|UNICODE=EXISTS|A=R|B=2|UNICODE__A=344|UNICODE=EXISTS\0",
            b"|UNICODE=EXISTS|A=R|UNICODE__A=no list|UNICODE=EXISTS",
            b"|UNICODE=EXISTS|A=R|UNICODE__B=344|UNICODE=EXISTS",
            b"|UNICODE=EXISTS|A=1|UNICODE=EXISTS",
            b"|A=\xe9|a=2|%UTF8%A=\xc5\x98\0rest",
            b"",
        ];
        for r in records {
            assert_eq!(view(r).into_props(), props(r), "{r:?}");
        }
        assert_eq!(view(records[0]).get("A"), Some("\u{158}"));
    }

    fn added(record: &[u8]) -> String {
        let mut text = record.to_vec();
        let at = place_of_new_key(&text);
        text.splice(at..at, *b"|NEW=1");
        String::from_utf8(text).unwrap()
    }

    #[test]
    fn a_new_key_stands_in_front_of_the_character_code_lists() {
        assert_eq!(
            added(b"|UNICODE=EXISTS|A=R|B=2|UNICODE__A=344|UNICODE=EXISTS\0"),
            "|UNICODE=EXISTS|A=R|B=2|NEW=1|UNICODE__A=344|UNICODE=EXISTS\0"
        );
        assert_eq!(
            added(b"|UNICODE=EXISTS|A=1|UNICODE=EXISTS"),
            "|UNICODE=EXISTS|A=1|NEW=1|UNICODE=EXISTS"
        );
    }

    #[test]
    fn a_new_key_of_a_record_without_character_codes_is_its_last_key() {
        assert_eq!(added(b"|A=1|B=2\0"), "|A=1|B=2|NEW=1\0");
        assert_eq!(added(b"|A=1"), "|A=1|NEW=1");
        assert_eq!(added(b"|UNICODE=EXISTS\0"), "|UNICODE=EXISTS|NEW=1\0");
        assert_eq!(added(b""), "|NEW=1");
    }
}
