//! ui-driver scripts of the close commands for documents without a project and for the Projects panel folders
//! (QUEUE Q-351); a module of its own for the G23 size ceiling of ui_driver.rs, G22 module split.
use super::*;

fn sk(path: &str, s: Step) -> (String, Step) {
    (c(path), s)
}

fn asks(file: &str) -> (String, Step) {
    sk(
        &format!("asks about {file}"),
        Step::WaitLabel(format!("Save changes to {file}?"), 1),
    )
}

/// Right-click on `row` › `item`.
fn row_menu(row: &str, item: &str) -> Vec<(String, Step)> {
    vec![
        sk(
            &format!("Projects › right-click {row}"),
            Step::RightClick(c(row)),
        ),
        sk(&format!("{row} › {item}"), Step::Click(c(item))),
    ]
}

fn open_sample(arg: &str) -> Vec<(String, Step)> {
    vec![
        sk("File", Step::Click(c("File"))),
        sk(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        sk("Open Project › path field", Step::ClickTextInput),
        sk("Open Project › type the path", Step::Type(arg.to_string())),
        sk("Open Project › Open", Step::Click(c("Open"))),
        sk(
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
    ]
}

fn open_doc(doc: &str) -> Vec<(String, Step)> {
    vec![
        sk(
            &format!("Projects › double-click {doc}"),
            Step::DoubleClick(c(doc), false),
        ),
        sk(&format!("{doc} tab open"), Step::WaitTab(c(doc))),
    ]
}

/// File › New › Harness Library… `name` in `dir`, one family typed (the library is modified).
fn new_library(dir: &str, name: &str, family: &str) -> Vec<(String, Step)> {
    vec![
        sk("File", Step::Click(c("File"))),
        sk("File › New", Step::ClickContains(c("New"))),
        sk(
            "File › New › Harness Library…",
            Step::Click(c("Harness Library…")),
        ),
        sk(
            "New Harness Library › Name field",
            Step::ClickField(c("Harness Library Name field")),
        ),
        sk(&format!("type {name}"), Step::Type(c(name))),
        sk(
            "New Harness Library › Folder field",
            Step::ClickField(c("Harness Library Folder field")),
        ),
        sk(
            "select all",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        sk("type the sample folder", Step::Type(c(dir))),
        sk("Create", Step::Click(c("Create"))),
        sk(
            &format!("{name}.TrHlib tab open"),
            Step::WaitTab(format!("{name}.TrHlib")),
        ),
        sk("Add Family", Step::Click(c("Add Family"))),
        sk("settle (first cell has the keyboard)", Step::Frames(5)),
        sk(&format!("type {family}"), Step::Type(c(family))),
        sk(
            "Enter (row done)",
            Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
        ),
        sk("settle", Step::Frames(3)),
    ]
}

/// `freeclose` in the INSTALLED app on the sample project of its own folder given as `arg`: Child.SchDoc modified, a
/// new assembly Sys with one board and a new harness library Loose with one family, neither saved → the Projects
/// panel lists both under Free Documents → right-click the assembly › Close asks; Cancel keeps it, Save writes it
/// and its row is gone → Window › Close All asks for the sheet (Don't Save), then the library (Save), then the
/// project is closed too. The install test reads the saved files: one board, the family, the sheet unchanged.
pub(super) fn freeclose(arg: &str) -> Option<Vec<(String, Step)>> {
    let dir = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let (asm, lib) = ("Sys.TrMbd assembly", "Loose.TrHlib harness library");
    let mut v = open_sample(arg);
    v.extend(open_doc("Child.SchDoc"));
    v.push(sk(
        "drag the note 500 mil right (document modified)",
        Step::DragWorld(c("Child.SchDoc"), (7000.0, 3400.0), (7500.0, 3400.0)),
    ));
    v.extend(assembly_scripts::new_assembly(&dir, "Sys"));
    v.extend([
        sk(
            "+ Add Board Project…",
            Step::Click(c("+ Add Board Project…")),
        ),
        sk(
            "Add Board Project › path field",
            Step::ClickField(c("Board Project Path field")),
        ),
        sk("settle (field focused)", Step::Frames(5)),
        sk(
            "select all",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        sk("type the project path", Step::Type(arg.to_string())),
        sk("settle", Step::Frames(5)),
        sk("Add Board", Step::Click(c("Add Board"))),
        sk("window closed", Step::WaitGone(c("Add Board Project"))),
        sk("one board", Step::WaitLabel(c("Boards (1)"), 1)),
    ]);
    v.extend(new_library(&dir.to_string_lossy(), "Loose", "SYN-F1"));
    v.extend([
        sk(
            "Projects › Free Documents",
            Step::WaitLabel(c("Free Documents"), 1),
        ),
        sk("its assembly", Step::WaitLabel(c(asm), 1)),
        sk("its harness library", Step::WaitLabel(c(lib), 1)),
    ]);
    v.extend(row_menu(asm, "Close Sys.TrMbd"));
    v.extend([
        asks("Sys.TrMbd"),
        sk("Cancel", Step::Click(c("Cancel"))),
        sk(
            "question gone",
            Step::WaitGone(c("Save changes to Sys.TrMbd?")),
        ),
        sk("Sys.TrMbd still open", Step::WaitTab(c("Sys.TrMbd"))),
    ]);
    v.extend(row_menu(asm, "Close Sys.TrMbd"));
    v.extend([
        asks("Sys.TrMbd"),
        sk("Save", Step::Click(c("Save"))),
        sk("Sys.TrMbd tab closed", Step::WaitTabGone(c("Sys.TrMbd"))),
        sk("its row is gone", Step::WaitGone(c(asm))),
        sk("Window", Step::Click(c("Window"))),
        sk("Window › Close All", Step::Click(c("Close All"))),
        asks("Child.SchDoc"),
        sk("Don't Save", Step::Click(c("Don't Save"))),
        asks("Loose.TrHlib"),
        sk(
            "the project waits for the last answer",
            Step::WaitLabel(c("Demo.PrjPcb project"), 1),
        ),
        sk("Save", Step::Click(c("Save"))),
        sk("library tab closed", Step::WaitTabGone(c("Loose.TrHlib"))),
        sk(
            "the project is closed",
            Step::WaitLabel(c("No project in the workspace"), 1),
        ),
        sk("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// `folderclose` in the INSTALLED app on the sample project of its own folder given as `arg`: a sheet, the board, the
/// OutJob and a new harness library Loose open → right-click Source Documents › Close All closes the sheet and the
/// board only; the entry is disabled afterwards → Other Documents › Close All closes the OutJob → Free Documents ›
/// Close All asks for the library; Don't Save. The install test reads the library: no family.
pub(super) fn folderclose(arg: &str) -> Option<Vec<(String, Step)>> {
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut v = open_sample(arg);
    v.push(sk(
        "Projects › unfold Other Documents",
        Step::Click(c("Other Documents")),
    ));
    for d in ["Child.SchDoc", "Demo.PcbDoc", "Demo.OutJob"] {
        v.extend(open_doc(d));
    }
    v.extend(new_library(&dir, "Loose", "SYN-F1"));
    v.extend(row_menu("Source Documents", "Close All"));
    v.extend([
        sk("sheet closed", Step::WaitTabGone(c("Child.SchDoc"))),
        sk("board closed", Step::WaitTabGone(c("Demo.PcbDoc"))),
        sk("OutJob still open", Step::WaitTab(c("Demo.OutJob"))),
        sk("library still open", Step::WaitTab(c("Loose.TrHlib"))),
        sk(
            "Projects › right-click Source Documents again",
            Step::RightClick(c("Source Documents")),
        ),
        sk(
            "Close All is disabled (nothing of the folder is open)",
            Step::WaitEnabled(c("Close All"), false),
        ),
        sk(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        sk("settle", Step::Frames(5)),
    ]);
    v.extend(row_menu("Other Documents", "Close All"));
    v.extend([
        sk("OutJob closed", Step::WaitTabGone(c("Demo.OutJob"))),
        sk("library still open", Step::WaitTab(c("Loose.TrHlib"))),
    ]);
    v.extend(row_menu("Free Documents", "Close All"));
    v.extend([
        asks("Loose.TrHlib"),
        sk("Don't Save", Step::Click(c("Don't Save"))),
        sk("library closed", Step::WaitTabGone(c("Loose.TrHlib"))),
        sk("the folder is gone", Step::WaitGone(c("Free Documents"))),
        sk(
            "the project stays open",
            Step::WaitLabel(c("Demo.PrjPcb project"), 1),
        ),
        sk("settle", Step::Frames(5)),
    ]);
    Some(v)
}
