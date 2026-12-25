//! Parts of a board against the footprints of their libraries.
use tr_conn::footprint_update::{compare, update, FootprintPart};
use tr_conn::sync::{Footprint, FootprintSource};
use tr_model::units::mm;
use tr_model::{Board, BoardBuilder, ComponentId, Layer, Point, Side};

/// A library with one footprint LED: two pads `apart` mm from each other, a line on the overlay `line` mm up.
struct Lib(Footprint);

impl FootprintSource for Lib {
    fn find(&self, name: &str, _: &str) -> Result<Footprint, String> {
        match name {
            "LED" => Ok(self.0.clone()),
            _ => Err(format!("no footprint {name}")),
        }
    }
}

fn led(b: &mut BoardBuilder, designator: &str, apart: f64, line: f64) -> ComponentId {
    let c = b.add_component(designator, "LED", Point::ORIGIN, 0.0, Side::Top);
    for (name, x) in [("1", -apart / 2.0), ("2", apart / 2.0)] {
        let at = Point::new(mm(x), 0);
        let shape = tr_model::pcb::PadShape::Simple {
            kind: tr_model::pcb::PadShapeKind::Rect,
            size_x: mm(1.0),
            size_y: mm(0.6),
            offset: Point::ORIGIN,
        };
        b.add_smd_pad(Some(c), name, at, Layer::Copper(0), shape, None);
    }
    let up = |x: f64| Point::new(mm(x), mm(line));
    let t = b.add_track(Layer::Overlay(Side::Top), up(-1.0), up(1.0), mm(0.15), None);
    b.track_mut(t).unwrap().component = Some(c);
    c
}

fn lib(apart: f64, line: f64) -> Lib {
    let mut b = BoardBuilder::new(2, mm(1.6));
    let c = led(&mut b, "", apart, line);
    Lib(Footprint::from_board(&b.build(), c).unwrap())
}

/// D1 turned by 37°, D2 on the bottom side; pad 1 of both on the net A. J1 has a footprint no library knows.
fn board() -> Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    let net = b.net("A");
    let d1 = led(&mut b, "D1", 3.0, 1.5);
    b.translate(d1, Point::new(mm(10.0), mm(20.0)));
    b.rotate_component(d1, Point::new(mm(10.0), mm(20.0)), 37.0);
    let d2 = led(&mut b, "D2", 3.0, 1.5);
    b.translate(d2, Point::new(mm(30.0), mm(20.0)));
    b.flip_component(d2, mm(30.0));
    b.add_component("J1", "XT30", Point::ORIGIN, 0.0, Side::Top);
    let first: Vec<_> = b
        .board()
        .pads()
        .iter()
        .filter(|p| p.name == "1")
        .map(|p| p.id)
        .collect();
    for p in first {
        b.pad_mut(p).unwrap().net = Some(net);
    }
    b.build()
}

#[test]
fn parts_as_in_the_library_are_not_listed_however_they_are_turned() {
    let c = compare(&board(), &lib(3.0, 1.5));
    assert_eq!((c.same, c.outdated.len()), (2, 0), "{c:?}");
    let (why, parts) = c.missing.iter().next().unwrap();
    assert_eq!(
        (why.as_str(), parts.as_slice()),
        ("no footprint XT30", &["J1".to_string()][..])
    );
}

#[test]
fn a_changed_footprint_comes_to_the_board_where_the_part_is() {
    let before = board();
    let new = lib(3.0, 1.8);
    let c = compare(&before, &new);
    let names: Vec<_> = c.outdated.iter().map(|o| o.designator.as_str()).collect();
    assert_eq!(names, ["D1", "D2"]);
    assert!(c
        .outdated
        .iter()
        .all(|o| o.differences == [FootprintPart::Drawing] && o.blocked.is_none()));
    // one of them
    let mut b = BoardBuilder::from_board(before.clone());
    let ids = update(&mut b, &[c.outdated[1].component], &new);
    let after = b.build();
    let d2 = after.component(ids[0]).unwrap();
    assert_eq!((d2.designator.as_str(), d2.side), ("D2", Side::Bottom));
    assert_eq!(d2.position, Point::new(mm(30.0), mm(20.0)));
    let nets: Vec<_> = after.pads_of(d2.id).map(|p| p.net.is_some()).collect();
    assert_eq!(nets.iter().filter(|n| **n).count(), 1);
    let left = compare(&after, &new);
    assert_eq!(left.outdated.len(), 1);
    assert_eq!(left.outdated[0].designator, "D1");
}

#[test]
fn a_footprint_without_a_connected_pad_is_not_exchanged() {
    let mut new = lib(3.2, 1.5);
    new.0.parts.pads.retain(|p| p.name != "1");
    let c = compare(&board(), &new);
    assert_eq!(c.outdated[0].differences, [FootprintPart::Pads]);
    let why = c.outdated[0].blocked.as_deref().unwrap();
    assert!(why.contains("no pad 1, which has a net"), "{why}");
}
