//! Embedded images of a SchDoc (tester issue #4: the title-block logo was missing). Layout of the `Storage` stream,
//! read from files the reference tool wrote (clean room): a length-prefixed text header record
//! `|HEADER=Icon storage|Weight=<n>`, then `n` binary records, each = u32 length (top byte 0x01 = binary record),
//! byte 0xD0, a Pascal string with the image's file name (as in the Image record's `FileName`), u32 size and the
//! zlib-compressed picture (the corpus files hold Windows bitmaps even when FileName ends in .png; PNG / JPEG are
//! decoded too).
//!
//! Alpha (QUEUE Q-228, RefEDA measurement "Kind 9", 2026-11-22): for a PNG source the stored bitmap has the alpha
//! flattened onto white and is followed by a Pascal class name (`TdxPNGImage`) and a re-encoded PNG that keeps the
//! alpha. [`EmbeddedImage::picture`] returns that PNG when it is there, else the bitmap (opaque).

use crate::records::{cp1252, cp1252_encode, parse_props, write_text_record};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use tr_model::sch::{numbered_name, Props, SchKind, SchObject};

/// One embedded image: the `FileName` it is keyed by and the decompressed file bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedImage {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

impl EmbeddedImage {
    /// The picture to draw: the alpha-keeping PNG that follows the stored bitmap (`BM` + `bfSize` bytes, then a
    /// Pascal class name, then the PNG signature), or the whole stored bytes when there is no such trailer.
    pub fn picture(&self) -> &[u8] {
        png_trailer(&self.bytes).unwrap_or(&self.bytes)
    }
}

/// The PNG after a bitmap's declared size, behind a Pascal class name (letters only), if the bytes carry one.
fn png_trailer(b: &[u8]) -> Option<&[u8]> {
    if !b.starts_with(b"BM") {
        return None;
    }
    let end = u32_at(b, 2)? as usize;
    let len = *b.get(end)? as usize;
    let name = b.get(end + 1..end + 1 + len)?;
    if len == 0 || !name.iter().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let png = b.get(end + 1 + len..)?;
    png.starts_with(b"\x89PNG\r\n\x1a\n").then_some(png)
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// All pictures of one sheet together may take this much memory once they are decompressed: a damaged or crafted
/// stream must not fill the memory (deflate packs about 1000 : 1).
const MAX_IMAGE_BYTES: usize = 512 << 20;

/// Parse the `Storage` stream bytes. Records that do not decode are skipped (never an error: a sheet still opens);
/// [`parse_storage_reported`] names them.
pub fn parse_storage(st: &[u8]) -> Vec<EmbeddedImage> {
    parse_storage_reported(st).0
}

/// [`parse_storage`] with one message for every image that could not be read.
pub fn parse_storage_reported(st: &[u8]) -> (Vec<EmbeddedImage>, Vec<String>) {
    parse_limited(st, MAX_IMAGE_BYTES)
}

fn parse_limited(st: &[u8], mut left: usize) -> (Vec<EmbeddedImage>, Vec<String>) {
    let mut out = Vec::new();
    let mut notes = Vec::new();
    let Some(hlen) = u32_at(st, 0) else {
        if !st.is_empty() {
            notes.push("the image stream has no header".into());
        }
        return (out, notes);
    };
    let mut off = 4 + (hlen & 0x00FF_FFFF) as usize;
    if off > st.len() {
        notes.push("the header of the image stream runs past its end".into());
        return (out, notes);
    }
    if let Some(end) = st[4..off].iter().position(|b| *b == 0) {
        if starts_image(&st[4 + end + 1..off]) {
            notes.push(
                "the header of the image stream is too long, it holds the image(s) after it".into(),
            );
        }
    }
    let mut ix = 0;
    while off < st.len() {
        ix += 1;
        let Some(len) = u32_at(st, off) else {
            // up to three bytes: zeros carry nothing
            if st[off..].iter().any(|b| *b != 0) {
                notes.push(format!("image {ix}: the record has no complete header"));
            }
            break;
        };
        let n = (len & 0x00FF_FFFF) as usize;
        let Some(rec) = st.get(off + 4..off + 4 + n) else {
            notes.push(format!("image {ix}: the record runs past the end"));
            break;
        };
        off += 4 + n;
        match image(rec, left) {
            Ok(im) => {
                left -= im.bytes.len().min(left);
                out.push(im);
            }
            Err(e) => notes.push(format!("image {ix}: {e}")),
        }
    }
    (out, notes)
}

/// Whether `b`, found behind the data of a record, is the start of an image record: the record's length is damaged.
fn starts_image(b: &[u8]) -> bool {
    b.get(3..5) == Some(&[1, 0xD0])
}

/// One image record: 0xD0, Pascal file name, u32 size, zlib data of at most `limit` bytes when decompressed.
fn image(rec: &[u8], limit: usize) -> Result<EmbeddedImage, String> {
    if rec.first() != Some(&0xD0) {
        return Err("not an image record".into());
    }
    let cut = || "the record is too short".to_string();
    let name_end = 2 + usize::from(*rec.get(1).ok_or_else(cut)?);
    let name = rec.get(2..name_end).ok_or_else(cut)?;
    let size = u32_at(rec, name_end).ok_or_else(cut)? as usize;
    let (z, behind) = rec
        .get(name_end + 4..)
        .and_then(|b| b.split_at_checked(size))
        .ok_or_else(cut)?;
    if starts_image(behind) {
        return Err("the record is too long, it holds the image(s) after it".into());
    }
    let file_name: String = name.iter().map(|&c| cp1252(c)).collect();
    match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(z, limit) {
        Ok(bytes) => Ok(EmbeddedImage { file_name, bytes }),
        Err(e) => Err(format!("{file_name}: {e}")),
    }
}

/// Write a `Storage` stream holding `images` (the sample project's logo; the reader above reads it back).
pub fn write_storage(images: &[EmbeddedImage]) -> Vec<u8> {
    let head = format!("|HEADER=Icon storage|Weight={}\0", images.len());
    let mut out = Vec::new();
    out.extend_from_slice(&(head.len() as u32).to_le_bytes());
    out.extend_from_slice(head.as_bytes());
    for im in images {
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&im.bytes, 6);
        let mut data = (z.len() as u32).to_le_bytes().to_vec();
        data.extend_from_slice(&z);
        out.extend_from_slice(&record(&stored_name(&im.file_name), &data));
    }
    out
}

/// The length of a record has 24 bits.
const MAX_RECORD: usize = 0x00FF_FFFF;

/// The name of an image as its record holds it: Windows-1252, `?` for any other character, at most 255 bytes.
fn stored_name(file_name: &str) -> Vec<u8> {
    let bytes = file_name.chars().map(|c| cp1252_encode(c).unwrap_or(b'?'));
    bytes.take(255).collect()
}

/// One image record: `name` of at most 255 bytes, `data` = u32 size + zlib data ([`SchObject::picture`]).
fn record(name: &[u8], data: &[u8]) -> Vec<u8> {
    let len = 2 + name.len() + data.len();
    let mut out = ((len as u32) | 0x0100_0000).to_le_bytes().to_vec();
    out.extend_from_slice(&[0xD0, name.len() as u8]);
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    out
}

/// The image records of a `Storage` stream without their pictures decoded: where the first record starts, the place,
/// name and data of each record, and where the records end (a damaged record ends them).
struct Records<'a> {
    start: usize,
    list: Vec<(std::ops::Range<usize>, &'a [u8], &'a [u8])>,
    end: usize,
}

/// `None`: the stream has no usable header.
fn walk(st: &[u8]) -> Option<Records<'_>> {
    let start = 4 + (u32_at(st, 0)? & 0x00FF_FFFF) as usize;
    if start > st.len() {
        return None;
    }
    let mut r = Records {
        start,
        list: Vec::new(),
        end: start,
    };
    while let Some(len) = u32_at(st, r.end) {
        let to = r.end + 4 + (len & 0x00FF_FFFF) as usize;
        let Some(rec) = st.get(r.end + 4..to) else {
            break;
        };
        if let Some((name, data)) = name_and_data(rec) {
            r.list.push((r.end..to, name, data));
        }
        r.end = to;
    }
    Some(r)
}

fn name_and_data(rec: &[u8]) -> Option<(&[u8], &[u8])> {
    let (head, rest) = rec.split_at_checked(2)?;
    let (name, rest) = rest.split_at_checked(usize::from(head[1]))?;
    let data = rest.get(..4 + u32_at(rest, 0)? as usize)?;
    (head[0] == 0xD0).then_some((name, data))
}

fn embedded(o: &SchObject) -> bool {
    o.kind == SchKind::Image && o.props.flag("EmbedImage")
}

/// Give every embedded image of `objects` its picture from the `Storage` stream `st`.
pub(crate) fn attach_pictures(objects: &mut [SchObject], st: &[u8]) {
    if !objects.iter().any(embedded) {
        return;
    }
    let Some(records) = walk(st) else {
        return;
    };
    let mut shared: Vec<(usize, std::sync::Arc<[u8]>)> = Vec::new();
    for o in objects.iter_mut().filter(|o| embedded(o)) {
        let name = stored_name(o.props.get("FileName").unwrap_or(""));
        // of two pictures with one name the last one is shown
        let found = records.list.iter().enumerate().rev();
        let mut found = found.filter(|(_, (_, n, _))| n.eq_ignore_ascii_case(&name));
        let Some((k, (_, _, data))) = found.next() else {
            continue;
        };
        let known = shared.iter().find(|(i, _)| *i == k).map(|s| s.1.clone());
        let picture = known.unwrap_or_else(|| {
            let p: std::sync::Arc<[u8]> = (*data).into();
            shared.push((k, p.clone()));
            p
        });
        o.picture = Some(picture);
    }
}

/// The image `file_name` with the picture an object carries ([`SchObject::picture`]), decompressed.
pub fn picture(file_name: &str, data: &[u8]) -> Result<EmbeddedImage, String> {
    let z = data.get(4..).unwrap_or_default();
    match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(z, MAX_IMAGE_BYTES) {
        Ok(bytes) => Ok(EmbeddedImage {
            file_name: file_name.into(),
            bytes,
        }),
        Err(e) => Err(format!("{file_name}: {e}")),
    }
}

/// The key a picture is found by: its [`stored_name`] without upper case.
fn name_key(file_name: &str) -> Vec<u8> {
    stored_name(file_name).to_ascii_lowercase()
}

/// The [`name_key`] of the picture that the image record `p` shows.
pub(crate) fn picture_key(p: &Props) -> Option<Vec<u8>> {
    let image = p.get("RECORD") == Some("30") && p.flag("EmbedImage");
    image.then(|| name_key(p.get("FileName").unwrap_or("")))
}

/// The [`picture_key`]s of every picture in the image stream `st`.
pub(crate) fn picture_keys(st: &[u8]) -> Vec<Vec<u8>> {
    let records = walk(st).map_or_else(Vec::new, |r| r.list);
    let names = records.iter().map(|(_, name, _)| name.to_ascii_lowercase());
    names.collect()
}

/// The new names for those of `pictures` whose name shows another picture in `others` (the [`picture_key`]s of the
/// other symbols of the library with the image stream `st`): key → name.
pub(crate) fn names_beside(
    st: &[u8],
    others: &BTreeSet<Vec<u8>>,
    pictures: &[SchObject],
) -> BTreeMap<Vec<u8>, String> {
    let records = walk(st).map_or_else(Vec::new, |r| r.list);
    // of two pictures with one name the last one is shown
    let held: BTreeMap<Vec<u8>, &[u8]> = (records.iter())
        .map(|(_, name, data)| (name.to_ascii_lowercase(), *data))
        .collect();
    let carried = pictures.iter().filter(|o| !o.deleted && embedded(o));
    let carried = carried.filter_map(|o| {
        let name = o.props.get("FileName").unwrap_or("");
        Some((name_key(name), name, o.picture.as_deref()?))
    });
    let carried: Vec<_> = carried.collect();
    let mut taken: BTreeSet<Vec<u8>> = carried.iter().map(|c| c.0.clone()).collect();
    taken.extend(others.iter().cloned());
    let mut new = BTreeMap::new();
    for (key, name, picture) in &carried {
        let shown = held.get(key);
        if !others.contains(key) || shown == Some(picture) || new.contains_key(key) {
            continue;
        }
        // an earlier save may have put this picture there already
        let fits = |n: &String| {
            let k = name_key(n);
            held.get(&k)
                .map_or(!taken.contains(&k), |data| data == picture)
        };
        let free = (2..).map(|n| numbered_name(name, n)).find(fits);
        let free = free.unwrap_or_default();
        taken.insert(name_key(&free));
        new.insert(key.clone(), free);
    }
    new
}

/// The `Storage` stream `st` (empty = the file has none) with the pictures that the embedded images among `objects`
/// carry and the stream lacks. `None`: nothing is missing, the stream stays as it is. A picture of an image that is
/// gone gives way to another one of the same name.
pub(crate) fn with_pictures<'a>(
    st: &[u8],
    objects: impl Iterator<Item = &'a SchObject>,
) -> crate::Result<Option<Vec<u8>>> {
    let mut wanted: Vec<(Vec<u8>, &[u8])> = Vec::new();
    for o in objects.filter(|o| !o.deleted && embedded(o)) {
        let Some(picture) = o.picture.as_deref() else {
            continue;
        };
        let name = o.props.get("FileName").unwrap_or("");
        let stored = stored_name(name);
        if 2 + stored.len() + picture.len() > MAX_RECORD {
            return Err(crate::Error::Format(format!(
                "the picture {name} is too large for this file"
            )));
        }
        let same = |w: &&(Vec<u8>, &[u8])| w.0.eq_ignore_ascii_case(&stored);
        match wanted.iter().find(same) {
            Some(w) if w.1 != picture => {
                return Err(crate::Error::Format(format!(
                    "two different pictures are named {name}: give one of them another file name"
                )));
            }
            Some(_) => {}
            None => wanted.push((stored, picture)),
        }
    }
    let empty = write_storage(&[]);
    let (st, records) = match walk(st) {
        Some(r) => (st, r),
        None => {
            let end = empty.len();
            let (start, list) = (end, Vec::new());
            (empty.as_slice(), Records { start, list, end })
        }
    };
    let named = |name: &[u8]| {
        let mut l = records.list.iter().rev();
        l.find(|(_, n, _)| n.eq_ignore_ascii_case(name))
    };
    wanted.retain(|(name, picture)| named(name).is_none_or(|(_, _, data)| data != picture));
    if wanted.is_empty() {
        return Ok(None);
    }
    let replaced: Vec<_> = wanted.iter().filter_map(|w| named(&w.0)).collect();
    let mut head = parse_props(&st[4..records.start]);
    let count = head.get_i64("Weight").unwrap_or(records.list.len() as i64);
    let count = count.saturating_add((wanted.len() - replaced.len()) as i64);
    head.set("Weight", count.to_string());
    let mut out = write_text_record(&head);
    let mut at = records.start;
    for (span, _, _) in &records.list {
        out.extend_from_slice(&st[at..span.start]);
        at = span.start;
        if replaced.iter().any(|r| r.0 == *span) {
            at = span.end;
        }
    }
    out.extend_from_slice(&st[at..records.end]);
    for (name, picture) in &wanted {
        out.extend_from_slice(&record(name, picture));
    }
    out.extend_from_slice(&st[records.end..]);
    Ok(Some(out))
}

/// The embedded images of a SchDoc file's bytes (empty when there is no `Storage` stream).
pub fn read_images(bytes: &[u8]) -> Vec<EmbeddedImage> {
    read_images_reported(bytes).0
}

/// [`read_images`] with one message for every image that could not be read.
pub fn read_images_reported(bytes: &[u8]) -> (Vec<EmbeddedImage>, Vec<String>) {
    let Ok(mut comp) = cfb::CompoundFile::open(std::io::Cursor::new(bytes)) else {
        return Default::default();
    };
    if !comp.exists("/Storage") {
        return Default::default();
    }
    let mut s = match comp.open_stream("/Storage") {
        Ok(s) => s,
        Err(e) => return (Vec::new(), vec![format!("the image stream: {e}")]),
    };
    let mut data = Vec::new();
    if let Err(e) = s.read_to_end(&mut data) {
        return (Vec::new(), vec![format!("the image stream: {e}")]);
    }
    parse_storage_reported(&data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_round_trip() {
        let ims = vec![
            EmbeddedImage {
                file_name: "C:\\logos\\logo.png".into(),
                bytes: b"\x89PNG\r\n\x1a\nfake".to_vec(),
            },
            EmbeddedImage {
                file_name: "b.bmp".into(),
                bytes: vec![7; 300],
            },
        ];
        let st = write_storage(&ims);
        assert!(st[4..].starts_with(b"|HEADER=Icon storage|Weight=2"));
        assert_eq!(parse_storage(&st), ims);
        assert!(
            parse_storage(&st[..20]).is_empty(),
            "truncated stream gives nothing, no panic"
        );
        assert!(parse_storage(b"").is_empty());
    }

    #[test]
    fn a_record_that_takes_in_an_image_is_reported() {
        let ims = ["a.bmp", "b.bmp"].map(|n| EmbeddedImage {
            file_name: n.into(),
            bytes: vec![7; 40],
        });
        let sound = write_storage(&ims);
        let end = |at: usize| at + 4 + (u32_at(&sound, at).unwrap() & 0xFF_FFFF) as usize;
        let (first, second) = (end(0), end(end(0)));
        for (at, to, read) in [(0, second, 1), (first, end(second), 0)] {
            let mut st = sound.clone();
            st[at..at + 3].copy_from_slice(&((to - at - 4) as u32).to_le_bytes()[..3]);
            let (images, notes) = parse_storage_reported(&st);
            assert_eq!((images.len(), notes.len()), (read, 1), "{notes:?}");
            assert!(notes[0].contains("too long"), "{notes:?}");
        }
    }

    #[test]
    fn pictures_above_the_memory_limit_are_reported() {
        let ims = [("a.bmp", 600), ("b.bmp", 600), ("c.bmp", 300)].map(|(n, len)| EmbeddedImage {
            file_name: n.into(),
            bytes: vec![7; len],
        });
        let (read, notes) = parse_limited(&write_storage(&ims), 1000);
        // the limit counts all pictures: b.bmp no longer fits, c.bmp does
        assert_eq!(read, [ims[0].clone(), ims[2].clone()]);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].starts_with("image 2: b.bmp: "), "{}", notes[0]);
    }

    /// Layout measured in RefEDA (Kind 9): bitmap with `bfSize` = its own length, then u8 11 + "TdxPNGImage" + PNG.
    #[test]
    fn png_trailer_after_bitmap_is_the_picture() {
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&64u32.to_le_bytes());
        bmp.resize(64, 0);
        let png = b"\x89PNG\r\n\x1a\n-rest-of-png".to_vec();
        let mut with = bmp.clone();
        with.push(11);
        with.extend_from_slice(b"TdxPNGImage");
        with.extend_from_slice(&png);
        let im = |bytes: Vec<u8>| EmbeddedImage {
            file_name: "a.png".into(),
            bytes,
        };
        assert_eq!(im(with.clone()).picture(), &png[..]);
        assert_eq!(im(bmp.clone()).picture(), &bmp[..], "bare bitmap source");
        let mut junk = bmp.clone();
        junk.extend_from_slice(b"\x03abcnot a png");
        assert_eq!(im(junk.clone()).picture(), &junk[..], "no PNG signature");
        let mut short = bmp.clone();
        short.push(40);
        assert_eq!(
            im(short.clone()).picture(),
            &short[..],
            "truncated name, no panic"
        );
        // the trailer survives the writer (stored bytes are kept whole)
        let st = write_storage(&[im(with.clone())]);
        assert_eq!(parse_storage(&st)[0].picture(), &png[..]);
    }
}
