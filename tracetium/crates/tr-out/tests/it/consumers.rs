//! Consumer contract: main's `tr-ui` already depends on this crate as a path dependency (`lanes/lout/tr-out`), so a
//! lane change to any item it calls breaks main's build.  This test pins exactly that surface (DESIGN §7a):
//!
//! 1. every function tr-ui calls, coerced to a function pointer with the signature tr-ui relies on (a signature
//!    change fails to compile here, inside the lane, before the sync task sees it);
//! 2. the struct literals tr-ui writes (`OutFile`, `GerberOptions`, `Variant`, `pdf::Page`) – adding a public field
//!    without a default would break them;
//! 3. the PDF resource contract with `tr-render::sheet_pdf`: foreign page content may use `BT /F1 <size> Tf … ET`
//!    (base-14 Helvetica, WinAnsi) and `write_pdf` must provide `/F1` on every page.  Checked with `qpdf --check` and
//!    `pdftotext` (opt-in like the other reader tests, `TR_OUT_REQUIRE_PDFTOOLS=1` makes it mandatory).
//!
//! When tr-ui starts using another item, add it here.

use std::process::Command;
use tr_model::{Board, Side};
use tr_out::assembly::{PnpOptions, Variant};
use tr_out::gerber::GerberOptions;
use tr_out::gerber::LayerImage;
use tr_out::netlist::Ipc356;
use tr_out::pdf::Page;
use tr_out::OutFile;

#[test]
fn tr_ui_signatures() {
    let _: fn(&Board, &GerberOptions) -> Vec<OutFile> = tr_out::fabrication_set;
    let _: fn(&Board, &[OutFile], &GerberOptions) -> OutFile = tr_out::gbrjob::gerber_job;
    let _: fn(&Board, &Variant, &PnpOptions) -> Vec<u8> = tr_out::assembly::pick_and_place_csv;
    let _: fn(&Board, &Variant) -> Vec<u8> = tr_out::assembly::bom_csv;
    #[cfg(feature = "xlsx")] // tr-ui builds with default features
    let _: fn(&Board, &Variant) -> Result<Vec<u8>, String> = tr_out::assembly::bom_xlsx;
    #[cfg(feature = "tgz")] // tr-ui builds with default features
    let _: fn(&Board, &tr_out::odbpp::OdbOptions) -> OutFile = tr_out::odbpp::odbpp_tgz;
    let _: fn(&Board) -> Ipc356 = tr_out::netlist::ipc356;
    let _: fn(&Board) -> Vec<u8> = tr_out::netlist::netlist_csv;
    let _: fn(&Board) -> LayerImage = tr_out::drillmap::drill_map_image;
    let _: fn(&mut LayerImage, &Board, &GerberOptions) -> Vec<u8> = tr_out::gerber::write_gerber;
    let _: fn(&Board) -> Vec<u8> = tr_out::pdf::documentation_pdf;
    let _: fn(&Board) -> Vec<Page> = tr_out::pdf::layer_pages;
    let _: fn(&Board, Side) -> Page = tr_out::pdf::assembly_page;
    let _: fn(&[Page], &str) -> Vec<u8> = tr_out::pdf::write_pdf;
    let _: fn(&Board, &Variant, &tr_out::ipc2581::Ipc2581Options) -> OutFile =
        tr_out::ipc2581::ipc2581_file;
    // Default options tr-ui passes as `&Default::default()` / `PnpOptions::default()`.
    let _ = tr_out::odbpp::OdbOptions::default();
    let _ = tr_out::ipc2581::Ipc2581Options::default();
    let _ = PnpOptions::default();
}

/// The struct literals and field reads tr-ui writes, on a small synthetic board – also proves the calls run.
#[test]
fn tr_ui_struct_literals_and_fields() {
    let board = tr_out::synth::synth_board(7, 4, 300);
    let variant = Variant {
        not_fitted: Default::default(),
    };
    let gopts = GerberOptions {
        software_version: "Tracetium test".to_string(),
        project_id: Some("consumer".to_string()),
        ..Default::default()
    };
    let mut f = tr_out::fabrication_set(&board, &gopts);
    let job = tr_out::gbrjob::gerber_job(&board, &f, &gopts);
    f.push(job);
    assert!(f.iter().any(|o| o.name.ends_with(".gbrjob")));
    let _pnp = OutFile {
        name: "Pick Place.csv".to_string(),
        bytes: tr_out::assembly::pick_and_place_csv(&board, &variant, &PnpOptions::default()),
        skipped: Vec::new(),
    };
    // tr-ui reads `clamped` as (&'static str, usize) pairs and `bytes` by value.
    let r = tr_out::netlist::ipc356(&board);
    let skipped: Vec<(&'static str, usize)> = r.clamped.iter().map(|(k, n)| (*k, *n)).collect();
    let _ = OutFile {
        name: "x.ipc".into(),
        bytes: r.bytes,
        skipped,
    };
    // tr-ui moves `img.skipped` into an `OutFile` after writing the drill drawing.
    let mut img = tr_out::drillmap::drill_map_image(&board);
    let bytes = tr_out::gerber::write_gerber(&mut img, &board, &gopts);
    let dd = OutFile {
        name: "Drill Drawing.gbr".into(),
        bytes,
        skipped: img.skipped.into_iter().collect(),
    };
    assert!(dd.bytes.ends_with(b"M02*\n"));
}

fn have(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd)
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// A schematic page as `tr-render::sheet_pdf` writes it (stroked geometry + `/F1` text) merged with board pages,
/// exactly the way tr-ui's project PDF does.
#[test]
fn foreign_page_content_with_f1_text() {
    let board = tr_out::synth::synth_board(3, 2, 200);
    let sheet = Page {
        w_mm: 297.0,
        h_mm: 210.0,
        content:
            "0 0 0 RG 0.5 w 10 10 m 200 10 l S BT /F1 12 Tf 20 100 Td (CONSUMER SHEET 1) Tj ET\n"
                .to_string(),
    };
    let mut pages = vec![sheet];
    pages.extend(tr_out::pdf::layer_pages(&board));
    pages.push(tr_out::pdf::assembly_page(&board, Side::Top));
    pages.push(tr_out::pdf::assembly_page(&board, Side::Bottom));
    let n_pages = pages.len();
    let bytes = tr_out::pdf::write_pdf(&pages, "consumer");
    let text = String::from_utf8_lossy(&bytes);
    // Every page object names /F1 in its resources (structural check, needs no tools).
    let page_objs = text.matches("/Type /Page ").count();
    assert_eq!(page_objs, n_pages, "one page object per page");
    let f1 = text.matches("/Resources << /Font << /F1 ").count();
    assert_eq!(f1, n_pages, "/F1 font resource on every page");
    assert!(
        text.contains("/BaseFont /Helvetica"),
        "base-14 Helvetica font object"
    );

    let tools = have("qpdf", &["--version"]) && have("pdftotext", &["-v"]);
    if !tools {
        assert!(
            std::env::var("TR_OUT_REQUIRE_PDFTOOLS").is_err(),
            "qpdf / pdftotext required but not installed"
        );
        eprintln!("SKIP: qpdf / pdftotext not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("tr_out_consumers_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("consumer.pdf");
    std::fs::write(&p, &bytes).unwrap();
    let o = Command::new("qpdf")
        .arg("--check")
        .arg(&p)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "qpdf --check: {}",
        String::from_utf8_lossy(&o.stdout)
    );
    let o = Command::new("pdftotext")
        .args(["-f", "1", "-l", "1"])
        .arg(&p)
        .arg("-")
        .output()
        .unwrap();
    assert!(o.status.success());
    let t = String::from_utf8_lossy(&o.stdout);
    assert!(
        t.contains("CONSUMER SHEET 1"),
        "sheet text extracted: {t:?}"
    );
    let o = Command::new("pdfinfo").arg(&p).output();
    if let Ok(o) = o {
        let info = String::from_utf8_lossy(&o.stdout);
        if let Some(l) = info.lines().find(|l| l.starts_with("Pages:")) {
            assert_eq!(
                l.split_whitespace().nth(1),
                Some(n_pages.to_string().as_str())
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
