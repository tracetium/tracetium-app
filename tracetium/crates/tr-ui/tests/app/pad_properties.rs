//! Layer, shape, size and hole of a pad in Properties: a pad of a footprint, a free pad of a board, several pads at
//! once and the pad Place › Pad is about to place; a component's pad shows them as text. File › Save writes the change
//! and the file reads back with it.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mm, to_mm, Point};
use tr_model::{HoleKind, Layer, ObjectId, Pad, PadShape, PadShapeKind, PadStack};
use tr_ui::{Tool, TracetiumApp};

type App = Harness<'static, TracetiumApp>;

const FOOTPRINT: &str = "Sample.PcbLib|R0603";
const EMPTY: &str = "Sample.PcbLib|PCBComponent_1";
const BOARD: &str = "Demo.PcbDoc";

fn temp_dir(name: &str) -> std::path::PathBuf {
    let thread = std::thread::current().id();
    std::env::temp_dir().join(format!(
        "tr-ui-padprops-{name}-{}-{thread:?}",
        std::process::id()
    ))
}

fn open(prj: &std::path::Path) -> App {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn click(h: &mut App, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

/// Opens `doc` of Sample.PcbLib the way a user does: Projects, the library, Edit Footprint of its first footprint.
fn edit_first_footprint(h: &mut App) {
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.PcbLib").rect().center();
    h.hover_at(at);
    h.run();
    h.run_steps(150);
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.step();
    h.run();
    h.get_by_label("Edit Footprint").click();
    h.run();
    h.run();
}

/// A field below the fold scrolls into view, which takes more frames than `run` allows.
fn settle(h: &mut App) {
    h.run_steps(40);
}

/// The text field right of the label `label`.
fn field_at(h: &App, label: &str) -> egui::Pos2 {
    let rows: Vec<egui::Rect> = h.query_all(by().label(label)).map(|n| n.rect()).collect();
    h.query_all(by().role(Role::TextInput))
        .map(|n| n.rect())
        .find(|f| {
            rows.iter()
                .any(|l| f.left() >= l.right() - 1.0 && f.y_range().contains(l.center().y))
        })
        .unwrap_or_else(|| panic!("a text field right of {label:?}"))
        .center()
}

fn field(h: &App, label: &str) -> String {
    let at = field_at(h, label);
    let n = h
        .query_all(by().role(Role::TextInput))
        .find(|n| n.rect().contains(at));
    n.and_then(|n| n.value()).unwrap_or_default()
}

fn set_field(h: &mut App, label: &str, new: &str) {
    let at = field_at(h, label);
    let old = field(h, label);
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.rect().contains(at))
        .unwrap()
        .focus();
    settle(h);
    h.key_press(egui::Key::End);
    for _ in old.chars() {
        h.key_press(egui::Key::Backspace);
    }
    settle(h);
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    settle(h);
    h.key_press(egui::Key::Enter);
    settle(h);
    settle(h);
}

fn pick(h: &mut App, shown: &str, item: &str) {
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(shown))
        .unwrap_or_else(|| panic!("a list showing {shown:?}"));
    let at = combo.rect().center();
    combo.click();
    settle(h);
    h.query_all(by().label(item))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("the entry {item:?}"))
        .click();
    settle(h);
    settle(h);
}

/// The list right of the label `label`: its place and what it shows.
fn combo_beside(h: &App, label: &str) -> (egui::Pos2, String) {
    let l = h.get_by_label(label).rect();
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.rect().left() >= l.right() - 1.0 && n.rect().y_range().contains(l.center().y))
        .map(|n| (n.rect().center(), n.value().unwrap_or_default()))
        .unwrap_or_else(|| panic!("a list right of {label:?}"))
}

fn pick_beside(h: &mut App, label: &str, item: &str) {
    let (at, _) = combo_beside(h, label);
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.rect().contains(at))
        .unwrap()
        .click();
    settle(h);
    h.query_all(by().label(item))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("the entry {item:?}"))
        .click();
    settle(h);
}

fn board(h: &App, doc: &str) -> tr_model::Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[doc].as_ref().unwrap().board().clone()
}

fn select(h: &mut App, doc: &str, ids: Vec<ObjectId>) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(doc.into(), ids);
    h.run();
}

fn save(h: &mut App, over: egui::Pos2, message: &str) {
    h.hover_at(over);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let said = &h.state().messages;
    assert!(said.iter().any(|m| m.starts_with(message)), "{said:?}");
}

/// Copper layer (`None` = all of them), shape, size in micrometres and hole in micrometres.
type Facts = (Option<Layer>, PadShapeKind, (i64, i64), Option<i64>);

fn facts(p: &Pad) -> Facts {
    let um = |v: i64| (to_mm(v) * 1000.0).round() as i64;
    let (layer, shape) = match &p.stack {
        PadStack::Smd { layer, shape } => (Some(*layer), shape),
        PadStack::Through { top, .. } => (None, top),
    };
    let PadShape::Simple {
        kind,
        size_x,
        size_y,
        ..
    } = shape
    else {
        panic!("a plain shape: {shape:?}")
    };
    let hole = p.hole.as_ref().map(|h| um(h.diameter));
    (layer, *kind, (um(*size_x), um(*size_y)), hole)
}

fn pad_named<'a>(b: &'a tr_model::Board, name: &str) -> &'a Pad {
    b.pads().iter().find(|p| p.name == name).expect(name)
}

fn saved_footprint(lib: &std::path::Path, name: &str) -> tr_model::Board {
    let all = tr_io_refeda::pcblib::read_pcblib(lib).unwrap();
    all.into_iter().find(|f| f.name == name).unwrap().board
}

#[test]
fn a_footprint_pad_changes_layer_shape_size_and_hole_in_properties() {
    let dir = temp_dir("footprint");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let lib = prj.with_file_name("Sample.PcbLib");
    let mut h = open(&prj);
    edit_first_footprint(&mut h);
    let id = pad_named(&board(&h, FOOTPRINT), "1").id;
    let other = facts(pad_named(&board(&h, FOOTPRINT), "2"));
    select(&mut h, FOOTPRINT, vec![id.into()]);
    let start = facts(pad_named(&board(&h, FOOTPRINT), "1"));
    assert_eq!(start.0, Some(Layer::Copper(0)), "the sample pad is SMD");

    set_field(&mut h, "X Size", "0.9mm");
    set_field(&mut h, "Y Size", "40mil");
    let now = facts(pad_named(&board(&h, FOOTPRINT), "1"));
    assert_eq!(now.2, (900, 1016));
    let shown = h
        .query_all(by().role(Role::ComboBox))
        .filter_map(|n| n.value())
        .find(|v| ["Round", "Rectangular", "Rounded Rectangle", "Octagonal"].contains(&v.as_str()))
        .expect("the shape of the pad");
    if shown != "Rounded Rectangle" {
        pick(&mut h, &shown, "Rounded Rectangle");
    }
    set_field(&mut h, "Corner Radius", "30");
    pick(&mut h, "Top Layer", "Multi-Layer");
    set_field(&mut h, "Hole Size", "0.5mm");
    let want = (
        None,
        PadShapeKind::RoundedRect { radius_pct: 30 },
        (900, 1016),
        Some(500),
    );
    assert_eq!(facts(pad_named(&board(&h, FOOTPRINT), "1")), want);

    // a value that is no length is refused and changes nothing
    set_field(&mut h, "X Size", "wide");
    assert_eq!(facts(pad_named(&board(&h, FOOTPRINT), "1")), want);
    h.key_press(egui::Key::Escape);
    h.run();

    let view = h.state().project.as_ref().unwrap().views[FOOTPRINT];
    save(&mut h, view.to_screen(Point::ORIGIN), "Saved R0603 in");
    let read = saved_footprint(&lib, "R0603");
    assert_eq!(facts(pad_named(&read, "1")), want);
    assert_eq!(
        facts(pad_named(&read, "2")),
        other,
        "the other pad is as before"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_footprint_pad_gets_a_slot_in_properties() {
    let dir = temp_dir("slot");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let lib = prj.with_file_name("Sample.PcbLib");
    let mut h = open(&prj);
    edit_first_footprint(&mut h);
    let id = pad_named(&board(&h, FOOTPRINT), "1").id;
    select(&mut h, FOOTPRINT, vec![id.into()]);
    set_field(&mut h, "X Size", "1mm");
    set_field(&mut h, "Y Size", "2mm");
    pick(&mut h, "Top Layer", "Multi-Layer");
    set_field(&mut h, "Hole Size", "0.5mm");
    assert!(h.query_by_label("Slot Length").is_none());
    assert_eq!(combo_beside(&h, "Hole Shape").1, "Round");
    pick_beside(&mut h, "Hole Shape", "Slot");
    // it lies along the longer side of the pad
    assert_eq!(field(&h, "Slot Length"), "1mm");
    assert_eq!(field(&h, "Slot Rotation"), "90");
    let hole = |h: &App| pad_named(&board(h, FOOTPRINT), "1").hole.unwrap();
    let um = |v: i64| (to_mm(v) * 1000.0).round() as i64;
    let is = |k: HoleKind, len: i64, deg: f64| matches!(k, HoleKind::Slot { length, rotation } if um(length) == len && rotation == deg);
    set_field(&mut h, "Slot Length", "1.3mm");
    set_field(&mut h, "Slot Rotation", "85.5°");
    assert!(is(hole(&h).kind, 1300, 85.5), "{:?}", hole(&h));
    // shorter than wide, or wider than long, is refused
    set_field(&mut h, "Hole Size", "1.4mm");
    set_field(&mut h, "Slot Length", "0.4mm");
    let left = hole(&h);
    assert!(
        is(left.kind, 1300, 85.5) && um(left.diameter) == 500,
        "{left:?}"
    );

    let view = h.state().project.as_ref().unwrap().views[FOOTPRINT];
    save(&mut h, view.to_screen(Point::ORIGIN), "Saved R0603 in");
    let read = saved_footprint(&lib, "R0603");
    let p = pad_named(&read, "1");
    assert!(is(p.hole.unwrap().kind, 1300, 85.5), "{:?}", p.hole);

    let id = pad_named(&board(&h, FOOTPRINT), "1").id;
    select(&mut h, FOOTPRINT, vec![id.into()]);
    settle(&mut h);
    pick_beside(&mut h, "Hole Shape", "Round");
    assert_eq!(hole(&h).kind, HoleKind::Round);
    assert!(h.query_by_label("Slot Length").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_pads_change_together_and_one_undo_brings_both_back() {
    let dir = temp_dir("several");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut h = open(&prj);
    edit_first_footprint(&mut h);
    let before = board(&h, FOOTPRINT);
    let ids = before.pads().iter().map(|p| p.id.into()).collect();
    select(&mut h, FOOTPRINT, ids);
    set_field(&mut h, "X Size", "1.1mm");
    pick(&mut h, "Top Layer", "Bottom Layer");
    let after = board(&h, FOOTPRINT);
    for name in ["1", "2"] {
        let y = facts(pad_named(&before, name)).2 .1;
        let f = facts(pad_named(&after, name));
        assert_eq!((f.2, f.3), ((1100, y), None), "pad {name}");
        assert_ne!(f.0, Some(Layer::Copper(0)), "pad {name}");
    }
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(FOOTPRINT).unwrap();
    assert_eq!(ed.undo_depth(), 2, "one step for each field");
    ed.undo();
    ed.undo();
    let back = board(&h, FOOTPRINT);
    for name in ["1", "2"] {
        assert_eq!(
            facts(pad_named(&back, name)),
            facts(pad_named(&before, name))
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_first_pad_of_an_empty_footprint_can_be_a_surface_pad() {
    let dir = temp_dir("empty");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let lib = prj.with_file_name("Sample.PcbLib");
    let bytes = tr_io_refeda::pcblib::new_pcblib_bytes("PCBComponent_1").unwrap();
    std::fs::write(&lib, bytes).unwrap();
    let mut h = open(&prj);
    edit_first_footprint(&mut h);
    let view = h.state().project.as_ref().unwrap().views[EMPTY];
    let spot = view.to_screen(Point::ORIGIN);
    click(&mut h, spot);
    for k in [egui::Key::P, egui::Key::P] {
        h.key_press(k);
        h.run();
    }
    assert_eq!(h.state().tool, Some(Tool::BoardPad));
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.state().placement_paused);
    pick(&mut h, "Multi-Layer", "Top Layer");
    pick(&mut h, "Round", "Rectangular");
    set_field(&mut h, "X Size", "0.6mm");
    set_field(&mut h, "Y Size", "1.2mm");
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, spot);
    // Tab again: the next pad starts as the last one and can differ from it
    h.key_press(egui::Key::Tab);
    h.run();
    assert_eq!(field(&h, "Y Size"), "1.2mm");
    set_field(&mut h, "Y Size", "0.8mm");
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, view.to_screen(Point::new(mm(1.5), 0)));
    h.key_press(egui::Key::Escape);
    h.run();
    save(&mut h, spot, "Saved PCBComponent_1 in");
    let read = saved_footprint(&lib, "PCBComponent_1");
    let top = Some(Layer::Copper(0));
    let rect = PadShapeKind::Rect;
    assert_eq!(read.pads().len(), 2);
    let (one, two) = (pad_named(&read, "1"), pad_named(&read, "2"));
    assert_eq!(facts(one), (top, rect, (600, 1200), None));
    assert_eq!(facts(two), (top, rect, (600, 800), None));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_surface_pad_is_placed_on_a_board_and_edited_there() {
    let dir = temp_dir("board");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut h = open(&prj);
    h.state_mut().open_document(BOARD);
    h.run();
    let view = h.state().project.as_ref().unwrap().views[BOARD];
    let at = view.to_screen(Point::new(mm(8.0), mm(27.0)));
    let count = board(&h, BOARD).pads().len();
    h.hover_at(at);
    h.run();
    for k in [egui::Key::P, egui::Key::P, egui::Key::Tab] {
        h.key_press(k);
        h.run();
    }
    assert!(h.state().placement_paused);
    set_field(&mut h, "Designator", "TP1");
    pick(&mut h, "Multi-Layer", "Bottom Layer");
    set_field(&mut h, "X Size", "2mm");
    set_field(&mut h, "Y Size", "1mm");
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, at);
    h.key_press(egui::Key::Escape);
    h.run();
    let b = board(&h, BOARD);
    assert_eq!(b.pads().len(), count + 1);
    let bottom = Some(Layer::Copper(b.copper_count() - 1));
    let placed = pad_named(&b, "TP1");
    assert_eq!(
        facts(placed),
        (bottom, PadShapeKind::Round, (2000, 1000), None)
    );
    let id = placed.id;
    select(&mut h, BOARD, vec![id.into()]);
    pick(&mut h, "Round", "Octagonal");
    save(&mut h, at, "Saved ");
    let (read, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&prj.with_file_name(BOARD)).unwrap();
    let want = (bottom, PadShapeKind::Octagon, (2000, 1000), None);
    assert_eq!(facts(pad_named(&read, "TP1")), want);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pad_of_a_component_shows_its_size_as_text() {
    let dir = temp_dir("part");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut h = open(&prj);
    h.state_mut().open_document(BOARD);
    h.run();
    let b = board(&h, BOARD);
    let pad = b.pads().iter().find(|p| p.component.is_some()).unwrap();
    select(&mut h, BOARD, vec![pad.id.into()]);
    h.get_by_label("X / Y Size");
    assert!(h.query_by_label("X Size").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A rule that closes the solder mask of the bottom side: a pad placed there and a pad moved there are closed at once,
/// a pad moved back is open again, and each state is saved.
#[test]
fn a_pad_edited_under_a_tenting_rule_is_saved() {
    use tr_model::{BoardBuilder, Expansion};
    use tr_ui::pad_edit::{edit_pads, PadEdit};
    let dir = temp_dir("tented");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = prj.with_file_name(BOARD);
    let read = || tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap().0;
    let write = |b: BoardBuilder| {
        let b = b.build();
        let old = std::fs::read(&path).unwrap();
        tr_io_refeda::pcbwrite::write_pcbdoc(&b, &old, &path).unwrap();
        b
    };
    let mut b = BoardBuilder::from_board(read());
    let raw =
        "RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|\
        SCOPE2EXPRESSION=All|NAME=Tent|ENABLED=TRUE|PRIORITY=1|EXPANSION=4mil|ISTENTINGTOP=FALSE|\
        USESEPARATEEXPANSIONS=TRUE|EXPANSIONBOTTOM=4mil|ISTENTINGBOTTOM=TRUE";
    let kv = raw.split('|').filter_map(|kv| kv.split_once('='));
    let kv = kv.map(|(k, v)| (k.to_string(), v.to_string())).collect();
    b.add_rule_record(Some(13), kv);
    b.refresh_rule_tenting();
    write(b);
    let bottom = Layer::Copper(read().copper_count() - 1);
    let free = |b: &tr_model::Board| {
        let p = b
            .pads()
            .iter()
            .find(|p| p.component.is_none() && p.is_smd());
        p.unwrap().clone()
    };
    for (to, want) in [
        (bottom, Expansion::None),
        (Layer::Copper(0), Expansion::FromRules),
    ] {
        let mut b = BoardBuilder::from_board(read());
        let id = free(b.board()).id;
        edit_pads(&mut b, &[id], PadEdit::Layer(Some(to)));
        let b = write(b);
        assert_eq!(free(&b).solder_mask, want);
        assert_eq!(free(&read()), free(&b));
    }
    // placed there: the drawn board and the saved one agree
    let mut h = open(&prj);
    h.state_mut().open_document(BOARD);
    h.run();
    let at =
        h.state().project.as_ref().unwrap().views[BOARD].to_screen(Point::new(mm(8.0), mm(27.0)));
    h.hover_at(at);
    h.run();
    for k in [egui::Key::P, egui::Key::P, egui::Key::Tab] {
        h.key_press(k);
        h.run();
    }
    set_field(&mut h, "Designator", "TP1");
    pick(&mut h, "Multi-Layer", "Bottom Layer");
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, at);
    h.key_press(egui::Key::Escape);
    h.run();
    let shown = pad_named(&board(&h, BOARD), "TP1").solder_mask;
    save(&mut h, at, "Saved ");
    assert_eq!(pad_named(&read(), "TP1").solder_mask, Expansion::None);
    assert_eq!(shown, Expansion::None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A copy of a pad the rule closes, taken to the open side before the first save.
#[test]
fn a_pasted_pad_under_a_tenting_rule_goes_to_the_open_side() {
    use tr_model::{BoardBuilder, Expansion};
    use tr_ui::pad_edit::{edit_pads, PadEdit};
    let dir = temp_dir("tented-copy");
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = prj.with_file_name(BOARD);
    let read = || tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap().0;
    let write = |b: &tr_model::Board| {
        let old = std::fs::read(&path).unwrap();
        tr_io_refeda::pcbwrite::write_pcbdoc(b, &old, &path).unwrap();
    };
    let mut b = BoardBuilder::from_board(read());
    let raw =
        "RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|\
        SCOPE2EXPRESSION=All|NAME=Tent|ENABLED=TRUE|PRIORITY=1|EXPANSION=4mil|ISTENTINGTOP=FALSE|\
        USESEPARATEEXPANSIONS=TRUE|EXPANSIONBOTTOM=4mil|ISTENTINGBOTTOM=TRUE";
    let kv = raw.split('|').filter_map(|kv| kv.split_once('='));
    let kv = kv.map(|(k, v)| (k.to_string(), v.to_string())).collect();
    b.add_rule_record(Some(13), kv);
    b.refresh_rule_tenting();
    write(&b.build());
    let mut b = BoardBuilder::from_board(read());
    let bottom = Layer::Copper(b.board().copper_count() - 1);
    let mut free = b.board().pads().iter();
    let id = free
        .find(|p| p.component.is_none() && p.is_smd())
        .unwrap()
        .id;
    edit_pads(&mut b, &[id], PadEdit::Layer(Some(bottom)));
    write(&b.build());
    let mut ed = tr_edit::board::BoardEditor::new(read());
    let clip = ed.copy(&[id.into()]);
    ed.paste(&clip, Point::mil(100.0, 0.0), "Paste");
    let copy = ed.board.pads().iter().last().unwrap().id;
    assert_eq!(ed.board.pad(copy).unwrap().solder_mask, Expansion::None);
    let top = PadEdit::Layer(Some(Layer::Copper(0)));
    ed.edit_with("Layer", |b| edit_pads(b, &[copy], top));
    write(&ed.board);
    let saved = read();
    let copy = saved.pads().iter().last().unwrap();
    assert_eq!(copy.solder_mask, Expansion::FromRules);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same for a component: its copy goes to the other side before the first save.
#[test]
fn a_pasted_component_under_a_tenting_rule_goes_to_the_open_side() {
    use tr_model::{BoardBuilder, Expansion};
    for (closed, flips) in [("TOP", 1), ("TOP", 2), ("BOTTOM", 1), ("BOTTOM", 0)] {
        let dir = temp_dir(&format!("tented-part-{closed}{flips}"));
        let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let path = prj.with_file_name(BOARD);
        let read = || tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap().0;
        let write = |b: &tr_model::Board| {
            let old = std::fs::read(&path).unwrap();
            tr_io_refeda::pcbwrite::write_pcbdoc(b, &old, &path).map_err(|e| e.to_string())
        };
        let mut b = BoardBuilder::from_board(read());
        let raw = format!(
            "RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|\
             SCOPE2EXPRESSION=All|NAME=Tent|ENABLED=TRUE|PRIORITY=1|EXPANSION=4mil|ISTENTINGTOP={}|\
             USESEPARATEEXPANSIONS=TRUE|EXPANSIONBOTTOM=4mil|ISTENTINGBOTTOM={}",
            if closed == "TOP" { "TRUE" } else { "FALSE" },
            if closed == "TOP" { "FALSE" } else { "TRUE" },
        );
        let kv = raw.split('|').filter_map(|kv| kv.split_once('='));
        let kv = kv.map(|(k, v)| (k.to_string(), v.to_string())).collect();
        b.add_rule_record(Some(13), kv);
        b.refresh_rule_tenting();
        write(&b.build()).unwrap();
        let mut ed = tr_edit::board::BoardEditor::new(read());
        let part = ed.board.components().iter().next().unwrap().id;
        let clip = ed.copy(&[part.into()]);
        ed.paste(&clip, Point::mil(0.0, 700.0), "Paste");
        let copy = ed.board.components().iter().last().unwrap().id;
        for _ in 0..flips {
            ed.flip_by(&[copy.into()], "Flip");
        }
        let on_top = flips % 2 == 0;
        let want = if on_top == (closed == "TOP") {
            Expansion::None
        } else {
            Expansion::FromRules
        };
        let masks = |b: &tr_model::Board| -> Vec<Expansion> {
            let c = b.components().iter().last().unwrap().id;
            b.component_parts(c)
                .pads
                .iter()
                .map(|p| p.solder_mask)
                .collect()
        };
        write(&ed.board).unwrap();
        assert!(
            masks(&ed.board).iter().all(|m| *m == want),
            "{closed} {flips}"
        );
        assert_eq!(masks(&read()), masks(&ed.board));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
