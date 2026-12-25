//! The part name and the rotation of the ODB++ `CMP` records as measured in RefEDA 26: a component without a comment is
//! `empty_part_name`; clockwise 360° − angle on the top side, 180° + angle on the bottom side.
//! A part a variant leaves out is marked.
use tr_model::{units::mm, Board, Hole, Layer, PadShape, Point, Rect, Side};
use tr_out::odbpp::{odbpp, OdbOptions};

#[test]
fn a_component_without_a_comment_has_the_name_of_the_reference() {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(100.0, 60.0)));
    // designator, comment, side, rotation, expected part name and rotation
    let parts = [
        ("T1", "", Side::Top, 30.0, "empty_part_name", "330"),
        ("T2", "10k 1%", Side::Top, 45.0, "10k_1%", "315"),
        ("B1", "", Side::Bottom, 30.0, "empty_part_name", "210"),
        ("B2", "4u7", Side::Bottom, 45.0, "4u7", "225"),
        ("B3", "4u7", Side::Bottom, 180.0, "4u7", "0"),
    ];
    for (k, (name, comment, side, angle, ..)) in parts.into_iter().enumerate() {
        let at = Point::mm(10.0 + 15.0 * k as f64, 30.0);
        let c = b.add_component(name, "FP", at, angle, side);
        b.component_mut(c).unwrap().comment = comment.into();
        let layer = Layer::Copper(if side == Side::Top { 0 } else { 1 });
        b.add_smd_pad(
            Some(c),
            "1",
            at,
            layer,
            PadShape::rect(mm(1.0), mm(0.5)),
            None,
        );
    }
    let job = odbpp(&b.build(), &OdbOptions::default());
    let mut found = Vec::new();
    for (path, bytes) in &job.files {
        if path.ends_with("/components") {
            for l in String::from_utf8_lossy(bytes).lines() {
                if let Some(cmp) = l.strip_prefix("CMP ") {
                    // package, x, y, rotation, mirror, designator, part name;attributes
                    let f: Vec<_> = cmp.split(' ').collect();
                    let part = f[6].split(';').next().unwrap();
                    found.push((f[5].to_string(), part.to_string(), f[3].to_string()));
                }
            }
        }
    }
    found.sort();
    let mut want: Vec<_> = (parts.iter())
        .map(|p| (p.0.to_string(), p.4.to_string(), p.5.to_string()))
        .collect();
    want.sort();
    assert_eq!(found, want);
}

/// A part the variant does not fit stays in `components` and gets `.no_pop` and `.comp_ignore`, on both sides; nothing
/// else in the job changes on a board without paste.
#[test]
fn a_part_that_is_not_fitted_is_marked() {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(60.0, 60.0)));
    for (name, x, side) in [
        ("S1", 10.0, Side::Top),
        ("S2", 20.0, Side::Top),
        ("B1", 30.0, Side::Bottom),
        ("B2", 40.0, Side::Bottom),
    ] {
        let at = Point::mm(x, 30.0);
        let c = b.add_component(name, "FP", at, 0.0, side);
        b.component_mut(c).unwrap().comment = format!("COM{name}");
        let shape = PadShape::rect(mm(1.0), mm(0.5));
        b.add_th_pad(Some(c), "1", at, shape, Hole::round(mm(0.3), true), None);
    }
    let board = b.build();
    let base = odbpp(&board, &OdbOptions::default());
    let mut opts = OdbOptions::default();
    opts.variant.not_fitted = ["S1", "B1"].map(String::from).into();
    let job = odbpp(&board, &opts);

    let mut marked = Vec::new();
    for ((path, new), (old_path, old)) in job.files.iter().zip(&base.files) {
        assert_eq!(path, old_path);
        if !path.ends_with("/components") {
            assert!(new == old, "{path}");
            continue;
        }
        let (new, old) = (String::from_utf8_lossy(new), String::from_utf8_lossy(old));
        assert!(new.contains("@2 .no_pop\n@3 .comp_ignore\n"));
        assert_eq!(new.lines().count(), old.lines().count());
        for (n, o) in new.lines().zip(old.lines()).filter(|(n, o)| n != o) {
            assert_eq!(n, o.replace(",5=0", ",2,3,5=0"));
            marked.push(n.split(' ').nth(6).unwrap().to_string());
        }
    }
    marked.sort();
    assert_eq!(marked, ["B1", "S1"]);
}
