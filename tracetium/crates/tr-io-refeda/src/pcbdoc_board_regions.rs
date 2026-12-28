//! The `BoardRegions` stream of a PcbDoc: the areas that make up the shape of the board.
use super::*;

/// The outer ring of a `BoardRegions` record (the form of a region record: head, properties, `u32 n`, n points of two
/// f64). Holes behind it are not read (reported by the caller): RefEDA stores a cut-out in `Regions6`. `None` when the
/// ring does not fit the record, has fewer than 3 corners or encloses no area.
pub(super) fn board_region_ring(r: &[u8]) -> Option<Contour> {
    let count = |at: usize| -> Option<usize> {
        let b = r.get(at..at.checked_add(4)?)?;
        usize::try_from(u32::from_le_bytes(b.try_into().ok()?)).ok()
    };
    let at = count(18)?.checked_add(22)?;
    let size = count(at)?.checked_mul(16)?;
    let ring = r.get(at + 4..(at + 4).checked_add(size)?)?;
    let points: Option<Vec<Point>> = ring
        .chunks_exact(16)
        .map(|p| {
            Some(Point::new(
                refeda_f64(f64_at(p, 0))?,
                refeda_f64(f64_at(p, 8))?,
            ))
        })
        .collect();
    let ring = Contour::from_points(points?);
    (ring.len() >= 3 && ring.signed_area2() != 0).then_some(ring)
}

/// Does the box around all the outlines measure more than `limit` in x or y?
pub(super) fn wider_than(outlines: &[Contour], limit: Coord) -> bool {
    let points = || outlines.iter().flat_map(|c| &c.vertices).map(|v| v.p);
    let span = |of: fn(Point) -> Coord| {
        let (lo, hi) = (points().map(of).min(), points().map(of).max());
        hi.unwrap_or(0) - lo.unwrap_or(0)
    };
    span(|p| p.x).max(span(|p| p.y)) > limit
}
