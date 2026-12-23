//! The Create Project window (QUEUE Q-011, Q-028, Q-294; Q-353 step 3 D4: Template, Open Folder / Create Templates
//! Folder, Description). A module of its own for the G23 size ceiling of lib.rs.
use crate::newproject::{NewProject, ProjectType};
use crate::newproject_template as tmpl;
use crate::{choose_folder_window, dialog_window, esc_closes, TracetiumApp};
use std::path::{Path, PathBuf};

/// The first Template entry: a new empty project.
pub const EMPTY: &str = "<Empty>";

/// What the Template row asked for in this frame.
enum TemplateAct {
    None,
    Open(PathBuf),
    Create(PathBuf),
}

/// Template row of the grid: the list (PCB only) and Open Folder, or Create Templates Folder while the folder is
/// missing (Q-353-p2-3: the empty state has the action that fills it).
fn template_row(ui: &mut egui::Ui, np: &mut NewProject, tdir: Option<&Path>) -> TemplateAct {
    let pcb = np.kind == ProjectType::Pcb;
    let mut act = TemplateAct::None;
    ui.label("Template");
    ui.horizontal(|ui| {
        let (items, skipped, exists) = match &np.templates {
            Some(l) => (l.items.clone(), l.skipped, l.exists),
            None => (Vec::new(), 0, false),
        };
        let hover = match tdir {
            None => "There is no Documents folder – templates are not available".to_string(),
            Some(d) if skipped > 0 => format!(
                "Copy a project folder into {} to use it as a template\n{skipped} folders skipped: no or several .PrjPcb",
                d.display()
            ),
            Some(d) => format!(
                "Copy a project folder into {} to use it as a template",
                d.display()
            ),
        };
        let shown = match (&np.template, pcb) {
            (Some(t), true) => t.name.clone(),
            _ => EMPTY.to_string(),
        };
        let r = ui
            .add_enabled_ui(pcb && tdir.is_some(), |ui| {
                egui::ComboBox::from_id_salt("new_project_template")
                    .selected_text(shown)
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        // Picking an entry closes the list also for a keyboard / screen-reader pick (no pointer
                        // click); an open list would cover the Project Name field below.
                        if ui.selectable_value(&mut np.template, None, EMPTY).clicked() {
                            ui.close();
                        }
                        for (t, h) in &items {
                            if ui
                                .selectable_value(&mut np.template, Some(t.clone()), &t.name)
                                .on_hover_text(h)
                                .clicked()
                            {
                                ui.close();
                            }
                        }
                    })
            })
            .inner;
        if r.response.clicked() {
            // the folder may have changed since the window opened
            np.templates = None;
        }
        let why_off = if pcb {
            hover.clone()
        } else {
            "Templates are for PCB projects".to_string()
        };
        r.response.on_hover_text(hover).on_disabled_hover_text(why_off);
        let Some(d) = tdir else {
            return;
        };
        let off = "Templates are for PCB projects";
        if exists {
            if ui
                .add_enabled(pcb, egui::Button::new("Open Folder"))
                .on_hover_text(format!(
                    "Open {} – copy a project folder into it to add a template",
                    d.display()
                ))
                .on_disabled_hover_text(off)
                .clicked()
            {
                act = TemplateAct::Open(d.to_path_buf());
            }
        } else if ui
            .add_enabled(pcb, egui::Button::new("Create Templates Folder"))
            .on_hover_text(format!(
                "{} does not exist – create it and open it, then copy a project folder into it",
                d.display()
            ))
            .on_disabled_hover_text(off)
            .clicked()
        {
            act = TemplateAct::Create(d.to_path_buf());
        }
    });
    ui.end_row();
    act
}

impl TracetiumApp {
    /// The Messages line of opening `dir` in the file manager (the opener hook of the binary).
    pub(crate) fn open_folder_message(&self, dir: &Path) -> String {
        match self.folder_opener {
            Some(open) => match open(dir) {
                Ok(()) => format!("Open folder: {}", dir.display()),
                Err(e) => format!("Cannot open the folder {}: {e}", dir.display()),
            },
            None => format!(
                "Cannot open the folder {}: no file manager hook in this window",
                dir.display()
            ),
        }
    }

    pub(crate) fn new_project_window(&mut self, ui: &mut egui::Ui) {
        let tdir = self.templates_dir.clone();
        let Some(np) = self.new_project.as_mut() else {
            return;
        };
        if np.templates.is_none() {
            np.templates = tdir.as_deref().map(tmpl::template_list);
        }
        let mut open = true;
        let mut create = false;
        let mut cancel = false;
        let mut browse = false;
        let mut act = TemplateAct::None;
        let noun = np.noun();
        let dlg = dialog_window(ui.ctx(), np.title())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                // Q-294: File › New › Multi-board Assembly… – no type row (the kind cannot turn into PCB)
                if np.locked {
                    ui.label(format!(
                        "Multi-board assembly (.{}): boards of several projects and the connections between them",
                        np.kind.extension()
                    ));
                } else {
                    ui.strong("Project Type");
                    ui.horizontal(|ui| {
                        for t in ProjectType::ALL {
                            let r = ui.add_enabled(
                                t.available(),
                                egui::Button::selectable(np.kind == t, t.label()),
                            );
                            let r = if t.available() {
                                r.on_hover_text(format!("{} project (.{})", t.label(), t.extension()))
                            } else {
                                r.on_disabled_hover_text(format!(
                                    "{} projects cannot be created in this version",
                                    t.label()
                                ))
                            };
                            if r.clicked() {
                                np.kind = t;
                                if t != ProjectType::Pcb {
                                    np.template = None;
                                }
                            }
                        }
                    });
                }
                ui.separator();
                let mut enter = false;
                let pcb = np.kind == ProjectType::Pcb;
                egui::Grid::new("new_project_grid")
                    .num_columns(2)
                    .show(ui, |ui| {
                        act = template_row(ui, np, tdir.as_deref());
                        ui.label(format!("{noun} Name"));
                        let r =
                            ui.add(egui::TextEdit::singleline(&mut np.name).desired_width(360.0));
                        enter |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.end_row();
                        // Q-353 D3 b / D4: one line, PCB projects only, kept for this session (no known file key)
                        ui.label("Description");
                        ui.horizontal(|ui| {
                            let r = ui
                                .add_enabled(
                                    pcb,
                                    egui::TextEdit::singleline(&mut np.description)
                                        .char_limit(255)
                                        .desired_width(240.0)
                                        .hint_text("optional"),
                                )
                                .on_hover_text(
                                    "Kept on the opened project for this session only – the project file has no known place for it yet",
                                )
                                .on_disabled_hover_text(
                                    "An assembly file has no description – PCB projects only",
                                );
                            enter |=
                                r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if pcb {
                                ui.weak("this session only – not saved yet");
                            }
                        });
                        ui.end_row();
                        ui.label("Location");
                        ui.horizontal(|ui| {
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut np.location)
                                    .desired_width(360.0)
                                    .hint_text("folder"),
                            );
                            enter |=
                                r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            // Q-028: the system folder dialog, else the app's own Choose Folder window
                            if ui
                                .add_enabled(np.browse.is_none(), egui::Button::new("Browse…"))
                                .on_hover_text(format!(
                                    "Choose the folder of the new {}",
                                    noun.to_lowercase()
                                ))
                                .clicked()
                            {
                                browse = true;
                            }
                        });
                        ui.end_row();
                    });
                ui.checkbox(
                    &mut np.make_folder,
                    format!("Create {} folder", noun.to_lowercase()),
                )
                .on_hover_text(format!(
                    "Put the {} in a new folder named after it inside the location",
                    noun.to_lowercase()
                ));
                let problem = np.problem();
                match (&problem, np.target()) {
                    (None, Some(t)) => {
                        ui.label(format!("{noun} file: {}", t.display()));
                    }
                    (Some(p), _) => {
                        ui.colored_label(ui.visuals().warn_fg_color, p);
                    }
                    _ => {}
                }
                if let Some(e) = &np.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                ui.horizontal(|ui| {
                    let r = ui.add_enabled(problem.is_none(), egui::Button::new("Create"));
                    let r = match &problem {
                        Some(p) => r.on_disabled_hover_text(p),
                        None => r,
                    };
                    if r.clicked() {
                        create = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
                if enter && problem.is_none() {
                    create = true;
                }
            });
        // Q-028: the app's own Choose Folder window (no system folder dialog); Esc closes it before Create Project
        let mut chosen: Option<PathBuf> = None;
        if let Some(b) = np.browse.as_mut() {
            if let Some(r) = choose_folder_window(ui.ctx(), "new_project_choose_folder", b) {
                chosen = r;
                np.browse = None;
            }
        }
        if let Some(dir) = chosen {
            np.location = dir.to_string_lossy().to_string();
        }
        esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || cancel {
            self.new_project = None;
            return;
        }
        self.template_act(act);
        if browse {
            self.browse_new_project_location();
        }
        if create {
            if let Err(e) = self.create_new_project() {
                self.messages.push(e);
            }
        }
    }

    /// Open Folder / Create Templates Folder of the Template row; the list is read again afterwards.
    fn template_act(&mut self, act: TemplateAct) {
        let dir = match act {
            TemplateAct::None => return,
            TemplateAct::Open(d) => d,
            TemplateAct::Create(d) => {
                if let Err(e) = std::fs::create_dir_all(&d) {
                    let e = crate::open_input::readable_io_error(&e, &d);
                    self.messages
                        .push(format!("The templates folder cannot be created: {e}"));
                    return;
                }
                self.messages
                    .push(format!("Created the templates folder {}", d.display()));
                d
            }
        };
        let line = self.open_folder_message(&dir);
        self.messages.push(line);
        if let Some(np) = self.new_project.as_mut() {
            np.templates = None;
        }
    }
}
