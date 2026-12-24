//! A part that the assembly variant does not fit gets no solder paste and is absent from pick-and-place – in the
//! fabrication package and in the full output package, which both take the variant. Its copper and mask openings
//! stay (the bare board is the same for every variant).

use std::collections::BTreeSet;

use tr_io_gerber::{read_gerber, GShape, Image};
use tr_model::{mm, Board, Layer, PadShape, Point, Rect, Side};
use tr_out::assembly::Variant;
use tr_out::gerber::GerberOptions;
use tr_out::{FabOptions, OutFile};

/// R1 (fitted) pads at x 9 / 11 mm, R2 (not fitted) pads at x 19 / 21 mm, all at y 10 mm on the top side.
fn board() -> Board {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(30.0, 20.0)));
    let n = b.net("N1");
    for (des, x) in [("R1", 10.0), ("R2", 20.0)] {
        let c = b.add_component(des, "R0805", Point::mm(x, 10.0), 0.0, Side::Top);
        for (pin, dx) in [("1", -1.0), ("2", 1.0)] {
            b.add_smd_pad(
                Some(c),
                pin,
                Point::mm(x + dx, 10.0),
                Layer::Copper(0),
                PadShape::rect(mm(1.0), mm(1.2)),
                Some(n),
            );
        }
    }
    b.build()
}

fn variant() -> Variant {
    Variant {
        not_fitted: BTreeSet::from(["R2".to_string()]),
    }
}

fn flashes_at(img: &Image, x_mm: f64) -> usize {
    img.objects
        .iter()
        .filter(|o| match o.shape {
            GShape::Flash { at, .. } => {
                (at.x - mm(x_mm)).abs() < mm(0.01) && (at.y - mm(10.0)).abs() < mm(0.01)
            }
            _ => false,
        })
        .count()
}

fn file<'a>(files: &'a [OutFile], name: &str) -> &'a OutFile {
    files
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("{name} not written"))
}

fn check(files: &[OutFile], dir: &str) -> Vec<String> {
    let mut bad = Vec::new();
    let read = |n: &str| read_gerber(&file(files, &format!("{dir}{n}")).bytes, mm(0.001));
    let paste = read("paste_top.gbr");
    let copper = read("copper_l1.gbr");
    let mask = read("mask_top.gbr");
    for x in [9.0, 11.0] {
        if flashes_at(&paste, x) == 0 {
            bad.push(format!("{dir}: fitted R1 pad at x {x} has no paste"));
        }
    }
    for x in [19.0, 21.0] {
        if flashes_at(&paste, x) != 0 {
            bad.push(format!("{dir}: not fitted R2 pad at x {x} has paste"));
        }
        if flashes_at(&copper, x) == 0 || flashes_at(&mask, x) == 0 {
            bad.push(format!(
                "{dir}: R2 pad at x {x} lost its copper or mask opening"
            ));
        }
    }
    bad
}

fn pnp_designators(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .skip(1)
        .filter_map(|l| l.split(',').next().map(|s| s.trim_matches('"').to_string()))
        .collect()
}

#[test]
fn a_not_fitted_part_has_no_paste_and_no_placement_in_the_fabrication_package() {
    let bd = board();
    let pkg = tr_out::fab_package::build(
        &bd,
        &variant(),
        &GerberOptions::default(),
        &FabOptions::default(),
    );
    let mut bad = check(&pkg.files, "gerber/");
    let des = pnp_designators(&file(&pkg.files, "assembly/pick_place.csv").bytes);
    if des != ["R1"] {
        bad.push(format!("pick-and-place lists {des:?}, expected only R1"));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn a_not_fitted_part_has_no_paste_and_no_placement_in_the_output_package() {
    let bd = board();
    let files = tr_out::output_package(&bd, &variant(), &GerberOptions::default());
    let mut bad = check(&files, "");
    let des = pnp_designators(&file(&files, "pick_place.csv").bytes);
    if des != ["R1"] {
        bad.push(format!("pick-and-place lists {des:?}, expected only R1"));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
