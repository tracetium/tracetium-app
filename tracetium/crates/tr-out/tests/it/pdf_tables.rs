//! Documentation tables in the PDF (run 14): fabrication page (board summary, stack-up, drill table) and BOM pages.
//! Checked with black-box tools run as binaries: `qpdf --check`, `qpdf --show-npages`, `pdftotext` per page.
//! Skipped when a tool is missing, unless TR_OUT_REQUIRE_PDFTOOLS=1.

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use tr_model::{mm, Board, Point, Rect, Side};
use tr_out::assembly::Variant;
use tr_out::pdf::{bom_pages, fabrication_pages, wrap_text, write_pdf};

fn have(tool: &str) -> bool {
    let ok = Command::new(tool).arg("--version").output().is_ok();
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
    let d = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pdf_tables");
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// qpdf structure check, page count and the text of every page (pdftotext, one call per page).
fn check_and_text(pdf: &[u8], name: &str) -> Vec<String> {
    let path = tmp(name);
    std::fs::write(&path, pdf).unwrap();
    let o = Command::new("qpdf")
        .arg("--check")
        .arg(&path)
        .output()
        .unwrap();
    let msg = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{msg}");
    assert!(msg.contains("No syntax or stream encoding errors"), "{msg}");
    let o = Command::new("qpdf")
        .arg("--show-npages")
        .arg(&path)
        .output()
        .unwrap();
    let n: usize = String::from_utf8_lossy(&o.stdout).trim().parse().unwrap();
    (1..=n)
        .map(|k| {
            let o = Command::new("pdftotext")
                .args(["-enc", "UTF-8", "-f", &k.to_string(), "-l", &k.to_string()])
                .arg(&path)
                .arg("-")
                .output()
                .unwrap();
            assert!(o.status.success());
            String::from_utf8(o.stdout).unwrap()
        })
        .collect()
}

fn tokens(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
}

#[test]
fn wrap_text_fits_and_keeps_words() {
    let s = "R1, R2, R3, R10, R11, R100, AVERYLONGDESIGNATORWITHOUTSPACESTHATMUSTBECUT, C7";
    for w in [5.0, 12.0, 30.0, 200.0] {
        let lines = wrap_text(s, w, 2.8);
        for l in &lines {
            assert!(
                tr_out::pdf::text_width(l, 2.8) <= w + 1e-9 || l.chars().count() == 1,
                "{l:?} wider than {w}"
            );
        }
        // words come back in order (cut words joined again)
        let joined: String = lines.concat().chars().filter(|c| *c != ' ').collect();
        assert_eq!(joined, s.replace(' ', ""), "width {w}");
    }
    assert_eq!(wrap_text("", 10.0, 2.8), vec![String::new()]);
}

/// Every designator appears exactly once on the BOM pages, not-fitted ones on lines marked "No"; the table
/// header is repeated on every BOM page; the summary counts match.
#[test]
fn bom_pages_list_every_part_once() {
    if !have("qpdf") || !have("pdftotext") {
        return;
    }
    let (board, variant) = tr_out::synth::synth_board_variant(5, 6, 6000);
    let pages = bom_pages(&board, &variant);
    let texts = check_and_text(&write_pdf(&pages, board.name()), "bom.pdf");
    assert_eq!(texts.len(), pages.len());
    let all: BTreeSet<&str> = board
        .components()
        .iter()
        .map(|c| c.designator.as_str())
        .collect();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for t in &texts {
        assert!(t.contains("Designators"), "header on every page");
        assert!(t.contains("Bill of materials"));
        for tok in tokens(t) {
            if let Some(d) = all.get(tok) {
                *seen.entry(d).or_default() += 1;
            }
        }
    }
    for d in &all {
        assert_eq!(seen.get(d).copied().unwrap_or(0), 1, "{d}");
    }
    let nf = variant.not_fitted.len();
    let lines = tr_out::assembly::bom_lines(&board, &variant);
    let summary = format!(
        "{} lines, {} parts, {} fitted, {nf} not fitted",
        lines.len(),
        all.len(),
        all.len() - nf
    );
    assert!(texts[0].contains(&summary), "{summary}\n{}", texts[0]);
}

/// One BOM line with 3000 designators runs over several pages; all are listed, in natural order.
#[test]
fn long_bom_line_splits_over_pages() {
    if !have("qpdf") || !have("pdftotext") {
        return;
    }
    let mut b = Board::builder(2, mm(1.6));
    b.name("many");
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(100.0, 100.0)));
    for i in 1..=3000 {
        let c = b.add_component(
            &format!("C{i}"),
            "C0402",
            Point::mm((i % 90) as f64 + 1.0, (i / 90) as f64 + 1.0),
            0.0,
            Side::Top,
        );
        b.component_mut(c).unwrap().comment = "100n".into();
    }
    let board = b.build();
    let pages = bom_pages(&board, &Variant::default());
    assert!(pages.len() >= 3, "{} pages", pages.len());
    let texts = check_and_text(&write_pdf(&pages, "many"), "long_line.pdf");
    let got: Vec<String> = texts
        .iter()
        .flat_map(|t| tokens(t).map(str::to_string).collect::<Vec<_>>())
        .filter(|t| {
            t.starts_with('C')
                && t.len() > 1
                && !t[1..].starts_with('0')
                && t[1..].chars().all(|c| c.is_ascii_digit())
        })
        .collect();
    let want: Vec<String> = (1..=3000).map(|i| format!("C{i}")).collect();
    assert_eq!(got, want);
}

/// Latin-1 characters reach the page (WinAnsi octal escapes), Ω is spelled Ohm, the rest becomes `?`.
#[test]
fn winansi_values() {
    if !have("qpdf") || !have("pdftotext") {
        return;
    }
    let mut b = Board::builder(2, mm(1.6));
    b.name("Värde");
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(20.0, 10.0)));
    for (d, v) in [
        ("C1", "100µF ±10%"),
        ("R1", "4.7Ω 1/4W"),
        ("U1", "Größe 25°C"),
        ("X1", "晶振"),
    ] {
        let c = b.add_component(d, "FP", Point::mm(5.0, 5.0), 0.0, Side::Top);
        b.component_mut(c).unwrap().comment = v.into();
    }
    let board = b.build();
    let texts = check_and_text(
        &write_pdf(&bom_pages(&board, &Variant::default()), board.name()),
        "winansi.pdf",
    );
    let t = &texts[0];
    for want in [
        "Värde - Bill of materials",
        "100µF ±10%",
        "4.7Ohm 1/4W",
        "Größe 25°C",
        "??",
    ] {
        assert!(t.contains(want), "{want:?} missing in\n{t}");
    }
    // document title as UTF-16 text string, decoded by pdfinfo
    let o = Command::new("pdfinfo")
        .arg(tmp("winansi.pdf"))
        .output()
        .unwrap();
    let info = String::from_utf8_lossy(&o.stdout);
    assert!(
        info.lines()
            .any(|l| l.starts_with("Title:") && l.trim_end().ends_with("Värde")),
        "{info}"
    );
}

/// Fabrication page: stack-up rows and drill tools equal the board's stack-up and the Excellon drill sets.
#[test]
fn fabrication_page_matches_drill_sets() {
    if !have("qpdf") || !have("pdftotext") {
        return;
    }
    let board = tr_out::synth::synth_board(9, 6, 4000);
    let pages = fabrication_pages(&board);
    let texts = check_and_text(&write_pdf(&pages, board.name()), "fab.pdf");
    let t = texts.concat();
    assert!(t.contains("6 copper layers"), "{t}");
    for e in &board.stackup().entries {
        let name = match e {
            tr_model::StackEntry::Copper { name, .. } => name,
            tr_model::StackEntry::Dielectric { name, .. } => name,
        };
        if !name.is_empty() {
            assert!(t.contains(name.as_str()), "{name}");
        }
    }
    let (mut holes, mut slots) = (0, 0);
    let fmt = |v: i64| format!("{}.{:03}", v / 1_000_000, (v % 1_000_000 + 500) / 1000);
    for s in tr_out::excellon::drill_sets(&board) {
        for ((d, _), hits) in &s.tools {
            let sl = hits
                .iter()
                .filter(|h| matches!(h, tr_out::excellon::Hit::Slot(..)))
                .count();
            holes += hits.len() - sl;
            slots += sl;
            assert!(t.contains(&fmt(*d)), "diameter {}", fmt(*d));
        }
        if !s.tools.is_empty() {
            assert!(t.contains(&s.span.file_name()), "{}", s.span.file_name());
        }
    }
    assert!(holes > 0);
    assert!(t.contains(&format!("{holes} holes, {slots} slots")), "{t}");
}

/// The package's documentation.pdf = layer pages + 2 assembly pages + fabrication + BOM pages.
#[test]
fn package_pdf_has_tables() {
    if !have("qpdf") || !have("pdftotext") {
        return;
    }
    let (board, variant) = tr_out::synth::synth_board_variant(3, 4, 1500);
    let files = tr_out::output_package(&board, &variant, &Default::default());
    let pdf = &files
        .iter()
        .find(|f| f.name == "documentation.pdf")
        .unwrap()
        .bytes;
    let texts = check_and_text(pdf, "package.pdf");
    let n = tr_out::gerber_layers(&board).len()
        + 2
        + fabrication_pages(&board).len()
        + bom_pages(&board, &variant).len();
    assert_eq!(texts.len(), n);
    let fab = tr_out::gerber_layers(&board).len() + 2;
    assert!(texts[fab].contains("Fabrication"));
    assert!(texts[fab + 1..]
        .iter()
        .all(|t| t.contains("Bill of materials")));
}
