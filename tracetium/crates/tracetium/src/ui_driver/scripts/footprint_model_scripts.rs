//! The ui-script of PCB Library › 3D Model….
use super::*;
use std::path::Path;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "fpmodel").then(|| footprint_model(arg))
}

/// R0603 of Sample.PcbLib has no 3D model: a file that is not there is named, then a STEP box of 1.6 × 0.8 × 0.45 mm,
/// turned by 90° about Z and lifted by 0.1 mm, goes into the library; opened again the window shows it as it was saved.
/// The install tests read the library file.
fn footprint_model(arg: &str) -> Vec<(String, Step)> {
    let k = |what: &str, s: Step| (c(what), s);
    let lib = c("Sample.PcbLib");
    let file = Path::new(arg).with_file_name("box.step");
    // the model is part of the script: it lies beside the sample project the script opens
    if Path::new(arg).is_file() {
        if let Err(e) = std::fs::write(&file, tr_io_refeda::sample::SAMPLE_MODEL_STEP) {
            eprintln!("ui-script fpmodel: {}: {e}", file.display());
        }
    }
    let file = file.to_string_lossy().into_owned();
    let all = || {
        k(
            "select the text",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        )
    };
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
        k(
            "the footprint has none",
            Step::WaitLabel(c("The footprint has no 3D model yet."), 1),
        ),
        k(
            "nothing to save yet",
            Step::WaitEnabled(c("Save to Library"), false),
        ),
        k("STEP file field", Step::ClickTextInput),
        k(
            "type a file that is not there",
            Step::Type(format!("{file}.stp")),
        ),
        k("Open", Step::Click(c("Open"))),
        k("the reason is shown", Step::WaitContains(c("box.step.stp"))),
        k("STEP file field", Step::ClickTextInput),
        all(),
        k("type the path of the model", Step::Type(file)),
        k("Open", Step::Click(c("Open"))),
        k(
            "its name and size",
            Step::WaitLabel(c("New model: box.step · 1.60 × 0.80 × 0.45 mm"), 1),
        ),
        k("Offset Z", Step::ClickFieldRightOf(c("Offset Z"))),
        all(),
        k("0.1mm", Step::Type(c("0.1mm"))),
        k("Turn Z", Step::ClickFieldRightOf(c("Turn Z"))),
        all(),
        k("90", Step::Type(c("90"))),
        k(
            "the size turned",
            Step::WaitLabel(c("New model: box.step · 0.80 × 1.60 × 0.45 mm"), 1),
        ),
        k("Save to Library", Step::Click(c("Save to Library"))),
        k(
            "Messages names the model",
            Step::WaitContains(c("3D model box.step (0.80 × 1.60 × 0.45 mm) attached")),
        ),
        k("3D Model…", Step::Click(c("3D Model…"))),
        k(
            "the window shows what the library has",
            Step::WaitLabel(c("Has now: box.step · 0.80 × 1.60 × 0.45 mm"), 1),
        ),
        k("settle", Step::Frames(5)),
        k("Cancel", Step::Click(c("Cancel"))),
        k("settle", Step::Frames(5)),
    ]
}
