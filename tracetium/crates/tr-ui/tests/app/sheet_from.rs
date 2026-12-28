//! QUEUE Q-382 – the way through the window: Design › Create Sheet Symbol From Sheet asks for the sheet, the symbol
//! hangs on the pointer and one click places it; Create Sheet From Sheet Symbol waits for a click on a symbol.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::adddoc::NewDocKind;
use tr_ui::{Tool, TracetiumApp};

const TOP: &str = "Top.SchDoc";

type App = Harness<'static, TracetiumApp>;

fn click(h: &mut App, label: &str) {
    h.get_by_label(label).click();
    h.run();
    h.run();
}

fn click_at(h: &mut App, x: f64, y: f64) {
    let view = h.state().project.as_ref().unwrap().views[TOP];
    let pos = view.to_screen(Point::new(mil(x), mil(y)));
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
    h.run();
}

fn symbols(h: &App) -> usize {
    let p = h.state().project.as_ref().unwrap();
    let sheet = &p.sheets[TOP].as_ref().unwrap().sheet;
    sheet.of_kind(SchKind::SheetSymbol).count()
}

#[test]
fn a_symbol_is_placed_from_a_sheet_and_a_sheet_made_from_a_symbol() {
    let dir = std::env::temp_dir().join(format!("tr-ui-sheet-from-app-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let new = app.add_new_document(NewDocKind::Schematic).unwrap();
    app.open_document(TOP);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    // Esc and Cancel leave everything as it was
    for esc in [true, false] {
        click(&mut h, "Design");
        click(&mut h, "Create Sheet Symbol From Sheet…");
        h.get_by_label("1 port");
        if esc {
            h.key_press(egui::Key::Escape);
            h.run();
            h.run();
        } else {
            click(&mut h, "Cancel");
        }
        assert!(h.state().sheet_choice.is_none());
        assert!(h.state().tool.is_none());
    }
    click(&mut h, "Design");
    click(&mut h, "Create Sheet Symbol From Sheet…");
    click(&mut h, "Place Symbol");
    assert!(matches!(h.state().tool, Some(Tool::SymbolFromSheet(_))));
    click_at(&mut h, 5000.0, 6500.0);
    assert_eq!(symbols(&h), 2);
    assert!(h.state().tool.is_none(), "one click, one symbol");
    let said = h.state().messages.last().unwrap().clone();
    assert!(
        said.contains("U_Child for Child.SchDoc placed with 1 sheet entry"),
        "{said}"
    );
    // the symbol of the sample names another file now
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor(TOP).unwrap();
    let mut text = ed
        .sheet
        .of_kind(SchKind::SheetFileName)
        .next()
        .unwrap()
        .clone();
    text.text = "Power.SchDoc".into();
    ed.change_and_add(vec![text], Vec::new(), "test");
    click(&mut h, "Design");
    click(&mut h, "Create Sheet From Sheet Symbol");
    assert!(h.state().pick_cmd.is_some());
    // a click on the wire is refused and the command waits on
    click_at(&mut h, 4500.0, 4500.0);
    assert!(h.state().pick_cmd.is_some());
    let said = h.state().messages.last().unwrap();
    assert!(said.contains("that is no sheet symbol"), "{said}");
    click_at(&mut h, 2000.0, 4500.0);
    assert!(h.state().pick_cmd.is_none());
    assert_eq!(h.state().active_doc.as_deref(), Some("Power.SchDoc"));
    let said = h.state().messages.last().unwrap();
    assert!(said.contains("Power.SchDoc created with 2 ports"), "{said}");
    assert!(h.state().project.as_ref().unwrap().is_new("Power.SchDoc"));
    assert_ne!(new, "Power.SchDoc");
}
