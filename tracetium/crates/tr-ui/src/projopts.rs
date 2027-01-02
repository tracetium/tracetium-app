//! Project › Project Options… (QUEUE Q-054 phase 7, P-sch-pcb-0061 … 0063): the options of the project file that
//! decide which classes and differential pairs Design › Update PCB Document makes from the schematic.
//!
//! Two tabs of the reference window are built, with the options this version acts on:
//! * **Class Generation** – Generate Net Classes for Buses, Generate Net Classes for Components (`<Designator>_Nets`,
//!   QUEUE Q-117); per schematic sheet "Component Classes" (one class per sheet, named after its sheet symbol); the user-defined classes: Generate Component Classes (`ClassName`
//!   parameter of a part) and Generate Net Classes (Parameter Set directive with a net class name).
//! * **Options** – Diff Pairs: the project's own positive / negative net name suffixes beside the built-in
//!   `_P` / `_N`; Net Identifier Scope (QUEUE Q-390, `HierarchyMode` of `[Design]`): which names connect the sheets. A
//!   stored number this version does not know is named as such and stays in the file until a scope is chosen. Allow
//!   Ports / Sheet Entries to Name Nets (`AllowPortNetNames`, `AllowSheetEntryNetNames`), Power Port Names Take Priority
//!   (`PowerPortNamesTakePriority`), Higher Level Names Take Priority (`NameNetsHierarchically`), Append Sheet Numbers
//!   to Local Nets (`AppendSheetNumberToLocalNets`), Allow Single Pin Nets (`NetlistSinglePinNets`).
//! * **Connection Matrix** (QUEUE Q-171, P-schematic-0339) – the `[ERC Connection Matrix]` report level of every pair
//!   of pin / port / sheet entry types that Compile uses for "Nets with possible connection problems"; a click
//!   cycles No Report → Warning → Error → Fatal Error, the mirrored cell changes with it (the stored matrices are
//!   symmetric); All Off / All Warning / All Error / All Fatal as buttons and on the cell's right-click menu.
//! * **Error Reporting** (QUEUE Q-171, P-schematic-0107 / -0339) – the Report Mode (No Report / Warning / Error /
//!   Fatal Error) of each violation type Compile checks, grouped like the reference (`[Electrical Rules Check]`
//!   `Type<n>`); a click on a name selects it (Ctrl adds, Shift a range); the right-click menu has All … / Selected …
//!   / Default. Only the checked types are listed: the stored numbers of the reference's other types are unknown.
//! * **Multi-Channel** (QUEUE Q-171) – the Designator Format of the components of a sheet placed by several sheet
//!   symbols (`ChannelDesignatorFormatString` of `[Design]`, which Compile uses): the presets with the keywords this
//!   version fills, or a typed format, with a live preview. Room Naming Style and Level Separator for Paths are
//!   kept only (rooms are not generated); the presets with `$ComponentPrefix` / `$ComponentIndex` /
//!   `$ChannelPrefix` are off (what they hold is not documented).
//! * **Parameters** (QUEUE Q-171, P-schematic-0342) – the project parameters (`[Parameter<n>]` `Name` / `Value`) that
//!   `=Name` special strings on the sheets and `.Name` on boards resolve to: edited in the grid, Add / Remove /
//!   Refresh (back to the file), Copy of the selected rows and Ctrl+V of `Name<Tab>Value` lines (a name already in
//!   the list gets the pasted value). Workspace-side parameters do not exist here (no Workspace is used).
//!
//! The options this version reads and keeps but does not act on are shown with their stored state, switched off for
//! editing, each with its reason: rooms of user-defined component classes (only the room of a sheet is measured –
//! DECISIONS N-056; Generate Rooms of a sheet is switchable since QUEUE Q-173), net classes per bus section and per named signal harness, the net class scope of a sheet
//! and structure classes.
//!
//! OK writes the project file at once (it is no document with an undo history – like Project › Add Existing to
//! Project): `[PrjClassGen]` keys, `ClassGenCCAutoEnabled` of the sheet's `[Document<n>]` section and the
//! `[DiffPairSuffix<n>]` sections; only what was changed is written, every other line stays byte for byte. The next
//! Update PCB Document / Show Differences reads the file again.
//!
//! Licence: MIT OR Apache-2.0.

use tr_io_refeda::project as prj;

/// Why an option is shown but cannot be switched.
pub const WHY_ROOMS: &str =
    "Not supported in this version: rooms of user-defined component classes are not generated (only the room of a sheet is measured). The stored value is kept.";
/// Why the Connection Matrix tab has no Set To Installation Defaults (QUEUE Q-171).
pub const WHY_MATRIX_DEFAULTS: &str =
    "Not supported in this version: the installation matrix of the reference tool is not documented. Use All Off / All Warning / All Error / All Fatal or set the cells.";
/// Why the room options of the Multi-Channel tab are shown only (QUEUE Q-171).
pub const WHY_CHANNEL_ROOMS: &str =
    "Not supported in this version: rooms are not generated, and which name style each stored number means is not documented. The stored value is kept.";
/// Why the Parameters tab has no Set To Installation Defaults (QUEUE Q-171).
pub const WHY_PARAMETER_DEFAULTS: &str =
    "Not on this tab: a new project has no parameters – use Remove for the ones you do not want, or Refresh to go back to the file.";
pub const WHY_KEPT: &str =
    "Not supported in this version: this kind of class is not generated. The stored value is kept.";

/// One schematic sheet of the Class Generation grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetRow {
    /// Document path as the project lists it.
    pub doc: String,
    /// `ClassGenCCAutoEnabled`: a component class of the sheet's components.
    pub component_classes: bool,
    /// `ClassGenCCAutoRoomEnabled`: Update PCB adds a room for the sheet's component class (QUEUE Q-173).
    pub rooms: bool,
    /// `ClassGenNCAutoScope` as stored (`None`, `Local Nets Only`, `All Nets` …) – kept only.
    pub net_scope: String,
    /// `GenerateClassCluster` – kept only.
    pub structure: bool,
}

/// What the window edits.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    pub sheets: Vec<SheetRow>,
    /// `NetClassAutoBusEnabled`.
    pub net_bus: bool,
    /// `NetClassAutoCompEnabled` (QUEUE Q-117).
    pub net_component: bool,
    /// `NetClassSeparateForBusSections`, `NetClassAutoNamedHarnessEnabled`.
    pub net_bus_sections: bool,
    pub net_harness: bool,
    /// `CompClassManualEnabled`.
    pub comp_manual: bool,
    /// `CompClassManualRoomEnabled` – kept only.
    pub comp_manual_rooms: bool,
    /// `NetClassManualEnabled`.
    pub net_manual: bool,
    /// The project's own (positive, negative) suffixes, without the built-in `_P` / `_N`.
    pub suffixes: Vec<(String, String)>,
    /// Comparator, ECO Generation, net matching criteria and the pin-swap / annotation-file switches (QUEUE Q-104).
    pub sync: tr_conn::options::ProjectSyncOptions,
    /// The matching criteria as the Comparator tab shows them (the stored ones, else the corpus values).
    pub criteria: Vec<tr_conn::options::MatchCriteria>,
    /// `[ERC Connection Matrix]` rows `L1`..`L17` as stored (QUEUE Q-171); `None` = the project has no complete
    /// matrix (the connection check does not run until a cell is set).
    pub matrix: Option<Vec<Vec<u8>>>,
    /// Report level (0 no report … 3 fatal error) per reference kind of [`tr_conn::erc::ERC_TYPES`] – the stored
    /// `Type<kind + 1>`, else the level the check uses by default (QUEUE Q-171).
    pub erc: std::collections::BTreeMap<u32, u8>,
    /// Project parameters (name, value) in file order (QUEUE Q-171).
    pub parameters: Vec<(String, String)>,
    /// `ChannelDesignatorFormatString` (else [`CHANNEL_DEFAULT`]); `ChannelRoomNamingStyle` and
    /// `ChannelRoomLevelSeperator` as stored – kept only (QUEUE Q-171).
    pub channel_format: String,
    pub channel_style: Option<String>,
    pub channel_separator: Option<String>,
    /// Net Identifier Scope as stored in `HierarchyMode` (`0` when the key is not there), QUEUE Q-390.
    pub identifier_scope: String,
    /// `AllowPortNetNames`, `AllowSheetEntryNetNames`: what else may name a net ([`tr_conn::Options::port_names`]).
    pub port_names: bool,
    pub entry_names: bool,
    /// `PowerPortNamesTakePriority`.
    pub power_names_first: bool,
    /// `NameNetsHierarchically`.
    pub higher_level_first: bool,
    /// `AppendSheetNumberToLocalNets`.
    pub sheet_numbers: bool,
    /// `NetlistSinglePinNets`: a pin alone on a net without a name has a net on the board, too.
    pub single_pin_nets: bool,
}

/// The boxes of the Options tab below the scope.
pub const PORT_NAMES: &str = "Allow Ports to Name Nets";
pub const ENTRY_NAMES: &str = "Allow Sheet Entries to Name Nets";
pub const POWER_FIRST: &str = "Power Port Names Take Priority";
pub const HIGHER_FIRST: &str = "Higher Level Names Take Priority";
pub const SHEET_NUMBERS: &str = "Append Sheet Numbers to Local Nets";
pub const SINGLE_PIN: &str = "Allow Single Pin Nets";

/// Name and description of a net identifier scope in the Options tab (QUEUE Q-390).
pub fn net_scope_text(s: tr_conn::Scope) -> (&'static str, &'static str) {
    use tr_conn::Scope;
    match s {
        Scope::Automatic => (
            "Automatic (based on the sheets)",
            "Hierarchical when a sheet has sheet entries, else Flat when there are ports, else Global",
        ),
        Scope::Flat => (
            "Flat (only ports global)",
            "Ports of one name connect on all sheets; net labels stay on their sheet",
        ),
        Scope::Hierarchical => (
            "Hierarchical (sheet entry – port)",
            "A sheet entry connects to the port of that name on its sheet; net labels stay on their sheet",
        ),
        Scope::Global => (
            "Global (net labels and ports global)",
            "Net labels of one name connect on all sheets, and so do ports",
        ),
        Scope::StrictHierarchical => (
            "Strict Hierarchical (power ports local)",
            "A sheet entry connects to the port of that name on its sheet; net labels and power ports stay on their sheet",
        ),
    }
}

/// Designator Format presets of the Multi-Channel tab, in the reference's order.
pub const CHANNEL_PRESETS: [&str; 8] = [
    "$Component_$RoomName",
    "$RoomName_$Component",
    "$Component$ChannelAlpha",
    "$Component_$ChannelPrefix$ChannelAlpha",
    "$Component_$ChannelIndex",
    "$Component_$ChannelPrefix$ChannelIndex",
    "$ComponentPrefix_$ChannelIndex_$ComponentIndex",
    "$ComponentPrefix_$RoomName_$ComponentIndex",
];

/// The format a project without `ChannelDesignatorFormatString` uses (the first preset; Compile's default).
pub const CHANNEL_DEFAULT: &str = "$Component_$RoomName";

/// Keywords Compile fills in a designator format.
pub const CHANNEL_KEYWORDS: [&str; 4] =
    ["$Component", "$RoomName", "$ChannelAlpha", "$ChannelIndex"];

/// Why a designator format cannot be used: empty, a line break, `|`, or a `$` keyword Compile does not fill
/// (`$ComponentPrefix`, `$ComponentIndex`, `$ChannelPrefix`: the reference names them but does not say what they
/// hold – UNVERIFIED, so this version does not offer them).
pub fn channel_format_problem(f: &str) -> Option<String> {
    let t = f.trim();
    if t.is_empty() {
        return Some("a designator format cannot be empty".into());
    }
    if t.contains(['\r', '\n', '|']) {
        return Some("a designator format is one line without |".into());
    }
    let mut rest = t;
    while let Some(i) = rest.find('$') {
        let after = &rest[i + 1..];
        let word: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        let kw = format!("${word}");
        // the whole word counts: $ComponentPrefix is not $Component
        let known = CHANNEL_KEYWORDS.iter().any(|k| *k == kw);
        if !known {
            return Some(if word.is_empty() {
                "a $ is not followed by a keyword".to_string()
            } else {
                format!(
                    "{kw} is not filled in by this version (its content is not documented) – keywords: {}",
                    CHANNEL_KEYWORDS.join(", ")
                )
            });
        }
        rest = &after[word.len()..];
    }
    // without a channel keyword two channels give the same designator
    if !["$ChannelAlpha", "$ChannelIndex", "$RoomName"]
        .iter()
        .any(|k| t.contains(k))
    {
        return Some(
            "the format needs $RoomName, $ChannelAlpha or $ChannelIndex – else every channel gives the same designator"
                .into(),
        );
    }
    if !t.contains("$Component") {
        return Some("the format needs $Component – else every component of a channel gives the same designator".into());
    }
    None
}

/// The preview line of a format: R1 of one sheet placed by the two sheet symbols CH1 and CH2 (room name = sheet
/// symbol designator, as Compile names it).
pub fn channel_preview(f: &str) -> String {
    format!(
        "R1 of a sheet placed by the sheet symbols CH1 and CH2 becomes {} and {}",
        tr_conn::channel_designator(f, "R1", "CH1", 0),
        tr_conn::channel_designator(f, "R1", "CH2", 1)
    )
}

/// Longest parameter name or value the Parameters tab takes (as the reference's Parameter Properties dialog).
pub const PARAMETER_MAX: usize = 255;

/// Why a parameter name cannot be used; `skip` = the row being edited (its own name is no clash).
pub fn parameter_name_problem(
    list: &[(String, String)],
    name: &str,
    skip: Option<usize>,
) -> Option<String> {
    let n = name.trim();
    if n.is_empty() {
        return Some("a parameter needs a name".into());
    }
    if n.chars().count() > PARAMETER_MAX {
        return Some(format!("a name has at most {PARAMETER_MAX} characters"));
    }
    if n.contains(['\r', '\n']) {
        return Some("a name is one line".into());
    }
    list.iter()
        .enumerate()
        .find(|(i, (o, _))| Some(*i) != skip && o.eq_ignore_ascii_case(n))
        .map(|_| format!("the project has a parameter {n} already"))
}

/// Value of key `key` in the project's `[Design]` section.
fn design_key(text: &str, key: &str) -> Option<String> {
    prj::section_keys(text, "Design")
        .into_iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.trim().to_string())
}

/// `[Parameter<n>]` sections with a name, in file order: (section name, name, value).
fn parameter_sections(text: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut cur: Option<(String, Option<String>, String)> = None;
    let flush = |c: &mut Option<(String, Option<String>, String)>,
                 out: &mut Vec<(String, String, String)>| {
        if let Some((sec, Some(n), v)) = c.take() {
            out.push((sec, n, v));
        }
    };
    for line in text.lines() {
        let l = line.trim_end_matches('\r');
        if l.starts_with('[') {
            flush(&mut cur, &mut out);
            let sec = l.trim_matches(|c| c == '[' || c == ']');
            if sec
                .strip_prefix("Parameter")
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            {
                cur = Some((sec.to_string(), None, String::new()));
            }
            continue;
        }
        if let Some(c) = cur.as_mut() {
            if let Some(v) = l.strip_prefix("Name=") {
                c.1 = Some(v.to_string());
            } else if let Some(v) = l.strip_prefix("Value=") {
                c.2 = v.to_string();
            }
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// The Report Mode names of the Error Reporting tab, by stored level.
pub const ERC_LEVELS: [&str; 4] = ["No Report", "Warning", "Error", "Fatal Error"];

/// Name of a stored Error Reporting level (above 3 reads as Fatal Error).
pub fn erc_level_name(v: u8) -> &'static str {
    ERC_LEVELS[(v as usize).min(3)]
}

/// Rows and columns of the Connection Matrix tab, in the order of `L1`..`L17` (and of the bytes of a row).
pub const MATRIX_NAMES: [&str; 17] = [
    "Input Pin",
    "IO Pin",
    "Output Pin",
    "Open Collector Pin",
    "Passive Pin",
    "HiZ Pin",
    "Open Emitter Pin",
    "Power Pin",
    "Input Port",
    "Output Port",
    "Bidirectional Port",
    "Unspecified Port",
    "Input Sheet Entry",
    "Output Sheet Entry",
    "Bidirectional Sheet Entry",
    "Unspecified Sheet Entry",
    "Unconnected",
];

/// Column heads of the matrix (the full name is the hover text).
pub const MATRIX_SHORT: [&str; 17] = [
    "In", "IO", "Out", "OC", "Pas", "HiZ", "OE", "Pwr", "InP", "OutP", "BiP", "UnP", "InE", "OutE",
    "BiE", "UnE", "NC",
];

/// The stored letters of the report levels with their names, in click order.
pub const MATRIX_LEVELS: [(u8, &str); 4] = [
    (b'N', "No Report"),
    (b'W', "Warning"),
    (b'E', "Error"),
    (b'F', "Fatal Error"),
];

/// Name of a stored matrix letter (anything unknown reads as No Report, like the check).
pub fn matrix_level_name(v: u8) -> &'static str {
    MATRIX_LEVELS
        .iter()
        .find(|(l, _)| *l == v)
        .map(|(_, n)| *n)
        .unwrap_or("No Report")
}

fn flag(v: bool) -> String {
    if v { "1" } else { "0" }.to_string()
}

impl Settings {
    /// The options of project text `text` for its schematic documents `docs`.
    pub fn from_text(text: &str, docs: &[String]) -> Settings {
        let g = tr_conn::classes::ClassGen::from_prjpcb(text);
        let sheets = docs
            .iter()
            .map(|d| {
                let key = tr_conn::classes::file_key(d);
                let keys = prj::document_section(text, d)
                    .map(|s| prj::section_keys(text, &s))
                    .unwrap_or_default();
                let get = |name: &str| {
                    keys.iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(name))
                        .map(|(_, v)| v.trim().to_string())
                };
                SheetRow {
                    doc: d.clone(),
                    component_classes: g
                        .comp_per_sheet
                        .get(&key)
                        .copied()
                        .unwrap_or(g.comp_per_sheet_default),
                    rooms: g.rooms_per_sheet.get(&key).copied().unwrap_or(false),
                    net_scope: get("ClassGenNCAutoScope").unwrap_or_else(|| "None".into()),
                    structure: get("GenerateClassCluster").is_some_and(|v| v == "1"),
                }
            })
            .collect();
        Settings {
            sheets,
            net_bus: g.net_bus,
            net_component: g.net_component,
            net_bus_sections: g.net_bus_sections,
            net_harness: g.net_harness,
            comp_manual: g.comp_manual,
            comp_manual_rooms: g.comp_manual_rooms,
            net_manual: g.net_manual,
            suffixes: g.suffixes,
            criteria: tr_conn::options::ProjectSyncOptions::from_prjpcb(text)
                .criteria_or_defaults(),
            sync: tr_conn::options::ProjectSyncOptions::from_prjpcb(text),
            matrix: tr_conn::erc::ConnectionMatrix::from_prjpcb(text).map(|m| m.0),
            erc: {
                let l = tr_conn::erc::Levels::from_prjpcb(text);
                tr_conn::erc::ERC_TYPES
                    .iter()
                    .map(|t| (t.kind, l.of(t.kind, t.default)))
                    .collect()
            },
            parameters: prj::parse_parameters(text),
            channel_format: tr_conn::Options::from_prjpcb(text).channel_format,
            channel_style: design_key(text, "ChannelRoomNamingStyle"),
            channel_separator: design_key(text, "ChannelRoomLevelSeperator"),
            identifier_scope: tr_conn::stored_hierarchy_mode(text)
                .unwrap_or("0")
                .to_string(),
            port_names: tr_conn::ports_name_nets(text),
            entry_names: tr_conn::sheet_entries_name_nets(text),
            power_names_first: tr_conn::power_ports_first(text),
            higher_level_first: tr_conn::higher_level_first(text),
            sheet_numbers: tr_conn::sheet_numbers(text),
            single_pin_nets: tr_conn::single_pin_nets_allowed(text),
        }
    }

    /// Ctrl+V on the Parameters tab: `Name<Tab>Value` lines (a spreadsheet's two columns; a line without a tab is a
    /// name with an empty value). A name already in the list (case ignored) gets the value, a new one is added.
    /// Returns the number of rows taken, or why nothing was taken.
    pub fn paste_parameters(&mut self, text: &str) -> Result<usize, String> {
        let mut rows = Vec::new();
        for l in text.lines() {
            let l = l.trim_end_matches('\r');
            if l.trim().is_empty() {
                continue;
            }
            let (n, v) = l.split_once('\t').unwrap_or((l, ""));
            let (n, v) = (n.trim(), v.trim_end());
            if let Some(why) = parameter_name_problem(&[], n, None) {
                return Err(format!("line {l:?}: {why}"));
            }
            if v.chars().count() > PARAMETER_MAX {
                return Err(format!(
                    "line {l:?}: a value has at most {PARAMETER_MAX} characters"
                ));
            }
            rows.push((n.to_string(), v.to_string()));
        }
        if rows.is_empty() {
            return Err("the clipboard holds no Name<Tab>Value line".into());
        }
        let n = rows.len();
        for (name, value) in rows {
            match self
                .parameters
                .iter_mut()
                .find(|(o, _)| o.eq_ignore_ascii_case(&name))
            {
                Some(p) => p.1 = value,
                None => self.parameters.push((name, value)),
            }
        }
        Ok(n)
    }

    /// The parameter rows `rows` as `Name<Tab>Value` lines (Copy).
    pub fn copy_parameters(&self, rows: &[usize]) -> String {
        rows.iter()
            .filter_map(|i| self.parameters.get(*i))
            .map(|(n, v)| format!("{n}\t{v}\n"))
            .collect()
    }

    /// Report level of violation kind `kind` (its default when it is not listed).
    pub fn erc_level(&self, kind: u32) -> u8 {
        self.erc
            .get(&kind)
            .copied()
            .unwrap_or_else(|| tr_conn::erc::default_level(kind))
    }

    /// Set the level of the listed kinds `kinds` (a kind the tab does not list is ignored).
    pub fn set_erc_levels(&mut self, kinds: &[u32], v: u8) {
        for k in kinds {
            if let Some(l) = self.erc.get_mut(k) {
                *l = v.min(3);
            }
        }
    }

    /// The Default item: the listed kinds `kinds` take the level the check uses when nothing is stored.
    pub fn set_erc_default(&mut self, kinds: &[u32]) {
        for k in kinds {
            if let Some(l) = self.erc.get_mut(k) {
                *l = tr_conn::erc::default_level(*k);
            }
        }
    }

    /// Stored letter of matrix cell (`a`, `b`); `N` when the project has no matrix.
    pub fn matrix_cell(&self, a: usize, b: usize) -> u8 {
        self.matrix
            .as_ref()
            .and_then(|m| m.get(a))
            .and_then(|r| r.get(b))
            .copied()
            .unwrap_or(b'N')
    }

    /// Set cell (`a`, `b`) and its mirror (`b`, `a`) to letter `v`; a project without a matrix gets a full one with
    /// every other cell No Report.
    pub fn set_matrix_cell(&mut self, a: usize, b: usize, v: u8) {
        if a >= 17 || b >= 17 {
            return;
        }
        let m = self.matrix.get_or_insert_with(|| vec![vec![b'N'; 17]; 17]);
        m[a][b] = v;
        m[b][a] = v;
    }

    /// A click on cell (`a`, `b`): the next level (No Report → Warning → Error → Fatal Error → No Report).
    pub fn cycle_matrix_cell(&mut self, a: usize, b: usize) {
        let cur = self.matrix_cell(a, b);
        let i = MATRIX_LEVELS
            .iter()
            .position(|(l, _)| *l == cur)
            .unwrap_or(0);
        self.set_matrix_cell(a, b, MATRIX_LEVELS[(i + 1) % 4].0);
    }

    /// All Off / All Warning / All Error / All Fatal: every cell of the 17 × 17 matrix takes letter `v`.
    pub fn set_matrix_all(&mut self, v: u8) {
        for a in 0..17 {
            for b in 0..17 {
                self.set_matrix_cell(a, b, v);
            }
        }
    }

    /// The cells (`a` ≤ `b`) whose level differs from `original`.
    pub fn matrix_changes(&self, original: &Settings) -> Vec<(usize, usize)> {
        if self.matrix == original.matrix {
            return Vec::new();
        }
        let mut v = Vec::new();
        for a in 0..17 {
            for b in a..17 {
                if self.matrix_cell(a, b) != original.matrix_cell(a, b)
                    || self.matrix_cell(b, a) != original.matrix_cell(b, a)
                {
                    v.push((a, b));
                }
            }
        }
        v
    }

    /// Project text with what differs from `original` written; equal settings give the text back unchanged.
    pub fn write(&self, original: &Settings, text: &str) -> String {
        let mut t = text.to_string();
        let mut gen: Vec<(String, String)> = Vec::new();
        for (key, now, was) in [
            (
                "CompClassManualEnabled",
                self.comp_manual,
                original.comp_manual,
            ),
            ("NetClassAutoBusEnabled", self.net_bus, original.net_bus),
            (
                "NetClassAutoCompEnabled",
                self.net_component,
                original.net_component,
            ),
            (
                "NetClassSeparateForBusSections",
                self.net_bus_sections,
                original.net_bus_sections,
            ),
            (
                "NetClassAutoNamedHarnessEnabled",
                self.net_harness,
                original.net_harness,
            ),
            (
                "NetClassManualEnabled",
                self.net_manual,
                original.net_manual,
            ),
        ] {
            if now != was {
                gen.push((key.to_string(), flag(now)));
            }
        }
        if !gen.is_empty() {
            t = prj::edit_section(&t, "PrjClassGen", &|_| false, &gen);
        }
        for r in &self.sheets {
            let was = original.sheets.iter().find(|o| o.doc == r.doc);
            let mut set: Vec<(String, String)> = Vec::new();
            if !was.is_some_and(|o| o.component_classes == r.component_classes) {
                set.push((
                    "ClassGenCCAutoEnabled".to_string(),
                    flag(r.component_classes),
                ));
            }
            // QUEUE Q-173: Generate Rooms of the sheet (a room per sheet component class on Update PCB)
            if !was.is_some_and(|o| o.rooms == r.rooms) {
                set.push(("ClassGenCCAutoRoomEnabled".to_string(), flag(r.rooms)));
            }
            if set.is_empty() {
                continue;
            }
            if let Some(sec) = prj::document_section(&t, &r.doc) {
                t = prj::edit_section(&t, &sec, &|_| false, &set);
            }
        }
        // Q-104: Comparator / ECO Generation levels, matching criteria and the [Design] switches
        for (sec, now, was) in [
            (
                "Difference Levels",
                &self.sync.levels.diff,
                &original.sync.levels.diff,
            ),
            (
                "Modification Levels",
                &self.sync.levels.eco,
                &original.sync.levels.eco,
            ),
        ] {
            let set: Vec<(String, String)> = now
                .iter()
                .filter(|(k, v)| was.get(*k).copied().unwrap_or(1) != **v)
                .map(|(k, v)| (format!("Type{k}"), v.to_string()))
                .collect();
            if !set.is_empty() {
                t = prj::edit_section(&t, sec, &|_| false, &set);
            }
        }
        if self.criteria != original.criteria {
            let set: Vec<(String, String)> = self
                .criteria
                .iter()
                .enumerate()
                .map(|(i, c)| (format!("ComparisonOptions{i}"), c.line()))
                .collect();
            t = prj::edit_section(&t, "Comparison Options", &|_| false, &set);
        }
        // Q-171: the whole matrix (17 rows) once a cell differs
        if let Some(m) = self
            .matrix
            .as_ref()
            .filter(|_| self.matrix != original.matrix)
        {
            let set: Vec<(String, String)> = m
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    (
                        format!("L{}", i + 1),
                        String::from_utf8_lossy(r).into_owned(),
                    )
                })
                .collect();
            t = prj::edit_section(&t, "ERC Connection Matrix", &|_| false, &set);
        }
        // Q-171: Error Reporting – the changed types only (Type<kind + 1>)
        let set: Vec<(String, String)> = self
            .erc
            .iter()
            .filter(|(k, v)| original.erc.get(*k) != Some(*v))
            .map(|(k, v)| (format!("Type{}", k + 1), v.to_string()))
            .collect();
        if !set.is_empty() {
            t = prj::edit_section(&t, "Electrical Rules Check", &|_| false, &set);
        }
        // Q-171: project parameters – values of the same names in place, else the [Parameter<n>] sections anew
        if self.parameters != original.parameters {
            let secs = parameter_sections(&t);
            let same_names = secs.len() == self.parameters.len()
                && secs
                    .iter()
                    .zip(&self.parameters)
                    .all(|((_, a, _), (b, _))| a == b);
            if same_names {
                for ((sec, _, was), (_, now)) in secs.iter().zip(&self.parameters) {
                    if was != now {
                        t = prj::edit_section(
                            &t,
                            sec,
                            &|_| false,
                            &[("Value".to_string(), now.clone())],
                        );
                    }
                }
            } else {
                let sections: Vec<Vec<(String, String)>> = self
                    .parameters
                    .iter()
                    .map(|(n, v)| {
                        vec![
                            ("Name".to_string(), n.clone()),
                            ("Value".to_string(), v.clone()),
                        ]
                    })
                    .collect();
                t = prj::set_numbered_sections(
                    &t,
                    "Parameter",
                    &["ProjectVariant", "Document"],
                    &sections,
                );
            }
        }
        let mut design: Vec<(String, String)> = Vec::new();
        for (key, now, was) in [
            (
                "PinSwapBy_Netlabel",
                self.sync.pin_swap_by_label,
                original.sync.pin_swap_by_label,
            ),
            (
                "PinSwapBy_Pin",
                self.sync.pin_swap_by_pin,
                original.sync.pin_swap_by_pin,
            ),
            (
                "PushECOToAnnotationFile",
                self.sync.push_to_annotation,
                original.sync.push_to_annotation,
            ),
        ] {
            if now != was {
                design.push((key.to_string(), flag(now)));
            }
        }
        if self.channel_format != original.channel_format {
            design.push((
                "ChannelDesignatorFormatString".to_string(),
                self.channel_format.clone(),
            ));
        }
        if self.identifier_scope != original.identifier_scope {
            design.push(("HierarchyMode".to_string(), self.identifier_scope.clone()));
        }
        for (now, was, key) in [
            (self.port_names, original.port_names, "AllowPortNetNames"),
            (
                self.entry_names,
                original.entry_names,
                "AllowSheetEntryNetNames",
            ),
            (
                self.power_names_first,
                original.power_names_first,
                "PowerPortNamesTakePriority",
            ),
            (
                self.higher_level_first,
                original.higher_level_first,
                "NameNetsHierarchically",
            ),
            (
                self.sheet_numbers,
                original.sheet_numbers,
                "AppendSheetNumberToLocalNets",
            ),
            (
                self.single_pin_nets,
                original.single_pin_nets,
                "NetlistSinglePinNets",
            ),
        ] {
            if now != was {
                design.push((key.to_string(), u8::from(now).to_string()));
            }
        }
        if !design.is_empty() {
            t = prj::edit_section(&t, "Design", &|_| false, &design);
        }
        if self.suffixes != original.suffixes {
            let sections: Vec<Vec<(String, String)>> = self
                .suffixes
                .iter()
                .map(|(p, n)| {
                    vec![
                        ("Positive".to_string(), p.clone()),
                        ("Negative".to_string(), n.clone()),
                    ]
                })
                .collect();
            t = prj::set_numbered_sections(
                &t,
                "DiffPairSuffix",
                &["Parameter", "ProjectVariant", "Document"],
                &sections,
            );
        }
        t
    }

    /// Set To Installation Defaults of tab `tab` (QUEUE Q-171, P-env-0083): the tab's options this version edits
    /// take the values of a project file that does not have their keys – the values a new project starts with
    /// (every comparison found, every change order made, per-sheet component classes, bus and user-defined classes
    /// on, net classes per component off, both pin-swap methods and the annotation file on, no custom pair
    /// suffixes; the corpus projects store the same values). Kept-only options are not touched (they are not
    /// written). Nothing is written until OK. UNVERIFIED: the reference's own installation values beyond these
    /// stored ones.
    pub fn set_tab_defaults(&mut self, tab: Tab) {
        use tr_conn::options::{DIFF_TYPES, ECO_TYPES};
        let docs: Vec<String> = self.sheets.iter().map(|r| r.doc.clone()).collect();
        let d = Settings::from_text("", &docs);
        match tab {
            Tab::ClassGeneration => {
                self.net_bus = d.net_bus;
                self.net_component = d.net_component;
                self.net_bus_sections = d.net_bus_sections;
                self.net_harness = d.net_harness;
                self.comp_manual = d.comp_manual;
                self.net_manual = d.net_manual;
                for (r, def) in self.sheets.iter_mut().zip(&d.sheets) {
                    r.component_classes = def.component_classes;
                }
            }
            Tab::Comparator => {
                for t in DIFF_TYPES.iter() {
                    self.sync.levels.diff.insert(t.0, 1);
                }
                for c in self.criteria.iter_mut().filter(|c| c.kind != "Rule") {
                    if let Some(def) = d.criteria.iter().find(|x| x.kind == c.kind) {
                        c.min_percent = def.min_percent;
                        c.min_match = def.min_match;
                        c.show_match = def.show_match;
                        c.use_name = def.use_name;
                    }
                }
            }
            Tab::EcoGeneration => {
                for t in ECO_TYPES.iter() {
                    self.sync.levels.eco.insert(t.0, 1);
                }
                self.sync.push_to_annotation = d.sync.push_to_annotation;
            }
            Tab::Options => {
                self.sync.pin_swap_by_label = d.sync.pin_swap_by_label;
                self.sync.pin_swap_by_pin = d.sync.pin_swap_by_pin;
                self.suffixes.clear();
                self.identifier_scope = d.identifier_scope;
                self.port_names = d.port_names;
                self.entry_names = d.entry_names;
                self.power_names_first = d.power_names_first;
                self.higher_level_first = d.higher_level_first;
                self.sheet_numbers = d.sheet_numbers;
                self.single_pin_nets = d.single_pin_nets;
            }
            // the reference's installation matrix is not documented: the button is off on this tab
            Tab::ConnectionMatrix => {}
            Tab::ErrorReporting => {
                let all: Vec<u32> = self.erc.keys().copied().collect();
                self.set_erc_default(&all);
            }
            // the reference's Parameters tab has no such button (a new project has no parameters – it would delete
            // them all): off on this tab
            Tab::Parameters => {}
            Tab::MultiChannel => self.channel_format = CHANNEL_DEFAULT.to_string(),
        }
    }

    /// What differs from `original`, in words (for the Messages line).
    pub fn changes(&self, original: &Settings) -> Vec<String> {
        let mut out = Vec::new();
        let onoff = |v: bool| if v { "on" } else { "off" };
        for (name, now, was) in [
            (
                "Generate Net Classes for Buses",
                self.net_bus,
                original.net_bus,
            ),
            (
                "Generate Net Classes for Components",
                self.net_component,
                original.net_component,
            ),
            (
                "Generate Separate Net Classes for Bus Sections",
                self.net_bus_sections,
                original.net_bus_sections,
            ),
            (
                "Generate Net Classes for Named Signal Harnesses",
                self.net_harness,
                original.net_harness,
            ),
            (
                "Generate Component Classes",
                self.comp_manual,
                original.comp_manual,
            ),
            ("Generate Net Classes", self.net_manual, original.net_manual),
        ] {
            if now != was {
                out.push(format!("{name} {}", onoff(now)));
            }
        }
        for r in &self.sheets {
            let was = original.sheets.iter().find(|o| o.doc == r.doc);
            if !was.is_some_and(|o| o.component_classes == r.component_classes) {
                out.push(format!(
                    "Component Classes of {} {}",
                    crate::tab_name(&r.doc),
                    onoff(r.component_classes)
                ));
            }
            if !was.is_some_and(|o| o.rooms == r.rooms) {
                out.push(format!(
                    "Generate Rooms of {} {}",
                    crate::tab_name(&r.doc),
                    onoff(r.rooms)
                ));
            }
        }
        let mode = |v: u8| match v {
            0 => "Ignore Differences",
            2 => "Find Differences (case sensitive)",
            _ => "Find Differences",
        };
        for (n, v) in &self.sync.levels.diff {
            if original.sync.levels.diff_level(*n) != *v {
                out.push(format!(
                    "Comparator {} = {}",
                    tr_conn::options::diff_name(*n),
                    mode(*v)
                ));
            }
        }
        for (n, v) in &self.sync.levels.eco {
            if original.sync.levels.eco_level(*n) != *v {
                let m = if *v == 0 {
                    "Ignore Differences"
                } else {
                    "Generate Change Orders"
                };
                out.push(format!(
                    "ECO Generation {} = {m}",
                    tr_conn::options::eco_name(*n)
                ));
            }
        }
        for c in &self.criteria {
            if !original.criteria.contains(c) {
                out.push(format!(
                    "{} matching: {} %, {} member(s), name matching {}, manual matching {}",
                    c.kind,
                    c.min_percent,
                    c.min_match,
                    onoff(c.use_name),
                    if c.show_match {
                        "for unmatched objects"
                    } else {
                        "never"
                    }
                ));
            }
        }
        for (name, now, was) in [
            (
                "Pin swapping by net labels",
                self.sync.pin_swap_by_label,
                original.sync.pin_swap_by_label,
            ),
            (
                "Pin swapping by changing schematic pins",
                self.sync.pin_swap_by_pin,
                original.sync.pin_swap_by_pin,
            ),
            (
                "Push Component Designator Changes to Annotation File",
                self.sync.push_to_annotation,
                original.sync.push_to_annotation,
            ),
        ] {
            if now != was {
                out.push(format!("{name} {}", onoff(now)));
            }
        }
        if self.channel_format != original.channel_format {
            out.push(format!("Designator Format {}", self.channel_format));
        }
        if self.identifier_scope != original.identifier_scope {
            out.push(match tr_conn::Scope::of_stored(&self.identifier_scope) {
                Some(s) => format!("Net Identifier Scope {}", net_scope_text(s).0),
                None => format!(
                    "Net Identifier Scope: stored value {}",
                    self.identifier_scope
                ),
            });
        }
        for (now, was, name) in [
            (self.port_names, original.port_names, PORT_NAMES),
            (self.entry_names, original.entry_names, ENTRY_NAMES),
            (
                self.power_names_first,
                original.power_names_first,
                POWER_FIRST,
            ),
            (
                self.higher_level_first,
                original.higher_level_first,
                HIGHER_FIRST,
            ),
            (self.sheet_numbers, original.sheet_numbers, SHEET_NUMBERS),
            (self.single_pin_nets, original.single_pin_nets, SINGLE_PIN),
        ] {
            if now != was {
                out.push(format!("{name} {}", if now { "on" } else { "off" }));
            }
        }
        // Q-171: project parameters
        for (n, v) in &self.parameters {
            match original.parameters.iter().find(|(o, _)| o == n) {
                Some((_, was)) if was == v => {}
                Some(_) => out.push(format!("Parameter {n} = {v}")),
                None => out.push(format!("Parameter {n} added (= {v})")),
            }
        }
        for (n, _) in &original.parameters {
            if !self.parameters.iter().any(|(o, _)| o == n) {
                out.push(format!("Parameter {n} removed"));
            }
        }
        let order = |s: &Settings| s.parameters.iter().map(|p| p.0.clone()).collect::<Vec<_>>();
        if out.iter().all(|l| !l.starts_with("Parameter ")) && order(self) != order(original) {
            out.push("Parameters reordered".to_string());
        }
        // Q-171: Error Reporting levels
        for t in tr_conn::erc::ERC_TYPES.iter() {
            let now = self.erc_level(t.kind);
            if original.erc_level(t.kind) != now {
                out.push(format!(
                    "Error Reporting {} = {}",
                    t.name,
                    erc_level_name(now)
                ));
            }
        }
        // Q-171: the connection matrix – each changed pair while there are few, else their number
        let cells = self.matrix_changes(original);
        match cells.len() {
            0 if self.matrix != original.matrix => {
                out.push("Connection Matrix stored (every cell No Report)".to_string())
            }
            0 => {}
            1..=4 => {
                for (a, b) in cells {
                    out.push(format!(
                        "Connection Matrix {} – {} {}",
                        MATRIX_NAMES[a],
                        MATRIX_NAMES[b],
                        matrix_level_name(self.matrix_cell(a, b))
                    ));
                }
            }
            n => out.push(format!("Connection Matrix: {n} cells changed")),
        }
        if self.suffixes != original.suffixes {
            let list: Vec<String> = self
                .suffixes
                .iter()
                .map(|(p, n)| format!("{p} / {n}"))
                .collect();
            out.push(if list.is_empty() {
                "no custom differential pair suffixes".to_string()
            } else {
                format!("differential pair suffixes {}", list.join(", "))
            });
        }
        out
    }
}

/// A suffix as it is stored: it starts with `_` (added when missing) and holds no blank and no further `_`.
pub fn normalize_suffix(typed: &str) -> Result<String, String> {
    let t = typed.trim();
    let body = t.strip_prefix('_').unwrap_or(t);
    if body.is_empty() {
        return Err("a suffix cannot be empty".into());
    }
    if body.chars().any(char::is_whitespace) {
        return Err(format!("the suffix {t:?} holds a blank"));
    }
    if body.contains('_') {
        return Err(format!(
            "the suffix {t:?} holds a second underscore (one, at its start, is allowed)"
        ));
    }
    Ok(format!("_{body}"))
}

/// The tabs of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    ClassGeneration,
    /// QUEUE Q-104.
    Comparator,
    /// QUEUE Q-104.
    EcoGeneration,
    Options,
    /// QUEUE Q-171.
    ConnectionMatrix,
    /// QUEUE Q-171.
    ErrorReporting,
    /// QUEUE Q-171.
    Parameters,
    /// QUEUE Q-171.
    MultiChannel,
}

/// State of the open Project Options window.
#[derive(Debug, Clone)]
pub struct ProjectOptionsDialog {
    /// File name of the project (window title).
    pub project: String,
    pub now: Settings,
    pub original: Settings,
    pub tab: Tab,
    /// The two fields of a new suffix pair.
    pub positive: String,
    pub negative: String,
    /// Why the last Add did nothing.
    pub error: Option<String>,
    /// Error Reporting: the selected violation kinds and the row a Shift+click range starts at.
    pub erc_selected: Vec<u32>,
    pub erc_anchor: Option<usize>,
    /// Parameters: the selected rows, the two fields of a new parameter, the last refusal (Add / paste / a name).
    pub param_selected: Vec<usize>,
    pub param_name: String,
    pub param_value: String,
    pub param_error: Option<String>,
    /// Multi-Channel: the typed format and why it is not taken.
    pub channel_typed: String,
    pub channel_error: Option<String>,
}

impl ProjectOptionsDialog {
    /// Add of the suffix grid: the typed pair, normalised, when it is new.
    pub fn add_suffix(&mut self) -> bool {
        let pair = normalize_suffix(&self.positive)
            .and_then(|p| normalize_suffix(&self.negative).map(|n| (p, n)));
        let r = pair.and_then(|(p, n)| {
            if p.eq_ignore_ascii_case(&n) {
                return Err("the positive and the negative suffix are the same".to_string());
            }
            let taken = |s: &str| {
                ["_P", "_N"].iter().any(|b| b.eq_ignore_ascii_case(s))
                    || self
                        .now
                        .suffixes
                        .iter()
                        .any(|(a, b)| a.eq_ignore_ascii_case(s) || b.eq_ignore_ascii_case(s))
            };
            if let Some(s) = [&p, &n].into_iter().find(|s| taken(s)) {
                return Err(format!("the suffix {s} is in the list already"));
            }
            Ok((p, n))
        });
        match r {
            Ok(pair) => {
                self.now.suffixes.push(pair);
                self.positive.clear();
                self.negative.clear();
                self.error = None;
                true
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }
}

impl crate::TracetiumApp {
    /// Can Project › Project Options… open? `Err` = why not (the menu item's hover text).
    pub fn project_options_available(&self) -> Result<(), &'static str> {
        match &self.project {
            None => Err("No project is open"),
            Some(p) if p.kicad.is_some() => {
                Err("A KiCad project keeps its classes in its own project file – edit them in Design › Rules")
            }
            Some(_) if self.annotate_project_text().is_none() => {
                Err("The project file cannot be read")
            }
            Some(_) => Ok(()),
        }
    }

    /// Project › Project Options….
    pub fn open_project_options(&mut self) {
        if self.project_options_available().is_err() {
            return;
        }
        let Some(text) = self.annotate_project_text() else {
            return;
        };
        let docs = self.schematic_docs();
        let now = Settings::from_text(&text, &docs);
        let project = self
            .project
            .as_ref()
            .and_then(|p| p.file.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.project_options = Some(ProjectOptionsDialog {
            project,
            original: now.clone(),
            now,
            tab: Tab::ClassGeneration,
            positive: String::new(),
            negative: String::new(),
            error: None,
            erc_selected: Vec::new(),
            erc_anchor: None,
            param_selected: Vec::new(),
            param_name: String::new(),
            param_value: String::new(),
            param_error: None,
            channel_typed: String::new(),
            channel_error: None,
        });
    }

    /// OK of the window: what changed goes into the project file. Returns the number of changed options.
    pub fn project_options_apply(&mut self, w: &ProjectOptionsDialog) -> usize {
        let changes = w.now.changes(&w.original);
        if changes.is_empty() {
            self.messages
                .push("Project Options: nothing to change".to_string());
            return 0;
        }
        let Some(file) = self.project.as_ref().map(|p| p.file.clone()) else {
            return 0;
        };
        match prj::rewrite_project_file(&file, |t| Ok(w.now.write(&w.original, t))) {
            Ok(()) => {
                if let Some(p) = &mut self.project {
                    // the options decide which nets are one: what was looked up in the compiled sheets is old
                    p.loads += 1;
                }
                // =Name special strings on the sheets resolve to the new parameter values at once
                if w.now.parameters != w.original.parameters {
                    tr_render::sheet::set_project_parameters(w.now.parameters.clone());
                }
                self.messages.push(format!(
                    "Project Options: stored in {} – {}",
                    w.project,
                    changes.join("; ")
                ));
                changes.len()
            }
            Err(e) => {
                self.messages.push(format!(
                    "[Error] Project Options: the project file was not written – {e}"
                ));
                0
            }
        }
    }

    /// The Project Options window.
    pub(crate) fn project_options_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.project_options.take() else {
            return;
        };
        if self.project.is_none() {
            return;
        }
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        // a suffix field had the keyboard when the frame began: its Enter adds the pair, it is not OK
        let typing = ui.ctx().egui_wants_keyboard_input();
        let title = format!("Project Options – {}", w.project);
        let dlg = crate::dialog_window(ui.ctx(), &title)
            .open(&mut open)
            .collapsible(false)
            .default_width(760.0)
            .default_pos(egui::pos2(140.0, 100.0))
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut w.tab, Tab::ClassGeneration, "Class Generation");
                    ui.selectable_value(&mut w.tab, Tab::Comparator, "Comparator");
                    ui.selectable_value(&mut w.tab, Tab::EcoGeneration, "ECO Generation");
                    ui.selectable_value(&mut w.tab, Tab::Options, "Options");
                    ui.selectable_value(&mut w.tab, Tab::ErrorReporting, "Error Reporting");
                    ui.selectable_value(&mut w.tab, Tab::ConnectionMatrix, "Connection Matrix");
                    ui.selectable_value(&mut w.tab, Tab::MultiChannel, "Multi-Channel");
                    ui.selectable_value(&mut w.tab, Tab::Parameters, "Parameters");
                });
                ui.separator();
                match w.tab {
                    Tab::ClassGeneration => class_generation_tab(ui, &mut w),
                    Tab::Comparator => comparator_tab(ui, &mut w),
                    Tab::EcoGeneration => eco_tab(ui, &mut w),
                    Tab::Options => options_tab(ui, &mut w, typing),
                    Tab::ConnectionMatrix => connection_matrix_tab(ui, &mut w),
                    Tab::ErrorReporting => error_reporting_tab(ui, &mut w),
                    Tab::Parameters => parameters_tab(ui, &mut w, typing),
                    Tab::MultiChannel => multi_channel_tab(ui, &mut w, typing),
                }
                ui.separator();
                let n = w.now.changes(&w.original).len();
                ui.label(match n {
                    0 => "No option changed".to_string(),
                    1 => "1 option changed – OK writes the project file".to_string(),
                    n => format!("{n} options changed – OK writes the project file"),
                });
                ui.horizontal(|ui| {
                    let tab = match w.tab {
                        Tab::ClassGeneration => "Class Generation",
                        Tab::Comparator => "Comparator",
                        Tab::EcoGeneration => "ECO Generation",
                        Tab::Options => "Options",
                        Tab::ConnectionMatrix => "Connection Matrix",
                        Tab::ErrorReporting => "Error Reporting",
                        Tab::Parameters => "Parameters",
                        Tab::MultiChannel => "Multi-Channel",
                    };
                    let defaults = !matches!(w.tab, Tab::ConnectionMatrix | Tab::Parameters);
                    if ui
                        .add_enabled(defaults, egui::Button::new("Set To Installation Defaults"))
                        .on_hover_text(format!(
                            "The options of the {tab} tab go back to the values a new project starts with; OK writes them, Cancel keeps the file as it is"
                        ))
                        .on_disabled_hover_text(if w.tab == Tab::Parameters {
                            WHY_PARAMETER_DEFAULTS
                        } else {
                            WHY_MATRIX_DEFAULTS
                        })
                        .clicked()
                    {
                        w.now.set_tab_defaults(w.tab);
                        w.error = None;
                    }
                    if ui.button("OK").clicked() {
                        ok = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
                // Enter = OK, the default button, unless a suffix field is being edited (UX baseline)
                if !typing
                    && !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    ok = true;
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if ok {
            self.project_options_apply(&w);
        } else if open && !cancel {
            self.project_options = Some(w);
        }
    }
}

/// A stored option this version does not act on: its state, not editable, with the reason on hover.
fn kept(ui: &mut egui::Ui, on: bool, text: &str, why: &str) {
    let mut v = on;
    ui.add_enabled(false, egui::Checkbox::new(&mut v, text))
        .on_disabled_hover_text(why);
}

fn class_generation_tab(ui: &mut egui::Ui, w: &mut ProjectOptionsDialog) {
    ui.strong("Automatically Generated Classes");
    ui.checkbox(&mut w.now.net_bus, "Generate Net Classes for Buses")
        .on_hover_text("One net class per named bus; its members are the nets of the bus");
    ui.checkbox(&mut w.now.net_component, "Generate Net Classes for Components")
        .on_hover_text("One net class per component, named <Designator>_Nets; its members are the nets on its pins");
    ui.add_enabled(
        w.now.net_bus,
        egui::Checkbox::new(
            &mut w.now.net_bus_sections,
            "Generate Separate Net Classes for Bus Sections",
        ),
    )
    .on_hover_text(
        "Also one net class per bus label that names a part of the bus, like A[0..1] of A[0..3]",
    )
    .on_disabled_hover_text("Switch on Generate Net Classes for Buses first");
    ui.checkbox(
        &mut w.now.net_harness,
        "Generate Net Classes for Named Signal Harnesses",
    )
    .on_hover_text("One net class per signal harness with a net label, named like the label; its members are the nets at the harness entries. Only in a design of one sheet");
    ui.add_space(6.0);
    ui.strong("Schematic Sheets");
    egui::ScrollArea::vertical()
        .id_salt("projopts_sheets")
        .max_height(260.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("projopts_sheet_grid")
                .striped(true)
                .num_columns(5)
                .show(ui, |ui| {
                    for h in [
                        "Sheet Name",
                        "Component Class",
                        "Room",
                        "Net Classes Scope",
                        "Structure Class",
                    ] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for r in w.now.sheets.iter_mut() {
                        ui.label(crate::tab_name(&r.doc)).on_hover_text(&r.doc);
                        ui.checkbox(&mut r.component_classes, "Component Classes")
                            .on_hover_text(
                                "A component class of the sheet's components, named after its sheet symbol",
                            );
                        // QUEUE Q-173: a room needs the sheet's component class
                        let can = r.component_classes;
                        ui.add_enabled(can, egui::Checkbox::new(&mut r.rooms, "Generate Rooms"))
                            .on_hover_text(
                                "Update PCB adds a room named like the sheet's component class (a 2000 × 1000 mil rectangle at the board origin – move it over the parts)",
                            )
                            .on_disabled_hover_text(
                                "Switch on Component Classes of this sheet first: the room is the place of that class",
                            );
                        ui.add_enabled(false, egui::Label::new(r.net_scope.as_str()))
                            .on_disabled_hover_text(WHY_KEPT);
                        kept(ui, r.structure, "Generate Structure", WHY_KEPT);
                        ui.end_row();
                    }
                });
        });
    let on = w.now.sheets.iter().filter(|r| r.component_classes).count();
    ui.label(format!(
        "{on} of {} sheets give a component class",
        w.now.sheets.len()
    ));
    ui.add_space(6.0);
    ui.strong("User-Defined Classes");
    ui.checkbox(&mut w.now.comp_manual, "Generate Component Classes")
        .on_hover_text("From the ClassName parameter of a part");
    kept(
        ui,
        w.now.comp_manual_rooms,
        "Generate Rooms for Component Classes",
        WHY_ROOMS,
    );
    ui.checkbox(&mut w.now.net_manual, "Generate Net Classes")
        .on_hover_text("From a Parameter Set directive with a net class name on a wire or a bus");
}

/// A mode button of a list row; its accessible name says the row ("Different Comments: Ignore Differences").
fn mode_button(ui: &mut egui::Ui, row: &str, text: &str, on: bool) -> bool {
    let r = ui.selectable_label(on, text);
    let acc = format!("{row}: {text}");
    r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, &acc));
    r.clicked()
}

/// Project Options › Comparator (QUEUE Q-104, P-sch-pcb-0112 / -0129 / -0200).
fn comparator_tab(ui: &mut egui::Ui, w: &mut ProjectOptionsDialog) {
    use tr_conn::options::{CATEGORIES, DIFF_TYPES};
    ui.label("Which differences Show Differences, Update PCB Document and Update Schematics find. An ignored type is not listed.");
    egui::ScrollArea::vertical()
        .id_salt("projopts_comparator")
        .max_height(300.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("projopts_comparator_grid")
                .striped(true)
                .num_columns(2)
                .show(ui, |ui| {
                    for (ci, cat) in CATEGORIES.iter().enumerate() {
                        ui.strong(*cat);
                        ui.end_row();
                        for (n, name, _, text) in DIFF_TYPES.iter().filter(|t| t.2 == ci) {
                            ui.label(format!("    {name}"));
                            let cur = w.now.sync.levels.diff_level(*n);
                            ui.horizontal(|ui| {
                                let mut modes =
                                    vec![(1u8, "Find Differences"), (0u8, "Ignore Differences")];
                                if *text {
                                    modes.push((2u8, "Case Sensitive"));
                                }
                                for (v, label) in modes {
                                    if mode_button(ui, name, label, cur == v) {
                                        w.now.sync.levels.diff.insert(*n, v);
                                    }
                                }
                            });
                            ui.end_row();
                        }
                    }
                });
        });
    ui.add_space(6.0);
    ui.strong("Object Matching Criteria");
    egui::Grid::new("projopts_matching_grid")
        .striped(true)
        .num_columns(5)
        .show(ui, |ui| {
            for h in [
                "Kind",
                "Min Match %",
                "Min Matched Members",
                "Use Name Matching",
                "Show Manual Matching Dialog",
            ] {
                ui.strong(h);
            }
            ui.end_row();
            for c in w.now.criteria.iter_mut().filter(|c| c.kind != "Rule") {
                ui.label(c.kind.as_str());
                ui.add(
                    egui::DragValue::new(&mut c.min_percent)
                        .range(1..=100)
                        .suffix(" %"),
                );
                ui.add(egui::DragValue::new(&mut c.min_match).range(1..=1000));
                let kind = c.kind.clone();
                ui.horizontal(|ui| {
                    if mode_button(
                        ui,
                        &format!("{kind} name matching"),
                        "After Member Matching",
                        c.use_name,
                    ) {
                        c.use_name = true;
                    }
                    if mode_button(ui, &format!("{kind} name matching"), "Never", !c.use_name) {
                        c.use_name = false;
                    }
                });
                ui.horizontal(|ui| {
                    if mode_button(
                        ui,
                        &format!("{kind} manual matching"),
                        "For Unmatched Objects",
                        c.show_match,
                    ) {
                        c.show_match = true;
                    }
                    if mode_button(
                        ui,
                        &format!("{kind} manual matching"),
                        "Never",
                        !c.show_match,
                    ) {
                        c.show_match = false;
                    }
                });
                ui.end_row();
            }
        });
    ui.weak("This version matches nets by these criteria; classes and differential pairs are matched by name (Q-054).");
    let rules = w.now.criteria.iter().any(|c| c.incl_all_rules);
    kept(
        ui,
        rules,
        "Ignore Rules Defined in the PCB Only",
        "Not supported in this version: design rules are not compared (the board's rules are never touched). The stored value is kept.",
    );
}

/// Project Options › ECO Generation (QUEUE Q-104, P-sch-pcb-0114 / P-sch-pcb-0002).
fn eco_tab(ui: &mut egui::Ui, w: &mut ProjectOptionsDialog) {
    use tr_conn::options::{diff_name, ECO_TYPES};
    ui.label("Which change orders are made. An ignored type never reaches the Engineering Change Order window; a type whose comparison is ignored is not made either.");
    egui::ScrollArea::vertical()
        .id_salt("projopts_eco")
        .max_height(300.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("projopts_eco_grid")
                .striped(true)
                .num_columns(2)
                .show(ui, |ui| {
                    for (n, name, src) in ECO_TYPES.iter() {
                        let lbl = ui.label(*name);
                        if w.now.sync.levels.diff_level(*src) == 0 {
                            lbl.on_hover_text(format!(
                                "Its comparison ({}) is ignored on the Comparator tab",
                                diff_name(*src)
                            ));
                        }
                        let cur = w.now.sync.levels.eco_level(*n);
                        ui.horizontal(|ui| {
                            if mode_button(ui, name, "Generate Change Orders", cur != 0) {
                                w.now.sync.levels.eco.insert(*n, 1);
                            }
                            if mode_button(ui, name, "Ignore Differences", cur == 0) {
                                w.now.sync.levels.eco.insert(*n, 0);
                            }
                        });
                        ui.end_row();
                    }
                });
        });
    ui.add_space(6.0);
    ui.checkbox(
        &mut w.now.sync.push_to_annotation,
        "Push Component Designator Changes to Annotation File",
    )
    .on_hover_text("Update Schematics stores the designator of a component of a repeated sheet in the project's annotation file (<project>.tr-annotation – our own file; the reference tool's .Annotation format is unknown)");
}

fn net_scope_row(ui: &mut egui::Ui, s: &mut Settings) {
    let now = tr_conn::Scope::of_stored(&s.identifier_scope);
    ui.horizontal(|ui| {
        ui.strong("Net Identifier Scope");
        let shown = match now {
            Some(n) => net_scope_text(n).0.to_string(),
            None => format!("Not known (stored value {})", s.identifier_scope),
        };
        egui::ComboBox::from_id_salt("projopts_net_scope")
            .selected_text(shown)
            .width(260.0)
            .show_ui(ui, |ui| {
                for n in tr_conn::Scope::ALL {
                    let (name, what) = net_scope_text(n);
                    if ui
                        .selectable_label(now == Some(n), name)
                        .on_hover_text(what)
                        .clicked()
                        && now != Some(n)
                    {
                        s.identifier_scope = n.stored().to_string();
                    }
                }
            });
    });
    ui.label(match now {
        Some(tr_conn::Scope::StrictHierarchical) => {
            format!("{}.", net_scope_text(tr_conn::Scope::StrictHierarchical).1)
        }
        Some(n) => format!("{}. Power ports connect on all sheets.", net_scope_text(n).1),
        None => "The stored value names no scope; the project compiles as Hierarchical. The value stays in the file until you choose a scope.".to_string(),
    });
}

fn options_tab(ui: &mut egui::Ui, w: &mut ProjectOptionsDialog, typing: bool) {
    net_scope_row(ui, &mut w.now);
    ui.checkbox(&mut w.now.port_names, PORT_NAMES)
        .on_hover_text("A net without a net label or power port is named after its port. Off: after one of its pins, like NetR1_1. The connections stay the same");
    ui.checkbox(&mut w.now.entry_names, ENTRY_NAMES)
        .on_hover_text("In Flat and Global scope a wire between sheet entries that reaches no pin is named after an entry. A net with a pin never is");
    ui.checkbox(&mut w.now.power_names_first, POWER_FIRST)
        .on_hover_text("A net with a power port and a net label is named after the power port. Off: after the net label");
    ui.checkbox(&mut w.now.higher_level_first, HIGHER_FIRST)
        .on_hover_text("Of several names of one kind the one of the highest sheet names the net. Off: the first in the alphabet, as always in Flat and Global scope");
    ui.checkbox(&mut w.now.sheet_numbers, SHEET_NUMBERS)
        .on_hover_text("A net named by a net label gets the sheet parameter SheetNumber, like LOC_2. Not in channels, not for bus elements, not with a power port or with a port on the same sheet");
    ui.checkbox(&mut w.now.single_pin_nets, SINGLE_PIN)
        .on_hover_text("Every pin has a net on the board, also one that is not connected, like NetR1_1. Off: a pin alone on its net has one only with a net label, power port, Off Sheet Connector or a port that no sheet entry joins");
    ui.add_space(6.0);
    ui.strong("Allow Pin-Swapping Using These Methods");
    ui.checkbox(
        &mut w.now.sync.pin_swap_by_label,
        "Adding / Removing Net-Labels",
    )
    .on_hover_text("Update Schematics exchanges the texts of the two net labels that alone name the nets of two pins swapped on the board (pin, wires and one label – no other pin); used when Changing Schematic Pins is off");
    ui.checkbox(&mut w.now.sync.pin_swap_by_pin, "Changing Schematic Pins")
        .on_hover_text("Update Schematics swaps the designators of two pins (or the parts of a multi-part component) swapped on the board");
    ui.add_space(6.0);
    ui.strong("Diff Pairs");
    ui.label(
        "Net name endings that make two nets the halves of a differential pair (with a Differential Pair directive on both).",
    );
    let mut remove = None;
    egui::Grid::new("projopts_suffix_grid")
        .striped(true)
        .num_columns(3)
        .show(ui, |ui| {
            ui.strong("Positive");
            ui.strong("Negative");
            ui.label("");
            ui.end_row();
            ui.label("_P");
            ui.label("_N");
            ui.weak("built in");
            ui.end_row();
            for (i, (p, n)) in w.now.suffixes.iter().enumerate() {
                ui.label(p.as_str());
                ui.label(n.as_str());
                if ui
                    .small_button("Remove")
                    .on_hover_text(format!("Remove the pair {p} / {n}"))
                    .clicked()
                {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
    if let Some(i) = remove {
        w.now.suffixes.remove(i);
        w.error = None;
    }
    let mut add = false;
    ui.horizontal(|ui| {
        ui.label("Positive Suffix");
        let a = ui.add(
            egui::TextEdit::singleline(&mut w.positive)
                .id(egui::Id::new("projopts_suffix_pos"))
                .desired_width(80.0),
        );
        ui.label("Negative Suffix");
        let b = ui.add(
            egui::TextEdit::singleline(&mut w.negative)
                .id(egui::Id::new("projopts_suffix_neg"))
                .desired_width(80.0),
        );
        if ui
            .button("Add Suffix Pair")
            .on_hover_text(
                "A suffix starts with an underscore (added when missing) and holds no blank",
            )
            .clicked()
        {
            add = true;
        }
        // Enter in one of the two fields adds the pair
        if typing
            && (a.lost_focus() || b.lost_focus())
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && !w.positive.trim().is_empty()
            && !w.negative.trim().is_empty()
        {
            add = true;
        }
    });
    if add {
        w.add_suffix();
    }
    if let Some(e) = &w.error {
        ui.colored_label(ui.visuals().warn_fg_color, format!("Not added: {e}"));
    }
}

/// Brand-first semantic style `(fill, stroke, fg)` of a Connection Matrix level (`N` / `W` / `E` / `F`);
/// uses only [`crate::theme::Palette`] tokens and draws the letter with [`crate::theme::Palette::readable_fg`]
/// so the level is distinct in both Dark and Light themes without relying on colour alone.
pub(crate) fn matrix_cell_style(
    p: &crate::theme::Palette,
    v: u8,
) -> (egui::Color32, egui::Stroke, egui::Color32) {
    match v {
        b'W' => (p.bg2, egui::Stroke::new(2.0, p.wrn), p.readable_fg(p.bg2)),
        b'E' => (p.bg2, egui::Stroke::new(2.0, p.err), p.readable_fg(p.bg2)),
        b'F' => (p.err, egui::Stroke::NONE, p.readable_fg(p.err)),
        _ => (p.ok, egui::Stroke::NONE, p.readable_fg(p.ok)),
    }
}

fn matrix_cell_button(p: &crate::theme::Palette, v: u8) -> egui::Button<'static> {
    let (fill, stroke, fg) = matrix_cell_style(p, v);
    let text = egui::RichText::new((v as char).to_string())
        .color(fg)
        .monospace();
    egui::Button::new(text)
        .fill(fill)
        .stroke(stroke)
        .min_size(egui::vec2(26.0, 18.0))
}

fn matrix_legend_chip(ui: &mut egui::Ui, p: &crate::theme::Palette, v: u8) -> egui::Response {
    let (fill, stroke, fg) = matrix_cell_style(p, v);
    egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .inner_margin(3.0)
        .show(ui, |ui| {
            ui.add_sized(
                egui::vec2(20.0, 12.0),
                egui::Label::new(
                    egui::RichText::new((v as char).to_string())
                        .color(fg)
                        .monospace(),
                )
                .selectable(false)
                .sense(egui::Sense::hover()),
            )
        })
        .inner
}

/// The All … buttons (and the same items of a cell's right-click menu); true when one was pressed.
fn matrix_all_buttons(ui: &mut egui::Ui, w: &mut ProjectOptionsDialog) -> bool {
    for (v, name) in [
        (b'N', "All Off"),
        (b'W', "All Warning"),
        (b'E', "All Error"),
        (b'F', "All Fatal"),
    ] {
        if ui
            .button(name)
            .on_hover_text(format!(
                "Every cell of the matrix becomes {}",
                matrix_level_name(v)
            ))
            .clicked()
        {
            w.now.set_matrix_all(v);
            return true;
        }
    }
    false
}

/// Project Options › Connection Matrix (QUEUE Q-171, P-schematic-0339).
fn connection_matrix_tab(ui: &mut egui::Ui, w: &mut ProjectOptionsDialog) {
    let pal = crate::theme::palette(ui.ctx());
    ui.label("How Compile reports two connected pins, ports or sheet entries of these types (Nets with possible connection problems). A click on a cell: No Report → Warning → Error → Fatal Error; the mirrored cell changes with it.");
    if w.now.matrix.is_none() {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "This project has no connection matrix – the check does not run. Setting a cell stores a full matrix (every other cell No Report).",
        );
    }
    egui::ScrollArea::both()
        .id_salt("projopts_matrix_scroll")
        .max_height(440.0)
        .show(ui, |ui| {
            egui::Grid::new("projopts_matrix_grid")
                .spacing(egui::vec2(2.0, 2.0))
                .num_columns(18)
                .show(ui, |ui| {
                    ui.label("");
                    for (i, s) in MATRIX_SHORT.iter().enumerate() {
                        ui.label(*s).on_hover_text(MATRIX_NAMES[i]);
                    }
                    ui.end_row();
                    for (a, row) in MATRIX_NAMES.iter().enumerate() {
                        ui.label(*row);
                        for (b, col) in MATRIX_NAMES.iter().enumerate() {
                            let v = w.now.matrix_cell(a, b);
                            let name = matrix_level_name(v);
                            let r = ui
                                .add(matrix_cell_button(&pal, v))
                                .on_hover_text(format!("{row} connected to {col}: {name}"));
                            let acc = format!("{row} / {col}: {name}");
                            r.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &acc)
                            });
                            if r.clicked() {
                                w.now.cycle_matrix_cell(a, b);
                            }
                            r.context_menu(|ui| {
                                if matrix_all_buttons(ui, w) {
                                    ui.close();
                                }
                            });
                        }
                        ui.end_row();
                    }
                });
        });
    ui.horizontal(|ui| {
        matrix_all_buttons(ui, w);
    });
    ui.horizontal(|ui| {
        for (v, name) in MATRIX_LEVELS {
            matrix_legend_chip(ui, &pal, v);
            ui.label(name);
        }
    });
}

impl ProjectOptionsDialog {
    /// A click on the name of Error Reporting row `i` (in [`tr_conn::erc::ERC_TYPES`] order): select it alone, Ctrl
    /// toggles it, Shift selects the range from the last clicked row.
    pub fn erc_click(&mut self, i: usize, ctrl: bool, shift: bool) {
        let types = &tr_conn::erc::ERC_TYPES;
        let Some(t) = types.get(i) else {
            return;
        };
        if shift {
            let a = self.erc_anchor.unwrap_or(i);
            let (lo, hi) = (a.min(i), a.max(i));
            self.erc_selected = types[lo..=hi].iter().map(|t| t.kind).collect();
            return;
        }
        if ctrl {
            if let Some(p) = self.erc_selected.iter().position(|k| *k == t.kind) {
                self.erc_selected.remove(p);
            } else {
                self.erc_selected.push(t.kind);
            }
        } else {
            self.erc_selected = vec![t.kind];
        }
        self.erc_anchor = Some(i);
    }
}

/// The right-click menu of the Error Reporting list: All … / Selected … / Default; true when an item was used.
fn erc_menu(ui: &mut egui::Ui, w: &mut ProjectOptionsDialog) -> bool {
    let all: Vec<u32> = w.now.erc.keys().copied().collect();
    let sel = w.erc_selected.clone();
    let mut used = false;
    for (v, name) in [
        (0u8, "All Off"),
        (1, "All Warning"),
        (2, "All Error"),
        (3, "All Fatal"),
    ] {
        if ui.button(name).clicked() {
            w.now.set_erc_levels(&all, v);
            used = true;
        }
    }
    ui.separator();
    for (v, name) in [
        (0u8, "Selected Off"),
        (1, "Selected To Warning"),
        (2, "Selected To Error"),
        (3, "Selected To Fatal"),
    ] {
        if ui
            .add_enabled(!sel.is_empty(), egui::Button::new(name))
            .on_disabled_hover_text("No row is selected – click a violation type first")
            .clicked()
        {
            w.now.set_erc_levels(&sel, v);
            used = true;
        }
    }
    ui.separator();
    if ui
        .add_enabled(!sel.is_empty(), egui::Button::new("Default"))
        .on_hover_text(
            "The selected rows take the level the check uses when the project stores none",
        )
        .on_disabled_hover_text("No row is selected – click a violation type first")
        .clicked()
    {
        w.now.set_erc_default(&sel);
        used = true;
    }
    used
}

/// Project Options › Error Reporting (QUEUE Q-171, P-schematic-0107 / -0339).
fn error_reporting_tab(ui: &mut egui::Ui, w: &mut ProjectOptionsDialog) {
    use tr_conn::erc::ERC_TYPES;
    ui.label("How Compile reports each violation type it checks. A click on a name selects it (Ctrl adds, Shift selects a range); right-click for All / Selected / Default.");
    let mut click: Option<(usize, bool, bool)> = None;
    egui::ScrollArea::vertical()
        .id_salt("projopts_erc")
        .max_height(320.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("projopts_erc_grid")
                .striped(true)
                .num_columns(2)
                .show(ui, |ui| {
                    ui.strong("Violation Type Description");
                    ui.strong("Report Mode");
                    ui.end_row();
                    let mut group = "";
                    for (i, t) in ERC_TYPES.iter().enumerate() {
                        if t.group != group {
                            group = t.group;
                            ui.strong(format!("Violations Associated with {group}"));
                            ui.end_row();
                        }
                        let on = w.erc_selected.contains(&t.kind);
                        let mut r = ui.selectable_label(on, format!("    {}", t.name));
                        if t.matrix {
                            r = r.on_hover_text("The level of each finding comes from the Connection Matrix tab; No Report here switches the check off");
                        }
                        let acc = t.name.to_string();
                        r.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                true,
                                on,
                                &acc,
                            )
                        });
                        if r.clicked() {
                            let m = ui.input(|i| i.modifiers);
                            click = Some((i, m.command, m.shift));
                        }
                        r.context_menu(|ui| {
                            if erc_menu(ui, w) {
                                ui.close();
                            }
                        });
                        let cur = w.now.erc_level(t.kind);
                        ui.horizontal(|ui| {
                            for (v, name) in ERC_LEVELS.iter().enumerate() {
                                if mode_button(ui, t.name, name, cur == v as u8) {
                                    w.now.set_erc_levels(&[t.kind], v as u8);
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
        });
    if let Some((i, ctrl, shift)) = click {
        w.erc_click(i, ctrl, shift);
    }
    let n = w.erc_selected.len();
    ui.horizontal(|ui| {
        ui.label(match n {
            0 => "No row selected".to_string(),
            1 => "1 row selected".to_string(),
            n => format!("{n} rows selected"),
        });
        ui.menu_button("Report Mode of…", |ui| {
            if erc_menu(ui, w) {
                ui.close();
            }
        });
    });
    ui.weak("The reference lists more violation types (buses, components, documents, harnesses, parameters and further net checks); this version does not check them yet, so they are not listed and their stored levels are kept.");
}

impl ProjectOptionsDialog {
    /// Add of the Parameters tab: the two fields as a new parameter (selected), when its name is free.
    pub fn add_parameter(&mut self) -> bool {
        let name = self.param_name.trim().to_string();
        let problem = parameter_name_problem(&self.now.parameters, &name, None).or_else(|| {
            (self.param_value.chars().count() > PARAMETER_MAX)
                .then(|| format!("a value has at most {PARAMETER_MAX} characters"))
        });
        if let Some(e) = problem {
            self.param_error = Some(e);
            return false;
        }
        self.now
            .parameters
            .push((name, self.param_value.trim_end().to_string()));
        self.param_selected = vec![self.now.parameters.len() - 1];
        self.param_name.clear();
        self.param_value.clear();
        self.param_error = None;
        true
    }

    /// Remove of the Parameters tab: the selected rows go.
    pub fn remove_parameters(&mut self) -> usize {
        let mut sel = self.param_selected.clone();
        sel.sort_unstable();
        sel.dedup();
        sel.retain(|i| *i < self.now.parameters.len());
        for i in sel.iter().rev() {
            self.now.parameters.remove(*i);
        }
        self.param_selected.clear();
        sel.len()
    }

    /// A click on row `i` of the parameter grid: select it alone, Ctrl toggles it, Shift selects the range from the
    /// first selected row.
    pub fn param_click(&mut self, i: usize, ctrl: bool, shift: bool) {
        if shift {
            let a = self.param_selected.first().copied().unwrap_or(i);
            let (lo, hi) = (a.min(i), a.max(i));
            self.param_selected = (lo..=hi).collect();
            if a > i {
                self.param_selected.reverse();
            }
        } else if ctrl {
            match self.param_selected.iter().position(|r| *r == i) {
                Some(p) => {
                    self.param_selected.remove(p);
                }
                None => self.param_selected.push(i),
            }
        } else {
            self.param_selected = vec![i];
        }
    }
}

/// Project Options › Parameters (QUEUE Q-171, P-schematic-0342).
fn parameters_tab(ui: &mut egui::Ui, w: &mut ProjectOptionsDialog, typing: bool) {
    ui.label("Project parameters: =Name on a sheet and .Name on a board show the value. A sheet parameter of the same name wins on its sheet.");
    let mut click: Option<(usize, bool, bool)> = None;
    let mut remove = false;
    let mut copy = false;
    egui::ScrollArea::vertical()
        .id_salt("projopts_params")
        .max_height(300.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("projopts_param_grid")
                .striped(true)
                .num_columns(2)
                .show(ui, |ui| {
                    ui.strong("Name");
                    ui.strong("Value");
                    ui.end_row();
                    for (i, (name, value)) in w.now.parameters.iter_mut().enumerate() {
                        let on = w.param_selected.contains(&i);
                        let r = ui
                            .selectable_label(on, name.as_str())
                            .on_hover_text("Click selects (Ctrl adds, Shift a range). To rename: Remove, then Add with the new name");
                        let acc = format!("Parameter {name}");
                        r.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                true,
                                on,
                                &acc,
                            )
                        });
                        if r.clicked() {
                            let m = ui.input(|i| i.modifiers);
                            click = Some((i, m.command, m.shift));
                        }
                        r.context_menu(|ui| {
                            if ui.button("Remove").clicked() {
                                click.get_or_insert((i, false, false));
                                remove = true;
                                ui.close();
                            }
                            if ui.button("Copy").clicked() {
                                click.get_or_insert((i, false, false));
                                copy = true;
                                ui.close();
                            }
                        });
                        ui.add(
                            egui::TextEdit::singleline(value)
                                .char_limit(PARAMETER_MAX)
                                .desired_width(320.0)
                                .id(egui::Id::new(("projopts_param_value", i))),
                        )
                        .on_hover_text(format!("Value of {name}"));
                        ui.end_row();
                    }
                });
        });
    if let Some((i, ctrl, shift)) = click {
        // a menu item acts on its own row when that row was not selected
        if !(remove || copy) || !w.param_selected.contains(&i) {
            w.param_click(i, ctrl, shift);
        }
    }
    if w.now.parameters.is_empty() {
        ui.weak("The project has no parameters.");
    }
    let sel = w.param_selected.len();
    ui.horizontal(|ui| {
        if ui
            .add_enabled(sel > 0, egui::Button::new("Remove"))
            .on_hover_text("Remove the selected parameters")
            .on_disabled_hover_text("No parameter is selected")
            .clicked()
        {
            remove = true;
        }
        if ui
            .add_enabled(sel > 0, egui::Button::new("Copy"))
            .on_hover_text("Copy the selected parameters as Name<Tab>Value lines (Ctrl+V pastes such lines here)")
            .on_disabled_hover_text("No parameter is selected")
            .clicked()
        {
            copy = true;
        }
        if ui
            .add_enabled(
                w.now.parameters != w.original.parameters,
                egui::Button::new("Refresh"),
            )
            .on_hover_text("Back to the parameters stored in the project file")
            .on_disabled_hover_text("The parameters are as stored in the project file")
            .clicked()
        {
            w.now.parameters = w.original.parameters.clone();
            w.param_selected.clear();
            w.param_error = None;
        }
        ui.label(match sel {
            0 => "No parameter selected".to_string(),
            1 => "1 parameter selected".to_string(),
            n => format!("{n} parameters selected"),
        });
    });
    if copy {
        let mut rows = w.param_selected.clone();
        rows.sort_unstable();
        ui.ctx().copy_text(w.now.copy_parameters(&rows));
    }
    if remove {
        w.remove_parameters();
        w.param_error = None;
    }
    let mut add = false;
    ui.horizontal(|ui| {
        ui.label("New Name");
        let a = ui.add(
            egui::TextEdit::singleline(&mut w.param_name)
                .char_limit(PARAMETER_MAX)
                .id(egui::Id::new("projopts_param_name"))
                .desired_width(140.0),
        );
        ui.label("New Value");
        let b = ui.add(
            egui::TextEdit::singleline(&mut w.param_value)
                .char_limit(PARAMETER_MAX)
                .id(egui::Id::new("projopts_param_new_value"))
                .desired_width(200.0),
        );
        if ui
            .button("Add")
            .on_hover_text("Add a parameter with this name and value (a name the project has already is refused)")
            .clicked()
        {
            add = true;
        }
        // Enter in one of the two fields adds the parameter
        if typing
            && (a.lost_focus() || b.lost_focus())
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && !w.param_name.trim().is_empty()
        {
            add = true;
        }
    });
    if add {
        w.add_parameter();
    }
    // Ctrl+V while no field has the keyboard: Name<Tab>Value lines
    if !typing && !ui.ctx().egui_wants_keyboard_input() {
        let pasted: Option<String> = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(t) => Some(t.clone()),
                _ => None,
            })
        });
        if let Some(t) = pasted {
            match w.now.paste_parameters(&t) {
                Ok(_) => w.param_error = None,
                Err(e) => w.param_error = Some(format!("Not pasted: {e}")),
            }
        }
    }
    if let Some(e) = &w.param_error {
        ui.colored_label(ui.visuals().warn_fg_color, e);
    }
}

impl ProjectOptionsDialog {
    /// Use of the typed Designator Format (button or Enter): taken when Compile can fill it.
    pub fn take_channel_format(&mut self) -> bool {
        match channel_format_problem(&self.channel_typed) {
            Some(e) => {
                self.channel_error = Some(e);
                false
            }
            None => {
                self.now.channel_format = self.channel_typed.trim().to_string();
                self.channel_error = None;
                true
            }
        }
    }
}

/// Project Options › Multi-Channel (QUEUE Q-171).
fn multi_channel_tab(ui: &mut egui::Ui, w: &mut ProjectOptionsDialog, typing: bool) {
    ui.strong("Designator Format");
    ui.label("How Compile names the components of a sheet placed by several sheet symbols (one channel per symbol).");
    for p in CHANNEL_PRESETS {
        let why = channel_format_problem(p);
        let on = w.now.channel_format == p;
        let r = ui.add_enabled(why.is_none(), egui::Button::selectable(on, p));
        let r = match &why {
            Some(e) => r.on_disabled_hover_text(format!("Not supported in this version: {e}")),
            None => r.on_hover_text(channel_preview(p)),
        };
        if r.clicked() {
            w.now.channel_format = p.to_string();
            w.channel_error = None;
        }
    }
    if !CHANNEL_PRESETS.contains(&w.now.channel_format.as_str()) {
        ui.label(format!("Stored format: {}", w.now.channel_format));
    }
    let mut take = false;
    ui.horizontal(|ui| {
        ui.label("Custom Format");
        let r = ui.add(
            egui::TextEdit::singleline(&mut w.channel_typed)
                .id(egui::Id::new("projopts_channel_custom"))
                .desired_width(260.0),
        );
        if ui
            .button("Use Custom Format")
            .on_hover_text(format!(
                "Keywords: {} – any other text stays as typed",
                CHANNEL_KEYWORDS.join(", ")
            ))
            .clicked()
        {
            take = true;
        }
        if typing && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            take = true;
        }
    });
    if take {
        w.take_channel_format();
    }
    if let Some(e) = &w.channel_error {
        ui.colored_label(ui.visuals().warn_fg_color, format!("Not taken: {e}"));
    }
    ui.label(format!(
        "Preview: {}",
        channel_preview(&w.now.channel_format)
    ));
    ui.add_space(6.0);
    ui.strong("Rooms");
    let style = w
        .now
        .channel_style
        .clone()
        .unwrap_or_else(|| "not stored".into());
    let sep = w
        .now
        .channel_separator
        .clone()
        .unwrap_or_else(|| "not stored".into());
    ui.add_enabled(
        false,
        egui::Label::new(format!("Room Naming Style: stored value {style}")),
    )
    .on_disabled_hover_text(WHY_CHANNEL_ROOMS);
    ui.add_enabled(
        false,
        egui::Label::new(format!("Level Separator for Paths: {sep}")),
    )
    .on_disabled_hover_text(WHY_CHANNEL_ROOMS);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRJ: &str = "[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\nClassGenCCAutoEnabled=1\r\nClassGenCCAutoRoomEnabled=0\r\nClassGenNCAutoScope=None\r\nGenerateClassCluster=0\r\n\r\n[Document2]\r\nDocumentPath=Sub\\Child.SchDoc\r\n\r\n[Document3]\r\nDocumentPath=Demo.PcbDoc\r\n\r\n[Parameter1]\r\nName=Rev\r\nValue=B\r\n\r\n[PrjClassGen]\r\nCompClassManualEnabled=0\r\nCompClassManualRoomEnabled=0\r\nNetClassAutoBusEnabled=1\r\nNetClassAutoCompEnabled=0\r\nNetClassAutoNamedHarnessEnabled=0\r\nNetClassManualEnabled=1\r\nNetClassSeparateForBusSections=0\r\n";

    fn docs() -> Vec<String> {
        vec!["Top.SchDoc".to_string(), "Sub\\Child.SchDoc".to_string()]
    }

    #[test]
    fn options_are_read_with_their_defaults() {
        let s = Settings::from_text(PRJ, &docs());
        assert_eq!(s.sheets.len(), 2);
        assert!(s.sheets[0].component_classes && s.sheets[1].component_classes);
        assert_eq!(s.sheets[0].net_scope, "None");
        assert!(!s.comp_manual && s.net_manual && s.net_bus);
        assert!(s.suffixes.is_empty());
        // a project file without any of the keys: everything this version generates is on
        let s = Settings::from_text("[Design]\nVersion=1.0\n", &docs());
        assert!(s.comp_manual && s.net_manual && s.net_bus && s.sheets[1].component_classes);
    }

    /// QUEUE Q-173: Generate Rooms of a sheet is written in place (`ClassGenCCAutoRoomEnabled`, key order kept) and
    /// read back; a sheet without the key gets it.
    #[test]
    fn generate_rooms_of_a_sheet_is_written_and_read_back() {
        let was = Settings::from_text(PRJ, &docs());
        assert!(!was.sheets[0].rooms && !was.sheets[1].rooms);
        let mut now = was.clone();
        now.sheets[0].rooms = true;
        now.sheets[1].rooms = true;
        let t = now.write(&was, PRJ);
        assert!(t.contains("[Document1]\r\nDocumentPath=Top.SchDoc\r\nClassGenCCAutoEnabled=1\r\nClassGenCCAutoRoomEnabled=1\r\nClassGenNCAutoScope=None\r\n"), "{t}");
        assert!(
            t.contains(
                "[Document2]\r\nDocumentPath=Sub\\Child.SchDoc\r\nClassGenCCAutoRoomEnabled=1\r\n"
            ),
            "{t}"
        );
        assert_eq!(Settings::from_text(&t, &docs()), now);
    }

    #[test]
    fn only_what_changed_is_written_and_read_back() {
        let was = Settings::from_text(PRJ, &docs());
        assert_eq!(was.write(&was, PRJ), PRJ, "no change: the same text");
        let mut now = was.clone();
        now.comp_manual = true;
        now.net_bus = false;
        now.sheets[1].component_classes = false;
        now.suffixes.push(("_H".into(), "_L".into()));
        let t = now.write(&was, PRJ);
        assert!(t.contains("[PrjClassGen]\r\nCompClassManualEnabled=1\r\nCompClassManualRoomEnabled=0\r\nNetClassAutoBusEnabled=0\r\n"), "{t}");
        assert!(t.contains("[Document2]\r\nDocumentPath=Sub\\Child.SchDoc\r\nClassGenCCAutoEnabled=0\r\n\r\n[Document3]"), "{t}");
        assert!(t.contains("Value=B\r\n\r\n[DiffPairSuffix1]\r\nPositive=_H\r\nNegative=_L\r\n\r\n[PrjClassGen]"), "{t}");
        // the first sheet's section is untouched
        assert!(t.contains("[Document1]\r\nDocumentPath=Top.SchDoc\r\nClassGenCCAutoEnabled=1\r\nClassGenCCAutoRoomEnabled=0\r\n"));
        assert_eq!(Settings::from_text(&t, &docs()), now);
        assert_eq!(
            now.changes(&was),
            [
                "Generate Net Classes for Buses off",
                "Generate Component Classes on",
                "Component Classes of Child.SchDoc off",
                "differential pair suffixes _H / _L",
            ]
        );
        // and back: the text is the first one again
        assert_eq!(was.write(&now, &t), {
            // the key written into [Document2] stays, with the value of the default
            PRJ.replace(
                "DocumentPath=Sub\\Child.SchDoc\r\n",
                "DocumentPath=Sub\\Child.SchDoc\r\nClassGenCCAutoEnabled=1\r\n",
            )
        });
    }

    #[test]
    fn a_suffix_gets_its_underscore_and_must_be_new_and_plain() {
        assert_eq!(normalize_suffix(" H ").unwrap(), "_H");
        assert_eq!(normalize_suffix("_pos").unwrap(), "_pos");
        assert!(normalize_suffix("").is_err());
        assert!(normalize_suffix("_").is_err());
        assert!(normalize_suffix("a b").is_err());
        assert!(normalize_suffix("_a_b").is_err());
        let s = Settings::from_text(PRJ, &docs());
        let mut w = ProjectOptionsDialog {
            project: "Demo.PrjPcb".into(),
            original: s.clone(),
            now: s,
            tab: Tab::Options,
            positive: "H".into(),
            negative: "L".into(),
            error: None,
            erc_selected: Vec::new(),
            erc_anchor: None,
            param_selected: Vec::new(),
            param_name: String::new(),
            param_value: String::new(),
            param_error: None,
            channel_typed: String::new(),
            channel_error: None,
        };
        assert!(w.add_suffix());
        assert_eq!(w.now.suffixes, [("_H".to_string(), "_L".to_string())]);
        assert!(w.positive.is_empty() && w.negative.is_empty());
        for (p, n, why) in [
            ("X", "x", "the same"),
            ("p", "M", "in the list already"),
            ("Q", "_h", "in the list already"),
            ("", "M", "empty"),
        ] {
            w.positive = p.into();
            w.negative = n.into();
            assert!(!w.add_suffix());
            assert!(w.error.as_deref().unwrap().contains(why), "{:?}", w.error);
        }
        assert_eq!(w.now.suffixes.len(), 1);
    }

    #[test]
    fn types_and_levels_the_program_does_not_know_stay_in_the_file() {
        let prj = PRJ.to_string()
            + "[Difference Levels]\r\nType1=0\r\nType16=7\r\nType95=0\r\n[Modification Levels]\r\nType171=3\r\n";
        let was = Settings::from_text(&prj, &docs());
        assert_eq!(was.write(&was, &prj), prj);
        // Different Footprints and Add Components switched off: two new lines, the others as they were
        let mut now = was.clone();
        now.sync.levels.diff.insert(15, 0);
        now.sync.levels.eco.insert(14, 0);
        let t = now.write(&was, &prj);
        for l in [
            "Type1=0",
            "Type16=7",
            "Type95=0",
            "Type171=3",
            "Type15=0",
            "Type14=0",
        ] {
            assert_eq!(t.lines().filter(|x| *x == l).count(), 1, "{l}: {t}");
        }
        assert_eq!(t.lines().count(), prj.lines().count() + 2);
    }

    #[test]
    fn set_to_installation_defaults_resets_only_its_own_tab_and_writes_on_ok() {
        // the project: user-defined component classes off, one sheet without component classes, a custom pair
        // suffix, one comparison ignored, one change order ignored, pin swapping by labels off
        let prj = PRJ.replace(
            "ClassGenCCAutoEnabled=1",
            "ClassGenCCAutoEnabled=0",
        ) + "[DiffPairSuffix1]\r\nPositive=_H\r\nNegative=_L\r\n[Difference Levels]\r\nType2=0\r\n\
             [Modification Levels]\r\nType14=0\r\n";
        let prj = prj.replace(
            "[Design]\r\nVersion=1.0\r\n",
            "[Design]\r\nVersion=1.0\r\nPinSwapBy_Netlabel=0\r\n",
        );
        let was = Settings::from_text(&prj, &docs());
        assert!(!was.comp_manual && !was.sheets[0].component_classes);
        assert_eq!(was.suffixes.len(), 1);
        assert_eq!(was.sync.levels.diff_level(2), 0);
        assert_eq!(was.sync.levels.eco_level(14), 0);
        assert!(!was.sync.pin_swap_by_label);
        // Class Generation: only its own options
        let mut now = was.clone();
        now.set_tab_defaults(Tab::ClassGeneration);
        assert!(now.comp_manual && now.net_bus && now.net_manual && !now.net_component);
        assert!(now.sheets.iter().all(|r| r.component_classes));
        assert_eq!(now.suffixes, was.suffixes);
        assert_eq!(now.sync, was.sync);
        let t = now.write(&was, &prj);
        assert!(t.contains("CompClassManualEnabled=1"), "{t}");
        assert!(
            t.contains("DocumentPath=Top.SchDoc\r\nClassGenCCAutoEnabled=1"),
            "{t}"
        );
        assert!(t.contains("[DiffPairSuffix1]"), "{t}");
        // Comparator: every comparison found again, nothing else
        let mut now = was.clone();
        now.set_tab_defaults(Tab::Comparator);
        assert_eq!(now.sync.levels.diff_level(2), 1);
        assert_eq!(now.sync.levels.eco_level(14), 0);
        assert_eq!(now.comp_manual, was.comp_manual);
        assert_eq!(now.changes(&was).len(), 1, "{:?}", now.changes(&was));
        // ECO Generation: every change order made again
        let mut now = was.clone();
        now.set_tab_defaults(Tab::EcoGeneration);
        assert_eq!(now.sync.levels.eco_level(14), 1);
        assert_eq!(now.sync.levels.diff_level(2), 0);
        // Options: pin swapping on, no custom suffixes
        let mut now = was.clone();
        now.set_tab_defaults(Tab::Options);
        assert!(now.sync.pin_swap_by_label && now.suffixes.is_empty());
        let t = now.write(&was, &prj);
        assert!(
            !t.contains("[DiffPairSuffix1]") && t.contains("PinSwapBy_Netlabel=1"),
            "{t}"
        );
        // a tab already at its defaults changes nothing
        let fresh = Settings::from_text("[Design]\r\nVersion=1.0\r\n", &docs());
        let mut again = fresh.clone();
        for tab in [
            Tab::ClassGeneration,
            Tab::Comparator,
            Tab::EcoGeneration,
            Tab::Options,
            Tab::ErrorReporting,
        ] {
            again.set_tab_defaults(tab);
        }
        assert!(
            again.changes(&fresh).is_empty(),
            "{:?}",
            again.changes(&fresh)
        );
    }

    #[test]
    fn net_classes_for_components_switch_in_place() {
        let was = Settings::from_text(PRJ, &docs());
        assert!(!was.net_component);
        let mut now = was.clone();
        now.net_component = true;
        let t = now.write(&was, PRJ);
        assert_eq!(
            t,
            PRJ.replace("NetClassAutoCompEnabled=0", "NetClassAutoCompEnabled=1")
        );
        assert_eq!(
            now.changes(&was),
            ["Generate Net Classes for Components on"]
        );
        assert!(Settings::from_text(&t, &docs()).net_component);
    }

    #[test]
    fn connection_matrix_cells_cycle_mirror_and_write_the_whole_matrix() {
        // a project without a matrix: every cell reads No Report, nothing is written while nothing changes
        let prj = "[Design]\r\nVersion=1.0\r\n";
        let was = Settings::from_text(prj, &docs());
        assert!(was.matrix.is_none());
        assert_eq!(was.matrix_cell(2, 2), b'N');
        // a click on Output Pin / Output Pin twice: Warning, then Error; the matrix appears with every other cell N
        let mut now = was.clone();
        now.cycle_matrix_cell(2, 2);
        assert_eq!(now.matrix_cell(2, 2), b'W');
        now.cycle_matrix_cell(2, 2);
        assert_eq!(now.matrix_cell(2, 2), b'E');
        assert_eq!(
            now.changes(&was),
            vec!["Connection Matrix Output Pin – Output Pin Error".to_string()]
        );
        // an off-diagonal cell changes its mirror too (stored matrices are symmetric)
        now.set_matrix_cell(0, 9, b'F');
        assert_eq!(now.matrix_cell(9, 0), b'F');
        assert_eq!(now.changes(&was).len(), 2);
        let t = now.write(&was, prj);
        assert!(
            t.contains("[ERC Connection Matrix]\r\nL1=NNNNNNNNNFNNNNNNN\r\nL2=NNNNNNNNNNNNNNNNN\r\nL3=NNENNNNNNNNNNNNNN\r\n"),
            "{t}"
        );
        assert!(
            t.contains("L10=FNNNNNNNNNNNNNNNN\r\n") && t.contains("L17="),
            "{t}"
        );
        // the check reads what was written
        let m = tr_conn::erc::ConnectionMatrix::from_prjpcb(&t).expect("full matrix");
        assert_eq!(
            (m.level(2, 2), m.level(0, 9), m.level(9, 0), m.level(1, 1)),
            (2, 3, 3, 0)
        );
        // read back: the same settings, nothing to change; the next cycle after Fatal Error is No Report
        let back = Settings::from_text(&t, &docs());
        assert_eq!(back.matrix, now.matrix);
        assert!(back.changes(&back.clone()).is_empty());
        let mut again = back.clone();
        again.cycle_matrix_cell(0, 9);
        assert_eq!(again.matrix_cell(9, 0), b'N');
        // All Warning: one Messages entry with the number of changed cells (153 pairs of 17 types)
        let mut all = back.clone();
        all.set_matrix_all(b'W');
        assert_eq!(
            all.changes(&back),
            vec!["Connection Matrix: 153 cells changed".to_string()]
        );
        let t2 = all.write(&back, &t);
        assert_eq!(t2.matches("[ERC Connection Matrix]").count(), 1, "{t2}");
        assert!(t2.contains("L5=WWWWWWWWWWWWWWWWW\r\n"), "{t2}");
        // All Off on a project without a matrix still stores one (the check then runs, reporting nothing)
        let mut off = was.clone();
        off.set_matrix_all(b'N');
        assert_eq!(
            off.changes(&was),
            vec!["Connection Matrix stored (every cell No Report)".to_string()]
        );
        // Set To Installation Defaults does not touch the matrix (the button is off on this tab)
        let mut d = back.clone();
        d.set_tab_defaults(Tab::ConnectionMatrix);
        assert_eq!(d, back);
    }

    #[test]
    fn error_reporting_levels_select_write_only_changes_and_reach_the_check() {
        // stored Type14 (Nets with multiple names) = 0, Type11 (floating input pins) absent = its default Error
        let prj = "[Design]\r\nVersion=1.0\r\n\r\n[Electrical Rules Check]\r\nType1=1\r\nType14=0\r\nType99=2\r\n";
        let was = Settings::from_text(prj, &docs());
        assert_eq!(was.erc_level(13), 0);
        assert_eq!(was.erc_level(10), 2);
        assert_eq!(was.erc.len(), tr_conn::erc::ERC_TYPES.len());
        assert_eq!(was.write(&was, prj), prj, "nothing changed: the same text");
        let mut w = ProjectOptionsDialog {
            project: "Demo.PrjPcb".into(),
            original: was.clone(),
            now: was.clone(),
            tab: Tab::ErrorReporting,
            positive: String::new(),
            negative: String::new(),
            error: None,
            erc_selected: Vec::new(),
            erc_anchor: None,
            param_selected: Vec::new(),
            param_name: String::new(),
            param_value: String::new(),
            param_error: None,
            channel_typed: String::new(),
            channel_error: None,
        };
        // click row 0, Shift+click row 2: three rows; Ctrl+click row 1 drops it
        w.erc_click(0, false, false);
        w.erc_click(2, false, true);
        assert_eq!(w.erc_selected, vec![10, 13, 9]);
        w.erc_click(1, true, false);
        assert_eq!(w.erc_selected, vec![10, 9]);
        let sel = w.erc_selected.clone();
        w.now.set_erc_levels(&sel, 3);
        assert_eq!(
            (w.now.erc_level(10), w.now.erc_level(9), w.now.erc_level(13)),
            (3, 3, 0)
        );
        assert_eq!(
            w.now.changes(&was),
            vec![
                "Error Reporting Nets containing floating input pins = Fatal Error".to_string(),
                "Error Reporting Nets with no driving source = Fatal Error".to_string(),
            ]
        );
        let t = w.now.write(&was, prj);
        assert_eq!(
            t,
            "[Design]\r\nVersion=1.0\r\n\r\n[Electrical Rules Check]\r\nType1=1\r\nType14=0\r\nType99=2\r\nType10=3\r\nType11=3\r\n"
        );
        // the check reads what was written; the unlisted Type99 is kept
        let l = tr_conn::erc::Levels::from_prjpcb(&t);
        assert_eq!((l.of(10, 2), l.of(9, 1), l.of(98, 0)), (3, 3, 2));
        assert_eq!(Settings::from_text(&t, &docs()), w.now);
        // Default on the selection and Set To Installation Defaults: the levels the check uses with nothing stored
        let mut d = w.now.clone();
        d.set_erc_default(&[10]);
        assert_eq!(d.erc_level(10), 2);
        d.set_tab_defaults(Tab::ErrorReporting);
        assert!(tr_conn::erc::ERC_TYPES
            .iter()
            .all(|t| d.erc_level(t.kind) == t.default));
        // a project without the section gets one with only the changed type
        let bare = "[Design]\r\nVersion=1.0\r\n";
        let b = Settings::from_text(bare, &docs());
        let mut c = b.clone();
        c.set_erc_levels(&[0], 0);
        let t = c.write(&b, bare);
        assert!(t.contains("[Electrical Rules Check]\r\nType1=0\r\n"), "{t}");
        assert_eq!(t.matches("Type").count(), 1, "{t}");
    }

    #[test]
    fn parameters_edit_in_place_add_remove_paste_and_copy() {
        // PRJ has [Parameter1] Rev = B; a later [Parameter2] stands after the documents (as a parameter the
        // reference added later)
        let prj = format!("{PRJ}\r\n[Parameter2]\r\nName=Owner\r\nValue=Lab\r\n");
        let was = Settings::from_text(&prj, &docs());
        assert_eq!(
            was.parameters,
            [
                ("Rev".to_string(), "B".to_string()),
                ("Owner".to_string(), "Lab".to_string())
            ]
        );
        assert_eq!(was.write(&was, &prj), prj);
        // a value changed: only that Value line, in place – both sections stay where they are
        let mut now = was.clone();
        now.parameters[1].1 = "Shop 2".into();
        assert_eq!(now.changes(&was), ["Parameter Owner = Shop 2"]);
        let t = now.write(&was, &prj);
        assert_eq!(t, prj.replace("Value=Lab", "Value=Shop 2"));
        assert_eq!(Settings::from_text(&t, &docs()).parameters, now.parameters);
        // Add (a clash is refused, case ignored), Remove of the selection, then the sections anew
        let mut w = ProjectOptionsDialog {
            project: "Demo.PrjPcb".into(),
            original: was.clone(),
            now: was.clone(),
            tab: Tab::Parameters,
            positive: String::new(),
            negative: String::new(),
            error: None,
            erc_selected: Vec::new(),
            erc_anchor: None,
            param_selected: Vec::new(),
            param_name: "rev".into(),
            param_value: "C".into(),
            param_error: None,
            channel_typed: String::new(),
            channel_error: None,
        };
        assert!(!w.add_parameter());
        assert!(
            w.param_error.as_deref().unwrap().contains("already"),
            "{:?}",
            w.param_error
        );
        w.param_name = " Customer ".into();
        w.param_value = "Lab".into();
        assert!(w.add_parameter());
        assert_eq!(w.param_selected, [2]);
        assert_eq!(
            w.now.parameters[2],
            ("Customer".to_string(), "Lab".to_string())
        );
        w.param_click(0, false, false);
        assert_eq!(w.remove_parameters(), 1);
        assert_eq!(
            w.now.changes(&was),
            ["Parameter Customer added (= Lab)", "Parameter Rev removed"]
        );
        let t = w.now.write(&was, &prj);
        assert!(!t.contains("Name=Rev"), "{t}");
        assert!(
            t.contains("[Parameter1]\r\nName=Owner\r\nValue=Lab\r\n\r\n[Parameter2]\r\nName=Customer\r\nValue=Lab\r\n"),
            "{t}"
        );
        assert_eq!(t.matches("[Parameter").count(), 2, "{t}");
        assert_eq!(
            Settings::from_text(&t, &docs()).parameters,
            w.now.parameters
        );
        // Ctrl+V of spreadsheet lines: a known name (case ignored) gets the value, a new one is added
        let mut p = was.clone();
        assert_eq!(
            p.paste_parameters("REV\tD\r\nSupplier\tACME\r\n\r\n"),
            Ok(2)
        );
        assert_eq!(p.parameters[0], ("Rev".to_string(), "D".to_string()));
        assert_eq!(
            p.parameters[2],
            ("Supplier".to_string(), "ACME".to_string())
        );
        assert!(p.paste_parameters("\tvalue only\n").is_err());
        assert!(p.paste_parameters("  \n").is_err());
        assert_eq!(p.copy_parameters(&[0, 2]), "Rev\tD\nSupplier\tACME\n");
        // Shift selects a range, Ctrl toggles
        w.param_click(0, false, false);
        w.param_click(1, false, true);
        assert_eq!(w.param_selected, [0, 1]);
        w.param_click(0, true, false);
        assert_eq!(w.param_selected, [1]);
        // the tab has no Set To Installation Defaults: nothing changes
        let mut d = was.clone();
        d.set_tab_defaults(Tab::Parameters);
        assert_eq!(d, was);
        // a project without parameters gets its first section before the documents' end
        let bare = "[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n";
        let b = Settings::from_text(bare, &docs());
        let mut c = b.clone();
        c.parameters.push(("Rev".into(), "A".into()));
        let t = c.write(&b, bare);
        assert!(
            t.ends_with("DocumentPath=Top.SchDoc\r\n\r\n[Parameter1]\r\nName=Rev\r\nValue=A\r\n"),
            "{t:?}"
        );
    }

    #[test]
    fn multi_channel_format_presets_custom_and_kept_room_options() {
        let prj = "\u{feff}[Design]\r\nVersion=1.0\r\nChannelRoomNamingStyle=0\r\nChannelDesignatorFormatString=$Component_$RoomName\r\nChannelRoomLevelSeperator=_\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n";
        let was = Settings::from_text(prj, &docs());
        assert_eq!(was.channel_format, "$Component_$RoomName");
        assert_eq!(was.channel_style.as_deref(), Some("0"));
        assert_eq!(was.channel_separator.as_deref(), Some("_"));
        assert_eq!(
            channel_preview(&was.channel_format),
            "R1 of a sheet placed by the sheet symbols CH1 and CH2 becomes R1_CH1 and R1_CH2"
        );
        // the presets Compile can fill are offered; $ChannelPrefix / $ComponentPrefix / $ComponentIndex are not
        let offered: Vec<&str> = CHANNEL_PRESETS
            .iter()
            .copied()
            .filter(|p| channel_format_problem(p).is_none())
            .collect();
        assert_eq!(
            offered,
            [
                "$Component_$RoomName",
                "$RoomName_$Component",
                "$Component$ChannelAlpha",
                "$Component_$ChannelIndex"
            ]
        );
        assert!(channel_format_problem("$ComponentPrefix_$ChannelIndex")
            .unwrap()
            .contains("$ComponentPrefix"));
        assert!(
            channel_format_problem("$Component").is_some(),
            "no channel keyword"
        );
        assert!(
            channel_format_problem("X$RoomName").is_some(),
            "no $Component"
        );
        assert!(channel_format_problem("$Component-$").is_some());
        assert!(channel_format_problem("  ").is_some());
        // a preset: in place in [Design], nothing else changes; the compile options read it
        let mut now = was.clone();
        now.channel_format = "$Component$ChannelAlpha".into();
        assert_eq!(
            channel_preview(&now.channel_format),
            "R1 of a sheet placed by the sheet symbols CH1 and CH2 becomes R1A and R1B"
        );
        assert_eq!(
            now.changes(&was),
            ["Designator Format $Component$ChannelAlpha"]
        );
        let t = now.write(&was, prj);
        assert_eq!(
            t,
            prj.replace("$Component_$RoomName", "$Component$ChannelAlpha")
        );
        assert_eq!(
            tr_conn::Options::from_prjpcb(&t).channel_format,
            "$Component$ChannelAlpha"
        );
        // a typed format: refused with the reason, then taken
        let mut w = ProjectOptionsDialog {
            project: "Demo.PrjPcb".into(),
            original: was.clone(),
            now: was.clone(),
            tab: Tab::MultiChannel,
            positive: String::new(),
            negative: String::new(),
            error: None,
            erc_selected: Vec::new(),
            erc_anchor: None,
            param_selected: Vec::new(),
            param_name: String::new(),
            param_value: String::new(),
            param_error: None,
            channel_typed: "$Component_$ChannelPrefix".into(),
            channel_error: None,
        };
        assert!(!w.take_channel_format());
        assert!(w.channel_error.is_some());
        w.channel_typed = " $RoomName.$Component.$ChannelIndex ".into();
        assert!(w.take_channel_format());
        assert_eq!(w.now.channel_format, "$RoomName.$Component.$ChannelIndex");
        // Set To Installation Defaults: the first preset (what a project without the key uses)
        w.now.set_tab_defaults(Tab::MultiChannel);
        assert_eq!(w.now.channel_format, CHANNEL_DEFAULT);
        assert!(w.now.changes(&was).is_empty());
        // a project without the key gets it in [Design]; the room keys are never written
        let bare = "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n";
        let b = Settings::from_text(bare, &docs());
        assert_eq!(b.channel_format, CHANNEL_DEFAULT);
        assert!(b.channel_style.is_none());
        let mut c = b.clone();
        c.channel_format = "$Component_$ChannelIndex".into();
        let t = c.write(&b, bare);
        assert_eq!(
            t,
            "[Design]\r\nVersion=1.0\r\nChannelDesignatorFormatString=$Component_$ChannelIndex\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n"
        );
    }

    #[test]
    fn connection_matrix_legend_is_static_and_skipped_by_tab_in_both_themes() {
        use egui_kittest::kittest::{NodeT, Queryable};
        for p in [crate::theme::DARK, crate::theme::LIGHT] {
            let mut h = egui_kittest::Harness::builder().build_ui(move |ui| {
                let _ = ui.button("Before legend");
                ui.horizontal(|ui| {
                    for v in *b"NWEF" {
                        let r = matrix_legend_chip(ui, &p, v);
                        assert!(!r.sense.is_focusable());
                        assert!(!r.sense.senses_click());
                    }
                });
                let _ = ui.button("After legend");
            });
            h.run();
            for v in ["N", "W", "E", "F"] {
                let chip = h.get_by_label(v);
                assert_ne!(chip.accesskit_node().role(), egui::accesskit::Role::Button);
                assert!(!chip
                    .accesskit_node()
                    .data()
                    .supports_action(egui::accesskit::Action::Focus));
            }
            h.get_by_label("Before legend").focus();
            h.run();
            h.key_press(egui::Key::Tab);
            h.run();
            assert!(h.get_by_label("After legend").is_focused());
        }
    }

    #[test]
    fn connection_matrix_styles_are_distinct_and_readable_in_dark_and_light_themes() {
        for (theme_name, p) in [("dark", crate::theme::DARK), ("light", crate::theme::LIGHT)] {
            let styles: Vec<(u8, (egui::Color32, egui::Stroke, egui::Color32))> = (*b"NWEF")
                .into_iter()
                .map(|v| (v, matrix_cell_style(&p, v)))
                .collect();
            for (v, (fill, stroke, fg)) in &styles {
                let ratio = crate::theme::contrast_ratio(*fg, *fill);
                assert!(
                    ratio >= 4.5,
                    "{theme_name} matrix level {} contrast {ratio:.2} < 4.5",
                    *v as char
                );
                if stroke.width > 0.0 {
                    let border_ratio = crate::theme::contrast_ratio(stroke.color, *fill);
                    assert!(
                        border_ratio >= 3.0,
                        "{theme_name} matrix level {} border contrast {border_ratio:.2} < 3.0",
                        *v as char
                    );
                }
            }
            for i in 0..styles.len() {
                for j in (i + 1)..styles.len() {
                    let (vi, (fi, si, _)) = styles[i];
                    let (vj, (fj, sj, _)) = styles[j];
                    assert_ne!(
                        (fi, si),
                        (fj, sj),
                        "{theme_name} matrix levels {} and {} share (fill, stroke)",
                        vi as char,
                        vj as char
                    );
                }
            }
        }
    }
}
