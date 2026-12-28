//! ui-driver steps and the scripts of the multi-board assembly block view (QUEUE Q-215 ph4b step d) and 3D view
//! (ph5 step d); a module of its own for the G23 size ceiling of ui_driver.rs, G22 module split.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "mbconnect" => connect(arg),
        "mbblock" => block_view(arg),
        "mb3d" => stack_3d(arg),
        "mbstep" => step_on_save(arg),
        "mbsolid" => solidcraft_window(arg),
        "mbcollide" => collisions(arg),
        "mbcable" => cable_collision(arg),
        _ => None,
    }
}

impl DriverState {
    /// [`Step::DragNode`]: the left button goes down on the centre of `from`, the pointer travels to the centre of
    /// `to`, rests there and the button is released.
    pub(super) fn drag_node(&mut self, from: &str, to: &str, timeout: bool) {
        let at = |l: &str| self.find(l, 0).map(|n| n.rect.center());
        match (at(from), at(to)) {
            (Some(a), Some(b)) => {
                let btn = |pos, pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                self.queue.push_back(vec![egui::Event::PointerMoved(a)]);
                self.queue.extend((0..4).map(|_| Vec::new()));
                self.queue.push_back(vec![btn(a, true)]);
                for k in 1..=20 {
                    let t = k as f32 / 20.0;
                    self.queue
                        .push_back(vec![egui::Event::PointerMoved(a + (b - a) * t)]);
                }
                // rest on the target like a hand does before letting go
                for _ in 0..10 {
                    self.queue.push_back(vec![egui::Event::PointerMoved(b)]);
                }
                self.queue.push_back(vec![btn(b, false)]);
                self.queue.extend((0..5).map(|_| Vec::new()));
                self.finish_step(true, format!("{a:?} → {b:?}"));
            }
            _ if timeout => {
                let d = format!(
                    "no widget {from:?} / {to:?}; similar: {} / {}",
                    self.similar(from),
                    self.similar(to)
                );
                self.finish_step(false, d)
            }
            _ => {}
        }
    }

    /// [`Step::SaveShot`]: asks the window for a screenshot and writes it as a PNG file. A picture of one flat
    /// colour (fewer than 8 different colours) fails the step – nothing was drawn.
    pub(super) fn save_shot(&mut self, path: &str, timeout: bool) {
        if !self.shot_asked {
            self.shot = None;
            self.shot_asked = true;
            self.viewport_cmd = Some(egui::ViewportCommand::Screenshot(Default::default()));
        } else if let Some(img) = self.shot.take() {
            self.shot_asked = false;
            let [w, h] = img.size;
            let mut colours = std::collections::HashSet::new();
            for p in &img.pixels {
                if colours.len() >= 8 {
                    break;
                }
                colours.insert(*p);
            }
            let saved = image::save_buffer(
                path,
                img.as_raw(),
                w as u32,
                h as u32,
                image::ExtendedColorType::Rgba8,
            );
            match saved {
                Ok(()) => self.finish_step(
                    colours.len() >= 8,
                    format!("{w}x{h} px, colours ≥ {} → {path}", colours.len()),
                ),
                Err(e) => self.finish_step(false, format!("{path}: {e}")),
            }
        } else if timeout {
            self.shot_asked = false;
            self.finish_step(false, "no screenshot delivered".into());
        }
    }
}

/// `mbblock` (QUEUE Q-215 ph4b in the INSTALLED app, spec docs/features Q-215 §6 Ph4b, §7e.6 step d) on the sample
/// folder given as `arg`: File › New › Multi-board Assembly… Blk → the empty block view offers `+ Add Board Project…`
/// (MB1 = main), Assembly › Add Board Project… (MB2 = psu) → two blocks → right-click the block MB2 › Import
/// Connectors… (MB1:J1 ticked, MB2:J1 and MB2:J2 ticked by the script) → three ports → the port MB1:J1 is DRAGGED
/// onto the port MB2:J2 = Connect Direct (one undo step with the menu command's name, the pin map of the new
/// connection is shown) → the port MB2:J1 dragged onto MB1:J1 is refused with the reason → the tab's Check Assembly
/// button → check marks beside both ports of the connection → a click on a mark shows the Messages row and selects
/// the connection → System Nets, a click on the row MB1:GND → the sentence about the highlighted ports → a
/// screenshot of the window (marks and highlight) → the block MB2 selected, ArrowRight = one undo step Move Block
/// MB2 → File › Save → Ctrl+F4 → File › Open Project by Path… Blk.TrMbd → the same blocks, ports and line →
/// ArrowRight on the block MB2 again → File › Save. Edit › Undo Connect right after the first drop removes the
/// connection row and its line; the same drag makes it again. The install test reads Blk/Blk.TrMbd (boards with
/// their block places – MB2 two grid steps right of its automatic place, which it only is when the reopened
/// assembly kept the saved place –, connector references, the connection) and checks that the board project files
/// were only read.
pub(super) fn block_view(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    let dir = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let tab = c("Blk.TrMbd");
    let file = dir
        .join("Blk")
        .join("Blk.TrMbd")
        .to_string_lossy()
        .into_owned();
    let cnx = "MB1:J1 – MB2:J2";
    let key = |name: &str, kk: egui::Key, m: egui::Modifiers| k(name, Step::Key(kk, m));
    let esc = || {
        key(
            "close the menu (Escape)",
            egui::Key::Escape,
            egui::Modifiers::NONE,
        )
    };
    let add = |open: Vec<(String, Step)>, d: &str, p: &str| add_board(&dir, open, d, p);
    let mut v = new_assembly(&dir, "Blk");
    v.extend(add(
        vec![k(
            "empty block view › + Add Board Project…",
            Step::Click(c("+ Add Board Project…")),
        )],
        "MB1",
        "main",
    ));
    v.push(k(
        "the empty-state button is gone",
        Step::WaitGone(c("+ Add Board Project…")),
    ));
    v.extend(add(
        vec![
            k("Assembly", Step::Click(c("Assembly"))),
            k(
                "Assembly › Add Board Project…",
                Step::Click(c("Add Board Project…")),
            ),
        ],
        "MB2",
        "psu",
    ));
    v.extend([
        k("two boards", Step::WaitLabel(c("Boards (2)"), 1)),
        k("no connectors yet", Step::WaitLabel(c("Connectors (0)"), 1)),
        k(
            "block view: right-click the block MB2",
            Step::RightClick(c("Block MB2")),
        ),
        k(
            "block menu › Import Connectors…",
            Step::Click(c("Import Connectors…")),
        ),
        k(
            "Import Connectors window",
            Step::WaitLabel(c("Import Connectors"), 1),
        ),
        k(
            "MB1:J1 is offered (marked System = Connector, ticked)",
            Step::WaitLabel(c("MB1:J1 – 3 pins"), 1),
        ),
        k(
            "MB2:J1 and MB2:J2 are ticked: likely connectors",
            Step::WaitLabel(c("3 of 3 ticked"), 1),
        ),
        k("Import", Step::Click(c("Import"))),
        k("window closed", Step::WaitGone(c("Import Connectors"))),
        k("three connectors", Step::WaitLabel(c("Connectors (3)"), 1)),
    ]);
    for port in ["MB1:J1", "MB2:J1", "MB2:J2"] {
        v.push(k(
            &format!("block view: Port {port}"),
            Step::WaitLabel(format!("Port {port}"), 1),
        ));
    }
    v.extend([
        k(
            "no connections yet",
            Step::WaitLabel(c("Connections (0)"), 1),
        ),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "block view: drag the port MB1:J1 onto the port MB2:J2",
            Step::DragNode(c("Port MB1:J1"), c("Port MB2:J2")),
        ),
        k("one connection", Step::WaitLabel(c("Connections (1)"), 1)),
        k(
            "block view: its line",
            Step::WaitLabel(format!("Connection {cnx}"), 1),
        ),
        k(
            "its pin map is shown (the new connection is selected)",
            Step::WaitLabel(format!("Pin map of {cnx}"), 1),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "the drop is ONE undo step named as the menu command's",
            Step::WaitLabel(format!("Undo Connect {cnx}  Ctrl+Z"), 1),
        ),
        k(
            "Edit › Undo Connect",
            Step::Click(format!("Undo Connect {cnx}  Ctrl+Z")),
        ),
        k(
            "Undo removed the connection row",
            Step::WaitLabel(c("Connections (0)"), 1),
        ),
        k(
            "block view: its line is gone",
            Step::WaitGone(format!("Connection {cnx}")),
        ),
        k("settle", Step::Frames(5)),
        k(
            "block view: drag the port MB1:J1 onto the port MB2:J2 again",
            Step::DragNode(c("Port MB1:J1"), c("Port MB2:J2")),
        ),
        k(
            "one connection again",
            Step::WaitLabel(c("Connections (1)"), 1),
        ),
        k(
            "block view: its line again",
            Step::WaitLabel(format!("Connection {cnx}"), 1),
        ),
        k(
            "its pin map is shown again",
            Step::WaitLabel(format!("Pin map of {cnx}"), 1),
        ),
        k("settle", Step::Frames(5)),
        k(
            "block view: drag the port MB2:J1 onto the connected port MB1:J1",
            Step::DragNode(c("Port MB2:J1"), c("Port MB1:J1")),
        ),
        k(
            "the drop is refused with the reason",
            Step::WaitContains(c("MB1:J1 is already connected to MB2:J2")),
        ),
        k(
            "still one connection",
            Step::WaitLabel(c("Connections (1)"), 1),
        ),
        k(
            "nothing is checked by itself",
            Step::WaitLabel(c("Not checked yet"), 1),
        ),
        k(
            "the tab's Check Assembly button",
            Step::Click(c("Check Assembly")),
        ),
        k(
            "the tab shows the result",
            Step::WaitLabel(c("Last check: 1 warning, 2 info"), 1),
        ),
        k(
            "block view: check mark beside the port MB1:J1",
            Step::WaitLabel(c("Check mark MB1:J1: 1 warning, 2 info"), 1),
        ),
        k(
            "block view: check mark beside the port MB2:J2",
            Step::WaitLabel(c("Check mark MB2:J2: 1 warning, 2 info"), 1),
        ),
        k(
            "block view: click the block MB1",
            Step::Click(c("Block MB1")),
        ),
        k(
            "the pin map is gone (a board is selected)",
            Step::WaitGone(format!("Pin map of {cnx}")),
        ),
        k(
            "block view: click the check mark of MB1:J1",
            Step::Click(c("Check mark MB1:J1: 1 warning, 2 info")),
        ),
        k(
            "Messages: the row of the warning",
            Step::WaitLabel(format!("[Warning] {cnx}: pin count differs (A 3 / B 2)"), 1),
        ),
        k(
            "the connection of the finding is selected (its pin map)",
            Step::WaitLabel(format!("Pin map of {cnx}"), 1),
        ),
        k("tick System Nets", Step::Click(c("System Nets"))),
        k(
            "the System Nets list",
            Step::WaitContains(c("System Nets (")),
        ),
        k(
            "System Nets › click the row MB1:GND",
            Step::Click(c("System net MB1:GND")),
        ),
        k(
            "the highlight is said in words",
            Step::WaitContains(c(
                "System net MB1:GND: 3 ports and 1 connection highlighted in the block view",
            )),
        ),
        k("settle (highlight drawn)", Step::Frames(5)),
        k(
            "screenshot: check marks and the highlighted system net",
            Step::SaveShot(dir.join("mbblock.png").to_string_lossy().into_owned()),
        ),
        k(
            "block view: click the block MB2",
            Step::Click(c("Block MB2")),
        ),
        k("settle", Step::Frames(3)),
        key(
            "ArrowRight moves the selected block one grid step",
            egui::Key::ArrowRight,
            egui::Modifiers::NONE,
        ),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "one undo step Move Block MB2",
            Step::WaitLabel(c("Undo Move Block MB2  Ctrl+Z"), 1),
        ),
        esc(),
        k("settle", Step::Frames(3)),
        k(
            "the move did not make the check old",
            Step::WaitLabel(c("Last check: 1 warning, 2 info"), 1),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc(),
        k("settle", Step::Frames(5)),
        key("Ctrl+F4", egui::Key::F4, egui::Modifiers::CTRL),
        k(
            "tab closed without a question",
            Step::WaitTabGone(tab.clone()),
        ),
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .TrMbd path", Step::Type(file)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k("Blk.TrMbd tab open again", Step::WaitTab(tab)),
        k("reopened: two boards", Step::WaitLabel(c("Boards (2)"), 1)),
        k(
            "reopened: three connectors",
            Step::WaitLabel(c("Connectors (3)"), 1),
        ),
        k(
            "reopened: one connection",
            Step::WaitLabel(c("Connections (1)"), 1),
        ),
        k(
            "reopened block view: Block MB1",
            Step::WaitLabel(c("Block MB1"), 1),
        ),
        k(
            "reopened block view: Block MB2",
            Step::WaitLabel(c("Block MB2"), 1),
        ),
        k(
            "reopened block view: the line",
            Step::WaitLabel(format!("Connection {cnx}"), 1),
        ),
        k("settle (view fitted)", Step::Frames(10)),
        k(
            "reopened block view: click the block MB2",
            Step::Click(c("Block MB2")),
        ),
        k("settle", Step::Frames(3)),
        key(
            "ArrowRight: one more grid step from the reopened place",
            egui::Key::ArrowRight,
            egui::Modifiers::NONE,
        ),
        k("settle", Step::Frames(3)),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "one undo step Move Block MB2 (the only one after reopening)",
            Step::WaitLabel(c("Undo Move Block MB2  Ctrl+Z"), 1),
        ),
        esc(),
        k("settle", Step::Frames(3)),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc(),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}

fn sk(path: &str, s: Step) -> (String, Step) {
    (c(path), s)
}

fn ctrl_a() -> (String, Step) {
    sk(
        "Ctrl+A selects the field",
        Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
    )
}

/// File › New › Multi-board Assembly… `name` in the folder `dir`: the tab `<name>.TrMbd` is open and shows tables
/// and block view.
pub(super) fn new_assembly(dir: &std::path::Path, name: &str) -> Vec<(String, Step)> {
    let win = || c("New Multi-board Assembly");
    vec![
        sk("settle", Step::Frames(10)),
        sk("File", Step::Click(c("File"))),
        sk("File › New", Step::ClickContains(c("New"))),
        sk(
            "File › New › Multi-board Assembly…",
            Step::Click(c("Multi-board Assembly…")),
        ),
        sk("New Multi-board Assembly window", Step::WaitLabel(win(), 1)),
        sk("settle (window laid out)", Step::Frames(10)),
        sk(
            "Assembly Name field (shows the default name)",
            Step::ClickField(c("Assembly")),
        ),
        sk("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        sk(&format!("type {name}"), Step::Type(c(name))),
        sk("Location field", Step::ClickFieldRightOf(c("Location"))),
        sk("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        sk(
            "type the sample folder",
            Step::Type(dir.to_string_lossy().into_owned()),
        ),
        sk("Create enabled", Step::WaitEnabled(c("Create"), true)),
        sk("Create", Step::Click(c("Create"))),
        sk("window closed", Step::WaitGone(win())),
        sk(
            &format!("{name}.TrMbd tab open"),
            Step::WaitTab(format!("{name}.TrMbd")),
        ),
        sk(
            "the tab shows tables and block view (Show: Both)",
            Step::WaitLabel(c("Block view canvas"), 1),
        ),
    ]
}

/// The Add Board Project window, opened by the steps `open`, takes the board project `<p>.kicad_pro` of `dir` as
/// the board `d`.
pub(super) fn add_board(
    dir: &std::path::Path,
    open: Vec<(String, Step)>,
    d: &str,
    p: &str,
) -> Vec<(String, Step)> {
    let pro = dir
        .join(format!("{p}.kicad_pro"))
        .to_string_lossy()
        .into_owned();
    let mut v = open;
    v.extend([
        sk(
            "Add Board Project window",
            Step::WaitLabel(c("Add Board Project"), 1),
        ),
        sk(
            "Add Board Project › path field",
            Step::ClickField(c("Board Project Path field")),
        ),
        sk("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        sk(&format!("type the path of {p}.kicad_pro"), Step::Type(pro)),
        sk(
            "the folder list shows the board project",
            Step::WaitLabel(format!("{p}.kicad_pro"), 1),
        ),
        sk("Add Board", Step::Click(c("Add Board"))),
        sk("window closed", Step::WaitGone(c("Add Board Project"))),
        sk(
            &format!("block view: Block {d}"),
            Step::WaitLabel(format!("Block {d}"), 1),
        ),
    ]);
    v
}

/// The values the 3D view of `mb3d` reads out (AccessKit value of `Assembly 3D view`) on the two synthetic boards
/// of the install step (each 80 × 30 mm at X 100..180, Y −80..−50; 1.6 mm thick with 0.035 mm copper, the pads
/// reach Z 1.67): both boards as their files have them; MB2 20 mm up; MB2 a quarter turn about X through its origin; MB2 half a turn (bottom side up, hanging
/// below Z 20). The app test `the_mb3d_values_on_the_install_fixtures` (tr-ui tests/app/assembly_3d.rs) computes the
/// same four texts from the fixture files and reads them in this file.
const MB3D_FLAT: &str =
    "2 boards, bounds X 100..180 Y -80..-50 Z -0.035..1.67 mm · yaw -30° pitch +55°";
const MB3D_UP: &str =
    "2 boards, bounds X 100..180 Y -80..-50 Z -0.035..21.67 mm · yaw -30° pitch +55°";
/// Q-323: MB2 20 mm up and 5 mm right (Placement X `5` typed and saved by Ctrl+S without Enter).
const MB3D_RIGHT: &str =
    "2 boards, bounds X 100..185 Y -80..-50 Z -0.035..21.67 mm · yaw -30° pitch +55°";
const MB3D_QUARTER: &str =
    "2 boards, bounds X 100..180 Y -80..0.035 Z -60..1.67 mm · yaw -30° pitch +55°";
const MB3D_TURNED: &str =
    "2 boards, bounds X 100..180 Y -80..80 Z -0.035..20.035 mm · yaw -30° pitch +55°";

/// `mb3d` (QUEUE Q-215 ph5 in the INSTALLED app, spec docs/features Q-215 §7f.6 step d) on the sample folder given
/// as `arg`: File › New › Multi-board Assembly… Stack, + Add Board Project… (MB1 = main) and Assembly › Add Board
/// Project… (MB2 = psu, selected by adding it – Properties shows Board MB2) → Show: 3D → the view reads out two
/// boards and the bounds of the files → Properties › Placement Z = 20 (one undo step Move MB2; the bounds grow 20 mm
/// up, nothing is built again) → (Q-323) Placement X `5` typed and Ctrl+S without Enter: the 3D view has MB2 5 mm
/// right and File › Save is disabled (the typed text was taken, then saved) → Placement X `0` + Enter →
/// `Rotate +90° about X` twice (the bounds after each quarter turn; the side up is
/// Bottom) → Ctrl+Z with the keyboard on the button takes the last quarter turn back, the button makes it again →
/// a screenshot of the window → File › Save → Ctrl+F4 → File › Open Project by Path… Stack.TrMbd → Show: 3D shows
/// the same bounds from the saved placement → the tab's Export STEP writes both boards as one file (toast with the
/// number of parts without a 3D model; File › Export › Assembly STEP is enabled) → the tab's
/// Assembly BOM writes one bill of materials for both. The install test reads Stack/Stack.TrMbd (the placement of both
/// boards as integers) and checks that the board project files were only read.
pub(super) fn stack_3d(arg: &str) -> Option<Vec<(String, Step)>> {
    let dir = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let tab = c("Stack.TrMbd");
    let file = dir
        .join("Stack")
        .join("Stack.TrMbd")
        .to_string_lossy()
        .into_owned();
    let view = || c("Assembly 3D view");
    let value = |what: &str, text: &str| sk(what, Step::WaitValue(view(), c(text)));
    let esc = || {
        sk(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        )
    };
    let turn = || {
        sk(
            "Properties › Placement › Rotate +90° about X",
            Step::Click(c("Rotate +90° about X")),
        )
    };
    let mut v = new_assembly(&dir, "Stack");
    v.extend(add_board(
        &dir,
        vec![sk(
            "empty block view › + Add Board Project…",
            Step::Click(c("+ Add Board Project…")),
        )],
        "MB1",
        "main",
    ));
    v.extend(add_board(
        &dir,
        vec![
            sk("Assembly", Step::Click(c("Assembly"))),
            sk(
                "Assembly › Add Board Project…",
                Step::Click(c("Add Board Project…")),
            ),
        ],
        "MB2",
        "psu",
    ));
    v.extend([
        sk("two boards", Step::WaitLabel(c("Boards (2)"), 1)),
        sk("Show: 3D", Step::Click(c("3D"))),
        sk(
            "the block view is gone",
            Step::WaitGone(c("Block view canvas")),
        ),
        value("3D view: two boards where their files have them", MB3D_FLAT),
        sk(
            "Properties shows the board added last",
            Step::WaitLabel(c("Board MB2"), 1),
        ),
        sk(
            "Properties › Placement Z field",
            Step::ClickField(c("Placement Z")),
        ),
        sk("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        sk("type 20", Step::Type(c("20"))),
        sk("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        value("3D view: MB2 is 20 mm up", MB3D_UP),
        sk("Edit", Step::Click(c("Edit"))),
        sk(
            "one undo step Move MB2",
            Step::WaitLabel(c("Undo Move MB2  Ctrl+Z"), 1),
        ),
        esc(),
        sk("settle", Step::Frames(3)),
        // Q-323: Ctrl+S takes a placement text typed but not entered yet
        sk(
            "Properties › Placement X field",
            Step::ClickField(c("Placement X")),
        ),
        sk("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        sk("type 5", Step::Type(c("5"))),
        sk(
            "Ctrl+S (no Enter)",
            Step::Key(egui::Key::S, egui::Modifiers::COMMAND),
        ),
        value("3D view: MB2 is 5 mm right", MB3D_RIGHT),
        sk("File", Step::Click(c("File"))),
        sk(
            "Ctrl+S saved the typed X (File › Save disabled)",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc(),
        sk("settle", Step::Frames(3)),
        sk(
            "Properties › Placement X field",
            Step::ClickField(c("Placement X")),
        ),
        sk("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        sk("type 0", Step::Type(c("0"))),
        sk("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        value("3D view: MB2 back at X 0", MB3D_UP),
        turn(),
        value("3D view: MB2 stands on its long edge", MB3D_QUARTER),
        turn(),
        value("3D view: MB2 hangs bottom side up", MB3D_TURNED),
        sk(
            "Properties: side up Bottom",
            Step::WaitLabel(c("Bottom"), 1),
        ),
        sk(
            "Ctrl+Z (the keyboard is on the button)",
            Step::Key(egui::Key::Z, egui::Modifiers::COMMAND),
        ),
        value("3D view: the last quarter turn is undone", MB3D_QUARTER),
        turn(),
        value("3D view: bottom side up again", MB3D_TURNED),
        sk("Edit", Step::Click(c("Edit"))),
        sk(
            "the undo step of the quarter turn",
            Step::WaitLabel(c("Undo Rotate MB2 90° about X  Ctrl+Z"), 1),
        ),
        esc(),
        sk("settle (view drawn)", Step::Frames(5)),
        sk(
            "screenshot: the two boards in the 3D view",
            Step::SaveShot(dir.join("mb3d.png").to_string_lossy().into_owned()),
        ),
        sk("File", Step::Click(c("File"))),
        sk("File › Save", Step::Click(c("Save  Ctrl+S"))),
        sk("settle (saved)", Step::Frames(10)),
        sk("File", Step::Click(c("File"))),
        sk(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc(),
        sk("settle", Step::Frames(5)),
        sk("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        sk(
            "tab closed without a question",
            Step::WaitTabGone(tab.clone()),
        ),
        sk("File", Step::Click(c("File"))),
        sk(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        sk("Open Project › path field", Step::ClickTextInput),
        sk("Open Project › type the .TrMbd path", Step::Type(file)),
        sk("Open Project › Open", Step::Click(c("Open"))),
        sk("Stack.TrMbd tab open again", Step::WaitTab(tab)),
        sk("reopened: two boards", Step::WaitLabel(c("Boards (2)"), 1)),
        sk("reopened: Show: 3D", Step::Click(c("3D"))),
        value("reopened 3D view: the saved placement of MB2", MB3D_TURNED),
        sk(
            "key 2 shows the block view",
            Step::Key(egui::Key::Num2, egui::Modifiers::NONE),
        ),
        sk(
            "the block view is there",
            Step::WaitLabel(c("Block view canvas"), 1),
        ),
        sk("View", Step::Click(c("View"))),
        sk("View › Both is listed", Step::WaitLabel(c("Both"), 2)),
        sk("View › 3D (3)", Step::Click(c("3D  3"))),
        value("3D view from the View menu", MB3D_TURNED),
        sk("View", Step::Click(c("View"))),
        sk("View › Block View (2)", Step::Click(c("Block View  2"))),
        sk(
            "the block view from the View menu",
            Step::WaitLabel(c("Block view canvas"), 1),
        ),
        sk(
            "key 3 shows the 3D view",
            Step::Key(egui::Key::Num3, egui::Modifiers::NONE),
        ),
        value("3D view from the key 3", MB3D_TURNED),
        // the whole assembly for a mechanical CAD; its result is said in words in the window
        sk("the tab's Export STEP", Step::Click(c("Export STEP"))),
        sk(
            "the file is written, the parts without a 3D model are counted",
            Step::WaitContains(c(
                "Assembly STEP written · 4 parts without a 3D model (see Messages)",
            )),
        ),
        sk("File", Step::Click(c("File"))),
        sk("File › Export", Step::Click(c("Export ⏵"))),
        sk(
            "File › Export › Assembly STEP is on again",
            Step::WaitEnabled(c("Assembly STEP"), true),
        ),
        esc(),
        esc(),
        sk("settle", Step::Frames(5)),
        // one bill of materials for both boards
        sk("the tab's Assembly BOM", Step::Click(c("Assembly BOM"))),
        sk(
            "the files are written, the parts and lines are counted",
            Step::WaitContains(c("Assembly BOM written · 4 parts in 2 lines")),
        ),
        sk("File", Step::Click(c("File"))),
        sk(
            "looking at the assembly changed nothing (File › Save disabled)",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc(),
        sk("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// `mbstep` (QUEUE Q-237) on the sample folder given as `arg` (the board files of `mb3d`): Stack with MB1 = main and
/// MB2 = psu → `Update on Save` in the tab → Placement Z `20` → File › Save: the STEP file is written without an
/// export command. File › Export lists the same choice. The install test reads the placement from the STEP file.
pub(super) fn step_on_save(arg: &str) -> Option<Vec<(String, Step)>> {
    let dir = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let mut v = new_assembly(&dir, "Stack");
    v.extend(add_board(
        &dir,
        vec![sk(
            "empty block view › + Add Board Project…",
            Step::Click(c("+ Add Board Project…")),
        )],
        "MB1",
        "main",
    ));
    v.extend(add_board(
        &dir,
        vec![
            sk("Assembly", Step::Click(c("Assembly"))),
            sk(
                "Assembly › Add Board Project…",
                Step::Click(c("Add Board Project…")),
            ),
        ],
        "MB2",
        "psu",
    ));
    v.extend([
        sk("two boards", Step::WaitLabel(c("Boards (2)"), 1)),
        sk("the tab's Update on Save", Step::Click(c("Update on Save"))),
        sk(
            "Properties › Placement Z field",
            Step::ClickField(c("Placement Z")),
        ),
        sk("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        sk("type 20", Step::Type(c("20"))),
        sk("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        sk("File", Step::Click(c("File"))),
        sk("File › Save", Step::Click(c("Save  Ctrl+S"))),
        sk(
            "the STEP file is written after the save",
            Step::WaitContains(c("Assembly STEP updated")),
        ),
        sk("File", Step::Click(c("File"))),
        sk("File › Export", Step::Click(c("Export ⏵"))),
        sk(
            "File › Export lists the choice",
            Step::WaitLabel(c("Update STEP on Save"), 1),
        ),
        sk(
            "close the menus (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        sk("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// `mbsolid` (QUEUE Q-237) on the sample folder given as `arg` (the board files of `mb3d`), with nothing open: Tools ›
/// Live Link to SolidCraft… › Create Assembly…: Stack is made and the window names it → Escape → MB1 = main →
/// Assembly › Live Link to SolidCraft…: the window says that no SolidCraft is there and that the plugin comes with
/// this program → Update SolidCraft after every save → Escape → Tools lists the window as well. The install test reads
/// the choice from the config folder. SolidCraft itself is not on the test machines.
/// Then Tools › Live Link to Fusion… › Install Add-In, Remove Add-In and Install Add-In again (into the folder
/// TRACETIUM_AUTODESK_DIR of the test, read there too).
pub(super) fn solidcraft_window(arg: &str) -> Option<Vec<(String, Step)>> {
    use tr_ui::{fusion_addin as fusion, solidcraft_live as live};
    let dir = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let escape = |what: &str| sk(what, Step::Key(egui::Key::Escape, egui::Modifiers::NONE));
    let mut v = vec![
        sk("settle", Step::Frames(10)),
        sk("Tools", Step::Click(c("Tools"))),
        sk(
            "Tools › Live Link to SolidCraft…",
            Step::Click(c(live::MENU_LABEL)),
        ),
        sk(
            "nothing is open: the window can make an assembly",
            Step::WaitLabel(c("Create Assembly…"), 2),
        ),
        sk("settle (window laid out)", Step::Frames(10)),
        sk(
            "Create Assembly… of the window (the first is on the Start page)",
            Step::ClickNth(c("Create Assembly…"), 1),
        ),
    ];
    // from the window New Multi-board Assembly on
    v.extend(new_assembly(&dir, "Stack").split_off(4));
    v.extend([
        sk(
            "the window has the new assembly",
            Step::WaitContains(c("Stack.TrMbd")),
        ),
        escape("close the window (Escape)"),
        sk("the window is gone", Step::WaitGone(c(live::UPDATE))),
    ]);
    v.extend(add_board(
        &dir,
        vec![sk(
            "empty block view › + Add Board Project…",
            Step::Click(c("+ Add Board Project…")),
        )],
        "MB1",
        "main",
    ));
    v.extend([
        sk("Assembly", Step::Click(c("Assembly"))),
        sk(
            "Assembly › Live Link to SolidCraft…",
            Step::Click(c(live::MENU_LABEL)),
        ),
        sk("no SolidCraft here", Step::WaitLabel(c("not connected"), 1)),
        sk(
            "the plugin is in the program",
            Step::WaitLabel(c(live::PLUGIN_READY), 1),
        ),
        sk(
            "the assembly is chosen",
            Step::WaitContains(c("Stack.TrMbd")),
        ),
        sk("follow every save", Step::Click(c(live::UPDATE))),
        sk("settle", Step::Frames(5)),
        escape("close the window (Escape)"),
        sk("the window is gone", Step::WaitGone(c(live::UPDATE))),
        sk("Tools", Step::Click(c("Tools"))),
        sk("Tools lists it", Step::WaitLabel(c(live::MENU_LABEL), 1)),
        sk(
            "Tools › Live Link to Fusion…",
            Step::Click(c(fusion::MENU_LABEL)),
        ),
        sk("Install Add-In", Step::Click(c(fusion::INSTALL))),
        sk("it is installed", Step::WaitLabel(c(fusion::INSTALLED), 1)),
        sk("Remove Add-In", Step::Click(c(fusion::REMOVE))),
        sk("it is gone", Step::WaitGone(c(fusion::INSTALLED))),
        sk("Install Add-In once more", Step::Click(c(fusion::INSTALL))),
        sk(
            "it is there again",
            Step::WaitLabel(c(fusion::INSTALLED), 1),
        ),
        escape("close the window (Escape)"),
        sk("the window is gone", Step::WaitGone(c(fusion::REMOVE))),
        sk("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// `mbcable` (QUEUE Q-237) on the sample folder given as `arg` (the fixtures of `mbharn`): Stack.TrMbd, in which MB2 lies
/// 1.4 mm over MB1 → Connect with Harness → Show: 3D: there is no room for the cable, `cable W1 – MB2 board` is named,
/// a click on it and a screenshot → MB2 selected and Placement Z `40`: the cable finds its way, `No collisions` →
/// File › Save. The install test reads the placement and the harness from Stack.TrMbd.
pub(super) fn cable_collision(arg: &str) -> Option<Vec<(String, Step)>> {
    let dir = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let file = dir.join("Stack.TrMbd").to_string_lossy().into_owned();
    let label = |what: &str, text: &str| sk(what, Step::WaitLabel(c(text), 1));
    Some(vec![
        sk("File", Step::Click(c("File"))),
        sk(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        sk("Open Project › path field", Step::ClickTextInput),
        sk("Open Project › type the .TrMbd path", Step::Type(file)),
        sk("Open Project › Open", Step::Click(c("Open"))),
        sk("Stack.TrMbd tab", Step::WaitTab(c("Stack.TrMbd"))),
        sk(
            "block view: the direct connection",
            Step::Click(c("Connection MB1:J1 – MB2:J1")),
        ),
        sk("Assembly", Step::Click(c("Assembly"))),
        sk(
            "Assembly › Connect with Harness",
            Step::Click(c("Connect with Harness")),
        ),
        label("block view: the cable W1", "Cable W1"),
        sk("Show: 3D", Step::Click(c("3D"))),
        sk(
            "no room between the boards: what the cable runs into",
            Step::Click(c("cable W1 – MB2 board")),
        ),
        sk("settle (view drawn)", Step::Frames(5)),
        sk(
            "screenshot: the red cable in the 3D view",
            Step::SaveShot(dir.join("mbcable.png").to_string_lossy().into_owned()),
        ),
        sk("Show: Tables", Step::Click(c("Tables"))),
        sk("Boards › MB2", Step::Click(c("MB2"))),
        sk("Show: 3D", Step::Click(c("3D"))),
        sk(
            "Properties › Placement Z field",
            Step::ClickField(c("Placement Z")),
        ),
        sk("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        sk("type 40", Step::Type(c("40"))),
        sk("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        label("with room the cable finds its way", "No collisions"),
        sk("File", Step::Click(c("File"))),
        sk("File › Save", Step::Click(c("Save  Ctrl+S"))),
        sk("settle (saved)", Step::Frames(10)),
    ])
}

/// `mbcollide` (QUEUE Q-237) on the sample folder given as `arg` (the board files of `mb3d`): Stack with MB1 = main and
/// MB2 = psu → Show: 3D → both boards lie at the same place, `1 collision` is named under the view → Placement Z `20`:
/// `No collisions` → `Stop at Collisions` off and Z `0.5`: the collision is back, a click on it and a screenshot →
/// Ctrl+Z, the option on again and Z `0.5`: MB2 stops at 1.51 mm and Properties says in front of what → File › Save.
/// The install test reads the placement from Stack/Stack.TrMbd and checks that the board project files were only read.
pub(super) fn collisions(arg: &str) -> Option<Vec<(String, Step)>> {
    let dir = std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let label = |what: &str, text: &str| sk(what, Step::WaitLabel(c(text), 1));
    let height = |z: &str| {
        [
            sk(
                "Properties › Placement Z field",
                Step::ClickField(c("Placement Z")),
            ),
            sk("settle (field focused)", Step::Frames(5)),
            ctrl_a(),
            sk(&format!("type {z}"), Step::Type(c(z))),
            sk("Enter", Step::Key(egui::Key::Enter, egui::Modifiers::NONE)),
        ]
    };
    let stop = || {
        sk(
            "Properties › Placement › Stop at Collisions",
            Step::Click(c("Stop at Collisions")),
        )
    };
    let mut v = new_assembly(&dir, "Stack");
    v.extend(add_board(
        &dir,
        vec![sk(
            "empty block view › + Add Board Project…",
            Step::Click(c("+ Add Board Project…")),
        )],
        "MB1",
        "main",
    ));
    v.extend(add_board(
        &dir,
        vec![
            sk("Assembly", Step::Click(c("Assembly"))),
            sk(
                "Assembly › Add Board Project…",
                Step::Click(c("Add Board Project…")),
            ),
        ],
        "MB2",
        "psu",
    ));
    v.extend([
        label("two boards", "Boards (2)"),
        sk("Show: 3D", Step::Click(c("3D"))),
        label("both boards lie at the same place", "1 collision"),
        label("the collision is named", "MB1 board – MB2 board"),
    ]);
    v.extend(height("20"));
    v.extend([
        label("MB2 is 20 mm up", "No collisions"),
        stop(),
        sk("settle", Step::Frames(3)),
    ]);
    v.extend(height("0.5"));
    v.extend([
        label("not stopped: MB2 is in MB1", "1 collision"),
        sk(
            "the collision under the 3D view",
            Step::Click(c("MB1 board – MB2 board")),
        ),
        sk("settle (view drawn)", Step::Frames(5)),
        sk(
            "screenshot: the red boards in the 3D view",
            Step::SaveShot(dir.join("mbcollide.png").to_string_lossy().into_owned()),
        ),
        sk("Ctrl+Z", Step::Key(egui::Key::Z, egui::Modifiers::COMMAND)),
        label("MB2 is 20 mm up again", "No collisions"),
        label("a click on a collision keeps MB2 selected", "Board MB2"),
        stop(),
        sk("settle", Step::Frames(3)),
    ]);
    v.extend(height("0.5"));
    v.extend([
        label(
            "MB2 stops in front of MB1",
            "Stopped at Z 1.51mm: MB2 board – MB1 board",
        ),
        label("no collision after the stop", "No collisions"),
        sk("File", Step::Click(c("File"))),
        sk("File › Save", Step::Click(c("Save  Ctrl+S"))),
        sk("settle (saved)", Step::Frames(10)),
        sk("File", Step::Click(c("File"))),
        sk(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        sk(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        sk("settle", Step::Frames(5)),
    ]);
    Some(v)
}

/// `mbconnect` (moved out of ui_driver.rs for its G23 size ceiling; the steps are unchanged).
pub(super) fn connect(arg: &str) -> Option<Vec<(String, Step)>> {
    let k = |path: &str, s: Step| (c(path), s);
    // QUEUE Q-215 ph3 in the INSTALLED app (spec docs/features Q-215 §6 ph3, §7c.5 step c): a multi-board
    // assembly Sys over two synthetic KiCad board projects (main = MB1: J1 marked System = Connector; psu =
    // MB2: marks none, J1 / J2 are headers) → Assembly › Import Connectors… (MB1:J1, MB2:J1 and MB2:J2 are
    // ticked, the script unticks MB2:J2) → click MB1:J1, Ctrl+click MB2:J1 → Assembly ›
    // Connect Direct → the pin map 1–1, 2–2, 3–3 → the Pin B pick lists cross pins 1 and 2 (Undo / Redo of
    // the second change) → File › Save → Ctrl+F4 → File › Open Project by Path… → the same connectors, the
    // same connection and the same pairs 1–2, 2–1, 3–3 in the pick lists. The install test reads
    // Sys/Sys.TrMbd (boards, connector references, the connection and its pin map) and checks that the
    // board project files were only read.
    let dir = std::path::Path::new(arg)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    let file = dir
        .join("Sys")
        .join("Sys.TrMbd")
        .to_string_lossy()
        .into_owned();
    let tab = c("Sys.TrMbd");
    let row = |d: &str, p: &str| format!("{d}  {p}.kicad_pro › {p}.kicad_pcb");
    let cnx = c("MB1:J1 – MB2:J1");
    let ctrl_a = || {
        k(
            "Ctrl+A selects the field",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        )
    };
    let esc = || {
        k(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        )
    };
    let add = |d: &str, p: &str| {
        let pro = dir
            .join(format!("{p}.kicad_pro"))
            .to_string_lossy()
            .into_owned();
        vec![
            k("Assembly", Step::Click(c("Assembly"))),
            k(
                "Assembly › Add Board Project…",
                Step::Click(c("Add Board Project…")),
            ),
            k(
                "Add Board Project window",
                Step::WaitLabel(c("Add Board Project"), 1),
            ),
            k(
                "Add Board Project › path field",
                Step::ClickField(c("Board Project Path field")),
            ),
            k("settle (field focused)", Step::Frames(5)),
            ctrl_a(),
            k(&format!("type the path of {p}.kicad_pro"), Step::Type(pro)),
            k(
                "the folder list shows the board project",
                Step::WaitLabel(format!("{p}.kicad_pro"), 1),
            ),
            k("Add Board", Step::Click(c("Add Board"))),
            k("window closed", Step::WaitGone(c("Add Board Project"))),
            k(&format!("{d} in the table"), Step::WaitLabel(c(d), 1)),
            k(
                &format!("{d} in the Projects panel"),
                Step::WaitLabel(row(d, p), 1),
            ),
        ]
    };
    // the Pin B pick list of pin `a` takes pin `b`
    let pick = |a: &str, b: &str| {
        vec![
            k(
                &format!("pin map › Pin B of {a}"),
                Step::Click(format!("Pin B of {a}")),
            ),
            k(
                &format!("pick list › {b}"),
                Step::Click(format!("pin {b} for {a}")),
            ),
            k(
                &format!("pin {a} is joined to {b}"),
                Step::WaitValue(format!("Pin B of {a}"), c(b)),
            ),
        ]
    };
    let pairs = |what: &str, v: [(&str, &str); 3]| {
        v.iter()
            .map(|(a, b)| {
                k(
                    &format!("{what}: {a} – {b}"),
                    Step::WaitValue(format!("Pin B of {a}"), c(b)),
                )
            })
            .collect::<Vec<_>>()
    };
    let mut v = vec![
        k("settle", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k("File › New", Step::ClickContains(c("New"))),
        k("File › New › Project…", Step::Click(c("Project…"))),
        k(
            "Create Project window",
            Step::WaitLabel(c("Create Project"), 1),
        ),
        k("Project Type Multi-board", Step::Click(c("Multi-board"))),
        k("Project Name field", Step::ClickField(c("PCB_Project"))),
        k("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        k("type Sys", Step::Type(c("Sys"))),
        k("Location field", Step::ClickFieldRightOf(c("Location"))),
        k("settle (field focused)", Step::Frames(5)),
        ctrl_a(),
        k(
            "type the sample folder",
            Step::Type(dir.to_string_lossy().into_owned()),
        ),
        k("Create enabled", Step::WaitEnabled(c("Create"), true)),
        k("Create", Step::Click(c("Create"))),
        k("window closed", Step::WaitGone(c("Create Project"))),
        k("Sys.TrMbd tab open", Step::WaitTab(tab.clone())),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "Assembly › Import Connectors… is disabled (no boards)",
            Step::WaitEnabled(c("Import Connectors…"), false),
        ),
        esc(),
        k("settle", Step::Frames(3)),
    ];
    v.extend(add("MB1", "main"));
    v.extend(add("MB2", "psu"));
    v.extend([
        k("two boards", Step::WaitLabel(c("Boards (2)"), 1)),
        k("both read: Status ok twice", Step::WaitLabel(c("ok"), 2)),
        k("no connectors yet", Step::WaitLabel(c("Connectors (0)"), 1)),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "Assembly › Import Connectors…",
            Step::Click(c("Import Connectors…")),
        ),
        k(
            "Import Connectors window",
            Step::WaitLabel(c("Import Connectors"), 1),
        ),
        k(
            "MB1 offers its marked connector",
            Step::WaitLabel(c("MB1 – components marked System = Connector"), 1),
        ),
        k(
            "MB1:J1 is offered",
            Step::WaitLabel(c("MB1:J1 – 3 pins"), 1),
        ),
        k(
            "MB2 marks none: the likely ones are ticked",
            Step::WaitLabel(
                c("MB2 – no component is marked as a connector; the likely ones are ticked"),
                1,
            ),
        ),
        k(
            "MB2:J2 is offered (ticked)",
            Step::WaitLabel(c("MB2:J2 – 2 pins"), 1),
        ),
        k("untick MB2:J2", Step::Click(c("MB2:J2 – 2 pins"))),
        k("Import", Step::Click(c("Import"))),
        k("window closed", Step::WaitGone(c("Import Connectors"))),
        k("two connectors", Step::WaitLabel(c("Connectors (2)"), 1)),
        k(
            "boards and connectors ok: four times",
            Step::WaitLabel(c("ok"), 4),
        ),
        k("MB2:J2 was not imported", Step::WaitGone(c("MB2:J2"))),
        k(
            "no connections yet",
            Step::WaitLabel(c("Connections (0)"), 1),
        ),
        k("Connectors › click MB1:J1", Step::Click(c("MB1:J1"))),
        k("settle", Step::Frames(3)),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "Assembly › Connect Direct is disabled (one connector)",
            Step::WaitEnabled(c("Connect Direct"), false),
        ),
        esc(),
        k("settle", Step::Frames(3)),
        k(
            "Connectors › Ctrl+click MB2:J1",
            Step::ClickMods(c("MB2:J1"), egui::Modifiers::COMMAND),
        ),
        k("settle", Step::Frames(3)),
        k("Assembly", Step::Click(c("Assembly"))),
        k(
            "Assembly › Connect Direct is enabled (a pair)",
            Step::WaitEnabled(c("Connect Direct"), true),
        ),
        k(
            "Assembly › Connect Direct",
            Step::Click(c("Connect Direct")),
        ),
        k("one connection", Step::WaitLabel(c("Connections (1)"), 1)),
        k("its row", Step::WaitLabel(cnx.clone(), 1)),
        k(
            "its pin map is shown (the new connection is selected)",
            Step::WaitLabel(format!("Pin map of {cnx}"), 1),
        ),
        k("net of MB1:J1 pin 3", Step::WaitLabel(c("SIG"), 1)),
        k("net of MB2:J1 pin 3", Step::WaitLabel(c("SIG_IN"), 1)),
    ]);
    v.extend(pairs("default", [("1", "1"), ("2", "2"), ("3", "3")]));
    v.extend(pick("1", "2"));
    v.extend(pick("2", "1"));
    v.extend([
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Undo Change Pin Map",
            Step::Click(format!("Undo Change Pin Map {cnx}  Ctrl+Z")),
        ),
        k(
            "undone: pin 2 is joined to 2 again",
            Step::WaitValue(c("Pin B of 2"), c("2")),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k(
            "Edit › Redo Change Pin Map",
            Step::Click(format!("Redo Change Pin Map {cnx}  Ctrl+Y")),
        ),
    ]);
    v.extend(pairs("crossed", [("1", "2"), ("2", "1"), ("3", "3")]));
    v.extend([
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("settle (saved)", Step::Frames(10)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Save is disabled after saving",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc(),
        k("settle", Step::Frames(3)),
        k("Ctrl+F4", Step::Key(egui::Key::F4, egui::Modifiers::CTRL)),
        k(
            "tab closed without a question",
            Step::WaitTabGone(tab.clone()),
        ),
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the .TrMbd path", Step::Type(file)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k("Sys.TrMbd tab open again", Step::WaitTab(tab)),
        k("reopened: two boards", Step::WaitLabel(c("Boards (2)"), 1)),
        k(
            "reopened: two connectors",
            Step::WaitLabel(c("Connectors (2)"), 1),
        ),
        k("reopened: MB1:J1", Step::WaitLabel(c("MB1:J1"), 1)),
        k("reopened: MB2:J1", Step::WaitLabel(c("MB2:J1"), 1)),
        k(
            "reopened: boards and connectors ok",
            Step::WaitLabel(c("ok"), 4),
        ),
        k(
            "reopened: one connection",
            Step::WaitLabel(c("Connections (1)"), 1),
        ),
        k("reopened: click the connection", Step::Click(cnx.clone())),
        k(
            "reopened: its pin map",
            Step::WaitLabel(format!("Pin map of {cnx}"), 1),
        ),
    ]);
    v.extend(pairs("reopened", [("1", "2"), ("2", "1"), ("3", "3")]));
    v.extend([
        k("File", Step::Click(c("File"))),
        k(
            "reopened: not modified (File › Save disabled)",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        esc(),
        k("settle", Step::Frames(5)),
    ]);
    Some(v)
}
