//! Barcodes against python-barcode (MIT, test-only) as a black box, and end to end through gerbonara
//! (`tests/barcode_check.py`):
//! - module sequences of many generated strings: Code 39 bit-exact with python-barcode, Code 128 decoded with
//!   python-barcode's own symbol table (start, subset switches, check character, stop) back to the text;
//! - a silk Gerber with barcodes read by gerbonara: bars → modules → decoded text equals the model text;
//! - rotated / mirrored barcodes: bar regions = the unrotated ones turned about the anchor (exact nm).
//!
//! Skipped when python3 + python-barcode + gerbonara are missing, unless TR_OUT_REQUIRE_GERBONARA=1.

use std::fmt::Write as _;
use std::process::Command;

use tr_model::{units::mm, BoardBuilder, Contour, Font, Layer, Point, Rect, Side};
use tr_out::barcode::{bars, modules, Kind};
use tr_out::geom::Pt;
use tr_out::gerber::{write_gerber, GerberOptions};
use tr_out::image::{layer_image, OutLayer};

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/barcode_check.py");

fn have_tools() -> bool {
    let ok = Command::new("python3")
        .args(["-I", "-c", "import barcode, gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "python-barcode / gerbonara required"
        );
        eprintln!("SKIP: python3 with python-barcode + gerbonara not available");
    }
    ok
}

fn run(args: &[&str]) -> String {
    let out = Command::new("python3")
        .arg("-I")
        .arg(SCRIPT)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "barcode_check.py {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn bits(m: &[u8]) -> String {
    m.iter()
        .enumerate()
        .map(|(k, &w)| (if k % 2 == 0 { "1" } else { "0" }).repeat(w as usize))
        .collect()
}

/// Deterministic test strings: every character of each set alone, plus mixed strings with digit runs of every
/// length 0..=9 at the start, inside and at the end.
fn strings() -> Vec<(Kind, String)> {
    let c39 = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%";
    let c128: String = (' '..='~').collect();
    let mut v = Vec::new();
    for c in c39.chars() {
        v.push((Kind::Code39, c.to_string()));
    }
    for c in c128.chars() {
        v.push((Kind::Code128, c.to_string()));
    }
    let mut s: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut rnd = |n: usize| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s % n as u64) as usize
    };
    for i in 0..400 {
        let digits = |n: usize| {
            "0123456789"
                .chars()
                .cycle()
                .skip(n % 10)
                .take(n)
                .collect::<String>()
        };
        let (a, b, c) = (i % 10, (i / 10) % 10, rnd(10));
        let mid: String = (0..1 + rnd(4))
            .map(|_| c128.chars().nth(rnd(c128.len())).unwrap())
            .collect();
        let mid39: String = (0..1 + rnd(4))
            .map(|_| c39.chars().nth(rnd(c39.len())).unwrap())
            .collect();
        v.push((
            Kind::Code128,
            format!("{}{}{}{}", digits(a), mid, digits(b), digits(c)),
        ));
        v.push((Kind::Code128, format!("{}{}{}", mid, digits(a), mid)));
        v.push((Kind::Code39, format!("{}{}{}", digits(a), mid39, digits(b))));
        // subsets A / B / C mixed: control characters (0..=31), lower case, DEL, digit runs
        let mixed: String = (0..1 + rnd(8))
            .map(|_| match rnd(4) {
                0 => char::from(rnd(32) as u8),
                1 => char::from(b'a' + rnd(26) as u8),
                2 => char::from(b'A' + rnd(26) as u8),
                _ => char::from(if rnd(8) == 0 {
                    127
                } else {
                    b'0' + rnd(10) as u8
                }),
            })
            .collect();
        v.push((Kind::Code128, format!("{}{}{}", mixed, digits(b), mixed)));
    }
    v.push((Kind::Code128, "12".into()));
    v.push((Kind::Code128, "123".into()));
    v.push((Kind::Code128, "0".into()));
    v
}

#[test]
fn modules_match_python_barcode() {
    if !have_tools() {
        return;
    }
    let mut f = String::new();
    let all = strings();
    for (k, s) in &all {
        let m = modules(*k, s).unwrap();
        let kind = if *k == Kind::Code39 {
            "Code39"
        } else {
            "Code128"
        };
        // text as hex: control characters (subset A) would break the TSV
        let hex: String = s.bytes().map(|c| format!("{c:02x}")).collect();
        writeln!(f, "{kind}\t{hex}\t{}", bits(&m)).unwrap();
    }
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("barcode_check");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("modules.tsv");
    std::fs::write(&p, f).unwrap();
    let out = run(&["modules", p.to_str().unwrap()]);
    assert_eq!(out.trim(), format!("checked {} bad 0", all.len()), "{out}");
}

const TEXTS: [(&str, &str); 4] = [
    ("Code39", "ES-OUT 42"),
    ("Code128", "Tracetium-2"),
    ("Code 128", "SN0012345678"),
    ("code39", "lot/7+%"),
];

fn board(rotation: f64, mirrored: bool) -> tr_model::Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(80.0, 60.0),
    )));
    for (i, (kind, text)) in TEXTS.iter().enumerate() {
        let t = b.add_text(
            Layer::Overlay(Side::Top),
            Point::mm(5.0, 5.0 + 12.0 * i as f64),
            mm(8.0),
            text,
        );
        let tm = b.text_mut(t).unwrap();
        tm.stroke_width = mm(0.254);
        tm.rotation = rotation;
        tm.mirrored = mirrored;
        tm.font = Font::Barcode {
            kind: (*kind).into(),
        };
    }
    let t = b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(5.0, 55.0),
        mm(3.0),
        "x",
    );
    b.text_mut(t).unwrap().font = Font::Barcode { kind: "QR".into() };
    let t = b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(5.0, 58.0),
        mm(3.0),
        "a*b",
    );
    b.text_mut(t).unwrap().font = Font::Barcode {
        kind: "Code39".into(),
    };
    b.build()
}

#[test]
fn silk_barcodes_decode_through_gerbonara() {
    let b = board(0.0, false);
    let mut img = layer_image(&b, OutLayer::Silk(Side::Top));
    assert_eq!(
        img.skipped
            .get("barcode of an unsupported kind (not drawn)"),
        Some(&1)
    );
    assert_eq!(
        img.skipped
            .get("barcode text with characters the symbology cannot encode (not drawn)"),
        Some(&1)
    );
    if !have_tools() {
        return;
    }
    let bytes = write_gerber(&mut img, &b, &GerberOptions::default());
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("barcode_check");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("silk_top.gbr");
    std::fs::write(&p, bytes).unwrap();
    let kinds: Vec<&str> = TEXTS
        .iter()
        .map(|(k, _)| {
            if k.to_lowercase().contains("39") {
                "Code39"
            } else {
                "Code128"
            }
        })
        .collect();
    let mut args = vec!["gerber", p.to_str().unwrap(), "254000"];
    args.extend(kinds);
    let out = run(&args);
    let want: Vec<String> = TEXTS
        .iter()
        .map(|(k, t)| {
            if k.contains("39") {
                t.to_uppercase()
            } else {
                t.to_string()
            }
        })
        .collect();
    assert_eq!(out.lines().collect::<Vec<_>>(), want, "{out}");
}

#[test]
fn rotation_and_mirror_are_rigid() {
    let a = Pt::new(5_000_000, 7_000_000);
    let base = bars(
        Kind::Code128,
        "SN0012345678",
        a,
        254_000,
        8_000_000,
        0.0,
        false,
    )
    .unwrap();
    for (rot, mir) in [(90.0, false), (180.0, false), (270.0, true), (0.0, true)] {
        let q = bars(
            Kind::Code128,
            "SN0012345678",
            a,
            254_000,
            8_000_000,
            rot,
            mir,
        )
        .unwrap();
        assert_eq!(q.len(), base.len());
        let (c, s): (i64, i64) = match rot as i32 {
            0 => (1, 0),
            90 => (0, 1),
            180 => (-1, 0),
            _ => (0, -1),
        };
        for (r, b0) in q.iter().zip(&base) {
            for (p, p0) in r.iter().zip(b0) {
                let (mut x, y) = (p0.x - a.x, p0.y - a.y);
                if mir {
                    x = -x;
                }
                assert_eq!(*p, Pt::new(a.x + x * c - y * s, a.y + x * s + y * c));
            }
        }
    }
    // a 30° barcode keeps its bar widths (rounded to 1 nm)
    let q = bars(Kind::Code39, "A1", a, 254_000, 8_000_000, 30.0, false).unwrap();
    for (r, b0) in q
        .iter()
        .zip(bars(Kind::Code39, "A1", a, 254_000, 8_000_000, 0.0, false).unwrap())
    {
        let d = |u: Pt, v: Pt| (((u.x - v.x) as f64).powi(2) + ((u.y - v.y) as f64).powi(2)).sqrt();
        assert!((d(r[0], r[1]) - d(b0[0], b0[1])).abs() <= 2.0);
    }
}

/// tr-model 0.9.0 `Text::barcode` (MODEL_REQUESTS #25): margins, full width / height and inversion through the
/// layer image, the Gerber writer and gerbonara.
#[test]
fn barcode_params_through_gerbonara() {
    use tr_model::{BarcodeParams, BarcodeRender};
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(80.0, 60.0),
    )));
    let params = |inverted: bool, render: BarcodeRender, show_text: bool| BarcodeParams {
        module_width: Some(mm(0.3)),
        full_width: Some(mm(40.0)),
        full_height: Some(mm(10.0)),
        margin: (mm(2.0), mm(1.5)),
        inverted,
        show_text,
        render,
    };
    // (anchor y, kind, text, params)
    let cases = [
        (
            5.0,
            "Code128",
            "SN-000123",
            params(false, BarcodeRender::ByFullWidth, true),
        ),
        (
            20.0,
            "Code39",
            "LOT42",
            params(false, BarcodeRender::ByMinWidth, false),
        ),
        (
            35.0,
            "Code128",
            "ES2-INV",
            params(true, BarcodeRender::ByFullWidth, false),
        ),
    ];
    for (y, kind, text, p) in &cases {
        let t = b.add_text(Layer::Overlay(Side::Top), Point::mm(5.0, *y), mm(3.0), text);
        let tm = b.text_mut(t).unwrap();
        tm.stroke_width = mm(0.1);
        tm.font = Font::Barcode {
            kind: (*kind).into(),
        };
        tm.barcode = Some(p.clone());
    }
    let board = b.build();
    let mut img = layer_image(&board, OutLayer::Silk(Side::Top));
    // the human-readable line of the first symbol (show_text) is drawn, not noted: stroke lines below its box,
    // centred on the 40 mm box (5..45 mm), ink top one gap (h / 4) under the box bottom (y = 5 mm);
    // h = max(bar height / 5, 8 modules) with bar height 10 − 2·1.5 = 7 mm, module 36 mm / n (barcode::text_line)
    assert!(img.skipped.is_empty(), "{:?}", img.skipped);
    let n1: u32 = modules(Kind::Code128, "SN-000123")
        .unwrap()
        .iter()
        .map(|&w| w as u32)
        .sum();
    let h = (1_400_000f64).max(8.0 * 36_000_000.0 / n1 as f64).round() as i64;
    let w = (h as f64 / 8.0).round() as i64;
    let gap = (h as f64 / 4.0).round() as i64;
    let (mut llo, mut lhi) = (Pt::new(i64::MAX, i64::MAX), Pt::new(i64::MIN, i64::MIN));
    let mut n_lines = 0;
    for p in &img.prims {
        if let tr_out::gerber::Prim::Line { a, b, .. } = p {
            n_lines += 1;
            for v in [a, b] {
                llo = Pt::new(llo.x.min(v.x), llo.y.min(v.y));
                lhi = Pt::new(lhi.x.max(v.x), lhi.y.max(v.y));
            }
        }
    }
    assert!(n_lines > 20, "{n_lines}");
    let half = w / 2; // line end points are the stroke centres
    assert!(
        (lhi.y + half - (5_000_000 - gap)).abs() <= 1,
        "{llo:?} {lhi:?}"
    );
    assert!(
        (llo.y - half - (5_000_000 - gap - h)).abs() <= 1,
        "{llo:?} {lhi:?}"
    );
    let centre = (llo.x + lhi.x) / 2;
    assert!((centre - 25_000_000).abs() < 300_000, "{llo:?} {lhi:?}");
    // the inverted symbol tiles its 40 × 10 mm box: bbox of the regions above y = 30 mm
    let mut lo = Pt::new(i64::MAX, i64::MAX);
    let mut hi = Pt::new(i64::MIN, i64::MIN);
    for p in &img.prims {
        if let tr_out::gerber::Prim::Region { pts, .. } = p {
            for v in pts {
                if v.p.y >= 30_000_000 {
                    lo = Pt::new(lo.x.min(v.p.x), lo.y.min(v.p.y));
                    hi = Pt::new(hi.x.max(v.p.x), hi.y.max(v.p.y));
                }
            }
        }
    }
    assert_eq!(
        (lo, hi),
        (
            Pt::new(5_000_000, 35_000_000),
            Pt::new(45_000_000, 45_000_000)
        )
    );
    if !have_tools() {
        return;
    }
    let bytes = write_gerber(&mut img, &board, &GerberOptions::default());
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("barcode_check");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("silk_params.gbr");
    std::fs::write(&path, &bytes).unwrap();
    let p = path.to_str().unwrap();
    let n =
        |kind: Kind, t: &str| -> f64 { modules(kind, t).unwrap().iter().map(|&w| w as f64).sum() };
    // the two dark symbols: bands are the bar bottoms (anchor y + 1.5 mm margin); full width → 36 mm / n
    let m1 = 36_000_000.0 / n(Kind::Code128, "SN-000123");
    let out = run(&["gerber", p, &format!("{m1}"), "Code128"]);
    assert_eq!(out.lines().next(), Some("SN-000123"), "{out}");
    let out = run(&["gerber", p, "300000", "-", "Code39"]);
    assert_eq!(out.trim(), "LOT42", "{out}");
    let m3 = 36_000_000.0 / n(Kind::Code128, "ES2-INV");
    let out = run(&[
        "gerber_inv",
        p,
        &format!("{m3}"),
        "40000000",
        "7000000",
        "43000000",
        "Code128",
    ]);
    assert_eq!(out.trim(), "ES2-INV", "{out}");
}
