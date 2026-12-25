//! File › Fabrication Outputs › Order PCB… (QUEUE Q-116, stage 1 of the ordering roadmap item): the fabrication
//! package of a board – Gerber / drill set, bill of materials, pick-and-place file, the board's parameters and a
//! manifest – shown before anything is written and saved as ONE zip file. Offline: this module opens no network
//! connection and nothing is uploaded; the user takes the file to the maker's site himself.
//!
//! The package comes from tr-out `fab_package` (the functions the single output commands call); this module adds
//! the window, the SHA-256 digests of the manifest and the deterministic zip.
//!
//! QUEUE Q-149: the package is built on a worker thread from a snapshot of the board (the window shows
//! "Building the package…" meanwhile and stays usable), and the bill of materials comes from the board's components
//! or – the user's choice in the window – from the compiled schematic, as Reports › Bill of Materials lists it.

use crate::{dialog_window, esc_closes, release, tab_name, toast, TracetiumApp, VERSION};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
pub use tr_out::fab_package::BomSource;
use tr_out::fab_package::{self, FabPackage, MANIFEST_NAME};

/// Folder of the package under the project's output folder.
pub const ORDER_DIR: &str = "Order";

/// What the package was built from: the board document's revision, its saved state, the variant, the quantity
/// and the source of the bill of materials.
type BuiltFrom = (u64, bool, Option<String>, u32, BomSource);

/// What the worker thread hands back: the package, its manifest, the parts the compiled schematic added to the
/// bill of materials and the time the build took (ms).
type JobResult = Result<(FabPackage, String, usize, f64, Option<String>), String>;

/// A package being built on a worker thread (QUEUE Q-149) from a snapshot of the board.
#[derive(Debug)]
struct Job {
    from: BuiltFrom,
    rx: mpsc::Receiver<JobResult>,
}

/// Everything the worker needs – a snapshot; the model is not touched while it runs.
struct Inputs {
    board: tr_model::Board,
    params: Vec<(String, String)>,
    variant: Option<tr_io_refeda::project::ProjectVariant>,
    variant_name: Option<String>,
    project: String,
    doc: String,
    quantity: u32,
    bom_source: BomSource,
    /// The parts of the compiled schematic ([`BomSource::Schematic`] only).
    bom_parts: Vec<tr_conn::protel::SchPart>,
}

/// How the Messages line about left-out paste begins.
const PASTE_NOTE: &str = "[Info] No paste for ";

/// The Messages line of an output whose paste layers leave out the parts `variant`, called `name`, does not fit;
/// `None` when none of them has a surface-mount pad (a through-hole part has no paste to lose).
pub(crate) fn paste_note(
    board: &tr_model::Board,
    variant: &tr_out::assembly::Variant,
    name: &str,
) -> Option<String> {
    let mut parts = variant.not_fitted_ids(board);
    let smd = |p: &&tr_model::Pad| matches!(p.stack, tr_model::PadStack::Smd { .. });
    let with_paste: std::collections::HashSet<_> = board
        .pads()
        .iter()
        .filter(smd)
        .filter_map(|p| p.component)
        .collect();
    parts.retain(|c| with_paste.contains(c));
    let n = parts.len();
    let parts = if n == 1 { "part" } else { "parts" };
    (n > 0).then(|| format!("{PASTE_NOTE}{n} {parts} the variant \"{name}\" does not fit"))
}

/// The lines of [`paste_note`] among the messages of an OutJob output, with the name of the output.
pub(crate) fn paste_notes_of(messages: &[String], output: &str) -> Vec<String> {
    let notes = messages.iter().filter(|m| m.starts_with(PASTE_NOTE));
    notes
        .map(|m| format!("[Info] {output}: {}", &m["[Info] ".len()..]))
        .collect()
}

/// The Messages line of a copper output for poured copper past the board outline (QUEUE Q-456).
pub(crate) fn outline_warning(board: &tr_model::Board) -> Option<String> {
    tr_check::past_outline::warning(board).map(|w| format!("[Warning] {w}"))
}

/// Keep the lines of [`outline_warning`] among `messages` in `notes`, each once: several outputs of one board say
/// the same.
pub(crate) fn keep_outline_warnings(notes: &mut Vec<String>, messages: &[String]) {
    let start = format!("[Warning] {}", tr_check::past_outline::WARNING);
    for m in messages.iter().filter(|m| m.starts_with(&start)) {
        if !notes.contains(m) {
            notes.push(m.clone());
        }
    }
}

/// Build the package and its manifest from `inp` (runs on the worker thread): the texts and the parts as the
/// single output commands write them – project parameters in special strings, the variant's alternate values in
/// the BOM and the pick-and-place file, and with [`BomSource::Schematic`] the bill of materials of Reports › Bill
/// of Materials (the parts of the compiled schematic that have no footprint on the board are listed too).
fn build_package(inp: &Inputs) -> (FabPackage, String, usize) {
    let ss = tr_out::font::with_special_strings(&inp.board, &inp.params);
    let board = ss.as_ref().unwrap_or(&inp.board);
    let variant = tr_out::assembly::Variant {
        not_fitted: inp
            .variant
            .as_ref()
            .map(|v| v.not_fitted.clone())
            .unwrap_or_default(),
    };
    let gopts = tr_out::gerber::GerberOptions {
        software_version: format!("Tracetium {}", VERSION),
        project_id: Some(inp.project.clone()),
        ..Default::default()
    };
    let mut pkg = fab_package::build(board, &variant, &gopts, &Default::default());
    let bom_aug = match inp.bom_source {
        BomSource::Schematic => crate::project::bom_board(board, &inp.bom_parts),
        BomSource::Board => None,
    };
    let bom_added = bom_aug
        .as_ref()
        .map_or(0, |b| b.components().len() - board.components().len());
    let alt = inp.variant.as_ref().filter(|v| !v.params.is_empty());
    if bom_aug.is_some() || alt.is_some() {
        let with = |b: &tr_model::Board| match alt {
            Some(v) => crate::variant_board(b, v),
            None => b.clone(),
        };
        let bom_name = format!("{}/bom.csv", fab_package::ASSEMBLY_DIR);
        let pnp_name = format!("{}/pick_place.csv", fab_package::ASSEMBLY_DIR);
        for f in &mut pkg.files {
            if f.name == bom_name {
                f.bytes =
                    tr_out::assembly::bom_csv(&with(bom_aug.as_ref().unwrap_or(board)), &variant);
            } else if f.name == pnp_name && alt.is_some() {
                // placement is what stands on the board: never the schematic-only parts
                f.bytes = tr_out::assembly::pick_and_place_csv(
                    &with(board),
                    &variant,
                    &tr_out::assembly::PnpOptions::order_package(),
                );
            }
        }
    }
    let generator = format!("Tracetium {VERSION}");
    let manifest = fab_package::manifest_json(
        &pkg,
        &fab_package::ManifestMeta {
            generator: &generator,
            project: &inp.project,
            board: &inp.doc,
            variant: inp.variant_name.as_deref().unwrap_or(""),
            quantity: inp.quantity,
            bom_source: inp.bom_source,
        },
        &|b| release::sha256_hex(b),
    );
    (pkg, manifest, bom_added)
}

/// State of the Order PCB window.
#[derive(Debug, Default)]
pub struct OrderWindow {
    /// The board document the package is for.
    pub doc: String,
    /// Boards to order (kept for the session; written into the manifest).
    pub quantity: u32,
    /// What `assembly/bom.csv` is made from (kept for the session; written into the manifest).
    pub bom_source: BomSource,
    /// The package and its manifest as last built; `None` while it is being built, while the board has unsaved
    /// changes or when it cannot be read.
    pub built: Option<(FabPackage, String)>,
    from: Option<BuiltFrom>,
    /// The build that runs on the worker thread.
    job: Option<Job>,
    /// Parts of the compiled schematic without a footprint on the board that the bill of materials lists
    /// ([`BomSource::Schematic`]).
    pub bom_added: usize,
    /// Poured copper past the board outline, said in the window ([`tr_check::past_outline`]).
    pub past_outline: Option<String>,
    /// Sheets the compiled schematic could not take (one line each, [`BomSource::Schematic`]).
    pub bom_notes: Vec<String>,
    /// How long the last build took on its thread (ms).
    pub build_ms: Option<f64>,
    /// The board has changes that are not saved: the package would not be the file on disk.
    pub unsaved: bool,
    /// Where the package was last saved.
    pub saved: Option<PathBuf>,
    /// Why the package could not be built or written (one sentence).
    pub error: Option<String>,
}

impl OrderWindow {
    /// The variants of the project changed: the package on show is not theirs any more.
    pub(crate) fn forget_package(&mut self) {
        self.from = None;
        self.job = None;
        self.built = None;
    }
}

/// A size as a person reads it.
pub fn size_text(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} kB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// A length of the board parameters: millimetres, or "–" when the board does not say.
fn mm_text(v: Option<tr_model::Coord>, decimals: usize) -> String {
    match v {
        Some(v) => format!("{:.*} mm", decimals, tr_model::units::to_mm(v)),
        None => "–".into(),
    }
}

/// The rows of the "Board parameters" grid: (name, value, hover text).
pub fn parameter_rows(
    p: &fab_package::BoardParameters,
) -> Vec<(&'static str, String, &'static str)> {
    vec![
        (
            "Copper layers",
            p.copper_layers.to_string(),
            "Copper layers of the layer stack",
        ),
        (
            "Board size",
            match p.size {
                Some((w, h)) => format!(
                    "{:.2} × {:.2} mm",
                    tr_model::units::to_mm(w),
                    tr_model::units::to_mm(h)
                ),
                None => "–".into(),
            },
            "Bounding box of the board outline",
        ),
        (
            "Thickness",
            mm_text(p.thickness, 2),
            "Thickness of the layer stack",
        ),
        (
            "Smallest track width",
            mm_text(p.min_track_width, 3),
            "The narrowest track or arc on a copper layer (measured on the board)",
        ),
        (
            "Smallest clearance (rule)",
            mm_text(p.min_clearance_rule, 3),
            "The smallest gap of the enabled Clearance rules – what the design allows, not a measured distance (run the Design Rule Check to measure)",
        ),
        (
            "Smallest hole",
            mm_text(p.min_hole, 3),
            "The smallest drilled hole of a pad or via (a slot by its width)",
        ),
        (
            "Smallest annular ring",
            mm_text(p.min_annular_ring, 3),
            "(land − hole) / 2 of the vias and the plated through pads with a simple land",
        ),
        (
            "Holes",
            if p.slots > 0 {
                format!("{} ({} vias, {} slots)", p.holes, p.vias, p.slots)
            } else {
                format!("{} ({} vias)", p.holes, p.vias)
            },
            "Drilled holes: pads with a hole and vias",
        ),
        (
            "Components top / bottom",
            format!("{} / {}", p.components.0, p.components.1),
            "Components the variant fits, by board side",
        ),
        (
            "SMD pads top / bottom",
            format!("{} / {}", p.smd_pads.0, p.smd_pads.1),
            "Surface-mount pads of the fitted components, by copper side",
        ),
    ]
}

/// Deterministic zip of `files` (name, bytes): entries in the given order, fixed 1980-01-01 timestamps, deflate –
/// the conventions of [`release::zip_dir`]. Written beside `out` and renamed, so `out` is never half a file.
pub fn zip_files(files: &[(&str, &[u8])], out: &Path) -> Result<(), String> {
    let tmp = out.with_extension("zip.tmp");
    let io = |e: std::io::Error, p: &Path| format!("{}: {e}", p.display());
    {
        let f = std::fs::File::create(&tmp).map_err(|e| io(e, &tmp))?;
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(0o644);
        for (name, bytes) in files {
            z.start_file(*name, opts).map_err(|e| e.to_string())?;
            z.write_all(bytes).map_err(|e| e.to_string())?;
        }
        z.finish().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, out).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io(e, out)
    })
}

/// The result of the build that was started from `from` goes into the window.
fn order_take(w: &mut OrderWindow, from: BuiltFrom, res: JobResult) {
    w.from = Some(from);
    match res {
        Ok((pkg, manifest, added, ms, past_outline)) => {
            w.past_outline = past_outline;
            w.built = Some((pkg, manifest));
            w.bom_added = added;
            w.build_ms = Some(ms);
            w.error = None;
        }
        Err(e) => {
            w.built = None;
            w.error = Some(e);
        }
    }
}

impl TracetiumApp {
    /// File › Fabrication Outputs › Order PCB…: show the window for board `doc`.
    pub fn open_order_pcb(&mut self, doc: &str) {
        let quantity = self.order_quantity.clamp(1, 100_000);
        self.order_pcb = Some(OrderWindow {
            doc: doc.to_string(),
            quantity,
            bom_source: self.order_bom_source,
            ..Default::default()
        });
        self.order_pcb_refresh();
    }

    /// Is the Order PCB window shown (tests / the UI driver)?
    pub fn order_pcb_is_open(&self) -> bool {
        self.order_pcb.is_some()
    }

    /// Is the package of the Order PCB window being built right now?
    pub fn order_pcb_building(&self) -> bool {
        self.order_pcb.as_ref().is_some_and(|w| w.job.is_some())
    }

    /// Wait for the package that is being built and take it (scripts, tools and tests; the window polls instead).
    /// False = nothing was being built.
    pub fn order_pcb_wait(&mut self) -> bool {
        let mut had = false;
        // a result that is stale by the time it arrives starts the next build: wait for that one too
        for _ in 0..8 {
            self.order_pcb_refresh();
            let Some(w) = self.order_pcb.as_mut() else {
                break;
            };
            let Some(job) = w.job.take() else {
                break;
            };
            had = true;
            let res = job
                .rx
                .recv()
                .unwrap_or_else(|_| Err("the package build stopped without a result".into()));
            order_take(w, job.from, res);
        }
        had
    }

    /// Bring the package of the window's board up to date: take the result of a finished build, and start a new
    /// build on a worker thread – from a snapshot of the board – when the board, its saved state, the variant,
    /// the quantity or the source of the bill of materials changed since the last one (QUEUE Q-149; the window
    /// stays usable while a large board is built). A board with unsaved changes gets no package (it is built from
    /// the saved file).
    pub fn order_pcb_refresh(&mut self) {
        let Some(mut w) = self.order_pcb.take() else {
            return;
        };
        if let Some(job) = w.job.take() {
            match job.rx.try_recv() {
                Ok(res) => order_take(&mut w, job.from, res),
                Err(mpsc::TryRecvError::Empty) => w.job = Some(job),
                Err(mpsc::TryRecvError::Disconnected) => order_take(
                    &mut w,
                    job.from,
                    Err("the package build stopped without a result".into()),
                ),
            }
        }
        let variant_name = self.variant.clone();
        let ctx = self.egui_ctx.clone();
        let res: Result<Option<(BuiltFrom, Inputs, Vec<String>)>, String> = (|| {
            let p = self.project.as_mut().ok_or("No project is open.")?;
            let prj_name = p
                .file
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let from: BuiltFrom = {
                let lb = p.load_board(&w.doc).as_ref().map_err(|e| e.clone())?;
                (
                    lb.ed.revision,
                    lb.ed.is_dirty(),
                    variant_name.clone(),
                    w.quantity,
                    w.bom_source,
                )
            };
            // nothing changed: the package is there, is being built, or could not be built from this state
            let current = w.job.as_ref().map(|j| &j.from).or(w.from.as_ref());
            if current == Some(&from) {
                return Ok(None);
            }
            w.job = None;
            w.built = None;
            w.build_ms = None;
            w.unsaved = from.1;
            if from.1 {
                w.from = Some(from);
                w.error = None;
                return Ok(None);
            }
            // the compiled schematic is taken here (it needs the project); everything else runs on the thread
            let (bom_parts, bom_errs) = match w.bom_source {
                BomSource::Schematic => p.compiled_parts(),
                BomSource::Board => (Vec::new(), Vec::new()),
            };
            let variant = variant_name
                .as_ref()
                .and_then(|v| p.variants().into_iter().find(|x| &x.name == v));
            if let (None, Some(name)) = (&variant, &variant_name) {
                return Err(format!("The project has no variant \"{name}\"."));
            }
            let params = p.parameters();
            let lb = p.load_board(&w.doc).as_ref().map_err(|e| e.clone())?;
            let inp = Inputs {
                board: lb.board().clone(),
                params,
                variant,
                variant_name: variant_name.clone(),
                project: prj_name,
                doc: tab_name(&w.doc).to_string(),
                quantity: w.quantity,
                bom_source: w.bom_source,
                bom_parts,
            };
            Ok(Some((from, inp, bom_errs)))
        })();
        match res {
            Ok(Some((from, inp, notes))) => {
                let (tx, rx) = mpsc::channel();
                let spawned = std::thread::Builder::new()
                    .name("order-package".into())
                    .spawn(move || {
                        let t0 = std::time::Instant::now();
                        let (pkg, manifest, added) = build_package(&inp);
                        let past = tr_check::past_outline::warning(&inp.board);
                        let ms = t0.elapsed().as_secs_f64() * 1000.0;
                        let _ = tx.send(Ok((pkg, manifest, added, ms, past)));
                        if let Some(ctx) = &ctx {
                            ctx.request_repaint();
                        }
                    });
                w.bom_notes = notes;
                w.bom_added = 0;
                w.past_outline = None;
                w.error = None;
                match spawned {
                    Ok(_) => w.job = Some(Job { from, rx }),
                    Err(e) => {
                        w.from = Some(from);
                        w.error = Some(format!("The package could not be built ({e})."));
                    }
                }
            }
            Ok(None) => {}
            Err(e) => {
                w.job = None;
                w.built = None;
                w.from = None;
                w.error = Some(e);
            }
        }
        self.order_pcb = Some(w);
    }

    /// Where Save Package writes: `<project folder>/Project Outputs for <project>/Order/<project>_<board>.zip`.
    pub fn order_pcb_path(&self) -> Option<PathBuf> {
        let (p, w) = (self.project.as_ref()?, self.order_pcb.as_ref()?);
        let prj = p.file.file_stem()?.to_string_lossy().to_string();
        let stem = tab_name(&w.doc);
        let stem = stem.rsplit_once('.').map_or(stem, |x| x.0);
        Some(
            p.dir
                .join(format!("Project Outputs for {prj}"))
                .join(ORDER_DIR)
                .join(format!("{prj}_{stem}.zip")),
        )
    }

    /// Save Package: the files of the package and `manifest.json` as one deterministic zip. Returns the path; the
    /// result is also named in Messages and by a toast.
    pub fn save_order_package(&mut self) -> Result<PathBuf, String> {
        self.order_pcb_refresh();
        self.order_pcb_wait();
        let out = self
            .order_pcb_path()
            .ok_or_else(|| "No project is open.".to_string())?;
        let res = (|| {
            let w = self
                .order_pcb
                .as_ref()
                .ok_or("The Order PCB window is not open.")?;
            if w.unsaved {
                return Err(format!(
                    "{} has unsaved changes – save it first (the package is built from the saved file).",
                    tab_name(&w.doc)
                ));
            }
            let (pkg, manifest) = w
                .built
                .as_ref()
                .ok_or_else(|| w.error.clone().unwrap_or_else(|| "No package.".into()))?;
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            let mut files: Vec<(&str, &[u8])> = pkg
                .files
                .iter()
                .map(|f| (f.name.as_str(), f.bytes.as_slice()))
                .collect();
            files.push((MANIFEST_NAME, manifest.as_bytes()));
            zip_files(&files, &out)?;
            let size = std::fs::metadata(&out)
                .map(|m| m.len() as usize)
                .unwrap_or(0);
            Ok((files.len(), size))
        })();
        match res {
            Ok((n, size)) => {
                self.messages.push(format!(
                    "Order PCB: package saved – {n} files, {} – {}",
                    size_text(size),
                    out.display()
                ));
                self.toast = Some(toast::files_written(
                    "Order package",
                    std::slice::from_ref(&out),
                ));
                if let Some(w) = self.order_pcb.as_mut() {
                    w.saved = Some(out.clone());
                    w.error = None;
                }
                Ok(out)
            }
            Err(e) => {
                self.messages.push(format!("[Error] Order PCB: {e}"));
                if let Some(w) = self.order_pcb.as_mut() {
                    w.error = Some(e.clone());
                }
                Err(e)
            }
        }
    }

    /// The Order PCB window.
    pub(crate) fn order_pcb_window(&mut self, ui: &mut egui::Ui) {
        if self.order_pcb.is_none() {
            return;
        }
        self.order_pcb_refresh();
        let Some(w) = self.order_pcb.as_ref() else {
            return;
        };
        let doc = tab_name(&w.doc).to_string();
        let variant = self
            .variant
            .clone()
            .unwrap_or_else(|| "[No Variations]".into());
        let mut quantity = w.quantity;
        let mut bom_source = w.bom_source;
        let unsaved = w.unsaved;
        let building = w.job.is_some();
        let bom_line = (w.bom_source == BomSource::Schematic && w.built.is_some()).then(|| {
            format!(
                "BOM from the compiled schematic: {} part(s) without a footprint on the board added",
                w.bom_added
            )
        });
        let bom_notes = w.bom_notes.clone();
        let past_outline = w.past_outline.clone().filter(|_| w.built.is_some());
        let build_ms = w.build_ms;
        let rows = w
            .built
            .as_ref()
            .map(|(pkg, _)| parameter_rows(&pkg.parameters))
            .unwrap_or_default();
        let files: Vec<(String, usize)> = w
            .built
            .as_ref()
            .map(|(pkg, m)| {
                let mut v: Vec<(String, usize)> = pkg
                    .files
                    .iter()
                    .map(|f| (f.name.clone(), f.bytes.len()))
                    .collect();
                v.push((MANIFEST_NAME.to_string(), m.len()));
                v
            })
            .unwrap_or_default();
        let skipped: Vec<String> = w
            .built
            .as_ref()
            .map(|(pkg, _)| {
                pkg.files
                    .iter()
                    .flat_map(|f| {
                        f.skipped
                            .iter()
                            .map(move |(what, n)| format!("{}: {n} × {what}", f.name))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let error = w.error.clone();
        let saved = w.saved.clone();
        let total: usize = files.iter().map(|f| f.1).sum();
        let (mut open, mut save, mut save_all, mut close) = (true, false, false, false);
        let dlg = dialog_window(ui.ctx(), "Order PCB")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .show(ui.ctx(), |ui| {
                ui.label(format!("Board: {doc} · Variant: {variant}"));
                ui.separator();
                ui.strong("Board parameters");
                egui::Grid::new("order_parameters")
                    .num_columns(2)
                    .striped(true)
                    .show(ui, |ui| {
                        for (name, value, hover) in &rows {
                            ui.label(*name).on_hover_text(*hover);
                            ui.label(value).on_hover_text(*hover);
                            ui.end_row();
                        }
                    });
                ui.horizontal(|ui| {
                    ui.label("Quantity");
                    ui.add(egui::DragValue::new(&mut quantity).range(1..=100_000))
                        .on_hover_text("Boards to order – written into the package's manifest");
                });
                ui.horizontal(|ui| {
                    ui.label("Bill of materials from")
                        .on_hover_text("What assembly/bom.csv of the package lists");
                    ui.radio_value(&mut bom_source, BomSource::Board, BomSource::Board.label())
                        .on_hover_text("The components placed on the board – what a maker assembles");
                    ui.radio_value(
                        &mut bom_source,
                        BomSource::Schematic,
                        BomSource::Schematic.label(),
                    )
                    .on_hover_text(
                        "The parts of the compiled schematic, as Reports › Bill of Materials lists them – parts without a footprint on the board are included",
                    );
                });
                ui.separator();
                if building {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Building the package…").on_hover_text(
                            "The files are made on a worker thread from the saved board; the window and the board stay usable",
                        );
                    });
                } else if unsaved {
                    ui.colored_label(
                        crate::theme::palette(ui.ctx()).wrn,
                        format!(
                            "{doc} has unsaved changes – the package is built from the saved file."
                        ),
                    );
                    if ui
                        .button("Save All")
                        .on_hover_text("Save every modified document, then the package can be saved")
                        .clicked()
                    {
                        save_all = true;
                    }
                } else {
                    let head = ui.strong(format!(
                        "In the package: {} files, {}",
                        files.len(),
                        size_text(total)
                    ));
                    if let Some(ms) = build_ms {
                        head.on_hover_text(format!("Built in {ms:.0} ms on a worker thread"));
                    }
                    if let Some(l) = &past_outline {
                        ui.colored_label(crate::theme::palette(ui.ctx()).wrn, l);
                    }
                    if let Some(l) = &bom_line {
                        ui.label(l);
                    }
                    for n in &bom_notes {
                        ui.colored_label(
                            crate::theme::palette(ui.ctx()).wrn,
                            format!("BOM: {n}"),
                        );
                    }
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .show(ui, |ui| {
                            egui::Grid::new("order_files").num_columns(2).show(ui, |ui| {
                                for (name, bytes) in &files {
                                    ui.label(name);
                                    ui.label(size_text(*bytes));
                                    ui.end_row();
                                }
                            });
                            for s in &skipped {
                                ui.colored_label(
                                    crate::theme::palette(ui.ctx()).wrn,
                                    format!("not represented – {s}"),
                                );
                            }
                        });
                }
                ui.separator();
                ui.label("Offline: nothing is uploaded. Save the package and upload it on the maker's site yourself.");
                if let Some(e) = &error {
                    ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
                }
                if let Some(p) = &saved {
                    ui.label(format!("Saved: {}", p.display()));
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!unsaved && !files.is_empty(), egui::Button::new("Save Package"))
                        .on_hover_text("Write the files above and manifest.json as one zip file into the project's output folder")
                        .on_disabled_hover_text(if building {
                            "The package is being built"
                        } else {
                            "Save the board first – the package is built from the saved file"
                        })
                        .clicked()
                    {
                        save = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        // Enter = the default button (Save Package) while this window is the one in front and no field is edited
        let front = dlg.as_ref().is_some_and(|r| {
            ui.ctx()
                .memory(|m| m.areas().top_layer_id(egui::Order::Middle))
                == Some(r.response.layer_id)
        });
        if front
            && !unsaved
            && !files.is_empty()
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
        {
            save = true;
        }
        esc_closes(ui.ctx(), &dlg, &mut open);
        if let Some(w) = self.order_pcb.as_mut() {
            w.quantity = quantity.clamp(1, 100_000);
            w.bom_source = bom_source;
        }
        self.order_bom_source = bom_source;
        if building {
            // the worker asks for a frame when it is done; this is the fallback when no context is known yet
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        if save_all {
            self.save_all();
            self.order_pcb_refresh();
        }
        if save {
            let _ = self.save_order_package();
        }
        if !open || close {
            // the quantity is kept for the session: the next window starts with it
            if let Some(w) = self.order_pcb.take() {
                self.order_quantity = w.quantity;
            }
        }
    }
}

#[cfg(test)]
mod t {
    use super::*;
    use tr_model::{mm, Board, Hole, Layer, PadShape, Point, Side};

    /// Only a part with surface-mount pads loses paste: the line does not count a through-hole part, and names the
    /// variant.
    #[test]
    fn the_paste_line_counts_the_parts_that_lose_paste() {
        let mut b = Board::builder(2, mm(1.6));
        let (at, land) = (Point::mm(1.0, 1.0), PadShape::round(mm(2.0)));
        let r1 = b.add_component("R1", "R0603", at, 0.0, Side::Top);
        b.add_smd_pad(Some(r1), "1", at, Layer::Copper(0), land.clone(), None);
        let j1 = b.add_component("J1", "HDR1", at, 0.0, Side::Top);
        b.add_th_pad(Some(j1), "1", at, land, Hole::round(mm(1.0), true), None);
        let board = b.build();
        let note = |parts: &[&str]| {
            let not_fitted = parts.iter().map(|p| p.to_string()).collect();
            paste_note(&board, &tr_out::assembly::Variant { not_fitted }, "Lite")
        };
        let one = "[Info] No paste for 1 part the variant \"Lite\" does not fit";
        assert_eq!(note(&["R1", "J1"]).as_deref(), Some(one));
        assert_eq!(note(&["J1"]), None);
        assert_eq!(note(&[]), None);
    }
}
