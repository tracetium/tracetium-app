//! # tr-conn – schematic connectivity (R2 v0)
//!
//! Compiles the sheets of a project into nets: wires, junctions, pins, net labels, power ports, ports and sheet
//! entries connect by geometry on each sheet; names join nets across sheets according to the project's net identifier
//! scope. Clean room: behaviour taken from the reference tool's public documentation and checked against its own
//! netlist dumps of the corpus (a local reference test) – no other implementation was read.
//!
//! Geometry rules (v0):
//! * every vertex of a wire belongs to that wire; a wire END on another wire's vertex or segment connects (T),
//!   crossings without a vertex / junction do not;
//! * a junction connects every wire passing through its location;
//! * pin ends, net labels, power ports, port ends and sheet entries connect to a wire when they lie on one of its
//!   vertices or segments, and to each other when they coincide.
//!
//! Off Sheet Connectors join only connectors and ports of their name ([`off_sheet`]).
//!
//! Naming: power ports are global except in Strict Hierarchical scope; net labels are global in Global scope only and
//! sheet-local in the others; ports are global in Flat / Global scope and connect to the matching sheet entry of the parent
//! sheet symbol in the hierarchical scopes; Automatic picks one of the first three ([`Scope::in_use`]).
//! A net is named by its labels, else its power ports (before the labels with [`Options::power_names_first`]), else its
//! ports when the project allows it ([`Options::port_names`]), else after a pin. A sheet entry names
//! a wire without a pin only ([`Options::entry_names`]). Among names of one
//! kind the first in the alphabet wins, with [`Options::higher_level_first`] the one of the highest sheet.
//! Auto names `Net<designator>_<pin>` are taken from the first pin in designator order.
//! Multi-channel (hierarchical scopes): a sheet placed by several sheet symbols is compiled once per symbol; its
//! designators follow the project's channel designator format (`$Component`, `$RoomName` = symbol name,
//! `$ChannelAlpha`, `$ChannelIndex`).
//! Duplicate designators: of several different parts with one designator only the first in compile order is in the
//! netlist ([`Netlist::duplicates`]).
//! Hierarchical scope: a port name (as drawn) on several separate nets names each of them when ports may name nets
//! (MEASURED); the check for duplicate net names reports them.
//! `Repeat(name, first, last)` symbols place their sheet once per channel ([`placement`]).
//! A hidden pin is on the net it names and never on what lies at its place ([`hidden_pins`]).
//! Not yet: buses / harnesses – reported in `Netlist::unsupported`.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{Coord, Point};

/// Net identifier scope (project option; PrjPcb `HierarchyMode`: 0 automatic, 1 flat, 2 hierarchical, 3 global,
/// 4 strict hierarchical). The numbers and what each scope joins are MEASURED in the reference tool (QUEUE Q-390).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Automatic,
    Flat,
    Hierarchical,
    Global,
    /// Hierarchical, and power ports stay on their sheet, too.
    StrictHierarchical,
}

impl Scope {
    /// The scopes in the order of their stored numbers.
    pub const ALL: [Scope; 5] = [
        Scope::Automatic,
        Scope::Flat,
        Scope::Hierarchical,
        Scope::Global,
        Scope::StrictHierarchical,
    ];

    /// The scope a value of `HierarchyMode` that names none compiles with. Measured for 5: neither net labels nor
    /// ports connect the sheets, power ports do.
    pub const UNKNOWN: Scope = Scope::Hierarchical;

    /// The scope a stored `HierarchyMode` names; `None` for a value without a meaning ([`Scope::UNKNOWN`]).
    pub fn of_stored(v: &str) -> Option<Scope> {
        let n: usize = v.trim().parse().ok()?;
        Scope::ALL.get(n).copied()
    }

    /// The number stored as `HierarchyMode`.
    pub fn stored(self) -> &'static str {
        match self {
            Scope::Automatic => "0",
            Scope::Flat => "1",
            Scope::Hierarchical => "2",
            Scope::Global => "3",
            Scope::StrictHierarchical => "4",
        }
    }

    /// Sheets connect through sheet entries and the ports of the sheet below only.
    pub fn is_hierarchical(self) -> bool {
        matches!(self, Scope::Hierarchical | Scope::StrictHierarchical)
    }

    /// The scope the sheets are compiled with. Automatic (measured): Hierarchical when
    /// there are sheet entries, else Flat when there are ports, else Global.
    pub fn in_use(self, sheets: &[SheetIn<'_>]) -> Scope {
        let any = |kind: SchKind| {
            sheets
                .iter()
                .any(|s| s.sheet.of_kind(kind).next().is_some())
        };
        match self {
            Scope::Automatic if any(SchKind::SheetEntry) => Scope::Hierarchical,
            Scope::Automatic if any(SchKind::Port) => Scope::Flat,
            Scope::Automatic => Scope::Global,
            s => s,
        }
    }
}

/// `HierarchyMode` of the project's `[Design]` section as stored; `None` = the key is not there (Automatic).
pub fn stored_hierarchy_mode(prjpcb: &str) -> Option<&str> {
    design_value(prjpcb, "HierarchyMode")
}

/// The project option "Allow Ports to Name Nets" (`AllowPortNetNames` of `[Design]`). Off without the key (MEASURED).
pub fn ports_name_nets(prjpcb: &str) -> bool {
    design_value(prjpcb, "AllowPortNetNames") == Some("1")
}

/// The project option "Allow Sheet Entries to Name Nets" (`AllowSheetEntryNetNames` of `[Design]`). On without the key
/// (MEASURED).
pub fn sheet_entries_name_nets(prjpcb: &str) -> bool {
    design_value(prjpcb, "AllowSheetEntryNetNames").is_none_or(|v| v == "1")
}

/// The project option "Power Port Names Take Priority" (`PowerPortNamesTakePriority` of `[Design]`). Off without the key.
pub fn power_ports_first(prjpcb: &str) -> bool {
    design_value(prjpcb, "PowerPortNamesTakePriority") == Some("1")
}

/// The project option "Higher Level Names Take Priority" (`NameNetsHierarchically` of `[Design]`). Off without the key.
pub fn higher_level_first(prjpcb: &str) -> bool {
    design_value(prjpcb, "NameNetsHierarchically") == Some("1")
}

/// The project option "Append Sheet Numbers to Local Nets" (`AppendSheetNumberToLocalNets` of `[Design]`). Off without
/// the key.
pub fn sheet_numbers(prjpcb: &str) -> bool {
    design_value(prjpcb, "AppendSheetNumberToLocalNets") == Some("1")
}

/// The project option "Allow Single Pin Nets" (`NetlistSinglePinNets` of `[Design]`). Off without the key (MEASURED).
pub fn single_pin_nets_allowed(prjpcb: &str) -> bool {
    design_value(prjpcb, "NetlistSinglePinNets") == Some("1")
}

fn design_value<'a>(prjpcb: &'a str, key: &str) -> Option<&'a str> {
    options::section(prjpcb, "Design")
        .into_iter()
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        .map(|(_, v)| v.trim())
}

/// One component pin in a net.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PinRef {
    pub designator: String,
    pub pin: String,
    pub name: String,
    pub sheet: String,
    pub electrical: Option<tr_model::sch::PinElectrical>,
    /// The pin object on `sheet` (`None` for pins that do not come from a sheet, e.g. a netlist read from a file) –
    /// lets a finding take the user to the pin (Q-041 phase 4).
    pub object: Option<tr_model::sch::SchId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Net {
    pub name: String,
    /// True when the name comes from a label / port / power port (not an auto name).
    pub named: bool,
    pub pins: Vec<PinRef>,
    /// Net identifiers on the net as drawn: (kind, text) – "Power Port", "Net Label", "Port", "Sheet Entry",
    /// "Off Sheet Connector".
    pub identifiers: Vec<(&'static str, String)>,
    /// QUEUE Q-402: an active Generic No ERC marker (record 22 with `IsActive=T` and `SuppressAll=T`) sits on the net
    /// – on one of its wires or exactly on the connection point of one of its pins / identifiers. The net checks of
    /// [`erc::check_with`] do not report such a net.
    pub no_erc: bool,
}

impl Net {
    /// A net of one pin that the board gets although the project does not allow single pin nets: a net label, a power
    /// port or an Off Sheet Connector is on it, or a port that is not joined to a sheet entry – also a port that may
    /// not name it (MEASURED on one and on two sheets). A sheet entry alone does not keep it (UNVERIFIED).
    pub fn kept_with_one_pin(&self) -> bool {
        let entry = self.identifiers.iter().any(|(k, _)| *k == "Sheet Entry");
        let keeps = |kind: &str| match kind {
            "Sheet Entry" => false,
            "Port" => !entry,
            _ => true,
        };
        self.identifiers.iter().any(|(k, _)| keeps(k))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Netlist {
    pub nets: Vec<Net>,
    /// Things v0 does not handle yet (kind + count) – so a caller never mistakes silence for support.
    pub unsupported: BTreeMap<String, usize>,
    /// Components left out because an earlier component already holds their designator: (designator, sheet).
    /// The netlist knows a part only by its designator, so of several different parts named alike (another library
    /// part, or the same part id again) only the first in compile order – project document order, then sheet
    /// instance – gives pins; the parts of one multi-part component (same library reference, other part id) are not
    /// duplicates. Matches the reference tool's netlist (a private project with repeated designators on different
    /// sheets lists only the pins of the first of each).
    pub duplicates: Vec<(String, String)>,
    /// Net name of every wire by its UniqueID (first sheet instance) – tester issue #3: a text frame's object mention
    /// of a wire shows the wire's net name like RefEDA's print.
    pub wire_nets: BTreeMap<String, String>,
    /// The physical components of the design (QUEUE Q-044): one entry per designator that the netlist knows, the
    /// parts of a multi-part component merged, in natural designator order. Parts without a designator or with an
    /// unannotated one (`R?`) are counted in [`Netlist::unannotated`] instead; Graphical parts are left out.
    pub components: Vec<CompiledComponent>,
    /// Placed parts whose designator is empty or ends with `?` (not in `components`).
    pub unannotated: usize,
    /// Parameter Set directives of every sheet placement (QUEUE Q-054).
    pub directives: Vec<classes::Directive>,
    /// Classes and differential pairs the schematic defines (QUEUE Q-054; empty unless [`Options::class_gen`]
    /// generates something).
    pub classes: classes::DesignClasses,
    /// QUEUE Q-134: (sheet document, pin object) → (net label, its text) that alone names the pin's local net – drawn on the
    /// same sheet, the net (pin, wires, junctions) holds no other pin, exactly this one net label and no power port,
    /// port or sheet entry. A pin swap goes back by exchanging the texts of two such labels (Allow Pin-Swapping Using
    /// Adding / Removing Net-Labels). First sheet placement wins.
    pub sole_labels: HashMap<(String, SchId), (SchId, String)>,
    /// QUEUE Q-173, Q-303: PCB rules carried by Parameter Set directives that touch a net, a bus with a net class or a
    /// signal harness (first sheet placement of each rule parameter), in compile order. Where the board form is
    /// UNVERIFIED (a bus without its class, a nested harness, harness net classes on) or the directive touches nothing
    /// there is no rule – it is named in [`classes::DesignClasses::warnings`].
    pub rules: Vec<classes::DirectiveRule>,
    /// QUEUE Q-303: the directives of the sheets were read ([`Netlist::rules`] is all they carry). `false`: a rule
    /// that is not in `rules` may well be on a sheet.
    pub rules_read: bool,
    /// UniqueIDs of rule parameters whose board rules `rules` does not hold or holds only in part: the ones left out
    /// with a warning, texts without a rule kind, the further placements of a repeated sheet, a harness that goes on
    /// beyond its sheet.
    pub rules_left_out: Vec<String>,
    /// QUEUE Q-173: rooms the project asks for – one per sheet component class whose document has
    /// `ClassGenCCAutoRoomEnabled=1`, named like the class.
    pub rooms: Vec<String>,
    /// QUEUE Q-233: what every connected object of every sheet placement stands for – its net and, for a pin, the
    /// pads it feeds ([`cross::CrossMap`] is built from it). One entry per object and placement, in compile order.
    pub links: Vec<cross::SheetLink>,
    /// Connection points a damaged file puts outside the coordinate range, one sentence each: nothing connects there,
    /// so nets and `links` are not complete. The same sentences are in `classes.warnings`.
    pub damaged: Vec<String>,
    /// Where the sheet symbols do not give what is drawn or what the reference tool compiles – (ERC level, sentence):
    /// several top sheets (QUEUE Q-390); an entry `Repeat(port)` that connects no channel or whose sheet has no
    /// such port, a `Repeat(…)` that cannot be read, a sheet that Flat or Global scope does not repeat (QUEUE Q-418).
    /// The same sentences are in `classes.warnings`.
    pub placing_notes: Vec<(u8, String)>,
    /// The nets that reach one pad only and do not go to the board ([`Options::single_pin_nets`]), each by its first
    /// pin (designator, pin). Such a net is no second net of its name there ([`same_name::nets_of_one_name`]).
    pub not_on_board: BTreeSet<(String, String)>,
}

/// A footprint model (`ModelType=PCBLIB` implementation) of a schematic part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetModel {
    pub doc: String,
    /// The part object the model belongs to.
    pub part: SchId,
    /// The implementation object.
    pub id: SchId,
    pub name: String,
    pub library: String,
    /// The model the part uses: `IsCurrent=T`, else the first PCB model of the part.
    pub current: bool,
}

/// What a change that goes from the board BACK to the sheets needs to know about a component's sheet objects
/// (QUEUE Q-050): which objects carry the designator / comment / footprint and what forbids changing them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetFacts {
    /// The designator object of every part: (sheet document, object).
    pub designators: Vec<(String, SchId)>,
    /// A part has `DesignatorLocked=T`.
    pub designator_locked: bool,
    /// The `Comment` parameter object of every part that has one.
    pub comments: Vec<(String, SchId)>,
    /// The `Comment` parameter's text as stored (first part); `None`: no such parameter. A text that starts with
    /// `=` shows another parameter.
    pub comment_raw: Option<String>,
    /// Every PCB footprint model of every part.
    pub models: Vec<SheetModel>,
    /// The sheet objects stand for several physical components (a repeated channel, a sheet used more than once):
    /// a change of the sheet object would change all of them.
    pub shared: bool,
    /// Every part object of the component with its current part number and its visible pins (QUEUE Q-104: pin and
    /// part swaps go back to these).
    pub parts: Vec<PartFacts>,
    /// Every parameter object of every part, `Comment` included (QUEUE Q-117: parameters go back to the sheet).
    pub params: Vec<SheetParam>,
}

/// One parameter object of a part of a schematic component (QUEUE Q-117).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetParam {
    pub doc: String,
    /// The part object that owns the parameter.
    pub part: SchId,
    pub id: SchId,
    pub name: String,
    /// The text as stored.
    pub text: String,
}

/// One part object of a schematic component (QUEUE Q-104).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartFacts {
    pub doc: String,
    pub id: SchId,
    /// `CurrentPartId`.
    pub current: i32,
    /// Visible pins: (pin name, pin designator, pin object).
    pub pins: Vec<(String, String, SchId)>,
}

/// One physical component of the compiled design – what a board is compared with (schematic → PCB, Q-044).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompiledComponent {
    /// Physical designator (channel naming applied) – the string the netlist pins use.
    pub designator: String,
    /// Designator as drawn on the sheet.
    pub source_designator: String,
    /// Link a board component carries for this component: `\<sheet symbol unique id>…\<part unique id>`, the id of a
    /// `Repeat(…)` symbol with the place of the channel before it (`\2SYMBOLID\PARTID`, MEASURED). Of a
    /// multi-part component the LAST part in compile order (UNVERIFIED rule: on the corpus boards 3 of 3 two-part
    /// components carry their second part's id) – every part's path is in `uid_paths`.
    pub uid_path: String,
    pub uid_paths: Vec<String>,
    /// Sheet symbol names from the top sheet down to the component's sheet.
    pub hierarchy: Vec<String>,
    pub comment: String,
    pub footprint: String,
    /// Library named by the footprint model (`ModelDatafileEntity0`, may be empty).
    pub footprint_library: String,
    pub lib_reference: String,
    pub description: String,
    pub kind: tr_model::ComponentKind,
    /// Sheet document of the first part.
    pub doc: String,
    /// The part objects: (sheet document, component object).
    pub objects: Vec<(String, SchId)>,
    /// (PAD designator, net name) of every pin – the pad of the pin's own designator, or the pads the footprint
    /// model's pin map gives the pin (one pin may feed several pads). `None`: the pin is on no net, or
    /// alone on one that is not kept ([`Net::kept_with_one_pin`]) while the project does not allow single pin nets
    /// ([`Options::single_pin_nets`]).
    pub pins: Vec<(String, Option<String>)>,
    /// Sheet objects behind the component – for changes that go back to the sheets (Q-050).
    pub back: SheetFacts,
    /// (name, text as stored) of the component's parameters in file order – of its first part (QUEUE Q-054).
    pub parameters: Vec<(String, String)>,
}

impl Netlist {
    pub fn net_of(&self, designator: &str, pin: &str) -> Option<&Net> {
        self.nets.iter().find(|n| {
            n.pins
                .iter()
                .any(|p| p.designator == designator && p.pin == pin)
        })
    }
}

struct Dsu(Vec<usize>);
impl Dsu {
    fn add(&mut self) -> usize {
        self.0.push(self.0.len());
        self.0.len() - 1
    }
    fn find(&mut self, mut a: usize) -> usize {
        while self.0[a] != a {
            self.0[a] = self.0[self.0[a]];
            a = self.0[a];
        }
        a
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b)] = a.min(b);
        }
    }
}

pub(crate) fn on_segment(p: Point, a: Point, b: Point) -> bool {
    if p.x < a.x.min(b.x) || p.x > a.x.max(b.x) || p.y < a.y.min(b.y) || p.y > a.y.max(b.y) {
        return false;
    }
    // in the box of the segment: the differences are no longer than its sides; a product that does not fit belongs
    // to a damaged segment longer than any sheet
    let d = |to: Coord, from: Coord| i128::from(to) - i128::from(from);
    let one = d(p.x, a.x).checked_mul(d(b.y, a.y));
    let other = d(p.y, a.y).checked_mul(d(b.x, a.x));
    one.is_some() && one == other
}

/// `p` lies on the line `o` (a wire, a bus): one of its vertices or segments.
pub(crate) fn on_line(o: &SchObject, p: Point) -> bool {
    o.points.contains(&p) || o.points.windows(2).any(|ab| on_segment(p, ab[0], ab[1]))
}

/// Bus lines that touch are one bus: the group number of every line of `buses`.
pub(crate) fn bus_groups(buses: &[&SchObject]) -> Vec<usize> {
    let mut grp: Vec<usize> = (0..buses.len()).collect();
    let end_on = |x: &SchObject, y: &SchObject| {
        [x.points.first(), x.points.last()]
            .into_iter()
            .flatten()
            .any(|p| on_line(y, *p))
    };
    for a in 0..buses.len() {
        for b in 0..a {
            let meet = end_on(buses[a], buses[b]) || end_on(buses[b], buses[a]);
            if meet && grp[a] != grp[b] {
                let (from, to) = (grp[a], grp[b]);
                for g in grp.iter_mut().filter(|g| **g == from) {
                    *g = to;
                }
            }
        }
    }
    grp
}

/// The pads the pin designated `pin` feeds: what the footprint model's pin map says, else the pad of its own name.
fn pads_of_pin(map: &BTreeMap<String, Vec<String>>, pin: &str) -> Vec<String> {
    match map.get(pin) {
        Some(pads) => pads.clone(),
        // a pin designated with a comma list ("5,6,7,8") and no map entry stands for those pads – on the
        // corpus boards every pad of such a list carries the pin's net (8 pins; UNVERIFIED as a rule of
        // the reference tool)
        None if pin.contains(',') && pin.split(',').all(|x| !x.trim().is_empty()) => {
            pin.split(',').map(|x| x.trim().to_string()).collect()
        }
        None => vec![pin.to_string()],
    }
}

/// Hot spot of a sheet entry: on the symbol edge given by its side, DistanceFromTop below the top edge (left / right)
/// or right of the left edge (top / bottom). `None` also when a damaged distance puts it outside the coordinate range
/// or is itself beyond it (a reader holds a distance that is too large at the largest one a file can store).
pub fn sheet_entry_point(sheet: &Sheet, e: &SchObject) -> Option<Point> {
    let sym = e.owner.and_then(|s| sheet.get(s))?;
    let c = sym.corner?;
    if !tr_model::bounds::fits(&e.radius) {
        return None;
    }
    Some(match e.style {
        1 => Point::new(c.x, sym.location.y.checked_sub(e.radius)?),
        2 => Point::new(sym.location.x.checked_add(e.radius)?, sym.location.y),
        3 => Point::new(sym.location.x.checked_add(e.radius)?, c.y),
        _ => Point::new(sym.location.x, sym.location.y.checked_sub(e.radius)?),
    })
}

/// Both ends of a port (it connects at either end). A port whose damaged width puts the far end outside the
/// coordinate range connects at its location only.
pub fn port_points(o: &SchObject) -> [Point; 2] {
    [o.location, port_far_end(o).unwrap_or(o.location)]
}

fn port_far_end(o: &SchObject) -> Option<Point> {
    // a port read from a format whose hierarchical labels connect at one point only (property `SinglePoint`)
    if o.props.flag("SinglePoint") {
        return Some(o.location);
    }
    let w: Coord = if o.radius > 0 {
        o.radius
    } else {
        tr_model::units::mil(500.0)
    };
    let Point { x, y } = o.location;
    Some(if o.style >= 4 {
        Point::new(x, y.checked_add(w)?)
    } else {
        Point::new(x.checked_add(w)?, y)
    })
}

/// Input: one sheet document of the project.
pub struct SheetIn<'a> {
    pub doc: &'a str,
    pub sheet: &'a Sheet,
}

/// Project options that change the netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub scope: Scope,
    /// The project stores a number that names no scope: `scope` is [`Scope::UNKNOWN`], and unlike in the scopes the
    /// user can choose the parts of every top sheet are in the reference tool's netlist (measured for 5).
    pub scope_unknown: bool,
    /// PrjPcb `ChannelDesignatorFormatString`, e.g. `$Component_$RoomName` or `$Component$ChannelAlpha`.
    pub channel_format: String,
    /// Geometry of sheets read from KiCad files (measured with that program's own netlist export on a probe sheet,
    /// tr-io-kicad): wires join only where their END points meet; a pin, a power symbol or a sheet pin connects to a
    /// wire only at a wire end; labels and junctions take hold anywhere along a wire. Off (the default) = the
    /// reference tool's rules described at the top of this file.
    pub end_points_only: bool,
    /// Units of one part may be drawn from differently named library symbols: components that share a designator
    /// are units of one part whatever their library reference (KiCad files; measured on a shipped demo whose `U1`
    /// has four units with four library names). Off = the reference tool's rule (same library reference only).
    pub units_by_designator: bool,
    /// Designators stored per placement of a sheet (KiCad annotates every use of a sheet file on its own): key =
    /// (the chain of sheet-symbol `UniqueID`s from the root sheet, each with a leading `/`, empty for the root;
    /// the component's `UniqueID`). A component found here takes this designator instead of the channel format.
    pub instance_designators: HashMap<(String, String), String>,
    /// The unit (part number) of a component per placement of its sheet, same key – a sheet used twice may show
    /// unit 1 of a part in one placement and unit 2 in the other. Absent = the component's current part.
    pub instance_units: HashMap<(String, String), i32>,
    /// Buses as KiCad connects them (measured with that program's netlist export on a probe design, tr-io-kicad):
    /// everything bus-named that touches one run of bus lines – bus labels, hierarchical bus labels, bus sheet pins
    /// – is matched member by member **by position**, never by name (`C[2..3]` on a `C[0..3]` bus pairs C2 with C0),
    /// and a member is the net carrying that name as a label in its own sheet placement. Groups `NAME{A B}` have
    /// the members `NAME.A`, `NAME.B`. Off = the reference tool's rule (members joined by name).
    pub positional_buses: bool,
    /// Bus alias name → members (KiCad `bus_alias`), used inside bus groups.
    pub bus_aliases: HashMap<String, Vec<String>>,
    /// A sheet symbol that names its file with a folder (`sch/part.kicad_sch`) finds the sheet by its file name.
    pub sheet_files_by_name: bool,
    /// PrjPcb `NetlistSinglePinNets` (Project Options "Allow Single Pin Nets", [`single_pin_nets_allowed`]): with it on
    /// every visible pin gives the board a net, also one without a wire (`NetR5_1`); a hidden pin that touches nothing
    /// has none. Off: a net that reaches one pad only is part of what a board is compared with
    /// ([`CompiledComponent::pins`]) when [`Net::kept_with_one_pin`] says so (all MEASURED). The netlist itself
    /// ([`Netlist::nets`]) lists such nets either way. With [`Options::kicad_names`] a pin that touches nothing has no
    /// net in either case.
    pub single_pin_nets: bool,
    /// A port names a net that has no label or power port ([`ports_name_nets`]). Off = such a net is named after a
    /// pin. The nets themselves are the same either way.
    pub port_names: bool,
    /// A sheet entry names a wire that reaches no pin, in Flat and Global scope ([`sheet_entries_name_nets`]). It
    /// never names a net with a pin (MEASURED).
    pub entry_names: bool,
    /// A power port names a net that has a net label, too ([`power_ports_first`]). Off = the label does; a
    /// power port always goes before a port (MEASURED).
    pub power_names_first: bool,
    /// Among names of one kind the one of the highest sheet names the net, and an auto name comes from a part of the
    /// highest sheet ([`higher_level_first`], MEASURED on two levels); not in Flat and Global scope (MEASURED). Off =
    /// the first in the alphabet on any sheet.
    pub higher_level_first: bool,
    /// A net named by a net label gets the number of its sheet ([`sheet_numbers`]; what gets none:
    /// `sheet_number.rs`).
    pub sheet_numbers: bool,
    /// Net names as KiCad's own netlist gives them (measured against that program's netlist export, tr-io-kicad):
    /// labels with their sheet path, `Net-(R1-Pad1)` / `unconnected-(U1-NC-Pad5)` for the others. `Some(format
    /// version of the root sheet)` – one detail follows the release that wrote the file. `None` = the reference
    /// tool's names.
    pub kicad_names: Option<u32>,
    /// The footprint of a part without a footprint model is its `Footprint` parameter, `library:name` (KiCad
    /// sheets keep it as a field of the symbol).
    pub footprint_field: bool,
    /// Which classes and pairs the schematic gives the board (QUEUE Q-054). `Default`: none.
    pub class_gen: classes::ClassGen,
    /// Board-level designators (QUEUE Q-104, the project's annotation file): uid path → designator. A component
    /// whose uid path is listed takes this designator after compiling (its pins follow).
    pub board_designators: BTreeMap<String, String>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            scope: Scope::Automatic,
            scope_unknown: false,
            channel_format: "$Component_$RoomName".into(),
            end_points_only: false,
            units_by_designator: false,
            instance_designators: HashMap::new(),
            instance_units: HashMap::new(),
            positional_buses: false,
            bus_aliases: HashMap::new(),
            sheet_files_by_name: false,
            single_pin_nets: false,
            port_names: false,
            entry_names: true,
            power_names_first: false,
            higher_level_first: false,
            sheet_numbers: false,
            kicad_names: None,
            footprint_field: false,
            class_gen: classes::ClassGen::default(),
            board_designators: BTreeMap::new(),
        }
    }
}

impl Options {
    /// Read the options from PrjPcb text.
    pub fn from_prjpcb(text: &str) -> Options {
        let get = |k: &str| {
            text.lines()
                .find_map(|l| l.trim().strip_prefix(k).map(|v| v.trim().to_string()))
        };
        let stored = stored_hierarchy_mode(text);
        Options {
            scope_unknown: stored.is_some_and(|v| Scope::of_stored(v).is_none()),
            scope: stored.map_or(Scope::Automatic, |v| {
                Scope::of_stored(v).unwrap_or(Scope::UNKNOWN)
            }),
            channel_format: get("ChannelDesignatorFormatString=")
                .unwrap_or_else(|| "$Component_$RoomName".into()),
            end_points_only: false,
            units_by_designator: false,
            instance_designators: HashMap::new(),
            instance_units: HashMap::new(),
            positional_buses: false,
            bus_aliases: HashMap::new(),
            sheet_files_by_name: false,
            single_pin_nets: single_pin_nets_allowed(text),
            port_names: ports_name_nets(text),
            entry_names: sheet_entries_name_nets(text),
            power_names_first: power_ports_first(text),
            higher_level_first: higher_level_first(text),
            sheet_numbers: sheet_numbers(text),
            kicad_names: None,
            footprint_field: false,
            class_gen: classes::ClassGen::from_prjpcb(text),
            board_designators: BTreeMap::new(),
        }
    }
}

/// Board-level designators (QUEUE Q-104): every component whose uid path (any part's) is a key of `map` takes the
/// designator of the map; the pins of the nets follow. Nothing happens when the new designator is taken by another
/// component of the design (the annotation file is out of date – the comparison then shows the difference).
pub fn apply_board_designators(nl: &mut Netlist, map: &BTreeMap<String, String>) {
    if map.is_empty() {
        return;
    }
    let mut renames: Vec<(String, String)> = Vec::new();
    let taken: HashSet<String> = nl.components.iter().map(|c| c.designator.clone()).collect();
    for c in &mut nl.components {
        let Some(new) = std::iter::once(&c.uid_path)
            .chain(c.uid_paths.iter())
            .find_map(|u| map.get(u))
        else {
            continue;
        };
        if *new == c.designator || new.trim().is_empty() || taken.contains(new) {
            continue;
        }
        renames.push((c.designator.clone(), new.clone()));
        c.designator = new.clone();
    }
    if renames.is_empty() {
        return;
    }
    let to: HashMap<&str, &str> = renames
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    for n in &mut nl.nets {
        for p in &mut n.pins {
            if let Some(b) = to.get(p.designator.as_str()) {
                p.designator = b.to_string();
            }
        }
    }
    // the nets left off the board are known by their first pin: it is renamed too (else such a net counts again)
    nl.not_on_board = std::mem::take(&mut nl.not_on_board)
        .into_iter()
        .map(|(d, pin)| match to.get(d.as_str()) {
            Some(b) => (b.to_string(), pin),
            None => (d, pin),
        })
        .collect();
}

/// The board-level designators of an annotation file of ours (`<project>.tr-annotation`, QUEUE Q-104): lines
/// `<uid path>=<designator>`; blank lines and lines starting with `;` are skipped.
pub fn parse_board_designators(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with(';'))
        .filter_map(|l| l.rsplit_once('='))
        .map(|(u, d)| (u.trim().to_string(), d.trim().to_string()))
        .filter(|(u, d)| !u.is_empty() && !d.is_empty())
        .collect()
}

/// Text of an annotation file of ours with `map` (sorted by uid path).
pub fn board_designators_text(map: &BTreeMap<String, String>) -> String {
    let mut s = String::from(
        "; Tracetium board-level designators (uid path = designator). Own format - not the reference tool's .Annotation file.\r\n",
    );
    for (u, d) in map {
        s.push_str(&format!("{u}={d}\r\n"));
    }
    s
}

/// A component's designator in channel `idx` (0-based) of room `room` by the project's designator format
/// (`$Component`, `$RoomName`, `$ChannelAlpha`, `$ChannelIndex`; Project Options › Multi-Channel previews it).
pub fn channel_designator(fmt: &str, des: &str, room: &str, idx: usize) -> String {
    let alpha: String = {
        let mut n = idx;
        let mut s = String::new();
        loop {
            s.insert(0, (b'A' + (n % 26) as u8) as char);
            if n < 26 {
                break;
            }
            n = n / 26 - 1;
        }
        s
    };
    fmt.replace("$Component", des)
        .replace("$RoomName", room)
        .replace("$ChannelAlpha", &alpha)
        .replace("$ChannelIndex", &(idx + 1).to_string())
}

/// Compile the project's sheets into nets. Objects under an active Compile Mask are not part of the design
/// ([`mask`], Q-092).
pub fn compile(sheets: &[SheetIn<'_>], opts: &Options) -> Netlist {
    let copies: Vec<Option<Sheet>> = sheets.iter().map(|s| mask::masked(s.sheet)).collect();
    if copies.iter().all(Option::is_none) {
        return compile_unmasked(sheets, opts);
    }
    let ins: Vec<SheetIn<'_>> = sheets
        .iter()
        .zip(&copies)
        .map(|(s, c)| SheetIn {
            doc: s.doc,
            sheet: c.as_ref().unwrap_or(s.sheet),
        })
        .collect();
    compile_unmasked(&ins, opts)
}

fn compile_unmasked(sheets: &[SheetIn<'_>], opts: &Options) -> Netlist {
    let mut nl = Netlist::default();
    let mut d = Dsu(Vec::new());
    let mut pins: Vec<(usize, PinRef)> = Vec::new();
    // (node, rank – the lowest names the net, name): net label 1, power port 0 or 2, port and connector 3, entry 4
    let mut names: Vec<(usize, u8, String)> = Vec::new();
    // with `Options::higher_level_first`: (first node of a placed sheet, how many sheets are above it)
    let mut levels: Vec<(usize, usize)> = Vec::new();
    let power_rank = if opts.power_names_first { 0 } else { 2 };
    // the same for `Options::kicad_names`: (node, priority, name with its sheet path)
    let mut knames: Vec<(usize, (u8, usize), String)> = Vec::new();
    // (designator, pin) → the reference as KiCad shows it in a net name: `U1A` for a unit of a multi-unit symbol
    let mut kref: HashMap<(String, String), KicadPin> = HashMap::new();
    // nodes of the no-connect flags
    let mut kflags: Vec<usize> = Vec::new();
    // Q-402: nodes under an active Generic No ERC marker (they are marked, never joined)
    let mut no_erc_nodes: Vec<usize> = Vec::new();
    let mut join: HashMap<String, Vec<usize>> = HashMap::new();
    let mut idents: Vec<(usize, &'static str, String)> = Vec::new();
    let mut hidden_links = hidden_pins::Links::default();
    let scope = opts.scope.in_use(sheets);
    // filled with `Options::sheet_numbers`
    let mut numbers = sheet_number::Numbers::new(scope);
    let by_file: HashMap<String, usize> = sheets
        .iter()
        .enumerate()
        .map(|(i, s)| {
            (
                s.doc
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(s.doc)
                    .to_ascii_lowercase(),
                i,
            )
        })
        .collect();
    // the symbol may name its file with a folder (`sub/part.kicad_sch`): matched by file name when the caller asks
    // for it
    let sheet_of_file = |f: &str| {
        by_file
            .get(f)
            .or_else(|| {
                opts.sheet_files_by_name
                    .then(|| by_file.get(f.rsplit(['\\', '/']).next().unwrap_or(f)))
                    .flatten()
            })
            .copied()
    };
    let mut shared_symbols: Vec<Vec<usize>> = Vec::new();
    let mut placing_notes: Vec<(u8, String)> = Vec::new();
    let syms: Vec<Vec<placement::Symbol>> = sheets
        .iter()
        .map(|s| {
            s.sheet
                .of_kind(SchKind::SheetSymbol)
                .map(|sym| {
                    let file = s
                        .sheet
                        .children(sym.id)
                        .find(|o| o.kind == SchKind::SheetFileName)
                        .map(|o| o.text.to_ascii_lowercase());
                    let name = s
                        .sheet
                        .children(sym.id)
                        .find(|o| o.kind == SchKind::SheetName)
                        .map(|o| o.text.clone())
                        .unwrap_or_default();
                    let child = file.as_deref().and_then(&sheet_of_file);
                    if child.is_none() && scope.is_hierarchical() {
                        // Q-400: a symbol of several sheets; its sheets are compiled as top sheets so far
                        let files = file.as_deref().unwrap_or_default();
                        if off_sheet::sheet_files(files).nth(1).is_some() {
                            shared_symbols.push(
                                off_sheet::sheet_files(files)
                                    .filter_map(&sheet_of_file)
                                    .collect(),
                            );
                        }
                    }
                    let unique_id = sym.props.get("UniqueID").unwrap_or_default().to_string();
                    let (symbol, problem) = placement::Symbol::new(
                        sym.id,
                        child,
                        name,
                        unique_id,
                        !opts.positional_buses,
                    );
                    if let Some(why) = problem.filter(|_| scope.is_hierarchical()) {
                        let name = &symbol.name;
                        placing_notes.push((
                            2,
                            format!(
                                "Sheet symbol {name} on {} is compiled as one sheet: {why}",
                                s.doc
                            ),
                        ));
                    }
                    symbol
                })
                .collect()
        })
        .collect();
    let refs = placement::references(&syms);
    let (insts, left_out) = placement::unfold(&syms, &refs, scope, !opts.positional_buses);
    placing_notes.extend(left_out.map(|note| (2, note)));
    if !scope.is_hierarchical() {
        for (i, s) in sheets.iter().enumerate() {
            let times = refs.get(&i).copied().unwrap_or(0);
            if times > 1 {
                placing_notes.push((1, format!(
                    "{} is placed {times} times by sheet symbols but compiled once: like RefEDA, only the hierarchical net \
                     identifier scopes repeat a sheet",
                    s.doc
                )));
            }
        }
    }
    // Q-400: the sheets whose Off Sheet Connectors know each other (all of them outside Hierarchical scope)
    let connector_group = match scope {
        s if s.is_hierarchical() => {
            let placements: Vec<usize> = insts.iter().map(|i| i.sheet).collect();
            off_sheet::groups(&placements, &shared_symbols, |s| {
                refs.get(&s).copied().unwrap_or(0)
            })
        }
        _ => vec![0; insts.len()],
    };
    let mut off_sheet_links = off_sheet::Links::default();
    if !shared_symbols.is_empty() {
        nl.unsupported.insert(
            "entries and channels of a sheet symbol with several files".into(),
            shared_symbols.len(),
        );
    }
    let mut inst_ports: Vec<HashMap<String, Vec<usize>>> = vec![HashMap::new(); insts.len()];
    let mut entry_links: Vec<(usize, String, usize)> = Vec::new(); // (child instance, entry name, node)
                                                                   // Q-418: (entry node, channel nodes, `Sheet entry … on …`) of the `Repeat(port)` entries, checked for pins on
                                                                   // the completed nets
    let mut repeat_pins: Vec<(usize, Vec<usize>, String)> = Vec::new();
    // bus sheet entries: (parent instance, child instance, entry name) – their elements join same-named net labels
    let mut bus_links: Vec<(usize, usize, String)> = Vec::new();
    // flat scope: the sheets with a port of a bus name
    let mut flat_buses: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    // net label nodes per (instance, label text as drawn)
    let mut labels_at: HashMap<(usize, String), Vec<usize>> = HashMap::new();

    let chan_des = |ch: &Channel, des: &str| match ch {
        Some((room, idx)) => channel_designator(&opts.channel_format, des, room, *idx),
        None => des.to_string(),
    };
    // designator of a component in one placement of its sheet: stored per placement when the file has that, else
    // the designator as drawn put through the channel format
    let inst_des = |inst: &Inst, sh: &Sheet, c: &SchObject| -> String {
        if !opts.instance_designators.is_empty() {
            if let Some(d) = c.props.get("UniqueID").and_then(|u| {
                opts.instance_designators
                    .get(&(inst.path.clone(), u.to_string()))
            }) {
                return d.clone();
            }
        }
        chan_des(
            &inst.channel,
            &sh.children(c.id)
                .find(|o| o.kind == SchKind::Designator)
                .map(|o| o.text.clone())
                .unwrap_or_default(),
        )
    };
    let inst_unit = |inst: &Inst, c: &SchObject| -> i32 {
        if opts.instance_units.is_empty() {
            return c.current_part;
        }
        c.props
            .get("UniqueID")
            .and_then(|u| opts.instance_units.get(&(inst.path.clone(), u.to_string())))
            .copied()
            .unwrap_or(c.current_part)
    };
    // duplicate designators: the first component in compile order (document order, then instance) keeps the name
    let mut order: Vec<usize> = (0..insts.len()).collect();
    order.sort_by_key(|&ii| (insts[ii].sheet, ii));
    let mut first: HashMap<String, (String, Vec<i32>)> = HashMap::new(); // designator → (lib reference, part ids)
    let mut dropped: std::collections::HashSet<(usize, SchId)> = std::collections::HashSet::new();
    // designators of channel instances (auto net names prefer the other pins)
    let mut chan_set: std::collections::HashSet<String> = std::collections::HashSet::new();
    for &ii in &order {
        let sh = sheets[insts[ii].sheet].sheet;
        for c in sh.of_kind(SchKind::Component) {
            let des = inst_des(&insts[ii], sh, c);
            if des.is_empty() {
                continue;
            }
            if insts[ii].channel.is_some() {
                chan_set.insert(des.clone());
            }
            let unit = inst_unit(&insts[ii], c);
            match first.get_mut(&des) {
                None => {
                    first.insert(des, (c.name.clone(), vec![unit]));
                }
                Some((lib, parts))
                    if (*lib == c.name || opts.units_by_designator) && !parts.contains(&unit) =>
                {
                    parts.push(unit)
                }
                Some(_) => {
                    dropped.insert((ii, c.id));
                    nl.duplicates
                        .push((des, sheets[insts[ii].sheet].doc.to_string()));
                }
            }
        }
    }
    // bus runs (positional buses): per run the bus-named things on it as (instance whose labels carry the members,
    // member names in order, design-wide)
    let mut bus_runs: Vec<BusRun> = Vec::new();
    // Q-044: the placed parts in compile order – (physical designator, instance, component object)
    let mut placed: Vec<(String, usize, SchId)> = Vec::new();
    // nodes of wires and net identifiers: a pin whose net holds none of them and no other pin touches nothing
    let mut touch_nodes: Vec<usize> = Vec::new();
    let mut first_inst_of_sheet: std::collections::HashSet<usize> = Default::default();
    let mut wire_uids: Vec<(String, usize)> = Vec::new();
    // Q-054: Parameter Set directives – (node of what they touch, instance, object, parameters, labelled bus) –
    // and the labelled buses: (label as drawn, member net names of that placement)
    type DirRaw = (
        Option<usize>,
        usize,
        SchId,
        Vec<(String, String)>,
        Option<usize>,
        Vec<(SchId, String, String)>,
        Option<HarnessRaw>,
    );
    // Q-303: the signal harness a directive with rules is on – (nodes at the entries in rule order, nested, open end)
    type HarnessRaw = (Vec<usize>, bool, bool);
    let mut dir_raw: Vec<DirRaw> = Vec::new();
    // objects whose damaged size or place puts a connection point outside the coordinate range
    let mut out_of_range: Vec<String> = Vec::new();
    let mut bus_raw: Vec<(String, Vec<String>)> = Vec::new();
    // Q-487: the named signal harnesses: (net label on the harness, nodes at the entries)
    let mut harness_raw: Vec<(String, Vec<usize>)> = Vec::new();
    // what was measured of net classes was measured on one sheet
    let one_sheet = insts.len() == 1;
    let mut harness_notes: Vec<String> = Vec::new();
    // Q-233: (node, sheet, object) of what carries a net, the same for pins with their designator and pads, and
    // (placement, object, member names as drawn) of the bus lines and bus entries
    let mut net_objects: Vec<(usize, usize, SchId)> = Vec::new();
    let mut pin_objects: Vec<(usize, usize, SchId, String, Vec<String>)> = Vec::new();
    let mut bus_objects: Vec<(usize, SchId, std::rc::Rc<Vec<String>>)> = Vec::new();
    // the same for the buses of KiCad: the nodes of the members
    let mut bus_nodes: Vec<(usize, SchId, std::rc::Rc<Vec<usize>>)> = Vec::new();
    for ii in 0..insts.len() {
        let si = insts[ii].sheet;
        let s = &sheets[si];
        let sh = s.sheet;
        let chan = insts[ii].channel.clone();
        if opts.higher_level_first && scope.is_hierarchical() {
            levels.push((d.0.len(), insts[ii].names.len()));
        }
        let wires: Vec<&SchObject> = sh
            .live()
            .filter(|o| o.kind == SchKind::Wire && o.points.len() >= 2)
            .collect();
        let wnode: Vec<usize> = wires.iter().map(|_| d.add()).collect();
        touch_nodes.extend(wnode.iter().copied());
        net_objects.extend(wires.iter().zip(&wnode).map(|(w, n)| (*n, si, w.id)));
        // Q-134: what this placement adds – its pins, identifiers and net labels (for `sole_labels`)
        let (pins_from, idents_from) = (pins.len(), idents.len());
        hidden_links.sheet_from(ii, idents_from);
        let mut label_nodes: Vec<(usize, SchId, String)> = Vec::new();
        if first_inst_of_sheet.insert(si) {
            for (wi, w) in wires.iter().enumerate() {
                if let Some(u) = w.props.get("UniqueID").filter(|u| !u.is_empty()) {
                    wire_uids.push((u.to_string(), wnode[wi]));
                }
            }
        }
        if opts.positional_buses {
            bus_runs.extend(kicad_bus_runs(sh, ii, &insts[ii], opts));
        } else {
            for k in [SchKind::Bus, SchKind::BusEntry] {
                let n = sh.of_kind(k).count();
                if n > 0 {
                    *nl.unsupported.entry(format!("{k:?}")).or_default() += n;
                }
            }
        }
        let mut at: HashMap<(Coord, Coord), Vec<usize>> = HashMap::new();
        let strict = opts.end_points_only;
        // `anywhere`: the object takes hold along a wire, not only at a wire end (matters with `end_points_only`)
        let mut attach = |d: &mut Dsu, node: usize, p: Point, anywhere: bool| {
            for (wi, w) in wires.iter().enumerate() {
                let hit = if strict && !anywhere {
                    w.points[0] == p || *w.points.last().unwrap() == p
                } else {
                    w.points.contains(&p)
                        || w.points.windows(2).any(|ab| on_segment(p, ab[0], ab[1]))
                };
                if hit {
                    d.union(node, wnode[wi]);
                }
            }
            let v = at.entry((p.x, p.y)).or_default();
            for &o in v.iter() {
                d.union(node, o);
            }
            v.push(node);
        };
        for (wi, w) in wires.iter().enumerate() {
            for p in [w.points[0], *w.points.last().unwrap()] {
                for (wj, w2) in wires.iter().enumerate() {
                    let meet = if strict {
                        w2.points[0] == p || *w2.points.last().unwrap() == p
                    } else {
                        w2.points.contains(&p)
                            || w2.points.windows(2).any(|ab| on_segment(p, ab[0], ab[1]))
                    };
                    if wi != wj && meet {
                        d.union(wnode[wi], wnode[wj]);
                    }
                }
            }
        }
        for j in sh.of_kind(SchKind::Junction) {
            let n = d.add();
            attach(&mut d, n, j.location, true);
            net_objects.push((n, si, j.id));
        }
        if opts.kicad_names.is_some() {
            // a no-connect flag joins nothing; it marks the net it sits on (see `kicad_auto_name`)
            for x in sh.of_kind(SchKind::NoErc) {
                let n = d.add();
                attach(&mut d, n, x.location, true);
                kflags.push(n);
            }
        }
        for c in sh.of_kind(SchKind::Component) {
            if dropped.contains(&(ii, c.id)) {
                continue;
            }
            let drawn = sh
                .children(c.id)
                .find(|o| o.kind == SchKind::Designator)
                .map(|o| o.text.clone())
                .unwrap_or_default();
            let des = inst_des(&insts[ii], sh, c);
            let unit = inst_unit(&insts[ii], c);
            // annotated = the designator as drawn, or the one stored for this placement when the file has those
            let shown = if opts.instance_designators.is_empty() {
                &drawn
            } else {
                &des
            };
            if shown.is_empty() || shown.ends_with('?') {
                nl.unannotated += 1;
            } else {
                placed.push((des.clone(), ii, c.id));
            }
            let pads = protel::pin_map(sh, c);
            for p in sh.children(c.id).filter(|o| {
                o.kind == SchKind::Pin
                    && (o.owner_part <= 0 || o.owner_part == unit)
                    && o.owner_display_mode == c.display_mode
            }) {
                let by_name = p.hidden && opts.kicad_names.is_none();
                let hidden_net = hidden_pins::net(sh, p).filter(|_| by_name);
                if by_name && hidden_net.is_none() {
                    continue; // on no net, whatever lies at its place (MEASURED)
                }
                let n = d.add();
                if let Some(net) = hidden_net {
                    names.push((n, power_rank, net.to_string()));
                    hidden_links.pin(ii, net, n);
                }
                match p.checked_pin_end() {
                    Some(_) if by_name => {}
                    Some(end) => attach(&mut d, n, end, false),
                    None => out_of_range.push(format!("{}: pin {} of {des}", s.doc, p.text)),
                }
                if opts.kicad_names.is_some() {
                    let letter = if c.part_count > 2 {
                        ((b'A' + (unit.clamp(1, 26) - 1) as u8) as char).to_string()
                    } else {
                        String::new()
                    };
                    // a pin name several pins of the symbol carry does not tell them apart
                    let twins = sh
                        .children(c.id)
                        .filter(|o| {
                            o.kind == SchKind::Pin
                                && o.name == p.name
                                && (o.owner_part <= 0 || o.owner_part == unit)
                                && o.owner_display_mode == c.display_mode
                        })
                        .count();
                    let shown = format!("{des}{letter}");
                    kref.entry((des.clone(), p.text.clone()))
                        .and_modify(|e| {
                            // a pin drawn in several units is named after the first of them
                            if shown < e.0 {
                                e.0 = shown.clone();
                            }
                        })
                        .or_insert_with(|| (shown.clone(), twins > 1));
                }
                pin_objects.push((n, si, p.id, des.clone(), pads_of_pin(&pads, &p.text)));
                pins.push((
                    n,
                    PinRef {
                        designator: des.clone(),
                        pin: p.text.clone(),
                        name: p.name.clone(),
                        sheet: s.doc.to_string(),
                        electrical: p.electrical,
                        object: Some(p.id),
                    },
                ));
            }
        }
        // the sheet's path as KiCad shows it: `/` for the root, `/Load/` below a sheet symbol named Load
        let kpath = format!(
            "/{}",
            insts[ii]
                .names
                .iter()
                .map(|n| format!("{n}/"))
                .collect::<String>()
        );
        let kdepth = insts[ii].names.len();
        // net identifiers: same name on the same sheet instance always connects
        fn ident(
            join: &mut HashMap<String, Vec<usize>>,
            names: &mut Vec<(usize, u8, String)>,
            ii: usize,
            n: usize,
            prio: u8,
            text: &str,
        ) {
            names.push((n, prio, text.to_string()));
            join.entry(format!("here:{ii}:{text}")).or_default().push(n);
        }
        // local names (net labels, ports in hierarchical scope) of a channel copy carry the room name
        let local = |text: &str| match &chan {
            Some((room, _)) if scope.is_hierarchical() && !text.is_empty() => {
                format!("{text}_{room}")
            }
            _ => text.to_string(),
        };
        for o in sh.power_ports() {
            let n = d.add();
            // a power symbol connects like a pin; a design-wide label like a label
            attach(
                &mut d,
                n,
                o.location,
                o.props.get("KiCadKind") == Some("global_label"),
            );
            ident(&mut join, &mut names, ii, n, power_rank, &o.text);
            knames.push((n, (0, 0), kicad_escape(&o.text)));
            idents.push((n, "Power Port", o.text.clone()));
            net_objects.push((n, si, o.id));
            if scope != Scope::StrictHierarchical {
                join.entry(format!("pwr:{}", o.text)).or_default().push(n);
            }
        }
        for o in sh
            .of_kind(SchKind::PowerPort)
            .filter(|o| o.is_off_sheet_connector())
        {
            // Q-400: names the net after its labels, like a port
            let n = d.add();
            attach(&mut d, n, o.location, true);
            names.push((n, 3, local(&o.text)));
            knames.push((n, (3, kdepth), format!("{kpath}{}", kicad_escape(&o.text))));
            idents.push((n, off_sheet::KIND, o.text.clone()));
            net_objects.push((n, si, o.id));
            off_sheet_links.connector(connector_group[ii], &o.text, n);
        }
        let mut own_labels: Vec<(usize, &str)> = Vec::new();
        for o in sh.of_kind(SchKind::NetLabel) {
            let n = d.add();
            attach(&mut d, n, o.location, true);
            label_nodes.push((n, o.id, o.text.clone()));
            own_labels.push((n, o.text.as_str()));
            ident(&mut join, &mut names, ii, n, 1, &local(&o.text));
            knames.push((n, (2, kdepth), format!("{kpath}{}", kicad_escape(&o.text))));
            idents.push((n, "Net Label", o.text.clone()));
            net_objects.push((n, si, o.id));
            labels_at.entry((ii, o.text.clone())).or_default().push(n);
            if scope == Scope::Global {
                join.entry(format!("lbl:{}", o.text)).or_default().push(n);
            }
        }
        // only a hierarchical scope has channels
        if opts.sheet_numbers && (chan.is_none() || !scope.is_hierarchical()) {
            numbers.sheet(ii, sh, own_labels.into_iter());
        }
        for o in sh.of_kind(SchKind::Port) {
            let n = d.add();
            if opts.sheet_numbers {
                numbers.port(n, ii);
            }
            if port_far_end(o).is_none() {
                out_of_range.push(format!("{}: the far end of port {}", s.doc, o.name));
            }
            for p in port_points(o) {
                attach(&mut d, n, p, true);
            }
            ident(&mut join, &mut names, ii, n, 3, &local(&o.name));
            knames.push((n, (3, kdepth), format!("{kpath}{}", kicad_escape(&o.name))));
            idents.push((n, "Port", o.name.clone()));
            net_objects.push((n, si, o.id));
            off_sheet_links.port(connector_group[ii], &o.name, n);
            match scope {
                s if s.is_hierarchical() => {
                    inst_ports[ii].entry(o.name.clone()).or_default().push(n)
                }
                _ => join.entry(format!("port:{}", o.name)).or_default().push(n),
            }
            if scope == Scope::Flat && bus_elements(&o.name).is_some() {
                flat_buses.entry(o.name.clone()).or_default().insert(ii);
            }
        }
        // (node, name as drawn, port, placements) of the entries `Repeat(port)`
        let mut repeat_entries: Vec<(usize, String, String, &[usize])> = Vec::new();
        for sym in sh.of_kind(SchKind::SheetSymbol) {
            let placements = insts[ii]
                .children
                .get(&sym.id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            for e in sh
                .children(sym.id)
                .filter(|o| o.kind == SchKind::SheetEntry)
            {
                let Some(p) = sheet_entry_point(sh, e) else {
                    if sym.corner.is_some() {
                        out_of_range.push(format!("{}: sheet entry {}", s.doc, e.name));
                    }
                    continue;
                };
                let n = d.add();
                attach(&mut d, n, p, false);
                names.push((n, 4, e.name.clone()));
                knames.push((n, (4, kdepth), format!("{kpath}{}", kicad_escape(&e.name))));
                idents.push((n, "Sheet Entry", e.name.clone()));
                if !scope.is_hierarchical() {
                    continue;
                }
                let numbered = |ci: &usize| insts[*ci].repeat_number.is_some();
                let repeated = placement::repeated_entry(&e.name)
                    .filter(|_| !placements.is_empty() && placements.iter().all(numbered));
                if let Some(port) = repeated {
                    repeat_entries.push((n, e.name.clone(), port.to_string(), placements));
                    continue;
                }
                for &ci in placements {
                    entry_links.push((ci, e.name.clone(), n));
                    if bus_elements(&e.name).is_some() {
                        bus_links.push((ii, ci, e.name.clone()));
                    }
                }
            }
        }
        if opts.sheet_numbers {
            for (p, elements) in sheet_number::taps(sh) {
                // looked up, not attached: wires that cross there stay apart
                let wire = wires.iter().position(|w| on_line(w, p));
                let pin = || at.get(&(p.x, p.y)).and_then(|v| v.first().copied());
                if let Some(n) = wire.map(|w| wnode[w]).or_else(pin) {
                    numbers.tap(n, ii, elements);
                }
            }
        }
        // Q-418, MEASURED: the label on the wire of an entry `Repeat(port)` with the number of the channel is the net of
        // that channel (`STK` → `STK1`, `STK2` …), with or without a bus; without a label every channel is on its own
        for (n, drawn, port, placements) in repeat_entries {
            let entry_root = d.find(n);
            let labels: Vec<&str> = label_nodes
                .iter()
                .filter(|(l, _, text)| d.find(*l) == entry_root && bus_elements(text).is_none())
                .map(|(_, _, text)| text.as_str())
                .filter(|text| !text.is_empty())
                .collect();
            let on_wire: Vec<&SchObject> = wires
                .iter()
                .zip(&wnode)
                .filter(|(_, w)| d.find(**w) == entry_root)
                .map(|(w, _)| *w)
                .collect();
            let members = cross::entry_members(sh, |p| on_wire.iter().any(|w| on_line(w, p)));
            let mut elements: Vec<String> = Vec::new();
            let mut channel_nodes: Vec<usize> = Vec::new();
            for &ci in placements {
                let number = insts[ci].repeat_number.unwrap_or_default();
                for label in &labels {
                    let element = format!("{label}{number}");
                    let node = d.add();
                    ident(&mut join, &mut names, ii, node, 1, &local(&element));
                    idents.push((node, "Net Label", element.clone()));
                    labels_at
                        .entry((ii, element.clone()))
                        .or_default()
                        .push(node);
                    entry_links.push((ci, port.clone(), node));
                    channel_nodes.push(node);
                    elements.push(element);
                }
            }
            let off_bus: Vec<&str> = elements
                .iter()
                .filter(|e| !members.is_empty() && !members.contains(*e))
                .map(String::as_str)
                .collect();
            let mut notes: Vec<(u8, String)> = Vec::new();
            let mut say = |level: u8, what: String| {
                notes.push((level, format!("Sheet entry {drawn} on {}{what}", s.doc)));
            };
            // every channel has the same sheet
            let child = placements.first().map(|ci| &sheets[insts[*ci].sheet]);
            let ports: Vec<&str> = child
                .iter()
                .flat_map(|c| c.sheet.of_kind(SchKind::Port))
                .map(|p| p.name.as_str())
                .collect();
            let to = child.map_or("", |c| c.doc);
            // UNVERIFIED: whether the reference tool connects these two
            let other_case = |p: &&&str| p.to_lowercase() == port.to_lowercase();
            if bus_elements(&port).is_some() {
                say(
                    1,
                    format!(": the port {port} is a bus, its nets are connected to no channel"),
                );
            } else if !ports.contains(&port.as_str()) {
                say(
                    1,
                    match ports.iter().find(other_case) {
                        Some(p) => format!(
                            " is not connected to the port {p} of {to}: upper and lower case differ"
                        ),
                        None => format!(": {to} has no port {port}"),
                    },
                );
            }
            if elements.is_empty() {
                say(
                    2,
                    " connects no channel: its wire needs a net label without a number".into(),
                );
            } else if !off_bus.is_empty() {
                let nets = off_bus.join(", ");
                say(
                    1,
                    format!(": the bus on its wire does not have the nets {nets}"),
                );
            }
            // the wire stands for these nets like a bus, not for a net of its label; which of its pins no channel
            // holds is decided once names and sheet entries have joined everything (below)
            let carries_pins = pins[pins_from..]
                .iter()
                .any(|(p, _)| d.find(*p) == entry_root);
            if !elements.is_empty() {
                repeat_pins.push((
                    n,
                    channel_nodes,
                    format!("Sheet entry {drawn} on {}", s.doc),
                ));
            }
            for note in notes {
                if !placing_notes.contains(&note) {
                    placing_notes.push(note);
                }
            }
            if !elements.is_empty() && !carries_pins {
                let elements = std::rc::Rc::new(elements);
                net_objects.retain(|(o, sheet, id)| {
                    let on_entry = *sheet == si && d.find(*o) == entry_root;
                    if on_entry {
                        bus_objects.push((ii, *id, elements.clone()));
                    }
                    !on_entry
                });
            }
        }
        // Q-134: the pins whose local net (drawn on this sheet, before names join anything) holds no other pin, one
        // net label and no other identifier
        {
            let mut pins_in: HashMap<usize, usize> = HashMap::new();
            for (n, _) in &pins[pins_from..] {
                *pins_in.entry(d.find(*n)).or_default() += 1;
            }
            let mut labels_in: HashMap<usize, Vec<(SchId, String)>> = HashMap::new();
            for (n, id, text) in &label_nodes {
                labels_in
                    .entry(d.find(*n))
                    .or_default()
                    .push((*id, text.clone()));
            }
            let mut others_in: HashSet<usize> = HashSet::new();
            for (n, kind, _) in &idents[idents_from..] {
                if *kind != "Net Label" {
                    others_in.insert(d.find(*n));
                }
            }
            for (n, pr) in &pins[pins_from..] {
                let r = d.find(*n);
                if let (Some(obj), Some([l]), Some(1)) = (
                    pr.object,
                    labels_in.get(&r).map(Vec::as_slice),
                    pins_in.get(&r),
                ) {
                    if !others_in.contains(&r) {
                        nl.sole_labels
                            .entry((s.doc.to_string(), obj))
                            .or_insert_with(|| l.clone());
                    }
                }
            }
        }
        // Q-233: the bus lines and bus entries of this placement with the members their names list
        if !opts.positional_buses {
            bus_objects.extend(cross::buses(sh).into_iter().map(|(o, m)| (ii, o, m)));
        }
        // Q-054: directives and labelled buses of this placement. A directive names what it touches without
        // connecting anything (two wires crossing under it stay apart).
        if opts.class_gen.any() {
            let on_obj = on_line;
            let buses: Vec<&SchObject> = if opts.positional_buses {
                Vec::new()
            } else {
                sh.live()
                    .filter(|o| o.kind == SchKind::Bus && o.points.len() >= 2)
                    .collect()
            };
            let grp = bus_groups(&buses);
            let mut bus_of_group: HashMap<usize, usize> = HashMap::new();
            let mut labels: Vec<&SchObject> = sh
                .of_kind(SchKind::NetLabel)
                .filter(|o| bus_elements(&o.text).is_some())
                .collect();
            labels.sort_by(|a, b| natural(&a.text, &b.text));
            for l in labels {
                let Some(bi) = buses.iter().position(|b| on_obj(b, l.location)) else {
                    continue;
                };
                bus_of_group.entry(grp[bi]).or_insert_with(|| {
                    bus_raw.push((
                        l.text.clone(),
                        bus_elements(&l.text)
                            .unwrap_or_default()
                            .iter()
                            .map(|e| local(e))
                            .collect(),
                    ));
                    bus_raw.len() - 1
                });
            }
            let node_at = |p: Point| {
                wires
                    .iter()
                    .position(|w| on_obj(w, p))
                    .map(|wi| wnode[wi])
                    .or_else(|| at.get(&(p.x, p.y)).and_then(|v| v.first().copied()))
            };
            // Q-487: a net label on a signal harness names the net class of the harness
            if opts.class_gen.net_harness {
                for l in sh.of_kind(SchKind::NetLabel) {
                    let Some(h) = harness::at(sh, l.location, &on_obj) else {
                        continue;
                    };
                    let why = if !one_sheet {
                        "in a design of several sheets"
                    } else if h.nested {
                        "of a harness that holds another harness"
                    } else {
                        if h.out_of_range > 0 {
                            out_of_range.push(harness::left_out(s.doc, h.out_of_range));
                        }
                        let nodes = h.entries.iter().filter_map(|e| node_at(e.1)).collect();
                        harness_raw.push((l.text.trim().to_string(), nodes));
                        continue;
                    };
                    harness_notes.push(format!(
                        "Harness {} on {}: the net class {why} is not known, none is made",
                        l.text.trim(),
                        s.doc
                    ));
                }
            }
            for o in sh.of_kind(SchKind::ParameterSet) {
                let p = o.location;
                let node = node_at(p);
                let bus = buses
                    .iter()
                    .position(|b| on_obj(b, p))
                    .and_then(|bi| bus_of_group.get(&grp[bi]).copied());
                let params: Vec<(String, String)> = sh
                    .children(o.id)
                    .filter(|c| c.kind == SchKind::Parameter)
                    .map(|c| (c.name.clone(), c.text.clone()))
                    .collect();
                // Q-173: rule parameters (Name=Rule, text with RULEKIND) and their UniqueIDs
                let rules: Vec<(SchId, String, String)> = sh
                    .children(o.id)
                    .filter(|c| {
                        c.kind == SchKind::Parameter && c.name.trim().eq_ignore_ascii_case("Rule")
                    })
                    .map(|c| {
                        (
                            c.id,
                            c.props.get("UniqueID").unwrap_or("").to_string(),
                            c.text.clone(),
                        )
                    })
                    .collect();
                let on_harness = if node.is_some() || bus.is_some() {
                    None
                } else {
                    harness::at(sh, p, &on_obj).map(|h| {
                        // a rule or a class name of the directive uses the entries (PR 200 r1-3)
                        let class = one_sheet
                            && opts.class_gen.net_manual
                            && classes::class_name(&params).is_some();
                        if h.out_of_range > 0 && (class || !rules.is_empty()) {
                            out_of_range.push(harness::left_out(s.doc, h.out_of_range));
                        }
                        let nodes = h.entries.iter().filter_map(|e| node_at(e.1)).collect();
                        (nodes, h.nested, h.open_end)
                    })
                };
                dir_raw.push((node, ii, o.id, params, bus, rules, on_harness));
            }
        }
        // Q-402: an active Generic No ERC marker (Suppress All Violations) marks what is at its point – every wire
        // through it and every pin / identifier that connects exactly there. It joins nothing. A marker that
        // suppresses only specific violations (no `SuppressAll=T`) is not honoured yet (P-schematic-0114).
        for x in sh.of_kind(SchKind::NoErc).filter(|x| {
            x.props.get("IsActive") == Some("T") && x.props.get("SuppressAll") == Some("T")
        }) {
            let p = x.location;
            for (wi, w) in wires.iter().enumerate() {
                if w.points.contains(&p)
                    || w.points.windows(2).any(|ab| on_segment(p, ab[0], ab[1]))
                {
                    no_erc_nodes.push(wnode[wi]);
                }
            }
            if let Some(v) = at.get(&(p.x, p.y)) {
                no_erc_nodes.extend(v.iter().copied());
            }
        }
    }
    if opts.positional_buses {
        // one node per (placement, member name), tied to the labels of that name there
        let mut member: HashMap<(usize, String), usize> = HashMap::new();
        for run in &bus_runs {
            let width = run.ports.iter().map(|p| p.members.len()).max().unwrap_or(0);
            let mut here = Vec::new();
            for k in 0..width {
                let mut first: Option<usize> = None;
                for port in &run.ports {
                    let Some(name) = port.members.get(k) else {
                        continue;
                    };
                    let n = *member
                        .entry((port.inst, name.clone()))
                        .or_insert_with(|| d.add());
                    if port.global {
                        join.entry(format!("pwr:{name}")).or_default().push(n);
                    }
                    if !port.pin {
                        here.push(n);
                    }
                    if opts.kicad_names.is_some() && !port.pin {
                        // a member of a labelled bus is named like a label of that name on the bus's sheet
                        let names = &insts[port.inst].names;
                        knames.push((
                            n,
                            if port.global {
                                (0, 0)
                            } else {
                                (port.rank, names.len())
                            },
                            if port.global {
                                kicad_escape(name)
                            } else {
                                format!(
                                    "/{}{}",
                                    names.iter().map(|n| format!("{n}/")).collect::<String>(),
                                    kicad_escape(name)
                                )
                            },
                        ));
                    }
                    match first {
                        Some(f) => d.union(f, n),
                        None => first = Some(n),
                    }
                }
            }
            let here = std::rc::Rc::new(here);
            let objects = run.objects.iter().map(|o| (run.inst, *o, here.clone()));
            bus_nodes.extend(objects);
        }
        for ((inst, name), n) in &member {
            if let Some(v) = labels_at.get(&(*inst, name.clone())) {
                for &l in v {
                    d.union(*n, l);
                }
            }
        }
    }
    for nodes in join.values() {
        for w in nodes.windows(2) {
            d.union(w[0], w[1]);
        }
    }
    off_sheet_links.join(&mut d);
    hidden_links.join(&mut d, &idents, scope);
    // R2 bus: a sheet entry / port named like `D[0..7]` carries the signals D0 … D7 between the parent and the child
    // sheet (hierarchical scope), or between all sheets with a port of that name (flat scope) – each element joins the
    // net labels of that name on them (in global scope same-named labels connect anyway)
    let buses = bus_links
        .iter()
        .map(|(pi, ci, name)| (vec![*pi, *ci], name))
        .chain(
            flat_buses
                .iter()
                .map(|(name, on)| (on.iter().copied().collect(), name)),
        );
    for (on, name) in buses.filter(|_| !opts.positional_buses) {
        for elem in bus_elements(name).unwrap_or_default() {
            let mut nodes: Vec<usize> = Vec::new();
            for inst in &on {
                if let Some(v) = labels_at.get(&(*inst, elem.clone())) {
                    nodes.extend(v.iter().copied());
                }
            }
            for w in nodes.windows(2) {
                d.union(w[0], w[1]);
            }
        }
    }
    for (ci, name, n) in entry_links {
        if let Some(ports) = inst_ports[ci].get(&name) {
            for &p in ports {
                d.union(n, p);
            }
        }
    }
    // Q-418: the pins on the completed net of a `Repeat(port)` entry's wire, unless that net is a channel's
    for (entry, channels, prefix) in repeat_pins {
        let root = d.find(entry);
        if channels.iter().any(|c| d.find(*c) == root) {
            continue;
        }
        let mut on: Vec<String> = Vec::new();
        for (n, p) in &pins {
            if d.find(*n) == root {
                on.push(format!("{}-{}", p.designator, p.pin));
            }
        }
        if on.is_empty() {
            continue;
        }
        on.sort();
        on.dedup();
        let on = on.join(", ");
        let note = (
            1,
            format!("{prefix}: the net of its wire has the pins {on}, which are connected to no channel"),
        );
        if !placing_notes.contains(&note) {
            placing_notes.push(note);
        }
    }
    // 0 for every node without the option
    let level = |n: usize| match levels.partition_point(|(first, _)| *first <= n) {
        0 => 0,
        i => levels[i - 1].1,
    };
    let mut pin_level: HashMap<(String, String), usize> = HashMap::new();
    if opts.higher_level_first {
        for (n, p) in &pins {
            let l = pin_level
                .entry((p.designator.clone(), p.pin.clone()))
                .or_insert(usize::MAX);
            *l = level(*n).min(*l);
        }
    }
    let mut groups: BTreeMap<usize, Vec<PinRef>> = BTreeMap::new();
    // Q-044: net root of every pin, first pin of a (designator, pin) wins like in the nets
    let mut pin_root: HashMap<(String, String), usize> = HashMap::new();
    for (n, p) in pins {
        let r = d.find(n);
        pin_root
            .entry((p.designator.clone(), p.pin.clone()))
            .or_insert(r);
        groups.entry(r).or_default().push(p);
    }
    touch_nodes.extend(names.iter().map(|(n, _, _)| *n));
    let touched: std::collections::HashSet<usize> =
        touch_nodes.iter().map(|n| d.find(*n)).collect();
    let mut pins_in_root: HashMap<usize, usize> = HashMap::new();
    // an Off Sheet Connector whose name (as drawn) is on several different nets names none of them (hierarchical
    // scope); a port does name each of them (MEASURED: two nets of one name)
    let raw: HashMap<usize, String> = idents.iter().map(|(n, _, t)| (*n, t.clone())).collect();
    // the project's options: ports name nets when allowed, sheet entries wires without a pin
    let mut without_name: HashSet<usize> = idents
        .iter()
        .filter(|(n, kind, _)| match *kind {
            "Port" => !opts.port_names,
            "Sheet Entry" => {
                !opts.entry_names || scope.is_hierarchical() || groups.contains_key(&d.find(*n))
            }
            _ => false,
        })
        .map(|(n, _, _)| *n)
        .collect();
    without_name.extend(hidden_links.named_by_others(&mut d, &idents));
    let ports: HashSet<usize> = idents
        .iter()
        .filter(|(_, kind, _)| *kind == "Port")
        .map(|(n, _, _)| *n)
        .collect();
    let mut nets_of_name: HashMap<&str, std::collections::BTreeSet<usize>> = HashMap::new();
    if scope.is_hierarchical() {
        for (n, prio, _) in &names {
            if *prio >= 3 {
                if let Some(t) = raw.get(n) {
                    nets_of_name
                        .entry(t.as_str())
                        .or_default()
                        .insert(d.find(*n));
                }
            }
        }
    }
    let shared: std::collections::HashSet<usize> = names
        .iter()
        .filter(|(n, prio, _)| {
            *prio >= 3
                && !ports.contains(n)
                && raw
                    .get(n)
                    .and_then(|t| nets_of_name.get(t.as_str()))
                    .is_some_and(|s| s.len() > 1)
        })
        .map(|(n, _, _)| *n)
        .collect();
    let mut id_of: HashMap<usize, Vec<(&'static str, String)>> = HashMap::new();
    for (n, k, t) in idents {
        let r = d.find(n);
        id_of.entry(r).or_default().push((k, t));
    }
    // (rank, level, name, its node)
    let mut found: HashMap<usize, (u8, usize, String, usize)> = HashMap::new();
    for (n, prio, name) in names {
        if name.is_empty() || shared.contains(&n) || without_name.contains(&n) {
            continue;
        }
        let r = d.find(n);
        let at = (prio, level(n));
        let better = found
            .get(&r)
            .is_none_or(|(p, l, m, _)| at < (*p, *l) || (at == (*p, *l) && first_name(&name, m)));
        if better {
            found.insert(r, (at.0, at.1, name, n));
        }
    }
    let mut best: HashMap<usize, (u8, String)> = found
        .into_iter()
        .map(|(r, (prio, _, name, n))| {
            let power = || {
                id_of
                    .get(&r)
                    .is_some_and(|v| v.iter().any(|(kind, _)| *kind == "Power Port"))
            };
            let name = match numbers.of(n, &mut d) {
                Some(number) if !power() => sheet_number::with_number(&name, number),
                _ => name,
            };
            (r, (prio, name))
        })
        .collect();
    if opts.kicad_names.is_some() {
        best.clear();
        let mut kbest: HashMap<usize, ((u8, usize), String)> = HashMap::new();
        for (n, prio, name) in knames {
            let r = d.find(n);
            match kbest.get(&r) {
                Some((p, m)) if (*p, m.as_str()) <= (prio, name.as_str()) => {}
                _ => {
                    kbest.insert(r, (prio, name));
                }
            }
        }
        best = kbest.into_iter().map(|(r, (p, n))| (r, (p.0, n))).collect();
    }
    let kflagged: HashSet<usize> = kflags.iter().map(|n| d.find(*n)).collect();
    let no_erc_roots: HashSet<usize> = no_erc_nodes.iter().map(|n| d.find(*n)).collect();
    let mut name_of_root: HashMap<usize, String> =
        best.iter().map(|(r, (_, n))| (*r, n.clone())).collect();
    // nets that go to the board only with a second pad, by their first pin
    let mut not_kept: HashMap<usize, (String, String)> = HashMap::new();
    for (r, mut ps) in groups {
        ps.sort_by(|a, b| natural(&a.designator, &b.designator).then(natural(&a.pin, &b.pin)));
        ps.dedup_by(|a, b| a.designator == b.designator && a.pin == b.pin);
        pins_in_root.insert(r, ps.len());
        let (named, name) = match best.get(&r) {
            Some((_, n)) => (true, n.clone()),
            None if opts.kicad_names.is_some() => (
                false,
                kicad_auto_name(
                    &ps,
                    &kref,
                    kflagged.contains(&r),
                    opts.kicad_names.unwrap_or(0),
                ),
            ),
            None => {
                // RefEDA's auto name: pins of single (non-channel) parts first, then natural order with digit runs
                // AFTER other characters ("SIG_LINE" < "SIG1B") – fits every auto-named net of the 3 corpus
                // projects' RefEDA netlists (116 nets; the plain natural first pin missed 3 on the multi-channel
                // project)
                let sheet_level = |p: &PinRef| {
                    pin_level
                        .get(&(p.designator.clone(), p.pin.clone()))
                        .copied()
                };
                let p = ps
                    .iter()
                    .min_by(|a, b| {
                        sheet_level(a)
                            .cmp(&sheet_level(b))
                            .then(
                                chan_set
                                    .contains(&a.designator)
                                    .cmp(&chan_set.contains(&b.designator)),
                            )
                            .then(natural_digits_last(&a.designator, &b.designator))
                            .then(first_pin(&a.pin, &b.pin))
                    })
                    .unwrap_or(&ps[0]);
                (false, format!("Net{}_{}", p.designator, p.pin))
            }
        };
        let identifiers = id_of.remove(&r).unwrap_or_default();
        name_of_root.insert(r, name.clone());
        let net = Net {
            name,
            named,
            pins: ps,
            identifiers,
            no_erc: no_erc_roots.contains(&r),
        };
        if !opts.single_pin_nets && !net.kept_with_one_pin() {
            let first = (net.pins[0].designator.clone(), net.pins[0].pin.clone());
            not_kept.insert(r, first);
        }
        nl.nets.push(net);
    }
    nl.nets.sort_by(|a, b| a.name.cmp(&b.name));
    // "Allow Single Pin Nets": every pin of a net counts, one that touches nothing too
    let every_pin = opts.single_pin_nets && opts.kicad_names.is_none();
    // Q-044: the physical components
    let mut nets_on_pins: HashMap<String, Vec<String>> = HashMap::new();
    let mut comps: BTreeMap<String, CompiledComponent> = BTreeMap::new();
    // (designator, pad) → net root
    let mut pad_root: HashMap<(String, String), usize> = HashMap::new();
    for (des, ii, cid) in placed {
        let s = &sheets[insts[ii].sheet];
        let sh = s.sheet;
        let Some(c) = sh.get(cid) else { continue };
        let uid = format!(
            "{}\\{}",
            insts[ii].link,
            c.props.get("UniqueID").unwrap_or_default()
        );
        let kind = [
            "ComponentKindVersion3",
            "ComponentKindVersion2",
            "ComponentKind",
        ]
        .iter()
        .find_map(|k| c.props.get_i64(k))
        .map(tr_model::ComponentKind::from_code)
        .unwrap_or_default();
        if kind == tr_model::ComponentKind::Graphical {
            continue;
        }
        // pads of every visible pin: the pad of the pin's own name, or what the footprint model's pin map says
        let map = protel::pin_map(sh, c);
        let mut part_pins: Vec<(String, Option<String>)> = Vec::new();
        for p in sh
            .children(c.id)
            .filter(|o| o.kind == SchKind::Pin && sh.child_visible(o))
        {
            let root = pin_root.get(&(des.clone(), p.text.clone())).copied();
            // Q-487: also of a pin that nothing touches (`NetR1_1`)
            let named = nets_on_pins.entry(des.clone()).or_default();
            named.extend(root.and_then(|r| name_of_root.get(&r).cloned()));
            let root = root.filter(|r| {
                every_pin || touched.contains(r) || pins_in_root.get(r).copied().unwrap_or(0) > 1
            });
            let net = root.and_then(|r| name_of_root.get(&r).cloned());
            for pad in pads_of_pin(&map, &p.text) {
                if let Some(r) = root {
                    pad_root.entry((des.clone(), pad.clone())).or_insert(r);
                }
                part_pins.push((pad, net.clone()));
            }
        }
        let mut facts = protel::sheet_facts(sh, s.doc, c);
        facts.parts.push(PartFacts {
            doc: s.doc.to_string(),
            id: cid,
            current: c.current_part,
            pins: sh
                .children(c.id)
                .filter(|o| o.kind == SchKind::Pin && sh.child_visible(o))
                .map(|o| (o.name.clone(), o.text.clone(), o.id))
                .collect(),
        });
        match comps.get_mut(&des) {
            Some(e) => {
                // a further part of a multi-part component
                e.back.designators.extend(facts.designators);
                e.back.designator_locked |= facts.designator_locked;
                e.back.comments.extend(facts.comments);
                e.back.models.extend(facts.models);
                e.back.parts.extend(facts.parts);
                e.back.params.extend(facts.params);
                e.uid_path = uid.clone();
                e.uid_paths.push(uid);
                e.objects.push((s.doc.to_string(), cid));
                for (pin, net) in part_pins {
                    if !e.pins.iter().any(|(p, _)| *p == pin) {
                        e.pins.push((pin, net));
                    }
                }
            }
            None => {
                let (mut footprint, mut footprint_library) = protel::footprint_model(sh, c);
                if opts.footprint_field && footprint.is_empty() {
                    // a KiCad symbol names its footprint in a field: `library:name`
                    let field = sh
                        .children(c.id)
                        .find(|o| o.kind == SchKind::Parameter && o.name == "Footprint")
                        .map(|o| o.text.trim().to_string())
                        .unwrap_or_default();
                    match field.split_once(':') {
                        Some((l, f)) => {
                            footprint = f.to_string();
                            footprint_library = l.to_string();
                        }
                        None => footprint = field,
                    }
                }
                comps.insert(
                    des.clone(),
                    CompiledComponent {
                        designator: des,
                        source_designator: sh
                            .children(c.id)
                            .find(|o| o.kind == SchKind::Designator)
                            .map(|o| o.text.clone())
                            .unwrap_or_default(),
                        uid_path: uid.clone(),
                        uid_paths: vec![uid],
                        hierarchy: insts[ii].names.clone(),
                        comment: protel::comment_of(sh, c),
                        footprint,
                        footprint_library,
                        lib_reference: c.name.clone(),
                        description: c
                            .props
                            .get("ComponentDescription")
                            .unwrap_or_default()
                            .to_string(),
                        kind,
                        doc: s.doc.to_string(),
                        objects: vec![(s.doc.to_string(), cid)],
                        pins: part_pins,
                        back: facts,
                        parameters: sh
                            .children(c.id)
                            .filter(|o| o.kind == SchKind::Parameter)
                            .map(|o| (o.name.clone(), o.text.clone()))
                            .collect(),
                    },
                );
            }
        }
    }
    let mut nets_on_pins: Vec<Vec<String>> = comps
        .keys()
        .map(|des| nets_on_pins.remove(des).unwrap_or_default())
        .collect();
    // Q-233: the place of every component by its designator, which is unique until the board-level ones are applied
    let number_of: HashMap<String, usize> = comps.keys().cloned().zip(0..).collect();
    nl.components = comps.into_values().collect();
    // sheet objects that stand for more than one physical component (Q-050: no change goes back through them)
    let mut users: HashMap<(String, SchId), usize> = HashMap::new();
    for c in &nl.components {
        for o in &c.objects {
            *users.entry(o.clone()).or_default() += 1;
        }
    }
    for c in &mut nl.components {
        c.back.shared = c.designator != c.source_designator
            || c.objects
                .iter()
                .any(|o| users.get(o).copied().unwrap_or(0) > 1);
    }
    // single-pin nets that are not kept (`Net::kept_with_one_pin`): not transferred unless the project allows them
    // (counted in pads – one pin may feed several)
    if !not_kept.is_empty() {
        let root = |c: &CompiledComponent, pad: &(String, Option<String>)| {
            pad.1.as_ref()?;
            let key = (c.designator.clone(), pad.0.clone());
            pad_root.get(&key).copied()
        };
        let mut pads_of_root: HashMap<usize, usize> = HashMap::new();
        for c in &nl.components {
            for r in c.pins.iter().filter_map(|pad| root(c, pad)) {
                *pads_of_root.entry(r).or_default() += 1;
            }
        }
        not_kept.retain(|r, _| pads_of_root.get(r) == Some(&1));
        for c in &mut nl.components {
            let mut pins = std::mem::take(&mut c.pins);
            for pad in &mut pins {
                if root(c, pad).is_some_and(|r| not_kept.contains_key(&r)) {
                    pad.1 = None;
                }
            }
            c.pins = pins;
        }
        nl.not_on_board = not_kept.into_values().collect();
    }
    for c in &mut nl.components {
        c.pins.sort_by(|a, b| natural(&a.0, &b.0));
    }
    // Q-233: the objects of the sheets with their nets (a pin that touches nothing has none)
    for (n, si, object) in net_objects {
        let r = d.find(n);
        let net = name_of_root.get(&r).cloned();
        nl.links.push(cross::SheetLink {
            doc: sheets[si].doc.to_string(),
            object,
            net_ids: net.iter().map(|_| r).collect(),
            island: Some(r),
            nets: net.into_iter().collect(),
            component: None,
            pads: Vec::new(),
            bus: false,
        });
    }
    for (n, si, object, designator, pads) in pin_objects {
        let r = d.find(n);
        let has_net =
            every_pin || touched.contains(&r) || pins_in_root.get(&r).copied().unwrap_or(0) > 1;
        let net = has_net.then(|| name_of_root.get(&r).cloned()).flatten();
        nl.links.push(cross::SheetLink {
            doc: sheets[si].doc.to_string(),
            object,
            net_ids: net.iter().map(|_| r).collect(),
            island: net.as_ref().map(|_| r),
            nets: net.into_iter().collect(),
            component: number_of.get(&designator).copied(),
            pads,
            bus: false,
        });
    }
    let labelled = bus_objects.into_iter().map(|(ii, object, members)| {
        let nodes = members
            .iter()
            .filter_map(|m| labels_at.get(&(ii, m.clone())))
            .flatten()
            .copied();
        (ii, object, std::rc::Rc::new(nodes.collect::<Vec<_>>()))
    });
    for (ii, object, nodes) in labelled.chain(bus_nodes) {
        let mut nets: Vec<String> = Vec::new();
        let mut net_ids: Vec<usize> = Vec::new();
        let mut seen = HashSet::new();
        for r in nodes.iter().map(|n| d.find(*n)) {
            // a member without a pin anywhere is no net
            if let Some(name) = name_of_root
                .get(&r)
                .filter(|_| pins_in_root.contains_key(&r))
            {
                if seen.insert(r) {
                    nets.push(name.clone());
                    net_ids.push(r);
                }
            }
        }
        nl.links.push(cross::SheetLink {
            doc: sheets[insts[ii].sheet].doc.to_string(),
            object,
            nets,
            net_ids,
            island: None,
            component: None,
            pads: Vec::new(),
            bus: true,
        });
    }
    apply_board_designators(&mut nl, &opts.board_designators);
    let mut sorted: Vec<(usize, CompiledComponent)> = std::mem::take(&mut nl.components)
        .into_iter()
        .enumerate()
        .collect();
    sorted.sort_by(|a, b| natural(&a.1.designator, &b.1.designator));
    let nets_on_pins: Vec<Vec<String>> = sorted
        .iter()
        .map(|(old, _)| std::mem::take(&mut nets_on_pins[*old]))
        .collect();
    let mut place = vec![0; sorted.len()];
    for (new, (old, _)) in sorted.iter().enumerate() {
        place[*old] = new;
    }
    for l in &mut nl.links {
        l.component = l.component.map(|old| place[old]);
    }
    nl.components = sorted.into_iter().map(|(_, c)| c).collect();
    for (u, n) in wire_uids {
        if let Some(name) = name_of_root.get(&d.find(n)) {
            nl.wire_nets.insert(u, name.clone());
        }
    }
    // Q-054: directives, classes and pairs. Only nets that reach a pad of a component count as members.
    let net_names: std::collections::BTreeSet<String> = nl
        .components
        .iter()
        .flat_map(|c| c.pins.iter().filter_map(|(_, n)| n.clone()))
        .collect();
    // Q-487: measured on one sheet; with several every labelled bus is its own class of the nets that exist
    // (UNVERIFIED)
    let measured_buses = one_sheet.then(|| {
        let exists = |n: &str| net_names.contains(n);
        bus_class::classes(&bus_raw, opts.class_gen.net_bus_sections, &exists)
    });
    let buses: Vec<classes::BusIn> = bus_raw
        .into_iter()
        .map(|(label, members)| {
            (
                label,
                members
                    .into_iter()
                    .filter(|m| net_names.contains(m))
                    .collect(),
            )
        })
        .collect();
    let bus_classes = measured_buses.unwrap_or_else(|| buses.clone());
    let harnesses: Vec<classes::BusIn> = harness_raw
        .into_iter()
        .map(|(label, nodes)| {
            let roots: Vec<usize> = nodes.into_iter().map(|n| d.find(n)).collect();
            let nets = roots
                .iter()
                .filter(|r| pins_in_root.contains_key(r))
                .filter_map(|r| name_of_root.get(r).cloned())
                .filter(|n| net_names.contains(n));
            (label, nets.collect())
        })
        .collect();
    let mut rule_warnings: Vec<String> = harness_notes;
    let mut rule_seen: std::collections::HashSet<(String, SchId)> = Default::default();
    nl.directives = dir_raw
        .into_iter()
        .map(|(node, ii, object, params, bus, rules, on_harness)| {
            // name of a node's net, when the net has pins
            let mut net_of = |n: usize| {
                let r = d.find(n);
                pins_in_root
                    .contains_key(&r)
                    .then(|| name_of_root.get(&r).cloned())
                    .flatten()
            };
            // Q-487: the nets of a harness on the design's one sheet
            let mut harness_nets: Vec<String> = match &on_harness {
                Some((nodes, false, _)) if one_sheet => {
                    nodes.iter().copied().filter_map(&mut net_of).collect()
                }
                _ => Vec::new(),
            };
            harness_nets.sort_by(|a, b| natural(a, b));
            harness_nets.dedup();
            let dir = classes::Directive {
                doc: sheets[insts[ii].sheet].doc.to_string(),
                object,
                net: node.and_then(&mut net_of),
                bus: bus.and_then(|b| buses.get(b).cloned()),
                harness: harness_nets,
                params,
            };
            // what the directive's rules are for (Q-303): (net, net class, is the net part of the UniqueID)
            type Target = (String, Option<String>, bool);
            let gen = &opts.class_gen;
            let mut open_end = false;
            let targets: Result<Vec<Target>, String> = match (&dir.net, &dir.bus, on_harness) {
                (Some(net), _, _) => Ok(vec![(net.clone(), None, false)]),
                (None, Some((label, members)), _) => {
                    use bus_class::Holder;
                    let usable = |c: &str| gen.net_bus && !classes::bad_name(c) && !members.is_empty();
                    match bus_class::class_of(label, &bus_classes) {
                        Some(Holder::Own(class)) if usable(class) => {
                            Ok(vec![(String::new(), Some(class.to_string()), false)])
                        }
                        // the class its section went into: the rule's scope there is not measured, so no rule is
                        // made up for the board (PR 200 r2-1); the rule stays, see `rules_left_out`
                        Some(Holder::Sections(class)) if usable(class) => Err(format!(
                            "is on the bus section {label}, whose nets are in the net class {class} together with \
                             those of {}; which of these nets such a rule is for is not measured in the reference \
                             tool",
                            bus_class::sections_beside(label, &buses).join(", ")
                        )),
                        _ => Err("is on a bus that has no net class".into()),
                    }
                }
                (None, None, Some((_, true, _))) => {
                    Err("is on a harness that holds another harness".into())
                }
                (None, None, Some(_)) if gen.net_harness => {
                    Err("is on a harness while net classes for named harnesses are on".into())
                }
                (None, None, Some((nodes, _, open))) => {
                    open_end = open;
                    // the order of the entries, each net once: the first keeps the rule's name, the next gets `_1`
                    let mut seen = std::collections::HashSet::new();
                    let mut nets: Vec<String> =
                        nodes.into_iter().filter_map(&mut net_of).collect();
                    nets.retain(|n| seen.insert(n.clone()));
                    if nets.is_empty() {
                        Err("is on a harness whose entries on this sheet have no net".into())
                    } else {
                        Ok(nets.into_iter().map(|n| (n, None, true)).collect())
                    }
                }
                (None, None, None) => Err("touches no net".into()),
            };
            for (param, unique_id, text) in rules {
                let Some(keys) = classes::rule_text_keys(&text) else {
                    // no rule text we can read: a board rule under this id may still be its rule
                    nl.rules_left_out.push(unique_id);
                    continue;
                };
                if !rule_seen.insert((dir.doc.clone(), param)) {
                    nl.rules_left_out.push(unique_id);
                    continue;
                }
                match &targets {
                    Ok(list) => {
                        for (net, net_class, net_in_uid) in list {
                            nl.rules.push(classes::DirectiveRule {
                                doc: dir.doc.clone(),
                                directive: object,
                                param,
                                unique_id: if *net_in_uid && !unique_id.is_empty() {
                                    format!("{unique_id}-{net}")
                                } else {
                                    unique_id.clone()
                                },
                                net: net.clone(),
                                net_class: net_class.clone(),
                                keys: keys.clone(),
                            });
                        }
                        if open_end {
                            nl.rules_left_out.push(unique_id);
                        }
                    }
                    Err(why) => {
                        let name = keys
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case("NAME"))
                            .map(|(_, v)| v.trim())
                            .filter(|v| !v.is_empty())
                            .map(|v| format!(" {v}"))
                            .unwrap_or_default();
                        rule_warnings.push(format!(
                            "Directive on {} carries a rule but {why}: the rule{name} is not given to the board",
                            dir.doc
                        ));
                        nl.rules_left_out.push(unique_id);
                    }
                }
            }
            dir
        })
        .collect();
    let comps_in: Vec<classes::CompIn<'_>> = nl
        .components
        .iter()
        .zip(&nets_on_pins)
        .filter_map(|(c, nets)| {
            Some(classes::CompIn {
                designator: &c.designator,
                doc: &c.doc,
                object: c.objects.first()?.1,
                hierarchy: &c.hierarchy,
                parameters: &c.parameters,
                nets: nets.iter().map(String::as_str).collect(),
            })
        })
        .collect();
    nl.classes = classes::build(
        &opts.class_gen,
        &comps_in,
        &nl.directives,
        &bus_classes,
        &harnesses,
        &net_names,
    );
    nl.classes.warnings.extend(rule_warnings);
    nl.classes
        .warnings
        .extend(placing_notes.iter().map(|(_, note)| note.clone()));
    nl.placing_notes = placing_notes;
    // chosen, not found by Automatic: there the reference tool was not measured
    if opts.scope.is_hierarchical() && !opts.scope_unknown && opts.kicad_names.is_none() {
        let note = several_top_sheets(sheets, &refs, &shared_symbols);
        nl.classes.warnings.extend(note.clone());
        nl.placing_notes.extend(note.map(|n| (1, n)));
    }
    let same_name: Vec<String> = same_name::nets_of_one_name(&nl)
        .iter()
        .map(|(name, nets)| same_name::text(name, nets))
        .collect();
    nl.classes.warnings.extend(same_name);
    // once for a sheet that is placed more than once
    let mut said = std::collections::HashSet::new();
    out_of_range.retain(|w| said.insert(w.clone()));
    nl.damaged = out_of_range
        .into_iter()
        .map(|w| {
            format!("{w}: a connection point outside the coordinate range – the file is damaged, nothing connects there")
        })
        .collect();
    nl.classes.lists_absent = one_sheet;
    nl.classes.warnings.extend(nl.damaged.iter().cloned());
    nl.rules_read = opts.class_gen.any();
    nl.rooms = classes::sheet_rooms(&opts.class_gen, &comps_in);
    nl
}

/// Q-390, measured: in the hierarchical scopes the reference tool compiles one of several sheets without a sheet symbol
/// and leaves the parts of the others out. Which one is not known, so all of them are compiled here and this is said.
fn several_top_sheets(
    sheets: &[SheetIn<'_>],
    refs: &HashMap<usize, usize>,
    shared: &[Vec<usize>],
) -> Option<String> {
    let top: Vec<&str> = (0..sheets.len())
        .filter(|i| !refs.contains_key(i) && !shared.iter().flatten().any(|s| s == i))
        .map(|i| sheets[i].doc)
        .collect();
    (top.len() > 1).then(|| {
        format!(
            "{} sheets have no sheet symbol ({}): in a hierarchical net identifier scope RefEDA uses only one of them as \
             the top sheet and leaves the parts of the others out",
            top.len(),
            top.join(", ")
        )
    })
}

/// Natural order ("R2" < "R10").
/// RefEDA's channel order of sheet-symbol designators (see the channel numbering in `build`): prefix (leading
/// non-digits) alphabetical, then a suffixed rest before an all-digit rest, then natural order of the rest
pub fn channel_order(a: &str, b: &str) -> std::cmp::Ordering {
    fn split(s: &str) -> (&str, &str, bool) {
        let i = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
        let rest = &s[i..];
        let plain = !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
        (&s[..i], rest, plain)
    }
    let (pa, ra, na) = split(a);
    let (pb, rb, nb) = split(b);
    pa.cmp(pb).then(na.cmp(&nb)).then(natural(ra, rb))
}

pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |s: &str| {
        let mut out: Vec<(String, u64)> = Vec::new();
        let mut cur = String::new();
        let mut num = String::new();
        for ch in s.chars() {
            if ch.is_ascii_digit() {
                num.push(ch);
            } else {
                if !num.is_empty() {
                    out.push((std::mem::take(&mut cur), num.parse().unwrap_or(0)));
                    num.clear();
                }
                cur.push(ch);
            }
        }
        out.push((cur, num.parse().unwrap_or(0)));
        out
    };
    key(a).cmp(&key(b))
}

/// Natural order in which a digit run sorts after any other character at the same position ("SIG_LINE" <
/// "SIG1B", "R2" < "R10") – RefEDA's choice of the pin an auto net name comes from.
fn natural_digits_last(a: &str, b: &str) -> std::cmp::Ordering {
    // token: (0, char, 0) for a character, (1, 0, number) for a digit run
    let key = |s: &str| {
        let mut out: Vec<(u8, char, u64)> = Vec::new();
        let mut num: Option<u64> = None;
        for ch in s.chars() {
            if let Some(d) = ch.to_digit(10) {
                num = Some(num.unwrap_or(0).saturating_mul(10).saturating_add(d as u64));
            } else {
                if let Some(n) = num.take() {
                    out.push((1, '\0', n));
                }
                out.push((0, ch, 0));
            }
        }
        if let Some(n) = num {
            out.push((1, '\0', n));
        }
        out
    };
    key(a).cmp(&key(b))
}

/// Which of two names of one kind a net takes: the first in the alphabet, numbers as numbers (MEASURED: W2 before W10).
fn first_name(a: &str, b: &str) -> bool {
    natural(a, b).then_with(|| a.cmp(b)).is_lt()
}

/// The order of the pins of a part for an auto net name: `1` before `A` (MEASURED), else [`natural_digits_last`].
fn first_pin(a: &str, b: &str) -> std::cmp::Ordering {
    let number = |s: &str| s.starts_with(|c: char| c.is_ascii_digit());
    number(b)
        .cmp(&number(a))
        .then_with(|| natural_digits_last(a, b))
}

mod bus_class;
pub mod classes;
pub mod compare;
pub mod cross;
pub mod erc;
pub mod footprint_update;
mod harness;
mod hidden_pins;
pub mod mask;
mod net_members;
pub mod off_sheet;
pub mod options;
pub mod params;
pub mod physical;
mod placement;
pub use placement::repeated_entry;
use placement::{Channel, Inst};
mod net_renames;
mod pair_changes;
pub mod protel;
mod rule_compare;
pub mod same_name;
mod sheet_number;
pub mod sync;

pub use harness::harness_entry_points;

/// A run of connected bus lines of one sheet placement.
struct BusRun {
    inst: usize,
    /// The bus lines and the bus entries on them.
    objects: Vec<SchId>,
    ports: Vec<BusPort>,
}

/// One bus-named thing on a run of bus lines.
struct BusPort {
    /// The placement whose net labels carry the member names.
    inst: usize,
    members: Vec<String>,
    /// From a design-wide bus label: the members are design-wide names.
    global: bool,
    /// From a sheet pin (the members are names inside the child sheet).
    pin: bool,
    /// What names the members here, as KiCad ranks net names: 2 = a bus label, 3 = a hierarchical bus label,
    /// 4 = the sheet pins of an unlabelled bus (no label of the sheet carries the names).
    rank: u8,
}

/// What a KiCad net name says of a pin: the reference with the unit letter (`U1A`) and whether other pins of the
/// unit carry the same name.
type KicadPin = (String, bool);

/// `/` inside a label or pin name as KiCad's net names spell it (MEASURED: `CTS2{slash}CANH`).
fn kicad_escape(text: &str) -> String {
    text.replace('/', "{slash}")
}

/// The name KiCad's netlist gives a net no label, power symbol or sheet pin names (MEASURED on that program's
/// netlist export of its shipped projects, tr-io-kicad): after one of its pins – `Net-(D1-K)` for a pin with a name
/// of its own, `Net-(R1-Pad1)` for a pin whose name is empty, `~` or its number – and `unconnected-(U1-NC-Pad5)` /
/// `unconnected-(P1-Pad3)` for a net of one pin. Which pin: one with a name before the others, then the lowest
/// name in plain character order (`Net-(J1-Pad11)` before `Net-(J1-Pad8)`). A unit of a multi-unit symbol is
/// `U1A` where the pin's name is used; a name several pins of the unit carry gets the pad number too and ranks
/// with the nameless ones (`Net-(BDM1-P22-Pad26)`).
fn kicad_auto_name(
    pins: &[PinRef],
    shown: &HashMap<(String, String), KicadPin>,
    flagged: bool,
    format: u32,
) -> String {
    let real: Vec<&PinRef> = pins
        .iter()
        .filter(|p| !p.designator.starts_with('#'))
        .collect();
    // joined pins of ONE symbol under a no-connect flag are no connection either (MEASURED 10.0:
    // `unconnected-(U11-GL-Pad10)` for the three flagged GL pins of U11, `Net-(IC29-GL-Pad27)` without a flag)
    let single =
        real.len() <= 1 || (flagged && real.windows(2).all(|w| w[0].designator == w[1].designator));
    let all: Vec<&PinRef> = if real.is_empty() {
        pins.iter().collect()
    } else {
        real
    };
    all.iter()
        .map(|p| {
            let (unit, twins) = match shown.get(&(p.designator.clone(), p.pin.clone())) {
                Some((u, t)) => (u.as_str(), *t),
                None => (p.designator.as_str(), false),
            };
            let des = &p.designator;
            let nameless = p.name.is_empty() || p.name == "~" || p.name == p.pin;
            let name = kicad_escape(&p.name);
            // a pin without a number: `unconnected-(HOLE1-1-Pad~)` by the 8.0 program, `…-Pad)` by 9.0 (both
            // MEASURED on the same sheet; 7.0 and 10.0 not measured – taken as 9.0)
            let pad = if p.pin.is_empty() && (20231120..20250114).contains(&format) {
                "~"
            } else {
                &p.pin
            };
            (
                nameless || twins,
                match (single, nameless) {
                    (true, true) => format!("unconnected-({des}-Pad{pad})"),
                    (true, false) => format!("unconnected-({unit}-{name}-Pad{pad})"),
                    (false, true) => format!("Net-({des}-Pad{pad})"),
                    (false, false) if twins => format!("Net-({unit}-{name}-Pad{pad})"),
                    (false, false) => format!("Net-({unit}-{name})"),
                },
            )
        })
        .min()
        .map(|x| x.1)
        .unwrap_or_default()
}

/// Members of a KiCad bus name, in order: a vector `D[0..7]`, or a group `{A B}` / `NAME{A B[0..1] ALIAS}` whose
/// items may be vectors or alias names (members of a named group are `NAME.item`). `None` for a plain net name.
pub fn kicad_bus_members(
    name: &str,
    aliases: &HashMap<String, Vec<String>>,
) -> Option<Vec<String>> {
    fn item(it: &str, aliases: &HashMap<String, Vec<String>>, depth: u8, out: &mut Vec<String>) {
        if let Some(v) = bus_elements(it) {
            out.extend(v);
        } else if let (Some(a), true) = (aliases.get(it), depth < 8) {
            for m in a {
                item(m, aliases, depth + 1, out);
            }
        } else {
            out.push(it.to_string());
        }
    }
    let name = name.trim();
    // the group's brace – not the brace of text markup (`~{overbar}`, `_{sub}`, `^{super}`)
    let open = name.char_indices().find(|&(i, c)| {
        c == '{' && !matches!(name[..i].chars().next_back(), Some('~' | '_' | '^'))
    });
    if let Some((open, _)) = open {
        let inner = name[open + 1..].strip_suffix('}')?;
        let prefix = &name[..open];
        // items are separated by blanks or commas outside any markup brace
        let mut items: Vec<String> = Vec::new();
        let (mut cur, mut depth) = (String::new(), 0u32);
        for c in inner.chars() {
            match c {
                '{' => {
                    depth += 1;
                    cur.push(c);
                }
                '}' => {
                    depth = depth.saturating_sub(1);
                    cur.push(c);
                }
                c if depth == 0 && (c.is_whitespace() || c == ',') => {
                    if !cur.is_empty() {
                        items.push(std::mem::take(&mut cur));
                    }
                }
                c => cur.push(c),
            }
        }
        if !cur.is_empty() {
            items.push(cur);
        }
        let mut flat = Vec::new();
        for it in &items {
            item(it, aliases, 0, &mut flat);
        }
        return Some(if prefix.is_empty() {
            flat
        } else {
            flat.into_iter().map(|m| format!("{prefix}.{m}")).collect()
        });
    }
    bus_elements(name)
}

/// The runs of connected bus lines of one sheet placement with the bus-named things on each (see
/// [`Options::positional_buses`]). Bus lines join where their end points meet or a junction lies on both.
fn kicad_bus_runs(sh: &Sheet, ii: usize, inst: &Inst, opts: &Options) -> Vec<BusRun> {
    let buses: Vec<&SchObject> = sh
        .live()
        .filter(|o| o.kind == SchKind::Bus && o.points.len() >= 2)
        .collect();
    if buses.is_empty() {
        return Vec::new();
    }
    let mut g = Dsu(Vec::new());
    for _ in &buses {
        g.add();
    }
    let ends = |b: &SchObject| [b.points[0], *b.points.last().unwrap()];
    let on = |b: &SchObject, p: Point| b.points.windows(2).any(|ab| on_segment(p, ab[0], ab[1]));
    for i in 0..buses.len() {
        for j in i + 1..buses.len() {
            if ends(buses[i]).iter().any(|p| ends(buses[j]).contains(p)) {
                g.union(i, j);
            }
        }
    }
    for j in sh.of_kind(SchKind::Junction) {
        let hit: Vec<usize> = (0..buses.len())
            .filter(|&i| on(buses[i], j.location))
            .collect();
        for w in hit.windows(2) {
            g.union(w[0], w[1]);
        }
    }
    let mut runs: BTreeMap<usize, Vec<BusPort>> = BTreeMap::new();
    let mut put = |g: &mut Dsu, p: Point, port: BusPort| {
        if let Some(i) = (0..buses.len()).find(|&i| on(buses[i], p)) {
            runs.entry(g.find(i)).or_default().push(port);
        }
    };
    let members = |name: &str| kicad_bus_members(name, &opts.bus_aliases);
    for o in sh.of_kind(SchKind::NetLabel) {
        if let Some(m) = members(&o.text) {
            put(
                &mut g,
                o.location,
                BusPort {
                    inst: ii,
                    members: m,
                    global: false,
                    pin: false,
                    rank: 2,
                },
            );
        }
    }
    for o in sh.of_kind(SchKind::Port) {
        if let Some(m) = members(&o.name) {
            put(
                &mut g,
                o.location,
                BusPort {
                    inst: ii,
                    members: m,
                    global: false,
                    pin: false,
                    rank: 3,
                },
            );
        }
    }
    for o in sh.power_ports() {
        if let Some(m) = members(&o.text) {
            put(
                &mut g,
                o.location,
                BusPort {
                    inst: ii,
                    members: m,
                    global: true,
                    pin: false,
                    rank: 2,
                },
            );
        }
    }
    for sym in sh.of_kind(SchKind::SheetSymbol) {
        let Some(&ci) = inst.children.get(&sym.id).and_then(|c| c.first()) else {
            continue;
        };
        for e in sh
            .children(sym.id)
            .filter(|o| o.kind == SchKind::SheetEntry)
        {
            if let (Some(m), Some(p)) = (members(&e.name), sheet_entry_point(sh, e)) {
                put(
                    &mut g,
                    p,
                    BusPort {
                        inst: ci,
                        members: m,
                        global: false,
                        pin: true,
                        rank: 2,
                    },
                );
            }
        }
    }
    // a run with no bus label of its own, only sheet pins: the pins' member names are the names on this sheet too
    // (measured on a shipped demo: a wire labelled `SWD_TRG.~{RESET}` on the parent sheet is the first member of an
    // unlabelled bus between two `SWD_TRG{~{RESET}, …}` sheet pins). With a bus label on the run the label names
    // the members and a pin's own names mean nothing on this sheet (bus probe: pin `C[2..3]` on bus `C[0..3]`).
    for run in runs.values_mut() {
        if run.iter().all(|p| p.pin) {
            let here: Vec<BusPort> = run
                .iter()
                .map(|p| BusPort {
                    inst: ii,
                    members: p.members.clone(),
                    global: false,
                    pin: false,
                    rank: 4,
                })
                .collect();
            run.extend(here);
        }
    }
    let mut objects: HashMap<usize, Vec<SchId>> = HashMap::new();
    for (i, b) in buses.iter().enumerate() {
        objects.entry(g.find(i)).or_default().push(b.id);
    }
    for e in sh.of_kind(SchKind::BusEntry) {
        let hit = |p: Point| (0..buses.len()).find(|&i| on(buses[i], p));
        if let Some(i) = hit(e.location).or_else(|| e.corner.and_then(hit)) {
            objects.entry(g.find(i)).or_default().push(e.id);
        }
    }
    runs.into_iter()
        .map(|(root, ports)| BusRun {
            inst: ii,
            objects: objects.remove(&root).unwrap_or_default(),
            ports,
        })
        .collect()
}

/// Elements of a bus name (`D[0..7]` → D0 … D7, `A[3..1]` → A3, A2, A1); `None` for a plain net name.
pub fn bus_elements(name: &str) -> Option<Vec<String>> {
    let (prefix, rest) = name.split_once('[')?;
    let inner = rest.strip_suffix(']')?;
    let (a, b) = inner.split_once("..")?;
    let (a, b): (i64, i64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    if a.abs_diff(b) > 4096 {
        return None;
    }
    let range: Vec<i64> = if a <= b {
        (a..=b).collect()
    } else {
        (b..=a).rev().collect()
    };
    Some(range.into_iter().map(|i| format!("{prefix}{i}")).collect())
}

#[cfg(test)]
mod kicad_bus_tests {
    use super::kicad_bus_members;
    use std::collections::HashMap;

    #[test]
    fn members_in_order() {
        let mut al = HashMap::new();
        al.insert("PAIR".to_string(), vec!["P".to_string(), "N".to_string()]);
        let m = |n: &str| kicad_bus_members(n, &al);
        let v = |a: &[&str]| Some(a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(m("D[0..2]"), v(&["D0", "D1", "D2"]));
        assert_eq!(m("C[3..2]"), v(&["C3", "C2"]));
        assert_eq!(m("{A B}"), v(&["A", "B"]));
        assert_eq!(m("G{X Y}"), v(&["G.X", "G.Y"]));
        assert_eq!(m("I2C{SCL, SDA}"), v(&["I2C.SCL", "I2C.SDA"]));
        assert_eq!(
            m("DIG{D5 D6 D[9..10]}"),
            v(&["DIG.D5", "DIG.D6", "DIG.D9", "DIG.D10"])
        );
        assert_eq!(m("SWD{~{RESET}, SWDIO}"), v(&["SWD.~{RESET}", "SWD.SWDIO"]));
        assert_eq!(m("USB{PAIR VBUS}"), v(&["USB.P", "USB.N", "USB.VBUS"]));
        // plain net names, also with text markup, are not buses
        assert_eq!(m("~{RESET}"), None);
        assert_eq!(m("VPP/MCLR"), None);
        assert_eq!(m("A{B"), None);
    }
}

#[cfg(test)]
mod tests {
    use super::natural_digits_last as n;
    use std::cmp::Ordering::*;
    #[test]
    fn digit_runs_sort_after_characters() {
        assert_eq!(n("SIG_LINE", "SIG1B"), Less);
        assert_eq!(n("RGB_BYPASS", "RGB20"), Less);
        assert_eq!(n("R2", "R10"), Less);
        assert_eq!(n("RGB9", "RGB10"), Less);
        assert_eq!(n("C1", "C1"), Equal);
    }
    #[test]
    fn channel_order_matches_the_refeda_probes() {
        let sorted = |v: &[&'static str]| {
            let mut v = v.to_vec();
            v.sort_by(|a, b| super::channel_order(a, b));
            v
        };
        // CH1 (R20261106T1809), CH2 (R20261106T2009), corpus switch-group shape
        assert_eq!(
            sorted(&["CH_B", "CH_E", "CH_A", "CH_D", "CH_C"]),
            ["CH_A", "CH_B", "CH_C", "CH_D", "CH_E"]
        );
        assert_eq!(
            sorted(&["K2-Z", "K4", "K10", "K1", "AB3"]),
            ["AB3", "K2-Z", "K1", "K4", "K10"]
        );
        assert_eq!(
            sorted(&["SW3", "SW2-X", "SW1", "SW5", "SW4"]),
            ["SW2-X", "SW1", "SW3", "SW4", "SW5"]
        );
    }
}
