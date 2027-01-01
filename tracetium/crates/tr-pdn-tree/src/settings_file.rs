//! Text form of the settings document ([`crate::settings`]): the `.TrPdn` file beside the project.
//!
//! One document has exactly one text: UTF-8 JSON, LF, 2 spaces of indent, a final newline, keys in the order below,
//! nets and devices sorted by ID, pins in pin order, ignored components by designator, integers only.
//!
//! ```text
//! format   "tracetium-pdn"
//! version  1, 2 with the key impedance, or 3 when an entry there has candidates
//! id       pdn_…
//! board    the board document as the project names it, or null
//! limits   { max_drop_ppm, max_current_density, max_barrel_current_ua }
//!          each { estimate: n } filled in by the program, { value: n } the user's, or null = not checked
//! copper   { temperature_mc, plating_nm }
//! detail   coarse | normal | fine
//! nets     [ { id: prl_…, net: name, role: supply | ground | not_power } ]
//! devices  [ { id: pdv_…, component: { designator, source_key: text or null }, kind, … } ]
//!   source     v_uv, r_out_uohm, max_current_ua, pos, neg
//!   regulator  v_out_uv, r_out_uohm, input: { efficiency_ppm } or { bias_na }, max_current_ua,
//!              in_pos, in_neg, out_pos, out_neg
//!   load       current_ua or pin_currents_ua: [ [pin, µA] ], pos, neg
//!   series     r_uohm, v_drop_uv, a, b
//! ignored  [ { designator, source_key: text or null } ]
//! impedance  only when there is an entry:
//!          [ { supply: prl_…, return: prl_… or null, load: component or null, load_pin: text or null,
//!              regulators: [ { component, r_uohm, l_fh } ],
//!              dielectric: { eps_r_ppm, loss_tangent_ppm },
//!              capacitors: [ { component, c_ff, esr_uohm, esl_fh, left_out: true | false } ],
//!              target: { supply_uv, ripple_ppm, step_ua }, f_min_hz, f_max_hz,
//!              candidates: [ { name, c_ff, esr_uohm, esl_fh } ] only when there is one } ]
//! ```
//! A terminal is `{ net: prl_…, pins: [ … ] }`. A value the user has not given is `null`.
//!
//! The reader is strict and never panics: unknown, missing and repeated keys, fractions, wrong IDs and a newer
//! version are errors that name the line and the field, and nothing is returned. It accepts any order of keys and
//! list entries, CR LF and a leading byte order mark.

use tr_model::our_id::{self, IdKind, OurId};
use tr_model::our_json::{self, quoted, JsonErrorKind, Limits as TextLimits, Node, Val};

use crate::settings::{
    ComponentRef, Copper, Detail, DeviceKind, ErrorKind, Limit, Limits, LoadCurrent, NetRole, Pins,
    PowerDevice, PowerNet, PowerNetwork, RegulatorInput, SettingsError,
};

/// Value of the `format` key.
pub const FORMAT: &str = "tracetium-pdn";
/// The newest format version this program reads. A document is written in the oldest version that has all its keys: one
/// without an impedance input keeps version 1 and its text, so an older program still opens it.
pub const VERSION: i64 = 3;
/// The version without the key `impedance`.
const FIRST_VERSION: i64 = 1;
/// File name extension (without the dot).
pub const EXTENSION: &str = "TrPdn";

mod impedance;

impl PowerNetwork {
    /// The one text of the document. `Err` when [`PowerNetwork::validate`] finds a problem.
    pub fn to_text(&self) -> Result<String, SettingsError> {
        self.validate()?;
        let mut doc = self.clone();
        doc.normalize();
        let mut out = String::new();
        write(&mut out, &document(&doc), 0);
        out.push('\n');
        Ok(out)
    }

    /// Reads a document from its text.
    pub fn from_text(text: &str) -> Result<PowerNetwork, SettingsError> {
        let root = our_json::parse(text, TextLimits::default()).map_err(|e| SettingsError {
            kind: match e.kind {
                JsonErrorKind::Syntax => ErrorKind::Syntax,
                JsonErrorKind::TooLarge => ErrorKind::TooLarge,
            },
            field: String::new(),
            line: Some(e.line),
            message: e.message,
        })?;
        let mut doc = read(&root)?;
        // checked in file order, so the field names the entry of the file
        doc.validate().map_err(|mut e| {
            e.line = Some(line_of(&root, &e.field));
            e
        })?;
        doc.normalize();
        Ok(doc)
    }

    /// Reads a document from the bytes of a file (must be UTF-8).
    pub fn from_bytes(bytes: &[u8]) -> Result<PowerNetwork, SettingsError> {
        let max = TextLimits::default().max_bytes;
        if bytes.len() > max {
            let text = format!("the file has {} bytes, more than {max}", bytes.len());
            return Err(SettingsError::new(ErrorKind::TooLarge, "", text));
        }
        let text = std::str::from_utf8(bytes)
            .map_err(|_| SettingsError::new(ErrorKind::Syntax, "", "the file is not UTF-8 text"))?;
        PowerNetwork::from_text(text)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// writer: document → tree of values → text

type Keys = Vec<(String, Node)>;

fn node(val: Val) -> Node {
    Node { line: 0, val }
}

fn object(keys: Vec<(&str, Node)>) -> Node {
    node(Val::Obj(
        keys.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
    ))
}

fn text(s: impl ToString) -> Node {
    node(Val::Str(s.to_string()))
}

fn text_or_null(s: Option<&String>) -> Node {
    s.map_or(node(Val::Null), text)
}

fn number(v: Option<i64>) -> Node {
    node(v.map_or(Val::Null, Val::Int))
}

fn list(items: impl Iterator<Item = Node>) -> Node {
    node(Val::Arr(items.collect()))
}

fn document(doc: &PowerNetwork) -> Node {
    let version = match doc.impedance.is_empty() {
        true => FIRST_VERSION,
        false => impedance::version(&doc.impedance),
    };
    let mut keys = vec![
        ("format", text(FORMAT)),
        ("version", number(Some(version))),
        ("id", text(doc.id)),
        ("board", text_or_null(doc.board.as_ref())),
        (
            "limits",
            object(
                doc.limits
                    .entries()
                    .into_iter()
                    .map(|(about, l)| (about.key, limit(l)))
                    .collect(),
            ),
        ),
        (
            "copper",
            object(vec![
                ("temperature_mc", number(doc.copper.temperature_mc)),
                ("plating_nm", number(doc.copper.plating_nm)),
            ]),
        ),
        ("detail", text(doc.detail.as_str())),
        (
            "nets",
            list(doc.nets.iter().map(|n| {
                object(vec![
                    ("id", text(n.id)),
                    ("net", text(&n.net)),
                    ("role", text(n.role.as_str())),
                ])
            })),
        ),
        ("devices", list(doc.devices.iter().map(device))),
        ("ignored", list(doc.ignored.iter().map(component))),
    ];
    if !doc.impedance.is_empty() {
        let all = doc.impedance.iter().map(impedance::write);
        keys.push(("impedance", list(all)));
    }
    object(keys)
}

fn component(c: &ComponentRef) -> Node {
    object(vec![
        ("designator", text(&c.designator)),
        ("source_key", text_or_null(c.source_key.as_ref())),
    ])
}

fn limit(l: Limit) -> Node {
    match l {
        Limit::Estimate(v) => object(vec![("estimate", number(Some(v)))]),
        Limit::Set(v) => object(vec![("value", number(Some(v)))]),
        Limit::Off => node(Val::Null),
    }
}

fn device(d: &PowerDevice) -> Node {
    let mut keys = vec![
        ("id", text(d.id)),
        ("component", component(&d.component)),
        ("kind", text(d.kind.as_str())),
    ];
    match &d.kind {
        DeviceKind::Source {
            v_uv, r_out_uohm, ..
        } => keys.extend([("v_uv", number(*v_uv)), ("r_out_uohm", number(*r_out_uohm))]),
        DeviceKind::Regulator {
            v_out_uv,
            r_out_uohm,
            input,
            ..
        } => keys.extend([
            ("v_out_uv", number(*v_out_uv)),
            ("r_out_uohm", number(*r_out_uohm)),
            (
                "input",
                object(vec![match input {
                    RegulatorInput::Efficiency { ppm } => ("efficiency_ppm", number(*ppm)),
                    RegulatorInput::Bias { na } => ("bias_na", number(*na)),
                }]),
            ),
        ]),
        DeviceKind::Load { current, .. } => keys.push(match current {
            LoadCurrent::Total(ua) => ("current_ua", number(*ua)),
            LoadCurrent::PerPin(pins) => (
                "pin_currents_ua",
                list(
                    pins.iter()
                        .map(|(p, ua)| list([text(p), number(*ua)].into_iter())),
                ),
            ),
        }),
        DeviceKind::Series {
            r_uohm, v_drop_uv, ..
        } => keys.extend([
            ("r_uohm", number(*r_uohm)),
            ("v_drop_uv", number(*v_drop_uv)),
        ]),
    }
    if d.kind.delivers() {
        keys.push(("max_current_ua", number(d.max_current_ua)));
    }
    for (key, t) in d.kind.terminals() {
        let pins = list(t.pins.iter().map(text));
        keys.push((key, object(vec![("net", text(t.net)), ("pins", pins)])));
    }
    object(keys)
}

/// Objects and lists of objects take a line per entry; other lists stay on one line.
fn write(out: &mut String, node: &Node, depth: usize) {
    let inner = "  ".repeat(depth + 1);
    match &node.val {
        Val::Null => out.push_str("null"),
        Val::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Val::Int(v) => out.push_str(&v.to_string()),
        Val::OtherNumber(v) => out.push_str(v),
        Val::Str(s) => out.push_str(&quoted(s)),
        Val::Arr(items) => {
            let lines = items.iter().any(|i| matches!(i.val, Val::Obj(_)));
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if lines {
                    out.push_str(if i > 0 { ",\n" } else { "\n" });
                    out.push_str(&inner);
                } else if i > 0 {
                    out.push_str(", ");
                }
                write(out, item, depth + 1);
            }
            if lines {
                out.push('\n');
                out.push_str(&"  ".repeat(depth));
            }
            out.push(']');
        }
        Val::Obj(keys) => {
            out.push('{');
            for (i, (key, value)) in keys.iter().enumerate() {
                out.push_str(if i > 0 { ",\n" } else { "\n" });
                out.push_str(&inner);
                out.push_str(&quoted(key));
                out.push_str(": ");
                write(out, value, depth + 1);
            }
            out.push('\n');
            out.push_str(&"  ".repeat(depth));
            out.push('}');
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// reader: tree of values with lines → document

fn fail(kind: ErrorKind, at: &At<'_>, message: impl Into<String>) -> SettingsError {
    SettingsError {
        line: Some(at.node.line),
        ..SettingsError::new(kind, &at.path, message)
    }
}

/// A value of the file and where it is.
struct At<'a> {
    node: &'a Node,
    path: String,
}

impl<'a> At<'a> {
    fn wrong(&self, wanted: &str) -> SettingsError {
        let found = self.node.val.what();
        fail(
            ErrorKind::Type,
            self,
            format!("{wanted} is needed here, not {found}"),
        )
    }

    fn keys(&self) -> Result<&'a Keys, SettingsError> {
        match &self.node.val {
            Val::Obj(keys) => Ok(keys),
            _ => Err(self.wrong("an object")),
        }
    }

    /// The object must have no key outside `known` and none twice.
    fn only(&self, known: &[&str]) -> Result<(), SettingsError> {
        for (i, (key, value)) in self.keys()?.iter().enumerate() {
            let at = self.child(key, value);
            if !known.contains(&key.as_str()) {
                return Err(fail(
                    ErrorKind::UnknownField,
                    &at,
                    "the format has no such key here",
                ));
            }
            // bounded: at most `known.len()` different keys come before a repeated one
            if self.keys()?[..i].iter().any(|(k, _)| k == key) {
                return Err(fail(ErrorKind::Duplicate, &at, "the key is written twice"));
            }
        }
        Ok(())
    }

    fn child(&self, key: &str, node: &'a Node) -> At<'a> {
        let dot = if self.path.is_empty() { "" } else { "." };
        At {
            node,
            path: format!("{}{dot}{key}", self.path),
        }
    }

    fn find(&self, key: &str) -> Result<Option<At<'a>>, SettingsError> {
        let found = self.keys()?.iter().find(|(k, _)| k == key);
        Ok(found.map(|(_, node)| self.child(key, node)))
    }

    fn get(&self, key: &str) -> Result<At<'a>, SettingsError> {
        self.find(key)?.ok_or_else(|| {
            let message = format!("the key \"{key}\" is missing");
            fail(ErrorKind::Missing, self, message)
        })
    }

    fn items(&self) -> Result<Vec<At<'a>>, SettingsError> {
        let Val::Arr(items) = &self.node.val else {
            return Err(self.wrong("a list"));
        };
        Ok(items
            .iter()
            .enumerate()
            .map(|(i, node)| At {
                node,
                path: format!("{}[{i}]", self.path),
            })
            .collect())
    }

    fn text(&self) -> Result<&'a str, SettingsError> {
        match &self.node.val {
            Val::Str(s) => Ok(s),
            _ => Err(self.wrong("a text")),
        }
    }

    fn text_or_null(&self) -> Result<Option<String>, SettingsError> {
        match self.node.val {
            Val::Null => Ok(None),
            _ => self.text().map(|s| Some(s.to_string())),
        }
    }

    fn component(&self) -> Result<ComponentRef, SettingsError> {
        self.only(&["designator", "source_key"])?;
        Ok(ComponentRef {
            designator: self.get("designator")?.text()?.to_string(),
            source_key: self.get("source_key")?.text_or_null()?,
        })
    }

    fn int(&self) -> Result<i64, SettingsError> {
        match self.node.val {
            Val::Int(v) => Ok(v),
            _ => Err(self.wrong("a whole number")),
        }
    }

    fn int_or_null(&self) -> Result<Option<i64>, SettingsError> {
        match self.node.val {
            Val::Null => Ok(None),
            _ => self.int().map(Some),
        }
    }

    fn id(&self, kind: IdKind) -> Result<OurId, SettingsError> {
        our_id::parse_kind(self.text()?, kind)
            .map_err(|e| fail(ErrorKind::Value, self, format!("the ID is {e}")))
    }

    fn pins(&self) -> Result<Pins, SettingsError> {
        self.only(&["net", "pins"])?;
        let pins = self.get("pins")?.items()?;
        Ok(Pins {
            net: self.get("net")?.id(IdKind::PowerRail)?,
            pins: pins
                .iter()
                .map(|p| p.text().map(str::to_string))
                .collect::<Result<_, _>>()?,
        })
    }
}

fn read(root: &Node) -> Result<PowerNetwork, SettingsError> {
    let root = At {
        node: root,
        path: String::new(),
    };
    // format and version first: a newer file may have keys this program does not know
    let format = root.get("format")?;
    if format.text()? != FORMAT {
        let message = format!("not a power network settings file (\"{FORMAT}\")");
        return Err(fail(ErrorKind::Format, &format, message));
    }
    let version = root.get("version")?;
    let version_nr = version.int()?;
    match version_nr {
        FIRST_VERSION..=VERSION => {}
        v if v > VERSION => {
            let message = format!("version {v} is newer than this program reads ({VERSION})");
            return Err(fail(ErrorKind::Version, &version, message));
        }
        v => return Err(fail(ErrorKind::Value, &version, format!("no version {v}"))),
    }
    let known = [
        "format",
        "version",
        "id",
        "board",
        "limits",
        "copper",
        "detail",
        "nets",
        "devices",
        "ignored",
        "impedance",
    ];
    // the last one came with version 2
    let first = known.len() - 1;
    root.only(match version_nr {
        FIRST_VERSION => &known[..first],
        _ => &known,
    })?;

    let limits = root.get("limits")?;
    limits.only(&[
        "max_drop_ppm",
        "max_current_density",
        "max_barrel_current_ua",
    ])?;
    let copper = root.get("copper")?;
    copper.only(&["temperature_mc", "plating_nm"])?;
    let detail = root.get("detail")?;
    let word = detail.text()?;
    Ok(PowerNetwork {
        id: root.get("id")?.id(IdKind::PowerNetwork)?,
        board: root.get("board")?.text_or_null()?,
        limits: Limits {
            max_drop_ppm: read_limit(&limits.get("max_drop_ppm")?)?,
            max_current_density: read_limit(&limits.get("max_current_density")?)?,
            max_barrel_current_ua: read_limit(&limits.get("max_barrel_current_ua")?)?,
        },
        copper: Copper {
            temperature_mc: copper.get("temperature_mc")?.int_or_null()?,
            plating_nm: copper.get("plating_nm")?.int_or_null()?,
        },
        detail: Detail::ALL
            .into_iter()
            .find(|d| d.as_str() == word)
            .ok_or_else(|| {
                let message = format!("unknown detail \"{word}\"");
                fail(ErrorKind::Value, &detail, message)
            })?,
        nets: root
            .get("nets")?
            .items()?
            .iter()
            .map(read_net)
            .collect::<Result<_, _>>()?,
        devices: root
            .get("devices")?
            .items()?
            .iter()
            .map(read_device)
            .collect::<Result<_, _>>()?,
        ignored: root
            .get("ignored")?
            .items()?
            .iter()
            .map(At::component)
            .collect::<Result<_, _>>()?,
        impedance: match root.find("impedance")? {
            Some(all) => all
                .items()?
                .iter()
                .map(|i| impedance::read(i, version_nr))
                .collect::<Result<_, _>>()?,
            None => Vec::new(),
        },
    })
}

fn read_limit(l: &At<'_>) -> Result<Limit, SettingsError> {
    if l.node.val == Val::Null {
        return Ok(Limit::Off);
    }
    l.only(&["estimate", "value"])?;
    match (l.find("estimate")?, l.find("value")?) {
        (Some(v), None) => Ok(Limit::Estimate(v.int()?)),
        (None, Some(v)) => Ok(Limit::Set(v.int()?)),
        _ => Err(fail(
            ErrorKind::Missing,
            l,
            "exactly one of \"estimate\" and \"value\" is needed, or null for no limit",
        )),
    }
}

fn read_net(n: &At<'_>) -> Result<PowerNet, SettingsError> {
    n.only(&["id", "net", "role"])?;
    let role = n.get("role")?;
    let word = role.text()?;
    Ok(PowerNet {
        id: n.get("id")?.id(IdKind::PowerRail)?,
        net: n.get("net")?.text()?.to_string(),
        role: NetRole::ALL
            .into_iter()
            .find(|r| r.as_str() == word)
            .ok_or_else(|| fail(ErrorKind::Value, &role, format!("unknown role \"{word}\"")))?,
    })
}

fn read_device(d: &At<'_>) -> Result<PowerDevice, SettingsError> {
    let kind_at = d.get("kind")?;
    let only = |own: &[&str]| d.only(&[&["id", "component", "kind"], own].concat());
    let int = |key: &str| d.get(key)?.int_or_null();
    let pins = |key: &str| d.get(key)?.pins();
    let kind = match kind_at.text()? {
        "source" => {
            only(&["v_uv", "r_out_uohm", "max_current_ua", "pos", "neg"])?;
            DeviceKind::Source {
                v_uv: int("v_uv")?,
                r_out_uohm: int("r_out_uohm")?,
                pos: pins("pos")?,
                neg: pins("neg")?,
            }
        }
        "regulator" => {
            only(&[
                "v_out_uv",
                "r_out_uohm",
                "input",
                "max_current_ua",
                "in_pos",
                "in_neg",
                "out_pos",
                "out_neg",
            ])?;
            DeviceKind::Regulator {
                v_out_uv: int("v_out_uv")?,
                r_out_uohm: int("r_out_uohm")?,
                input: read_input(&d.get("input")?)?,
                in_pos: pins("in_pos")?,
                in_neg: pins("in_neg")?,
                out_pos: pins("out_pos")?,
                out_neg: pins("out_neg")?,
            }
        }
        "load" => {
            only(&["current_ua", "pin_currents_ua", "pos", "neg"])?;
            let current = match (d.find("current_ua")?, d.find("pin_currents_ua")?) {
                (_, None) => LoadCurrent::Total(int("current_ua")?),
                (None, Some(list)) => LoadCurrent::PerPin(read_pin_currents(&list)?),
                (Some(_), Some(list)) => {
                    let message = "either \"current_ua\" or \"pin_currents_ua\", not both";
                    return Err(fail(ErrorKind::UnknownField, &list, message));
                }
            };
            DeviceKind::Load {
                current,
                pos: pins("pos")?,
                neg: pins("neg")?,
            }
        }
        "series" => {
            only(&["r_uohm", "v_drop_uv", "a", "b"])?;
            DeviceKind::Series {
                r_uohm: int("r_uohm")?,
                v_drop_uv: int("v_drop_uv")?,
                a: pins("a")?,
                b: pins("b")?,
            }
        }
        other => {
            let message = format!("unknown device kind \"{other}\"");
            return Err(fail(ErrorKind::Value, &kind_at, message));
        }
    };
    let max_current_ua = match kind.delivers() {
        true => int("max_current_ua")?,
        false => None,
    };
    Ok(PowerDevice {
        id: d.get("id")?.id(IdKind::PowerDevice)?,
        component: d.get("component")?.component()?,
        kind,
        max_current_ua,
    })
}

fn read_input(input: &At<'_>) -> Result<RegulatorInput, SettingsError> {
    input.only(&["efficiency_ppm", "bias_na"])?;
    match (input.find("efficiency_ppm")?, input.find("bias_na")?) {
        (Some(v), None) => Ok(RegulatorInput::Efficiency {
            ppm: v.int_or_null()?,
        }),
        (None, Some(v)) => Ok(RegulatorInput::Bias {
            na: v.int_or_null()?,
        }),
        _ => Err(fail(
            ErrorKind::Missing,
            input,
            "exactly one of \"efficiency_ppm\" and \"bias_na\" is needed",
        )),
    }
}

fn read_pin_currents(list: &At<'_>) -> Result<Vec<(String, Option<i64>)>, SettingsError> {
    let mut out = Vec::new();
    for pair in list.items()? {
        let [pin, ua] = &pair.items()?[..] else {
            return Err(pair.wrong("a pair [pin, current]"));
        };
        out.push((pin.text()?.to_string(), ua.int_or_null()?));
    }
    Ok(out)
}

/// The line of a field path such as `devices[2].pos.net`; of the deepest part of it that the text has.
fn line_of(root: &Node, path: &str) -> u32 {
    let mut at = root;
    for part in path.split(['.', '[']).filter(|p| !p.is_empty()) {
        let next = match &at.val {
            Val::Obj(keys) => keys.iter().find(|(k, _)| k == part).map(|(_, n)| n),
            Val::Arr(items) => part
                .trim_end_matches(']')
                .parse::<usize>()
                .ok()
                .and_then(|i| items.get(i)),
            _ => None,
        };
        match next {
            Some(n) => at = n,
            None => break,
        }
    }
    at.line
}
