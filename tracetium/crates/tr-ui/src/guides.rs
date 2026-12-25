//! The light bulb of the menu bar and Help › Quick Guides…: one window with short "where is what" guides, grouped by the
//! stage of the work. It is part of the program (no network) and stays beside the document while a guide is followed.
//! Every menu path is data ([`Step::menu`]) and `tests/app/guides.rs` looks each of them up in the real menus, so a
//! renamed command cannot leave a wrong guide behind.
use crate::{icons, theme};

/// Window title (also the accessible name the tests look for).
pub const TITLE: &str = "Quick Guides";

/// Help menu item that opens the window.
pub const MENU_LABEL: &str = "Quick Guides…";

/// Start page button that opens the window (unlike the menu label, so a menu entry is never found twice).
pub const START_LABEL: &str = "Show Me Where Things Are…";

/// Accessible name of the light bulb in the menu bar.
pub const BULB_LABEL: &str = "Light bulb: quick guides";

/// The guides on the web: the ONE place that holds the address. `None` until the site is public; an address here adds
/// a button that copies it (the program opens no web pages itself).
pub const WEB_ADDRESS: Option<&str> = None;

/// What has to be in front for the menu items of a guide to be enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    Nothing,
    Project,
    Sheet,
    Board,
    /// The menus of the guide work on an assembly. Its first step makes one or says to open one, so there is no note.
    Assembly,
}

impl Needs {
    fn note(self) -> Option<&'static str> {
        match self {
            Needs::Nothing | Needs::Assembly => None,
            Needs::Project => Some("Open a project first."),
            Needs::Sheet => Some("Open a schematic sheet first: double-click it in Projects."),
            Needs::Board => Some("Open a board first: double-click it in Projects."),
        }
    }
}

/// A command a guide can start by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideAction {
    OpenProject,
    NewProject,
    NewAssembly,
    AssistantGuide,
}

impl GuideAction {
    /// Button text (no menu item and no Start page button has the same one).
    pub fn label(self) -> &'static str {
        match self {
            GuideAction::OpenProject => "Choose a Project to Open…",
            GuideAction::NewProject => "Start a New Project…",
            GuideAction::NewAssembly => "Start a New Assembly…",
            GuideAction::AssistantGuide => "Show the Assistant Setup…",
        }
    }
}

/// One step: a sentence and the menu path it talks about (empty: no menu). The path holds the labels of the real menu
/// items; after two spaces such a label names its shortcut. The last label may be the beginning of the real one
/// (Update PCB Document is followed by the file name).
#[derive(Debug, Clone, Copy)]
pub struct Step {
    pub text: &'static str,
    pub menu: &'static [&'static str],
}

#[derive(Debug, Clone, Copy)]
pub struct Guide {
    pub title: &'static str,
    pub needs: Needs,
    pub steps: &'static [Step],
    pub action: Option<GuideAction>,
}

pub struct Group {
    pub title: &'static str,
    pub guides: &'static [Guide],
}

const fn s(text: &'static str, menu: &'static [&'static str]) -> Step {
    Step { text, menu }
}

const fn g(title: &'static str, needs: Needs, steps: &'static [Step]) -> Guide {
    Guide {
        title,
        needs,
        steps,
        action: None,
    }
}

const fn with(guide: Guide, action: GuideAction) -> Guide {
    Guide {
        action: Some(action),
        ..guide
    }
}

pub const GROUPS: &[Group] = &[
    Group {
        title: "First steps",
        guides: &[
            with(
                g(
                    "Open a project",
                    Needs::Nothing,
                    &[
                        s(
                            "Choose a project file (.PrjPcb or .kicad_pro).",
                            &["File", "Open Project…"],
                        ),
                        s(
                            "Double-click a sheet or a board in the Projects panel to open it.",
                            &[],
                        ),
                        s("The Start page lists the projects you used last.", &["View", "Home"]),
                    ],
                ),
                GuideAction::OpenProject,
            ),
            with(
                g(
                    "Create a project",
                    Needs::Nothing,
                    &[
                        s("Name the project and choose its folder.", &["File", "New", "Project…"]),
                        s(
                            "Add a schematic sheet, a board or a library: right-click the project in the Projects \
                             panel and choose Add New to Project.",
                            &[],
                        ),
                    ],
                ),
                GuideAction::NewProject,
            ),
            g(
                "Find a command, a part or a net",
                Needs::Nothing,
                &[s(
                    "Press Ctrl+Shift+P, or click the search field at the top right, and type a part of the name.",
                    &[],
                )],
            ),
            g(
                "Bring back a closed panel",
                Needs::Nothing,
                &[
                    s("The project tree:", &["View", "Panels › Projects"]),
                    s("The values of the selected object:", &["View", "Panels › Properties"]),
                    s("Results, warnings and errors:", &["View", "Panels › Messages"]),
                    s("Everything back in its first place:", &["View", "Reset Layout"]),
                ],
            ),
        ],
    },
    Group {
        title: "Schematic",
        guides: &[
            g(
                "Place parts and connect them",
                Needs::Sheet,
                &[
                    s("Pick a part from a library and click where it goes.", &["Place", "Part…  P, P"]),
                    s("Draw wires from pin to pin.", &["Place", "Wire  P, W"]),
                    s("Give a wire a net name.", &["Place", "Net Label  P, N"]),
                    s("Place a supply or ground symbol.", &["Place", "Power Port  P, O"]),
                    s("Esc ends a command.", &[]),
                ],
            ),
            g(
                "Number the parts",
                Needs::Sheet,
                &[s(
                    "Gives R?, C? and the others their numbers.",
                    &["Tools", "Annotation", "Annotate Schematics…"],
                )],
            ),
            g(
                "Check the schematic",
                Needs::Sheet,
                &[s(
                    "The findings are listed in the Messages panel.",
                    &["Project", "Validate PCB Project"],
                )],
            ),
        ],
    },
    Group {
        title: "Board",
        guides: &[
            g(
                "Bring the schematic to the board",
                Needs::Board,
                &[
                    s(
                        "Lists what differs between the schematics and the board.",
                        &["Design", "Update PCB Document"],
                    ),
                    s("In that window press Validate Changes, then Execute Changes.", &[]),
                ],
            ),
            g(
                "Set the board shape, layers and rules",
                Needs::Board,
                &[
                    s(
                        "Click the corners of the board outline.",
                        &["Design", "Board Shape", "Redefine Board Shape  D, S, R"],
                    ),
                    s("Copper and insulation layers:", &["Design", "Layer Stack Manager…"]),
                    s("Clearances, widths and the other design rules:", &["Design", "Rules…"]),
                ],
            ),
            g(
                "Route tracks and pour copper",
                Needs::Board,
                &[
                    s("Click a pad and lead the track.", &["Place", "Interactive Routing  Ctrl+W"]),
                    s(
                        "Click the corners of a copper area.",
                        &["Place", "Polygon Pour  P, G"],
                    ),
                    s(
                        "Pour all copper areas again after a change.",
                        &["Tools", "Polygon Pours", "Repour All"],
                    ),
                ],
            ),
            g(
                "Look at the board and measure",
                Needs::Board,
                &[
                    s("The board in 3D:", &["View", "3D Layout Mode  3"]),
                    s("Back to the flat view:", &["View", "2D Layout Mode  2"]),
                    s("Which layers are shown and in which colours:", &["View", "View Configuration…  L"]),
                    s("The distance between two points:", &["Reports", "Measure Distance  Ctrl+M"]),
                ],
            ),
        ],
    },
    Group {
        title: "Check and produce",
        guides: &[
            g(
                "Check the board",
                Needs::Board,
                &[
                    s(
                        "Checks the design rules. Violations are marked on the board and listed in Messages.",
                        &["Tools", "Design Rule Check…"],
                    ),
                    s(
                        "Checks whether a PCB maker's process can build the board.",
                        &["Tools", "DFM Check…"],
                    ),
                ],
            ),
            g(
                "Make the production files",
                Needs::Board,
                &[
                    s(
                        "Gerber and drill files:",
                        &["File", "Fabrication Outputs", "Gerber Files + NC Drill"],
                    ),
                    s(
                        "Positions of the parts:",
                        &["File", "Assembly Outputs", "Pick and Place File"],
                    ),
                    s("The list of parts to buy:", &["Reports", "Bill of Materials"]),
                    s(
                        "All of it in one package for a PCB maker:",
                        &["File", "Fabrication Outputs", "Order PCB…"],
                    ),
                ],
            ),
            g(
                "Print the design to PDF",
                Needs::Project,
                &[s("Every sheet and the board in one PDF file.", &["File", "Smart PDF…"])],
            ),
        ],
    },
    Group {
        title: "More",
        guides: &[
            with(
                g(
                    "Connect several boards",
                    Needs::Assembly,
                    &[
                        s(
                            "Create an assembly. It holds the boards of several projects and the connections between \
                             them.",
                            &["File", "New", "Multi-board Assembly…"],
                        ),
                        s(
                            "Add the project of each board, one after another. Board projects are only read.",
                            &["Assembly", "Add Board Project…"],
                        ),
                        s(
                            "Choose the connectors of the boards. The likely ones are ticked and each says why; \
                             correct the ticks and press Import. Show all components also \
                             offers a motor or a battery.",
                            &["Assembly", "Import Connectors…"],
                        ),
                        s(
                            "Join the connectors: in the block view drag one onto the other. Or select both in the \
                             Connectors table (Ctrl+click the second one).",
                            &["Assembly", "Connect Direct"],
                        ),
                        s(
                            "Click the connection to see its pin map. Pins with the same number are joined at first; \
                             a list in the column Pin B changes a pair.",
                            &[],
                        ),
                        s(
                            "Check the connectors, the pins and the joined nets. A double-click on a line in Messages \
                             shows the place.",
                            &["Assembly", "Check Assembly"],
                        ),
                        s(
                            "Choose Show: 3D above the document to see the boards in space. Select a board: this \
                             command puts it where its connectors plug into the board it is connected to.",
                            &["Assembly", "Put on Connected Board"],
                        ),
                        s(
                            "Correct the distance in Z, or set the whole placement of a board joined by a cable. It \
                             stops in front of another board, and the line under the view names everything that \
                             collides.",
                            &["Assembly", "Board Placement…"],
                        ),
                        s(
                            "To change a board, select it and open its project; after saving it, Reload Boards \
                             brings the change into the assembly.",
                            &["Assembly", "Open Board Project"],
                        ),
                    ],
                ),
                GuideAction::NewAssembly,
            ),
            g(
                "Look at an assembly",
                Needs::Assembly,
                &[
                    s("Click the tab of an open assembly. The keys are the ones of a board.", &[]),
                    s("The boards as blocks, their connections as lines:", &["View", "Block View  2"]),
                    s("The boards placed in space:", &["View", "3D  3"]),
                ],
            ),
                g(
                    "Keep a mechanical CAD up to date",
                    Needs::Assembly,
                    &[
                        s(
                            "Write the STEP file of the assembly. A single board has STEP 3D… in the same menu.",
                            &["File", "Export", "Assembly STEP"],
                        ),
                        s(
                            "Switch this on: every save of the assembly or of one of its boards writes the file again.",
                            &["File", "Export", crate::step_live::LABEL],
                        ),
                        s(
                            "In the mechanical CAD insert the file with a link and draw the mechanics around it. In \
                             SolidCraft that is Insert › Insert STEP; Insert › Update Links brings a change in, and \
                             what you drew stays.",
                            &[],
                        ),
                    ],
                ),
            with(
                g(
                    "Let an AI assistant work in Tracetium",
                    Needs::Nothing,
                    &[s(
                        "Shows the setup texts, ready to copy.",
                        &["Help", crate::mcp_guide::MENU_LABEL],
                    )],
                ),
                GuideAction::AssistantGuide,
            ),
        ],
    },
];

/// The window's state.
#[derive(Debug, Default)]
pub struct Guides {
    pub open: bool,
    search: String,
}

/// A menu path as it is shown: `Place › Wire (P, W)`.
pub fn shown_path(menu: &[&str]) -> String {
    let mut out = String::new();
    for (i, item) in menu.iter().enumerate() {
        if i > 0 {
            out.push_str(" › ");
        }
        match item.split_once("  ") {
            Some((name, key)) => out.push_str(&format!("{name} ({key})")),
            None => out.push_str(item),
        }
    }
    out
}

impl Guide {
    /// Every word of `query` (lower case) is in the title, a sentence or a menu path.
    fn matches(&self, query: &str) -> bool {
        let mut text = self.title.to_lowercase();
        for st in self.steps {
            text.push(' ');
            text.push_str(&st.text.to_lowercase());
            text.push(' ');
            text.push_str(&shown_path(st.menu).to_lowercase());
        }
        query.split_whitespace().all(|w| text.contains(w))
    }
}

/// The light bulb button.
pub(crate) fn bulb(ui: &mut egui::Ui) -> egui::Response {
    let r = ui
        .add(egui::Button::new("").min_size(egui::vec2(26.0, 0.0)))
        .on_hover_text("Quick guides: where is what");
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, BULB_LABEL));
    let at = egui::Rect::from_center_size(r.rect.center(), egui::vec2(16.0, 16.0));
    let color = theme::palette(ui.ctx()).wrn;
    icons::paint(ui.painter(), at, "bulb", color);
    r
}

fn guide_body(ui: &mut egui::Ui, guide: &Guide) -> Option<GuideAction> {
    let weak = ui.visuals().weak_text_color();
    if let Some(note) = guide.needs.note() {
        ui.colored_label(weak, note);
    }
    for (i, st) in guide.steps.iter().enumerate() {
        if guide.steps.len() > 1 {
            ui.label(format!("{}. {}", i + 1, st.text));
        } else {
            ui.label(st.text);
        }
        if !st.menu.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                ui.strong(shown_path(st.menu));
            });
        }
    }
    let action = guide.action?;
    ui.add_space(2.0);
    ui.button(action.label()).clicked().then_some(action)
}

/// The guides window; × or Esc closes it. Returns the command of a pressed button.
pub(crate) fn window(ctx: &egui::Context, st: &mut Guides) -> Option<GuideAction> {
    if !st.open {
        return None;
    }
    let mut open = true;
    let mut action = None;
    let search = &mut st.search;
    let dlg = crate::dialog_window(ctx, TITLE)
        .open(&mut open)
        .collapsible(false)
        .default_size([460.0, 560.0])
        .show(ctx, |ui| {
            let r = ui.add(
                egui::TextEdit::singleline(search)
                    .hint_text("Search the guides")
                    .desired_width(f32::INFINITY),
            );
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Search the guides")
            });
            let query = search.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let mut any = false;
                    for group in GROUPS {
                        let hits: Vec<&Guide> =
                            group.guides.iter().filter(|g| g.matches(&query)).collect();
                        if hits.is_empty() {
                            continue;
                        }
                        any = true;
                        ui.add_space(8.0);
                        ui.strong(group.title);
                        for guide in hits {
                            // a search shows what it found; without one the user folds and unfolds
                            let force = (!query.is_empty()).then_some(true);
                            let body = egui::CollapsingHeader::new(guide.title)
                                .open(force)
                                .show(ui, |ui| guide_body(ui, guide))
                                .body_returned;
                            action = action.or(body.flatten());
                        }
                    }
                    if !any {
                        ui.add_space(8.0);
                        ui.label("No guide has these words.");
                        if ui.button("Show All Guides").clicked() {
                            search.clear();
                        }
                    }
                    if let Some(address) = WEB_ADDRESS {
                        ui.add_space(8.0);
                        ui.separator();
                        if ui
                            .button("Copy the Web Address")
                            .on_hover_text(address)
                            .clicked()
                        {
                            ui.ctx().copy_text(address.to_string());
                        }
                    }
                });
        });
    crate::esc_closes(ctx, &dlg, &mut open);
    st.open = open;
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_shown_with_its_shortcut_in_brackets() {
        assert_eq!(shown_path(&["Place", "Wire  P, W"]), "Place › Wire (P, W)");
        assert_eq!(
            shown_path(&["File", "Open Project…"]),
            "File › Open Project…"
        );
    }

    #[test]
    fn the_search_takes_every_word_from_titles_sentences_and_paths() {
        let found = |q: &str| -> Vec<&str> {
            let all = GROUPS.iter().flat_map(|g| g.guides);
            all.filter(|g| g.matches(q)).map(|g| g.title).collect()
        };
        assert_eq!(found("gerber"), ["Make the production files"]);
        assert_eq!(found("wire net"), ["Place parts and connect them"]);
        assert!(found("gerber wire").is_empty());
    }

    #[test]
    fn titles_and_button_texts_are_unique() {
        let all: Vec<&Guide> = GROUPS.iter().flat_map(|g| g.guides).collect();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a.title, b.title);
                assert!(a.action.is_none() || a.action != b.action);
            }
        }
    }
}
