//! From the pins of the Symbol Wizard to the records of the library part: which side a pin goes to, the order and the
//! places of the pins, the body, one set of these for every part.
use super::table::Pin;
use crate::project::PinSide;
use tr_io_refeda::schlib::{comment_object, LibComponent, LibEdit};
use tr_model::sch::{SchId, Sheet};
use tr_model::units::{mil, Point};

/// Pin length, mil (as the parts the MCP tool `create_symbol` makes).
const PIN_LENGTH: i64 = crate::project::SYMBOL_PIN_LENGTH_MIL;
/// The farthest a pin may stand from the origin, mil: a pin record stores 16-bit steps of 10 mil.
const REACH: i64 = 320_000;

/// The order of the pins inside their group.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Table,
    Number,
    Name,
    Type,
}

impl Order {
    pub const ALL: [Order; 4] = [Order::Table, Order::Number, Order::Name, Order::Type];

    pub fn label(self) -> &'static str {
        match self {
            Order::Table => "As in the table",
            Order::Number => "By number",
            Order::Name => "By name",
            Order::Type => "By type",
        }
    }
}

/// The look of the symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub order: Order,
    /// Distance of two pins, mil, a multiple of 100.
    pub pitch: i64,
    /// One free place between two groups of a side.
    pub group_gap: bool,
}

/// The pitches the window offers, mil: all keep the pins on the 100-mil grid of the sheets.
pub const PITCHES: [i64; 3] = [100, 200, 300];

impl Default for Look {
    fn default() -> Self {
        Look {
            order: Order::Table,
            pitch: PITCHES[0],
            group_gap: true,
        }
    }
}

/// Text split into runs of digits and of other characters, so that `A2` sorts before `A10`.
fn natural(s: &str) -> Vec<(bool, usize, String)> {
    let mut out: Vec<(bool, usize, String)> = Vec::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        let digit = c.is_ascii_digit();
        match out.last_mut() {
            Some((d, _, run)) if *d == digit => run.push(c),
            _ => out.push((digit, 0, c.to_string())),
        }
    }
    for (digit, len, run) in &mut out {
        if *digit {
            *run = run.trim_start_matches('0').to_string();
            *len = run.len();
        }
    }
    out
}

/// A pin with its place: the body end in mil from the top left corner of the body, y up.
struct Placed<'a> {
    pin: &'a Pin,
    side: PinSide,
    at: (i64, i64),
}

/// One part: its pins and the size of its body in mil.
struct Part<'a> {
    pins: Vec<Placed<'a>>,
    w: i64,
    h: i64,
}

/// Width of a pin name as drawn (Times New Roman 10, the font of a new part's pins), mil.
fn name_width(name: &str) -> f64 {
    let shown = name.replace('\\', "");
    let em = tr_render::textlayout::em_mil(10.0);
    match tr_render::sheet_fonts::face("Times New Roman", false).metrics() {
        Some(m) => m.width_em(&shown) * em,
        None => shown.chars().count() as f64 * 0.7 * em,
    }
}

/// `v` mil up to the next 100.
fn grid_up(v: f64) -> i64 {
    (v / 100.0).ceil() as i64 * 100
}

/// The side of every pin of a part. A pin without one goes left when it is an input and right when it is an output, open
/// collector, open emitter or HiZ; I/O, passive and power pins fill the left side up to half of the pins, then the right
/// one, group by group.
fn sides(pins: &[&Pin]) -> Vec<PinSide> {
    let by_type = |p: &Pin| {
        p.side.or(match p.electrical {
            0 => Some(PinSide::Left),
            2 | 3 | 5 | 6 => Some(PinSide::Right),
            _ => None,
        })
    };
    let fixed: Vec<Option<PinSide>> = pins.iter().map(|p| by_type(p)).collect();
    let vertical = |s: &&Option<PinSide>| matches!(s, Some(PinSide::Top | PinSide::Bottom));
    let half = (pins.len() - fixed.iter().filter(vertical).count()).div_ceil(2);
    let mut left = fixed.iter().filter(|s| **s == Some(PinSide::Left)).count();
    fixed
        .into_iter()
        .map(|s| {
            s.unwrap_or_else(|| {
                if left < half {
                    left += 1;
                    PinSide::Left
                } else {
                    PinSide::Right
                }
            })
        })
        .collect()
}

/// The pins of one part in groups (in the order the groups first appear), sorted inside each group.
fn ordered<'a>(pins: &[&'a Pin], order: Order) -> Vec<&'a Pin> {
    let mut groups: Vec<&str> = Vec::new();
    for p in pins {
        if !groups.contains(&p.group.as_str()) {
            groups.push(&p.group);
        }
    }
    let mut out = Vec::with_capacity(pins.len());
    for g in groups {
        let mut of: Vec<&Pin> = pins.iter().copied().filter(|p| p.group == g).collect();
        match order {
            Order::Table => {}
            Order::Number => of.sort_by_cached_key(|p| natural(&p.number)),
            Order::Name => of.sort_by_cached_key(|p| natural(&p.name.replace('\\', ""))),
            Order::Type => of.sort_by_key(|p| p.electrical),
        }
        out.extend(of);
    }
    out
}

fn part<'a>(pins: &[&'a Pin], look: Look) -> Part<'a> {
    let pins = ordered(pins, look.order);
    let sides = sides(&pins);
    let on = |s: PinSide| -> Vec<&'a Pin> {
        let of = pins.iter().zip(&sides).filter(|(_, x)| **x == s);
        of.map(|(p, _)| *p).collect()
    };
    // distance of every pin of a side from its first one
    let steps = |of: &[&Pin]| -> Vec<i64> {
        let mut at = 0;
        let mut out = Vec::with_capacity(of.len());
        for (i, p) in of.iter().enumerate() {
            if i > 0 {
                let gap = look.group_gap && of[i - 1].group != p.group;
                at += look.pitch * if gap { 2 } else { 1 };
            }
            out.push(at);
        }
        out
    };
    // the names run into the body: 69.5 mil from its edge to the text (crate tr-render, pinsym)
    let room = |of: &[&Pin]| match of.iter().map(|p| name_width(&p.name)).reduce(f64::max) {
        Some(w) => 70.0 + w,
        None => 0.0,
    };
    let [left, right, top, bottom] =
        [PinSide::Left, PinSide::Right, PinSide::Top, PinSide::Bottom].map(on);
    let span = |of: &[&Pin]| steps(of).last().copied().unwrap_or(0);
    let row = span(&top).max(span(&bottom));
    let has_row = !(top.is_empty() && bottom.is_empty());
    let w = grid_up(room(&left) + room(&right) + 100.0)
        .max(if has_row { row + 200 } else { 0 })
        .max(600);
    // left and right pins start below the names of the top pins and end above those of the bottom pins
    let head = if top.is_empty() {
        0
    } else {
        grid_up(room(&top))
    };
    let foot = if bottom.is_empty() {
        0
    } else {
        grid_up(room(&bottom))
    };
    let column = span(&left).max(span(&right));
    let h = (head + column + 200 + foot).max(200);
    let mut placed = Vec::with_capacity(pins.len());
    for (of, side) in [
        (&left, PinSide::Left),
        (&right, PinSide::Right),
        (&top, PinSide::Top),
        (&bottom, PinSide::Bottom),
    ] {
        // top and bottom pins stand in the middle of the body
        let start = (w - span(of)) / 200 * 100;
        for (pin, d) in of.iter().zip(steps(of)) {
            let at = match side {
                PinSide::Left => (0, -(head + 100 + d)),
                PinSide::Right => (w, -(head + 100 + d)),
                PinSide::Top => (start + d, 0),
                PinSide::Bottom => (start + d, -h),
            };
            placed.push(Placed { pin, side, at });
        }
    }
    Part { pins: placed, w, h }
}

/// The records of the library part, component record first: a body and the pins for every part, the designator
/// `<prefix>?` and the comment record of a new part. An error: the pins cannot be a part.
pub fn objects(pins: &[Pin], prefix: &str, look: Look) -> Result<Vec<LibEdit>, String> {
    let count = pins.iter().map(|p| p.part).max().unwrap_or(0);
    if count == 0 {
        return Err("The table has no pin".into());
    }
    let new = |props| LibEdit {
        props,
        record: None,
        untouched: false,
    };
    let text = |s: String| new(tr_io_refeda::records::parse_props(s.as_bytes()));
    let mut component = text(tr_io_refeda::schlib::NEW_COMPONENT_RECORD.to_string());
    // stored as parts + 1
    component.props.set("PartCount", (count + 1).to_string());
    let mut out = vec![component];
    let mut above = 0;
    for k in 1..=count {
        let of: Vec<&Pin> = pins.iter().filter(|p| p.part == k).collect();
        if of.is_empty() {
            return Err(format!(
                "Part {} has no pin, the parts go up to {}",
                tr_model::sch::part_suffix(k as i32),
                tr_model::sch::part_suffix(count as i32)
            ));
        }
        let p = part(&of, look);
        if p.w.max(p.h) > REACH {
            return Err("One side has too many pins for a symbol, use more parts".into());
        }
        // the body before the pins: the records are drawn in their order
        let mut body = tr_io_refeda::schdoc::new::lib_rect(
            Point::mil(0.0, -(p.h as f64)),
            Point::mil(p.w as f64, 0.0),
        );
        body.props.set("OwnerPartId", k.to_string());
        out.push(new(body.props));
        for q in &p.pins {
            if q.side == PinSide::Top {
                above = PIN_LENGTH;
            }
            let mut o = tr_io_refeda::schdoc::new::pin(
                Point::mil(q.at.0 as f64, q.at.1 as f64),
                &q.pin.name,
                &q.pin.number,
                mil(PIN_LENGTH as f64),
                q.side.orientation(),
            );
            o.props.set("OwnerPartId", k.to_string());
            o.props.set("Electrical", q.pin.electrical.to_string());
            out.push(new(o.props));
        }
    }
    // not a pin at the end of the records (`tr_io_refeda::schlib::pins_not_last`)
    out.push(text(format!(
        "|RECORD=34|OwnerPartId=-1|Location.X=0|Location.Y={}|Color=8388608|FontID=1|Text={prefix}?|Name=Designator",
        (above + 100) / 10
    )));
    out.push(comment_object(""));
    Ok(out)
}

/// The records as a sheet that shows part `shown` (from 1), for the preview.
pub fn sheet(objects: &[LibEdit], shown: usize) -> Sheet {
    let objects = objects.iter().enumerate().map(|(k, e)| {
        let mut o = tr_io_refeda::schdoc::object_from_props(k as u32, e.props.clone());
        if k == 0 {
            o.current_part = shown as i32;
        } else {
            o.owner = Some(SchId(0));
        }
        o
    });
    crate::project::lib_component_sheet(&LibComponent {
        name: String::new(),
        description: String::new(),
        objects: objects.collect(),
        storage: String::new(),
        records: Vec::new(),
        undecoded: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::SchKind;

    fn pin(number: &str, name: &str, electrical: u8, side: Option<PinSide>, group: &str) -> Pin {
        Pin {
            number: number.into(),
            name: name.into(),
            electrical,
            side,
            group: group.into(),
            part: 1,
        }
    }

    /// (number, electrical end in mil) of the pins, in record order.
    fn ends(pins: &[Pin], look: Look) -> Vec<(String, i64, i64)> {
        sheet(&objects(pins, "U", look).unwrap(), 1)
            .objects
            .iter()
            .filter(|o| o.kind == SchKind::Pin)
            .map(|o| {
                let e = o.pin_end();
                (o.text.clone(), e.x / mil(1.0), e.y / mil(1.0))
            })
            .collect()
    }

    #[test]
    fn pins_stand_on_their_sides_in_groups_with_the_pitch() {
        let pins = [
            pin("1", "A", 0, None, "x"),
            pin("2", "B", 0, None, "y"),
            pin("3", "C", 0, None, "x"),
            pin("4", "D", 2, None, ""),
            pin("5", "V", 7, Some(PinSide::Top), ""),
            pin("6", "G", 7, Some(PinSide::Bottom), ""),
        ];
        let mut look = Look::default();
        let at = |look| -> Vec<(String, i64, i64)> { ends(&pins, look) };
        // body 600 wide; the names of the top and bottom pin take 200 mil of its height each
        let s = |n: &str, x, y| (n.to_string(), x, y);
        assert_eq!(
            at(look),
            [
                s("1", -300, -300),
                s("3", -300, -400),
                s("2", -300, -600),
                s("4", 900, -300),
                s("5", 300, 300),
                s("6", 300, -1200),
            ]
        );
        look.group_gap = false;
        look.pitch = 200;
        assert_eq!(
            at(look)[..3],
            [s("1", -300, -300), s("3", -300, -500), s("2", -300, -700)]
        );
    }

    #[test]
    fn numbers_sort_by_value() {
        let pins = ["A10", "A2", "B1", "A02x", "10", "9"].map(|n| pin(n, n, 0, None, ""));
        let look = Look {
            order: Order::Number,
            ..Default::default()
        };
        let got: Vec<String> = ends(&pins, look).into_iter().map(|e| e.0).collect();
        assert_eq!(got, ["A2", "A02x", "A10", "B1", "9", "10"]);
    }

    #[test]
    fn pins_without_a_direction_fill_both_sides_evenly() {
        let pins: Vec<Pin> = (1..=9)
            .map(|n| pin(&n.to_string(), "X", if n > 6 { 0 } else { 4 }, None, ""))
            .collect();
        let left = ends(&pins, Look::default())
            .iter()
            .filter(|e| e.1 < 0)
            .count();
        assert_eq!(left, 5);
    }

    #[test]
    fn a_missing_part_and_an_endless_side_are_refused() {
        let mut p = pin("1", "A", 0, None, "");
        p.part = 3;
        let why = objects(&[p], "U", Look::default()).unwrap_err();
        assert_eq!(why, "Part A has no pin, the parts go up to C");
        let many: Vec<Pin> = (0..4000)
            .map(|n| pin(&n.to_string(), "", 0, None, ""))
            .collect();
        assert!(objects(&many, "U", Look::default()).is_err());
        assert!(objects(&[], "U", Look::default()).is_err());
    }
}
