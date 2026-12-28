//! The power analysis in the application: menu entries, keys of the focused panel, opening and saving of setups, and
//! the questions that belong to them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::Ui;
use tr_model::NetId;
use tr_pdn_tree::settings::{ComponentRef, NetRole, PowerNetwork};
use tr_pdn_tree::settings_file::EXTENSION;

use super::change::Change;
use super::panel::{self, Cmd};
use super::results::RunView;
use super::setup::{self, Basis};
use super::view::View;
use crate::closecmd::CloseThen;
use crate::{dialog_window, esc_closes, prompt_window, tab_name, Tab, TracetiumApp};

pub const NO_BOARD: &str = "Open a board first";
const NO_PROJECT_BOARD: &str = "Open a project with a board first";

/// Which setup and which design a [`View`] was made from.
#[derive(Clone)]
pub struct ViewKey {
    board: String,
    doc: Option<PowerNetwork>,
    basis: Arc<Basis>,
}

impl ViewKey {
    fn same(&self, other: &ViewKey) -> bool {
        self.board == other.board && Arc::ptr_eq(&self.basis, &other.basis) && self.doc == other.doc
    }
}

/// Save or not, asked by a close command that waits for the answer.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveAsk {
    pub board: String,
    pub tabs: Vec<Tab>,
    pub then: CloseThen,
    /// What was given up by earlier answers for the same command, as in `ClosePrompt`.
    pub given_up: Vec<String>,
}

/// A question of the power analysis that is on screen.
#[derive(Debug, Clone, PartialEq)]
pub enum Question {
    /// Save the setup of this board before the documents close.
    Save(SaveAsk),
    /// Which board a new setup is for.
    NewFor,
    /// A read setup whose board the project does not have. `list`: the boards are shown.
    NoBoard {
        path: PathBuf,
        net: Box<PowerNetwork>,
        list: bool,
    },
}

/// File › Open Power Analysis Setup….
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpenWindow {
    path: String,
    error: Option<String>,
}

impl TracetiumApp {
    /// The board the panel works on: the one shown last, when it is a board of the project.
    pub fn power_board(&self) -> Option<String> {
        let p = self.project.as_ref()?;
        let active = self.active_board.as_ref()?;
        setup::boards(p).into_iter().find(|b| b == active)
    }

    /// Tools › Power Analysis…: the panel for the active board.
    pub fn show_power_analysis(&mut self) {
        self.show_panel(Tab::PowerAnalysis);
    }

    /// Start of a frame: keys of the focused panel, and what the panel shows.
    pub(crate) fn power_frame(&mut self, ui: &mut Ui) {
        // another board comes: a value being typed goes to the board it was typed for, drawn once more for that
        let shown = self.pdn.shown.as_ref().ok().map(|v| v.board.clone());
        if shown.is_some() && shown != self.power_board() && super::field::leave(ui.ctx()) {
            ui.ctx().request_repaint();
            return;
        }
        self.power_keys(ui);
        if self.tab_window(&Tab::PowerAnalysis).is_none() {
            return;
        }
        let made = match self.power_board() {
            None => Err(NO_BOARD.to_string()),
            Some(b) => self.power_view(&b),
        };
        if made.is_err() {
            self.pdn.shown_key = None;
        }
        self.pdn.shown = made;
        self.impedance_frame();
    }

    fn power_view(&mut self, board: &str) -> Result<Arc<View>, String> {
        let basis = self.power_basis(board)?;
        let doc = self.power_setup(board)?.cloned();
        let key = ViewKey {
            board: board.to_string(),
            doc,
            basis,
        };
        if let (Some(k), Ok(v)) = (&self.pdn.shown_key, &self.pdn.shown) {
            if k.same(&key) {
                return Ok(v.clone());
            }
        }
        let doc = match &key.doc {
            Some(d) => d.clone(),
            None => self.blank_power_setup(board),
        };
        let view = Arc::new(View::new(board, doc, key.basis.clone()));
        self.pdn.shown_key = Some(key);
        self.pdn.shown = Ok(view.clone());
        Ok(view)
    }

    /// The board whose setup the keys and the File and Edit menus act on: that of the panel when it is focused.
    pub fn focused_power_board(&self) -> Option<String> {
        let leaf = self.dock.leaf(self.dock.focused_leaf()?).ok()?;
        match leaf.tabs().get(leaf.active.0) {
            Some(Tab::PowerAnalysis) => self.power_board(),
            _ => None,
        }
    }

    /// Ctrl+S, Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z of the focused panel, taken before the project's own.
    fn power_keys(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let Some(board) = self.focused_power_board() else {
            self.pdn.save_at = None;
            return;
        };
        if self.pdn.question.is_some()
            || self.unapplied_ask.is_some()
            || self.close_prompt.is_some()
        {
            return;
        }
        let frame = ctx.cumulative_frame_nr();
        if let Some(at) = self.pdn.save_at {
            if frame < at {
                ctx.request_repaint();
            } else {
                self.pdn.save_at = None;
                self.save_power_setup(&board);
            }
        }
        let field = crate::focused_text_field(&ctx);
        let (save, undo, redo) = ui.input_mut(|i| {
            use egui::{Key, Modifiers as M};
            let mut save = false;
            for m in [M::COMMAND, M::CTRL] {
                save |= i.consume_key(m, Key::S);
            }
            let (mut undo, mut redo) = (false, false);
            // inside a field these belong to its text
            if field.is_none() {
                for m in [M::COMMAND | M::SHIFT, M::CTRL | M::SHIFT] {
                    redo |= i.consume_key(m, Key::Z);
                }
                for m in [M::COMMAND, M::CTRL] {
                    redo |= i.consume_key(m, Key::Y);
                    undo |= i.consume_key(m, Key::Z);
                }
            }
            (save, undo, redo)
        });
        match (save, field) {
            (true, Some(f)) => {
                // the typed value goes into the setup first
                ctx.memory_mut(|m| m.surrender_focus(f));
                self.pdn.save_at = Some(frame + 2);
                ctx.request_repaint();
            }
            (true, None) => {
                self.save_power_setup(&board);
            }
            _ => {}
        }
        if undo || redo {
            self.undo_power_setup(&board, undo);
        }
    }

    /// Does what the panel, the Projects panel or a board menu asked for. `board`: the one it was asked for.
    pub(crate) fn power_command(&mut self, board: Option<String>, cmd: Cmd) {
        match (cmd, board) {
            (Cmd::Change(c), Some(b)) => {
                self.change_power_setup(&b, c);
            }
            (Cmd::Select(component, pins), Some(b)) => self.select_pins(&b, component, &pins),
            (Cmd::LayerStack, Some(b)) => self.layer_stack = Some(b),
            (Cmd::AnalyseNet(net), Some(b)) => self.analyse_net(&b, net),
            (Cmd::Run, Some(b)) => self.start_power_run(&b),
            (Cmd::Cancel, _) => {
                self.cancel_power_analysis();
            }
            (Cmd::WayOut(way), Some(b)) => self.power_way_out(&b, way),
            (Cmd::Jump(place), Some(b)) => self.show_power_place(&b, place),
            (Cmd::Impedance(rail), Some(b)) => self.start_impedance_run(&b, rail),
            (Cmd::Propose(rail), Some(b)) => self.start_proposal(&b, rail),
            (Cmd::ImpedanceReport, Some(b)) => self.impedance_report_command(&b),
            (Cmd::Report, Some(b)) => self.power_report_command(&b),
            (Cmd::Open(path), _) => {
                if let Err(e) = self.open_input(&path.to_string_lossy()) {
                    self.messages.push(e);
                }
            }
            (_, None) => {}
        }
    }

    fn select_pins(&mut self, board: &str, component: ComponentRef, pins: &[String]) {
        let now = self.power_basis(board).ok().and_then(|basis| {
            tr_pdn_tree::edit::component(&basis.netlist, &component).map(|c| c.designator.clone())
        });
        let name = now.unwrap_or(component.designator);
        self.open_document(board);
        if let Some(p) = self.project.as_mut() {
            let Some(Ok(lb)) = p.boards.get(board) else {
                return;
            };
            let ids = panel::pads(lb.board(), &name, pins);
            if ids.is_empty() {
                self.messages
                    .push(format!("The board has no pins of {name} to select"));
                return;
            }
            p.board_selection.insert(board.to_string(), ids);
        }
        // the board came to the front, the panel keeps the keys
        self.activate_tab(&Tab::PowerAnalysis);
    }

    pub(super) fn change_power_setup(&mut self, board: &str, c: Change) -> bool {
        let what = c.what();
        let done = self.edit_power_setup(board, what, |doc, basis, ids| c.apply(doc, basis, ids));
        match done {
            Ok(_) => true,
            Err(e) => {
                self.messages.push(format!("Power Analysis: {e}"));
                false
            }
        }
    }

    /// Right-click › Analyse Power of This Net…: the panel with the net ticked, in the role the proposal gives it.
    pub fn analyse_net(&mut self, board: &str, net: NetId) {
        self.active_board = Some(board.to_string());
        self.show_power_analysis();
        self.pdn.panel.step = super::view::Step::Rails;
        let name = self.project.as_ref().and_then(|p| {
            let lb = p.boards.get(board)?.as_ref().ok()?;
            lb.board().net_name(Some(net)).map(str::to_string)
        });
        let (Some(name), Ok(view)) = (name, self.power_view(board)) else {
            return;
        };
        let row = view.nets.iter().find(|n| n.net == name);
        if row.is_none_or(|r| !r.ticked) {
            let role = row.map_or(NetRole::Supply, |r| r.role);
            self.change_power_setup(board, Change::Take(vec![(name, role)]));
        }
    }

    // ---- files -------------------------------------------------------------------------------------------------

    /// The path of a setup file in what the user gave to open; `None` for anything else.
    pub(crate) fn setup_input(&self, input: &str) -> Option<String> {
        crate::open_input::clean_input(input).filter(|p| setup::is_setup_path(p))
    }

    /// The project file that has to be opened for a setup, when it is not the open one: a setup lies beside it.
    pub(crate) fn project_for_setup(&self, path: &Path) -> Option<PathBuf> {
        let dir = path.parent()?;
        if self
            .project
            .as_ref()
            .is_some_and(|p| same_path(&p.dir, dir))
        {
            return None;
        }
        match crate::open_input::resolve(&dir.to_string_lossy()) {
            Ok(crate::open_input::Resolved::Project { file, .. }) => Some(file),
            _ => None,
        }
    }

    /// Opens a setup file: its project, its board and the panel. Questions about unsaved changes are the caller's
    /// ([`TracetiumApp::open_input`]).
    pub(crate) fn open_power_setup(&mut self, path: &Path) -> Result<(), String> {
        let net = Self::read_power_setup(path)?;
        if let Some(file) = self.project_for_setup(path) {
            self.open_project(&file)?;
        }
        let Some(p) = self.project.as_ref() else {
            return Err(format!(
                "{}: open the project of this setup first",
                path.display()
            ));
        };
        // the path as the project's own folder gives it, so a listed file and an opened one are the same
        let own = path
            .file_name()
            .map(|n| p.dir.join(n))
            .filter(|o| same_path(o, path));
        let board = setup::board_of(p, &net);
        self.record_recent_path(path, None);
        let path = own.unwrap_or_else(|| path.to_path_buf());
        match board {
            Some(b) => self.show_power_setup(&b, net, path),
            None => {
                self.messages
                    .push(format!("{}: {}", path.display(), no_board_text(&net)));
                self.pdn.question = Some(Question::NoBoard {
                    path,
                    net: Box::new(net),
                    list: false,
                });
                Ok(())
            }
        }
    }

    fn show_power_setup(
        &mut self,
        board: &str,
        net: PowerNetwork,
        path: PathBuf,
    ) -> Result<(), String> {
        self.open_document(board);
        self.adopt_power_setup(board, net, path)?;
        self.active_board = Some(board.to_string());
        self.show_power_analysis();
        Ok(())
    }

    /// File › New › Power Analysis Setup…: the panel for the project's board, or the question for which one.
    pub fn new_power_setup(&mut self) {
        let boards = self.project.as_ref().map(setup::boards).unwrap_or_default();
        match &boards[..] {
            [] => self.messages.push(NO_PROJECT_BOARD.into()),
            [one] => self.new_power_setup_for(&one.clone()),
            _ => self.pdn.question = Some(Question::NewFor),
        }
    }

    fn new_power_setup_for(&mut self, board: &str) {
        self.open_document(board);
        self.active_board = Some(board.to_string());
        self.pdn.panel = panel::Panel::default();
        self.show_power_analysis();
        match self.power_setup(board).map(|s| s.is_some()) {
            Ok(true) => self.messages.push(format!(
                "{} has a power analysis setup already, it is shown",
                tab_name(board)
            )),
            Ok(false) => {}
            Err(e) => self.messages.push(e),
        }
    }

    /// A setup with unsaved changes the user did not give up yet by an answer for this close command.
    pub(crate) fn power_setup_to_ask(&self, given_up: &[String]) -> Option<String> {
        // by the board: two boards of one name can have setups of the same name before the first save
        self.unsaved_power_setups()
            .into_iter()
            .find(|b| !given_up.contains(b))
    }

    /// Before the project closes: asks for the setup of `board`. The answer goes on with the command.
    pub(crate) fn ask_power_setup(
        &mut self,
        board: String,
        tabs: Vec<Tab>,
        then: CloseThen,
        given_up: Vec<String>,
    ) {
        self.pdn.question = Some(Question::Save(SaveAsk {
            board,
            tabs,
            then,
            given_up,
        }));
    }

    /// The windows of the power analysis.
    pub(crate) fn power_windows(&mut self, ctx: &egui::Context) {
        self.open_setup_window(ctx);
        match self.pdn.question.clone() {
            None => {}
            Some(Question::Save(ask)) => self.save_question(ctx, ask),
            Some(Question::NewFor) => {
                if let Some(answer) = self.board_question(ctx, None) {
                    self.pdn.question = None;
                    if let Some(b) = answer {
                        self.new_power_setup_for(&b);
                    }
                }
            }
            Some(Question::NoBoard { path, net, list }) => {
                self.no_board_question(ctx, path, net, list)
            }
        }
    }

    fn save_question(&mut self, ctx: &egui::Context, mut ask: SaveAsk) {
        let name = self.power_setup_name(&ask.board);
        let mut answer: Option<Option<bool>> = None;
        let mut open = true;
        prompt_window(ctx, "Save Changes")
            .id(egui::Id::new("pdn_save_changes"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(format!("Save changes to {name}?"))
                    .on_hover_text(&ask.board);
                ui.horizontal(|ui| {
                    for (text, a) in [
                        ("Save", Some(true)),
                        ("Don't Save", Some(false)),
                        ("Cancel", None),
                    ] {
                        if ui.button(text).clicked() {
                            answer = Some(a);
                        }
                    }
                });
            });
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            answer = Some(None);
        }
        let Some(answer) = answer else {
            return;
        };
        self.pdn.question = None;
        match answer {
            None => {
                self.pending_description = None;
                return;
            }
            Some(true) => {
                if !self.save_power_setup(&ask.board) {
                    self.pending_description = None;
                    return; // not written: nothing closes
                }
            }
            // the changes are gone with the close, not before: a later question can still be cancelled
            Some(false) => ask.given_up.push(ask.board),
        }
        self.close_when_answered(ask.tabs, ask.then, ask.given_up);
    }

    /// The list of the project's boards. `Some(None)`: closed without a choice.
    fn board_question(&mut self, ctx: &egui::Context, why: Option<&str>) -> Option<Option<String>> {
        let boards = self.project.as_ref().map(setup::boards).unwrap_or_default();
        let mut answer = None;
        let mut open = true;
        let r = dialog_window(ctx, "Choose Board")
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(why.unwrap_or("The setup belongs to one board of the project:"));
                for b in &boards {
                    if ui.button(b).clicked() {
                        answer = Some(Some(b.clone()));
                    }
                }
                if boards.is_empty() {
                    ui.label("The project has no board");
                }
            });
        esc_closes(ctx, &r, &mut open);
        if !open && answer.is_none() {
            answer = Some(None);
        }
        answer
    }

    fn no_board_question(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        net: Box<PowerNetwork>,
        list: bool,
    ) {
        let why = no_board_text(&net);
        if list {
            if let Some(answer) = self.board_question(ctx, Some(&why)) {
                self.pdn.question = None;
                if let Some(b) = answer {
                    if let Err(e) = self.show_power_setup(&b, *net, path) {
                        self.messages.push(e);
                    }
                }
            }
            return;
        }
        let mut open = true;
        let mut choose = false;
        let r = dialog_window(ctx, "Power Analysis Setup")
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(&why);
                ui.weak(path.display().to_string());
                choose = ui
                    .button("Choose Board…")
                    .on_hover_text("Use the setup for another board of the open project")
                    .clicked();
            });
        esc_closes(ctx, &r, &mut open);
        if choose {
            let list = true;
            self.pdn.question = Some(Question::NoBoard { path, net, list });
        } else if !open {
            self.pdn.question = None;
        }
    }

    fn open_setup_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.pdn.open_window.take() else {
            return;
        };
        let here = self.project.as_ref().map(|p| setup::setup_files(&p.dir));
        let mut chosen: Option<PathBuf> = None;
        let mut open = true;
        let r = dialog_window(ctx, "Open Power Analysis Setup")
            .open(&mut open)
            .default_width(460.0)
            .show(ctx, |ui| {
                for f in here.iter().flatten() {
                    let name = f.file_name().map(|n| n.to_string_lossy().to_string());
                    if ui.button(name.unwrap_or_default()).clicked() {
                        chosen = Some(f.clone());
                    }
                }
                if here.iter().flatten().next().is_none() {
                    ui.label(match here {
                        Some(_) => "The open project has no setup yet.",
                        None => "No project is open; a setup opens the project beside it.",
                    });
                }
                ui.horizontal(|ui| {
                    let label = ui.label("File:");
                    let field = ui
                        .add(egui::TextEdit::singleline(&mut w.path).desired_width(320.0))
                        .labelled_by(label.id);
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Open").clicked() || enter {
                        match crate::open_input::clean_input(&w.path) {
                            Some(p) if setup::is_setup_path(&p) => chosen = Some(PathBuf::from(p)),
                            _ => w.error = Some(format!("Type the path of a .{EXTENSION} file.")),
                        }
                    }
                });
                if let Some(e) = &w.error {
                    ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
                }
            });
        esc_closes(ctx, &r, &mut open);
        if let Some(p) = chosen {
            match self.open_input(&p.to_string_lossy()) {
                Ok(()) => open = false,
                Err(e) => w.error = Some(e),
            }
        }
        if open {
            self.pdn.open_window = Some(w);
        }
    }

    // ---- menus -------------------------------------------------------------------------------------------------

    /// Tools menu, below DFM Check.
    pub(crate) fn power_tools_menu(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(
                self.power_board().is_some(),
                egui::Button::new("Power Analysis…"),
            )
            .on_hover_text("Voltage drop and current density of the supply nets of the board")
            .on_disabled_hover_text(NO_BOARD)
            .clicked()
        {
            self.show_power_analysis();
            ui.close();
        }
        let board = self.power_board();
        let done = board.filter(|b| self.pdn.runs.done(b).is_some());
        if ui
            .add_enabled(done.is_some(), egui::Button::new("Clear Power Map"))
            .on_hover_text("Forget the result of the power analysis; its setup stays")
            .on_disabled_hover_text("The board has no power analysis result")
            .clicked()
        {
            if let Some(b) = done {
                self.clear_power_result(&b);
            }
            ui.close();
        }
    }

    /// File › New.
    pub(crate) fn power_new_menu(&mut self, ui: &mut Ui) {
        let any = self.project.as_ref().map(setup::boards);
        if ui
            .add_enabled(
                any.is_some_and(|b| !b.is_empty()),
                egui::Button::new("Power Analysis Setup…"),
            )
            .on_hover_text("Which nets carry power, what feeds them and what they feed")
            .on_disabled_hover_text(NO_PROJECT_BOARD)
            .clicked()
        {
            self.new_power_setup();
            ui.close();
        }
    }

    /// The File menu, beside the other formats of our own.
    pub(crate) fn power_open_menu(&mut self, ui: &mut Ui) {
        if ui
            .button("Open Power Analysis Setup…")
            .on_hover_text("Open a .TrPdn setup with its board")
            .clicked()
        {
            self.pdn.open_window = Some(OpenWindow::default());
            ui.close();
        }
    }

    /// Edit › Undo and Redo of the focused panel. False: the panel is not focused.
    pub(crate) fn power_edit_menu(&mut self, ui: &mut Ui) -> bool {
        let Some(board) = self.focused_power_board() else {
            return false;
        };
        let s = self.pdn.setups.get(&board);
        let labels = [
            ("Undo", s.and_then(|s| s.undo_label()), "Ctrl+Z", true),
            ("Redo", s.and_then(|s| s.redo_label()), "Ctrl+Y", false),
        ];
        let mut back = None;
        for (name, step, keys, undo) in labels {
            let text = match step {
                Some(what) => format!("{name} {what}  {keys}"),
                None => name.to_string(),
            };
            if ui
                .add_enabled(step.is_some(), egui::Button::new(text))
                .clicked()
            {
                back = Some(undo);
            }
        }
        if let Some(undo) = back {
            self.undo_power_setup(&board, undo);
            ui.close();
        }
        true
    }
}

/// Both paths lead to one existing file or folder.
fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn no_board_text(net: &PowerNetwork) -> String {
    match &net.board {
        Some(b) => format!("The board {b} of this setup is not in the open project."),
        None => "This setup names no board.".to_string(),
    }
}

/// The setup files of the project in the Projects panel: a double-click opens one.
pub(crate) fn projects_rows(ui: &mut Ui, dir: &Path) -> Option<Cmd> {
    // the folder is read at most once a second
    let id = egui::Id::new(("pdn_setup_files", dir));
    let now = ui.input(|i| i.time);
    let known: Option<(f64, Vec<PathBuf>)> = ui.data(|d| d.get_temp(id));
    let files = match known {
        Some((at, files)) if now - at < 1.0 => files,
        _ => {
            let files = setup::setup_files(dir);
            ui.data_mut(|d| d.insert_temp(id, (now, files.clone())));
            files
        }
    };
    if files.is_empty() {
        return None;
    }
    let mut out = None;
    egui::CollapsingHeader::new("Power Analysis Setups")
        .default_open(true)
        .show(ui, |ui| {
            for f in files {
                let name = f.file_name().map(|n| n.to_string_lossy().to_string());
                let r = ui
                    .selectable_label(false, name.unwrap_or_default())
                    .on_hover_text("Double-click: open the setup with its board");
                let mut open = r.double_clicked();
                r.context_menu(|ui| {
                    if ui.button("Open").clicked() {
                        open = true;
                        ui.close();
                    }
                });
                if open {
                    out = Some(Cmd::Open(f));
                }
            }
        });
    out
}

/// The selection holds copper that can carry a net.
pub(crate) fn copper_selected(b: &tr_model::Board, ids: &[tr_model::ObjectId]) -> bool {
    use tr_model::ObjKind as K;
    ids.iter().filter_map(|id| b.kind_of(*id)).any(|k| {
        matches!(
            k,
            K::Track | K::Arc | K::Via | K::Pad | K::Fill | K::Region | K::Polygon
        )
    })
}

/// Right-click on a board: the menu entry for the net of the selected copper.
pub(crate) fn net_menu(ui: &mut Ui, nets: &[NetId]) -> Option<Cmd> {
    let one = match nets {
        [n] => Ok(*n),
        [] => Err("The selected object has no net"),
        _ => Err("Select objects of one net only"),
    };
    let r = ui
        .add_enabled(one.is_ok(), egui::Button::new("Analyse Power of This Net…"))
        .on_hover_text("Open the power analysis with this net ticked")
        .on_disabled_hover_text(one.err().unwrap_or_default());
    let clicked = r.clicked();
    if clicked {
        ui.close();
    }
    one.ok().filter(|_| clicked).map(Cmd::AnalyseNet)
}

/// Title of the panel's tab: marked while the setup it shows has changes that are not saved.
pub fn title(pdn: &super::Pdn) -> String {
    let name = Tab::PowerAnalysis.title().to_string();
    match &pdn.shown {
        Ok(v) if pdn.setups.dirty().contains(&v.board) => format!("{name} *"),
        _ => name,
    }
}

/// The panel in its dock tab: the board it shows and what was asked for there.
pub(crate) fn tab(
    ui: &mut Ui,
    pdn: &mut super::Pdn,
    project: Option<&crate::project::OpenProject>,
) -> (Option<String>, Vec<Cmd>) {
    let v = match &pdn.shown {
        Ok(v) => v.clone(),
        Err(e) => {
            ui.label(e);
            return (None, Vec::new());
        }
    };
    let selected = project.and_then(|p| {
        let lb = p.boards.get(&v.board)?.as_ref().ok()?;
        Some(panel::Selected {
            board: lb.board(),
            ids: p.board_selection.get(&v.board).map_or(&[], |s| &s[..]),
        })
    });
    for e in &v.basis.errors {
        ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
    }
    let mut run = RunView::of(&pdn.runs, &v.board);
    let impedance = pdn.impedance.as_ref().map(|(_, z)| z.clone());
    run.impedance = impedance.as_deref();
    run.impedance_error = impedance.as_ref().and_then(|z| {
        let own = pdn.runs.impedance.get(&(v.board.clone(), z.supply))?;
        own.error.as_ref()
    });
    let cmds = panel::show(ui, &mut pdn.panel, &v, selected, run);
    (Some(v.board.clone()), cmds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    /// E3: the entry works for the objects of one net and says why it does not for others.
    #[test]
    fn the_net_entry_needs_exactly_one_net() {
        for (nets, why) in [
            (vec![], Some("The selected object has no net")),
            (
                vec![NetId(1), NetId(2)],
                Some("Select objects of one net only"),
            ),
            (vec![NetId(1)], None),
        ] {
            let mut h = Harness::new_ui_state(
                |ui, got: &mut Option<Cmd>| {
                    *got = net_menu(ui, &nets).or(got.take());
                },
                None,
            );
            h.get_by_label("Analyse Power of This Net…").hover();
            h.run_steps(60);
            if let Some(why) = why {
                assert!(h.query_by_label(why).is_some(), "{why}");
            }
            h.get_by_label("Analyse Power of This Net…").click();
            h.run_steps(3);
            let want = why.is_none().then_some(Cmd::AnalyseNet(NetId(1)));
            assert_eq!(*h.state(), want);
        }
    }
}
