//! Positions and sizes in the records of a sheet or a symbol. The readers refuse a file with one that no [`Coord`]
//! holds and name its record and key: read as something else, the object would be drawn and saved in a wrong place.
use crate::schdoc::{FRAC, UNIT};
use tr_model::sch::Props;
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
    let frac = whole(p, &format!("{key}_Frac"))?.checked_mul(FRAC)?;
    whole(p, key)?.checked_mul(UNIT)?.checked_add(frac)
}

/// The whole number under `key`; none when it is too long for an `i64`.
fn whole(p: &Props, key: &str) -> Option<i64> {
    let v = p.get(key).unwrap_or("").trim();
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
    let base = |k: &str| match k.len().checked_sub("_Frac".len()) {
        Some(at) if k.is_char_boundary(at) && k[at..].eq_ignore_ascii_case("_Frac") => at,
        _ => k.len(),
    };
    let keys = p.0.iter().map(|(k, _)| &k[..base(k)]);
    let far = |k: &&str| is_length(k) && length(p, k).is_none();
    // a sheet symbol stores its size; the reader takes the opposite corner from it
    let corner = |at: &str, size: &str, sign: Coord| {
        length(p, size)?
            .checked_mul(sign)?
            .checked_add(length(p, at)?)
    };
    let key = keys.into_iter().find(far).or_else(|| {
        let sides = [("Location.X", "XSize", 1), ("Location.Y", "YSize", -1)];
        let side = sides
            .into_iter()
            .find(|(at, k, s)| corner(at, k, *s).is_none());
        side.map(|(_, k, _)| k)
    });
    match key {
        Some(k) => Err(crate::Error::Format(format!(
            "record {i}: {k} {} is out of range",
            p.get(k).unwrap_or("0").chars().take(24).collect::<String>()
        ))),
        None => Ok(()),
    }
}

fn is_length(key: &str) -> bool {
    let point = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    key.strip_prefix(['X', 'x', 'Y', 'y']).is_some_and(point)
        || LENGTHS.iter().any(|k| k.eq_ignore_ascii_case(key))
}
