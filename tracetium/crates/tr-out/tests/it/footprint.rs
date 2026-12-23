//! Library footprints (MODEL_REQUESTS #17, run 12): the footprint library comes from tr-io-refeda's PcbLib reader
//! (its synthetic sample library `R0603`, plus a synthetic 3-pin through-hole footprint built here), the board
//! places those footprints at 0 / 90 / 180 / 270° on both sides and some deliberately edited instances.
//! Checks: `footprint_check` finds exactly the edits; IPC-2581 / ODB++ packages take the library outline and
//! height when the placed parts have no 3D body.

use std::sync::Arc;

use tr_model::units::{mil, mm};
use tr_model::{Board, BoardBuilder, Contour, Hole, Layer, PadShape, PadStack, Point, Rect, Side};
use tr_out::footprint::{footprint_check, footprint_check_csv, FootprintDiff, FootprintLib};

/// One library pad, footprint frame.
#[derive(Clone)]
struct Spec {
    name: String,
    at: Point,
    shape: PadShape,
    hole: Option<Hole>,
}

fn specs(lib: &Board) -> Vec<Spec> {
    let o = lib.origin();
    lib.pads()
        .iter()
        .map(|p| {
            assert_eq!(p.rotation, 0.0, "test footprints use unrotated pads");
            let shape = match &p.stack {
                PadStack::Smd { shape, .. } => shape.clone(),
                PadStack::Through { top, .. } => top.clone(),
            };
            Spec {
                name: p.name.clone(),
                at: p.position - o,
                shape,
                hole: p.hole,
            }
        })
        .collect()
}

/// Place `pads` as component `des` (world = T(pos) · Rz(rot) · MirrorY for the bottom – tr-model 0.13.1, RefEDA's
/// own flip; was MirrorX before).
#[allow(clippy::too_many_arguments)]
fn place(
    b: &mut BoardBuilder,
    n: u8,
    des: &str,
    fp: &str,
    pads: &[Spec],
    pos: Point,
    rot: f64,
    side: Side,
) {
    let c = b.add_component(des, fp, pos, 0.0, side);
    for s in pads {
        let off = if side == Side::Bottom {
            Point::new(s.at.x, -s.at.y)
        } else {
            s.at
        };
        let at = pos + off;
        match &s.hole {
            Some(h) => {
                b.add_th_pad(Some(c), &s.name, at, s.shape.clone(), *h, None);
            }
            None => {
                let l = if side == Side::Bottom { n - 1 } else { 0 };
                b.add_smd_pad(
                    Some(c),
                    &s.name,
                    at,
                    Layer::Copper(l),
                    s.shape.clone(),
                    None,
                );
            }
        }
    }
    if rot != 0.0 {
        assert!(b.rotate_component(c, pos, rot));
    }
}

/// Synthetic through-hole footprint `TO3P`: pins 1..3 at x = −100 / 0 / 100 mil, 60 mil round lands (pin 1
/// square), 35 mil holes; a body outline 300 × 120 mil; height 4 mm.
fn to3p() -> Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    for (i, x) in [-100.0, 0.0, 100.0].into_iter().enumerate() {
        let shape = if i == 0 {
            PadShape::rect(mil(60.0), mil(60.0))
        } else {
            PadShape::round(mil(60.0))
        };
        b.add_th_pad(
            None,
            &(i + 1).to_string(),
            Point::mil(x, 0.0),
            shape,
            Hole::round(mil(35.0), true),
            None,
        );
    }
    b.build()
}

fn sample_lib() -> (Vec<tr_io_refeda::pcblib::LibFootprint>, FootprintLib) {
    // one file per call: the tests run in parallel and must not write / read the same file at once
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("footprint_lib_{k}"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&path).unwrap();
    let fps = tr_io_refeda::pcblib::read_pcblib(&path).unwrap();
    let mut lib = FootprintLib::new();
    for f in &fps {
        lib.add(&f.name, &f.description, f.height, &f.board);
    }
    lib.add("TO3P", "3-pin through-hole", mm(4.0), &to3p());
    (fps, lib)
}

fn board(fps: &[tr_io_refeda::pcblib::LibFootprint]) -> Board {
    let r0603 = specs(&fps.iter().find(|f| f.name == "R0603").unwrap().board);
    assert_eq!(r0603.len(), 2);
    let to = specs(&to3p());
    let n = 2;
    let mut b = BoardBuilder::new(n, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(60.0, 40.0),
    )));
    let mut k = 0;
    for side in [Side::Top, Side::Bottom] {
        for rot in [0.0, 90.0, 180.0, 270.0] {
            k += 1;
            let at = Point::mm(5.0 + 6.0 * k as f64, 10.0);
            place(&mut b, n, &format!("R{k}"), "R0603", &r0603, at, rot, side);
            let at = Point::mm(5.0 + 6.0 * k as f64, 25.0);
            place(&mut b, n, &format!("Q{k}"), "TO3P", &to, at, rot, side);
        }
    }
    // edited instances: R20 pin 2 moved +0.1 mm in x, R21 pin 1 land 40 × 35 mil, R22 pin 2 missing,
    // R23 extra pin 3, R24 footprint not in the library, Q20 pin 2 without hole (SMD)
    let mut moved = r0603.clone();
    let i2 = moved.iter().position(|s| s.name == "2").unwrap();
    moved[i2].at = moved[i2].at + Point::mm(0.1, 0.0);
    place(
        &mut b,
        n,
        "R20",
        "R0603",
        &moved,
        Point::mm(10.0, 35.0),
        90.0,
        Side::Bottom,
    );
    let mut land = r0603.clone();
    let i1 = land.iter().position(|s| s.name == "1").unwrap();
    land[i1].shape = PadShape::rect(mil(40.0), mil(35.0));
    place(
        &mut b,
        n,
        "R21",
        "R0603",
        &land,
        Point::mm(15.0, 35.0),
        0.0,
        Side::Top,
    );
    let missing: Vec<Spec> = r0603.iter().filter(|s| s.name != "2").cloned().collect();
    place(
        &mut b,
        n,
        "R22",
        "R0603",
        &missing,
        Point::mm(20.0, 35.0),
        180.0,
        Side::Top,
    );
    let mut extra = r0603.clone();
    extra.push(Spec {
        name: "3".into(),
        at: Point::mil(0.0, 40.0),
        shape: PadShape::rect(mil(20.0), mil(20.0)),
        hole: None,
    });
    place(
        &mut b,
        n,
        "R23",
        "R0603",
        &extra,
        Point::mm(25.0, 35.0),
        0.0,
        Side::Top,
    );
    place(
        &mut b,
        n,
        "R24",
        "R0805",
        &r0603,
        Point::mm(30.0, 35.0),
        0.0,
        Side::Top,
    );
    let mut smd = to.clone();
    smd[1].hole = None;
    place(
        &mut b,
        n,
        "Q20",
        "TO3P",
        &smd,
        Point::mm(45.0, 35.0),
        270.0,
        Side::Top,
    );
    b.build()
}

#[test]
fn check_finds_exactly_the_edits() {
    let (fps, lib) = sample_lib();
    assert_eq!(lib.len(), 2);
    let b = board(&fps);
    let f = footprint_check(&b, &lib);
    let got: Vec<(String, FootprintDiff)> = f
        .iter()
        .map(|x| (x.designator.clone(), x.diff.clone()))
        .collect();
    let want = vec![
        (
            "Q20".to_string(),
            FootprintDiff::HoleDiffers { pin: "2".into() },
        ),
        (
            "R20".to_string(),
            FootprintDiff::PinMoved {
                pin: "2".into(),
                dx: 100_000,
                dy: 0,
            },
        ),
        (
            "R21".to_string(),
            FootprintDiff::LandDiffers { pin: "1".into() },
        ),
        ("R22".to_string(), FootprintDiff::MissingPin("2".into())),
        ("R23".to_string(), FootprintDiff::ExtraPin("3".into())),
        ("R24".to_string(), FootprintDiff::NotInLibrary),
    ];
    assert_eq!(got, want, "findings: {f:#?}");
    let csv = String::from_utf8(footprint_check_csv(&f)).unwrap();
    assert!(csv.starts_with("Designator,Footprint,Finding,Pin,dx_mm,dy_mm\r\n"));
    assert!(
        csv.contains("R20,R0603,pin moved,2,0.100000,0.000000\r\n"),
        "{csv}"
    );
    assert_eq!(csv.lines().count(), 7);
}

/// Library package data in IPC-2581 and ODB++: outline = silk box ∪ pin box for R0603 (silk 10 mil above the
/// pins, 5 mil wide, ±55 mil → x ±57.5 mil, y −17.5 … 27.5 mil), height 20 mil; without the library the pin box
/// and no height.
#[test]
fn packages_take_library_outline_and_height() {
    let (fps, lib) = sample_lib();
    let b = board(&fps);
    let lib = Arc::new(lib);
    let r = lib.get("R0603").unwrap();
    let mm_of = |v: f64| (v * 25_400.0).round() as i64; // mil → nm
    let ol = r.outline.as_ref().unwrap();
    let xs: Vec<i64> = ol.iter().map(|p| p.x).collect();
    let ys: Vec<i64> = ol.iter().map(|p| p.y).collect();
    assert_eq!(*xs.iter().min().unwrap(), -mm_of(57.5));
    assert_eq!(*xs.iter().max().unwrap(), mm_of(57.5));
    assert_eq!(*ys.iter().min().unwrap(), -mm_of(17.5));
    assert_eq!(*ys.iter().max().unwrap(), mm_of(27.5));
    assert_eq!(r.height, mm_of(20.0));

    let variant = tr_out::assembly::Variant::default();
    let plain = tr_out::ipc2581::ipc2581(&b, &variant, &Default::default());
    let opts = tr_out::ipc2581::Ipc2581Options {
        footprints: Some(lib.clone()),
        ..Default::default()
    };
    let with = tr_out::ipc2581::ipc2581(&b, &variant, &opts);
    let (plain, with) = (
        String::from_utf8(plain.bytes).unwrap(),
        String::from_utf8(with.bytes).unwrap(),
    );
    let pkg_tag = |s: &str, name: &str| -> String {
        let k = s
            .find(&format!("<Package name=\"{name}\""))
            .unwrap_or_else(|| panic!("no package {name}"));
        let e = s[k..].find("</Package>").unwrap();
        s[k..k + e].to_string()
    };
    let p0 = pkg_tag(&plain, "R0603");
    let p1 = pkg_tag(&with, "R0603");
    assert!(!p0.contains("height="), "{p0}");
    assert!(p1.contains("height=\"0.508\""), "{p1}");
    assert!(
        p1.contains("0.6985"),
        "library silk top edge 27.5 mil: {p1}"
    );
    assert!(!p0.contains("0.6985"), "{p0}");
    let q1 = pkg_tag(&with, "TO3P");
    assert!(q1.contains("height=\"4\""), "{q1}");
    // the edited instances get their own packages; R0805 has no library entry → no height
    let r5 = pkg_tag(&with, "R0805");
    assert!(!r5.contains("height="), "{r5}");

    let file = |o: &tr_out::odbpp::OdbOptions, suffix: &str| -> String {
        let j = tr_out::odbpp::odbpp(&b, o);
        let (_, f) = j
            .files
            .iter()
            .find(|(p, _)| p.ends_with(suffix))
            .expect(suffix);
        String::from_utf8(f.clone()).unwrap()
    };
    let o0 = tr_out::odbpp::OdbOptions::default();
    let o1 = tr_out::odbpp::OdbOptions {
        footprints: Some(lib),
        ..Default::default()
    };
    let (e0, e1) = (file(&o0, "eda/data"), file(&o1, "eda/data"));
    // component height attribute (.comp_height = attribute 1 since R20261103T2307 – RefEDA's attribute set, mm with 4
    // decimals, always written; 0 without library): library 20 mil for R0603, 4 mm for TO3P
    let (c0, c1) = (
        file(&o0, "comp_+_top/components"),
        file(&o1, "comp_+_top/components"),
    );
    assert!(
        c0.contains("@0 .comp_mount_type\n@1 .comp_height\n")
            && c0
                .lines()
                .filter(|l| l.starts_with("CMP "))
                .all(|l| l.contains(",1=0.0000,")),
        "{c0}"
    );
    let r1 = c1.lines().find(|l| l.contains(" R1 ")).unwrap();
    assert!(r1.ends_with(";0=1,1=0.5080,5=0"), "{r1}");
    let q1 = c1.lines().find(|l| l.contains(" Q1 ")).unwrap();
    assert!(q1.contains(",1=4.0000,5=0"), "{q1}");
    let r24 = c1.lines().find(|l| l.contains(" R24 ")).unwrap();
    assert!(r24.contains(",1=0.0000,"), "{r24}");
    let pkg_line = |s: &str| -> String {
        s.lines()
            .find(|l| l.starts_with("PKG R0603 "))
            .unwrap()
            .to_string()
    };
    assert_ne!(pkg_line(&e0), pkg_line(&e1));
    assert!(pkg_line(&e1).contains("0.6985"), "{}", pkg_line(&e1));
    assert!(
        e1.contains("CT\nOB"),
        "library outline written as a contour"
    );
}

/// The check's own invariance: a clean board (every footprint placed straight from the library at any rotation /
/// side) has no findings; mirroring a part to the other side without mirroring its pads is caught.
#[test]
fn clean_board_and_unmirrored_bottom() {
    let (fps, lib) = sample_lib();
    let to = specs(&to3p());
    let r0603 = specs(&fps[0].board);
    let mut b = BoardBuilder::new(4, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(60.0, 40.0),
    )));
    let mut k = 0;
    for side in [Side::Top, Side::Bottom] {
        for rot in [0.0, 90.0, 180.0, 270.0] {
            k += 1;
            place(
                &mut b,
                4,
                &format!("Q{k}"),
                "TO3P",
                &to,
                Point::mm(4.0 * k as f64, 5.0),
                rot,
                side,
            );
            place(
                &mut b,
                4,
                &format!("R{k}"),
                "R0603",
                &r0603,
                Point::mm(4.0 * k as f64, 15.0),
                rot,
                side,
            );
        }
    }
    let clean = b.build();
    assert!(footprint_check(&clean, &lib).is_empty());
    // asymmetric footprint (square pin 1 at −100 mil) placed on the bottom mirrored in X instead of Y (the pre-0.13.1
    // form = turned 180° against RefEDA's bottom convention T · Rz · MirrorY): pins 1 / 3 swap. (Unmirrored, this
    // single-row footprint on the x axis is indistinguishable from a correct bottom part at 0° – MirrorY keeps it.)
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(20.0, 20.0),
    )));
    let c = b.add_component("Q1", "TO3P", Point::mm(10.0, 10.0), 0.0, Side::Bottom);
    for s in &to {
        b.add_th_pad(
            Some(c),
            &s.name,
            Point::mm(10.0, 10.0) + Point::new(-s.at.x, s.at.y),
            s.shape.clone(),
            s.hole.unwrap(),
            None,
        );
    }
    let f = footprint_check(&b.build(), &lib);
    let moved: Vec<&str> = f
        .iter()
        .filter_map(|x| match &x.diff {
            FootprintDiff::PinMoved { pin, .. } => Some(pin.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(moved, ["1", "3"], "{f:#?}");
}

/// Project-level lookup as the editor would do it: tr-io-refeda's synthetic sample project – `Demo.PcbDoc` (R1 =
/// R0603) and the footprints of its `Sample.IntLib` – passes the check (placed pads = library pads within 1 µm); the
/// pad-less MH1 has no library footprint.
#[test]
fn sample_project_board_matches_its_intlib() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("footprint_project");
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join("Demo.PcbDoc")).unwrap();
    let fps = tr_io_refeda::pcblib::read_intlib_footprints(&dir.join("Sample.IntLib")).unwrap();
    let mut lib = FootprintLib::new();
    for f in &fps {
        lib.add(&f.name, &f.description, f.height, &f.board);
    }
    assert!(lib.get("R0603").is_some());
    assert!(board.components().iter().any(|c| c.footprint == "R0603"));
    let f = footprint_check(&board, &lib);
    // since the sample carries a pad-less "Standard (No BOM)" part MH1 (footprint MH, not in Sample.IntLib – main
    // R20261102T2207) exactly that one finding is expected; R1 / R0603 must match its library
    assert!(
        f.len() == 1
            && f[0].designator == "MH1"
            && matches!(f[0].diff, FootprintDiff::NotInLibrary),
        "{f:#?}"
    );
}

/// A library made from the board itself: the edited instances differ from the first instance of their footprint
/// (R1 / Q1) exactly like from the real library; R24 (the only R0805) is its own reference.
#[test]
fn library_from_placed_parts() {
    let (fps, _) = sample_lib();
    let b = board(&fps);
    let lib = FootprintLib::from_placed(&b);
    assert_eq!(lib.names().collect::<Vec<_>>(), ["R0603", "R0805", "TO3P"]);
    let got: Vec<String> = footprint_check(&b, &lib)
        .iter()
        .map(|x| format!("{} {:?}", x.designator, x.diff))
        .collect();
    assert_eq!(
        got,
        [
            "Q20 HoleDiffers { pin: \"2\" }",
            "R20 PinMoved { pin: \"2\", dx: 100000, dy: 0 }",
            "R21 LandDiffers { pin: \"1\" }",
            "R22 MissingPin(\"2\")",
            "R23 ExtraPin(\"3\")",
        ]
    );
    // pin box outline of R0603 from the placed part: ±(30 + 17.5) mil × ±17.5 mil
    let ol = lib.get("R0603").unwrap().outline.clone().unwrap();
    let mil = |v: f64| (v * 25_400.0).round() as i64;
    assert_eq!(ol[0], tr_out::geom::Pt::new(-mil(47.5), -mil(17.5)));
    assert_eq!(ol[2], tr_out::geom::Pt::new(mil(47.5), mil(17.5)));
}
