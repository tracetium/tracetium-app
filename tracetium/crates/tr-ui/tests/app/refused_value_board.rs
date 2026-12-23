//! QUEUE Q-308 step 2: the parsed fields of the board Properties panel and of a paused placement say why they
//! refuse a value, like the schematic ones (refused_value.rs): the old value stays, a note under the field and one
//! Messages line naming the field, the object and the document. Before, "0.2xx" in a track Width or "45deg" in a
//! Rotation vanished without a word. Synthetic sample board (Demo.PcbDoc).
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

use super::refused_value::{half_type, refusal_lines, settle};

const DOC: &str = "Demo.PcbDoc";

fn harness(
    tag: &str,
    pick: impl FnOnce(&tr_model::Board) -> tr_model::ObjectId,
) -> Harness<'static, TracetiumApp> {
    let dir =
        std::env::temp_dir().join(format!("tr-ui-refused-board-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let p = app.project.as_mut().unwrap();
    let id = pick(&p.load_board(DOC).as_ref().unwrap().ed.board);
    p.board_selection.insert(DOC.into(), vec![id]);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    settle(&mut h);
    h
}

fn board<'a>(h: &'a Harness<'static, TracetiumApp>) -> &'a tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
}

fn first_track(b: &tr_model::Board) -> tr_model::ObjectId {
    tr_model::ObjectId::from(
        b.tracks()
            .iter()
            .next()
            .expect("a track on the sample board")
            .id,
    )
}

fn track_width(h: &Harness<'static, TracetiumApp>) -> tr_model::Coord {
    board(h).tracks().iter().next().unwrap().width
}

/// A length as the board panel shows it (mm, at most 4 decimals, no trailing zeros).
fn mm_text(c: tr_model::Coord) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(c));
    format!("{}mm", s.trim_end_matches('0').trim_end_matches('.'))
}

fn dirty(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().project.as_ref().unwrap().is_dirty(DOC)
}

fn has_label(h: &Harness<'static, TracetiumApp>, text: &str) -> bool {
    h.query_all(by().label(text)).next().is_some()
}

fn shows(h: &Harness<'static, TracetiumApp>, value: &str) -> bool {
    h.query_all(by().role(Role::TextInput))
        .any(|n| n.value().as_deref() == Some(value))
}

/// One Messages line of a refused value holding every one of `parts`.
fn assert_one_line(h: &Harness<'static, TracetiumApp>, parts: &[&str]) {
    let lines = refusal_lines(h);
    assert_eq!(lines.len(), 1, "one Messages line: {lines:?}");
    for part in parts {
        assert!(lines[0].contains(part), "{part:?} in {:?}", lines[0]);
    }
}

#[test]
fn a_track_width_with_an_unknown_unit_says_why_in_the_field_and_in_messages() {
    let mut h = harness("unit", first_track);
    let (w, old) = (track_width(&h), mm_text(track_width(&h)));
    half_type(&mut h, &old, "0.2xx");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_eq!(track_width(&h), w, "the old width stays");
    assert!(!dirty(&h), "nothing changed, nothing to save");
    let note =
        format!("\"0.2xx\" refused – unknown unit \"xx\" – use mm, mil, in or um; kept {old}");
    assert!(has_label(&h, &note), "the field says why under it: {note}");
    assert_one_line(
        &h,
        &[
            "[Warning] Width of Track",
            "(Demo.PcbDoc)",
            "\"0.2xx\" refused",
            "unknown unit \"xx\"",
        ],
    );
    assert!(shows(&h, &old), "the field shows the kept value again");
}

#[test]
fn a_track_width_of_zero_is_refused_in_the_fields_own_words() {
    let mut h = harness("zero", first_track);
    let (w, old) = (track_width(&h), mm_text(track_width(&h)));
    half_type(&mut h, &old, "0");
    h.key_press(egui::Key::Tab);
    settle(&mut h);
    assert_eq!(track_width(&h), w, "the old width stays");
    assert_one_line(
        &h,
        &[
            "Width of Track",
            "\"0\" refused",
            "must be above 0",
            &format!("kept {old}"),
        ],
    );
}

#[test]
fn a_valid_width_after_a_refusal_clears_the_note_and_applies() {
    let mut h = harness("valid", first_track);
    let old = mm_text(track_width(&h));
    half_type(&mut h, &old, "0.2xx");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_eq!(refusal_lines(&h).len(), 1);
    let note =
        format!("\"0.2xx\" refused – unknown unit \"xx\" – use mm, mil, in or um; kept {old}");
    assert!(
        has_label(&h, &note),
        "the note is under the field after the refusal"
    );
    let new = tr_model::units::file_len(tr_model::units::mm(0.35));
    assert_ne!(track_width(&h), new, "the sample track is not 0.35 mm wide");
    half_type(&mut h, &old, "0.35mm");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_eq!(track_width(&h), new, "the valid width is applied");
    assert!(dirty(&h), "the board is modified");

    assert!(!has_label(&h, &note), "the note under the field is gone");
    assert_eq!(refusal_lines(&h).len(), 1, "no second Messages line");
}

#[test]
fn a_part_rotation_that_is_no_number_says_why() {
    let mut h = harness("rot", |b| {
        tr_model::ObjectId::from(
            b.components()
                .iter()
                .next()
                .expect("a part on the sample board")
                .id,
        )
    });
    let rot = board(&h).components().iter().next().unwrap().rotation;
    let old = format!("{rot}");
    half_type(&mut h, &old, "45deg");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_eq!(
        board(&h).components().iter().next().unwrap().rotation,
        rot,
        "the old rotation stays"
    );
    assert!(!dirty(&h), "nothing changed, nothing to save");
    assert_one_line(
        &h,
        &[
            "[Warning] Rotation of Component",
            "(Demo.PcbDoc)",
            "\"45deg\" refused",
            "not a number",
            "type an angle in degrees",
        ],
    );
}

/// QUEUE Q-327: free-text fields keep their limits but say which one a typed text breaks (before, an empty
/// designator vanished without a word).
#[test]
fn an_empty_pad_designator_says_why() {
    let pick = |b: &tr_model::Board| {
        tr_model::ObjectId::from(
            b.pads()
                .iter()
                .find(|p| p.name == "P1" && p.component.is_none())
                .expect("the free pad P1 on the sample board")
                .id,
        )
    };
    let mut h = harness("pad-empty", pick);
    half_type(&mut h, "P1", "");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert!(
        board(&h).pads().iter().any(|p| p.name == "P1"),
        "the old designator stays"
    );
    assert!(!dirty(&h), "nothing changed, nothing to save");
    let note = "\"\" refused – the field cannot be empty – type a text; kept P1";
    assert!(has_label(&h, note), "the field says why under it: {note}");
    assert_one_line(&h, &["[Warning] Designator of", "(Demo.PcbDoc)", note]);
}

#[test]
fn a_special_string_as_a_part_designator_says_why() {
    let mut h = harness("des-dot", |b| {
        tr_model::ObjectId::from(
            b.components()
                .iter()
                .find(|c| c.designator == "R1")
                .expect("R1 on the sample board")
                .id,
        )
    });
    half_type(&mut h, "R1", ".Designator");
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert!(
        board(&h).components().iter().any(|c| c.designator == "R1"),
        "the old designator stays"
    );
    assert!(!dirty(&h), "nothing changed, nothing to save");
    assert_one_line(
        &h,
        &[
            "[Warning] Designator of",
            "\".Designator\" refused",
            "special string",
            "kept R1",
        ],
    );
}
