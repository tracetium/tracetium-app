//! QUEUE Q-227 phase 5b (render regression gate): an object on a layer the 2D view did not list – Top / Bottom Paste,
//! Top / Bottom Solder Mask, Drill Guide, Drill Drawing, a mechanical layer the stack-up does not name – could never
//! be seen (and was still clicked, invisibly). Such a layer is now part of the board's layers: off by default like
//! before, offered in View Configuration, drawn and clickable once switched on. The fixture is the sample board with
//! its SIG track moved to Top Paste by the very byte patch the installed-app step `boardlayers` applies
//! (tools/install_steps.json), so a sample change that breaks that patch fails here first. Test input only.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::layer::{Layer, Side};
use tr_model::units::Point;
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
const PASTE: Layer = Layer::Paste(Side::Top);

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// The sample project with the patch of the install step `boardlayers` applied; it must hit exactly once.
fn patched_sample(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-boardlayers-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let steps: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/install_steps.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let step = steps["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["script"] == "boardlayers")
        .expect("install step `boardlayers`");
    let patches = step["patch"].as_array().unwrap();
    assert_eq!(patches.len(), 1);
    for p in patches {
        let rel = p["path"].as_str().unwrap();
        let file = dir.join(rel.split_once('/').unwrap().1);
        let (find, rep) = (
            hex(p["find"].as_str().unwrap()),
            hex(p["replace"].as_str().unwrap()),
        );
        assert_eq!(find.len(), rep.len());
        let mut b = std::fs::read(&file).unwrap();
        let hits: Vec<usize> = (0..=b.len() - find.len())
            .filter(|i| b[*i..*i + find.len()] == find[..])
            .collect();
        assert_eq!(hits.len(), 1, "patch of {rel} must hit exactly once");
        b[hits[0]..hits[0] + rep.len()].copy_from_slice(&rep);
        std::fs::write(&file, b).unwrap();
    }
    prj
}

fn harness(prj: &std::path::Path) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn screen(h: &Harness<'static, TracetiumApp>, p: Point) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    view.to_screen(p)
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

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
}

fn layers_drawn(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().last_paint[DOC].shapes
}

fn paste_hidden(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().project.as_ref().unwrap().layers[DOC]
        .hidden
        .contains(&PASTE)
}

#[test]
fn a_track_on_top_paste_is_off_by_default_and_shown_and_clicked_once_its_layer_is_on() {
    let prj = patched_sample("paste");
    let mut h = harness(&prj);
    h.run();
    let (track, mid) = {
        let lb = h.state().project.as_ref().unwrap().boards[DOC]
            .as_ref()
            .unwrap();
        let on_paste: Vec<_> = lb
            .board()
            .tracks()
            .iter()
            .filter(|t| t.layer == PASTE)
            .collect();
        assert_eq!(on_paste.len(), 1, "the patched track is read on Top Paste");
        assert_eq!(lb.board().tracks().len(), 1);
        let t = on_paste[0];
        assert!(
            lb.scene.present_layers().contains(&PASTE),
            "the layer is one of the board's layers"
        );
        let id: tr_model::ObjectId = t.id.into();
        (
            id,
            Point::new((t.start.x + t.end.x) / 2, (t.start.y + t.end.y) / 2),
        )
    };
    // off by default: no layer tab, not drawn, and the invisible track is not what a click gets
    assert!(paste_hidden(&h));
    assert!(h.query_by_label("Top Paste").is_none(), "no layer tab");
    let before = layers_drawn(&h);
    let pos = screen(&h, mid);
    click(&mut h, pos);
    assert!(
        !selection(&h).contains(&track),
        "a track on a layer that is off is not clicked: {:?}",
        selection(&h)
    );
    // View Configuration offers the layer
    let free = screen(&h, Point::mil(1000.0, 1000.0));
    h.hover_at(free);
    h.run();
    h.key_press(egui::Key::L);
    h.run();
    h.get_by_label("View Configuration tab");
    h.get_by_label("Top Paste").click();
    h.run();
    assert!(!paste_hidden(&h));
    assert_eq!(layers_drawn(&h), before + 1, "one more layer is drawn");
    // Q-232 ph1: the dock tab is closed by View › Panels › View Configuration (a panel ignores Esc)
    h.get_by_label("View").click();
    h.run();
    h.get_by_label("Panels › View Configuration").click();
    h.run();
    h.run();
    assert!(h.query_by_label("View Configuration tab").is_none());
    h.get_by_label("Top Paste"); // its layer tab
    click(&mut h, pos);
    assert_eq!(selection(&h), vec![track], "the shown track is clicked");
}

/// The unpatched sample keeps its layers: nothing new is listed for a board without such objects.
#[test]
fn a_board_without_objects_on_those_layers_lists_no_new_layer() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-boardlayers-plain-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let h = harness(&prj);
    let lb = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap();
    let present = lb.scene.present_layers();
    assert!(
        !present.iter().any(|l| matches!(
            l,
            Layer::Paste(_) | Layer::SolderMask(_) | Layer::DrillGuide | Layer::DrillDrawing
        )),
        "{present:?}"
    );
}
