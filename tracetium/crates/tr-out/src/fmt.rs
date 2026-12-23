//! Allocation-free number formatting into byte buffers.

use std::cell::Cell;

/// Largest magnitude the Gerber coordinate format `%FSLAX46Y46*%` holds: 4 integer + 6 decimal digits, in nm
/// (±9999.999999 mm).
pub const COORD_MAX: i64 = 9_999_999_999;

thread_local! {
    static CLAMPED: Cell<usize> = const { Cell::new(0) };
}

/// Append a Gerber coordinate (nm, format 4.6, leading zeros omitted). Values beyond [`COORD_MAX`] cannot be
/// written: they are clamped and counted (per thread; read with [`take_clamped`]) so the writer can report them.
#[inline]
pub fn push_coord(out: &mut Vec<u8>, v: i64) {
    let c = v.clamp(-COORD_MAX, COORD_MAX);
    if c != v {
        CLAMPED.with(|n| n.set(n.get() + 1));
    }
    push_i64(out, c);
}

/// Clamp a coordinate (nm) to ±[`COORD_MAX`], counting a clamp like [`push_coord`] does. Used by the Excellon
/// writer so drill and Gerber files agree on out-of-format coordinates (run 16).
#[inline]
pub fn clamp_coord(v: i64) -> i64 {
    let c = v.clamp(-COORD_MAX, COORD_MAX);
    if c != v {
        CLAMPED.with(|n| n.set(n.get() + 1));
    }
    c
}

/// Number of coordinates clamped by [`push_coord`] on this thread since the last call; resets the count.
pub fn take_clamped() -> usize {
    CLAMPED.with(|n| n.replace(0))
}

/// What the writers report for clamped coordinates (`OutFile::skipped`).
pub const CLAMPED_WHAT: &str =
    "coordinate outside the coordinate format (clamped to ±9999.999999 mm)";

/// Append a signed integer.
#[inline]
pub fn push_i64(out: &mut Vec<u8>, v: i64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    let neg = v < 0;
    let mut u = v.unsigned_abs();
    loop {
        i -= 1;
        buf[i] = b'0' + (u % 10) as u8;
        u /= 10;
        if u == 0 {
            break;
        }
    }
    if neg {
        out.push(b'-');
    }
    out.extend_from_slice(&buf[i..]);
}

/// Append nm as mm with a decimal point and up to 6 decimals, trailing zeros trimmed
/// (`1_500_000` → `1.5`, `0` → `0`, `-250` → `-0.00025`). Exact.
pub fn push_mm(out: &mut Vec<u8>, nm: i64) {
    if nm < 0 {
        out.push(b'-');
    }
    let u = nm.unsigned_abs();
    let int = u / 1_000_000;
    let mut frac = u % 1_000_000;
    push_i64(out, int as i64);
    if frac == 0 {
        return;
    }
    let mut digits = 6;
    while frac.is_multiple_of(10) {
        frac /= 10;
        digits -= 1;
    }
    out.push(b'.');
    let s = frac.to_string();
    for _ in s.len()..digits {
        out.push(b'0');
    }
    out.extend_from_slice(s.as_bytes());
}

/// Same as [`push_mm`] but always with exactly `dec` decimals (dec ≤ 6), rounding half away from zero.
pub fn push_mm_fixed(out: &mut Vec<u8>, nm: i64, dec: u32) {
    debug_assert!(dec <= 6);
    let step = 10i64.pow(6 - dec);
    let q = if nm >= 0 {
        (nm + step / 2) / step
    } else {
        -((-nm + step / 2) / step)
    };
    if q < 0 {
        out.push(b'-');
    }
    let u = q.unsigned_abs();
    let p = 10u64.pow(dec);
    push_i64(out, (u / p) as i64);
    if dec > 0 {
        out.push(b'.');
        let s = (u % p).to_string();
        for _ in s.len()..dec as usize {
            out.push(b'0');
        }
        out.extend_from_slice(s.as_bytes());
    }
}

#[cfg(test)]
mod t {
    use super::*;
    fn s(f: impl Fn(&mut Vec<u8>)) -> String {
        let mut v = Vec::new();
        f(&mut v);
        String::from_utf8(v).unwrap()
    }
    #[test]
    fn ints() {
        assert_eq!(s(|o| push_i64(o, 0)), "0");
        assert_eq!(s(|o| push_i64(o, -42)), "-42");
        assert_eq!(s(|o| push_i64(o, i64::MIN)), "-9223372036854775808");
    }
    #[test]
    fn mm() {
        assert_eq!(s(|o| push_mm(o, 1_500_000)), "1.5");
        assert_eq!(s(|o| push_mm(o, 0)), "0");
        assert_eq!(s(|o| push_mm(o, -250)), "-0.00025");
        assert_eq!(s(|o| push_mm(o, 12_000_001)), "12.000001");
        assert_eq!(s(|o| push_mm(o, 300_000)), "0.3");
    }
    #[test]
    fn mm_fixed() {
        assert_eq!(s(|o| push_mm_fixed(o, 1_500_000, 3)), "1.500");
        assert_eq!(s(|o| push_mm_fixed(o, 1_234_567, 4)), "1.2346");
        assert_eq!(s(|o| push_mm_fixed(o, -500, 3)), "-0.001");
        assert_eq!(s(|o| push_mm_fixed(o, 7, 0)), "0");
    }
}
