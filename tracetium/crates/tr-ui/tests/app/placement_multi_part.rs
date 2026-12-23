//! QUEUE Q-015 (P-schematic-0170 / P-schematic-0182): Place › Part with a two-part library component – the part floats
//! on the cursor (drawn before the click), Tab › Properties shows "Part A (1 of 2)", the designator typed there (U1)
//! walks the parts (U1A, U1B) and then counts up (U2A); the saved sheet keeps the designators U1 / U1 / U2 and the
//! parts as CurrentPartId 1 / 2 / 1.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::{Tool, TracetiumApp};

const DOC: &str = "Top.SchDoc";

fn harness() -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-partmulti-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    (h, dir)
}

fn sheet(h: &Harness<'static, TracetiumApp>) -> tr_model::sch::Sheet {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .clone()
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

/// (location x in mil, current part, designator as drawn) of every DUAL part on the sheet, left to right.
fn duals(sh: &tr_model::sch::Sheet) -> Vec<(i64, i32, String)> {
    let mut v: Vec<(i64, i32, String)> = sh
        .of_kind(SchKind::Component)
        .filter(|c| c.name == "DUAL" || c.props.get("LibReference") == Some("DUAL"))
        .map(|c| {
            let d = sh
                .children(c.id)
                .find(|o| o.kind == SchKind::Designator)
                .map(|o| sh.designator_shown(o).into_owned())
                .unwrap_or_default();
            (
                (c.location.x as f64 / mil(1.0) as f64).round() as i64,
                c.current_part,
                d,
            )
        })
        .collect();
    v.sort();
    v
}

#[test]
fn two_part_component_floats_walks_its_parts_and_counts_up() {
    let (mut h, dir) = harness();
    h.run();
    let lib = tr_io_refeda::schlib::read_schlib(&dir.join("Dual.SchLib")).unwrap();
    let dual = lib
        .iter()
        .find(|c| c.name == "DUAL")
        .expect("DUAL in Dual.SchLib");
    assert_eq!(dual.objects[0].part_count, 3, "two parts (stored + 1)");
    h.state_mut().tool = Some(Tool::Part(dual.name.clone(), dual.objects.clone()));
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = |x: f64| view.to_screen(Point::new(mil(x), mil(2000.0)));
    // floating on the cursor: drawn before any click (rectangle + 2 pins + designator of part A)
    h.hover_at(at(6000.0));
    h.run();
    h.run();
    let fl = h.state().last_paint.get(DOC).copied().unwrap_or_default();
    assert!(fl.floating >= 4, "floating part drawn: {fl:?}");
    // Tab: Properties shows the part and the designator
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.state().placement_paused);
    assert!(h
        .query_all(by())
        .any(|n| n.value().as_deref() == Some("A (1 of 2)")));
    retype(&mut h, "U?", "U1");
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(!h.state().placement_paused);
    for x in [6000.0, 7000.0, 8000.0] {
        click(&mut h, at(x));
    }
    assert_eq!(
        duals(&sheet(&h)),
        vec![
            (6000, 1, "U1A".to_string()),
            (7000, 2, "U1B".to_string()),
            (8000, 1, "U2A".to_string()),
        ]
    );
    // the next one on the cursor: part B of U2
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h
        .query_all(by())
        .any(|n| n.value().as_deref() == Some("B (2 of 2)")));
    assert!(h
        .query_all(by().role(Role::TextInput))
        .any(|n| n.value().as_deref() == Some("U2")));
    h.key_press(egui::Key::Tab);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().tool.is_none());
    // a placed part: Properties › Part picks the other part of U2 (one undo step) – U2A becomes U2B
    click(&mut h, at(8000.0));
    h.query_all(by())
        .find(|n| n.value().as_deref() == Some("A (1 of 2)"))
        .expect("Properties › Part of the selected U2A")
        .click();
    h.run();
    h.get_by_label("B (2 of 2)").click();
    h.run();
    assert_eq!(duals(&sheet(&h))[2], (8000, 2, "U2B".to_string()));
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC));
    // read back from disk: parts and designators survive the save
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        duals(&back),
        vec![
            (6000, 1, "U1A".to_string()),
            (7000, 2, "U1B".to_string()),
            (8000, 2, "U2B".to_string()),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-032: Tools › Preferences… › Schematic › General › Alpha Numeric Suffix (the three measured options) changes
/// how the placed parts are drawn – U1A / U1.2 / U1:2 – and nothing in the saved sheet.
#[test]
fn alpha_numeric_suffix_preference_changes_the_drawn_part_suffix_only() {
    use tr_model::sch::PartSuffixStyle;
    let (mut h, dir) = harness();
    h.run();
    let lib = tr_io_refeda::schlib::read_schlib(&dir.join("Dual.SchLib")).unwrap();
    let dual = lib.iter().find(|c| c.name == "DUAL").expect("DUAL");
    h.state_mut().tool = Some(Tool::Part(dual.name.clone(), dual.objects.clone()));
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = |x: f64| view.to_screen(Point::new(mil(x), mil(2000.0)));
    h.hover_at(at(6000.0));
    h.run();
    h.key_press(egui::Key::Tab);
    h.run();
    retype(&mut h, "U?", "U1");
    h.key_press(egui::Key::Tab);
    h.run();
    for x in [6000.0, 7000.0] {
        click(&mut h, at(x));
    }
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    let drawn = |h: &Harness<'static, TracetiumApp>| {
        h.state()
            .last_paint
            .get(DOC)
            .copied()
            .unwrap_or_default()
            .part_suffixes
    };
    assert_eq!(drawn(&h), [2, 0, 0], "default Alpha: U1A, U1B");
    let shown = |h: &Harness<'static, TracetiumApp>| -> Vec<String> {
        duals(&sheet(h)).into_iter().map(|d| d.2).collect()
    };
    assert_eq!(shown(&h), ["U1A", "U1B"]);
    for (from, to, want, names) in [
        (
            PartSuffixStyle::Alpha,
            PartSuffixStyle::Dot,
            [0, 2, 0],
            ["U1.1", "U1.2"],
        ),
        (
            PartSuffixStyle::Dot,
            PartSuffixStyle::Colon,
            [0, 0, 2],
            ["U1:1", "U1:2"],
        ),
    ] {
        h.get_by_label("Tools").click();
        h.run();
        h.get_by_label("Preferences…").click();
        h.run();
        h.get_by_label("SCHEMATIC · GENERAL");
        h.query_all(by())
            .find(|n| n.value().as_deref() == Some(from.label()))
            .expect("Alpha Numeric Suffix shows the current option")
            .click();
        h.run();
        h.get_by_label(to.label()).click();
        h.run();
        h.get_by_label("OK").click();
        h.run();
        h.run();
        assert_eq!(h.state().autosave.prefs.part_suffix, to);
        assert_eq!(drawn(&h), want, "{to:?}");
        assert_eq!(shown(&h), names);
    }
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let des: Vec<String> = back
        .of_kind(SchKind::Designator)
        .filter(|d| d.text.starts_with('U'))
        .map(|d| d.text.clone())
        .collect();
    assert_eq!(
        des,
        ["U1", "U1"],
        "the file keeps the designator without a suffix"
    );
    tr_model::sch::set_part_suffix_style(PartSuffixStyle::Alpha);
    let _ = std::fs::remove_dir_all(&dir);
}
