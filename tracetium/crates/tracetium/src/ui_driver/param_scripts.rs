//! The ui-script of the Properties › Parameters grid (QUEUE Q-340 step 2); a module of its own for the G23 size
//! ceiling of ui_driver.rs, G22 module split.
use super::*;

/// QUEUE Q-340 step 2 (plan reviews/Q-340.plan.md finding 5, condition p2-2): Demo.PrjPcb, Child.SchDoc, R1 (RES)
/// › Parameters › Add, value 1%; Edit › Duplicate places a copy at (4500,1500) mil (its designator stays R1 until
/// Q-341), the copy gets 5%; back on R1 the Value ⏷ lists 1% and 5% (values of the same LibReference), picking 5%
/// sets it. Then … › Lock: the value is read-only, no ⏷; Visible still toggles (the new row starts
/// hidden); … › Show Parameter Name: the sheet draws one parameter as `Parameter1: 5%` (paint stats, not a label);
/// screenshot paramgrid.png; … › Unlock restores the ⏷. Q-355: locked again, × removes the row, Ctrl+Z brings it
/// back locked, and the Comment of R1 is locked beside its value; File › Save (install tests read ShowName=T, the lock ReadOnlyState=3 on one row and one Comment, and the two 5%
/// values from Child.SchDoc).
pub(super) fn param_grid(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let doc = c("Child.SchDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let settle = |n: u32| k("settle", Step::Frames(n));
    // the value field of the only row (Parameter1) gets `v`
    let set_value = |v: &str| {
        vec![
            k("the row is in view", Step::ScrollToField(c("Parameter1"))),
            settle(3),
            k(
                "Properties › value field right of Parameter1",
                Step::ClickFieldRightOfField(c("Parameter1")),
            ),
            k("settle (field focused)", Step::Frames(5)),
            k(
                "Ctrl+A selects the value",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k(&format!("type {v}"), Step::Type(c(v))),
            key("Enter", egui::Key::Enter),
            k(&format!("the value is {v}"), Step::WaitLabel(c(v), 1)),
        ]
    };
    let row_menu = |item: &str| {
        vec![
            k(
                "Parameters › row menu …",
                Step::Click(c("Row menu Parameter1")),
            ),
            settle(3),
            k(&format!("… › {item}"), Step::Click(c(item))),
            settle(3),
        ]
    };
    let shot = std::path::Path::new(arg)
        .parent()
        .and_then(|d| d.parent())
        .unwrap_or(std::path::Path::new("."))
        .join("paramgrid.png")
        .to_string_lossy()
        .to_string();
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
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(doc.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "sheet: click the part R1 (3000,3000) mil",
            Step::ClickWorld(doc.clone(), 3000.0, 3000.0),
        ),
        k(
            "Properties shows Component",
            Step::WaitLabel(c("Component"), 1),
        ),
        k("Properties › scroll to Add", Step::ScrollTo(c("Add"))),
        settle(3),
        k("Properties › Parameters › Add", Step::Click(c("Add"))),
        k(
            "section PARAMETERS (1)",
            Step::WaitLabel(c("PARAMETERS (1)"), 1),
        ),
    ];
    v.extend(set_value("1%"));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Duplicate", Step::Click(c("Duplicate  Ctrl+R"))),
        settle(3),
        k(
            "pointer at (4500,1500)",
            Step::HoverWorld(doc.clone(), 4500.0, 1500.0),
        ),
        settle(3),
        k(
            "click places the copy",
            Step::ClickWorld(doc.clone(), 4500.0, 1500.0),
        ),
        settle(3),
        k(
            "right-click ends Duplicate",
            Step::RightClickWorld(doc.clone(), 4500.0, 500.0),
        ),
        settle(3),
        k(
            "sheet: click the copy (4500,1500) mil",
            Step::ClickWorld(doc.clone(), 4500.0, 1500.0),
        ),
        k(
            "the copy has Parameter1 = 1%",
            Step::WaitLabel(c("PARAMETERS (1)"), 1),
        ),
        k("the copy's value is 1%", Step::WaitLabel(c("1%"), 1)),
    ]);
    v.extend(set_value("5%"));
    v.extend([
        k(
            "sheet: click R1 again (3000,3000) mil",
            Step::ClickWorld(doc.clone(), 3000.0, 3000.0),
        ),
        k("R1's value is 1%", Step::WaitLabel(c("1%"), 1)),
        k("Parameters › Value ⏷", Step::Click(c("Values Parameter1"))),
        k("⏷ lists 5% (the copy's value)", Step::WaitLabel(c("5%"), 1)),
        k(
            "⏷ lists 1% too (field + list entry)",
            Step::WaitLabel(c("1%"), 2),
        ),
        k("⏷ › pick 5%", Step::Click(c("5%"))),
        settle(3),
        k("R1's value is now 5%", Step::WaitGone(c("1%"))),
        k("the field shows 5%", Step::WaitLabel(c("5%"), 1)),
    ]);
    v.extend(row_menu("Lock"));
    v.extend([
        k(
            "locked: × still works (Q-355)",
            Step::WaitEnabled(c("Remove Parameter1"), true),
        ),
        k(
            "locked: no Value ⏷ (the value is read-only)",
            Step::WaitGone(c("Values Parameter1")),
        ),
        k(
            "the lock box is on",
            Step::WaitLabel(c("Lock Parameter1"), 1),
        ),
        k(
            "Visible still toggles on a locked row",
            Step::Click(c("Visible Parameter1")),
        ),
        settle(5),
        k(
            "the sheet draws no parameter name yet",
            Step::WaitParamNames(doc.clone(), 0),
        ),
    ]);
    v.extend(row_menu("Show Parameter Name"));
    v.extend([
        k(
            "the sheet draws Parameter1: 5%",
            Step::WaitParamNames(doc.clone(), 1),
        ),
        k("settle (drawn)", Step::Frames(10)),
        k(
            "screenshot paramgrid.png (next to the sample folder)",
            Step::SaveShot(shot),
        ),
    ]);
    v.extend(row_menu("Unlock"));
    v.extend([k(
        "unlocked: the Value ⏷ is back",
        Step::WaitLabel(c("Values Parameter1"), 1),
    )]);
    v.extend(row_menu("Lock"));
    v.extend([
        k(
            "locked: × removes the row",
            Step::Click(c("Remove Parameter1")),
        ),
        k(
            "section PARAMETERS (0)",
            Step::WaitLabel(c("PARAMETERS (0)"), 1),
        ),
        k(
            "Ctrl+Z brings the row back",
            Step::Key(egui::Key::Z, egui::Modifiers::COMMAND),
        ),
        k(
            "section PARAMETERS (1)",
            Step::WaitLabel(c("PARAMETERS (1)"), 1),
        ),
        k(
            "the row is still locked (no Value ⏷)",
            Step::WaitGone(c("Values Parameter1")),
        ),
        k(
            "scroll to the Comment (it has no row in the grid)",
            Step::ScrollTo(c("Lock Comment")),
        ),
        settle(3),
        k("Comment › Lock", Step::Click(c("Lock Comment"))),
        settle(3),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
    ]);
    Some(v)
}

/// Q-355, a parameter whose name alone or value alone is read-only. Child.SchDoc is patched before the start: the
/// Comment of R1 is `5` with `ReadOnlyState=2`, the Rule of the directive at (6500,2200) mil is `Wid` with
/// `ReadOnlyState=1`. R1 › Comment: Lock, unlock, then the value takes 22k. The Rule selected on the sheet: its value
/// takes Width2 with the lock untouched. File › Save (the install tests read a Comment without the key and `Width2` with 1).
pub(super) fn param_state(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let doc = c("Child.SchDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let retype = |old: &str, new: &str| {
        vec![
            k(
                &format!("Properties › field {old}"),
                Step::ClickField(c(old)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            k(
                "Ctrl+A selects the value",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k(&format!("type {new}"), Step::Type(c(new))),
            key("Enter", egui::Key::Enter),
            k(&format!("the value is {new}"), Step::WaitLabel(c(new), 1)),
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
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(doc.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "sheet: click the part R1 (3000,3000) mil",
            Step::ClickWorld(doc.clone(), 3000.0, 3000.0),
        ),
        k("the Comment shows 5", Step::WaitLabel(c("5"), 1)),
        k("Comment › Lock", Step::Click(c("Lock Comment"))),
        k("settle", Step::Frames(3)),
        k("Comment › unlock", Step::Click(c("Lock Comment"))),
        k("settle", Step::Frames(3)),
    ];
    v.extend(retype("5", "22k"));
    v.extend([
        k(
            "sheet: click the text of the Rule (6630,2230) mil",
            Step::ClickWorld(doc.clone(), 6630.0, 2230.0),
        ),
        k("Properties shows it", Step::WaitLabel(c("Lock Rule"), 1)),
        k("settle", Step::Frames(3)),
    ]);
    v.extend(retype("Wid", "Width2"));
    v.extend([
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// QUEUE Q-364 (owner MCP test 0.8.139): a part turned by 180° keeps its designator readable (RefEDA Autoposition, on
/// by default). Child.SchDoc – Place › Part… › RES › OK, Space twice turns the part on the cursor 180°, a click
/// places it at (1500,1500) mil, Esc; File › Save. The install tests read the saved part at 150,150 with
/// Orientation=2 and require that no designator record is stored at 180° / 270° (before the fix it stood on its head)
/// and that the new one carries Justification=8 (turned with it, so it stays in place after a reopen).
pub(super) fn part_upright(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let sch = c("Child.SchDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    Some(vec![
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
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k("Place", Step::Click(c("Place"))),
        k("Place › Part…", Step::Click(c("Part…  P, P"))),
        k("Place Part lists RES", Step::WaitLabel(c("RES"), 1)),
        k("Place Part › RES", Step::Click(c("RES"))),
        k("Place Part › OK", Step::Click(c("OK"))),
        k("settle", Step::Frames(3)),
        k(
            "pointer on the sheet (1500,1500) mil",
            Step::HoverWorld(sch.clone(), 1500.0, 1500.0),
        ),
        key("Space turns the part 90° CCW", egui::Key::Space),
        k("settle", Step::Frames(3)),
        key("Space turns it to 180°", egui::Key::Space),
        k("settle", Step::Frames(3)),
        k(
            "click places the part turned 180° (1500,1500) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ])
}
