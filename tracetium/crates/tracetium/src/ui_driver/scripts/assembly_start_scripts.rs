//! The ui-script of a new user's first multi-board assembly: the quick guide, the connectors ticked with their reason,
//! and the way from a board of the assembly to its project.
use super::*;
use crate::ui_driver::assembly_scripts::{add_board, new_assembly};
use tr_ui::guides;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "mbstart" => Some(start(arg)),
        _ => None,
    }
}

/// `mbstart` in the sample folder of `arg` with the synthetic board projects main (J1 marked System = Connector) and psu
/// (no mark, J1 and J2 are headers): the light bulb's guide Connect several boards shows the whole way → File › New ›
/// Multi-board Assembly… First, both boards added → + Import Connectors… of the empty table: all three are ticked, each
/// with its reason, Show all components lists U1 too and its search field narrows the list, nothing is in the assembly
/// before Import → a click on the project name opens psu with its board in
/// front, right-click the block MB1 › Open Board Project replaces it with main; the assembly stays open → File › Save.
fn start(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let shot = dir.join("mbstart.png").to_string_lossy().into_owned();
    let tab = || c("First.TrMbd");
    let guide = "Connect several boards";
    let mut v = vec![
        k("settle", Step::Frames(10)),
        k("the light bulb", Step::Click(c(guides::BULB_LABEL))),
        k("quick guides", Step::WaitLabel(c(guides::TITLE), 1)),
        k("search field", Step::ClickField(c("Search the guides"))),
        k("settle (field focused)", Step::Frames(5)),
        k("type several boards", Step::Type(c("several boards"))),
        k("the guide is found", Step::WaitLabel(c(guide), 1)),
        k("settle (unfolded)", Step::Frames(20)),
    ];
    for path in [
        "File › New › Multi-board Assembly…",
        "Assembly › Add Board Project…",
        "Assembly › Import Connectors…",
        "Assembly › Connect Direct",
        "Assembly › Check Assembly",
        "Assembly › Open Board Project",
    ] {
        let what = format!("the guide names {path}");
        v.push(k(&what, Step::WaitLabel(c(path), 1)));
    }
    v.extend([
        k(
            "the light bulb closes them",
            Step::Click(c(guides::BULB_LABEL)),
        ),
        k("guides closed", Step::WaitGone(c(guides::TITLE))),
    ]);
    v.extend(new_assembly(&dir, "First"));
    let open = || {
        vec![
            k("Assembly", Step::Click(c("Assembly"))),
            k(
                "Assembly › Add Board Project…",
                Step::Click(c("Add Board Project…")),
            ),
        ]
    };
    v.extend(add_board(&dir, open(), "MB1", "main"));
    v.extend(add_board(&dir, open(), "MB2", "psu"));
    v.extend([
        k(
            "the empty table › + Import Connectors…",
            Step::Click(c("+ Import Connectors…")),
        ),
        k(
            "Import Connectors window",
            Step::WaitLabel(c("Import Connectors"), 1),
        ),
        k(
            "MB1:J1: why it is ticked",
            Step::WaitLabel(c("marked System = Connector"), 1),
        ),
        k(
            "MB2:J1 and MB2:J2: why they are ticked",
            Step::WaitLabel(c("header (footprint name)"), 2),
        ),
        k("all are ticked", Step::WaitLabel(c("3 of 3 ticked"), 1)),
        k(
            "nothing is imported yet",
            Step::WaitLabel(c("Connectors (0)"), 1),
        ),
        k(
            "MB1:U1 is no connector: not offered",
            Step::WaitGone(c("MB1:U1 – 2 pins")),
        ),
        k("Show all components", Step::Click(c("Show all components"))),
        k("MB1:U1 is listed", Step::WaitLabel(c("MB1:U1 – 2 pins"), 1)),
        k("search field", Step::ClickField(c("Find a component"))),
        k("settle (field focused)", Step::Frames(5)),
        k("type zz", Step::Type(c("zz"))),
        k(
            "no other component has zz",
            Step::WaitGone(c("MB1:U1 – 2 pins")),
        ),
        k(
            "only the offered ones",
            Step::Click(c("Show all components")),
        ),
        k("screenshot", Step::SaveShot(shot)),
        k("Import", Step::Click(c("Import"))),
        k("window closed", Step::WaitGone(c("Import Connectors"))),
        k("three connectors", Step::WaitLabel(c("Connectors (3)"), 1)),
        k(
            "Boards › click the project name psu.kicad_pro",
            Step::Click(c("psu.kicad_pro")),
        ),
        k("its board is open", Step::WaitTab(c("psu.kicad_pcb"))),
        k("the assembly stays open", Step::WaitTab(tab())),
        k(
            "back to the assembly (Projects panel)",
            Step::Click(c("First.TrMbd assembly")),
        ),
        k(
            "block view again",
            Step::WaitLabel(c("Block view canvas"), 1),
        ),
        k("settle", Step::Frames(10)),
        k(
            "right-click the block MB1",
            Step::RightClick(c("Block MB1")),
        ),
        k(
            "block menu › Open Board Project",
            Step::Click(c("Open Board Project")),
        ),
        k("its board is open", Step::WaitTab(c("main.kicad_pcb"))),
        k(
            "the other project is closed",
            Step::WaitTabGone(c("psu.kicad_pcb")),
        ),
        k(
            "back to the assembly (Projects panel)",
            Step::Click(c("First.TrMbd assembly")),
        ),
        k(
            "block view again",
            Step::WaitLabel(c("Block view canvas"), 1),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
    ]);
    v
}
