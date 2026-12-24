//! Library symbols as the files hold them (`lib_symbols` of a schematic, `.kicad_sym` libraries).
//!
//! A symbol's own coordinates are millimetres with **Y up** (observed: pin 1 of a vertical resistor sits at
//! `(at 0 3.81 270)` above the body in every format version from 6.0 to 10.0), unlike the sheet (Y down).
//! Unit sub-symbols are named `<name>_<unit>_<style>`: unit 0 = every unit, style 0 = every body style.
//!
//! [`read_symbol_lib_text`] / [`read_symbol_lib_file`] read a standalone symbol library file (`.kicad_sym`, root
//! list `kicad_symbol_lib`) with a format-version gate: a file newer than the newest one the tests hold is refused
//! with the reason, as a footprint library file is.

use crate::num::{decimal, mm_to_coord};
use crate::sexpr::{Doc, Node};
use tr_model::sch::PinElectrical;
use tr_model::units::{Coord, Point};

#[derive(Debug, Clone, PartialEq)]
pub struct LibPin {
    pub number: String,
    pub name: String,
    /// Electrical type word as written (`input`, `power_in`, `passive`, …).
    pub kind: String,
    /// Graphic style word as written (`line`, `inverted`, `clock`, …).
    pub shape: String,
    /// The connection point.
    pub at: Point,
    /// Direction from the connection point towards the body, degrees (0 = +X, 90 = +Y, Y up).
    pub angle: i32,
    pub length: Coord,
    pub hidden: bool,
}

impl LibPin {
    /// Nearest electrical type of the model (the exact word stays in [`LibPin::kind`]).
    pub fn electrical(&self) -> PinElectrical {
        match self.kind.as_str() {
            "input" => PinElectrical::Input,
            "output" => PinElectrical::Output,
            "bidirectional" => PinElectrical::Io,
            "tri_state" => PinElectrical::HiZ,
            "power_in" | "power_out" => PinElectrical::Power,
            "open_collector" => PinElectrical::OpenCollector,
            "open_emitter" => PinElectrical::OpenEmitter,
            _ => PinElectrical::Passive,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Graphic {
    Rect {
        a: Point,
        b: Point,
        filled: bool,
        width: Coord,
    },
    Polyline {
        pts: Vec<Point>,
        filled: bool,
        width: Coord,
    },
    Circle {
        center: Point,
        radius: Coord,
        filled: bool,
        width: Coord,
    },
    /// Three points on the arc: start, a point between, end.
    Arc {
        start: Point,
        mid: Point,
        end: Point,
        filled: bool,
        width: Coord,
    },
    Text {
        at: Point,
        angle: f64,
        text: String,
        size: Coord,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct UnitPart {
    /// 0 = every unit.
    pub unit: i32,
    /// 0 = every body style, 1 = normal, 2 = alternate.
    pub style: i32,
    pub pins: Vec<LibPin>,
    pub graphics: Vec<Graphic>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LibSymbol {
    /// Name as written (`Device:R` inside a schematic, `R` in a library).
    pub name: String,
    pub extends: Option<String>,
    /// Marked `(power)`: a power symbol.
    pub power: bool,
    pub pin_numbers_hidden: bool,
    pub pin_names_hidden: bool,
    /// The symbol's `(property "Name" "value" …)` lists, name and value as written, in file order (Reference,
    /// Value, Footprint, Datasheet, Description and any own fields). A derived symbol (`extends`) takes a property
    /// it does not write itself from its parent.
    pub properties: Vec<(String, String)>,
    pub parts: Vec<UnitPart>,
    /// Graphic kinds met that the reader does not turn into model objects yet, and pins it cannot read (with their
    /// number), kind → count.
    pub skipped: Vec<(String, usize)>,
}

impl LibSymbol {
    /// Highest unit number (at least 1).
    pub fn unit_count(&self) -> i32 {
        self.parts.iter().map(|p| p.unit).max().unwrap_or(1).max(1)
    }
    /// Has an alternate body style.
    pub fn has_alternate(&self) -> bool {
        self.parts.iter().any(|p| p.style >= 2)
    }
    /// The value of the property `name` as written (`None` when the symbol has none of that name).
    pub fn property(&self, name: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
    /// `Reference` (the designator prefix, `U`, `R`, `#PWR`), empty when there is none.
    pub fn reference(&self) -> &str {
        self.property("Reference").unwrap_or_default()
    }
    /// `Value`, empty when there is none.
    pub fn value(&self) -> &str {
        self.property("Value").unwrap_or_default()
    }
    /// `Footprint` (`lib:name`), empty when there is none.
    pub fn footprint(&self) -> &str {
        self.property("Footprint").unwrap_or_default()
    }
    /// `Description`, or `ki_description` of the files before 8.0, empty when there is neither.
    pub fn description(&self) -> &str {
        self.property("Description")
            .filter(|d| !d.is_empty())
            .or_else(|| self.property("ki_description"))
            .unwrap_or_default()
    }
    pub fn pins(&self) -> impl Iterator<Item = (&UnitPart, &LibPin)> {
        self.parts
            .iter()
            .flat_map(|p| p.pins.iter().map(move |pin| (p, pin)))
    }
}

fn xy(n: &Node, src: &str, name: &str) -> Option<Point> {
    let c = n.child(src, name)?;
    Some(Point::new(
        mm_to_coord(&c.arg(src, 0)?)?,
        mm_to_coord(&c.arg(src, 1)?)?,
    ))
}

fn stroke_width(n: &Node, src: &str) -> Coord {
    n.child(src, "stroke")
        .and_then(|s| s.prop(src, "width"))
        .and_then(|w| mm_to_coord(&w))
        .unwrap_or(0)
}

fn filled(n: &Node, src: &str) -> bool {
    n.child(src, "fill")
        .and_then(|f| f.prop(src, "type"))
        .is_some_and(|t| t != "none")
}

/// `yes` / `no` child (`(hide yes)`) or a bare flag (`hide`) – both spellings occur, by format version.
pub fn flag(n: &Node, src: &str, word: &str) -> bool {
    n.has_flag(src, word) || n.prop(src, word).is_some_and(|v| v == "yes")
}

fn pin(n: &Node, src: &str) -> Option<LibPin> {
    let at = n.child(src, "at")?;
    Some(LibPin {
        kind: n.arg(src, 0)?.into_owned(),
        shape: n.arg(src, 1).map(|s| s.into_owned()).unwrap_or_default(),
        at: Point::new(
            mm_to_coord(&at.arg(src, 0)?)?,
            mm_to_coord(&at.arg(src, 1)?)?,
        ),
        angle: at
            .arg(src, 2)
            .and_then(|a| decimal(&a))
            .map_or(0, |a| a.round() as i32)
            .rem_euclid(360),
        length: n
            .prop(src, "length")
            .and_then(|l| mm_to_coord(&l))
            .unwrap_or(0),
        name: n
            .prop(src, "name")
            .map(|s| s.into_owned())
            .unwrap_or_default(),
        // `~` stands for "empty" (measured: mounting-hole pins numbered `~` are exported with an empty number)
        number: n
            .prop(src, "number")
            .map(|s| s.into_owned())
            .filter(|s| s != "~")
            .unwrap_or_default(),
        hidden: flag(n, src, "hide"),
    })
}

fn part(n: &Node, src: &str, out: &mut UnitPart, skipped: &mut Vec<(String, usize)>) {
    for c in n.args() {
        let Some(h) = c.head(src) else { continue };
        let g = match h {
            "pin" => {
                match pin(c, src) {
                    Some(p) => out.pins.push(p),
                    // a lost electrical connection is told, never dropped silently
                    None => {
                        let what = match c.prop(src, "number").filter(|n| n != "~") {
                            Some(num) => {
                                format!("pin \"{num}\" with an unreadable type or position")
                            }
                            None => "pin with an unreadable type or position".to_string(),
                        };
                        match skipped.iter_mut().find(|(k, _)| *k == what) {
                            Some(e) => e.1 += 1,
                            None => skipped.push((what, 1)),
                        }
                    }
                }
                continue;
            }
            "rectangle" => (|| {
                Some(Graphic::Rect {
                    a: xy(c, src, "start")?,
                    b: xy(c, src, "end")?,
                    filled: filled(c, src),
                    width: stroke_width(c, src),
                })
            })(),
            "polyline" => c.child(src, "pts").map(|pts| Graphic::Polyline {
                pts: pts
                    .children(src, "xy")
                    .filter_map(|p| {
                        Some(Point::new(
                            mm_to_coord(&p.arg(src, 0)?)?,
                            mm_to_coord(&p.arg(src, 1)?)?,
                        ))
                    })
                    .collect(),
                filled: filled(c, src),
                width: stroke_width(c, src),
            }),
            "circle" => (|| {
                Some(Graphic::Circle {
                    center: xy(c, src, "center")?,
                    radius: mm_to_coord(&c.prop(src, "radius")?)?,
                    filled: filled(c, src),
                    width: stroke_width(c, src),
                })
            })(),
            "arc" => (|| {
                Some(Graphic::Arc {
                    start: xy(c, src, "start")?,
                    mid: xy(c, src, "mid")?,
                    end: xy(c, src, "end")?,
                    filled: filled(c, src),
                    width: stroke_width(c, src),
                })
            })(),
            "text" => (|| {
                let at = c.child(src, "at")?;
                Some(Graphic::Text {
                    at: Point::new(
                        mm_to_coord(&at.arg(src, 0)?)?,
                        mm_to_coord(&at.arg(src, 1)?)?,
                    ),
                    // library text angles are tenths of a degree up to 7.0 and degrees later; kept as written
                    angle: at.arg(src, 2).and_then(|a| decimal(&a)).unwrap_or(0.0),
                    text: c.arg(src, 0)?.into_owned(),
                    size: c
                        .child(src, "effects")
                        .and_then(|e| e.child(src, "font"))
                        .and_then(|f| f.child(src, "size"))
                        .and_then(|s| s.arg(src, 0))
                        .and_then(|h| mm_to_coord(&h))
                        .unwrap_or(127_000_000),
                })
            })(),
            // settings of the symbol itself, not graphics
            "property"
            | "pin_names"
            | "pin_numbers"
            | "in_bom"
            | "on_board"
            | "power"
            | "extends"
            | "exclude_from_sim"
            | "embedded_fonts"
            | "unit_name"
            | "symbol"
            | "duplicate_pin_numbers_are_jumpers"
            | "in_pos_files" => continue,
            _ => None,
        };
        match g {
            Some(g) => out.graphics.push(g),
            None => match skipped.iter_mut().find(|(k, _)| k == h) {
                Some(e) => e.1 += 1,
                None => skipped.push((h.to_string(), 1)),
            },
        }
    }
}

/// `<name>_<unit>_<style>` → (unit, style).
fn unit_style(sub: &str) -> Option<(i32, i32)> {
    let mut it = sub.rsplitn(3, '_');
    let style = it.next()?.parse().ok()?;
    let unit = it.next()?.parse().ok()?;
    it.next()?;
    Some((unit, style))
}

/// Read one `(symbol "name" …)` list of a library or of a schematic's `lib_symbols`.
pub fn read_symbol(n: &Node, src: &str) -> Option<LibSymbol> {
    if !n.is(src, "symbol") {
        return None;
    }
    let mut s = LibSymbol {
        name: n.arg(src, 0)?.into_owned(),
        extends: n.prop(src, "extends").map(|e| e.into_owned()),
        // `(power)` up to 9.0, `(power global|local)` in 10.0 – the list's presence is the mark
        power: n.child(src, "power").is_some(),
        pin_numbers_hidden: n
            .child(src, "pin_numbers")
            .is_some_and(|p| flag(p, src, "hide")),
        pin_names_hidden: n
            .child(src, "pin_names")
            .is_some_and(|p| flag(p, src, "hide")),
        properties: n
            .children(src, "property")
            .filter_map(|p| {
                Some((
                    p.arg(src, 0)?.into_owned(),
                    p.arg(src, 1).map(|v| v.into_owned()).unwrap_or_default(),
                ))
            })
            .collect(),
        ..Default::default()
    };
    // graphics written directly in the symbol (none in observed files, harmless to accept)
    let mut own = UnitPart::default();
    part(n, src, &mut own, &mut s.skipped);
    if !own.pins.is_empty() || !own.graphics.is_empty() {
        s.parts.push(own);
    }
    for sub in n.children(src, "symbol") {
        let name = sub.arg(src, 0).unwrap_or_default();
        let (unit, style) = unit_style(&name).unwrap_or((0, 0));
        let mut p = UnitPart {
            unit,
            style,
            ..Default::default()
        };
        part(sub, src, &mut p, &mut s.skipped);
        s.parts.push(p);
    }
    Some(s)
}

/// The symbol `name` of `v`; a library names a parent without the library prefix.
fn named<'a>(v: &'a [LibSymbol], name: &str) -> Option<&'a LibSymbol> {
    v.iter()
        .find(|s| s.name == name || s.name.rsplit(':').next() == Some(name))
}

/// All symbols of a `lib_symbols` list or of a library root, with `extends` resolved inside the same list (the
/// derived symbol takes its parent's parts when it has none of its own, and every property it does not write
/// itself).
pub fn read_symbols(list: &Node, src: &str) -> Vec<LibSymbol> {
    let mut v: Vec<LibSymbol> = list
        .children(src, "symbol")
        .filter_map(|n| read_symbol(n, src))
        .collect();
    for i in 0..v.len() {
        let mut parent = v[i].extends.clone();
        let mut guard = 0;
        let mut inherited = Vec::new();
        while let Some(pn) = parent.take() {
            guard += 1;
            if guard > 16 {
                break;
            }
            let Some(p) = named(&v, &pn) else { break };
            for (k, val) in &p.properties {
                if v[i].property(k).is_none() && !inherited.iter().any(|(n, _)| n == k) {
                    inherited.push((k.clone(), val.clone()));
                }
            }
            parent = p.extends.clone();
        }
        v[i].properties.extend(inherited);
    }
    for i in 0..v.len() {
        if !v[i].parts.is_empty() {
            continue;
        }
        let mut parent = v[i].extends.clone();
        let mut guard = 0;
        while let Some(pn) = parent.take() {
            guard += 1;
            if guard > 16 {
                break;
            }
            let Some(p) = named(&v, &pn) else { break };
            if p.parts.is_empty() {
                parent = p.extends.clone();
            } else {
                let (parts, power) = (p.parts.clone(), p.power);
                v[i].parts = parts;
                v[i].power |= power;
            }
        }
    }
    v
}

/// The newest symbol library format version read: the version of the newest `.kicad_sym` file the tests hold
/// (release 10.0). A file of a later version is refused – its new lists could change what the known ones mean.
pub const NEWEST_SYM_VERSION: u32 = 20_251_024;

/// Largest symbol library file read (bytes); the largest shipped libraries are a few megabytes.
pub const MAX_SYM_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Why a symbol library file cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolFileError {
    /// The file could not be read from the disk.
    Io(String),
    /// The file is larger than [`MAX_SYM_FILE_BYTES`].
    TooLarge(u64),
    /// The text is no S-expression.
    Parse(String),
    /// The root list is not `kicad_symbol_lib` (its name, empty when there is none).
    NotLibrary(String),
    /// Written in a format version newer than [`NEWEST_SYM_VERSION`].
    TooNew(u32),
    /// `(version …)` is written but is no version number (text, negative, or larger than any version); as written.
    BadVersion(String),
    /// A position or size beyond [`crate::range::MAX_COORD`] (the sentence which one).
    OutOfRange(String),
}

impl std::fmt::Display for SymbolFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SymbolFileError::Io(e) => write!(f, "the symbol library file cannot be read ({e})"),
            SymbolFileError::TooLarge(n) => write!(
                f,
                "the symbol library file is {n} bytes long – more than the {MAX_SYM_FILE_BYTES} bytes a symbol library file is read up to"
            ),
            SymbolFileError::Parse(e) => write!(f, "the symbol library file does not parse ({e})"),
            SymbolFileError::OutOfRange(e) => {
                write!(f, "the symbol library file is damaged ({e})")
            }
            SymbolFileError::NotLibrary(r) if r.is_empty() => {
                write!(f, "the file is not a symbol library (it is empty)")
            }
            SymbolFileError::NotLibrary(r) => {
                write!(f, "the file is not a symbol library (it starts with \"{r}\")")
            }
            SymbolFileError::TooNew(v) => write!(
                f,
                "the symbol library file has format version {v}, newer than the newest this version reads ({NEWEST_SYM_VERSION}) – save it in an older format version or use a newer Tracetium"
            ),
            SymbolFileError::BadVersion(v) => write!(
                f,
                "the symbol library file names format version \"{v}\", which is no version number – the file is damaged or not written by a known editor"
            ),
        }
    }
}

impl std::error::Error for SymbolFileError {}

/// A symbol library file read.
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolLibFile {
    /// `(version N)` of the file (0 when the file names none).
    pub version: u32,
    /// `(generator …)`, empty when there is none.
    pub generator: String,
    /// The file's symbols in file order, `extends` resolved inside the file.
    pub symbols: Vec<LibSymbol>,
    /// What of the file the reader does not take, one sentence each – never dropped silently.
    pub warnings: Vec<String>,
}

impl SymbolLibFile {
    /// The symbol `name` (without a library prefix).
    pub fn symbol(&self, name: &str) -> Option<&LibSymbol> {
        named(&self.symbols, name)
    }
}

/// Read the text of a symbol library file (`.kicad_sym`).
pub fn read_symbol_lib_text(text: &str) -> Result<SymbolLibFile, SymbolFileError> {
    let doc = Doc::parse(text.to_string()).map_err(|e| SymbolFileError::Parse(e.to_string()))?;
    let src = doc.src();
    let root = doc
        .root()
        .ok_or_else(|| SymbolFileError::NotLibrary(String::new()))?;
    let head = root.head(src).unwrap_or_default();
    if head != "kicad_symbol_lib" {
        return Err(SymbolFileError::NotLibrary(head.to_string()));
    }
    // missing → 0; written but no u32 (text, negative, overflowing) → refused, never read as an old version
    let version = match root.prop(src, "version") {
        None => 0,
        Some(v) => v
            .parse::<u32>()
            .map_err(|_| SymbolFileError::BadVersion(v.into_owned()))?,
    };
    if version > NEWEST_SYM_VERSION {
        return Err(SymbolFileError::TooNew(version));
    }
    crate::range::check(root, src).map_err(SymbolFileError::OutOfRange)?;
    let generator = root
        .prop(src, "generator")
        .map(|g| g.into_owned())
        .unwrap_or_default();
    let symbols = read_symbols(root, src);
    let mut warnings = Vec::new();
    for s in &symbols {
        for (kind, n) in &s.skipped {
            let what = if *n == 1 {
                kind.clone()
            } else {
                format!("{kind} ({n}×)")
            };
            warnings.push(format!("symbol \"{}\": {what} not imported", s.name));
        }
        if let Some(p) = &s.extends {
            if s.parts.is_empty() && named(&symbols, p).is_none() {
                warnings.push(format!(
                    "symbol \"{}\": its parent \"{p}\" is not in the file – it has no graphics or pins",
                    s.name
                ));
            }
        }
    }
    Ok(SymbolLibFile {
        version,
        generator,
        symbols,
        warnings,
    })
}

/// Read a symbol library file (`.kicad_sym`) from the disk.
pub fn read_symbol_lib_file(path: &std::path::Path) -> Result<SymbolLibFile, SymbolFileError> {
    let len = std::fs::metadata(path)
        .map_err(|e| SymbolFileError::Io(e.to_string()))?
        .len();
    if len > MAX_SYM_FILE_BYTES {
        return Err(SymbolFileError::TooLarge(len));
    }
    let bytes = std::fs::read(path).map_err(|e| SymbolFileError::Io(e.to_string()))?;
    let text = String::from_utf8(bytes)
        .map_err(|e| SymbolFileError::Parse(format!("not UTF-8 text: {e}")))?;
    read_symbol_lib_text(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_units_pins_graphics() {
        let d = Doc::parse(
            r#"(lib_symbols
  (symbol "L:U" (pin_numbers hide) (pin_names (offset 0) (hide yes))
    (symbol "U_0_1" (rectangle (start -2.54 2.54) (end 2.54 -2.54) (stroke (width 0.254)) (fill (type background))))
    (symbol "U_1_1" (pin input line (at -5.08 0 0) (length 2.54) (name "A") (number "1")))
    (symbol "U_2_1" (pin output inverted (at 5.08 0 180) (length 2.54) hide (name "Y") (number "2"))
                    (circle (center 0 0) (radius 1.27) (stroke (width 0)) (fill (type none)))
                    (bezier (pts (xy 0 0))))
    (symbol "U_2_2" (pin power_in line (at 0 5.08 270) (length 0) (hide yes) (name "V") (number "3")))
  )
  (symbol "L:P" (power) (extends "U"))
)"#
            .to_string(),
        )
        .unwrap();
        let v = read_symbols(d.root().unwrap(), d.src());
        assert_eq!(v.len(), 2);
        let u = &v[0];
        assert_eq!(u.name, "L:U");
        assert!(u.pin_numbers_hidden && u.pin_names_hidden && !u.power);
        assert_eq!(u.unit_count(), 2);
        assert!(u.has_alternate());
        let pins: Vec<_> = u
            .pins()
            .map(|(p, pin)| (p.unit, p.style, pin.number.as_str(), pin.hidden))
            .collect();
        assert_eq!(
            pins,
            [(1, 1, "1", false), (2, 1, "2", true), (2, 2, "3", true)]
        );
        assert_eq!(u.parts[1].pins[0].at, Point::new(-508_000_000, 0));
        assert_eq!(u.parts[1].pins[0].electrical(), PinElectrical::Input);
        assert_eq!(u.parts[3].pins[0].angle, 270);
        assert!(matches!(
            u.parts[0].graphics[0],
            Graphic::Rect {
                filled: true,
                width: 25_400_000,
                ..
            }
        ));
        assert_eq!(u.skipped, [("bezier".to_string(), 1)]);
        // derived symbol: parts of the parent, its own power mark
        assert!(v[1].power);
        assert_eq!(v[1].parts.len(), 4);
    }

    #[test]
    fn unit_style_names() {
        assert_eq!(unit_style("R_0_1"), Some((0, 1)));
        assert_eq!(unit_style("74LS125_4_2"), Some((4, 2)));
        assert_eq!(unit_style("A_B_C_12_1"), Some((12, 1)));
        assert_eq!(unit_style("plain"), None);
    }

    /// A hand-written library file: a two-unit part with an alternate body style, a power symbol, a derived symbol.
    const LIB: &str = r##"(kicad_symbol_lib
	(version 20241209)
	(generator "hand")
	(symbol "QUAD_NAND"
		(pin_names (offset 1.016))
		(in_bom yes) (on_board yes)
		(property "Reference" "U" (at 0 7.62 0) (effects (font (size 1.27 1.27))))
		(property "Value" "QUAD_NAND" (at 0 -7.62 0) (effects (font (size 1.27 1.27))))
		(property "Footprint" "Package_SO:SOIC-14" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
		(property "Datasheet" "~" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
		(property "Description" "Two NAND gates and their supply" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
		(property "Supplier" "ACME 42" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
		(symbol "QUAD_NAND_1_1"
			(arc (start 0 2.54) (mid 2.54 0) (end 0 -2.54) (stroke (width 0.254) (type default)) (fill (type background)))
			(pin input line (at -5.08 1.27 0) (length 2.54) (name "A" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
			(pin input line (at -5.08 -1.27 0) (length 2.54) (name "B" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))
			(pin output inverted (at 5.08 0 180) (length 2.54) (name "Y" (effects (font (size 1.27 1.27)))) (number "3" (effects (font (size 1.27 1.27)))))
		)
		(symbol "QUAD_NAND_1_2"
			(circle (center 0 0) (radius 2.54) (stroke (width 0.254) (type default)) (fill (type none)))
			(pin input inverted (at -5.08 1.27 0) (length 2.54) (name "A" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
		)
		(symbol "QUAD_NAND_2_1"
			(pin input line (at -5.08 1.27 0) (length 2.54) (name "A" (effects (font (size 1.27 1.27)))) (number "4" (effects (font (size 1.27 1.27)))))
			(pin input line (at -5.08 -1.27 0) (length 2.54) (name "B" (effects (font (size 1.27 1.27)))) (number "5" (effects (font (size 1.27 1.27)))))
			(pin output inverted (at 5.08 0 180) (length 2.54) (name "Y" (effects (font (size 1.27 1.27)))) (number "6" (effects (font (size 1.27 1.27)))))
			(bezier (pts (xy 0 0) (xy 1 1) (xy 2 1) (xy 3 0)))
		)
		(symbol "QUAD_NAND_3_1"
			(pin power_in line (at 0 7.62 270) (length 2.54) (name "VCC" (effects (font (size 1.27 1.27)))) (number "14" (effects (font (size 1.27 1.27)))))
			(pin power_in line (at 0 -7.62 90) (length 2.54) (name "GND" (effects (font (size 1.27 1.27)))) (number "7" (effects (font (size 1.27 1.27)))))
		)
		(embedded_fonts no)
	)
	(symbol "+3V3"
		(power)
		(pin_numbers (hide yes))
		(property "Reference" "#PWR" (at 0 -3.81 0) (hide yes) (effects (font (size 1.27 1.27))))
		(property "Value" "+3V3" (at 0 3.556 0) (effects (font (size 1.27 1.27))))
		(property "Footprint" "" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
		(property "Description" "Power symbol creates a global label with name +3V3" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
		(symbol "+3V3_1_1"
			(pin power_in line (at 0 0 90) (length 0) (hide yes) (name "+3V3" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
		)
	)
	(symbol "QUAD_NAND_SMALL"
		(extends "QUAD_NAND")
		(property "Reference" "U" (at 0 7.62 0) (effects (font (size 1.27 1.27))))
		(property "Value" "QUAD_NAND_SMALL" (at 0 -7.62 0) (effects (font (size 1.27 1.27))))
		(property "Footprint" "Package_SO:TSSOP-14" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))
	)
)
"##;

    #[test]
    fn library_file_multi_unit() {
        let f = read_symbol_lib_text(LIB).unwrap();
        assert_eq!(f.version, 20_241_209);
        assert_eq!(f.generator, "hand");
        let names: Vec<_> = f.symbols.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["QUAD_NAND", "+3V3", "QUAD_NAND_SMALL"]);
        let q = f.symbol("QUAD_NAND").unwrap();
        assert_eq!(q.unit_count(), 3);
        assert!(q.has_alternate() && !q.power);
        let pins: Vec<_> = q
            .pins()
            .map(|(p, pin)| (p.unit, p.style, pin.number.as_str(), pin.electrical()))
            .collect();
        assert_eq!(
            pins,
            [
                (1, 1, "1", PinElectrical::Input),
                (1, 1, "2", PinElectrical::Input),
                (1, 1, "3", PinElectrical::Output),
                (1, 2, "1", PinElectrical::Input),
                (2, 1, "4", PinElectrical::Input),
                (2, 1, "5", PinElectrical::Input),
                (2, 1, "6", PinElectrical::Output),
                (3, 1, "14", PinElectrical::Power),
                (3, 1, "7", PinElectrical::Power),
            ]
        );
        assert_eq!(q.parts[1].pins[0].shape, "inverted");
        assert!(matches!(
            q.parts[0].graphics[0],
            Graphic::Arc { filled: true, .. }
        ));
        assert!(matches!(
            q.parts[1].graphics[0],
            Graphic::Circle { filled: false, .. }
        ));
        // the one graphic not read is told, not dropped
        assert_eq!(f.warnings, ["symbol \"QUAD_NAND\": bezier not imported"]);
        // the derived symbol: parts of its parent
        let d = f.symbol("QUAD_NAND_SMALL").unwrap();
        assert_eq!(d.extends.as_deref(), Some("QUAD_NAND"));
        assert_eq!(d.parts, q.parts);
        assert!(f.symbol("+3V3").unwrap().pin_numbers_hidden);
    }

    #[test]
    fn library_file_properties() {
        let f = read_symbol_lib_text(LIB).unwrap();
        let q = f.symbol("QUAD_NAND").unwrap();
        assert_eq!(
            (q.reference(), q.value(), q.footprint(), q.description()),
            (
                "U",
                "QUAD_NAND",
                "Package_SO:SOIC-14",
                "Two NAND gates and their supply"
            )
        );
        assert_eq!(q.property("Datasheet"), Some("~"));
        assert_eq!(q.property("Supplier"), Some("ACME 42"));
        assert_eq!(q.property("MPN"), None);
        let p = f.symbol("+3V3").unwrap();
        assert!(p.power);
        assert_eq!(
            (p.reference(), p.value(), p.footprint()),
            ("#PWR", "+3V3", "")
        );
        // derived: its own Value and Footprint, the rest from the parent, own ones first
        let d = f.symbol("QUAD_NAND_SMALL").unwrap();
        assert_eq!(
            (d.reference(), d.value(), d.footprint(), d.description()),
            (
                "U",
                "QUAD_NAND_SMALL",
                "Package_SO:TSSOP-14",
                "Two NAND gates and their supply"
            )
        );
        assert_eq!(d.property("Supplier"), Some("ACME 42"));
        let order: Vec<_> = d.properties.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            order,
            [
                "Reference",
                "Value",
                "Footprint",
                "Datasheet",
                "Description",
                "Supplier"
            ]
        );
        assert!(!d.power);
        // files before 8.0 keep the description in ki_description
        let old = read_symbol_lib_text(
            r#"(kicad_symbol_lib (version 20220914) (generator kicad_symbol_editor)
  (symbol "R" (property "Reference" "R" (id 0) (at 0 0 0)) (property "Description" "" (at 0 0 0))
    (property "ki_description" "Resistor" (id 5) (at 0 0 0))))"#,
        )
        .unwrap();
        assert_eq!(old.symbols[0].description(), "Resistor");
        assert_eq!(old.generator, "kicad_symbol_editor");
    }

    #[test]
    fn library_file_refusals() {
        let newer = format!("(kicad_symbol_lib (version {}))", NEWEST_SYM_VERSION + 1);
        let e = read_symbol_lib_text(&newer).unwrap_err();
        assert_eq!(e, SymbolFileError::TooNew(NEWEST_SYM_VERSION + 1));
        assert!(e
            .to_string()
            .contains("newer than the newest this version reads"));
        // the newest version is read
        let newest = format!("(kicad_symbol_lib (version {NEWEST_SYM_VERSION}))");
        assert!(read_symbol_lib_text(&newest).unwrap().symbols.is_empty());
        assert_eq!(
            read_symbol_lib_text("(footprint \"R\" (version 20240108))").unwrap_err(),
            SymbolFileError::NotLibrary("footprint".into())
        );
        assert_eq!(
            read_symbol_lib_text("").unwrap_err(),
            SymbolFileError::NotLibrary(String::new())
        );
        assert!(matches!(
            read_symbol_lib_text("(kicad_symbol_lib").unwrap_err(),
            SymbolFileError::Parse(_)
        ));
        // a derived symbol whose parent is not in the file is told
        let lone = read_symbol_lib_text(
            "(kicad_symbol_lib (version 20231120) (symbol \"X\" (extends \"Y\") (property \"Value\" \"X\")))",
        )
        .unwrap();
        assert_eq!(
            lone.warnings,
            ["symbol \"X\": its parent \"Y\" is not in the file – it has no graphics or pins"]
        );
    }

    /// tracetium#66-r1-1: a version that is written but is no version number (text, negative, larger than any
    /// version) is refused – it must not read as a missing version (0) and so slip past the format gate.
    #[test]
    fn library_file_refuses_unreadable_version() {
        for v in ["garbage", "-1", "4294967296", "99999999999999999999"] {
            let e = read_symbol_lib_text(&format!("(kicad_symbol_lib (version {v}))")).unwrap_err();
            assert_eq!(e, SymbolFileError::BadVersion(v.to_string()), "{v}");
            assert!(e.to_string().contains(v), "{e}");
        }
        // no version at all still reads as 0
        assert_eq!(
            read_symbol_lib_text("(kicad_symbol_lib)").unwrap().version,
            0
        );
    }

    /// tracetium#66-r1-2: a pin the reader cannot take (here an unreadable position) is told with its symbol and
    /// number – the pin is a lost electrical connection, never dropped silently.
    #[test]
    fn library_file_warns_about_unreadable_pin() {
        let f = read_symbol_lib_text(
            r#"(kicad_symbol_lib (version 20251024) (symbol "A" (symbol "A_1_1"
  (pin input line (at bad 0 0) (length 2.54) (name "IN") (number "1"))
  (pin output line (at 5.08 0 180) (length 2.54) (name "OUT") (number "2")))))"#,
        )
        .unwrap();
        let a = f.symbol("A").unwrap();
        assert_eq!(a.pins().count(), 1);
        assert_eq!(
            f.warnings,
            ["symbol \"A\": pin \"1\" with an unreadable type or position not imported"]
        );
    }
}
