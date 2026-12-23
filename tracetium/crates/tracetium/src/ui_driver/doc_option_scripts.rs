//! The ui-script of Properties › Document Options › Page Options (QUEUE Q-347, Q-306).
use super::*;

/// Child.SchDoc of the sample (A4, border with 4 × 4 zones), nothing selected: Sheet Size A2 → 24 zone labels, then
/// Reference Zones off → none, on again; Sheet Size Custom, Width 13000mil, Margin 7000mil refused, X Zones 5; Show
/// Title Block on: drawn as Standard and as ANSI, Standard again; Undo and Redo of it from the Edit menu; File › Save
/// (the install tests read the saved sheet record).
pub(super) fn doc_options(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let doc = c("Child.SchDoc");
    let settle = || k("settle", Step::Frames(5));
    let pick = |now: &str, item: &str| {
        vec![
            k("the list is in view", Step::ScrollTo(c(now))),
            settle(),
            k(&format!("open the list at {now}"), Step::Click(c(now))),
            settle(),
            k(&format!("pick {item}"), Step::Click(c(item))),
            settle(),
        ]
    };
    let set = |now: &str, new: &str| {
        vec![
            k("the field is in view", Step::ScrollToField(c(now))),
            settle(),
            k(&format!("field {now}"), Step::ClickField(c(now))),
            settle(),
            k(
                "select the value (Ctrl+A)",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k(&format!("type {new}"), Step::Type(c(new))),
            k(
                "Enter applies",
                Step::Key(egui::Key::Enter, egui::Modifiers::NONE),
            ),
            settle(),
        ]
    };
    let tick = |name: &str| {
        vec![
            k("the box is in view", Step::ScrollTo(c(name))),
            settle(),
            k(name, Step::Click(c(name))),
            settle(),
        ]
    };
    let menu = |menu: &str, item: &str| {
        vec![
            k(menu, Step::Click(c(menu))),
            k(&format!("{menu} › {item}"), Step::Click(c(item))),
            settle(),
        ]
    };
    let shot = std::path::Path::new(arg)
        .parent()
        .and_then(|d| d.parent())
        .unwrap_or(std::path::Path::new("."))
        .join("docoptions.png")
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
            Step::DoubleClick(doc.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(doc.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "Properties › Page Options (nothing selected)",
            Step::WaitLabel(c("DOCUMENT OPTIONS · PAGE OPTIONS"), 1),
        ),
        k("A4: 16 zone labels", Step::WaitZones(doc.clone(), 16)),
    ];
    v.extend(pick("A4", "A2"));
    v.push(k("A2: 24 zone labels", Step::WaitZones(doc.clone(), 24)));
    v.extend(tick("Reference Zones"));
    v.push(k("no zone labels", Step::WaitZones(doc.clone(), 0)));
    v.extend(tick("Reference Zones"));
    v.push(k("zone labels again", Step::WaitZones(doc.clone(), 24)));
    v.extend(pick("A2", "Custom"));
    v.extend(set("22300mil", "13000mil"));
    v.extend(set("300mil", "7000mil"));
    v.extend([k(
        "the margin is refused",
        Step::WaitContains(c("less than half of the width")),
    )]);
    v.extend(set("8", "5"));
    v.extend(tick("Show Title Block"));
    let block = |what: &str| k(what, Step::WaitTitleBlock(doc.clone(), 1, 0, 0));
    v.push(block("custom page: the Standard block is drawn"));
    v.extend(pick("Standard", "ANSI"));
    v.push(block("custom page: the ANSI block is drawn"));
    v.extend(menu("Edit", "Undo Change Title Block Style  Ctrl+Z"));
    v.push(k("screenshot docoptions.png", Step::SaveShot(shot)));
    v.extend(menu("Edit", "Undo Toggle Title Block  Ctrl+Z"));
    v.extend(menu("Edit", "Redo Toggle Title Block  Ctrl+Y"));
    v.extend(menu("File", "Save  Ctrl+S"));
    v.extend([
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        settle(),
    ]);
    Some(v)
}
