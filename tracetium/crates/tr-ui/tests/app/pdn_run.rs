//! Run Analysis, the results, the map and the report in the application (docs/pdn-ui.md, sections 3.5 to 3.9), on the
//! board with a known voltage drop (`tr_pdn_cases::sample_board`): 2 A through U1 lose 5.96 mV in the supply and
//! 4.93 mV in the ground, worked out by hand in the case `dc-sample-board`.
use std::path::PathBuf;

use egui::accesskit::Role;
use egui::Key;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_edit::BoardEditor;
use tr_model::units::{mm, Point};
use tr_model::{Board, Layer, ObjectId};
use tr_pdn::{CancelToken, NetKey};
use tr_pdn_tree::edit::{candidates, Part};
use tr_pdn_tree::settings::{Detail, Limit, NetRole, PowerNetwork};
use tr_render::power_map::MapKind;
use tr_ui::pdn::change::{Change, Field};
use tr_ui::pdn::results::NO_RESULT;
use tr_ui::pdn::run::{analyse, Analysis, Stage, WayOut};
use tr_ui::pdn::tables::{Kind, Tables};
use tr_ui::pdn::view::Step;
use tr_ui::TracetiumApp;

const DOC: &str = "Sample.PcbDoc";
type H = Harness<'static, TracetiumApp>;

/// A project with nothing but the sample board, which has no file format of its own: it takes the place of a read one.
fn start(tag: &str, board: Board) -> H {
    let dir = std::env::temp_dir().join(format!("tr-ui-pdnr-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let prj = dir.join("Power.PrjPcb");
    let text = format!("[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath={DOC}\r\n");
    std::fs::write(&prj, text).unwrap();
    tr_io_refeda::sample::write_sample_pcbdoc(&dir.join(DOC)).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let p = app.project.as_mut().unwrap();
    p.load_board(DOC).as_ref().expect("the board is read");
    let Some(Ok(lb)) = p.boards.get_mut(DOC) else {
        panic!("no board");
    };
    lb.ed = BoardEditor::new(board);
    lb.scene_rev = u64::MAX;
    lb.refresh();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1700.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(4);
    h
}

fn change(h: &mut H, c: Change) {
    let app = h.state_mut();
    app.edit_power_setup(DOC, "Test", |doc, basis, ids| c.apply(doc, basis, ids))
        .unwrap();
}

fn setup(h: &mut H) -> PowerNetwork {
    h.state_mut().power_setup(DOC).unwrap().unwrap().clone()
}

/// J1 feeds 3.3 V, U1 takes 2 A, the holes are plated with 25 µm.
fn fill(h: &mut H) {
    let nets = vec![
        ("P3V3".to_string(), NetRole::Supply),
        ("GND".to_string(), NetRole::Ground),
    ];
    change(h, Change::Take(nets));
    for (name, part, field, value) in [
        ("J1", Part::Source, Field::Voltage, 3_300_000),
        ("U1", Part::Load, Field::Current, 2_000_000),
    ] {
        let doc = setup(h);
        let basis = h.state_mut().power_basis(DOC).unwrap();
        let supply = doc.nets.iter().find(|n| n.net == "P3V3").unwrap().id;
        let all = candidates(&doc, &basis.netlist);
        let c = all.iter().find(|c| c.component.designator == name).unwrap();
        change(h, Change::AddPart(c.component.clone(), supply, part));
        let doc = setup(h);
        let of = |d: &&tr_pdn_tree::settings::PowerDevice| d.component.designator == name;
        let id = doc.devices.iter().find(of).unwrap().id;
        change(h, Change::Value(id, field, Some(value)));
    }
    change(h, Change::Plating(Some(25_000)));
    h.state_mut().show_power_analysis();
    h.run_steps(6);
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(6);
}

/// Presses the button and waits for the worker.
fn run(h: &mut H, button: &str) {
    click(h, button);
    assert!(h
        .state_mut()
        .wait_power_analysis(std::time::Duration::from_secs(120)));
    h.run_steps(6);
}

fn done(h: &H) -> &Analysis {
    let runs = &h.state().pdn.runs;
    &runs.done(DOC).expect("a result").analysis
}

fn outdated(h: &H) -> bool {
    h.state().pdn.runs.done(DOC).expect("a result").outdated
}

fn has(h: &H, text: &str) -> bool {
    h.query_by_label(text).is_some() || h.query_all_by_label_contains(text).next().is_some()
}

fn messages(h: &H) -> String {
    h.state().messages.join("\n")
}

fn ready(tag: &str) -> H {
    let mut h = start(tag, tr_pdn_cases::sample_board());
    fill(&mut h);
    h
}

fn editor(h: &mut H) -> &mut BoardEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    match p.boards.get_mut(DOC) {
        Some(Ok(lb)) => &mut lb.ed,
        _ => panic!("no board"),
    }
}

fn near(value: f64, want: f64, share: f64) {
    assert!(
        (value - want).abs() <= want.abs() * share,
        "{value} is not {want}"
    );
}

/// From the setup to the result: the drops are those worked out by hand, and the same run gives the same numbers.
#[test]
fn a_run_gives_the_known_drops() {
    let mut h = ready("drops");
    assert!(h.get_by_label("4 Results").accesskit_node().is_disabled());
    run(&mut h, "Run Analysis");
    let first = done(&h).result.clone();
    let drop = |net: &str| {
        let of = |r: &&tr_pdn::RailResult| r.net == NetKey(net.into());
        first.rails.iter().find(of).unwrap().worst_drop
    };
    near(drop("P3V3"), 5.956_8e-3, 0.01);
    near(drop("GND"), 4.926_1e-3, 0.01);
    assert_eq!(h.state().pdn.panel.step, Step::Results);
    assert!(h.query_by_label(tr_pdn_report::NOT_MEASURED).is_some());
    assert!(
        messages(&h).starts_with("Power Analysis Sample.PcbDoc: 2 rails, 0 places over a limit")
    );
    run(&mut h, "Run Analysis");
    assert_eq!(done(&h).result, first);
}

/// T1, T2, T5: worst rail first, states that name the estimate, the pins with the currents, the assumptions.
#[test]
fn the_tables_show_the_result() {
    let mut h = ready("tables");
    run(&mut h, "Run Analysis");
    let t = &done(&h).tables;
    let rails = t.get(Kind::Rails);
    assert_eq!(rails.rows.len(), 2);
    let row = rails.row_text(0);
    let cells: Vec<&str> = row.split('\t').collect();
    assert_eq!(cells[..1], ["P3V3"]);
    assert_eq!(cells[2..6], ["0.18 %", "OK (estimate)", "3.3 V", "3.294 V"]);
    assert!(rails.row_text(1).starts_with("GND\t4.9"));
    let vias = t.get(Kind::Vias);
    let free = vias
        .rows
        .iter()
        .filter(|r| r.cells[0].text.starts_with("Via "));
    assert_eq!(free.count(), 4);
    // J1 sits on top, so its leads are soldered on the bottom: the supply reaches the track on top through the
    // plating of J1.1. By hand: the track is 50 mm by 2 mm, 25 squares of 0.49 mOhm (35 um at 20 C), plus 0.34 mOhm in
    // the 1 mm hole; the way through the fills is 2 x 3.75 squares plus four 0.4 mm vias side by side, 3.9 mOhm; U1.1
    // and U1.2 are one pin, so the track carries 2 A x 3.9 / (12.6 + 3.9) = 0.47 A and the hole drops 0.16 mV
    let pin = vias
        .rows
        .iter()
        .find(|r| r.cells[0].text == "J1.1")
        .unwrap();
    let texts: Vec<&str> = pin.cells.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts[3..], ["473.6 mA", "-160 µV", "OK (estimate)"]);
    // a hole whose soldered layer is not known still holds the pin at one potential and is not checked
    let a = done(&h);
    let mut problem = a.problem.clone();
    for t in problem.nets.iter_mut().flat_map(|n| n.terminals.iter_mut()) {
        t.soldered = None;
    }
    let mut unknown = Analysis {
        board: a.board.clone(),
        inputs: a.inputs.clone(),
        problem,
        result: a.result.clone(),
        layers: a.layers.clone(),
        tables: Default::default(),
    };
    unknown.tables = Tables::new(&unknown);
    let pin = unknown
        .tables
        .get(Kind::Vias)
        .rows
        .iter()
        .find(|r| r.cells[0].text == "J1.1")
        .unwrap();
    let texts: Vec<&str> = pin.cells.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts[3..], ["–", "–", "Component pin, not checked"]);
    let pins: f64 = done(&h).result.pins.iter().map(|p| p.current).sum();
    assert!(pins.abs() < 1e-6, "{pins}");
    let said = t
        .get(Kind::Assumptions)
        .text(&t.get(Kind::Assumptions).sorted(None));
    for text in [
        "Copper at 20 °C",
        "Voltage drop up to 2.5 %",
        "Current per via up to 800 mA",
    ] {
        assert!(said.contains(text), "{text}: {said}");
    }
    for id in ["net:", "pad:", "via:", "devices["] {
        assert!(!said.contains(id), "{said}");
    }

    let first = rails.row_text(0).replace('\t', " | ");
    let second = rails.row_text(1).replace('\t', " | ");
    let above =
        |h: &H, a: &str, b: &str| h.get_by_label(a).rect().top() < h.get_by_label(b).rect().top();
    assert!(above(&h, &first, &second));
    click(&mut h, "Sort by Drop");
    assert!(above(&h, &first, &second));
    click(&mut h, "Sort by Drop");
    assert!(above(&h, &second, &first));
    click(&mut h, "Pins");
    assert!(has(&h, "U1 | 1 | P3V3"));
    click(&mut h, "Violations");
    assert!(has(&h, "No place is over a limit."));
    assert!(has(&h, "Some limits are estimates, see Assumptions."));
    click(&mut h, "Assumptions");
    assert!(has(&h, "Copper at 20 °C"));
}

/// T3, T4: a broken limit is in the table and in Messages with its place, and a double-click goes there.
#[test]
fn a_broken_limit_is_named_with_its_place() {
    let mut h = ready("limit");
    change(&mut h, Change::Limit(2, Limit::Set(100_000)));
    h.run_steps(3);
    run(&mut h, "Run Analysis");
    assert!(!done(&h).result.violations.is_empty());
    let text = messages(&h);
    // the hole of J1.1 first (473.6 mA, see the_tables_show_the_result), then the vias beside the fills, which share
    // the other 1.53 A
    assert!(
        text.contains(
            "[Error] P3V3: Via current 473.6 mA is over 100 mA, Top Layer at (4.000, 23.000)"
        ),
        "{text}"
    );
    assert!(text.contains("[Error] P3V3: Via current 38"), "{text}");
    assert!(text.contains("is over 100 mA"), "{text}");
    click(&mut h, "Vias");
    let row = done(&h).tables.get(Kind::Vias).row_text(0);
    assert!(row.ends_with("Over limit"), "{row}");
    let place = done(&h).tables.get(Kind::Vias).rows[0]
        .place
        .clone()
        .unwrap();
    let label = row.replace('\t', " | ");
    let at = h.get_by_label(&label).rect().left_center() + egui::vec2(20.0, 0.0);
    h.hover_at(at);
    // the clicks before do not count
    h.run_steps(150);
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    h.run_steps(6);
    // the first row is the hole of J1.1: the jump selects the pad's component, as a jump to any pad does
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(place.objects.len(), 1);
    let b = p.boards.get(DOC).unwrap().as_ref().unwrap().board();
    let j1 = b
        .pad(tr_model::PadId(place.objects[0].0))
        .and_then(|x| x.component);
    assert!(j1.is_some());
    assert_eq!(
        p.board_selection.get(DOC),
        Some(&vec![ObjectId(j1.unwrap().0)])
    );

    for i in 0..3 {
        change(&mut h, Change::Limit(i, Limit::Off));
    }
    h.run_steps(3);
    run(&mut h, "Run Again");
    click(&mut h, "Violations");
    assert!(has(&h, "No limits set"));
    click(&mut h, "Set Limits");
    assert_eq!(h.state().pdn.panel.step, Step::Limits);
}

/// A drop over its limit is told in volts, the same number as in the table of the rails.
#[test]
fn a_drop_over_its_limit_has_the_same_number_everywhere() {
    let mut h = ready("drop-limit");
    // 0.1 % of 3.3 V
    change(&mut h, Change::Limit(0, Limit::Set(1_000)));
    h.run_steps(3);
    run(&mut h, "Run Analysis");
    let t = &done(&h).tables;
    let text = messages(&h);
    for net in ["P3V3", "GND"] {
        let find = |kind: Kind, column: usize| {
            let row = t
                .get(kind)
                .rows
                .iter()
                .find(|r| r.cells[column].text == net);
            row.unwrap().cells.clone()
        };
        let (rail, broken) = (find(Kind::Rails, 0), find(Kind::Violations, 1));
        assert_eq!(rail[3].text, "Over limit");
        assert_eq!(broken[0].text, "Voltage drop");
        assert_eq!(broken[2].text, rail[1].text);
        assert_eq!(broken[3].text, "3.3 mV = 0.1 %");
        let said = format!(
            "{net}: Voltage drop {} is over 3.3 mV = 0.1 %",
            rail[1].text
        );
        assert!(text.contains(&said), "{said}: {text}");
    }
    let supply = &t.get(Kind::Rails).rows[0].cells[1].text;
    let mv: f64 = supply.trim_end_matches(" mV").parse().unwrap();
    near(mv, 5.956_8, 0.01);
}

/// X3: broken copper is said with the pins, and `Show Gap` selects them.
#[test]
fn a_gap_is_named_and_shown() {
    let mut board = BoardEditor::new(tr_pdn_cases::sample_board());
    // the ground of the sample is one poured area
    let pours: Vec<ObjectId> = board.board.polygons().iter().map(|p| p.id.into()).collect();
    board.delete(&pours, "Delete");
    let mut h = start("gap", board.board.clone());
    fill(&mut h);
    run(&mut h, "Run Analysis");
    let o = h.state().pdn.runs.outcome(DOC).unwrap();
    assert!(o.done.is_none());
    let e = o.error.clone().unwrap();
    assert!(
        e.text
            .starts_with("GND: J1.2 and U1.3 are not joined by copper"),
        "{e:?}"
    );
    assert!(messages(&h).contains(&e.text));
    assert!(has(&h, &e.text));
    click(&mut h, "Show Gap");
    let p = h.state().project.as_ref().unwrap();
    let ids = p.board_selection.get(DOC).unwrap();
    assert_eq!(ids.len(), 2);
}

/// X2: a cancelled run leaves the result before it.
#[test]
fn a_cancelled_run_leaves_the_result() {
    let mut h = ready("cancel");
    run(&mut h, "Run Analysis");
    let before = std::sync::Arc::as_ptr(&h.state().pdn.runs.done(DOC).unwrap().analysis);
    h.state_mut().run_power_analysis(DOC).unwrap();
    assert!(h.state_mut().cancel_power_analysis());
    h.run_steps(4);
    assert!(h.state().pdn.runs.running.is_none());
    let after = std::sync::Arc::as_ptr(&h.state().pdn.runs.done(DOC).unwrap().analysis);
    assert_eq!(before, after);
    // Esc does the same
    h.state_mut().run_power_analysis(DOC).unwrap();
    h.key_press(Key::Escape);
    h.step();
    assert!(h.state().pdn.runs.running.is_none());
    assert!(messages(&h).contains("cancelled"));
}

/// X2: a cancel reaches the solver at work, which ends early instead of calculating to its end for nobody.
#[test]
fn timing_a_cancel_ends_the_solver_early() {
    use std::time::{Duration, Instant};
    let mut h = ready("cancel-solver");
    run(&mut h, "Run Analysis");
    let a = done(&h);
    let (board, mut inputs) = (a.board.clone(), a.inputs.clone());
    inputs.detail = Detail::Fine;
    // the time from the start of the solver to the answer
    let solve = |cancel_after: Option<Duration>| {
        let token = CancelToken::new();
        let start = std::cell::Cell::new(None);
        let answer = analyse(board.clone(), inputs.clone(), &token, &|stage| {
            if stage != Stage::Solve {
                return;
            }
            start.set(Some(Instant::now()));
            if let Some(wait) = cancel_after {
                let token = token.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(wait);
                    token.cancel();
                });
            }
        });
        (answer.is_some(), start.get().unwrap().elapsed())
    };
    let (answered, whole) = solve(None);
    assert!(answered);
    let (answered, cut) = solve(Some(whole / 20));
    assert!(!answered);
    assert!(cut < whole / 2, "whole {whole:?}, cancelled {cut:?}");
}

/// X4: a change of the board or of an input marks the result, Undo to what was calculated takes the mark away.
#[test]
fn a_change_marks_the_result_until_it_is_undone() {
    let mut h = ready("outdated");
    run(&mut h, "Run Analysis");
    assert!(!outdated(&h));
    let track: ObjectId = editor(&mut h)
        .board
        .tracks()
        .iter()
        .next()
        .unwrap()
        .id
        .into();
    editor(&mut h).move_by(&[track], Point::new(mm(1.0), 0), "Move");
    h.run_steps(4);
    assert!(outdated(&h));
    assert!(has(&h, "Outdated"));
    assert!(h.query_by_label("Run Again").is_some());
    editor(&mut h).undo();
    h.run_steps(4);
    assert!(!outdated(&h), "the board is as it was");

    change(&mut h, Change::Plating(Some(20_000)));
    h.run_steps(4);
    assert!(outdated(&h));
    h.state_mut().undo_power_setup(DOC, true);
    h.run_steps(4);
    assert!(!outdated(&h));
}

/// M1, M2, P1: the map follows the choice and the current layer; the status bar has the values under the pointer.
#[test]
fn the_map_follows_the_choice_and_the_layer() {
    let mut h = ready("map");
    run(&mut h, "Run Analysis");
    let map = |h: &H| h.state().pdn.runs.done(DOC).unwrap().scene();
    let scene = map(&h).expect("the drop is shown after the first run");
    assert_eq!(scene.kind, MapKind::Drop);
    let layers = |h: &H| {
        let all = map(h).unwrap();
        let mut l: Vec<u32> = all.meshes.iter().map(|m| m.layer.0).collect();
        l.dedup();
        l
    };
    let set = |h: &mut H, l: u8| {
        let p = h.state_mut().project.as_mut().unwrap();
        p.layers.get_mut(DOC).unwrap().current = Some(Layer::Copper(l));
        h.run_steps(3);
    };
    set(&mut h, 0);
    assert_eq!(layers(&h), [0]);
    set(&mut h, 1);
    assert_eq!(layers(&h), [1]);
    click(&mut h, "All Layers");
    assert_eq!(layers(&h), [1, 0]);
    // the four vias and the holes of the three component pins, whose soldered layer is known: their plating is solved
    assert_eq!(map(&h).unwrap().vias.len(), 7);
    click(&mut h, "Current Density");
    assert_eq!(map(&h).unwrap().kind, MapKind::CurrentDensity);
    assert!(has(&h, "Peak at a corner depends on Detail."));

    h.get_by_role_and_label(Role::TextInput, "Range from")
        .focus();
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, "Range from")
        .type_text("1");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(has(&h, "until both ends are given"));
    h.get_by_role_and_label(Role::TextInput, "Range to").focus();
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, "Range to")
        .type_text("20");
    h.key_press(Key::Enter);
    h.run_steps(3);
    let scale = map(&h).unwrap().scale.clone();
    assert_eq!((scale.low, scale.high), (1e6, 20e6));
    run(&mut h, "Run Analysis");
    assert_eq!(map(&h).unwrap().scale, scale);

    // the middle of the 2 mm track, 25 mm from each end
    set(&mut h, 0);
    let p = h.state().project.as_ref().unwrap();
    let at = p.views[DOC].to_screen(Point::new(mm(30.0), mm(18.0)));
    h.hover_at(at);
    h.run_steps(3);
    let text = tr_ui::pdn::map::published(&h.ctx).expect("values under the pointer");
    assert!(text.starts_with("P3V3 – Top"), "{text}");
    assert!(has(&h, &text));

    click(&mut h, "Off");
    h.run_steps(3);
    assert_eq!(tr_ui::pdn::map::published(&h.ctx), None);
}

/// O1 to O3: the page lies in the output folder, holds the worst rail, and says when it is outdated.
#[test]
fn the_report_is_written() {
    let mut h = ready("report");
    let r = h.get_by_label("Write Report…");
    assert!(r.accesskit_node().is_disabled());
    r.hover();
    h.run_steps(200);
    assert!(has(&h, NO_RESULT));
    run(&mut h, "Run Analysis");
    click(&mut h, "Write Report…");
    let dir: PathBuf = h.state().project.as_ref().unwrap().dir.clone();
    let path = dir
        .join("Project Outputs for Power")
        .join("Power Analysis - Sample.html");
    let page = std::fs::read_to_string(&path).unwrap();
    for text in [
        "P3V3",
        "J1.1",
        "U1",
        "Estimate - change it to the value of your design",
        tr_pdn_report::NOT_MEASURED,
    ] {
        assert!(page.contains(text), "{text}");
    }
    assert!(!page.contains("Outdated") && !page.contains("net:"));
    change(&mut h, Change::Plating(Some(20_000)));
    h.run_steps(4);
    click(&mut h, "Write Report…");
    let page = std::fs::read_to_string(&path).unwrap();
    assert!(page.to_lowercase().contains("outdated"));
}

/// E4: clearing takes the result, its map and its Messages rows, and keeps the setup.
#[test]
fn clearing_keeps_the_setup() {
    let mut h = ready("clear");
    run(&mut h, "Run Analysis");
    let before = setup(&mut h);
    click(&mut h, "Tools");
    click(&mut h, "Clear Power Map");
    assert!(h.state().pdn.runs.done(DOC).is_none());
    assert_eq!(messages(&h), "");
    assert_eq!(setup(&mut h), before);
    assert_eq!(h.state().pdn.panel.step, Step::Limits);
}

/// The way out of a calculation that does not converge is a coarser one, as one step of the setup.
#[test]
fn coarse_detail_is_one_step_and_a_new_run() {
    let mut h = ready("coarse");
    let steps = setup(&mut h);
    let runs = &mut h.state_mut().pdn.runs;
    runs.set_error(
        DOC,
        tr_ui::pdn::run::RunError {
            text: "The calculation did not converge".into(),
            way: Some(WayOut::Coarse),
        },
    );
    h.run_steps(3);
    click(&mut h, "Try Coarse Detail");
    assert!(h
        .state_mut()
        .wait_power_analysis(std::time::Duration::from_secs(120)));
    h.run_steps(4);
    assert_eq!(
        done(&h).inputs.detail,
        tr_pdn_tree::settings::Detail::Coarse
    );
    h.state_mut().undo_power_setup(DOC, true);
    assert_eq!(setup(&mut h), steps);
}

/// The board file of the sample folder (`Power/Power.PcbDoc`, the board of the installed test) carries the same copper
/// as the board of the case: the same objects in the same places and the drops worked out by hand.
#[test]
fn the_sample_file_gives_the_known_drops() {
    let mut h = start("file", {
        let dir = std::env::temp_dir().join(format!("tr-ui-pdnr-{}-power", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Power.PcbDoc");
        tr_io_refeda::sample::write_power_pcbdoc(&path).unwrap();
        let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        board
    });
    let shapes = |b: &Board| {
        // the file counts in steps of 2.54 nm
        let near = |v: i64| (v as f64 / 1e6).round() as i64;
        let mut all: Vec<String> = Vec::new();
        for t in b.tracks().iter() {
            let ends = [t.start.x, t.start.y, t.end.x, t.end.y, t.width].map(near);
            all.push(format!("track {:?} {ends:?}", t.layer));
        }
        for f in b.fills().iter() {
            let ends = [f.corner1.x, f.corner1.y, f.corner2.x, f.corner2.y].map(near);
            all.push(format!("fill {:?} {ends:?}", f.layer));
        }
        for v in b.vias().iter() {
            all.push(format!(
                "via {:?}",
                [v.position.x, v.position.y, v.diameter].map(near)
            ));
        }
        for p in b.pads().iter() {
            let at = [p.position.x, p.position.y].map(near);
            all.push(format!("pad {} {at:?}", p.name));
        }
        all.sort();
        all
    };
    let want = shapes(&tr_pdn_cases::sample_board());
    assert_eq!(shapes(&editor(&mut h).board), want);
    fill(&mut h);
    run(&mut h, "Run Analysis");
    let rails = &done(&h).result.rails;
    let drop = |net: &str| {
        let r = rails.iter().find(|r| r.net == NetKey(net.into()));
        r.unwrap().worst_drop
    };
    near(drop("P3V3"), 5.956_8e-3, 0.01);
    near(drop("GND"), 4.926_1e-3, 0.01);
}

/// The project of the sample folder with a schematic: J1 on one sheet, U1 on another.
/// `patch`: (sheet, text, text of the same length) changed in the files before the project is opened.
fn with_sheets(tag: &str, patch: &[(&str, &str, &str)]) -> H {
    let dir = std::env::temp_dir().join(format!("tr-ui-pdnr-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_power_sheets_project(&dir).unwrap();
    for (sheet, from, to) in patch {
        assert_eq!(from.len(), to.len());
        let path = dir.join("PowerSheets").join(sheet);
        let mut bytes = std::fs::read(&path).unwrap();
        let hits: Vec<usize> = (0..bytes.len() - from.len())
            .filter(|i| bytes[*i..].starts_with(from.as_bytes()))
            .collect();
        assert!(!hits.is_empty(), "{sheet}: {from}");
        for i in hits {
            bytes[i..i + to.len()].copy_from_slice(to.as_bytes());
        }
        std::fs::write(&path, bytes).unwrap();
    }
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(SHEETS);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1700.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(4);
    h.state_mut().show_power_analysis();
    h.run_steps(6);
    h
}

const SHEETS: &str = "PowerSheets.PcbDoc";

/// The setup made in the panel: `ticks` choose the nets, the load comes from the drawing.
fn fill_from_sheets(h: &mut H, ticks: &[&str], load: &str) {
    for tick in ticks {
        click(h, tick);
    }
    click(h, "2 Sources and Loads");
    click(h, "Add J1 as");
    click(h, "Voltage Source");
    // the load is there already: its supply pins have the electrical type Power
    for (field, text) in [("J1 Voltage", "3.3 V"), (&format!("{load} Current"), "2 A")] {
        h.get_by_role_and_label(Role::TextInput, field).focus();
        h.run_steps(2);
        h.get_by_role_and_label(Role::TextInput, field)
            .type_text(text);
        h.key_press(Key::Enter);
        h.run_steps(4);
    }
    click(h, "3 Limits");
    h.get_by_role_and_label(Role::TextInput, "Via plating")
        .focus();
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, "Via plating")
        .type_text("25 µm");
    h.key_press(Key::Enter);
    h.run_steps(4);
}

fn finished(h: &H) -> &Analysis {
    let runs = &h.state().pdn.runs;
    let Some(done) = runs.done(SHEETS) else {
        panic!("no result: {}", messages(h));
    };
    &done.analysis
}

/// The details of the assumption about pins the schematic has elsewhere.
fn differences(a: &Analysis) -> Vec<&str> {
    let all = a.result.assumptions.iter();
    all.filter(|a| a.code == tr_pdn_report::SCHEMATIC_DIFFERS)
        .map(|a| a.detail.as_str())
        .collect()
}

#[test]
fn a_project_with_a_schematic_gives_the_known_drops() {
    let mut h = with_sheets("sheets", &[]);
    fill_from_sheets(&mut h, &["Tick 2 Proposed"], "U1");
    run(&mut h, "Run Analysis");
    let a = finished(&h);
    for (net, volts) in [("P3V3", 5.956_8e-3), ("GND", 4.926_1e-3)] {
        let rail = a.result.rails.iter().find(|r| r.net.0 == net).unwrap();
        near(rail.worst_drop, volts, 0.01);
    }
    assert_eq!(differences(a), Vec::<&str>::new());
}

/// Schematic and board are not in step: the user learns which pin the result does not count.
#[test]
fn a_pin_drawn_on_another_net_is_named_with_the_result() {
    let port = "Location.X=500|Location.Y=400|Orientation=1|Text=P3V3|";
    let other = "Location.X=500|Location.Y=400|Orientation=1|Text=P5V0|";
    let mut h = with_sheets("pin-elsewhere", &[("Load.SchDoc", port, other)]);
    fill_from_sheets(&mut h, &["P3V3", "GND"], "U1");
    run(&mut h, "Run Analysis");
    let said =
        "U1.2 is on P3V3 on the board and on P5V0 in the schematic; it carries no current here";
    assert_eq!(differences(finished(&h)), [said]);
    click(&mut h, "Assumptions");
    assert!(has(&h, "Schematic and board differ"));
    assert!(has(&h, said));
}

/// A thermal pad often has no name. On a board without a schematic nothing is said about a schematic.
#[test]
fn a_pad_without_a_name_is_told_as_such() {
    let mut h = start("unnamed-pad", {
        let mut b = tr_model::BoardBuilder::from_board(tr_pdn_cases::sample_board());
        let load = b.board().components().iter().find(|c| c.designator == "U1");
        let load = load.unwrap().id;
        let ground = b.board().pads_of(load).find(|p| p.name == "3").unwrap();
        let (at, net) = (ground.position, ground.net);
        let shape = tr_model::PadShape::rect(tr_model::mil(20.0), tr_model::mil(20.0));
        b.add_smd_pad(Some(load), "", at, tr_model::Layer::Copper(0), shape, net);
        b.build()
    });
    fill(&mut h);
    run(&mut h, "Run Analysis");
    let a = done(&h);
    assert_eq!(differences(a), Vec::<&str>::new());
    let said = "GND: a pad of U1 has no name; it belongs to no pin and carries no current here";
    let first = &a.result.assumptions[0];
    assert_eq!(first.code, tr_pdn_report::COPPER_NOTE);
    assert_eq!(first.detail, said);
}

/// A net renamed in the schematic alone, and a part with another designator there: no result, and the reason.
#[test]
fn names_the_board_does_not_have_are_the_reason_for_no_result() {
    let renamed = [
        ("Load.SchDoc", "P3V3", "P3V9"),
        ("Supply.SchDoc", "P3V3", "P3V9"),
    ];
    let mut h = with_sheets("net-renamed", &renamed);
    fill_from_sheets(&mut h, &["Tick 2 Proposed"], "U1");
    assert!(has(&h, "The board has no net P3V9"));
    let button = h.get_by_label("Run Analysis");
    assert!(button.accesskit_node().is_disabled());

    let mut h = with_sheets("part-renamed", &[("Load.SchDoc", "Text=U1", "Text=U7")]);
    fill_from_sheets(&mut h, &["Tick 2 Proposed"], "U7");
    run(&mut h, "Run Analysis");
    assert!(h.state().pdn.runs.done(SHEETS).is_none());
    let said = messages(&h);
    assert!(said.contains("pin U7.1 has no pad on net P3V3"), "{said}");
}
