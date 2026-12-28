//! Tracetium – the single-process desktop app (eframe + wgpu). No server, no port, no sidecar.
//!
//! Command line:
//!   tracetium                 open the main window
//!   tracetium --version       print the version
//!   tracetium --write-sample <dir>  write the synthetic sample project (Demo.PrjPcb) and exit
//!   tracetium [project.PrjPcb | folder | document] [--doc <file name>]  open the main window (and the project / a
//!                            document; quotes are trimmed, a folder opens its project, a SchDoc/PcbDoc opens its project
//!                            with that document – same rules as File › Open Project…, "Open with" and drag & drop)
//!   tracetium --smoke <file> [--open project.PrjPcb] [--smoke-edit]  (--smoke-edit: synthetic sample only – moves a
//!   sheet symbol like a mouse drag and saves the sheet)
//!                            open the real window, render frames, write a JSON report (start-up timing, menus,
//!                            panels; with a project: every schematic sheet opened as a tab and drawn) and exit –
//!                            used by the install test on every platform.
//!   tracetium --text-bench <report.json> <project> [--frames N] [--show-name]  headless (no window, no GPU) frame
//!                            time of the project's most text-heavy sheet: UI + painter + text layout + tessellation,
//!                            p50 / p95 / max in the JSON report; the sheet is named only by an alias (Q-212)
//!   tracetium --export-design <project> <folder>  headless (no window, no GPU): open the project like File › Open
//!                            Project, compile the schematics and write design.json + design.md (parts with parameters,
//!                            footprints and not-fitted variants, every pin with its net, nets, sheets with title
//!                            blocks, texts and No-ERC markers) and PNG tiles of every sheet (sheets/*.png, 150 dpi)
//!                            into <folder> for an AI review; never saves a document; exit code 2 on an error
//!                            (Q-225, D-111)
//!   tracetium --mcad-snapshot <project> [--out <file.json>] [--models-dir <folder>]  headless: the boards of a project,
//!                            a board file or a multi-board assembly for a mechanical design program – outline, holes,
//!                            parts and 3D models in mm as JSON (stdout, or the file --out) and, with --models-dir, one
//!                            STEP file per board and model; only reads the design; exit code 2 on an error (Q-237)
//!   tracetium --mcp [project]  the main window AND a Model Context Protocol server on stdin / stdout in the same process
//!                            (crate tr-mcp): a chat client starts the program and calls tools that run the commands
//!                            the menus run; the user sees every change. Never a listening port; stdout carries only
//!                            protocol lines. `--mcp-root <folder>` (may be repeated) lets the tool create_project
//!                            create projects in that folder too, besides <Documents>/Tracetium/Projects (D-079).
//!   tracetium --ui-script mcp_m1 <report.json> <sample project>  the MCP proof: this process is a test client that starts
//!                            `tracetium --mcp` as a second process and drives it through tool calls (tr_mcp::client)
//!   tracetium --ui-script <name> <report.json> <sample project>  drive the real window through real clicks / typing
//!                            located via the AccessKit tree (ui_driver.rs; audit F-E02) and write a per-step report
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod dpi_fix;
mod folder;
mod nofocus;
#[cfg(all(unix, not(target_os = "macos")))]
mod portal;
mod smoke;
mod ui_driver;
mod web_guides;

use smoke::Smoke;
use std::time::Instant;
use tr_ui::{AppRequest, TracetiumApp};

struct Host {
    app: TracetiumApp,
    t0: Instant,
    smoke: Option<Smoke>,
    driver: Option<Driver>,
    /// Keep the dock layout + window geometry across restarts (gap 13); off for --smoke and ui-scripts other than
    /// the layout ones, so installed-app tests never see each other's layouts.
    persist_layout: bool,
    /// Last known window geometry (logical points), stored at exit.
    window: Option<tr_ui::layout::WindowGeom>,
    /// `--mcp`: the tool-call pump (requests from stdin are answered between two frames) and the state the window
    /// title last showed (connected, calls).
    mcp: Option<tr_mcp::Pump>,
    mcp_title: Option<(bool, bool)>,
}

struct Driver {
    name: String,
    out: std::path::PathBuf,
    state: std::sync::Arc<std::sync::Mutex<ui_driver::DriverState>>,
    written: bool,
}

impl eframe::App for Host {
    fn on_exit(&mut self) {
        if self.persist_layout {
            self.app.store_layout(self.window);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if let Some(s) = &mut self.smoke {
            s.before(&mut self.app, frame.info().cpu_usage);
        }
        // --mcp: the assistant's tool calls run here, on the UI thread, exactly between two frames
        if let Some(p) = &mut self.mcp {
            p.frame_in_ui(&mut self.app, ui.ctx());
            let state = (p.server.initialized, p.disconnected);
            if self.mcp_title != Some(state) {
                self.mcp_title = Some(state);
                let title = match state {
                    (_, true) => "Tracetium – assistant disconnected",
                    (true, false) => "Tracetium – assistant connected",
                    (false, false) => "Tracetium – waiting for the assistant",
                };
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Title(title.into()));
            }
        }
        let tf = Instant::now();
        self.app.ui(ui);
        let ui_ms = tf.elapsed().as_secs_f64() * 1000.0;
        if self.persist_layout {
            let (outer, inner, max) = ui.ctx().input(|i| {
                let v = i.viewport();
                (v.outer_rect, v.inner_rect, v.maximized.unwrap_or(false))
            });
            if let (Some(o), Some(r)) = (outer, inner) {
                // while maximized keep the normal geometry of before (restored un-maximized, then maximized)
                let keep = self.window.filter(|_| max);
                self.window = Some(tr_ui::layout::WindowGeom {
                    x: keep.map_or(o.min.x, |k| k.x),
                    y: keep.map_or(o.min.y, |k| k.y),
                    w: keep.map_or(r.width(), |k| k.w),
                    h: keep.map_or(r.height(), |k| k.h),
                    maximized: max,
                });
            }
        }
        for r in self.app.requests.drain(..) {
            match r {
                AppRequest::Exit => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }
        if let Some(d) = &mut self.driver {
            let mut st = d.state.lock().unwrap();
            st.tabs = self
                .app
                .open_tabs()
                .iter()
                .map(|t| t.title().to_string())
                .collect();
            st.layout_ok = tr_ui::layout_ok(self.app.dock());
            // canvas overlays (tool bar, beta notice) of this frame and their layout problems (Step::WaitOverlaysClear)
            let overlays = tr_ui::overlay::last(ui.ctx());
            st.overlay_problems = tr_ui::overlay::problems(&overlays, 0.5);
            st.overlays = overlays.iter().map(|o| o.name.to_string()).collect();
            // Q-232 ph2: the extra native windows and their tabs (Step::InWindow / WaitWindows / WaitTabInWindow)
            st.windows = self
                .app
                .extra_windows()
                .into_iter()
                .map(|(id, title)| {
                    let tabs = self
                        .app
                        .extra_window_dock(id)
                        .map(|d| {
                            d.iter_all_tabs()
                                .map(|(_, t)| t.title().to_string())
                                .collect()
                        })
                        .unwrap_or_default();
                    (id, title, tabs)
                })
                .collect();
            st.shown_windows = self.app.shown_extra_windows();
            // Q-232 ph4: native tool windows of the last frame (Step::WaitToolWindows / InWindow) and the switch
            st.tool_windows = tr_ui::dialog::tool_windows(ui.ctx())
                .into_iter()
                .map(|(title, v)| (v.0.value(), title, v))
                .collect();
            if let Some(b) = st.native_tools.take() {
                self.app.native_tool_windows = b;
            }
            // Q-019: window size for WaitWindowSize, viewport command of SetWindowSize
            st.window_size = ui
                .ctx()
                .input(|i| i.viewport().inner_rect.map(|r| (r.width(), r.height())));
            // Q-139: what the window system says about the focus, and the scale (for real OS input in pixels)
            (st.viewport_focused, st.pixels_per_point) = ui
                .ctx()
                .input(|i| (i.viewport().focused, i.pixels_per_point));
            if let Some(cmd) = st.viewport_cmd.take() {
                ui.ctx().send_viewport_cmd(cmd);
            }
            if let (Some(n), Some(p)) = (st.online_worker_min, self.app.project.as_mut()) {
                p.online_worker_min = n;
                st.online_worker_min = None;
            }
            if let Some(p) = &self.app.project {
                st.online_jobs = (p.online_jobs_started, p.online_jobs.len());
            }
            st.leaves = self
                .app
                .dock()
                .iter_leaves()
                .map(|(path, l)| {
                    (
                        l.rect(),
                        l.tabs().iter().map(|t| t.title().to_string()).collect(),
                        path.surface.is_main(),
                    )
                })
                .collect();
            st.tool = match &self.app.tool {
                None => "None".into(),
                Some(t) => format!("{t:?}"),
            };
            {
                let ctx = ui.ctx();
                let fill = ui.style().visuals.panel_fill;
                let first = |fam: egui::FontFamily| {
                    ctx.fonts(|f| {
                        f.definitions()
                            .families
                            .get(&fam)
                            .and_then(|v| v.first().cloned())
                            .unwrap_or_default()
                    })
                };
                st.theme = Some((
                    ctx.theme() == egui::Theme::Dark,
                    [fill.r(), fill.g(), fill.b()],
                    first(egui::FontFamily::Proportional),
                    first(egui::FontFamily::Monospace),
                ));
            }
            st.paint = self.app.last_paint.clone();
            if let Some(p) = &self.app.project {
                st.views = p.views.clone();
                // Q-357: a fabrication tab seen from the top, under the name of its view commands
                st.views
                    .extend(self.app.fab.views.iter().filter_map(|(k, d)| {
                        let side = d.ready()?.side().filter(|s| !s.flip)?;
                        Some((tr_ui::fab_view::zoom_key(k), side.view))
                    }));
                st.selected = p
                    .board_selection
                    .iter()
                    .map(|(d, v)| (d.clone(), v.len()))
                    .chain(p.selection.iter().map(|(d, v)| (d.clone(), v.len())))
                    .collect();
                st.current_layer = p
                    .layers
                    .iter()
                    .filter_map(|(d, l)| l.current.map(|c| (d.clone(), format!("{c:?}"))))
                    .collect();
            }
            if st.done && !d.written {
                let app = &self.app;
                // Messages panel lines per "[Level] Kind" (the panel scrolls – a step only sees the visible lines)
                let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
                for m in &app.messages {
                    if let (true, Some(i)) = (m.starts_with('['), m.find(": ")) {
                        *kinds.entry(m[..i].to_string()).or_default() += 1;
                    }
                }
                let kinds = kinds
                    .iter()
                    .map(|(k, n)| format!("{k:?}:{n}"))
                    .collect::<Vec<_>>()
                    .join(",");
                let extra = format!(
                    "{{\"project\":{:?},\"open_tabs\":{:?},\"messages\":{},\"message_kinds\":{{{kinds}}},\"recent\":{},\"wall_ms\":{:.0},\"preview_ms\":{}}}",
                    app.project.as_ref().map(|p| p.project.name.clone()).unwrap_or_default(),
                    app.open_tabs().iter().map(|t| t.title().to_string()).collect::<Vec<_>>(),
                    app.messages.len(),
                    app.recent.len(),
                    self.t0.elapsed().as_secs_f64() * 1000.0,
                    // router sessions of this run: wall times of their preview updates per kind (Q-042 spec §7)
                    app.preview_times.to_json()
                );
                let rep = ui_driver::report(&d.name, &st, &extra);
                if let Err(e) = std::fs::write(&d.out, rep) {
                    eprintln!("cannot write {}: {e}", d.out.display());
                }
                d.written = true;
                // Step::Kill (Q-072): end like a killed process – nothing of the normal end runs
                if st.kill {
                    std::process::exit(0);
                }
                // a scripted run ends without the save question (RUNBOOK §4g prompt is for people)
                self.app.allow_exit();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if let Some(s) = &mut self.smoke {
            if s.after(&self.app, self.t0.elapsed().as_secs_f64() * 1000.0, ui_ms) {
                self.app.allow_exit();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ui.ctx().request_repaint();
        }
    }
}

/// First positional argument (not a flag, not the value of a flag that takes one) – "Open with" / `tracetium <file>`.
/// Every `--mcp-root <folder>` of the command line, quotes ("Copy as path") taken off, in order.
fn mcp_roots(args: &[String]) -> Vec<std::path::PathBuf> {
    args.windows(2)
        .filter(|w| w[0] == "--mcp-root")
        .map(|w| w[1].trim_matches('"'))
        .filter(|f| !f.trim().is_empty())
        .map(std::path::PathBuf::from)
        .collect()
}

fn positional(args: &[String]) -> Option<String> {
    const WITH_VALUE: [&str; 6] = [
        "--smoke",
        "--open",
        "--doc",
        "--write-sample",
        "--route-budget",
        "--mcp-root",
    ];
    let mut i = 1;
    while i < args.len() {
        let a = &args[i];
        if WITH_VALUE.contains(&a.as_str()) {
            i += 2;
            continue;
        }
        // Q-112: a location link (tracetium://…) is not a project
        if !a.starts_with("--") && !tr_ui::links::is_link(a) {
            return Some(a.clone());
        }
        i += 1;
    }
    None
}

/// File › Open Project…: the platform's own open dialog, filtered to project files and documents, starting in the
/// last used folder. Windows IFileDialog / macOS NSOpenPanel via `rfd`; Linux / BSD: the xdg desktop portal over
/// D-Bus (portal.rs) – no portal → `Err(reason)` and the app's own Open Project window (audit F-E03: no helper
/// program is ever started).
#[cfg(any(windows, target_os = "macos"))]
fn native_open_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    let mut d = rfd::FileDialog::new()
        .set_title("Open Project")
        .add_filter(
            "Projects and documents",
            tr_ui::open_input::DIALOG_EXTENSIONS,
        )
        .add_filter("Board project (*.PrjPcb)", &["PrjPcb"])
        .add_filter("KiCad project (*.kicad_pro)", &["kicad_pro"])
        .add_filter("All files", &["*"]);
    if let Some(s) = start {
        d = d.set_directory(s);
    }
    Ok(d.pick_file())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_open_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    let docs: Vec<String> = tr_ui::open_input::DIALOG_EXTENSIONS
        .iter()
        .map(|e| format!("*.{e}"))
        .collect();
    let docs: Vec<&str> = docs.iter().map(String::as_str).collect();
    portal::open_file(
        "Open Project",
        &[
            ("Projects and documents", &docs),
            ("Board project (*.PrjPcb)", &["*.PrjPcb"]),
            ("KiCad project (*.kicad_pro)", &["*.kicad_pro"]),
            ("All files", &["*"]),
        ],
        start,
    )
}

/// Assembly › Add Board Project › Browse… (QUEUE Q-297): the platform's own open dialog filtered to board projects
/// (.PrjPcb / .kicad_pro), starting in the folder the window lists. Same hosts as [`native_open_dialog`].
#[cfg(any(windows, target_os = "macos"))]
fn native_board_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    let mut d = rfd::FileDialog::new()
        .set_title("Add Board Project")
        .add_filter("Board projects", &["PrjPcb", "kicad_pro"])
        .add_filter("Board project (*.PrjPcb)", &["PrjPcb"])
        .add_filter("KiCad project (*.kicad_pro)", &["kicad_pro"])
        .add_filter("All files", &["*"]);
    if let Some(s) = start {
        d = d.set_directory(s);
    }
    Ok(d.pick_file())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_board_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    portal::open_file(
        "Add Board Project",
        &[
            ("Board projects", &["*.PrjPcb", "*.kicad_pro"]),
            ("Board project (*.PrjPcb)", &["*.PrjPcb"]),
            ("KiCad project (*.kicad_pro)", &["*.kicad_pro"]),
            ("All files", &["*"]),
        ],
        start,
    )
}

/// File › Open Multi-board Assembly… (QUEUE Q-294): the platform's own open dialog filtered to .TrMbd, starting in
/// `start`. Same hosts as [`native_open_dialog`].
#[cfg(any(windows, target_os = "macos"))]
fn native_assembly_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    let mut d = rfd::FileDialog::new()
        .set_title("Open Multi-board Assembly")
        .add_filter("Multi-board assembly (*.TrMbd)", &["TrMbd"])
        .add_filter("All files", &["*"]);
    if let Some(s) = start {
        d = d.set_directory(s);
    }
    Ok(d.pick_file())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_assembly_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    portal::open_file(
        "Open Multi-board Assembly",
        &[
            ("Multi-board assembly (*.TrMbd)", &["*.TrMbd"]),
            ("All files", &["*"]),
        ],
        start,
    )
}

/// Tools › Annotation › Back Annotate Schematics › Browse… (QUEUE Q-106): the platform's own open dialog with RefEDA's
/// filters (`tr_ui::backannot::FILTERS`), starting in the project folder. Same hosts as [`native_open_dialog`].
fn native_was_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    native_filter_dialog(tr_ui::backannot::TITLE, &tr_ui::backannot::FILTERS, start)
}

/// Place › Image… › Browse… (Q-504): pictures, starting in the project folder.
fn native_image_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    native_filter_dialog(
        tr_ui::place_image::NAME,
        &tr_ui::place_image::FILTERS,
        start,
    )
}

/// Assembly › Add Mechanical Part… › Browse….
fn native_part_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    native_filter_dialog(
        tr_ui::assembly_parts::NAME,
        &tr_ui::assembly_parts::FILTERS,
        start,
    )
}

/// PCB Library › 3D Model… › Browse…: STEP files, starting in the project folder.
fn native_step_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    native_filter_dialog(
        tr_ui::footprint_model::NAME,
        &tr_ui::footprint_model::FILTERS,
        start,
    )
}

/// The platform's file dialog with these file kinds (description, extensions).
#[cfg(any(windows, target_os = "macos"))]
fn native_filter_dialog(
    title: &str,
    filters: &[(&str, &[&str])],
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    let mut d = rfd::FileDialog::new().set_title(title);
    for (name, exts) in filters {
        d = d.add_filter(*name, exts);
    }
    if let Some(s) = start {
        d = d.set_directory(s);
    }
    Ok(d.pick_file())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_filter_dialog(
    title: &str,
    filters: &[(&str, &[&str])],
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    let pats: Vec<Vec<String>> = filters
        .iter()
        .map(|(_, exts)| exts.iter().map(|e| format!("*.{e}")).collect())
        .collect();
    let pats: Vec<Vec<&str>> = pats
        .iter()
        .map(|v| {
            v.iter()
                .map(|s| if s == "*.*" { "*" } else { s.as_str() })
                .collect()
        })
        .collect();
    let filters: Vec<(&str, &[&str])> = filters
        .iter()
        .zip(&pats)
        .map(|((n, _), p)| (*n, p.as_slice()))
        .collect();
    portal::open_file(title, &filters, start)
}

/// A ui-script never opens a system dialog (it would wait for a person): Add Board Project › Browse… goes off with
/// this reason (Q-297, ui-script `mbbrowse`).
fn no_file_dialog_in_scripts(
    _start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    Err("a ui-script run does not open the system file dialog".into())
}

/// Create Project › Browse… (QUEUE Q-028): the platform's own folder dialog, starting in `start`. Windows IFileDialog
/// / macOS NSOpenPanel via `rfd`; Linux / BSD: the xdg desktop portal's file chooser with its `directory` option – no
/// portal → `Err(reason)` and the app's own Choose Folder window.
#[cfg(any(windows, target_os = "macos"))]
fn native_folder_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    let mut d = rfd::FileDialog::new().set_title("Choose Folder");
    if let Some(s) = start {
        d = d.set_directory(s);
    }
    Ok(d.pick_folder())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_folder_dialog(
    start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    portal::open_folder("Choose Folder", start)
}

/// Save As / Save Copy As › Browse… (QUEUE Q-031): the platform's own save dialog with the suggested file name, the
/// document's extension as the filter and the start folder. Windows IFileSaveDialog / macOS NSSavePanel via `rfd`;
/// Linux / BSD: the xdg desktop portal's SaveFile – no portal → `Err(reason)` and the app's own Choose Folder window.
#[cfg(any(windows, target_os = "macos"))]
fn native_save_dialog(
    title: &str,
    start: Option<&std::path::Path>,
    name: &str,
    ext: &str,
) -> Result<Option<std::path::PathBuf>, String> {
    let mut d = rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(name)
        .add_filter(format!("{ext} document (*.{ext})"), &[ext]);
    if let Some(s) = start {
        d = d.set_directory(s);
    }
    Ok(d.save_file())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_save_dialog(
    title: &str,
    start: Option<&std::path::Path>,
    name: &str,
    ext: &str,
) -> Result<Option<std::path::PathBuf>, String> {
    let label = format!("{ext} document (*.{ext})");
    let glob = format!("*.{ext}");
    portal::save_file(title, name, &[(label.as_str(), &[glob.as_str()])], start)
}

/// A ui-script run never opens the system save dialog: Browse… shows the app's own Choose Folder window.
fn no_folder_in_scripts(_dir: &std::path::Path) -> Result<(), String> {
    Err("a ui-script run does not open the file manager".into())
}

fn no_save_dialog_in_scripts(
    _title: &str,
    _start: Option<&std::path::Path>,
    _name: &str,
    _ext: &str,
) -> Result<Option<std::path::PathBuf>, String> {
    Err("a ui-script run does not open the system save dialog".into())
}

/// A ui-script run never opens a system dialog it cannot drive (it would wait for a person): Browse… shows the app's
/// own Choose Folder window instead, which the script fills in.
fn no_folder_dialog_in_scripts(
    _start: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, String> {
    Err("a ui-script run does not open the system folder dialog".into())
}

/// Brand program icon for the window (BRAND.md §1; Linux / macOS title bar + task switcher – Windows takes the
/// executable's icon resource, see build.rs and dpi_fix::install).
const WINDOW_ICON_PNG: &[u8] = include_bytes!("../../../assets/brand/icons/tracetium-64.png");

/// Q-225 phase 4: the Windows release binary is a GUI-subsystem program, so started from cmd / PowerShell it has no
/// console and its stdout lines (the `--export-design` summary) would go nowhere. When stdout is not redirected
/// (a pipe or a file, as the install test does), attach to the console of the parent process, so the summary shows.
#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 AttachConsole for the console of the parent process
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
    };
    // SAFETY: plain Win32 calls without pointers; a failing AttachConsole (no parent console) changes nothing
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
#[cfg(not(windows))]
fn attach_parent_console() {}

fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(WINDOW_ICON_PNG).unwrap_or_default()
}

fn main() -> eframe::Result {
    let t0 = Instant::now();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("tracetium {}", tr_ui::VERSION);
        return Ok(());
    }
    if let Some(dir) = args
        .iter()
        .position(|a| a == "--write-sample")
        .and_then(|i| args.get(i + 1))
    {
        match tr_io_refeda::sample::write_sample_project(std::path::Path::new(dir)) {
            Ok(p) => println!("{}", p.display()),
            Err(e) => {
                eprintln!("cannot write the sample project: {e}");
                std::process::exit(2);
            }
        }
        return Ok(());
    }
    // Q-042 spec §7: the preview budget of the router sessions, measured in THIS binary on the dense synthetic board
    // (no window): the report goes to the file, the lines to stdout; exit code 1 when a kind is over the budget
    if let Some(i) = args.iter().position(|a| a == "--route-budget") {
        let b = tr_ui::route::budget::run(tr_ui::route::budget::UPDATES);
        for l in b.lines() {
            println!("{l}");
        }
        if let Some(out) = args.get(i + 1) {
            if let Err(e) = std::fs::write(out, b.to_json(tr_ui::route::budget::UPDATES)) {
                eprintln!("cannot write {out}: {e}");
                std::process::exit(2);
            }
        }
        std::process::exit(i32::from(!b.ok(tr_ui::route::budget::UPDATES)));
    }
    // Q-212 (Q-177 check 4): headless text-render timing of the project's most text-heavy sheet (no window, no GPU);
    // the report names the sheet only by an alias; exit code 1 when nothing was measured, 2 on an error
    if let Some(i) = args.iter().position(|a| a == "--text-bench") {
        let (Some(out), Some(prj)) = (args.get(i + 1), args.get(i + 2)) else {
            eprintln!(
                "usage: tracetium --text-bench <report.json> <project> [--frames N] [--show-name]"
            );
            std::process::exit(2);
        };
        let frames = args
            .iter()
            .position(|a| a == "--frames")
            .and_then(|k| args.get(k + 1))
            .and_then(|n| n.parse().ok())
            .unwrap_or(tr_ui::textbench::FRAMES);
        let prj = prj.trim_matches('"');
        match tr_ui::textbench::run(std::path::Path::new(prj), frames) {
            Ok(r) => {
                for l in r.lines() {
                    println!("{l}");
                }
                if args.iter().any(|a| a == "--show-name") {
                    println!("{} = {}", r.alias, r.doc);
                }
                if let Err(e) = std::fs::write(out, r.to_json()) {
                    eprintln!("cannot write {out}: {e}");
                    std::process::exit(2);
                }
                std::process::exit(i32::from(!r.ok()));
            }
            Err(e) => {
                eprintln!("{e}");
                let _ = std::fs::write(out, format!("{{\"ok\":false,\"error\":{e:?}}}\n"));
                std::process::exit(2);
            }
        }
    }
    // Q-227 phase 2: headless render inventory (no window, no GPU) – every schematic sheet of a project, or one sheet
    // file, is painted by the canvas painter and every stored object gets a verdict (drawn / placeholder / container
    // / hidden / silent). The report holds record numbers and counts only. Exit code 0 = every object drawn or
    // explained, 3 = a silent object, 2 = usage / a file that does not open. `--test-undrawn <record>` is the gate's
    // own test hook (that record number is judged as not drawn; the picture is unchanged).
    // Phase 5c: every board of the project (or one board file) too – judged by the canvas scene builder, with the
    // count of records its reader left out; `--test-undrawn-kind <kind>` is the hook for boards.
    if let Some(i) = args.iter().position(|a| a == "--render-inventory") {
        let (Some(path), Some(out)) = (args.get(i + 1), args.get(i + 2)) else {
            eprintln!(
                "usage: tracetium --render-inventory <project|document> <report.json> [--test-undrawn <record>] [--test-undrawn-kind <board object kind>]"
            );
            std::process::exit(2);
        };
        let undrawn = args
            .iter()
            .position(|a| a == "--test-undrawn")
            .and_then(|k| args.get(k + 1))
            .and_then(|n| n.parse::<u32>().ok());
        // the same hook for boards: the drawn objects of that kind (its report name, e.g. `track`) are judged as not
        // drawn; an unknown name is a usage error
        let undrawn_kind = match args
            .iter()
            .position(|a| a == "--test-undrawn-kind")
            .map(|k| args.get(k + 1).map(|n| n.trim_matches('"')))
        {
            None => None,
            Some(name) => match name.and_then(tr_render::board_inventory::BoardKind::from_name) {
                Some(k) => Some(k),
                None => {
                    eprintln!("--test-undrawn-kind: unknown board object kind");
                    std::process::exit(2);
                }
            },
        };
        let (path, out) = (path.trim_matches('"'), out.trim_matches('"'));
        match tr_ui::inventory::run(std::path::Path::new(path), undrawn, undrawn_kind) {
            Ok(r) => {
                for l in r.lines() {
                    println!("{l}");
                }
                if let Err(e) = std::fs::write(out, r.to_json()) {
                    eprintln!("cannot write {out}: {e}");
                    std::process::exit(2);
                }
                std::process::exit(r.exit_code());
            }
            Err(e) => {
                eprintln!("{e}");
                let _ = std::fs::write(out, "{\"ok\":false,\"error\":true}\n");
                std::process::exit(2);
            }
        }
    }
    // Q-225 (D-111): headless design export for an AI review – no window; exit code 2 on a usage / open / write error
    if let Some(i) = args.iter().position(|a| a == "--export-design") {
        attach_parent_console();
        let (Some(prj), Some(out)) = (args.get(i + 1), args.get(i + 2)) else {
            eprintln!("usage: tracetium --export-design <project> <folder>");
            std::process::exit(2);
        };
        let out = out.trim_matches('"');
        match tr_mcp::export::export_design(prj, std::path::Path::new(out)) {
            Ok(s) => {
                for l in s.lines() {
                    println!("{l}");
                }
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("export-design: {e}");
                std::process::exit(2);
            }
        }
    }
    // Q-237: the boards for a mechanical design program – no window; exit code 2 on a usage / read / write error
    if let Some(i) = args.iter().position(|a| a == "--mcad-snapshot") {
        attach_parent_console();
        match tr_mcp::mcad::command_line(&args[i + 1..]) {
            Ok(text) => {
                println!("{text}");
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("mcad-snapshot: {e}");
                std::process::exit(2);
            }
        }
    }
    let mcp = args.iter().any(|a| a == "--mcp");
    let mut smoke = args.iter().position(|a| a == "--smoke").map(|i| {
        Smoke::new(
            args.get(i + 1)
                .cloned()
                .unwrap_or_else(|| "tracetium-smoke.json".into())
                .into(),
        )
    });
    if let Some(s) = smoke.as_mut() {
        s.edit_requested = args.iter().any(|a| a == "--smoke-edit");
    }
    let project_arg = args
        .iter()
        .position(|a| a == "--open")
        .and_then(|i| args.get(i + 1).cloned())
        .or_else(|| positional(&args));
    // `--ui-script mcp_<name> <report.json> <sample project>`: the installed-app proof of the MCP server. No window
    // here: this process is the CLIENT – it starts this same executable again with `--mcp` and pipes and drives it
    // through tool calls (tr_mcp::client); exit code 1 when a step failed.
    if let Some(i) = args.iter().position(|a| a == "--ui-script") {
        if let Some(name) = args.get(i + 1).filter(|n| n.starts_with("mcp_")) {
            let report = args
                .get(i + 2)
                .cloned()
                .unwrap_or_else(|| "tracetium-ui-script.json".into());
            let sample = args.get(i + 3).cloned().unwrap_or_default();
            // a path given in quotes ("Copy as path") is taken without them, like everywhere else
            let (report, sample) = (
                report.trim_matches('"').to_string(),
                sample.trim_matches('"').to_string(),
            );
            let exe = std::env::current_exe().unwrap_or_else(|_| "tracetium".into());
            let ok = tr_mcp::client::run(
                name,
                &exe,
                std::path::Path::new(&report),
                std::path::Path::new(&sample),
            );
            std::process::exit(i32::from(!ok));
        }
    }
    let driver = args.iter().position(|a| a == "--ui-script").map(|i| {
        let name = args.get(i + 1).cloned().unwrap_or_default();
        let out = std::path::PathBuf::from(
            args.get(i + 2)
                .cloned()
                .unwrap_or_else(|| "tracetium-ui-script.json".into()),
        );
        let arg = args.get(i + 3).cloned().unwrap_or_default();
        let Some(steps) = ui_driver::script(&name, &arg) else {
            eprintln!("unknown ui script {name:?}");
            std::process::exit(2);
        };
        Driver {
            name,
            out,
            state: std::sync::Arc::new(std::sync::Mutex::new(ui_driver::DriverState::new(steps))),
            written: false,
        }
    });
    let project_arg = if driver.is_some() { None } else { project_arg };
    // Q-139 / D-069: a ui-script, a smoke run and the window of the MCP proof are TEST windows – they come up inactive
    // in the corner and ignore the real pointer / keyboard, so the installed-app test never takes the user's focus
    let test_window = driver.is_some() || smoke.is_some() || nofocus::env_requested();
    // Q-112: `tracetium tracetium://<board>?at=x,y` (the system opens a report's location link this way): a running
    // instance takes it through the config folder and this process ends at once; otherwise this process opens and
    // takes it itself
    let link_arg = args
        .iter()
        .skip(1)
        .find(|a| tr_ui::links::is_link(a))
        .cloned();
    if let (Some(l), None, None) = (&link_arg, &driver, &smoke) {
        if tr_ui::links::Inbox::user().is_some_and(|ib| ib.deliver(l)) {
            return Ok(());
        }
    }
    // ui-script `openfolder` (installed-app test of audit F-E08): a stand-in xdg OpenURI portal on the PRIVATE bus the
    // test started (`TRACETIUM_TEST_PRIVATE_BUS=1` + its DBUS_SESSION_BUS_ADDRESS); every folder it receives is appended
    // to <report>.folders.txt. Never served on a user's bus without that explicit test switch.
    #[cfg(all(unix, not(target_os = "macos")))]
    let _stand_in = driver.as_ref().and_then(|d| {
        if d.name != "openfolder"
            || std::env::var("TRACETIUM_TEST_PRIVATE_BUS").ok().as_deref() != Some("1")
        {
            return None;
        }
        let addr = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok()?;
        let log = d.out.with_extension("folders.txt");
        match folder::serve_stand_in(&addr, Some(log)) {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("stand-in portal not served: {e}");
                None
            }
        }
    });
    let mut app = TracetiumApp::new().with_user_config();
    // D-079 (Q-162): folders the MCP tool create_project may use besides the application's projects folder
    app.mcp_project_roots = mcp_roots(&args);
    // Q-112: this process is the running instance that takes location links (not for --smoke)
    if smoke.is_none() {
        app.link_inbox = tr_ui::links::Inbox::user();
        app.pending_links.extend(link_arg.clone());
    }
    // gap 13 [UX-BASE layout persist]: the last session's panel layout and window geometry
    // (Q-232 ph1: the viewcfgtab scripts check that the View Configuration tab is kept across a restart; ph3: the
    // winlayout scripts check the extra native windows of layout version 2)
    let persist_layout = smoke.is_none()
        && driver.as_ref().is_none_or(|d| {
            d.name.starts_with("layout")
                || d.name.starts_with("viewcfgtab")
                || d.name.starts_with("winlayout")
        });
    let geom = if persist_layout {
        app.restore_layout();
        tr_ui::recent::config_dir()
            .as_deref()
            .and_then(tr_ui::layout::load_window)
    } else {
        None
    };
    // Q-010: placement defaults edited during a Tab pause are kept across restarts (off for --smoke and for ui-scripts
    // other than the placement-defaults ones, so installed-app tests never see each other's defaults)
    if smoke.is_none()
        && driver
            .as_ref()
            .is_none_or(|d| d.name.starts_with("placedef"))
    {
        app.restore_place_defaults();
    }
    // Q-025: the Selection Filter is kept across restarts (off for --smoke and for ui-scripts other than selpersist*,
    // so installed-app tests never see each other's filter)
    if smoke.is_none()
        && driver
            .as_ref()
            .is_none_or(|d| d.name.starts_with("selpersist"))
    {
        app.restore_sel_filter();
    }
    // Q-123: View Configuration's connection-line options are kept across restarts (off for --smoke and for
    // ui-scripts other than connpref*, so installed-app tests never see each other's options)
    if smoke.is_none()
        && driver
            .as_ref()
            .is_none_or(|d| d.name.starts_with("connpref"))
    {
        app.restore_conn_prefs();
    }
    // Q-146: the view configurations are kept across restarts (off for --smoke and for ui-scripts other than
    // viewcfg*, so installed-app tests never see each other's look)
    if smoke.is_none()
        && driver
            .as_ref()
            .is_none_or(|d| d.name.starts_with("viewcfg"))
    {
        app.restore_view_cfgs();
    }
    // Q-072: auto save runs in ui-scripts only where they test it (m1 scenario, autosave*): the others never see
    // recovery copies or "Auto-saved" messages; not stored – the user's preference stays as it is
    if driver
        .as_ref()
        .is_some_and(|d| !(d.name.starts_with("m1") || d.name.starts_with("autosave")))
    {
        app.autosave.suspended = true;
    }
    // the welcome tour shows itself at the first start of a person's own window: not over a project or link given on the
    // command line, not in the window of an assistant or a test (the ui-script `tour` checks exactly this)
    let own_window = !mcp && !test_window && project_arg.is_none() && link_arg.is_none();
    if own_window || driver.as_ref().is_some_and(|d| d.name.starts_with("tour")) {
        app.first_start_tour();
    }
    // the guides window may read newer texts from the web: only in a person's own window, never for an assistant
    // (docs/mcp.md: no network), a test or --smoke
    if !mcp && !test_window {
        let config_dir = app.config_dir.clone();
        app.guides
            .load_from_web(web_guides::fetch, config_dir.as_deref());
    } else if driver.as_ref().is_some_and(|d| d.name.starts_with("tour")) {
        app.guides.load_from_web(web_guides::stand_in, None);
    }
    app.file_picker = Some(native_open_dialog);
    let folder_picker: tr_ui::FilePicker = if driver.is_some() {
        no_folder_dialog_in_scripts
    } else {
        native_folder_dialog
    };
    app.folder_picker = Some(folder_picker);
    let board_picker: tr_ui::FilePicker = if driver.is_some() {
        no_file_dialog_in_scripts
    } else {
        native_board_dialog
    };
    app.board_picker = Some(board_picker);
    let assembly_picker: tr_ui::FilePicker = if driver.is_some() {
        no_file_dialog_in_scripts
    } else {
        native_assembly_dialog
    };
    app.assembly_picker = Some(assembly_picker);
    let was_picker: tr_ui::FilePicker = if driver.is_some() {
        no_file_dialog_in_scripts
    } else {
        native_was_dialog
    };
    app.was_picker = Some(was_picker);
    let image_picker: tr_ui::FilePicker = if driver.is_some() {
        no_file_dialog_in_scripts
    } else {
        native_image_dialog
    };
    app.image_picker = Some(image_picker);
    let part_picker: tr_ui::FilePicker = if driver.is_some() {
        no_file_dialog_in_scripts
    } else {
        native_part_dialog
    };
    app.part_picker = Some(part_picker);
    let step_picker: tr_ui::FilePicker = if driver.is_some() {
        no_file_dialog_in_scripts
    } else {
        native_step_dialog
    };
    app.step_picker = Some(step_picker);
    let save_picker: tr_ui::SavePicker = if driver.is_some() {
        no_save_dialog_in_scripts
    } else {
        native_save_dialog
    };
    app.save_picker = Some(save_picker);
    // Q-353: a ui-script run on Windows never opens Explorer windows on the build machine (Linux scripts keep the
    // portal call; the openfolder step gives it a private bus)
    let opener: tr_ui::FolderOpener = if cfg!(windows) && driver.is_some() {
        no_folder_in_scripts
    } else {
        folder::open_folder
    };
    app.folder_opener = Some(opener);
    app.snippets.recycler = Some(folder::recycle);
    if let Some(p) = project_arg {
        match app.open_input(&p) {
            Ok(()) => {
                if let Some(d) = args
                    .iter()
                    .position(|a| a == "--doc")
                    .and_then(|i| args.get(i + 1))
                {
                    let found = app.project.as_ref().and_then(|p| p.find_by_file_name(d));
                    if let Some(found) = found {
                        app.open_document(&found);
                    }
                }
                if let (Some(s), Some(pr)) = (smoke.as_mut(), app.project.as_ref()) {
                    s.queue = pr
                        .project
                        .documents
                        .iter()
                        .filter(|d| {
                            matches!(
                                d.kind,
                                tr_model::sch::DocKind::Schematic | tr_model::sch::DocKind::Pcb
                            )
                        })
                        .map(|d| d.path.clone())
                        .rev()
                        .collect();
                }
            }
            Err(e) => {
                if let Some(s) = smoke.as_mut() {
                    s.open_error = Some(e.clone());
                }
                app.messages.push(e);
            }
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Tracetium")
            .with_inner_size(geom.map_or([1280.0, 800.0], |g| [g.w, g.h]))
            .with_icon(std::sync::Arc::new(window_icon())),
        renderer: eframe::Renderer::Wgpu,
        // Q-265: on Windows DX12 (+ GL), never Vulkan by default – see tr_ui::gpu3d::backends
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: tr_ui::gpu3d::wgpu_setup(),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut options = options;
    if let Some(g) = geom {
        options.viewport = options
            .viewport
            .with_position([g.x, g.y])
            .with_maximized(g.maximized);
    }
    // Q-232 ph4: a ui-script acts on the main window's tree – tool windows stay in-app unless a step of the script
    // asks for native ones (Step::NativeToolWindows)
    if driver.is_some() {
        app.native_tool_windows = false;
    }
    if test_window {
        options.viewport = nofocus::test_viewport(options.viewport);
        // Q-232 ph2: the extra native windows of a test window never take focus either (D-069)
        app.window_hook = Some(nofocus::test_viewport);
    }
    eframe::run_native(
        "Tracetium",
        options,
        Box::new(move |cc| {
            dpi_fix::install(cc);
            nofocus::remember_window(cc);
            // before the driver's plugin: the script's own events are appended after the OS input was dropped
            if test_window {
                cc.egui_ctx.add_plugin(nofocus::NoFocusPlugin);
            }
            // board 3D views render on the GPU through eframe's own wgpu device
            if let Some(rs) = &cc.wgpu_render_state {
                tr_ui::gpu3d::install(rs);
                // large boards in the 2D view stay in the graphics memory (Q-445)
                tr_ui::board_gpu::install(&cc.egui_ctx, rs);
            }
            if let Some(d) = &driver {
                cc.egui_ctx
                    .add_plugin(ui_driver::UiDriverPlugin(d.state.clone()));
            }
            // the stdin reader starts only here: it needs the window's context to wake the UI
            let mcp = mcp.then(|| tr_mcp::Pump::stdio(cc.egui_ctx.clone()));
            Ok(Box::new(Host {
                app,
                t0,
                smoke,
                driver,
                persist_layout,
                window: geom,
                mcp,
                mcp_title: None,
            }))
        }),
    )
}

#[cfg(test)]
#[path = "../build_res.rs"]
mod build_res;

#[cfg(test)]
mod arg_tests {
    /// Q-162 (D-079): every `--mcp-root <folder>` is collected, and its folder is not taken for the project.
    #[test]
    fn mcp_roots_are_collected_and_not_taken_for_the_project() {
        let a: Vec<String> = [
            "tracetium",
            "--mcp",
            "--mcp-root",
            "/w/one",
            "--mcp-root",
            "\"/w/two words\"",
            "/p/Board.PrjPcb",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            super::mcp_roots(&a),
            [
                std::path::PathBuf::from("/w/one"),
                std::path::PathBuf::from("/w/two words")
            ]
        );
        assert_eq!(super::positional(&a).as_deref(), Some("/p/Board.PrjPcb"));
        let b: Vec<String> = ["tracetium", "--mcp", "--mcp-root", "/w/one"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(super::positional(&b), None);
    }
}

#[cfg(test)]
mod brand_icon_tests {
    const ICO: &[u8] = include_bytes!("../../../assets/brand/icons/tracetium.ico");

    #[test]
    fn window_icon_is_the_64_px_brand_png() {
        let i = super::window_icon();
        assert_eq!((i.width, i.height), (64, 64));
        assert_eq!(i.rgba.len(), 64 * 64 * 4);
        // the tile corner is transparent, the centre is the dark tile
        assert_eq!(i.rgba[3], 0);
    }

    /// The .res written by build.rs: empty entry, one RT_ICON per .ico image, one RT_GROUP_ICON id 1 that lists them
    /// (byte-identical to `llvm-rc` for `1 ICON "tracetium.ico"` – checked once, R20261105T1708).
    #[test]
    fn icon_resource_lists_every_ico_image() {
        let imgs = super::build_res::parse_ico(ICO).unwrap();
        assert!(imgs.len() >= 6, "16..256 px set");
        let res = super::build_res::icon_res(ICO).unwrap();
        let mut off = 0usize;
        let mut kinds = Vec::new();
        while off < res.len() {
            let size = u32::from_le_bytes(res[off..off + 4].try_into().unwrap()) as usize;
            let head = u32::from_le_bytes(res[off + 4..off + 8].try_into().unwrap()) as usize;
            let typ = u16::from_le_bytes(res[off + 10..off + 12].try_into().unwrap());
            let id = u16::from_le_bytes(res[off + 14..off + 16].try_into().unwrap());
            let data = &res[off + head..off + head + size];
            kinds.push((typ, id, data.to_vec()));
            off += (head + size).div_ceil(4) * 4;
        }
        assert_eq!(off, res.len());
        assert_eq!(kinds[0].0, 0, "empty first entry");
        let icons: Vec<_> = kinds.iter().filter(|k| k.0 == 3).collect();
        assert_eq!(icons.len(), imgs.len());
        for (k, im) in imgs.iter().enumerate() {
            assert_eq!(icons[k].1 as usize, k + 1);
            assert_eq!(icons[k].2, im.data);
        }
        let group = kinds.iter().find(|k| k.0 == 14).unwrap();
        assert_eq!(group.1, 1);
        assert_eq!(
            u16::from_le_bytes([group.2[4], group.2[5]]) as usize,
            imgs.len()
        );
        assert!(super::build_res::parse_ico(b"not an icon").is_err());
    }
}
