//! ui-scripts on KiCad projects: open, edit, save, autosave, rules and ECO; a module of its own (G22 module split).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "kicad_sch" => kicad_sch(arg),
        "kicad_inst" => kicad_inst(arg),
        "kicad_turn" => kicad_turn(arg),
        "kicad_paste" => kicad_paste(arg),
        "kicad_place" => kicad_place(arg),
        "kicad_entry" => kicad_entry(arg),
        "autosave_kicad" => autosave_kicad(arg),
        "autosave_kicad_recover" => autosave_kicad_recover(arg),
        "kicad_open" => kicad_open(arg),
        "kicad_rules" => kicad_rules(arg),
        "kicad_pcb" => kicad_pcb(arg),
        "kicad_gfx" => kicad_gfx(arg),
        "kicad_eco" => kicad_eco(arg),
        "kicad_glued" => kicad_glued(arg),
        "kicad_flip" => kicad_flip(arg),
        _ => None,
    }
}

// QUEUE Q-094 phase 2 (native KiCad projects, schematic reading): the two-sheet KiCad project written beside
// the sample (install_steps.json fixtures) opens by path; Projects shows the project file, both sheets and the
// format in the status bar; the root sheet draws; a click on R1 / R4 shows the part in Properties; Project ›
// Validate compiles the netlist; the part R4 dragged 300 mil left on the child sheet is SAVED by Ctrl+S into the
// KiCad file (phase 5) and the tab closes without a question – the test scripts check the saved file
pub(super) fn kicad_sch(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let (root, load) = (c("demo.kicad_sch"), c("load.kicad_sch"));
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows demo.kicad_pro",
            Step::WaitLabel(c("demo.kicad_pro"), 1),
        ),
        k(
            "Projects panel shows the root sheet",
            Step::WaitLabel(root.clone(), 1),
        ),
        k(
            "Projects panel shows the child sheet",
            Step::WaitLabel(load.clone(), 1),
        ),
        k(
            "status bar names the format",
            Step::WaitLabel(
                c("Project demo – 2 documents · KiCad project · format 20230121"),
                1,
            ),
        ),
        k(
            "Projects › double-click demo.kicad_sch",
            Step::DoubleClick(root.clone(), false),
        ),
        k("demo.kicad_sch tab open", Step::WaitTab(root.clone())),
        k(
            "root sheet drawn: the sheet pin IN and its texts",
            Step::WaitPainted(root.clone(), 1, 10),
        ),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "sheet: click the part R1 (select)",
            Step::ClickWorld(root.clone(), 4000.0, 6150.0),
        ),
        k(
            "Properties shows Component",
            Step::WaitLabel(c("Component"), 1),
        ),
        k(
            "Properties › Designator field holds R1",
            Step::ClickField(c("R1")),
        ),
        k(
            "Properties › Comment field holds 10k",
            Step::ClickField(c("10k")),
        ),
        k(
            "Esc (field left)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("Project", Step::Click(c("Project"))),
        k(
            "Project › Validate PCB Project",
            Step::Click(c("Validate PCB Project")),
        ),
        k(
            "Messages: Validate demo: 2 sheets",
            Step::WaitPrefix(c("Validate demo: 2 sheets, 3 nets")),
        ),
        k(
            "Projects › double-click load.kicad_sch",
            Step::DoubleClick(load.clone(), false),
        ),
        k("load.kicad_sch tab open", Step::WaitTab(load.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "child sheet: click the part R4 (select)",
            Step::ClickWorld(load.clone(), 4000.0, 6150.0),
        ),
        k(
            "Properties › Designator field holds R4",
            Step::ClickField(c("R4")),
        ),
        k(
            "Properties › Comment field holds 4k7",
            Step::ClickField(c("4k7")),
        ),
        k(
            "Esc (field left)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "drag R4 6 grid steps left (document modified)",
            Step::DragWorld(load.clone(), (4000.0, 6150.0), (3700.0, 6150.0)),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved as a KiCad file of the same format",
            Step::WaitContains(c("load.kicad_sch (KiCad format 20230121 kept: ")),
        ),
        k(
            "sheet: click R4 at its new place",
            Step::ClickWorld(load.clone(), 3700.0, 6150.0),
        ),
        k("Properties › scroll to Add", Step::ScrollTo(c("Add"))),
        k("settle", Step::Frames(3)),
        k("Properties › Parameters › Add", Step::Click(c("Add"))),
        k("settle", Step::Frames(3)),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: the new field is written",
            Step::WaitContains(c("kept: 0 changed, 1 added, 0 removed")),
        ),
        k(
            "sheet: click R4 again (the saved sheet was read again)",
            Step::ClickWorld(load.clone(), 3700.0, 6150.0),
        ),
        k(
            "the row Parameter1 is in view",
            Step::ScrollToField(c("Parameter1")),
        ),
        k("settle", Step::Frames(3)),
        k(
            "Parameters › Name cell of Parameter1",
            Step::ClickField(c("Parameter1")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "Ctrl+A selects the name",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type MPN", Step::Type(c("MPN"))),
        k("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        k("settle", Step::Frames(3)),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: the new name is written",
            Step::WaitContains(c("kept: 1 changed, 0 added, 0 removed")),
        ),
        k("Properties › scroll to Add", Step::ScrollTo(c("Add"))),
        k("settle", Step::Frames(3)),
        k("Properties › Parameters › Add", Step::Click(c("Add"))),
        k("settle", Step::Frames(3)),
        k(
            "Parameters › Remove MPN's new neighbour",
            Step::Click(c("Remove Parameter1")),
        ),
        k("settle", Step::Frames(3)),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k("tab closed", Step::WaitTabGone(load.clone())),
        k("settle", Step::Frames(5)),
    ])
}

// QUEUE Q-094 phase 7 (a sheet file used several times): a KiCad sample whose child sheet load.kicad_sch is
// placed twice (sheet symbols Load and Load2). The sheet says so above its drawing and shows the first
// placement (R4); the list there shows the second one (R5); its reference is changed to R9 in Properties; with
// unsaved changes the other placement is not shown (sentence in Messages); Ctrl+S writes ONE line of the
// KiCad file – the reference of the second placement – and the first placement still shows R4. Then the pin
// IN of the sheet symbol Load on the root sheet is dragged two grid steps down its side and saved: the pin's
// list holds the new point and the wire still ends on it (Validate: 3 nets as before). The test scripts
// compare both saved files.
pub(super) fn kicad_inst(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let (root, load) = (c("demo.kicad_sch"), c("load.kicad_sch"));
    let key = |name: &'static str, key: egui::Key| k(name, Step::Key(key, egui::Modifiers::NONE));
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows the child sheet",
            Step::WaitLabel(load.clone(), 1),
        ),
        k(
            "Projects › double-click load.kicad_sch",
            Step::DoubleClick(load.clone(), false),
        ),
        k("load.kicad_sch tab open", Step::WaitTab(load.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "above the drawing: the sheet is used twice",
            Step::WaitLabel(c("Used 2 times in this design – showing"), 1),
        ),
        k(
            "the list shows the first placement",
            Step::WaitLabel(c("Placement /Load/"), 1),
        ),
        k(
            "sheet: click the part (select)",
            Step::ClickWorld(load.clone(), 4000.0, 6150.0),
        ),
        k(
            "Properties › Designator field holds R4 (first placement)",
            Step::ClickField(c("R4")),
        ),
        key("Esc (field left)", egui::Key::Escape),
        k("placement list", Step::Click(c("Placement /Load/"))),
        k(
            "placement list › Placement /Load2/",
            Step::Click(c("Placement /Load2/")),
        ),
        k(
            "Messages: the second placement is shown",
            Step::WaitContains(c("load.kicad_sch shows its placement /Load2/ (2 of 2)")),
        ),
        k("settle", Step::Frames(5)),
        k(
            "sheet: click the part (select)",
            Step::ClickWorld(load.clone(), 4000.0, 6150.0),
        ),
        k(
            "Properties › Designator field holds R5 (second placement)",
            Step::ClickField(c("R5")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        key("End", egui::Key::End),
        key("Backspace", egui::Key::Backspace),
        k("type 9", Step::Type(c("9"))),
        key("Enter (R9)", egui::Key::Enter),
        k("settle", Step::Frames(5)),
        k("placement list", Step::Click(c("Placement /Load2/"))),
        k(
            "placement list › Placement /Load/ (unsaved changes)",
            Step::Click(c("Placement /Load/")),
        ),
        k(
            "Messages: not shown while the sheet has unsaved changes",
            Step::WaitContains(c(
                "Placement not shown – load.kicad_sch has unsaved changes",
            )),
        ),
        k(
            "the list still shows the second placement",
            Step::WaitLabel(c("Placement /Load2/"), 1),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved, one list changed",
            Step::WaitContains(c(
                "load.kicad_sch (KiCad format 20230121 kept: 1 changed, 0 added, 0 removed",
            )),
        ),
        k("placement list", Step::Click(c("Placement /Load2/"))),
        k(
            "placement list › Placement /Load/",
            Step::Click(c("Placement /Load/")),
        ),
        k(
            "Messages: the first placement is shown",
            Step::WaitContains(c("load.kicad_sch shows its placement /Load/ (1 of 2)")),
        ),
        k("settle", Step::Frames(5)),
        k(
            "sheet: click the part (select)",
            Step::ClickWorld(load.clone(), 4000.0, 6150.0),
        ),
        k(
            "Properties › Designator field still holds R4",
            Step::ClickField(c("R4")),
        ),
        key("Esc (field left)", egui::Key::Escape),
        k("Project", Step::Click(c("Project"))),
        k(
            "Project › Validate PCB Project",
            Step::Click(c("Validate PCB Project")),
        ),
        k(
            "Messages: Validate demo: 2 sheets",
            Step::WaitPrefix(c("Validate demo: 2 sheets, 3 nets")),
        ),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k("tab closed", Step::WaitTabGone(load.clone())),
        k("settle", Step::Frames(5)),
        // a pin of a sheet symbol slid along its side: the pin's list in the file gets the new point (the
        // wire on it follows) – the saved root sheet is checked by the test scripts
        k(
            "Projects › double-click demo.kicad_sch",
            Step::DoubleClick(root.clone(), false),
        ),
        k("demo.kicad_sch tab open", Step::WaitTab(root.clone())),
        k("root sheet drawn", Step::WaitPainted(root.clone(), 1, 10)),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "drag the pin IN of the sheet symbol Load two grid steps down",
            Step::DragWorld(root.clone(), (6150.0, 6000.0), (6150.0, 5900.0)),
        ),
        k("settle", Step::Frames(5)),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: the root sheet saved as a KiCad file",
            Step::WaitContains(c("demo.kicad_sch (KiCad format 20230121 kept: ")),
        ),
        k("Project", Step::Click(c("Project"))),
        k(
            "Project › Validate PCB Project",
            Step::Click(c("Validate PCB Project")),
        ),
        // (a new validation replaces the lines of the one before: after some frames the line is the new one)
        k("settle (validation ran)", Step::Frames(10)),
        k(
            "Messages: still 3 nets (the wire stayed on the pin)",
            Step::WaitLabel(c("Validate demo: 2 sheets, 3 nets, 0 violations"), 1),
        ),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k("tab closed", Step::WaitTabGone(root.clone())),
        k("settle", Step::Frames(5)),
    ])
}

// QUEUE Q-094 phase 5 (turned and mirrored symbols): the KiCad sample in a folder of its own – R3 on the root
// sheet is selected, turned with Space and mirrored with X, Ctrl+S writes the sheet as a KiCad file (the
// symbol's angle / mirror list and the places of its fields); the installed-app checks read the saved file.
pub(super) fn kicad_turn(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let root = c("demo.kicad_sch");
    let key = |name: &'static str, key: egui::Key| k(name, Step::Key(key, egui::Modifiers::NONE));
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows the root sheet",
            Step::WaitLabel(root.clone(), 1),
        ),
        k(
            "Projects › double-click demo.kicad_sch",
            Step::DoubleClick(root.clone(), false),
        ),
        k("demo.kicad_sch tab open", Step::WaitTab(root.clone())),
        k("root sheet drawn", Step::WaitPainted(root.clone(), 1, 10)),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "sheet: click the part R3 (select)",
            Step::ClickWorld(root.clone(), 4500.0, 5450.0),
        ),
        k(
            "Properties › Designator field holds R3",
            Step::ClickField(c("R3")),
        ),
        key("Esc (field left)", egui::Key::Escape),
        k(
            "pointer on R3",
            Step::HoverWorld(root.clone(), 4500.0, 5450.0),
        ),
        key("Space turns R3 a quarter turn", egui::Key::Space),
        k("settle", Step::Frames(3)),
        key("X mirrors R3", egui::Key::X),
        k("settle", Step::Frames(3)),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved as a KiCad file of the same format",
            Step::WaitContains(c("demo.kicad_sch (KiCad format 20230121 kept: ")),
        ),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k("tab closed", Step::WaitTabGone(root.clone())),
        k("settle", Step::Frames(5)),
    ])
}

// QUEUE Q-094 phase 5, new symbols (the same sample in its own folder): R3 of the root sheet copied and
// pasted into free space with the sheet's right-click menu, then Ctrl+S – the saved demo.kicad_sch holds one more
// `(symbol …)` list, a copy of a list the file already had (its dialect, its fields) at the new place with
// new uuids; everything else keeps its bytes (the test scripts compare).
pub(super) fn kicad_paste(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let root = c("demo.kicad_sch");
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows the root sheet",
            Step::WaitLabel(root.clone(), 1),
        ),
        k(
            "Projects › double-click demo.kicad_sch",
            Step::DoubleClick(root.clone(), false),
        ),
        k("demo.kicad_sch tab open", Step::WaitTab(root.clone())),
        k("root sheet drawn", Step::WaitPainted(root.clone(), 1, 10)),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "sheet: click the part R3 (select)",
            Step::ClickWorld(root.clone(), 4500.0, 5450.0),
        ),
        k(
            "Properties › Designator field holds R3",
            Step::ClickField(c("R3")),
        ),
        k(
            "Esc (field left)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "right-click R3",
            Step::RightClickWorld(root.clone(), 4500.0, 5450.0),
        ),
        k("menu › Copy", Step::Click(c("Copy  Ctrl+C"))),
        k("settle", Step::Frames(3)),
        k(
            "right-click free space, 12.7 mm right of R3",
            Step::RightClickWorld(root.clone(), 5000.0, 5450.0),
        ),
        k(
            "menu › Paste (the copy lands where the menu was opened)",
            Step::Click(c("Paste  Ctrl+V")),
        ),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Paste",
            Step::WaitLabel(c("Undo Paste  Ctrl+Z"), 1),
        ),
        k(
            "Esc (menu closed)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(3)),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved as a KiCad file of the same format",
            Step::WaitContains(c("demo.kicad_sch (KiCad format 20230121 kept: ")),
        ),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k("tab closed", Step::WaitTabGone(root.clone())),
        k("settle", Step::Frames(5)),
    ])
}

// QUEUE Q-120 (native KiCad projects, Place › Part: a symbol that is NEW on the sheet; the KiCad sample in a
// folder of its own with a symbol library `parts` in the project's sym-lib-table): Place › Part… opens the
// two-column window – library `parts` › LED_RED (a derived symbol) › OK, click; "Symbols of this sheet" ›
// syn:R › Enter, click; `parts` › VBUS (a power symbol) › OK, click; the LED shows `D?` in Properties; Ctrl+S
// – demo.kicad_sch gains three symbol lists and the two library symbols it did not hold (the test scripts
// read the file; everything else keeps its bytes).
pub(super) fn kicad_place(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let root = c("demo.kicad_sch");
    let esc = || Step::Key(egui::Key::Escape, egui::Modifiers::NONE);
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows the root sheet",
            Step::WaitLabel(root.clone(), 1),
        ),
        k(
            "Projects panel lists the symbol library of the project's table",
            Step::WaitLabel(c("parts (symbols)"), 1),
        ),
        k(
            "Projects › double-click demo.kicad_sch",
            Step::DoubleClick(root.clone(), false),
        ),
        k("demo.kicad_sch tab open", Step::WaitTab(root.clone())),
        k("root sheet drawn", Step::WaitPainted(root.clone(), 1, 10)),
        k("settle (view fitted)", Step::Frames(10)),
    ];
    // (library row, symbol row, confirm with Enter instead of OK, world point of the click in mil)
    let parts: [(&str, &str, bool, (f64, f64)); 3] = [
        ("parts", "LED_RED", false, (5000.0, 5450.0)),
        (tr_ui::kicad::SHEET_SYMBOLS, "syn:R", true, (5500.0, 5450.0)),
        ("parts", "VBUS", false, (5000.0, 5000.0)),
    ];
    for (lib, sym, enter, (x, y)) in parts {
        v.extend([
            k("Place", Step::Click(c("Place"))),
            k("Place › Part…", Step::Click(c("Part…  P, P"))),
            k(
                "Place Part window: the sheet's own symbols first",
                Step::WaitLabel(c(tr_ui::kicad::SHEET_SYMBOLS), 1),
            ),
            k(
                "Place Part lists the symbols the sheet embeds",
                Step::WaitLabel(c("syn:GND"), 1),
            ),
            k(
                &format!("Place Part › Library › {lib}"),
                Step::Click(c(lib)),
            ),
            k(
                &format!("Place Part lists {sym}"),
                Step::WaitLabel(c(sym), 1),
            ),
            k(&format!("Place Part › Symbol › {sym}"), Step::Click(c(sym))),
            k("settle", Step::Frames(3)),
            if enter {
                k(
                    "Enter places the picked symbol on the cursor",
                    Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
                )
            } else {
                k("Place Part › OK", Step::Click(c("OK")))
            },
            k(
                "Place Part window closed",
                Step::WaitGone(c(tr_ui::kicad::SHEET_SYMBOLS)),
            ),
            k("pointer on the sheet", Step::HoverWorld(root.clone(), x, y)),
            k("settle", Step::Frames(3)),
            k(
                "the part floats on the cursor (drawn)",
                Step::WaitFloating(root.clone(), 1),
            ),
            k(
                &format!("click places {sym} at ({x},{y}) mil"),
                Step::ClickWorld(root.clone(), x, y),
            ),
            k("settle", Step::Frames(3)),
            k("Esc leaves the tool", esc()),
            k("settle", Step::Frames(3)),
        ]);
    }
    v.extend([
        k(
            "sheet: click the new LED (select)",
            Step::ClickWorld(root.clone(), 5000.0, 5450.0),
        ),
        k(
            "Properties › Designator field holds D?",
            Step::ClickField(c("D?")),
        ),
        k("Esc (field left)", esc()),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Part VBUS",
            Step::WaitLabel(c("Undo Place Part VBUS  Ctrl+Z"), 1),
        ),
        k("Esc (menu closed)", esc()),
        k("settle", Step::Frames(3)),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved as a KiCad file of the same format, three symbols + two library symbols added",
            Step::WaitContains(c(
                "demo.kicad_sch (KiCad format 20230121 kept: 0 changed, 5 added, 0 removed",
            )),
        ),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k("tab closed", Step::WaitTabGone(root.clone())),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

// QUEUE Q-120 part 2 (Place › Sheet Entry on a KiCad sheet; the KiCad sample in a folder of its own): the
// sheet symbol Load (152.4 … 177.8 mm × 50.8 … 66.04 mm = world x 6000 … 7000, y 6300 … 5700 mil) takes a pin on its top edge, its right edge and –
// after Tab / Resume – its bottom edge; Ctrl+S: demo.kicad_sch is the patched KiCad file with three more pin
// lists in its sheet symbol (install_test reads the file)
pub(super) fn kicad_entry(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let root = c("demo.kicad_sch");
    let esc = || Step::Key(egui::Key::Escape, egui::Modifiers::NONE);
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows the root sheet",
            Step::WaitLabel(root.clone(), 1),
        ),
        k(
            "Projects › double-click demo.kicad_sch",
            Step::DoubleClick(root.clone(), false),
        ),
        k("demo.kicad_sch tab open", Step::WaitTab(root.clone())),
        k("root sheet drawn", Step::WaitPainted(root.clone(), 1, 10)),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k("Place › Sheet Entry", Step::Click(c("Sheet Entry  P, A"))),
        k(
            "pointer inside the sheet symbol, near its top edge",
            Step::HoverWorld(root.clone(), 6600.0, 6240.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "the pin floats on the symbol's top edge (drawn)",
            Step::WaitFloating(root.clone(), 1),
        ),
        k(
            "click anchors Entry1 on the top edge",
            Step::ClickWorld(root.clone(), 6600.0, 6240.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click anchors Entry2 on the right edge",
            Step::ClickWorld(root.clone(), 6980.0, 5900.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "Tab pauses the placement",
            Step::Key(egui::Key::Tab, egui::Modifiers::NONE),
        ),
        k(
            "Properties shows the pin being placed: I/O Type",
            Step::WaitLabel(c("I/O Type"), 1),
        ),
        k("Resume placement", Step::Click(c("Resume placement"))),
        k("settle", Step::Frames(3)),
        k(
            "click anchors Entry3 on the bottom edge",
            Step::ClickWorld(root.clone(), 6500.0, 5730.0),
        ),
        k("settle", Step::Frames(3)),
        k("Esc leaves the tool", esc()),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Sheet Entry",
            Step::WaitLabel(c("Undo Place Sheet Entry  Ctrl+Z"), 1),
        ),
        k("Esc (menu closed)", esc()),
        k("settle", Step::Frames(3)),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved as a KiCad file of the same format, three pins added",
            Step::WaitContains(c(
                "demo.kicad_sch (KiCad format 20230121 kept: 0 changed, 3 added, 0 removed",
            )),
        ),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k("tab closed", Step::WaitTabGone(root.clone())),
        k("settle", Step::Frames(5)),
    ])
}

// QUEUE Q-094 (Save Copy As, auto save and Recover on a KiCad project; the KiCad sample in a folder of its own,
// auto save every 0.05 min through Tools › Preferences…): R3 of the root sheet is dragged 12.7 mm right;
// File › Save Copy As… writes copy.kicad_sch (the prefilled name exists – refused; the project and the document
// stay as they are); File shows Save As… disabled; the modified sheet is auto-saved into .tracetium-recovery;
// then the program is killed – autosave_kicad_recover restores the copy (the test scripts read the files).
pub(super) fn autosave_kicad(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::absolute(arg.trim_matches('"'))
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let copy = dir.join("copy.kicad_sch").to_string_lossy().into_owned();
    let root = c("demo.kicad_sch");
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows the root sheet",
            Step::WaitLabel(root.clone(), 1),
        ),
        k("Tools", Step::Click(c("Tools"))),
        k("Tools › Preferences…", Step::Click(c("Preferences…"))),
        k(
            "Preferences window",
            Step::WaitLabel(c("SYSTEM · AUTO SAVE"), 1),
        ),
        k("minutes field", Step::ClickFieldRightOf(c("Every"))),
        k("settle (field focused)", Step::Frames(3)),
        k(
            "select all",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type 0.05 (3 s)", Step::Type(c("0.05"))),
        k("Preferences › OK", Step::Click(c("OK"))),
        k(
            "Preferences closed",
            Step::WaitGone(c("SYSTEM · AUTO SAVE")),
        ),
        k(
            "Projects › double-click demo.kicad_sch",
            Step::DoubleClick(root.clone(), false),
        ),
        k("demo.kicad_sch tab open", Step::WaitTab(root.clone())),
        k("root sheet drawn", Step::WaitPainted(root.clone(), 1, 10)),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "drag R3 12.7 mm right (document modified)",
            Step::DragWorld(root.clone(), (4500.0, 5450.0), (5000.0, 5450.0)),
        ),
        k("File", Step::Click(c("File"))),
        k(
            "File shows Save As… disabled for a KiCad document",
            Step::WaitEnabled(c("Save As…"), false),
        ),
        k("File › Save Copy As…", Step::Click(c("Save Copy As…"))),
        k("Save Copy As window", Step::WaitLabel(c("Save Copy As"), 1)),
        k(
            "the prefilled file exists – refused",
            Step::WaitContains(c("already exists")),
        ),
        k("Save disabled", Step::WaitEnabled(c("Save"), false)),
        k("File name field", Step::ClickFieldRightOf(c("File name"))),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "Ctrl+A selects the field",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type the path of copy.kicad_sch", Step::Type(copy)),
        k("Save enabled", Step::WaitEnabled(c("Save"), true)),
        k("Save", Step::Click(c("Save"))),
        k("window closed", Step::WaitGone(c("Save Copy As"))),
        k(
            "Messages: a copy in the same KiCad format, the project unchanged",
            Step::WaitPrefix(c("Saved a copy of demo.kicad_sch as ")),
        ),
        k("demo.kicad_sch tab still open", Step::WaitTab(root.clone())),
        k(
            "Messages: the modified sheet was auto-saved",
            Step::WaitPrefix(c("Auto-saved 1 document (demo.kicad_sch)")),
        ),
        k("kill the program (no normal end)", Step::Kill),
    ])
}

// QUEUE Q-094 (second half of autosave_kicad): opening demo.kicad_pro after the kill offers Recover Documents;
// Restore puts the auto-saved text in place of demo.kicad_sch (the replaced file kept in .tracetium-recovery),
// the sheet opens again with R3 at its new place (the test scripts read the file and the backup).
pub(super) fn autosave_kicad_recover(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::absolute(arg.trim_matches('"'))
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let root = c("demo.kicad_sch");
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Recover Documents offered",
            Step::WaitLabel(c("Recover Documents"), 1),
        ),
        k("the copy is listed", Step::WaitContains(c("auto-saved"))),
        k("Recover Documents › Restore", Step::Click(c("Restore"))),
        k(
            "Messages: restored",
            Step::WaitPrefix(c("Restored demo.kicad_sch from the auto-saved copy")),
        ),
        k("window closed", Step::WaitGone(c("Recover Documents"))),
        k(
            "Projects › double-click demo.kicad_sch",
            Step::DoubleClick(root.clone(), false),
        ),
        k("demo.kicad_sch tab open", Step::WaitTab(root.clone())),
        k("root sheet drawn", Step::WaitPainted(root.clone(), 1, 10)),
        k("settle", Step::Frames(5)),
        k(
            "sheet: click the part R3 at its new place (select)",
            Step::ClickWorld(root.clone(), 5000.0, 5450.0),
        ),
        k(
            "Properties › Designator field holds R3",
            Step::ClickField(c("R3")),
        ),
        k(
            "Esc (field left)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(3)),
    ])
}

// QUEUE Q-094 phase 4 (native KiCad projects: project file, library tables, File › Open): a small KiCad project
// of its own (install_steps.json fixtures) opens by path – Projects shows the project file, the root sheet, the
// group "Libraries" with the rows of sym-lib-table / fp-lib-table (one found, one not found, one whose place only
// the other program's installation knows) and the group "Other" with the custom rule file; a sheet without a
// project file opens alone; a board written by release 5 says so instead of showing; File › Recent Projects
// lists what was opened. The sheet that opens alone has the other program's lock file beside it: it says who
// has it open and Ctrl+S after an edit is refused with a sentence. Nothing is written: the test scripts
// compare every fixture file afterwards.
pub(super) fn kicad_open(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let path = |n: &str| dir.join(n).to_string_lossy().into_owned();
    let open = |v: &mut Vec<(String, Step)>, what: &str, file: &str| {
        v.push(k("File", Step::Click(c("File"))));
        v.push(k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ));
        v.push(k("Open Project › path field", Step::ClickTextInput));
        // the window remembers the path typed last: replace it
        v.push(k("settle (field focused)", Step::Frames(5)));
        v.push(k(
            "Open Project › select the old path (Ctrl+A)",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ));
        v.push(k(what, Step::Type(path(file))));
        v.push(k("Open Project › Open", Step::Click(c("Open"))));
    };
    let mut v = Vec::new();
    open(
        &mut v,
        "Open Project › type the .kicad_pro path",
        "open.kicad_pro",
    );
    v.extend([
        k(
            "Projects panel shows open.kicad_pro",
            Step::WaitLabel(c("open.kicad_pro"), 1),
        ),
        k(
            "Projects panel shows the root sheet",
            Step::WaitLabel(c("open.kicad_sch"), 1),
        ),
        k(
            "status bar names the format",
            Step::WaitLabel(
                c("Project open – 1 documents · KiCad project · format 20230121"),
                1,
            ),
        ),
        k(
            "Projects › group Libraries",
            Step::WaitLabel(c("Libraries"), 1),
        ),
        k(
            "Libraries: the symbol library of the project (file found)",
            Step::WaitLabel(c("parts (symbols)"), 1),
        ),
        k(
            "Libraries: a symbol library whose file is not there",
            Step::WaitLabel(c("gone (symbols) – not found"), 1),
        ),
        k(
            "Libraries: a footprint library of the other program's installation",
            Step::WaitLabel(c("std (footprints) – KiCad installation"), 1),
        ),
        k("Projects › group Other", Step::WaitLabel(c("Other"), 1)),
        k(
            "Other: the custom rule file",
            Step::WaitLabel(c("open.kicad_dru"), 1),
        ),
        k(
            "Projects › double-click open.kicad_sch",
            Step::DoubleClick(c("open.kicad_sch"), false),
        ),
        k(
            "open.kicad_sch tab open",
            Step::WaitTab(c("open.kicad_sch")),
        ),
        k(
            "root sheet drawn: the wire and its label",
            Step::WaitPainted(c("open.kicad_sch"), 0, 2),
        ),
    ]);
    open(
        &mut v,
        "Open Project › type the path of a sheet without a project file",
        "solo.kicad_sch",
    );
    v.extend([
        k(
            "the sheet opened alone: a one-document project",
            Step::WaitLabel(
                c("Project solo – 1 documents · KiCad project · format 20230121"),
                1,
            ),
        ),
        k(
            "no library tables without a project file",
            Step::WaitGone(c("parts (symbols)")),
        ),
        k(
            "solo.kicad_sch tab open",
            Step::WaitTab(c("solo.kicad_sch")),
        ),
        k(
            "the sheet drawn",
            Step::WaitPainted(c("solo.kicad_sch"), 0, 2),
        ),
        // the other program's lock file lies beside this sheet (fixture ~solo.kicad_sch.lck)
        k(
            "the sheet says who has it open",
            Step::WaitPrefix(c("Open in KiCad (user alice on otherpc)")),
        ),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "sheet: click the wire (select)",
            Step::ClickWorld(c("solo.kicad_sch"), 2800.0, 6300.0),
        ),
        k("Properties shows Wire", Step::WaitLabel(c("Wire"), 1)),
        k(
            "drag the wire 100 mil up (document modified)",
            Step::DragWorld(c("solo.kicad_sch"), (2800.0, 6300.0), (2800.0, 6400.0)),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: not saved while the other program has the sheet open",
            Step::WaitContains(c(
                "Not saved – solo.kicad_sch is open in KiCad (user alice on otherpc)",
            )),
        ),
        k(
            "Ctrl+Z (the move undone)",
            Step::Key(egui::Key::Z, egui::Modifiers::CTRL),
        ),
        k("settle", Step::Frames(5)),
    ]);
    open(
        &mut v,
        "Open Project › type the path of a board written by release 5",
        "old.kicad_pcb",
    );
    v.extend([
        k(
            "the board opened alone",
            Step::WaitLabel(c("Project old – 1 documents · KiCad project"), 1),
        ),
        k("old.kicad_pcb tab open", Step::WaitTab(c("old.kicad_pcb"))),
        k(
            "the board says which release wrote it and what to do",
            Step::WaitContains(c(
                "KiCad 5 or older (format 20171130) – open and save it once in KiCad 6 or newer",
            )),
        ),
        k("File", Step::Click(c("File"))),
        k(
            "File › Recent Projects",
            Step::ClickContains(c("Recent Projects")),
        ),
        k(
            "Recent Projects lists the project file (full path)",
            Step::WaitContains(format!("{}open.kicad_pro", std::path::MAIN_SEPARATOR)),
        ),
        k(
            "Recent Projects lists the sheet that opened alone",
            Step::WaitContains(format!("{}solo.kicad_sch", std::path::MAIN_SEPARATOR)),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

// QUEUE Q-094 phase 3 (native KiCad projects, board reading): the board file written beside the KiCad sample
// (install_steps.json fixtures; runs after kicad_sch in the same folder) – Projects lists demo.kicad_pcb, it
// opens in the board editor with the file's own layer names, a click on the via / a track / the part R1 shows
// it in Properties; the via dragged 2 mm down is SAVED by Ctrl+S into the KiCad board file (phase 6) and the tab
// closes without a question – the test scripts check the saved file
// QUEUE Q-094 phase 8 (net classes and board constraints of a KiCad project): Design › Rules… on the board
// of a KiCad project lists the rules made from the project file's values. An edit the project file has no
// place for (a new rule) is not applied and says why; a changed class value is applied, and Ctrl+S on the
// board writes that one value into the project file – the test scripts check both files
pub(super) fn kicad_rules(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let pcb = c("demo.kicad_pcb");
    let title = c("PCB Rules and Constraints Editor [mm] – demo.kicad_pcb");
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows demo.kicad_pro",
            Step::WaitLabel(c("demo.kicad_pro"), 1),
        ),
        k(
            "Projects › double-click demo.kicad_pcb",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("demo.kicad_pcb tab open", Step::WaitTab(pcb.clone())),
        k("settle (board fitted)", Step::Frames(10)),
        k("Design", Step::Click(c("Design"))),
        k("Design › Rules…", Step::Click(c("Rules…"))),
        k("the rules editor is open", Step::WaitLabel(title.clone(), 1)),
        k(
            "the window says where the rules came from",
            Step::WaitContains(c(
                    "KiCad project demo.kicad_pro: 15 design rules and 2 net classes read from the project file; 3 of its constraints are not evaluated here (min_silk_clearance, allow_blind_buried_vias, allow_microvias) – the values can be changed here: File › Save writes them into the project file",
            )),
        ),
        k("settle (window shown)", Step::Frames(20)),
        k("tree › Clearance", Step::Click(c("Clearance rules"))),
        k(
            "Clearance › the class pwr",
            Step::WaitLabel(c("Row Clearance_pwr"), 1),
        ),
        k(
            "Clearance › the default class",
            Step::WaitLabel(c("Row Clearance_Default"), 1),
        ),
        k(
            "Clearance › copper without a net",
            Step::WaitLabel(c("Row Clearance_no_net"), 1),
        ),
        k(
            "Clearance › the board minimum",
            Step::WaitLabel(c("Row Clearance_board_minimum"), 1),
        ),
        k(
            "Clearance_pwr › the value of the project file",
            Step::WaitLabel(c("Clearance = 0.3 mm"), 1),
        ),
        k(
            "Clearance_Default and copper without a net › 0.2 mm",
            Step::WaitLabel(c("Clearance = 0.2 mm"), 2),
        ),
        k(
            "the board minimum › 0.1 mm",
            Step::WaitLabel(c("Clearance = 0.1 mm"), 1),
        ),
        k("settle (grid shown)", Step::Frames(20)),
        k("tree › Clearance_pwr", Step::Click(c("Rule Clearance_pwr"))),
        k(
            "its scope is the net class",
            Step::WaitLabel(c("InNetClass('pwr')"), 1),
        ),
        k("settle (form shown)", Step::Frames(20)),
        k("tree › Width", Step::Click(c("Width rules"))),
        k("Width › the class pwr", Step::WaitLabel(c("Row Width_pwr"), 1)),
        k(
            "Width › the default class",
            Step::WaitLabel(c("Row Width_Default"), 1),
        ),
        k(
            "Width_pwr › the board's minimum and the class's track width",
            Step::WaitLabel(c("Min Width = 0.15 mm · Preferred Width = 0.5 mm"), 1),
        ),
        k(
            "Width_Default › 0.25 mm",
            Step::WaitLabel(c("Min Width = 0.15 mm · Preferred Width = 0.25 mm"), 1),
        ),
        k("settle (grid shown)", Step::Frames(20)),
        // an edit the project file has no place for: a new rule
        k("Width › New Rule", Step::Click(c("New Rule"))),
        k(
            "the new rule is pending",
            Step::WaitContains(c("Pending: 1 new, ")),
        ),
        k("Apply", Step::Click(c("Apply"))),
        k(
            "Apply takes nothing and says why",
            Step::WaitContains(c(
                "cannot be written: a KiCad project file holds one set of values per net class and one set of board constraints. Nothing was changed",
            )),
        ),
        k("settle (line shown)", Step::Frames(20)),
        k("Cancel", Step::Click(c("Cancel"))),
        k(
            "Cancel asks: pending edits",
            Step::WaitLabel(c("Discard the edits"), 1),
        ),
        k("Discard the edits", Step::Click(c("Discard the edits"))),
        k("the rules editor closed", Step::WaitGone(title.clone())),
        // a class value: applied, and written by File › Save
        k("Design", Step::Click(c("Design"))),
        k("Design › Rules… again", Step::Click(c("Rules…"))),
        k("the rules editor is open again", Step::WaitLabel(title.clone(), 1)),
        k("settle (window shown)", Step::Frames(20)),
        k("tree › Width", Step::Click(c("Width rules"))),
        k(
            "Width_pwr still holds 0.5 mm",
            Step::WaitLabel(c("Min Width = 0.15 mm · Preferred Width = 0.5 mm"), 1),
        ),
        k("settle (grid shown)", Step::Frames(20)),
        k("tree › Width_pwr", Step::Click(c("Rule Width_pwr"))),
        k("settle (form shown)", Step::Frames(20)),
        k(
            "Width_pwr › Preferred Width field",
            Step::ClickField(c("Preferred Width field")),
        ),
        k(
            "Preferred Width › select all",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("Preferred Width › type 0.7", Step::Type(c("0.7"))),
        k(
            "Preferred Width › Enter",
            Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
        ),
        k(
            "the edit is pending",
            Step::WaitContains(c("Pending: 0 new, 1 changed, 0 deleted")),
        ),
        k("tree › Clearance", Step::Click(c("Clearance rules"))),
        k("settle (grid shown)", Step::Frames(20)),
        k("tree › Clearance_pwr", Step::Click(c("Rule Clearance_pwr"))),
        k("settle (form shown)", Step::Frames(20)),
        k(
            "Clearance_pwr › Minimum Clearance field",
            Step::ClickField(c("Minimum Clearance field")),
        ),
        k(
            "Clearance › select all",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("Clearance › type 0.7", Step::Type(c("0.7"))),
        k(
            "Clearance › Enter",
            Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
        ),
        k(
            "both edits are pending",
            Step::WaitContains(c("Pending: 0 new, 2 changed, 0 deleted")),
        ),
        k("Apply", Step::Click(c("Apply"))),
        k(
            "Apply names the values File › Save will write",
            Step::WaitContains(c(
                "Applied as one undo step (Edit Design Rules): 0 new, 2 changed, 0 deleted – File › Save writes 2 values into demo.kicad_pro: net class pwr clearance 0.3 → 0.7 mm; net class pwr track_width 0.5 → 0.7 mm",
            )),
        ),
        k("settle (line shown)", Step::Frames(20)),
        k("Cancel (nothing pending)", Step::Click(c("Cancel"))),
        k("the rules editor closed", Step::WaitGone(title.clone())),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: the board saved, two values of the project file changed",
            Step::WaitContains(c(
                "project file demo.kicad_pro: 2 values changed (net class pwr clearance 0.3 → 0.7 mm; net class pwr track_width 0.5 → 0.7 mm)",
            )),
        ),
        k("Design", Step::Click(c("Design"))),
        k("Design › Rules… after the save", Step::Click(c("Rules…"))),
        k("the rules editor is open", Step::WaitLabel(title.clone(), 1)),
        k("settle (window shown)", Step::Frames(20)),
        k("tree › Width", Step::Click(c("Width rules"))),
        k(
            "Width_pwr read again from the project file: 0.7 mm",
            Step::WaitLabel(c("Min Width = 0.15 mm · Preferred Width = 0.7 mm"), 1),
        ),
        k(
            "Width_Default untouched",
            Step::WaitLabel(c("Min Width = 0.15 mm · Preferred Width = 0.25 mm"), 1),
        ),
        k("tree › Clearance", Step::Click(c("Clearance rules"))),
        k(
            "Clearance_pwr read again from the project file: 0.7 mm",
            Step::WaitLabel(c("Clearance = 0.7 mm"), 1),
        ),
        k(
            "the default class and copper without a net keep 0.2 mm",
            Step::WaitLabel(c("Clearance = 0.2 mm"), 2),
        ),
        k("settle (grid shown)", Step::Frames(20)),
        k("Cancel", Step::Click(c("Cancel"))),
        k("the rules editor closed", Step::WaitGone(title)),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k(
            "the board closes without a question (it is saved)",
            Step::WaitTabGone(pcb.clone()),
        ),
        k("settle", Step::Frames(5)),
    ])
}

pub(super) fn kicad_pcb(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let pcb = c("demo.kicad_pcb");
    // world points in mil: the file's millimetres, Y up
    let mil = |x_mm: f64, y_mm: f64| (x_mm / 0.0254, -y_mm / 0.0254);
    let (vx, vy) = mil(118.0, 64.0);
    let (tx, ty) = mil(106.0, 57.46);
    let (rx, ry) = mil(110.0, 60.0);
    let (nx, ny) = mil(104.5, 70.5);
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows demo.kicad_pro",
            Step::WaitLabel(c("demo.kicad_pro"), 1),
        ),
        k(
            "Projects panel shows the board",
            Step::WaitLabel(pcb.clone(), 1),
        ),
        k(
            "status bar: three documents",
            Step::WaitLabel(
                c("Project demo – 3 documents · KiCad project · format 20230121"),
                1,
            ),
        ),
        k(
            "Projects › double-click demo.kicad_pcb",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("demo.kicad_pcb tab open", Step::WaitTab(pcb.clone())),
        k(
            "Messages: the file has no layer stack-up, default values are used",
            Step::WaitContains(c("no layer stack-up in the file")),
        ),
        k(
            "layer bar: the file's own layer names",
            Step::WaitLabel(c("Edge.Cuts"), 1),
        ),
        k("layer bar: F.Cu", Step::WaitLabel(c("F.Cu"), 1)),
        k("layer bar: B.Cu", Step::WaitLabel(c("B.Cu"), 1)),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "board: click the via at (118, 64) mm",
            Step::ClickWorld(pcb.clone(), vx, vy),
        ),
        k("pick list › the via", Step::ClickContains(c("Via "))), // Q-397: tracks end in it
        k("Properties shows Via", Step::WaitLabel(c("Via"), 1)),
        k(
            "board: click the track from J1 at (106, 57.46) mm",
            Step::ClickWorld(pcb.clone(), tx, ty),
        ),
        k("Properties shows Track", Step::WaitLabel(c("Track"), 1)),
        k(
            "board: click the part R1 between its pads",
            Step::ClickWorld(pcb.clone(), rx, ry),
        ),
        k(
            "Properties shows Component",
            Step::WaitLabel(c("Component"), 1),
        ),
        k(
            "Properties › Designator field holds R1",
            Step::ClickField(c("R1")),
        ),
        k(
            "Esc (field left)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "drag the via 2 mm down (document modified)",
            Step::DragWorld(pcb.clone(), (vx, vy), (vx, vy - 2.0 / 0.0254)),
        ),
        // Q-115: a KiCad board keeps placed points on its own grid of 1 nm – the 0.5 mm snap grid, Place ›
        // Via at (104.5, 70.5) mm: neither value is a whole number of 1e-4 mil, the length grid of a PcbDoc
        // (the nearest points of that grid are 104.49999928 / 70.50000124 mm); the test scripts check the
        // saved via
        k(
            "pointer on the board",
            Step::HoverWorld(pcb.clone(), nx, ny),
        ),
        k(
            "G opens the grid menu",
            Step::Key(egui::Key::G, egui::Modifiers::NONE),
        ),
        k("grid menu shown", Step::WaitLabel(c("Snap Grid"), 1)),
        k("grid menu › 0.5 mm", Step::Click(c("0.5 mm"))),
        k("grid menu closed", Step::WaitGone(c("Snap Grid X"))),
        k(
            "pointer on the board",
            Step::HoverWorld(pcb.clone(), nx, ny),
        ),
        k(
            "status bar: Grid 0.500mm",
            Step::WaitLabel(c("Grid 0.500mm"), 1),
        ),
        k("Place", Step::Click(c("Place"))),
        k("Place › Via", Step::Click(c("Via  P, V"))),
        k("the tool is Via", Step::WaitTool(c("BoardVia"))),
        k(
            "a via at (104.5, 70.5) mm",
            Step::ClickWorld(pcb.clone(), nx, ny),
        ),
        k("settle (via placed)", Step::Frames(5)),
        k(
            "Esc ends Place › Via",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "pointer on the board",
            Step::HoverWorld(pcb.clone(), nx, ny),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved as a KiCad board of the same format",
            Step::WaitContains(c("demo.kicad_pcb (KiCad format 20221018 kept: ")),
        ),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k("tab closed", Step::WaitTabGone(pcb.clone())),
        k("settle", Step::Frames(5)),
    ])
}

// QUEUE Q-120 part 4 (graphics, texts and zones saved into a KiCad board): the board of `sample_kicad_gfx`
// (install_steps.json fixture: the synthetic 7.0 board with its zone FILLED – the word `yes` and one
// `filled_polygon`). On the layer F.SilkS a line (101, 74) → (105, 74) mm and a string at (101, 60) mm are
// placed, the file's own text is dragged 2 mm up, the zone is dragged 2 mm right, a second zone is placed on
// F.Cu, the footprint R1 is copied and pasted (part 4c), Ctrl+S: the message says that two zones must be filled
// again in the other program. The test scripts check the saved file: the new lists in the file's own form,
// the moved text and outline, no stored fill, a third resistor footprint.
pub(super) fn kicad_gfx(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let pcb = c("demo.kicad_pcb");
    // world points in mil: the file's millimetres, Y up
    let mil = |x_mm: f64, y_mm: f64| (x_mm / 0.0254, -y_mm / 0.0254);
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let at = |name: &str, x: f64, y: f64| {
        let (wx, wy) = mil(x, y);
        k(name, Step::ClickWorld(pcb.clone(), wx, wy))
    };
    let hover = |x: f64, y: f64| {
        let (wx, wy) = mil(x, y);
        k(
            "pointer on the board",
            Step::HoverWorld(pcb.clone(), wx, wy),
        )
    };
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows the board",
            Step::WaitLabel(pcb.clone(), 1),
        ),
        k(
            "Projects › double-click demo.kicad_pcb",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("demo.kicad_pcb tab open", Step::WaitTab(pcb.clone())),
        // (the silk layers still carry the reference names in the layer bar – R-kicad §9a, open point)
        k(
            "layer bar: the silk layer",
            Step::WaitLabel(c("Top Overlay"), 1),
        ),
        k("settle (view fitted)", Step::Frames(10)),
        hover(104.0, 66.0),
        key("G opens the grid menu", egui::Key::G),
        k("grid menu shown", Step::WaitLabel(c("Snap Grid"), 1)),
        k("grid menu › 0.5 mm", Step::Click(c("0.5 mm"))),
        k("grid menu closed", Step::WaitGone(c("Snap Grid X"))),
        hover(104.0, 66.0),
        k(
            "status bar: Grid 0.500mm",
            Step::WaitLabel(c("Grid 0.500mm"), 1),
        ),
        k(
            "Top Overlay tab (F.SilkS): current layer",
            Step::Click(c("Top Overlay")),
        ),
        k(
            "the current layer is F.SilkS",
            Step::WaitCurrentLayer(pcb.clone(), c("Overlay(Top)")),
        ),
        k("Place", Step::Click(c("Place"))),
        k("Place › Line", Step::Click(c("Line  P, L"))),
        at("line start (101, 74) mm", 101.0, 74.0),
        at("line end (105, 74) mm", 105.0, 74.0),
    ];
    let (ex, ey) = mil(105.0, 74.0);
    v.extend([
        k(
            "right-click ends the line",
            Step::RightClickWorld(pcb.clone(), ex, ey),
        ),
        key("Esc leaves Place › Line", egui::Key::Escape),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Line (a graphic line, not a track)",
            Step::WaitLabel(c("Undo Place Line  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("Place", Step::Click(c("Place"))),
        k("Place › String", Step::Click(c("String  P, S"))),
        at("a string at (101, 60) mm", 101.0, 60.0),
        key("Esc leaves Place › String", egui::Key::Escape),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place String",
            Step::WaitLabel(c("Undo Place String  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
    ]);
    // part 4c: R1 copied and pasted 8 mm below itself – the copy is saved as a footprint list of its own (a
    // copy of R1's list under the next free reference R3)
    let (rx, ry) = mil(110.0, 60.0);
    let (px, py) = mil(110.0, 68.0);
    v.extend([
        k(
            "click the part R1 between its pads",
            Step::ClickWorld(pcb.clone(), rx, ry),
        ),
        k(
            "Properties shows Component",
            Step::WaitLabel(c("Component"), 1),
        ),
        k(
            "Ctrl+C copies R1",
            Step::Key(egui::Key::C, egui::Modifiers::COMMAND),
        ),
        k(
            "pointer 8 mm below R1",
            Step::HoverWorld(pcb.clone(), px, py),
        ),
        k(
            "Ctrl+V pastes a copy at the cursor",
            Step::Key(egui::Key::V, egui::Modifiers::COMMAND),
        ),
        k(
            "click places the floating paste",
            Step::ClickWorld(pcb.clone(), px, py),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Paste",
            Step::WaitLabel(c("Undo Paste  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
    ]);
    // the file's own text "Tracetium" (anchor = its middle at (115, 73) mm): dragged 2 mm up
    let (tx, ty) = mil(115.0, 73.0);
    v.extend([
        k(
            "click the file's text",
            Step::ClickWorld(pcb.clone(), tx, ty),
        ),
        k(
            "Properties shows the text (Text Height)",
            Step::WaitLabel(c("Text Height"), 1),
        ),
        k(
            "drag the text 2 mm up",
            Step::DragWorld(pcb.clone(), (tx, ty), (tx, ty + 2.0 / 0.0254)),
        ),
        k("settle", Step::Frames(5)),
    ]);
    // the zone of the file (B.Cu, (101, 51) … (116, 56) mm): a click on a free spot inside selects it
    let (zx, zy) = mil(113.0, 53.5);
    v.extend([
        k("B.Cu tab: current layer", Step::Click(c("B.Cu"))),
        k(
            "the current layer is B.Cu",
            Step::WaitCurrentLayer(pcb.clone(), c("Copper(1)")),
        ),
        k(
            "a click inside the zone selects it",
            Step::ClickWorld(pcb.clone(), zx, zy),
        ),
        k(
            "Properties shows Polygon Pour",
            Step::WaitLabel(c("Polygon Pour"), 1),
        ),
        k(
            "drag the zone 2 mm right",
            Step::DragWorld(pcb.clone(), (zx, zy), (zx + 2.0 / 0.0254, zy)),
        ),
        k("settle", Step::Frames(5)),
        k("F.Cu tab: current layer", Step::Click(c("F.Cu"))),
        k(
            "the current layer is F.Cu",
            Step::WaitCurrentLayer(pcb.clone(), c("Copper(0)")),
        ),
        k("Place", Step::Click(c("Place"))),
        k("Place › Polygon Pour", Step::Click(c("Polygon Pour  P, G"))),
    ]);
    for (x, y) in [(118.0, 66.0), (128.0, 66.0), (128.0, 74.0), (118.0, 74.0)] {
        v.push(at(
            &format!("click adds the pour corner ({x}, {y}) mm"),
            x,
            y,
        ));
    }
    v.extend([
        key("Esc closes the pour outline", egui::Key::Escape),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle (poured)", Step::Frames(5)),
        hover(104.0, 66.0),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved as a KiCad board of the same format",
            Step::WaitContains(c("demo.kicad_pcb (KiCad format 20221018 kept: ")),
        ),
        k(
            "Messages: the two zones must be filled again in the other program",
            Step::WaitContains(c("2 zones must be filled again in KiCad")),
        ),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k(
            "tab closed (the board is saved)",
            Step::WaitTabGone(pcb.clone()),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

// QUEUE Q-120 part 5 (Design › Update PCB Document on a KiCad project): `sample_kicad_eco` (install_steps.json
// fixtures) holds the synthetic two-sheet project, its board and a footprint library folder `syn.pretty`
// named by an `fp-lib-table`. The sheets have R1 … R4, the board R1, R2, J1 and H1: the Engineering Change
// Order window lists 13 rows – R3 and R4 with the library footprint R_0603, the links of R1 and R2, the pins
// and the two removals, which open disabled under the sentence that says why. Validate (11 passed, 2
// disabled), right-click › Enable All, Validate (13 passed), Execute (13 done), Close, Ctrl+S; Project ›
// Close Project, the project opened again by path: Update PCB Document says "no differences (4 components".
// The test scripts check the saved board (four linked `syn:R_0603` footprints, none of the removed two) and
// that the sheets and the library keep their bytes.
pub(super) fn kicad_eco(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let pcb = c("demo.kicad_pcb");
    let open = |what: &str| {
        vec![
            k("File", Step::Click(c("File"))),
            k(
                "File › Open Project by Path…",
                Step::Click(c("Open Project by Path…")),
            ),
            k("Open Project › path field", Step::ClickTextInput),
            k(
                "Ctrl+A selects the old path",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k(
                "Open Project › type the .kicad_pro path",
                Step::Type(pro.clone()),
            ),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(what, Step::WaitLabel(pcb.clone(), 1)),
        ]
    };
    let update = || {
        vec![
            k("Design", Step::Click(c("Design"))),
            k(
                "Design › Update PCB Document demo.kicad_pcb",
                Step::Click(c("Update PCB Document demo.kicad_pcb")),
            ),
        ]
    };
    let mut v = open("Projects panel shows the board");
    v.extend([
        k(
            "Projects › double-click demo.kicad_pcb",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("demo.kicad_pcb tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
    ]);
    v.extend(update());
    v.extend([
        k(
            "Engineering Change Order window open",
            Step::WaitLabel(c("Validate Changes"), 1),
        ),
        k(
            "two of the board's four footprints would go: the sentence above the list",
            Step::WaitLabel(
                c("The schematic produced 4 components; 2 removals are proposed – enable them only if this is intended."),
                1,
            ),
        ),
        k(
            "Add Components: R3 with the library footprint",
            Step::WaitLabel(c("R3 (R_0603)"), 1),
        ),
        k(
            "Add Components: R4 with the library footprint",
            Step::WaitLabel(c("R4 (R_0603)"), 1),
        ),
        k(
            "Add Pins To Nets: the sheet's own net name",
            Step::WaitLabel(c("R3-1 to /VOUT"), 1),
        ),
        k(
            "Remove Pins From Nets: the connector's pin",
            Step::WaitLabel(c("J1-1 from VIN"), 1),
        ),
        k("Validate Changes", Step::Click(c("Validate Changes"))),
        k(
            "Check: the two removals are left out",
            Step::WaitLabel(c("Validate Changes: 11 passed, 0 failed, 2 disabled"), 1),
        ),
        // (the two disabled rows are at the end of the list, below the fold of the window)
        k(
            "right-click the row H1-1 from GND",
            Step::RightClick(c("H1-1 from GND")),
        ),
        k("row menu › Enable All", Step::Click(c("Enable All"))),
        k("the row menu is closed", Step::WaitGone(c("Enable All"))),
        k("Validate Changes", Step::Click(c("Validate Changes"))),
        k(
            "Check: every row passed",
            Step::WaitLabel(c("Validate Changes: 13 passed, 0 failed"), 1),
        ),
        k("Execute Changes", Step::Click(c("Execute Changes"))),
        k(
            "Done: every row done",
            Step::WaitLabel(c("Execute Changes: 13 done, 0 failed"), 1),
        ),
        k(
            "Execute Changes is disabled after the run",
            Step::WaitEnabled(c("Execute Changes"), false),
        ),
        k("Close", Step::Click(c("Close"))),
        k("the window is closed", Step::WaitGone(c("Validate Changes"))),
        k("the board is in front", Step::WaitTab(pcb.clone())),
        k("settle (board drawn)", Step::Frames(10)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows ONE undo step for the whole change order",
            Step::WaitLabel(c("Undo Update PCB Document  Ctrl+Z"), 1),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved as a KiCad board of the same format",
            Step::WaitContains(c("demo.kicad_pcb (KiCad format 20221018 kept: ")),
        ),
        k("Project menu", Step::Click(c("Project"))),
        k("Project › Close Project", Step::Click(c("Close Project"))),
        k("demo.kicad_pcb tab closed", Step::WaitTabGone(pcb.clone())),
        k(
            "Projects no longer lists the board (project closed)",
            Step::WaitGone(pcb.clone()),
        ),
    ]);
    v.extend(open("Projects panel shows the board again"));
    v.extend(update());
    v.extend([
        k(
            "after save and reopen: no differences, four components",
            Step::WaitPrefix(c(
                "Update PCB Document demo.kicad_pcb: no differences (4 components",
            )),
        ),
        k(
            "no Engineering Change Order window",
            Step::WaitGone(c("Validate Changes")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

// QUEUE Q-094 (a board with a writing defect of the other program): `glued.kicad_pcb` (install_steps.json
// fixture, format 20260206) holds `(curved_edges no)filter_ratio 0.9)` in the teardrops of two pads – an opening
// parenthesis is missing, as a 9.0 release of the other program wrote it, and its own tools load such a file.
// The board opens alone by path and shows in the board editor; the via is dragged 2 mm down and Ctrl+S
// saves the KiCad board: the test scripts check that the two defect places kept their bytes and that nothing
// before the tracks changed.
pub(super) fn kicad_glued(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let path = std::path::Path::new(arg)
        .parent()
        .map(|d| d.join("glued.kicad_pcb"))
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let pcb = c("glued.kicad_pcb");
    // world points in mil: the file's millimetres, Y up
    let mil = |x_mm: f64, y_mm: f64| (x_mm / 0.0254, -y_mm / 0.0254);
    let (vx, vy) = mil(118.0, 64.0);
    let (rx, ry) = mil(110.0, 60.0);
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k(
            "Open Project › type the path of the board",
            Step::Type(path),
        ),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "the board opened alone",
            Step::WaitLabel(c("Project glued – 1 documents · KiCad project"), 1),
        ),
        k("glued.kicad_pcb tab open", Step::WaitTab(pcb.clone())),
        k(
            "layer bar: the file's own layer names",
            Step::WaitLabel(c("Edge.Cuts"), 1),
        ),
        k("layer bar: F.Cu", Step::WaitLabel(c("F.Cu"), 1)),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "board: click the part R1 (its pads hold the defect) between its pads",
            Step::ClickWorld(pcb.clone(), rx, ry),
        ),
        k(
            "Properties shows Component",
            Step::WaitLabel(c("Component"), 1),
        ),
        k(
            "Properties › Designator field holds R1",
            Step::ClickField(c("R1")),
        ),
        k(
            "Esc (field left)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "board: click the via at (118, 64) mm",
            Step::ClickWorld(pcb.clone(), vx, vy),
        ),
        k("pick list › the via", Step::ClickContains(c("Via "))), // Q-397: tracks end in it
        k("Properties shows Via", Step::WaitLabel(c("Via"), 1)),
        k(
            "drag the via 2 mm down (document modified)",
            Step::DragWorld(pcb.clone(), (vx, vy), (vx, vy - 2.0 / 0.0254)),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved as a KiCad board of the same format",
            Step::WaitContains(c("glued.kicad_pcb (KiCad format 20260206 kept: ")),
        ),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k("tab closed", Step::WaitTabGone(pcb.clone())),
        k("settle", Step::Frames(5)),
    ])
}

// QUEUE Q-094 phase 6 (a footprint moved to the other side of a KiCad board): the KiCad sample in a folder of
// its own – R1 (front) is selected and Properties › Layer set to Bottom Layer, R2 (back) to Top Layer, then
// Ctrl+S: demo.kicad_pcb is the patched KiCad file, each footprint written as a footprint of its new side (the
// test scripts read the file).
pub(super) fn kicad_flip(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let pro = dir.join("demo.kicad_pro").to_string_lossy().into_owned();
    let pcb = c("demo.kicad_pcb");
    // world points in mil: the file's millimetres, Y up
    let mil = |x_mm: f64, y_mm: f64| (x_mm / 0.0254, -y_mm / 0.0254);
    let (r1x, r1y) = mil(110.0, 60.0);
    let (r2x, r2y) = mil(120.0, 60.0);
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .kicad_pro path", Step::Type(pro)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows the board",
            Step::WaitLabel(pcb.clone(), 1),
        ),
        k(
            "Projects › double-click demo.kicad_pcb",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("demo.kicad_pcb tab open", Step::WaitTab(pcb.clone())),
        k("layer bar: F.Cu", Step::WaitLabel(c("F.Cu"), 1)),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "board: click the part R1 between its pads",
            Step::ClickWorld(pcb.clone(), r1x, r1y),
        ),
        k(
            "Properties shows Component",
            Step::WaitLabel(c("Component"), 1),
        ),
        k(
            "Properties › Designator field holds R1",
            Step::ClickField(c("R1")),
        ),
        k(
            "Esc (field left)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "Properties › Layer combo (Top Layer)",
            Step::Click(c("Top Layer")),
        ),
        k("Layer › Bottom Layer", Step::Click(c("Bottom Layer"))),
        k(
            "Properties › Layer shows Bottom Layer",
            Step::WaitLabel(c("Bottom Layer"), 1),
        ),
        k(
            "board: click the part R2 (on the back) between its pads",
            Step::ClickWorld(pcb.clone(), r2x, r2y),
        ),
        k(
            "Properties › Designator field holds R2",
            Step::ClickField(c("R2")),
        ),
        k(
            "Esc (field left)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k(
            "Properties › Layer combo (Bottom Layer)",
            Step::Click(c("Bottom Layer")),
        ),
        k("Layer › Top Layer", Step::Click(c("Top Layer"))),
        k(
            "Properties › Layer shows Top Layer",
            Step::WaitLabel(c("Top Layer"), 1),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::CTRL)),
        k(
            "Messages: saved as a KiCad board of the same format, two footprints changed",
            Step::WaitContains(c(
                "demo.kicad_pcb (KiCad format 20221018 kept: 2 changed, 0 added, 0 removed",
            )),
        ),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k("tab closed", Step::WaitTabGone(pcb.clone())),
        k("settle", Step::Frames(5)),
    ])
}
