//! RUNBOOK §4g gap 8c [UX-BASE board string edit] slice 4 – (1) F2 on a selected free board string edits its text IN
//! PLACE: the text is highlighted, typing replaces it, Enter accepts as ONE undo step ("Change String Text"), Esc
//! discards, the board shortcuts do not see the typed keys; the edit is saved into the Texts6 record. (2) numpad + / -
//! while Place › String runs cycle the layer (RefEDA text placement keys) – also after an L flip, starting from the
//! flipped layer.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_depth()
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

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn app_harness(tag: &str) -> (std::path::PathBuf, Harness<'static, TracetiumApp>) {
    let dir = std::env::temp_dir().join(format!("tr-ui-string-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (dir, h)
}

fn free_strings(b: &tr_model::Board) -> Vec<tr_model::Text> {
    b.texts()
        .iter()
        .filter(|t| t.component.is_none())
        .cloned()
        .collect()
}

fn editor_value(h: &Harness<'static, TracetiumApp>) -> Option<String> {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .and_then(|n| n.value())
}

#[test]
fn f2_edits_a_board_string_in_place_then_save() {
    let (dir, mut h) = app_harness("inplace");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(p(600.0, 1120.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::S);
    click(&mut h, view.to_screen(p(600.0, 1120.0)));
    key(&mut h, egui::Key::Escape);
    assert!(h.state().tool.is_none(), "tool left");
    let n0 = free_strings(&board(&h)).len();
    // select it, F2 → editor with "String"
    click(&mut h, view.to_screen(p(630.0, 1140.0)));
    let d0 = depth(&mut h);
    key(&mut h, egui::Key::F2);
    h.run();
    assert_eq!(editor_value(&h).as_deref(), Some("String"), "editor opened");
    // the text is highlighted: typing replaces it; P / S / L / Delete go to the editor, not to the board
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .unwrap()
        .type_text("PSL-1");
    h.run();
    key(&mut h, egui::Key::Delete);
    assert!(
        h.state().tool.is_none(),
        "no Place tool from the typed P, S"
    );
    assert_eq!(editor_value(&h).as_deref(), Some("PSL-1"));
    key(&mut h, egui::Key::Enter);
    h.run();
    let b = board(&h);
    assert_eq!(
        free_strings(&b).len(),
        n0,
        "Delete did not delete the string"
    );
    assert!(
        free_strings(&b).iter().any(|t| t.text == "PSL-1"),
        "Enter accepts"
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    // Ctrl+Z / Ctrl+Y
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert!(free_strings(&board(&h)).iter().any(|t| t.text == "String"));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert!(free_strings(&board(&h)).iter().any(|t| t.text == "PSL-1"));
    // F2 again, type, Esc → discarded
    h.hover_at(view.to_screen(p(630.0, 1140.0)));
    h.run();
    key(&mut h, egui::Key::F2);
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .unwrap()
        .type_text("NOPE");
    h.run();
    key(&mut h, egui::Key::Escape);
    h.run();
    assert!(editor_value(&h).is_none(), "editor closed");
    assert!(!free_strings(&board(&h)).iter().any(|t| t.text == "NOPE"));
    // a special string (leading dot) is ignored like in Properties
    key(&mut h, egui::Key::F2);
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .unwrap()
        .type_text(".Designator");
    h.run();
    key(&mut h, egui::Key::Enter);
    h.run();
    assert!(free_strings(&board(&h)).iter().any(|t| t.text == "PSL-1"));
    // save → read back
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert!(
        back.texts()
            .iter()
            .any(|t| t.component.is_none() && t.text == "PSL-1"),
        "saved and read back"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn numpad_plus_minus_cycle_the_string_layer_while_placing() {
    let (dir, mut h) = app_harness("numpad");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let cc = board(&h).copper_count();
    let current = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().layers[DOC].current
    };
    h.hover_at(view.to_screen(p(600.0, 1120.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::S);
    let start = current(&h);
    // + then - = back where it started; the string goes on the current layer
    key(&mut h, egui::Key::Plus);
    let after_plus = current(&h);
    assert_ne!(after_plus, start, "+ changes the layer");
    key(&mut h, egui::Key::Minus);
    assert_eq!(current(&h), start, "- goes back");
    key(&mut h, egui::Key::Plus);
    click(&mut h, view.to_screen(p(600.0, 1120.0)));
    // L flips to the other side; + / - then cycle FROM the flipped layer (it becomes current first)
    key(&mut h, egui::Key::L);
    let flipped = match h.state().tool {
        Some(tr_ui::Tool::BoardString(_, true, Some(l))) => l,
        ref t => panic!("L flips and mirrors: {t:?}"),
    };
    assert_eq!(Some(flipped.flipped(cc)), after_plus, "L = the other side");
    key(&mut h, egui::Key::Plus);
    assert_ne!(
        current(&h),
        Some(flipped),
        "+ moves on from the flipped layer"
    );
    key(&mut h, egui::Key::Minus);
    assert_eq!(
        current(&h),
        Some(flipped),
        "cycle started at the flipped layer"
    );
    click(&mut h, view.to_screen(p(900.0, 1120.0)));
    key(&mut h, egui::Key::Escape);
    let b = board(&h);
    let mut placed: Vec<_> = free_strings(&b)
        .into_iter()
        .filter(|t| t.text == "String")
        .collect();
    placed.sort_by_key(|t| t.position.x);
    assert_eq!(placed.len(), 2);
    assert_eq!(
        Some(placed[0].layer),
        after_plus,
        "first string on the + layer"
    );
    assert_ne!(Some(placed[0].layer), start);
    assert_eq!(
        placed[1].layer, flipped,
        "second string on the flipped layer"
    );
    assert!(placed[1].mirrored, "L mirrored it");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-328 (reviews/Q-327.ux-review.md #4): a text the String record cannot hold – a leading ".", empty, more than
/// 255 characters – keeps the old text, and says why next to the string and in ONE Messages line each time.
#[test]
fn a_refused_in_place_text_says_why_next_to_the_string_and_in_messages() {
    let (dir, mut h) = app_harness("refused");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(p(600.0, 1120.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::S);
    click(&mut h, view.to_screen(p(600.0, 1120.0)));
    key(&mut h, egui::Key::Escape);
    click(&mut h, view.to_screen(p(630.0, 1140.0)));
    let d0 = depth(&mut h);
    let warnings = |h: &Harness<'static, TracetiumApp>| {
        h.state()
            .messages
            .iter()
            .filter(|m| m.starts_with("[Warning] Text of String (Demo.PcbDoc): "))
            .cloned()
            .collect::<Vec<_>>()
    };
    let has_label =
        |h: &Harness<'static, TracetiumApp>, t: &str| h.query_all(by().label(t)).next().is_some();
    let long = "W".repeat(300);
    let mut last = String::new();
    let cases: [(&str, &str); 3] = [
        (
            ".Designator",
            "\".Designator\" refused – a text starting with \".\" is a special string (.Designator, .Comment …); kept String",
        ),
        (
            "",
            "\"\" refused – the field cannot be empty – type a text; kept String",
        ),
        (
            &long,
            "refused – 300 characters – at most 255; kept String",
        ),
    ];
    for (i, (typed, note)) in cases.iter().enumerate() {
        h.hover_at(view.to_screen(p(630.0, 1140.0)));
        h.run();
        key(&mut h, egui::Key::F2);
        h.run();
        assert_eq!(editor_value(&h).as_deref(), Some("String"), "editor opened");
        if typed.is_empty() {
            key(&mut h, egui::Key::Backspace);
        } else {
            h.query_all(by().role(Role::TextInput))
                .find(|n| n.is_focused())
                .unwrap()
                .type_text(typed);
        }
        h.run();
        key(&mut h, egui::Key::Enter);
        h.run();
        h.run();
        assert!(editor_value(&h).is_none(), "editor closed");
        assert!(
            free_strings(&board(&h)).iter().any(|t| t.text == "String"),
            "the old text stays ({typed:?})"
        );
        assert_eq!(depth(&mut h), d0, "nothing changed, no undo step");
        let w = warnings(&h);
        assert_eq!(w.len(), i + 1, "one Messages line per refusal: {w:?}");
        assert!(w[i].ends_with(note), "Messages says why: {}", w[i]);
        if typed.len() > 40 {
            assert!(
                w[i].contains(&format!("\"{}…\"", "W".repeat(40))),
                "a long text is cut: {}",
                w[i]
            );
        }
        let shown = w[i]
            .trim_start_matches("[Warning] Text of String (Demo.PcbDoc): ")
            .to_string();
        assert!(
            has_label(&h, &shown),
            "the note is next to the string: {shown}"
        );
        last = shown;
    }
    // a valid text is taken and the note goes
    key(&mut h, egui::Key::F2);
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .unwrap()
        .type_text("OK-1");
    h.run();
    key(&mut h, egui::Key::Enter);
    h.run();
    assert!(free_strings(&board(&h)).iter().any(|t| t.text == "OK-1"));
    assert!(
        !has_label(&h, &last),
        "no note next to the string after a taken text"
    );
    assert_eq!(warnings(&h).len(), 3, "no new Messages line");
    let _ = std::fs::remove_dir_all(&dir);
}
