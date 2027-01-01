//! ui-scripts of the Tab key while placing (properties of the object before it is placed); a module of its own (G22
//! module split).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "placetabp" => placetabp(arg),
        "placetabd" => placetabd(arg),
        "placetabj" => placetabj(arg),
        "placetabl" => placetabl(arg),
        "placetabw" => placetabw(arg),
        "placetabb" => placetabb(arg),
        "placetabs" => placetabs(arg),
        "placetab" => placetab(arg),
        "placetabsch" => placetabsch(arg),
        _ => None,
    }
}

pub(super) fn placetabp(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 4: Child.SchDoc – Place › Part… › RES › OK, Tab pauses
    // (Properties › Part › PLACEMENT · PAUSED, Design Item RES), a click places nothing, Designator R? → R7,
    // Resume placement, two clicks (R7, R8 – counts up), Tab shows R9, Tab resumes, Esc; File › Save
    // (install_test checks Text=R7 / R8 in the saved sheet)
    let sch = c("Child.SchDoc");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let v = vec![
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
        key("Tab pauses the placement", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
        k(
            "Properties › Comment holds the part\'s name (RES has none in the library)",
            Step::WaitLabel(c("RES"), 1),
        ),
        k(
            "click while paused (places nothing)",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        k("Properties › field R?", Step::ClickField(c("R?"))),
        k("settle (field focused)", Step::Frames(5)),
        key("End", egui::Key::End),
        key("Backspace", egui::Key::Backspace),
        key("Backspace", egui::Key::Backspace),
        k("type R7", Step::Type(c("R7"))),
        key("Enter", egui::Key::Enter),
        k("field now shows R7", Step::WaitLabel(c("R7"), 1)),
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("placement runs again", Step::WaitGone(paused.clone())),
        k(
            "click places R7 (1500,1500) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click places R8 (2500,1500) mil",
            Step::ClickWorld(sch.clone(), 2500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab pauses again", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k("the next designator is R9", Step::WaitLabel(c("R9"), 1)),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Part RES",
            Step::WaitLabel(c("Undo Place Part RES  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ];
    Some(v)
}

pub(super) fn placetabd(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 7: Child.SchDoc – P, D, R, Tab pauses (Properties ›
    // Rectangle › PLACEMENT · PAUSED, Border Width Smallest, Fill Filled), Border Width → Large, Filled off, a
    // click fixes no corner, Resume placement, two clicks place the rectangle, Esc; P, D, L, start click, Tab,
    // Width Small → Medium, a click adds no vertex, Tab resumes, click, Esc ends, Esc leaves; P, U, Tab
    // (Properties › Bus Entry › Rotation 0), Space → 90 shown, a click places nothing, Tab resumes, click, Esc;
    // File › Save (install_test checks the Large unfilled rectangle, the Medium line and the turned entry)
    let sch = c("Child.SchDoc");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let v = vec![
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
        // rectangle
        k(
            "pointer on the sheet (1500,1500) mil",
            Step::HoverWorld(sch.clone(), 1500.0, 1500.0),
        ),
        key("P", egui::Key::P),
        key("D (Drawing Tools)", egui::Key::D),
        key("R (P, D, R = Rectangle)", egui::Key::R),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
        k(
            "Properties shows Border Width",
            Step::WaitLabel(c("Border Width"), 1),
        ),
        k(
            "click while paused (fixes no corner)",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "Properties › Border Width combo (Smallest)",
            Step::Click(c("Smallest")),
        ),
        k("settle (list open)", Step::Frames(5)),
        k("Width list › Large", Step::Click(c("Large"))),
        k("settle", Step::Frames(5)),
        k("Border Width shows Large", Step::WaitLabel(c("Large"), 1)),
        k("Properties › Fill › Filled off", Step::Click(c("Filled"))),
        k("settle", Step::Frames(3)),
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("placement runs again", Step::WaitGone(paused.clone())),
        k(
            "corner (1500,1500) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "corner (1900,1200) mil",
            Step::ClickWorld(sch.clone(), 1900.0, 1200.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // line
        k(
            "pointer on the sheet (1500,2500) mil",
            Step::HoverWorld(sch.clone(), 1500.0, 2500.0),
        ),
        key("P", egui::Key::P),
        key("D (Drawing Tools)", egui::Key::D),
        key("L (P, D, L = Line)", egui::Key::L),
        k("settle", Step::Frames(3)),
        k(
            "click starts the line (1500,2500) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 2500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab pauses the line", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "click while paused (adds no vertex)",
            Step::ClickWorld(sch.clone(), 1500.0, 2900.0),
        ),
        k("settle", Step::Frames(3)),
        k("Properties › Width combo (Small)", Step::Click(c("Small"))),
        k("settle (list open)", Step::Frames(5)),
        k("Width list › Medium", Step::Click(c("Medium"))),
        k("settle", Step::Frames(5)),
        k("Width shows Medium", Step::WaitLabel(c("Medium"), 1)),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "click ends the segment (1900,2500) mil",
            Step::ClickWorld(sch.clone(), 1900.0, 2500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc ends the line", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // bus entry
        k(
            "pointer on the sheet (2500,1500) mil",
            Step::HoverWorld(sch.clone(), 2500.0, 1500.0),
        ),
        key("P", egui::Key::P),
        key("U (P, U = Bus Entry)", egui::Key::U),
        k("settle", Step::Frames(3)),
        key("Tab pauses the bus entry", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties shows Bus Entry",
            Step::WaitLabel(c("Bus Entry"), 1),
        ),
        key("Space turns the entry", egui::Key::Space),
        k("Rotation shows 90", Step::WaitLabel(c("90"), 1)),
        k(
            "click while paused (places nothing)",
            Step::ClickWorld(sch.clone(), 2500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "click places the entry (2500,1500) mil",
            Step::ClickWorld(sch.clone(), 2500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Bus Entry",
            Step::WaitLabel(c("Undo Place Bus Entry  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(5)),
    ];
    Some(v)
}

pub(super) fn placetabj(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-010 (UX baseline gap 17 [UX-BASE placement Tab], the remaining tools): Child.SchDoc – P, J, Tab
    // pauses (Properties › Junction › Color), a click places nothing, Tab resumes, a click places the junction;
    // P, V, N, Tab (Properties › Generic No ERC), Suppress All Violations off, a paused click places nothing,
    // Resume placement, click; File › Save. Demo.PcbDoc – Place › Interactive Routing, Tab (paused tool on top
    // of the ROUTING panel), two paused clicks route nothing (Save stays disabled); Tools › Interactive Length
    // Tuning, Tab, Target Length 25mm typed; Place › Interactive Differential Pair Routing, Tab, Resume; P, D, L,
    // Tab (Properties › Linear Dimension › Layer / Direction), Space shows Direction 90, a paused click fixes
    // nothing, Tab resumes, three clicks place it, File › Save (install_test checks the saved records)
    let sch = c("Child.SchDoc");
    let pcb = c("Demo.PcbDoc");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let save_checked = |what: &str| -> Vec<(String, Step)> {
        vec![
            k("File", Step::Click(c("File"))),
            k(
                &format!("File › Save ({what})"),
                Step::Click(c("Save  Ctrl+S")),
            ),
            k("File", Step::Click(c("File"))),
            k(
                "File › Save is disabled after saving",
                Step::WaitEnabled(c("Save  Ctrl+S"), false),
            ),
            key("close the menu (Escape)", egui::Key::Escape),
            k("settle", Step::Frames(5)),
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
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        // junction
        k(
            "pointer on the sheet (1500,1500) mil",
            Step::HoverWorld(sch.clone(), 1500.0, 1500.0),
        ),
        key("P", egui::Key::P),
        key("J (P, J = Junction)", egui::Key::J),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
        k(
            "Properties shows Junction",
            Step::WaitLabel(c("Junction"), 1),
        ),
        k("Properties shows Color", Step::WaitLabel(c("Color"), 1)),
        k(
            "click while paused (places nothing)",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "click places the junction (1500,1500) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // generic no ERC
        k(
            "pointer on the sheet (2500,1500) mil",
            Step::HoverWorld(sch.clone(), 2500.0, 1500.0),
        ),
        key("P", egui::Key::P),
        key("V (Directives)", egui::Key::V),
        key("N (P, V, N = Generic No ERC)", egui::Key::N),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties shows Generic No ERC",
            Step::WaitLabel(c("Generic No ERC"), 1),
        ),
        k(
            "Properties › Suppress All Violations off",
            Step::Click(c("Suppress All Violations")),
        ),
        k("settle", Step::Frames(3)),
        // Q-027: Properties › Symbol (factory Checkbox) → Thin Cross
        k("Properties shows Symbol", Step::WaitLabel(c("Symbol"), 1)),
        k(
            "Properties › Symbol combo (Checkbox)",
            Step::Click(c("Checkbox")),
        ),
        k("settle (list open)", Step::Frames(3)),
        k("Symbol › Thin Cross", Step::Click(c("Thin Cross"))),
        k("settle", Step::Frames(3)),
        k(
            "Symbol combo shows Thin Cross",
            Step::WaitLabel(c("Thin Cross"), 1),
        ),
        k(
            "click while paused (places nothing)",
            Step::ClickWorld(sch.clone(), 2500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("placement runs again", Step::WaitGone(paused.clone())),
        k(
            "click places the marker (2500,1500) mil",
            Step::ClickWorld(sch.clone(), 2500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Generic No ERC",
            Step::WaitLabel(c("Undo Place Generic No ERC  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
    ];
    v.extend(save_checked("Child.SchDoc"));
    v.extend([
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(pcb.clone(), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        // interactive routing
        k(
            "board: pointer onto the GND pad",
            Step::HoverWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Routing",
            Step::Click(c("Interactive Routing  Ctrl+W")),
        ),
        k("Inspector: ROUTING", Step::WaitLabel(c("ROUTING"), 1)),
        k(
            "board: pointer back onto the GND pad",
            Step::HoverWorld(pcb.clone(), 570.0, 600.0),
        ),
        key("Tab pauses routing", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties shows Interactive Routing",
            Step::WaitLabel(c("Interactive Routing"), 1),
        ),
        k(
            "the ROUTING panel stays below",
            Step::WaitLabel(c("ROUTING"), 1),
        ),
        k(
            "click the GND pad while paused (starts no route)",
            Step::ClickWorld(pcb.clone(), 570.0, 600.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "second click while paused (commits nothing)",
            Step::ClickWorld(pcb.clone(), 570.0, 800.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        key("Esc (no route running: leaves the tool)", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        key("Esc again", egui::Key::Escape),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save stays disabled (paused clicks routed nothing)",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // interactive length tuning
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Interactive Length Tuning",
            Step::Click(c("Interactive Length Tuning")),
        ),
        k(
            "board: pointer onto the board",
            Step::HoverWorld(pcb.clone(), 1000.0, 350.0),
        ),
        key("Tab pauses tuning", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties shows Target Length",
            Step::WaitLabel(c("Target Length"), 1),
        ),
        k(
            "Properties › Target Length field (0mm)",
            Step::ClickField(c("0mm")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        key("End", egui::Key::End),
        key("Backspace", egui::Key::Backspace),
        key("Backspace", egui::Key::Backspace),
        key("Backspace", egui::Key::Backspace),
        k("type 25mm", Step::Type(c("25mm"))),
        key("Enter", egui::Key::Enter),
        k("Target Length shows 25mm", Step::WaitLabel(c("25mm"), 1)),
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "board: pointer onto the board",
            Step::HoverWorld(pcb.clone(), 1000.0, 350.0),
        ),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // interactive differential pair routing
        k("Place", Step::Click(c("Place"))),
        k(
            "Place › Interactive Differential Pair Routing",
            Step::Click(c("Interactive Differential Pair Routing")),
        ),
        k(
            "board: pointer onto the board",
            Step::HoverWorld(pcb.clone(), 1000.0, 350.0),
        ),
        key("Tab pauses pair routing", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        // Q-027: Width / Gap From Rule; Width typed 0.2mm, then back to the rule
        k("Properties shows Width", Step::WaitLabel(c("Width"), 1)),
        k("Properties shows Gap", Step::WaitLabel(c("Gap"), 1)),
        k(
            "Width and Gap fields show From Rule",
            Step::WaitLabel(c("From Rule"), 2),
        ),
        k(
            "Properties › Width field (From Rule)",
            Step::ClickField(c("From Rule")),
        ),
        k("settle (field focused)", Step::Frames(5)),
        key("End", egui::Key::End),
    ]);
    for _ in 0.."From Rule".len() {
        v.push(key("Backspace", egui::Key::Backspace));
    }
    v.extend([
        k("type 0.2mm", Step::Type(c("0.2mm"))),
        key("Enter", egui::Key::Enter),
        k("Width shows 0.2mm", Step::WaitLabel(c("0.2mm"), 1)),
        k(
            "Properties shows Width / Gap From Rule",
            Step::WaitLabel(c("Width / Gap From Rule"), 1),
        ),
        k(
            "Properties › Width / Gap From Rule",
            Step::Click(c("Width / Gap From Rule")),
        ),
        k(
            "both fields show From Rule again",
            Step::WaitLabel(c("From Rule"), 2),
        ),
        k(
            "the button is off",
            Step::WaitEnabled(c("Width / Gap From Rule"), false),
        ),
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "board: pointer onto the board",
            Step::HoverWorld(pcb.clone(), 1000.0, 350.0),
        ),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // linear dimension
        k(
            "pointer over the board",
            Step::HoverWorld(pcb.clone(), 1000.0, 350.0),
        ),
        key("P", egui::Key::P),
        key("D", egui::Key::D),
        key("L (P, D, L = Place Linear Dimension)", egui::Key::L),
        k("settle", Step::Frames(3)),
        key("Tab pauses the dimension", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties shows Linear Dimension",
            Step::WaitLabel(c("Linear Dimension"), 1),
        ),
        k("Properties shows Layer", Step::WaitLabel(c("Layer"), 1)),
        k(
            "Properties shows Direction",
            Step::WaitLabel(c("Direction"), 1),
        ),
        key("Space turns the direction", egui::Key::Space),
        k("Direction shows 90", Step::WaitLabel(c("90"), 1)),
        k(
            "click while paused (fixes no point)",
            Step::ClickWorld(pcb.clone(), 1000.0, 350.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
    ]);
    for (what, x, y) in [
        ("first point", 1000.0, 350.0),
        ("second point", 1150.0, 650.0),
        ("line position – places it", 1250.0, 500.0),
    ] {
        v.push(k(
            &format!("click {what} ({x},{y}) mil"),
            Step::ClickWorld(pcb.clone(), x, y),
        ));
    }
    v.push(key("Esc leaves the tool", egui::Key::Escape));
    v.extend(save_checked("Demo.PcbDoc"));
    Some(v)
}

pub(super) fn placetabl(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-010 (gap 17, library editors): Sample.SchLib › RES – P, P, Tab pauses (Properties › Pin ›
    // Designator 3 / Name / Pin Length / Rotation), a click places nothing, Designator → A1, Pin Length → 200mil,
    // Resume, two clicks place A1 and A2 (counted up, 200 mil); P, L, Tab, Width → Medium, Tab, two clicks;
    // P, R, Tab, Filled off, Resume, two clicks; Ctrl+S. Sample.PcbLib › R0603 – P, P, Tab (Properties › Pad ›
    // Designator 3), Designator → P5, a paused click places nothing, Tab resumes, a click places pad P5, File ›
    // Save (install_test checks the saved pins A1 / A2, the unfilled rectangle and pad P5)
    let sym = c("Sample.SchLib|RES");
    let fp = c("Sample.PcbLib|R0603");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let retype = |field: &str, new: &str| -> Vec<(String, Step)> {
        let mut v = vec![
            k(
                &format!("Properties › field {field}"),
                Step::ClickField(c(field)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            key("End", egui::Key::End),
        ];
        for _ in 0..field.chars().count() {
            v.push(key("Backspace", egui::Key::Backspace));
        }
        v.extend([
            k(&format!("type {new}"), Step::Type(c(new))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("field now shows {new}"),
                Step::WaitLabel(c(new), 1),
            ),
        ]);
        v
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
        k(
            "Projects › Other Documents",
            Step::ClickContains(c("Other Documents")),
        ),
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
        // pin
        k(
            "component: pointer onto (0,-300) mil",
            Step::HoverWorld(sym.clone(), 0.0, -300.0),
        ),
        key("P", egui::Key::P),
        key("P (P, P = Pin)", egui::Key::P),
        k("settle", Step::Frames(3)),
        key("Tab pauses the pin", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties shows Pin Length",
            Step::WaitLabel(c("Pin Length"), 1),
        ),
        k(
            "click while paused (places nothing)",
            Step::ClickWorld(sym.clone(), 0.0, -300.0),
        ),
        k("settle", Step::Frames(3)),
    ];
    v.extend(retype("3", "A1"));
    v.extend(retype("300mil", "200mil"));
    v.extend([
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "click places pin A1 (0,-300) mil",
            Step::ClickWorld(sym.clone(), 0.0, -300.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click places pin A2 (0,-600) mil",
            Step::ClickWorld(sym.clone(), 0.0, -600.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab pauses again", egui::Key::Tab),
        k("Designator counted up to A3", Step::WaitLabel(c("A3"), 1)),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // line
        k(
            "component: pointer onto (-500,-450) mil",
            Step::HoverWorld(sym.clone(), -500.0, -450.0),
        ),
        key("P", egui::Key::P),
        key("L (P, L = Line)", egui::Key::L),
        k("settle", Step::Frames(3)),
        key("Tab pauses the line", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k("Properties › Width combo (Small)", Step::Click(c("Small"))),
        k("settle (list open)", Step::Frames(5)),
        k("Width list › Medium", Step::Click(c("Medium"))),
        k("settle", Step::Frames(5)),
        k("Width shows Medium", Step::WaitLabel(c("Medium"), 1)),
        k(
            "click while paused (fixes no corner)",
            Step::ClickWorld(sym.clone(), -500.0, -450.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "line start (-500,-450) mil",
            Step::ClickWorld(sym.clone(), -500.0, -450.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "line end (-300,-450) mil",
            Step::ClickWorld(sym.clone(), -300.0, -450.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // rectangle
        k(
            "component: pointer onto (300,-300) mil",
            Step::HoverWorld(sym.clone(), 300.0, -300.0),
        ),
        key("P", egui::Key::P),
        key("R (P, R = Rectangle)", egui::Key::R),
        k("settle", Step::Frames(3)),
        key("Tab pauses the rectangle", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties shows Border Width",
            Step::WaitLabel(c("Border Width"), 1),
        ),
        k("Properties › Fill › Filled off", Step::Click(c("Filled"))),
        k("settle", Step::Frames(3)),
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "corner (300,-300) mil",
            Step::ClickWorld(sym.clone(), 300.0, -300.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "corner (500,-500) mil",
            Step::ClickWorld(sym.clone(), 500.0, -500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k(
            "component: pointer onto the sheet",
            Step::HoverWorld(sym.clone(), 0.0, -300.0),
        ),
        k("Ctrl+S", Step::Key(egui::Key::S, egui::Modifiers::COMMAND)),
        k(
            "Messages: Saved RES in the SchLib",
            Step::WaitPrefix(c("Saved RES in ")),
        ),
        // footprint pad
        k(
            "Projects › double-click Sample.PcbLib",
            Step::DoubleClick(c("Sample.PcbLib"), false),
        ),
        k("Sample.PcbLib tab open", Step::WaitTab(c("Sample.PcbLib"))),
        k(
            "PCB Library › Edit Footprint",
            Step::Click(c("Edit Footprint")),
        ),
        k("footprint tab R0603 open", Step::WaitTab(fp.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "footprint: zoom out ×0.5",
            Step::ZoomWorld(fp.clone(), 0.0, 0.0, 0.5),
        ),
        k("settle (zoomed)", Step::Frames(5)),
        k(
            "footprint: pointer onto an empty spot",
            Step::HoverWorld(fp.clone(), 0.0, 19.685),
        ),
        key("P", egui::Key::P),
        key("P (P, P = Pad)", egui::Key::P),
        k("settle", Step::Frames(3)),
        key("Tab pauses the pad", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k("Properties shows Pad", Step::WaitLabel(c("Pad"), 1)),
        k(
            "click while paused (places nothing)",
            Step::ClickWorld(fp.clone(), 0.0, 19.685),
        ),
        k("settle", Step::Frames(3)),
    ]);
    // the designator is typed without Enter: the click on Resume placement ends the typing and resumes
    // (a click of the pointer: an accessible one leaves the field focused)
    let mut typed = retype("3", "P5");
    typed.truncate(typed.len() - 2);
    v.extend(typed);
    v.extend([
        k(
            "Properties › Resume placement",
            Step::ClickMods(c("Resume placement"), egui::Modifiers::NONE),
        ),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "footprint: click places pad P5",
            Step::ClickWorld(fp.clone(), 0.0, 19.685),
        ),
        k("settle", Step::Frames(3)),
        key("Escape leaves the tool", egui::Key::Escape),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Pad",
            Step::WaitLabel(c("Undo Place Pad  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k(
            "Messages: Saved R0603 in the PcbLib",
            Step::WaitPrefix(c("Saved R0603 in ")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

pub(super) fn placetabw(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 6: Child.SchDoc – P, W, start click, Tab pauses (Properties
    // › Wire › PLACEMENT · PAUSED, Width Small), a click adds no vertex, Width → Large, Resume placement, end
    // click, Esc finishes, Esc leaves; P, B, Tab, Width Medium → Smallest, Tab resumes, two clicks, Esc, Esc;
    // P, S, Tab, Designator Sheet1 → Power1 (File Name follows: Power1.SchDoc), a click fixes no corner, Resume,
    // two symbols (Power1, Power2 + their files), Esc; P, F, Tab, Text → Note A, Tab resumes, two clicks, Esc,
    // Esc; File › Save (install_test checks the Large wire, the Smallest bus, Power1 / Power2(.SchDoc), Note A)
    let sch = c("Child.SchDoc");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let retype = |field: &str, new: &str| -> Vec<(String, Step)> {
        let mut v = vec![
            k(
                &format!("Properties › field {field}"),
                Step::ClickField(c(field)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            key("End", egui::Key::End),
        ];
        for _ in 0..field.chars().count() {
            v.push(key("Backspace", egui::Key::Backspace));
        }
        v.extend([
            k(&format!("type {new}"), Step::Type(c(new))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("field now shows {new}"),
                Step::WaitLabel(c(new), 1),
            ),
        ]);
        v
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
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        // wire
        k(
            "pointer on the sheet (1500,1500) mil",
            Step::HoverWorld(sch.clone(), 1500.0, 1500.0),
        ),
        key("P", egui::Key::P),
        key("W (P, W = Place Wire)", egui::Key::W),
        k("settle", Step::Frames(3)),
        k(
            "click starts the wire (1500,1500) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
        k("Properties shows Width", Step::WaitLabel(c("Width"), 1)),
        k(
            "click while paused (adds no vertex)",
            Step::ClickWorld(sch.clone(), 1500.0, 1900.0),
        ),
        k("settle", Step::Frames(3)),
        k("Properties › Width combo (Small)", Step::Click(c("Small"))),
        k("settle (list open)", Step::Frames(5)),
        k("Width list › Large", Step::Click(c("Large"))),
        k("settle", Step::Frames(5)),
        k("Width shows Large", Step::WaitLabel(c("Large"), 1)),
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("placement runs again", Step::WaitGone(paused.clone())),
        k(
            "click ends the segment (1900,1500) mil",
            Step::ClickWorld(sch.clone(), 1900.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc finishes the wire", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // bus
        k(
            "pointer on the sheet (1500,2500) mil",
            Step::HoverWorld(sch.clone(), 1500.0, 2500.0),
        ),
        key("P", egui::Key::P),
        key("B (P, B = Place Bus)", egui::Key::B),
        k("settle", Step::Frames(3)),
        key("Tab pauses the bus placement", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k("Properties › Width combo (Small)", Step::Click(c("Small"))),
        k("settle (list open)", Step::Frames(5)),
        k("Width list › Smallest", Step::Click(c("Smallest"))),
        k("settle", Step::Frames(5)),
        k("Width shows Smallest", Step::WaitLabel(c("Smallest"), 1)),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "click starts the bus (1500,2500) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 2500.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click (1900,2500) mil",
            Step::ClickWorld(sch.clone(), 1900.0, 2500.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc finishes the bus", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // sheet symbol
        k(
            "pointer on the sheet (2500,1500) mil",
            Step::HoverWorld(sch.clone(), 2500.0, 1500.0),
        ),
        key("P", egui::Key::P),
        key("S (P, S = Place Sheet Symbol)", egui::Key::S),
        k("settle", Step::Frames(3)),
        key("Tab pauses the sheet symbol", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "Properties shows File Name",
            Step::WaitLabel(c("File Name"), 1),
        ),
        k(
            "click while paused (fixes no corner)",
            Step::ClickWorld(sch.clone(), 2500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
    ];
    v.extend(retype("Sheet1", "Power1"));
    v.extend([
        k(
            "File Name follows: Power1.SchDoc",
            Step::WaitLabel(c("Power1.SchDoc"), 1),
        ),
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("placement runs again", Step::WaitGone(paused.clone())),
        k(
            "corner (2500,1500) mil",
            Step::ClickWorld(sch.clone(), 2500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "corner (3000,1100) mil – Power1",
            Step::ClickWorld(sch.clone(), 3000.0, 1100.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "corner (3300,1500) mil",
            Step::ClickWorld(sch.clone(), 3300.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "corner (3800,1100) mil – Power2",
            Step::ClickWorld(sch.clone(), 3800.0, 1100.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        // text frame
        k(
            "pointer on the sheet (1500,3200) mil",
            Step::HoverWorld(sch.clone(), 1500.0, 3200.0),
        ),
        key("P", egui::Key::P),
        key("F (P, F = Place Text Frame)", egui::Key::F),
        k("settle", Step::Frames(3)),
        key("Tab pauses the text frame", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        k(
            "click while paused (fixes no corner)",
            Step::ClickWorld(sch.clone(), 1500.0, 3200.0),
        ),
        k("settle", Step::Frames(3)),
    ]);
    v.extend(retype("Type @ to refer to a designator", "Note A"));
    v.extend([
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "corner (1500,3200) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 3200.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "corner (2200,2800) mil",
            Step::ClickWorld(sch.clone(), 2200.0, 2800.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Text Frame",
            Step::WaitLabel(c("Undo Place Text Frame  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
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

pub(super) fn placetabb(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 3: board P, V, Tab pauses the via placement (Properties ›
    // Via › PLACEMENT · PAUSED with the rule values 1.27mm / 0.7112mm), a click places nothing, Diameter 1.2mm,
    // Hole Size 0.6mm, Resume placement, a click places a via (1000,400) mil, Esc; P, L (no View Configuration
    // any more), Tab, Width 0.254mm → 0.5mm, Tab resumes, clicks (300,300) → (700,300) mil, Esc ends the line,
    // Esc leaves; File › Save (install_test checks the via 1.2 / 0.6 mm and the 0.5 mm track in the saved file)
    let pcb = c("Demo.PcbDoc");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let retype = |field: &str, new: &str| -> Vec<(String, Step)> {
        let mut v = vec![
            k(
                &format!("Properties › field {field}"),
                Step::ClickField(c(field)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            key("End", egui::Key::End),
        ];
        for _ in 0..field.chars().count() {
            v.push(key("Backspace", egui::Key::Backspace));
        }
        v.extend([
            k(&format!("type {new}"), Step::Type(c(new))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("field now shows {new}"),
                Step::WaitLabel(c(new), 1),
            ),
        ]);
        v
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
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(c("Demo.PcbDoc"), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "pointer on the board (1000,400) mil",
            Step::HoverWorld(pcb.clone(), 1000.0, 400.0),
        ),
        key("P", egui::Key::P),
        key("V (P, V = Place Via)", egui::Key::V),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
        k(
            "click while paused (places nothing)",
            Step::ClickWorld(pcb.clone(), 1000.0, 400.0),
        ),
        k("settle", Step::Frames(3)),
    ];
    v.extend(retype("1.27mm", "1.2mm"));
    v.extend(retype("0.7112mm", "0.6mm"));
    v.extend([
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("placement runs again", Step::WaitGone(paused.clone())),
        k(
            "click places a via (1000,400) mil",
            Step::ClickWorld(pcb.clone(), 1000.0, 400.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the via tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Via",
            Step::WaitLabel(c("Undo Place Via  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k(
            "pointer on the board (300,300) mil",
            Step::HoverWorld(pcb.clone(), 300.0, 300.0),
        ),
        key("P", egui::Key::P),
        key("L (P, L = Place Line)", egui::Key::L),
        k("settle", Step::Frames(3)),
        k(
            "no View Configuration tab",
            Step::WaitTabGone(c("View Configuration")),
        ),
        key("Tab pauses the line", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
    ]);
    v.extend(retype("0.254mm", "0.5mm"));
    v.extend([
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "click the line start (300,300) mil",
            Step::ClickWorld(pcb.clone(), 300.0, 300.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click the line end (700,300) mil",
            Step::ClickWorld(pcb.clone(), 700.0, 300.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc ends the line", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Track",
            Step::WaitLabel(c("Undo Place Track  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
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

pub(super) fn placetabs(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 5: board P, A, Tab pauses the arc placement (Properties ›
    // Arc › PLACEMENT · PAUSED), a click places nothing, Width 0.254mm → 0.4mm, Layer Top Layer → Mechanical 16,
    // Tab resumes, three clicks place the arc (centre 25,20 mm, radius 5 mm), Esc; P, F, Tab, a click places
    // nothing, Resume placement, two clicks place a fill (5,20)-(10,25) mm on Mechanical 16, Esc, Esc; File ›
    // Save (install_test checks the saved arc width 0.4 mm and both objects on Mechanical 16)
    let pcb = c("Demo.PcbDoc");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let mm = |v: f64| v / 0.0254;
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
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(c("Demo.PcbDoc"), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "pointer on the board (25,20) mm",
            Step::HoverWorld(pcb.clone(), mm(25.0), mm(20.0)),
        ),
        key("P", egui::Key::P),
        key("A (P, A = Place Arc)", egui::Key::A),
        k("settle", Step::Frames(3)),
        k(
            "status bar names Tab",
            Step::WaitLabel(
                c("Arc · centre, radius + start, end · Tab properties · Esc finish"),
                1,
            ),
        ),
        key("Tab pauses the placement", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
        k(
            "click while paused (starts no arc)",
            Step::ClickWorld(pcb.clone(), mm(25.0), mm(20.0)),
        ),
        k("settle", Step::Frames(3)),
        k("Properties › field 0.254mm", Step::ClickField(c("0.254mm"))),
        k("settle (field focused)", Step::Frames(5)),
        key("End", egui::Key::End),
    ];
    for _ in 0.."0.254mm".len() {
        v.push(key("Backspace", egui::Key::Backspace));
    }
    v.extend([
        k("type 0.4mm", Step::Type(c("0.4mm"))),
        key("Enter", egui::Key::Enter),
        k("field now shows 0.4mm", Step::WaitLabel(c("0.4mm"), 1)),
        k(
            "Properties › Layer combo (Top Layer)",
            Step::ClickNth(c("Top Layer"), PLACETABS_COMBO_NTH),
        ),
        k("settle (list open)", Step::Frames(5)),
        k(
            "Layer list › Mechanical 16",
            Step::Click(c("Mechanical 16")),
        ),
        k("settle", Step::Frames(5)),
        k(
            "Layer shows Mechanical 16",
            Step::WaitLabel(c("Mechanical 16"), 1),
        ),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "click the centre (25,20) mm",
            Step::ClickWorld(pcb.clone(), mm(25.0), mm(20.0)),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click radius + start (30,20) mm",
            Step::ClickWorld(pcb.clone(), mm(30.0), mm(20.0)),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click the end (25,25) mm",
            Step::ClickWorld(pcb.clone(), mm(25.0), mm(25.0)),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the arc tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Arc",
            Step::WaitLabel(c("Undo Place Arc  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
        k(
            "pointer on the board (5,20) mm",
            Step::HoverWorld(pcb.clone(), mm(5.0), mm(20.0)),
        ),
        key("P", egui::Key::P),
        key("F (P, F = Place Fill)", egui::Key::F),
        k("settle", Step::Frames(3)),
        key("Tab pauses the fill", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
        k(
            "click while paused (no corner)",
            Step::ClickWorld(pcb.clone(), mm(5.0), mm(20.0)),
        ),
        k("settle", Step::Frames(3)),
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("placement runs again", Step::WaitGone(paused.clone())),
        k(
            "click the first corner (5,20) mm",
            Step::ClickWorld(pcb.clone(), mm(5.0), mm(20.0)),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click the opposite corner (10,25) mm",
            Step::ClickWorld(pcb.clone(), mm(10.0), mm(25.0)),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the fill tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place Fill",
            Step::WaitLabel(c("Undo Place Fill  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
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

pub(super) fn placetab(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 1: board P, S, Tab pauses the placement (Properties ›
    // PLACEMENT · PAUSED), a click places nothing, Text String → REV-C, Text Height 1.524mm → 2mm, Rotation 0 →
    // 90, Resume placement, a click places REV-C, Tab / Tab pause + resume, Esc, File › Save (install_test checks
    // REV-C in the saved file)
    let pcb = c("Demo.PcbDoc");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let retype = |field: &str, new: &str| -> Vec<(String, Step)> {
        let mut v = vec![
            k(
                &format!("Properties › field {field}"),
                Step::ClickField(c(field)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            key("End", egui::Key::End),
        ];
        for _ in 0..field.chars().count() {
            v.push(key("Backspace", egui::Key::Backspace));
        }
        v.extend([
            k(&format!("type {new}"), Step::Type(c(new))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("field now shows {new}"),
                Step::WaitLabel(c(new), 1),
            ),
        ]);
        v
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
        k(
            "Projects › double-click Demo.PcbDoc",
            Step::DoubleClick(c("Demo.PcbDoc"), false),
        ),
        k("Demo.PcbDoc tab open", Step::WaitTab(pcb.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "pointer on the board (300,300) mil",
            Step::HoverWorld(pcb.clone(), 300.0, 300.0),
        ),
        key("P", egui::Key::P),
        key("S (P, S = Place String)", egui::Key::S),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
        k(
            "click while paused (places nothing)",
            Step::ClickWorld(pcb.clone(), 300.0, 300.0),
        ),
        k("settle", Step::Frames(3)),
    ];
    v.extend(retype("String", "REV-C"));
    v.extend(retype("1.524mm", "2mm"));
    v.extend(retype("0", "90"));
    v.extend([
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("placement runs again", Step::WaitGone(paused.clone())),
        k(
            "click places REV-C (300,300) mil",
            Step::ClickWorld(pcb.clone(), 300.0, 300.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "pointer on the board (300,900) mil",
            Step::HoverWorld(pcb.clone(), 300.0, 900.0),
        ),
        key("Tab pauses again", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit shows Undo Place String",
            Step::WaitLabel(c("Undo Place String  Ctrl+Z"), 1),
        ),
        key("close the menu (Escape)", egui::Key::Escape),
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

pub(super) fn placetabsch(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 2 (sheet): Child.SchDoc – P, N, Tab pauses (Properties ›
    // Net Label › PLACEMENT · PAUSED), a click places nothing, Net Name NetLabel1 → D0, Resume placement, two
    // clicks (D0, D1 – the number counts up), Esc; P, O, Tab, Name VCC → 3V3, Tab resumes, click, Esc;
    // File › Save (install_test checks Text=D0 / D1 / 3V3 in the saved sheet)
    let sch = c("Child.SchDoc");
    let paused = c("PLACEMENT · PAUSED (Tab resumes)");
    let key = |name: &str, kk: egui::Key| k(name, Step::Key(kk, egui::Modifiers::NONE));
    let retype = |field: &str, new: &str| -> Vec<(String, Step)> {
        let mut v = vec![
            k(
                &format!("Properties › field {field}"),
                Step::ClickField(c(field)),
            ),
            k("settle (field focused)", Step::Frames(5)),
            key("End", egui::Key::End),
        ];
        for _ in 0..field.chars().count() {
            v.push(key("Backspace", egui::Key::Backspace));
        }
        v.extend([
            k(&format!("type {new}"), Step::Type(c(new))),
            key("Enter", egui::Key::Enter),
            k(
                &format!("field now shows {new}"),
                Step::WaitLabel(c(new), 1),
            ),
        ]);
        v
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
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(c("Child.SchDoc"), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(sch.clone())),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "pointer on the sheet (1500,1500) mil",
            Step::HoverWorld(sch.clone(), 1500.0, 1500.0),
        ),
        key("P", egui::Key::P),
        key("N (P, N = Place Net Label)", egui::Key::N),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k(
            "Properties shows PLACEMENT · PAUSED",
            Step::WaitLabel(paused.clone(), 1),
        ),
        k(
            "Properties shows Net Name",
            Step::WaitLabel(c("Net Name"), 1),
        ),
        k(
            "click while paused (places nothing)",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
    ];
    v.extend(retype("NetLabel1", "D0"));
    v.extend([
        k(
            "Properties › Resume placement",
            Step::Click(c("Resume placement")),
        ),
        k("placement runs again", Step::WaitGone(paused.clone())),
        k(
            "click places D0 (1500,1500) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 1500.0),
        ),
        k("settle", Step::Frames(3)),
        k(
            "click places D1 (1500,1700) mil",
            Step::ClickWorld(sch.clone(), 1500.0, 1700.0),
        ),
        k("settle", Step::Frames(3)),
        key("Esc leaves the tool", egui::Key::Escape),
        k("settle", Step::Frames(3)),
        k(
            "pointer on the sheet (2000,1500) mil",
            Step::HoverWorld(sch.clone(), 2000.0, 1500.0),
        ),
        key("P", egui::Key::P),
        key("O (P, O = Place Power Port)", egui::Key::O),
        k("settle", Step::Frames(3)),
        key("Tab pauses the placement", egui::Key::Tab),
        k("paused", Step::WaitLabel(paused.clone(), 1)),
    ]);
    v.extend(retype("VCC", "3V3"));
    v.extend([
        key("Tab resumes", egui::Key::Tab),
        k("resumed", Step::WaitGone(paused.clone())),
        k(
            "click places 3V3 (2000,1500) mil",
            Step::ClickWorld(sch.clone(), 2000.0, 1500.0),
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
    ]);
    Some(v)
}
