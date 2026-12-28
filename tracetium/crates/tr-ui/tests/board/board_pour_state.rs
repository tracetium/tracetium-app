//! QUEUE Q-043 (spec §4.1 / §4.2, acceptance 2): the rest of a polygon pour's Properties and commands – Auto Naming,
//! Fill Mode (Solid / Hatched / None) with its lattice fields, Locked, Ignore On-Line DRC Violations, Shelve /
//! Restore, Assign Net… (click copper), Tools › Polygon Pours › Repour Violating / Shelve / Restore, the board's
//! right-click › Polygon Actions, and a pour turned while it is moved (one undo step with its repour). What the board
//! file cannot hold yet is refused at Save with a sentence; hatched / outline-only
//! pours are saved as their tracks (Q-121 part 2, N-051).
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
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

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-pour-state-{tag}-{}-{:?}",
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

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .scroll_to_me();
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"))
        .scroll_to_me();
    h.run();
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"));
    let at = combo.rect().center();
    combo.click();
    h.run();
    h.query_all(by().label(item))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("item {item:?}"))
        .click();
    // a change of the form's rows takes the grid a few frames to lay out again; it must settle
    let _ = h.try_run();
    h.run();
    h.run();
}

fn press(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    // the Properties form of a pour is taller than the panel: bring the control into view first
    h.query_all(by().label(label))
        .next()
        .unwrap_or_else(|| panic!("a control labelled {label:?}"))
        .scroll_to_me();
    h.run();
    h.query_all(by().label(label))
        .next()
        .unwrap_or_else(|| panic!("a control labelled {label:?}"))
        .click();
    h.run();
    h.run();
}

fn area(q: &tr_model::Polygon) -> f64 {
    let ring = |c: &tr_model::Contour| c.signed_area().abs();
    q.fill
        .iter()
        .flatten()
        .map(|s| ring(&s.outer) - s.holes.iter().map(ring).sum::<f64>())
        .sum()
}

fn save(h: &mut Harness<'static, TracetiumApp>) -> bool {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    !h.state().project.as_ref().unwrap().is_dirty(DOC)
}

fn messages(h: &Harness<'static, TracetiumApp>) -> String {
    h.state().messages.join("\n")
}

#[test]
fn auto_naming_fill_modes_state_ticks_and_save() {
    let (mut h, dir) = harness("modes");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let id = placed(&mut h, &view);
    let p0 = poly(&h, id);
    let b0 = board(&h);
    let net_name = b0.net_name(p0.net).expect("the pad's net").to_string();
    assert!(p0.auto_name, "a new pour is named automatically");
    assert!(
        p0.name.starts_with(&format!("{net_name}_L01_P")),
        "{}",
        p0.name
    );
    assert!(
        !h.query_all(by().role(Role::TextInput))
            .any(|n| n.value().as_deref() == Some(p0.name.as_str())),
        "with Auto Naming the name is not a text field"
    );

    // Auto Naming: the name follows the net – one undo step with the net change
    let d0 = depth(&mut h);
    pick(&mut h, &net_name, "No Net");
    let q = poly(&h, id);
    assert_eq!(q.net, None);
    assert!(q.name.starts_with("NONET_L01_P"), "{}", q.name);
    assert_eq!(depth(&mut h), d0 + 1);
    undo(&mut h, &view);
    assert_eq!(poly(&h, id).name, p0.name);

    // Fill Mode → Hatched: a lattice – less copper than solid, with openings
    let solid = area(&p0);
    pick(&mut h, "Solid", "Hatched");
    let q = poly(&h, id);
    assert!(matches!(
        q.settings.fill,
        tr_model::PourFill::Hatched {
            hatch_45: false,
            ..
        }
    ));
    assert_eq!(label(&mut h), "Change Polygon Fill Mode");
    let hatched = area(&q);
    assert!(
        hatched > 0.0 && hatched < solid * 0.95,
        "hatched {hatched} of solid {solid}"
    );
    assert!(q.fill.iter().flatten().any(|s| !s.holes.is_empty()));
    // Track Width / Grid Size typed, Hatch Mode picked: each one step, poured again
    retype(&mut h, "0.2032mm", "10mil");
    retype(&mut h, "0.508mm", "40mil");
    pick(&mut h, "90 Degree", "45 Degree");
    let q = poly(&h, id);
    assert_eq!(
        q.settings.fill,
        tr_model::PourFill::Hatched {
            track_width: mil(10.0),
            grid: mil(40.0),
            hatch_45: true,
            lines: tr_model::HatchLines::Both,
        }
    );
    assert_eq!(label(&mut h), "Change Polygon Hatch Mode");
    assert_ne!(area(&q), hatched);
    // a grid not larger than the track is not a lattice: the grid is kept above the track width
    retype(&mut h, "1.016mm", "5mil");
    assert!(matches!(
        poly(&h, id).settings.fill,
        tr_model::PourFill::Hatched { track_width, grid, .. } if grid > track_width
    ));

    // Fill Mode → None: only the band along the outline
    pick(&mut h, "Hatched", "None (outline only)");
    let q = poly(&h, id);
    assert_eq!(q.settings.fill, tr_model::PourFill::None);
    assert_eq!(q.settings.outline_width, mil(10.0));
    let band = area(&q);
    assert!(
        band > 0.0 && band < solid * 0.25,
        "band {band} of solid {solid}"
    );

    // (Q-121: saving an outline-only pour – `hatch_mode_horizontal_and_vertical`)

    // back to Solid: the copper of the first pour again
    pick(&mut h, "None (outline only)", "Solid");
    assert!((area(&poly(&h, id)) - solid).abs() < solid * 1e-6);

    // Locked / Ignore On-Line DRC Violations: ticks, one step each, no repour needed
    press(&mut h, "Locked");
    assert!(poly(&h, id).flags.locked);
    assert_eq!(label(&mut h), "Change Polygon Locked");
    press(&mut h, "Ignore On-Line DRC Violations");
    assert!(poly(&h, id).ignore_violations);
    assert_eq!(label(&mut h), "Change Polygon Ignore Violations");

    // Q-099: Obey Rules on a NEW pour is written with its record (NECKWIDTHFROMRULE=TRUE after the neck width)
    press(&mut h, "Obey Rules");
    assert!(poly(&h, id).settings.neck_from_rule && poly(&h, id).settings.min_neck > 0);

    // saved and read back: Auto Naming, Locked, Ignore Violations, Obey Rules
    let model = board(&h);
    assert!(save(&mut h), "{}", messages(&h));
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let m = model.polygon(id).unwrap();
    let b = back
        .polygons()
        .iter()
        .find(|x| x.name == m.name)
        .expect("the pour is in the file");
    assert_eq!(
        (
            b.auto_name,
            b.flags.locked,
            b.ignore_violations,
            &b.settings,
            &b.fill
        ),
        (true, true, true, &m.settings, &m.fill)
    );
}

/// Q-099: Hatch Mode Horizontal / Vertical – parallel tracks of one direction (with the border along the outline
/// box). Q-121 part 2: File › Save writes it as its tracks carrying the polygon index (border tracks flagged), the
/// reopened document has those tracks as the pour's copper, and a repour replaces them; an outline-only pour is saved
/// as its border tracks.
#[test]
fn hatch_mode_horizontal_and_vertical() {
    let (mut h, dir) = harness("hatchlines");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let id = placed(&mut h, &view);
    let solid = area(&poly(&h, id));
    // every piece of copper stays, connected to the pad or not (a pad in a corner is easily missed by the tracks)
    press(&mut h, "Remove Dead Copper");
    pick(&mut h, "Solid", "Hatched");
    retype(&mut h, "0.2032mm", "10mil");
    retype(&mut h, "0.508mm", "40mil");
    let hatched = area(&poly(&h, id));
    // Hatch Mode Horizontal / Vertical (Q-099): parallel tracks of one direction – the openings are strips
    // scans across the pour, away from its corners: (copper / open changes along the vertical line x = 550 mil,
    // the same along the horizontal line y = 540 mil); the lattice starts at the outline box, 10 mil tracks every 40
    let scans = |q: &tr_model::Polygon| -> (usize, usize) {
        let copper = |pt: Point| {
            q.fill.iter().flatten().any(|s| {
                tr_ui::pour_edit::inside(&s.outer, pt)
                    && !s
                        .holes
                        .iter()
                        .any(|hole| tr_ui::pour_edit::inside(hole, pt))
            })
        };
        let changes = |pts: Vec<Point>| {
            pts.windows(2)
                .filter(|w| copper(w[0]) != copper(w[1]))
                .count()
        };
        (
            changes((0..=60).map(|k| p(550.0, 380.0 + 4.0 * k as f64)).collect()),
            changes((0..=60).map(|k| p(380.0 + 4.0 * k as f64, 540.0)).collect()),
        )
    };
    let d1 = depth(&mut h);
    pick(&mut h, "90 Degree", "Horizontal");
    let qh = poly(&h, id);
    assert_eq!(
        qh.settings.fill.hatch_mode(),
        Some(tr_model::HatchMode::Horizontal)
    );
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d1 + 1, "Change Polygon Hatch Mode".to_string())
    );
    let (down, across) = scans(&qh);
    assert!(
        down >= 8 && across == 0,
        "horizontal tracks: {down} changes down, {across} across"
    );
    let a_h = area(&qh);
    assert!(
        a_h > 0.0 && a_h < solid * 0.95 && a_h != hatched,
        "horizontal {a_h} of {solid}"
    );
    pick(&mut h, "Horizontal", "Vertical");
    let qv = poly(&h, id);
    assert_eq!(
        qv.settings.fill.hatch_mode(),
        Some(tr_model::HatchMode::Vertical)
    );
    let (down, across) = scans(&qv);
    assert!(
        across >= 8 && down == 0,
        "vertical tracks: {down} changes down, {across} across"
    );
    // Q-121 part 2: saved as tracks of the pour – HATCHSTYLE=Vertical, no area, border tracks flagged
    let name = qv.name.clone();
    assert!(save(&mut h), "{}", messages(&h));
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let b = back
        .polygons()
        .iter()
        .find(|x| x.name == name)
        .expect("the pour is in the file");
    assert_eq!(b.settings.fill, qv.settings.fill);
    assert!(b.fill.is_none(), "a hatched pour has no area in the file");
    let linked: Vec<_> = back
        .tracks()
        .iter()
        .filter(|t| t.pour == Some(b.id))
        .collect();
    assert!(linked.len() >= 8, "{} tracks of the pour", linked.len());
    assert!(linked
        .iter()
        .all(|t| t.flags.polygon_fill && t.layer == b.layer && t.net == b.net));
    let border = linked.iter().filter(|t| t.flags.pour_outline).count();
    assert!(
        border >= 1 && border < linked.len(),
        "{border} border of {}",
        linked.len()
    );
    // the document is the saved file now: the pour's copper = those tracks; Repour All puts areas in their place
    let doc = board(&h);
    let id2 = doc.polygons().iter().find(|x| x.name == name).unwrap().id;
    assert_eq!(
        doc.tracks().iter().filter(|t| t.pour == Some(id2)).count(),
        linked.len()
    );
    h.state_mut().repour_all(DOC);
    h.run();
    let doc = board(&h);
    assert_eq!(
        doc.tracks().iter().filter(|t| t.pour == Some(id2)).count(),
        0
    );
    assert!(area(doc.polygon(id2).unwrap()) > 0.0);
    // saved again: the tracks are written anew (same count, the old ones gone)
    assert!(save(&mut h), "{}", messages(&h));
    let (back2, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let b2 = back2.polygons().iter().find(|x| x.name == name).unwrap();
    assert_eq!(
        back2
            .tracks()
            .iter()
            .filter(|t| t.pour == Some(b2.id))
            .count(),
        linked.len()
    );
    assert_eq!(back2.tracks().len(), back.tracks().len());

    // Fill Mode None (outline only): saved as border tracks only
    let doc = board(&h);
    let id3 = doc.polygons().iter().find(|x| x.name == name).unwrap().id;
    // (selected directly: a click may land on one of the pour's tracks of the reopened file)
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), vec![id3.into()]);
    h.run();
    pick(&mut h, "Hatched", "None (outline only)");
    assert_eq!(poly(&h, id3).settings.fill, tr_model::PourFill::None);
    assert!(save(&mut h), "{}", messages(&h));
    let (back3, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let b3 = back3.polygons().iter().find(|x| x.name == name).unwrap();
    assert_eq!(b3.settings.fill, tr_model::PourFill::None);
    let band: Vec<_> = back3
        .tracks()
        .iter()
        .filter(|t| t.pour == Some(b3.id))
        .collect();
    assert!(
        !band.is_empty() && band.iter().all(|t| t.flags.pour_outline),
        "{band:?}"
    );
}

/// The flags of a pour that is IN the file are patched into its record (LOCKED, IGNOREVIOLATIONS, AUTONAME).
#[test]
fn file_pour_state_flags_are_saved() {
    let (mut h, dir) = harness("flags");
    let g = board(&h)
        .polygons()
        .iter()
        .next()
        .expect("sample pour")
        .clone();
    assert!(!g.auto_name && !g.flags.locked && !g.ignore_violations && !g.shelved);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), vec![g.id.into()]);
    h.run();
    press(&mut h, "Locked");
    press(&mut h, "Ignore On-Line DRC Violations");
    press(&mut h, "Auto Naming");
    let q = poly(&h, g.id);
    assert!(q.auto_name && q.flags.locked && q.ignore_violations);
    assert_ne!(q.name, g.name, "Auto Naming renames the pour by the scheme");
    assert!(save(&mut h), "{}", messages(&h));
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let b = back.polygons().iter().next().unwrap();
    assert_eq!(
        (
            b.auto_name,
            b.flags.locked,
            b.ignore_violations,
            &b.name,
            &b.fill
        ),
        (true, true, true, &q.name, &q.fill)
    );
    // Auto Naming off again: the key leaves the record
    press(&mut h, "Auto Naming");
    assert!(save(&mut h), "{}", messages(&h));
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert!(!back.polygons().iter().next().unwrap().auto_name);
}

/// Q-099: Pour Over Same Net has three states (the third is not written), Remove Necks › Obey Rules takes the Min
/// Width of the Width rule and is saved as `NECKWIDTHFROMRULE=TRUE` (key gone when off).
#[test]
fn pour_over_three_states_and_obey_rules_saved() {
    let (mut h, dir) = harness("q099");
    let g = board(&h)
        .polygons()
        .iter()
        .next()
        .expect("sample pour")
        .clone();
    assert!(!g.settings.neck_from_rule && !g.settings.clear_same_net_pours);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), vec![g.id.into()]);
    h.run();
    let d0 = depth(&mut h);
    let shown = g.settings.pour_over().label();
    pick(&mut h, shown, "Don't Pour Over Same Net Objects");
    let q = poly(&h, g.id);
    assert_eq!(q.settings.pour_over(), tr_model::PourOver::Nothing);
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Change Pour Over".to_string())
    );
    // Q-121: the third state is saved (POUROVER=FALSE, POUROVERSTYLE=0 as measured in RefEDA, N-051) and read back
    assert!(save(&mut h), "{}", messages(&h));
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        back.polygons().iter().next().unwrap().settings.pour_over(),
        tr_model::PourOver::Nothing
    );
    // the saved board is the document now: select its pour again
    let g = board(&h).polygons().iter().next().unwrap().clone();
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), vec![g.id.into()]);
    h.run();
    pick(
        &mut h,
        "Don't Pour Over Same Net Objects",
        "Pour Over Same Net Polygons Only",
    );
    assert_eq!(
        poly(&h, g.id).settings.pour_over(),
        tr_model::PourOver::SameNetPolygonsOnly
    );
    pick(
        &mut h,
        "Pour Over Same Net Polygons Only",
        "Pour Over All Same Net Objects",
    );
    assert_eq!(
        poly(&h, g.id).settings.pour_over(),
        tr_model::PourOver::AllSameNetObjects
    );

    // Obey Rules: the neck width is the rule's Min Width; the typed field gives way to the rule's value
    let rule = tr_geom::model::width_rule_min(&board(&h), &poly(&h, g.id));
    let d1 = depth(&mut h);
    press(&mut h, "Obey Rules");
    let q = poly(&h, g.id);
    assert!(q.settings.neck_from_rule);
    assert!(q.settings.min_neck > 0);
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d1 + 1, "Change Remove Necks".to_string())
    );
    if let Some(w) = rule.filter(|w| *w > 0) {
        assert_eq!(
            q.settings.min_neck,
            tr_model::units::from_refeda(tr_model::units::to_refeda(w))
        );
        assert_eq!(tr_geom::model::neck_width(&board(&h), &q), w);
    }
    assert!(
        h.query_all(by().label_contains("Width rule)"))
            .next()
            .is_some(),
        "the row shows where the width comes from"
    );
    assert!(save(&mut h), "{}", messages(&h));
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let b = back.polygons().iter().next().unwrap();
    assert!(b.settings.neck_from_rule);
    assert_eq!(b.settings.min_neck, q.settings.min_neck);
    assert_eq!(b.settings.pour_over(), q.settings.pour_over());
    // off again: the key leaves the record, the typed width stays
    let again = board(&h).polygons().iter().next().unwrap().id;
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), vec![again.into()]);
    h.run();
    press(&mut h, "Obey Rules");
    assert!(!poly(&h, again).settings.neck_from_rule);
    assert!(save(&mut h), "{}", messages(&h));
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let b = back.polygons().iter().next().unwrap();
    assert!(!b.settings.neck_from_rule);
    assert_eq!(b.settings.min_neck, q.settings.min_neck);
}

#[test]
fn shelve_restore_assign_net_and_commands() {
    let (mut h, _dir) = harness("shelve");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let id = placed(&mut h, &view);
    let p0 = poly(&h, id);
    assert!(p0.fill.is_some());

    // Shelve (Properties): no copper, one undo step; Repour All leaves a shelved pour alone
    press(&mut h, "Shelve");
    let q = poly(&h, id);
    assert!(q.shelved && q.fill.is_none());
    assert_eq!(label(&mut h), "Shelve Polygon");
    h.state_mut().repour_all(DOC);
    h.run();
    assert!(poly(&h, id).fill.is_none(), "a shelved pour is not poured");
    // a shelved pour with a net (this one took the net of the pad P1) is saved: Q-440
    assert!(q.net.is_some());
    assert!(save(&mut h), "{}", messages(&h));
    // Save reads the board anew: the pour has another id
    let saved = board(&h);
    let id = saved.polygons().iter().find(|x| x.name == q.name);
    let id = id.expect("the saved pour").id;
    let q = poly(&h, id);
    assert!(q.shelved && q.fill.is_none() && q.net.is_some());
    // Restore: poured again
    select(&mut h, &view, id);
    press(&mut h, "Restore");
    let q = poly(&h, id);
    assert!(!q.shelved);
    assert_eq!(q.fill, p0.fill);
    assert_eq!(label(&mut h), "Restore Polygon");

    // Tools › Polygon Pours: Repour Violating says why it cannot run before any rule check
    use tr_ui::pour_edit::PourCmd;
    let why = h
        .state()
        .pour_cmd_refused(DOC, PourCmd::RepourViolating)
        .expect("no rule check has run");
    assert!(why.contains("No rule check"), "{why}");
    assert!(h.state().pour_cmd_refused(DOC, PourCmd::Shelve).is_none());
    assert!(h.state().pour_cmd_refused(DOC, PourCmd::Restore).is_some());

    // right-click › Polygon Actions › Shelve Selected, then Restore Shelved from the Tools menu
    let at = view.to_screen(p(300.0, 650.0));
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.get_by_label("Polygon Actions ⏵").click();
    h.run();
    h.get_by_label("Shelve Selected").click();
    h.run();
    h.run();
    assert!(poly(&h, id).shelved, "{}", messages(&h));
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Polygon Pours ⏵").click();
    h.run();
    h.get_by_label("Restore Shelved").click();
    h.run();
    h.run();
    let q = poly(&h, id);
    assert!(!q.shelved && q.fill.is_some());

    // Assign Net…: the next click on copper gives the pour its net
    let b = board(&h);
    let other = b
        .pads()
        .iter()
        .find(|pd| pd.net.is_some() && pd.net != q.net)
        .expect("a pad of another net");
    select(&mut h, &view, id);
    press(&mut h, "Assign Net…");
    assert!(h.state().pour_net_pick.is_some());
    // a click on bare board keeps waiting
    click(&mut h, view.to_screen(p(1300.0, 1000.0)));
    assert!(h.state().pour_net_pick.is_some());
    click(&mut h, view.to_screen(other.position));
    assert!(h.state().pour_net_pick.is_none(), "{}", messages(&h));
    assert_eq!(poly(&h, id).net, other.net);
    assert_eq!(label(&mut h), "Change Polygon Net");
    let sel = h.state().project.as_ref().unwrap().board_selection[DOC].clone();
    assert_eq!(
        sel,
        vec![id.into()],
        "the pick click does not change the selection"
    );
}

/// A pour dragged by its body and turned on the way (Space) is ONE undo step that also holds the repour.
#[test]
fn pour_moved_and_turned_is_one_step_with_repour() {
    let (mut h, _dir) = harness("move");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let id = placed(&mut h, &view);
    // the turned pour leaves the pad of its net: keep the copper that touches no pad
    press(&mut h, "Remove Dead Copper");
    let p0 = poly(&h, id);
    let d0 = depth(&mut h);
    let (a, b) = (
        view.to_screen(p(480.0, 520.0)),
        view.to_screen(p(580.0, 520.0)),
    );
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
        h.hover_at(a + (b - a) * (k as f32 / 10.0));
        let _ = h.try_run();
        if k == 5 {
            h.key_press(egui::Key::Space);
            let _ = h.try_run();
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
    let q = poly(&h, id);
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Move Polygon".to_string()),
        "{}",
        messages(&h)
    );
    // the 455 × 385 mil outline now stands upright, 100 mil to the right
    let (b0, b1) = (p0.outline.bbox(), q.outline.bbox());
    assert_eq!((b1.width(), b1.height()), (b0.height(), b0.width()));
    let cx = |r: tr_model::Rect| (r.min.x + r.max.x) / 2;
    assert!(
        (cx(b1) - cx(b0) - mil(100.0)).abs() <= mil(5.0),
        "{b0:?} → {b1:?}"
    );
    assert!(q.fill.is_some(), "poured again at the new place");
    undo(&mut h, &view);
    let r = poly(&h, id);
    assert_eq!((r.outline, r.fill), (p0.outline, p0.fill));
}

/// Q-121 part 3: a hatched pour of the file has its copper as tracks (`Track::pour`, N-051); in the document they act
/// as the pour – a click on a lattice track selects the pour (not the track), Delete removes the pour with its
/// lattice as one undo step, and Undo brings both back.
#[test]
fn file_pour_lattice_is_picked_and_deleted_as_the_pour() {
    let (mut h, _dir) = harness("lattice");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let id = placed(&mut h, &view);
    press(&mut h, "Remove Dead Copper");
    pick(&mut h, "Solid", "Hatched");
    retype(&mut h, "0.2032mm", "10mil");
    retype(&mut h, "0.508mm", "40mil");
    let name = poly(&h, id).name.clone();
    assert!(save(&mut h), "{}", messages(&h));
    // the document is the saved file now: the pour has no area, its copper = its tracks
    let doc = board(&h);
    let pid = doc.polygons().iter().find(|x| x.name == name).unwrap().id;
    assert!(doc.polygon(pid).unwrap().fill.is_none());
    let lattice: Vec<tr_model::Track> = doc
        .tracks()
        .iter()
        .filter(|t| t.pour == Some(pid))
        .cloned()
        .collect();
    assert!(lattice.len() >= 8, "{} tracks of the pour", lattice.len());
    let all = doc.tracks().len();
    // a click on the middle of an inner lattice track (away from pads) selects the pour
    let inner = lattice
        .iter()
        .filter(|t| !t.flags.pour_outline)
        .max_by_key(|t| (t.end - t.start).x.abs() + (t.end - t.start).y.abs())
        .expect("an inner lattice track");
    let mid = Point::new(
        (inner.start.x + inner.end.x) / 2,
        (inner.start.y + inner.end.y) / 2,
    );
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), Vec::new());
    h.run();
    click(&mut h, view.to_screen(mid));
    let sel = h.state().project.as_ref().unwrap().board_selection[DOC].clone();
    assert_eq!(
        sel,
        vec![pid.into()],
        "a click on the lattice selects the pour"
    );
    // Delete: the pour and every track of its lattice go, one undo step
    let d0 = depth(&mut h);
    key(&mut h, egui::Key::Delete);
    let gone = board(&h);
    assert!(gone.polygon(pid).is_none(), "the pour is deleted");
    assert_eq!(
        gone.tracks().iter().filter(|t| t.pour == Some(pid)).count(),
        0
    );
    assert_eq!(gone.tracks().len(), all - lattice.len());
    assert_eq!(depth(&mut h), d0 + 1);
    undo(&mut h, &view);
    let back = board(&h);
    assert!(back.polygon(pid).is_some(), "Undo brings the pour back");
    assert_eq!(
        back.tracks().iter().filter(|t| t.pour == Some(pid)).count(),
        lattice.len()
    );
    assert_eq!(back.tracks().len(), all);
}

/// A saved pour moved to another layer in Properties and shelved before the next save: the board is saved, twice, and
/// Restore pours the same copper on the new layer. Reported: the save was refused.
#[test]
fn a_pour_moved_to_another_layer_and_shelved_is_saved_and_restored() {
    let (mut h, dir) = harness("shelve-layer");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let id = placed(&mut h, &view);
    let outline = poly(&h, id).outline;
    // no other pour on the bottom layer, and copper that reaches no pad of its net stays
    {
        let others = board(&h).polygons().clone();
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_editor(DOC).unwrap().edit_with("Edit", |b| {
            for x in others.iter().filter(|x| x.id != id) {
                b.remove(x.id);
            }
            b.polygon_mut(id).unwrap().settings.remove_dead_copper = false;
        });
    }
    assert!(save(&mut h), "{}", messages(&h));
    // a save that adds a pour reads the board anew; Auto Naming renames the pour with its layer
    let find = |h: &mut Harness<'static, TracetiumApp>| {
        let b = board(h);
        let q = b.polygons().iter().find(|x| x.outline == outline);
        let q = q.unwrap().clone();
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_selection.insert(DOC.into(), vec![q.id.into()]);
        h.run();
        q
    };
    find(&mut h);
    pick(&mut h, "Top Layer", "Bottom Layer");
    let moved = find(&mut h);
    assert_eq!(moved.layer, tr_model::Layer::Copper(1));
    assert!(moved.fill.is_some());
    press(&mut h, "Shelve");
    assert!(find(&mut h).shelved);

    let files = |b: &tr_model::Board| {
        let set = tr_out::gerber_drill::gerber_drill_set(b, &Default::default());
        set.into_iter()
            .map(|f| (f.name, f.bytes))
            .collect::<Vec<_>>()
    };
    let shown = files(&board(&h));
    let on_disk = || {
        let read = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC));
        read.unwrap().0
    };
    assert!(save(&mut h), "{}", messages(&h));
    assert_eq!(files(&on_disk()), shown, "Gerber and drill files");
    let q = find(&mut h);
    assert!(q.shelved && q.fill.is_none() && q.layer == moved.layer);
    press(&mut h, "Locked");
    assert!(save(&mut h), "saved again: {}", messages(&h));

    find(&mut h);
    press(&mut h, "Restore");
    let q = find(&mut h);
    assert_eq!((&q.fill, q.layer), (&moved.fill, moved.layer));
    assert!(save(&mut h), "{}", messages(&h));
    assert_eq!(files(&on_disk()), files(&board(&h)));
}
