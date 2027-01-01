//! QUEUE Q-054: Properties of a placed Parameter Set directive – Label, Net Class Name, Diff. Pair Class Name and
//! the Differential Pair box are the directive's parameters (`ClassName`, `DifferentialPairClassName`,
//! `DifferentialPair`): a typed name adds or changes the parameter, an emptied field removes it; one undo step
//! per change; the parameter table lists them all.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchId, SchKind};
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

/// Type `new` into the first text field that shows `old` (Enter commits).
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
    if !new.is_empty() {
        h.query_all(by().role(Role::TextInput))
            .find(|n| n.is_focused())
            .expect("focused field")
            .type_text(new);
        h.run();
    }
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

fn params(h: &Harness<'static, TracetiumApp>, d: SchId) -> Vec<(String, String)> {
    let s = &h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet;
    s.children(d)
        .filter(|c| c.kind == SchKind::Parameter)
        .map(|c| (c.name.clone(), c.text.clone()))
        .collect()
}

fn depth(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .undo_depth()
}

#[test]
fn properties_of_a_directive_edit_its_class_names_and_the_pair_flag() {
    let dir = std::env::temp_dir().join(format!("tr-directive-props-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let d = {
        let p = app.project.as_mut().unwrap();
        let ed = p.editor(DOC).unwrap();
        let d = tr_ui::place::directive(ed, Point::new(mil(4000.0), mil(2000.0)), false, 0, "", "")
            .unwrap();
        p.selection.insert(DOC.into(), vec![d]);
        d
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    for l in [
        "Label",
        "Net Class Name",
        "Diff. Pair Class Name",
        "Half of a differential pair",
    ] {
        h.get_by_label(l);
    }
    assert!(params(&h, d).is_empty());
    let d0 = depth(&h);
    // the two class fields are empty: the first is Net Class Name
    retype(&mut h, "", "Signals");
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(params(&h, d), [s("ClassName", "Signals")]);
    assert_eq!(depth(&h), d0 + 1, "one undo step");
    // changed, not added again
    retype(&mut h, "Signals", "Clocks");
    assert_eq!(params(&h, d), [s("ClassName", "Clocks")]);
    // the remaining empty field is Diff. Pair Class Name
    retype(&mut h, "", "Fast");
    assert_eq!(
        params(&h, d),
        [
            s("ClassName", "Clocks"),
            s("DifferentialPairClassName", "Fast")
        ]
    );
    // the box makes the directive half of a pair, and takes that back
    h.get_by_label("Half of a differential pair").click();
    h.run();
    h.run();
    assert_eq!(
        params(&h, d).last().unwrap(),
        &s("DifferentialPair", "True")
    );
    // the table below lists every parameter by name
    h.get_by_label("PARAMETERS (3)");
    h.get_by_label("Half of a differential pair").click();
    h.run();
    h.run();
    assert_eq!(params(&h, d).len(), 2);
    // an emptied field removes its parameter
    retype(&mut h, "Clocks", "");
    assert_eq!(params(&h, d), [s("DifferentialPairClassName", "Fast")]);
    // the label is the directive's Name
    retype(&mut h, "Parameter Set", "CLK");
    let name = h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .get(d)
        .unwrap()
        .name
        .clone();
    assert_eq!(name, "CLK");
    // saved and read back
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save(DOC).unwrap();
    }
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let saved = back
        .of_kind(SchKind::ParameterSet)
        .find(|o| o.name == "CLK")
        .expect("the directive is in the file");
    let kids: Vec<(String, String)> = back
        .children(saved.id)
        .filter(|c| c.kind == SchKind::Parameter)
        .map(|c| (c.name.clone(), c.text.clone()))
        .collect();
    assert_eq!(kids, [s("DifferentialPairClassName", "Fast")]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-171: two directives selected together – the Properties panel shows "*" where they differ; a typed Net
/// Class Name goes to both (one undo step), the box makes both halves of a pair and takes it back, an emptied
/// field removes the parameter from both; Undo takes a step back for both at once.
#[test]
fn several_directives_are_edited_together() {
    let dir = std::env::temp_dir().join(format!("tr-directive-many-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let (a, b) = {
        let p = app.project.as_mut().unwrap();
        let ed = p.editor(DOC).unwrap();
        let a = tr_ui::place::directive(ed, Point::new(mil(4000.0), mil(2000.0)), false, 0, "", "")
            .unwrap();
        let b = tr_ui::place::directive(ed, Point::new(mil(4600.0), mil(2000.0)), false, 0, "", "")
            .unwrap();
        // the first one has a class name already: the field shows "*"
        ed.add(
            tr_io_refeda::schdoc::new::parameter(
                a,
                Point::new(mil(4000.0), mil(2000.0)),
                "ClassName",
                "Old",
            ),
            "Add Net Class Name",
        );
        p.selection.insert(DOC.into(), vec![a, b]);
        (a, b)
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("2 objects selected");
    h.get_by_label("Net Class Name");
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    let d0 = depth(&h);
    // Net Class Name differs ("*"), the label is the same for both (Parameter Set)
    retype(&mut h, "*", "Signals");
    assert_eq!(params(&h, a), [s("ClassName", "Signals")]);
    assert_eq!(params(&h, b), [s("ClassName", "Signals")]);
    assert_eq!(depth(&h), d0 + 1, "one undo step for both");
    // the pair box for both, then off again
    h.get_by_label("Half of a differential pair").click();
    h.run();
    h.run();
    assert_eq!(
        params(&h, a).last().unwrap(),
        &s("DifferentialPair", "True")
    );
    assert_eq!(
        params(&h, b).last().unwrap(),
        &s("DifferentialPair", "True")
    );
    assert_eq!(depth(&h), d0 + 2);
    h.get_by_label("Half of a differential pair").click();
    h.run();
    h.run();
    assert_eq!(params(&h, a).len(), 1);
    assert_eq!(params(&h, b).len(), 1);
    // an emptied field removes the class name of both
    retype(&mut h, "Signals", "");
    assert!(params(&h, a).is_empty() && params(&h, b).is_empty());
    // the label of both
    retype(&mut h, "Parameter Set", "BUS");
    let names: Vec<String> = [a, b]
        .iter()
        .map(|d| {
            h.state().project.as_ref().unwrap().sheets[DOC]
                .as_ref()
                .unwrap()
                .sheet
                .get(*d)
                .unwrap()
                .name
                .clone()
        })
        .collect();
    assert_eq!(names, ["BUS", "BUS"]);
    // Undo: the label of both back in one step, then the class names come back for both
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(DOC).unwrap();
        assert!(ed.undo());
        assert!(ed.undo());
    }
    h.run();
    assert_eq!(params(&h, a), [s("ClassName", "Signals")]);
    assert_eq!(params(&h, b), [s("ClassName", "Signals")]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-355: a locked parameter behind the directive's own fields – the class name and the pair box are read-only
/// (also when only one of several selected directives is locked) and nothing is written until it is unlocked.
#[test]
fn a_locked_class_name_and_pair_flag_are_read_only() {
    let dir = std::env::temp_dir().join(format!("tr-directive-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let at = |x: f64| Point::new(mil(x), mil(2000.0));
    let (a, b) = {
        let p = app.project.as_mut().unwrap();
        let ed = p.editor(DOC).unwrap();
        let a = tr_ui::place::directive(ed, at(4000.0), true, 0, "Signals", "Fast").unwrap();
        let b = tr_ui::place::directive(ed, at(4600.0), true, 0, "Signals", "Fast").unwrap();
        for name in ["ClassName", "DifferentialPair"] {
            let id = ed.sheet.children(a).find(|c| c.name == name).unwrap().id;
            tr_ui::place::set_parameter_locked(ed, id, true).unwrap();
        }
        p.selection.insert(DOC.into(), vec![a]);
        (a, b)
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let field = |h: &Harness<'static, TracetiumApp>, v: &str| {
        h.query_all(by().role(Role::TextInput))
            .filter(|n| n.value().as_deref() == Some(v))
            .count()
    };
    let (pa, pb, d0) = (params(&h, a), params(&h, b), depth(&h));
    for many in [false, true] {
        if many {
            let p = h.state_mut().project.as_mut().unwrap();
            p.selection.insert(DOC.into(), vec![a, b]);
            h.run();
            h.get_by_label("2 objects selected");
        }
        assert_eq!(field(&h, "Signals"), 0, "no field for the locked name");
        assert!(field(&h, "Fast") > 0, "the free one is a field");
        h.get_by_label("Half of a differential pair").click();
        h.run();
        h.run();
        assert_eq!((params(&h, a), params(&h, b)), (pa.clone(), pb.clone()));
        assert_eq!(depth(&h), d0);
    }
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(DOC).unwrap();
        let ids: Vec<SchId> = ed.sheet.children(a).map(|c| c.id).collect();
        for id in ids {
            tr_ui::place::set_parameter_locked(ed, id, false);
        }
    }
    h.run();
    retype(&mut h, "Signals", "Clocks");
    h.get_by_label("Half of a differential pair").click();
    h.run();
    h.run();
    for d in [a, b] {
        let names: Vec<(String, String)> = params(&h, d);
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.contains(&("ClassName".into(), "Clocks".into())));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
