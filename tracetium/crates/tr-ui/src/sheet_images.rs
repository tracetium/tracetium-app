//! The images embedded in the open project's sheets, handed to the sheet painter: textures for the window, pixels for
//! outputs and for pictures drawn without the window.
use crate::project::OpenProject;
use crate::reader_notes::Part;
use crate::{decode_rgba, TracetiumApp};
use std::path::Path;
use std::sync::Arc;
use tr_render::sheet::{with_system_texts, DecodedImage, SheetImages, SystemValues};
use tr_model::sch::{SchKind, Sheet};
use tr_render::sheet::{DecodedImage, SheetImages};

/// The images of one loaded sheet; the handles keep the textures alive.
pub(crate) struct Loaded {
    _textures: Vec<egui::TextureHandle>,
    images: Arc<SheetImages>,
    /// The pictures the sheet's images carried then, with their file names.
    carried: Vec<Carried>,
    /// Revision of the sheet when its images were last looked at.
    revision: u64,
    /// The sheet was dropped since: when it is there again, its file is read again.
    stale: bool,
}

/// File name and picture of an embedded image ([`SchObject::picture`]).
type Carried = (String, Arc<[u8]>);

/// The different pictures that the images of `sheet` carry: a pasted one is not in the sheet's file yet.
fn carried(sheet: &Sheet) -> Vec<Carried> {
    let mut list: Vec<Carried> = Vec::new();
    for o in sheet.of_kind(SchKind::Image) {
        if let (Some(p), Some(name)) = (&o.picture, o.props.get("FileName")) {
            if !list.iter().any(|(n, q)| n == name && q == p) {
                list.push((name.to_string(), p.clone()));
            }
        }
    }
    list
}

/// Loaded sheet document → its images.
pub(crate) type LoadedImages = std::collections::HashMap<String, Loaded>;

/// Run `f`, which paints the sheet `doc`, with the sheet's own images (two sheets can embed different images under one
/// name) and its own `texts` ([`OpenProject::system_texts`]).
pub(crate) fn with_images_of<R>(
    loaded: &LoadedImages,
    doc: &str,
    texts: Option<SystemValues>,
    f: impl FnOnce() -> R,
) -> R {
    let images = loaded.get(doc).map(|l| l.images.clone());
    with_system_texts(texts, || tr_render::sheet::with_sheet_images(images, f))
}

/// The embedded images (`Storage` stream) of a sheet file. Q-228 (RefEDA "Kind 9"): the alpha-keeping PNG after the
/// stored bitmap when there is one. Second: the names of the images that cannot be decoded. Third: what
/// the reader could not use of the stream.
pub(crate) fn decoded(path: &Path) -> (Vec<DecodedImage>, Vec<String>, Vec<String>) {
/// The embedded images of a sheet: those its objects carry and the others in the `Storage` stream of its file. Q-228
/// (RefEDA "Kind 9"): the alpha-keeping PNG after the stored bitmap when there is one. Second: the names of the images
/// that cannot be decoded. Third: what the reader could not use of the stream.
fn decoded(path: &Path, carried: &[Carried]) -> (Vec<DecodedImage>, Vec<String>, Vec<String>) {
    let bytes = std::fs::read(path).unwrap_or_default();
    let (mut images, mut unreadable) = (Vec::new(), Vec::new());
    let (mut read, notes) = tr_io_refeda::storage::read_images_reported(&bytes);
    read.retain(|im| {
        let own = |c: &Carried| c.0.eq_ignore_ascii_case(&im.file_name);
        !carried.iter().any(own)
    });
    for (name, picture) in carried {
        match tr_io_refeda::storage::picture(name, picture) {
            Ok(im) => read.push(im),
            Err(_) => unreadable.push(name.clone()),
        }
    }
    for im in read {
        match decode_rgba(im.picture()) {
            Some((w, h, rgba)) => images.push((im.file_name, w, h, rgba)),
            None => unreadable.push(im.file_name),
        }
    }
    (images, unreadable, notes)
}

impl TracetiumApp {
    /// Decode the embedded images of every newly loaded sheet once and register their textures; again when a sheet got
    /// an image with another picture (a paste).
    pub(crate) fn load_sheet_images(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.project else {
            return;
        };
        // the textures of a dropped sheet stay until it is read again: an image pasted from it may still be shown
        for (d, l) in &mut self.sheet_images {
            l.stale |= !p.sheets.contains_key(d);
        }
        let mut todo: Vec<(String, u64, Vec<Carried>)> = Vec::new();
        for (d, s) in &p.sheets {
            let Ok(ed) = s else {
                continue;
            };
            let loaded = self.sheet_images.get_mut(d).filter(|l| !l.stale);
            if loaded.as_ref().is_some_and(|l| l.revision == ed.revision) {
                continue;
            }
            let now = carried(&ed.sheet);
            match loaded {
                Some(l) if now.iter().all(|c| l.carried.contains(c)) => l.revision = ed.revision,
                _ => todo.push((d.clone(), ed.revision, now)),
            }
        }
        for (d, revision, carried) in todo {
            let (mut handles, mut images) = (Vec::new(), Vec::new());
            let path = p.resolve(&d);
            let (readable, unreadable, notes) = decoded(&path, &carried);
            p.reader_notes.add(&path, Part::Images, notes);
            for image in readable {
                let (name, w, h, rgba) = &image;
                // the screen shows the pixels unsmoothed (stair steps when zoomed in); outputs get the same pixels
                let ci = egui::ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], rgba);
                let h_tex = ctx.load_texture(
                    format!("sheet-image:{name}"),
                    ci,
                    egui::TextureOptions::NEAREST,
                );
                images.push((image, h_tex.id()));
                handles.push(h_tex);
            }
            let images = Arc::new(tr_render::sheet::register_sheet_images(images, &unreadable));
            let loaded = Loaded {
                _textures: handles,
                images,
                carried,
                revision,
                stale: false,
            };
            self.sheet_images.insert(d, loaded);
        }
    }

    /// Run `f`, which paints the open sheet `doc` outside the window's frame, with the sheet's own images and
    /// system texts.
    pub fn with_images_of<R>(&self, doc: &str, f: impl FnOnce() -> R) -> R {
        let p = self.project.as_ref();
        let texts = p.and_then(|p| p.system_texts(doc, self.variant.as_deref()));
        with_images_of(&self.sheet_images, doc, texts, f)
    }
}

impl OpenProject {
    /// The images embedded in the sheet `doc`, for a picture without a window (`--export-design`).
    pub fn sheet_images(&self, doc: &str) -> Vec<DecodedImage> {
        let sheet = self.sheets.get(doc).and_then(|s| s.as_ref().ok());
        let carried = sheet.map_or_else(Vec::new, |ed| carried(&ed.sheet));
        decoded(&self.resolve(doc), &carried).0
    }
}
