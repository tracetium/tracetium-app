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

use std::io::Read;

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
        // the picture is read all the same
        if len >> 24 != 1 {
            notes.push(format!(
                "image {ix}: the record has the type {} instead of 1",
                len >> 24
            ));
        }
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
    let file_name: String = name.iter().map(|&c| c as char).collect();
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
        let name: Vec<u8> = im.file_name.chars().map(|c| c as u32 as u8).collect();
        let mut rec = vec![0xD0, name.len().min(255) as u8];
        rec.extend_from_slice(&name[..name.len().min(255)]);
        rec.extend_from_slice(&(z.len() as u32).to_le_bytes());
        rec.extend_from_slice(&z);
        out.extend_from_slice(&((rec.len() as u32) | 0x0100_0000).to_le_bytes());
        out.extend_from_slice(&rec);
    }
    out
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
    if data.is_empty() {
        // nothing is lost when the sheet has no embedded image
        let mut sheet = Vec::new();
        let read = comp
            .open_stream("/FileHeader")
            .and_then(|mut s| s.read_to_end(&mut sheet));
        let key = b"|EMBEDIMAGE=T";
        let wanted = read.is_ok()
            && sheet
                .windows(key.len())
                .any(|w| w.eq_ignore_ascii_case(key));
        let note =
            wanted.then(|| "the image stream is empty, the sheet has embedded images".into());
        return (Vec::new(), note.into_iter().collect());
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
