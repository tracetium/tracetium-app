//! Sheet objects placed in millimetres still meet after save → open. The SchDoc stores every coordinate and every
//! length on its own 1e-4 mil grid (254 units), so a connection point the program works out from TWO stored numbers
//! (pin place + pin length, port place + width, symbol corner + size) can land one step beside a wire end that is ONE
//! stored number. Points connect only when they are equal, so one step is an open connection.
//!
//! BROKEN and not covered here: a pin whose end lies left of or below the sheet corner (negative coordinates) and an
//! entry on the right or bottom edge of a symbol whose corner was set in millimetres on its own can miss by one step.
use tr_io_refeda::blank::blank_schdoc_bytes;
use tr_io_refeda::schdoc::{new, read_schdoc_bytes, write_schdoc};
use tr_model::sch::{SchId, SchObject, Sheet};
use tr_model::units::{mil, mm, Coord, Point};

/// The places tried: every 0.05 mm of 10 mm, from 20 mm on.
fn places() -> impl Iterator<Item = Coord> {
    (0..200).map(move |i| mm(20.0) + i * mm(0.05))
}

/// Save the objects as a new sheet with the program's writer and read the file back: the objects in the same order.
fn save_and_open(tag: &str, objects: Vec<SchObject>) -> Vec<SchObject> {
    let blank = blank_schdoc_bytes().unwrap();
    let mut sheet: Sheet = read_schdoc_bytes("Sheet1.SchDoc", &blank).unwrap();
    let kept = sheet.objects.len();
    sheet.objects.extend(objects);
    let path = std::env::temp_dir().join(format!("tr_mm_{tag}_{}.SchDoc", std::process::id()));
    write_schdoc(&sheet, Some(&blank), &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    read_schdoc_bytes("Sheet1.SchDoc", &bytes)
        .unwrap()
        .objects
        .split_off(kept)
}

/// The object moved to `at` with its typed fields, as an edit leaves it: the millimetre place is not rounded.
fn placed(mut o: SchObject, at: Point) -> SchObject {
    let by = at - o.location;
    o.corner = o.corner.map(|c| c + by);
    o.location = at;
    o.touch();
    o
}

/// A wire that starts at `at`, moved there the same way.
fn wire(at: Point) -> SchObject {
    let mut w = new::wire(&[Point::ORIGIN, Point::mil(100.0, 100.0)]);
    w.points = vec![at, Point::new(at.x + mm(5.0), at.y + mm(5.0))];
    w.touch();
    w
}

/// Pins of several lengths, made by the program and moved to every place in all four directions, each
/// with a wire on its end: (how many miss the wire after save → open, how many there are, the first that misses).
fn missed_pins(tag: &str) -> (usize, usize, String) {
    let mut objects = Vec::new();
    for at in places() {
        for length in [mil(100.0), mil(12.3456), mm(2.0), mm(2.5), mm(5.0)] {
            for orientation in 0..4 {
                let made = new::pin(Point::ORIGIN, "A", "1", length, orientation);
                let p = placed(made, Point::new(at, at + mm(20.0)));
                let end = p.pin_end();
                objects.extend([p, wire(end)]);
            }
        }
    }
    let back = save_and_open(tag, objects.clone());
    assert_eq!(back.len(), objects.len());
    let misses: Vec<String> = back
        .chunks_exact(2)
        .filter(|t| t[0].pin_end() != t[1].points[0])
        .map(|t| format!("{:?}, wire {:?}", t[0].pin_end(), t[1].points[0]))
        .collect();
    let text = misses.first().cloned().unwrap_or_default();
    (misses.len(), back.len() / 2, text)
}

#[test]
fn a_pin_placed_in_mm_still_meets_the_wire_on_its_end() {
    let (missed, all, first) = missed_pins("pin");
    assert_eq!(missed, 0, "of {all}: pin end {first}");
}

#[test]
fn both_ends_of_a_port_placed_in_mm_still_meet_their_wires() {
    let mut objects = Vec::new();
    for at in places() {
        let made = new::port_typed(Point::ORIGIN, "P", 0, Some(mm(12.3)));
        let p = placed(made, Point::new(at, at));
        let [a, b] = tr_conn::port_points(&p);
        objects.extend([p, wire(a), wire(b)]);
    }
    let back = save_and_open("port", objects);
    let missed = back
        .chunks_exact(3)
        .filter(|t| tr_conn::port_points(&t[0]) != [t[1].points[0], t[2].points[0]])
        .count();
    assert_eq!(missed, 0, "of {}", back.len() / 3);
}

/// Symbols 30 mm × 20 mm with one entry on every side and a wire on each entry: how many wires miss.
fn missed_entries(tag: &str) -> (usize, usize) {
    let blank = blank_schdoc_bytes().unwrap();
    let mut sheet = read_schdoc_bytes("Sheet1.SchDoc", &blank).unwrap();
    let mut pairs = Vec::new();
    for at in places() {
        let made = new::sheet_symbol(Point::ORIGIN, mm(30.0), mm(20.0), "S", "S.SchDoc").remove(0);
        let mut symbol = placed(made, Point::new(at, at + mm(50.0)));
        let id = SchId(sheet.objects.len() as u32);
        symbol.id = id;
        sheet.objects.push(symbol);
        for side in 0..4 {
            let mut e = new::sheet_entry(id, side, mm(7.5), "E", 0);
            e.id = SchId(sheet.objects.len() as u32);
            let place = tr_conn::sheet_entry_point(&sheet, &e).unwrap();
            pairs.push(sheet.objects.len());
            sheet.objects.push(e);
            sheet.objects.push(wire(place));
        }
    }
    let path = std::env::temp_dir().join(format!("tr_mm_{tag}_{}.SchDoc", std::process::id()));
    write_schdoc(&sheet, Some(&blank), &path).unwrap();
    let back = read_schdoc_bytes("Sheet1.SchDoc", &std::fs::read(&path).unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    let missed = pairs
        .iter()
        .filter(|i| {
            let place = tr_conn::sheet_entry_point(&back, &back.objects[**i]);
            place != Some(back.objects[**i + 1].points[0])
        })
        .count();
    (missed, pairs.len())
}

#[test]
fn sheet_entries_of_a_symbol_placed_in_mm_still_meet_their_wires() {
    let (missed, all) = missed_entries("entry");
    assert_eq!(missed, 0, "of {all}");
}
