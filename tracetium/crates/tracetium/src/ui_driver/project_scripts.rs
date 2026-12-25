//! The ui-scripts of File › New › Project… (QUEUE Q-011 `newproj`, Q-353 `newtmpl`); a module of its own for the G23
//! size ceiling of ui_driver.rs, G22 module split.
use super::*;

fn k(path: &str, s: Step) -> (String, Step) {
    (c(path), s)
}

fn ctrl_a() -> (String, Step) {
    k(
        "Ctrl+A selects the field",
        Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
    )
}

/// QUEUE Q-011 (P-env-0006 / P-env-0097): File › New › Project… – the Create Project window; name "con" is refused
/// (reserved, Create disabled), Alpha in the sample folder with "Create project folder" → Alpha/Alpha.PrjPcb is
/// written and opened (Projects panel + Messages); the second time the location is remembered and the same name is
/// refused (already exists, Create disabled); Esc closes the window (install_test checks Alpha/Alpha.PrjPcb and
/// new_project_location.txt)
pub(super) fn new_proj(arg: &str) -> Option<Vec<(String, Step)>> {
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_string_lossy().to_string())
        .unwrap_or_default();
    let open_dialog = || {
        vec![
            k("File", Step::Click(c("File"))),
            k("File › New", Step::ClickContains(c("New"))),
            k("File › New › Project…", Step::Click(c("Project…"))),
            k(
                "Create Project window",
                Step::WaitLabel(c("Create Project"), 1),
            ),
            k("Project Type PCB", Step::WaitLabel(c("PCB"), 1)),
            k(
                // Q-215 ph2: a multi-board project (an assembly of our format) can be created
                "Multi-board listed, enabled",
                Step::WaitEnabled(c("Multi-board"), true),
            ),
            k(
                "Harness listed, disabled",
                Step::WaitEnabled(c("Harness"), false),
            ),
        ]
    };
    let name_field = |old: &str, new: &str| {
        vec![
            k(
                &format!("Project Name field ({old})"),
                Step::ClickField(c(old)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            ctrl_a(),
            k(&format!("type {new}"), Step::Type(c(new))),
            k(
                &format!("Project Name shows {new}"),
                Step::WaitLabel(c(new), 1),
            ),
        ]
    };
    let mut v = open_dialog();
    // Q-162 (D-079): nothing remembered yet → the location is the application's projects folder
    // <Documents>/Tracetium/Projects (the same folder the MCP tool create_project uses)
    let projects = tr_ui::newproject::app_projects_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    v.push(k(
        &format!("Q-162: the default location is the projects folder {projects}"),
        Step::WaitLabel(projects.clone(), 1),
    ));
    v.extend(name_field("PCB_Project", "con"));
    v.extend([
        k(
            "con is refused",
            Step::WaitContains(c("con is a reserved name")),
        ),
        k("Create disabled", Step::WaitEnabled(c("Create"), false)),
    ]);
    v.extend(name_field("con", "Alpha"));
    v.extend([
        k("Location field", Step::ClickFieldRightOf(c("Location"))),
        k("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        k("type the sample folder", Step::Type(dir.clone())),
        k(
            "Create project folder is on",
            Step::WaitLabel(c("Create project folder"), 1),
        ),
        k("target shown", Step::WaitPrefix(c("Project file: "))),
        k("Create enabled", Step::WaitEnabled(c("Create"), true)),
        k("Create", Step::Click(c("Create"))),
        k("window closed", Step::WaitGone(c("Create Project"))),
        k(
            "Projects panel shows Alpha.PrjPcb",
            Step::WaitLabel(c("Alpha.PrjPcb"), 1),
        ),
        k(
            "Messages: Created project",
            Step::WaitPrefix(c("Created project ")),
        ),
    ]);
    v.extend(open_dialog());
    v.push(k("location remembered", Step::WaitLabel(dir.clone(), 1)));
    v.extend(name_field("PCB_Project", "Alpha"));
    v.extend([
        k("Alpha is refused", Step::WaitContains(c("already exists"))),
        k("Create disabled", Step::WaitEnabled(c("Create"), false)),
        k(
            "checkbox Create project folder (focus leaves the field)",
            Step::Click(c("Create project folder")),
        ),
        k("Create project folder off", Step::Frames(3)),
        k(
            "Esc closes the window",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("window closed", Step::WaitGone(c("Create Project"))),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// Type `text` into the field found by `find` (select all first).
fn fill(what: &str, find: Step, text: &str) -> Vec<(String, Step)> {
    vec![
        k(what, find),
        k("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        k(&format!("type {text}"), Step::Type(text.to_string())),
    ]
}

fn open_dialog() -> Vec<(String, Step)> {
    vec![
        k("File", Step::Click(c("File"))),
        k("File › New", Step::ClickContains(c("New"))),
        k("File › New › Project…", Step::Click(c("Project…"))),
        k(
            "Create Project window",
            Step::WaitLabel(c("Create Project"), 1),
        ),
    ]
}

/// QUEUE Q-353 step 3 (D4, Q-353-p2-3): templates under the sandboxed Documents folder (install_steps.json
/// `documents_dir`). The Templates folder is missing at start: File › New › Project… › Create Templates Folder creates
/// it (Messages) and Open Folder takes its place; a project Starter is created INTO it by the app (Location = the
/// templates folder, Project › Add New to Project › Schematic, saved) – the template is app-made, never a corpus
/// file. File › New › Project… again: Template lists Starter, chosen (Multi-board: kittest new_project_template);
/// name Gamma, Description "first board", Location the sample folder, Create → Gamma/
/// Gamma.PrjPcb with Sheet1.SchDoc copied, opened (Projects panel lists it, Messages name the template); screenshot
/// newtmpl.png. install_test checks Gamma.PrjPcb ([Design], OutputPath=Project Outputs for Gamma, the sheet listed),
/// Gamma/Sheet1.SchDoc and that "first board" is in no file (session only, D3 b).
pub(super) fn new_tmpl(arg: &str) -> Option<Vec<(String, Step)>> {
    let sample = std::path::absolute(arg).ok()?.parent()?.to_path_buf();
    let shot = sample.parent()?.join("newtmpl.png").display().to_string();
    let tdir = tr_ui::newproject_template::app_templates_dir()?
        .display()
        .to_string();
    let sheet = c("Sheet1.SchDoc");
    let mut v = open_dialog();
    v.extend([
        k(
            "Template: the folder is missing – Create Templates Folder enabled",
            Step::WaitEnabled(c("Create Templates Folder"), true),
        ),
        k(
            "Create Templates Folder",
            Step::Click(c("Create Templates Folder")),
        ),
        k(
            "Messages: Created the templates folder",
            Step::WaitPrefix(c("Created the templates folder ")),
        ),
        k(
            "Open Folder takes its place",
            Step::WaitEnabled(c("Open Folder"), true),
        ),
    ]);
    v.extend(fill(
        "Project Name field",
        Step::ClickField(c("PCB_Project")),
        "Starter",
    ));
    v.extend(fill(
        "Location field",
        Step::ClickFieldRightOf(c("Location")),
        &tdir,
    ));
    v.extend([
        k("target shown", Step::WaitPrefix(c("Project file: "))),
        k("Create enabled", Step::WaitEnabled(c("Create"), true)),
        k("Create (the template project)", Step::Click(c("Create"))),
        k("window closed", Step::WaitGone(c("Create Project"))),
        k(
            "Projects panel shows Starter.PrjPcb",
            Step::WaitLabel(c("Starter.PrjPcb"), 1),
        ),
        k("Project menu", Step::Click(c("Project"))),
        k(
            "Project › Add New to Project",
            Step::ClickContains(c("Add New to Project")),
        ),
        k(
            "Add New to Project › Schematic",
            Step::Click(c("Schematic")),
        ),
        k("Sheet1.SchDoc tab open", Step::WaitTab(sheet.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "pointer on the sheet",
            Step::HoverWorld(sheet.clone(), 6000.0, 1000.0),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::COMMAND)),
        k(
            "first save asks for the name (Save As)",
            Step::WaitLabel(c("Save As"), 1),
        ),
        k(
            "Enter saves under the default name",
            Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
        ),
        k(
            "Projects: Sheet1.SchDoc saved",
            Step::WaitGone(c("Sheet1.SchDoc (not saved)")),
        ),
    ]);
    v.extend(open_dialog());
    v.extend([
        k("Template shows <Empty>", Step::WaitLabel(c("<Empty>"), 1)),
        k("open the Template list", Step::Click(c("<Empty>"))),
        k("Template › Starter", Step::Click(c("Starter"))),
        k("Template shows Starter", Step::WaitLabel(c("Starter"), 1)),
    ]);
    v.extend(fill(
        "Project Name field",
        Step::ClickField(c("PCB_Project")),
        "Gamma",
    ));
    v.extend(fill(
        "Description field",
        Step::ClickFieldRightOf(c("Description")),
        "first board",
    ));
    v.extend(fill(
        "Location field",
        Step::ClickFieldRightOf(c("Location")),
        &sample.display().to_string(),
    ));
    v.extend([
        k("target shown", Step::WaitPrefix(c("Project file: "))),
        k("screenshot", Step::SaveShot(shot)),
        k("Create", Step::Click(c("Create"))),
        k("window closed", Step::WaitGone(c("Create Project"))),
        k(
            "Projects panel shows Gamma.PrjPcb",
            Step::WaitLabel(c("Gamma.PrjPcb"), 1),
        ),
        k(
            "Projects panel lists the copied Sheet1.SchDoc",
            Step::WaitLabel(sheet, 1),
        ),
        k(
            "Messages: Created Gamma from template Starter",
            Step::WaitPrefix(c("Created Gamma from template Starter: ")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// QUEUE Q-460: a window with changes nobody applied goes with its project, after a question – Number Schematic Sheets
/// with two sheets renumbered; Project › Close Project asks: Esc keeps the window, its changes and the project;
/// Discard Changes closes both. The same project opened again: no window, nothing was written to its sheets.
pub(super) fn window_goes_with_project(arg: &str) -> Option<Vec<(String, Step)>> {
    let esc = |what: &str| k(what, Step::Key(egui::Key::Escape, egui::Modifiers::NONE));
    let open_project = || {
        vec![
            k("File", Step::Click(c("File"))),
            k(
                "File › Open Project by Path…",
                Step::Click(c("Open Project by Path…")),
            ),
            k("Open Project › path field", Step::ClickTextInput),
            ctrl_a(),
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(
                "Projects panel shows Demo.PrjPcb",
                Step::WaitLabel(c("Demo.PrjPcb"), 1),
            ),
        ]
    };
    let numbering = || {
        vec![
            k("Tools", Step::Click(c("Tools"))),
            k("Tools › Annotation", Step::ClickContains(c("Annotation"))),
            k(
                "Tools › Annotation › Number Schematic Sheets…",
                Step::Click(c("Number Schematic Sheets…")),
            ),
            k(
                "Sheet Numbering For Project window",
                Step::WaitLabel(c("Update Sheet Count"), 1),
            ),
            k("settle", Step::Frames(5)),
        ]
    };
    let close_project = || {
        vec![
            k("Project", Step::Click(c("Project"))),
            k("Project › Close Project", Step::Click(c("Close Project"))),
            k(
                "the question names the window",
                Step::WaitLabel(c("• Sheet Numbering For Project"), 1),
            ),
        ]
    };
    let mut v = open_project();
    v.extend(numbering());
    v.extend([
        k("Auto Sheet Number", Step::Click(c("Auto Sheet Number"))),
        k(
            "› Depth First",
            Step::Click(c("Sheets Hierarchical Structure - Depth First")),
        ),
        k(
            "2 sheets will change",
            Step::WaitLabel(c("2 sheets will change"), 1),
        ),
    ]);
    v.extend(close_project());
    v.extend([
        esc("Esc = Cancel"),
        k("the question is gone", Step::WaitGone(c("Discard Changes"))),
        k(
            "the window kept its changes",
            Step::WaitLabel(c("2 sheets will change"), 1),
        ),
        k("the project is open", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
    ]);
    v.extend(close_project());
    v.extend([
        k("Discard Changes", Step::Click(c("Discard Changes"))),
        k(
            "the window is closed",
            Step::WaitGone(c("Update Sheet Count")),
        ),
        k(
            "the project is closed",
            Step::WaitPrefix(c("Closed project")),
        ),
    ]);
    v.extend(open_project());
    v.extend([
        k("settle", Step::Frames(5)),
        k(
            "no window came back",
            Step::WaitGone(c("Update Sheet Count")),
        ),
    ]);
    v.extend(numbering());
    v.push(k(
        "the sheets are as they were",
        Step::WaitLabel(c("0 sheets will change"), 1),
    ));
    Some(v)
}

/// Q-442: Old.PrjPcb of the sample folder (a fixture of the install test) ends with its sheet – opening it says so
/// (toast, Messages) and the Messages panel offers Repair Project File; one click closes the file and the offer goes.
pub(super) fn prj_end(arg: &str) -> Option<Vec<(String, Step)>> {
    let repair = c(tr_ui::prjend::REPAIR);
    let project = std::path::Path::new(arg)
        .with_file_name("Old.PrjPcb")
        .to_string_lossy()
        .to_string();
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(project)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows Old.PrjPcb",
            Step::WaitLabel(c("Old.PrjPcb"), 1),
        ),
        k("toast › Show", Step::Click(c("Toast › Show"))),
        k(
            "Messages: the warning names the sheet",
            Step::WaitPrefix(c("[Warning] Old.PrjPcb ends with the sheet Top.SchDoc")),
        ),
        k("Repair Project File", Step::Click(repair.clone())),
        k("Messages: Repaired", Step::WaitPrefix(c("Repaired "))),
        k("the offer is gone", Step::WaitGone(repair)),
        k("settle", Step::Frames(5)),
    ])
}

/// QUEUE Q-390: Project › Project Options… › Options – Net Identifier Scope from Automatic to Flat, OK: Messages name
/// the scope, Validate runs on it; opened again the list shows Flat, Esc closes (install_test checks HierarchyMode).
pub(super) fn net_scope(arg: &str) -> Option<Vec<(String, Step)>> {
    let title = c("Project Options – Demo.PrjPcb");
    let (auto, flat) = (
        c("Automatic (based on the sheets)"),
        c("Flat (only ports global)"),
    );
    let options = || {
        vec![
            k("Project menu", Step::Click(c("Project"))),
            k(
                "Project › Project Options…",
                Step::Click(c("Project Options…")),
            ),
            k("the window is open", Step::WaitLabel(title.clone(), 1)),
            k("tab Options", Step::Click(c("Options"))),
        ]
    };
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        ctrl_a(),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel lists Child.SchDoc",
            Step::WaitLabel(c("Child.SchDoc"), 1),
        ),
    ];
    v.extend(options());
    v.extend([
        k("the scope is Automatic: open the list", Step::Click(auto)),
        k("choose Flat", Step::Click(flat.clone())),
        k(
            "Allow Ports to Name Nets off",
            Step::Click(c("Allow Ports to Name Nets")),
        ),
        k(
            "Power Port Names Take Priority on",
            Step::Click(c("Power Port Names Take Priority")),
        ),
        k(
            "Higher Level Names Take Priority on",
            Step::Click(c("Higher Level Names Take Priority")),
        ),
        k(
            "Allow Single Pin Nets on",
            Step::Click(c("Allow Single Pin Nets")),
        ),
        k(
            "Append Sheet Numbers to Local Nets on",
            Step::Click(c("Append Sheet Numbers to Local Nets")),
        ),
        k(
            "6 options changed",
            Step::WaitLabel(c("6 options changed – OK writes the project file"), 1),
        ),
        k("OK", Step::Click(c("OK"))),
        k("the window is closed", Step::WaitGone(title.clone())),
        k(
            "Messages: the scope is stored",
            Step::WaitPrefix(c(
                "Project Options: stored in Demo.PrjPcb – Net Identifier Scope Flat (only ports global)",
            )),
        ),
    ]);
    v.extend(options());
    v.extend([
        k("Flat read back", Step::WaitLabel(flat, 1)),
        k(
            "No option changed",
            Step::WaitLabel(c("No option changed"), 1),
        ),
        k(
            "Esc closes the window",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("the window is closed again", Step::WaitGone(title)),
        k("Project menu", Step::Click(c("Project"))),
        k(
            "Project › Validate PCB Project",
            Step::Click(c("Validate PCB Project")),
        ),
        k(
            "Messages: validated",
            Step::WaitPrefix(c("Validate Demo: 2 sheets")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
