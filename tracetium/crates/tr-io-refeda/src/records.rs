//! Record stream: each record is a u32 little-endian header (low 24 bits = payload length, high 8 bits = record
//! type) followed by the payload. Type 0 = text `|KEY=VALUE|KEY=VALUE…` terminated by NUL; type 1 = binary (not in the
//! corpus for schematic sheets; kept raw).
//!
//! Text encoding: single-byte (Windows code page); keys prefixed `%UTF8%` repeat a value in UTF-8 – those win.

use tr_model::sch::Props;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Text(Props),
    Binary { kind: u8, data: Vec<u8> },
}

/// Split a stream into records. A truncated tail is reported as an error.
pub fn split(data: &[u8]) -> crate::Result<Vec<Record>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 4 <= data.len() {
        let h = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let len = (h & 0x00FF_FFFF) as usize;
        let kind = (h >> 24) as u8;
        let start = i + 4;
        let end = start + len;
        if end > data.len() {
            return Err(crate::Error::Format(format!(
                "record at byte {i} runs past the end ({end} > {})",
                data.len()
            )));
        }
        let body = &data[start..end];
        out.push(if kind == 0 {
            Record::Text(parse_props(body))
        } else {
            Record::Binary {
                kind,
                data: body.to_vec(),
            }
        });
        i = end;
    }
    check_tail(data, i)?;
    Ok(out)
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

/// Split a stream into raw records: (type, full record bytes incl. the 4-byte header, payload range start).
pub fn split_raw(data: &[u8]) -> crate::Result<Vec<(u8, &[u8])>> {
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
    check_tail(data, i)?;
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
fn cp1252(b: u8) -> char {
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

/// Parse a `|K=V|K=V` payload. Order is kept; `%UTF8%K` values replace the value of `K` (and are not kept twice).
pub fn parse_props(body: &[u8]) -> Props {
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
