//! Copper, holes and placement of ONE set count from one origin, also on a board whose origin is not 0/0: every part
//! of the pick-and-place file lies in the middle of its pads, every hole on its land – read back from the files.

use std::collections::BTreeMap;

use tr_io_gerber::{read_excellon, read_gerber, DrillHit, GShape};
use tr_model::{mm, Board, Hole, HoleKind, Layer, PadShape, Point, Rect, Side};
use tr_out::OutFile;

/// R1 on top, C1 on the bottom (turned by 90°), J1 with a round hole and a slot, one via.
fn board(origin: Point) -> Board {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(5.0, 5.0), Point::mm(45.0, 35.0)));
    let n = b.net("N1");
    for (des, at, turn, side, layer) in [
        ("R1", (12.0, 14.0), 0.0, Side::Top, 0),
        ("C1", (30.0, 25.0), 90.0, Side::Bottom, 1),
    ] {
        let c = b.add_component(des, "R0805", Point::mm(at.0, at.1), turn, side);
        for (pin, d) in [("1", -1.0), ("2", 1.0)] {
            let (dx, dy) = if turn == 0.0 { (d, 0.0) } else { (0.0, d) };
            b.add_smd_pad(
                Some(c),
                pin,
                Point::mm(at.0 + dx, at.1 + dy),
                Layer::Copper(layer),
                PadShape::rect(mm(1.0), mm(1.2)),
                Some(n),
            );
        }
    }
    let j = b.add_component("J1", "HDR2", Point::mm(20.0, 10.0), 0.0, Side::Top);
    let round = Hole::round(mm(1.0), true);
    let mut slot = Hole::round(mm(0.8), true);
    slot.kind = HoleKind::Slot {
        length: mm(1.6),
        rotation: 0.0,
    };
    for (pin, x, hole) in [("1", 18.0, round), ("2", 22.0, slot)] {
        let land = PadShape::round(mm(2.4));
        b.add_th_pad(Some(j), pin, Point::mm(x, 10.0), land, hole, Some(n));
    }
    b.add_via(Point::mm(35.0, 12.0), mm(0.6), mm(0.3), Some(n));
    b.origin(origin);
    b.build()
}

fn bytes<'a>(files: &'a [OutFile], name: &str) -> &'a [u8] {
    let f = files.iter().find(|f| f.name == name);
    &f.unwrap_or_else(|| panic!("{name} not written")).bytes
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < mm(0.001) && (a.y - b.y).abs() < mm(0.001)
}

fn middle(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

/// Everything in the set that does not agree with its copper.
fn check(files: &[OutFile], gerber: &str, placement: &str) -> Vec<String> {
    let mut bad = Vec::new();
    let mut lands = Vec::new();
    let mut pads: BTreeMap<String, Vec<Point>> = BTreeMap::new();
    for layer in ["copper_l1.gbr", "copper_l2.gbr"] {
        let img = read_gerber(bytes(files, &format!("{gerber}{layer}")), mm(0.001));
        for o in &img.objects {
            if let GShape::Flash { at, .. } = o.shape {
                lands.push(at);
                if let Some((des, _)) = &o.pad {
                    pads.entry(des.clone()).or_default().push(at);
                }
            }
        }
    }
    let drill = read_excellon(bytes(files, &format!("{gerber}drill_pth.drl")));
    assert_eq!(drill.hits.len(), 3);
    for h in &drill.hits {
        let at = match h {
            DrillHit::Drill { at, .. } => *at,
            DrillHit::Slot { a, b, .. } => middle(*a, *b),
        };
        if !lands.iter().any(|l| near(*l, at)) {
            bad.push(format!("hole {at:?} is on no land"));
        }
    }
    let csv = String::from_utf8(bytes(files, placement).to_vec()).unwrap();
    let mut parts = 0;
    for line in csv.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        let at = Point::mm(f[4].parse().unwrap(), f[5].parse().unwrap());
        let p = &pads[f[0]];
        let min = p
            .iter()
            .copied()
            .reduce(|a, b| Point::new(a.x.min(b.x), a.y.min(b.y)));
        let max = p
            .iter()
            .copied()
            .reduce(|a, b| Point::new(a.x.max(b.x), a.y.max(b.y)));
        let want = middle(min.unwrap(), max.unwrap());
        if !near(at, want) {
            bad.push(format!(
                "{} placed at {at:?}, its pads are around {want:?}",
                f[0]
            ));
        }
        parts += 1;
    }
    assert_eq!(parts, 3, "{csv}");
    bad
}

#[test]
fn copper_holes_and_placement_of_a_set_count_from_one_origin() {
    for origin in [Point::ORIGIN, Point::mm(25.4, -12.7)] {
        let b = board(origin);
        let pkg = tr_out::fab_package::build(
            &b,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        );
        let mut bad = check(&pkg.files, "gerber/", "assembly/pick_place.csv");
        let all = tr_out::output_package(&b, &Default::default(), &Default::default());
        bad.extend(check(&all, "", "pick_place.csv"));
        assert!(bad.is_empty(), "origin {origin:?}:\n{}", bad.join("\n"));
    }
}
