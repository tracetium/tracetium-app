//! The ui-script of the sheet clipboard (QUEUE Q-341 step 2/2, parity P-schematic-0215); a module of its own for the
//! G23 size ceiling of ui_driver.rs, G22 module split.
use super::*;

/// QUEUE Q-341: Edit › Reset Designators on Paste switched on (and shown checked), R1 of Child.SchDoc selected,
/// Edit › Copy With Reference, the click on R1's origin (3000, 3000) mil becomes the paste handle, the pointer at
/// (4500, 1000) mil and Ctrl+V (no click after it – a sheet paste lands at once): the copy is R? with its origin on
/// the pointer, Messages say the designator was reset. Edit › Undo Paste removes it (the spot is empty again), Edit ›
/// Redo Paste brings it back (R?, 4500mil / 1000mil), R1 is unchanged. File › Save, Project › Close Project, the project
/// opened again from disk: the copy is still R? at (4500, 1000) mil. The install tests read the saved Child.SchDoc
/// (one R1 at 300/300, one R? at 450/100 with a fresh UniqueID, one component more than the fresh sample).
/// Own config folder (install_steps.json `config_dir`): the switched-on preference does not reach other scripts.
pub(super) fn sch_clip(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let child = c("Child.SchDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let reset = "Reset Designators on Paste";
    let (px, py) = (4500.0, 1000.0);
    let open = || {
        vec![
            k("File", Step::Click(c("File"))),
            k(
                "File › Open Project by Path…",
                Step::Click(c("Open Project by Path…")),
            ),
            k("Open Project › path field", Step::ClickTextInput),
            k(
                "Open Project › select all",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(
                "Projects panel shows Demo.PrjPcb",
                Step::WaitLabel(c("Demo.PrjPcb"), 1),
            ),
            k(
                "Projects › double-click Child.SchDoc",
                Step::DoubleClick(child.clone(), false),
            ),
            k("Child.SchDoc tab open", Step::WaitTab(child.clone())),
            k("settle (view fitted)", Step::Frames(10)),
        ]
    };
    // select the part whose origin is at (x, y) mil and check its Designator field and Location
    let part_at = |x: f64, y: f64, des: &str| {
        vec![
            k(
                &format!("sheet: click the part at ({x}, {y}) mil"),
                Step::ClickWorld(child.clone(), x, y),
            ),
            k(
                "Properties shows Component",
                Step::WaitLabel(c("Component"), 1),
            ),
            k("one object selected", Step::WaitSelected(child.clone(), 1)),
            k(
                &format!("Properties › Designator field holds {des}"),
                Step::ClickField(c(des)),
            ),
            key("Esc (field left)", egui::Key::Escape),
            k(
                &format!("Location X shows {x}mil"),
                Step::WaitLabel(format!("{x}mil"), 1),
            ),
            k(
                &format!("Location Y shows {y}mil"),
                Step::WaitLabel(format!("{y}mil"), 1),
            ),
        ]
    };
    let mut v = open();
    // 1. the preference on, shown checked in the Edit menu before anything is pasted (default is off, A0)
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Reset Designators on Paste is off",
            Step::WaitValue(c(reset), c("unchecked")),
        ),
        k(
            "Edit › Reset Designators on Paste (switch on)",
            Step::Click(c(reset)),
        ),
        k(
            "Edit › Reset Designators on Paste is checked",
            Step::WaitValue(c(reset), c("checked")),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
    ]);
    // 2. Copy With Reference of R1, the click on its origin is the handle; Ctrl+V at the pointer pastes at once
    v.extend(part_at(3000.0, 3000.0, "R1"));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Copy With Reference",
            Step::Click(c("Copy With Reference")),
        ),
        k(
            "Messages: click the reference point",
            Step::WaitContains(c("click the reference point")),
        ),
        k(
            "click R1's origin (3000, 3000) mil = the reference point",
            Step::ClickWorld(child.clone(), 3000.0, 3000.0),
        ),
        k(
            "Messages: reference point kept, Ctrl+V pastes with it on the cursor",
            Step::WaitContains(c("Copy: reference point (")),
        ),
        k(
            "pointer at (4500, 1000) mil",
            Step::HoverWorld(child.clone(), px, py),
        ),
        k("Ctrl+V pastes at the cursor", Step::PasteKey),
        k("settle (pasted)", Step::Frames(5)),
        k(
            "Messages: one designator reset to <prefix>?",
            Step::WaitContains(c("Paste: 1 designator(s) reset to <prefix>?")),
        ),
    ]);
    v.extend(part_at(px, py, "R?"));
    // 3. one Undo removes the whole paste, Redo brings it back; R1 stays as it was
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Undo Paste", Step::Click(c("Undo Paste  Ctrl+Z"))),
        k("settle (undone)", Step::Frames(5)),
        k(
            "sheet: click the pasted spot (4500, 1000) mil",
            Step::ClickWorld(child.clone(), px, py),
        ),
        k(
            "the spot is empty: nothing selected",
            Step::WaitSelected(child.clone(), 0),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Redo Paste", Step::Click(c("Redo Paste  Ctrl+Y"))),
        k("settle (redone)", Step::Frames(5)),
    ]);
    v.extend(part_at(px, py, "R?"));
    v.extend(part_at(3000.0, 3000.0, "R1"));
    // 4. save, close the project, open it again from disk: the copy is still R? at the pointer
    v.extend([
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled (saved)",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("Project", Step::Click(c("Project"))),
        k("Project › Close Project", Step::Click(c("Close Project"))),
        k(
            "Child.SchDoc tab closed (project closed)",
            Step::WaitTabGone(child.clone()),
        ),
    ]);
    v.extend(open());
    v.extend(part_at(px, py, "R?"));
    v.extend(part_at(3000.0, 3000.0, "R1"));
    v.push(k("settle", Step::Frames(5)));
    Some(v)
}
