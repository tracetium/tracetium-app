//! The ui-script of the mechanical parts of a multi-board assembly.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "mbpart" => Some(add_a_part(arg)),
        "mbplug" => Some(cable_to_a_part(arg)),
        _ => None,
    }
}

/// File › Open Project by Path… Stack.TrMbd (written by the install test) → Assembly › Add Mechanical Part… → the
/// STEP file in the folder of the assembly, twice → Del removes the second one → Show: 3D → Properties give the first
/// one a name, a colour, 40 % opacity and the place Z 60 mm, each one undo step → a colour that is none is refused with
/// the reason → File › Save → Export STEP → Assembly BOM. The install tests read the saved assembly and both exports.
fn add_a_part(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |what: &str, key: egui::Key| k(what, Step::Key(key, egui::Modifiers::NONE));
    let settle = || k("settle", Step::Frames(3));
    let file = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .with_file_name("Stack.TrMbd")
        .to_string_lossy()
        .into_owned();
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .TrMbd path", Step::Type(file)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k("Stack.TrMbd tab", Step::WaitTab(c("Stack.TrMbd"))),
        k(
            "no mechanical parts yet",
            Step::WaitLabel(c("Mechanical Parts (0)"), 1),
        ),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "Assembly › Add Mechanical Part…",
            Step::Click(c("Add Mechanical Part…")),
        ),
        k(
            "the STEP file in the folder of the assembly",
            Step::Click(c("Mechanics/Case.step")),
        ),
        k("it is a part", Step::WaitLabel(c("Added Case"), 1)),
        settle(),
        k("the same file again", Step::ClickTextInput),
        k("type its path", Step::Type(c("Mechanics/Case.step"))),
        k("Add Part", Step::Click(c("Add Part"))),
        k(
            "with a name of its own",
            Step::WaitLabel(c("Added Case 2"), 1),
        ),
        k("Close", Step::Click(c("Close"))),
        k(
            "both are in the table",
            Step::WaitLabel(c("Mechanical Parts (2)"), 1),
        ),
        settle(),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "Assembly › Remove Mechanical Part",
            Step::Click(c("Remove Mechanical Part  Del")),
        ),
        k(
            "one part is left",
            Step::WaitLabel(c("Mechanical Parts (1)"), 1),
        ),
        k("its row", Step::Click(c("Part Case"))),
        settle(),
        k("Show: 3D", Step::Click(c("3D"))),
        k(
            "the box is drawn with the boards",
            Step::WaitValue(
                c("Assembly 3D view"),
                c(
                    "2 boards, bounds X -0.8..185 Y -80..0.4 Z -0.035..4.67 mm, 1 mechanical part · yaw -30° pitch +55°",
                ),
            ),
        ),
    ];
    for (field, text, undo) in [
        ("Part name", "Housing", "Undo Rename Part Case  Ctrl+Z"),
        (
            "Part colour",
            "#c04020",
            "Undo Set Colour of Housing  Ctrl+Z",
        ),
        ("Part opacity", "40", "Undo Set Opacity of Housing  Ctrl+Z"),
        ("Placement Z", "60", "Undo Move Housing  Ctrl+Z"),
    ] {
        v.extend([
            k(&format!("Properties: {field}"), Step::ClickField(c(field))),
            k("Ctrl+A", Step::Key(egui::Key::A, egui::Modifiers::COMMAND)),
            k(&format!("type {text}"), Step::Type(c(text))),
            key("Enter", egui::Key::Enter),
            settle(),
            k("Edit", Step::Click(c("Edit"))),
            k("one undo step", Step::WaitLabel(c(undo), 1)),
            key("close the menu (Escape)", egui::Key::Escape),
            settle(),
        ]);
    }
    v.extend([
        k(
            "the box is 60 mm up",
            Step::WaitValue(
                c("Assembly 3D view"),
                c(
                    "2 boards, bounds X -0.8..185 Y -80..0.4 Z -0.035..60.45 mm, 1 mechanical part · yaw -30° pitch +55°",
                ),
            ),
        ),
        k("nothing collides", Step::WaitLabel(c("No collisions"), 1)),
        k(
            "Properties: Part opacity",
            Step::ClickField(c("Part opacity")),
        ),
        k("Ctrl+A", Step::Key(egui::Key::A, egui::Modifiers::COMMAND)),
        k("type 0", Step::Type(c("0"))),
        key("Enter", egui::Key::Enter),
        k(
            "refused with the reason",
            Step::WaitLabel(c("Type a number from 1 to 100"), 1),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
        // the part is in the STEP file and in the bill of materials of the assembly
        k("Export STEP", Step::Click(c("Export STEP"))),
        k(
            "the STEP file is written",
            Step::WaitContains(c("Assembly STEP written")),
        ),
        k("Assembly BOM", Step::Click(c("Assembly BOM"))),
        k(
            "the bill of materials is written",
            Step::WaitContains(c("Assembly BOM written · 5 parts in 3 lines")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v
}

/// File › Open Project by Path… Stack.TrMbd (the install test wrote it) → Assembly › Add Mechanical Part… → the part
/// is placed in the middle of the 3D view → Properties › Add Connector, then a click on the part → its name and its
/// pins are typed → in Tables MB1:J1 and the connector of the part are selected → Assembly › Connect Direct is greyed,
/// Connect with Harness makes the cable → it is drawn in 3D → File › Save. The install tests read the saved assembly
/// and the harness file.
fn cable_to_a_part(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |what: &str, key: egui::Key| k(what, Step::Key(key, egui::Modifiers::NONE));
    let settle = || k("settle", Step::Frames(3));
    let view = "Assembly 3D view";
    let file = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .with_file_name("Stack.TrMbd")
        .to_string_lossy()
        .into_owned();
    let mut v = vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .TrMbd path", Step::Type(file)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k("Stack.TrMbd tab", Step::WaitTab(c("Stack.TrMbd"))),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "Assembly › Add Mechanical Part…",
            Step::Click(c("Add Mechanical Part…")),
        ),
        k(
            "the STEP file in the folder of the assembly",
            Step::Click(c("Mechanics/Case.step")),
        ),
        k("it is a part", Step::WaitLabel(c("Added Case"), 1)),
        k("Close", Step::Click(c("Close"))),
        settle(),
        k("its row", Step::Click(c("Part Case"))),
        settle(),
        k("Show: 3D", Step::Click(c("3D"))),
        k(
            "the box is drawn with the boards",
            Step::WaitValue(
                c(view),
                c(
                    "2 boards, bounds X -0.8..185 Y -80..0.4 Z -0.035..4.67 mm, 1 mechanical part · yaw -30° pitch +55°",
                ),
            ),
        ),
    ];
    let typed = |field: &str, text: &str| {
        [
            k(&format!("Properties: {field}"), Step::ClickField(c(field))),
            k("Ctrl+A", Step::Key(egui::Key::A, egui::Modifiers::COMMAND)),
            k(&format!("type {text}"), Step::Type(c(text))),
            key("Enter", egui::Key::Enter),
            settle(),
        ]
    };
    // over the boards, where the middle of the view looks at it
    for (field, text) in [
        ("Placement Z", "60"),
        ("Placement X", "138.92"),
        ("Placement Y", "-71.2"),
        ("Placement Z", "10"),
    ] {
        v.extend(typed(field, text));
    }
    v.extend([
        k("Fit", Step::Click(c("Fit"))),
        settle(),
        k("Add Connector", Step::Click(c("Add Connector"))),
        k(
            "the view asks for the place",
            Step::WaitLabel(
                c("Click the place on Case where the cable goes · Escape stops"),
                1,
            ),
        ),
        k(
            "click on the part in the 3D view",
            Step::ClickMods(c(view), egui::Modifiers::NONE),
        ),
        k(
            "it has a connector",
            Step::WaitLabel(c("Connector J1 place"), 1),
        ),
        settle(),
    ]);
    v.extend(typed("Connector J1 name", "Lead"));
    v.extend(typed("Connector Lead pins", "1, 2, 3"));
    v.extend([
        k("Wire places of Lead", Step::Click(c("Wire places of Lead"))),
        settle(),
        k(
            "Pin 3 › Place Wire",
            Step::Click(c("Connector Lead pin 3 place")),
        ),
        k(
            "the view asks for the end of its wire",
            Step::WaitLabel(
                c("Click the place on Case where the wire of pin 3 ends · Escape stops"),
                1,
            ),
        ),
        k(
            "click on the part in the 3D view",
            Step::ClickMods(c(view), egui::Modifiers::NONE),
        ),
        k(
            "the pin has a place of its own",
            Step::WaitLabel(c("Connector Lead pin 3 clear"), 1),
        ),
        settle(),
    ]);
    v.extend(typed("Connector Lead pin 3 Y", "0.3"));
    v.extend([
        k("Show: Tables", Step::Click(c("Tables"))),
        k(
            "the connector is in the table",
            Step::WaitLabel(c("on a mechanical part"), 1),
        ),
        k("MB1:J1", Step::Click(c("MB1:J1"))),
        settle(),
        k(
            "Ctrl+click Case:Lead",
            Step::ClickMods(c("Case:Lead"), egui::Modifiers::COMMAND),
        ),
        settle(),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "a part has no nets: Connect Direct is greyed",
            Step::WaitEnabled(c("Connect Direct"), false),
        ),
        k(
            "Assembly › Connect with Harness",
            Step::Click(c("Connect with Harness")),
        ),
        k(
            "Harnesses: both ends are plugged in",
            Step::WaitLabel(c("P1 → MB1:J1, P2 → Case:Lead"), 1),
        ),
        k("Show: 3D", Step::Click(c("3D"))),
        k(
            "the cable is laid",
            Step::WaitContains(c("mm from connector to connector")),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ]);
    v
}
