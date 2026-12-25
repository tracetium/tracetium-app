//! QUEUE Q-043 (spec §3.2, acceptance 3 + 4): the outline of a placed polygon pour is edited by its handles – move a
//! corner, slide an edge, break an edge, bend it into an arc, mitre a corner, Ctrl+click adds a corner, Delete
//! removes the picked / held one. Every edit is ONE undo step that also pours the copper again; with Tools › PCB
//! Preferences › Repour Polygons After Modification off the copper waits for Repour Modified, which gives what a
//! fresh Repour All gives. The edited pour is saved and read back equal.
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_model::{Board, BoardBuilder, Contour, Layer, PourSettings, Rect};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

/// First corner on the sample's top pad P1 (net of index 2): the pour takes that net and is poured.
const OUTLINE: [(f64, f64); 4] = [
    (245.0, 315.0),
    (700.0, 315.0),
    (700.0, 700.0),
    (245.0, 700.0),
];

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_depth()
}

fn label(h: &mut Harness<'static, TracetiumApp>) -> String {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_label()
        .unwrap_or("")
        .to_string()
}

fn undo(h: &mut Harness<'static, TracetiumApp>, view: &tr_render::view::View) {
    h.hover_at(view.to_screen(p(1300.0, 1000.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
}

fn click_mods(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, m: egui::Modifiers) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::ModifiersChanged(m));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: m,
        });
    }
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    click_mods(h, pos, egui::Modifiers::NONE);
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

/// What happens between the press and the release of a drag.
#[derive(Clone, Copy, PartialEq)]
enum Mid {
    Nothing,
    /// Shift+Space this many times after the first move.
    Cycle(usize),
    Delete,
    Escape,
}

fn drag(h: &mut Harness<'static, TracetiumApp>, a: egui::Pos2, b: egui::Pos2, mid: Mid) {
    h.hover_at(a);
    let _ = h.try_run();
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = h.try_run();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.hover_at(a + (b - a) * t);
        let _ = h.try_run();
        if k == 5 {
            match mid {
                Mid::Cycle(n) => {
                    for _ in 0..n {
                        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
                        let _ = h.try_run();
                    }
                }
                Mid::Delete => {
                    h.key_press(egui::Key::Delete);
                    let _ = h.try_run();
                }
                Mid::Escape => {
                    h.key_press(egui::Key::Escape);
                    let _ = h.try_run();
                }
                Mid::Nothing => {}
            }
        }
    }
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = h.try_run();
    h.run();
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-pour-edit-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

/// Place the pour of [`OUTLINE`], leave the tool, select the pour by a click inside. Returns its id.
fn placed(
    h: &mut Harness<'static, TracetiumApp>,
    view: &tr_render::view::View,
) -> tr_model::PolygonId {
    let before: Vec<tr_model::PolygonId> = board(h).polygons().iter().map(|x| x.id).collect();
    h.hover_at(view.to_screen(p(500.0, 500.0)));
    h.run();
    key(h, egui::Key::P);
    key(h, egui::Key::G);
    for (x, y) in OUTLINE {
        click(h, view.to_screen(p(x, y)));
    }
    key(h, egui::Key::Escape);
    key(h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
    let id = board(h)
        .polygons()
        .iter()
        .map(|x| x.id)
        .find(|id| !before.contains(id))
        .expect("the pour was placed");
    select(h, view, id);
    id
}

fn select(
    h: &mut Harness<'static, TracetiumApp>,
    view: &tr_render::view::View,
    id: tr_model::PolygonId,
) {
    click(h, view.to_screen(p(300.0, 650.0)));
    let sel = h.state().project.as_ref().unwrap().board_selection[DOC].clone();
    assert_eq!(sel, vec![id.into()], "a click inside the pour selects it");
}

fn poly(h: &Harness<'static, TracetiumApp>, id: tr_model::PolygonId) -> tr_model::Polygon {
    board(h).polygon(id).expect("the pour").clone()
}

fn pts(c: &tr_model::Contour) -> Vec<Point> {
    c.vertices.iter().map(|v| v.p).collect()
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= mm(0.15) && (a.y - b.y).abs() <= mm(0.15)
}

/// Index of the corner near `q`.
#[track_caller]
fn corner(c: &tr_model::Contour, q: Point) -> usize {
    c.vertices
        .iter()
        .position(|v| near(v.p, q))
        .unwrap_or_else(|| panic!("no corner near {q:?} in {:?}", pts(c)))
}

#[test]
fn corner_and_edge_handles_reshape_the_pour_one_undo_step_each() {
    let (mut h, dir) = harness("handles");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let id = placed(&mut h, &view);
    let p0 = poly(&h, id);
    assert_eq!(p0.outline.len(), 4, "{:?}", pts(&p0.outline));
    assert!(
        p0.net.is_some() && p0.fill.is_some(),
        "poured on the pad's net"
    );
    let d0 = depth(&mut h);

    // 1. Move Vertex: the corner follows the pointer; the copper is poured again in the same undo step
    drag(
        &mut h,
        view.to_screen(p(700.0, 700.0)),
        view.to_screen(p(800.0, 800.0)),
        Mid::Nothing,
    );
    let p1 = poly(&h, id);
    assert_eq!(p1.outline.len(), 4);
    corner(&p1.outline, p(800.0, 800.0));
    assert_ne!(p1.fill, p0.fill, "the pour was poured again");
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    assert_eq!(label(&mut h), "Edit Polygon Outline");
    undo(&mut h, &view);
    assert_eq!(poly(&h, id), p0, "undo brings outline and copper back");
    assert_eq!(depth(&mut h), d0);

    // 2. Esc while a handle is held: nothing changes, no undo step
    drag(
        &mut h,
        view.to_screen(p(700.0, 700.0)),
        view.to_screen(p(800.0, 800.0)),
        Mid::Escape,
    );
    assert_eq!(poly(&h, id), p0);
    assert_eq!(depth(&mut h), d0);

    // 3. Move Edge (hollow handle in the middle of the right edge): both its corners move, the neighbours keep
    //    their direction
    drag(
        &mut h,
        view.to_screen(p(700.0, 507.5)),
        view.to_screen(p(760.0, 507.5)),
        Mid::Nothing,
    );
    let p3 = poly(&h, id);
    assert_eq!(p3.outline.len(), 4);
    corner(&p3.outline, p(760.0, 315.0));
    corner(&p3.outline, p(760.0, 700.0));
    assert_eq!(depth(&mut h), d0 + 1);
    undo(&mut h, &view);

    // 4. Break Edge (Shift+Space once on an edge handle): the top edge becomes two edges through the pointer
    drag(
        &mut h,
        view.to_screen(p(472.5, 700.0)),
        view.to_screen(p(472.5, 780.0)),
        Mid::Cycle(1),
    );
    let p4 = poly(&h, id);
    assert_eq!(p4.outline.len(), 5, "{:?}", pts(&p4.outline));
    corner(&p4.outline, p(472.5, 780.0));
    assert!(!p4.outline.has_arcs());
    undo(&mut h, &view);

    // 5. Incurvate (Shift+Space twice): the top edge becomes an arc through the pointer
    drag(
        &mut h,
        view.to_screen(p(472.5, 700.0)),
        view.to_screen(p(472.5, 760.0)),
        Mid::Cycle(2),
    );
    let p5 = poly(&h, id);
    assert_eq!(p5.outline.len(), 4);
    let top = corner(&p5.outline, p(700.0, 700.0));
    assert!(
        p5.outline.vertices[top].arc.is_some(),
        "the edge leaving (700, 700) is an arc: {:?}",
        p5.outline
    );
    assert_ne!(p5.fill, p0.fill, "the bulge is poured");
    undo(&mut h, &view);

    // 6. Mitre to Segment (Shift+Space once on a corner): the corner is cut, one corner more
    drag(
        &mut h,
        view.to_screen(p(700.0, 700.0)),
        view.to_screen(p(640.0, 640.0)),
        Mid::Cycle(1),
    );
    let p6 = poly(&h, id);
    assert_eq!(p6.outline.len(), 5, "{:?}", pts(&p6.outline));
    assert!(!p6.outline.has_arcs());
    undo(&mut h, &view);
    // Mitre to Arc (twice): the corner is rounded
    drag(
        &mut h,
        view.to_screen(p(700.0, 700.0)),
        view.to_screen(p(640.0, 640.0)),
        Mid::Cycle(2),
    );
    let p6b = poly(&h, id);
    assert_eq!(p6b.outline.len(), 5);
    assert!(p6b.outline.has_arcs());
    undo(&mut h, &view);
    assert_eq!(poly(&h, id), p0);

    // 7. a corner dragged across the opposite edge would make the outline cross itself: the last valid outline
    //    stays, never a crossing one
    drag(
        &mut h,
        view.to_screen(p(700.0, 700.0)),
        view.to_screen(p(100.0, 400.0)),
        Mid::Nothing,
    );
    let p7 = poly(&h, id);
    assert!(p7.outline.is_simple(tr_ui::outline_edit::SIMPLE_TOL));
    assert!(
        !pts(&p7.outline).iter().any(|q| near(*q, p(100.0, 400.0))),
        "the crossing position was refused: {:?}",
        pts(&p7.outline)
    );
    if depth(&mut h) > d0 {
        undo(&mut h, &view);
    }
    assert_eq!(poly(&h, id), p0);

    // 8. Ctrl+click on an edge adds a corner there; a click on a corner picks it and Delete removes the corner –
    //    not the pour
    click_mods(
        &mut h,
        view.to_screen(p(500.0, 700.0)),
        egui::Modifiers::CTRL,
    );
    let p8 = poly(&h, id);
    assert_eq!(p8.outline.len(), 5, "{:?}", pts(&p8.outline));
    corner(&p8.outline, p(500.0, 700.0));
    assert_eq!(label(&mut h), "Add Polygon Vertex");
    // drag the new corner out so it is a real corner, then pick the far right top corner and delete it
    drag(
        &mut h,
        view.to_screen(p(500.0, 700.0)),
        view.to_screen(p(500.0, 800.0)),
        Mid::Nothing,
    );
    assert_eq!(poly(&h, id).outline.len(), 5);
    click(&mut h, view.to_screen(p(700.0, 700.0)));
    assert_eq!(
        h.state().project.as_ref().unwrap().board_selection[DOC],
        vec![id.into()],
        "the click on a corner keeps the pour selected"
    );
    key(&mut h, egui::Key::Delete);
    let p8b = poly(&h, id);
    assert_eq!(p8b.outline.len(), 4, "{:?}", pts(&p8b.outline));
    assert!(!pts(&p8b.outline).iter().any(|q| near(*q, p(700.0, 700.0))));
    assert_eq!(label(&mut h), "Delete Polygon Vertex");

    // 9. Delete while a corner is held removes it too
    drag(
        &mut h,
        view.to_screen(p(500.0, 800.0)),
        view.to_screen(p(520.0, 820.0)),
        Mid::Delete,
    );
    let p9 = poly(&h, id);
    assert_eq!(p9.outline.len(), 3, "{:?}", pts(&p9.outline));
    // a triangle keeps its three corners
    click(&mut h, view.to_screen(p(700.0, 315.0)));
    key(&mut h, egui::Key::Delete);
    assert_eq!(poly(&h, id).outline.len(), 3, "three corners stay");
    assert!(board(&h).polygon(id).is_some());

    // 10. saved and read back equal (outline, net, copper)
    use egui_kittest::kittest::Queryable;
    let model = board(&h);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(back.polygons().len(), model.polygons().len());
    for (a, b) in back.polygons().iter().zip(model.polygons().iter()) {
        let (mut a, mut b) = (a.clone(), b.clone());
        a.id = tr_model::PolygonId(0);
        b.id = tr_model::PolygonId(0);
        assert_eq!(a, b, "read back equal");
    }
}

#[test]
fn without_auto_repour_the_copper_waits_for_repour_modified() {
    let (mut h, _dir) = harness("modified");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let id = placed(&mut h, &view);
    let p0 = poly(&h, id);
    h.state_mut().board_defaults.no_auto_repour = true;
    assert!(h.state().modified_polygons(DOC).is_empty());
    drag(
        &mut h,
        view.to_screen(p(700.0, 700.0)),
        view.to_screen(p(800.0, 800.0)),
        Mid::Nothing,
    );
    let p1 = poly(&h, id);
    assert_ne!(p1.outline, p0.outline);
    assert_eq!(p1.fill, p0.fill, "the old copper stays");
    assert_eq!(h.state().modified_polygons(DOC), vec![id]);
    // Repour Modified = what a fresh Repour All pours (acceptance 4)
    let p1_board = board(&h);
    let fresh = tr_ui::repour(&p1_board, None).0;
    h.state_mut().repour_modified(DOC);
    h.run();
    assert!(h.state().modified_polygons(DOC).is_empty());
    let layer = poly(&h, id).layer;
    for q in board(&h).polygons().iter() {
        if q.layer == layer {
            assert_eq!(
                q.fill,
                fresh.polygon(q.id).unwrap().fill,
                "pour {} equals a fresh Repour All",
                q.name
            );
        } else {
            // a pour on another layer cannot be touched by the edit: it keeps the copper it had
            assert_eq!(
                q.fill,
                p1_board.polygon(q.id).unwrap().fill,
                "pour {} untouched",
                q.name
            );
        }
    }
    assert_ne!(poly(&h, id).fill, p0.fill);
    assert_eq!(label(&mut h), "Repour Modified");
    // Repour Selected of the same pour gives the same copper again
    let after = board(&h);
    h.state_mut().repour_selected(DOC);
    h.run();
    assert_eq!(
        board(&h).polygon(id).unwrap().fill,
        after.polygon(id).unwrap().fill
    );
}

/// QUEUE Q-099 (Q-043 spec §3.2): while a handle of a pour is held – and while the pour is moved by its body – its
/// copper is drawn ghosted (left out of the scene's layer mesh, kept as its own mesh that is painted at 30 %); the
/// release brings the full copper back.
#[test]
fn held_handle_and_moved_pour_draw_the_copper_ghosted() {
    let (mut h, _dir) = harness("ghost");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let id = placed(&mut h, &view);
    assert!((tr_render::board::GHOST_ALPHA - 0.3).abs() < 1e-6);
    // (ghosted pours, triangles of their ghost meshes, triangles of the top copper layer in the scene)
    let state = |h: &Harness<'static, TracetiumApp>| {
        let lb = h.state().project.as_ref().unwrap().boards[DOC]
            .as_ref()
            .unwrap();
        // every mesh of the top layer (one per object kind since Q-146)
        let top = lb
            .scene
            .layers
            .iter()
            .filter(|l| l.layer == tr_model::Layer::Copper(0))
            .map(|l| l.idx.len() / 3)
            .sum::<usize>();
        (
            lb.ghost.clone(),
            lb.ghost_meshes
                .iter()
                .map(|m| m.idx.len() / 3)
                .sum::<usize>(),
            top,
        )
    };
    let (g0, m0, full) = state(&h);
    assert!(g0.is_empty() && m0 == 0 && full > 0);
    for (from, to) in [
        // a corner handle
        (p(700.0, 700.0), p(800.0, 800.0)),
        // the body of the pour, away from handles and edges
        (p(480.0, 520.0), p(560.0, 560.0)),
    ] {
        let (a, b) = (view.to_screen(from), view.to_screen(to));
        h.hover_at(a);
        let _ = h.try_run();
        h.event(egui::Event::PointerButton {
            pos: a,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = h.try_run();
        for k in 1..=5 {
            h.hover_at(a + (b - a) * (k as f32 / 10.0));
            let _ = h.try_run();
        }
        let (g, m, top) = state(&h);
        assert_eq!(g, vec![id], "the held / moved pour is the ghosted one");
        assert!(m > 0, "its copper is in the ghost mesh");
        assert!(
            top < full,
            "and not in the layer mesh: {top} of {full} triangles"
        );
        h.key_press(egui::Key::Escape);
        let _ = h.try_run();
        h.event(egui::Event::PointerButton {
            pos: a + (b - a) * 0.5,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = h.try_run();
        h.run();
        let (g, m, top) = state(&h);
        assert!(g.is_empty() && m == 0, "nothing ghosted after the release");
        assert_eq!(top, full, "the copper is back in the layer mesh");
    }
}

/// Repour All and the repour after an edit read a board edge rule whose scope names object kinds with all its values
/// (measured in RefEDA: a scope of `IsPolygon` alone counts at the outline and not at a cut-out, where the Clearance
/// rule is left).
#[test]
fn pours_keep_the_values_of_an_edge_rule_whose_scope_names_kinds() {
    let rect = |a: f64, b: f64, c: f64, d: f64| {
        Contour::rect(Rect::new(Point::mil(a, b), Point::mil(c, d)))
    };
    let pairs = "ClearanceObj_Poly-ClearanceObj_OutlineEdge:440000;ClearanceObj_Poly-ClearanceObj_CutoutEdge:460000";
    for (scope, want) in [
        ("All", (44.0, 46.0)),
        ("IsElectrical or IsPolygon", (44.0, 46.0)),
        ("IsElectrical or IsPoly", (44.0, 46.0)),
        ("IsPolygon", (44.0, 12.0)),
    ] {
        let mut b = Board::builder(2, mil(62.0));
        b.pours_pass_edge(true);
        b.outline(rect(0.0, 0.0, 2000.0, 1000.0));
        b.add_cutout(rect(800.0, 300.0, 1200.0, 700.0));
        for (kind, scope, gap, pairs) in [
            ("BoardOutlineClearance", scope, "13mil", pairs),
            ("Clearance", "All", "12mil", " "),
        ] {
            let raw = [
                ("RULEKIND", kind),
                ("NAME", kind),
                ("ENABLED", "TRUE"),
                ("PRIORITY", "1"),
                ("SCOPE1EXPRESSION", scope),
                ("SCOPE2EXPRESSION", "All"),
                ("GAP", gap),
                ("GENERICCLEARANCE", gap),
                ("OBJECTCLEARANCES", pairs),
            ];
            b.add_rule_record(None, raw.map(|(k, v)| (k.into(), v.into())).to_vec());
        }
        let settings = PourSettings {
            remove_dead_copper: false,
            ..PourSettings::default()
        };
        let area = rect(-500.0, -500.0, 2500.0, 1500.0);
        let p = b.add_polygon("P", Layer::Copper(0), area, None, settings);
        let distances = |b: &Board| {
            let fill = b.polygon(p).unwrap().fill.as_ref().unwrap();
            let left = |c: &Contour| c.bbox().min.x as f64 / mil(1.0) as f64;
            (left(&fill[0].outer), 800.0 - left(&fill[0].holes[0]))
        };
        let all = distances(&tr_ui::repour(b.board(), None).0);
        let mut edit = BoardBuilder::from_board(b.board().clone());
        tr_ui::pour_edit::repour_in(&mut edit, &[p]);
        for (what, got) in [
            ("Repour All", all),
            ("after an edit", distances(edit.board())),
        ] {
            let near = |x: f64, y: f64| (x - y).abs() < 1.5;
            let ok = near(got.0, want.0) && near(got.1, want.1);
            assert!(ok, "{scope}, {what}: {got:?}, wanted {want:?}");
        }
    }
}
