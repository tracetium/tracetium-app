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

/// QUEUE Q-479: Copy / Cut With Reference on the sample board. The free track (630, 600) – (1000, 600) mil is clicked,
/// Edit › Copy With Reference waits (Messages, status bar), Esc cancels; right-click › Copy With Reference and a click at
/// (18, 18) mm = the reference point; Ctrl+V at (25, 28) mm, Space turns the floating copy about the point, a click
/// places it. Edit › Cut With Reference of that copy with the point (27.8, 30) mm, Ctrl+V at (35, 20) mm, L flips it to
/// the bottom side, a click places it; File › Save. The install tests read the saved track records: the original, one
/// bottom track at exactly (13795276, 6300000) – (…, 10000000) in 1e-4 mil, nothing left at the first place.
pub(super) fn board_reference(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let click =
        |what: &str, x: f64, y: f64| k(what, Step::ClickWorld(pcb.clone(), x / 0.0254, y / 0.0254));
    let track = |what: &str| k(what, Step::ClickWorld(pcb.clone(), 815.0, 600.0));
    let paste_at = |x: f64, y: f64| {
        [
            k(
                &format!("pointer to ({x}, {y}) mm"),
                Step::HoverWorld(pcb.clone(), x / 0.0254, y / 0.0254),
            ),
            k("Ctrl+V: the copy floats", Step::PasteKey),
            k(
                "status bar: Paste, the keys that turn the copy",
                Step::WaitPrefix(c("Paste · click places the copy")),
            ),
        ]
    };
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        track("board: click the free track"),
        k("Properties shows Track", Step::WaitLabel(c("Track"), 1)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Copy With Reference",
            Step::Click(c("Copy With Reference")),
        ),
        k(
            "status bar: click the reference point",
            Step::WaitPrefix(c("Copy With Reference · click the reference point")),
        ),
        k(
            "pointer over the board",
            Step::HoverWorld(pcb.clone(), 700.0, 700.0),
        ),
        key("Esc cancels", egui::Key::Escape),
        k(
            "Messages: cancelled, nothing copied",
            Step::WaitPrefix(c("Copy With Reference cancelled – nothing copied")),
        ),
        k("settle", Step::Frames(3)),
        track("board: click the free track again"),
        k("Properties shows Track", Step::WaitLabel(c("Track"), 1)),
        k(
            "right-click on the track",
            Step::RightClickWorld(pcb.clone(), 815.0, 600.0),
        ),
        k(
            "menu › Copy With Reference",
            Step::Click(c("Copy With Reference")),
        ),
        k("settle", Step::Frames(3)),
        click("click the reference point (18, 18) mm", 18.0, 18.0),
        k(
            "Messages: the reference point",
            Step::WaitPrefix(c("Copy: reference point (")),
        ),
    ];
    v.extend(paste_at(25.0, 28.0));
    v.extend([
        key(
            "Space turns the copy about the reference point",
            egui::Key::Space,
        ),
        k("settle", Step::Frames(3)),
        click("click places it", 25.0, 28.0),
        k("the copy is selected", Step::WaitLabel(c("Track"), 1)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Paste",
            Step::WaitLabel(c("Undo Paste  Ctrl+Z"), 1),
        ),
        k(
            "Edit › Cut With Reference",
            Step::Click(c("Cut With Reference")),
        ),
        k("settle", Step::Frames(3)),
        click("click the reference point (27.8, 30) mm", 27.8, 30.0),
        k(
            "Messages: Cut with the reference point",
            Step::WaitPrefix(c("Cut: reference point (")),
        ),
    ]);
    v.extend(paste_at(35.0, 20.0));
    v.extend([
        key("L flips the copy to the bottom side", egui::Key::L),
        k("settle", Step::Frames(3)),
        click("click places it", 35.0, 20.0),
        k("the copy is selected", Step::WaitLabel(c("Track"), 1)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("Messages: saved", Step::WaitContains(c("Saved "))),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
