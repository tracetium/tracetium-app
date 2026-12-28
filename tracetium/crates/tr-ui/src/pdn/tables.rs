//! The tables of a result (docs/pdn-ui.md, section 3.8): rows of text with what to sort them by and the place a
//! double-click jumps to. Worked out once, on the worker thread. The verdict stands near the net: a docked panel shows
//! the first columns only.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use tr_model::units::mm;
use tr_model::{Board, Layer, ObjectId, PadId, Point, Rect};
use tr_pdn::{Barrel, LayerIndex, Location, NetKey, RailResult, Violation, ViolationKind};
use tr_pdn_tree::settings::Limit;
use tr_render::power_map::DropReference;

use super::run::{model_point, pad_name, place_text, Analysis};
use super::value::Unit;

/// The tabs of the results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Rails,
    Pins,
    Vias,
    Violations,
    Assumptions,
}

pub const KINDS: [(Kind, &str); 5] = [
    (Kind::Rails, "Rails"),
    (Kind::Pins, "Pins"),
    (Kind::Vias, "Vias"),
    (Kind::Violations, "Violations"),
    (Kind::Assumptions, "Assumptions"),
];

/// A place on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub at: Point,
    pub bbox: Rect,
    pub layer: Option<Layer>,
    pub objects: Vec<ObjectId>,
}

/// What a cell shows and what it is sorted by: its number, or its text where it has none.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub text: String,
    number: Option<f64>,
}

impl Cell {
    fn text(text: impl Into<String>) -> Cell {
        Cell {
            text: text.into(),
            number: None,
        }
    }

    fn number(text: String, number: f64) -> Cell {
        Cell {
            text,
            number: Some(number),
        }
    }

    fn order(&self, other: &Cell) -> Ordering {
        match (self.number, other.number) {
            (Some(a), Some(b)) => a.total_cmp(&b),
            // a number that is not known goes to the end of the numbers
            (Some(_), None) => Ordering::Greater,
            (None, Some(_)) => Ordering::Less,
            (None, None) => tr_conn::natural(&self.text, &other.text),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub place: Option<Place>,
    /// Above a limit: drawn in the colour of an error.
    pub over: bool,
}

/// One table. The rows are in the order they are shown in until the user sorts them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub heads: Vec<&'static str>,
    pub rows: Vec<Row>,
}

impl Table {
    /// Indices of the rows, sorted by a column.
    pub fn sorted(&self, by: Option<(usize, bool)>) -> Vec<usize> {
        let mut all: Vec<usize> = (0..self.rows.len()).collect();
        let Some((column, down)) = by else {
            return all;
        };
        all.sort_by(|a, b| {
            let cell = |i: &usize| self.rows[*i].cells.get(column);
            let order = match (cell(a), cell(b)) {
                (Some(a), Some(b)) => a.order(b),
                _ => Ordering::Equal,
            };
            if down {
                order.reverse()
            } else {
                order
            }
        });
        all
    }

    /// One row as tab-separated text.
    pub fn row_text(&self, row: usize) -> String {
        let cells = self.rows.get(row).map_or(&[][..], |r| &r.cells);
        let texts: Vec<&str> = cells.iter().map(|c| c.text.as_str()).collect();
        texts.join("\t")
    }

    /// The table with its header as tab-separated text, in the given order.
    pub fn text(&self, order: &[usize]) -> String {
        let mut out = self.heads.join("\t");
        for row in order {
            out.push('\n');
            out.push_str(&self.row_text(*row));
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tables {
    rails: Table,
    pins: Table,
    vias: Table,
    violations: Table,
    assumptions: Table,
}

impl Tables {
    pub fn new(a: &Analysis) -> Tables {
        Tables {
            rails: rails(a),
            pins: pins(a),
            vias: vias(a),
            violations: violations(a),
            assumptions: assumptions(a),
        }
    }

    pub fn get(&self, kind: Kind) -> &Table {
        match kind {
            Kind::Rails => &self.rails,
            Kind::Pins => &self.pins,
            Kind::Vias => &self.vias,
            Kind::Violations => &self.violations,
            Kind::Assumptions => &self.assumptions,
        }
    }
}

// ---- numbers ---------------------------------------------------------------------------------------------------

/// A number with four digits that count, in the largest unit that keeps it above 1.
fn digits(v: f64, steps: &[(f64, &str)]) -> String {
    let (factor, unit) = steps
        .iter()
        .find(|(f, _)| v.abs() >= *f)
        .or(match v == 0.0 {
            true => steps.first(),
            false => steps.last(),
        })
        .copied()
        .unwrap_or((1.0, ""));
    let v = v / factor;
    let before = if v.abs() >= 1.0 {
        v.abs().log10().floor() as usize + 1
    } else {
        1
    };
    let text = format!("{v:.*}", 4_usize.saturating_sub(before));
    let text = match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.'),
        false => &text,
    };
    let text = if text == "-0" { "0" } else { text };
    format!("{text} {unit}")
}

pub fn volts(v: f64) -> String {
    digits(v, &[(1.0, "V"), (1e-3, "mV"), (1e-6, "µV")])
}

pub fn amperes(v: f64) -> String {
    digits(v, &[(1.0, "A"), (1e-3, "mA"), (1e-6, "µA")])
}

fn watts(v: f64) -> String {
    digits(v, &[(1.0, "W"), (1e-3, "mW"), (1e-6, "µW")])
}

pub fn density(v: f64) -> String {
    digits(v / 1e6, &[(1.0, "A/mm²")])
}

fn percent(fraction: f64) -> String {
    format!("{:.2} %", fraction * 100.0)
}

// ---- states ----------------------------------------------------------------------------------------------------

/// `OK` never appears without a limit, and a limit nobody confirmed is named with it.
fn state(over: bool, limit: Limit) -> Cell {
    let (text, rank) = match (limit.value(), over) {
        (None, _) => ("No limit", 1.0),
        (Some(_), true) => ("Over limit", 2.0),
        (Some(_), false) => ("OK", 0.0),
    };
    let sure = if limit.is_estimate() {
        " (estimate)"
    } else {
        ""
    };
    Cell::number(format!("{text}{sure}"), rank)
}

// ---- places ----------------------------------------------------------------------------------------------------

/// The box around a place, so that a jump shows what is beside it.
fn around(at: Point) -> Rect {
    let r = mm(1.0);
    Rect::new(
        Point::new(at.x.saturating_sub(r), at.y.saturating_sub(r)),
        Point::new(at.x.saturating_add(r), at.y.saturating_add(r)),
    )
}

fn layer(l: LayerIndex) -> Option<Layer> {
    u8::try_from(l.0).ok().map(Layer::Copper)
}

fn spot(l: &Location) -> Place {
    let at = model_point(l.at);
    Place {
        at,
        bbox: around(at),
        layer: layer(l.layer),
        objects: Vec::new(),
    }
}

/// The place of an object of the board.
pub fn object_place(b: &Board, ids: Vec<ObjectId>) -> Option<Place> {
    let boxes = ids
        .iter()
        .map(|id| tr_render::board_pick::object_box(b, *id));
    let bbox = boxes.filter(|r| !r.is_empty()).reduce(|a, b| a.union(b))?;
    Some(Place {
        at: bbox.center(),
        bbox,
        layer: None,
        objects: ids,
    })
}

/// The object an identifier of the extraction (`via:7`, `pad:7`) names.
fn object(id: &str) -> Option<ObjectId> {
    let (_, number) = id.split_once(':')?;
    number.parse().ok().map(ObjectId)
}

// ---- rows ------------------------------------------------------------------------------------------------------

/// The solved voltage of the mesh node nearest to a place.
fn voltage_at(a: &Analysis, l: &Location) -> Option<f64> {
    let far = |p: &tr_pdn::Point| (p.x - l.at.x).hypot(p.y - l.at.y);
    let fields = a.result.fields.iter();
    let nodes = fields
        .filter(|f| f.net == l.net && f.layer == l.layer)
        .flat_map(|f| f.nodes.iter().zip(&f.voltage));
    nodes
        .min_by(|x, y| far(x.0).total_cmp(&far(y.0)))
        .map(|(_, v)| *v)
}

/// The voltage at the worst place of a rail, counted from the return its drop is counted from.
fn worst_voltage(a: &Analysis, r: &RailResult) -> Option<f64> {
    r.voltage_at(voltage_at(a, &r.worst_at)?)
}

fn rails(a: &Analysis) -> Table {
    let limit = a.inputs.limits().max_drop_ppm;
    let over: BTreeSet<&NetKey> = a
        .result
        .violations
        .iter()
        .filter(|v| v.kind == ViolationKind::VoltageDrop)
        .map(|v| &v.at.net)
        .collect();
    let share = |r: &RailResult| match r.limit_basis > 0.0 {
        true => r.worst_drop / r.limit_basis,
        false => 0.0,
    };
    let mut all: Vec<&RailResult> = a.result.rails.iter().collect();
    all.sort_by(|x, y| {
        let worst = share(y).total_cmp(&share(x));
        worst.then_with(|| tr_conn::natural(&x.net.0, &y.net.0))
    });
    let row = |r: &RailResult| {
        let place = spot(&r.worst_at);
        let over = over.contains(&r.net);
        let voltage = worst_voltage(a, r);
        Row {
            cells: vec![
                Cell::text(&r.net.0),
                Cell::number(volts(r.worst_drop), r.worst_drop),
                Cell::number(percent(share(r)), share(r)),
                state(over, limit),
                Cell::number(volts(r.nominal), r.nominal),
                voltage.map_or(Cell::text("–"), |v| Cell::number(volts(v), v)),
                Cell::number(watts(r.copper_power), r.copper_power),
                Cell::text(format!(
                    "{} on {}",
                    place_text(&a.board, place.at),
                    a.layer(r.worst_at.layer)
                )),
            ],
            place: Some(place),
            over,
        }
    };
    Table {
        heads: vec![
            "Net",
            "Drop",
            "Drop in %",
            "State",
            "Nominal",
            "Worst Voltage",
            "Copper Loss",
            "Where",
        ],
        rows: all.into_iter().map(row).collect(),
    }
}

fn pins(a: &Analysis) -> Table {
    // a pin with several pads has a line for each: the pads are known apart only when all of them have one
    type Pin<'a> = (&'a NetKey, &'a tr_pdn::PinRef);
    let mut pads: BTreeMap<Pin<'_>, Vec<ObjectId>> = BTreeMap::new();
    for net in &a.problem.nets {
        for t in &net.terminals {
            if let Some(id) = object(&t.pad_id) {
                pads.entry((&net.net, &t.pin)).or_default().push(id);
            }
        }
    }
    let mut lines: BTreeMap<Pin<'_>, usize> = BTreeMap::new();
    for p in &a.result.pins {
        *lines.entry((&p.net, &p.pin)).or_default() += 1;
    }
    let references: BTreeMap<&NetKey, DropReference<'_>> = a
        .problem
        .nets
        .iter()
        .filter_map(|n| Some((&n.net, DropReference::of(&a.result, &n.net)?)))
        .collect();
    let mut seen: BTreeMap<Pin<'_>, usize> = BTreeMap::new();
    let mut rows: Vec<(f64, Row)> = Vec::new();
    for p in &a.result.pins {
        let key = (&p.net, &p.pin);
        let all = pads.get(&key).map_or(&[][..], |v| &v[..]);
        let nth = seen.entry(key).or_default();
        let own = match all.get(*nth) {
            Some(id) if lines.get(&key) == Some(&all.len()) => vec![*id],
            _ => all.to_vec(),
        };
        *nth += 1;
        let drop = references.get(&p.net).map(|r| r.drop_at(p.voltage));
        let row = Row {
            cells: vec![
                Cell::text(&p.pin.component),
                Cell::text(&p.pin.pin),
                Cell::text(&p.net.0),
                Cell::number(volts(p.voltage), p.voltage),
                drop.map_or(Cell::text("–"), |d| Cell::number(volts(d), d)),
                Cell::number(amperes(p.current), p.current),
            ],
            place: object_place(&a.board, own),
            over: false,
        };
        rows.push((drop.unwrap_or(f64::NEG_INFINITY), row));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    Table {
        heads: vec![
            "Device",
            "Pin",
            "Net",
            "Voltage",
            "Drop",
            "Current into Pin",
        ],
        rows: rows.into_iter().map(|r| r.1).collect(),
    }
}

/// The holes of component pins: the current in their wall is not known.
fn pin_holes(a: &Analysis) -> BTreeSet<(&NetKey, &str)> {
    let nets = a.problem.nets.iter();
    nets.flat_map(|n| {
        n.pin_holes(&a.result)
            .into_iter()
            .map(move |id| (&n.net, id))
    })
    .collect()
}

fn barrel_name(b: &Board, barrel: &Barrel) -> String {
    match object(&barrel.id).filter(|_| barrel.id.starts_with("pad:")) {
        Some(id) => pad_name(b, PadId(id.0)),
        None => format!("Via {}", place_text(b, model_point(barrel.at))),
    }
}

fn vias(a: &Analysis) -> Table {
    let limit = a.inputs.limits().max_barrel_current_ua;
    let most = a.problem.limits.max_barrel_current;
    let barrels: BTreeMap<(&NetKey, &str), &Barrel> = a
        .problem
        .nets
        .iter()
        .flat_map(|n| n.barrels.iter().map(|b| ((&n.net, b.id.as_str()), b)))
        .collect();
    let mut all: Vec<_> = a.result.barrels.iter().collect();
    all.sort_by(|x, y| y.current.total_cmp(&x.current));
    let filled = pin_holes(a);
    let row = |r: &tr_pdn::BarrelResult| {
        let barrel = barrels.get(&(&r.net, r.id.as_str())).copied();
        let pin = filled.contains(&(&r.net, r.id.as_str()));
        let known = |text: String, v: f64| match pin {
            true => Cell::text("–"),
            false => Cell::number(text, v),
        };
        let over = !pin && most.is_some_and(|m| r.current > m);
        let layers = barrel.map_or("?".into(), |b| {
            format!("{} – {}", a.layer(b.from), a.layer(b.to))
        });
        Row {
            cells: vec![
                Cell::text(barrel.map_or("?".into(), |b| barrel_name(&a.board, b))),
                Cell::text(&r.net.0),
                Cell::text(layers),
                known(amperes(r.current), r.current),
                known(volts(r.voltage_drop), r.voltage_drop),
                match pin {
                    true => Cell::number("Component pin, not checked".into(), 1.0),
                    false => state(over, limit),
                },
            ],
            place: object(&r.id).and_then(|id| object_place(&a.board, vec![id])),
            over,
        }
    };
    let mut rows: Vec<Row> = all.into_iter().map(row).collect();
    rows.sort_by_key(|r| !r.over);
    Table {
        heads: vec!["Via", "Net", "Layers", "Current", "Voltage Across", "State"],
        rows,
    }
}

/// A violation for the user: what is broken, its value and limit, and whether the limit is an estimate.
pub struct Told {
    pub what: &'static str,
    pub value: String,
    pub limit: String,
    pub estimate: bool,
    /// Value and limit in V, A/m² or A.
    numbers: (f64, f64),
}

pub fn told(a: &Analysis, v: &Violation) -> Told {
    let limits = a.inputs.limits();
    let (what, limit, unit, text): (_, _, _, fn(f64) -> String) = match v.kind {
        ViolationKind::VoltageDrop => ("Voltage drop", limits.max_drop_ppm, Unit::Percent, volts),
        ViolationKind::CurrentDensity => (
            "Current density",
            limits.max_current_density,
            Unit::Density,
            density,
        ),
        ViolationKind::BarrelCurrent => (
            "Via current",
            limits.max_barrel_current_ua,
            Unit::Ampere,
            amperes,
        ),
    };
    let estimate = limit.is_estimate();
    // the solver gives a drop and its limit as shares of the voltage the rail is judged against
    let whole = match v.kind {
        ViolationKind::VoltageDrop => {
            let rail = a.result.rails.iter().find(|r| r.net == v.at.net);
            rail.map_or(f64::NAN, |r| r.limit_basis)
        }
        _ => 1.0,
    };
    let numbers = (v.value * whole, v.limit * whole);
    // the limit as the user wrote it; a share of the voltage with what it is here
    let mut shown = limit.value().map_or(text(numbers.1), |s| unit.text(s));
    if v.kind == ViolationKind::VoltageDrop {
        shown = format!("{} = {shown}", text(numbers.1));
    }
    if estimate {
        shown.push_str(" (estimate)");
    }
    Told {
        what,
        value: text(numbers.0),
        limit: shown,
        estimate,
        numbers,
    }
}

/// Where a limit is broken: the via itself, or the point on the copper.
pub fn violation_place(a: &Analysis, v: &Violation) -> Place {
    let via = || {
        let net = a.problem.nets.iter().find(|n| n.net == v.at.net)?;
        let far = |b: &Barrel| (b.at.x - v.at.at.x).hypot(b.at.y - v.at.at.y);
        let b = net
            .barrels
            .iter()
            .min_by(|x, y| far(x).total_cmp(&far(y)))?;
        object_place(&a.board, vec![object(&b.id)?])
    };
    match v.kind {
        ViolationKind::BarrelCurrent => via().unwrap_or_else(|| spot(&v.at)),
        _ => spot(&v.at),
    }
}

fn violations(a: &Analysis) -> Table {
    let row = |v: &Violation| {
        let t = told(a, v);
        let at = place_text(&a.board, model_point(v.at.at));
        Row {
            cells: vec![
                Cell::text(t.what),
                Cell::text(&v.at.net.0),
                Cell::number(t.value, t.numbers.0),
                Cell::number(t.limit, t.numbers.1),
                Cell::text(format!("{at} on {}", a.layer(v.at.layer))),
            ],
            place: Some(violation_place(a, v)),
            over: true,
        }
    };
    Table {
        heads: vec!["Kind", "Net", "Value", "Limit", "Where"],
        rows: a.result.violations.iter().map(row).collect(),
    }
}

fn assumptions(a: &Analysis) -> Table {
    let mut all: Vec<(String, String)> = Vec::new();
    if a.inputs.temperature_assumed() {
        all.push((
            format!("Copper at {} °C", a.problem.material.temp_c),
            "No temperature was given. A warmer board has a larger drop, about 0.4 % for each °C."
                .into(),
        ));
    }
    let names = [
        ("Voltage drop", Unit::Percent),
        ("Current density", Unit::Density),
        ("Current per via", Unit::Ampere),
    ];
    for ((about, limit), (name, unit)) in a.inputs.limits().entries().into_iter().zip(names) {
        let (true, Some(v)) = (limit.is_estimate(), limit.value()) else {
            continue;
        };
        let mut why = String::from("The limit is an estimate, not a value of your design.");
        // the reason belongs to today's number; an older setup may hold another one
        if v == about.value {
            why.push_str(&format!(" {}", about.reason));
        }
        all.push((format!("{name} up to {}", unit.text(v)), why));
    }
    let holes = pin_holes(a).len();
    if holes > 0 {
        all.push((
            "Holes of component pins not checked".into(),
            format!("Plated holes with a pin: {holes}. The pin joins the layers; the current in the wall is not known."),
        ));
    }
    for one in &a.result.assumptions {
        let what = tr_pdn_report::assumption_name(&one.code);
        all.push((what.to_string(), one.detail.clone()));
    }
    let row = |(what, why): (String, String)| Row {
        cells: vec![Cell::text(what), Cell::text(why)],
        place: None,
        over: false,
    };
    Table {
        heads: vec!["What", "Why"],
        rows: all.into_iter().map(row).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_keep_four_digits_and_a_fitting_unit() {
        for (text, want) in [
            (volts(3.287_123), "3.287 V"),
            (volts(0.005_96), "5.96 mV"),
            (volts(-12.0), "-12 V"),
            (volts(0.0), "0 V"),
            (volts(1e-12), "0 µV"),
            (volts(-1e-12), "0 µV"),
            (amperes(2.0), "2 A"),
            (amperes(0.35), "350 mA"),
            (density(8.4e6), "8.4 A/mm²"),
            (density(12345.6e6), "12346 A/mm²"),
            (percent(0.0018), "0.18 %"),
        ] {
            assert_eq!(text, want);
        }
    }

    #[test]
    fn a_state_names_its_limit() {
        for (over, limit, want) in [
            (false, Limit::Set(5), "OK"),
            (true, Limit::Set(5), "Over limit"),
            (false, Limit::Estimate(5), "OK (estimate)"),
            (true, Limit::Estimate(5), "Over limit (estimate)"),
            (false, Limit::Off, "No limit"),
        ] {
            assert_eq!(state(over, limit).text, want);
        }
    }

    #[test]
    fn a_column_is_sorted_by_its_numbers_and_copied_as_shown() {
        let row = |name: &str, v: f64| Row {
            cells: vec![Cell::text(name), Cell::number(volts(v), v)],
            place: None,
            over: false,
        };
        let t = Table {
            heads: vec!["Net", "Drop"],
            rows: vec![row("N10", 0.5), row("N2", 2.0), row("N1", 0.02)],
        };
        assert_eq!(t.sorted(None), [0, 1, 2]);
        assert_eq!(t.sorted(Some((0, false))), [2, 1, 0]);
        assert_eq!(t.sorted(Some((1, true))), [1, 0, 2]);
        let order = t.sorted(Some((1, false)));
        assert_eq!(t.text(&order), "Net\tDrop\nN1\t20 mV\nN10\t500 mV\nN2\t2 V");
        assert_eq!(t.row_text(7), "");
    }
}
