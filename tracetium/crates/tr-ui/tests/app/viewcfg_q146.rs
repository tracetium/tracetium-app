//! Q-146 (P-pcb-0040 left): View Configuration – layer colours (swatch / the current layer's colour typed), System
//! Colours, Object Visibility (show / hide and transparency per object kind; a hidden kind is not drawn and cannot be
//! clicked), saved configurations (built-in Standard 2D / Transparent 2D, Save As New, Save Changes, Delete) kept in
//! `view_configurations.json` across sessions.
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_render::viewcfg::{ObjClass, ObjLook, SysColor};
use tr_ui::viewcfg::{ViewConfigs, STANDARD, TRANSPARENT};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn dir(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "tr-ui-q146-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ))
}

fn harness_with(prj: &std::path::Path, app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut app = app;
    app.open_project(prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn screen(h: &Harness<'static, TracetiumApp>, p: Point) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    view.to_screen(p)
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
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
}

fn open_window(h: &mut Harness<'static, TracetiumApp>) {
    let pos = screen(h, Point::new(mil(1000.0), mil(1000.0)));
    h.hover_at(pos);
    h.run();
    h.key_press(egui::Key::L);
    h.run();
    // Q-232 ph1: a dock tab beside Properties
    h.get_by_label("View Configuration tab");
}

/// Q-232 ph1: the docked tab is shorter than the old window – the row is scrolled into view first, as a user does
fn reveal(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).scroll_to_me();
    h.run();
}

fn stats(h: &Harness<'static, TracetiumApp>) -> tr_render::PaintStats {
    h.state().last_paint[DOC]
}

fn free_track_mid(h: &Harness<'static, TracetiumApp>) -> (tr_model::ObjectId, Point) {
    let lb = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap();
    let t = lb
        .board()
        .tracks()
        .iter()
        .find(|t| t.component.is_none())
        .expect("a free track")
        .clone();
    (
        t.id.into(),
        Point::new((t.start.x + t.end.x) / 2, (t.start.y + t.end.y) / 2),
    )
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
}

#[test]
fn object_visibility_hides_and_fades_object_kinds_and_a_hidden_kind_is_not_clicked() {
    let prj = tr_io_refeda::sample::write_sample_project(&dir("objects")).unwrap();
    let mut h = harness_with(&prj, TracetiumApp::new());
    h.run();
    assert_eq!(stats(&h).hidden_kinds, 0);
    assert_eq!(stats(&h).see_through, 0);
    open_window(&mut h);
    h.get_by_label("Object Visibility").click();
    h.run();
    h.get_by_label("All Objects");
    // the Selection Filter in Properties has a "Polygons" box too – the window's row is the last one
    let boxes: Vec<_> = h
        .query_all_by_role_and_label(Role::CheckBox, "Polygons")
        .collect();
    boxes.last().expect("Polygons row").scroll_to_me();
    h.run();
    let boxes: Vec<_> = h
        .query_all_by_role_and_label(Role::CheckBox, "Polygons")
        .collect();
    boxes.last().expect("Polygons row").click();
    h.run();
    h.run();
    assert!(h.state().view_cfgs.current.look(ObjClass::Polygons).hidden);
    assert!(
        stats(&h).hidden_kinds >= 1,
        "the pour is left out: {:?}",
        stats(&h)
    );
    // All Objects shows every kind again
    reveal(&mut h, "All Objects");
    h.get_by_label("All Objects").click();
    h.run();
    h.run();
    assert!(!h.state().view_cfgs.current.look(ObjClass::Polygons).hidden);
    assert_eq!(stats(&h).hidden_kinds, 0);
    // typed 70 % for Polygons (the field right of the row's box)
    h.state_mut().view_cfgs.current.set_look(
        ObjClass::Polygons,
        ObjLook {
            draft: false,
            hidden: false,
            transparency: 70,
        },
    );
    h.run();
    h.run();
    assert!(stats(&h).see_through >= 1, "the pour is drawn faded");
    h.get_by_label("70 %");
    // the panel stays docked beside the board (Q-232 ph1): a hidden track is not selected by a click, a shown one is
    let (id, mid) = free_track_mid(&h);
    h.state_mut().view_cfgs.current.set_look(
        ObjClass::Tracks,
        ObjLook {
            draft: false,
            hidden: true,
            transparency: 0,
        },
    );
    h.run();
    let pos = screen(&h, mid);
    click(&mut h, pos);
    assert!(
        !selection(&h).contains(&id),
        "a hidden track is not clicked"
    );
    h.state_mut()
        .view_cfgs
        .current
        .set_look(ObjClass::Tracks, ObjLook::default());
    h.run();
    click(&mut h, pos);
    assert_eq!(selection(&h), vec![id], "the shown track is clicked");
}

#[test]
fn layer_and_system_colours_are_edited_in_the_window() {
    let prj = tr_io_refeda::sample::write_sample_project(&dir("colours")).unwrap();
    let mut h = harness_with(&prj, TracetiumApp::new());
    h.get_by_label("Bottom Layer").click();
    h.run();
    open_window(&mut h);
    // Q-234: colours are picked with the swatches (one per layer, a pair of layers in one row); typing a colour is in
    // the closed section Colours by Value
    assert!(
        h.query_by_label("Current Layer Colour").is_none(),
        "the section starts closed"
    );
    h.get_by_label("Colours by Value (#RRGGBB)").click();
    h.run();
    // the current layer's colour typed: #00FF00, Enter
    let field = h
        .query_all_by_role(Role::TextInput)
        .nth(1)
        .expect("the current layer colour field");
    field.click();
    h.run();
    h.query_all_by_role(Role::TextInput)
        .nth(1)
        .unwrap()
        .type_text("#00ff00");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert_eq!(
        h.state().view_cfgs.current.layer_colors.get("Bottom Layer"),
        Some(&[0, 255, 0]),
        "{:?}",
        h.state().view_cfgs.current
    );
    h.get_by_label("#00FF00");
    assert!(stats(&h).recoloured >= 1, "the bottom layer is drawn green");
    assert!(h.state().view_cfgs.modified());
    // Default takes the colour back
    h.get_by_role_and_label(Role::Button, "Default").click();
    h.run();
    h.run();
    assert!(h.state().view_cfgs.current.layer_colors.is_empty());
    assert_eq!(stats(&h).recoloured, 0);
    // System Colours lists the items with Default
    h.get_by_label("System Colours").click();
    h.run();
    for s in SysColor::ALL {
        h.get_by_label(s.name());
    }
    h.state_mut()
        .view_cfgs
        .current
        .system_colors
        .insert(SysColor::Background, [1, 2, 3]);
    h.run();
    h.run();
    h.get_by_label("#010203");
    assert_eq!(
        tr_render::board::board_background(),
        egui::Color32::from_rgb(1, 2, 3)
    );
}

#[test]
fn configurations_are_chosen_created_saved_deleted_and_kept_across_sessions() {
    let cfg = dir("cfg");
    let _ = std::fs::remove_dir_all(&cfg);
    let prj = tr_io_refeda::sample::write_sample_project(&dir("configs")).unwrap();
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    assert!(!app.restore_view_cfgs(), "no file yet");
    let mut h = harness_with(&prj, app);
    open_window(&mut h);
    // Standard 2D → Transparent 2D: the pours are drawn 70 % see-through
    h.get_by_label(STANDARD);
    h.get_by_label(TRANSPARENT).click();
    h.run();
    h.run();
    assert_eq!(h.state().view_cfgs.active, TRANSPARENT);
    assert_eq!(
        h.state()
            .view_cfgs
            .current
            .look(ObjClass::Polygons)
            .transparency,
        70
    );
    assert!(stats(&h).see_through >= 1);
    // a built-in configuration is not saved over / deleted
    assert!(h
        .get_by_label("Save Changes")
        .accesskit_node()
        .is_disabled());
    assert!(h
        .get_by_label("Delete Configuration")
        .accesskit_node()
        .is_disabled());
    // hide the vias, Save As New… → Create: "My Configuration 1"
    h.state_mut().view_cfgs.current.set_look(
        ObjClass::Vias,
        ObjLook {
            draft: false,
            hidden: true,
            transparency: 0,
        },
    );
    h.run();
    h.get_by_label("modified – not saved");
    reveal(&mut h, "Save As New…");
    h.get_by_label("Save As New…").click();
    h.run();
    h.get_by_label("New configuration name");
    reveal(&mut h, "Create");
    h.get_by_label("Create").click();
    h.run();
    h.run();
    assert_eq!(h.state().view_cfgs.active, "My Configuration 1");
    assert!(!h.state().view_cfgs.modified());
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("\"My Configuration 1\" created")));
    // the file is written; a new session starts with the same look
    let back = ViewConfigs::load(&cfg).expect("view_configurations.json");
    assert_eq!(back.active, "My Configuration 1");
    assert!(back.current.look(ObjClass::Vias).hidden);
    let mut app2 = TracetiumApp::new();
    app2.config_dir = Some(cfg.clone());
    assert!(app2.restore_view_cfgs());
    assert_eq!(app2.view_cfgs, back);
    // Save Changes after a change, then Delete → Standard 2D
    h.state_mut()
        .view_cfgs
        .current
        .set_look(ObjClass::Vias, ObjLook::default());
    h.run();
    reveal(&mut h, "Save Changes");
    h.get_by_label("Save Changes").click();
    h.run();
    assert!(
        !h.state().view_cfgs.user["My Configuration 1"]
            .look(ObjClass::Vias)
            .hidden
    );
    reveal(&mut h, "Delete Configuration");
    h.get_by_label("Delete Configuration").click();
    h.run();
    h.run();
    assert_eq!(h.state().view_cfgs.active, STANDARD);
    assert!(h.state().view_cfgs.user.is_empty());
    assert_eq!(ViewConfigs::load(&cfg).unwrap().active, STANDARD);
    let _ = std::fs::remove_dir_all(&cfg);
}

/// Q-234 (owner click-through 2026-11-21 §17): the layer list is grouped (Signal Layers, Component Layer Pairs, …) and
/// the top and bottom layer of a pair share one row, each with its own colour swatch and check box.
#[test]
fn layers_are_grouped_and_a_pair_shares_one_row() {
    let prj = tr_io_refeda::sample::write_sample_project(&dir("groups")).unwrap();
    let mut h = harness_with(&prj, TracetiumApp::new());
    // the sample board carries only the top overlay: empty meshes on both overlays make the pair present
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
        for side in [tr_model::layer::Side::Top, tr_model::layer::Side::Bottom] {
            lb.scene.layers.push(tr_render::board::LayerMesh {
                layer: tr_model::layer::Layer::Overlay(side),
                color: egui::Color32::WHITE,
                kind: Some(ObjClass::Tracks),
                pos: Vec::new(),
                idx: Vec::new(),
            });
        }
    }
    h.run();
    open_window(&mut h);
    let y = |h: &Harness<'static, TracetiumApp>, label: &str| -> Option<f32> {
        h.query_all_by_role_and_label(Role::CheckBox, label)
            .next()
            .map(|n| n.rect().center().y)
    };
    let sig = h.get_by_label("Signal Layers").rect().center().y;
    let top = y(&h, "Top Layer").expect("Top Layer row");
    assert!(
        sig < top,
        "the Signal Layers heading is above the Top Layer row"
    );
    let pairs_head = h.get_by_label("Component Layer Pairs").rect().center().y;
    let mut pairs = 0;
    for kind in ["Overlay", "Paste", "Solder"] {
        let (t, b) = (
            y(&h, &format!("Top {kind}")),
            y(&h, &format!("Bottom {kind}")),
        );
        if let (Some(t), Some(b)) = (t, b) {
            assert!(
                (t - b).abs() < 2.0,
                "Top / Bottom {kind} share one row: {t} vs {b}"
            );
            assert!(t > pairs_head, "{kind} is under Component Layer Pairs");
            pairs += 1;
        }
    }
    assert!(pairs >= 1, "the board has the top / bottom overlay pair");
    // a colour set for one layer of the pair: its value and Default on the line below, the pair stays on one row
    h.state_mut()
        .view_cfgs
        .current
        .layer_colors
        .insert("Bottom Overlay".to_string(), [1, 2, 3]);
    h.run();
    h.run();
    h.get_by_label("#010203");
    let (t, b) = (
        y(&h, "Top Overlay").unwrap(),
        y(&h, "Bottom Overlay").unwrap(),
    );
    assert!((t - b).abs() < 2.0, "still one row: {t} vs {b}");
    let def = h.get_by_role_and_label(Role::Button, "Default");
    assert!(
        def.rect().center().y > b,
        "Default is on the line below the pair"
    );
    def.click();
    h.run();
    h.run();
    assert!(h.state().view_cfgs.current.layer_colors.is_empty());
    // the colour of a layer is picked with its swatch: the #RRGGBB fields are closed away
    assert!(h.query_by_label("Current Layer Colour").is_none());
    h.get_by_label("Colours by Value (#RRGGBB)");
}

/// Q-234 (owner click-through 2026-11-21 §17): the colour of a layer is picked with its swatch – the swatch left of the
/// layer's check box opens the colour picker, its R / G / B fields set the colour (shown under the row), a second click
/// on the swatch closes the picker.
#[test]
fn a_layer_colour_is_picked_with_its_swatch() {
    let prj = tr_io_refeda::sample::write_sample_project(&dir("swatch")).unwrap();
    let mut h = harness_with(&prj, TracetiumApp::new());
    h.run();
    open_window(&mut h);
    let check = h.get_by_role_and_label(Role::CheckBox, "Top Layer").rect();
    // the swatch: the colour well on the same line, the nearest one left of the check box
    let click_swatch = |h: &Harness<'static, TracetiumApp>| {
        h.query_all_by_role(Role::ColorWell)
            .filter(|n| {
                let r = n.rect();
                r.right() <= check.left() + 1.0
                    && (r.center().y - check.center().y).abs() < check.height()
            })
            .max_by(|a, b| a.rect().right().total_cmp(&b.rect().right()))
            .expect("a swatch left of the Top Layer check box")
            .click();
    };
    assert_eq!(
        h.query_all_by_role(Role::SpinButton).count(),
        0,
        "no colour picker open yet"
    );
    click_swatch(&h);
    h.run();
    let mut spins: Vec<_> = h
        .query_all_by_role(Role::SpinButton)
        .map(|n| (n.accesskit_node().locate(), n.rect().center().x))
        .collect();
    assert!(
        spins.len() >= 3,
        "the picker shows R, G, B: {}",
        spins.len()
    );
    spins.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (((id, tree), _), v) in spins.iter().zip([0u8, 255, 255]) {
        h.event(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::SetValue,
                target_tree: *tree,
                target_node: *id,
                data: Some(egui::accesskit::ActionData::NumericValue(f64::from(v))),
            },
        ));
    }
    h.run();
    h.run();
    assert!(
        h.state()
            .view_cfgs
            .current
            .layer_colors
            .values()
            .any(|c| *c == [0, 255, 255]),
        "the picked colour is the layer's: {:?}",
        h.state().view_cfgs.current.layer_colors
    );
    h.get_by_label("#00FFFF");
    click_swatch(&h);
    h.run();
    assert_eq!(
        h.query_all_by_role(Role::SpinButton).count(),
        0,
        "the swatch again closes the picker"
    );
}

/// QUEUE Q-437: 3D bodies in the 2D view follow Object Visibility › 3D Bodies (off = not drawn) and its Draft box
/// (outline without the hatch).
#[test]
fn object_visibility_hides_3d_bodies_and_drafts_them() {
    use tr_model::{BodyModel, Contour, Layer, Rect};
    let prj = tr_io_refeda::sample::write_sample_project(&dir("bodies")).unwrap();
    let mut h = harness_with(&prj, TracetiumApp::new());
    assert_eq!(stats(&h).bodies, 0, "the sample has no body");
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
        let mut b = tr_model::BoardBuilder::from_board(lb.board().clone());
        let id = b.add_body(
            None,
            Layer::Mechanical(1),
            tr_model::layer::Side::Top,
            BodyModel::Extruded,
            Point::ORIGIN,
            [0.0; 3],
            0,
        );
        let (lo, hi) = (Point::mm(10.0, 10.0), Point::mm(20.0, 15.0));
        b.body_mut(id).unwrap().outline = Contour::rect(Rect::new(lo, hi));
        lb.scene = tr_render::board::build_scene(&b.build());
    }
    h.run();
    let drawn = |h: &Harness<'static, TracetiumApp>| (stats(h).bodies, stats(h).hatched_bodies);
    assert_eq!(drawn(&h), (1, 1));
    open_window(&mut h);
    h.get_by_label("Object Visibility").click();
    h.run();
    for (what, want) in [
        ("3D Bodies", (0, 0)),
        ("3D Bodies", (1, 1)),
        ("3D Bodies: Draft", (1, 0)),
        ("3D Bodies: Draft", (1, 1)),
    ] {
        reveal(&mut h, what);
        h.get_by_label(what).click();
        h.run();
        h.run();
        assert_eq!(drawn(&h), want, "after a click on {what}");
    }
}
