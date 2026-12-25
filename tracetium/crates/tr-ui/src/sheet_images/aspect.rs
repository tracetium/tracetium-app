//! Keep Aspect of a sheet's picture: the frame takes the proportions of the picture when the sheet is opened.
//!
//! Measured in the reference tool (one run each, with embedded pictures and ones loaded from their files): one side of the frame stays,
//! the other gets longer, the frame is never smaller than in the file; its lower left corner stays. A sheet saved
//! without an edit then holds the new corner, so here the frame of the opened sheet changes too and the next save
//! writes it; opening alone does not mark the sheet as changed. UNVERIFIED: a frame whose `Corner` is left of or below its `Location`.
use super::linked::{find, Source};
use std::collections::HashMap;
use std::io::{BufRead, Cursor, Seek};
use std::path::Path;
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::Coord;

/// A frame does not grow over this side (a hundred metres): what is behind it is a damaged file.
const MAX_SIDE_MIL: f64 = 4.0e6;

/// Read the sheet file `path`; the frames of its Keep Aspect pictures get the proportions of the pictures.
pub(crate) fn read_sheet(path: &Path) -> tr_io_refeda::Result<Sheet> {
    let mut sheet = tr_io_refeda::schdoc::read_schdoc(path)?;
    let keeps = |o: &SchObject| o.kind == SchKind::Image && o.props.flag("KeepAspect");
    if !sheet.objects.iter().any(keeps) {
        return Ok(sheet);
    }
    let bytes = std::fs::read(path).unwrap_or_default();
    let mut sizes: HashMap<String, Option<(u32, u32)>> = HashMap::new();
    for im in tr_io_refeda::storage::read_images_reported(&bytes).0 {
        let size = pixel_size(Cursor::new(im.picture()));
        sizes.insert(im.file_name.to_ascii_lowercase(), size);
    }
    for o in sheet.objects.iter_mut().filter(|o| keeps(o)) {
        let name = o.props.get("FileName").unwrap_or("");
        let size =
            sizes
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| match find(path, name) {
                    Source::File(f) => {
                        let file = std::fs::File::open(f).ok()?;
                        pixel_size(std::io::BufReader::new(file))
                    }
                    _ => None,
                });
        if let Some(size) = *size {
            grow(o, size);
        }
    }
    Ok(sheet)
}

/// Width and height of a picture in pixels, from its header.
fn pixel_size(picture: impl BufRead + Seek) -> Option<(u32, u32)> {
    let reader = image::ImageReader::new(picture)
        .with_guessed_format()
        .ok()?;
    let size = reader.into_dimensions().ok()?;
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// Lengthen one side of the frame of `o` so that it has the proportions of a picture of `w` x `h` pixels.
fn grow(o: &mut SchObject, (w, h): (u32, u32)) {
    let Some(c) = &mut o.corner else {
        return;
    };
    let (dx, dy) = (
        (i128::from(c.x) - i128::from(o.location.x)).abs(),
        (i128::from(c.y) - i128::from(o.location.y)).abs(),
    );
    let (w, h) = (i128::from(w), i128::from(h));
    if dx == 0 || dy == 0 || dx * h == dy * w {
        return;
    }
    // the nearest whole unit
    let scaled = |side: i128, to: i128, of: i128| (side * to + of / 2) / of;
    let (new_dx, new_dy) = if dx * h < dy * w {
        (scaled(dy, w, h), dy)
    } else {
        (dx, scaled(dx, h, w))
    };
    let max = tr_model::units::mil(MAX_SIDE_MIL);
    let (Ok(new_dx), Ok(new_dy)) = (Coord::try_from(new_dx), Coord::try_from(new_dy)) else {
        return;
    };
    if new_dx > max || new_dy > max {
        return;
    }
    // the lower left corner stays, whichever corner the record starts with
    let set = |a: &mut Coord, b: &mut Coord, side: Coord| {
        let (low, high) = if *a <= *b { (*a, b) } else { (*b, a) };
        *high = low.saturating_add(side);
    };
    set(&mut o.location.x, &mut c.x, new_dx);
    set(&mut o.location.y, &mut c.y, new_dy);
    // the next save writes the record from its properties, not as it was read
    o.raw = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::SchId;
    use tr_model::units::Point;

    fn grown(from: (f64, f64), to: (f64, f64), size: (u32, u32)) -> (Point, Point) {
        let mut o = SchObject::new(SchId(1), SchKind::Image);
        o.location = Point::mil(from.0, from.1);
        o.corner = Some(Point::mil(to.0, to.1));
        grow(&mut o, size);
        (o.location, o.corner.unwrap())
    }

    /// The four measured frames of a 300 x 200 picture.
    #[test]
    fn the_frame_grows_to_the_proportions_of_the_picture() {
        for ((w, h), want) in [
            ((900.0, 600.0), (900.0, 600.0)),
            ((600.0, 600.0), (900.0, 600.0)),
            ((900.0, 300.0), (900.0, 600.0)),
            ((600.0, 900.0), (1350.0, 900.0)),
        ] {
            let (low, high) = grown((100.0, 200.0), (100.0 + w, 200.0 + h), (300, 200));
            assert_eq!(low, Point::mil(100.0, 200.0));
            assert_eq!(high, Point::mil(100.0 + want.0, 200.0 + want.1));
        }
    }

    #[test]
    fn a_turned_frame_keeps_its_lower_left_corner_and_a_damaged_one_stays() {
        let turned = grown((700.0, 800.0), (100.0, 200.0), (300, 200));
        assert_eq!(
            turned,
            (Point::mil(1000.0, 800.0), Point::mil(100.0, 200.0))
        );
        let flat = grown((100.0, 200.0), (100.0, 900.0), (3, 2));
        assert_eq!(flat, (Point::mil(100.0, 200.0), Point::mil(100.0, 900.0)));
        let thin = grown((0.0, 0.0), (100.0, 100.0), (u32::MAX, 1));
        assert_eq!(thin, (Point::mil(0.0, 0.0), Point::mil(100.0, 100.0)));
        let mut far = SchObject::new(SchId(1), SchKind::Image);
        far.location = Point::new(Coord::MIN, Coord::MIN);
        far.corner = Some(Point::new(Coord::MAX, 0));
        grow(&mut far, (1, 1));
        assert_eq!(far.corner, Some(Point::new(Coord::MAX, 0)));
    }
}
