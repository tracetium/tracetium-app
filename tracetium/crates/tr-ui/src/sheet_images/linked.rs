//! The pictures a sheet names but does not hold: they are read from their files when the sheet is opened.
//!
//! Measured in the reference tool (one run each): PNG, JPEG, GIF and BMP are drawn; a name without a path or in a
//! subfolder is found beside the sheet; a file that is not there and a TIFF are a text in the frame
//! ([`PictureFault`]). Sheet, project and picture were in one folder then, so UNVERIFIED: whether a name is looked up
//! beside the sheet or beside the project. Other formats (SVG, EMF, ICO) are not measured: they are drawn as a frame
//! and named in Messages.
//!
//! The name comes from a file somebody else may have written: only a regular file of a limited size is read, a network
//! address never (opening a sheet must not sign in to a foreign computer).
use crate::decode_rgba;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tr_model::sch::{SchKind, Sheet};
use tr_render::sheet::DecodedImage;
use tr_render::sheet_picture::PictureFault;

/// Larger picture files are not read.
const MAX_FILE_BYTES: u64 = 64 << 20;
/// The loaded pictures of one sheet together have at most so many pixels.
const MAX_SHEET_PIXELS: usize = 64_000_000;

/// The pictures of a sheet that are not in its file.
#[derive(Default)]
pub(super) struct Linked {
    pub(super) images: Vec<DecodedImage>,
    /// Names of files that are there but cannot be shown: drawn as a frame.
    pub(super) unreadable: Vec<String>,
    /// Names whose frame shows a text.
    pub(super) faults: Vec<(String, PictureFault)>,
    /// Why a file is not shown, for Messages.
    pub(super) notes: Vec<String>,
}

/// What a picture's name leads to.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Source {
    File(PathBuf),
    Fault(PictureFault),
    /// Not read, with the reason.
    Refused(String),
}

/// Where the picture `name` of the sheet file `sheet` is.
pub(super) fn find(sheet: &Path, name: &str) -> Source {
    if name.starts_with("\\\\") || name.starts_with("//") {
        return Source::Refused("a network address is not opened".into());
    }
    let path = if Path::new(name).is_absolute() {
        PathBuf::from(name)
    } else {
        let beside: PathBuf = name.split(['\\', '/']).collect();
        sheet.parent().unwrap_or(Path::new("")).join(beside)
    };
    match std::fs::metadata(&path) {
        Ok(m) if m.is_file() && m.len() > MAX_FILE_BYTES => Source::Refused(format!(
            "the file is larger than {} MB",
            MAX_FILE_BYTES >> 20
        )),
        Ok(m) if m.is_file() => match tiff_extension(name) {
            Some(ext) => Source::Fault(PictureFault::Unsupported(ext.to_string())),
            None => Source::File(path),
        },
        _ => Source::Fault(PictureFault::Missing),
    }
}

/// The extension of a TIFF's name with its dot, as it is written.
fn tiff_extension(name: &str) -> Option<&str> {
    let ext = &name[name.rfind('.')?..];
    let tiff = [".tif", ".tiff"]
        .iter()
        .any(|t| ext.eq_ignore_ascii_case(t));
    tiff.then_some(ext)
}

/// The pictures of `sheet`, read from the file `path`, that are neither among its embedded `images` nor among the
/// `unreadable` ones.
pub(super) fn load(
    sheet: &Sheet,
    path: &Path,
    images: &[DecodedImage],
    unreadable: &[String],
) -> Linked {
    if !path.is_file() {
        // a symbol opened from its library, or a sheet that was never saved: there is no folder to look in
        return Linked::default();
    }
    let embedded = images.iter().map(|i| &i.0).chain(unreadable);
    let mut seen: HashSet<String> = embedded.map(|n| n.to_ascii_lowercase()).collect();
    let mut out = Linked::default();
    let mut pixels = 0;
    let pictures = sheet.objects.iter();
    for o in pictures.filter(|o| o.kind == SchKind::Image && !o.deleted) {
        let name = o.props.get("FileName").unwrap_or("");
        if !seen.insert(name.to_ascii_lowercase()) {
            continue;
        }
        let why = match find(path, name) {
            Source::Fault(f) => {
                out.faults.push((name.to_string(), f));
                continue;
            }
            Source::Refused(why) => why,
            Source::File(file) => match std::fs::read(&file).map(|b| decode_rgba(&b)) {
                Ok(Some((w, h, rgba))) => {
                    pixels += rgba.len() / 4;
                    if pixels <= MAX_SHEET_PIXELS {
                        out.images.push((name.to_string(), w, h, rgba));
                        continue;
                    }
                    "the pictures of the sheet are too large together".into()
                }
                Ok(None) => "the picture cannot be read".into(),
                Err(e) => e.to_string(),
            },
        };
        out.notes.push(format!("{name}: {why}"));
        out.unreadable.push(name.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_found_beside_its_sheet_and_nowhere_unsafe() {
        let dir = std::env::temp_dir().join(format!("tr-ui-linked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.png"), b"x").unwrap();
        std::fs::write(dir.join("sub").join("b.png"), b"x").unwrap();
        let sheet = dir.join("Top.SchDoc");
        let missing = Source::Fault(PictureFault::Missing);
        assert_eq!(find(&sheet, "a.png"), Source::File(dir.join("a.png")));
        let in_sub = Source::File(dir.join("sub").join("b.png"));
        assert_eq!(find(&sheet, "sub\\b.png"), in_sub);
        assert_eq!(find(&sheet, "sub/b.png"), in_sub);
        let full = dir.join("a.png").to_string_lossy().to_string();
        assert_eq!(find(&sheet, &full), Source::File(dir.join("a.png")));
        for name in ["b.png", "none.tif", "", "sub", "Q:\\none\\a.png"] {
            assert_eq!(find(&sheet, name), missing, "{name:?}");
        }
        for name in ["\\\\host\\share\\a.png", "//host/share/a.png"] {
            assert!(matches!(find(&sheet, name), Source::Refused(_)), "{name}");
        }
        let tif = |e: &str| Source::Fault(PictureFault::Unsupported(e.into()));
        for (name, ext) in [("a.tif", ".tif"), ("sub/b.TIFF", ".TIFF")] {
            std::fs::write(dir.join(name), b"x").unwrap();
            assert_eq!(find(&sheet, name), tif(ext));
        }
        let big = std::fs::File::create(dir.join("big.png")).unwrap();
        big.set_len(MAX_FILE_BYTES + 1).unwrap();
        assert!(matches!(find(&sheet, "big.png"), Source::Refused(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
