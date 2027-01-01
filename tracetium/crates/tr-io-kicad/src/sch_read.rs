//! `.kicad_sch` → [`tr_model::sch::Sheet`].
//!
//! Sheet coordinates in the file: millimetres, X right, **Y down**, origin = top-left corner of the page.
//! Model: 10 pm integers, **Y up**, origin = bottom-left corner: `y_model = flip − y_file` (exact), where `flip` is
//! the page height rounded up to the next multiple of the 1.27 mm grid ([`SheetFile::flip_y`]). With the bare page
//! height (A4: 210 mm = 165.35 grid steps) every grid point of the file would lie between the model's grid points,
//! and an object moved here would snap off the other program's grid. The model sheet is that much taller than the
//! paper (under one grid step, at the bottom edge); the paper named in the file is never changed.
//! Every model object remembers the list it came from ([`Link`]) so a later save can patch exactly that list.

use crate::num::{decimal, mm_to_coord};
use crate::range::{reach, MAX_REACH};
use crate::sexpr::{Doc, Kind, Node, ParseError};
use crate::symbols::{flag, read_symbols, Graphic, LibSymbol};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{Coord, Point, UNITS_PER_MM};

/// Where a model object came from in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// Not in the file as its own list (the sheet record).
    None,
    /// The list at this index of the root list's items.
    Root(u32),
    /// A list inside a root-level list (a property of a symbol, a pin or property of a sheet symbol).
    Inner { root: u32, item: u32 },
    /// Drawn from the library symbol of the instance at this root index (pins, body graphics): not written back.
    Derived { root: u32 },
}

#[derive(Debug)]
pub struct SheetFile {
    /// The file, every byte.
    pub doc: Doc,
    /// `(version N)`.
    pub version: u32,
    /// `y_model = flip_y − y_file` for every point of this sheet (see the module text); a writer uses the same value.
    pub flip_y: Coord,
    /// The paper's real height (the model sheet's height is `flip_y`).
    pub page_height: Coord,
    pub sheet: Sheet,
    /// One entry per `sheet.objects` element.
    pub links: Vec<Link>,
    /// Root-level lists that have no model object (kind → count): kept in the file untouched.
    pub kept: Vec<(String, usize)>,
    /// The symbols of `lib_symbols`.
    pub lib: Vec<LibSymbol>,
    /// The sheet file's own `(uuid …)`.
    pub uuid: String,
    /// Annotation per placement of the sheet, as the file stores it.
    pub instances: Vec<Instance>,
    /// The placement whose annotation the model sheet shows (references, units; format 6.0 also values and
    /// footprints): its sheet path as the file's `(path "…")` lists spell it. `None`: the texts are the symbols'
    /// own properties (a sheet read alone). Set by [`crate::project::show_placement`]; the writer puts an edited
    /// reference or unit into this placement only.
    pub shown: Option<String>,
    /// `(bus_alias "NAME" (members …))` lists: alias name → members.
    pub bus_aliases: Vec<(String, Vec<String>)>,
}

/// One stored annotation of a symbol: which placement of the sheet (`path`), which reference and unit there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// The symbol's uuid.
    pub symbol: String,
    /// Sheet path as written. Format 7.0 and newer: `/<root sheet uuid>/<sheet symbol uuid>…` inside each symbol.
    /// Format 6.0: the root file's `symbol_instances` table, `/<sheet symbol uuid>…` without the root uuid
    /// ([`Instance::rooted`] false).
    pub path: String,
    pub rooted: bool,
    pub reference: String,
    pub unit: i32,
    /// Format 6.0 stores value and footprint per placement too.
    pub value: Option<String>,
    pub footprint: Option<String>,
}

/// Names in the files spell some characters as `{word}` (a `/` in a net name is `{slash}`: measured – a shipped
/// demo's sheet pin `VPP/MCLR` meets a hierarchical label written `VPP{slash}MCLR`). Value → plain text.
pub fn unescape_name(s: &str) -> String {
    if !s.contains('{') {
        return s.to_string();
    }
    let mut out = s.to_string();
    for (word, ch) in [
        ("{slash}", "/"),
        ("{backslash}", "\\"),
        ("{colon}", ":"),
        ("{dblquote}", "\""),
        ("{lt}", "<"),
        ("{gt}", ">"),
        ("{space}", " "),
        ("{tab}", "\t"),
        ("{return}", "\n"),
        ("{brace}", "{"),
    ] {
        out = out.replace(word, ch);
    }
    out
}

#[derive(Debug)]
pub enum ReadError {
    Parse(ParseError),
    /// Not a schematic of this format (root list name found).
    NotSchematic(String),
    /// Written by a release older than 6.0 (version token found).
    TooOld(u32),
    /// A position or size beyond [`crate::range::MAX_COORD`] (the sentence which one).
    OutOfRange(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Parse(e) => write!(f, "{e}"),
            ReadError::OutOfRange(e) => write!(f, "the file is damaged – {e}"),
            ReadError::NotSchematic(r) => {
                write!(f, "not a KiCad schematic (the file starts with \"{r}\")")
            }
            ReadError::TooOld(v) => write!(
                f,
                "this schematic was written by a development version older than KiCad 6 (format {v}) – open and save it once in KiCad 6 or newer, then open it here"
            ),
        }
    }
}

impl std::error::Error for ReadError {}

/// Oldest schematic format read (the 6.0 release wrote 20211123; its release candidates 20210406 … are accepted
/// because shipped 6.0 demo files still carry them).
pub const MIN_SCH_VERSION: u32 = 20_210_406;

/// Newest schematic format in which a power symbol's net is named by its pin (the 7.0 release token; the first
/// token with the value rule lies between this and 8.0's 20231120 – UNVERIFIED which).
pub const LAST_PIN_NAMED_POWER: u32 = 20_230_121;

/// Page size in mm (landscape) by paper name.
pub fn paper_size_mm(name: &str) -> Option<(f64, f64)> {
    Some(match name {
        "A5" => (210.0, 148.0),
        "A4" => (297.0, 210.0),
        "A3" => (420.0, 297.0),
        "A2" => (594.0, 420.0),
        "A1" => (841.0, 594.0),
        "A0" => (1189.0, 841.0),
        "A" | "USLetter" => (279.4, 215.9),
        "B" | "USLedger" => (431.8, 279.4),
        "C" => (558.8, 431.8),
        "D" => (863.6, 558.8),
        "E" => (1117.6, 863.6),
        "USLegal" => (355.6, 215.9),
        _ => return None,
    })
}

/// The schematic grid of the file format's editor: 50 mil.
pub const GRID: Coord = 127 * UNITS_PER_MM / 100;

/// The Y flip constant of a page: its height rounded up to a whole number of grid steps.
pub fn flip_for(page_height: Coord) -> Coord {
    (page_height + GRID - 1).div_euclid(GRID) * GRID
}

fn page(root: &Node, src: &str) -> (Coord, Coord) {
    let a4 = (297 * UNITS_PER_MM, 210 * UNITS_PER_MM);
    let Some(p) = root.child(src, "paper") else {
        return a4;
    };
    let name = p.arg(src, 0).unwrap_or_default();
    let (w, h) = if name == "User" {
        match (
            p.arg(src, 1).and_then(|v| mm_to_coord(&v)),
            p.arg(src, 2).and_then(|v| mm_to_coord(&v)),
        ) {
            (Some(w), Some(h)) => (w, h),
            _ => a4,
        }
    } else {
        match paper_size_mm(&name) {
            Some((w, h)) => (tr_model::units::mm(w), tr_model::units::mm(h)),
            None => a4,
        }
    };
    if p.has_flag(src, "portrait") {
        (h, w)
    } else {
        (w, h)
    }
}

/// Placement of a symbol instance: library point (Y up) → offset from the instance origin in model axes (Y up).
/// The symbol is rotated first (counter-clockwise, degrees), then `(mirror x)` flips the result about the sheet's X
/// axis (Y changes sign) and `(mirror y)` about its Y axis. Order and direction are measured, not assumed: with the
/// mirror first, a jumper placed `(at … 90) (mirror x)` in a shipped demo swaps its two nets against the other
/// program's own netlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub angle: i32,
    pub mirror_x: bool,
    pub mirror_y: bool,
}

impl Placement {
    pub fn apply(&self, p: Point) -> Point {
        let r = match self.angle.rem_euclid(360) {
            90 => Point::new(-p.y, p.x),
            180 => Point::new(-p.x, -p.y),
            270 => Point::new(p.y, -p.x),
            _ => p,
        };
        Point::new(
            if self.mirror_y { -r.x } else { r.x },
            if self.mirror_x { -r.y } else { r.y },
        )
    }
    /// A direction given as an angle in the library frame → model orientation 0..3 (0 = +X, 1 = +Y).
    pub fn direction(&self, angle: i32) -> u8 {
        let d = match angle.rem_euclid(360) {
            90 => Point::new(0, 1),
            180 => Point::new(-1, 0),
            270 => Point::new(0, -1),
            _ => Point::new(1, 0),
        };
        let t = self.apply(d);
        match (t.x.signum(), t.y.signum()) {
            (1, _) => 0,
            (_, 1) => 1,
            (-1, _) => 2,
            _ => 3,
        }
    }
}

struct Builder<'a> {
    instances: Vec<Instance>,
    src: &'a str,
    version: u32,
    h: Coord,
    objects: Vec<SchObject>,
    links: Vec<Link>,
}

/// Colours as stored in the model (0x00BBGGRR): the other program's default light theme.
mod colour {
    pub const WIRE: u32 = 0x0000_9600; // green
    pub const BUS: u32 = 0x0084_0000; // blue
    pub const BODY: u32 = 0x0000_0084; // dark red outline
    pub const BODY_FILL: u32 = 0x00C2_FFFF; // pale yellow
    pub const PIN: u32 = 0x0000_0084;
    pub const LABEL: u32 = 0x0000_0000;
    pub const GLOBAL: u32 = 0x0000_0084;
    pub const HIER: u32 = 0x0000_7284; // brown
    pub const SHEET: u32 = 0x0084_0084; // purple
    pub const NOTE: u32 = 0x0084_0000;
    pub const REFERENCE: u32 = 0x0084_8400; // teal
    pub const NOCONNECT: u32 = 0x0084_0000;
}

impl<'a> Builder<'a> {
    fn add(&mut self, kind: SchKind, link: Link) -> &mut SchObject {
        let id = SchId(self.objects.len() as u32);
        let mut o = SchObject::new(id, kind);
        o.props.set("RECORD", kind.record().to_string());
        self.objects.push(o);
        self.links.push(link);
        self.objects.last_mut().expect("just pushed")
    }
    /// File point (Y down) → model point.
    fn pt(&self, x: Coord, y: Coord) -> Point {
        Point::new(x, self.h - y)
    }
    /// `(name x y …)` child → model point.
    fn at(&self, n: &Node, name: &str) -> Option<Point> {
        let c = n.child(self.src, name)?;
        Some(self.pt(
            mm_to_coord(&c.arg(self.src, 0)?)?,
            mm_to_coord(&c.arg(self.src, 1)?)?,
        ))
    }
    fn angle(&self, n: &Node) -> i32 {
        n.child(self.src, "at")
            .and_then(|a| a.arg(self.src, 2))
            .and_then(|a| decimal(&a))
            .map_or(0, |a| a.round() as i32)
            .rem_euclid(360)
    }
    fn pts(&self, n: &Node) -> Vec<Point> {
        n.child(self.src, "pts")
            .map(|p| {
                p.children(self.src, "xy")
                    .filter_map(|xy| {
                        Some(self.pt(
                            mm_to_coord(&xy.arg(self.src, 0)?)?,
                            mm_to_coord(&xy.arg(self.src, 1)?)?,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    fn hidden(&self, n: &Node) -> bool {
        field_hidden(n, self.src)
    }
    fn uuid(&self, n: &Node) -> String {
        n.prop(self.src, "uuid")
            .map(|u| u.into_owned())
            .unwrap_or_default()
    }

    fn line(&mut self, kind: SchKind, n: &Node, i: u32, color: u32) {
        let pts = self.pts(n);
        if pts.len() < 2 {
            return;
        }
        let uuid = self.uuid(n);
        let o = self.add(kind, Link::Root(i));
        o.location = pts[0];
        o.points = pts;
        o.color = color;
        o.line_width = 1;
        o.props.set("UniqueID", uuid);
    }

    fn text_like(&mut self, kind: SchKind, n: &Node, i: u32, color: u32) -> Option<SchId> {
        let at = self.at(n, "at")?;
        let text = n.arg(self.src, 0)?.into_owned();
        // net names are compared in plain text; free text stays as written
        let text = if kind == SchKind::Label {
            text
        } else {
            unescape_name(&text)
        };
        let a = self.angle(n);
        let uuid = self.uuid(n);
        let o = self.add(kind, Link::Root(i));
        o.location = at;
        o.orientation = ((a / 90) & 3) as u8;
        o.color = color;
        o.text = text.clone();
        o.name = text;
        o.props.set("UniqueID", uuid);
        Some(o.id)
    }

    fn symbol(&mut self, n: &Node, i: u32, lib: &[LibSymbol]) {
        let src = self.src;
        let Some(origin) = self.at(n, "at") else {
            return;
        };
        let lib_id = n.prop(src, "lib_id").unwrap_or_default().into_owned();
        // 7.0+ may name the cached symbol separately (`lib_name`) when the sheet holds a changed copy
        let cache = n
            .prop(src, "lib_name")
            .map(|s| s.into_owned())
            .unwrap_or_else(|| lib_id.clone());
        let sym = lib.iter().find(|s| s.name == cache);
        let mirror = n.prop(src, "mirror").unwrap_or_default().into_owned();
        let place = Placement {
            angle: self.angle(n),
            mirror_x: mirror == "x",
            mirror_y: mirror == "y",
        };
        let unit = n
            .prop(src, "unit")
            .and_then(|u| u.parse::<i32>().ok())
            .unwrap_or(1);
        let style = n
            .prop(src, "convert")
            .or_else(|| n.prop(src, "body_style"))
            .and_then(|u| u.parse::<i32>().ok())
            .unwrap_or(1);
        let prop = |name: &str| {
            n.children(src, "property")
                .find(|p| p.arg(src, 0).as_deref() == Some(name))
                .and_then(|p| p.arg(src, 1))
                .map(|v| v.into_owned())
                .unwrap_or_default()
        };
        let value = prop("Value");
        let uuid = self.uuid(n);
        if let Some(inst) = n.child(src, "instances") {
            for project in inst.children(src, "project") {
                for path in project.children(src, "path") {
                    self.instances.push(Instance {
                        symbol: uuid.clone(),
                        path: path.arg(src, 0).unwrap_or_default().into_owned(),
                        rooted: true,
                        reference: path.prop(src, "reference").unwrap_or_default().into_owned(),
                        unit: path
                            .prop(src, "unit")
                            .and_then(|u| u.parse().ok())
                            .unwrap_or(1),
                        value: None,
                        footprint: None,
                    });
                }
            }
        }

        // a power symbol: one power-input pin; its net exists everywhere in the design. The net's name is the
        // symbol's VALUE in files of format 8.0 and newer and the PIN NAME in older files – measured: a shipped 7.0
        // demo has power symbols valued "+3,3V" with a pin named "+3.3V"; the other program joins them with the
        // "+3.3V" net while the file is in the 7.0 format and separates them once the file is upgraded.
        if let Some(s) = sym.filter(|s| s.power) {
            let pins: Vec<_> = s
                .pins()
                .filter(|(p, _)| p.unit == 0 || p.unit == unit)
                .collect();
            if let [(_, pin)] = pins[..] {
                if pin.kind == "power_in" {
                    let at = origin + place.apply(pin.at);
                    let net_name = if self.version <= LAST_PIN_NAMED_POWER {
                        pin.name.clone()
                    } else {
                        value.clone()
                    };
                    let upper = net_name.to_ascii_uppercase();
                    let o = self.add(SchKind::PowerPort, Link::Root(i));
                    o.location = at;
                    o.text = net_name;
                    o.name = lib_id;
                    // ground-like names hang below the wire, supplies stand above it
                    let ground = ["GND", "VSS", "VEE", "EARTH"]
                        .iter()
                        .any(|g| upper.contains(g));
                    o.style = if ground { 4 } else { 2 };
                    // the way the symbol stands off its connection point: the pin's direction, as placed
                    o.orientation = place.direction(pin.angle);
                    o.color = colour::BODY;
                    o.props.set("UniqueID", uuid);
                    o.props.set("KiCadKind", "power_symbol");
                    return;
                }
            }
        }

        let cid = {
            let units = sym.map_or(1, |s| s.unit_count());
            let o = self.add(SchKind::Component, Link::Root(i));
            o.location = origin;
            o.orientation = ((place.angle / 90) & 3) as u8;
            o.mirrored = place.mirror_x || place.mirror_y;
            o.name = lib_id.clone();
            o.current_part = unit;
            // the model's convention: parts + 1
            o.part_count = units.saturating_add(1);
            o.display_mode = style.saturating_sub(1);
            o.color = colour::BODY;
            o.area_color = colour::BODY_FILL;
            o.props.set("LibReference", lib_id.clone());
            o.props.set("UniqueID", uuid);
            // a symbol marked "not on the board" is left out of the netlist by the other program (measured)
            if n.prop(src, "on_board").as_deref() == Some("no") {
                o.props.set("KiCadOnBoard", "no");
            }
            if mirror == "x" {
                o.props.set("KiCadMirror", "x");
            } else if mirror == "y" {
                o.props.set("KiCadMirror", "y");
            }
            o.id
        };
        // properties → designator / parameters
        for (k, p) in n.items().iter().enumerate() {
            if !p.is(src, "property") {
                continue;
            }
            let first = field_base(p, src);
            let (Some(name), Some(text)) = (p.arg(src, first), p.arg(src, first + 1)) else {
                continue;
            };
            let at = self.at(p, "at").unwrap_or(origin);
            let a = self.angle(p);
            let hidden = self.hidden(p);
            let kind = if name == "Reference" {
                SchKind::Designator
            } else {
                SchKind::Parameter
            };
            let o = self.add(
                kind,
                Link::Inner {
                    root: i,
                    item: k as u32,
                },
            );
            o.owner = Some(cid);
            o.location = at;
            // A field's angle and side are stored relative to its symbol. Measured on drawings exported by the
            // other program (7.0.11; four symbol angles × two field angles × no / x / y mirror): the text runs
            // from its anchor in the field's direction as the symbol is placed, and is always drawn readable –
            // a direction to the left or downwards is the opposite direction anchored on the other side.
            let (side, height) = justify(p, src);
            (o.orientation, o.justification) = field_view(place, a, side, height);
            o.hidden = hidden;
            o.text = text.into_owned();
            o.name = match name.as_ref() {
                "Reference" => "Designator".to_string(),
                "Value" => "Comment".to_string(),
                other => other.to_string(),
            };
            o.color = colour::REFERENCE;
            o.props.set("Name", o.name.clone());
            o.props.set("Text", o.text.clone());
        }
        let Some(sym) = sym else { return };
        let derived = Link::Derived { root: i };
        let styles: &[i32] = if sym.has_alternate() { &[1, 2] } else { &[1] };
        for part in &sym.parts {
            // graphics and pins common to every body style are drawn in each of them
            let modes: Vec<i32> = if part.style == 0 {
                styles.iter().map(|s| s.saturating_sub(1)).collect()
            } else {
                vec![part.style.saturating_sub(1)]
            };
            for mode in modes {
                let owner_part = if part.unit == 0 { -1 } else { part.unit };
                for g in &part.graphics {
                    let o = match g {
                        Graphic::Rect { a, b, filled, .. } => {
                            let (a, b) = (origin + place.apply(*a), origin + place.apply(*b));
                            let o = self.add(SchKind::Rectangle, derived);
                            o.location = Point::new(a.x.min(b.x), a.y.min(b.y));
                            o.corner = Some(Point::new(a.x.max(b.x), a.y.max(b.y)));
                            o.solid = *filled;
                            o
                        }
                        Graphic::Polyline { pts, filled, .. } => {
                            let pts: Vec<Point> =
                                pts.iter().map(|p| origin + place.apply(*p)).collect();
                            let kind = if *filled {
                                SchKind::Polygon
                            } else {
                                SchKind::Polyline
                            };
                            let o = self.add(kind, derived);
                            o.location = pts.first().copied().unwrap_or(origin);
                            o.points = pts;
                            o.solid = *filled;
                            o
                        }
                        Graphic::Circle {
                            center,
                            radius,
                            filled,
                            ..
                        } => {
                            let o = self.add(SchKind::Ellipse, derived);
                            o.location = origin + place.apply(*center);
                            o.radius = *radius;
                            o.radius2 = *radius;
                            o.solid = *filled;
                            o
                        }
                        Graphic::Arc {
                            start, mid, end, ..
                        } => {
                            let (s, m, e) = (
                                origin + place.apply(*start),
                                origin + place.apply(*mid),
                                origin + place.apply(*end),
                            );
                            let Some((c, r, a0, a1)) = arc_from_three(s, m, e) else {
                                continue;
                            };
                            let o = self.add(SchKind::Arc, derived);
                            o.location = c;
                            o.radius = r;
                            o.start_angle = a0;
                            o.end_angle = a1;
                            o
                        }
                        Graphic::Text { at, text, .. } => {
                            let o = self.add(SchKind::Label, derived);
                            o.location = origin + place.apply(*at);
                            o.text = text.clone();
                            o
                        }
                    };
                    o.owner = Some(cid);
                    o.owner_part = owner_part;
                    o.owner_display_mode = mode;
                    o.color = colour::BODY;
                    o.area_color = colour::BODY_FILL;
                    o.line_width = 1;
                }
                for pin in &part.pins {
                    // direction from the connection point towards the body
                    let to_body = match pin.angle {
                        90 => Point::new(0, pin.length),
                        180 => Point::new(-pin.length, 0),
                        270 => Point::new(0, -pin.length),
                        _ => Point::new(pin.length, 0),
                    };
                    let body_end = origin + place.apply(pin.at + to_body);
                    let o = self.add(SchKind::Pin, derived);
                    o.owner = Some(cid);
                    o.owner_part = owner_part;
                    o.owner_display_mode = mode;
                    o.location = body_end;
                    o.pin_length = pin.length;
                    // the model's pin points from the body to its connection end
                    o.orientation = place.direction(pin.angle + 180);
                    o.text = pin.number.clone();
                    o.name = if pin.name == "~" {
                        String::new()
                    } else {
                        pin.name.clone()
                    };
                    o.electrical = Some(pin.electrical());
                    o.hidden = pin.hidden;
                    o.show_name = !sym.pin_names_hidden && !o.name.is_empty();
                    o.show_designator = !sym.pin_numbers_hidden;
                    o.color = colour::PIN;
                    o.props.set("Designator", pin.number.clone());
                    o.props.set("Name", o.name.clone());
                    o.props.set("KiCadPinType", pin.kind.clone());
                    // a hidden power-input pin of an ordinary symbol joins the design-wide net named like the pin
                    // (measured: three such "VPP" symbols of a shipped demo are one net in the reference netlist)
                    let shown =
                        (part.unit == 0 || part.unit == unit) && mode == style.saturating_sub(1);
                    if shown && pin.hidden && pin.kind == "power_in" && !sym.power {
                        let at = origin + place.apply(pin.at);
                        let o = self.add(SchKind::PowerPort, derived);
                        // it belongs to its symbol: moved and turned with it by the editor
                        o.owner = Some(cid);
                        o.location = at;
                        o.text = pin.name.clone();
                        o.hidden = true;
                        o.props.set("KiCadKind", "hidden_power_pin");
                    }
                }
            }
        }
    }

    fn sheet_symbol(&mut self, n: &Node, i: u32) {
        let src = self.src;
        let (Some(at), Some(size)) = (self.at(n, "at"), n.child(src, "size")) else {
            return;
        };
        let (Some(w), Some(h)) = (
            size.arg(src, 0).and_then(|v| mm_to_coord(&v)),
            size.arg(src, 1).and_then(|v| mm_to_coord(&v)),
        ) else {
            return;
        };
        let uuid = self.uuid(n);
        let sid = {
            let o = self.add(SchKind::SheetSymbol, Link::Root(i));
            // top-left corner; the model keeps the opposite corner too
            o.location = at;
            o.corner = Some(Point::new(at.x + w, at.y - h));
            o.color = colour::SHEET;
            o.area_color = 0x00FF_FFFF;
            o.props.set("UniqueID", uuid);
            o.id
        };
        for (k, c) in n.items().iter().enumerate() {
            let link = Link::Inner {
                root: i,
                item: k as u32,
            };
            if c.is(src, "property") {
                let (Some(name), Some(text)) = (c.arg(src, 0), c.arg(src, 1)) else {
                    continue;
                };
                // 7.0+: "Sheetname" / "Sheetfile"; 6.0: "Sheet name" / "Sheet file"
                let kind = match name.replace(' ', "").to_ascii_lowercase().as_str() {
                    "sheetname" => SchKind::SheetName,
                    "sheetfile" => SchKind::SheetFileName,
                    _ => SchKind::Parameter,
                };
                let p = self.at(c, "at").unwrap_or(at);
                let o = self.add(kind, link);
                o.owner = Some(sid);
                o.location = p;
                o.text = text.into_owned();
                o.name = name.into_owned();
                o.color = colour::SHEET;
            } else if c.is(src, "pin") {
                let (Some(name), Some(p)) = (c.arg(src, 0), self.at(c, "at")) else {
                    continue;
                };
                let shape = c.arg(src, 1).unwrap_or_default().into_owned();
                // side of the symbol the pin sits on, and its distance along that side
                let (side, dist) = if p.x == at.x {
                    (0, at.y - p.y)
                } else if p.x == at.x + w {
                    (1, at.y - p.y)
                } else if p.y == at.y {
                    (2, p.x - at.x)
                } else if p.y == at.y - h {
                    (3, p.x - at.x)
                } else {
                    // off the outline (hand-edited file): nearest of left / right
                    (
                        if (p.x - at.x).abs() <= (p.x - at.x - w).abs() {
                            0
                        } else {
                            1
                        },
                        at.y - p.y,
                    )
                };
                let o = self.add(SchKind::SheetEntry, link);
                o.owner = Some(sid);
                o.location = p;
                o.style = side;
                o.radius = dist;
                o.name = unescape_name(&name);
                o.text = o.name.clone();
                o.color = colour::HIER;
                o.props.set("KiCadShape", shape);
            }
        }
    }
}

/// A new pin of a sheet symbol as the reader would hand it over (Place › Sheet Entry on a KiCad sheet): owned by
/// the sheet symbol `owner`, on `side` (0 left, 1 right, 2 top, 3 bottom) at `distance` along it, with the pin
/// shape word of the format (`input`, `output`, `bidirectional`, `tri_state`, `passive`; anything else = `passive`).
/// The writer makes its list from the side and the distance ([`crate::sch_write::patch`]).
pub fn new_sheet_pin(
    owner: SchId,
    side: i32,
    distance: Coord,
    name: &str,
    shape: &str,
) -> SchObject {
    let mut o = SchObject::new(SchId(0), SchKind::SheetEntry);
    o.props
        .set("RECORD", SchKind::SheetEntry.record().to_string());
    o.owner = Some(owner);
    o.style = side.clamp(0, 3);
    o.radius = distance;
    o.name = name.to_string();
    o.text = o.name.clone();
    o.color = colour::HIER;
    let shape = match shape {
        "input" | "output" | "bidirectional" | "tri_state" => shape,
        _ => "passive",
    };
    o.props.set("KiCadShape", shape.to_string());
    o
}

/// How a symbol field shows on the sheet: model orientation (0 along X, 1 upwards) and model justification
/// (0..=8 = bottom-left … top-right, in the text's own frame) for the field's angle (0 or 90) and its `(justify …)`
/// words (`side` 0 left, 1 centre, 2 right; `height` 0 bottom, 1 centre, 2 top) under the symbol's placement.
/// The whole text box – anchor, direction and the side it hangs to – goes through the symbol's rotation and mirror
/// and the glyphs are then drawn readable. So `left` shows as `right` when the placed direction points left or
/// down, and `bottom` shows as `top` when the placed upper side points the other way than readable text's does (a
/// symbol mirrored up-down: a field written `bottom` hangs BELOW its anchor). Both halves are measured on the
/// other program's drawing export (7.0.11): 4 symbol angles × 2 field angles × no / x / y mirror, middle of the
/// drawn text against its anchor on both axes – the table in this file's tests.
pub fn field_view(place: Placement, angle: i32, side: u8, height: u8) -> (u8, u8) {
    let (d, u) = if angle.rem_euclid(180) == 90 {
        (Point::new(0, 1), Point::new(-1, 0))
    } else {
        (Point::new(1, 0), Point::new(0, 1))
    };
    let (d, u) = (place.apply(d), place.apply(u));
    let (orientation, d1, u1) = if d.x != 0 {
        (0, Point::new(1, 0), Point::new(0, 1))
    } else {
        (1, Point::new(0, 1), Point::new(-1, 0))
    };
    let side = if d == d1 {
        side.min(2)
    } else {
        2 - side.min(2)
    };
    let height = if u == u1 {
        height.min(2)
    } else {
        2 - height.min(2)
    };
    (orientation, height * 3 + side)
}

/// The argument of a `(property …)` list its name is: the first – the second behind the bare word `private`
/// (`(property private "name" "value" …)`). The value follows the name.
pub(crate) fn field_base(n: &Node, src: &str) -> usize {
    match n.args() {
        [Node {
            kind: Kind::Atom(word),
            ..
        }, name, ..]
            if word.get(src) == "private" && !name.is_list() =>
        {
            1
        }
        _ => 0,
    }
}

/// Is a `(property …)` list hidden? The word or list `hide` stands in the list itself or in its `(effects …)`.
pub(crate) fn field_hidden(n: &Node, src: &str) -> bool {
    flag(n, src, "hide")
        || n.child(src, "effects")
            .is_some_and(|e| flag(e, src, "hide"))
}

/// `(effects … (justify left|right top|bottom))` of a text list → (side, height): side 0 left, 1 centre, 2 right;
/// height 0 bottom, 1 centre, 2 top. No word = centre (what the other program draws for a field without one).
pub(crate) fn justify(n: &Node, src: &str) -> (u8, u8) {
    let (mut side, mut height) = (1, 1);
    if let Some(j) = n
        .child(src, "effects")
        .and_then(|e| e.child(src, "justify"))
    {
        for w in j.args() {
            match w.raw(src) {
                Some("left") => side = 0,
                Some("right") => side = 2,
                Some("bottom") => height = 0,
                Some("top") => height = 2,
                _ => {}
            }
        }
    }
    (side, height)
}

/// Centre, radius, start and end angle (degrees, counter-clockwise from start to end) of the arc through three
/// points; `None` when they lie on one line.
pub fn arc_from_three(s: Point, m: Point, e: Point) -> Option<(Point, Coord, f64, f64)> {
    let (ax, ay) = (s.x as f64, s.y as f64);
    let (bx, by) = (m.x as f64, m.y as f64);
    let (cx, cy) = (e.x as f64, e.y as f64);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-6 {
        return None;
    }
    let ux = ((ax * ax + ay * ay) * (by - cy)
        + (bx * bx + by * by) * (cy - ay)
        + (cx * cx + cy * cy) * (ay - by))
        / d;
    let uy = ((ax * ax + ay * ay) * (cx - bx)
        + (bx * bx + by * by) * (ax - cx)
        + (cx * cx + cy * cy) * (bx - ax))
        / d;
    let r = ((ax - ux).powi(2) + (ay - uy).powi(2)).sqrt();
    // so flat that it is a straight line at any size a sheet can have
    if r > MAX_REACH as f64 {
        return None;
    }
    let ang = |x: f64, y: f64| (y - uy).atan2(x - ux).to_degrees().rem_euclid(360.0);
    let (a0, am, a1) = (ang(ax, ay), ang(bx, by), ang(cx, cy));
    // the middle point tells the direction: counter-clockwise when it lies between start and end going up
    let ccw = (am - a0).rem_euclid(360.0) < (a1 - a0).rem_euclid(360.0);
    let (a0, a1) = if ccw { (a0, a1) } else { (a1, a0) };
    Some((Point::new(reach(ux), reach(uy)), reach(r), a0, a1))
}

/// Read a schematic file.
pub fn read_sch_bytes(file_name: &str, bytes: Vec<u8>) -> Result<SheetFile, ReadError> {
    let doc = Doc::parse_bytes(bytes).map_err(ReadError::Parse)?;
    let src = doc.src();
    let root = doc
        .root()
        .ok_or_else(|| ReadError::NotSchematic(String::new()))?;
    if !root.is(src, "kicad_sch") {
        return Err(ReadError::NotSchematic(
            root.head(src).unwrap_or_default().to_string(),
        ));
    }
    let version = root
        .prop(src, "version")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    if version < MIN_SCH_VERSION {
        return Err(ReadError::TooOld(version));
    }
    crate::range::check(root, src).map_err(ReadError::OutOfRange)?;
    let (w, page_height) = page(root, src);
    let h = flip_for(page_height);
    let lib = root
        .child(src, "lib_symbols")
        .map(|l| read_symbols(l, src))
        .unwrap_or_default();
    let mut b = Builder {
        instances: Vec::new(),
        src,
        version,
        h,
        objects: Vec::new(),
        links: Vec::new(),
    };
    // index 0: the sheet record
    b.add(SchKind::Sheet, Link::None);
    let mut kept: Vec<(String, usize)> = Vec::new();
    for (i, n) in root.items().iter().enumerate() {
        let i = i as u32;
        let Some(head) = n.head(src) else { continue };
        match head {
            "wire" => b.line(SchKind::Wire, n, i, colour::WIRE),
            "bus" => b.line(SchKind::Bus, n, i, colour::BUS),
            "polyline" => b.line(SchKind::Polyline, n, i, colour::NOTE),
            "junction" => {
                if let Some(at) = b.at(n, "at") {
                    let uuid = b.uuid(n);
                    let o = b.add(SchKind::Junction, Link::Root(i));
                    o.location = at;
                    o.color = colour::WIRE;
                    o.props.set("UniqueID", uuid);
                }
            }
            "no_connect" => {
                if let Some(at) = b.at(n, "at") {
                    let uuid = b.uuid(n);
                    let o = b.add(SchKind::NoErc, Link::Root(i));
                    o.location = at;
                    o.color = colour::NOCONNECT;
                    o.props.set("UniqueID", uuid);
                }
            }
            "bus_entry" => {
                if let (Some(at), Some(size)) = (b.at(n, "at"), n.child(src, "size")) {
                    let (dx, dy) = (
                        size.arg(src, 0).and_then(|v| mm_to_coord(&v)).unwrap_or(0),
                        size.arg(src, 1).and_then(|v| mm_to_coord(&v)).unwrap_or(0),
                    );
                    let uuid = b.uuid(n);
                    let o = b.add(SchKind::BusEntry, Link::Root(i));
                    o.location = at;
                    o.corner = Some(Point::new(at.x + dx, at.y - dy));
                    o.color = colour::WIRE;
                    o.props.set("UniqueID", uuid);
                }
            }
            "label" => {
                b.text_like(SchKind::NetLabel, n, i, colour::LABEL);
            }
            "global_label" => {
                // one net by this name across every sheet – the model's power port has exactly this meaning
                if let Some(id) = b.text_like(SchKind::PowerPort, n, i, colour::GLOBAL) {
                    let shape = n.prop(src, "shape").unwrap_or_default().into_owned();
                    let o = &mut b.objects[id.0 as usize];
                    o.props.set("KiCadKind", "global_label");
                    o.props.set("KiCadShape", shape);
                    o.style = 0;
                }
            }
            "hierarchical_label" => {
                if let Some(id) = b.text_like(SchKind::Port, n, i, colour::HIER) {
                    let shape = n.prop(src, "shape").unwrap_or_default().into_owned();
                    let o = &mut b.objects[id.0 as usize];
                    // connects at its one point only (a port of the model has two ends)
                    o.props.set("SinglePoint", "T");
                    o.props.set("KiCadShape", shape);
                }
            }
            "text" => {
                b.text_like(SchKind::Label, n, i, colour::NOTE);
            }
            "symbol" => b.symbol(n, i, &lib),
            "sheet" => b.sheet_symbol(n, i),
            // the file's own header data
            "version" | "generator" | "generator_version" | "uuid" | "paper" | "lib_symbols"
            | "symbol_instances" => {}
            other => match kept.iter_mut().find(|(k, _)| k == other) {
                Some(e) => e.1 += 1,
                None => kept.push((other.to_string(), 1)),
            },
        }
    }
    // format 6.0: one table in the root file, paths end with the symbol's uuid
    if let Some(table) = root.child(src, "symbol_instances") {
        for path in table.children(src, "path") {
            let full = path.arg(src, 0).unwrap_or_default().into_owned();
            let Some((chain, symbol)) = full.rsplit_once('/') else {
                continue;
            };
            b.instances.push(Instance {
                symbol: symbol.to_string(),
                path: chain.to_string(),
                rooted: false,
                reference: path.prop(src, "reference").unwrap_or_default().into_owned(),
                unit: path
                    .prop(src, "unit")
                    .and_then(|u| u.parse().ok())
                    .unwrap_or(1),
                value: path.prop(src, "value").map(|v| v.into_owned()),
                footprint: path.prop(src, "footprint").map(|v| v.into_owned()),
            });
        }
    }
    let uuid = root.prop(src, "uuid").unwrap_or_default().into_owned();
    let bus_aliases = root
        .children(src, "bus_alias")
        .filter_map(|a| {
            Some((
                a.arg(src, 0)?.into_owned(),
                a.child(src, "members")?
                    .args()
                    .iter()
                    .filter_map(|m| m.value(src).map(|v| v.into_owned()))
                    .collect(),
            ))
        })
        .collect();
    let Builder {
        objects,
        links,
        instances,
        ..
    } = b;
    let grid = GRID;
    let sheet = Sheet {
        file_name: file_name.to_string(),
        width: w,
        height: h,
        fonts: vec![SchFont {
            name: "Arial".into(),
            size: 10,
            bold: false,
            italic: false,
            underline: false,
            rotation: 0,
        }],
        snap_grid: grid,
        visible_grid: grid,
        area_color: 0x00FF_FFFF,
        border: true,
        objects,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    };
    Ok(SheetFile {
        doc,
        version,
        flip_y: h,
        page_height,
        sheet,
        links,
        kept,
        lib,
        uuid,
        instances,
        shown: None,
        bus_aliases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement() {
        let p = Point::new(1, 2);
        let pl = |angle, mirror_x, mirror_y| Placement {
            angle,
            mirror_x,
            mirror_y,
        };
        assert_eq!(pl(0, false, false).apply(p), Point::new(1, 2));
        assert_eq!(pl(90, false, false).apply(p), Point::new(-2, 1));
        assert_eq!(pl(180, false, false).apply(p), Point::new(-1, -2));
        assert_eq!(pl(270, false, false).apply(p), Point::new(2, -1));
        assert_eq!(pl(0, true, false).apply(p), Point::new(1, -2));
        assert_eq!(pl(0, false, true).apply(p), Point::new(-1, 2));
        assert_eq!(pl(90, true, false).apply(p), Point::new(-2, -1));
        assert_eq!(pl(0, false, false).direction(270), 3);
        assert_eq!(pl(90, false, false).direction(0), 1);
        assert_eq!(pl(0, true, false).direction(90), 3);
    }

    #[test]
    fn arcs() {
        let (c, r, a0, a1) =
            arc_from_three(Point::new(100, 0), Point::new(0, 100), Point::new(-100, 0)).unwrap();
        assert_eq!((c, r), (Point::new(0, 0), 100));
        assert!((a0 - 0.0).abs() < 1e-9 && (a1 - 180.0).abs() < 1e-9);
        // the same three points the other way round: still the upper half, counter-clockwise
        let (_, _, a0, a1) =
            arc_from_three(Point::new(-100, 0), Point::new(0, 100), Point::new(100, 0)).unwrap();
        assert!((a0 - 0.0).abs() < 1e-9 && (a1 - 180.0).abs() < 1e-9);
        assert!(arc_from_three(Point::new(0, 0), Point::new(1, 1), Point::new(2, 2)).is_none());
    }

    #[test]
    fn rejects_other_files() {
        assert!(matches!(
            read_sch_bytes("x", b"(kicad_pcb (version 20221018))".to_vec()),
            Err(ReadError::NotSchematic(r)) if r == "kicad_pcb"
        ));
        assert!(matches!(
            read_sch_bytes("x", b"(kicad_sch (version 20200101))".to_vec()),
            Err(ReadError::TooOld(20200101))
        ));
        assert!(matches!(
            read_sch_bytes("x", b"(kicad_sch (version 20230121)".to_vec()),
            Err(ReadError::Parse(_))
        ));
    }

    /// Where the other program draws a field (7.0.11, drawing export of a sheet with one resistor whose Value field
    /// is `(justify left bottom)`): symbol angle, field angle, mirror, horizontal?, and on which side of the anchor
    /// the middle of the drawn text lies (x: +1 right; y: +1 BELOW the anchor on the screen).
    const MEASURED: [(i32, i32, char, bool, i64, i64); 24] = [
        (0, 0, 'n', true, 1, -1),
        (0, 0, 'x', true, 1, 1),
        (0, 0, 'y', true, -1, -1),
        (0, 90, 'n', false, -1, -1),
        (0, 90, 'x', false, -1, 1),
        (0, 90, 'y', false, 1, -1),
        (90, 0, 'n', false, -1, -1),
        (90, 0, 'x', false, -1, 1),
        (90, 0, 'y', false, 1, -1),
        (90, 90, 'n', true, -1, 1),
        (90, 90, 'x', true, -1, -1),
        (90, 90, 'y', true, 1, 1),
        (180, 0, 'n', true, -1, 1),
        (180, 0, 'x', true, -1, -1),
        (180, 0, 'y', true, 1, 1),
        (180, 90, 'n', false, 1, 1),
        (180, 90, 'x', false, 1, -1),
        (180, 90, 'y', false, -1, 1),
        (270, 0, 'n', false, 1, 1),
        (270, 0, 'x', false, 1, -1),
        (270, 0, 'y', false, -1, 1),
        (270, 90, 'n', true, 1, -1),
        (270, 90, 'x', true, 1, 1),
        (270, 90, 'y', true, -1, -1),
    ];

    #[test]
    fn a_field_shows_where_the_other_program_draws_it() {
        for (sa, fa, m, horizontal, sx, sy) in MEASURED {
            let place = Placement {
                angle: sa,
                mirror_x: m == 'x',
                mirror_y: m == 'y',
            };
            // written `left bottom`
            let (o, j) = field_view(place, fa, 0, 0);
            assert_eq!(o == 0, horizontal, "{sa} {fa} {m}");
            // the model's text frame: along the text and to its upper side (Y up)
            let (d, u) = if o == 0 {
                (Point::new(1, 0), Point::new(0, 1))
            } else {
                (Point::new(0, 1), Point::new(-1, 0))
            };
            let (h, v) = ((j % 3) as i64 - 1, (j / 3) as i64 - 1);
            // the middle of the box lies against the justification on both axes
            let mid = Point::new(-h * d.x - v * u.x, -h * d.y - v * u.y);
            assert_eq!((mid.x, -mid.y), (sx, sy), "{sa} {fa} {m}");
            // nothing written = centred, in every placement
            assert_eq!(field_view(place, fa, 1, 1).1, 4);
        }
    }
}
