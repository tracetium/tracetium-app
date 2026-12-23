//! Q-354 step 1: blank sheet / board texts and the new sheet symbol that links a child sheet into the root.

use std::path::{Path, PathBuf};
use tr_io_kicad::blank::{
    board_text, sheet_text, with_sheet_symbol, BOARD_VERSIONS, FILE_BELOW, NAME_ABOVE,
};
use tr_io_kicad::num::mm_to_coord;
use tr_io_kicad::pcb_read::read_pcb_bytes;
use tr_io_kicad::project::read_design;
use tr_io_kicad::sch_read::read_sch_bytes;
use tr_io_kicad::sch_write::patch;
use tr_io_kicad::sexpr::Doc;
use tr_model::sch::SchKind;

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel)
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "tr-io-kicad-blank-{tag}-{}-{}",
        std::process::id(),
        tr_io_kicad::sch_write::new_uuid()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn blank_sheets_read_back_empty_in_both_dialects() {
    for version in [20_230_121, 20_231_120, 20_260_306] {
        let uuid = "10000000-0000-4000-8000-00000000c0de";
        let text = sheet_text(uuid, version).unwrap();
        let f = read_sch_bytes("Sheet2.kicad_sch", text.clone().into_bytes()).unwrap();
        assert_eq!(f.version, version);
        assert_eq!(f.uuid, uuid);
        // only the sheet record itself (no list in the file)
        let kinds: Vec<_> = f.sheet.objects.iter().map(|o| o.kind).collect();
        assert_eq!(kinds, vec![SchKind::Sheet], "{version}");
        assert!(f.lib.is_empty());
        // nothing to change: the writer gives the same bytes back
        assert_eq!(patch(&f, &f.sheet).unwrap().text, text);
    }
    // 6.0 keeps its annotation in the root sheet: not written
    assert!(sheet_text("x", 20_211_123).is_err());
}

#[test]
fn blank_boards_read_back_empty() {
    for version in BOARD_VERSIONS {
        let text = board_text(version).unwrap();
        let f = read_pcb_bytes("board", text.into_bytes()).unwrap();
        assert_eq!(f.version, version);
        assert!(f.links.is_empty(), "{version}: {} objects", f.links.len());
        assert!(f.layers.len() >= 2, "{version}: layer table");
    }
    assert!(board_text(20_241_229).is_err());
}

/// The field offsets written for a new sheet symbol are the ones the fixtures' sheet symbols carry.
#[test]
fn field_offsets_are_the_fixture_sheet_symbols_own() {
    for rel in ["demo7/demo.kicad_sch", "demo10/demo.kicad_sch"] {
        let doc = Doc::parse(std::fs::read_to_string(fixture(rel)).unwrap()).unwrap();
        let src = doc.src();
        let sheet = doc.root().unwrap().children(src, "sheet").next().unwrap();
        let c = |n: &tr_io_kicad::sexpr::Node, i| mm_to_coord(&n.arg(src, i).unwrap()).unwrap();
        let at = sheet.child(src, "at").unwrap();
        let size = sheet.child(src, "size").unwrap();
        let (y, h) = (c(at, 1), c(size, 1));
        let field_y = |name: &str| {
            let p = sheet
                .children(src, "property")
                .find(|p| p.arg(src, 0).as_deref() == Some(name))
                .unwrap();
            c(p.child(src, "at").unwrap(), 1)
        };
        assert_eq!(
            y - field_y("Sheetname"),
            mm_to_coord(NAME_ABOVE).unwrap(),
            "{rel}"
        );
        assert_eq!(
            field_y("Sheetfile") - (y + h),
            mm_to_coord(FILE_BELOW).unwrap(),
            "{rel}"
        );
    }
}

/// Fixture root + new sheet symbol + blank child: the design lists the child under the new symbol's uuid, the
/// root's other bytes are unchanged and the new root saves unchanged through the writer (fields round-trip).
#[test]
fn a_new_sheet_symbol_links_a_blank_child_into_the_design() {
    for (dir, project) in [("demo7", "demo"), ("demo10", "demo"), ("inst10", "demo")] {
        let tmp = scratch(dir);
        for f in ["demo.kicad_sch", "load.kicad_sch"] {
            std::fs::copy(fixture(&format!("{dir}/{f}")), tmp.join(f)).unwrap();
        }
        let before = std::fs::read_to_string(tmp.join("demo.kicad_sch")).unwrap();
        let root = read_sch_bytes("demo.kicad_sch", before.clone().into_bytes()).unwrap();
        let symbols_before = root.sheet.of_kind(SchKind::SheetSymbol).count();
        let added = with_sheet_symbol(&root, project, "Sheet2", "Sheet2.kicad_sch").unwrap();
        // only the new list was added: the text without it is the old file, byte for byte
        let mut doc = Doc::parse(added.text.clone()).unwrap();
        let src = doc.src().to_owned();
        let items = doc.root_mut().unwrap().items_mut().unwrap();
        let k = items
            .iter()
            .position(|n| {
                n.is(&src, "sheet")
                    && n.child(&src, "uuid")
                        .and_then(|u| u.arg(&src, 0))
                        .is_some_and(|v| v == added.uuid)
            })
            .expect("the new sheet symbol");
        items.remove(k);
        let stripped = doc.write();
        assert_eq!(stripped, before, "{dir}: other bytes unchanged");

        std::fs::write(tmp.join("demo.kicad_sch"), &added.text).unwrap();
        let child_uuid = tr_io_kicad::sch_write::new_uuid();
        std::fs::write(
            tmp.join("Sheet2.kicad_sch"),
            sheet_text(&child_uuid, root.version).unwrap(),
        )
        .unwrap();

        let fresh = read_sch_bytes("demo.kicad_sch", added.text.clone().into_bytes()).unwrap();
        assert_eq!(
            fresh.sheet.of_kind(SchKind::SheetSymbol).count(),
            symbols_before + 1
        );
        assert!(fresh
            .sheet
            .of_kind(SchKind::SheetName)
            .any(|o| o.text == "Sheet2"));
        assert!(fresh
            .sheet
            .of_kind(SchKind::SheetFileName)
            .any(|o| o.text == "Sheet2.kicad_sch"));
        assert_eq!(
            patch(&fresh, &fresh.sheet).unwrap().text,
            added.text,
            "{dir}: the writer keeps the new symbol byte for byte"
        );

        let design = read_design(&tmp.join("demo.kicad_sch")).unwrap();
        let child = design
            .iter()
            .find(|s| s.doc == "Sheet2.kicad_sch")
            .expect("child listed");
        assert!(child.file.is_ok(), "{dir}: {:?}", child.file.as_ref().err());
        assert_eq!(child.chains, vec![format!("/{}", added.uuid)], "{dir}");
        assert_eq!(added.page, (symbols_before + 2).to_string());
        // the old children still load
        assert!(design
            .iter()
            .any(|s| s.doc == "load.kicad_sch" && s.file.is_ok()));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

#[test]
fn a_sheet_symbol_on_an_empty_root_goes_to_the_fixed_spot() {
    let text = sheet_text("10000000-0000-4000-8000-0000000000e1", 20_260_306).unwrap();
    let root = read_sch_bytes("p.kicad_sch", text.into_bytes()).unwrap();
    let added = with_sheet_symbol(&root, "p", "Sheet1", "Sheet1.kicad_sch").unwrap();
    assert!(
        added.text.contains("\t\t(at 25.4 25.4)\n"),
        "{}",
        added.text
    );
    assert_eq!(added.page, "2");
    let fresh = read_sch_bytes("p.kicad_sch", added.text.clone().into_bytes()).unwrap();
    assert_eq!(fresh.sheet.of_kind(SchKind::SheetSymbol).count(), 1);
    assert_eq!(patch(&fresh, &fresh.sheet).unwrap().text, added.text);
}

#[test]
fn a_format_6_root_is_refused() {
    let text = std::fs::read_to_string(fixture("demo7/demo.kicad_sch"))
        .unwrap()
        .replacen("(version 20230121)", "(version 20211123)", 1);
    let root = read_sch_bytes("demo.kicad_sch", text.into_bytes()).unwrap();
    let e = with_sheet_symbol(&root, "demo", "Sheet2", "Sheet2.kicad_sch").unwrap_err();
    assert!(e.contains("6.0"), "{e}");
}
