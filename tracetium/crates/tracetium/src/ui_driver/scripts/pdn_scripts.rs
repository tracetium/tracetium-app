//! The ui-scripts of the power analysis (docs/pdn-ui.md, section 6) on `Power/Power.PrjPcb` of the sample folder, whose
//! voltage drops are worked out by hand: 5.96 mV in P3V3 and 4.93 mV in GND at 2 A.
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "pdn" => Some(whole_pass(arg)),
        "pdnerr" => Some(broken_ground(arg)),
        "pdnsch" => Some(from_schematic(arg)),
        "pdnz" => Some(impedance(arg)),
        _ => None,
    }
}

const BOARD: &str = "Power.PcbDoc";
/// `tr_pdn_report::NOT_MEASURED`, as the user reads it.
const NOT_MEASURED: &str =
    "Beta: checked against hand calculations, not yet against a measured board.";

fn k(what: &str, s: Step) -> (String, Step) {
    (c(what), s)
}

fn key(key: egui::Key) -> Step {
    Step::Key(key, egui::Modifiers::NONE)
}

/// Types a value into the panel's field with this name, which has the keyboard already.
fn typed(field: &str, text: &str) -> Vec<(String, Step)> {
    vec![
        (format!("{field}: type {text}"), Step::Type(c(text))),
        (format!("{field}: Enter"), key(egui::Key::Enter)),
        k("settle", Step::Frames(3)),
    ]
}

/// From the closed project to the empty panel. `name`: the project, its folder and its board.
fn open_panel(arg: &str, name: &str) -> Vec<(String, Step)> {
    let board = format!("{name}.PcbDoc");
    let project_file = format!("{name}.PrjPcb");
    let project = std::path::Path::new(arg)
        .with_file_name(name)
        .join(&project_file)
        .to_string_lossy()
        .to_string();
    vec![
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Power Analysis… is listed and off without a board",
            Step::WaitEnabled(c("Power Analysis…"), false),
        ),
        k("close the menu (Escape)", key(egui::Key::Escape)),
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(project)),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows the project",
            Step::WaitLabel(project_file, 1),
        ),
        k(
            "Projects › double-click the board",
            Step::DoubleClick(board.clone(), false),
        ),
        k("the board's tab is open", Step::WaitTab(board)),
        k("settle (board fitted)", Step::Frames(10)),
        k("Tools", Step::Click(c("Tools"))),
        k("Tools › Power Analysis…", Step::Click(c("Power Analysis…"))),
        k("the panel is open", Step::WaitTab(c("Power Analysis"))),
        k(
            "Run Analysis waits for the setup",
            Step::WaitEnabled(c("Run Analysis"), false),
        ),
    ]
}

/// From the closed project to the first result: J1 feeds 3.3 V, U1 takes 2 A, holes plated with 25 µm.
fn first_run(arg: &str) -> Vec<(String, Step)> {
    let mut v = open_panel(arg, "Power");
    v.extend([
        k("tick P3V3", Step::Click(c("P3V3"))),
        k(
            "a return net is asked for",
            Step::WaitLabel(c("Choose Return Net…"), 1),
        ),
        k("tick GND (return)", Step::Click(c("GND"))),
        k(
            "voltages are counted from GND",
            Step::WaitLabel(c("Voltages are counted from GND (0 V)."), 1),
        ),
        k(
            "Next: Sources and Loads",
            Step::Click(c("Next: Sources and Loads")),
        ),
        k("Add J1 as", Step::ClickContains(c("Add J1 as"))),
        k("J1 is a Voltage Source", Step::Click(c("Voltage Source"))),
        k("settle", Step::Frames(3)),
    ]);
    // a part that was added has the keyboard in its first field
    v.extend(typed("J1 Voltage", "3.3 V"));
    v.extend([
        k(
            "a load is asked for, the list is still open",
            Step::WaitPrefix(c("Choose what the supply feeds")),
        ),
        k("Add U1 as", Step::ClickContains(c("Add U1 as"))),
        k("U1 is a Load", Step::Click(c("Load"))),
        k(
            "the current of U1 is missing, not 0",
            Step::WaitLabel(c("Current missing"), 1),
        ),
    ]);
    v.extend(typed("U1 Current", "2 A"));
    v.extend([
        k(
            "the rail shows its load",
            Step::WaitLabel(c("Loads 2 A"), 1),
        ),
        k("Next: Limits", Step::Click(c("Next: Limits"))),
    ]);
    v.extend(plated_run("Power.PcbDoc"));
    v
}

/// Step 3 and the run: the holes plated with 25 µm.
fn plated_run(board: &str) -> Vec<(String, Step)> {
    let mut v = vec![k(
        "Via plating field",
        Step::ClickFieldRightOf(c("Via plating")),
    )];
    v.extend(typed("Via plating", "25 µm"));
    v.extend([
        k("Run Analysis", Step::Click(c("Run Analysis"))),
        k(
            "Messages: two rails, nothing over a limit",
            Step::WaitPrefix(format!(
                "Power Analysis {board}: 2 rails, 0 places over a limit"
            )),
        ),
    ]);
    v
}

/// Setup, run, map, table, report and File › Save. The install tests read the drops from the report, find the setup
/// beside the project and compare the board file with an untouched one.
fn whole_pass(arg: &str) -> Vec<(String, Step)> {
    let mut v = first_run(arg);
    v.extend([
        k(
            "the result says that no measured board has confirmed it",
            Step::WaitLabel(c(NOT_MEASURED), 1),
        ),
        k("Rails: P3V3 row", Step::WaitPrefix(c("P3V3 | 5.9"))),
        k("Rails: GND row", Step::WaitPrefix(c("GND | 4.9"))),
        k("Map: Current Density", Step::Click(c("Current Density"))),
        k(
            "the map says its peak",
            Step::WaitContains(c("Peak at a corner depends on Detail.")),
        ),
        k(
            "double-click the P3V3 row",
            Step::DoubleClickPrefix(c("P3V3 | 5.9")),
        ),
        k(
            "the board shows the place",
            Step::WaitJumpFocus(c(BOARD), true),
        ),
        k("Write Report…", Step::Click(c("Write Report…"))),
        k(
            "Messages: report written",
            Step::WaitPrefix(c("Power Analysis: report ")),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("Messages: setup saved", Step::WaitPrefix(c("Saved "))),
        k("settle", Step::Frames(5)),
    ]);
    v
}

/// The poured ground is deleted: the old result is marked, the next run names the pins that lost each other and
/// `Show Gap` selects them; after Undo the first result fits again. Nothing is saved.
fn broken_ground(arg: &str) -> Vec<(String, Step)> {
    let gap = "GND: J1.2 and U1.3 are not joined by copper";
    let mut v = first_run(arg);
    v.extend([
        k(
            "board: click the ground pour",
            Step::ClickWorld(c(BOARD), 1181.0, 315.0),
        ),
        k("the pour is selected", Step::WaitSelected(c(BOARD), 1)),
        k("Delete", key(egui::Key::Delete)),
        k("the result is outdated", Step::WaitLabel(c("Outdated"), 1)),
        k("Run Again", Step::Click(c("Run Again"))),
        k("the gap is named", Step::WaitPrefix(c(gap))),
        k(
            "Messages: the gap",
            Step::WaitContains(format!("[Error] {gap}")),
        ),
        k("Show Gap", Step::Click(c("Show Gap"))),
        k("both pins are selected", Step::WaitSelected(c(BOARD), 2)),
        k(
            "Power.PcbDoc tab (Edit then belongs to the board)",
            Step::Click(format!("{BOARD} tab")),
        ),
        k("Edit", Step::Click(c("Edit"))),
        k("Edit › Undo Delete", Step::ClickContains(c("Undo Delete"))),
        k("the result fits again", Step::WaitGone(c("Outdated"))),
    ]);
    v
}

/// `PowerSheets/PowerSheets.PrjPcb`, the same board with its schematic: the power ports and the pins of type Power give
/// the nets and the load, the user adds the source and the values. The drops are those of `pdn`. Nothing is saved.
fn from_schematic(arg: &str) -> Vec<(String, Step)> {
    let mut v = open_panel(arg, "PowerSheets");
    v.extend([
        k(
            "both nets of the power ports are proposed",
            Step::Click(c("Tick 2 Proposed")),
        ),
        k(
            "voltages are counted from GND",
            Step::WaitLabel(c("Voltages are counted from GND (0 V)."), 1),
        ),
        k(
            "Next: Sources and Loads",
            Step::Click(c("Next: Sources and Loads")),
        ),
        k(
            "the part with power pins is a load, its current is missing",
            Step::WaitLabel(c("Current missing"), 1),
        ),
        k("U1 Current field", Step::ClickFieldRightOf(c("Current"))),
    ]);
    v.extend(typed("U1 Current", "2 A"));
    v.extend([
        k("Add J1 as", Step::ClickContains(c("Add J1 as"))),
        k("J1 is a Voltage Source", Step::Click(c("Voltage Source"))),
        k("settle", Step::Frames(3)),
    ]);
    v.extend(typed("J1 Voltage", "3.3 V"));
    v.push(k("Next: Limits", Step::Click(c("Next: Limits"))));
    v.extend(plated_run("PowerSheets.PcbDoc"));
    v.extend([
        k("Rails: P3V3 row", Step::WaitPrefix(c("P3V3 | 5.9"))),
        k("Rails: GND row", Step::WaitPrefix(c("GND | 4.9"))),
        k("Write Report…", Step::Click(c("Write Report…"))),
        k(
            "Messages: report written",
            Step::WaitPrefix(c("Power Analysis: report ")),
        ),
        k("settle", Step::Frames(5)),
    ]);
    v
}

/// `PowerPlanes/PowerPlanes.PrjPcb`: the impedance of P3V3 at U1. The board gives planes, vias and capacitances; what
/// it does not give is named and typed, then the chart and its verdict appear. A proposal for the place that is not
/// fitted brings the rail below its target. File › Save writes the setup.
fn impedance(arg: &str) -> Vec<(String, Step)> {
    let field = |name: &str, text: &str| {
        let mut v = vec![
            (format!("scroll to {name}"), Step::ScrollToField(c(name))),
            k("settle", Step::Frames(5)),
            (format!("{name} field"), Step::ClickField(c(name))),
        ];
        v.extend(typed(name, text));
        v
    };
    let mut v = open_panel(arg, "PowerPlanes");
    v.extend([
        k("tick P3V3", Step::Click(c("P3V3"))),
        k("tick GND (return)", Step::Click(c("GND"))),
        k("Impedance", Step::Click(c("Impedance"))),
        k(
            "nothing is calculated before the load is chosen",
            Step::WaitEnabled(c("Calculate Impedance"), false),
        ),
        k("Load list", Step::ClickNth(c("Load"), 2)),
        k("the load is U1", Step::Click(c("U1"))),
        k(
            "Calculate Impedance (reads the board)",
            Step::Click(c("Calculate Impedance")),
        ),
        k(
            "Messages: values are missing",
            Step::WaitContains(c("the board is read, values are missing")),
        ),
        k(
            "no number without them",
            Step::WaitEnabled(c("Calculate Impedance"), false),
        ),
    ]);
    for (name, text) in [
        ("Target Voltage", "3.3 V"),
        ("Allowed Ripple", "5 %"),
        ("Current Step", "2 A"),
        ("Loss Tangent", "0.02"),
        ("C1 ESR", "5 mOhm"),
        ("C1 ESL", "1 nH"),
        ("C2 ESR", "20 mOhm"),
        ("C2 ESL", "0.5 nH"),
    ] {
        v.extend(field(name, text));
    }
    v.extend([
        k("the target", Step::WaitLabel(c("Target 82.5 mOhm"), 1)),
        k("Calculate Impedance", Step::Click(c("Calculate Impedance"))),
        k(
            "the verdict",
            Step::WaitPrefix(c("Above the target of 82.5 mOhm from 10 kHz to 169.8 kHz")),
        ),
        k(
            "Messages: the rail",
            Step::WaitContains(c("seen from U1 pin")),
        ),
        k(
            "the result says that no measured board has confirmed it",
            Step::WaitLabel(c(NOT_MEASURED), 1),
        ),
    ]);
    // a range in which one more capacitor at the place that is not fitted is enough
    v.extend(field("From Frequency", "100 kHz"));
    v.extend(field("To Frequency", "2 MHz"));
    v.extend([
        k(
            "Calculate Impedance (100 kHz to 2 MHz)",
            Step::Click(c("Calculate Impedance")),
        ),
        k(
            // the panel is laid out anew when the result comes: a click before it would miss the button
            "the verdict in this range",
            Step::WaitPrefix(c("Above the target of 82.5 mOhm from 100 kHz to ")),
        ),
        k(
            "the proposal can start",
            Step::WaitEnabled(c("Propose Capacitors"), true),
        ),
        k("scroll to it", Step::ScrollTo(c("Propose Capacitors"))),
        k("settle", Step::Frames(5)),
        k("Propose Capacitors", Step::Click(c("Propose Capacitors"))),
        k(
            "one more of 10 µF is enough",
            Step::WaitPrefix(c("With 1 capacitor the rail stays below 82.5 mOhm")),
        ),
        k(
            "which one, where",
            Step::WaitLabel(c("1. 10 µF like C1 at C5"), 1),
        ),
        k("Write Report…", Step::Click(c("Write Report…"))),
        k(
            "Messages: report written",
            Step::WaitPrefix(c("Power Analysis: report ")),
        ),
        k("File", Step::Click(c("File"))),
        k("File › Save", Step::Click(c("Save  Ctrl+S"))),
        k("Messages: setup saved", Step::WaitPrefix(c("Saved "))),
        k("settle", Step::Frames(5)),
    ]);
    v
}
