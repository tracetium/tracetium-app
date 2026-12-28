//! Q-351: the Projects panel folder "Free Documents" – the open documents that belong to no project (multi-board
//! assemblies with their boards, harness libraries) – and Close All on the right-click menu of the panel's folders.
//! What closes and what is asked first is decided in [`crate::closecmd`].
use crate::assembly_doc::{clean_path, projects_row, AssemblyDoc, ProjectsClick};
use crate::closecmd::CloseScope;
use crate::{recent, Action, Tab, Viewer};
use std::path::Path;
use tr_model::sch::ProjectDoc;

/// Name of the folder.
pub(crate) const FOLDER: &str = "Free Documents";

/// A tab the close commands work on: a project document, an assembly, a harness library or fabrication files.
pub(crate) fn is_closable(tab: &Tab) -> bool {
    matches!(tab, Tab::Document(_) | Tab::FabView(_)) || is_free(tab)
}

/// A document without a project.
fn is_free(tab: &Tab) -> bool {
    matches!(tab, Tab::Assembly(_) | Tab::HarnessLib(_))
}

/// `tab` shows one of `docs`; a component tab belongs to its library file.
pub(crate) fn is_member(tab: &Tab, docs: &[&ProjectDoc]) -> bool {
    matches!(tab, Tab::Document(d) if docs.iter().any(|m| m.path == recent::library_of(d)))
}

/// One row: its file, shown name and what a click does.
struct Row<'a> {
    tab: Tab,
    path: &'a Path,
    dirty: bool,
    /// "assembly" / "harness library": tells the row apart from the tab of the same name.
    kind: &'static str,
    click: Action,
    assembly: Option<&'a AssemblyDoc>,
}

impl Viewer<'_> {
    /// The folder with every open assembly and harness library; nothing while none is open.
    pub(crate) fn free_documents(&mut self, ui: &mut egui::Ui) {
        if self.assembly_docs.is_empty() && self.harness_docs.is_empty() {
            return;
        }
        if self.project.is_some() {
            ui.separator();
        }
        let mut rows: Vec<Row> = Vec::new();
        for (key, d) in self.assembly_docs.iter() {
            rows.push(Row {
                tab: Tab::Assembly(key.clone()),
                path: &d.path,
                dirty: d.is_dirty(),
                kind: "assembly",
                click: Action::AssemblyProjects(ProjectsClick {
                    key: key.clone(),
                    board: None,
                }),
                assembly: Some(d),
            });
        }
        for (key, d) in self.harness_docs.iter() {
            rows.push(Row {
                tab: Tab::HarnessLib(key.clone()),
                path: &d.path,
                dirty: d.is_dirty(),
                kind: "harness library",
                click: Action::ShowHarness(key.clone()),
                assembly: None,
            });
        }
        let names: Vec<String> = rows.iter().map(|r| r.tab.title().to_string()).collect();
        let mut actions = Vec::new();
        let folder = egui::CollapsingHeader::new(FOLDER)
            .default_open(true)
            .show(ui, |ui| {
                for row in rows {
                    let twice = names.iter().filter(|n| *n == row.tab.title()).count() > 1;
                    draw_row(ui, row, twice, &mut actions);
                }
            });
        self.actions.append(&mut actions);
        self.folder_menu(&folder.header_response, FOLDER, is_free);
    }

    /// Right-click on a folder of the panel › Close All: its open documents, whether the folder is unfolded or not.
    pub(crate) fn folder_menu(
        &mut self,
        header: &egui::Response,
        folder: &str,
        member: impl Fn(&Tab) -> bool,
    ) {
        header.context_menu(|ui| {
            let open: Vec<Tab> = self
                .closable
                .iter()
                .filter(|t| member(t))
                .cloned()
                .collect();
            if ui
                .add_enabled(!open.is_empty(), egui::Button::new("Close All"))
                .on_hover_text(format!("Close every open document of {folder}"))
                .on_disabled_hover_text(format!("No document of {folder} is open"))
                .clicked()
            {
                self.actions.push(Action::Close(CloseScope::Tabs(open)));
                ui.close();
            }
        });
    }
}

/// `<name>` (`*` while modified), its folder beside it when another row has the same name (`twice`), and the boards
/// of an assembly below (spec §7b.8: read-only rows, red when the board project or document is missing).
fn draw_row(ui: &mut egui::Ui, row: Row, twice: bool, actions: &mut Vec<Action>) {
    let name = row.tab.title();
    let mut shown = name.to_string();
    if row.dirty {
        shown.push_str(" *");
    }
    let folder = row.path.parent().and_then(Path::file_name);
    let r = ui
        .horizontal(|ui| {
            let r = ui.selectable_label(false, egui::RichText::new(shown).strong());
            if let (true, Some(f)) = (twice, folder) {
                ui.weak(f.to_string_lossy());
            }
            r
        })
        .inner;
    let acc = format!("{name} {}", row.kind);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &acc));
    let r = r.on_hover_text(row.path.display().to_string());
    r.context_menu(|ui| {
        if ui.button(format!("Close {name}")).clicked() {
            actions.push(Action::Close(CloseScope::Tabs(vec![row.tab.clone()])));
            ui.close();
        }
    });
    if r.clicked() {
        actions.push(row.click);
    }
    if let (Some(d), Tab::Assembly(key)) = (row.assembly, &row.tab) {
        ui.indent(("assembly_boards_of", key), |ui| {
            board_rows(ui, key, d, actions)
        });
    }
}

fn board_rows(ui: &mut egui::Ui, key: &str, d: &AssemblyDoc, actions: &mut Vec<Action>) {
    let rows = d.rows();
    if rows.is_empty() {
        ui.weak("(no boards)");
    }
    for id in rows {
        let Some(b) = d.assembly().board(id) else {
            continue;
        };
        let st = d.status(id);
        let mut text = egui::RichText::new(projects_row(&b.designator, &b.project, &b.board));
        if !st.is_ok() {
            text = text.color(ui.visuals().error_fg_color);
        }
        let full = clean_path(&d.project_path(&b.project));
        let hover = if st.is_ok() {
            format!(
                "{} › {}\nDouble-click to open the project",
                full.display(),
                b.board
            )
        } else {
            format!("{}\n{}", st.text(), full.display())
        };
        let row = ui
            .selectable_label(d.selected == Some(id), text)
            .on_hover_text(hover);
        let open = || {
            let c = crate::assembly_doc::MenuCmd::OpenBoard(id);
            Action::AssemblyMenu(key.to_string(), c)
        };
        if row.double_clicked() {
            actions.push(open());
        }
        row.context_menu(|ui| {
            let c = crate::assembly_cmds::AsmCmd::OpenBoard;
            if ui.button(c.label()).on_hover_text(c.hover()).clicked() {
                actions.push(open());
                ui.close();
            }
        });
        if row.clicked() && !row.double_clicked() {
            actions.push(Action::AssemblyProjects(ProjectsClick {
                key: key.to_string(),
                board: Some(id),
            }));
        }
    }
}
