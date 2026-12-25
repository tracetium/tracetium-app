//! The images embedded in the open project's sheets, handed to the sheet painter: textures for the window, pixels for
//! outputs and for pictures drawn without the window.
use crate::project::OpenProject;
use crate::reader_notes::Part;
use crate::{decode_rgba, TracetiumApp};
use std::path::Path;
use std::sync::Arc;
use tr_render::sheet::{with_system_texts, DecodedImage, SheetImages, SystemValues};

/// The images of one loaded sheet; the handles keep the textures alive.
pub(crate) struct Loaded {
    _textures: Vec<egui::TextureHandle>,
    images: Arc<SheetImages>,
    /// The sheet was dropped since: when it is there again, its file is read again.
    stale: bool,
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
    let bytes = std::fs::read(path).unwrap_or_default();
    let (mut images, mut unreadable) = (Vec::new(), Vec::new());
    let (read, notes) = tr_io_refeda::storage::read_images_reported(&bytes);
    for im in read {
        match decode_rgba(im.picture()) {
            Some((w, h, rgba)) => images.push((im.file_name, w, h, rgba)),
            None => unreadable.push(im.file_name),
        }
    }
    (images, unreadable, notes)
}

impl TracetiumApp {
    /// Decode the embedded images of every newly loaded sheet once and register their textures.
    pub(crate) fn load_sheet_images(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.project else {
            return;
        };
        // the textures of a dropped sheet stay until it is read again: an image pasted from it may still be shown
        for (d, l) in &mut self.sheet_images {
            l.stale |= !p.sheets.contains_key(d);
        }
        let todo: Vec<String> = p
            .sheets
            .iter()
            .filter(|(d, s)| s.is_ok() && self.sheet_images.get(*d).is_none_or(|l| l.stale))
            .map(|(d, _)| d.clone())
            .collect();
        for d in todo {
            let (mut handles, mut images) = (Vec::new(), Vec::new());
            let path = p.resolve(&d);
            let (readable, unreadable, notes) = decoded(&path);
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
    /// The images embedded in the file of the sheet `doc` as they are stored.
    pub(crate) fn embedded_images(&self, doc: &str) -> Vec<tr_io_refeda::storage::EmbeddedImage> {
        match std::fs::read(self.resolve(doc)) {
            Ok(bytes) => tr_io_refeda::storage::read_images(&bytes),
            Err(_) => Vec::new(),
        }
    }

    /// The images embedded in the sheet `doc`, for a picture without a window (`--export-design`).
    pub fn sheet_images(&self, doc: &str) -> Vec<DecodedImage> {
        decoded(&self.resolve(doc)).0
    }
}
