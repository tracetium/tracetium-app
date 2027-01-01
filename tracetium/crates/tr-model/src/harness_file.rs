//! Text form of the harness document ([`crate::harness`]): reader and writer of the `.TrHar` file.
//!
//! The same rules as the harness library file ([`crate::harness_lib_file`]), whose key reader this module uses: a JSON
//! object written in ONE canonical way (UTF-8, LF, 2 spaces of indent, a final newline, keys in the fixed order of
//! this module, connectors and wires sorted by ID, integers only), read strictly into a candidate that
//! [`Harness::validate`] checks. Any problem names the JSON path and the line, and nothing is returned. Every key is
//! always written; an empty text and 0 mean "not given". A wire end is `["hcn_…", "3"]`, a free end an object with the part on it.

use crate::harness::{Cavity, End, Harness, HarnessConnector, HarnessError, Part, Wire};
use crate::harness_lib_file::{at, check_header, id, list, read_id, utf8, Fields};
use crate::our_id::IdKind;
use crate::our_json::{self, quoted, Limits, Node, Val};

/// Value of the `format` key.
pub const FORMAT: &str = "tracetium-harness";
/// The format version this program writes, and the newest it reads.
pub const VERSION: i64 = 1;
/// File name extension (without the dot).
pub const EXTENSION: &str = "TrHar";

impl Harness {
    /// The canonical text. `Err` when the harness breaks an invariant.
    pub fn to_text(&self) -> Result<String, HarnessError> {
        self.validate()?;
        let mut h = self.clone();
        h.normalize();
        Ok(write(&h))
    }

    /// Reads a harness from its text with the default [`Limits`]. Connectors and wires come back in ID order.
    pub fn from_text(text: &str) -> Result<Harness, HarnessError> {
        Harness::from_text_with(text, Limits::default())
    }

    /// Reads a harness from the bytes of a file (must be UTF-8).
    pub fn from_bytes(bytes: &[u8]) -> Result<Harness, HarnessError> {
        Harness::from_text(utf8(bytes)?)
    }

    /// Reads a harness from its text with the given limits.
    pub fn from_text_with(text: &str, limits: Limits) -> Result<Harness, HarnessError> {
        let root = our_json::parse(text, limits).map_err(|e| HarnessError {
            path: String::new(),
            line: Some(e.line),
            message: e.message,
        })?;
        let mut h = read(&root)?;
        h.validate()?;
        h.normalize();
        Ok(h)
    }
}

fn end_text(end: &End) -> String {
    match end {
        End::Pin(e) => format!("[{}, {}]", id(e.connector), quoted(&e.pin)),
        End::Free(part) => format!(
            "{{\"mpn\": {}, \"maker\": {}}}",
            quoted(&part.mpn),
            quoted(&part.maker)
        ),
    }
}

/// The cavities, one on a line.
fn cavities(pins: &[Cavity]) -> String {
    if pins.is_empty() {
        return "[]".to_string();
    }
    let lines: Vec<String> = pins
        .iter()
        .map(|p| {
            format!(
                "        {{\"number\": {}, \"contact\": {}, \"contact_maker\": {}}}",
                quoted(&p.number),
                quoted(&p.contact.mpn),
                quoted(&p.contact.maker)
            )
        })
        .collect();
    format!("[\n{}\n      ]", lines.join(",\n"))
}

fn write(h: &Harness) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"format\": {},\n", quoted(FORMAT)));
    out.push_str(&format!("  \"version\": {VERSION},\n"));
    out.push_str(&format!("  \"id\": {},\n", id(h.id)));
    out.push_str(&format!("  \"name\": {},\n", quoted(&h.name)));
    out.push_str(&format!("  \"length\": {},\n", h.length));
    out.push_str(&format!("  \"note\": {},\n", quoted(&h.note)));
    let connectors: Vec<Vec<(&str, String)>> = h
        .connectors
        .iter()
        .map(|c| {
            vec![
                ("id", id(c.id)),
                ("designator", quoted(&c.designator)),
                ("mpn", quoted(&c.mpn)),
                ("maker", quoted(&c.maker)),
                ("pins", cavities(&c.pins)),
                ("note", quoted(&c.note)),
            ]
        })
        .collect();
    list(&mut out, "connectors", &connectors, false);
    let wires: Vec<Vec<(&str, String)>> = h
        .wires
        .iter()
        .map(|w| {
            vec![
                ("id", id(w.id)),
                ("from", end_text(&w.from)),
                ("to", end_text(&w.to)),
                ("signal", quoted(&w.signal)),
                ("colour", quoted(&w.colour)),
                ("mpn", quoted(&w.part.mpn)),
                ("maker", quoted(&w.part.maker)),
                ("area", w.area.to_string()),
                ("diameter", w.diameter.to_string()),
                ("length", w.length.to_string()),
                ("note", quoted(&w.note)),
            ]
        })
        .collect();
    list(&mut out, "wires", &wires, true);
    out.push_str("}\n");
    out
}

const KEYS: [&str; 8] = [
    "format",
    "version",
    "id",
    "name",
    "length",
    "note",
    "connectors",
    "wires",
];
const CONNECTOR_KEYS: [&str; 6] = ["id", "designator", "mpn", "maker", "pins", "note"];
const CAVITY_KEYS: [&str; 3] = ["number", "contact", "contact_maker"];
const WIRE_KEYS: [&str; 11] = [
    "id", "from", "to", "signal", "colour", "mpn", "maker", "area", "diameter", "length", "note",
];
const PART_KEYS: [&str; 2] = ["mpn", "maker"];

fn read(root: &Node) -> Result<Harness, HarnessError> {
    check_header(root, FORMAT, VERSION, "a harness")?;
    let top = Fields::new("", root, &KEYS)?;
    top.text("format")?;
    top.int("version", 1, VERSION)?;
    let mut connectors = Vec::new();
    let (path, items) = top.items("connectors")?;
    for (i, node) in items.iter().enumerate() {
        let f = Fields::new(&format!("{path}[{i}]"), node, &CONNECTOR_KEYS)?;
        let mut pins = Vec::new();
        let (path, items) = f.items("pins")?;
        for (k, node) in items.iter().enumerate() {
            let f = Fields::new(&format!("{path}[{k}]"), node, &CAVITY_KEYS)?;
            pins.push(Cavity {
                number: f.text("number")?,
                contact: Part {
                    mpn: f.text("contact")?,
                    maker: f.text("contact_maker")?,
                },
            });
        }
        connectors.push(HarnessConnector {
            id: f.id("id", IdKind::HarnessConnector)?,
            designator: f.text("designator")?,
            mpn: f.text("mpn")?,
            maker: f.text("maker")?,
            pins,
            note: f.text("note")?,
        });
    }
    let mut wires = Vec::new();
    let (path, items) = top.items("wires")?;
    for (i, node) in items.iter().enumerate() {
        let f = Fields::new(&format!("{path}[{i}]"), node, &WIRE_KEYS)?;
        wires.push(Wire {
            id: f.id("id", IdKind::Wire)?,
            from: wire_end(&f, "from")?,
            to: wire_end(&f, "to")?,
            signal: f.text("signal")?,
            colour: f.text("colour")?,
            part: part(&f)?,
            diameter: f.int("diameter", 0, crate::harness::MAX_DIAMETER)?,
            area: f.int("area", 0, crate::harness::MAX_AREA)?,
            length: f.int("length", 0, crate::harness::MAX_LENGTH)?,
            note: f.text("note")?,
        });
    }
    Ok(Harness {
        id: top.id("id", IdKind::Harness)?,
        name: top.text("name")?,
        length: top.int("length", 0, crate::harness::MAX_LENGTH)?,
        note: top.text("note")?,
        connectors,
        wires,
    })
}

fn part(f: &Fields) -> Result<Part, HarnessError> {
    Ok(Part {
        mpn: f.text("mpn")?,
        maker: f.text("maker")?,
    })
}

fn wire_end(f: &Fields, key: &str) -> Result<End, HarnessError> {
    let (path, node) = f.get(key);
    let items = match &node.val {
        Val::Obj(_) => return Ok(End::Free(part(&Fields::new(&path, node, &PART_KEYS)?)?)),
        Val::Arr(items) => items,
        other => {
            return Err(at(
                &path,
                node,
                format!(
                    "[connector, pin] or the part of a free end is expected, not {}",
                    other.what()
                ),
            ))
        }
    };
    let [connector, pin] = items.as_slice() else {
        return Err(at(
            &path,
            node,
            format!("[connector, pin] is expected, not {} entries", items.len()),
        ));
    };
    let connector = read_id(&format!("{path}[0]"), connector, IdKind::HarnessConnector)?;
    match &pin.val {
        Val::Str(p) => Ok(End::at(connector, p)),
        other => Err(at(
            &format!("{path}[1]"),
            pin,
            format!("a pin number as text is expected, not {}", other.what()),
        )),
    }
}
