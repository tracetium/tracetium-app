//! ui-script of File › Open Fabrication Files… (QUEUE Q-357); a module of its own (G22 module split).
use super::*;

/// QUEUE Q-357: the violations board of the sample folder is opened, File › Fabrication Outputs › Gerber Files + NC
/// Drill writes its files, File › Open Fabrication Files… offers that folder and Open shows it as the tab "Gerber":
/// the layer list says what each file is, a click on a pad names its net and aperture, a layer is switched off and
/// on, the board is flipped and back, the distance between two pads is measured (150 mil), a screenshot, Tools › DFM
/// Check… checks the files of the tab with the result of `dfmfiles` (7 errors, 2 warnings) and marks them, Esc ends
/// the measuring, clears nothing else and then closes the tab. No file is written by the viewer.
pub(super) fn fab_view(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let key = |name: &str, kk: egui::Key, m: egui::Modifiers| k(name, Step::Key(kk, m));
    let none = egui::Modifiers::NONE;
    let dir = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .with_file_name("Violations");
    let pcb = c("Violations.PcbDoc");
    let folder = dir.join("Project Outputs for Violations").join("Gerber");
    let view = tr_ui::fab_view::zoom_key(&folder.to_string_lossy());
    let shot = dir.with_file_name("fabview.png");
    let project = dir.join("Violations.PrjPcb").to_string_lossy().to_string();
    let shown = |s: &str| k(&format!("shown: {s}"), Step::WaitLabel(c(s), 1));
    Some(vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(project)),
        k("Open Project › Open", Step::Click(c("Open"))),
        shown("Violations.PrjPcb"),
        k(
            "Projects › double-click Violations.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Violations.PcbDoc tab open", Step::WaitTab(pcb)),
        k("settle (board fitted)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Fabrication Outputs",
            Step::ClickContains(c("Fabrication Outputs")),
        ),
        shown("Gerber X2 Attributes"),
        k(
            "File › Fabrication Outputs › Gerber Files + NC Drill",
            Step::Click(c("Gerber Files + NC Drill")),
        ),
        k(
            "Messages: Gerber and drill files written",
            Step::WaitPrefix(c("Gerber Files + NC Drill Violations:")),
        ),
        k("close the toast", Step::Click(c("Close toast"))),
        k("the toast is gone", Step::WaitNoPrefix(c("Toast:"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Fabrication Files…",
            Step::Click(c("Open Fabrication Files…")),
        ),
        shown("Folder with the Gerber, drill and job files, or one of the files:"),
        k(
            "Open (the folder of the written files is offered)",
            Step::Click(c("Open")),
        ),
        k("the Gerber tab is open", Step::WaitTab(c("Gerber"))),
        shown("copper_l1.gbr"),
        shown("copper L1"),
        shown("copper L2"),
        shown("Click an object in the picture to see its net, pin and aperture."),
        k("settle (board fitted)", Step::Frames(10)),
        k(
            "click pad A of net OPEN",
            Step::ClickWorld(view.clone(), 1250.0, 250.0),
        ),
        shown("OPEN"),
        k(
            "the aperture of the pad",
            Step::WaitContains(c("rectangle 0.762mm × 0.762mm")),
        ),
        k("hide copper L1", Step::Click(c("Show copper_l1.gbr"))),
        k(
            "the same place without copper L1",
            Step::ClickWorld(view.clone(), 1250.0, 230.0),
        ),
        k("nothing is there", Step::WaitGone(c("OPEN"))),
        k("show copper L1 again", Step::Click(c("Show copper_l1.gbr"))),
        k("Read Again", Step::Click(c("Read Again"))),
        shown("Click an object in the picture to see its net, pin and aperture."),
        k("Flip Board", Step::Click(c("Flip Board"))),
        k(
            "the status line says it",
            Step::WaitContains(c("seen from the bottom")),
        ),
        k("Flip Board back", Step::Click(c("Flip Board"))),
        key(
            "Ctrl+M (Measure Distance)",
            egui::Key::M,
            egui::Modifiers::COMMAND,
        ),
        shown("Measure Distance: click the first point"),
        k(
            "beside the centre of pad A",
            Step::ClickWorld(view.clone(), 1252.0, 250.0),
        ),
        shown("Measure Distance: click the second point"),
        k(
            "beside the centre of pad B",
            Step::ClickWorld(view.clone(), 1398.0, 250.0),
        ),
        k(
            "the distance between the centres",
            Step::WaitPrefix(c("Measure Distance: 3.81mm (150mil)")),
        ),
        k(
            "screenshot fabview.png",
            Step::SaveShot(shot.to_string_lossy().into_owned()),
        ),
        k("Tools", Step::Click(c("Tools"))),
        k("Tools › DFM Check…", Step::Click(c("DFM Check…"))),
        shown("Files: Fabrication – Gerber"),
        k(
            "Profile list (shows the chosen profile)",
            Step::Click(c("JLCPCB – standard 2-layer")),
        ),
        k(
            "choose AISLER – standard 2-layer",
            Step::Click(c("AISLER – standard 2-layer")),
        ),
        k("settle (window height)", Step::Frames(10)),
        k("Run DFM Check", Step::Click(c("Run DFM Check"))),
        k(
            "Messages: the result of the check of the folder",
            Step::WaitPrefix(c(
                "DFM Check Fabrication – Gerber: 7 errors, 2 warnings – AISLER – standard 2-layer – fabrication files in ",
            )),
        ),
        k("close the toast", Step::Click(c("Close toast"))),
        k("the toast is gone", Step::WaitNoPrefix(c("Toast:"))),
        k("markers in the tab", Step::WaitDfmMarkers(view, 7, 2)),
        key("Esc ends the measuring", egui::Key::Escape, none),
        k(
            "the measuring has ended",
            Step::WaitGone(c("Measure Distance: click the first point")),
        ),
        k("the tab stays", Step::WaitTab(c("Gerber"))),
        key("Esc closes the tab", egui::Key::Escape, none),
        k("the tab is gone", Step::WaitTabGone(c("Gerber"))),
        k("the board is still open", Step::WaitTab(c("Violations.PcbDoc"))),
    ])
}

/// QUEUE Q-435: File › Fabrication Outputs › Usual Gerber Extensions is switched on for the violations board, Gerber
/// Files + NC Drill writes `Violations.GTL` … , no name warning is said (the board name holds no part of a layer name),
/// and File › Open Fabrication Files… shows the files as the same layers: copper L1 and L2, a click finds pad A.
pub(super) fn gerber_extensions(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let shown = |s: &str| k(&format!("shown: {s}"), Step::WaitLabel(c(s), 1));
    let dir = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .with_file_name("Violations");
    let folder = dir.join("Project Outputs for Violations").join("Gerber");
    let view = tr_ui::fab_view::zoom_key(&folder.to_string_lossy());
    let project = dir.join("Violations.PrjPcb").to_string_lossy().to_string();
    let pcb = c("Violations.PcbDoc");
    let outputs = || {
        [
            k("File", Step::Click(c("File"))),
            k(
                "File › Fabrication Outputs",
                Step::ClickContains(c("Fabrication Outputs")),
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
        k("Open Project › type the path", Step::Type(project)),
        k("Open Project › Open", Step::Click(c("Open"))),
        shown("Violations.PrjPcb"),
        k(
            "Projects › double-click Violations.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Violations.PcbDoc tab open", Step::WaitTab(pcb)),
        k("settle (board fitted)", Step::Frames(10)),
    ];
    v.extend(outputs());
    v.extend([
        k(
            "Usual Gerber Extensions on",
            Step::Click(c("Usual Gerber Extensions (.GTL, .GBL, …)")),
        ),
        k(
            "Gerber Files + NC Drill",
            Step::Click(c("Gerber Files + NC Drill")),
        ),
        k(
            "Messages: Gerber and drill files written",
            Step::WaitPrefix(c("Gerber Files + NC Drill Violations: 14 files")),
        ),
        k(
            "no warning about the names",
            Step::WaitNoPrefix(c("[Warning] Gerber file names")),
        ),
        k("close the toast", Step::Click(c("Close toast"))),
        k("the toast is gone", Step::WaitNoPrefix(c("Toast:"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Fabrication Files…",
            Step::Click(c("Open Fabrication Files…")),
        ),
        k(
            "Open (the folder of the written files is offered)",
            Step::Click(c("Open")),
        ),
        k("the Gerber tab is open", Step::WaitTab(c("Gerber"))),
        shown("Violations.GTL"),
        shown("Violations.GBL"),
        shown("Violations.GKO"),
        shown("copper L1"),
        shown("copper L2"),
        shown("board outline"),
        k("settle (board fitted)", Step::Frames(10)),
        k(
            "click pad A of net OPEN",
            Step::ClickWorld(view, 1250.0, 250.0),
        ),
        shown("OPEN"),
    ]);
    Some(v)
}
