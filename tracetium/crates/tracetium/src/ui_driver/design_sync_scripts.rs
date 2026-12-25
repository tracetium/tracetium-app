//! ui-scripts of the design synchronisation: the ECO window, Show Differences, component links and class / parameter
//! updates in both directions; a module of its own (G22 module split).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "backsync" | "showdiff" | "complinks" => backsync(name, arg),
        "syncopts" => syncopts(arg),
        "ecosync" | "ecolong" => ecosync(name, arg),
        "ecoremove" => ecoremove(arg),
        "ecoclasses" => ecoclasses(arg),
        "ecoparams" => ecoparams(arg),
        "ecoparamsback" => ecoparamsback(arg),
        "compnets" => compnets(arg),
        "ecorooms" => ecorooms(arg),
        _ => None,
    }
}

pub(super) fn backsync(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-050 (P-sch-pcb-0002, -0004, -0096, -0111, -0117) on the sample project.
    // backsync: on the board R1's Designator (R7) and Comment (4k7) are changed in Properties; on Child.SchDoc
    // the part's Footprint is changed to R0805 (the board still holds R0603). Design › Update Schematics in
    // Demo.PrjPcb lists three rows for Child.SchDoc in the Engineering Change Order window – Validate (3
    // passed), Execute (3 done): the sheet part shows R7 / 4k7 / R0603; Edit › Undo Update Schematics restores
    // all three in ONE step, Redo brings them back; File › Save All, Project › Close Project, reopened: Update
    // Schematics and Update PCB Document both say "no differences".
    // showdiff: the board comment (4k7) and the sheet footprint (R0805) differ. Project › Show Differences… –
    // two comparison types with counts, no decision made (Create Engineering Change Order… disabled); Explore
    // Differences shows the tree in the Differences panel, a click on the board object selects R1 on the board;
    // Show Differences… again: the footprint goes to the schematic, the comment to the board (ECO Decision
    // window), Report Differences… writes the report, Create Engineering Change Order… → ONE order with a
    // board group and a sheet group, Execute (2 done); a new comparison has no differences; Save All.
    // complinks: Project › Component Links… – the matched pair of R1 is unmatched (<), Perform Update asks about
    // the removed link (Continue) and reports Link Removed: R1; Save All, Close Project, reopened: 1 + 1
    // unmatched, Add Pairs (by Designator) → 1 pair "not written yet", Perform Update → Link Modified: 1; Save
    // All, Close Project, reopened: Update PCB Document says "no differences".
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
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
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(what, Step::WaitLabel(c("Child.SchDoc"), 1)),
        ]
    };
    let to_board = || {
        vec![
            k(
                "Projects › double-click Demo.PcbDoc",
                Step::DoubleClick(c("Demo.PcbDoc"), false),
            ),
            k("Demo.PcbDoc tab in front", Step::WaitTab(pcb.clone())),
            k("settle (view fitted)", Step::Frames(10)),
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
    // replace the text of the Properties field that shows `old` by `new` (Enter applies it)
    let retype = |what: &str, old: &str, new: &str| {
        let mut v = vec![
            k(
                &format!("Properties › {what} field ({old})"),
                Step::ClickField(c(old)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            key("End", egui::Key::End),
        ];
        for _ in 0..old.chars().count() {
            v.push(key("Backspace", egui::Key::Backspace));
        }
        v.extend([
            k(&format!("type {new}"), Step::Type(new.to_string())),
            key("Enter applies the field", egui::Key::Enter),
            k("settle", Step::Frames(5)),
        ]);
        v
    };
    let board_r1 = || {
        vec![
            k(
                "board: click R1 by its pad 1 (570,600) mil",
                Step::ClickWorld(pcb.clone(), 570.0, 600.0),
            ),
            k(
                "Properties shows Component",
                Step::WaitLabel(c("Component"), 1),
            ),
        ]
    };
    let sheet_r1 = || {
        vec![
            k(
                "sheet: click R1's body (3000,3000) mil",
                Step::ClickWorld(sch.clone(), 3000.0, 3000.0),
            ),
            k(
                "Properties shows the part's Footprint row",
                Step::WaitLabel(c("Footprint"), 1),
            ),
        ]
    };
    let menu = |top: &str, item: &str| {
        vec![
            k(top, Step::Click(c(top))),
            k(&format!("{top} › {item}"), Step::Click(c(item))),
        ]
    };
    let save_close = || {
        vec![
            k("File", Step::Click(c("File"))),
            k("File › Save All", Step::Click(c("Save All"))),
            k("File", Step::Click(c("File"))),
            k(
                "File › Save All is disabled after saving",
                Step::WaitEnabled(c("Save All"), false),
            ),
            key("close the menu (Escape)", egui::Key::Escape),
            k("Project menu", Step::Click(c("Project"))),
            k("Project › Close Project", Step::Click(c("Close Project"))),
            k(
                "Projects no longer lists Child.SchDoc (project closed)",
                Step::WaitGone(sch.clone()),
            ),
        ]
    };
    let mut v = open("Projects panel lists Child.SchDoc");
    match name {
        "backsync" => {
            v.extend(to_board());
            v.extend(board_r1());
            v.extend(retype("Designator", "R1", "R7"));
            v.extend(retype("Comment", "10k", "4k7"));
            v.extend([
                k("Edit", Step::Click(c("Edit"))),
                k(
                    "Edit shows Undo Change Comment",
                    Step::WaitLabel(c("Undo Change Comment  Ctrl+Z"), 1),
                ),
                key("close the menu (Escape)", egui::Key::Escape),
            ]);
            v.extend(to_sheet());
            v.extend(sheet_r1());
            v.extend(retype("Footprint", "R0603", "R0805"));
            v.extend([
                k("Edit", Step::Click(c("Edit"))),
                k(
                    "Edit shows Undo Change Footprint",
                    Step::WaitLabel(c("Undo Change Footprint  Ctrl+Z"), 1),
                ),
                key("close the menu (Escape)", egui::Key::Escape),
            ]);
            v.extend(to_board());
            v.extend(menu("Design", "Update Schematics in Demo.PrjPcb"));
            v.extend([
                k(
                    "the Engineering Change Order window is open",
                    Step::WaitLabel(c("Engineering Change Order – Demo.PrjPcb"), 1),
                ),
                k(
                    "group Change Component Footprints (1)",
                    Step::WaitLabel(c("Change Component Footprints (1)"), 1),
                ),
                k(
                    "group Change Component Designators (1)",
                    Step::WaitLabel(c("Change Component Designators (1)"), 1),
                ),
                k(
                    "group Change Component Comments (1)",
                    Step::WaitLabel(c("Change Component Comments (1)"), 1),
                ),
                k(
                    "row R1: R0805 -> R0603",
                    Step::WaitLabel(c("R1: R0805 -> R0603"), 1),
                ),
                k("row R1 -> R7", Step::WaitLabel(c("R1 -> R7"), 1)),
                k(
                    "row R1: 10k -> 4k7",
                    Step::WaitLabel(c("R1: 10k -> 4k7"), 1),
                ),
                k(
                    "every change is enabled",
                    Step::WaitLabel(
                        c("3 changes: 3 will be executed, 0 wait for a disabled change, 0 disabled"),
                        1,
                    ),
                ),
                k("Validate Changes", Step::Click(c("Validate Changes"))),
                k(
                    "Check: three rows passed",
                    Step::WaitLabel(c("Validate Changes: 3 passed, 0 failed"), 1),
                ),
                k("Execute Changes", Step::Click(c("Execute Changes"))),
                k(
                    "Done: three rows done",
                    Step::WaitLabel(c("Execute Changes: 3 done, 0 failed"), 1),
                ),
                k(
                    "one sheet changed, one undo step",
                    Step::WaitLabel(c("1 sheet changed – one undo step on that sheet"), 1),
                ),
                k("Close", Step::Click(c("Close"))),
                k("the window is closed", Step::WaitGone(c("Validate Changes"))),
                k(
                    "Messages: 3 of 3 changes done",
                    Step::WaitPrefix(c(
                        "Update Schematics in Demo.PrjPcb: 3 of 3 changes done; 1 sheet changed (Child.SchDoc)",
                    )),
                ),
            ]);
            v.extend(to_sheet());
            v.extend(sheet_r1());
            v.extend([
                k(
                    "the sheet part shows the board's designator R7",
                    Step::ClickField(c("R7")),
                ),
                k("… the board's comment 4k7", Step::ClickField(c("4k7"))),
                k(
                    "… and the board's footprint R0603",
                    Step::ClickField(c("R0603")),
                ),
                key("leave the field (Escape)", egui::Key::Escape),
                k("Edit", Step::Click(c("Edit"))),
                k(
                    "Edit › Undo Update Schematics (ONE step)",
                    Step::Click(c("Undo Update Schematics  Ctrl+Z")),
                ),
                k("settle", Step::Frames(5)),
            ]);
            v.extend(sheet_r1());
            v.extend([
                k("undone: designator R1", Step::ClickField(c("R1"))),
                k("undone: comment 10k", Step::ClickField(c("10k"))),
                k("undone: footprint R0805", Step::ClickField(c("R0805"))),
                key("leave the field (Escape)", egui::Key::Escape),
                k("Edit", Step::Click(c("Edit"))),
                k(
                    "Edit › Redo Update Schematics",
                    Step::Click(c("Redo Update Schematics  Ctrl+Y")),
                ),
                k("settle", Step::Frames(5)),
            ]);
            v.extend(sheet_r1());
            v.extend([
                k("redone: designator R7", Step::ClickField(c("R7"))),
                key("leave the field (Escape)", egui::Key::Escape),
            ]);
            v.extend(save_close());
            v.extend(open("Projects panel lists Child.SchDoc again"));
            v.extend(to_board());
            v.extend(menu("Design", "Update Schematics in Demo.PrjPcb"));
            v.push(k(
                "after save and reopen: Update Schematics finds no differences",
                Step::WaitPrefix(c(
                    "Update Schematics in Demo.PrjPcb: no differences (1 components",
                )),
            ));
            v.extend(menu("Design", "Update PCB Document Demo.PcbDoc"));
            v.extend([
                k(
                    "… and neither does Update PCB Document",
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
        }
        "showdiff" => {
            v.extend(to_board());
            v.extend(board_r1());
            v.extend(retype("Comment", "10k", "4k7"));
            v.extend(to_sheet());
            v.extend(sheet_r1());
            v.extend(retype("Footprint", "R0603", "R0805"));
            v.extend(menu("Project", "Show Differences…"));
            v.extend([
                k(
                    "the Differences window is open",
                    Step::WaitLabel(c("Differences between Top.SchDoc and Demo.PcbDoc"), 1),
                ),
                k(
                    "group Different Footprints (1)",
                    Step::WaitLabel(c("Different Footprints (1)"), 1),
                ),
                k(
                    "group Different Comments (1)",
                    Step::WaitLabel(c("Different Comments (1)"), 1),
                ),
                k(
                    "no decision yet",
                    Step::WaitLabel(
                        c("2 differences: 0 update Demo.PcbDoc, 0 update Top.SchDoc, 2 no updates"),
                        1,
                    ),
                ),
                k(
                    "no change order without a decision",
                    Step::WaitEnabled(c("Create Engineering Change Order…"), false),
                ),
                k("Explore Differences", Step::Click(c("Explore Differences"))),
                k(
                    "the window closed",
                    Step::WaitGone(c("Report Differences…")),
                ),
                k(
                    "the Differences panel shows the tree",
                    Step::WaitLabel(
                        c("Differences between Top.SchDoc and Demo.PcbDoc (2)"),
                        1,
                    ),
                ),
                k(
                    "panel: click the board object of the comment difference",
                    Step::Click(c("Demo.PcbDoc: R1: 4k7")),
                ),
                k("the board came to the front", Step::WaitTab(pcb.clone())),
                k(
                    "R1 is selected on the board",
                    Step::WaitSelected(pcb.clone(), 1),
                ),
                k(
                    "panel: click the schematic object of the footprint difference",
                    Step::Click(c("Top.SchDoc: R1: R0805")),
                ),
                k("the sheet came to the front", Step::WaitTab(sch.clone())),
                k(
                    "the part is selected on the sheet",
                    Step::WaitSelected(sch.clone(), 1),
                ),
            ]);
            v.extend(menu("Project", "Show Differences…"));
            v.extend([
                k(
                    "the Differences window is open again",
                    Step::WaitLabel(c("Different Footprints (1)"), 1),
                ),
                k(
                    "the panel was cleared by the new comparison",
                    Step::WaitLabel(c("No comparison yet – Project › Show Differences…"), 1),
                ),
                k(
                    "Decision of the footprint difference",
                    Step::ClickNth(c("No Updates"), 0),
                ),
                k("ECO Decision window", Step::WaitLabel(c("ECO Decision"), 1)),
                k(
                    "the footprint goes to the schematic",
                    Step::Click(c("← update Top.SchDoc")),
                ),
                k("ECO Decision closed", Step::WaitGone(c("ECO Decision"))),
                k(
                    "Decision of the comment difference",
                    Step::ClickNth(c("No Updates"), 0),
                ),
                k("ECO Decision window", Step::WaitLabel(c("ECO Decision"), 1)),
                k(
                    "the comment goes to the board",
                    Step::Click(c("→ update Demo.PcbDoc")),
                ),
                k(
                    "one decision each way",
                    Step::WaitLabel(
                        c("2 differences: 1 update Demo.PcbDoc, 1 update Top.SchDoc, 0 no updates"),
                        1,
                    ),
                ),
                k("Report Differences…", Step::Click(c("Report Differences…"))),
                k(
                    "the report was written",
                    Step::WaitPrefix(c("Report Differences: ")),
                ),
                k(
                    "Create Engineering Change Order…",
                    Step::Click(c("Create Engineering Change Order…")),
                ),
                k(
                    "ONE change order for both documents",
                    Step::WaitLabel(c("Engineering Change Order – Demo.PrjPcb"), 1),
                ),
                k(
                    "board group Change Component Comments (1)",
                    Step::WaitLabel(c("Change Component Comments (1)"), 1),
                ),
                k(
                    "sheet group Change Component Footprints (1)",
                    Step::WaitLabel(c("Change Component Footprints (1)"), 1),
                ),
                k("Execute Changes", Step::Click(c("Execute Changes"))),
                k(
                    "Done: both rows",
                    Step::WaitLabel(c("Execute Changes: 2 done, 0 failed"), 1),
                ),
                k("Close", Step::Click(c("Close"))),
                k("the window is closed", Step::WaitGone(c("Validate Changes"))),
                k("Messages panel to the front", Step::Click(c("Messages tab"))),
                k(
                    "Messages: the board row",
                    Step::WaitPrefix(c(
                        "Update PCB Document Demo.PcbDoc: 1 of 1 changes done",
                    )),
                ),
                k(
                    "Messages: the sheet row",
                    Step::WaitPrefix(c(
                        "Update Schematics in Demo.PrjPcb: 1 of 1 changes done",
                    )),
                ),
            ]);
            v.extend(menu("Project", "Show Differences…"));
            v.extend([
                k(
                    "a new comparison says that there are no differences",
                    Step::WaitPrefix(c(
                        "Show Differences: Demo.PrjPcb and Demo.PcbDoc have no differences",
                    )),
                ),
                k(
                    "… and opens no window",
                    Step::WaitGone(c("Report Differences…")),
                ),
                k("File", Step::Click(c("File"))),
                k("File › Save All", Step::Click(c("Save All"))),
                k("File", Step::Click(c("File"))),
                k(
                    "File › Save All is disabled after saving",
                    Step::WaitEnabled(c("Save All"), false),
                ),
                key("close the menu (Escape)", egui::Key::Escape),
                k("settle", Step::Frames(5)),
            ]);
        }
        _ => {
            let links = || {
                let mut m = menu("Project", "Component Links…");
                m.push(k(
                    "the Edit Component Links window is open",
                    Step::WaitLabel(c("Edit Component Links – Demo.PcbDoc"), 1),
                ));
                m
            };
            v.extend(to_board());
            v.extend(links());
            v.extend([
                k(
                    "in sync: one matched pair",
                    Step::WaitLabel(c("Matched Components (1)"), 1),
                ),
                k(
                    "nothing to write",
                    Step::WaitEnabled(c("Perform Update"), false),
                ),
                k(
                    "click the pair R1 ↔ R1",
                    Step::Click(c("R1 ↔ R1  ·  R0603")),
                ),
                k("< unmatches it", Step::Click(c("<"))),
                k(
                    "no pair left",
                    Step::WaitLabel(c("Matched Components (0)"), 1),
                ),
                k(
                    "one link would be removed",
                    Step::WaitLabel(c("Perform Update will write 0 link(s) and remove 1"), 1),
                ),
                k("Perform Update", Step::Click(c("Perform Update"))),
                k(
                    "a removed link is asked about",
                    Step::WaitLabel(c("1 existing link(s) will be removed. Continue?"), 1),
                ),
                k("Continue", Step::Click(c("Continue"))),
                k(
                    "the summary window",
                    Step::WaitLabel(c("Component Links – Update"), 1),
                ),
                k(
                    "Link Removed: R1",
                    Step::WaitLabel(c("Link Removed: R1"), 1),
                ),
                k("OK", Step::Click(c("OK"))),
                k(
                    "the summary closed",
                    Step::WaitGone(c("Component Links – Update")),
                ),
                k(
                    "the board component is unmatched",
                    Step::WaitLabel(c("Un-Matched Components – board (1)"), 1),
                ),
                k("Close", Step::Click(c("Close"))),
                k(
                    "the window is closed",
                    Step::WaitGone(c("Edit Component Links – Demo.PcbDoc")),
                ),
            ]);
            v.extend(save_close());
            v.extend(open("Projects panel lists Child.SchDoc again"));
            v.extend(to_board());
            v.extend(links());
            v.extend([
                k(
                    "reopened: the schematic part is unmatched",
                    Step::WaitLabel(c("Un-Matched Components – schematic (1)"), 1),
                ),
                k(
                    "reopened: the board component is unmatched (the file has no link)",
                    Step::WaitLabel(c("Un-Matched Components – board (1)"), 1),
                ),
                k(
                    "Add Pairs (Matched By Designator)",
                    Step::Click(c("Add Pairs")),
                ),
                k("1 pairs added", Step::WaitLabel(c("1 pairs added"), 1)),
                k(
                    "the pair is not written yet",
                    Step::WaitLabel(c("R1 ↔ R1  ·  R0603  (not written yet)"), 1),
                ),
                k("Perform Update", Step::Click(c("Perform Update"))),
                k(
                    "the summary window",
                    Step::WaitLabel(c("Component Links – Update"), 1),
                ),
                k(
                    "Link Modified: 1 · Link Removed: 0",
                    Step::WaitLabel(c("Link Modified: 1 · Link Removed: 0"), 1),
                ),
                k("OK", Step::Click(c("OK"))),
                k(
                    "the summary closed",
                    Step::WaitGone(c("Component Links – Update")),
                ),
                k(
                    "the pair is written",
                    Step::WaitLabel(c("R1 ↔ R1  ·  R0603"), 1),
                ),
                k("Close", Step::Click(c("Close"))),
                k(
                    "the window is closed",
                    Step::WaitGone(c("Edit Component Links – Demo.PcbDoc")),
                ),
                k("Edit", Step::Click(c("Edit"))),
                k(
                    "Edit shows Undo Component Links (ONE step)",
                    Step::WaitLabel(c("Undo Component Links  Ctrl+Z"), 1),
                ),
                key("close the menu (Escape)", egui::Key::Escape),
            ]);
            v.extend(save_close());
            v.extend(open("Projects panel lists Child.SchDoc once more"));
            v.extend(to_board());
            v.extend(menu("Design", "Update PCB Document Demo.PcbDoc"));
            v.extend([
                k(
                    "after save and reopen: Update PCB Document finds no differences",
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
        }
    }
    Some(v)
}

pub(super) fn syncopts(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-104 on the sample project: R1's comment is changed in Properties (10k → 4k7) and R1 is nudged
    // (Ctrl+Right). Project › Show Physical Differences… (OK = the saved file) lists "R1 moved" in the
    // Differences panel; a click on it shows R1. Projects panel right-click on the project › Show
    // Differences… › Advanced Mode, First file = Demo.PcbDoc (the saved board) against the board in the editor:
    // "Different Comments (1)", the info line says the differences are shown, not changed; Enter (no row
    // focused, every decision No Updates) closes the window. Project › Project Options… › Comparator: Different
    // Comments = Ignore Differences; ECO Generation: Change Component Footprints = Ignore Differences; OK writes
    // the project file. Show Differences: no differences (the comment is ignored, a move is no logical
    // difference). Child.SchDoc: the part's Footprint R0603 → R0805; Design › Update PCB Document: no
    // differences (footprint change orders are ignored); Show Differences lists Different Footprints (1).
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let retype = |what: &str, old: &str, new: &str| {
        let mut v = vec![
            k(
                &format!("Properties › {what} field ({old})"),
                Step::ClickField(c(old)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            key("End", egui::Key::End),
        ];
        for _ in 0..old.chars().count() {
            v.push(key("Backspace", egui::Key::Backspace));
        }
        v.extend([
            k(&format!("type {new}"), Step::Type(new.to_string())),
            key("Enter applies the field", egui::Key::Enter),
            k("settle", Step::Frames(5)),
        ]);
        v
    };
    let menu = |top: &str, item: &str| {
        vec![
            k(top, Step::Click(c(top))),
            k(&format!("{top} › {item}"), Step::Click(c(item))),
        ]
    };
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
            Step::WaitLabel(c("Child.SchDoc"), 1),
        ),
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(c("Demo.PcbDoc"), false),
        ),
        k("Demo.PcbDoc tab in front", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "board: click R1 by its pad 1 (570,600) mil",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k(
            "Properties shows Component",
            Step::WaitLabel(c("Component"), 1),
        ),
    ];
    v.extend(retype("Comment", "10k", "4k7"));
    v.extend([
        // the canvas takes the keyboard again (the Properties field had it) and R1 stays selected
        k(
            "board: click R1 again",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("settle", Step::Frames(5)),
        k(
            "Ctrl+Right nudges R1 one grid step",
            Step::Key(egui::Key::ArrowRight, egui::Modifiers::COMMAND),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(menu("Project", "Show Physical Differences…"));
    v.extend([
        k(
            "Show Physical Differences window",
            Step::WaitContains(c("as it is in the editor, compared with:")),
        ),
        k("OK = the saved file", Step::Click(c("OK"))),
        k(
            "Differences panel: physical differences with the saved board",
            Step::WaitContains(c(
                "Physical differences between Demo.PcbDoc and Demo.PcbDoc (saved)",
            )),
        ),
        k(
            "Changed Objects group",
            Step::WaitContains(c("Changed Objects (1)")),
        ),
        k(
            "click the R1 moved row (shows R1)",
            Step::ClickContains(c("R1 moved")),
        ),
        k("settle", Step::Frames(5)),
        k(
            "Projects panel: right-click the project",
            Step::RightClick(c("Demo.PrjPcb project")),
        ),
        k(
            "context menu › Show Differences…",
            Step::Click(c("Show Differences…")),
        ),
        k(
            "Choose Documents to Compare",
            Step::WaitLabel(c("Advanced Mode"), 1),
        ),
        k("tick Advanced Mode", Step::Click(c("Advanced Mode"))),
        k(
            "First file field",
            Step::ClickFieldRightOf(c("First file:")),
        ),
        k(
            "type Demo.PcbDoc (the saved board)",
            Step::Type("Demo.PcbDoc".into()),
        ),
        k("OK", Step::Click(c("OK"))),
        k(
            "Differences window: Different Comments (1)",
            Step::WaitLabel(c("Different Comments (1)"), 1),
        ),
        k(
            "Advanced Mode: shown, not changed",
            Step::WaitContains(c("Advanced Mode: the differences are shown, not changed")),
        ),
        key("Enter = the default button (Close)", egui::Key::Enter),
        k(
            "the window closed",
            Step::WaitGone(c("Different Comments (1)")),
        ),
    ]);
    v.extend(menu("Project", "Project Options…"));
    v.extend([
        k("Comparator tab", Step::Click(c("Comparator"))),
        k(
            "Different Comments: Ignore Differences",
            Step::Click(c("Different Comments: Ignore Differences")),
        ),
        k("ECO Generation tab", Step::Click(c("ECO Generation"))),
        k(
            "Change Component Footprints: Ignore Differences",
            Step::Click(c("Change Component Footprints: Ignore Differences")),
        ),
        k("OK writes the project file", Step::Click(c("OK"))),
        // (the Differences panel is in front of Messages here – the window closing is the sign; the install
        // test checks the written keys)
        k(
            "the Project Options window closed",
            Step::WaitGone(c("ECO Generation")),
        ),
    ]);
    v.extend(menu("Project", "Show Differences…"));
    v.extend([
        k(
            "the comment is ignored: no differences",
            Step::WaitContains(c("Demo.PrjPcb and Demo.PcbDoc have no differences")),
        ),
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab in front", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "sheet: click R1's body (3000,3000) mil",
            Step::ClickWorld(sch.clone(), 3000.0, 3000.0),
        ),
        k(
            "Properties shows the part's Footprint row",
            Step::WaitLabel(c("Footprint"), 1),
        ),
    ]);
    v.extend(retype("Footprint", "R0603", "R0805"));
    v.extend(menu("Design", "Update PCB Document Demo.PcbDoc"));
    v.extend([
        k(
            "footprint change orders ignored: no differences",
            Step::WaitPrefix(c("Update PCB Document Demo.PcbDoc: no differences")),
        ),
        k(
            "no Engineering Change Order window",
            Step::WaitGone(c("Validate Changes")),
        ),
    ]);
    v.extend(menu("Project", "Show Differences…"));
    v.extend([
        k(
            "the footprint difference is listed",
            Step::WaitLabel(c("Different Footprints (1)"), 1),
        ),
        key("Escape closes the window", egui::Key::Escape),
        k("closed", Step::WaitGone(c("Different Footprints (1)"))),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

pub(super) fn ecosync(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-211 (ecolong): the same sequence in a project folder with a long name; Report Changes… before
    // Close writes the report and its long path into the window's info line – Close must still be reachable.
    // QUEUE Q-044 (P-sch-pcb-0001, P-sch-pcb-0054): the sample project is in sync with its board – Design ›
    // Update PCB Document Demo.PcbDoc says "no differences". Then Child.SchDoc: Place › Part… › RES › OK,
    // Space turns it, a click at (5000,2200) mil puts the end of its pin 1 on the end of the SIG wire at the
    // port, Esc; Tools › Annotation › Annotate Schematics Quietly names it R2. Design › Update PCB Document
    // Demo.PcbDoc: the Engineering Change Order window lists Add Components (1) "R2 (R0603)", Add Pins To
    // Nets (1) "R2-1 to SIG" and (Q-054) Add Component Class Members (1) "R2 to Child"; the component row is
    // selected and disabled with Space (the two other rows then wait for change #1), enabled again;
    // Validate Changes (3 passed), Execute Changes (3 done), Close: the board
    // comes to the front with the new part selected and one more connection line (4 unrouted); Edit › Undo
    // Update PCB Document removes it in one step, Redo brings it back; File › Save All; Project › Close
    // Project; reopened by path, the comparison finds no differences (install_test checks the saved
    // Demo.PcbDoc: R2 linked to the sheet part, footprint R0603 of Sample.PcbLib, two more pads, one on SIG).
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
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
    let open = |what: &str| {
        vec![
            k("File", Step::Click(c("File"))),
            k(
                "File › Open Project by Path…",
                Step::Click(c("Open Project by Path…")),
            ),
            k("Open Project › path field", Step::ClickTextInput),
            // the field keeps the path of the last open: select it all, the typed path replaces it
            k(
                "Ctrl+A selects the old path",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(what, Step::WaitLabel(c("Child.SchDoc"), 1)),
            k(
                "Projects › double-click Child.SchDoc",
                Step::DoubleClick(c("Child.SchDoc"), false),
            ),
            k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
            k("settle (view fitted)", Step::Frames(10)),
        ]
    };
    let mut v = open("Projects panel lists Child.SchDoc");
    v.extend(update());
    v.extend([
        k(
            "Messages: the sample project is in sync with its board",
            Step::WaitPrefix(c(
                "Update PCB Document Demo.PcbDoc: no differences (1 components",
            )),
        ),
        k(
            "no Engineering Change Order window",
            Step::WaitGone(c("Validate Changes")),
        ),
        k("Place", Step::Click(c("Place"))),
        k("Place › Part…", Step::Click(c("Part…  P, P"))),
        k("Place Part lists RES", Step::WaitLabel(c("RES"), 1)),
        k("Place Part › RES", Step::Click(c("RES"))),
        k("Place Part › OK", Step::Click(c("OK"))),
        k("settle", Step::Frames(3)),
        k(
            "pointer on the sheet (5000,2200) mil",
            Step::HoverWorld(sch.clone(), 5000.0, 2200.0),
        ),
        key(
            "Space turns the part 90° CCW (pins up and down)",
            egui::Key::Space,
        ),
        k("settle", Step::Frames(3)),
        k(
            "click places the part: pin 1 ends on the SIG wire at the port",
            Step::ClickWorld(sch.clone(), 5000.0, 2200.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Tools", Step::Click(c("Tools"))),
        k("Tools › Annotation", Step::ClickContains(c("Annotation"))),
        k(
            "Tools › Annotation › Annotate Schematics Quietly",
            Step::Click(c("Annotate Schematics Quietly")),
        ),
        k(
            "Messages: one designator set (R? → R2)",
            Step::WaitPrefix(c(
                "Annotate Schematics Quietly: 1 designators changed on 1 sheets (Child.SchDoc)",
            )),
        ),
    ]);
    v.extend(update());
    v.extend([
        k(
            "the Engineering Change Order window is open",
            Step::WaitLabel(c("Validate Changes"), 1),
        ),
        k(
            "group Add Components (1)",
            Step::WaitLabel(c("Add Components (1)"), 1),
        ),
        k(
            "group Add Pins To Nets (1)",
            Step::WaitLabel(c("Add Pins To Nets (1)"), 1),
        ),
        k("row R2-1 to SIG", Step::WaitLabel(c("R2-1 to SIG"), 1)),
        // Q-054: the part joins the component class of its sheet
        k(
            "group Add Component Class Members (1)",
            Step::WaitLabel(c("Add Component Class Members (1)"), 1),
        ),
        k("row R2 to Child", Step::WaitLabel(c("R2 to Child"), 1)),
        k(
            "every change is enabled",
            Step::WaitLabel(
                c("3 changes: 3 will be executed, 0 wait for a disabled change, 0 disabled"),
                1,
            ),
        ),
        k("click the row R2 (R0603)", Step::Click(c("R2 (R0603)"))),
        key("Space disables the selected row", egui::Key::Space),
        k(
            "the pin row and the class member row wait for the disabled component row",
            Step::WaitLabel(
                c("3 changes: 0 will be executed, 2 wait for a disabled change, 1 disabled"),
                1,
            ),
        ),
        k(
            "Message column: needs change #1",
            Step::WaitLabel(c("needs change #1"), 2),
        ),
        key("Space enables it again", egui::Key::Space),
        k(
            "all three rows will be executed",
            Step::WaitLabel(
                c("3 changes: 3 will be executed, 0 wait for a disabled change, 0 disabled"),
                1,
            ),
        ),
        k("Validate Changes", Step::Click(c("Validate Changes"))),
        k(
            "Check: all three rows passed",
            Step::WaitLabel(c("Validate Changes: 3 passed, 0 failed"), 1),
        ),
        k("Execute Changes", Step::Click(c("Execute Changes"))),
        k(
            "Done: all three rows done",
            Step::WaitLabel(c("Execute Changes: 3 done, 0 failed"), 1),
        ),
        k(
            "executed rows cannot run again",
            Step::WaitEnabled(c("Execute Changes"), false),
        ),
    ]);
    if name == "ecolong" {
        v.extend([
            k("Report Changes…", Step::Click(c("Report Changes…"))),
            k(
                "toast: the Change Order Report is written",
                Step::WaitPrefix(c("Change Order Report written")),
            ),
        ]);
    }
    v.extend([
        k("Close", Step::Click(c("Close"))),
        k(
            "the window is closed",
            Step::WaitGone(c("Validate Changes")),
        ),
        k("the board came to the front", Step::WaitTab(pcb.clone())),
        k("settle (board fitted)", Step::Frames(10)),
        k(
            "the placed part is selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
        k(
            "one more connection line: R2 pad 1 on SIG (4 drawn)",
            Step::WaitConnections(pcb.clone(), 4, 0),
        ),
        k(
            "status bar: 4 unrouted",
            Step::WaitLabel(c("4 unrouted"), 1),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Update PCB Document (ONE step)",
            Step::Click(c("Undo Update PCB Document  Ctrl+Z")),
        ),
        k(
            "the part and its connection are gone (3 drawn)",
            Step::WaitConnections(pcb.clone(), 3, 0),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Redo Update PCB Document",
            Step::Click(c("Redo Update PCB Document  Ctrl+Y")),
        ),
        k(
            "the part is back (4 drawn)",
            Step::WaitConnections(pcb.clone(), 4, 0),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save All is disabled after saving",
            Step::WaitEnabled(c("Save All"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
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
            "after save and reopen: no differences, now with two components",
            Step::WaitPrefix(c(
                "Update PCB Document Demo.PcbDoc: no differences (2 components",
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

pub(super) fn ecoremove(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-096: what Update PCB Document REMOVES is saved. As in ecosync a second RES is placed on
    // Child.SchDoc (R2, pin 1 on SIG), transferred and saved. Then the part is deleted on the sheet: the
    // window lists Remove Pins From Nets (1) "R2-1 from SIG", Remove Component Class Members (1) "R2 from
    // Child" and Remove Components (1) "R2"; Validate (3 passed), Execute (3 done), Close – the board has
    // one connection line less; Edit › Undo brings the part back in one step, Redo removes it; File › Save
    // All. Then R1 gets the footprint R0805 in Properties (the library Sample0805.PcbLib of the project
    // folder is added with Projects › Add Existing to Project…) and the SIG wire at its pin 2 is deleted:
    // Change Component Footprints (1) "R1: R0603 -> R0805", Remove Pins From Nets (1) "R1-2 from SIG",
    // Remove Nets (1) "SIG (2 free primitives lose their net)"; a double-click on the net row brings the
    // board forward with the copper of the net selected; Validate (3 passed), Execute (3 done), Close,
    // Save All, Close Project; reopened by path the comparison finds no differences (install_test checks
    // the saved Demo.PcbDoc: two components, R1 with the pattern R0805, no R2, no net SIG, four pads less
    // two plus two).
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
    // Q-207: absolute – a relative path typed into the window means "relative to the project folder",
    // and the sample folder may be given relative to the working directory (rust.yml)
    let lib = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.join("Sample0805.PcbLib"))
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
    let run_window = |n: usize| {
        vec![
            k("Validate Changes", Step::Click(c("Validate Changes"))),
            k(
                "Check: every row passed",
                Step::WaitLabel(c(&format!("Validate Changes: {n} passed, 0 failed")), 1),
            ),
            k("Execute Changes", Step::Click(c("Execute Changes"))),
            k(
                "Done: every row done",
                Step::WaitLabel(c(&format!("Execute Changes: {n} done, 0 failed")), 1),
            ),
            k("Close", Step::Click(c("Close"))),
            k(
                "the window is closed",
                Step::WaitGone(c("Validate Changes")),
            ),
            k("the board came to the front", Step::WaitTab(pcb.clone())),
            k("settle (board fitted)", Step::Frames(10)),
        ]
    };
    let mut v = open("Projects panel lists Child.SchDoc");
    v.extend([
        k("Place", Step::Click(c("Place"))),
        k("Place › Part…", Step::Click(c("Part…  P, P"))),
        k("Place Part lists RES", Step::WaitLabel(c("RES"), 1)),
        k("Place Part › RES", Step::Click(c("RES"))),
        k("Place Part › OK", Step::Click(c("OK"))),
        k("settle", Step::Frames(3)),
        k(
            "pointer on the sheet (5000,2200) mil",
            Step::HoverWorld(sch.clone(), 5000.0, 2200.0),
        ),
        key(
            "Space turns the part 90° CCW (pins up and down)",
            egui::Key::Space,
        ),
        k("settle", Step::Frames(3)),
        k(
            "click places the part: pin 1 ends on the SIG wire at the port",
            Step::ClickWorld(sch.clone(), 5000.0, 2200.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Tools", Step::Click(c("Tools"))),
        k("Tools › Annotation", Step::ClickContains(c("Annotation"))),
        k(
            "Tools › Annotation › Annotate Schematics Quietly",
            Step::Click(c("Annotate Schematics Quietly")),
        ),
        k(
            "Messages: one designator set (R? → R2)",
            Step::WaitPrefix(c(
                "Annotate Schematics Quietly: 1 designators changed on 1 sheets (Child.SchDoc)",
            )),
        ),
    ]);
    v.extend(update());
    v.extend([k(
        "the window lists the new part",
        Step::WaitLabel(c("R2 (R0603)"), 1),
    )]);
    v.extend(run_window(3));
    v.extend([k(
        "R2 pad 1 is on SIG (4 connection lines)",
        Step::WaitConnections(pcb.clone(), 4, 0),
    )]);
    v.extend(save_all());
    // --- the part is deleted on the sheet: Remove Component ---
    v.extend(to_sheet());
    v.extend([
        k(
            "sheet: click R2's body (5000,2200) mil",
            Step::ClickWorld(sch.clone(), 5000.0, 2200.0),
        ),
        k(
            "Properties shows the part's Footprint row",
            Step::WaitLabel(c("Footprint"), 1),
        ),
        key("Delete removes the part", egui::Key::Delete),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(update());
    v.extend([
        k(
            "the Engineering Change Order window is open",
            Step::WaitLabel(c("Validate Changes"), 1),
        ),
        k(
            "group Remove Pins From Nets (1)",
            Step::WaitLabel(c("Remove Pins From Nets (1)"), 1),
        ),
        k("row R2-1 from SIG", Step::WaitLabel(c("R2-1 from SIG"), 1)),
        k(
            "group Remove Component Class Members (1)",
            Step::WaitLabel(c("Remove Component Class Members (1)"), 1),
        ),
        k("row R2 from Child", Step::WaitLabel(c("R2 from Child"), 1)),
        k(
            "group Remove Components (1)",
            Step::WaitLabel(c("Remove Components (1)"), 1),
        ),
        k("row R2", Step::WaitLabel(c("R2"), 1)),
        k(
            "every change is enabled",
            Step::WaitLabel(
                c("3 changes: 3 will be executed, 0 wait for a disabled change, 0 disabled"),
                1,
            ),
        ),
    ]);
    v.extend(run_window(3));
    v.extend([
        k(
            "the part and its connection are gone (3 drawn)",
            Step::WaitConnections(pcb.clone(), 3, 0),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Update PCB Document (ONE step)",
            Step::Click(c("Undo Update PCB Document  Ctrl+Z")),
        ),
        k(
            "the part is back (4 drawn)",
            Step::WaitConnections(pcb.clone(), 4, 0),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Redo Update PCB Document",
            Step::Click(c("Redo Update PCB Document  Ctrl+Y")),
        ),
        k(
            "removed again (3 drawn)",
            Step::WaitConnections(pcb.clone(), 3, 0),
        ),
    ]);
    v.extend(save_all());
    // --- another footprint for R1 and a net without pins: Change Component Footprint, Remove Net ---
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
            "Messages: Added Sample0805.PcbLib",
            Step::WaitPrefix(c("Added Sample0805.PcbLib to project")),
        ),
    ]);
    v.extend(to_sheet());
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
            "Properties › Footprint field (R0603)",
            Step::ClickField(c("R0603")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        key("End", egui::Key::End),
    ]);
    for _ in 0.."R0603".len() {
        v.push(key("Backspace", egui::Key::Backspace));
    }
    v.extend([
        k("type R0805", Step::Type("R0805".to_string())),
        key("Enter applies the field", egui::Key::Enter),
        k("settle", Step::Frames(5)),
        k(
            "sheet: click the SIG wire between R1 pin 2 and the port (4000,2000) mil",
            Step::ClickWorld(sch.clone(), 4000.0, 2000.0),
        ),
        k("settle", Step::Frames(3)),
        key(
            "Delete removes the wire: R1 pin 2 touches nothing",
            egui::Key::Delete,
        ),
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
            "row R1: R0603 -> R0805",
            Step::WaitLabel(c("R1: R0603 -> R0805"), 1),
        ),
        k("row R1-2 from SIG", Step::WaitLabel(c("R1-2 from SIG"), 1)),
        k(
            "group Remove Nets (1)",
            Step::WaitLabel(c("Remove Nets (1)"), 1),
        ),
        k(
            "row SIG: its track and via will lose their net",
            Step::WaitLabel(c("SIG (2 free primitives lose their net)"), 1),
        ),
        k(
            "every change is enabled",
            Step::WaitLabel(
                c("3 changes: 3 will be executed, 0 wait for a disabled change, 0 disabled"),
                1,
            ),
        ),
        k(
            "double-click the net row: cross probe to the board",
            Step::DoubleClick(c("SIG (2 free primitives lose their net)"), false),
        ),
        k("the board came to the front", Step::WaitTab(pcb.clone())),
        k("settle", Step::Frames(10)),
        k(
            "the copper of SIG is selected (pad, track, via)",
            Step::WaitSelected(pcb.clone(), 3),
        ),
    ]);
    v.extend(run_window(3));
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

pub(super) fn ecoclasses(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-054 (P-sch-pcb-0058, P-sch-pcb-0116, P-sch-pcb-0005): classes and a differential pair from
    // the sheet to the board. Child.SchDoc: Place › Directives › Parameter Set (P, V, P), Tab pauses, Net
    // Class Name "Signals" typed in Properties, a click puts the directive on the SIG wire. Two RES parts
    // (R2 on SIG, R3 beside it, annotated quietly), net labels D_P / D_N on their free pin ends, Place ›
    // Directives › Differential Pair (P, V, F) with Diff. Pair Class Name "Fast" on both. Design › Update
    // PCB Document: 16 changes – the two parts, their nets and pins, their membership of the sheet's
    // component class, net class Signals with SIG, D_P and D_N, differential pair D and its class Fast;
    // Validate Changes, Execute Changes, Close; Undo / Redo Update PCB Document as ONE step; Save All,
    // Close Project, reopened: no differences (install_test checks the class and pair records of the
    // saved Demo.PcbDoc and the directives of the saved Child.SchDoc).
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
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
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(what, Step::WaitLabel(c("Child.SchDoc"), 1)),
            k(
                "Projects › double-click Child.SchDoc",
                Step::DoubleClick(c("Child.SchDoc"), false),
            ),
            k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
            k("settle (view fitted)", Step::Frames(10)),
        ]
    };
    // an empty Properties field right of `label` gets `text`
    let fill = |label: &str, text: &str| -> Vec<(String, Step)> {
        vec![
            k(
                &format!("Properties › field {label}"),
                Step::ClickFieldRightOf(c(label)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            k(&format!("type {text}"), Step::Type(c(text))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("field now shows {text}"),
                Step::WaitLabel(c(text), 1),
            ),
        ]
    };
    // the Properties field right of `label` gets `new` instead of what it shows
    let retype = |label: &str, new: &str| -> Vec<(String, Step)> {
        vec![
            k(
                &format!("Properties › field {label}"),
                Step::ClickFieldRightOf(c(label)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            k(
                "Ctrl+A selects what the field shows",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k(&format!("type {new}"), Step::Type(c(new))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("field now shows {new}"),
                Step::WaitLabel(c(new), 1),
            ),
        ]
    };
    let resume = || {
        vec![
            k(
                "Properties › Resume placement",
                Step::Click(c("Resume placement")),
            ),
            k("placement runs again", Step::WaitGone(paused.clone())),
        ]
    };
    let mut v = open("Projects panel lists Child.SchDoc");
    // 1. the net class directive on the SIG wire
    v.extend([
        k(
            "pointer on the sheet (4000,2400) mil",
            Step::HoverWorld(sch.clone(), 4000.0, 2400.0),
        ),
        key("P", egui::Key::P),
        key("V", egui::Key::V),
        key(
            "P (P, V, P = Place › Directives › Parameter Set)",
            egui::Key::P,
        ),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
        k(
            "Properties shows Net Class Name",
            Step::WaitLabel(c("Net Class Name"), 1),
        ),
    ]);
    v.extend(fill("Net Class Name", "Signals"));
    v.extend(resume());
    v.extend([
        k(
            "click puts the directive on the SIG wire (4000,2000) mil",
            Step::ClickWorld(sch.clone(), 4000.0, 2000.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // 2. two parts: R2 with pin 1 on SIG, R3 two inches right of it
        k("Place", Step::Click(c("Place"))),
        k("Place › Part…", Step::Click(c("Part…  P, P"))),
        k("Place Part lists RES", Step::WaitLabel(c("RES"), 1)),
        k("Place Part › RES", Step::Click(c("RES"))),
        k("Place Part › OK", Step::Click(c("OK"))),
        k("settle", Step::Frames(3)),
        k(
            "pointer on the sheet (5000,2200) mil",
            Step::HoverWorld(sch.clone(), 5000.0, 2200.0),
        ),
        key(
            "Space turns the part 90° CCW (pins up and down)",
            egui::Key::Space,
        ),
        k("settle", Step::Frames(3)),
        k(
            "click places the first part: pin 1 ends on the SIG wire at the port",
            Step::ClickWorld(sch.clone(), 5000.0, 2200.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click places the second part at (7000,2200) mil",
            Step::ClickWorld(sch.clone(), 7000.0, 2200.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Tools", Step::Click(c("Tools"))),
        k("Tools › Annotation", Step::ClickContains(c("Annotation"))),
        k(
            "Tools › Annotation › Annotate Schematics Quietly",
            Step::Click(c("Annotate Schematics Quietly")),
        ),
        k(
            "Messages: two designators set (R2, R3)",
            Step::WaitPrefix(c(
                "Annotate Schematics Quietly: 2 designators changed on 1 sheets (Child.SchDoc)",
            )),
        ),
        // 3. net labels D_P / D_N on the free pin ends
        k(
            "pointer on the sheet (6000,2600) mil",
            Step::HoverWorld(sch.clone(), 6000.0, 2600.0),
        ),
        key("P", egui::Key::P),
        key("N (P, N = Place Net Label)", egui::Key::N),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
    ]);
    v.extend(retype("Net Name", "D_P"));
    v.extend(resume());
    v.extend([
        k(
            "click places D_P on the end of R2 pin 2 (5000,2400) mil",
            Step::ClickWorld(sch.clone(), 5000.0, 2400.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
    ]);
    v.extend(retype("Net Name", "D_N"));
    v.extend(resume());
    v.extend([
        k(
            "click places D_N on the end of R3 pin 2 (7000,2400) mil",
            Step::ClickWorld(sch.clone(), 7000.0, 2400.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // 4. the two halves of the pair, with their pair class
        k(
            "pointer on the sheet (6000,2600) mil",
            Step::HoverWorld(sch.clone(), 6000.0, 2600.0),
        ),
        key("P", egui::Key::P),
        key("V", egui::Key::V),
        key(
            "F (P, V, F = Place › Directives › Differential Pair)",
            egui::Key::F,
        ),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties shows Diff. Pair Class Name",
            Step::WaitLabel(c("Diff. Pair Class Name"), 1),
        ),
        k(
            "the Net Class Name of the last directive is kept",
            Step::WaitLabel(c("Signals"), 1),
        ),
    ]);
    v.extend(fill("Diff. Pair Class Name", "Fast"));
    v.extend(resume());
    v.extend([
        k(
            "click puts a pair directive on D_P (5000,2400) mil",
            Step::ClickWorld(sch.clone(), 5000.0, 2400.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click puts a pair directive on D_N (7000,2400) mil",
            Step::ClickWorld(sch.clone(), 7000.0, 2400.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
    ]);
    // 5. the change order
    v.extend(update());
    v.extend([
        k(
            "the Engineering Change Order window is open",
            Step::WaitLabel(c("Validate Changes"), 1),
        ),
        k(
            "group Add Components (2)",
            Step::WaitLabel(c("Add Components (2)"), 1),
        ),
        k("group Add Nets (2)", Step::WaitLabel(c("Add Nets (2)"), 1)),
        k(
            "every change is enabled",
            Step::WaitLabel(
                c("16 changes: 16 will be executed, 0 wait for a disabled change, 0 disabled"),
                1,
            ),
        ),
        k("Validate Changes", Step::Click(c("Validate Changes"))),
        k(
            "Check: all 16 rows passed",
            Step::WaitLabel(c("Validate Changes: 16 passed, 0 failed"), 1),
        ),
        k("Execute Changes", Step::Click(c("Execute Changes"))),
        k(
            "Done: all 16 rows done",
            Step::WaitLabel(c("Execute Changes: 16 done, 0 failed"), 1),
        ),
        k("Close", Step::Click(c("Close"))),
        k(
            "the window is closed",
            Step::WaitGone(c("Validate Changes")),
        ),
        k("the board came to the front", Step::WaitTab(pcb.clone())),
        k("settle (board fitted)", Step::Frames(10)),
        k(
            "the two placed parts are selected",
            Step::WaitSelected(pcb.clone(), 2),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Update PCB Document (ONE step)",
            Step::Click(c("Undo Update PCB Document  Ctrl+Z")),
        ),
        k("settle", Step::Frames(5)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Redo Update PCB Document",
            Step::Click(c("Redo Update PCB Document  Ctrl+Y")),
        ),
        k("settle", Step::Frames(5)),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save All is disabled after saving",
            Step::WaitEnabled(c("Save All"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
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
            "after save and reopen: no differences, now with three components",
            Step::WaitPrefix(c(
                "Update PCB Document Demo.PcbDoc: no differences (3 components",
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

pub(super) fn ecoparams(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-054 phase 6 (acceptance 4 and 6): the parameters of a part come to its board component.
    // Child.SchDoc: a click selects R1, Properties › Parameters › Add twice – the rows are renamed
    // Tolerance / Rating and get the values 1% / 0.1W. Design › Update PCB Document: ONE row "Change
    // Component Parameters" for R1 (2 new); Validate Changes, Execute Changes, Close. Back on the sheet
    // Tolerance becomes 5% and Rating is removed: again ONE row (1 changed, 1 removed); executed; Undo /
    // Redo Update PCB Document as one step; Save All, Close Project, reopened: no differences
    // (install_test checks the parameter group of R1 in the saved Demo.PcbDoc and the saved sheet).
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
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
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(what, Step::WaitLabel(c("Child.SchDoc"), 1)),
        ]
    };
    // the sheet to the front, R1 selected
    let select = || {
        vec![
            k(
                "Projects › double-click Child.SchDoc",
                Step::DoubleClick(c("Child.SchDoc"), false),
            ),
            k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
            k("settle (view fitted)", Step::Frames(10)),
            k(
                "sheet: click the part R1 (select)",
                Step::ClickWorld(sch.clone(), 3000.0, 3000.0),
            ),
            k(
                "Properties shows Component",
                Step::WaitLabel(c("Component"), 1),
            ),
        ]
    };
    // Properties › Parameters › Add, the new row renamed and given a value
    let add = |name: &str, value: &str, count: usize| -> Vec<(String, Step)> {
        vec![
            k("Properties › scroll to Add", Step::ScrollTo(c("Add"))),
            k("settle", Step::Frames(3)),
            k("Properties › Parameters › Add", Step::Click(c("Add"))),
            k(
                &format!("section PARAMETERS ({count})"),
                Step::WaitLabel(format!("PARAMETERS ({count})"), 1),
            ),
            k(
                "the new row is in view",
                Step::ScrollToField(c("Parameter1")),
            ),
            k("settle", Step::Frames(3)),
            k(
                "Properties › name field of the new row (Parameter1)",
                Step::ClickField(c("Parameter1")),
            ),
            k("settle (field focused)", Step::Frames(5)),
            k(
                "Ctrl+A selects the name",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k(&format!("type {name}"), Step::Type(c(name))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("the row is named {name}"),
                Step::WaitLabel(c(name), 1),
            ),
            k(
                &format!("Properties › value field right of {name}"),
                Step::ClickFieldRightOfField(c(name)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            k(&format!("type {value}"), Step::Type(c(value))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("the value is {value}"),
                Step::WaitLabel(c(value), 1),
            ),
        ]
    };
    // the change order with its ONE parameters row, executed
    let execute =
        |row: &str| -> Vec<(String, Step)> {
            let mut v = update();
            v.extend([
            k(
                "the Engineering Change Order window is open",
                Step::WaitLabel(c("Validate Changes"), 1),
            ),
            k(
                "group Change Component Parameters (1)",
                Step::WaitLabel(c("Change Component Parameters (1)"), 1),
            ),
            k(&format!("row {row}"), Step::WaitLabel(c(row), 1)),
            k(
                "it is the only change",
                Step::WaitLabel(
                    c("1 changes: 1 will be executed, 0 wait for a disabled change, 0 disabled"),
                    1,
                ),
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
            k("Close", Step::Click(c("Close"))),
            k("the window is closed", Step::WaitGone(c("Validate Changes"))),
            k("the board came to the front", Step::WaitTab(pcb.clone())),
            k("settle (board fitted)", Step::Frames(10)),
        ]);
            v
        };
    let mut v = open("Projects panel lists Child.SchDoc");
    v.extend(select());
    v.push(k(
        "R1 has no parameter beside its comment",
        Step::WaitLabel(c("PARAMETERS (0)"), 1),
    ));
    v.extend(add("Tolerance", "1%", 1));
    v.extend(add("Rating", "0.1W", 2));
    v.extend(execute("R1: 2 new (Tolerance, Rating)"));
    // a changed value and a removed parameter
    v.extend(select());
    v.extend([
        k(
            "the value of Tolerance is in view",
            Step::ScrollToField(c("1%")),
        ),
        k("settle", Step::Frames(3)),
        k(
            "Properties › value field of Tolerance (1%)",
            Step::ClickField(c("1%")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "Ctrl+A selects the value",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type 5%", Step::Type(c("5%"))),
        key("Enter", egui::Key::Enter),
        k("the value is 5%", Step::WaitLabel(c("5%"), 1)),
        k(
            "Properties › × (Remove Rating) of the second row removes Rating",
            Step::Click(c("Remove Rating")),
        ),
        k(
            "section PARAMETERS (1)",
            Step::WaitLabel(c("PARAMETERS (1)"), 1),
        ),
        k("Rating is gone", Step::WaitGone(c("Rating"))),
    ]);
    v.extend(execute("R1: 1 changed (Tolerance), 1 removed (Rating)"));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Update PCB Document (ONE step)",
            Step::Click(c("Undo Update PCB Document  Ctrl+Z")),
        ),
        k("settle", Step::Frames(5)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Redo Update PCB Document",
            Step::Click(c("Redo Update PCB Document  Ctrl+Y")),
        ),
        k("settle", Step::Frames(5)),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save All is disabled after saving",
            Step::WaitEnabled(c("Save All"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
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

pub(super) fn ecoparamsback(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-117 (Q-054 leftover: parameters back to the sheet). Child.SchDoc: R1 gets Tolerance = 1%,
    // Design › Update PCB Document brings it to the board (R1: 1 new). On the sheet Tolerance becomes 5% and
    // Rating = 0.1W is added. The board in front, Design › Update Schematics in Demo.PrjPcb: ONE row in the
    // group Change Component Parameters (R1: 1 changed (Tolerance), 1 removed (Rating)) – Validate, Execute;
    // the sheet part has Tolerance = 1% again and no Rating. Edit › Undo Update Schematics brings the sheet
    // state back in ONE step, Redo takes the board's list again; Save All, Close Project, reopened: Update
    // Schematics and Update PCB Document both find no differences (install_test checks the saved sheet).
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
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
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(what, Step::WaitLabel(c("Child.SchDoc"), 1)),
        ]
    };
    // the sheet to the front, R1 selected
    let select = || {
        vec![
            k(
                "Projects › double-click Child.SchDoc",
                Step::DoubleClick(c("Child.SchDoc"), false),
            ),
            k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
            k("settle (view fitted)", Step::Frames(10)),
            k(
                "sheet: click the part R1 (select)",
                Step::ClickWorld(sch.clone(), 3000.0, 3000.0),
            ),
            k(
                "Properties shows Component",
                Step::WaitLabel(c("Component"), 1),
            ),
        ]
    };
    // Properties › Parameters › Add, the new row renamed and given a value
    let add = |name: &str, value: &str, count: usize| -> Vec<(String, Step)> {
        vec![
            k("Properties › scroll to Add", Step::ScrollTo(c("Add"))),
            k("settle", Step::Frames(3)),
            k("Properties › Parameters › Add", Step::Click(c("Add"))),
            k(
                &format!("section PARAMETERS ({count})"),
                Step::WaitLabel(format!("PARAMETERS ({count})"), 1),
            ),
            k(
                "the new row is in view",
                Step::ScrollToField(c("Parameter1")),
            ),
            k("settle", Step::Frames(3)),
            k(
                "Properties › name field of the new row (Parameter1)",
                Step::ClickField(c("Parameter1")),
            ),
            k("settle (field focused)", Step::Frames(5)),
            k(
                "Ctrl+A selects the name",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k(&format!("type {name}"), Step::Type(c(name))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("the row is named {name}"),
                Step::WaitLabel(c(name), 1),
            ),
            k(
                &format!("Properties › value field right of {name}"),
                Step::ClickFieldRightOfField(c(name)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            k(&format!("type {value}"), Step::Type(c(value))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("the value is {value}"),
                Step::WaitLabel(c(value), 1),
            ),
        ]
    };
    // the change order with its ONE parameters row, executed
    let execute =
        |row: &str| -> Vec<(String, Step)> {
            let mut v = update();
            v.extend([
            k(
                "the Engineering Change Order window is open",
                Step::WaitLabel(c("Validate Changes"), 1),
            ),
            k(
                "group Change Component Parameters (1)",
                Step::WaitLabel(c("Change Component Parameters (1)"), 1),
            ),
            k(&format!("row {row}"), Step::WaitLabel(c(row), 1)),
            k(
                "it is the only change",
                Step::WaitLabel(
                    c("1 changes: 1 will be executed, 0 wait for a disabled change, 0 disabled"),
                    1,
                ),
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
            k("Close", Step::Click(c("Close"))),
            k("the window is closed", Step::WaitGone(c("Validate Changes"))),
            k("the board came to the front", Step::WaitTab(pcb.clone())),
            k("settle (board fitted)", Step::Frames(10)),
        ]);
            v
        };
    let to_board = || {
        vec![
            k(
                "Projects › double-click Demo.PcbDoc",
                Step::DoubleClick(c("Demo.PcbDoc"), false),
            ),
            k("Demo.PcbDoc tab in front", Step::WaitTab(pcb.clone())),
            k("settle (view fitted)", Step::Frames(10)),
        ]
    };
    let back = || {
        vec![
            k("Design", Step::Click(c("Design"))),
            k(
                "Design › Update Schematics in Demo.PrjPcb",
                Step::Click(c("Update Schematics in Demo.PrjPcb")),
            ),
        ]
    };
    let mut v = open("Projects panel lists Child.SchDoc");
    v.extend(select());
    v.push(k(
        "R1 has no parameter beside its comment",
        Step::WaitLabel(c("PARAMETERS (0)"), 1),
    ));
    v.extend(add("Tolerance", "1%", 1));
    v.extend(execute("R1: 1 new (Tolerance)"));
    // the sheet moves away from the board: a changed value and a sheet-only parameter
    v.extend(select());
    v.extend([
        k(
            "the value of Tolerance is in view",
            Step::ScrollToField(c("1%")),
        ),
        k("settle", Step::Frames(3)),
        k(
            "Properties › value field of Tolerance (1%)",
            Step::ClickField(c("1%")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        k(
            "Ctrl+A selects the value",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        k("type 5%", Step::Type(c("5%"))),
        key("Enter", egui::Key::Enter),
        k("the value is 5%", Step::WaitLabel(c("5%"), 1)),
    ]);
    v.extend(add("Rating", "0.1W", 2));
    // the board's list goes back to the sheet
    v.extend(to_board());
    v.extend(back());
    v.extend([
        k(
            "the Engineering Change Order window is open",
            Step::WaitLabel(c("Engineering Change Order – Demo.PrjPcb"), 1),
        ),
        k(
            "group Change Component Parameters (1)",
            Step::WaitLabel(c("Change Component Parameters (1)"), 1),
        ),
        k(
            "row R1: 1 changed (Tolerance), 1 removed (Rating)",
            Step::WaitLabel(c("R1: 1 changed (Tolerance), 1 removed (Rating)"), 1),
        ),
        k(
            "it is the only change",
            Step::WaitLabel(
                c("1 changes: 1 will be executed, 0 wait for a disabled change, 0 disabled"),
                1,
            ),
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
        k("Close", Step::Click(c("Close"))),
        k("the window is closed", Step::WaitGone(c("Validate Changes"))),
        k(
            "Messages: 1 of 1 changes done on Child.SchDoc",
            Step::WaitPrefix(c(
                "Update Schematics in Demo.PrjPcb: 1 of 1 changes done; 1 sheet changed (Child.SchDoc)",
            )),
        ),
    ]);
    v.extend(select());
    v.extend([
        k(
            "the sheet part has ONE parameter again",
            Step::WaitLabel(c("PARAMETERS (1)"), 1),
        ),
        k(
            "… Tolerance with the board's value 1%",
            Step::ScrollToField(c("1%")),
        ),
        k("… and no Rating", Step::WaitGone(c("Rating"))),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Update Schematics (ONE step)",
            Step::Click(c("Undo Update Schematics  Ctrl+Z")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(select());
    v.extend([
        k(
            "undone: two parameters",
            Step::WaitLabel(c("PARAMETERS (2)"), 1),
        ),
        k("undone: Tolerance 5%", Step::ScrollToField(c("5%"))),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Redo Update Schematics",
            Step::Click(c("Redo Update Schematics  Ctrl+Y")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v.extend(select());
    v.extend([
        k(
            "redone: one parameter",
            Step::WaitLabel(c("PARAMETERS (1)"), 1),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save All is disabled after saving",
            Step::WaitEnabled(c("Save All"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("Project menu", Step::Click(c("Project"))),
        k("Project › Close Project", Step::Click(c("Close Project"))),
        k("Demo.PcbDoc tab closed", Step::WaitTabGone(pcb.clone())),
        k(
            "Projects no longer lists Child.SchDoc (project closed)",
            Step::WaitGone(sch.clone()),
        ),
    ]);
    v.extend(open("Projects panel lists Child.SchDoc again"));
    v.extend(to_board());
    v.extend(back());
    v.push(k(
        "after save and reopen: Update Schematics finds no differences",
        Step::WaitPrefix(c(
            "Update Schematics in Demo.PrjPcb: no differences (1 components",
        )),
    ));
    v.extend(update());
    v.extend([
        k(
            "after save and reopen: Update PCB Document finds no differences",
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

pub(super) fn compnets(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-117 (Q-054 leftover; P-sch-pcb-0061 per-component net classes): Project › Project Options…,
    // tab Class Generation: Generate Net Classes for Components is switched on, OK stores it in the project
    // file. Design › Update PCB Document lists 3 changes – Add Net Classes R1_Nets and its two members (the
    // nets GND and SIG on R1's pins); Validate, Execute; Save All, Close Project, reopened: no differences
    // (install_test checks the saved project file and the class record of the saved board).
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
    let title = c("Project Options – Demo.PrjPcb");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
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
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(what, Step::WaitLabel(c("Child.SchDoc"), 1)),
            k(
                "Projects › double-click Child.SchDoc",
                Step::DoubleClick(c("Child.SchDoc"), false),
            ),
            k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
            k("settle (view fitted)", Step::Frames(10)),
        ]
    };
    let update = || {
        vec![
            k("Design", Step::Click(c("Design"))),
            k(
                "Design › Update PCB Document Demo.PcbDoc",
                Step::Click(c("Update PCB Document Demo.PcbDoc")),
            ),
        ]
    };
    let mut v = open("Projects panel lists Child.SchDoc");
    v.extend(update());
    v.extend([
        k(
            "the sample is in sync",
            Step::WaitPrefix(c(
                "Update PCB Document Demo.PcbDoc: no differences (1 components",
            )),
        ),
        k("Project menu", Step::Click(c("Project"))),
        k(
            "Project › Project Options…",
            Step::Click(c("Project Options…")),
        ),
        k(
            "the Project Options window is open",
            Step::WaitLabel(title.clone(), 1),
        ),
        k(
            "the option can be switched",
            Step::WaitEnabled(c("Generate Net Classes for Components"), true),
        ),
        k(
            "Generate Net Classes for Components on",
            Step::Click(c("Generate Net Classes for Components")),
        ),
        k(
            "1 option changed",
            Step::WaitLabel(c("1 option changed – OK writes the project file"), 1),
        ),
        k("OK", Step::Click(c("OK"))),
        k("the window is closed", Step::WaitGone(title.clone())),
        k(
            "Messages: stored in the project file",
            Step::WaitPrefix(c(
                "Project Options: stored in Demo.PrjPcb – Generate Net Classes for Components on",
            )),
        ),
    ]);
    v.extend(update());
    v.extend([
        k(
            "the Engineering Change Order window is open",
            Step::WaitLabel(c("Validate Changes"), 1),
        ),
        k(
            "group Add Net Classes (1)",
            Step::WaitLabel(c("Add Net Classes (1)"), 1),
        ),
        k("row R1_Nets", Step::WaitLabel(c("R1_Nets"), 1)),
        k(
            "group Add Net Class Members (2)",
            Step::WaitLabel(c("Add Net Class Members (2)"), 1),
        ),
        k(
            "row GND to R1_Nets",
            Step::WaitLabel(c("GND to R1_Nets"), 1),
        ),
        k(
            "row SIG to R1_Nets",
            Step::WaitLabel(c("SIG to R1_Nets"), 1),
        ),
        k(
            "3 changes",
            Step::WaitLabel(
                c("3 changes: 3 will be executed, 0 wait for a disabled change, 0 disabled"),
                1,
            ),
        ),
        k("Validate Changes", Step::Click(c("Validate Changes"))),
        k(
            "Check: three rows passed",
            Step::WaitLabel(c("Validate Changes: 3 passed, 0 failed"), 1),
        ),
        k("Execute Changes", Step::Click(c("Execute Changes"))),
        k(
            "Done: three rows done",
            Step::WaitLabel(c("Execute Changes: 3 done, 0 failed"), 1),
        ),
        k("Close", Step::Click(c("Close"))),
        k(
            "the window is closed",
            Step::WaitGone(c("Validate Changes")),
        ),
        k("the board came to the front", Step::WaitTab(pcb.clone())),
        k("settle", Step::Frames(5)),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save All is disabled after saving",
            Step::WaitEnabled(c("Save All"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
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

pub(super) fn ecorooms(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-173 (N-056 measured): Project › Project Options… – Class Generation: Generate Rooms of
    // Child.SchDoc on, OK writes ClassGenCCAutoRoomEnabled=1. Design › Update PCB Document lists ONE change:
    // Add Rooms (1) – Room Child (Scope=InComponentClass('Child')); Validate, Execute, Close; Save All,
    // Close Project, reopened: no differences (install_test checks the room record in the saved Rules6 –
    // name Child, scope, priority 1, the 2000 × 1000 mil rectangle at the origin – and the project key).
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
    let title = c("Project Options – Demo.PrjPcb");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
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
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(what, Step::WaitLabel(c("Child.SchDoc"), 1)),
            k(
                "Projects › double-click Child.SchDoc",
                Step::DoubleClick(c("Child.SchDoc"), false),
            ),
            k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
            k("settle (view fitted)", Step::Frames(10)),
        ]
    };
    let update = || {
        vec![
            k("Design", Step::Click(c("Design"))),
            k(
                "Design › Update PCB Document Demo.PcbDoc",
                Step::Click(c("Update PCB Document Demo.PcbDoc")),
            ),
        ]
    };
    let mut v = open("Projects panel lists Child.SchDoc");
    v.extend([
        k("Project menu", Step::Click(c("Project"))),
        k(
            "Project › Project Options…",
            Step::Click(c("Project Options…")),
        ),
        k(
            "the Project Options window is open",
            Step::WaitLabel(title.clone(), 1),
        ),
        k(
            "nothing changed yet",
            Step::WaitLabel(c("No option changed"), 1),
        ),
        k(
            "tab Class Generation: both sheets give a component class",
            Step::WaitLabel(c("2 of 2 sheets give a component class"), 1),
        ),
        k(
            "Generate Rooms of the second sheet (Child.SchDoc) on",
            Step::ClickNth(c("Generate Rooms"), 1),
        ),
        k(
            "1 option changed",
            Step::WaitLabel(c("1 option changed – OK writes the project file"), 1),
        ),
        k("OK", Step::Click(c("OK"))),
        k("the window is closed", Step::WaitGone(title.clone())),
        k(
            "Messages: stored in the project file",
            Step::WaitPrefix(c(
                "Project Options: stored in Demo.PrjPcb – Generate Rooms of Child.SchDoc on",
            )),
        ),
    ]);
    v.extend(update());
    v.extend([
        k(
            "the Engineering Change Order window is open",
            Step::WaitLabel(c("Validate Changes"), 1),
        ),
        k(
            "1 change: the room",
            Step::WaitLabel(
                c("1 changes: 1 will be executed, 0 wait for a disabled change, 0 disabled"),
                1,
            ),
        ),
        k(
            "group Add Rooms (1)",
            Step::WaitLabel(c("Add Rooms (1)"), 1),
        ),
        k(
            "row Room Child (Scope=InComponentClass('Child'))",
            Step::WaitLabel(c("Room Child (Scope=InComponentClass('Child'))"), 1),
        ),
        k("Validate Changes", Step::Click(c("Validate Changes"))),
        k(
            "Check: the row passed",
            Step::WaitLabel(c("Validate Changes: 1 passed, 0 failed"), 1),
        ),
        k("Execute Changes", Step::Click(c("Execute Changes"))),
        k(
            "Done: the row done",
            Step::WaitLabel(c("Execute Changes: 1 done, 0 failed"), 1),
        ),
        k("Close", Step::Click(c("Close"))),
        k(
            "the window is closed",
            Step::WaitGone(c("Validate Changes")),
        ),
        k("settle", Step::Frames(5)),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save All is disabled after saving",
            Step::WaitEnabled(c("Save All"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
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
            "after save and reopen: no differences (the room is kept)",
            Step::WaitPrefix(c("Update PCB Document Demo.PcbDoc: no differences (")),
        ),
        k(
            "no Engineering Change Order window",
            Step::WaitGone(c("Validate Changes")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
