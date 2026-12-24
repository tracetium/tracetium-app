//! QUEUE Q-227 phase 5c (render regression gate, D-112): a board object the 2D view has no look for is never
//! dropped silently. A pour without copper and a keepout object are shown as the placeholder `unsupported: <what>`;
//! a board gets ONE Messages line when it is loaded – its placeholders, the objects the 2D view does not draw (3D
//! bodies, until their 2D look is measured) and what the reader of the file left out – and the line jumps to the
//! first of them. The fixture is the sample board with its stored pour fill region damaged by the very byte patch
//! the installed-app step `boardundrawn` applies (tools/install_steps.json): the reader leaves the region out (and
//! says so), the GND pour has no copper. Test input only.
use egui_kittest::Harness;
use tr_model::layer::{Layer, LayerSet, Side};
use tr_model::units::{mm, Point, Rect};
use tr_model::{BoardBuilder, BodyModel, Contour, KeepoutGeom, KeepoutRestrict, PourSettings};
use tr_render::board_inventory::BoardKind;
use tr_ui::inventory;
use tr_ui::messages::Target;
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
const LINE: &str = "[Warning] Demo.PcbDoc: 1 object is shown as a placeholder (polygon pour without copper × 1); file reader: region with a malformed outline × 1";

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// The sample project with the patch of the install step `boardundrawn` applied; it must hit exactly once.
fn patched_sample(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-boardundrawn-{tag}-{}-{:?}",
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
        .find(|s| s["script"] == "boardundrawn")
        .expect("install step `boardundrawn`");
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

fn board_lines(app: &TracetiumApp) -> Vec<(usize, String)> {
    app.messages
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("[Warning] Demo.PcbDoc:"))
        .map(|(i, l)| (i, l.clone()))
        .collect()
}

fn square(x: f64, y: f64, side: f64) -> Contour {
    Contour::rect(Rect::new(Point::mm(x, y), Point::mm(x + side, y + side)))
}

#[test]
fn opening_a_board_with_a_pour_without_copper_writes_one_line_and_shows_the_placeholder() {
    let prj = patched_sample("open");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    assert!(
        board_lines(&app).is_empty(),
        "nothing is said before the board is opened"
    );
    app.open_document(DOC);
    let lines = board_lines(&app);
    assert_eq!(lines.len(), 1, "{:?}", app.messages);
    assert_eq!(lines[0].1, LINE);
    let (pour, at, layer) = {
        let lb = app.project.as_ref().unwrap().boards[DOC].as_ref().unwrap();
        assert_eq!(lb.stats.skipped, vec!["region with a malformed outline"]);
        assert_eq!(lb.board().polygons().len(), 1);
        let p = lb.board().polygons().iter().next().unwrap();
        assert!(p.fill.is_none(), "the damaged fill region is left out");
        assert_eq!(lb.scene.placeholders.len(), 1);
        let ph = &lb.scene.placeholders[0];
        assert_eq!(ph.id, p.id.0);
        assert_eq!(ph.label(), "unsupported: polygon pour without copper");
        assert_eq!(ph.layer, p.layer);
        (p.id, ph.at, ph.layer)
    };
    // the target: the pour, at its placeholder
    let Some(Target::Board {
        doc,
        at: t_at,
        bbox,
        layer: t_layer,
        objects,
    }) = app.message_target(lines[0].0).cloned()
    else {
        panic!("the line has no board target");
    };
    assert_eq!(doc, DOC);
    assert_eq!((t_at, t_layer), (at, Some(layer)));
    assert!(bbox.contains(at));
    assert_eq!(objects, vec![tr_model::ObjectId(pour.0)]);
    // coming back to the board says nothing again
    app.open_document("Top.SchDoc");
    app.open_document(DOC);
    assert_eq!(board_lines(&app).len(), 1);
    // the row's jump: the board in front, the pour selected
    app.open_document("Top.SchDoc");
    assert!(app.message_jump(lines[0].0));
    assert_eq!(
        app.project
            .as_ref()
            .unwrap()
            .board_selection
            .get(DOC)
            .cloned(),
        Some(vec![tr_model::ObjectId(pour.0)])
    );
    // the canvas draws the one placeholder; after Repour All the pour has copper and the placeholder is gone
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    assert_eq!(h.state().last_paint[DOC].unsupported, 1);
    h.state_mut().repour_all(DOC);
    h.run();
    {
        let lb = h.state().project.as_ref().unwrap().boards[DOC]
            .as_ref()
            .unwrap();
        assert!(lb.board().polygon(pour).unwrap().fill.is_some());
        assert!(lb.scene.placeholders.is_empty());
    }
    assert_eq!(h.state().last_paint[DOC].unsupported, 0);
    // (Messages now hold the result of Repour All – a command's result replaces the list)
    assert!(
        h.state()
            .messages
            .iter()
            .any(|l| l.starts_with("Repour All Demo.PcbDoc:")),
        "{:?}",
        h.state().messages
    );
    assert!(board_lines(h.state()).is_empty());
}

/// The untouched sample board: every object has a look, nothing was left out – no line, no placeholder.
#[test]
fn a_board_whose_every_object_is_drawn_gets_no_line() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-boardundrawn-plain-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    assert!(board_lines(&app).is_empty(), "{:?}", app.messages);
    let lb = app.project.as_ref().unwrap().boards[DOC].as_ref().unwrap();
    assert!(lb.scene.placeholders.is_empty());
    assert!(lb.stats.skipped.is_empty());
}

/// A board with one / several objects of each case (the bodies carry no outline, so the 2D view cannot draw them): the three parts of the line, singular and plural.
fn zoo(bodies: usize, keepouts: usize, unpoured: usize) -> tr_model::Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(100.0, 80.0)));
    let top = Layer::Copper(0);
    b.add_track(top, Point::mm(1.0, 1.0), Point::mm(5.0, 1.0), mm(0.2), None);
    for i in 0..unpoured {
        let o = square(5.0 + 12.0 * i as f64, 20.0, 10.0);
        let id = b.add_polygon(&format!("P{i}"), top, o, None, PourSettings::default());
        b.polygon_mut(id).unwrap().fill = None;
    }
    for i in 0..keepouts {
        b.add_keepout(
            LayerSet::One(top),
            KeepoutGeom::Area(tr_model::Shape::new(square(
                5.0 + 12.0 * i as f64,
                40.0,
                8.0,
            ))),
            KeepoutRestrict::default(),
        );
    }
    for i in 0..bodies {
        b.add_body(
            None,
            Layer::Mechanical(1),
            Side::Top,
            BodyModel::Extruded,
            Point::mm(10.0 + 5.0 * i as f64, 60.0),
            [0.0; 3],
            0,
        );
    }
    b.build()
}

#[test]
fn the_line_names_placeholders_undrawn_objects_and_reader_notes() {
    let text = |board: &tr_model::Board, skipped: &[&str]| {
        let skipped: Vec<String> = skipped.iter().map(|s| s.to_string()).collect();
        let ph = tr_render::board::build_scene(board).placeholders;
        inventory::board_message("dir/B.PcbDoc", board, &ph, &skipped)
    };
    assert!(text(&zoo(0, 0, 0), &[]).is_none(), "nothing to say");
    let m = text(&zoo(3, 1, 1), &["a", "b", "a"]).unwrap();
    assert_eq!(
        m.text,
        "[Warning] B.PcbDoc: 2 objects are shown as placeholders (polygon pour without copper × 1, keepout × 1); \
         3 objects are not drawn in the 2D view (3D body × 3); file reader: a × 2, b × 1"
    );
    assert!(matches!(m.target, Some(Target::Board { .. })));
    // one object: singular; a board with bodies alone is targeted at the first body
    let board = zoo(1, 0, 0);
    let m = text(&board, &[]).unwrap();
    assert_eq!(
        m.text,
        "[Warning] B.PcbDoc: 1 object is not drawn in the 2D view (3D body × 1)"
    );
    let body = board.bodies().iter().next().unwrap();
    let Some(Target::Board {
        at,
        objects,
        layer,
        doc,
        ..
    }) = m.target
    else {
        panic!("no target");
    };
    assert_eq!(doc, "dir/B.PcbDoc");
    assert_eq!((at, layer), (body.position, Some(body.layer)));
    assert_eq!(objects, vec![tr_model::ObjectId(body.id.0)]);
    assert_eq!(
        text(&zoo(0, 2, 0), &[]).unwrap().text,
        "[Warning] B.PcbDoc: 2 objects are shown as placeholders (keepout × 2)"
    );
    // reader notes alone: a line without a place
    let m = text(&zoo(0, 0, 0), &["pad with a short geometry block"]).unwrap();
    assert_eq!(
        m.text,
        "[Warning] B.PcbDoc: file reader: pad with a short geometry block × 1"
    );
    assert!(m.target.is_none());
}

#[test]
fn the_headless_inventory_lists_boards_and_fails_on_a_silent_board_object() {
    // the untouched sample project: its board is listed, nothing silent, nothing left out
    let dir = std::env::temp_dir().join(format!("tr-ui-boardundrawn-fresh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let fresh = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let r = inventory::run(&fresh, None, None).unwrap();
    assert_eq!(r.boards.len(), 1);
    assert!(r.boards[0].inventory.objects() > 0);
    assert_eq!(
        (r.silent(), r.placeholders(), r.skipped(), r.unreadable),
        (0, 0, 0, 0),
        "{:?}",
        r.lines()
    );
    assert_eq!(r.exit_code(), 0);

    // the patched board, given directly and through its project: one placeholder, one reader note, not silent
    let prj = patched_sample("inv");
    let pcb = prj.with_file_name(DOC);
    let one = inventory::run(&pcb, None, None).unwrap();
    assert_eq!((one.documents.len(), one.boards.len()), (0, 1));
    assert_eq!((one.silent(), one.placeholders(), one.skipped()), (0, 1, 1));
    assert_eq!(one.exit_code(), 0);
    let inv = &one.boards[0].inventory;
    let pours = inv.of_kind(BoardKind::Polygon);
    assert_eq!((pours.placeholder, pours.drawn, pours.silent), (1, 0, 0));
    let all = inventory::run(&prj, None, None).unwrap();
    assert_eq!(all.boards, one.boards);
    assert!(all.documents.len() >= 2);

    // the gate's test hook: tracks judged as not drawn → silent, exit code 3
    let bad = inventory::run(&pcb, None, Some(BoardKind::Track)).unwrap();
    let tracks = bad.boards[0].inventory.of_kind(BoardKind::Track);
    assert!(tracks.silent > 0 && tracks.drawn == 0);
    assert_eq!(bad.silent(), tracks.silent);
    assert_eq!(bad.exit_code(), inventory::EXIT_SILENT);

    // a 3D body stored without an outline has nothing to draw by (Q-437): silent, the gate says so
    let rep = inventory::Report {
        boards: vec![inventory::BoardDoc {
            inventory: tr_render::board_inventory::inventory(&zoo(2, 0, 0)),
            skipped: 0,
        }],
        ..Default::default()
    };
    assert_eq!((rep.silent(), rep.exit_code()), (2, inventory::EXIT_SILENT));

    // the report: kind and layer names of ours and numbers only – no file name, no path, no reader text
    for rep in [&all, &one, &bad] {
        let j = rep.to_json();
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        assert_eq!(v["ok"], rep.exit_code() == 0);
        assert_eq!(v["silent"], rep.silent());
        assert_eq!(v["skipped"], 1);
        assert_eq!(v["boards"].as_array().unwrap().len(), 1);
        assert_eq!(v["boards"][0]["kind"], "board");
        assert_eq!(v["boards"][0]["placeholder"], 1);
        assert_eq!(
            v["documents"],
            rep.documents.len() + rep.boards.len(),
            "sheets and boards"
        );
        assert!(!j.contains("PcbDoc") && !j.contains("PrjPcb") && !j.contains("malformed"));
        assert!(!j.contains(prj.parent().unwrap().to_str().unwrap()));
        assert!(rep.lines().iter().all(|l| !l.contains("PcbDoc")));
    }
    let v: serde_json::Value = serde_json::from_str(&one.to_json()).unwrap();
    let rows = v["boards"][0]["rows"].as_array().unwrap();
    let pour_row = rows.iter().find(|r| r["kind"] == "polygon pour").unwrap();
    assert_eq!(pour_row["placeholder"], 1);
    assert_eq!(pour_row["layer"], "Copper(1)");
}
