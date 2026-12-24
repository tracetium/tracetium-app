//! tr-io-dxf integration tests: one test binary
mod damaged;
mod foreign_file;
mod objects;
mod round_trip;
mod shape;

use tr_io_dxf::{plan, read, Drawing, Options, Place, Plan, Target, Unit};
use tr_model::units::mm;
use tr_model::{Layer, Point};

/// A drawing of `entities` (group codes as `code value` separated by `|`) with header `header`.
pub fn dxf(header: &str, entities: &[&str]) -> String {
    let pairs = |s: &str| -> String {
        s.split('|')
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (c, v) = p.split_once(' ').expect("code and value");
                format!("{c}\n{v}\n")
            })
            .collect()
    };
    let mut s = pairs("0 SECTION|2 HEADER");
    s += &pairs(header);
    s += &pairs("0 ENDSEC|0 SECTION|2 ENTITIES");
    for e in entities {
        s += &pairs(e);
    }
    s + &pairs("0 ENDSEC|0 EOF")
}

pub fn drawing(entities: &[&str]) -> Drawing {
    read(dxf("9 $INSUNITS|70 4", entities).as_bytes()).expect("a drawing")
}

/// Millimetres, unscaled, 0 / 0 on 0 / 0, every layer to `target`.
pub fn options(d: &Drawing, target: Target) -> Options {
    Options {
        unit: d.unit.unwrap_or(Unit::Millimetre),
        scale: 1.0,
        place: Place::DrawingZero,
        at: Point::ORIGIN,
        line_width: mm(0.2),
        targets: vec![target; d.layers.len()],
    }
}

/// Half the height for every letter.
pub fn measure(s: &str, height: i64) -> i64 {
    s.chars().count() as i64 * height / 2
}

pub fn on(layer: Layer, entities: &[&str]) -> Plan {
    let d = drawing(entities);
    let o = options(&d, Target::Layer(layer));
    plan(&d, &o, &measure)
}

/// Equal within the grid of the file (2.54 nm) and one rounding.
pub fn near(a: Point, b: Point) -> bool {
    (a - b).len() <= 600.0
}

pub fn is_at(a: Point, x: f64, y: f64) -> bool {
    near(a, Point::mm(x, y))
}
