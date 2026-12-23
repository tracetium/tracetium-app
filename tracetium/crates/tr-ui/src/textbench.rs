//! QUEUE Q-212 (Q-177 check 4): headless text-render timing of the most text-heavy schematic sheet of a project.
//!
//! No window and no GPU: the same [`TracetiumApp::ui`] the window runs is driven through a bare [`egui::Context`]
//! (the way the tests drive it), and every measured frame is the wall-clock time of `Context::run_ui` (UI, sheet
//! painter, text layout) plus `Context::tessellate` (shapes → triangles, text glyphs included). GPU upload and the
//! driver are NOT part of the number (that is the `--smoke` report of the real window).
//!
//! Which sheet: every schematic document of the project is loaded; the sheet with the most visible text objects wins
//! (ties: more rotated texts, then more objects). Its view: the whole sheet fitted into a 1600 × 1000 canvas (every
//! text, the rotated ones included, is in the view), then a pan / zoom cycle around that view like `--smoke`.
//! The report names the sheet only by an anonymous alias (`sheet <rank> of <count>`, ranked by text count) – corpus
//! file names never leave the machine (RUNBOOK §0.2); the file name is printed to the console only when asked
//! (`--show-name`), never written into the report.

use crate::TracetiumApp;
use tr_model::sch::{SchKind, Sheet};

/// Measured frames (after the warm-up) of one run unless the caller asks for another number.
pub const FRAMES: u32 = 120;
/// Frames drawn before measuring (document opened, view fitted, glyph atlas filled).
pub const WARMUP: u32 = 10;

/// Text statistics of one sheet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextCount {
    /// Visible text objects: labels, net labels, power ports, ports, sheet entries, text frames, sheet name / file
    /// name, designators, visible parameters with text, pins (their name / number).
    pub texts: usize,
    /// Of those, the ones turned by 90° or 270° (vertical text).
    pub rotated: usize,
    /// All objects of the sheet.
    pub objects: usize,
}

/// Count the texts of a sheet (see [`TextCount`]).
pub fn count_texts(s: &Sheet) -> TextCount {
    let mut c = TextCount {
        objects: s.objects.len(),
        ..Default::default()
    };
    for o in &s.objects {
        let text = match o.kind {
            SchKind::Label
            | SchKind::NetLabel
            | SchKind::PowerPort
            | SchKind::Port
            | SchKind::SheetEntry
            | SchKind::TextFrame
            | SchKind::SheetName
            | SchKind::SheetFileName
            | SchKind::Designator
            | SchKind::Parameter => !o.hidden && !o.text.trim().is_empty(),
            SchKind::Pin => o.show_name || o.show_designator,
            _ => false,
        };
        if text {
            c.texts += 1;
            if o.orientation % 2 == 1 {
                c.rotated += 1;
            }
        }
    }
    c
}

/// Result of one run.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// `sheet <rank> of <count>`.
    pub alias: String,
    /// File name of the measured sheet – for the console only, never in [`Report::to_json`].
    pub doc: String,
    pub sheets: usize,
    pub count: TextCount,
    /// Texts the painter drew in the fitted view's first measured frame.
    pub drawn_texts: usize,
    pub warmup: u32,
    /// Measured frame times in ms, in frame order.
    pub ms: Vec<f64>,
}

impl Report {
    fn pct(&self, q: f64) -> f64 {
        let mut b = self.ms.clone();
        b.sort_by(|a, c| a.total_cmp(c));
        if b.is_empty() {
            return -1.0;
        }
        b[((b.len() - 1) as f64 * q).round() as usize]
    }
    pub fn p50(&self) -> f64 {
        self.pct(0.5)
    }
    pub fn p95(&self) -> f64 {
        self.pct(0.95)
    }
    pub fn max(&self) -> f64 {
        self.pct(1.0)
    }
    /// The run measured what it says: frames sampled, every time positive, the sheet has texts and they were drawn.
    pub fn ok(&self) -> bool {
        !self.ms.is_empty()
            && self.ms.iter().all(|m| m.is_finite() && *m > 0.0)
            && self.count.texts > 0
            && self.drawn_texts > 0
    }
    /// JSON report (no file names, no paths).
    pub fn to_json(&self) -> String {
        format!(
            "{{\"ok\":{},\"sheet\":{:?},\"sheets\":{},\"texts\":{},\"rotated_texts\":{},\"objects\":{},\
             \"drawn_texts\":{},\"view\":\"whole sheet fitted into 1600x1000, pan/zoom cycle\",\
             \"method\":\"headless: egui Context::run_ui (UI + sheet painter + text layout) + tessellate, wall clock, \
             no GPU\",\"warmup\":{},\"frames\":{},\"ms_p50\":{:.3},\"ms_p95\":{:.3},\"ms_max\":{:.3}}}\n",
            self.ok(),
            self.alias,
            self.sheets,
            self.count.texts,
            self.count.rotated,
            self.count.objects,
            self.drawn_texts,
            self.warmup,
            self.ms.len(),
            self.p50(),
            self.p95(),
            self.max()
        )
    }
    /// Console lines.
    pub fn lines(&self) -> Vec<String> {
        vec![
            format!(
                "{}: {} texts ({} rotated), {} objects, {} texts drawn",
                self.alias,
                self.count.texts,
                self.count.rotated,
                self.count.objects,
                self.drawn_texts
            ),
            format!(
                "{} frames after {} warm-up: p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms",
                self.ms.len(),
                self.warmup,
                self.p50(),
                self.p95(),
                self.max()
            ),
        ]
    }
}

/// Pick the most text-heavy sheet: (rank-sorted list of (doc, count)), best first.
pub fn rank_sheets(app: &mut TracetiumApp) -> Vec<(String, TextCount)> {
    let Some(p) = app.project.as_mut() else {
        return Vec::new();
    };
    let docs: Vec<String> = p
        .project
        .documents
        .iter()
        .map(|d| d.path.clone())
        .filter(|d| d.to_ascii_lowercase().ends_with(".schdoc"))
        .collect();
    let mut v: Vec<(String, TextCount)> = docs
        .into_iter()
        .filter_map(|d| {
            let c = count_texts(p.load(&d).ok()?);
            Some((d, c))
        })
        .collect();
    v.sort_by(|a, b| {
        (b.1.texts, b.1.rotated, b.1.objects)
            .cmp(&(a.1.texts, a.1.rotated, a.1.objects))
            .then_with(|| a.0.cmp(&b.0))
    });
    v
}

fn input(t: f64) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 1000.0),
        )),
        time: Some(t),
        predicted_dt: 1.0 / 60.0,
        ..Default::default()
    }
}

/// Open `project`, pick the most text-heavy sheet and time `frames` frames of it (see the module text).
pub fn run(project: &std::path::Path, frames: u32) -> Result<Report, String> {
    let mut app = TracetiumApp::new();
    app.open_project(project)?;
    let ranked = rank_sheets(&mut app);
    let Some((doc, count)) = ranked.first().cloned() else {
        return Err("the project has no schematic sheet that opens".into());
    };
    app.open_document(&doc);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    let frame = |app: &mut TracetiumApp, t: &mut f64| {
        *t += 1.0 / 60.0;
        let mut out = ctx.run_ui(input(*t), |ui| app.ui(ui));
        // no GPU: the font atlas / image uploads are not applied anywhere
        out.textures_delta.clear();
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        std::hint::black_box(prims.len());
    };
    for _ in 0..WARMUP {
        frame(&mut app, &mut t);
    }
    let drawn_texts = app.last_paint.get(&doc).map(|p| p.texts).unwrap_or(0);
    let mut ms = Vec::with_capacity(frames as usize);
    for k in 0..frames {
        // the same pan / zoom cycle as `--smoke` (zoom in 20 frames, out 20; pan 10 right, 10 left)
        if let Some(v) = app.project.as_mut().and_then(|p| p.views.get_mut(&doc)) {
            let c = v.screen.center();
            v.zoom_at(
                c,
                if (k / 20).is_multiple_of(2) {
                    1.05
                } else {
                    1.0 / 1.05
                },
            );
            v.pan(egui::vec2(
                if (k / 10).is_multiple_of(2) {
                    7.0
                } else {
                    -7.0
                },
                3.0,
            ));
        }
        let t0 = std::time::Instant::now();
        frame(&mut app, &mut t);
        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(Report {
        alias: format!("sheet 1 of {}", ranked.len()),
        doc,
        sheets: ranked.len(),
        count,
        drawn_texts,
        warmup: WARMUP,
        ms,
    })
}
