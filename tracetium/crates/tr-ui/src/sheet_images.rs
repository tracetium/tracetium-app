//! The images of the open project's sheets, embedded or loaded from their files ([`linked`]), handed to the sheet
//! painter: textures for the window, pixels for outputs and for pictures drawn without the window.
mod aspect;
mod linked;

pub(crate) use aspect::read_sheet;

use crate::project::OpenProject;
use crate::reader_notes::Part;
use crate::{decode_rgba, TracetiumApp};
use std::path::Path;
use std::sync::Arc;
use tr_model::sch::Sheet;
use tr_render::sheet::{DecodedImage, SheetImages};
use tr_render::sheet_picture::{with_picture_faults, PictureFault};

/// The images of one loaded sheet; the handles keep the textures alive.
pub(crate) struct Loaded {
    _textures: Vec<egui::TextureHandle>,
    images: Arc<SheetImages>,
    /// The pictures drawn as a text, by file name.
    faults: Vec<(String, PictureFault)>,
    /// The sheet was dropped since: when it is there again, its file is read again.
    stale: bool,
}

/// Loaded sheet document → its images.
pub(crate) type LoadedImages = std::collections::HashMap<String, Loaded>;

/// Run `f`, which paints the sheet `doc`, with the sheet's own images: two sheets can embed different images under one
/// name.
pub(crate) fn with_images_of<R>(loaded: &LoadedImages, doc: &str, f: impl FnOnce() -> R) -> R {
    let own = loaded.get(doc);
    let faults = own.map(|l| l.faults.as_slice()).unwrap_or_default();
    with_picture_faults(faults.into(), || {
        tr_render::sheet::with_sheet_images(own.map(|l| l.images.clone()), f)
    })
}

/// The embedded images (`Storage` stream) of a sheet file. Q-228 (RefEDA "Kind 9"): the alpha-keeping PNG after the
/// stored bitmap when there is one. Second: the names of the images that cannot be decoded. Third: what
/// the reader could not use of the stream.
fn decoded(path: &Path) -> (Vec<DecodedImage>, Vec<String>, Vec<String>) {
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
            let (mut readable, mut unreadable, mut notes) = decoded(&path);
            let mut faults = Vec::new();
            if let Some(Ok(e)) = p.sheets.get(&d) {
                let linked = linked::load(&e.sheet, &path, &readable, &unreadable);
                readable.extend(linked.images);
                unreadable.extend(linked.unreadable);
                notes.extend(linked.notes);
                faults = linked.faults;
            }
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
                faults,
                stale: false,
            };
            self.sheet_images.insert(d, loaded);
        }
    }

    /// Run `f`, which paints the open sheet `doc` outside the window's frame, with the sheet's own images.
    pub fn with_images_of<R>(&self, doc: &str, f: impl FnOnce() -> R) -> R {
        with_images_of(&self.sheet_images, doc, f)
    }
}

impl OpenProject {
    /// Run `f`, which paints the sheet `doc` without a window (`--export-design`), with the images of its file.
    pub fn with_sheet_images<R>(&self, doc: &str, sheet: &Sheet, f: impl FnOnce() -> R) -> R {
        let path = self.resolve(doc);
        let (mut images, unreadable, _) = decoded(&path);
        let linked = linked::load(sheet, &path, &images, &unreadable);
        images.extend(linked.images);
        with_picture_faults(linked.faults.into(), || {
            tr_render::sheet::with_images(images, f)
        })
    }
}
