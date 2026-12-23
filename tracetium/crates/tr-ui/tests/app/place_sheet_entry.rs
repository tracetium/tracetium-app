//! QUEUE Q-120 – Place › Sheet Entry (P, A): the entry jumps onto the nearest edge of the sheet symbol under the
//! cursor, a click anchors it (one undo step), a click away from every sheet symbol places nothing; Tab pauses and
//! Properties edits Name and I/O Type, a typed name ending in a number counts up; saved in the sheet's own format –
//! the reference format's record (left / right sides) and a KiCad sheet's pin list (all four sides).
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Point};
use tr_ui::{Tool, TracetiumApp};

fn harness(prj: &Path, doc: &str) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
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

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"));
    let at = combo.rect().center();
    combo.click();
    h.run();
    h.query_all(by().label(item))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("item {item:?}"))
        .click();
    h.run();
    h.run();
}

fn entries(h: &Harness<'static, TracetiumApp>, doc: &str) -> Vec<SchObject> {
    let p = h.state().project.as_ref().unwrap();
    p.sheets[doc]
        .as_ref()
        .unwrap()
        .sheet
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::SheetEntry && !o.deleted)
        .cloned()
        .collect()
}

#[test]
fn sheet_entries_are_placed_on_the_symbol_edge_and_saved() {
    const DOC: &str = "Top.SchDoc";
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-place-entry-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut h = harness(&prj, DOC);
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let n0 = entries(&h, DOC).len();
    assert_eq!(n0, 2, "the sample's IN_POS and LIN_TX");
    // P, A starts the tool; the sample's sheet symbol spans x 1000 … 3000, y 4000 … 5000 mil
    h.hover_at(at(2900.0, 4500.0));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::A);
    assert!(matches!(h.state().tool, Some(Tool::SheetEntry)));
    // the entry floats on the edge it would take (drawn)
    h.run();
    assert!(
        h.state()
            .last_paint
            .get(DOC)
            .is_some_and(|s| s.floating > 0),
        "the entry is drawn on the symbol edge under the cursor"
    );
    click(&mut h, at(2900.0, 4500.0));
    let e = entries(&h, DOC);
    assert_eq!(e.len(), n0 + 1);
    let new = e.iter().find(|o| o.name == "Entry1").expect("Entry1");
    assert_eq!((new.style, new.radius), (1, mil(500.0)));
    assert_eq!(new.props.get("IOType"), None, "unspecified is not written");
    // away from every sheet symbol: grey, a click places nothing, the tool stays
    click(&mut h, at(3600.0, 4500.0));
    assert_eq!(entries(&h, DOC).len(), n0 + 1);
    assert!(matches!(h.state().tool, Some(Tool::SheetEntry)));
    assert!(h
        .state()
        .last_paint
        .get(DOC)
        .is_some_and(|s| s.floating == 0));
    // Tab pauses: Properties shows Name and I/O Type; a click places nothing
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h
        .query_by_label("PLACEMENT · PAUSED (Tab resumes)")
        .is_some());
    assert!(h.query_by_label("I/O Type").is_some());
    click(&mut h, at(1050.0, 4300.0));
    assert_eq!(entries(&h, DOC).len(), n0 + 1);
    retype(&mut h, "Entry2", "D0");
    pick(&mut h, "Unspecified", "Input");
    h.get_by_label("Resume placement").click();
    h.run();
    assert!(!h.state().placement_paused);
    // two clicks on the left edge: D0, D1 (the typed name counts up), both inputs
    click(&mut h, at(1050.0, 4300.0));
    click(&mut h, at(1050.0, 4600.0));
    let e = entries(&h, DOC);
    let d0 = e.iter().find(|o| o.name == "D0").expect("D0");
    let d1 = e.iter().find(|o| o.name == "D1").expect("D1");
    assert_eq!((d0.style, d0.radius), (0, mil(700.0)));
    assert_eq!((d1.style, d1.radius), (0, mil(400.0)));
    assert_eq!(d0.props.get("IOType"), Some("2"));
    // near the top edge the reference format still takes left / right (top / bottom are not written there)
    click(&mut h, at(1900.0, 4950.0));
    let top = entries(&h, DOC)
        .into_iter()
        .find(|o| o.name == "D2")
        .expect("D2");
    assert_eq!((top.style, top.radius), (0, mil(100.0)));
    key(&mut h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
    // a placed entry is an entry like the file's own: a click on its name selects it, Properties names it
    // (its arrow at x = 3000 mil touches the sample's wire, which a click there would take)
    click(&mut h, at(2700.0, 4500.0));
    h.run();
    {
        let p = h.state().project.as_ref().unwrap();
        let s = &p.sheets[DOC].as_ref().unwrap().sheet;
        let sel = p.selection.get(DOC).cloned().unwrap_or_default();
        assert_eq!(sel.len(), 1);
        assert_eq!(s.get(sel[0]).map(|o| o.name.as_str()), Some("Entry1"));
    }
    assert!(
        h.query_by_label("Sheet Entry").is_some(),
        "Properties shows the placed entry"
    );
    key(&mut h, egui::Key::Escape);
    // one undo step per entry
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
        assert_eq!(ed.undo_label(), Some("Place Sheet Entry"));
        assert!(ed.undo());
    }
    h.run();
    assert_eq!(entries(&h, DOC).len(), n0 + 3);
    // saved and read back
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let names: Vec<&str> = back
        .of_kind(SchKind::SheetEntry)
        .map(|o| o.name.as_str())
        .collect();
    assert_eq!(names, ["IN_POS", "LIN_TX", "Entry1", "D0", "D1"]);
    let d1 = back
        .of_kind(SchKind::SheetEntry)
        .find(|o| o.name == "D1")
        .unwrap();
    assert_eq!(
        tr_edit::sheet_entry_point(&back, d1),
        Some(Point::mil(1000.0, 4600.0))
    );
}

/// The synthetic two-sheet KiCad project of the tr-io-kicad fixtures with a project file, LF line ends.
fn kicad_sample() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-place-entry-kicad-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/demo7");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        let text = std::fs::read_to_string(src.join(f))
            .unwrap()
            .replace("\r\n", "\n");
        std::fs::write(dir.join(f), text).unwrap();
    }
    std::fs::write(
        dir.join("demo.kicad_pro"),
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    dir.join("demo.kicad_pro")
}

#[test]
fn a_kicad_sheet_takes_pins_on_all_four_sides() {
    const DOC: &str = "demo.kicad_sch";
    let prj = kicad_sample();
    let before = std::fs::read_to_string(prj.with_file_name(DOC)).unwrap();
    let mut h = harness(&prj, DOC);
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let (a, c) = {
        let p = h.state().project.as_ref().unwrap();
        let s = &p.sheets[DOC].as_ref().unwrap().sheet;
        let sym = s.of_kind(SchKind::SheetSymbol).next().unwrap();
        (sym.location, sym.corner.unwrap())
    };
    let step = mil(100.0);
    // just inside the top edge, 600 mil from the left; then just inside the right edge, 300 mil below the top
    let top = view.to_screen(Point::new(a.x + 6 * step, a.y - step / 2));
    let right = view.to_screen(Point::new(c.x - step / 2, a.y - 3 * step));
    h.hover_at(top);
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::A);
    assert!(matches!(h.state().tool, Some(Tool::SheetEntry)));
    click(&mut h, top);
    click(&mut h, right);
    key(&mut h, egui::Key::Escape);
    let e = entries(&h, DOC);
    assert_eq!(e.len(), 3, "IN and the two new pins");
    let p1 = e.iter().find(|o| o.name == "Entry1").expect("Entry1");
    let p2 = e.iter().find(|o| o.name == "Entry2").expect("Entry2");
    assert_eq!((p1.style, p1.radius), (2, 6 * step));
    assert_eq!((p2.style, p2.radius), (1, 3 * step));
    assert_eq!(p1.props.get("KiCadShape"), Some("passive"));
    let msg = h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let after = std::fs::read_to_string(prj.with_file_name(DOC)).unwrap();
    assert!(
        after.contains("(pin \"Entry1\" passive (at 167.64 50.8 90)"),
        "{msg}\n{after}"
    );
    assert!(
        after.contains("(pin \"Entry2\" passive (at 177.8 58.42 0)"),
        "{msg}\n{after}"
    );
    assert_eq!(
        after
            .matches("(pin \"IN\" input (at 152.4 58.42 180)")
            .count(),
        1
    );
    // nothing else of the file changed: every line of the original is still there, in order
    let mut rest = after.lines();
    for l in before.lines() {
        assert!(rest.any(|x| x == l), "line lost or moved: {l}");
    }
}
