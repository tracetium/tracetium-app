//! Which nets look like power nets, and why.
//!
//! Every proposal lists its [`Reason`]s, so the user sees what it rests on. A net name is reported as a reason of
//! its own kind but **never raises the confidence**: rename every net of a design and the confidences stay the same.
//!
//! What counts (thresholds and grades are this crate's own judgement, UNVERIFIED on real designs):
//! * a power port symbol, power-type pins, a net class the user or its name marks as a power class, and a low
//!   resistance series part (inductor, bead, fuse, net tie, jumper) from a net with one of those reasons – each
//!   gives [`Confidence::Likely`], two of them [`Confidence::Strong`];
//! * many pins, or a near-zero resistor from such a net, only support another reason ([`Confidence::Weak`] alone):
//!   a clock has many pins too, and a 0 Ω strap also ties a configuration pin to a rail.
//!
//! Nothing here reads or needs a voltage or a current.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use tr_conn::classes::ClassOrigin;
use tr_conn::{mask, natural, CompiledComponent, Netlist, SheetIn};
use tr_model::sch::{PinElectrical, SchObject};
use tr_model::ComponentKind;

/// What [`propose`] looks at.
#[derive(Clone, Copy)]
pub struct Design<'a> {
    pub netlist: &'a Netlist,
    /// The sheets the netlist was compiled from. The netlist knows only that a net has a power port; its symbol,
    /// and whether it is a symbol at all, is on the sheet.
    pub sheets: &'a [SheetIn<'a>],
    /// Net classes that are not in the schematic (the board's): (name, member nets).
    pub net_classes: &'a [(String, Vec<String>)],
}

/// Settings of [`propose`].
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// A net with at least this many pins gets [`Reason::ManyPins`].
    pub many_pins: usize,
    /// A resistor up to this many ohms is a series part (0 Ω links, current shunts).
    pub max_series_ohm: f64,
    /// Net classes the user marked as power classes, by exact name.
    pub power_classes: Vec<String>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            many_pins: 10,
            max_series_ohm: 0.1,
            power_classes: Vec::new(),
        }
    }
}

/// How much a proposal rests on. Ordered from the least to the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Confidence {
    /// Only a name, a pin count or a near-zero resistor: show it, never preselect it.
    Weak,
    /// One reason of the design itself.
    Likely,
    /// Two or more independent reasons.
    Strong,
}

/// What the power port symbols of a net say about its role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// Supply symbols only (bar, arrow, circle, wave).
    Supply,
    /// Ground symbols only.
    Ground,
}

/// A part that carries the supply on to another net.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SeriesKind {
    Inductor,
    FerriteBead,
    Fuse,
    NetTie,
    Jumper,
    /// A resistor of at most [`Options::max_series_ohm`].
    Resistor,
}

/// One reason why a net is proposed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// `count` power port symbols are drawn on the net.
    PowerPort { count: usize },
    /// Pins of the electrical type Power: (designator, pin).
    PowerPins { pins: Vec<(String, String)> },
    /// The net is in a power class. `marked`: by the user ([`Options::power_classes`]); otherwise the class name
    /// says so.
    NetClass { class: String, marked: bool },
    /// The net continues the power net `from` through these parts, in order from this net.
    Series {
        from: String,
        parts: Vec<(String, SeriesKind)>,
    },
    /// The net has many pins.
    ManyPins { count: usize },
    /// The name reads like a power net. Never counts towards the confidence.
    Name { text: String },
}

impl Reason {
    /// A reason that alone makes a proposal likely.
    fn carries(&self) -> bool {
        match self {
            Reason::PowerPort { .. } | Reason::PowerPins { .. } | Reason::NetClass { .. } => true,
            Reason::Series { parts, .. } => parts.iter().all(|(_, k)| *k != SeriesKind::Resistor),
            Reason::ManyPins { .. } | Reason::Name { .. } => false,
        }
    }

    /// The reason as one English sentence part, for tables and hover texts.
    pub fn describe(&self) -> String {
        match self {
            Reason::PowerPort { count: 1 } => "a power port symbol is on the net".to_string(),
            Reason::PowerPort { count } => format!("{count} power port symbols are on the net"),
            Reason::PowerPins { pins } => {
                let shown: Vec<String> = pins
                    .iter()
                    .take(3)
                    .map(|(d, p)| format!("{d}-{p}"))
                    .collect();
                let more = match pins.len().saturating_sub(shown.len()) {
                    0 => String::new(),
                    n => format!(" and {n} more"),
                };
                format!("power pins: {}{more}", shown.join(", "))
            }
            Reason::NetClass {
                class,
                marked: true,
            } => {
                format!("in the net class \"{class}\", marked as a power class")
            }
            Reason::NetClass { class, .. } => {
                format!("in the net class \"{class}\", named like a power class")
            }
            Reason::Series { from, parts } => {
                let through: Vec<&str> = parts.iter().map(|(d, _)| d.as_str()).collect();
                format!("continues {from} through {}", through.join(", "))
            }
            Reason::ManyPins { count } => format!("{count} pins"),
            Reason::Name { text } => {
                format!("the name \"{text}\" reads like a power net (a hint only)")
            }
        }
    }
}

/// A net proposed as a power net.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetProposal {
    pub net: String,
    pub confidence: Confidence,
    /// `None`: the drawing does not say, or its symbols disagree.
    pub role: Option<Role>,
    /// Never empty.
    pub reasons: Vec<Reason>,
}

/// The result of [`propose`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proposals {
    /// The most confident first, then in natural name order.
    pub nets: Vec<NetProposal>,
    /// What the netlist could not take in, so a net may be missing or incomplete.
    pub warnings: Vec<String>,
}

/// Proposes the power nets of a design. The same input gives the same result in the same order.
pub fn propose(design: Design<'_>, options: &Options) -> Proposals {
    let ports = PortSymbols::of(design.sheets);
    let mut nets: BTreeMap<&str, (Vec<Reason>, Option<Role>)> = BTreeMap::new();
    for net in &design.netlist.nets {
        let mut reasons = Vec::new();
        let drawn = ports.on_net(net);
        if drawn.count > 0 {
            reasons.push(Reason::PowerPort { count: drawn.count });
        }
        let mut pins: Vec<(String, String)> = net
            .pins
            .iter()
            .filter(|p| p.electrical == Some(PinElectrical::Power))
            .map(|p| (p.designator.clone(), p.pin.clone()))
            .collect();
        if !pins.is_empty() {
            pins.sort_by(|a, b| natural(&a.0, &b.0).then_with(|| natural(&a.1, &b.1)));
            pins.dedup();
            reasons.push(Reason::PowerPins { pins });
        }
        reasons.extend(class_reason(&net.name, design, options));
        nets.insert(&net.name, (reasons, drawn.role()));
    }

    // Series parts start only from nets that have a reason of their own, so two nets never prop each other up.
    let own: BTreeSet<&str> = nets
        .iter()
        .filter(|(_, (reasons, _))| reasons.iter().any(Reason::carries))
        .map(|(name, _)| *name)
        .collect();
    let links = SeriesLinks::of(&design.netlist.components, options);
    for net in &design.netlist.nets {
        let Some((reasons, _)) = nets.get_mut(net.name.as_str()) else {
            continue;
        };
        reasons.extend(links.nearest(&net.name, &own));
        if net.pins.len() >= options.many_pins {
            reasons.push(Reason::ManyPins {
                count: net.pins.len(),
            });
        }
        reasons.extend(name_reason(net));
    }

    let mut out: Vec<NetProposal> = nets
        .into_iter()
        .filter(|(_, (reasons, _))| !reasons.is_empty())
        .map(|(net, (reasons, role))| NetProposal {
            net: net.to_string(),
            confidence: confidence(&reasons),
            role,
            reasons,
        })
        .collect();
    out.sort_by(|a, b| {
        b.confidence
            .cmp(&a.confidence)
            .then_with(|| natural(&a.net, &b.net))
            .then_with(|| a.net.cmp(&b.net))
    });
    Proposals {
        nets: out,
        warnings: warnings(design.netlist),
    }
}

fn confidence(reasons: &[Reason]) -> Confidence {
    let counted = reasons
        .iter()
        .filter(|r| !matches!(r, Reason::Name { .. }))
        .count();
    match (reasons.iter().any(Reason::carries), counted) {
        (false, _) => Confidence::Weak,
        (true, 0 | 1) => Confidence::Likely,
        (true, _) => Confidence::Strong,
    }
}

fn warnings(netlist: &Netlist) -> Vec<String> {
    let mut out: Vec<String> = netlist
        .unsupported
        .iter()
        .map(|(kind, count)| format!("the netlist leaves out {count} × {kind}"))
        .collect();
    out.extend(netlist.duplicates.iter().map(|(designator, sheet)| {
        format!("{designator} on {sheet} is left out: the designator is used twice")
    }));
    out
}

// ---------------------------------------------------------------------------------------------------------------
// power ports

/// The power port symbols of the sheets by their text.
struct PortSymbols(BTreeMap<String, Drawn>);

/// Power port symbols of one net.
#[derive(Debug, Clone, Copy, Default)]
struct Drawn {
    count: usize,
    ground: usize,
    supply: usize,
}

impl Drawn {
    fn role(self) -> Option<Role> {
        match (self.supply, self.ground) {
            (0, 0) => None,
            (_, 0) => Some(Role::Supply),
            (0, _) => Some(Role::Ground),
            _ => None,
        }
    }
}

impl PortSymbols {
    fn of(sheets: &[SheetIn<'_>]) -> PortSymbols {
        let mut by_text: BTreeMap<String, Drawn> = BTreeMap::new();
        for s in sheets {
            // what a compile mask hides is not in the netlist either
            let visible = mask::masked(s.sheet);
            for o in visible.as_ref().unwrap_or(s.sheet).power_ports() {
                let Some(role) = port_symbol(o) else { continue };
                let drawn = by_text.entry(o.text.clone()).or_default();
                drawn.count += 1;
                match role {
                    Some(Role::Ground) => drawn.ground += 1,
                    Some(Role::Supply) => drawn.supply += 1,
                    None => {}
                }
            }
        }
        PortSymbols(by_text)
    }

    /// Power ports are design-wide, so every port with a text of the net is on the net.
    fn on_net(&self, net: &tr_conn::Net) -> Drawn {
        let texts: BTreeSet<&str> = net
            .identifiers
            .iter()
            .filter(|(kind, _)| *kind == "Power Port")
            .map(|(_, text)| text.as_str())
            .collect();
        texts
            .iter()
            .filter_map(|t| self.0.get(*t))
            .fold(Drawn::default(), |sum, d| Drawn {
                count: sum.count + d.count,
                ground: sum.ground + d.ground,
                supply: sum.supply + d.supply,
            })
    }
}

/// `None`: the object is no power symbol. `Some(role)`: it is one, with what its shape says.
///
/// Sheets imported from `.kicad_sch` keep three things as power ports: power symbols, whose style the reader picks
/// **by the net name** (so it must not be read back as evidence); global labels, which any signal may have; and
/// hidden power pins, which are in the netlist as power pins already.
fn port_symbol(port: &SchObject) -> Option<Option<Role>> {
    match port.props.get("KiCadKind") {
        Some("power_symbol") => Some(None),
        Some(_) => None,
        // stored ordinals: 4 power ground, 5 signal ground, 6 earth, 8 and 9 their GOST forms
        None => Some(match port.style {
            4..=6 | 8 | 9 => Some(Role::Ground),
            0..=3 | 7 | 10 => Some(Role::Supply),
            _ => None,
        }),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// net classes

/// The first power class of the net: classes the user marked before classes that are only named like one.
fn class_reason(net: &str, design: Design<'_>, options: &Options) -> Option<Reason> {
    let drawn = design
        .netlist
        .classes
        .net_classes
        .iter()
        // classes the compiler made from a bus or from a component's pins are nobody's statement about power
        .filter(|c| {
            !matches!(
                c.origin,
                ClassOrigin::Bus | ClassOrigin::Harness | ClassOrigin::ComponentNets
            )
        })
        .map(|c| (&c.name, &c.members));
    let given = design.net_classes.iter().map(|(name, nets)| (name, nets));
    let mut found: Vec<(bool, &String)> = drawn
        .chain(given)
        .filter(|(_, members)| members.iter().any(|m| m == net))
        .map(|(name, _)| (options.power_classes.contains(name), name))
        .filter(|(marked, name)| *marked || class_name_says_power(name))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    found.first().map(|(marked, class)| Reason::NetClass {
        class: class.to_string(),
        marked: *marked,
    })
}

fn class_name_says_power(name: &str) -> bool {
    words(name).iter().any(|w| {
        matches!(
            w.as_str(),
            "POWER" | "PWR" | "SUPPLY" | "SUPPLIES" | "RAIL" | "RAILS" | "GROUND" | "GND"
        )
    })
}

/// Upper case words of an identifier: `HighPower_nets` → `HIGH`, `POWER`, `NETS`.
fn words(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut before_lower = false;
    for c in text.chars() {
        if !c.is_alphanumeric() || before_lower && c.is_uppercase() {
            out.push(String::new());
        }
        if c.is_alphanumeric() {
            if let Some(word) = out.last_mut() {
                word.extend(c.to_uppercase());
            }
        }
        before_lower = c.is_lowercase();
    }
    out.retain(|w| !w.is_empty());
    out
}

// ---------------------------------------------------------------------------------------------------------------
// series parts

/// Nets joined by series parts: net → (part, kind, net on its other side).
struct SeriesLinks<'a>(BTreeMap<&'a str, Vec<(&'a str, SeriesKind, &'a str)>>);

impl<'a> SeriesLinks<'a> {
    fn of(components: &'a [CompiledComponent], options: &Options) -> SeriesLinks<'a> {
        let mut links: BTreeMap<&str, Vec<(&str, SeriesKind, &str)>> = BTreeMap::new();
        for c in components {
            if let Some((kind, [a, b])) = series_part(c, options) {
                links.entry(a).or_default().push((&c.designator, kind, b));
                links.entry(b).or_default().push((&c.designator, kind, a));
            }
        }
        SeriesLinks(links)
    }

    /// The nearest net of `own` (fewest parts, then component order) that `net` continues.
    fn nearest(&self, net: &str, own: &BTreeSet<&str>) -> Option<Reason> {
        let mut seen = BTreeSet::from([net]);
        let mut queue: VecDeque<(&str, Vec<(String, SeriesKind)>)> =
            VecDeque::from([(net, Vec::new())]);
        while let Some((at, parts)) = queue.pop_front() {
            if !parts.is_empty() && own.contains(at) {
                return Some(Reason::Series {
                    from: at.to_string(),
                    parts,
                });
            }
            for (part, kind, next) in self.0.get(at).into_iter().flatten() {
                if seen.insert(next) {
                    let mut path = parts.clone();
                    path.push((part.to_string(), *kind));
                    queue.push_back((next, path));
                }
            }
        }
        None
    }
}

/// The series part a component is and the two nets it joins. `None` also when it has an open pin or not exactly two
/// nets: a choke or a resistor array is not one path.
pub(crate) fn series_part<'a>(
    c: &'a CompiledComponent,
    options: &Options,
) -> Option<(SeriesKind, [&'a str; 2])> {
    let kind = series_kind(c, options)?;
    let nets: Option<BTreeSet<&str>> = c.pins.iter().map(|(_, n)| n.as_deref()).collect();
    let nets: Vec<&str> = nets?.into_iter().collect();
    Some((kind, nets.try_into().ok()?))
}

/// The series part a component is: by its type, else by the usual designator letters (L, FB, F, and R with a value
/// near zero). A part marked as not fitted joins nothing.
fn series_kind(c: &CompiledComponent, options: &Options) -> Option<SeriesKind> {
    if not_fitted(c) {
        return None;
    }
    match c.kind {
        ComponentKind::NetTie | ComponentKind::NetTieNoBom => return Some(SeriesKind::NetTie),
        ComponentKind::Jumper => return Some(SeriesKind::Jumper),
        _ => {}
    }
    let letters: String = c
        .designator
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    match letters.to_ascii_uppercase().as_str() {
        "L" => Some(SeriesKind::Inductor),
        "FB" => Some(SeriesKind::FerriteBead),
        "F" => Some(SeriesKind::Fuse),
        "R" => {
            let ohms = resistance(c)?;
            (ohms <= options.max_series_ohm).then_some(SeriesKind::Resistor)
        }
        _ => None,
    }
}

/// The comment or the parameter `Value` says that the part is not placed: `0R DNP`.
fn not_fitted(c: &CompiledComponent) -> bool {
    let value = c.parameters.iter().filter(|(name, _)| {
        name.eq_ignore_ascii_case("Value") || name.eq_ignore_ascii_case("Comment")
    });
    std::iter::once(&c.comment)
        .chain(value.map(|(_, text)| text))
        .flat_map(|text| words(text))
        .any(|w| matches!(w.as_str(), "DNP" | "DNF" | "DNI" | "NOPOP"))
}

/// The resistance from the comment (which may name a parameter: `=Value`), else from the parameter `Value`.
pub(crate) fn resistance(c: &CompiledComponent) -> Option<f64> {
    let parameter = |name: &str| {
        c.parameters
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let comment = match c.comment.strip_prefix('=') {
        Some(name) => parameter(name.trim()),
        None => Some(c.comment.as_str()),
    };
    comment
        .and_then(crate::value::ohms)
        .or_else(|| parameter("Value").and_then(crate::value::ohms))
}

// ---------------------------------------------------------------------------------------------------------------
// names (hints only)

/// The first drawn name of the net that reads like a power net. Auto names (`NetU1_3`) are never looked at.
fn name_reason(net: &tr_conn::Net) -> Option<Reason> {
    if !net.named {
        return None;
    }
    std::iter::once(&net.name)
        .chain(net.identifiers.iter().map(|(_, text)| text))
        .find(|text| name_reads_like_power(text))
        .map(|text| Reason::Name { text: text.clone() })
}

fn name_reads_like_power(name: &str) -> bool {
    let words = words(name);
    // control and measurement signals of a supply carry its name too
    let signal = words.iter().any(|w| {
        matches!(
            w.as_str(),
            "EN" | "PG"
                | "GOOD"
                | "OK"
                | "FB"
                | "SENSE"
                | "SNS"
                | "SEL"
                | "FAULT"
                | "INT"
                | "ON"
                | "OFF"
        )
    });
    !signal && words.iter().any(|w| power_word(w))
}

fn power_word(word: &str) -> bool {
    const STEMS: [&str; 13] = [
        "VCC", "VDD", "VSS", "VEE", "VBAT", "VBUS", "VIN", "VOUT", "VSYS", "GND", "AGND", "DGND",
        "PGND",
    ];
    STEMS.iter().any(|s| word.starts_with(s))
        || matches!(word, "PWR" | "POWER" | "EARTH")
        || voltage_word(word)
}

/// `5V`, `3V3`, `12V0`, `3P3V`, with the sign as a letter `P3V3`, `N5V`.
fn voltage_word(word: &str) -> bool {
    let word = word.strip_prefix(['P', 'N']).unwrap_or(word);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Some((whole, decimals)) = word.split_once('V') else {
        return false;
    };
    let whole = match whole.split_once('P') {
        Some((a, b)) => digits(a) && digits(b),
        None => digits(whole),
    };
    whole && (decimals.is_empty() || digits(decimals))
}
