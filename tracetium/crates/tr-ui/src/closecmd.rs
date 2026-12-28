//! QUEUE Q-014 (P-env-0149): the close commands – close one document, all documents of the same kind, all documents,
//! Close Project Documents, Close Project, Window › Close All – each asking Save / Don't Save / Cancel for every
//! modified document first (RUNBOOK §4g). Menu wording follows the reference documentation summary; the exact
//! RefEDA captions of the tab menu are UNVERIFIED.
//!
//! Q-351: assemblies and harness libraries (documents without a project) close through the same commands. A document
//! is named by its [`Tab`], so files of the same name in two folders stay two documents.
use crate::project_windows::{Gone, UnappliedAsk};
use crate::{assembly_props, TracetiumApp};
use crate::{focused_text_field, free_documents, prompt_window, AppRequest, DraftCmd, Tab};

/// Kind of a document for "Close All <kind> Documents" (by file extension, like the editor kind).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocGroup {
    Schematic,
    Pcb,
    SchLib,
    PcbLib,
    Other,
}

impl DocGroup {
    pub fn of(doc: &str) -> DocGroup {
        let name = doc.rsplit(['\\', '/']).next().unwrap_or(doc);
        // library component tabs carry "<lib>|<component>" keys – the library file decides
        let file = name.split('|').next().unwrap_or(name).to_ascii_lowercase();
        let ext = file.rsplit('.').next().unwrap_or("");
        match ext {
            "schdoc" => DocGroup::Schematic,
            "pcbdoc" => DocGroup::Pcb,
            "schlib" => DocGroup::SchLib,
            "pcblib" => DocGroup::PcbLib,
            _ => DocGroup::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DocGroup::Schematic => "Schematic",
            DocGroup::Pcb => "PCB",
            DocGroup::SchLib => "Schematic Library",
            DocGroup::PcbLib => "PCB Library",
            DocGroup::Other => "Other",
        }
    }

    /// Caption of the tab menu entry.
    pub fn close_all_caption(self) -> String {
        format!("Close All {} Documents", self.label())
    }
}

/// What a close command closes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseScope {
    /// One document (tab right-click › Close <name>, File › Close / Ctrl+F4).
    Doc(String),
    /// Every open document of the same kind as this one (tab right-click).
    SameKind(String),
    /// Exactly these documents (Q-351: a tab, a row of Free Documents, Close All of a Projects panel folder).
    Tabs(Vec<Tab>),
    /// Every open document (tab right-click › Close All Documents, Window › Close Documents).
    AllDocuments,
    /// Project › Close Project Documents / project right-click: the project's open documents, the project stays.
    ProjectDocuments,
    /// Project › Close Project / project right-click: the documents, then the project.
    Project,
    /// Window › Close All: everything (documents and the project).
    All,
}

/// What happens once every modified document is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseThen {
    Nothing,
    /// File › Exit / the window's close button.
    Exit,
    /// Close the project (Close Project, Window › Close All).
    CloseProject,
    /// Open this project input (another project replaces the open one – Open / Recent / Create Project).
    Open(String),
}

impl CloseScope {
    /// The documents to close out of the open ones, and what follows. The project commands leave the documents
    /// without a project alone (Q-351).
    pub fn plan(&self, open: &[Tab]) -> (Vec<Tab>, CloseThen) {
        let of_project = || {
            open.iter()
                .filter(|t| matches!(t, Tab::Document(_)))
                .cloned()
                .collect::<Vec<_>>()
        };
        match self {
            CloseScope::Doc(d) => (vec![Tab::Document(d.clone())], CloseThen::Nothing),
            CloseScope::SameKind(d) => {
                let g = DocGroup::of(d);
                let mut same = of_project();
                same.retain(|t| matches!(t, Tab::Document(o) if DocGroup::of(o) == g));
                (same, CloseThen::Nothing)
            }
            CloseScope::Tabs(t) => (t.clone(), CloseThen::Nothing),
            CloseScope::AllDocuments => (open.to_vec(), CloseThen::Nothing),
            CloseScope::ProjectDocuments => (of_project(), CloseThen::Nothing),
            CloseScope::Project => (of_project(), CloseThen::CloseProject),
            CloseScope::All => (open.to_vec(), CloseThen::CloseProject),
        }
    }
}

/// Pending "save changes?" question (RUNBOOK §4g).
#[derive(Debug, Clone, PartialEq)]
pub struct ClosePrompt {
    /// Modified documents (first = the one asked about now).
    pub docs: Vec<Tab>,
    /// Unmodified documents of the same close command – closed once every question is answered (QUEUE Q-014).
    pub rest: Vec<Tab>,
    /// What follows when every document is answered (exit, close the project, open another project).
    pub then: CloseThen,
    /// Titles of the windows (Q-460) and boards of the power analysis setups whose changes the user already gave up
    /// for this command.
    pub given_up: Vec<String>,
}

impl TracetiumApp {
    /// Every document a close command can close: the open tabs in dock order, then those of the extra windows, then
    /// an assembly or harness library that has no tab.
    pub(crate) fn closable_tabs(&self) -> Vec<Tab> {
        let mut out: Vec<Tab> = Vec::new();
        let free = self.free_tabs();
        for t in self.open_tabs().into_iter().chain(free) {
            if free_documents::is_closable(&t) && !out.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    /// The open documents without a project: assemblies, then harness libraries (the order of the Projects panel).
    fn free_tabs(&self) -> Vec<Tab> {
        let asm = self.assembly_docs.keys().cloned().map(Tab::Assembly);
        let hl = self.harness_docs.keys().cloned().map(Tab::HarnessLib);
        asm.chain(hl).collect()
    }

    /// Something would be lost if the program ended now (project documents, assemblies, harness libraries, a cell or
    /// designator still being edited, a window with changes nobody applied yet).
    pub(crate) fn any_unsaved(&self) -> bool {
        self.asks_before_leaving()
            || self
                .harness_docs
                .values()
                .any(|d| d.is_dirty() || d.edit.is_some())
            || self
                .assembly_docs
                .values()
                .any(|d| d.is_dirty() || d.rename.is_some() || d.placement_refusal().is_some())
    }

    /// Q-216 ph2: closes a library tab – a modified one asks Save / Don't Save / Cancel first.
    pub fn close_harness(&mut self, key: &str) {
        self.close_tabs(vec![Tab::HarnessLib(key.to_string())], CloseThen::Nothing);
    }

    /// Q-215 ph2: closes an assembly tab – a modified one asks Save / Don't Save / Cancel first.
    pub fn close_assembly(&mut self, key: &str) {
        self.close_tabs(vec![Tab::Assembly(key.to_string())], CloseThen::Nothing);
    }

    /// QUEUE Q-014: run a close command (tab menu, File / Project / Window menus, the Projects panel's menus).
    pub fn close_scope(&mut self, scope: CloseScope) {
        let (tabs, then) = scope.plan(&self.closable_tabs());
        self.close_tabs(tabs, then);
    }

    /// [`Self::close_tabs`] for documents of the project.
    pub fn close_documents(&mut self, docs: Vec<String>, then: CloseThen) {
        self.close_tabs(docs.into_iter().map(Tab::Document).collect(), then);
    }

    /// Close `tabs` and then do `then`; every modified document is asked about first (Save / Don't Save / Cancel –
    /// Cancel stops the whole command). Exiting, closing the project or opening another one asks for EVERY modified
    /// document of the project, open as a tab or not; exiting also for every modified assembly and harness library.
    pub fn close_tabs(&mut self, tabs: Vec<Tab>, then: CloseThen) {
        // Q-212: a value still being typed into a field (a menu reached by keyboard, an accessibility click, or a
        // project dropped onto the window – none of these moves the pointer) is committed first – the command runs
        // two frames later and asks for it. Open is included too (Q-245): the drop / keyboard open routes never
        // move egui focus, so an unconfirmed Properties value would otherwise be lost without a prompt.
        if let Some(ctx) = self.egui_ctx.clone() {
            if let Some(f) = focused_text_field(&ctx) {
                ctx.memory_mut(|m| m.surrender_focus(f));
                self.draft_cmd = Some((ctx.cumulative_frame_nr(), DraftCmd::Close(tabs, then)));
                ctx.request_repaint();
                return;
            }
        }
        self.close_tabs_now(tabs, then);
    }

    /// [`Self::close_tabs`] once the focused field gave up the keyboard. It never waits a second time: a refused
    /// value takes the keyboard back, the question then says that the document is not saved.
    pub(crate) fn close_tabs_now(&mut self, tabs: Vec<Tab>, then: CloseThen) {
        self.close_when_answered(tabs, then, Vec::new());
    }

    /// Asks what is still open, then closes. Runs again after every answer: the questions do not block the windows
    /// behind them, so a document or a window can change meanwhile. `given_up`: the windows and power
    /// analysis setups whose changes the user dropped by an earlier answer for this command.
    pub(crate) fn close_when_answered(
        &mut self,
        mut tabs: Vec<Tab>,
        then: CloseThen,
        given_up: Vec<String>,
    ) {
        // Q-460: windows with changes nobody applied yet go with the project
        if then != CloseThen::Nothing {
            let mut windows = self.unapplied_windows(Gone::Project);
            windows.retain(|w| !given_up.contains(w));
            if !windows.is_empty() {
                self.unapplied_ask = Some(UnappliedAsk {
                    windows,
                    tabs,
                    then,
                    given_up,
                });
                return;
            }
        }
        // the setups of the power analysis are no project documents and have a question of their own
        if then != CloseThen::Nothing {
            if let Some(board) = self.power_setup_to_ask(&given_up) {
                self.ask_power_setup(board, tabs, then, given_up);
                return;
            }
        }
        let mut also: Vec<Tab> = Vec::new();
        if then == CloseThen::Exit {
            // harness libraries, then assemblies, then the project
            also.extend(self.free_tabs());
            also.sort_by_key(|t| !matches!(t, Tab::HarnessLib(_)));
            also.retain(|t| self.take_typed(t));
        }
        if then != CloseThen::Nothing {
            also.extend(self.dirty_documents().into_iter().map(Tab::Document));
        }
        for t in also {
            if !tabs.contains(&t) {
                tabs.push(t);
            }
        }
        self.ask_or_finish(tabs, then, given_up);
    }

    /// Asks about the first modified one of `tabs`; closes them all when none is modified (any more).
    fn ask_or_finish(&mut self, tabs: Vec<Tab>, then: CloseThen, given_up: Vec<String>) {
        let (docs, rest): (Vec<Tab>, Vec<Tab>) = tabs.into_iter().partition(|t| self.take_typed(t));
        if docs.is_empty() {
            self.finish_close(rest, then);
        } else {
            self.close_prompt = Some(ClosePrompt {
                docs,
                rest,
                then,
                given_up,
            });
        }
    }

    /// Takes a value still being typed into `tab`'s document (a table cell, a designator, a placement) as Enter
    /// would. True when closing it now would lose something: it is modified, or the typed value was refused.
    fn take_typed(&mut self, tab: &Tab) -> bool {
        match tab {
            Tab::Document(d) => self.project.as_ref().is_some_and(|p| p.is_dirty(d)),
            Tab::HarnessLib(k) => self
                .harness_docs
                .get_mut(k)
                .is_some_and(|d| d.commit_edit(None).is_err() || d.is_dirty()),
            Tab::Assembly(k) => {
                let ctx = self.egui_ctx.clone();
                self.assembly_docs.get_mut(k).is_some_and(|d| {
                    // a refused placement stays in its field with the reason: `placement_refusal`. It holds for this
                    // revision only, so a designator still being typed is not taken then: it would hide the refusal
                    if let Some(c) = &ctx {
                        let _ = assembly_props::take_typed_placement(c, d);
                    }
                    d.placement_refusal().is_some() || d.commit_rename().is_err() || d.is_dirty()
                })
            }
            _ => false,
        }
    }

    /// Every question answered: close the unmodified documents, then exit / close the project / open the other one.
    fn finish_close(&mut self, rest: Vec<Tab>, then: CloseThen) {
        for t in rest {
            self.drop_document(&t);
        }
        match then {
            CloseThen::Nothing => {}
            CloseThen::Exit => {
                self.exit_confirmed = true;
                self.requests.push(AppRequest::Exit);
            }
            CloseThen::CloseProject => self.close_project_now(),
            CloseThen::Open(input) => {
                let pending = self.pending_description.take();
                if let Err(e) = self.open_input_now(&input) {
                    if self.open_choices.is_empty() {
                        self.messages.push(e);
                    }
                }
                // Q-353 (D3 b): the Description of a new project whose open waited for the save question
                if let (Some((f, d)), Some(p)) = (pending, self.project.as_mut()) {
                    if p.file == f {
                        p.description = d;
                    }
                }
            }
        }
    }

    /// Removes the tab; an assembly or harness library is dropped with its windows and its Projects panel row.
    fn drop_document(&mut self, tab: &Tab) {
        match tab {
            Tab::Document(d) => return self.remove_document_tab(d),
            Tab::FabView(k) => return self.close_fab(k),
            Tab::HarnessLib(k) => {
                self.harness_docs.remove(k);
            }
            Tab::Assembly(k) => {
                self.assembly_docs.remove(k);
                if self.assembly_add.as_ref().is_some_and(|d| d.key == *k) {
                    self.assembly_add = None;
                }
                if self.assembly_import.as_ref().is_some_and(|d| d.key == *k) {
                    self.assembly_import = None;
                }
            }
            _ => return,
        }
        self.windows.take(&mut self.dock, tab);
    }

    pub(crate) fn remove_document_tab(&mut self, d: &str) {
        self.windows
            .take(&mut self.dock, &Tab::Document(d.to_string()));
        for a in [
            &mut self.active_doc,
            &mut self.active_sheet,
            &mut self.active_board,
        ] {
            if a.as_deref() == Some(d) {
                *a = None;
            }
        }
    }

    /// Answer the pending save question: `Some(true)` = Save, `Some(false)` = Don't Save (the edits are dropped – the
    /// document reloads from disk when opened again), `None` = Cancel (nothing closes, no exit).
    pub fn answer_close_prompt(&mut self, save: Option<bool>) {
        let Some(mut cp) = self.close_prompt.take() else {
            return;
        };
        let Some(save) = save else {
            self.pending_description = None;
            return;
        };
        if cp.docs.is_empty() {
            return;
        }
        let t = cp.docs.remove(0);
        // a failed save keeps the document open and stops the command (its reason is in Messages)
        if save && !self.save_for_close(&t) {
            self.pending_description = None;
            return;
        }
        if let (Tab::Document(d), false, Some(p)) = (&t, save, self.project.as_mut()) {
            if !p.discard_new(d) {
                p.sheets.remove(d);
                p.boards.remove(d);
            }
            // the document is read from its file again: what the windows hold belongs to the dropped edits
            self.close_windows(Gone::Document(d));
            if let Some(w) = self.sheet_numbering.take() {
                self.sheet_numbering = Some(self.sheet_numbering_reread(w));
            }
        }
        self.drop_document(&t);
        cp.docs.append(&mut cp.rest);
        // the question does not block the windows behind it: what was modified meanwhile is asked about too
        self.close_when_answered(cp.docs, cp.then, cp.given_up);
    }

    /// Save of the close question. False = not written, the document has to stay.
    fn save_for_close(&mut self, tab: &Tab) -> bool {
        match tab {
            Tab::Document(d) => {
                // D-080: the close question already asked – the Workspace warning goes to Messages once
                self.ws_save_warning_once();
                match self.project.as_mut().map(|p| p.save(d)) {
                    Some(Ok(m)) => self.messages.push(m),
                    Some(Err(e)) => {
                        self.messages.push(e);
                        return false;
                    }
                    None => {}
                }
                true
            }
            Tab::HarnessLib(k) => self.save_harness(k),
            Tab::Assembly(k) => {
                self.take_typed(tab);
                let refused = self.assembly_docs.get(k).and_then(|d| d.placement_status());
                match refused {
                    Some(why) => {
                        self.messages
                            .push(format!("{} not saved: {why}", tab.title()));
                        false
                    }
                    None => self.save_assembly(k),
                }
            }
            _ => true,
        }
    }

    /// Start of a frame: the Enter or Esc that answers the save question. Only a key pressed while the question was
    /// already on the screen counts, not the one that ran the close command and not the repeats of a held key; a text
    /// field that has the keyboard keeps both keys, and Esc goes to a dialog in front first.
    pub(crate) fn take_close_key(&mut self, ctx: &egui::Context) {
        self.close_key = None;
        let field = std::mem::take(&mut self.close_key_field);
        // a second pass of the same frame sees the same events again
        if self.close_prompt.is_none()
            || ctx.current_pass_index() > 0
            || field
            || focused_text_field(ctx).is_some()
        {
            return;
        }
        let dialog = ctx.data(|d| {
            d.get_temp::<egui::LayerId>(egui::Id::new(crate::DIALOG_FRONT))
                .is_some()
        });
        let pressed = |key: egui::Key| {
            ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { key: k, pressed: true, repeat: false, .. } if *k == key)
                })
            })
        };
        if pressed(egui::Key::Escape) && !dialog {
            self.close_key = Some(None);
        } else if pressed(egui::Key::Enter) {
            self.close_key = Some(Some(true));
        }
    }

    /// The save question (RefEDA "Confirm": Save / Don't Save / Cancel; Enter = Save, Esc = Cancel).
    pub(crate) fn close_prompt_window(&mut self, ui: &mut egui::Ui) {
        let Some(cp) = self.close_prompt.clone() else {
            return;
        };
        let Some(t) = cp.docs.first() else {
            self.close_prompt = None;
            return;
        };
        self.close_key_field = focused_text_field(ui.ctx()).is_some();
        // leaving the project asked about the windows already
        let unapplied = match (t, &cp.then) {
            (Tab::Document(d), CloseThen::Nothing) => self.unapplied_windows(Gone::Document(d)),
            _ => Vec::new(),
        };
        let mut answer: Option<Option<bool>> = None;
        let mut open = true;
        prompt_window(ui.ctx(), "Save Changes")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let r = ui.label(format!("Save changes to {}?", t.title()));
                if let Tab::HarnessLib(k) | Tab::Assembly(k) = t {
                    r.on_hover_text(k);
                }
                if cp.docs.len() > 1 {
                    ui.label(format!(
                        "{} more modified documents follow.",
                        cp.docs.len() - 1
                    ));
                }
                if !unapplied.is_empty() {
                    ui.label(format!(
                        "Don't Save also drops the changes not applied yet in: {}",
                        unapplied.join(", ")
                    ));
                }
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        answer = Some(Some(true));
                    }
                    if ui.button("Don't Save").clicked() {
                        answer = Some(Some(false));
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(None);
                    }
                });
            });
        if !open {
            answer = Some(None);
        }
        // a button that has the keyboard answers itself
        if let Some(a) = answer.or(self.close_key.take()) {
            self.answer_close_prompt(a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_extension() {
        assert_eq!(DocGroup::of("Top.SchDoc"), DocGroup::Schematic);
        assert_eq!(DocGroup::of("sub\\Child.SCHDOC"), DocGroup::Schematic);
        assert_eq!(DocGroup::of("Demo.PcbDoc"), DocGroup::Pcb);
        assert_eq!(DocGroup::of("Sample.SchLib|R"), DocGroup::SchLib);
        assert_eq!(DocGroup::of("Sample.PcbLib"), DocGroup::PcbLib);
        assert_eq!(DocGroup::of("Demo.OutJob"), DocGroup::Other);
        assert_eq!(
            DocGroup::Schematic.close_all_caption(),
            "Close All Schematic Documents"
        );
    }

    #[test]
    fn plans() {
        let doc = |d: &str| Tab::Document(d.to_string());
        let open = vec![
            doc("Top.SchDoc"),
            Tab::Assembly("/a/Sys.TrMbd".into()),
            doc("Demo.PcbDoc"),
            Tab::HarnessLib("/a/Lib.TrHlib".into()),
            doc("Child.SchDoc"),
        ];
        let project = vec![doc("Top.SchDoc"), doc("Demo.PcbDoc"), doc("Child.SchDoc")];
        assert_eq!(
            CloseScope::SameKind("Child.SchDoc".into()).plan(&open),
            (
                vec![doc("Top.SchDoc"), doc("Child.SchDoc")],
                CloseThen::Nothing
            )
        );
        assert_eq!(
            CloseScope::Doc("Demo.PcbDoc".into()).plan(&open),
            (vec![doc("Demo.PcbDoc")], CloseThen::Nothing)
        );
        assert_eq!(
            CloseScope::Project.plan(&open),
            (project.clone(), CloseThen::CloseProject)
        );
        assert_eq!(
            CloseScope::ProjectDocuments.plan(&open),
            (project, CloseThen::Nothing)
        );
        assert_eq!(
            CloseScope::AllDocuments.plan(&open),
            (open.clone(), CloseThen::Nothing)
        );
        assert_eq!(
            CloseScope::All.plan(&open),
            (open.clone(), CloseThen::CloseProject)
        );
    }
}
