//! Record stream: each record is a u32 little-endian header (low 24 bits = payload length, high 8 bits = record
//! type) followed by the payload. Type 0 = text `|KEY=VALUE|KEY=VALUE…` terminated by NUL; type 1 = binary (not in the
//! corpus for schematic sheets; kept raw).
//!
//! Text encoding: single-byte (Windows code page); keys prefixed `%UTF8%` repeat a value in UTF-8 – those win.

use std::borrow::Cow;
use tr_model::sch::Props;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Text(Props),
    Binary { kind: u8, data: Vec<u8> },
}

/// Split a stream into records. Damage is an error as in [`split_raw`].
pub fn split(data: &[u8]) -> crate::Result<Vec<Record>> {
    let records = split_raw(data)?.into_iter().map(|(kind, record)| {
        let body = &record[4..];
        if kind == 0 {
            Record::Text(parse_props(body))
        } else {
            Record::Binary {
                kind,
                data: body.to_vec(),
            }
        }
    });
    Ok(records.collect())
}

/// What follows the last record: at most three bytes, too few for a header. Zeros carry nothing; anything else is the
/// rest of a record whose length is damaged.
fn check_tail(data: &[u8], end: usize) -> crate::Result<()> {
    if data[end..].iter().any(|b| *b != 0) {
        return Err(crate::Error::Format(format!(
            "{} byte(s) after the last record at byte {end}",
            data.len() - end
        )));
    }
    Ok(())
}

/// Whether `body` (of a record of `kind`) holds whole records behind its own data: its length is damaged and swallowed
/// them. A text ends at its NUL; what follows a pin's names is not known, so the records may start anywhere there. The
/// numbers before the names can look like a record, so they are not searched when the names can be read.
fn swallowed(kind: u8, body: &[u8]) -> bool {
    match kind {
        0 => body
            .iter()
            .position(|b| *b == 0)
            .is_some_and(|end| only_records(&body[end + 1..])),
        1 => (crate::schlib::pin_names_end(body).unwrap_or(1)..body.len())
            .any(|at| only_records(&body[at..])),
        _ => false,
    }
}

/// Whether `b` is one or more records (a text starts with `|`, a pin with its record number 2) and nothing else but the
/// zeros that may end a stream. The end mark of the last one may be missing: alone behind the damaged record it is a
/// zero as well, which [`check_tail`] lets pass.
fn only_records(mut b: &[u8]) -> bool {
    let mut any = false;
    while let Some((head, rest)) = b.split_first_chunk::<4>() {
        if any && b.iter().all(|b| *b == 0) {
            return true;
        }
        let len = u32::from_le_bytes([head[0], head[1], head[2], 0]) as usize;
        let start: &[u8] = match head[3] {
            0 => b"|",
            1 => &[2, 0, 0, 0],
            _ => return false,
        };
        match rest.split_at_checked(len) {
            Some((body, next)) if body.starts_with(start) => {
                any = true;
                b = next;
            }
            None if len == rest.len() + 1 => return rest.starts_with(start),
            _ => return false,
        }
    }
    any && b.iter().all(|b| *b == 0)
}

/// Split a stream into raw records: (type, full record bytes incl. the 4-byte header, payload range start). A record
/// that runs past the end, bytes left over at the end and a record that holds the ones after it are errors.
pub fn split_raw(data: &[u8]) -> crate::Result<Vec<(u8, &[u8])>> {
    let out = split_raw_lenient(data)?;
    check_tail(data, out.iter().map(|(_, r)| r.len()).sum())?;
    if let Some(i) = out.iter().position(|(kind, r)| swallowed(*kind, &r[4..])) {
        return Err(crate::Error::Format(format!(
            "record {i} is too long, it holds the record(s) after it"
        )));
    }
    Ok(out)
}

/// [`split_raw`] for a stream whose reader would drop every record on an error: only a record that runs past the end is
/// one, the reader reports the rest.
pub(crate) fn split_raw_lenient(data: &[u8]) -> crate::Result<Vec<(u8, &[u8])>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 4 <= data.len() {
        let h = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let end = i + 4 + (h & 0x00FF_FFFF) as usize;
        if end > data.len() {
            return Err(crate::Error::Format(format!(
                "record at byte {i} runs past the end ({end} > {})",
                data.len()
            )));
        }
        out.push(((h >> 24) as u8, &data[i..end]));
        i = end;
    }
    Ok(out)
}

/// Encode one char as Windows-1252, `None` if it has no single-byte form.
pub(crate) fn cp1252_encode(c: char) -> Option<u8> {
    let u = c as u32;
    if u < 0x80 || (0xA0..=0xFF).contains(&u) {
        return Some(u as u8);
    }
    (0x80u8..0xA0).find(|&b| cp1252(b) == c)
}

/// Why [`write_text_record`] cannot hold `p`: a "|" would start the next field and a NUL ends the record, so the rest
/// of the text would be lost without a word. `what` names the object in the message.
pub(crate) fn check_text_record(p: &Props, what: &str) -> crate::Result<()> {
    let bad = |t: &str| t.contains(['|', '\0']);
    let Some((k, v)) = p.0.iter().find(|(k, v)| bad(k) || bad(v)) else {
        return Ok(());
    };
    let mut shown: String = v.chars().take(40).collect();
    if shown.len() < v.len() {
        shown.push('…');
    }
    let k = k.replace(['|', '\0'], "?");
    Err(crate::Error::Format(format!(
        "{what}: {k} {shown:?} holds a \"|\" or a NUL character, which the file cannot store – change the text and save again"
    )))
}

/// Serialise properties as a text record (u32 header, `|K=V…` payload, NUL). Values that Windows-1252 cannot hold are
/// written as `?` plus a `%UTF8%K` copy in UTF-8 (the form the reader merges back).
pub fn write_text_record(p: &Props) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::new();
    for (k, v) in &p.0 {
        let enc: Option<Vec<u8>> = v.chars().map(cp1252_encode).collect();
        let key: Vec<u8> = k
            .chars()
            .map(|c| cp1252_encode(c).unwrap_or(b'?'))
            .collect();
        body.push(b'|');
        body.extend(&key);
        body.push(b'=');
        match enc {
            Some(b) => body.extend(b),
            None => {
                body.extend(v.chars().map(|c| cp1252_encode(c).unwrap_or(b'?')));
                body.extend(b"|%UTF8%");
                body.extend(&key);
                body.push(b'=');
                body.extend(v.as_bytes());
            }
        }
    }
    body.push(0);
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend(body);
    out
}

/// Decode one byte as Windows-1252 (the common Western code page; other code pages come in `%UTF8%` keys).
pub(crate) fn cp1252(b: u8) -> char {
    const HI: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
        0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    if (0x80..0xA0).contains(&b) {
        char::from_u32(HI[(b - 0x80) as usize] as u32).unwrap_or('?')
    } else {
        b as char
    }
}

/// Windows-1252 text; ASCII (the usual case) is borrowed from the record.
fn cp1252_text(b: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(b) {
        Ok(s) if b.is_ascii() => Cow::Borrowed(s),
        _ => Cow::Owned(b.iter().map(|&c| cp1252(c)).collect()),
    }
}

/// The properties of one `|K=V|K=V` payload as [`parse_props`] reads them, borrowed from the record where the text
/// allows: a reader that only looks values up skips two allocations per field (Q-474: the `Components6` records of a
/// board of 10 000 parts took more than half of its read).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct PropsView<'a>(Vec<(Cow<'a, str>, Cow<'a, str>)>);

impl<'a> PropsView<'a> {
    /// Parse a payload; same rules as [`parse_props`].
    pub(crate) fn parse(body: &'a [u8]) -> Self {
        let body = match body.iter().position(|&b| b == 0) {
            Some(n) => &body[..n],
            None => body,
        };
        let mut v: Vec<(Cow<'a, str>, Cow<'a, str>)> = Vec::new();
        let mut utf8: Vec<(Cow<'a, str>, Cow<'a, str>)> = Vec::new();
        for field in body.split(|&b| b == b'|') {
            let Some(eq) = field.iter().position(|&b| b == b'=') else {
                continue;
            };
            let (k, val) = (&field[..eq], &field[eq + 1..]);
            if let Some(rest) = k.strip_prefix(b"%UTF8%") {
                utf8.push((String::from_utf8_lossy(rest), String::from_utf8_lossy(val)));
            } else {
                v.push((cp1252_text(k), cp1252_text(val)));
            }
        }
        for (k, val) in utf8 {
            if let Some(e) = v.iter_mut().find(|(a, _)| *a == k) {
                e.1 = val;
            } else {
                v.push((k, val));
            }
        }
        PropsView(v)
    }

    /// The value of the first key equal to `k` in any case, as [`Props::get`].
    pub(crate) fn get(&self, k: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(a, _)| a.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.as_ref())
    }

    /// As [`Props::get_i64`].
    pub(crate) fn get_i64(&self, k: &str) -> Option<i64> {
        self.get(k).and_then(|v| v.trim().parse().ok())
    }

    /// As [`Props::flag`].
    pub(crate) fn flag(&self, k: &str) -> bool {
        self.get(k).is_some_and(|v| {
            let v = v.trim();
            v == "1" || v.eq_ignore_ascii_case("t") || v.eq_ignore_ascii_case("true")
        })
    }

    /// Has a key that starts with `prefix`?
    pub(crate) fn has_key_from(&self, prefix: &str) -> bool {
        self.0.iter().any(|(k, _)| k.starts_with(prefix))
    }

    /// A view of values that are no longer the bytes of the record.
    pub(crate) fn of_owned(p: Props) -> PropsView<'static> {
        let owned = |(k, v): (String, String)| (Cow::Owned(k), Cow::Owned(v));
        PropsView(p.0.into_iter().map(owned).collect())
    }

    /// The owned properties.
    pub(crate) fn into_props(self) -> Props {
        Props(
            self.0
                .into_iter()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect(),
        )
    }
}

/// Parse a `|K=V|K=V` payload. Order is kept; `%UTF8%K` values replace the value of `K` (and are not kept twice).
pub fn parse_props(body: &[u8]) -> Props {
    PropsView::parse(body).into_props()
}

/// Write `streams` as a compound file shaped like `template` (since R3 writer, LOUT request 22): the template's CFB
/// version (the reference tool writes version 3 – 512-byte sectors – and readers may reject version 4) and the
/// CLSIDs of the root and of every storage. Without a template: version 3, no CLSIDs.
pub fn write_compound_like(
    path: &std::path::Path,
    template: Option<&[u8]>,
    streams: &[(String, Vec<u8>)],
) -> crate::Result<()> {
    std::fs::write(path, compound_like_bytes(template, streams)?)?;
    Ok(())
}

/// [`write_compound_like`] into memory (Q-354: a new library document is held as bytes until its first save).
pub fn compound_like_bytes(
    template: Option<&[u8]>,
    streams: &[(String, Vec<u8>)],
) -> crate::Result<Vec<u8>> {
    use std::io::Write;
    let tpl = template.and_then(|t| cfb::CompoundFile::open(std::io::Cursor::new(t)).ok());
    let version = tpl
        .as_ref()
        .map(|t| t.version())
        .unwrap_or(cfb::Version::V3);
    let clsids: Vec<(String, uuid_bytes::Clsid)> = tpl
        .as_ref()
        .map(|t| {
            t.walk()
                .filter(|e| e.is_storage() || e.is_root())
                .map(|e| (e.path().to_string_lossy().replace('\\', "/"), *e.clsid()))
                .collect()
        })
        .unwrap_or_default();
    let mut c = cfb::CompoundFile::create_with_version(version, std::io::Cursor::new(Vec::new()))?;
    for (name, data) in streams {
        if let Some((dir, _)) = name.rsplit_once('/') {
            if !dir.is_empty() && !c.exists(dir) {
                c.create_storage_all(dir)?;
            }
        }
        c.create_stream(name)?.write_all(data)?;
    }
    for (p, id) in clsids {
        if c.exists(&p) {
            c.set_storage_clsid(&p, id)?;
        }
    }
    c.flush()?;
    Ok(c.into_inner().into_inner())
}

mod uuid_bytes {
    /// The CLSID type of the cfb crate.
    pub type Clsid = uuid::Uuid;
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODIES: [&[u8]; 6] = [
        b"|RECORD=1|Name=R1|LOCKED=TRUE|X=12.5mil|COUNT= 7 |locked=FALSE\0|AFTER=NUL",
        b"|NAME=\x80uro \xe9t\xe9|%UTF8%NAME=\xe2\x82\xacuro \xc3\xa9t\xc3\xa9|%UTF8%NEW=\xc3\xa4|FLAG=t",
        b"no bar|=empty key|KEY=|NOEQ||K=a=b|%UTF8%BAD=\xff\xfe|ONE=1",
        b"|\x9f\x8d=\x81\x8f\x90\x9d|lower=T",
        b"",
        b"|%UTF8%ONLY=x|ONLY=y|only=z",
    ];

    /// The parser before the view (0.8): every key and value decoded into its own string.
    fn parse_props_before(body: &[u8]) -> Props {
        let body = match body.iter().position(|&b| b == 0) {
            Some(n) => &body[..n],
            None => body,
        };
        let mut v: Vec<(String, String)> = Vec::new();
        let mut utf8: Vec<(String, String)> = Vec::new();
        for field in body.split(|&b| b == b'|') {
            if field.is_empty() {
                continue;
            }
            let Some(eq) = field.iter().position(|&b| b == b'=') else {
                continue;
            };
            let k = &field[..eq];
            let val = &field[eq + 1..];
            if let Some(rest) = k.strip_prefix(b"%UTF8%") {
                utf8.push((
                    String::from_utf8_lossy(rest).into_owned(),
                    String::from_utf8_lossy(val).into_owned(),
                ));
            } else {
                v.push((
                    k.iter().map(|&b| cp1252(b)).collect(),
                    val.iter().map(|&b| cp1252(b)).collect(),
                ));
            }
        }
        for (k, val) in utf8 {
            if let Some(e) = v.iter_mut().find(|(a, _)| *a == k) {
                e.1 = val;
            } else {
                v.push((k, val));
            }
        }
        Props(v)
    }

    #[test]
    fn a_props_view_reads_every_record_as_the_owned_props() {
        for body in BODIES {
            let (view, props) = (PropsView::parse(body), parse_props(body));
            assert_eq!(props, parse_props_before(body), "{body:?}");
            assert_eq!(view.clone().into_props(), props, "{body:?}");
            let keys: Vec<String> = props.0.iter().map(|(k, _)| k.clone()).collect();
            for k in keys
                .iter()
                .map(String::as_str)
                .chain(["MISSING", "name", "locked"])
            {
                assert_eq!(view.get(k), props.get(k), "{k} in {body:?}");
                assert_eq!(view.get_i64(k), props.get_i64(k), "{k} in {body:?}");
                assert_eq!(view.flag(k), props.flag(k), "{k} in {body:?}");
            }
        }
    }

    #[test]
    fn mixed_bytes_parse_as_before() {
        let pieces: [&[u8]; 12] = [
            b"|",
            b"=",
            b"K",
            b"k",
            b"1",
            b" ",
            b"\0",
            b"%UTF8%",
            b"\x80",
            b"\xe9",
            b"\xc3\xa9",
            b"\xff",
        ];
        let mut seed = 0x2545_f491_u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as usize % n
        };
        let mut seen = std::collections::HashSet::new();
        for _ in 0..5_000 {
            let mut body = Vec::new();
            for _ in 0..next(24) {
                body.extend_from_slice(pieces[next(pieces.len())]);
            }
            assert_eq!(parse_props(&body), parse_props_before(&body), "{body:?}");
            seen.insert(body);
        }
        // the bodies differ: a generator that stands still would compare the same one again and again
        assert!(seen.len() > 4_000, "{}", seen.len());
    }

    #[test]
    fn a_props_view_decodes_windows_1252_and_lets_utf8_copies_win() {
        let v = PropsView::parse(BODIES[1]);
        assert_eq!(v.get("name"), Some("\u{20ac}uro \u{e9}t\u{e9}"));
        assert_eq!(v.get("NEW"), Some("\u{e4}"));
        assert!(v.flag("FLAG"));
        let v = PropsView::parse(BODIES[0]);
        assert!(matches!(v.0[1].1, Cow::Borrowed("R1")), "ASCII is borrowed");
        assert_eq!((v.get("AFTER"), v.get_i64("count")), (None, Some(7)));
        assert!(v.flag("locked"), "the first key wins in any case");
    }
}
