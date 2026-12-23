//! QUEUE Q-053 phase 5 (spec §4.3–4.6, acceptance 4–7): Place › Slice Polygon Pour, Polygon Actions › Combine
//! Selected Polygons / Subtract Polygons From Selected / Explode Selected Polygons To Free Primitives – one undo
//! step each with the repour, pieces are pours with the same settings and net, holes are Polygon Cutout regions, the
//! saved file reads back equal.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_model::{Layer, ObjectId, PolygonId, RegionKind};
use tr_ui::pour_edit::PourCmd;
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
const TOP: Layer = Layer::Copper(0);

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn editor<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::BoardEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    editor(h).undo_depth()
}

fn label(h: &mut Harness<'static, TracetiumApp>) -> String {
    editor(h).undo_label().unwrap_or("").to_string()
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
}

fn select(h: &mut Harness<'static, TracetiumApp>, ids: &[PolygonId]) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(
            DOC.to_string(),
            ids.iter().map(|i| ObjectId::from(*i)).collect(),
        );
    h.run();
}

fn undo(h: &mut Harness<'static, TracetiumApp>) {
    editor(h).undo();
    h.run();
    h.run();
}

fn messages(h: &Harness<'static, TracetiumApp>) -> String {
    h.state().messages.join("\n")
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-polyops-{tag}-{}-{:?}",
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
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .layers
        .entry(DOC.to_string())
        .or_default()
        .current = Some(TOP);
    h.run();
    (h, dir)
}

/// A point on the file's 1e-4 mil grid nearest to (x, y) mm.
fn p(x: f64, y: f64) -> Point {
    let g = |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(mm(v)));
    Point::new(g(x), g(y))
}

/// A solid pour on the top layer and the GND net that keeps its copper without a pad (Remove Dead Copper off),
/// poured.
fn add_pour(h: &mut Harness<'static, TracetiumApp>, pts: &[(f64, f64)]) -> PolygonId {
    let gnd = board(h).net_by_name("GND").map(|n| n.id);
    assert!(gnd.is_some(), "the sample has a GND net");
    let c = tr_model::Contour::from_points(pts.iter().map(|(x, y)| p(*x, *y)));
    let id = tr_ui::place::polygon_pour(editor(h), TOP, &c, gnd);
    editor(h).edit_with("Pour Settings", move |b| {
        if let Some(x) = b.polygon_mut(id) {
            x.settings.remove_dead_copper = false;
        }
        tr_ui::pour_edit::repour_in(b, &[id]);
    });
    h.run();
    assert!(
        board(h)
            .polygon(id)
            .unwrap()
            .fill
            .as_ref()
            .is_some_and(|f| !f.is_empty()),
        "the test pour has copper"
    );
    id
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
    vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

fn top_pours(b: &tr_model::Board) -> Vec<tr_model::Polygon> {
    b.polygons()
        .iter()
        .filter(|x| x.layer == TOP)
        .cloned()
        .collect()
}

fn cutouts(b: &tr_model::Board) -> Vec<tr_model::Region> {
    b.regions()
        .iter()
        .filter(|r| r.kind == RegionKind::PolygonCutout)
        .cloned()
        .collect()
}

fn area_mm2(c: &tr_model::Contour) -> f64 {
    c.signed_area2().abs() as f64 / 2.0 / (mm(1.0) as f64).powi(2)
}

fn fill_area_mm2(g: &tr_model::Polygon) -> f64 {
    g.fill
        .iter()
        .flatten()
        .map(|s| area_mm2(&s.outer) - s.holes.iter().map(area_mm2).sum::<f64>())
        .sum()
}

fn near(a: tr_model::Coord, b: tr_model::Coord) -> bool {
    (a - b).abs() <= 300 // 3 nm: one step of the file grid
}

fn save_and_compare(h: &mut Harness<'static, TracetiumApp>, dir: &std::path::Path) {
    let model = board(h);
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
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&back, &model),
        None
    );
}

/// Acceptance 4: a 10 × 10 mm pour sliced by a 0.254 mm line through its middle → two pours 10 × 4.873 mm with the
/// same settings and net, 0.254 mm apart, both poured; a line that ends inside changes nothing.
#[test]
fn slice_cuts_a_pour_in_two_and_a_line_ending_inside_changes_nothing() {
    let (mut h, dir) = harness("slice");
    let id = add_pour(&mut h, &rect(12.0, 17.5, 22.0, 27.5));
    let b0 = board(&h);
    let g0 = b0.polygon(id).unwrap().clone();
    let d0 = depth(&mut h);
    assert_eq!(h.state().slice_width(), mm(0.254));

    // a line that ends inside the pour: nothing changes, Messages says so
    h.state_mut()
        .slice_command(DOC, TOP, vec![p(11.0, 22.5), p(17.0, 22.5)]);
    h.run();
    assert!(h.state().slice_pending.is_none());
    assert_eq!(depth(&mut h), d0);
    assert!(
        messages(&h)
            .contains("Slice Polygon Pour: the line cuts no polygon pour of Top Layer apart"),
        "{}",
        messages(&h)
    );
    // a line on another layer than the pour's: nothing either
    h.state_mut()
        .slice_command(DOC, Layer::Copper(1), vec![p(11.0, 22.5), p(23.0, 22.5)]);
    h.run();
    assert!(
        h.state().slice_pending.is_none(),
        "the bottom pour is not cut apart by this line"
    );

    // through the middle: the Confirm window names the pour and the pieces; No changes nothing
    h.state_mut()
        .slice_command(DOC, TOP, vec![p(11.0, 22.5), p(23.0, 22.5)]);
    h.run();
    let pend = h.state().slice_pending.clone().expect("the Confirm window");
    assert_eq!(
        pend.question,
        format!("Slice 1 polygon pour(s) into 2 pieces? ({})", g0.name)
    );
    h.get_by_label(&pend.question);
    h.get_by_label("No").click();
    h.run();
    assert!(h.state().slice_pending.is_none());
    assert_eq!(depth(&mut h), d0);
    assert!(messages(&h).contains("Slice Polygon Pour: cancelled – nothing changed"));
    // Yes: two pours
    h.state_mut()
        .slice_command(DOC, TOP, vec![p(11.0, 22.5), p(23.0, 22.5)]);
    h.run();
    h.get_by_label("Yes").click();
    h.run();
    h.run();
    let b1 = board(&h);
    let tops = top_pours(&b1);
    assert_eq!(tops.len(), 2);
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Slice Polygon Pour".to_string())
    );
    let (lo, hi) = {
        let mut t = tops.clone();
        t.sort_by_key(|g| g.outline.bbox().min.y);
        (t[0].clone(), t[1].clone())
    };
    for g in [&lo, &hi] {
        let bb = g.outline.bbox();
        assert_eq!(g.outline.len(), 4);
        assert!(
            near(bb.width(), mm(10.0)) && near(bb.height(), mm(4.873)),
            "{bb:?}"
        );
        assert_eq!(
            (g.net, g.layer, g.settings.fill),
            (g0.net, TOP, g0.settings.fill)
        );
        assert_eq!(
            (
                g.settings.remove_dead_copper,
                g.settings.priority,
                g.settings.arc_tolerance
            ),
            (
                g0.settings.remove_dead_copper,
                g0.settings.priority,
                g0.settings.arc_tolerance
            ),
            "the same settings"
        );
        assert!(
            g.fill.as_ref().is_some_and(|f| !f.is_empty()),
            "{} is poured",
            g.name
        );
    }
    assert!(
        near(hi.outline.bbox().min.y - lo.outline.bbox().max.y, mm(0.254)),
        "0.254 mm apart"
    );
    assert!(
        tops.iter().any(|g| g.id == id),
        "the pour itself is one of the pieces"
    );
    assert_ne!(lo.name, hi.name);
    let other = tops.iter().find(|g| g.id != id).unwrap();
    assert!(
        other.auto_name && other.name.starts_with("GND_L01_P"),
        "{}",
        other.name
    );
    let copper: f64 = tops.iter().map(fill_area_mm2).sum();
    assert!(
        (copper - (fill_area_mm2(&g0) - 10.0 * 0.254)).abs() < 0.2,
        "{copper}"
    );
    assert!(messages(&h)
        .contains("Slice Polygon Pour: 1 polygon pour(s) cut into 2 pieces, 0.254 mm apart"));
    // undo: one pour with its outline and copper
    undo(&mut h);
    assert_eq!(top_pours(&board(&h)), vec![g0.clone()]);
    editor(&mut h).redo();
    h.run();
    save_and_compare(&mut h, &dir);
    let _ = std::fs::remove_dir_all(dir);
}

/// The tool: Place › Slice Polygon Pour, two clicks, Esc ends the line, Enter answers Yes; Tab shows the width.
#[test]
fn slice_tool_from_the_menu() {
    let (mut h, _dir) = harness("slicetool");
    add_pour(&mut h, &rect(12.0, 17.5, 22.0, 27.5));
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let click = |h: &mut Harness<'static, TracetiumApp>, q: Point| {
        let pos = view.to_screen(q);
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
    };
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Slice Polygon Pour").click();
    h.run();
    assert_eq!(
        h.state().tool.as_ref().map(|t| t.name()),
        Some("Slice Polygon Pour")
    );
    let d0 = depth(&mut h);
    // vertical cut at x = 17 mm
    click(&mut h, p(17.0, 16.5));
    click(&mut h, p(17.0, 28.5));
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(
        h.state().slice_pending.is_some(),
        "the end of the line asks"
    );
    assert_eq!(depth(&mut h), d0);
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert!(h.state().slice_pending.is_none());
    let tops = top_pours(&board(&h));
    assert_eq!(tops.len(), 2, "{}", messages(&h));
    assert_eq!(depth(&mut h), d0 + 1);
    for g in &tops {
        let bb = g.outline.bbox();
        assert!(
            near(bb.height(), mm(10.0)) && near(bb.width(), mm(4.873)),
            "{bb:?}"
        );
    }
    // the tool is still on; Esc without corners leaves it
    assert_eq!(
        h.state().tool.as_ref().map(|t| t.name()),
        Some("Slice Polygon Pour")
    );
    h.hover_at(view.to_screen(p(30.0, 10.0)));
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.state().tool.is_none());
}

/// Acceptance 5: two overlapping pours → one pour with the union outline and the first one's properties; a C and
/// its mirror → one pour and one Polygon Cutout region for the hole.
#[test]
fn combine_joins_overlapping_pours_and_keeps_a_hole_as_a_cutout() {
    let (mut h, dir) = harness("combine");
    let a = add_pour(&mut h, &rect(12.0, 18.0, 18.0, 24.0));
    let b = add_pour(&mut h, &rect(16.0, 20.0, 22.0, 26.0));
    let apart = add_pour(&mut h, &rect(30.0, 20.0, 34.0, 24.0));
    // the second selected has another name and an option of its own: the FIRST selected one's properties stay
    editor(&mut h).edit_with("Props", move |bb| {
        if let Some(x) = bb.polygon_mut(b) {
            x.settings.min_neck = p(0.3, 0.0).x;
        }
    });
    h.run();
    let b0 = board(&h);
    let (ga, gb) = (
        b0.polygon(a).unwrap().clone(),
        b0.polygon(b).unwrap().clone(),
    );
    // nothing overlapping: refused, no undo step
    select(&mut h, &[a, apart]);
    let d0 = depth(&mut h);
    h.state_mut().pour_cmd(DOC, PourCmd::CombineSelected);
    h.run();
    assert_eq!(depth(&mut h), d0);
    assert!(
        messages(&h)
            .contains("Combine Selected Polygons: the selected polygon pours do not overlap"),
        "{}",
        messages(&h)
    );
    // B first, then A: B is kept
    select(&mut h, &[b, a, apart]);
    assert_eq!(
        h.state().pour_cmd_refused(DOC, PourCmd::CombineSelected),
        None
    );
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Polygon Pours ⏵").click();
    h.run();
    h.get_by_label("Combine Selected Polygons").click();
    h.run();
    h.run();
    let b1 = board(&h);
    assert!(b1.polygon(a).is_none(), "A is gone");
    let g = b1.polygon(b).expect("B is kept").clone();
    assert_eq!(
        (g.name.clone(), g.settings.min_neck, g.net),
        (gb.name.clone(), p(0.3, 0.0).x, gb.net),
        "the first selected pour's properties"
    );
    let mut want = vec![
        p(12.0, 18.0),
        p(18.0, 18.0),
        p(18.0, 20.0),
        p(22.0, 20.0),
        p(22.0, 26.0),
        p(16.0, 26.0),
        p(16.0, 24.0),
        p(12.0, 24.0),
    ];
    let mut got: Vec<Point> = g.outline.vertices.iter().map(|v| v.p).collect();
    want.sort_by_key(|q| (q.x, q.y));
    got.sort_by_key(|q| (q.x, q.y));
    assert_eq!(got, want, "the union outline, exact corners");
    assert!(b1.polygon(apart).is_some(), "the pour apart is left alone");
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Combine Selected Polygons".to_string())
    );
    assert_eq!(
        selection(&h),
        vec![ObjectId::from(b)],
        "the kept pour is the selection"
    );
    // poured again: one copper area of 36 + 36 − 8 = 64 mm²
    let cu = fill_area_mm2(&g);
    assert!((63.9..=64.1).contains(&cu), "{cu}");
    undo(&mut h);
    let bu = board(&h);
    assert_eq!(bu.polygon(a), Some(&ga));
    assert_eq!(bu.polygon(b), Some(&gb));
    editor(&mut h).redo();
    h.run();
    save_and_compare(&mut h, &dir);

    // a C and its mirror: one pour, the hole is a Polygon Cutout region
    let (mut h, dir2) = harness("combinering");
    let c1 = add_pour(
        &mut h,
        &[
            (12.0, 17.0),
            (18.0, 17.0),
            (18.0, 19.0),
            (14.0, 19.0),
            (14.0, 25.0),
            (18.0, 25.0),
            (18.0, 27.0),
            (12.0, 27.0),
        ],
    );
    let c2 = add_pour(
        &mut h,
        &[
            (24.0, 17.0),
            (24.0, 27.0),
            (18.0, 27.0),
            (18.0, 25.0),
            (22.0, 25.0),
            (22.0, 19.0),
            (18.0, 19.0),
            (18.0, 17.0),
        ],
    );
    select(&mut h, &[c1, c2]);
    let d = depth(&mut h);
    h.state_mut().pour_cmd(DOC, PourCmd::CombineSelected);
    h.run();
    h.run();
    let b2 = board(&h);
    let tops = top_pours(&b2);
    assert_eq!(tops.len(), 1);
    assert_eq!(tops[0].id, c1);
    assert_eq!(tops[0].outline.len(), 4, "{:?}", tops[0].outline);
    let bb = tops[0].outline.bbox();
    assert!(near(bb.width(), mm(12.0)) && near(bb.height(), mm(10.0)));
    let cuts = cutouts(&b2);
    assert_eq!(cuts.len(), 1, "the hole is a cutout region");
    assert_eq!(cuts[0].layer, TOP);
    let hb = cuts[0].shape.outer.bbox();
    assert!(
        near(hb.width(), mm(8.0)) && near(hb.height(), mm(6.0)),
        "{hb:?}"
    );
    assert_eq!(
        depth(&mut h),
        d + 1,
        "one step with the cutout and the repour"
    );
    // the copper is the ring: 120 − 48 = 72 mm² (nothing of another net is near)
    let cu = fill_area_mm2(&tops[0]);
    assert!((71.9..=72.1).contains(&cu), "{cu}");
    assert!(messages(&h).contains("1 enclosed hole(s) kept as polygon pour cutout(s)"));
    save_and_compare(&mut h, &dir2);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir2);
}

/// Acceptance 6: base minus a pour across its edge → the base outline without the overlap, the other pour
/// unchanged; a pour fully inside → a cutout region; the base cut in two → two pours. Through the tool: the base is
/// the one selected pour, every click subtracts the pour under it.
#[test]
fn subtract_cuts_the_base_by_the_clicked_pours() {
    let (mut h, dir) = harness("subtract");
    let base = add_pour(&mut h, &rect(12.0, 17.0, 24.0, 27.0));
    let edge = add_pour(&mut h, &rect(22.0, 20.0, 28.0, 23.0));
    let inside = add_pour(&mut h, &rect(14.0, 19.0, 16.0, 21.0));
    let across = add_pour(&mut h, &rect(11.0, 24.0, 25.0, 25.0));
    let b0 = board(&h);
    // needs exactly one selected pour
    select(&mut h, &[base, edge]);
    assert!(h
        .state()
        .pour_cmd_refused(DOC, PourCmd::SubtractFromSelected)
        .is_some_and(|w| w.contains("exactly one polygon pour")));
    select(&mut h, &[base]);
    assert_eq!(
        h.state()
            .pour_cmd_refused(DOC, PourCmd::SubtractFromSelected),
        None
    );
    h.state_mut().pour_cmd(DOC, PourCmd::SubtractFromSelected);
    h.run();
    assert_eq!(
        h.state().tool.as_ref().map(|t| t.name()),
        Some("Subtract Polygons From Selected")
    );
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let click = |h: &mut Harness<'static, TracetiumApp>, q: Point| {
        let pos = view.to_screen(q);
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
    };
    // 1: the pour across the right edge (clicked outside the base)
    let d0 = depth(&mut h);
    click(&mut h, p(26.0, 21.5));
    let b1 = board(&h);
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Subtract Polygon".to_string()),
        "{}",
        messages(&h)
    );
    let g = b1.polygon(base).unwrap();
    assert_eq!(
        g.outline.len(),
        8,
        "a notch in the right edge: {:?}",
        g.outline
    );
    assert!((area_mm2(&g.outline) - (120.0 - 6.0)).abs() < 1e-4);
    assert_eq!(
        b1.polygon(edge),
        b0.polygon(edge),
        "the clicked pour is not changed"
    );
    assert!(g.fill.as_ref().is_some_and(|f| !f.is_empty()));
    // 2: the pour fully inside: the base outline stays, a cutout region takes its place
    click(&mut h, p(15.0, 20.0));
    let b2 = board(&h);
    assert_eq!(
        b2.polygon(base).unwrap().outline,
        g.outline,
        "outline unchanged"
    );
    let cuts = cutouts(&b2);
    assert_eq!(cuts.len(), 1);
    let hb = cuts[0].shape.outer.bbox();
    assert_eq!((hb.min, hb.max), (p(14.0, 19.0), p(16.0, 21.0)));
    assert_eq!(depth(&mut h), d0 + 2);
    assert!(messages(&h).contains("1 polygon pour cutout(s) made where it lies inside"));
    // 3: the strip across: the base is two pours now, the larger keeps the id
    click(&mut h, p(18.0, 24.5));
    let b3 = board(&h);
    let pieces: Vec<tr_model::Polygon> = top_pours(&b3)
        .into_iter()
        .filter(|x| ![edge, inside, across].contains(&x.id))
        .collect();
    assert_eq!(pieces.len(), 2, "{}", messages(&h));
    let big = pieces
        .iter()
        .find(|x| x.id == base)
        .expect("the base keeps the larger piece");
    let small = pieces.iter().find(|x| x.id != base).unwrap();
    assert!(area_mm2(&big.outline) > area_mm2(&small.outline));
    assert!(near(small.outline.bbox().min.y, mm(25.0)) && near(big.outline.bbox().max.y, mm(24.0)));
    assert_eq!((small.net, small.settings), (big.net, big.settings));
    assert!(small.fill.as_ref().is_some_and(|f| !f.is_empty()));
    assert_eq!(depth(&mut h), d0 + 3);
    // a click on no pour: a hint, nothing changes; Esc ends the tool
    click(&mut h, p(35.0, 5.0));
    assert_eq!(depth(&mut h), d0 + 3);
    assert!(messages(&h).contains("click inside another polygon pour of the same layer"));
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.state().tool.is_none());
    // a pour that covers the base: refused, nothing changes
    let cover = add_pour(&mut h, &rect(10.0, 16.5, 30.0, 28.0));
    let d1 = depth(&mut h);
    h.state_mut().subtract_polygon(DOC, small.id, cover);
    h.run();
    assert_eq!(depth(&mut h), d1);
    assert!(
        messages(&h).contains("nothing would be left of it"),
        "{}",
        messages(&h)
    );
    save_and_compare(&mut h, &dir);
    let _ = std::fs::remove_dir_all(dir);
}

/// Acceptance 7: a solid pour → free regions equal to its copper, the pour is gone, the regions are the selection;
/// Undo brings the pour back with its copper. A pour without copper is refused with the reason.
#[test]
fn explode_turns_the_copper_into_free_regions() {
    let (mut h, dir) = harness("explode");
    let id = add_pour(&mut h, &rect(12.0, 17.0, 24.0, 27.0));
    // a cutout inside: the copper has a hole, the region keeps it
    let ring = tr_model::Contour::from_points([
        p(15.0, 20.0),
        p(18.0, 20.0),
        p(18.0, 23.0),
        p(15.0, 23.0),
    ]);
    tr_ui::place::cutout(editor(&mut h), TOP, &ring, RegionKind::PolygonCutout).unwrap();
    h.run();
    h.run();
    let b0 = board(&h);
    let g0 = b0.polygon(id).unwrap().clone();
    let fill0 = g0.fill.clone().unwrap();
    assert!(
        fill0.iter().any(|s| !s.holes.is_empty()),
        "the copper has the hole"
    );
    let n_regions = b0.regions().len();
    // a shelved pour has nothing to explode
    let shelved = add_pour(&mut h, &rect(30.0, 20.0, 34.0, 24.0));
    select(&mut h, &[shelved]);
    h.state_mut().pour_cmd(DOC, PourCmd::Shelve);
    h.run();
    assert!(h
        .state()
        .pour_cmd_refused(DOC, PourCmd::ExplodeSelected)
        .is_some_and(|w| w.contains("has copper")));
    select(&mut h, &[id, shelved]);
    let d0 = depth(&mut h);
    h.state_mut().pour_cmd(DOC, PourCmd::ExplodeSelected);
    h.run();
    h.run();
    let b1 = board(&h);
    assert!(b1.polygon(id).is_none(), "the pour is gone");
    assert!(b1.polygon(shelved).is_some(), "the shelved pour is kept");
    let new: Vec<tr_model::Region> = b1
        .regions()
        .iter()
        .filter(|r| b0.regions().get(r.id).is_none())
        .cloned()
        .collect();
    assert_eq!(new.len(), fill0.len());
    assert_eq!(b1.regions().len(), n_regions + fill0.len());
    for r in &new {
        assert_eq!((r.kind, r.layer, r.net), (RegionKind::Copper, TOP, g0.net));
        assert!(r.shape.outer.signed_area2() < 0, "outer ring clockwise");
    }
    let region_area: f64 = new
        .iter()
        .map(|r| area_mm2(&r.shape.outer) - r.shape.holes.iter().map(area_mm2).sum::<f64>())
        .sum();
    assert!(
        (region_area - fill_area_mm2(&g0)).abs() < 1e-9,
        "the regions are the copper: {region_area} vs {}",
        fill_area_mm2(&g0)
    );
    assert!(
        new.iter().any(|r| !r.shape.holes.is_empty()),
        "the hole is kept"
    );
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Explode Polygons To Free Primitives".to_string())
    );
    let mut sel = selection(&h);
    sel.sort();
    let mut want: Vec<ObjectId> = new.iter().map(|r| ObjectId::from(r.id)).collect();
    want.sort();
    assert_eq!(sel, want, "the regions are selected");
    assert!(
        messages(&h).contains("kept, no copper to explode"),
        "{}",
        messages(&h)
    );
    // Undo: the pour is back with its copper
    undo(&mut h);
    assert_eq!(board(&h).polygon(id), Some(&g0));
    assert_eq!(board(&h).regions().len(), n_regions);
    editor(&mut h).redo();
    h.run();
    // (a shelved pour cannot be saved yet – Q-043 leftover: restore it first)
    select(&mut h, &[shelved]);
    h.state_mut().pour_cmd(DOC, PourCmd::Restore);
    h.run();
    save_and_compare(&mut h, &dir);
    let _ = std::fs::remove_dir_all(dir);
}

fn modified(h: &Harness<'static, TracetiumApp>) -> Vec<PolygonId> {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .modified_pours
        .iter()
        .copied()
        .collect()
}

/// Repour Polygons After Modification OFF: the pieces of a slice are not poured – they are listed as modified and
/// Repour Modified pours them (the reference leaves the pieces of a slice unpoured as well).
#[test]
fn repour_off_leaves_the_pieces_unpoured_and_lists_them() {
    let (mut h, _dir) = harness("off");
    let id = add_pour(&mut h, &rect(12.0, 17.5, 22.0, 27.5));
    h.state_mut().board_defaults.no_auto_repour = true;
    h.run();
    let m = tr_ui::polyops::slice_apply(
        h.state_mut()
            .project
            .as_mut()
            .unwrap()
            .boards
            .get_mut(DOC)
            .unwrap()
            .as_mut()
            .unwrap(),
        TOP,
        &[p(11.0, 22.5), p(23.0, 22.5)],
        mm(0.254),
        false,
    )
    .expect("cut");
    h.run();
    assert!(
        m.contains("not poured again – Tools › Polygon Pours › Repour Modified"),
        "{m}"
    );
    let tops = top_pours(&board(&h));
    assert_eq!(tops.len(), 2);
    assert!(
        tops.iter().all(|g| g.fill.is_none()),
        "the pieces are not poured"
    );
    let mut listed = modified(&h);
    listed.sort();
    let mut want: Vec<PolygonId> = tops.iter().map(|g| g.id).collect();
    want.sort();
    assert_eq!(listed, want);
    assert!(want.contains(&id));
    h.state_mut().repour_modified(DOC);
    h.run();
    assert!(top_pours(&board(&h))
        .iter()
        .all(|g| g.fill.as_ref().is_some_and(|f| !f.is_empty())));
    assert!(modified(&h).is_empty());
}

/// KB-0073: a pour with Fill Mode None, poured (the band along its outline), then exploded → the pour is gone, free
/// primitives of its net and layer remain along the outline; Undo restores the pour. (Ours are regions – spec §4.6.)
#[test]
fn kb_0073_outline_only_pour_explodes_to_its_band() {
    let (mut h, _dir) = harness("kb0073");
    let id = add_pour(&mut h, &rect(12.0, 17.5, 22.0, 27.5));
    editor(&mut h).edit_with("Fill Mode None", move |b| {
        if let Some(x) = b.polygon_mut(id) {
            x.settings.fill = tr_model::PourFill::None;
        }
        tr_ui::pour_edit::repour_in(b, &[id]);
    });
    h.run();
    let g0 = board(&h).polygon(id).unwrap().clone();
    let band = fill_area_mm2(&g0);
    // the band: the outline's length × the outline width, inside the outline
    let w = tr_model::units::to_mm(g0.settings.outline_width);
    assert!(band > 0.0 && band < 40.0 * w + 0.1, "{band} (width {w})");
    select(&mut h, &[id]);
    h.state_mut().pour_cmd(DOC, PourCmd::ExplodeSelected);
    h.run();
    let b1 = board(&h);
    assert!(b1.polygon(id).is_none());
    // Q-109: the band's centre line as tracks of the outline width (the reference gives tracks / arcs)
    let tracks: Vec<tr_model::Track> = b1
        .tracks()
        .iter()
        .filter(|t| t.net == g0.net && t.layer == TOP && t.width == g0.settings.outline_width)
        .cloned()
        .collect();
    assert_eq!(tracks.len(), 4, "{tracks:?}");
    let hw = g0.settings.outline_width / 2;
    let mut bb = tr_model::Rect::EMPTY;
    for t in &tracks {
        bb.include(t.start);
        bb.include(t.end);
    }
    // centre lines on the outline moved in by half the width: with their width they cover the 10 × 10 band
    assert!(
        near(bb.width() + 2 * hw, mm(10.0)) && near(bb.height() + 2 * hw, mm(10.0)),
        "along the outline: {bb:?}"
    );
    assert_eq!(selection(&h).len(), 4, "the tracks are the selection");
    undo(&mut h);
    assert_eq!(board(&h).polygon(id), Some(&g0));
}

/// Q-109: arc edges stay true arcs through Combine and Subtract (a pour with a round end joined to a square, then a
/// round pour subtracted across its edge), and the results save → reopen equal.
#[test]
fn arcs_stay_arcs_in_combine_and_subtract() {
    let (mut h, dir) = harness("arcs");
    let gnd = board(&h).net_by_name("GND").map(|n| n.id);
    // a 6 × 4 mm slot with a round right end (centre (20, 22), radius 2 mm), clockwise like a drawn pour
    let slot = tr_model::Contour {
        vertices: vec![
            tr_model::Vertex::line(p(14.0, 20.0)),
            tr_model::Vertex::line(p(14.0, 24.0)),
            tr_model::Vertex::line(p(20.0, 24.0)),
            tr_model::Vertex {
                p: p(20.0, 20.0),
                arc: None,
            },
        ],
    };
    let mut slot = slot;
    slot.vertices[2].arc = Some(tr_model::ArcEdge {
        center: p(20.0, 22.0),
        ccw: false,
    });
    let a = tr_ui::place::polygon_pour(editor(&mut h), TOP, &slot, gnd);
    let b = add_pour(&mut h, &rect(12.0, 18.0, 16.0, 26.0));
    select(&mut h, &[a, b]);
    h.state_mut().pour_cmd(DOC, PourCmd::CombineSelected);
    h.run();
    let bd = board(&h);
    let kept = bd.polygon(a).expect("the first selected is kept");
    assert!(bd.polygon(b).is_none());
    let arcs: Vec<_> = kept.outline.vertices.iter().filter_map(|v| v.arc).collect();
    assert_eq!(arcs.len(), 1, "{:?}", kept.outline);
    assert_eq!(arcs[0].center, p(20.0, 22.0));
    let exact = 4.0 * 8.0 + 4.0 * 4.0 + std::f64::consts::PI * 2.0;
    assert!(
        (kept.outline.signed_area().abs() / (mm(1.0) as f64).powi(2) - exact).abs() < 1e-4,
        "{}",
        kept.outline.signed_area().abs() / (mm(1.0) as f64).powi(2)
    );
    assert!(!messages(&h).contains("chords"), "{}", messages(&h));
    // a round pour (centre (12, 22), radius 1.5 mm) subtracted from the kept pour across its left edge
    let disc = tr_model::Contour::circle(p(12.0, 22.0), mm(1.5));
    let c = tr_ui::place::polygon_pour(editor(&mut h), TOP, &disc, gnd);
    h.run();
    select(&mut h, &[a]);
    let lb_sub = {
        let st = h.state_mut();
        let lb = st
            .project
            .as_mut()
            .unwrap()
            .boards
            .get_mut(DOC)
            .unwrap()
            .as_mut()
            .unwrap();
        tr_ui::polyops::subtract(lb, a, c, true)
    };
    h.run();
    assert!(lb_sub.is_ok(), "{lb_sub:?}");
    let bd = board(&h);
    let base = bd.polygon(a).unwrap();
    let centres: Vec<_> = base
        .outline
        .vertices
        .iter()
        .filter_map(|v| v.arc.map(|x| x.center))
        .collect();
    assert!(
        centres.contains(&p(20.0, 22.0)) && centres.contains(&p(12.0, 22.0)),
        "{:?}",
        base.outline
    );
    assert!(bd.polygon(c).is_some(), "the clicked pour is unchanged");
    save_and_compare(&mut h, &dir);
}

/// Q-109 phase C: a selected free region turns 90° about the centre of its outline box with Space (Shift+Space the
/// other way) as ONE undo step, its ring stays clockwise, a cutout's pour follows in that step; Layer and Net of a
/// solid region change as one step each and save → reopen equal.
#[test]
fn regions_turn_with_space_and_change_layer_and_net() {
    let (mut h, dir) = harness("regturn");
    let pour = add_pour(&mut h, &rect(12.0, 17.0, 24.0, 27.0));
    // an L-shaped polygon cutout inside the pour (box 14…20 × 19…23, centre (17, 21))
    let l = tr_model::Contour::from_points(
        [
            (14.0, 19.0),
            (20.0, 19.0),
            (20.0, 20.0),
            (15.0, 20.0),
            (15.0, 23.0),
            (14.0, 23.0),
        ]
        .iter()
        .map(|(x, y)| p(*x, *y)),
    );
    let ring = tr_ui::pour_edit::region_ring(&l);
    let rid = editor(&mut h).edit_with("Cutout", move |b| {
        b.add_region(
            TOP,
            tr_model::Shape::new(ring),
            RegionKind::PolygonCutout,
            None,
        )
    });
    h.run();
    h.run();
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), vec![ObjectId::from(rid)]);
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(p(30.0, 10.0)));
    h.run();
    let d0 = depth(&mut h);
    h.key_press(egui::Key::Space);
    h.run();
    h.run();
    let b1 = board(&h);
    let r = b1.region(rid).unwrap();
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Rotate Region".to_string())
    );
    let bb = r.shape.outer.bbox();
    // 6 × 4 turned to 4 × 6 about (17, 21): x 15…19, y 18…24
    assert!(
        near(bb.min.x, p(15.0, 0.0).x) && near(bb.max.x, p(19.0, 0.0).x),
        "{bb:?}"
    );
    assert!(
        near(bb.min.y, p(0.0, 18.0).y) && near(bb.max.y, p(0.0, 24.0).y),
        "{bb:?}"
    );
    assert!(r.shape.outer.signed_area2() < 0, "still clockwise");
    // the long leg's end (20, 19) turns to (19, 24): the copper is gone at (18.5, 23.5) and back at (19.5, 19.5)
    let fill = b1.polygon(pour).unwrap().fill.clone().unwrap_or_default();
    let copper = |q: Point| {
        fill.iter().any(|s| {
            tr_ui::pour_edit::inside(&s.outer, q)
                && !s.holes.iter().any(|x| tr_ui::pour_edit::inside(x, q))
        })
    };
    assert!(
        !copper(p(18.5, 23.5)) && copper(p(19.5, 19.5)),
        "the pour followed in the same step"
    );
    // Shift+Space turns it back
    h.event(egui::Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    });
    h.run();
    h.run();
    // back within the file grid (the box centre is rounded to 1e-4 mil each turn)
    let (b2, b0) = (
        board(&h).region(rid).unwrap().shape.outer.bbox(),
        tr_ui::pour_edit::region_ring(&l).bbox(),
    );
    let close = |a: tr_model::Coord, b: tr_model::Coord| (a - b).abs() <= 600;
    assert!(
        close(b2.min.x, b0.min.x)
            && close(b2.min.y, b0.min.y)
            && close(b2.max.x, b0.max.x)
            && close(b2.max.y, b0.max.y),
        "{b2:?} vs {b0:?}"
    );
    // a solid region: Layer and Net, one step each
    let sq = tr_ui::pour_edit::region_ring(&tr_model::Contour::from_points([
        p(30.0, 20.0),
        p(33.0, 20.0),
        p(33.0, 23.0),
        p(30.0, 23.0),
    ]));
    let sid = editor(&mut h).edit_with("Region", move |b| {
        b.add_region(TOP, tr_model::Shape::new(sq), RegionKind::Copper, None)
    });
    let gnd = board(&h).net_by_name("GND").map(|n| n.id);
    editor(&mut h).edit_with("Change Region Layer", move |b| {
        if let Some(x) = b.region_mut(sid) {
            x.layer = Layer::Copper(1);
        }
    });
    editor(&mut h).edit_with("Change Region Net", move |b| {
        if let Some(x) = b.region_mut(sid) {
            x.net = gnd;
        }
    });
    h.run();
    let r = board(&h).region(sid).unwrap().clone();
    assert_eq!((r.layer, r.net), (Layer::Copper(1), gnd));
    save_and_compare(&mut h, &dir);
}

/// Q-109: a hatched pour explodes to TRACKS of its hatch width on the hatch centre lines inside its copper: every
/// track runs in the old copper and the tracks cover the copper (sampled); one undo step brings the pour back.
#[test]
fn hatched_pour_explodes_to_tracks() {
    let (mut h, _dir) = harness("hatchx");
    let id = add_pour(&mut h, &rect(12.0, 17.5, 22.0, 27.5));
    editor(&mut h).edit_with("Hatched", move |b| {
        if let Some(x) = b.polygon_mut(id) {
            x.settings.fill = tr_model::PourFill::Hatched {
                track_width: mm(0.3),
                grid: mm(1.0),
                hatch_45: false,
                lines: tr_model::HatchLines::Both,
            };
        }
        tr_ui::pour_edit::repour_in(b, &[id]);
    });
    h.run();
    let g0 = board(&h).polygon(id).unwrap().clone();
    let fill = g0.fill.clone().unwrap();
    select(&mut h, &[id]);
    h.state_mut().pour_cmd(DOC, PourCmd::ExplodeSelected);
    h.run();
    let b1 = board(&h);
    assert!(b1.polygon(id).is_none());
    assert!(messages(&h).contains("track(s)"), "{}", messages(&h));
    let tracks: Vec<tr_model::Track> = b1
        .tracks()
        .iter()
        .filter(|t| t.net == g0.net && t.layer == TOP && (t.width - mm(0.3)).abs() < mm(0.001))
        .cloned()
        .collect();
    assert!(tracks.len() > 10, "{}", tracks.len());
    let inside = |q: Point| {
        fill.iter().any(|s| {
            tr_ui::pour_edit::inside(&s.outer, q)
                && !s.holes.iter().any(|x| tr_ui::pour_edit::inside(x, q))
        })
    };
    for t in &tracks {
        let m = Point::new((t.start.x + t.end.x) / 2, (t.start.y + t.end.y) / 2);
        assert!(inside(m), "{t:?}");
    }
    // coverage: copper points within half a track width of a track centre line
    let seg = |q: Point, t: &tr_model::Track| {
        let (ax, ay, bx, by) = (
            t.start.x as f64,
            t.start.y as f64,
            t.end.x as f64,
            t.end.y as f64,
        );
        let (dx, dy) = (bx - ax, by - ay);
        let l2 = (dx * dx + dy * dy).max(1.0);
        let u = (((q.x as f64 - ax) * dx + (q.y as f64 - ay) * dy) / l2).clamp(0.0, 1.0);
        ((q.x as f64 - ax - u * dx).powi(2) + (q.y as f64 - ay - u * dy).powi(2)).sqrt()
    };
    let (mut cu, mut hit) = (0, 0);
    for i in 0..60 {
        for j in 0..60 {
            let q = p(
                12.0 + 10.0 * (i as f64 + 0.5) / 60.0,
                17.5 + 10.0 * (j as f64 + 0.5) / 60.0,
            );
            if inside(q) {
                cu += 1;
                if tracks.iter().any(|t| seg(q, t) <= mm(0.15) as f64 + 1.0) {
                    hit += 1;
                }
            }
        }
    }
    assert!(
        cu > 0 && hit as f64 >= 0.97 * cu as f64,
        "{hit} of {cu} copper samples covered"
    );
    undo(&mut h);
    assert_eq!(board(&h).polygon(id), Some(&g0));
}

/// Q-126: a 45° hatched pour explodes to the lattice tracks AND free copper regions for the solid copper the lattice
/// leaves where no whole diamond fits (along the border box and the outline): together they cover the old copper
/// (sampled, 99.5 %), no region reaches outside it, the file reads back equal, one undo step brings the pour back.
#[test]
fn hatched_45_pour_explodes_with_its_border_copper() {
    let (mut h, dir) = harness("hatch45x");
    // a pentagon, so the outline cuts the lattice at an angle too
    let id = add_pour(
        &mut h,
        &[
            (12.0, 17.5),
            (22.0, 17.5),
            (22.0, 25.0),
            (17.0, 27.5),
            (12.0, 25.0),
        ],
    );
    editor(&mut h).edit_with("Hatched", move |b| {
        if let Some(x) = b.polygon_mut(id) {
            x.settings.fill = tr_model::PourFill::Hatched {
                track_width: mm(0.3),
                grid: mm(1.0),
                hatch_45: true,
                lines: tr_model::HatchLines::Both,
            };
        }
        tr_ui::pour_edit::repour_in(b, &[id]);
    });
    h.run();
    let g0 = board(&h).polygon(id).unwrap().clone();
    let fill = g0.fill.clone().unwrap();
    let n_regions0 = board(&h).regions().len();
    select(&mut h, &[id]);
    h.state_mut().pour_cmd(DOC, PourCmd::ExplodeSelected);
    h.run();
    let b1 = board(&h);
    assert!(b1.polygon(id).is_none());
    let m = messages(&h);
    assert!(
        m.contains("track(s)") && m.contains("free region(s)"),
        "{m}"
    );
    let tracks: Vec<tr_model::Track> = b1
        .tracks()
        .iter()
        .filter(|t| t.net == g0.net && t.layer == TOP && (t.width - mm(0.3)).abs() < mm(0.001))
        .cloned()
        .collect();
    let regions: Vec<tr_model::Region> = b1
        .regions()
        .iter()
        .filter(|r| r.net == g0.net && r.layer == TOP && r.kind == RegionKind::Copper)
        .cloned()
        .collect();
    assert!(tracks.len() > 10, "{}", tracks.len());
    assert!(!regions.is_empty() && b1.regions().len() > n_regions0);
    let in_shape = |s: &tr_model::Shape, q: Point| {
        tr_ui::pour_edit::inside(&s.outer, q)
            && !s.holes.iter().any(|x| tr_ui::pour_edit::inside(x, q))
    };
    let inside = |q: Point| fill.iter().any(|s| in_shape(s, q));
    let seg = |q: Point, t: &tr_model::Track| {
        let (ax, ay, bx, by) = (
            t.start.x as f64,
            t.start.y as f64,
            t.end.x as f64,
            t.end.y as f64,
        );
        let (dx, dy) = (bx - ax, by - ay);
        let l2 = (dx * dx + dy * dy).max(1.0);
        let u = (((q.x as f64 - ax) * dx + (q.y as f64 - ay) * dy) / l2).clamp(0.0, 1.0);
        ((q.x as f64 - ax - u * dx).powi(2) + (q.y as f64 - ay - u * dy).powi(2)).sqrt()
    };
    let (mut cu, mut hit, mut outside) = (0, 0, 0);
    for i in 0..120 {
        for j in 0..120 {
            let q = p(
                12.0 + 10.0 * (i as f64 + 0.5) / 120.0,
                17.5 + 10.0 * (j as f64 + 0.5) / 120.0,
            );
            let in_region = regions.iter().any(|r| in_shape(&r.shape, q));
            if inside(q) {
                cu += 1;
                if in_region || tracks.iter().any(|t| seg(q, t) <= mm(0.15) as f64 + 1.0) {
                    hit += 1;
                }
            } else if in_region {
                outside += 1;
            }
        }
    }
    assert!(
        cu > 0 && hit as f64 >= 0.995 * cu as f64,
        "{hit} of {cu} copper samples covered"
    );
    let by_tracks = (0..120)
        .flat_map(|i| (0..120).map(move |j| (i, j)))
        .map(|(i, j)| {
            p(
                12.0 + 10.0 * (i as f64 + 0.5) / 120.0,
                17.5 + 10.0 * (j as f64 + 0.5) / 120.0,
            )
        })
        .filter(|q| inside(*q) && tracks.iter().any(|t| seg(*q, t) <= mm(0.15) as f64 + 1.0))
        .count();
    // the lattice tracks alone leave a visible part uncovered (about 11 % here) – the regions close it
    assert!(
        (by_tracks as f64) < 0.95 * cu as f64,
        "{by_tracks} of {cu} by tracks"
    );
    assert_eq!(outside, 0, "region samples outside the old copper");
    undo(&mut h);
    assert_eq!(board(&h).polygon(id), Some(&g0));
    // redo, then the free primitives on the file grid: saved → reopened equal (a hatched pour itself cannot be
    // saved yet)
    editor(&mut h).redo();
    h.run();
    assert!(board(&h).polygon(id).is_none());
    save_and_compare(&mut h, &dir);
}
