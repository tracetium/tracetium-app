//! Paste of a part the assembly variant does not fit (Q-288): its pads, custom-pad paste regions and the free paste
//! primitives it owns (fills, regions, tracks) leave the paste file; a fitted part keeps them, every other file and
//! the default variant stay byte for byte as before.
use std::collections::BTreeSet;

use tr_model::units::mm;
use tr_model::{Board, Contour, Expansion, Layer, PadShape, Point, Rect, RegionKind, Shape, Side};
use tr_out::assembly::Variant;
use tr_out::gerber::GerberOptions;
use tr_out::{FabOptions, OutFile};

/// U1 around y 10 mm, U2 around y 30 mm; each with a plain SMD pad, a custom pad (anchor + linked copper region,
/// manual paste expansion), a footprint paste fill, a footprint paste region and a footprint paste track.
fn board() -> Board {
    board_with(Expansion::Manual(mm(-0.2)))
}

/// [`board`] with this paste value of the custom pads.
fn board_with(paste: Expansion) -> Board {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(40.0, 40.0)));
    for (des, y) in [("U1", 10.0), ("U2", 30.0)] {
        let c = b.add_component(des, "X", Point::mm(10.0, y), 0.0, Side::Top);
        b.add_smd_pad(
            Some(c),
            "1",
            Point::mm(5.0, y),
            Layer::Copper(0),
            PadShape::rect(mm(1.0), mm(1.2)),
            None,
        );
        let p = b.add_smd_pad(
            Some(c),
            "2",
            Point::mm(10.0, y),
            Layer::Copper(0),
            PadShape::round(mm(0.0254)),
            None,
        );
        let r = b.add_region(
            Layer::Copper(0),
            Shape::new(Contour::rect(Rect::new(
                Point::mm(9.0, y - 0.5),
                Point::mm(11.0, y + 0.5),
            ))),
            RegionKind::Copper,
            None,
        );
        let reg = b.region_mut(r).unwrap();
        reg.pad = Some(p);
        reg.component = Some(c);
        b.pad_mut(p).unwrap().paste_mask = paste;
        let f = b.add_fill(
            Layer::Paste(Side::Top),
            Point::mm(14.0, y - 0.5),
            Point::mm(16.0, y + 0.5),
            0.0,
            None,
        );
        b.fill_mut(f).unwrap().component = Some(c);
        let r = b.add_region(
            Layer::Paste(Side::Top),
            Shape::new(Contour::rect(Rect::new(
                Point::mm(19.0, y - 0.5),
                Point::mm(21.0, y + 0.5),
            ))),
            RegionKind::Copper,
            None,
        );
        b.region_mut(r).unwrap().component = Some(c);
        let t = b.add_track(
            Layer::Paste(Side::Top),
            Point::mm(24.0, y),
            Point::mm(26.0, y),
            mm(0.3),
            None,
        );
        b.track_mut(t).unwrap().component = Some(c);
    }
    b.build()
}

fn variant(not_fitted: &[&str]) -> Variant {
    Variant {
        not_fitted: not_fitted
            .iter()
            .map(|s| s.to_string())
            .collect::<BTreeSet<_>>(),
    }
}

fn set(board: &Board, v: &Variant) -> Vec<OutFile> {
    tr_out::fabrication_set_variant(board, v, &GerberOptions::default(), &FabOptions::default())
}

fn paste(files: &[OutFile]) -> String {
    let f = files
        .iter()
        .find(|f| f.name == "paste_top.gbr")
        .expect("paste_top.gbr written");
    String::from_utf8_lossy(&f.bytes).into_owned()
}

/// Every Y coordinate (mm) of the file's operation lines.
fn ys(gbr: &str) -> Vec<f64> {
    gbr.lines()
        .filter(|l| l.starts_with('X') || l.starts_with('Y'))
        .filter_map(|l| {
            let rest = &l[l.find('Y')? + 1..];
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != '-')?;
            rest[..end].parse::<f64>().ok().map(|v| v / 1e6)
        })
        .collect()
}

fn near(gbr: &str, y: f64) -> usize {
    ys(gbr).iter().filter(|&&v| (v - y).abs() <= 2.0).count()
}

#[test]
fn the_default_variant_and_unknown_designators_keep_the_set_byte_for_byte() {
    let bd = board();
    let base = tr_out::fabrication_set(&bd, &GerberOptions::default());
    for v in [variant(&[]), variant(&["R99"])] {
        let got = set(&bd, &v);
        assert_eq!(got.len(), base.len());
        for (a, b) in base.iter().zip(&got) {
            assert_eq!(a.name, b.name);
            assert!(a.bytes == b.bytes, "{} differs for {v:?}", a.name);
        }
    }
    let p = paste(&base);
    assert!(near(&p, 10.0) > 0 && near(&p, 30.0) > 0, "{p}");
}

#[test]
fn a_not_fitted_part_loses_all_its_paste_and_nothing_else() {
    let bd = board();
    let base = tr_out::fabrication_set(&bd, &GerberOptions::default());
    let got = set(&bd, &variant(&["U2"]));
    let p = paste(&got);
    assert_eq!(near(&p, 30.0), 0, "U2 paste left: {p}");
    assert_eq!(near(&p, 10.0), near(&paste(&base), 10.0), "U1 paste: {p}");
    // U1 keeps its pad flash, the eroded custom-pad region, the fill flash, the paste region and the paste track
    assert!(p.contains("X5000000Y10000000D03*"), "U1 pad: {p}");
    assert!(p.contains("X15000000Y10000000D03*"), "U1 fill flash: {p}");
    assert_eq!(p.matches("G36*").count(), 2, "U1 custom pad + region: {p}");
    assert!(p.contains("X26000000Y10000000D01*"), "U1 track: {p}");
    for (a, b) in base.iter().zip(&got) {
        assert_eq!(a.name, b.name);
        if a.name != "paste_top.gbr" {
            assert!(a.bytes == b.bytes, "{} changed with the variant", a.name);
        }
    }
}

/// gerbonara (an independent reader) finds the five paste openings of every fitted part at the places the board says,
/// and none of the part that is not fitted. Skipped without the Python tool, unless `TR_OUT_REQUIRE_GERBONARA=1`.
#[test]
fn gerbonara_finds_the_paste_of_the_fitted_parts_only() {
    let python = |args: &[&str]| std::process::Command::new("python3").args(args).output();
    if !python(&["-I", "-c", "import gerbonara"]).is_ok_and(|o| o.status.success()) {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required but not installed"
        );
        eprintln!("SKIP: gerbonara is not installed");
        return;
    }
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("not_fitted_paste");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("paste_top.gbr");
    // the middle of every object in 0.1 mm
    let script = "import sys\n\
        from gerbonara import GerberFile\n\
        from gerbonara.utils import MM\n\
        for o in GerberFile.open(sys.argv[1]).objects:\n\
        \x20   (a, b), (c, d) = o.bounding_box(MM)\n\
        \x20   print(round((a + c) * 5), round((b + d) * 5))\n";
    for (not_fitted, rows) in [
        (vec![], vec![100, 300]),
        (vec!["U2"], vec![100]),
        (vec!["U1", "U2"], vec![]),
    ] {
        std::fs::write(&path, paste(&set(&board(), &variant(&not_fitted)))).unwrap();
        let out = python(&["-I", "-c", script, path.to_str().unwrap()]).unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).unwrap();
        let mut got: Vec<(i64, i64)> = text
            .lines()
            .map(|l| l.split_once(' ').unwrap())
            .map(|(x, y)| (y.parse().unwrap(), x.parse().unwrap()))
            .collect();
        got.sort();
        let want: Vec<(i64, i64)> = rows
            .iter()
            .flat_map(|y| [50, 100, 150, 200, 250].map(|x| (*y, x)))
            .collect();
        assert_eq!(got, want, "not fitted: {not_fitted:?}");
    }
}

/// How many lines of a paste layer lie at U1 (y 10 mm) and at U2 (y 30 mm); `y` finds the coordinate in a line.
fn rows(layer: &str, y: impl Fn(&str) -> Option<f64>) -> [usize; 2] {
    let ys: Vec<f64> = layer.lines().filter_map(y).collect();
    [10.0, 30.0].map(|at| ys.iter().filter(|v| (**v - at).abs() <= 2.0).count())
}

/// ODB++ and IPC-2581 leave out the same paste as the Gerber files; ODB++ marks the part, nothing else changes. A custom pad without its own paste
/// value is the one that ODB++ flashes on top of the regions, so both kinds are there.
#[test]
fn odb_and_ipc2581_leave_out_the_same_paste() {
    let odb_y = |l: &str| {
        let v: Vec<&str> = l.split(' ').collect();
        let numbers = matches!(v[0], "P" | "L" | "OB" | "OS");
        numbers.then(|| v[2].parse().unwrap())
    };
    let ipc_y = |l: &str| {
        let (_, rest) = l
            .split_once(" y=\"")
            .or_else(|| l.split_once("startY=\""))?;
        rest.split('"').next()?.parse().ok()
    };
    for paste in [Expansion::Manual(mm(-0.2)), Expansion::FromRules] {
        let b = board_with(paste);
        let odb = |v: &Variant| {
            let opts = tr_out::odbpp::OdbOptions {
                variant: v.clone(),
                ..Default::default()
            };
            tr_out::odbpp::odbpp(&b, &opts).files
        };
        let (all, some) = (odb(&variant(&[])), odb(&variant(&["U2"])));
        assert_eq!(all.len(), some.len());
        for ((name, a), (other, s)) in all.iter().zip(&some) {
            assert_eq!(name, other);
            if name.ends_with("/top_paste/features") {
                let [a, s] = [a, s].map(|b| rows(&String::from_utf8_lossy(b), odb_y));
                assert!(a[0] >= 9 && a[0] == a[1], "{a:?}");
                assert_eq!(s, [a[0], 0]);
            } else if name.ends_with("/components") {
                // the part stays and only gets `.no_pop` and `.comp_ignore` (measured in RefEDA 26)
                let mark = |l: &str| match l.starts_with("CMP ") && l.contains(" U2 ") {
                    true => l.replace(",5=0", ",2,3,5=0"),
                    false => l.to_string(),
                };
                let want: Vec<String> = String::from_utf8_lossy(a).lines().map(mark).collect();
                let got = String::from_utf8_lossy(s);
                assert!(got.contains(",2,3,5=0"));
                assert_eq!(got.lines().collect::<Vec<_>>(), want);
            } else if !name.ends_with("/eda/data") {
                // eda/data names the paste features of every pad
                assert!(a == s, "{name} changed with the variant");
            }
        }
        // IPC-2581: the bill of materials follows the variant as before, of the layers only the paste
        let ipc = |v: &Variant| {
            let bytes = tr_out::ipc2581::ipc2581(&b, v, &Default::default()).bytes;
            let text = String::from_utf8(bytes).unwrap();
            let layers = text.split("<LayerFeature ").skip(1);
            let end = |l: &str| l.split("</LayerFeature>").next().unwrap().to_string();
            layers.map(end).collect::<Vec<String>>()
        };
        let (all, some) = (ipc(&variant(&[])), ipc(&variant(&["U2"])));
        assert_eq!(all.len(), some.len());
        let mut paste = 0;
        for (a, s) in all.iter().zip(&some) {
            if a.starts_with("layerRef=\"Top Paste\"") {
                paste += 1;
                let [a, s] = [a, s].map(|l| rows(l, ipc_y));
                assert!(a[0] >= 9 && a[0] == a[1], "{a:?}");
                assert_eq!(s, [a[0], 0]);
            } else {
                assert_eq!(a, s);
            }
        }
        assert_eq!(paste, 1);
    }
}
