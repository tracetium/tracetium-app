//! RUNBOOK §4g gap 14: a middle-click on a document tab closes it like the tab's × (Windows / RefEDA convention); a
//! MODIFIED document asks Save / Don't Save / Cancel first (same path as Ctrl+F4). Synthetic sample.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::mil;
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-mclick-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn tab_open(h: &Harness<'static, TracetiumApp>, doc: &str) -> bool {
    h.state().open_tabs().iter().any(|t| t.title() == doc)
}

/// Centre of the document tab of `doc` (its button's accessible name is "<doc> tab").
fn tab_centre(h: &Harness<'static, TracetiumApp>, doc: &str) -> egui::Pos2 {
    h.get_by_label(&format!("{doc} tab")).rect().center()
}

fn middle_click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Middle,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.run();
}

#[test]
fn middle_click_closes_an_unmodified_document_tab() {
    let mut h = harness("plain");
    assert!(tab_open(&h, DOC) && tab_open(&h, "Top.SchDoc"));
    let c = tab_centre(&h, DOC);
    middle_click(&mut h, c);
    assert!(!tab_open(&h, DOC), "middle-click closed the tab");
    assert!(tab_open(&h, "Top.SchDoc"), "the other document stays open");
}

#[test]
fn middle_click_on_a_modified_document_asks_first() {
    let mut h = harness("dirty");
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
        let f = ed.sheet.of_kind(SchKind::TextFrame).next().unwrap().clone();
        ed.move_by(&[f.id], tr_model::units::Point::new(mil(100.0), 0), "Move");
    }
    h.run();
    let c = tab_centre(&h, DOC);
    middle_click(&mut h, c);
    h.get_by_label("Save changes to Child.SchDoc?");
    assert!(tab_open(&h, DOC), "nothing closes before the answer");
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    assert!(!tab_open(&h, DOC), "Don't Save closes the tab");
}
