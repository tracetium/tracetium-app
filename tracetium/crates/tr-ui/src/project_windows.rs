//! Q-460: what belongs to the open project goes with it. A window that does not block the application used to stay open
//! while another project was opened, and then wrote its waiting changes into the document of the same name there.
//!
//! * [`TracetiumApp::close_windows`] is the ONE place that decides, called when the project is replaced or closed and
//!   when a document's edits are dropped. A test reads the fields of the application: a new one is closed there or named
//!   in the test's list of what stays.
//! * [`TracetiumApp::unapplied_windows`] names the open windows with changes nobody applied yet; leaving the project
//!   asks about them once, like the question about unsaved documents.

use crate::closecmd::CloseThen;
use crate::{Tab, TracetiumApp};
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
    pub tabs: Vec<Tab>,
    pub then: CloseThen,
    /// What was given up by earlier answers for the same command, as in `ClosePrompt`.
    pub given_up: Vec<String>,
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
            // says in Messages what waited there, for the ways that ask no question
            self.drop_param_manager();
        }
        let TracetiumApp {
            // ---- work on one document
            route,
            tune,
            pair,
            drag_route,
            order_pcb,
            copy_room,
            save_as,
            pick_choice,
            hierarchy_choice,
            locked_ask,
            sheet_align,
            flip_ask,
            snippets,
            import_dxf,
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
            compare_versions,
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
            board_info,
            net_lengths,
            stitching,
            fanout,
            edit_net,
            place_image,
            net_classes,
            drc_run,
            dfm_dialog,
            dfm_run,
            fp_wizard,
            fp_wizard_error,
            symbol_wizard,
            paste_special,
            paste_array,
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
            pick_add,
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
            replace_text,
            component_rule_check,
            prj_end,
            entry_sync,
            sheet_choice,
            make_pcblib,
            make_schlib,
            body_side,
            param_manager,
            lib_update,
            variants_window,
            variants_undo,
            // what stays: `STAYS` in the test below
            ..
        } = self;

        close_of(route, gone, |w| &w.doc);
        close_of(tune, gone, |w| &w.doc);
        close_of(pair, gone, |w| &w.doc);
        close_of(drag_route, gone, |w| &w.doc);
        close_of(order_pcb, gone, |w| &w.doc);
        close_of(copy_room, gone, |w| &w.doc);
        close_of(save_as, gone, |w| &w.doc);
        close_of(pick_choice, gone, |w| &w.doc);
        close_of(hierarchy_choice, gone, |w| &w.doc);
        close_of(locked_ask, gone, |w| &w.0);
        close_of(flip_ask, gone, |w| w);
        close_of(&mut sheet_align.align, gone, |w| &w.0);
        close_of(&mut sheet_align.move_by, gone, |w| &w.doc);
        // the panel, its folder and its question about a file have no part in a project
        close_of(&mut snippets.save, gone, |w| &w.doc);
        close_of(&mut import_dxf.window, gone, |w| &w.doc);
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
        if gone == Gone::Project || compare_versions.doc().is_some_and(|d| gone.takes(d)) {
            *compare_versions = Default::default();
        }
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
        close_of(board_info, gone, |w| &w.doc);
        close_of(net_lengths, gone, |w| &w.doc);
        close_of(fanout, gone, |w| &w.doc);
        close_of(edit_net, gone, |w| &w.doc);
        close_of(&mut stitching.window, gone, |w| &w.doc);
        stitching.forget(match gone {
            Gone::Project => None,
            Gone::Document(d) => Some(d),
        });
        close_of(place_image, gone, |w| &w.doc);
        close_of(net_classes, gone, |w| &w.doc);
        close_of(dfm_dialog, gone, |w| &w.doc);
        close_of(paste_special, gone, |w| w);
        close_of(&mut paste_array.doc, gone, |w| w);
        close_of(&mut paste_array.placing, gone, |w| w);
        close_of(kicad_part, gone, |w| &w.doc);
        close_of(active_board, gone, |w| w);
        close_of(active_sheet, gone, |w| w);
        close_of(active_doc, gone, |w| w);
        close_of(fp_wizard, gone, |w| &w.doc);
        close_of(symbol_wizard, gone, |w| &w.doc);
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

        // its rows name objects of the dropped edits; it opens again with one click
        *lib_update = None;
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
        *pick_add = false;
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
        // the window and what was typed into it stay
        replace_text.project_changed();
        component_rule_check.project_changed();
        *prj_end = None;
        *entry_sync = None;
        *sheet_choice = None;
        *make_pcblib = None;
        *make_schlib = None;
        *body_side = None;
        *param_manager = None;
        *variants_window = None;
        *variants_undo = None;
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
        if let Some(w) = self.net_classes.as_ref().filter(|w| w.pending()) {
            v.push((crate::net_classes::TITLE, &w.doc));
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
        if let Some(w) = self.symbol_wizard.as_ref().filter(|w| w.typed()) {
            v.push(("Symbol Wizard", &w.doc));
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
            let parameters = self.param_manager.as_ref().is_some_and(|w| w.pending());
            let variants = self.variants_window.as_ref().is_some_and(|w| w.pending());
            let nets = self.net_match.as_ref().is_some_and(|w| !w.pairs.is_empty());
            for (on, title) in [
                (annotate, "Annotate"),
                (order, "Engineering Change Order (Annotate)"),
                (numbering, "Sheet Numbering For Project"),
                (options, "Project Options"),
                (nets, "Match Nets"),
                (parameters, crate::param_manager::LABEL),
                (variants, crate::variants::TITLE),
            ] {
                if on {
                    out.push(title.to_string());
                }
            }
        }
        out
    }

    /// Something would be lost without a question when the project closed now: a modified document or power
    /// analysis setup, or a window with unapplied changes.
    pub fn asks_before_leaving(&self) -> bool {
        !self.dirty_documents().is_empty()
            || !self.unsaved_power_setups().is_empty()
            || !self.unapplied_windows(Gone::Project).is_empty()
    }

    /// Answer the question about unapplied changes: `true` = Discard (the close command goes on), `false` = Cancel
    /// (nothing closes, the windows keep their changes).
    pub fn answer_unapplied(&mut self, discard: bool) {
        let Some(mut ask) = self.unapplied_ask.take() else {
            return;
        };
        if discard {
            ask.given_up.append(&mut ask.windows);
            self.close_when_answered(ask.tabs, ask.then, ask.given_up);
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

#[cfg(test)]
mod tests {
    /// The fields of `TracetiumApp` that no change of the project clears.
    const STAYS: &[&str] = &[
        // ---- the caller's: the project itself, its tabs, Messages and auto-saved copies
        "project",
        "dock",
        "windows",
        "messages",
        "autosave",
        // the power setups: where a project opens or closes, `drop_power_setups` forgets them
        "pdn",
        // ---- the open that is under way
        "show_open",
        "open_path",
        "open_error",
        "open_choices",
        "pick_pending",
        "pending_description",
        "recent_pending",
        "pending_links",
        "draft_cmd",
        "exit_confirmed",
        "requests",
        // ---- documents and windows of their own, no part of the board project: harness libraries, assemblies,
        //      fabrication files, a project that is being created, the Preferences, the recent files, Help
        "harness_docs",
        "fab",
        "harness_file",
        "harness_libs",
        "close_key",
        "close_key_field",
        "assembly_docs",
        "props_assembly",
        "assembly_add",
        "assembly_open",
        "assembly_import",
        "assembly_pick_pending",
        "new_project",
        "prefs_edit",
        "recent_all",
        "show_about",
        "show_mcp_guide",
        "guides",
        "tour",
        // ---- the clipboards and the library browser: made to carry objects from one project to another
        "clipboard",
        "board_clipboard",
        "guide_clipboard",
        "show_place_part",
        "library_path",
        "library",
        "library_filter",
        "library_pick",
        // ---- settings and the last values of the session
        "sel_filter",
        "persist_sel_filter",
        "sel_filter_stored",
        "conn_prefs",
        "persist_conn",
        "conn_stored",
        "view_cfgs",
        "persist_view_cfgs",
        "view_cfgs_stored",
        "filter_panel",
        "string_defaults",
        "board_defaults",
        "sheet_defaults",
        "persist_place",
        "place_stored",
        "place_count",
        "paste_special_opts",
        "drag_any_angle",
        "order_quantity",
        "order_bom_source",
        "release_rev",
        "dfm_profile",
        "dfm_files_folder",
        "dfm_report",
        "drc_necks",
        "preview_times",
        "jump_text",
        "palette_text",
        "palette_sel",
        "recent",
        "recent_docs",
        // ---- the host and the frame
        "egui_ctx",
        "forwarded_keys",
        "window_hook",
        "chord",
        "native_tool_windows",
        "chord_at",
        "last_shortcut",
        "file_picker",
        "folder_picker",
        "board_picker",
        "board_picker_unavailable",
        "assembly_picker",
        "was_picker",
        "was_picker_unavailable",
        "image_picker",
        "image_picker_unavailable",
        "assembly_picker_unavailable",
        "folder_picker_unavailable",
        "save_picker",
        "save_picker_unavailable",
        "folder_opener",
        "picker_unavailable",
        "config_dir",
        "projects_dir",
        "templates_dir",
        "mcp_project_roots",
        "link_inbox",
        "link_beat",
        "link_poll",
        "tab_guard",
        "focus_prev",
        "drag_tab",
        "assistant_line",
        "capture_canvas",
        // set only while OutJob › Generate Content runs
        "outjob_pnp",
        "outjob_naming",
        "outjob_gerber_x2",
        "outjob_absolute",
        "outjob_mech",
    ];

    /// The names at the start of the lines of `body`: `name:` or `name,`.
    fn names(body: &str) -> Vec<&str> {
        body.lines()
            .filter_map(|l| {
                let l = l.trim_start();
                let l = l.strip_prefix("pub(crate) ").unwrap_or(l);
                let l = l.strip_prefix("pub ").unwrap_or(l);
                let end = l.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
                (end > 0 && l[end..].starts_with([':', ','])).then_some(&l[..end])
            })
            .collect()
    }

    fn between<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
        let (_, rest) = source.split_once(start).expect(start);
        rest.split_once(end).expect(end).0
    }

    #[test]
    fn every_field_of_the_application_is_closed_with_the_project_or_named_as_staying() {
        let app = between(include_str!("lib.rs"), "pub struct TracetiumApp {", "\n}");
        let closed = between(
            include_str!("project_windows.rs"),
            "let TracetiumApp {",
            "} = self;",
        );
        let (fields, closed) = (names(app), names(closed));
        assert!(
            fields.len() > 100 && closed.len() > 50,
            "the source was read"
        );
        for f in &fields {
            assert!(
                closed.contains(f) != STAYS.contains(f),
                "TracetiumApp::{f}: what happens to it when another project is opened? In project_windows.rs either \
                 close it in close_windows (a window, a selection or a result of the open project) or name it in \
                 STAYS (a setting, a clipboard, a document of its own) - in exactly one of the two."
            );
        }
        for f in STAYS {
            assert!(
                fields.contains(f),
                "STAYS names {f}, which is gone: remove it"
            );
        }
    }
}
