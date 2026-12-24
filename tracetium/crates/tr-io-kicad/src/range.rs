//! The range of a position or size in a file. One rule for the whole crate: [`crate::num::mm_to_coord`] gives no number
//! beyond [`MAX_COORD`], and every reader refuses a file that holds one and says where it is. The arithmetic behind the
//! readers then cannot overflow: a [`Coord`] holds the sum of 90 000 such values.

use crate::sexpr::{Kind, Node, Text};
use tr_model::units::{Coord, UNITS_PER_MM};

/// Largest position or size read, positive or negative: 1 km. No sheet or board comes near it, so a larger number is
/// damage. Refusing the file keeps a later save from writing it without the object.
pub const MAX_COORD: Coord = MAX_MM * UNITS_PER_MM;
const MAX_MM: i64 = 1_000_000;

/// Largest result of a calculation with positions (the centre of a very flat arc, the width of a very long text).
pub(crate) const MAX_REACH: Coord = 100 * MAX_COORD;

/// The lists whose numbers are positions or sizes in millimetres.
const LENGTHS: [&str; 20] = [
    "at",
    "xy",
    "start",
    "mid",
    "end",
    "center",
    "size",
    "width",
    "radius",
    "length",
    "thickness",
    "drill",
    "offset",
    "clearance",
    "min_thickness",
    "solder_mask_margin",
    "solder_paste_margin",
    "thermal_gap",
    "thermal_bridge_width",
    "paper",
];

/// A calculated length as a [`Coord`], held within [`MAX_REACH`].
pub(crate) fn reach(v: f64) -> Coord {
    let most = MAX_REACH as f64;
    v.round().clamp(-most, most) as Coord
}

/// `Err` = the sentence that names the first position or size of the file outside ±[`MAX_COORD`].
pub(crate) fn check(root: &Node, src: &str) -> Result<(), String> {
    walk(root, src, None)
}

fn walk(n: &Node, src: &str, object: Option<&Node>) -> Result<(), String> {
    let head = n.head(src).unwrap_or_default();
    if LENGTHS.contains(&head) {
        // the third number of a position is an angle
        let count = if head == "at" { 2 } else { usize::MAX };
        for a in n.args().iter().take(count) {
            // the readers take a number in quotes too
            let (Kind::Atom(t) | Kind::Str(t)) = &a.kind else {
                continue;
            };
            let Some(value) = a.value(src) else { continue };
            if too_large(&value) {
                return Err(sentence(t, &value, src, head, object.unwrap_or(n)));
            }
        }
    }
    for c in n.args().iter().filter(|c| c.is_list()) {
        let h = c.head(src).unwrap_or_default();
        // design settings are no object; what reads one of them checks it itself
        if h == "setup" {
            continue;
        }
        let whole_file = matches!(
            head,
            "kicad_pcb" | "kicad_sch" | "kicad_symbol_lib" | "lib_symbols"
        );
        let inner = if whole_file && h != "lib_symbols" {
            Some(c)
        } else {
            object
        };
        walk(c, src, inner)?;
    }
    Ok(())
}

fn too_large(text: &str) -> bool {
    // the shortest number out of range has seven characters or an exponent
    (text.len() >= 7 || text.contains(['e', 'E']))
        && text.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
        && text.parse::<f64>().is_ok_and(|v| v.abs() > MAX_MM as f64)
}

fn sentence(number: &Text, value: &str, src: &str, list: &str, object: &Node) -> String {
    let line = match number {
        Text::Src(at, _) => {
            let before = src.as_bytes().iter().take(*at as usize);
            format!("line {}: ", before.filter(|b| **b == b'\n').count() + 1)
        }
        Text::Own(_) => String::new(),
    };
    let mut what = object.head(src).unwrap_or_default().to_string();
    if let Some(name) = name(object, src) {
        what.push_str(&format!(" \"{name}\""));
    }
    let of = if list == what {
        String::new()
    } else {
        format!(" of {what}")
    };
    let shown: String = value.chars().take(40).collect();
    format!("{line}{list}{of} holds {shown} mm, beyond the {MAX_MM} mm a position or size is read up to")
}

/// The designator of a placed part, else the name written first in the list. A library part has a placeholder for a
/// designator (`U`, `REF**`), so its name counts.
fn name(object: &Node, src: &str) -> Option<String> {
    let reference = object
        .args()
        .iter()
        .find(|c| {
            let key = c.arg(src, 0);
            c.is(src, "property") && key.as_deref() == Some("Reference")
                || c.is(src, "fp_text") && key.as_deref() == Some("reference")
        })
        .and_then(|c| c.arg(src, 1))
        .filter(|r| r != "REF**");
    let first = object
        .args()
        .first()
        .filter(|a| matches!(a.kind, Kind::Str(_)))
        .and_then(|a| a.value(src));
    let (one, other) = if object.is(src, "symbol") {
        (first, reference)
    } else {
        (reference, first)
    };
    one.or(other)
        .map(|n| n.into_owned())
        .filter(|n| !n.is_empty())
}
