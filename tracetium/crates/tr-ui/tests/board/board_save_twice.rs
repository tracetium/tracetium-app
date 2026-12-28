//! A board that is saved, then saved again without being closed: whatever the first save wrote, the second one compares
//! the same objects. Reported sequence: a polygon pour without copper, Save, Save – refused with "rule "Clearance":
//! record differs after writing", because the new pour moved the object ids of every rule behind it in the file.
use tr_model::units::{mil, Point};
use tr_model::{BoardBuilder, Contour, Layer, ObjectId};
use tr_ui::project::OpenProject;

const DOC: &str = "Demo.PcbDoc";

fn open(tag: &str) -> (OpenProject, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-save-twice-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut p = OpenProject::open(&prj).unwrap();
    p.load_board(DOC).as_ref().unwrap();
    (p, dir)
}

fn add_pour(b: &mut BoardBuilder, x: f64, net: Option<tr_model::NetId>) {
    let at = |dx: f64, dy: f64| Point::new(mil(x + dx), mil(100.0 + dy));
    let outline = Contour::from_points([at(0., 0.), at(50., 0.), at(50., 50.), at(0., 50.)]);
    let name = format!("Pour{x}");
    b.add_polygon(&name, Layer::Copper(0), outline, net, Default::default());
}

/// The board in memory has every object under the id the file gives it, with the same values.
fn assert_as_on_disk(p: &mut OpenProject, dir: &std::path::Path, step: &str) {
    let bytes = std::fs::read(dir.join(DOC)).unwrap();
    let (disk, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(DOC, &bytes).unwrap();
    let mem = &p.board_editor(DOC).unwrap().board;
    for id in 0..disk.next_id().max(mem.next_id()) {
        let id = ObjectId(id);
        assert_eq!(mem.kind_of(id), disk.kind_of(id), "{step}: {id:?}");
    }
    let diff = tr_io_refeda::pcbwrite::board_difference_by_value(mem, &disk);
    assert_eq!(diff, None, "{step}");
}

#[test]
fn a_new_pour_without_copper_can_be_saved_again_and_edited_further() {
    let (mut p, dir) = open("pour");
    for x in [600.0, 700.0] {
        let ed = p.board_editor(DOC).unwrap();
        ed.edit_with("Place Polygon Pour", |b| add_pour(b, x, None));
        let said = p.save_board(DOC).unwrap();
        assert!(said.contains("1 added"), "{said}");
        assert_as_on_disk(&mut p, &dir, "first save");
        let said = p.save_board(DOC).unwrap();
        assert!(said.contains("(0 objects changed)"), "{said}");
        // a rule behind the pour in the file: the edit reaches that rule and no other
        let ed = p.board_editor(DOC).unwrap();
        let rule = |b: &tr_model::Board| b.rules().iter().find(|r| r.name == "Width").unwrap().id;
        let id = rule(&ed.board);
        let note = format!("after {x}");
        ed.edit_with("Rule", |b| assert!(b.set_rule_param(id, "COMMENT", &note)));
        p.save_board(DOC).unwrap();
        assert_as_on_disk(&mut p, &dir, "rule edited");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_net_saved_together_with_a_pour_change_leaves_the_next_save_possible() {
    let (mut p, dir) = open("net");
    let ed = p.board_editor(DOC).unwrap();
    ed.edit_with("Place Polygon Pour", |b| add_pour(b, 600.0, None));
    p.save_board(DOC).unwrap();
    // the new net is a record of its own, the pour keeps its record: both belong to one save
    let ed = p.board_editor(DOC).unwrap();
    let pour = ed.board.polygons().iter().last().unwrap().id;
    ed.edit_with("Net", |b| {
        let net = b.net("ADDED");
        b.polygon_mut(pour).unwrap().net = Some(net);
    });
    let said = p.save_board(DOC).unwrap();
    assert!(said.contains("1 added"), "{said}");
    assert_as_on_disk(&mut p, &dir, "net added");
    p.save_board(DOC).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_save_that_moves_no_object_keeps_the_undo_history() {
    let (mut p, dir) = open("undo");
    let ed = p.board_editor(DOC).unwrap();
    let id = ed.board.rules().iter().next().unwrap().id;
    ed.edit_with("Rule", |b| assert!(b.set_rule_param(id, "COMMENT", "x")));
    let depth = ed.undo_depth();
    p.save_board(DOC).unwrap();
    assert_eq!(p.board_editor(DOC).unwrap().undo_depth(), depth);
    let _ = std::fs::remove_dir_all(&dir);
}
