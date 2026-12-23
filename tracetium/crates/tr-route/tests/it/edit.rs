//! Editor integration: a router commit (shove of a bus, layer change with via) is applied to
//! an tr-edit `BoardEditor` as ONE undo step (`edit_with` + `model::apply`); undo restores the
//! board exactly, redo gives the routed board again, which is clean under the rules.

use tr_edit::BoardEditor;
use tr_model::BoardBuilder;
use tr_route::gen::{bus_board_model, BusBoardSpec, MM};
use tr_route::geom::Pt;
use tr_route::item::ClearanceProvider;
use tr_route::model::{apply, import, to_model_edit, BoardRules};
use tr_route::router::{RouteMode, RouteSettings, Router};
use tr_route::world::World;

fn violations(w: &World, cp: &dyn ClearanceProvider) -> usize {
    w.iter()
        .map(|it| {
            w.colliding(it, cp)
                .into_iter()
                .filter(|o| it.id < *o)
                .count()
        })
        .sum()
}

#[test]
fn router_commit_is_one_es_edit_undo_step() {
    let s = BusBoardSpec {
        tracks: 10,
        ..BusBoardSpec::default()
    };
    let mut bb = BoardBuilder::from_board(bus_board_model(&s));
    let head = bb.net("HEAD");
    let board = bb.build();
    let mut ed = BoardEditor::new(board.clone());
    let w = import(&ed.board);
    let settings = RouteSettings {
        arc_radius: 0,
        reround_arcs: false,
        ..RouteSettings::from_rules(&ed.board, Some(head), 0, RouteMode::Shove)
    };
    // arc-free session (the PcbDoc writer saves tracks / vias): exact `Track` rules
    let cp =
        BoardRules::with_overrides(&ed.board, &w).new_tracks_may_be_arcs(settings.exports_arcs());
    let mut r = Router::new(&w, &cp, settings.clone());
    r.start(Pt::new(10 * MM, s.y_top + 3 * MM), 0, head)
        .unwrap();
    let pv = r
        .update(Pt::new(30 * MM, s.y_top - 4 * s.pitch() - s.pitch() / 2))
        .unwrap();
    assert!(pv.reached && pv.collisions.is_empty());
    let tx = r.commit().unwrap();
    assert!(tx.arcs.is_empty(), "arc-free session exported arcs");
    let edit = to_model_edit(&tx, &w, settings.via_hole);
    assert!(!edit.removed.is_empty(), "the head shoved bus tracks");
    let depth0 = ed.can_undo();
    let ids = ed.edit_with("Interactive route", |b| apply(&edit, b));
    assert!(!ids.is_empty());
    assert!(!depth0 && ed.can_undo());
    assert_eq!(ed.undo_label(), Some("Interactive route"));
    let routed = ed.board.clone();
    let w2 = import(&routed);
    assert_eq!(
        violations(&w2, &BoardRules::with_overrides(&routed, &w2)),
        0
    );
    // one step back restores the original board exactly
    assert!(ed.undo());
    assert!(!ed.can_undo());
    assert_eq!(ed.board, board);
    // redo: the routed board again
    assert!(ed.redo());
    assert_eq!(ed.board, routed);
    assert!(ed.is_dirty());
}

/// Apply `tx` (run on `w`, imported from `ed.board`) as one undo step; check the result is
/// clean, undo restores `before` exactly, redo the routed board.
fn one_step(ed: &mut BoardEditor, tx: &tr_route::router::Transaction, w: &World, label: &str) {
    let before = ed.board.clone();
    let edit = to_model_edit(tx, w, tr_model::mm(0.3));
    assert!(!edit.added.is_empty(), "{label}: nothing added");
    ed.edit_with(label, |b| apply(&edit, b));
    assert_eq!(ed.undo_label(), Some(label));
    let after = ed.board.clone();
    let w2 = import(&after);
    assert_eq!(
        violations(&w2, &BoardRules::with_overrides(&after, &w2)),
        0,
        "{label}: committed board not clean"
    );
    assert!(ed.undo());
    assert_eq!(ed.board, before, "{label}: undo");
    assert!(ed.redo());
    assert_eq!(ed.board, after, "{label}: redo");
}

/// Drag (segment shove), length tuning and a diff-pair route, each committed through
/// `edit_with` as one undo step on the same editor (steps stack: three undos go back to the
/// original board).
#[test]
fn drag_tune_and_pair_commits_are_one_undo_step_each() {
    use tr_route::diffpair::{PairRouter, PairStyle};
    use tr_route::drag::{DragSession, DragSettings, DragTarget};
    use tr_route::item::Shape;
    use tr_route::tune::{MeanderSettings, TuneSession};
    let s = BusBoardSpec {
        tracks: 8,
        ..BusBoardSpec::default()
    };
    let mut bb = BoardBuilder::from_board(bus_board_model(&s));
    let (p, n) = (bb.net("D_P"), bb.net("D_N"));
    bb.add_diff_pair("D", p, n);
    let original = bb.build();
    let mut ed = BoardEditor::new(original.clone());
    let seg_at = |w: &World, net: tr_route::item::NetId, x: i64| {
        w.iter()
            .find(|it| {
                it.net == net
                    && matches!(it.shape, Shape::Track { a, b, .. }
                        if a.x.min(b.x) < x && a.x.max(b.x) > x)
            })
            .map(|it| it.id)
            .unwrap()
    };

    // 1. drag the top bus track down into the bus (shoves its neighbours)
    {
        let w = import(&ed.board);
        let cp = BoardRules::with_overrides(&ed.board, &w).new_tracks_may_be_arcs(false);
        let top = tr_route::item::net_of(Some(ed.board.net_by_name("B0").unwrap().id));
        let mut ds = DragSession::new(
            &w,
            &cp,
            DragSettings {
                reround_arcs: false,
                ..DragSettings::default()
            },
        );
        ds.start(DragTarget::Segment(seg_at(&w, top, 30 * MM)))
            .unwrap();
        let pv = ds
            .update(Pt::new(30 * MM, s.y_top - 3 * s.pitch()))
            .unwrap()
            .clone();
        assert!(pv.applied > 0.99 && pv.removed.len() > 3, "{pv:?}");
        let tx = ds.commit().unwrap();
        one_step(&mut ed, &tx, &w, "Drag");
    }

    // 2. tune the bottom bus track +3 mm (trombone meanders into the free space below)
    {
        let w = import(&ed.board);
        let cp = BoardRules::with_overrides(&ed.board, &w).new_tracks_may_be_arcs(false);
        let last = format!("B{}", s.tracks - 1);
        let net = tr_route::item::net_of(Some(ed.board.net_by_name(&last).unwrap().id));
        let id = seg_at(&w, net, 30 * MM);
        let y = match w.get(id).unwrap().shape {
            Shape::Track { a, .. } => a.y,
            _ => unreachable!(),
        };
        let ms = MeanderSettings {
            left_first: false,
            ..MeanderSettings::for_track(tr_model::mm(0.2), tr_model::mm(0.2))
        };
        let mut ts = TuneSession::new(&w, &cp, ms, 0.0);
        ts.start(id, Pt::new(20 * MM, y)).unwrap();
        ts.target = ts.base_length().unwrap() + (3 * MM) as f64;
        let t = ts.update(Pt::new(40 * MM, y)).unwrap().clone();
        assert!(t.result.bumps > 0, "{:?}", t.result.status);
        let tx = ts.commit().expect("tuned");
        one_step(&mut ed, &tx, &w, "Tune");
    }

    // 3. a diff pair above the bus
    {
        let w = import(&ed.board);
        let cp = BoardRules::with_overrides(&ed.board, &w).new_tracks_may_be_arcs(false);
        let pair = ed.board.diff_pairs().iter().next().unwrap().clone();
        let st = PairStyle::from_rules(&ed.board, &pair, 0);
        let mut pr = PairRouter::new(&w, &cp, st);
        let y = s.y_top + 4 * MM;
        pr.start(Pt::new(5 * MM, y + MM / 4), Pt::new(5 * MM, y - MM / 4));
        let pv = pr.update(Pt::new(45 * MM, y + 2 * MM)).unwrap().clone();
        assert!(pv.reached && pv.clean, "{pv:?}");
        let tx = pr.commit().expect("clean pair");
        one_step(&mut ed, &tx, &w, "Diff pair");
    }

    for _ in 0..3 {
        assert!(ed.undo());
    }
    assert!(!ed.can_undo());
    assert_eq!(ed.board, original);
}

/// The editor's commit loop without a re-import: the journal of the `edit_with` builder
/// (`take_changes`) updates the session world incrementally; several routed commits in a row
/// (shoves included) leave a world identical in content to a fresh import, and routing on it
/// gives the same result as routing on a fresh import.
#[test]
fn commits_update_the_session_world_incrementally() {
    let s = BusBoardSpec {
        tracks: 10,
        ..BusBoardSpec::default()
    };
    let mut bb = BoardBuilder::from_board(bus_board_model(&s));
    let head = bb.net("HEAD");
    let mut ed = BoardEditor::new(bb.build());
    let mut w = import(&ed.board);
    let canon = |w: &World| {
        let mut v: Vec<String> = w
            .iter()
            .map(|it| {
                format!(
                    "{:?}|{:?}|{:?}|{}",
                    w.origin(it.id),
                    it.net,
                    it.shape,
                    it.locked
                )
            })
            .collect();
        v.sort();
        v
    };
    let mut commits = 0;
    for (k, x) in [12, 20, 28, 36].into_iter().enumerate() {
        let settings = RouteSettings {
            arc_radius: 0,
            reround_arcs: false,
            ..RouteSettings::from_rules(&ed.board, Some(head), 0, RouteMode::Shove)
        };
        let cp = BoardRules::with_overrides(&ed.board, &w).new_tracks_may_be_arcs(false);
        let fresh = import(&ed.board);
        let cpf = BoardRules::with_overrides(&ed.board, &fresh).new_tracks_may_be_arcs(false);
        let start = Pt::new(x * MM, s.y_top + 3 * MM);
        let end = Pt::new(
            x * MM + 6 * MM,
            s.y_top - (k as i64 + 2) * s.pitch() - s.pitch() / 2,
        );
        let mut r = Router::new(&w, &cp, settings.clone());
        let mut rf = Router::new(&fresh, &cpf, settings.clone());
        if r.start(start, 0, head).is_err() {
            assert!(rf.start(start, 0, head).is_err());
            continue;
        }
        rf.start(start, 0, head).unwrap();
        let (pv, pvf) = (r.update(end).unwrap(), rf.update(end).unwrap());
        assert_eq!(
            pv.items, pvf.items,
            "commit {k}: preview differs from a fresh import"
        );
        assert_eq!(pv.changed, pvf.changed, "commit {k}");
        let tx = r.commit().unwrap();
        let edit = to_model_edit(&tx, &w, settings.via_hole);
        let changes = ed.edit_with("Interactive route", |b| {
            apply(&edit, b);
            b.take_changes()
        });
        assert!(!changes.is_empty());
        assert!(tr_route::model::update(&mut w, &ed.board, &changes));
        assert_eq!(canon(&w), canon(&import(&ed.board)), "commit {k}");
        commits += 1;
    }
    assert!(commits >= 3, "{commits}");
}
