//! Tester issue #1: a panel tab dropped freely anywhere on another panel docks there (RefEDA behaviour) – before,
//! only the small drop-target icons in the middle of a panel worked and a drop elsewhere snapped back.
use egui_dock::NodeIndex;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::{layout_ok, Tab, TracetiumApp};

fn harness() -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), TracetiumApp::new());
    h.run();
    h
}

fn leaf_of(app: &TracetiumApp, t: &Tab) -> Option<NodeIndex> {
    app.dock()
        .find_tab(t)
        .filter(|p| p.surface.is_main())
        .map(|p| p.node)
}

/// A point on the dock tab caption of `t` (first tab of its leaf: the tab bar is the top strip of the leaf).
fn tab_caption(h: &Harness<'static, TracetiumApp>, t: &Tab) -> egui::Pos2 {
    let (_, leaf) = h
        .state()
        .dock()
        .iter_leaves()
        .find(|(_, l)| l.tabs().first() == Some(t))
        .unwrap_or_else(|| panic!("{t:?} is not the first tab of a leaf"));
    leaf.rect().min + egui::vec2(28.0, 10.0)
}

fn drag(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    for i in 1..=30 {
        h.hover_at(from + (to - from) * (i as f32 / 30.0));
        h.step();
    }
    // rest on the target like a hand does before letting go
    for _ in 0..60 {
        h.hover_at(to);
        h.step();
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(4);
}

#[test]
fn messages_dropped_low_on_the_projects_panel_docks_below_it() {
    let mut h = harness();
    let from = tab_caption(&h, &Tab::Messages);
    let projects_before = leaf_of(h.state(), &Tab::Projects);
    // lower part of the Projects panel (left 18 % of the window), well away from the centre icons
    drag(&mut h, from, egui::pos2(110.0, 740.0));
    let dock = h.state().dock();
    assert!(layout_ok(dock), "{dock:?}");
    let m = dock.find_tab(&Tab::Messages).expect("Messages still open");
    assert!(
        m.surface.is_main(),
        "docked, not a floating window: {dock:?}"
    );
    assert_ne!(
        leaf_of(h.state(), &Tab::Messages),
        leaf_of(h.state(), &Tab::Start),
        "not in the document area"
    );
    assert!(projects_before.is_some());
    // Messages and Projects now share the left column: Messages is below Projects
    let rects: Vec<_> = h
        .state()
        .dock()
        .iter_leaves()
        .filter(|(p, _)| p.surface.is_main())
        .map(|(p, l)| (p.node, l.rect(), l.tabs().to_vec()))
        .collect();
    let r_of = |t: &Tab| {
        rects
            .iter()
            .find(|(_, _, tabs)| tabs.contains(t))
            .map(|(_, r, _)| *r)
            .unwrap()
    };
    let (rm, rp) = (r_of(&Tab::Messages), r_of(&Tab::Projects));
    assert!(
        rm.center().x < 300.0 && rp.center().x < 300.0,
        "both in the left column: {rm:?} {rp:?}"
    );
    assert!(
        rm.center().y > rp.center().y,
        "Messages below Projects: {rm:?} {rp:?}"
    );
}

#[test]
fn a_document_dropped_on_a_panel_still_snaps_back() {
    let mut h = harness();
    let from = tab_caption(&h, &Tab::Start);
    drag(&mut h, from, egui::pos2(110.0, 740.0));
    assert!(layout_ok(h.state().dock()));
    assert_ne!(
        leaf_of(h.state(), &Tab::Start),
        leaf_of(h.state(), &Tab::Projects)
    );
}

/// Document area on screen: the union of the main-surface leaves holding Start / documents.
fn doc_area(h: &Harness<'static, TracetiumApp>) -> egui::Rect {
    h.state()
        .dock()
        .iter_leaves()
        .filter(|(p, l)| p.surface.is_main() && l.tabs().iter().any(Tab::is_document_area))
        .map(|(_, l)| l.rect())
        .fold(egui::Rect::NOTHING, |a, b| a.union(b))
}

fn rect_of(h: &Harness<'static, TracetiumApp>, t: &Tab) -> egui::Rect {
    h.state()
        .dock()
        .iter_leaves()
        .find(|(_, l)| l.tabs().contains(t))
        .map(|(_, l)| l.rect())
        .unwrap_or_else(|| panic!("{t:?} not docked"))
}

/// The document area stays between the left (Projects) and the right (Properties / Messages) side columns.
fn assert_doc_area_central(h: &Harness<'static, TracetiumApp>, what: &str) {
    let d = doc_area(h);
    let (pr, pp) = (rect_of(h, &Tab::Projects), rect_of(h, &Tab::Properties));
    assert!(
        d.min.x >= pr.max.x - 2.0 && d.max.x <= pp.min.x + 2.0 && d.width() > 400.0,
        "{what}: document area {d:?} not between Projects {pr:?} and Properties {pp:?}: {:?}",
        h.state().dock()
    );
}

fn project() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-dockdrop-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn sheets(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .project
        .documents
        .iter()
        .filter(|d| d.path.ends_with(".SchDoc"))
        .map(|d| d.path.clone())
        .collect()
}

/// Owner regression on Nightly 5c88e54 (Windows): after dragging the Start tab / a document onto a panel, every
/// document opened later landed in that side panel. Every drop region of every panel: the document tab snaps back
/// and the sheets opened afterwards open in the central document area.
#[test]
fn start_dropped_on_any_panel_region_snaps_back_and_sheets_open_in_the_document_area() {
    let targets: Vec<(&str, Tab, egui::Vec2)> = vec![
        ("Properties centre", Tab::Properties, egui::vec2(0.5, 0.5)),
        ("Properties top", Tab::Properties, egui::vec2(0.5, 0.12)),
        ("Properties bottom", Tab::Properties, egui::vec2(0.5, 0.9)),
        ("Properties left", Tab::Properties, egui::vec2(0.08, 0.5)),
        ("Properties right", Tab::Properties, egui::vec2(0.92, 0.5)),
        ("Projects bottom", Tab::Projects, egui::vec2(0.5, 0.9)),
        ("Projects right", Tab::Projects, egui::vec2(0.92, 0.5)),
        ("Messages top", Tab::Messages, egui::vec2(0.5, 0.15)),
        ("Messages centre", Tab::Messages, egui::vec2(0.5, 0.5)),
    ];
    for (what, panel, f) in targets {
        let prj = project();
        let mut h = harness();
        h.state_mut().open_project(&prj).unwrap();
        h.run();
        let r = rect_of(&h, &panel);
        let to = r.min + r.size() * f;
        let from = tab_caption(&h, &Tab::Start);
        drag(&mut h, from, to);
        h.run();
        assert!(layout_ok(h.state().dock()), "{what}");
        assert_doc_area_central(&h, &format!("Start dropped on {what}"));
        for s in sheets(&h) {
            h.state_mut().open_document(&s);
            h.run();
            assert_eq!(
                leaf_of(h.state(), &Tab::Document(s.clone())),
                leaf_of(h.state(), &Tab::Start),
                "{what}: {s} opens next to Start"
            );
        }
        assert_doc_area_central(&h, &format!("{what}, sheets opened"));
        // now drag an open document (not Start) onto the same panel region: snaps back as well
        let doc = Tab::Document(sheets(&h)[0].clone());
        let (_, leaf) = h
            .state()
            .dock()
            .iter_leaves()
            .find(|(_, l)| l.tabs().contains(&doc))
            .unwrap();
        let idx = leaf.tabs().iter().position(|t| *t == doc).unwrap();
        // tab captions are about 90 px wide in this test font
        let from = leaf.rect().min + egui::vec2(28.0 + 95.0 * idx as f32, 10.0);
        let r = rect_of(&h, &panel);
        drag(&mut h, from, r.min + r.size() * f);
        h.run();
        assert!(layout_ok(h.state().dock()), "{what} (document)");
        assert_doc_area_central(&h, &format!("document dropped on {what}"));
        let second = sheets(&h)[1].clone();
        h.state_mut().open_document(&second);
        h.run();
        assert_doc_area_central(&h, &format!("{what}, document re-opened"));
    }
}

/// Documents may still be split inside the document area (drop on the right half of the document leaf).
#[test]
fn a_document_dropped_on_the_document_area_edge_splits_the_document_area() {
    let prj = project();
    let mut h = harness();
    h.state_mut().open_project(&prj).unwrap();
    h.run();
    for s in sheets(&h) {
        h.state_mut().open_document(&s);
        h.run();
    }
    let d = doc_area(&h);
    let from = tab_caption(&h, &Tab::Start);
    drag(&mut h, from, d.min + d.size() * egui::vec2(0.9, 0.5));
    h.run();
    let n = h
        .state()
        .dock()
        .iter_leaves()
        .filter(|(_, l)| l.tabs().iter().any(Tab::is_document_area))
        .count();
    assert_eq!(
        n,
        2,
        "split into two document leaves: {:?}",
        h.state().dock()
    );
    assert!(layout_ok(h.state().dock()));
    assert_doc_area_central(&h, "split");
}

/// Owner 2026-11-07: the bottom area is never used by default – first start, View › Reset Layout and every panel
/// re-opened from the View menu dock on the left / right side, never below the document area.
#[test]
fn panels_never_dock_below_the_document_area_by_default() {
    fn no_panel_below(h: &Harness<'static, TracetiumApp>, what: &str) {
        let d = doc_area(h);
        for (p, l) in h.state().dock().iter_leaves() {
            if !p.surface.is_main() || l.tabs().iter().any(Tab::is_document_area) {
                continue;
            }
            let r = l.rect();
            let below =
                r.center().x > d.min.x && r.center().x < d.max.x && r.min.y >= d.max.y - 2.0;
            assert!(
                !below,
                "{what}: {:?} below the documents {r:?} / {d:?}",
                l.tabs()
            );
        }
        assert_doc_area_central(h, what);
    }
    let mut h = harness();
    no_panel_below(&h, "first start");
    for (panel, label) in [
        (Tab::Messages, "Panels › Messages"),
        (Tab::Properties, "Panels › Properties"),
        (Tab::Projects, "Panels › Projects"),
    ] {
        for _ in 0..2 {
            h.get_by_label("View").click();
            h.run();
            h.get_by_label(label).click();
            h.run();
            h.run();
        }
        assert!(h.state().open_tabs().contains(&panel), "{label} re-opened");
        no_panel_below(&h, label);
    }
    // all three closed, then re-opened in another order
    for label in [
        "Panels › Messages",
        "Panels › Properties",
        "Panels › Projects",
    ] {
        h.get_by_label("View").click();
        h.run();
        h.get_by_label(label).click();
        h.run();
    }
    for label in [
        "Panels › Projects",
        "Panels › Messages",
        "Panels › Properties",
    ] {
        h.get_by_label("View").click();
        h.run();
        h.get_by_label(label).click();
        h.run();
        h.run();
    }
    no_panel_below(&h, "re-opened Projects, Messages, Properties");
    h.get_by_label("View").click();
    h.run();
    h.get_by_label("Reset Layout").click();
    h.run();
    h.run();
    no_panel_below(&h, "Reset Layout");
}

/// The user may still put a panel under the documents himself (drop on the lower edge of the document area).
#[test]
fn the_user_can_still_drag_a_panel_below_the_documents() {
    let mut h = harness();
    let from = tab_caption(&h, &Tab::Messages);
    let d = doc_area(&h);
    drag(&mut h, from, d.min + d.size() * egui::vec2(0.5, 0.93));
    h.run();
    assert!(layout_ok(h.state().dock()));
    let (rm, d) = (rect_of(&h, &Tab::Messages), doc_area(&h));
    assert!(
        rm.min.y >= d.max.y - 2.0 && rm.center().x > d.min.x && rm.center().x < d.max.x,
        "Messages below the documents: {rm:?} {d:?} {:?}",
        h.state().dock()
    );
}
