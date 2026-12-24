//! Q-460: what belongs to the open project goes with it. A window that does not block the application used to stay open
//! while another project was opened, and then wrote its waiting changes into the document of the same name there.
//!
//! * [`TracetiumApp::close_windows`] is the ONE place that decides, called when the project is replaced or closed and
//!   when a document's edits are dropped. It takes the application apart without `..`: a new field does not compile
//!   until it is listed there, closed with the project or named in the list of what stays.
//! * [`TracetiumApp::unapplied_windows`] names the open windows with changes nobody applied yet; leaving the project
//!   asks about them once, like the question about unsaved documents.

use crate::closecmd::CloseThen;
use crate::TracetiumApp;
use std::sync::atomic::Ordering;

/// What goes away under the windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone<'a> {
    /// The project: closed, or replaced by another one.
    Project,
    /// The edits of one document (Don't Save); the project stays.
    Document(&'a str),
}

impl Gone<'_> {
    /// Does a window that works on `doc` lose what it works on?
    fn takes(self, doc: &str) -> bool {
        match self {
            Gone::Project => true,
            Gone::Document(d) => d == doc,
        }
    }
}

/// The question about windows with unapplied changes.
#[derive(Debug, Clone, PartialEq)]
pub struct UnappliedAsk {
    /// Titles of the windows.
    pub windows: Vec<String>,
    /// The close command that waits for the answer.
    pub docs: Vec<String>,
    pub then: CloseThen,
}

/// Close the window when `gone` takes the document it works on.
fn close_of<T>(window: &mut Option<T>, gone: Gone, doc: impl Fn(&T) -> &str) {
    if window.as_ref().is_some_and(|w| gone.takes(doc(w))) {
        *window = None;
    }
}

impl TracetiumApp {
    /// Close every window, session, question and running check that works on what is `gone`. Asks nothing: the commands
    /// of the user ask before ([`TracetiumApp::close_documents`]).
    pub(crate) fn close_windows(&mut self, gone: Gone) {
        if gone == Gone::Project {
            // the Annotate window keeps its configuration in the project file when it closes: still the old project's
            self.annotate_close(false);
            self.clear_guide_selections();
        }
        // no `..` here: a new field needs its decision
        let TracetiumApp {
            // ---- work on one document
            route,
            tune,
            pair,
            drag_route,
            order_pcb,
            save_as,
            pick_choice,
            locked_ask,
            sheet_align,
            find_similar,
            post_filter,
            pour_net_pick,
            layer_stack,
            convert_pending,
            prims_dialog,
            slice_pending,
            shape_pending,
            rules_editor,
            eco,
            differences,
            differences_panel,
            physical_choose,
            physical_panel,
            complinks,
            grid_editor,
            snap_grid_dialog,
            grid_delete,
            guide_delete,
            dim_delete_ask,
            drc_dialog,
            matched,
            autotune,
            pour_manager,
            edit_net,
            drc_run,
            dfm_dialog,
            dfm_run,
            fp_wizard,
            fp_wizard_error,
            paste_special,
            kicad_part,
            active_board,
            active_sheet,
            active_doc,
            // ---- work on the project
            variant,
            jump_open,
            palette_open,
            palette_items,
            release_open,
            release_error,
            add_existing,
            pick_cmd,
            last_match_docs,
            last_matches,
            find_text,
            param_choices,
            placement_paused,
            area_mode,
            last_paint,
            message_targets,
            toast,
            smart_pdf_wait,
            annotate,
            annotate_settings,
            annotate_confirm,
            ws_ask,
            sheet_numbering,
            project_options,
            annotate_eco,
            back_annotate,
            differences_choose,
            net_match,
            manual_net_pairs,
            recover,
            tool,
            sheet_images,
            place_prefix,
            close_prompt,
            unapplied_ask,
            // ---- the caller's: the project itself, its tabs, Messages and auto-saved copies
            project: _,
            dock: _,
            windows: _,
            messages: _,
            autosave: _,
            // ---- the open that is under way
            show_open: _,
            open_path: _,
            open_error: _,
            open_choices: _,
            pick_pending: _,
            pending_description: _,
            recent_pending: _,
            pending_links: _,
            draft_cmd: _,
            exit_confirmed: _,
            requests: _,
            // ---- documents and windows of their own, no part of the board project: harness libraries, assemblies,
            //      a project that is being created, the Preferences, the recent files, Help
            harness_docs: _,
            harness_file: _,
            harness_libs: _,
            own_close: _,
            assembly_docs: _,
            props_assembly: _,
            assembly_add: _,
            assembly_open: _,
            assembly_import: _,
            assembly_pick_pending: _,
            new_project: _,
            prefs_edit: _,
            recent_all: _,
            show_about: _,
            show_mcp_guide: _,
            // ---- the clipboards and the library browser: made to carry objects from one project to another
            clipboard: _,
            board_clipboard: _,
            guide_clipboard: _,
            show_place_part: _,
            library_path: _,
            library: _,
            library_filter: _,
            library_pick: _,
            // ---- settings and the last values of the session
            sel_filter: _,
            persist_sel_filter: _,
            sel_filter_stored: _,
            conn_prefs: _,
            persist_conn: _,
            conn_stored: _,
            view_cfgs: _,
            persist_view_cfgs: _,
            view_cfgs_stored: _,
            filter_panel: _,
            string_defaults: _,
            board_defaults: _,
            sheet_defaults: _,
            persist_place: _,
            place_stored: _,
            place_count: _,
            paste_special_opts: _,
            drag_any_angle: _,
            order_quantity: _,
            order_bom_source: _,
            release_rev: _,
            dfm_profile: _,
            dfm_files_folder: _,
            dfm_report: _,
            drc_necks: _,
            preview_times: _,
            jump_text: _,
            palette_text: _,
            palette_sel: _,
            recent: _,
            recent_docs: _,
            // ---- the host and the frame
            egui_ctx: _,
            forwarded_keys: _,
            window_hook: _,
            native_tool_windows: _,
            chord: _,
            chord_at: _,
            last_shortcut: _,
            file_picker: _,
            folder_picker: _,
            board_picker: _,
            board_picker_unavailable: _,
            assembly_picker: _,
            was_picker: _,
            was_picker_unavailable: _,
            assembly_picker_unavailable: _,
            folder_picker_unavailable: _,
            save_picker: _,
            save_picker_unavailable: _,
            folder_opener: _,
            picker_unavailable: _,
            config_dir: _,
            projects_dir: _,
            templates_dir: _,
            mcp_project_roots: _,
            link_inbox: _,
            link_beat: _,
            link_poll: _,
            tab_guard: _,
            focus_prev: _,
            drag_tab: _,
            assistant_line: _,
            capture_canvas: _,
            // set only while OutJob › Generate Content runs
            outjob_pnp: _,
            outjob_naming: _,
            outjob_gerber_x2: _,
            outjob_mech: _,
        } = self;

        close_of(route, gone, |w| &w.doc);
        close_of(tune, gone, |w| &w.doc);
        close_of(pair, gone, |w| &w.doc);
        close_of(drag_route, gone, |w| &w.doc);
        close_of(order_pcb, gone, |w| &w.doc);
        close_of(save_as, gone, |w| &w.doc);
        close_of(pick_choice, gone, |w| &w.doc);
        close_of(locked_ask, gone, |w| &w.0);
        close_of(&mut sheet_align.align, gone, |w| &w.0);
        close_of(&mut sheet_align.move_by, gone, |w| &w.doc);
        close_of(find_similar, gone, |w| &w.doc);
        close_of(post_filter, gone, |w| &w.doc);
        close_of(pour_net_pick, gone, |w| &w.0);
        close_of(layer_stack, gone, |w| w);
        close_of(convert_pending, gone, |w| &w.doc);
        close_of(prims_dialog, gone, |w| &w.doc);
        close_of(slice_pending, gone, |w| &w.doc);
        close_of(shape_pending, gone, |w| &w.doc);
        close_of(rules_editor, gone, |w| &w.doc);
        close_of(eco, gone, |w| &w.board);
        close_of(differences, gone, |w| &w.board);
        close_of(differences_panel, gone, |w| &w.board);
        close_of(physical_choose, gone, |w| &w.doc);
        close_of(physical_panel, gone, |w| &w.doc);
        close_of(complinks, gone, |w| &w.board);
        close_of(grid_editor, gone, |w| &w.doc);
        close_of(snap_grid_dialog, gone, |w| &w.doc);
        close_of(grid_delete, gone, |w| &w.doc);
        close_of(guide_delete, gone, |w| &w.doc);
        close_of(dim_delete_ask, gone, |w| &w.doc);
        close_of(drc_dialog, gone, |w| &w.doc);
        close_of(matched, gone, |w| &w.doc);
        close_of(autotune, gone, |w| &w.doc);
        close_of(pour_manager, gone, |w| &w.doc);
        close_of(edit_net, gone, |w| &w.doc);
        close_of(dfm_dialog, gone, |w| &w.doc);
        close_of(paste_special, gone, |w| w);
        close_of(kicad_part, gone, |w| &w.doc);
        close_of(active_board, gone, |w| w);
        close_of(active_sheet, gone, |w| w);
        close_of(active_doc, gone, |w| w);
        close_of(fp_wizard, gone, |w| &w.doc);
        if fp_wizard.is_none() {
            *fp_wizard_error = None;
        }
        // a running check would put its result on the document of the same name
        for (cancel, doc) in [
            drc_run.as_ref().map(|r| (&r.cancel, &r.doc)),
            dfm_run.as_ref().map(|r| (&r.cancel, &r.doc)),
        ]
        .into_iter()
        .flatten()
        {
            if gone.takes(doc) {
                cancel.store(true, Ordering::Relaxed);
            }
        }
        close_of(drc_run, gone, |r| &r.doc);
        close_of(dfm_run, gone, |r| &r.doc);

        if gone != Gone::Project {
            return;
        }
        *variant = None;
        *jump_open = false;
        *palette_open = false;
        palette_items.clear();
        *release_open = false;
        *release_error = None;
        *add_existing = None;
        *pick_cmd = None;
        *last_match_docs = 0;
        last_matches.clear();
        find_text.forget_results();
        *param_choices = Default::default();
        *placement_paused = false;
        *area_mode = None;
        last_paint.clear();
        *message_targets = Default::default();
        *toast = None;
        *smart_pdf_wait = 0;
        *annotate = None;
        // one row per sheet of the old project; the rest of the configuration is the session's
        annotate_settings.sheets.clear();
        *annotate_confirm = None;
        *ws_ask = None;
        *sheet_numbering = None;
        *project_options = None;
        *annotate_eco = None;
        *back_annotate = None;
        *differences_choose = None;
        *net_match = None;
        *manual_net_pairs = None;
        *recover = None;
        *tool = None;
        sheet_images.clear();
        *place_prefix = false;
        *close_prompt = None;
        *unapplied_ask = None;
    }

    /// Snap guides are selected by document name and row: the next project's board must not inherit the rows.
    fn clear_guide_selections(&self) {
        let (Some(ctx), Some(p)) = (self.egui_ctx.as_ref(), self.project.as_ref()) else {
            return;
        };
        for doc in p.boards.keys() {
            crate::grids::set_guide_selection(ctx, doc, Vec::new());
        }
    }

    /// Titles of the open windows that hold changes the user made and did not apply, among those that `gone` closes.
    /// Not listed: windows that only hold the input of one command (Snap Grid, Move Selection, Save As, …) and change
    /// orders not executed yet (Design › Update PCB Document makes the same one again).
    pub fn unapplied_windows(&self, gone: Gone) -> Vec<String> {
        let board = |doc: &str| {
            let lb = self.project.as_ref()?.boards.get(doc)?.as_ref().ok()?;
            Some(lb.board())
        };
        let mut v: Vec<(&str, &str)> = Vec::new();
        if let Some(w) = self.rules_editor.as_ref().filter(|w| w.pending()) {
            v.push(("PCB Rules and Constraints Editor", &w.doc));
        }
        if let Some(w) = self.drc_dialog.as_ref().filter(|w| {
            w.necks != self.drc_necks
                || board(&w.doc).is_some_and(|b| *b.drc_options() != w.options)
        }) {
            v.push(("Design Rule Checker", &w.doc));
        }
        if let Some(w) = self.pour_manager.as_ref().filter(|w| w.pending()) {
            v.push(("Polygon Manager", &w.doc));
        }
        if let Some(w) = self
            .edit_net
            .as_ref()
            .filter(|w| board(&w.doc).is_some_and(|b| w.changes(b)))
        {
            v.push(("Edit Net", &w.doc));
        }
        if let Some(w) = self.grid_editor.as_ref().filter(|w| w.grid != w.base) {
            v.push(("Grid Editor", &w.doc));
        }
        if let Some(w) = self.complinks.as_ref() {
            if !self.links_pending().is_empty() {
                v.push(("Component Links", &w.board));
            }
        }
        if let Some(w) = self.differences.as_ref() {
            let order = tr_conn::compare::order(&w.diffs);
            if !(order.board.changes.is_empty() && order.sheet.is_empty()) {
                v.push(("Differences", &w.board));
            }
        }
        if let Some(w) = self.fp_wizard.as_ref().filter(|w| w.typed()) {
            v.push(("IPC Compliant Footprint Wizard", &w.doc));
        }
        let mut out: Vec<String> = v
            .into_iter()
            .filter(|(_, doc)| gone.takes(doc))
            .map(|(title, _)| title.to_string())
            .collect();
        if gone == Gone::Project {
            let annotate = self
                .annotate
                .as_ref()
                .is_some_and(|w| w.pending(&self.annotate_original_locks(w)) > 0);
            let numbering = self
                .sheet_numbering
                .as_ref()
                .is_some_and(|w| w.pending() > 0 || w.auto != w.auto_original);
            let options = self
                .project_options
                .as_ref()
                .is_some_and(|w| !w.now.changes(&w.original).is_empty());
            let order = self
                .annotate_eco
                .as_ref()
                .is_some_and(|w| !w.executed && !w.rows.is_empty());
            let nets = self.net_match.as_ref().is_some_and(|w| !w.pairs.is_empty());
            for (on, title) in [
                (annotate, "Annotate"),
                (order, "Engineering Change Order (Annotate)"),
                (numbering, "Sheet Numbering For Project"),
                (options, "Project Options"),
                (nets, "Match Nets"),
            ] {
                if on {
                    out.push(title.to_string());
                }
            }
        }
        out
    }

    /// Something would be lost without a question when the project closed now: a modified document or a window with
    /// unapplied changes.
    pub fn asks_before_leaving(&self) -> bool {
        !self.dirty_documents().is_empty() || !self.unapplied_windows(Gone::Project).is_empty()
    }

    /// Answer the question about unapplied changes: `true` = Discard (the close command goes on), `false` = Cancel
    /// (nothing closes, the windows keep their changes).
    pub fn answer_unapplied(&mut self, discard: bool) {
        let Some(ask) = self.unapplied_ask.take() else {
            return;
        };
        if discard {
            self.close_documents_now(ask.docs, ask.then);
        } else {
            self.pending_description = None;
        }
    }

    /// The question about unapplied changes (Esc = Cancel; no default button: nothing is dropped by an Enter).
    pub(crate) fn unapplied_window(&mut self, ui: &mut egui::Ui) {
        let Some(ask) = self.unapplied_ask.clone() else {
            return;
        };
        let mut answer = None;
        let mut open = true;
        crate::prompt_window(ui.ctx(), "Unapplied Changes")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label("These windows hold changes that are not applied yet:");
                for w in &ask.windows {
                    ui.label(format!("• {w}"));
                }
                ui.label("Going on closes them and drops the changes.");
                ui.horizontal(|ui| {
                    if ui.button("Discard Changes").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                });
            });
        if !open || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            answer = Some(false);
        }
        if let Some(a) = answer {
            self.answer_unapplied(a);
        }
    }
}
