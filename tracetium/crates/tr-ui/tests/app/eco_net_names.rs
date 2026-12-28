//! Design › Update PCB Document with nets that pass their names on or exchange them on the sheets: every row is done,
//! ONE undo step takes all of it back, and the saved board has the new names on the same copper.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::{SchId, SchKind};
use tr_model::NetId;
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";
const TOP: &str = "Top.SchDoc";

type App = Harness<'static, TracetiumApp>;

fn harness(tag: &str) -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-eco-names-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    // a document is read when it is first asked for
    app.open_document(BOARD);
    app.open_document(CHILD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

/// Rename the nets on both sheets, all at once: SIG hangs on a label and a port, GND on its power ports.
fn rename(h: &mut App, names: &[(&str, &str)]) {
    let new = |old: &str| {
        let pair = names.iter().find(|(from, _)| *from == old);
        pair.map(|(_, to)| to.to_string())
    };
    let p = h.state_mut().project.as_mut().unwrap();
    for doc in [TOP, CHILD] {
        let ed = p.editor(doc).unwrap();
        let texts: Vec<(SchId, SchKind, String)> = ed
            .sheet
            .objects
            .iter()
            .filter(|o| !o.deleted)
            .filter_map(|o| match o.kind {
                SchKind::NetLabel | SchKind::PowerPort => Some((o.id, o.kind, new(&o.text)?)),
                SchKind::Port => Some((o.id, o.kind, new(&o.name)?)),
                _ => None,
            })
            .collect();
        for (id, kind, text) in texts {
            ed.modify(id, "Rename", |o| match kind {
                SchKind::Port => {
                    o.props.set("Name", text.clone());
                    o.name = text;
                }
                _ => o.text = text,
            });
        }
    }
    h.run();
}

/// Open the window, execute everything; the rows and what became of them.
fn update(h: &mut App) -> Vec<(String, Option<Result<(), String>>)> {
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Update PCB Document Demo.PcbDoc").click();
    h.run();
    h.get_by_label("Execute Changes").click();
    h.run();
    let list = &h.state().eco.as_ref().unwrap().list;
    let rows = list
        .changes
        .iter()
        .map(|c| (c.kind.object(), c.done.clone()))
        .collect();
    h.get_by_label("Close").click();
    h.run();
    rows
}

fn board(app: &TracetiumApp) -> &tr_model::Board {
    let p = app.project.as_ref().unwrap();
    p.boards.get(BOARD).unwrap().as_ref().ok().unwrap().board()
}

/// Net of every pad and track, by number.
fn copper(app: &TracetiumApp) -> Vec<Option<NetId>> {
    let b = board(app);
    let pads = b.pads().iter().map(|p| p.net);
    pads.chain(b.tracks().iter().map(|t| t.net)).collect()
}

fn names(app: &TracetiumApp) -> Vec<String> {
    let nets = board(app).nets().iter();
    nets.map(|n| n.name.clone()).collect()
}

/// One Undo takes everything back, Redo brings it; the saved project opens in sync, with the names on their copper.
fn one_step_that_is_kept(mut h: App, dir: &std::path::Path, before: &[String], after: &[String]) {
    let nets = copper(h.state());
    for (redo, want) in [(false, before), (true, after)] {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(BOARD).unwrap();
        assert!(if redo { ed.redo() } else { ed.undo() });
        h.run();
        assert_eq!(names(h.state()), want);
        assert_eq!(copper(h.state()), nets);
    }
    let p = h.state_mut().project.as_mut().unwrap();
    p.save(TOP).unwrap();
    p.save(CHILD).unwrap();
    p.save_board(BOARD).unwrap();
    let mut again = TracetiumApp::new();
    again.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    again.open_document(BOARD);
    assert_eq!(names(&again), after);
    assert_eq!(copper(&again), nets);
    let differences = again.open_eco(BOARD);
    let rows = again.eco.as_ref().map(|w| {
        let rows = w.list.changes.iter();
        rows.map(|c| c.kind.object()).collect::<Vec<_>>()
    });
    assert_eq!(differences, Some(0), "{rows:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_net_takes_the_name_another_one_gives_up_in_the_same_update() {
    let (mut h, dir) = harness("chain");
    let (before, nets) = (names(h.state()), copper(h.state()));
    assert_eq!(before, ["GND", "SIG", "DP_P", "DP_N"]);
    rename(&mut h, &[("GND", "VSS"), ("SIG", "GND")]);
    let rows = update(&mut h);
    let done = |s: &str| (s.to_string(), Some(Ok(())));
    assert_eq!(rows, [done("GND -> VSS"), done("SIG -> GND")]);
    let after = names(h.state());
    assert_eq!(after, ["VSS", "GND", "DP_P", "DP_N"]);
    assert_eq!(copper(h.state()), nets);
    one_step_that_is_kept(h, &dir, &before, &after);
}

#[test]
fn two_nets_exchange_their_names_in_one_update() {
    let (mut h, dir) = harness("exchange");
    // a second resistor on the same two nets: R1 with its power port and their wire once more, pin 2 on the SIG wire
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        let live = || ed.sheet.objects.iter().filter(|o| !o.deleted);
        let r1 = live().find(|o| o.kind == SchKind::Component).unwrap().id;
        let gnd = live().find(|o| o.kind == SchKind::PowerPort).unwrap();
        let (gnd, at) = (gnd.id, gnd.location);
        let wires = live().filter(|o| o.kind == SchKind::Wire && o.points.contains(&at));
        let ids: Vec<SchId> = [r1, gnd].into_iter().chain(wires.map(|o| o.id)).collect();
        assert_eq!(ids.len(), 3);
        let mut clip = ed.copy(&ids);
        tr_io_refeda::schdoc::fresh_unique_ids(&mut clip);
        let by = tr_model::Point::new(tr_model::mil(2000.0), tr_model::mil(-600.0));
        let new = ed.paste(&clip, by, "Paste");
        let des = ed
            .sheet
            .objects
            .iter()
            .find(|o| o.kind == SchKind::Designator && o.owner.is_some_and(|x| new.contains(&x)))
            .unwrap()
            .id;
        ed.modify(des, "Edit Text", |o| o.text = "R2".into());
    }
    update(&mut h);
    let (before, nets) = (names(h.state()), copper(h.state()));
    let b = board(h.state());
    let r2 = b.component_by_designator("R2").unwrap().id;
    let on: Vec<_> = b.pads_of(r2).map(|p| p.net).collect();
    assert_eq!(
        on,
        [
            Some(b.nets().iter().next().unwrap().id),
            b.net_by_name("SIG").map(|n| n.id)
        ]
    );

    rename(&mut h, &[("GND", "SIG"), ("SIG", "GND")]);
    let rows = update(&mut h);
    let done = |s: &str| (s.to_string(), Some(Ok(())));
    assert_eq!(rows, [done("GND -> SIG"), done("SIG -> GND")]);
    let after = names(h.state());
    assert_eq!(after, ["SIG", "GND", "DP_P", "DP_N"]);
    assert_eq!(copper(h.state()), nets);
    one_step_that_is_kept(h, &dir, &before, &after);
}
