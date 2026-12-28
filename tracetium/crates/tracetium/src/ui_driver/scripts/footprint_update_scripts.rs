//! The ui-script of Tools › Update Footprints From Libraries….
use super::*;
use std::path::Path;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "fpupdate").then(|| footprint_update(arg))
}

/// R0603 of Sample.PcbLib gets a STEP box as its 3D model. With Demo.PcbDoc in front the command lists R1 with its new
/// drawing and model, and MH1 whose footprint no library has. Update takes the new footprint, opened again there is
/// nothing to update. File › Save All; the install tests read the model of R1 from the saved board. Screenshot
/// fpupdate.png (the list).
fn footprint_update(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let file = Path::new(arg).with_file_name("box.step");
    // the model is part of the script: it lies beside the sample project the script opens
    if Path::new(arg).is_file() {
        if let Err(e) = std::fs::write(&file, tr_io_refeda::sample::SAMPLE_MODEL_STEP) {
            eprintln!("ui-script fpupdate: {}: {e}", file.display());
        }
    }
    let out = Path::new(arg).parent().and_then(Path::parent);
    let shot = out.unwrap_or(Path::new(".")).join("fpupdate.png");
    let (lib, board) = (c("Sample.PcbLib"), c("Demo.PcbDoc"));
    let command = "Update Footprints From Libraries…";
    let none = "No footprint has changed in the libraries.";
    vec![
        k("File", Step::Click(c("File"))),
        k(
            "Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("path field", Step::ClickTextInput),
        k("type the path", Step::Type(arg.to_string())),
        k("Open", Step::Click(c("Open"))),
        k("project is open", Step::WaitLabel(c("Demo.PrjPcb"), 1)),
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k(
            "Projects › Other Documents",
            Step::ClickContains(c("Other Documents")),
        ),
        k(
            "double-click Sample.PcbLib",
            Step::DoubleClick(lib.clone(), false),
        ),
        k("Sample.PcbLib tab open", Step::WaitTab(lib)),
        k("3D Model…", Step::Click(c("3D Model…"))),
        k("STEP file field", Step::ClickTextInput),
        k(
            "type the path of the model",
            Step::Type(file.to_string_lossy().into_owned()),
        ),
        k("Open", Step::Click(c("Open"))),
        k("Save to Library", Step::Click(c("Save to Library"))),
        k(
            "Messages names the model",
            Step::WaitContains(c("3D model box.step")),
        ),
        k(
            "double-click Demo.PcbDoc",
            Step::DoubleClick(board.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(board)),
        k("Tools", Step::Click(c("Tools"))),
        k(command, Step::Click(c(command))),
        k(
            "R1 is listed",
            Step::WaitLabel(c("R0603 (Sample.PcbLib) – new drawing, 3D model – R1"), 1),
        ),
        k("MH1 is not compared", Step::WaitContains(c("MH1 – "))),
        k(
            "screenshot fpupdate.png",
            Step::SaveShot(shot.to_string_lossy().into_owned()),
        ),
        k("Update 1 part", Step::Click(c("Update 1 part"))),
        k(
            "Messages names what was done",
            Step::WaitContains(c("1 part updated in Demo.PcbDoc")),
        ),
        k("Tools", Step::Click(c("Tools"))),
        k(command, Step::Click(c(command))),
        k("nothing is listed", Step::WaitLabel(c(none), 1)),
        k("Close", Step::Click(c("Close"))),
        k("the window is closed", Step::WaitGone(c(none))),
        k("File", Step::Click(c("File"))),
        k("Save All", Step::Click(c("Save All"))),
        k("settle (saved)", Step::Frames(10)),
    ]
}
