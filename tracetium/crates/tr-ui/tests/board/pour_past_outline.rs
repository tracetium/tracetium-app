//! Q-456 – poured copper past the board outline is said by every output the board is made from.
use tr_model::{Contour, Point, Rect};
use tr_ui::{OutputKind, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

/// The sample project; with `past` its pour is drawn and poured 100 mil past the left edge of the board.
fn sample(name: &str, past: bool) -> (std::path::PathBuf, TracetiumApp) {
    sized(name, past, None)
}

/// [`sample`] on a board `wide` mil wide.
fn sized(name: &str, past: bool, wide: Option<f64>) -> (std::path::PathBuf, TracetiumApp) {
    let dir = std::env::temp_dir().join(format!("tr-ui-past-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let x = if past { -100.0 } else { 100.0 };
    let area = Contour::rect(Rect::new(Point::mil(x, 100.0), Point::mil(1400.0, 1000.0)));
    let project = app.project.as_mut().unwrap();
    project.board_editor(DOC).unwrap().edit_with("Test", |b| {
        let id = b.board().polygons().iter().next().unwrap().id;
        b.polygon_mut(id).unwrap().outline = area;
        if let Some(w) = wide {
            b.outline_rect(Rect::new(Point::ORIGIN, Point::mil(w, 1200.0)));
        }
    });
    app.repour_all(DOC);
    (dir, app)
}

fn said(app: &TracetiumApp) -> usize {
    let start = "[Warning] Copper past the board outline: polygon pour GND_BOTTOM.";
    app.messages.iter().filter(|m| m.starts_with(start)).count()
}

#[test]
fn the_outputs_with_copper_say_it_and_the_others_do_not() {
    for past in [false, true] {
        let (dir, mut app) = sample("menu", past);
        for (kind, copper) in [
            (OutputKind::Gerber, true),
            (OutputKind::Odb, true),
            (OutputKind::Ipc2581, true),
            (OutputKind::Bom, false),
        ] {
            assert!(!app.generate_outputs(DOC, kind).is_empty());
            let want = usize::from(past && copper);
            assert_eq!(said(&app), want, "{kind:?}: {:?}", app.messages);
        }
        // an output job says it once, however many of its outputs hold copper
        app.generate_outjob("Demo.OutJob");
        assert_eq!(said(&app), usize::from(past), "{:?}", app.messages);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn order_pcb_says_it_before_the_package_is_saved() {
    for past in [false, true] {
        let (dir, mut app) = sample("order", past);
        app.save_all_documents();
        app.open_order_pcb(DOC);
        app.order_pcb_refresh();
        app.order_pcb_wait();
        let w = app.order_pcb.as_ref().unwrap();
        assert!(w.built.is_some(), "{:?} {:?}", w.error, app.messages);
        assert_eq!(w.past_outline.is_some(), past, "{:?}", w.past_outline);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A board wider than the polygon engine's range (about 1 m to each side): the outputs and the package are made.
#[test]
fn a_board_1200_mm_wide_gets_its_outputs_and_the_warning() {
    for past in [false, true] {
        let (dir, mut app) = sized("wide", past, Some(47_244.0));
        for kind in [OutputKind::Gerber, OutputKind::Odb, OutputKind::Ipc2581] {
            assert!(!app.generate_outputs(DOC, kind).is_empty());
            assert_eq!(said(&app), usize::from(past), "{:?}", app.messages);
        }
        app.save_all_documents();
        app.open_order_pcb(DOC);
        app.order_pcb_refresh();
        app.order_pcb_wait();
        let w = app.order_pcb.as_ref().unwrap();
        assert!(w.built.is_some(), "{:?} {:?}", w.error, app.messages);
        assert_eq!(w.past_outline.is_some(), past, "{:?}", w.past_outline);
        let _ = std::fs::remove_dir_all(dir);
    }
}
