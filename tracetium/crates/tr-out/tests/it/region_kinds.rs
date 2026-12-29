//! Q-520: of the five region kinds of a board file (`KIND` 0 to 4) RefEDA puts only the solid one (0) into the copper
//! files, with its hole empty; a board cut-out is in the outline only, a named region (2) and a cavity (4) are nowhere
//! (measured). The kind 2 was read as copper. The kinds are set in the bytes of the file, not by the writer.
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_model::layer::Side;
use tr_model::{Board, BoardBuilder, Contour, Layer, Point, Rect, RegionKind, Shape};

/// Left edge of the square with `KIND=k`, in mil: no other object of the sample has these coordinates.
fn left(k: usize) -> i64 {
    135 + 200 * k as i64
}

fn square(x: i64, y: i64, side: i64) -> Contour {
    let at = |x: i64, y: i64| Point::mil(x as f64, y as f64);
    Contour::rect(Rect::new(at(x, y), at(x + side, y + side)))
}

/// The hole begins this far from the edge of its square, in mil.
const HOLE: i64 = 40;

/// The sample board with five squares of 160 mil on the top layer, `KIND` 0 to 4 from the left, each with a hole of 80 mil.
fn board() -> Board {
    let dir = std::env::temp_dir().join(format!("tr_out_region_kinds_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let sample = std::fs::read(&path).unwrap();
    let mut b = BoardBuilder::from_board(read_pcbdoc_bytes("t", &sample).unwrap().0);
    for k in 0..5 {
        let mut s = Shape::new(square(left(k), 135, 160));
        s.holes = vec![square(left(k) + HOLE, 135 + HOLE, 80)];
        b.add_region(Layer::Copper(0), s, RegionKind::Copper, None);
    }
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &sample, &path).unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    // the records of the squares: on the top layer, in both region streams
    let head = b"V7_LAYER=TOP|NAME= |KIND=0|";
    let at: Vec<usize> = (0..bytes.len() - head.len())
        .filter(|&i| bytes[i..].starts_with(head))
        .collect();
    assert_eq!(at.len(), 10);
    for (n, i) in at.into_iter().enumerate() {
        bytes[i + head.len() - 2] = b'0' + (n % 5) as u8;
    }
    read_pcbdoc_bytes("t", &bytes).unwrap().0
}

/// `x` mil in millimetres, with the digits it needs (at most four).
fn in_mm(x: i64) -> String {
    format!("{}", (x * 254) as f64 / 10_000.0)
}

/// Which squares have a corner (`outer`) or the corner of the hole in `text`; `coord` writes one x coordinate.
fn found(text: &str, coord: impl Fn(i64) -> String) -> [(bool, bool); 5] {
    let has = |x: i64| text.contains(&coord(x));
    std::array::from_fn(|k| (has(left(k)), has(left(k) + HOLE)))
}

/// Is there copper of a region statement (G36) at a point (in mil)? Straight edges only; the last contour round the
/// point counts, a clear one takes the copper away.
fn region_at(gerber: &str, (px, py): (i64, i64)) -> bool {
    let (px, py) = (px * 25_400, py * 25_400);
    let (mut dark, mut copper, mut inside, mut open) = (true, false, false, false);
    let mut last = (0i64, 0i64);
    for l in gerber.lines() {
        match l {
            "%LPD*%" => dark = true,
            "%LPC*%" => dark = false,
            "G36*" => (open, inside) = (true, false),
            "G37*" => {
                open = false;
                copper = if inside { dark } else { copper };
            }
            _ => {}
        }
        let Some((x, y)) = l.strip_prefix('X').and_then(|r| r.split_once('Y')) else {
            continue;
        };
        let y = y.split('D').next().unwrap();
        let at: (i64, i64) = (x.parse().unwrap(), y.parse().unwrap());
        // the ray to the right crosses this edge
        if open && l.ends_with("D01*") && (last.1 > py) != (at.1 > py) {
            let along = (at.0 - last.0) as f64 * (py - last.1) as f64 / (at.1 - last.1) as f64;
            inside ^= last.0 as f64 + along > px as f64;
        }
        last = at;
    }
    copper
}

const ONLY_SOLID: [(bool, bool); 5] = [
    (true, true),
    (false, false),
    (false, false),
    (false, false),
    (false, false),
];
const NOWHERE: [(bool, bool); 5] = [(false, false); 5];

#[test]
fn only_a_solid_region_is_copper_in_the_fabrication_files() {
    let b = board();
    let kinds: Vec<_> = b.regions().iter().map(|r| r.kind).collect();
    let want = [
        RegionKind::Copper,
        RegionKind::PolygonCutout,
        RegionKind::Named,
        RegionKind::BoardCutout,
        RegionKind::Cavity,
    ];
    assert_eq!(kinds, want);

    let gerber = |x: i64| format!("X{}Y", x * 25_400);
    for f in tr_out::fabrication_set(&b, &Default::default()) {
        let t = String::from_utf8_lossy(&f.bytes);
        let got = found(&t, gerber);
        if t.contains("FileFunction,Copper,L1,") {
            assert_eq!(got, ONLY_SOLID, "{}: {t}", f.name);
            for k in 0..5 {
                let x = left(k);
                let (ring, hole) = (region_at(&t, (x + 20, 215)), region_at(&t, (x + 80, 215)));
                assert_eq!((ring, hole), (k == 0, false), "KIND={k}: {t}");
            }
        } else if t.contains("FileFunction,Profile") {
            assert!(got[3].0, "the board cut-out: {t}");
            assert_eq!([got[0], got[1], got[2], got[4]], [(false, false); 4], "{t}");
        } else {
            assert_eq!(got, NOWHERE, "{}", f.name);
        }
    }

    let odb = tr_out::odbpp::odbpp(&b, &Default::default());
    let mut copper = 0;
    for (name, bytes) in &odb.files {
        if !name.ends_with("/features") {
            continue;
        }
        let t = String::from_utf8_lossy(bytes);
        let got = found(&t, |x| format!(" {} ", in_mm(x)));
        if name.ends_with("/layers/rout/features") {
            // `L x y x y …`: only the x of the start, a y can be the same number
            let starts = t
                .lines()
                .filter_map(|l| l.strip_prefix("L ")?.split(' ').next());
            let xs: String = starts.map(|x| format!(" {x} \n")).collect();
            let got = found(&xs, |x| format!(" {} ", in_mm(x)));
            let want = std::array::from_fn(|k| (k == 3, false));
            assert_eq!(got, want, "only the board cut-out is routed: {t}");
            continue;
        }
        if got != NOWHERE {
            assert_eq!(got, ONLY_SOLID, "{name}: {t}");
            assert!(t
                .lines()
                .any(|l| l.starts_with("OB") && l.trim_end().ends_with(" H")));
            copper += 1;
        }
    }
    assert_eq!(copper, 1, "the top layer only");

    let ipc = tr_out::ipc2581::ipc2581_file(&b, &Default::default(), &Default::default());
    let ipc = String::from_utf8_lossy(&ipc.bytes);
    let x = |x: i64| format!("x=\"{}\"", in_mm(x));
    // the board cut-out is in the profile
    let mut want = ONLY_SOLID;
    want[3] = found(&ipc, x)[3];
    assert!(want[3].0);
    assert_eq!(found(&ipc, x), want);
}

/// Measured: a named region is on no Gerber layer and cuts no plane, where a solid one is drawn or cuts (Q-520).
#[test]
fn a_named_region_is_on_no_layer() {
    use tr_model::{CopperKind, StackEntry, Stackup};
    let files = |layer: Layer, kind: RegionKind| {
        let thickness = tr_model::units::mm(1.6);
        let mut b = Board::builder(4, thickness);
        b.outline_rect(Rect::new(Point::ORIGIN, Point::mil(1000.0, 1000.0)));
        b.net("GND");
        let mut stack = Stackup::simple(4, thickness);
        for e in &mut stack.entries {
            if let StackEntry::Copper {
                index: 1,
                kind,
                plane_net,
                ..
            } = e
            {
                (*kind, *plane_net) = (CopperKind::Plane, Some("GND".into()));
            }
        }
        b.stackup(stack);
        b.add_region(layer, Shape::new(square(135, 135, 160)), kind, None);
        let b = b.build();
        let mut files = tr_out::fabrication_set(&b, &Default::default());
        files.push(tr_out::ipc2581::ipc2581_file(
            &b,
            &Default::default(),
            &Default::default(),
        ));
        let mut files: Vec<_> = files.into_iter().map(|f| (f.name, f.bytes)).collect();
        files.extend(tr_out::odbpp::odbpp(&b, &Default::default()).files);
        files
    };
    for layer in [
        Layer::Copper(0),
        Layer::Copper(1),
        Layer::Overlay(Side::Top),
        Layer::SolderMask(Side::Top),
        Layer::Paste(Side::Bottom),
    ] {
        let none = files(layer, RegionKind::Cavity);
        assert!(files(layer, RegionKind::Named) == none, "{layer:?}: named");
        assert!(files(layer, RegionKind::Copper) != none, "{layer:?}: solid");
    }
}
