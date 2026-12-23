//! Library editor ui-scripts and their steps (QUEUE Q-342 step 2/2, parity P-library-0091); a module of its own for
//! the G23 size ceiling of ui_driver.rs, G22 module split.
use super::*;

/// Executor of [`Step::PathWorldMods`]: every frame from the first point through the click carries
/// `ModifiersChanged(mods)` – no empty idle frame in between, so a held Alt is never seen released (review finding
/// Q-342-p2-1) – each point is one move frame and 3 settle frames, the click (press + release with the modifiers) is
/// at the last point, then the modifiers go up.
pub(super) fn path_world_mods(st: &mut DriverState, step: &Step, timeout: bool) {
    let Step::PathWorldMods(doc, pts, mods, click) = step else {
        return;
    };
    let ps: Option<Vec<egui::Pos2>> = pts.iter().map(|&(x, y)| st.world(doc, x, y)).collect();
    let Some(ps) = ps.filter(|p| !p.is_empty()) else {
        if timeout {
            st.finish_step(false, format!("no view for {doc:?} (or no point)"));
        }
        return;
    };
    let held = egui::Event::ModifiersChanged(*mods);
    for p in &ps {
        st.queue
            .push_back(vec![held.clone(), egui::Event::PointerMoved(*p)]);
        st.queue.extend((0..3).map(|_| vec![held.clone()]));
    }
    let last = ps[ps.len() - 1];
    if *click {
        let b = |pressed| egui::Event::PointerButton {
            pos: last,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: *mods,
        };
        st.queue.push_back(vec![held.clone(), b(true), b(false)]);
        st.queue.push_back(vec![held.clone()]);
    }
    st.queue
        .push_back(vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
    st.finish_step(
        true,
        format!(
            "{} points to {last:?} with {mods:?}, click {click}",
            ps.len()
        ),
    );
}

/// QUEUE Q-342 step 2: library Place › Pin through real keys and fields – Sample.SchLib, component RES, P, P; Tab
/// pauses into Properties: Designator Increment 2, Name D7, Name Increment -1, Resume placement; X mirrors the floating
/// pin (status bar "Pin  180°"); Alt held from (-200, -300) mil, the pointer mostly right to (0, -280), then up to
/// (100, -100) and a click: pin 3 lands on the Alt-down axis y = -300; clicks at (400, -200) and (400, -400) place 5
/// and 7; Esc, Ctrl+S, Project › Close Project, the project opened again from disk: pin 3 at 100 / -300 mil, pin 5
/// is Name D6, Rotation 180 Degrees (read back by the app). The install tests read the saved Sample.SchLib (D7 / 3,
/// D6 / 5, D5 / 7 once each).
pub(super) fn pin_place(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let sym = c("Sample.SchLib|RES");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let open = |expand: bool| {
        let mut v = vec![
            k("File", Step::Click(c("File"))),
            k(
                "File › Open Project by Path…",
                Step::Click(c("Open Project by Path…")),
            ),
            k("Open Project › path field", Step::ClickTextInput),
            k(
                "Open Project › select all",
                Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
            ),
            k("Open Project › type the path", Step::Type(arg.to_string())),
            k("Open Project › Open", Step::Click(c("Open"))),
            k(
                "Projects panel shows Demo.PrjPcb",
                Step::WaitLabel(c("Demo.PrjPcb"), 1),
            ),
        ];
        if expand {
            v.push(k(
                "Projects › Other Documents",
                Step::ClickContains(c("Other Documents")),
            ));
        }
        v.extend([
            k(
                "Projects › double-click Sample.SchLib",
                Step::DoubleClick(c("Sample.SchLib"), false),
            ),
            k("Sample.SchLib tab open", Step::WaitTab(c("Sample.SchLib"))),
            k(
                "SCH Library › Edit Component",
                Step::Click(c("Edit Component")),
            ),
            k("component tab RES open", Step::WaitTab(sym.clone())),
            k("settle (view fitted)", Step::Frames(10)),
        ]);
        v
    };
    // a paused Properties value: click the field right of its label, clear the old text, type, Enter
    let retype = |label: &str, old: &str, new: &str| {
        let mut v = vec![
            k(
                &format!("Properties › field right of {label}"),
                Step::ClickFieldRightOf(c(label)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            key("End", egui::Key::End),
        ];
        v.extend((0..old.chars().count()).map(|_| key("Backspace", egui::Key::Backspace)));
        v.extend([
            k(&format!("type {new}"), Step::Type(c(new))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("{label} now shows {new}"),
                Step::WaitLabel(c(new), 1),
            ),
        ]);
        v
    };
    // select the pin under (x, y) mil and check its Name field and Location
    let pin_at = |x: f64, y: f64, name: &str, at: (f64, f64)| {
        vec![
            k(
                &format!("component: click the pin at ({x}, {y}) mil"),
                Step::ClickWorld(sym.clone(), x, y),
            ),
            k("Properties shows Pin", Step::WaitLabel(c("Pin"), 1)),
            k(
                &format!("Properties › Name field holds {name}"),
                Step::ClickField(c(name)),
            ),
            key("Esc (field left)", egui::Key::Escape),
            k(
                &format!("Location X shows {}mil", at.0),
                Step::WaitLabel(format!("{}mil", at.0), 1),
            ),
            k(
                &format!("Location Y shows {}mil", at.1),
                Step::WaitLabel(format!("{}mil", at.1), 1),
            ),
        ]
    };
    let mut v = open(true);
    v.extend([
        k(
            "pointer onto the component sheet",
            Step::HoverWorld(sym.clone(), -200.0, -300.0),
        ),
        key("P", egui::Key::P),
        key("P (Place › Pin)", egui::Key::P),
        k("status bar: Pin  0°", Step::WaitContains(c("Pin  0°"))),
        key("Tab pauses the placement", egui::Key::Tab),
        k(
            "Properties: PLACEMENT · PAUSED",
            Step::WaitLabel(c("PLACEMENT · PAUSED (Tab resumes)"), 1),
        ),
    ]);
    v.extend(retype("Designator Increment", "1", "2"));
    v.extend(retype("Name", "3", "D7"));
    v.extend(retype("Name Increment", "1", "-1"));
    v.extend([
        k("Resume placement", Step::Click(c("Resume placement"))),
        k(
            "pointer back on the sheet",
            Step::HoverWorld(sym.clone(), -200.0, -300.0),
        ),
        key("X mirrors the floating pin", egui::Key::X),
        k("status bar: Pin  180°", Step::WaitContains(c("Pin  180°"))),
        k(
            "Alt held: (-200, -300) → (0, -280) → (100, -100) mil + click",
            Step::PathWorldMods(
                sym.clone(),
                vec![(-200.0, -300.0), (0.0, -280.0), (100.0, -100.0)],
                egui::Modifiers::ALT,
                true,
            ),
        ),
        k("settle (pin 3 placed)", Step::Frames(5)),
        k(
            "click at (400, -200) mil places pin 5",
            Step::ClickWorld(sym.clone(), 400.0, -200.0),
        ),
        k(
            "click at (400, -400) mil places pin 7",
            Step::ClickWorld(sym.clone(), 400.0, -400.0),
        ),
        k("settle (pins placed)", Step::Frames(5)),
        key("Esc ends the placement", egui::Key::Escape),
        k("settle (tool ended)", Step::Frames(5)),
        k(
            "pointer onto an empty spot",
            Step::HoverWorld(sym.clone(), 0.0, 300.0),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::COMMAND)),
        k(
            "Messages: Saved RES in the SchLib",
            Step::WaitPrefix(c("Saved RES in ")),
        ),
        k("settle (saved)", Step::Frames(10)),
        k("Project", Step::Click(c("Project"))),
        k("Project › Close Project", Step::Click(c("Close Project"))),
        k(
            "RES tab closed (project closed)",
            Step::WaitTabGone(sym.clone()),
        ),
    ]);
    // the Other Documents folder keeps its open state across Close Project (egui keeps it by id)
    v.extend(open(false));
    v.extend(pin_at(50.0, -300.0, "D7", (100.0, -300.0)));
    v.extend(pin_at(350.0, -200.0, "D6", (400.0, -200.0)));
    v.extend([
        k(
            "Properties › Rotation shows 180 Degrees",
            Step::WaitLabel(c("180 Degrees"), 1),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
