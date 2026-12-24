//! PDF verification with independent black-box tools (run as binaries, never linked): `qpdf --check` (structure),
//! `pdftotext` (text), `pdftoppm` (rendered pixels at known board coordinates).
//! Skipped when a tool is missing, unless TR_OUT_REQUIRE_PDFTOOLS=1.

use std::process::Command;

use tr_model::{mm, Board, Layer, PadShape, Point, Rect, Side};
use tr_out::pdf::documentation_pdf;

fn have(tool: &str) -> bool {
    let ok = Command::new(tool).arg("-v").output().is_ok();
    if !ok {
        assert!(
            std::env::var("TR_OUT_REQUIRE_PDFTOOLS").is_err(),
            "{tool} required but not installed"
        );
        eprintln!("SKIP: {tool} not installed");
    }
    ok
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pdf");
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

fn small_board() -> Board {
    let mut b = Board::builder(2, mm(1.6));
    b.name("pixel(test)");
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(20.0, 10.0)));
    let u = b.add_component("U7", "X", Point::mm(5.0, 5.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(u),
        "1",
        Point::mm(5.0, 5.0),
        Layer::Copper(0),
        PadShape::round(mm(4.0)),
        None,
    );
    b.add_smd_pad(
        Some(u),
        "2",
        Point::mm(15.0, 5.0),
        Layer::Copper(0),
        PadShape::rect(mm(4.0), mm(2.0)),
        None,
    );
    b.build()
}

#[test]
fn qpdf_structure_and_text() {
    if !have("qpdf") || !have("pdftotext") {
        return;
    }
    let board = tr_out::synth::synth_board(3, 4, 3000);
    let pdf = documentation_pdf(&board);
    let path = tmp("synth.pdf");
    std::fs::write(&path, &pdf).unwrap();
    let o = Command::new("qpdf")
        .arg("--check")
        .arg(&path)
        .output()
        .unwrap();
    let msg = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{msg}");
    assert!(msg.contains("No syntax or stream encoding errors"), "{msg}");
    let pages = tr_out::gerber_layers(&board).len() + 2;
    let o = Command::new("qpdf")
        .arg("--show-npages")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), pages.to_string());
    let o = Command::new("pdftotext")
        .arg(&path)
        .arg("-")
        .output()
        .unwrap();
    let txt = String::from_utf8_lossy(&o.stdout);
    assert!(txt.contains("Copper,L1,Top,Signal"));
    assert!(txt.contains("Assembly Bot"));
    // Every top-side designator appears on the assembly page.
    for c in board.components().iter().filter(|c| c.side == Side::Top) {
        assert!(txt.contains(&c.designator), "{}", c.designator);
    }
}

#[test]
fn rendered_pixels_match_board_geometry() {
    if !have("pdftoppm") {
        return;
    }
    let board = small_board();
    let path = tmp("pixel.pdf");
    std::fs::write(&path, documentation_pdf(&board)).unwrap();
    let prefix = tmp("pixel");
    let st = Command::new("pdftoppm")
        .args(["-gray", "-r", "254", "-f", "1", "-l", "1"])
        .arg(&path)
        .arg(&prefix)
        .status()
        .unwrap();
    assert!(st.success());
    let pgm = std::fs::read(prefix.with_file_name("pixel-01.pgm"))
        .or_else(|_| std::fs::read(prefix.with_file_name("pixel-1.pgm")))
        .unwrap();
    // P5 header: "P5\n<w> <h>\n255\n"
    let mut fields = Vec::new();
    let mut i = 0;
    while fields.len() < 4 {
        while pgm[i].is_ascii_whitespace() {
            i += 1;
        }
        let s = i;
        while !pgm[i].is_ascii_whitespace() {
            i += 1;
        }
        fields.push(String::from_utf8_lossy(&pgm[s..i]).to_string());
    }
    let data = &pgm[i + 1..];
    let (w, h): (usize, usize) = (fields[1].parse().unwrap(), fields[2].parse().unwrap());
    // Page: board 20 x 10 mm + 10 mm margins + 4 mm title; 254 dpi = 10 px/mm.
    // 34 mm = 96.378 pt → 340.0x px; pdftoppm rounds the raster size up. Rows are counted from the PDF bottom.
    assert!(w == 400 && (340..=341).contains(&h), "{w}x{h}");
    let px = |x: f64, y: f64| {
        let (cx, cy) = (
            ((10.0 + x) * 10.0) as usize,
            (h as f64 - (10.0 + y) * 10.0) as usize,
        );
        data[cy * w + cx]
    };
    assert!(px(5.0, 5.0) < 64, "round pad centre is dark");
    assert!(px(5.0, 6.8) < 64, "inside the 2 mm radius");
    assert!(px(5.0, 7.3) > 192, "outside the 2 mm radius");
    assert!(px(10.0, 5.0) > 192, "between the pads");
    assert!(px(15.0, 5.8) < 64, "rect pad, 0.2 mm inside its top edge");
    assert!(px(15.0, 6.3) > 192, "0.3 mm above the rect pad");
    assert!(px(16.9, 4.2) < 64, "rect corner region");
}

/// Render page `page` of `pdf` at 10 px/mm; returns a probe closure in board mm (page layout as above).
fn render(pdf: &[u8], name: &str, page: u32) -> (usize, usize, Vec<u8>) {
    let path = tmp(&format!("{name}.pdf"));
    std::fs::write(&path, pdf).unwrap();
    let prefix = tmp(name);
    let st = Command::new("pdftoppm")
        .args([
            "-gray",
            "-r",
            "254",
            "-f",
            &page.to_string(),
            "-l",
            &page.to_string(),
        ])
        .arg(&path)
        .arg(&prefix)
        .status()
        .unwrap();
    assert!(st.success());
    let pgm = [
        format!("{name}-{page:02}.pgm"),
        format!("{name}-{page}.pgm"),
    ]
    .iter()
    .find_map(|f| std::fs::read(prefix.with_file_name(f)).ok())
    .unwrap();
    let mut fields = Vec::new();
    let mut i = 0;
    while fields.len() < 4 {
        while pgm[i].is_ascii_whitespace() {
            i += 1;
        }
        let s = i;
        while !pgm[i].is_ascii_whitespace() {
            i += 1;
        }
        fields.push(String::from_utf8_lossy(&pgm[s..i]).to_string());
    }
    (
        fields[1].parse().unwrap(),
        fields[2].parse().unwrap(),
        pgm[i + 1..].to_vec(),
    )
}

/// Plane layer page: dark plane, white pull-back, relief air gap with dark spokes, white anti-pad.
#[test]
fn plane_layer_pixels() {
    if !have("pdftoppm") {
        return;
    }
    let board = tr_out::synth::plane_test_board();
    // page 2 = copper_l2 (the plane)
    let (w, h, data) = render(&documentation_pdf(&board), "plane", 2);
    assert_eq!(w, 400);
    let px = |x: f64, y: f64| {
        let (cx, cy) = (
            ((10.0 + x) * 10.0).round() as usize,
            (h as f64 - (10.0 + y) * 10.0).round() as usize,
        );
        data[cy * w + cx]
    };
    // thin features: darkest pixel within ±0.2 mm (raster rounding of the page height)
    let near = |x: f64, y: f64| {
        let mut m = 255;
        for dx in -2..=2 {
            for dy in -2..=2 {
                m = m.min(px(x + dx as f64 / 10.0, y + dy as f64 / 10.0));
            }
        }
        m
    };
    // relief: r_in = 0.15 + 0.508 = 0.658 mm, r_out = 0.912 mm, spokes 0.254 mm wide at 45/135/225/315°
    assert!(px(5.0, 5.0) < 64, "plane copper inside the relief ring");
    assert!(px(5.8, 5.0) > 192, "air gap at 0° (r = 0.8 mm)");
    assert!(near(5.55, 5.55) < 64, "spoke at 45°");
    assert!(near(5.56, 4.44) < 64, "spoke at 315°");
    assert!(
        px(5.28, 5.78) > 192,
        "air gap beside the 45° spoke (r = 0.83 mm)"
    );
    assert!(px(6.5, 5.0) < 64, "plane outside the relief");
    // anti-pad: r = 0.15 + 0.508 = 0.658 mm
    assert!(px(15.0, 5.0) > 192, "anti-pad centre");
    assert!(px(15.4, 5.0) > 192, "inside the anti-pad");
    assert!(px(16.0, 5.0) < 64, "plane beyond the anti-pad");
    // pull-back 0.508 mm from the board edge
    assert!(px(0.2, 5.0) > 192, "pulled back from the left edge");
    assert!(px(1.0, 5.0) < 64, "plane 1 mm from the edge");
    assert!(px(10.0, 9.8) > 192, "pulled back from the top edge");
}

/// Assembly pages: body outlines (tr-model `ComponentBody::outline`) or, without a body, the pad box + 0.25 mm,
/// mirrored on the bottom page.
#[test]
fn assembly_outlines() {
    if !have("pdftoppm") {
        return;
    }
    use tr_model::{BodyModel, Contour};
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(20.0, 10.0)));
    let u1 = b.add_component("U1", "X", Point::mm(5.0, 5.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(u1),
        "1",
        Point::mm(5.0, 5.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        None,
    );
    let body = b.add_body(
        Some(u1),
        Layer::Overlay(Side::Top),
        Side::Top,
        BodyModel::Extruded,
        Point::mm(5.0, 5.0),
        [0.0; 3],
        0,
    );
    b.body_mut(body).unwrap().outline =
        Contour::rect(Rect::new(Point::mm(2.0, 2.0), Point::mm(8.0, 8.0)));
    let u2 = b.add_component("U2", "Y", Point::mm(15.0, 5.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(u2),
        "1",
        Point::mm(15.0, 5.0),
        Layer::Copper(0),
        PadShape::rect(mm(2.0), mm(2.0)),
        None,
    );
    let u3 = b.add_component("U3", "Z", Point::mm(11.0, 1.5), 0.0, Side::Bottom);
    let body = b.add_body(
        Some(u3),
        Layer::Overlay(Side::Bottom),
        Side::Bottom,
        BodyModel::Extruded,
        Point::mm(11.0, 1.5),
        [0.0; 3],
        0,
    );
    b.body_mut(body).unwrap().outline =
        Contour::rect(Rect::new(Point::mm(10.5, 1.0), Point::mm(11.5, 2.0)));
    let board = b.build();
    assembly_probes(&board);
}

/// Pixel probes of the assembly pages of `board` (see `assembly_outlines`); with U1 not fitted its body box is
/// crossed out (diagonal (2,2)–(8,8)), everything else stays as it was.
fn assembly_probes(board: &Board) {
    for nf in [false, true] {
        let mut v = tr_out::assembly::Variant::default();
        if nf {
            v.not_fitted.insert("U1".into());
        }
        let pdf = tr_out::pdf::documentation_pdf_variant(board, &v);
        if !nf {
            // the variant-free PDF has the same layer and assembly pages
            let plain = documentation_pdf(board);
            assert!(pdf.len() > plain.len());
        }
        let tag = if nf { "nf" } else { "all" };
        assembly_page_probes(board, &pdf, tag, nf);
    }
}

fn assembly_page_probes(board: &Board, pdf: &[u8], tag: &str, u1_crossed: bool) {
    let top = tr_out::gerber_layers(board).len() as u32 + 1;
    let probe = |page: u32| {
        let (w, h, data) = render(pdf, &format!("asm{tag}{page}"), page);
        assert_eq!(w, 400);
        move |x: f64, y: f64| {
            // darkest pixel within ±0.1 mm (0.12 mm line, raster rounding)
            let mut m = 255u8;
            for dx in -1i32..=1 {
                for dy in -1i32..=1 {
                    let cx = ((10.0 + x) * 10.0).round() as i32 + dx;
                    let cy = (h as f64 - (10.0 + y) * 10.0).round() as i32 + dy;
                    m = m.min(data[cy as usize * w + cx as usize]);
                }
            }
            m
        }
    };
    let t = probe(top);
    assert!(t(2.0, 5.0) < 170, "body outline left edge");
    assert!(t(5.0, 8.0) < 170, "body outline top edge");
    assert!(t(2.5, 5.0) > 240, "inside the body outline");
    assert!(t(13.75, 5.0) < 170, "fallback box: pad edge 14 − 0.25");
    assert!(t(16.25, 3.0 + 1.0) < 170, "fallback box right edge");
    assert!(t(13.3, 5.0) > 240, "outside the fallback box");
    assert!(t(10.5, 1.5) > 240, "bottom body not on the top page");
    if u1_crossed {
        assert!(t(3.0, 3.0) < 170, "not-fitted U1 crossed out");
        assert!(
            t(3.0, 7.0) < 170,
            "not-fitted U1 crossed out (second diagonal)"
        );
    } else {
        assert!(t(3.0, 3.0) > 240, "fitted U1 not crossed");
    }
    assert!(
        t(14.5, 4.5) > 200,
        "fitted U2 not crossed (light grey pad only)"
    );
    let bt = probe(top + 1);
    assert!(bt(20.0 - 10.5, 1.5) < 170, "bottom body, mirrored");
    assert!(bt(20.0 - 11.5, 1.5) < 170, "bottom body, mirrored");
    assert!(bt(10.5, 1.5) > 240, "not unmirrored");
    assert!(bt(2.0, 5.0) > 240, "top body not on the bottom page");
}
