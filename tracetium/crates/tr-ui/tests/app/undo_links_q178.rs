//! QUEUE Q-178 (regression test first): grouped undo / redo keeps the library links and the checks that read them.
//! On the sample project (R1 of Child.SchDoc linked to R1 of Demo.PcbDoc): every grouped step of the board – a move,
//! a rotation and a flip of the component together with a free track, a structural step – and its undo and redo leave
//! the component's link (unique id path, hierarchical path, footprint and component library, library reference) and
//! its footprint / library names as they were, and the comparison (Design › Update PCB Document) still finds no
//! difference. An executed Engineering Change Order (one undo step with several rows) undone gives the comparison its
//! rows back exactly, redone gives "no differences" again with the same link. A grouped edit of the schematic part
//! (footprint model + designator in one step) undone and redone gives the same comparison rows each time.
use tr_model::sch::{SchId, SchKind};
use tr_model::units::{mm, Point};
use tr_model::ObjectId;
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

fn app(tag: &str) -> (TracetiumApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-q178-links-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(CHILD);
    app.open_document(BOARD);
    (app, dir)
}

/// What the comparison proposes now: "<action> <object>" per row (empty = no differences). The window it opens is
/// closed again.
fn rows(app: &mut TracetiumApp) -> Vec<String> {
    let n = app.open_eco(BOARD);
    assert!(n.is_some(), "the comparison ran: {:?}", app.messages);
    let r: Vec<String> = app
        .eco
        .as_ref()
        .map(|w| {
            w.list
                .changes
                .iter()
                .map(|c| format!("{} {}", c.kind.action(), c.kind.object()))
                .collect()
        })
        .unwrap_or_default();
    if app.eco.is_some() {
        app.eco_close();
    }
    assert_eq!(n, Some(r.len()));
    r
}

/// The library side of a board component: (designator, footprint, library, link).
type Linked = (String, String, String, Option<tr_model::SourceLink>);

fn linked(app: &mut TracetiumApp) -> Vec<Linked> {
    let p = app.project.as_mut().unwrap();
    let b = &p.board_editor(BOARD).unwrap().board;
    let mut v: Vec<Linked> = b
        .components()
        .iter()
        .map(|c| {
            (
                c.designator.clone(),
                c.footprint.clone(),
                c.library.clone(),
                c.source.clone(),
            )
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn ed(app: &mut TracetiumApp) -> &mut tr_edit::BoardEditor {
    app.project.as_mut().unwrap().board_editor(BOARD).unwrap()
}

#[test]
fn grouped_board_steps_and_their_undo_redo_keep_the_links_and_the_comparison_clean() {
    let (mut app, dir) = app("board");
    assert_eq!(
        rows(&mut app),
        Vec::<String>::new(),
        "the sample is in sync"
    );
    let start = linked(&mut app);
    let r1 = start
        .iter()
        .find(|c| c.0 == "R1")
        .and_then(|c| c.3.clone())
        .expect("R1 of the board carries its link");
    assert!(!r1.unique_id.is_empty(), "{r1:?}");
    // the group: R1 and a free track
    let group: Vec<ObjectId> = {
        let b = &ed(&mut app).board;
        let c = b.component_by_designator("R1").unwrap().id;
        let t = b
            .tracks()
            .iter()
            .find(|t| t.component.is_none())
            .expect("a free track")
            .id;
        vec![ObjectId::from(c), ObjectId::from(t)]
    };
    let d0 = ed(&mut app).undo_depth();
    ed(&mut app).move_by(&group, Point::new(mm(1.0), mm(-2.0)), "Move");
    assert!(ed(&mut app).rotate_by(&group, 90.0, "Rotate"));
    assert!(ed(&mut app).flip_by(&group, "Flip"));
    let sig = ed(&mut app).board.net_by_name("SIG").map(|n| n.id);
    ed(&mut app).add_tracks(
        &[
            (
                tr_model::Layer::Copper(0),
                Point::new(mm(30.0), mm(30.0)),
                Point::new(mm(32.0), mm(30.0)),
                mm(0.254),
                sig,
            ),
            (
                tr_model::Layer::Copper(0),
                Point::new(mm(32.0), mm(30.0)),
                Point::new(mm(32.0), mm(32.0)),
                mm(0.254),
                sig,
            ),
        ],
        "Place Track",
    );
    let steps = ed(&mut app).undo_depth() - d0;
    assert_eq!(steps, 4, "four grouped steps");
    let edited = ed(&mut app).board.clone();
    assert_eq!(linked(&mut app), start, "the edits keep every link");
    assert_eq!(rows(&mut app), Vec::<String>::new(), "after the edits");
    for k in 0..steps {
        assert!(ed(&mut app).undo(), "undo {k}");
        assert_eq!(linked(&mut app), start, "links after undo {k}");
        assert_eq!(
            rows(&mut app),
            Vec::<String>::new(),
            "comparison after undo {k}"
        );
    }
    assert_eq!(ed(&mut app).undo_depth(), d0);
    for k in 0..steps {
        assert!(ed(&mut app).redo(), "redo {k}");
        assert_eq!(linked(&mut app), start, "links after redo {k}");
        assert_eq!(
            rows(&mut app),
            Vec::<String>::new(),
            "comparison after redo {k}"
        );
    }
    // redo ends exactly where the edits ended
    let again = ed(&mut app).board.clone();
    assert_eq!(
        again
            .component_by_designator("R1")
            .map(|c| (c.position, c.rotation, c.side)),
        edited
            .component_by_designator("R1")
            .map(|c| (c.position, c.rotation, c.side))
    );
    assert_eq!(again.tracks().len(), edited.tracks().len());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A second resistor on the child sheet: a copy of R1 named R2 with fresh unique ids.
fn add_part(app: &mut TracetiumApp) {
    let p = app.project.as_mut().unwrap();
    let ed = p.editor(CHILD).unwrap();
    let r1 = ed.sheet.of_kind(SchKind::Component).next().unwrap().id;
    let mut clip = ed.copy(&[r1]);
    tr_io_refeda::schdoc::fresh_unique_ids(&mut clip);
    let new = ed.paste(
        &clip,
        tr_model::Point::new(tr_model::mil(2000.0), tr_model::mil(-600.0)),
        "Paste",
    );
    let id = new[0];
    let des: Vec<SchId> = ed
        .sheet
        .objects
        .iter()
        .filter(|o| !o.deleted && o.owner == Some(id) && o.kind == SchKind::Designator)
        .map(|o| o.id)
        .collect();
    for d in des {
        ed.modify(d, "Edit Text", |o| o.text = "R2".into());
    }
}

#[test]
fn an_executed_change_order_undone_gives_its_rows_back_and_redone_keeps_the_new_link() {
    let (mut app, dir) = app("eco");
    add_part(&mut app);
    let want = rows(&mut app);
    assert!(want.iter().any(|r| r == "Add R2 (R0603)"), "{want:?}");
    let start = linked(&mut app);
    assert_eq!(app.open_eco(BOARD), Some(want.len()));
    let d0 = ed(&mut app).undo_depth();
    let done = app.eco_execute();
    assert_eq!(done, want.len(), "{:?}", app.messages);
    app.eco_close();
    assert_eq!(ed(&mut app).undo_depth(), d0 + 1, "one grouped step");
    assert_eq!(
        rows(&mut app),
        Vec::<String>::new(),
        "in sync after Execute"
    );
    let after = linked(&mut app);
    let r2 = after
        .iter()
        .find(|c| c.0 == "R2")
        .and_then(|c| c.3.clone())
        .expect("R2 is linked");
    assert!(r2.unique_id.starts_with("\\CHILDSHT\\"), "{r2:?}");
    for round in 0..2 {
        assert!(ed(&mut app).undo());
        assert_eq!(
            linked(&mut app),
            start,
            "round {round}: undo restores the links"
        );
        assert_eq!(
            rows(&mut app),
            want,
            "round {round}: undo gives the rows back"
        );
        assert!(ed(&mut app).redo());
        assert_eq!(
            linked(&mut app),
            after,
            "round {round}: redo keeps R2's link"
        );
        assert_eq!(
            rows(&mut app),
            Vec::<String>::new(),
            "round {round}: in sync after redo"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_grouped_schematic_edit_undone_and_redone_gives_the_same_comparison() {
    let (mut app, dir) = app("sch");
    // one step: R1's footprint model and its designator change together
    {
        let p = app.project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        let r1 = ed.sheet.of_kind(SchKind::Component).next().unwrap().id;
        let lists: Vec<SchId> = ed
            .sheet
            .objects
            .iter()
            .filter(|o| o.owner == Some(r1) && o.kind == SchKind::ImplementationList)
            .map(|o| o.id)
            .collect();
        let mut ids: Vec<SchId> = ed
            .sheet
            .objects
            .iter()
            .filter(|o| {
                (o.kind == SchKind::Implementation && o.owner.is_some_and(|w| lists.contains(&w)))
                    || (o.kind == SchKind::Designator && o.owner == Some(r1))
            })
            .map(|o| o.id)
            .collect();
        ids.sort();
        assert_eq!(ids.len(), 2, "one model and one designator");
        let d0 = ed.undo_depth();
        ed.modify_many(&ids, "Edit Parts", |o| {
            if o.kind == SchKind::Designator {
                o.text = "R7".into();
            } else {
                o.props.set("ModelName", "R0805");
            }
        });
        assert_eq!(ed.undo_depth(), d0 + 1, "one grouped step");
    }
    let changed = rows(&mut app);
    assert!(!changed.is_empty(), "the edit makes differences");
    for round in 0..2 {
        assert!(app.project.as_mut().unwrap().editor(CHILD).unwrap().undo());
        assert_eq!(
            rows(&mut app),
            Vec::<String>::new(),
            "round {round}: undo – in sync"
        );
        assert!(app.project.as_mut().unwrap().editor(CHILD).unwrap().redo());
        assert_eq!(
            rows(&mut app),
            changed,
            "round {round}: redo – the same rows"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
