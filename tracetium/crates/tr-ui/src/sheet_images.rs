//! The images embedded in the open project's sheets, handed to the sheet painter: textures for the window, pixels for
//! outputs and for pictures drawn without the window.
use crate::project::OpenProject;
use crate::{decode_rgba, TracetiumApp};
use std::path::Path;
use std::sync::Arc;
use tr_render::sheet::{DecodedImage, SheetImages};

/// The images of one loaded sheet; the handles keep the textures alive.
pub(crate) struct Loaded {
    _textures: Vec<egui::TextureHandle>,
    images: Arc<SheetImages>,
}

/// Loaded sheet document → its images.
pub(crate) type LoadedImages = std::collections::HashMap<String, Loaded>;

/// Run `f`, which paints the sheet `doc`, with the sheet's own images: two sheets can embed different images under one
/// name.
pub(crate) fn with_images_of<R>(loaded: &LoadedImages, doc: &str, f: impl FnOnce() -> R) -> R {
    tr_render::sheet::with_sheet_images(loaded.get(doc).map(|l| l.images.clone()), f)
}

/// The embedded images (`Storage` stream) of a sheet file. Q-228 (RefEDA "Kind 9"): the alpha-keeping PNG after the
/// stored bitmap when there is one.
fn decoded(path: &Path) -> impl Iterator<Item = DecodedImage> {
    let bytes = std::fs::read(path).unwrap_or_default();
    let images = tr_io_refeda::storage::read_images(&bytes).into_iter();
    images.filter_map(|im| {
        let (w, h, rgba) = decode_rgba(im.picture())?;
        Some((im.file_name, w, h, rgba))
    })
}

impl TracetiumApp {
    /// Decode the embedded images of every newly loaded sheet once and register their textures.
    pub(crate) fn load_sheet_images(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.project else {
            return;
        };
        let todo: Vec<String> = p
            .sheets
            .iter()
            .filter(|(d, s)| s.is_ok() && !self.sheet_images.contains_key(*d))
            .map(|(d, _)| d.clone())
            .collect();
        for d in todo {
            let (mut handles, mut images) = (Vec::new(), Vec::new());
            for image in decoded(&p.resolve(&d)) {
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
            let images = Arc::new(tr_render::sheet::register_sheet_images(images));
            let loaded = Loaded {
                _textures: handles,
                images,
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
    /// The images embedded in the sheet `doc`, for a picture without a window (`--export-design`).
    pub fn sheet_images(&self, doc: &str) -> Vec<DecodedImage> {
        decoded(&self.resolve(doc)).collect()
    }
}
