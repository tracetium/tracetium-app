//! Exact numbers: the files hold decimal millimetres, the model 10 pm integers ([`tr_model::units::Coord`]).
//! No floating point on the way in or out, so a value read and written again is the same value.

use crate::range::MAX_COORD;
use tr_model::units::Coord;

/// Decimal places of a millimetre in internal units (1 mm = 10^8 units).
const PLACES: usize = 8;

/// Decimal millimetres as written in a file (`12.7`, `-0.254`, `5`, `.5`, `1e-3`) → internal units.
/// More than 8 decimals are rounded half away from zero. `None` when the text is not a number or
/// lies beyond [`MAX_COORD`] ([`crate::range`]).
pub fn mm_to_coord(text: &str) -> Option<Coord> {
    let t = text.trim();
    let (neg, body) = match t.as_bytes().first()? {
        b'-' => (true, &t[1..]),
        b'+' => (false, &t[1..]),
        _ => (false, t),
    };
    if body.contains(['e', 'E']) {
        // not written by the tool for coordinates; accept through f64
        let v: f64 = t.parse().ok()?;
        return v
            .is_finite()
            .then(|| tr_model::units::mm(v))
            .filter(in_range);
    }
    let (int, frac) = body.split_once('.').unwrap_or((body, ""));
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if !int.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut v: i128 = 0;
    for b in int.bytes() {
        v = v.checked_mul(10)?.checked_add((b - b'0') as i128)?;
    }
    let fb = frac.as_bytes();
    for i in 0..PLACES {
        v = v.checked_mul(10)? + fb.get(i).map_or(0, |b| (b - b'0') as i128);
    }
    if fb.get(PLACES).is_some_and(|b| *b >= b'5') {
        v += 1;
    }
    let v = if neg { -v } else { v };
    Coord::try_from(v).ok().filter(in_range)
}

fn in_range(c: &Coord) -> bool {
    (-MAX_COORD..=MAX_COORD).contains(c)
}

/// Internal units → decimal millimetres as the files spell them: no exponent, no trailing zeros, at most
/// `max_decimals` places (the value is rounded half away from zero to that many places first). `-0` is `0`.
pub fn coord_to_mm(c: Coord, max_decimals: usize) -> String {
    let places = max_decimals.min(PLACES);
    let step = 10i128.pow((PLACES - places) as u32);
    let v = c as i128;
    let q = (v.abs() + step / 2) / step; // in 10^-places mm
    let unit = 10i128.pow(places as u32);
    let (int, frac) = (q / unit, q % unit);
    let mut s = String::new();
    if v < 0 && q != 0 {
        s.push('-');
    }
    s.push_str(&int.to_string());
    if frac != 0 {
        let f = format!("{frac:0places$}");
        s.push('.');
        s.push_str(f.trim_end_matches('0'));
    }
    s
}

/// An angle or other plain decimal as `f64` (`None` when not a number).
pub fn decimal(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_exactly() {
        assert_eq!(mm_to_coord("0"), Some(0));
        assert_eq!(mm_to_coord("-0"), Some(0));
        assert_eq!(mm_to_coord("1"), Some(100_000_000));
        assert_eq!(mm_to_coord("1.27"), Some(127_000_000));
        assert_eq!(mm_to_coord("-0.254"), Some(-25_400_000));
        assert_eq!(mm_to_coord(".5"), Some(50_000_000));
        assert_eq!(mm_to_coord("5."), Some(500_000_000));
        assert_eq!(mm_to_coord("101.6"), Some(10_160_000_000));
        assert_eq!(mm_to_coord("0.000001"), Some(100)); // 1 nm
        assert_eq!(mm_to_coord("0.00000001"), Some(1));
        assert_eq!(mm_to_coord("0.000000005"), Some(1)); // rounded
        assert_eq!(mm_to_coord("0.000000004"), Some(0));
        assert_eq!(mm_to_coord("-0.000000005"), Some(-1));
        assert_eq!(mm_to_coord("1e-3"), Some(100_000));
        assert_eq!(mm_to_coord("0.30479999999999996"), Some(30_480_000));
        for bad in ["", "-", ".", "abc", "1.2.3", "1,5", "0x10", "--1", "1 2"] {
            assert_eq!(mm_to_coord(bad), None, "{bad}");
        }
        // far beyond any board, still no overflow panic
        assert_eq!(mm_to_coord("99999999999999999999999999"), None);
        assert_eq!(mm_to_coord("1000000"), Some(MAX_COORD));
        assert_eq!(mm_to_coord("-1000000"), Some(-MAX_COORD));
        for beyond in [
            "1000000.00000001",
            "-1000000.00000001",
            "92233720368",
            "1e7",
            "-1e300",
        ] {
            assert_eq!(mm_to_coord(beyond), None, "{beyond}");
        }
    }

    #[test]
    fn writes_as_the_files_do() {
        assert_eq!(coord_to_mm(0, 6), "0");
        assert_eq!(coord_to_mm(127_000_000, 6), "1.27");
        assert_eq!(coord_to_mm(-25_400_000, 6), "-0.254");
        assert_eq!(coord_to_mm(10_160_000_000, 4), "101.6");
        assert_eq!(coord_to_mm(100, 6), "0.000001");
        assert_eq!(coord_to_mm(49, 6), "0"); // below 1 nm
        assert_eq!(coord_to_mm(-49, 6), "0");
        assert_eq!(coord_to_mm(50, 6), "0.000001");
        assert_eq!(coord_to_mm(123_456_789, 4), "1.2346");
        assert_eq!(coord_to_mm(-999_999_999, 0), "-10");
        assert_eq!(coord_to_mm(1, 8), "0.00000001");
    }

    #[test]
    fn read_write_read_is_stable() {
        for t in ["12.7", "-3.81", "0.0001", "297", "63.5", "0.1524", "152.4"] {
            let c = mm_to_coord(t).unwrap();
            assert_eq!(coord_to_mm(c, 6), t);
            assert_eq!(mm_to_coord(&coord_to_mm(c, 6)), Some(c));
        }
    }
}
