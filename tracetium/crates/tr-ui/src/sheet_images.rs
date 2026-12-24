//! The images embedded in the open project's sheets, handed to the sheet painter: textures for the window, pixels for
//! outputs and for pictures drawn without the window.
use crate::{decode_rgba, TracetiumApp};
use std::path::Path;

/// An image of a sheet file: file name, width, height, straight RGBA rows from the top.
type Decoded = (String, u32, u32, Vec<u8>);

/// The embedded images (`Storage` stream) of a sheet file. Q-228 (RefEDA "Kind 9"): the alpha-keeping PNG after the
/// stored bitmap when there is one.
fn decoded(path: &Path) -> impl Iterator<Item = Decoded> {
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

    /// Without a window (`--export-design`): register the pixels of the images of every loaded sheet for outputs.
    pub fn register_sheet_image_pixels(&self) {
        let Some(p) = &self.project else {
            return;
        };
        for (d, _) in p.sheets.iter().filter(|(_, s)| s.is_ok()) {
            for (name, w, h, rgba) in decoded(&p.resolve(d)) {
                tr_render::sheet::register_image_pixels(&name, w, h, rgba);
            }
        }
    }
}
