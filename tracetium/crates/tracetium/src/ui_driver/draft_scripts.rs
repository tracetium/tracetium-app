//! The ui-script of refused Properties values (QUEUE Q-325, Q-308 step 4); a module of its own for the G23 size
//! ceiling of ui_driver.rs, G22 module split.
use super::*;

/// The second sample project of a ui-script: the sibling sample dir "<arg dir>_other/Demo.PrjPcb" (draftopen drops
/// it, refusedvalue opens it through File › Recent Projects).
pub(super) fn other_project(arg: &str) -> String {
    std::path::Path::new(arg)
        .parent()
        .map(|d| {
            let name = d
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            d.with_file_name(format!("{name}_other"))
                .join("Demo.PrjPcb")
        })
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
}

/// QUEUE Q-325 (Q-308 step 4): a value the Properties field cannot take says why. 12.5m (unknown unit) half-typed
/// into Location X of R1 and Ctrl+S: the old 3000mil stays, the field shows the note under it, Messages gets one
/// line naming field, part and document, File › Save stays disabled (nothing changed). Then a valid 2500mil +
/// Enter clears the note and applies; R|1 as the Designator is refused; Ctrl+S saves (the install tests read
/// Location.X=250 and R1 from the file).
/// Q-326: then 12.5m half-typed again and File › Recent Projects › the other sample (`other_project`, opened first
/// so the recent list holds it): the switch asks nothing and the other project's Messages still show the refusal
/// with "… in the project that was open before this one".
/// Q-327: then the board (in the other sample) – 0.2xx in the Width of the free track of Demo.PcbDoc is refused
/// the same way.
pub(super) fn refused_value(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let child = c("Child.SchDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let note = "\"12.5m\" refused – unknown unit \"m\" – use mm, mil, in or um; kept 3000mil";
    // pointer click into the field showing `old`, clear it, type `new`, keep the keyboard there
    let half_type = |old: &str, new: &str| {
        let mut v = vec![
            k(
                &format!("Properties › click the field showing {old}"),
                Step::ClickField(c(old)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            key("End", egui::Key::End),
        ];
        for _ in 0..old.chars().count() {
            v.push(key("Backspace", egui::Key::Backspace));
        }
        v.push(k(
            &format!("type {new} (no Enter, no Tab)"),
            Step::Type(c(new)),
        ));
        v.push(k("settle (still typing)", Step::Frames(3)));
        v
    };
    let save_disabled = |why: &str| {
        vec![
            k("File", Step::Click(c("File"))),
            k(
                &format!("File › Save is disabled: {why}"),
                Step::WaitEnabled(c("Save  Ctrl+S"), false),
            ),
            key("close the menu (Escape)", egui::Key::Escape),
        ]
    };
    let open_by_path = |path: &str| {
        vec![
            k("File", Step::Click(c("File"))),
            k(
                "File › Open Project by Path…",
                Step::Click(c("Open Project by Path…")),
            ),
            k("Open Project › path field", Step::ClickTextInput),
            // the field may hold the last path (second open): replace it, do not append
            k(
                "Open Project › select all",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k("Open Project › type the path", Step::Type(path.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(
                "Projects panel shows Demo.PrjPcb",
                Step::WaitLabel(c("Demo.PrjPcb"), 1),
            ),
        ]
    };
    // Q-326: the other sample first, so File › Recent Projects lists it in this run
    let prj2 = other_project(arg);
    let other_dir = std::path::Path::new(&prj2)
        .parent()
        .and_then(|d| d.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut v = open_by_path(&prj2);
    v.extend(open_by_path(arg));
    v.extend([
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(child.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(child.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "sheet: click the part R1 (select)",
            Step::ClickWorld(child.clone(), 3000.0, 3000.0),
        ),
        k(
            "Properties shows Component",
            Step::WaitLabel(c("Component"), 1),
        ),
    ]);
    // 1. a half-typed 12.5m in Location X + Ctrl+S: refused, the field and Messages say why
    v.extend(half_type("3000mil", "12.5m"));
    v.extend([
        k(
            "Ctrl+S while the field still has the keyboard",
            Step::Key(egui::Key::S, egui::Modifiers::COMMAND),
        ),
        k("settle", Step::Frames(10)),
        k(
            "the field says why under it (unknown unit, kept 3000mil)",
            Step::WaitLabel(c(note), 1),
        ),
        k(
            "Messages: the warning names field, part and document",
            Step::WaitContains(c(
                "[Warning] Location X of R1 (Child.SchDoc): \"12.5m\" refused",
            )),
        ),
        k(
            "Location X and Y show 3000mil (old value kept)",
            Step::WaitLabel(c("3000mil"), 2),
        ),
    ]);
    v.extend(save_disabled("the refused value changed nothing"));
    // 2. a valid value + Enter: the note goes, the part moves, Ctrl+S saves it
    v.extend(half_type("3000mil", "2500mil"));
    v.extend([
        key("Enter (apply)", egui::Key::Enter),
        k("settle (applied)", Step::Frames(5)),
        k("the note is gone", Step::WaitGone(c(note))),
        k("Location X shows 2500mil", Step::WaitLabel(c("2500mil"), 1)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Move (the valid value was applied)",
            Step::WaitLabel(c("Undo Move  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
    ]);
    // a "|" would cut the designator in the file: refused, R1 is saved below
    v.extend(half_type("R1", "R|1"));
    v.extend([
        key("Enter (Designator R|1)", egui::Key::Enter),
        k(
            "Messages: the designator cannot hold the |",
            Step::WaitContains(c(
                "[Warning] Designator of R1 (Child.SchDoc): \"R|1\" refused",
            )),
        ),
        k(
            "Ctrl+S (save)",
            Step::Key(egui::Key::S, egui::Modifiers::COMMAND),
        ),
        k("settle (saved)", Step::Frames(10)),
    ]);
    v.extend(save_disabled("2500mil was saved"));
    // QUEUE Q-326: 12.5m half-typed again, then File › Recent Projects › the other sample: nothing changed, so no
    // question; the other project's Messages still show the refusal, marked as from the project open before it
    v.extend(half_type("2500mil", "12.5m"));
    v.extend([
        k("File", Step::Click(c("File"))),
        k(
            "File › Recent Projects",
            Step::ClickContains(c("Recent Projects")),
        ),
        k(
            "Recent Projects › the other sample's Demo.PrjPcb",
            Step::ClickContains(format!(
                "{other_dir}{}Demo.PrjPcb",
                std::path::MAIN_SEPARATOR
            )),
        ),
        k(
            "the other project is open (Child.SchDoc tab gone, no save question)",
            Step::WaitTabGone(child.clone()),
        ),
        k(
            "Messages: the refusal of 12.5m survived the switch",
            Step::WaitContains(c(
                "[Warning] Location X of R1 (Child.SchDoc): \"12.5m\" refused",
            )),
        ),
        k(
            "Messages: the line says it is from the project open before this one",
            Step::WaitContains(c(tr_ui::propfield::BEFORE_OPEN.trim_start_matches(" – "))),
        ),
        k(
            "Messages: the line says 2500mil was kept",
            Step::WaitContains(c("kept 2500mil")),
        ),
        k("settle (Messages drawn)", Step::Frames(10)),
        // the look: the Messages line must be visible on screen, not only in the accessibility tree
        k(
            "screenshot refusedvalue_recent.png (next to the sample folders)",
            Step::SaveShot(
                std::path::Path::new(&prj2)
                    .parent()
                    .and_then(|d| d.parent())
                    .unwrap_or(std::path::Path::new("."))
                    .join("refusedvalue_recent.png")
                    .to_string_lossy()
                    .into_owned(),
            ),
        ),
    ]);
    // 3. QUEUE Q-327: the board panel says why too – 0.2xx (unknown unit) in the Width of the free track + Enter
    let pcb = c("Demo.PcbDoc");
    let wnote = "\"0.2xx\" refused – unknown unit \"xx\" – use mm, mil, in or um; kept 0.254mm";
    v.extend([
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "board: click the free track (630..1000, 600 mil)",
            Step::ClickWorld(pcb.clone(), 800.0, 600.0),
        ),
        k("Properties shows Track", Step::WaitLabel(c("Track"), 1)),
    ]);
    v.extend(half_type("0.254mm", "0.2xx"));
    v.extend([
        key("Enter (apply)", egui::Key::Enter),
        k("settle", Step::Frames(10)),
        k(
            "the Width field says why under it (unknown unit, kept 0.254mm)",
            Step::WaitLabel(c(wnote), 1),
        ),
        k(
            "Messages: the warning names field, track and document",
            Step::WaitContains(c("[Warning] Width of Track")),
        ),
        k(
            "Messages line names the board document",
            Step::WaitContains(c("(Demo.PcbDoc): \"0.2xx\" refused")),
        ),
        k(
            "Width shows 0.254mm (old value kept)",
            Step::WaitLabel(c("0.254mm"), 1),
        ),
    ]);
    v.extend(save_disabled(
        "the refused width changed nothing on the board",
    ));
    // 4. QUEUE Q-328: the on-canvas edit of a board string says why too – F2 on a new string, ".Designator" + Enter
    let snote = "\".Designator\" refused – a text starting with \".\" is a special string (.Designator, .Comment …); kept String";
    v.extend([
        k(
            "board: click an empty spot (600, 1120 mil)",
            Step::ClickWorld(pcb.clone(), 600.0, 1120.0),
        ),
        key("P (Place)", egui::Key::P),
        key("S (String)", egui::Key::S),
        k(
            "board: place a string (600, 1120 mil)",
            Step::ClickWorld(pcb.clone(), 600.0, 1120.0),
        ),
        key("Escape (end placing)", egui::Key::Escape),
        k(
            "board: click the new string",
            Step::ClickWorld(pcb.clone(), 630.0, 1140.0),
        ),
        key("F2 (edit the string in place)", egui::Key::F2),
        k("settle (editor open, text highlighted)", Step::Frames(5)),
        k("type .Designator", Step::Type(c(".Designator"))),
        key("Enter (accept)", egui::Key::Enter),
        k("settle", Step::Frames(10)),
        k(
            "the note next to the string says why (special string, kept String)",
            Step::WaitLabel(c(snote), 1),
        ),
        k(
            "Messages: the warning names Text of String and the board document",
            Step::WaitContains(c(
                "[Warning] Text of String (Demo.PcbDoc): \".Designator\" refused",
            )),
        ),
    ]);
    v.push(k("settle", Step::Frames(5)));
    Some(v)
}
