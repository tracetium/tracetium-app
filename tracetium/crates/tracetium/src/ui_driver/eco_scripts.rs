//! ui-driver scripts of the engineering change order with library bodies (moved out of ui_driver.rs for the G23
//! size ceiling, G22 module split).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "ecobodies" | "ecoturn" | "ecoarcs" | "bodies2d" => bodies(name, arg),
        "diffrules" => rule_differences(arg),
        "econetnames" => net_names(arg),
        _ => None,
    }
}

/// `ecobodies` (QUEUE Q-096 phase 5), `ecoturn` (QUEUE Q-319), `ecoarcs` (QUEUE Q-321) and `bodies2d` (QUEUE Q-437)
/// on a fresh sample folder given as `arg`.
pub(super) fn bodies(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-096 phase 5: a footprint placed from a library comes with its vias and 3D bodies. The
    // library SampleBody.PcbLib of the sample folder is added with Projects › Add Existing to Project…;
    // R1 gets the footprint C0603M in Properties (a 3D body that names a STEP model embedded in the
    // library): Design › Update PCB Document lists Change Component Footprints (1) "R1: R0603 -> C0603M",
    // Validate (1 passed), Execute (1 done), Close; the 3D view of the board draws ONE body before
    // anything is saved (the model comes from the library records kept with the part); File › Save All;
    // the 3D view still draws one body (the model is embedded in the board file now). Then R1 gets
    // R0603B (one via, an extruded body, a cylinder): "R1: C0603M -> R0603B", the 3D view draws TWO
    // bodies, Save All, Close Project; reopened by path the comparison finds no differences
    // (install_test checks the saved Demo.PcbDoc: R1 with the pattern R0603B, two via records – the
    // sample's own and the footprint's with R1's component index –, two body records in both body
    // streams and ONE embedded model with its data stream).
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
    // Q-207: absolute – a relative path typed into the window means "relative to the project folder",
    // and the sample folder may be given relative to the working directory (rust.yml)
    let lib = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.join("SampleBody.PcbLib"))
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let update = || {
        vec![
            k("Design", Step::Click(c("Design"))),
            k(
                "Design › Update PCB Document Demo.PcbDoc",
                Step::Click(c("Update PCB Document Demo.PcbDoc")),
            ),
        ]
    };
    let to_sheet = || {
        vec![
            k(
                "Projects › double-click Child.SchDoc",
                Step::DoubleClick(c("Child.SchDoc"), false),
            ),
            k("Child.SchDoc tab in front", Step::WaitTab(sch.clone())),
            k("settle (view fitted)", Step::Frames(10)),
        ]
    };
    let open = |what: &str| {
        let mut v = vec![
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
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(what, Step::WaitLabel(c("Child.SchDoc"), 1)),
        ];
        v.extend(to_sheet());
        v
    };
    let save_all = || {
        vec![
            k("File", Step::Click(c("File"))),
            k("File › Save All", Step::Click(c("Save All"))),
            k("File", Step::Click(c("File"))),
            k(
                "File › Save All is disabled after saving",
                Step::WaitEnabled(c("Save All"), false),
            ),
            key("close the menu (Escape)", egui::Key::Escape),
        ]
    };
    // R1's footprint `from` → `to` in Properties, transferred to the board (one row)
    let change = |from: &str, to: &str| {
        let mut v = to_sheet();
        v.extend([
            k(
                "sheet: click R1's body (3000,3000) mil",
                Step::ClickWorld(sch.clone(), 3000.0, 3000.0),
            ),
            k(
                "Properties shows the part's Footprint row",
                Step::WaitLabel(c("Footprint"), 1),
            ),
            k(
                &format!("Properties › Footprint field ({from})"),
                Step::ClickField(c(from)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            key("End", egui::Key::End),
        ]);
        for _ in 0..from.len() {
            v.push(key("Backspace", egui::Key::Backspace));
        }
        v.extend([
            k(&format!("type {to}"), Step::Type(to.to_string())),
            key("Enter applies the field", egui::Key::Enter),
            k("settle", Step::Frames(5)),
        ]);
        v.extend(update());
        v.extend([
            k(
                "the Engineering Change Order window is open",
                Step::WaitLabel(c("Validate Changes"), 1),
            ),
            k(
                "group Change Component Footprints (1)",
                Step::WaitLabel(c("Change Component Footprints (1)"), 1),
            ),
            k(
                &format!("row R1: {from} -> {to}"),
                Step::WaitLabel(c(&format!("R1: {from} -> {to}")), 1),
            ),
            k("Validate Changes", Step::Click(c("Validate Changes"))),
            k(
                "Check: the row passed",
                Step::WaitLabel(c("Validate Changes: 1 passed, 0 failed"), 1),
            ),
            k("Execute Changes", Step::Click(c("Execute Changes"))),
            k(
                "Done: the row is done",
                Step::WaitLabel(c("Execute Changes: 1 done, 0 failed"), 1),
            ),
            k(
                "no note about left-out 3D bodies",
                Step::WaitGone(c(&format!(
                    "footprint {to}: 1 3D body object(s) of the library footprint were not placed (the library keeps them in an older record form that this version does not transfer to a board)"
                ))),
            ),
            k("Close", Step::Click(c("Close"))),
            k("the window is closed", Step::WaitGone(c("Validate Changes"))),
            k("the board came to the front", Step::WaitTab(pcb.clone())),
            k("settle (board fitted)", Step::Frames(10)),
        ]);
        v
    };
    // the 3D view of the board draws `n` bodies, `bottom` of them on the bottom side (Q-249); back to 2D
    let bodies_3d = |n: usize, bottom: usize, what: &str| {
        vec![
            k("layer bar › 3D", Step::Click(c("3D"))),
            k(
                what,
                Step::WaitContains(c(&format!("triangles · {n} bodies"))),
            ),
            k(
                "3D view: bodies on the bottom side",
                Step::WaitContains(format!(" · {bottom} bottom bodies")),
            ),
            k("settle", Step::Frames(10)),
            k("layer bar › 2D", Step::Click(c("2D"))),
            k("2D again", Step::WaitGone(c("3D view · building"))),
            k(
                "Active Bar over the 2D board",
                Step::WaitLabel(c("Active Bar: Interactive Routing"), 1),
            ),
            k("settle", Step::Frames(5)),
        ]
    };
    let mut v = open("Projects panel lists Child.SchDoc");
    v.extend([
        k(
            "Projects › right-click the project",
            Step::RightClick(c("Demo.PrjPcb project")),
        ),
        k(
            "context › Add Existing to Project…",
            Step::Click(c("Add Existing to Project…")),
        ),
        k(
            "Add Existing to Project window",
            Step::WaitLabel(c("Add Existing to Project"), 1),
        ),
        k("Path field", Step::ClickFieldRightOf(c("Path"))),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "type the library of the project folder",
            Step::Type(lib.clone()),
        ),
        k("Add enabled", Step::WaitEnabled(c("Add"), true)),
        k("Add", Step::Click(c("Add"))),
        k(
            "window closed",
            Step::WaitGone(c("Add Existing to Project")),
        ),
        k(
            "Messages: Added SampleBody.PcbLib",
            Step::WaitPrefix(c("Added SampleBody.PcbLib to project")),
        ),
    ]);
    if name == "bodies2d" {
        v.extend(change("R0603", "R0603B"));
        v.extend(body_scripts::look(&pcb));
        return Some(v);
    }
    if name == "ecoturn" || name == "ecoarcs" {
        // QUEUE Q-321 (`ecoarcs`): the same with R0603A – ONE older-form body whose corners are 10 mil arcs
        // (install_test checks the saved board: R1 on the bottom, the body record with ISSHAPEBASED=TRUE,
        // BODYPROJECTION=1, MODEL.3D.ROTZ=0.000, the same text in both body streams, the plain ring polygonized
        // (24 points) and the shape-based twin with its 8 vertices, 4 of them arcs, plus the closing vertex)
        let (fp, n, what) = if name == "ecoarcs" {
            ("R0603A", 1, "the arc-cornered body")
        } else {
            ("R0603B", 2, "both bodies")
        };
        // QUEUE Q-319: R1 gets R0603B (a via, an extruded body, a cylinder) as in `ecobodies`; on the board R1 is
        // dragged by its pad with the button held, Space turns it 90°, L flips it to the bottom, the button is let
        // go (Properties › Layer shows Bottom Layer); the 3D view draws both bodies, Save All, Close Project,
        // reopened by path the 3D view of the saved board still draws both bodies (install_test checks the saved
        // Demo.PcbDoc: R1 on the bottom and turned, the extruded body record with MODEL.3D.ROTZ=0.000 and
        // BODYPROJECTION=1 and the same text in both body streams, a new MODELID unlike the library's)
        v.extend(change("R0603", fp));
        v.extend([
            k(
                "board: press on R1's pad and drag 200 mil down (button held)",
                Step::DragWorldHold(pcb.clone(), (570.0, 600.0), (570.0, 800.0)),
            ),
            k("settle (part on the cursor)", Step::Frames(5)),
            key("Space turns the part 90°", egui::Key::Space),
            k("settle", Step::Frames(3)),
            key("L flips the part to the bottom", egui::Key::L),
            k("settle", Step::Frames(3)),
            k(
                "board: release the button",
                Step::ReleaseWorld(pcb.clone(), 570.0, 800.0),
            ),
            k("settle", Step::Frames(5)),
            k(
                "Properties › Layer shows Bottom Layer",
                Step::WaitLabel(c("Bottom Layer"), 2),
            ),
        ]);
        v.extend(bodies_3d(
            n,
            n,
            &format!("3D view: {what} of the turned and flipped R1 drawn"),
        ));
        v.extend(save_all());
        v.extend([
            k("Project menu", Step::Click(c("Project"))),
            k("Project › Close Project", Step::Click(c("Close Project"))),
            k("Demo.PcbDoc tab closed", Step::WaitTabGone(pcb.clone())),
            k(
                "Projects no longer lists Child.SchDoc (project closed)",
                Step::WaitGone(sch.clone()),
            ),
        ]);
        v.extend(open("Projects panel lists Child.SchDoc again"));
        v.extend([
            k(
                "Projects › double-click Demo.PcbDoc",
                Step::DoubleClick(c("Demo.PcbDoc"), false),
            ),
            k("Demo.PcbDoc tab in front", Step::WaitTab(pcb.clone())),
            k("settle", Step::Frames(10)),
        ]);
        v.extend(bodies_3d(
            n,
            n,
            &format!("3D view of the reopened board: {what} of R1 drawn"),
        ));
        return Some(v);
    }
    // --- a 3D body with an embedded STEP model ---
    v.extend(change("R0603", "C0603M"));
    v.extend(bodies_3d(
        1,
        0,
        "3D view before the save: the STEP body of R1 is drawn (model from the library records)",
    ));
    v.extend(save_all());
    v.extend([
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(c("Demo.PcbDoc"), false),
        ),
        k("Demo.PcbDoc tab in front", Step::WaitTab(pcb.clone())),
        k("settle", Step::Frames(10)),
    ]);
    v.extend(bodies_3d(
        1,
        0,
        "3D view after the save: the STEP body is drawn (model embedded in the board file)",
    ));
    // --- a via, an extruded body and a cylinder ---
    v.extend(change("C0603M", "R0603B"));
    v.extend(bodies_3d(
        2,
        0,
        "3D view: the two bodies of R0603B are drawn",
    ));
    v.extend(save_all());
    v.extend([
        k("Project menu", Step::Click(c("Project"))),
        k("Project › Close Project", Step::Click(c("Close Project"))),
        k("Demo.PcbDoc tab closed", Step::WaitTabGone(pcb.clone())),
        k(
            "Projects no longer lists Child.SchDoc (project closed)",
            Step::WaitGone(sch.clone()),
        ),
    ]);
    v.extend(open("Projects panel lists Child.SchDoc again"));
    v.extend(update());
    v.extend([
        k(
            "after save and reopen: no differences",
            Step::WaitPrefix(c(
                "Update PCB Document Demo.PcbDoc: no differences (1 components",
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

/// `diffrules` (QUEUE Q-303) on a fresh sample folder given as `arg`, Child.SchDoc patched: its directive sits on the
/// SIG wire at (4500,2000) mil and its rule parameter (UniqueID RUL) is a Width rule W, max 25 mil. Project Options:
/// Generate Rooms of Child.SchDoc on. Project › Show Differences… lists Extra Rules (1) and Extra Room Definitions (1)
/// on the schematic side; both go to the board, ONE change order, 2 done, no differences. Design › Rules…: W gets
/// max 0.7 mm; Generate Rooms off: Changed Rule (1) with both values and Extra Room Definitions (1) on the board side –
/// their ECO Decision offers no board update and says why. The directive deleted: Extra Rules (1) on the board side.
/// Save All (install_test checks the saved board and sheet).
pub(super) fn rule_differences(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let to = |doc: &str| {
        vec![
            k(
                &format!("Projects › double-click {doc}"),
                Step::DoubleClick(c(doc), false),
            ),
            k(&format!("{doc} tab in front"), Step::WaitTab(c(doc))),
            k("settle (view fitted)", Step::Frames(10)),
        ]
    };
    let rooms = |state: &str| {
        vec![
            k("Project menu", Step::Click(c("Project"))),
            k(
                "Project › Project Options…",
                Step::Click(c("Project Options…")),
            ),
            k(
                "tab Class Generation",
                Step::WaitLabel(c("2 of 2 sheets give a component class"), 1),
            ),
            k(
                &format!("Generate Rooms of the second sheet (Child.SchDoc) {state}"),
                Step::ClickNth(c("Generate Rooms"), 1),
            ),
            k(
                "1 option changed",
                Step::WaitLabel(c("1 option changed – OK writes the project file"), 1),
            ),
            k("OK", Step::Click(c("OK"))),
            k(
                "the window is closed",
                Step::WaitGone(c("Project Options – Demo.PrjPcb")),
            ),
        ]
    };
    let compare = || {
        vec![
            k("Project menu", Step::Click(c("Project"))),
            k(
                "Project › Show Differences…",
                Step::Click(c("Show Differences…")),
            ),
        ]
    };
    let see = |text: &str| k(text, Step::WaitLabel(c(text), 1));
    let close = || {
        vec![
            k("Close", Step::Click(c("Close"))),
            k(
                "the Differences window is closed",
                Step::WaitGone(c("Report Differences…")),
            ),
        ]
    };
    // the n-th difference cannot go to the board; its ECO Decision window says why
    let refused = |n: usize, why: &str| {
        vec![
            k(
                "Decision of the difference",
                Step::ClickNth(c("No Updates"), n),
            ),
            see("ECO Decision"),
            k(
                "the board cannot be updated",
                Step::WaitEnabled(c("→ update Demo.PcbDoc"), false),
            ),
            k(why, Step::WaitContains(c(why))),
            key("ECO Decision › Escape", egui::Key::Escape),
            k("ECO Decision closed", Step::WaitGone(c("ECO Decision"))),
        ]
    };
    let room = "Room Child (Scope=InComponentClass('Child'))";
    let rule = "W (Scope=InNet('SIG'))";
    let mut v = vec![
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
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel lists Child.SchDoc",
            Step::WaitLabel(sch.clone(), 1),
        ),
    ];
    v.extend(to("Child.SchDoc"));
    v.extend(rooms("on"));
    // missing on the board: the schematic side is filled, the board can be updated
    v.extend(compare());
    v.extend([
        see("Extra Rules (1)"),
        see(rule),
        see("Extra Room Definitions (1)"),
        see(room),
    ]);
    // a decided row shows the same text as the button of the ECO Decision window, which is drawn after the rows
    for (n, what) in ["rule", "room"].into_iter().enumerate() {
        v.extend([
            k(
                &format!("Decision of the {what}"),
                Step::ClickNth(c("No Updates"), 0),
            ),
            see("ECO Decision"),
            k(
                &format!("the {what} goes to the board"),
                Step::ClickNth(c("→ update Demo.PcbDoc"), n),
            ),
            k("ECO Decision closed", Step::WaitGone(c("ECO Decision"))),
        ]);
    }
    v.extend([
        k(
            "Create Engineering Change Order…",
            Step::Click(c("Create Engineering Change Order…")),
        ),
        see("Add Rooms (1)"),
        see("Add Rules (1)"),
        k("Execute Changes", Step::Click(c("Execute Changes"))),
        see("Execute Changes: 2 done, 0 failed"),
        k("Close", Step::Click(c("Close"))),
        k(
            "the window is closed",
            Step::WaitGone(c("Validate Changes")),
        ),
    ]);
    v.extend(compare());
    v.push(k(
        "no differences after the change order",
        Step::WaitPrefix(c(
            "Show Differences: Demo.PrjPcb and Demo.PcbDoc have no differences",
        )),
    ));
    // the board's rule changed, the room switched off
    v.extend(to("Demo.PcbDoc"));
    v.extend([
        k("Design", Step::Click(c("Design"))),
        k("Design › Rules…", Step::Click(c("Rules…"))),
        k(
            "the rules editor is open",
            Step::WaitLabel(c("Row Clearance"), 1),
        ),
        k("settle (window shown)", Step::Frames(20)),
        k("tree › Width", Step::Click(c("Width rules"))),
        k(
            "Width lists the directive's rule",
            Step::WaitLabel(c("Row W"), 1),
        ),
        k("tree › W", Step::Click(c("Rule W"))),
        k("settle (form shown)", Step::Frames(20)),
        k("Max Width › field", Step::ClickField(c("Max Width field"))),
        k(
            "Max Width › select all",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("Max Width › type 0.7", Step::Type(c("0.7"))),
        key("Max Width › Enter", egui::Key::Enter),
        k("settle (value taken)", Step::Frames(10)),
        k("OK", Step::Click(c("OK"))),
        k(
            "the rules editor closed",
            Step::WaitGone(c("PCB Rules and Constraints Editor [mm] – Demo.PcbDoc")),
        ),
    ]);
    v.extend(rooms("off"));
    v.extend(compare());
    v.extend([
        see("Changed Rule (1)"),
        see("W: MAXLIMIT=25mil"),
        k(
            "the board side shows its own value",
            Step::WaitLabel(c("W: MAXLIMIT=27.5591mil"), 1),
        ),
        see("Extra Room Definitions (1)"),
        see(room),
    ]);
    v.extend(refused(0, "Update PCB does not remove rooms"));
    v.extend(refused(
        1,
        "Update PCB does not change a rule the board already has",
    ));
    v.extend(close());
    // the directive deleted: its rule is on the board side only
    v.extend(to("Child.SchDoc"));
    v.extend([
        k(
            "sheet: click the directive beside the wire",
            Step::ClickWorld(sch.clone(), 4500.0, 2050.0),
        ),
        k("one object is selected", Step::WaitSelected(sch.clone(), 1)),
        key("Delete", egui::Key::Delete),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(compare());
    v.extend([see("Extra Rules (1)"), see(rule)]);
    v.extend(refused(0, "Update PCB does not remove rules"));
    v.extend(close());
    v.extend([
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save All is disabled after saving",
            Step::WaitEnabled(c("Save All"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("Demo.PcbDoc is still open", Step::WaitTab(pcb)),
    ]);
    Some(v)
}

/// Two texts replaced on the sheets, so that SIG gets the name GND gives up in the same update (review of PR 226):
/// Edit › Replace Text…: GND by VSS (the power port of Child.SchDoc), SIG by GND (the port and the net label), then
/// Design › Update PCB Document: both Change Net Names rows pass Validate and are done, Save All, no differences.
/// install_test reads the two names from the saved board.
fn net_names(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let none = egui::Modifiers::NONE;
    let child = c("Child.SchDoc");
    let press = |name: &str| k(name, Step::Click(c(name)));
    let shown = |text: &str| k(&format!("shown: {text}"), Step::WaitLabel(c(text), 1));
    let says = |text: &str| k(&format!("Messages: {text}"), Step::WaitPrefix(c(text)));
    let replace = |find: &str, with: &str| {
        vec![
            k("Ctrl+H", Step::Key(egui::Key::H, egui::Modifiers::COMMAND)),
            shown("Text to find"),
            k("settle (the field has the keyboard)", Step::Frames(3)),
            k(&format!("Text to find: {find}"), Step::Type(c(find))),
            k("Tab to Replace with", Step::Key(egui::Key::Tab, none)),
            k("settle", Step::Frames(3)),
            k(
                "select the old text",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k(&format!("Replace with: {with}"), Step::Type(c(with))),
        ]
    };
    let mut v = vec![
        press("File"),
        press("Open Project by Path…"),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        press("Open"),
        shown("Demo.PrjPcb"),
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(child.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(child)),
        k("settle (view fitted)", Step::Frames(10)),
    ];
    v.extend(replace("GND", "VSS"));
    v.extend([
        press("Match Case"),
        press("Prompt On Replace"),
        press("Replace All"),
        says("Replace Text Demo: \"GND\" → \"VSS\" – 1 text changed on 1 sheet"),
        k("Esc closes the window", Step::Key(egui::Key::Escape, none)),
        k("Replace Text gone", Step::WaitGone(c("Text to find"))),
    ]);
    v.extend(replace("SIG", "GND"));
    v.extend([
        press("Replace All"),
        says("Replace Text Demo: \"SIG\" → \"GND\" – 2 texts changed on 2 sheets"),
        k("Esc closes the window", Step::Key(egui::Key::Escape, none)),
        k("Replace Text gone", Step::WaitGone(c("Text to find"))),
        press("Design"),
        press("Update PCB Document Demo.PcbDoc"),
        shown("Change Net Names (2)"),
        shown("GND -> VSS"),
        shown("SIG -> GND"),
        press("Validate Changes"),
        shown("Validate Changes: 2 passed, 0 failed"),
        press("Execute Changes"),
        shown("Execute Changes: 2 done, 0 failed"),
        press("Close"),
        k(
            "the window is closed",
            Step::WaitGone(c("Validate Changes")),
        ),
        press("File"),
        press("Save All"),
        press("Design"),
        press("Update PCB Document Demo.PcbDoc"),
        says("Update PCB Document Demo.PcbDoc: no differences"),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
