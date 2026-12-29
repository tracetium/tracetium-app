//! RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 3 (board Place › Via / Place › Line): Tab during the placement
//! pauses it – Properties shows the via (Diameter, Hole Size) or the track (Width) being placed with the board's rule
//! values; an edited value is used for every later via / track (Use rule goes back), a click while paused places
//! nothing; Resume placement (or Tab again) continues; Esc leaves; the saved file holds the placed objects.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::{Tab, Tool, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-placetabb-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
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

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn mm_text(c: i64) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(c));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}mm", if s == "-0" { "0" } else { s })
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

fn close(a: i64, b: i64) -> bool {
    (a - b).abs() <= mil(0.01)
}

#[test]
fn tab_pauses_via_placement_and_properties_set_diameter_and_hole() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = view.to_screen(Point::new(mil(400.0), mil(250.0)));
    let at2 = view.to_screen(Point::new(mil(500.0), mil(250.0)));
    let n0 = board(&h).vias().len();
    let (rd, rh) = board(&h).via_style(None);
    h.hover_at(at);
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::V);
    assert_eq!(h.state().tool, Some(Tool::BoardVia));
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h
        .query_by_label("PLACEMENT · PAUSED (Tab resumes)")
        .is_some());
    // the rule values are shown; a click while paused places nothing
    click(&mut h, at);
    assert_eq!(board(&h).vias().len(), n0);
    assert_eq!(h.state().tool, Some(Tool::BoardVia), "the tool stays");
    // a hole as large as the diameter is refused
    retype(&mut h, &mm_text(rh.preferred), &mm_text(rd.preferred));
    assert_eq!(h.state().board_defaults.via_hole, None);
    retype(&mut h, &mm_text(rd.preferred), "1.2mm");
    retype(&mut h, &mm_text(rh.preferred), "0.6mm");
    assert!(close(
        h.state().board_defaults.via_diameter.unwrap(),
        mm(1.2)
    ));
    assert!(close(h.state().board_defaults.via_hole.unwrap(), mm(0.6)));
    h.get_by_label("Resume placement").click();
    h.run();
    assert!(!h.state().placement_paused);
    click(&mut h, at);
    click(&mut h, at2);
    let b = board(&h);
    assert_eq!(b.vias().len(), n0 + 2);
    let new: Vec<_> = b
        .vias()
        .iter()
        .filter(|v| close(v.diameter, mm(1.2)) && close(v.hole, mm(0.6)))
        .collect();
    assert_eq!(new.len(), 2, "both vias use the edited size");
    // Tab pauses, Tab resumes; Use rule goes back to the rule values
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    h.get_by_label("Use rule").click();
    h.run();
    assert_eq!(h.state().board_defaults.via_diameter, None);
    key(&mut h, egui::Key::Tab);
    assert!(!h.state().placement_paused);
    key(&mut h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
    assert!(!h.state().placement_paused);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC));
}

#[test]
fn tab_pauses_line_placement_and_properties_set_the_width() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = view.to_screen(Point::new(mil(250.0), mil(700.0)));
    let at2 = view.to_screen(Point::new(mil(650.0), mil(700.0)));
    let n0 = board(&h).tracks().len();
    let rw = board(&h)
        .width_rule(None, tr_model::Layer::Copper(0))
        .preferred;
    h.hover_at(at);
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::L);
    assert!(matches!(h.state().tool, Some(Tool::BoardTrack(..))));
    // P, L starts the line only (it used to open View Configuration too, which then took the Esc)
    assert!(!h.state().open_tabs().contains(&Tab::ViewConfiguration));
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h
        .query_by_label("PLACEMENT · PAUSED (Tab resumes)")
        .is_some());
    // a click while paused adds no corner
    click(&mut h, at);
    assert!(matches!(&h.state().tool, Some(Tool::BoardTrack(p, _)) if p.is_empty()));
    retype(&mut h, &mm_text(rw), "0.5mm");
    assert!(close(
        h.state().board_defaults.track_width.unwrap(),
        mm(0.5)
    ));
    key(&mut h, egui::Key::Tab);
    assert!(!h.state().placement_paused);
    click(&mut h, at);
    click(&mut h, at2);
    key(&mut h, egui::Key::Escape);
    let b = board(&h);
    assert_eq!(b.tracks().len(), n0 + 1);
    // a straight horizontal track (both clicks on the same grid row) with the edited width
    assert!(b
        .tracks()
        .iter()
        .any(|t| close(t.width, mm(0.5)) && t.start.y == t.end.y && t.start.x != t.end.x));
    key(&mut h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC));
}

/// The reported sequence: Place › Pad, Tab, a typed designator, then a click on Resume placement straight away. The
/// click ends the typing and resumes, the next pad has the typed designator. (A button that appeared between the press
/// and the release took the click and cleared the designator.)
#[test]
fn a_designator_typed_while_paused_survives_the_click_on_resume() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.state_mut().tool = Some(Tool::BoardPad);
    h.run();
    h.hover_at(view.to_screen(Point::new(mil(900.0), mil(500.0))));
    h.run();
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    let designator = h.get_by_label("Designator").rect();
    let field = h
        .query_all(by().role(Role::TextInput))
        .find(|n| (n.rect().center().y - designator.center().y).abs() < 6.0)
        .expect("the field beside Designator");
    let old = field.value().unwrap_or_default();
    field.focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text("MP7");
    h.run();
    let resume = h.get_by_label("Resume placement").rect().center();
    h.hover_at(resume);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: resume,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
    }
    assert!(!h.state().placement_paused, "one click resumes");
    assert_eq!(
        h.state().board_defaults.pad_designator.as_deref(),
        Some("MP7")
    );
    let before = board(&h).pads().len();
    click(&mut h, view.to_screen(Point::new(mil(900.0), mil(500.0))));
    let b = board(&h);
    assert_eq!(b.pads().len(), before + 1);
    assert!(b.pads().iter().any(|p| p.name == "MP7"));
}

/// The reported case: a via placed into poured copper had no net and stayed isolated. It takes the net of the pour, also
/// of a pour on the layer that is not current, and a via beside all copper still has none.
#[test]
fn a_via_placed_into_poured_copper_takes_its_net() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let before = board(&h);
    let pour = before
        .polygons()
        .iter()
        .find(|p| p.fill.as_ref().is_some_and(|f| !f.is_empty()) && p.net.is_some())
        .expect("a poured polygon with a net on the sample board");
    let covers = |at: Point| tr_render::board_pick::net_at(&before, at, mil(12.0), None).is_none();
    let area = pour.outline.bbox();
    let (w, t) = (area.width() / 20, area.height() / 20);
    let at = (2..18)
        .flat_map(|i| (2..18).map(move |k| (i, k)))
        .map(|(i, k)| Point::new(area.min.x + i * w, area.min.y + k * t))
        .find(|at| covers(*at) && tr_render::board_pick::via_net(&before, *at, 0, None) == pour.net)
        .expect("poured copper away from pads and tracks");
    h.state_mut().tool = Some(Tool::BoardVia);
    h.run();
    click(&mut h, view.to_screen(at));
    let b = board(&h);
    let new = b
        .vias()
        .iter()
        .find(|v| before.vias().get(v.id).is_none())
        .expect("a via placed");
    assert_eq!(new.net, pour.net);
}
