//! An ellipse of a sheet turned by 90 degrees: its two radii change places, and the saved sheet says so.

use tr_edit::rotate_object_quarters;
use tr_io_refeda::blank::blank_schdoc_bytes;
use tr_io_refeda::schdoc::{new, parse_file_header, read_schdoc_bytes, write_file_header};
use tr_model::sch::{SchKind, SchObject};
use tr_model::{mil, Point};

fn radii(o: &SchObject) -> (i64, i64) {
    (o.radius, o.radius2)
}

#[test]
fn a_quarter_turn_swaps_the_radii_of_an_ellipse() {
    let (long, short) = (mil(400.0), mil(250.0));
    for (turns, want) in [(1, (short, long)), (2, (long, short)), (3, (short, long))] {
        let mut o = new::ellipse(Point::ORIGIN, long, short);
        rotate_object_quarters(&mut o, Point::ORIGIN, turns);
        assert_eq!(radii(&o), want, "{turns}");
        o.kind = SchKind::EllipticalArc;
        rotate_object_quarters(&mut o, Point::ORIGIN, turns);
        rotate_object_quarters(&mut o, Point::ORIGIN, 4 - turns);
        assert_eq!(radii(&o), want, "{turns}");
    }
    // a circle that names one radius only stays one
    let mut o = new::ellipse(Point::ORIGIN, long, 0);
    rotate_object_quarters(&mut o, Point::ORIGIN, 1);
    assert_eq!(radii(&o), (long, 0));
}

#[test]
fn the_swapped_radii_are_saved() {
    let mut sheet = read_schdoc_bytes("a.SchDoc", &blank_schdoc_bytes().unwrap()).unwrap();
    // the short radius is no whole number of the file's 10 mil
    let mut o = new::ellipse(Point::mil(1000.0, 1000.0), mil(400.0), mil(255.0));
    rotate_object_quarters(&mut o, Point::mil(1000.0, 1000.0), 1);
    sheet.objects.push(o);
    let saved = parse_file_header("a.SchDoc", &write_file_header(&sheet)).unwrap();
    let mut ellipses = saved.objects.iter().filter(|o| o.kind == SchKind::Ellipse);
    assert_eq!(radii(ellipses.next().unwrap()), (mil(255.0), mil(400.0)));
}
