//! The images embedded in the open project's sheets, handed to the sheet painter: textures for the window, pixels for
//! outputs and for pictures drawn without the window.
use crate::project::OpenProject;
use crate::{decode_rgba, TracetiumApp};
use std::path::Path;
use tr_render::sheet::DecodedImage;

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
            let mut handles = Vec::new();
            for (name, w, h, rgba) in decoded(&p.resolve(&d)) {
                // the screen shows the pixels unsmoothed (stair steps when zoomed in); outputs get the same pixels
                let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                let h_tex = ctx.load_texture(
                    format!("sheet-image:{name}"),
                    ci,
                    egui::TextureOptions::NEAREST,
                );
                tr_render::sheet::register_image(&name, h_tex.id());
                tr_render::sheet::register_image_pixels(&name, w, h, rgba);
                handles.push(h_tex);
            }
            self.sheet_images.insert(d, handles);
        }
    }
}

impl OpenProject {
    /// The images embedded in the sheet `doc`, for a picture without a window (`--export-design`).
    pub fn sheet_images(&self, doc: &str) -> Vec<DecodedImage> {
        decoded(&self.resolve(doc)).collect()
    }
}
