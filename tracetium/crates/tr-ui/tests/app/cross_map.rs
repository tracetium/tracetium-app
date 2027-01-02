//! QUEUE Q-233, step 1: the sheet ↔ board mapping of the open project ([`tr_ui::cross_map`]) – what it says on the
//! sample project and on the KiCad fixture project, and that it is made again exactly when something it was made
//! from changed.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tr_conn::cross::CrossMap;
use tr_model::sch::{SchId, SchKind};
use tr_ui::project::OpenProject;

const BOARD: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

fn sample(tag: &str) -> (OpenProject, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-crossmap-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    (OpenProject::open(&prj).unwrap(), dir)
}

fn map(p: &mut OpenProject) -> Arc<CrossMap> {
    p.cross_map(BOARD).unwrap()
}

fn sheet_part(p: &OpenProject, doc: &str, designator: &str) -> SchId {
    let sh = &p.sheets[doc].as_ref().unwrap().sheet;
    sh.of_kind(SchKind::Designator)
        .find(|o| o.text == designator)
        .and_then(|o| o.owner)
        .unwrap()
}

fn board_part(p: &OpenProject, board: &str, designator: &str) -> tr_model::ComponentId {
    let b = p.boards[board].as_ref().ok().unwrap().board();
    let c = b.components().iter().find(|c| c.designator == designator);
    c.unwrap().id
}

#[test]
fn the_sample_part_its_pins_and_nets_lead_to_the_board_and_back() {
    let (mut p, dir) = sample("both");
    let m = map(&mut p);
    let (part, comp) = (sheet_part(&p, CHILD, "R1"), board_part(&p, BOARD, "R1"));
    assert_eq!(m.components_of_part(CHILD, part), [comp]);
    assert_eq!(m.parts_of_component(comp), [(CHILD.to_string(), part)]);
    let sh = &p.sheets[CHILD].as_ref().unwrap().sheet;
    let b = p.boards[BOARD].as_ref().ok().unwrap().board();
    for (pin, net) in [("1", "GND"), ("2", "SIG")] {
        let pin_id = sh
            .children(part)
            .find(|o| o.kind == SchKind::Pin && o.text == pin)
            .unwrap()
            .id;
        let pad = b.pads_of(comp).find(|x| x.name == pin).unwrap();
        assert_eq!(m.pads_of_pin(CHILD, pin_id), [pad.id]);
        assert_eq!(m.pins_of_pad(pad.id), [(CHILD.to_string(), pin_id)]);
        assert_eq!(m.nets_of_object(CHILD, pin_id), [net]);
        assert_eq!(b.net_name(m.board_net(net)), Some(net));
        assert_eq!(pad.net, m.board_net(net));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_mapping_is_kept_until_a_sheet_or_the_board_changes() {
    let (mut p, dir) = sample("kept");
    let first = map(&mut p);
    assert!(Arc::ptr_eq(&first, &map(&mut p)), "nothing changed");
    let part = sheet_part(&p, CHILD, "R1");
    let comp = board_part(&p, BOARD, "R1");
    // an edit of a sheet, its undo and its redo
    let ed = p.editor(CHILD).unwrap();
    ed.delete(&[part], "Delete");
    let gone = map(&mut p);
    assert!(gone.components_of_part(CHILD, part).is_empty());
    assert!(gone.parts_of_component(comp).is_empty());
    assert!(p.editor(CHILD).unwrap().undo());
    assert_eq!(*map(&mut p), *first);
    assert!(p.editor(CHILD).unwrap().redo());
    assert_eq!(*map(&mut p), *gone);
    assert!(p.editor(CHILD).unwrap().undo());
    let back = map(&mut p);
    assert!(Arc::ptr_eq(&back, &map(&mut p)));
    // the same on the board
    p.board_editor(BOARD).unwrap().edit_with("ECO", |b| {
        b.remove(tr_model::ObjectId::from(comp));
    });
    assert!(map(&mut p).components_of_part(CHILD, part).is_empty());
    assert!(p.board_editor(BOARD).unwrap().undo());
    assert_eq!(*map(&mut p), *first);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_sheet_read_again_from_disk_at_the_same_revision_is_a_new_sheet() {
    let (mut p, dir) = sample("reload");
    let first = map(&mut p);
    let part = sheet_part(&p, CHILD, "R1");
    let revision = p.editor(CHILD).unwrap().revision;
    // the file changes, the kept mapping is still the one of the sheet before
    p.editor(CHILD).unwrap().delete(&[part], "Delete");
    p.save(CHILD).unwrap();
    p.sheets.remove(CHILD);
    p.load(CHILD).unwrap();
    assert_eq!(p.editor(CHILD).unwrap().revision, revision);
    let now = map(&mut p);
    assert!(!Arc::ptr_eq(&first, &now));
    assert!(now
        .parts_of_component(board_part(&p, BOARD, "R1"))
        .is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn project_options_and_board_level_designators_make_a_new_mapping() {
    let (mut p, dir) = sample("options");
    let first = map(&mut p);
    let text = std::fs::read_to_string(&p.file).unwrap();
    std::fs::write(
        &p.file,
        text.replace("[Design]\r\n", "[Design]\r\nHierarchyMode=3\r\n"),
    )
    .unwrap();
    let second = map(&mut p);
    assert!(!Arc::ptr_eq(&first, &second));
    std::fs::write(
        tr_ui::syncopts::annotation_file_of(&p.file),
        "\\CHILDSHT\\ABCDEFGH=R77\r\n",
    )
    .unwrap();
    let third = map(&mut p);
    assert!(!Arc::ptr_eq(&second, &third));
    // the part keeps its component and its pads under the other designator
    let part = sheet_part(&p, CHILD, "R1");
    assert_eq!(
        third.components_of_part(CHILD, part),
        [board_part(&p, BOARD, "R1")]
    );
    assert_eq!(first.objects_of_net("GND"), third.objects_of_net("GND"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_sheet_or_board_that_does_not_load_is_an_error_not_a_mapping_without_it() {
    let (mut p, dir) = sample("broken");
    std::fs::write(dir.join(CHILD), b"no sheet").unwrap();
    assert!(p.cross_map(BOARD).unwrap_err().contains(CHILD));
    let (mut p, dir2) = sample("noboard");
    std::fs::remove_file(dir2.join(BOARD)).unwrap();
    assert!(p.cross_map(BOARD).unwrap_err().contains(BOARD));
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir2);
}

#[test]
fn the_warnings_of_a_damaged_sheet_stay_with_the_kept_mapping() {
    let (mut p, dir) = sample("damaged");
    assert!(map(&mut p).warnings().is_empty());
    let part = sheet_part(&p, CHILD, "R1");
    let ed = p.editor(CHILD).unwrap();
    let pins: Vec<SchId> = ed
        .sheet
        .children(part)
        .filter(|o| o.kind == SchKind::Pin)
        .map(|o| o.id)
        .collect();
    for pin in pins {
        // one of the two pins ends above and one below: one end is outside the range
        ed.modify(pin, "damage", |o| {
            o.location = tr_model::Point::new(i64::MAX, i64::MAX)
        });
    }
    let first = map(&mut p);
    assert!(
        first.warnings().iter().any(|w| w.contains("of R1")),
        "{:?}",
        first.warnings()
    );
    let kept = map(&mut p);
    assert!(Arc::ptr_eq(&first, &kept));
    assert_eq!(kept.warnings(), first.warnings());
    let _ = std::fs::remove_dir_all(dir);
}

/// The two-sheet KiCad project of the tr-io-kicad fixtures and its board: R1 and R2 are on both, H1 and J1 on the
/// board only (the change order of tests/app/eco_kicad.rs says the same).
#[test]
fn a_kicad_project_maps_by_its_symbol_links_and_net_names() {
    let dir = std::env::temp_dir().join(format!("tr-ui-crossmap-kicad-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures");
    for (from, to) in [
        ("demo7/demo.kicad_sch", "demo.kicad_sch"),
        ("demo7/load.kicad_sch", "load.kicad_sch"),
        ("board7/board.kicad_pcb", "demo.kicad_pcb"),
    ] {
        std::fs::copy(src.join(from), dir.join(to)).unwrap();
    }
    std::fs::write(dir.join("demo.kicad_pro"), "{}\n").unwrap();
    let mut p = OpenProject::open(&dir.join("demo.kicad_pro")).unwrap();
    let board = "demo.kicad_pcb";
    let m = p.cross_map(board).unwrap();
    for des in ["R1", "R2"] {
        let c = board_part(&p, board, des);
        let [(doc, part)] = m.parts_of_component(c) else {
            panic!("{des}: {:?}", m.parts_of_component(c));
        };
        assert_eq!(sheet_part(&p, doc, des), *part);
        assert_eq!(m.components_of_part(doc, *part), [c]);
        let b = p.boards[board].as_ref().ok().unwrap().board();
        for pad in b.pads_of(c) {
            let [(doc, pin)] = m.pins_of_pad(pad.id) else {
                panic!("{des}-{}: {:?}", pad.name, m.pins_of_pad(pad.id));
            };
            let o = p.sheets[doc].as_ref().unwrap().sheet.get(*pin).unwrap();
            assert_eq!((o.kind, &o.text), (SchKind::Pin, &pad.name));
        }
    }
    for des in ["H1", "J1"] {
        assert!(m.parts_of_component(board_part(&p, board, des)).is_empty());
    }
    assert!(m.board_net("GND").is_some());
    assert!(!m.objects_of_net("GND").is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
