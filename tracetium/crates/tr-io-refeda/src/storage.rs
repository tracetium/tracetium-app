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

/// Parse the `Storage` stream bytes. Records that do not decode are skipped (never an error: a sheet still opens).
pub fn parse_storage(st: &[u8]) -> Vec<EmbeddedImage> {
    let mut out = Vec::new();
    let Some(hlen) = u32_at(st, 0) else {
        return out;
    };
    let mut off = 4 + (hlen & 0x00FF_FFFF) as usize;
    while off + 4 <= st.len() {
        let Some(len) = u32_at(st, off) else { break };
        let n = (len & 0x00FF_FFFF) as usize;
        let rec = match st.get(off + 4..off + 4 + n) {
            Some(r) => r,
            None => break,
        };
        off += 4 + n;
        if rec.first() != Some(&0xD0) {
            continue;
        }
        let Some(&sl) = rec.get(1) else { continue };
        let name_end = 2 + sl as usize;
        let Some(name) = rec.get(2..name_end) else {
            continue;
        };
        let Some(size) = u32_at(rec, name_end) else {
            continue;
        };
        let Some(z) = rec.get(name_end + 4..name_end + 4 + size as usize) else {
            continue;
        };
        if let Ok(bytes) = miniz_oxide::inflate::decompress_to_vec_zlib(z) {
            out.push(EmbeddedImage {
                file_name: name.iter().map(|&c| c as char).collect(),
                bytes,
            });
        }
    }
    out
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
    let Ok(mut comp) = cfb::CompoundFile::open(std::io::Cursor::new(bytes)) else {
        return Vec::new();
    };
    let Ok(mut s) = comp.open_stream("/Storage") else {
        return Vec::new();
    };
    let mut data = Vec::new();
    if s.read_to_end(&mut data).is_err() {
        return Vec::new();
    }
    parse_storage(&data)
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
