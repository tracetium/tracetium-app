//! The ui-script of the locks and the Part drop-down in the Properties of a placed part; a module of its own (G22).
use super::*;

/// QUEUE Q-349: Child.SchDoc – Place › Part DUAL of Dual.SchLib at (1500,1500) mil; selected, Properties › Lock
/// Designator and Lock Part (the Part list is disabled), unlocked Part A → B, Undo and Redo, locked, File › Save; the
/// tab is closed and the sheet opened again: Lock Part off is an unlock (Edit shows Undo Unlock Part), so the lock was read from
/// the file; the part has no footprint, Properties › Footprint gives it SOIC14; File › Save. The install tests read one
/// PCB model SOIC14, CurrentPartId=2 and DesignatorLocked=T and PartIDLocked=F.
pub(super) fn part_props(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let sch = c("Child.SchDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let ctrl = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::COMMAND));
    let settle = |n: u32| k("settle", Step::Frames(n));
    let dual = std::path::Path::new(arg.trim_matches('"'))
        .with_file_name("Dual.SchLib")
        .display()
        .to_string();
    let open_sheet = || {
        vec![
            k(
                "Projects › double-click Child.SchDoc",
                Step::DoubleClick(sch.clone(), false),
            ),
            k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
            k("settle (view fitted)", Step::Frames(10)),
        ]
    };
    let undo_shows = |label: &str| {
        vec![
            k("Edit", Step::Click(c("Edit"))),
            k(
                &format!("Edit shows Undo {label}"),
                Step::WaitLabel(format!("Undo {label}  Ctrl+Z"), 1),
            ),
            key("close the menu (Escape)", egui::Key::Escape),
            settle(3),
        ]
    };
    let save = || {
        vec![
            k("File", Step::Click(c("File"))),
            k("File › Save", Step::Click(c("Save  Ctrl+S"))),
            k("File", Step::Click(c("File"))),
            k(
                "File › Save is disabled after saving",
                Step::WaitEnabled(c("Save  Ctrl+S"), false),
            ),
            key("close the menu (Escape)", egui::Key::Escape),
            settle(5),
        ]
    };
    let click_part = || {
        vec![
            k(
                "sheet: click the part (1500,1500) mil",
                Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
            ),
            k(
                "Properties shows Component",
                Step::WaitLabel(c("Component"), 1),
            ),
            settle(3),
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
    ];
    v.extend(open_sheet());
    v.extend([
        k("Place", Step::Click(c("Place"))),
        k("Place › Part…", Step::Click(c("Part…  P, P"))),
        k("Place Part lists RES", Step::WaitLabel(c("RES"), 1)),
        k(
            "Place Part › Library field",
            Step::ClickFieldRightOf(c("Library")),
        ),
        k("settle (field focused)", Step::Frames(3)),
        ctrl("select the library path (Ctrl+A)", egui::Key::A),
        k("type the path of Dual.SchLib", Step::Type(dual)),
        k("Place Part › Load", Step::Click(c("Load"))),
        k("Place Part › DUAL", Step::Click(c("DUAL"))),
        k("Place Part › OK", Step::Click(c("OK"))),
        settle(3),
        k(
            "click places part A (1500,1500) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        settle(3),
        key("Esc leaves the tool", egui::Key::Escape),
        settle(3),
    ]);
    v.extend(click_part());
    v.push(k(
        "Properties › Lock Designator",
        Step::Click(c("Lock Designator")),
    ));
    v.push(settle(3));
    v.extend(undo_shows("Lock Designator"));
    v.push(k("Properties › Lock Part", Step::Click(c("Lock Part"))));
    v.push(settle(3));
    v.extend(undo_shows("Lock Part"));
    v.extend([
        k(
            "the Part drop-down of a locked part is disabled",
            Step::WaitEnabled(c("Part A"), false),
        ),
        k("Properties › Lock Part off", Step::Click(c("Lock Part"))),
        settle(3),
        k("open the Part drop-down", Step::Click(c("Part A"))),
        k("pick Part B", Step::Click(c("Part B"))),
        settle(3),
        ctrl("Ctrl+Z", egui::Key::Z),
        k("Undo: part A again", Step::WaitLabel(c("Part A"), 1)),
        ctrl("Ctrl+Y", egui::Key::Y),
        k("Redo: part B", Step::WaitLabel(c("Part B"), 1)),
        k("Properties › Lock Part again", Step::Click(c("Lock Part"))),
        settle(3),
    ]);
    v.extend(save());
    v.extend([
        k(
            "middle-click closes the tab",
            Step::MiddleClick(c("Child.SchDoc tab")),
        ),
        k("Child.SchDoc is closed", Step::WaitTabGone(sch.clone())),
    ]);
    v.extend(open_sheet());
    v.extend(click_part());
    v.extend([
        k(
            "after the reopen it is part B",
            Step::WaitLabel(c("Part B"), 1),
        ),
        k("Properties › Lock Part off", Step::Click(c("Lock Part"))),
        settle(3),
    ]);
    v.extend(undo_shows("Unlock Part"));
    v.extend([
        k(
            "Properties › the empty Footprint field",
            Step::ClickFieldRightOf(c("Footprint")),
        ),
        k("settle (field focused)", Step::Frames(3)),
        k("type SOIC14", Step::Type(c("SOIC14"))),
        key("Enter", egui::Key::Enter),
        settle(3),
    ]);
    v.extend(undo_shows("Add Footprint"));
    v.extend(save());
    Some(v)
}
