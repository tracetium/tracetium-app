//! ui-scripts of negated net names (QUEUE Q-338); a module of its own (G22 module split).
use super::*;

impl DriverState {
    /// [`Step::WaitOverbars`]: the last paint of `doc` drew exactly `n` negation bars.
    pub(super) fn wait_overbars(&mut self, doc: &str, n: usize, timeout: bool) {
        let st = self.paint.get(doc).copied().unwrap_or_default();
        if st.negation_bars == n || timeout {
            let d = format!("negation bars {} objects {}", st.negation_bars, st.objects);
            self.finish_step(st.negation_bars == n && st.objects > 0, d);
        }
    }
}

/// `netnegate`: File › Open Project by Path… the sample, Child.SchDoc; Place › Net Label, Tab, Net Name `D\8`, Resume
/// placement, two clicks place `D\8` and `D\9` (one bar each), Undo and Redo; F2 on the first one, `N\R\S\T\`; File ›
/// Save (the install tests read both names with their backslashes in the saved sheet).
/// `netnegate2`: the saved project opened again shows both bars.
pub(super) fn by_name(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let sch = c("Child.SchDoc");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let ctrl = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::COMMAND));
    let bars = |name: &str, n: usize| k(name, Step::WaitOverbars(sch.clone(), n));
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
            Step::DoubleClick(sch.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
    ];
    if name == "netnegate2" {
        v.push(bars("the reopened sheet shows both bars", 2));
        return Some(v);
    }
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    v.extend([
        bars("no bar yet", 0),
        k("Place", Step::Click(c("Place"))),
        k("Place › Net Label", Step::Click(c("Net Label  P, N"))),
        k(
            "pointer on the sheet (1500,1500) mil",
            Step::HoverWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties › field Net Name",
            Step::ClickField(c("NetLabel1")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        ctrl("select the name", egui::Key::A),
        k(r"type D\8", Step::Type(c(r"D\8"))),
        key("Enter", egui::Key::Enter),
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("placement runs again", Step::WaitGone(paused)),
        k(
            r"click places D\8 (1500,1500) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            r"click places D\9 (1500,1700) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 1700.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        bars("a bar over each D", 2),
        ctrl("Ctrl+Z", egui::Key::Z),
        bars("undone: one bar", 1),
        ctrl("Ctrl+Y", egui::Key::Y),
        bars("redone: two bars", 2),
        k(
            r"click the label D\8",
            Step::ClickWorld(sch.clone(), 1520.0, 1530.0),
        ),
        k(
            "pointer over the label",
            Step::HoverWorld(sch.clone(), 1520.0, 1530.0),
        ),
        key("F2 edits the name in place", egui::Key::F2),
        k("settle", Step::Frames(5)),
        k(
            r"type N\R\S\T\ (replaces the highlighted name)",
            Step::Type(c(r"N\R\S\T\")),
        ),
        key("Enter accepts", egui::Key::Enter),
        bars("one bar over NRST, one over D", 2),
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
