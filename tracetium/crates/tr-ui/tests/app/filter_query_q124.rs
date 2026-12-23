//! QUEUE Q-124 (leftovers of Q-097; parity P-env-0123 / P-env-0124 / P-env-0164 / P-env-0167 / P-pcb-0953): the
//! Filter panel speaks the reference query language (tr_model::query: functions, board facts, lengths with units),
//! warns about unknown keywords, keeps a history per domain and has a Query Helper; Find Similar Objects on a board
//! takes polygon pours only on the active layer; Mask draws the other objects of a board in one grey; the Messages
//! panel scrolls to the newest row.
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::find_similar::Filtering;
use tr_ui::{Tab, TracetiumApp};

const PCB: &str = "Demo.PcbDoc";

fn harness(tag: &str, doc: Option<&str>) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-q124-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    if let Some(d) = doc {
        app.open_document(d);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[PCB]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn set_layer(h: &mut Harness<'static, TracetiumApp>, l: tr_model::Layer) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .layers
        .entry(PCB.to_string())
        .or_default()
        .current = Some(l);
    h.run();
}

#[test]
fn find_similar_pours_only_on_the_active_layer_and_mask_is_monochrome() {
    let mut h = harness("pours", Some(PCB));
    // a second pour, on the top layer; GND_BOTTOM lies on the bottom layer
    let (gnd, top) = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(PCB).unwrap();
        let g = ed.board.polygons().iter().next().unwrap().clone();
        let pts = [
            Point::new(mil(300.0), mil(300.0)),
            Point::new(mil(700.0), mil(300.0)),
            Point::new(mil(700.0), mil(700.0)),
            Point::new(mil(300.0), mil(700.0)),
        ];
        let id = ed.add_polygon(
            tr_model::Layer::Copper(0),
            &pts,
            None,
            "TOPPOUR",
            |_, _| None,
            "Place Polygon",
        );
        (g, id)
    };
    assert_ne!(gnd.layer, tr_model::Layer::Copper(0));
    h.run();
    let fs = tr_ui::board_find_similar(PCB, &board(&h), gnd.id.into()).unwrap();
    // the active layer is the pour's (bottom): only GND_BOTTOM is a polygon there
    set_layer(&mut h, gnd.layer);
    h.state_mut().find_similar = Some(fs.clone());
    h.state_mut().find_similar.as_mut().unwrap().zoom = false;
    h.state_mut().find_similar.as_mut().unwrap().filtering = Filtering::Mask;
    h.run();
    h.get_by_label("Apply").click();
    h.run();
    let sel = h.state().project.as_ref().unwrap().board_selection[PCB].clone();
    assert_eq!(
        sel,
        vec![gnd.id.into()],
        "only the pour of the active layer"
    );
    // Mask is monochrome: the board's layers are drawn in one grey under the matched pour
    h.run();
    h.run();
    let mono = h.state().last_paint[PCB].mono;
    assert!(mono > 0, "masked board drawn in grey");
    assert!(
        tr_render::board::mask_grey(1.0).r() < tr_render::board::mask_grey(0.1).r(),
        "a stronger mask is a darker grey"
    );
    let g = tr_render::board::mask_grey(0.8);
    assert!(g.r() == g.g() && g.g() == g.b(), "grey");
    // the top layer active: only TOPPOUR
    set_layer(&mut h, tr_model::Layer::Copper(0));
    h.get_by_label("Apply").click();
    h.run();
    let sel = h.state().project.as_ref().unwrap().board_selection[PCB].clone();
    assert_eq!(sel, vec![top.into()], "the top layer's pour only");
    // Dim keeps the colours: no grey layers
    h.state_mut().find_similar.as_mut().unwrap().filtering = Filtering::Dim;
    h.get_by_label("OK").click();
    h.run();
    h.run();
    assert_eq!(
        h.state().project.as_ref().unwrap().result_filter[PCB].mode,
        Filtering::Dim
    );
    assert_eq!(h.state().last_paint[PCB].mono, 0, "Dim is a veil, not grey");
    // the Filter panel looks at the pours of every layer
    h.state_mut().filter_panel.expr = "(ObjectKind = 'Polygon')".into();
    h.state_mut().filter_panel.zoom = false;
    h.state_mut().show_panel(Tab::Filter);
    h.run();
    h.get_by_label("Apply Filter").click();
    h.run();
    assert_eq!(h.state().filter_panel.last, Some(2), "both pours");
    assert_eq!(h.state().filter_panel.filtering, Filtering::Mask);
    h.run();
    assert!(h.state().last_paint[PCB].mono > 0);
}

#[test]
fn filter_panel_reference_query_language_history_and_helper() {
    let mut h = harness("query", Some(PCB));
    let b = board(&h);
    let sig = b.nets().iter().find(|n| n.name == "SIG").unwrap().id;
    let sig_tracks = b.tracks().iter().filter(|t| t.net == Some(sig)).count();
    assert!(sig_tracks > 0);
    h.state_mut().show_panel(Tab::Filter);
    h.state_mut().filter_panel.zoom = false;
    h.state_mut().filter_panel.filtering = Filtering::Normal;
    h.run();
    // the query language's own keywords on the board's facts (Create Expression would write attributes)
    h.state_mut().filter_panel.expr = "IsTrack And InNet('SIG')".into();
    h.run();
    h.get_by_label("Apply Filter").click();
    h.run();
    assert_eq!(h.state().filter_panel.error, None);
    assert_eq!(h.state().filter_panel.last, Some(sig_tracks));
    assert!(
        h.query_by_label(&format!("Filter: {sig_tracks} matching object"))
            .is_some()
            || h.state().messages.iter().any(|m| m.starts_with("Filter: "))
    );
    // an attribute with a length written with its unit
    let w = b
        .tracks()
        .iter()
        .find(|t| t.net == Some(sig))
        .unwrap()
        .width;
    let same_width = b
        .tracks()
        .iter()
        .filter(|t| t.component.is_none() && t.width == w)
        .count();
    h.state_mut().filter_panel.expr = format!(
        "(ObjectKind = 'Track') And (AsMils(Width) = {})",
        tr_model::units::to_mil(w)
    );
    h.run();
    h.get_by_label("Apply Filter").click();
    h.run();
    assert_eq!(h.state().filter_panel.last, Some(same_width));
    // a typing error: said (with the keyword it most likely means), the term matches nothing
    h.state_mut().filter_panel.expr = "IsTrak".into();
    h.run();
    h.get_by_label("Apply Filter").click();
    h.run();
    let note = h.state().filter_panel.note.clone().unwrap_or_default();
    assert!(note.contains("istrak (did you mean istrack?)"), "{note}");
    assert!(h.query_by_label(&note).is_some(), "shown in the panel");
    assert_eq!(h.state().filter_panel.last, Some(0));
    // a syntax error names the column
    h.state_mut().filter_panel.expr = "(Net = 'SIG'".into();
    h.run();
    h.get_by_label("Apply Filter").click();
    h.run();
    let err = h.state().filter_panel.error.clone().unwrap();
    assert!(err.starts_with("Expression: column "), "{err}");
    // History: the applied expressions of the PCB domain, newest first (the broken one is not kept)
    assert_eq!(
        h.state().filter_panel.history(true)[..3],
        [
            "IsTrak".to_string(),
            format!(
                "(ObjectKind = 'Track') And (AsMils(Width) = {})",
                tr_model::units::to_mil(w)
            ),
            "IsTrack And InNet('SIG')".to_string()
        ]
    );
    assert!(h.state().filter_panel.history(false).is_empty());
    h.get_by_label("History").click();
    h.run();
    h.get_by_label("IsTrack And InNet('SIG')").click();
    h.run();
    assert_eq!(h.state().filter_panel.expr, "IsTrack And InNet('SIG')");
    assert_eq!(h.state().filter_panel.error, None);
    // Query Helper: categories, Mask, double-click inserts, Check Syntax, OK
    h.state_mut().filter_panel.expr = "IsVia And".into();
    h.run();
    h.get_by_label("Helper").click();
    h.run();
    assert!(h.query_by_label("Query Helper").is_some());
    h.get_by_label("PCB Functions").click();
    h.run();
    h.state_mut().filter_panel.helper.as_mut().unwrap().mask = "innet".into();
    h.run();
    // a double-click on the keyword (> 0.6 s after the last click, so it is no triple click)
    let c = h.get_by_label("innet").rect().center();
    h.hover_at(c);
    h.run();
    h.run_steps(150);
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos: c,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.step();
    h.run();
    assert_eq!(h.state().filter_panel.expr, "IsVia And innet");
    for w in ["(", ")"] {
        h.get_by_label(w).click();
        h.run();
    }
    assert_eq!(h.state().filter_panel.expr, "IsVia And innet ()");
    assert!(h.query_all(By::new().label("innetclass")).next().is_some());
    h.state_mut().filter_panel.expr = "IsVia And innet('SIG')".into();
    h.run();
    h.get_by_label("Check Syntax").click();
    h.run();
    assert!(h.query_by_label("Syntax OK").is_some());
    h.state_mut().filter_panel.expr = "IsVia And (".into();
    h.run();
    h.get_by_label("Check Syntax").click();
    h.run();
    assert!(h
        .query_all(By::new().label_contains("Syntax error: column"))
        .next()
        .is_some());
    h.get_by_label("OK").click();
    h.run();
    assert!(h.state().filter_panel.helper.is_none());
    assert!(h.query_by_label("Query Helper").is_none());
    // Esc closes it too (UX baseline: every dialog closes by × and Esc)
    h.get_by_label("Helper").click();
    h.run();
    assert!(h.state().filter_panel.helper.is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(
        h.state().filter_panel.helper.is_none(),
        "Esc closed the helper"
    );
}

#[test]
fn messages_panel_scrolls_to_the_newest_row() {
    let mut h = harness("msgs", None);
    // a new list starts at its top (a check's summary line first)
    h.state_mut().messages = (0..200).map(|k| format!("Note row {k:03}")).collect();
    h.run();
    h.run();
    h.run();
    assert!(h.query_by_label("Note row 000").is_some(), "the list's top");
    assert!(h.query_by_label("Note row 199").is_none());
    // one new row: the list scrolls to it – the newest row is in view, the oldest is not
    h.state_mut().messages.push("Note row 200".into());
    h.run();
    h.run();
    assert!(
        h.query_by_label("Note row 200").is_some(),
        "the newest row is in view"
    );
    assert!(h.query_by_label("Note row 000").is_none());
    // a batch of new rows: shown from its first row
    for k in 201..260 {
        h.state_mut().messages.push(format!("Note row {k:03}"));
    }
    h.run();
    h.run();
    assert!(
        h.query_by_label("Note row 201").is_some(),
        "the batch's first row"
    );
    assert!(h.query_by_label("Note row 200").is_none());
    // nothing added: the list stays
    h.run();
    assert!(h.query_by_label("Note row 201").is_some());
}

#[test]
fn shift_f_click_on_the_bottom_pour_with_the_top_layer_active() {
    // the installed ui-script's path: Shift+F, a click inside GND_BOTTOM (200,200) mil, Apply
    let mut h = harness("shiftf", Some(PCB));
    let b = board(&h);
    // nothing but the pour there (a free pad sits at (300,900))
    let q = Point::new(mil(200.0), mil(200.0));
    assert_eq!(
        tr_render::board_pick::pick_board(&b, q, mil(10.0), &|_| true),
        None
    );
    let view = *h.state().project.as_ref().unwrap().views.get(PCB).unwrap();
    let pos = view.to_screen(q);
    h.hover_at(pos);
    h.run();
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F);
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
    let fs = h.state().find_similar.clone().expect("the window is open");
    assert_eq!(fs.attrs[0].value, "Polygon", "{:?}", fs.reference_label);
    h.state_mut().find_similar.as_mut().unwrap().zoom = false;
    h.get_by_label("Apply").click();
    h.run();
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m == "Find Similar Objects: 0 matching objects in Demo.PcbDoc"),
        "{:?}",
        h.state().messages
    );
}

/// R-Q-124 (review of Q-124, S1): on a sheet, Find Similar › Create Expression on a part's designator writes
/// `(ObjectKind = 'Designator')` and Filter › Apply Filter finds the same designators (before: 0 – the panel only
/// looked at top-level objects); `IsParameter` finds the part parameters; an `Is<Kind>` word that is no kind of a
/// sheet (`IsWier`, the board word `IsTrack`) is said and not evaluated, so its `Not` matches nothing (before: all).
#[test]
fn sheet_filter_finds_part_texts_and_refuses_unknown_is_words() {
    use tr_model::sch::SchKind;
    const SCH: &str = "Child.SchDoc";
    let mut h = harness("rq124", Some(SCH));
    let (des, n_des, n_par, n_wire) = {
        let p = h.state().project.as_ref().unwrap();
        let s = &p.sheets[SCH].as_ref().unwrap().sheet;
        let texts = |k: SchKind| -> Vec<tr_model::sch::SchId> {
            s.live()
                .filter(|o| o.owner.is_some() && o.kind == k && s.child_visible(o))
                .map(|o| o.id)
                .collect()
        };
        let d = texts(SchKind::Designator);
        let wires = s
            .live()
            .filter(|o| o.owner.is_none() && o.kind == SchKind::Wire)
            .count();
        (d[0], d.len(), texts(SchKind::Parameter).len(), wires)
    };
    assert!(n_des >= 1 && n_par > 0 && n_wire > 0);
    let fs = {
        let p = h.state().project.as_ref().unwrap();
        let s = &p.sheets[SCH].as_ref().unwrap().sheet;
        tr_ui::sheet_find_similar(SCH, s, des).unwrap()
    };
    h.state_mut().find_similar = Some(fs);
    {
        let fs = h.state_mut().find_similar.as_mut().unwrap();
        fs.zoom = false;
        fs.filtering = Filtering::Normal;
        fs.create_expression = true;
    }
    h.run();
    assert_eq!(h.state_mut().find_similar_apply(), n_des);
    h.run();
    let expr = h.state().filter_panel.expr.clone();
    assert!(expr.contains("ObjectKind = 'Designator'"), "{expr}");
    h.state_mut().filter_panel.zoom = false;
    h.state_mut().filter_panel.filtering = Filtering::Normal;
    h.state_mut().filter_panel.note = Some("stale".into());
    h.run();
    // the expression Create Expression just wrote finds the same designators
    assert_eq!(h.state_mut().filter_panel_apply(), Some(n_des), "{expr}");
    assert_eq!(h.state().filter_panel.note, None);
    for (e, want) in [
        ("IsDesignator", n_des),
        ("IsParameter", n_par),
        ("ObjectKind = 'Parameter'", n_par),
        ("IsWire", n_wire),
    ] {
        h.state_mut().filter_panel.expr = e.into();
        assert_eq!(h.state_mut().filter_panel_apply(), Some(want), "{e}");
        assert_eq!(h.state().filter_panel.note, None, "{e}");
    }
    // a typing error and a board word: said, not evaluated – the Not of them matches nothing
    for (e, said) in [
        ("Not IsWier", "iswier (did you mean iswire?)"),
        ("Not IsTrack", "istrack"),
    ] {
        h.state_mut().filter_panel.expr = e.into();
        assert_eq!(h.state_mut().filter_panel_apply(), Some(0), "{e}");
        let note = h.state().filter_panel.note.clone().unwrap_or_default();
        assert!(note.to_lowercase().contains(said), "{e}: {note}");
    }
    // a known kind still works with Not, and an Or with an unknown word keeps the known part
    h.state_mut().filter_panel.expr = "Not IsWire".into();
    let not_wire = h.state_mut().filter_panel_apply().unwrap();
    assert!(not_wire > 0);
    h.state_mut().filter_panel.expr = "IsWire Or IsWier".into();
    assert_eq!(h.state_mut().filter_panel_apply(), Some(n_wire));
    h.run();
}
