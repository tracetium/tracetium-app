//! A synthetic two-sheet project with three supply levels, drawn as sheets and compiled by tr-conn:
//!
//! `VIN_RAW` (J1) – F1 – `VIN` – U1 buck – `SW` – L1 – `MAIN` – U2 LDO – `CORE` – FB1 – `CORE_A`, return `RET`.
//!
//! Names avoid the usual supply names on purpose; `VCC` is a decoy that nothing but its name makes a power net.
use tr_conn::{compile, Netlist, Options, Scope, SheetIn};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

/// Power port styles as stored.
pub const BAR: i32 = 2;
pub const GROUND: i32 = 4;
/// Stored electrical types.
pub const INPUT: i64 = 0;
pub const PASSIVE: i64 = 4;
pub const POWER: i64 = 7;

/// What names a pin's net.
#[derive(Clone, Copy)]
pub enum On<'a> {
    /// A net label.
    Label(&'a str),
    /// A power port with a style.
    Port(&'a str, i32),
    /// Nothing: the pin is open.
    Open,
}
pub use On::{Label, Open, Port};

/// Draws parts whose pins carry their label or port directly on the pin end; every part has its own area.
pub struct Draw {
    objects: Vec<SchObject>,
    parts: usize,
}

impl Draw {
    pub fn new() -> Draw {
        Draw {
            // index 0 is the sheet header record
            objects: vec![SchObject::new(SchId(0), SchKind::Sheet)],
            parts: 0,
        }
    }

    pub fn add(&mut self, mut o: SchObject) -> SchId {
        o.id = SchId(self.objects.len() as u32);
        let id = o.id;
        self.objects.push(o);
        id
    }

    /// `pins`: (designator, electrical type, net).
    pub fn part(&mut self, designator: &str, comment: &str, pins: &[(&str, i64, On)]) -> SchId {
        let x = 2000.0 * self.parts as f64;
        self.parts += 1;
        let mut c = SchObject::new(SchId(0), SchKind::Component);
        c.location = Point::mil(x, 0.0);
        c.props.set("UniqueID", format!("ID-{designator}"));
        let c = self.add(c);
        for (kind, name, text) in [
            (SchKind::Designator, "Designator", designator),
            (SchKind::Parameter, "Comment", comment),
        ] {
            let mut o = SchObject::new(SchId(0), kind);
            o.owner = Some(c);
            o.name = name.into();
            o.text = text.into();
            self.add(o);
        }
        for (i, (pin, electrical, on)) in pins.iter().enumerate() {
            let y = 200.0 * i as f64;
            let mut p = SchObject::new(SchId(0), SchKind::Pin);
            p.owner = Some(c);
            p.location = Point::mil(x, y);
            p.pin_length = mil(100.0);
            p.text = (*pin).into();
            p.electrical = Some(tr_model::sch::PinElectrical::from_code(*electrical));
            self.add(p);
            let (kind, text, style) = match on {
                Label(t) => (SchKind::NetLabel, *t, 0),
                Port(t, style) => (SchKind::PowerPort, *t, *style),
                Open => continue,
            };
            let mut o = SchObject::new(SchId(0), kind);
            o.location = Point::mil(x + 100.0, y);
            o.text = text.into();
            o.style = style;
            self.add(o);
        }
        c
    }

    /// The object with this id, to change what [`Draw::part`] does not set.
    pub fn object(&mut self, id: SchId) -> &mut SchObject {
        &mut self.objects[id.0 as usize]
    }

    /// Every power port with this text.
    pub fn ports(&mut self, text: &str) -> impl Iterator<Item = &mut SchObject> {
        let text = text.to_string();
        self.objects
            .iter_mut()
            .filter(move |o| o.kind == SchKind::PowerPort && o.text == text)
    }

    pub fn sheet(self, name: &str) -> Sheet {
        Sheet {
            file_name: name.into(),
            width: mil(11000.0),
            height: mil(8500.0),
            fonts: Vec::new(),
            snap_grid: mil(100.0),
            visible_grid: mil(100.0),
            area_color: 0,
            border: true,
            objects: self.objects,
            header: Props::default(),
            raw_header: None,
            additional: Vec::new(),
        }
    }
}

/// Compiled sheets.
pub struct Sample {
    pub sheets: Vec<Sheet>,
    pub netlist: Netlist,
}

impl Sample {
    pub fn of(draws: Vec<Draw>) -> Sample {
        let sheets: Vec<Sheet> = draws
            .into_iter()
            .enumerate()
            .map(|(i, d)| d.sheet(&format!("Sheet{}.SchDoc", i + 1)))
            .collect();
        let netlist = compile(
            &inputs(&sheets),
            &Options {
                scope: Scope::Flat,
                ..Options::default()
            },
        );
        Sample { sheets, netlist }
    }

    pub fn inputs(&self) -> Vec<SheetIn<'_>> {
        inputs(&self.sheets)
    }
}

fn inputs(sheets: &[Sheet]) -> Vec<SheetIn<'_>> {
    sheets
        .iter()
        .map(|s| SheetIn {
            doc: &s.file_name,
            sheet: s,
        })
        .collect()
}

/// The sample project; `name` gives the drawn text of every net.
pub fn three_levels(name: impl Fn(&str) -> String) -> Sample {
    let n = |s: &str| name(s);
    let (raw, vin, sw, main, core, core_a, ret, scl, vcc) = (
        n("VIN_RAW"),
        n("VIN"),
        n("SW"),
        n("MAIN"),
        n("CORE"),
        n("CORE_A"),
        n("RET"),
        n("SCL"),
        n("VCC"),
    );
    let gnd = Port(&ret, GROUND);

    let mut supply = Draw::new();
    supply.part(
        "J1",
        "Input",
        &[("1", PASSIVE, Label(&raw)), ("2", PASSIVE, gnd)],
    );
    supply.part(
        "F1",
        "2A",
        &[("1", PASSIVE, Label(&raw)), ("2", PASSIVE, Label(&vin))],
    );
    supply.part(
        "U1",
        "Buck",
        &[
            ("1", POWER, Label(&vin)),
            ("2", POWER, gnd),
            ("3", PASSIVE, Label(&sw)),
            ("4", INPUT, Label(&main)),
        ],
    );
    supply.part(
        "L1",
        "10uH",
        &[("1", PASSIVE, Label(&sw)), ("2", PASSIVE, Label(&main))],
    );
    supply.part(
        "C1",
        "22uF",
        &[("1", PASSIVE, Label(&main)), ("2", PASSIVE, gnd)],
    );

    let mut load = Draw::new();
    load.part(
        "U2",
        "LDO",
        &[
            ("1", POWER, Port(&main, BAR)),
            ("2", POWER, gnd),
            ("3", POWER, Port(&core, BAR)),
        ],
    );
    load.part(
        "FB1",
        "600R",
        &[
            ("1", PASSIVE, Port(&core, BAR)),
            ("2", PASSIVE, Label(&core_a)),
        ],
    );
    load.part(
        "U3",
        "MCU",
        &[
            ("1", POWER, Port(&core, BAR)),
            ("2", POWER, gnd),
            ("3", PASSIVE, Label(&core_a)),
            ("4", INPUT, Label(&scl)),
            ("5", INPUT, Label(&vcc)),
        ],
    );
    load.part(
        "R1",
        "4k7",
        &[
            ("1", PASSIVE, Port(&core, BAR)),
            ("2", PASSIVE, Label(&scl)),
        ],
    );
    load.part(
        "R2",
        "10k",
        &[("1", PASSIVE, Label(&vcc)), ("2", PASSIVE, Label(&scl))],
    );
    Sample::of(vec![supply, load])
}
