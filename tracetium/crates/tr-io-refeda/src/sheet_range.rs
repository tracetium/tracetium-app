//! Positions and sizes in the records of a sheet or a symbol. The readers refuse a file with one that no [`Coord`]
//! holds and name its record and key: read as something else, the object would be drawn and saved in a wrong place.
//! Of the harness objects, which are never edited, only the damaged ones are left out ([`left_out`]).
use crate::schdoc::{FRAC, UNIT};
use tr_model::sch::{Props, SchObject, Sheet};
use tr_model::units::Coord;

/// The keys whose numbers are positions or sizes, besides the points `X<n>` / `Y<n>`.
const LENGTHS: [&str; 14] = [
    "Location.X",
    "Location.Y",
    "Corner.X",
    "Corner.Y",
    "Radius",
    "SecondaryRadius",
    "PinLength",
    "XSize",
    "YSize",
    "Width",
    "Height",
    "SnapGridSize",
    "VisibleGridSize",
    "HotSpotGridSize",
];

/// The length under `key` and `key_Frac`; none when it is beyond the range of a [`Coord`]. A missing key and a text that
/// is no whole number count as 0.
pub(crate) fn length(p: &Props, key: &str) -> Option<Coord> {
    let part =
        |key: &str, step| Some(i128::from(whole(p.get(key).unwrap_or(""))?) * i128::from(step));
    let sum = part(key, UNIT)? + part(&format!("{key}_Frac"), FRAC)?;
    sum.try_into().ok()
}

/// The whole number `v`; none when it is too long for an `i64`.
fn whole(v: &str) -> Option<i64> {
    let v = v.trim();
    let digits = v.strip_prefix(['-', '+']).unwrap_or(v);
    let number = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    if number {
        v.parse().ok()
    } else {
        Some(0)
    }
}

/// `Err` = the first position or size of record `i` that is beyond the range.
pub(crate) fn check(i: usize, p: &Props) -> crate::Result<()> {
    match p.0.iter().find_map(|e| far(p, e)).or_else(|| far_corner(p)) {
        Some(k) => Err(crate::Error::Format(format!(
            "record {i}: {k} {} is out of range",
            p.get(k).unwrap_or("0").chars().take(24).collect::<String>()
        ))),
        None => Ok(()),
    }
}

/// The key of the length that the entry `k` = `v` of `p` belongs to, when it is beyond the range. Both parts of a length
/// are looked up only for a large number: two that take half of the range at most fit together.
fn far<'a>(p: &Props, (k, v): &'a (String, String)) -> Option<&'a str> {
    let at = k.len().saturating_sub("_Frac".len());
    let (key, step) = match (k.get(..at), k.get(at..)) {
        (Some(base), Some(end)) if end.eq_ignore_ascii_case("_Frac") => (base, FRAC),
        _ => (k.as_str(), UNIT),
    };
    let small = |n: i64| n.unsigned_abs() <= (Coord::MAX / 2 / step).unsigned_abs();
    (is_length(key) && !whole(v).is_some_and(small) && length(p, key).is_none()).then_some(key)
}

/// The size of a sheet symbol whose opposite corner is beyond the range: the reader takes it from place and size.
fn far_corner(p: &Props) -> Option<&'static str> {
    let fits = |at: &str, size: &str, sign: i128| {
        let (Some(at), Some(size)) = (length(p, at), length(p, size)) else {
            return false;
        };
        Coord::try_from(i128::from(at) + sign * i128::from(size)).is_ok()
    };
    let sides = [("Location.X", "XSize", 1), ("Location.Y", "YSize", -1)];
    let side = sides.into_iter().find(|(at, k, sign)| !fits(at, k, *sign));
    side.map(|(_, k, _)| k)
}

fn is_length(key: &str) -> bool {
    let point = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    key.strip_prefix(['X', 'x', 'Y', 'y']).is_some_and(point)
        || LENGTHS.iter().any(|k| k.eq_ignore_ascii_case(key))
}

/// Marks the objects of the second list that hold a length beyond the range as deleted, and those they own: they keep
/// their place in the list, which the owner indexes count, and nothing draws or connects them. The file keeps its
/// records: a save copies that stream.
pub(crate) fn leave_out(list: &mut [SchObject]) {
    for (i, o) in list.iter_mut().enumerate() {
        o.deleted = check(i, &o.props).is_err();
    }
    for i in 0..list.len() {
        let owner = list[i].owner.and_then(|w| list.get(w.0 as usize));
        if owner.is_some_and(|w| w.deleted) {
            list[i].deleted = true;
        }
    }
}

/// What a reader left out of the harness objects of a sheet, one text for each object (for Messages).
pub fn left_out(sheet: &Sheet) -> Vec<String> {
    let gone = sheet
        .additional
        .iter()
        .enumerate()
        .filter(|(_, o)| o.deleted);
    gone.map(|(i, o)| match check(i, &o.props) {
        Err(crate::Error::Format(why)) => format!("harness object left out: {why}"),
        _ => format!("harness object left out: record {i} belongs to one that is"),
    })
    .collect()
}
