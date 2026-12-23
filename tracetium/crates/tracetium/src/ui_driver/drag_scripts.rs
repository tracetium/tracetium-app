//! ui-scripts of drags with a modifier key held (QUEUE Q-344, Q-293) and their step; a module of its own for the G23
//! size ceiling of ui_driver.rs, G22 module split.
use super::*;

/// Executor of [`Step::DragWorldMods`]: the pointer goes to the first point, the primary button goes down, the pointer
/// visits the other points (10 frames each) and the button goes up at the last one. Every frame from the first to the
/// release carries the modifiers – a held key is never seen released on the way – then they go up.
pub(super) fn drag_world_mods(st: &mut DriverState, step: &Step, timeout: bool) {
    let Step::DragWorldMods(doc, pts, mods) = step else {
        return;
    };
    let ps: Option<Vec<egui::Pos2>> = pts.iter().map(|&(x, y)| st.world(doc, x, y)).collect();
    let Some(ps) = ps.filter(|p| p.len() > 1) else {
        if timeout {
            st.finish_step(false, format!("no view for {doc:?} (or no way to go)"));
        }
        return;
    };
    let held = egui::Event::ModifiersChanged(*mods);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: *mods,
    };
    let (first, last) = (ps[0], ps[ps.len() - 1]);
    st.queue
        .push_back(vec![held.clone(), egui::Event::PointerMoved(first)]);
    st.queue.extend((0..40).map(|_| vec![held.clone()]));
    st.queue.push_back(vec![held.clone(), button(first, true)]);
    for w in ps.windows(2) {
        for k in 1..=10 {
            let at = w[0] + (w[1] - w[0]) * (k as f32 / 10.0);
            st.queue
                .push_back(vec![held.clone(), egui::Event::PointerMoved(at)]);
        }
    }
    st.queue.push_back(vec![held.clone(), button(last, false)]);
    st.queue
        .push_back(vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
    st.queue.extend((0..3).map(|_| Vec::new()));
    st.finish_step(true, format!("{first:?} → {last:?} with {mods:?}"));
}

/// QUEUE Q-344: File › Open Project by Path… the sample, Demo.PcbDoc; R1 dragged by its pad at (570, 600) mil with Alt
/// held, first to the left and then far up – it stays on its row; Edit › Undo Move and Redo Move; the free pad at
/// (300, 900) mil dragged with Alt held, first up and then far right – it stays in its column; File › Save. The
/// install tests read both places from the saved Demo.PcbDoc.
pub(super) fn alt_drag(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let pcb = c("Demo.PcbDoc");
    let mut v = open_document(arg, "Demo.PcbDoc");
    v.extend([
        k(
            "board: Alt-drag R1 to the left, then up",
            Step::DragWorldMods(
                pcb.clone(),
                vec![(570.0, 600.0), (470.0, 610.0), (420.0, 800.0)],
                egui::Modifiers::ALT,
            ),
        ),
        k("board: R1 selected", Step::WaitSelected(pcb.clone(), 1)),
    ]);
    v.extend(edit("Undo Move"));
    v.extend(edit("Redo Move"));
    v.extend([
        k(
            "board: Alt-drag the free pad up, then to the right",
            Step::DragWorldMods(
                pcb.clone(),
                vec![(300.0, 900.0), (305.0, 960.0), (450.0, 990.0)],
                egui::Modifiers::ALT,
            ),
        ),
        k(
            "board: the pad is selected",
            Step::WaitSelected(pcb.clone(), 1),
        ),
    ]);
    v.extend(save());
    Some(v)
}

/// QUEUE Q-293: File › Open Project by Path… the sample, Child.SchDoc; a click on R1, Ctrl + click on the note adds it
/// to the selection (2), again removes it (1); R1 dragged with Ctrl held by (500, 200) mil – its wires stay; Edit ›
/// Undo Move and Redo Move; File › Save. The install tests read R1 and its two wires from the saved Child.SchDoc.
pub(super) fn ctrl_drag(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let sch = c("Child.SchDoc");
    let ctrl = egui::Modifiers::COMMAND;
    let mut v = open_document(arg, "Child.SchDoc");
    v.push(k(
        "sheet: click R1",
        Step::ClickWorld(sch.clone(), 3000.0, 3050.0),
    ));
    for (what, n) in [("adds the note", 2), ("removes the note again", 1)] {
        v.push(k(
            &format!("sheet: Ctrl + click {what}"),
            Step::ClickWorldMods(sch.clone(), 7000.0, 3400.0, ctrl),
        ));
        v.push(k(
            &format!("sheet: {n} selected"),
            Step::WaitSelected(sch.clone(), n),
        ));
    }
    v.push(k(
        "sheet: Ctrl-drag R1 away from its wires",
        Step::DragWorldMods(sch, vec![(3000.0, 3050.0), (3500.0, 3250.0)], ctrl),
    ));
    v.extend(edit("Undo Move"));
    v.extend(edit("Redo Move"));
    v.extend(save());
    Some(v)
}

/// The sample project opened by File › Open Project by Path…, its document `doc` in front.
fn open_document(arg: &str, doc: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    vec![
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
        k("window 1600 × 1000", Step::SetWindowSize(1600.0, 1000.0)),
        k("settle", Step::Frames(5)),
        k(
            &format!("Projects › double-click {doc}"),
            Step::DoubleClick(c(doc), false),
        ),
        k(&format!("{doc} tab open"), Step::WaitTab(c(doc))),
        k("settle (view fitted)", Step::Frames(10)),
    ]
}

/// Edit › Undo … / Redo …
fn edit(what: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    vec![
        k("Edit", Step::Click(c("Edit"))),
        k(
            &format!("Edit › {what}"),
            Step::ClickContains(format!("{what} ")),
        ),
        k("settle", Step::Frames(5)),
    ]
}

/// File › Save, and the entry is disabled afterwards.
fn save() -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    vec![
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("saved", Step::Frames(10)),
        k("File (again)", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        k("settle", Step::Frames(5)),
    ]
}
