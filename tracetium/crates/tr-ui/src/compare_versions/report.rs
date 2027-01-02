//! Export Report…: one page (HTML with its picture inside) that shows a comparison without Tracetium.

use super::picture::{self, Look};
use super::window::CompareWindow;
use super::Comparison;
use egui::Color32;
use std::path::PathBuf;
use tr_edit::versions::Change;
use tr_render::View;

/// Longer side of the picture (pixels).
const PICTURE: f32 = 2400.0;

impl CompareWindow {
    /// The whole document with both versions and the numbers of the rows, as a PNG file.
    fn png(&self, ctx: &egui::Context) -> Result<Vec<u8>, String> {
        let c = &self.comparison;
        let whole = picture::whole(c);
        let (w, h) = (whole.width().max(1) as f32, whole.height().max(1) as f32);
        // a very long and narrow board still gets room for its numbers
        let k = PICTURE / w.max(h);
        let px = [w * k, h * k].map(|v| (v + 120.0).round() as usize);
        let ppp = ctx.pixels_per_point();
        let rect = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(px[0] as f32 / ppp, px[1] as f32 / ppp),
        );
        let mut view = View::new(rect);
        view.fit(whole, 0.02);
        let layer = egui::LayerId::new(egui::Order::Background, egui::Id::new("compare_report"));
        let look = Look {
            layer: self.look.layer,
            ..Look::default()
        };
        // the colours of the file and the pixels of the embedded pictures, as in every other output
        let pic = tr_render::palette::with_document_colours(|| {
            let painter = egui::Painter::new(ctx.clone(), layer, rect);
            self.picture.paint(&painter, &view, c, &look, None, true);
            let shapes = ctx.graphics_mut(|g| std::mem::take(g.entry(layer)));
            let shapes = shapes.all_entries().cloned().collect();
            tr_render::sheet::with_sheet_images(self.picture.all_images(), || {
                tr_render::raster::picture(ctx, shapes, px, picture::ground(&c.new))
            })
        });
        let mut out = Vec::new();
        image::write_buffer_with_format(
            &mut std::io::Cursor::new(&mut out),
            &pic.rgba,
            pic.w as u32,
            pic.h as u32,
            image::ExtendedColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .map_err(|e| format!("the picture could not be made: {e}"))?;
        Ok(out)
    }

    /// The page.
    pub fn report_html(&self, ctx: &egui::Context) -> Result<String, String> {
        let picture = tr_pdn_report::base64(&self.png(ctx)?);
        Ok(html(&self.comparison, &picture))
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn css(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// What tells the page of this comparison from the page of another one. A number made from the two paths (FNV-1a):
/// the page is handed on, so it does not say where the files are.
fn mark(c: &Comparison) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for v in [&c.old, &c.new] {
        for part in [v.path.to_string_lossy().as_ref(), v.name.as_str()] {
            for b in part.bytes().chain([0]) {
                h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    format!("<meta name=\"comparison\" content=\"{h:016x}\">")
}

fn html(c: &Comparison, picture: &str) -> String {
    let (old, new) = (esc(&c.old.name), esc(&c.new.name));
    let mut rows = String::new();
    let mut legend = String::new();
    let paper = picture::on_paper(&c.new);
    for k in Change::ALL {
        let n = c.rows.iter().filter(|r| r.diff.change == k).count();
        let (col, line) = (
            css(picture::colour(k, paper)),
            match k {
                Change::Removed => "dashed",
                Change::Added => "solid",
                Change::Changed => "double",
            },
        );
        legend.push_str(&format!(
            "<span class=\"k\" style=\"border:4px {line} {col}\">{} {}: {n}</span>",
            k.sign(),
            k.label()
        ));
    }
    for (i, r) in c.rows.iter().enumerate() {
        let details: Vec<String> = r.diff.details.iter().map(|d| esc(&d.text())).collect();
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{} {}</td><td>{}</td><td>{}</td></tr>\n",
            i + 1,
            r.diff.change.sign(),
            r.diff.change.label(),
            esc(&r.diff.title()),
            details.join("<br>")
        ));
    }
    let gaps: String = (c.incomplete().iter())
        .map(|g| format!("<p><b>Not compared:</b> {}</p>\n", esc(g)))
        .collect();
    let table = if let Some(sure) = c.no_difference() {
        format!("<p>{}</p>", sure.sentence())
    } else {
        format!(
            "<table><thead><tr><th>No.</th><th>Change</th><th>Object</th><th>What differs</th></tr></thead>\n\
             <tbody>\n{rows}</tbody></table>"
        )
    };
    let said = c.counted();
    let mark = mark(c);
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">{mark}\n\
         <title>Version Comparison: {new}</title>\n<style>\n\
         body{{font:14px/1.45 sans-serif;margin:24px;max-width:1400px}}\n\
         img{{width:100%;border:1px solid;margin:12px 0}}\n\
         table{{border-collapse:collapse;width:100%}}\n\
         th,td{{border-bottom:1px solid;padding:4px 8px;text-align:left;vertical-align:top}}\n\
         .k{{display:inline-block;padding:2px 8px;margin-right:12px}}\n\
         </style></head><body>\n<h1>Version Comparison</h1>\n\
         <p><b>Old:</b> {old}<br><b>New:</b> {new}<br>{said}</p>\n<p>{legend}</p>\n{gaps}\
         <img alt=\"Both versions with the differences marked\" src=\"data:image/png;base64,{picture}\">\n\
         {table}\n</body></html>\n"
    )
}

/// Longest filename component (bytes) accepted by common filesystems; UTF-8 byte length also bounds UTF-16 code units.
const MAX_COMPONENT_BYTES: usize = 255;

/// Upper bound on numbered report candidates checked before giving up.
const MAX_REPORT_CANDIDATES: usize = 10_000;

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn bounded_component(prefix: &str, name: &str, max_bytes: usize, trim_trailing: bool) -> String {
    let budget = max_bytes.saturating_sub(prefix.len());
    let shortened = if name.len() <= budget {
        name.to_string()
    } else if let Some((stem, ext)) = name.rsplit_once('.') {
        let ext_len = ext.len() + 1;
        if !stem.is_empty() && !ext.is_empty() && ext_len <= 16 && ext_len < budget {
            format!("{}.{ext}", truncate_utf8(stem, budget - ext_len))
        } else {
            truncate_utf8(name, budget).to_string()
        }
    } else {
        truncate_utf8(name, budget).to_string()
    };
    let shortened = if trim_trailing {
        shortened.trim_end_matches([' ', '.'])
    } else {
        shortened.as_str()
    };
    format!("{prefix}{shortened}")
}

impl crate::TracetiumApp {
    /// Export Report…: `Project Outputs for <project>/Version Comparison - <document>.html`; without a project the
    /// page goes beside the new version. The page of another comparison is never written over
    /// ([`Self::compare_report_path`]).
    pub(super) fn compare_export(&mut self, ctx: &egui::Context, w: &CompareWindow) {
        let what = "Version Comparison";
        let written = self.compare_report_path(w).and_then(|path| {
            w.report_html(ctx).and_then(|html| {
                path.parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|_| std::fs::write(&path, html))
                    .map_err(|e| crate::open_input::readable_io_error(&e, &path))
            })?;
            Ok(path)
        });
        match written {
            Ok(path) => {
                self.messages.push(format!("{what} → {}", path.display()));
                self.toast = Some(crate::toast::files_written(what, &[path]));
            }
            Err(e) => {
                self.messages.push(format!("[Error] {what}: {e}"));
                self.toast = Some(crate::toast::files_written(what, &[]));
            }
        }
    }

    /// Where Export Report… writes: the same comparison into its own page again, another one (a document of the same
    /// name in another folder, another old version) into `… (2).html` and so on. Long file names are shortened to fit
    /// filesystem component limits, and persistent read errors are returned instead of looping.
    pub fn compare_report_path(&self, w: &CompareWindow) -> Result<PathBuf, String> {
        let file = &w.comparison.new.path;
        let stem = |p: &std::path::Path| {
            p.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        };
        let max_suffix = format!(" ({MAX_REPORT_CANDIDATES}).html").len();
        let max_base = MAX_COMPONENT_BYTES.saturating_sub(max_suffix);
        let doc_name = super::file_name(file);
        let base = bounded_component("Version Comparison - ", &doc_name, max_base, false);
        let place = |name: String| match &self.project {
            Some(p) => {
                let outputs = bounded_component(
                    "Project Outputs for ",
                    &stem(&p.file),
                    MAX_COMPONENT_BYTES,
                    true,
                );
                p.dir.join(outputs).join(name)
            }
            None => file.with_file_name(name),
        };
        let mark = mark(&w.comparison);
        for n in 1..=MAX_REPORT_CANDIDATES {
            let name = if n == 1 {
                format!("{base}.html")
            } else {
                format!("{base} ({n}).html")
            };
            let candidate = place(name);
            match std::fs::read(&candidate) {
                Ok(page) => {
                    if page.windows(mark.len()).any(|w| w == mark.as_bytes()) {
                        return Ok(candidate);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(candidate),
                Err(e) if e.kind() == std::io::ErrorKind::IsADirectory => continue,
                Err(e) => return Err(crate::open_input::readable_io_error(&e, &candidate)),
            }
        }
        Err(format!(
            "No free report file name for {doc_name} after {MAX_REPORT_CANDIDATES} tries"
        ))
    }
}
