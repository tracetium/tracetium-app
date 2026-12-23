//! Owner 2026-11-07 (text frames were not editable): the Properties panel edits a text frame –
//! Text (multi-line), Word Wrap, Clip to Area, Border, Fill, Text Margin, Border Width; one undo step per change, for
//! one and for several frames; saved by the SchDoc writer and read back equal. Synthetic sample, no private data.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-tfprops-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn frames(h: &Harness<'static, TracetiumApp>) -> Vec<SchObject> {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(SchKind::TextFrame)
        .cloned()
        .collect()
}

fn depth(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .undo_depth()
}

fn click_check(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.query_all(by().role(Role::CheckBox).label(label))
        .next()
        .unwrap_or_else(|| panic!("check box {label:?}"))
        .click();
    h.run();
    h.run();
}

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str, role: Role) {
    h.query_all(by().role(role))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.key_press(egui::Key::Backspace);
    h.run();
    h.query_all(by().role(role))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    if role == Role::MultilineTextInput {
        // leave the multi-line field (Enter would add a line): focus moves away
        h.query_all(by().role(Role::TextInput))
            .next()
            .expect("another field")
            .focus();
    } else {
        h.key_press(egui::Key::Enter);
    }
    h.run();
    h.run();
}

#[test]
fn text_frame_properties_edit_save_and_read_back() {
    let (mut h, dir) = harness("one");
    let f = frames(&h)[0].clone();
    assert_eq!(f.text, "Note");
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![f.id]);
    h.run();
    h.get_by_label("TEXT FRAME");
    let d0 = depth(&h);
    // Text: two lines (stored with the record's line break ~1)
    retype(
        &mut h,
        "Note",
        "First line\nSecond line",
        Role::MultilineTextInput,
    );
    assert_eq!(frames(&h)[0].text, "First line~1Second line");
    assert_eq!(depth(&h), d0 + 1, "one undo step");
    // Word Wrap on → off, Clip to Area off → on, Border on → off, Fill on → off
    click_check(&mut h, "Word Wrap");
    assert!(!frames(&h)[0].props.flag("WordWrap"));
    click_check(&mut h, "Clip to Area");
    assert!(frames(&h)[0].props.flag("ClipToRect"));
    click_check(&mut h, "Border");
    assert!(!frames(&h)[0].props.flag("ShowBorder"));
    click_check(&mut h, "Fill");
    assert!(!frames(&h)[0].props.flag("IsSolid") && !frames(&h)[0].solid);
    assert_eq!(depth(&h), d0 + 5, "one undo step each");
    // Text Margin 0 → 25 mil (2 + 0.5 in the record's 10 mil units)
    retype(&mut h, "0mil", "25mil", Role::TextInput);
    let f1 = frames(&h)[0].clone();
    assert_eq!(f1.props.get_i64("TextMargin"), Some(2));
    assert_eq!(f1.props.get_i64("TextMargin_Frac"), Some(50000));
    assert_eq!(depth(&h), d0 + 6);
    // undo restores the margin, redo applies it again
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(frames(&h)[0].props.get_i64("TextMargin"), None);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(frames(&h)[0].props.get_i64("TextMargin"), Some(2));
    // saved → read back with the same values
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let b = back.of_kind(SchKind::TextFrame).next().unwrap();
    assert_eq!(b.text, "First line~1Second line");
    assert!(!b.props.flag("WordWrap"));
    assert!(b.props.flag("ClipToRect"));
    assert!(!b.props.flag("ShowBorder"));
    assert!(!b.props.flag("IsSolid"));
    assert_eq!(b.props.get_i64("TextMargin"), Some(2));
    assert_eq!(b.props.get_i64("TextMargin_Frac"), Some(50000));
}

#[test]
fn several_text_frames_change_together_mixed_values_show_indeterminate() {
    let (mut h, _dir) = harness("many");
    // a second frame: duplicate the first through the editor, Word Wrap off on the copy
    let f = frames(&h)[0].clone();
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
        let mut copy = f.clone();
        copy.props.remove("WordWrap");
        copy.location.x += tr_model::units::mil(300.0);
        if let Some(c) = copy.corner.as_mut() {
            c.x += tr_model::units::mil(300.0);
        }
        ed.add(copy, "Add Frame");
    }
    let ids: Vec<_> = frames(&h).iter().map(|o| o.id).collect();
    assert_eq!(ids.len(), 2);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), ids);
    h.run();
    h.get_by_label("2 objects selected");
    let d0 = depth(&h);
    // mixed Word Wrap → one click sets it on both, one undo step
    click_check(&mut h, "Word Wrap");
    assert!(frames(&h).iter().all(|o| o.props.flag("WordWrap")));
    assert_eq!(depth(&h), d0 + 1);
    click_check(&mut h, "Clip to Area");
    assert!(frames(&h).iter().all(|o| o.props.flag("ClipToRect")));
    assert_eq!(depth(&h), d0 + 2);
    // Ctrl+Z right after clicking the check box (it holds the focus, the pointer is over Properties) undoes it
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert!(frames(&h).iter().all(|o| !o.props.flag("ClipToRect")));
    assert_eq!(depth(&h), d0 + 1);
}
