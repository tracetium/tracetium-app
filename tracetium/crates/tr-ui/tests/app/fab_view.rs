//! QUEUE Q-357: File › Open Fabrication Files… – the tab with the files a PCB maker receives: opening (window, Start
//! page, drop), the layer list, the click query with the lit net, measuring, the function of a file, Esc, the DFM
//! check of the open files and that nothing is written. Synthetic boards.

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_check::fab_view_data::{FabFunction, FunctionSource};
use tr_model::{units, BoardBuilder, Contour, Layer, PadShape, Point, Rect, Side};
use tr_out::gerber::GerberOptions;
use tr_ui::fab_view::{MeasureKind, Ready, State};
use tr_ui::messages::Target;
use tr_ui::{OutputKind, Tab, TracetiumApp};

type H = Harness<'static, TracetiumApp>;

fn mm(x: f64, y: f64) -> Point {
    Point::mm(x, y)
}

/// Two tracks whose edges are 0.2 mm apart, a part with two pads (nets A and C), a via of net A.
fn board() -> tr_model::Board {
    let um = units::UNITS_PER_UM;
    let mut b = BoardBuilder::new(2, 1_600 * um);
    b.outline(Contour::rect(Rect::new(mm(0.0, 0.0), mm(40.0, 30.0))));
    let (a, c) = (b.net("A"), b.net("C"));
    let top = Layer::Copper(0);
    b.add_track(top, mm(2.0, 2.0), mm(20.0, 2.0), 200 * um, Some(a));
    b.add_track(top, mm(2.0, 2.4), mm(20.0, 2.4), 200 * um, Some(c));
    let u1 = b.add_component("U1", "X", mm(15.0, 12.0), 0.0, Side::Top);
    let shape = PadShape::rect(3_000 * um, 2_000 * um);
    b.add_smd_pad(Some(u1), "1", mm(10.0, 12.0), top, shape.clone(), Some(a));
    b.add_smd_pad(Some(u1), "2", mm(20.0, 12.0), top, shape, Some(c));
    b.add_via(mm(10.0, 22.0), 2_000 * um, 1_000 * um, Some(a));
    let silk = Layer::Overlay(Side::Top);
    b.add_track(silk, mm(14.0, 25.0), mm(24.0, 25.0), 200 * um, None);
    b.build()
}

/// A folder with the fabrication files of [`board`].
fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-fab-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (b, opts) = (board(), GerberOptions::default());
    let mut files = tr_out::fabrication_set(&b, &opts);
    files.push(tr_out::gbrjob::gerber_job(&b, &files, &opts));
    for f in files {
        std::fs::write(dir.join(f.name), f.bytes).unwrap();
    }
    dir
}

fn harness(app: TracetiumApp) -> H {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(3);
    h
}

/// An app with the files of [`board`] open; the key of the tab.
fn opened(tag: &str) -> (H, String) {
    let mut h = harness(TracetiumApp::new());
    let k = h.state_mut().open_fabrication(&folder(tag)).unwrap();
    assert!(h.state_mut().fab_wait(&k));
    h.run_steps(4);
    (h, k)
}

fn ready<'a>(h: &'a H, k: &str) -> &'a Ready {
    h.state().fab.views[k].ready().unwrap()
}

fn file(h: &H, k: &str, name: &str) -> usize {
    let set = &ready(h, k).set;
    set.files.iter().position(|f| f.name == name).unwrap()
}

fn click(h: &mut H, k: &str, p: Point) {
    let pos = ready(h, k).side().unwrap().to_screen(p);
    h.hover_at(pos);
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(2);
    }
}

/// The worker lights the net a moment after the click.
fn wait_lit(h: &mut H, k: &str) {
    for _ in 0..500 {
        h.step();
        if ready(h, k).picked.as_ref().is_some_and(|p| p.lit.is_some()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the net was not lit");
}

/// Corners of every triangle mesh the last frame drew.
fn drawn(h: &H) -> usize {
    fn count(s: &egui::Shape) -> usize {
        match s {
            egui::Shape::Mesh(m) => m.vertices.len(),
            egui::Shape::Vec(v) => v.iter().map(count).sum(),
            _ => 0,
        }
    }
    h.output().shapes.iter().map(|s| count(&s.shape)).sum()
}

fn tab_open(h: &H, k: &str) -> bool {
    h.state().open_tabs().contains(&Tab::FabView(k.into()))
}

#[test]
fn a_new_user_opens_a_folder_from_the_file_menu_and_asks_a_pad_for_its_net() {
    let dir = folder("menu");
    let mut h = harness(TracetiumApp::new());
    h.get_by_label("File").click();
    h.run_steps(3);
    h.get_by_label("Open Fabrication Files…").click();
    h.run_steps(4);
    assert!(h.query_by_label("Open Fabrication Files").is_some());
    // a wrong path is said in the window, which stays
    h.state_mut().fab.open.as_mut().unwrap().path = dir.join("missing").display().to_string();
    h.run_steps(2);
    h.get_by_label("Open").click();
    h.run_steps(3);
    let d = h.state().fab.open.clone().expect("the window stays");
    assert!(d.error.unwrap().contains("missing"));
    h.state_mut().fab.open.as_mut().unwrap().path = dir.display().to_string();
    h.run_steps(2);
    h.get_by_label("Open").click();
    h.run_steps(3);
    assert!(h.state().fab.open.is_none());
    let k = h.state().fab.views.keys().next().unwrap().clone();
    assert!(h.state_mut().fab_wait(&k));
    h.run_steps(4);
    let name = dir.file_name().unwrap().to_string_lossy().to_string();
    assert!(h.query_by_label(&format!("{name} tab")).is_some());
    // every file is in the list with what it is
    for text in ["copper_l1.gbr", "copper L1", "drill_pth.drl"] {
        assert!(h.query_all_by_label(text).count() > 0, "{text}");
    }
    click(&mut h, &k, mm(10.4, 12.2));
    let hit = ready(&h, &k).picked.as_ref().expect("a pad").hit().clone();
    assert_eq!(hit.net.as_deref(), Some("A"));
    assert_eq!(hit.pin, Some(("U1".into(), "1".into())));
    for text in ["Net", "A", "U1-1", "rectangle 3mm × 2mm"] {
        assert!(h.query_all_by_label(text).count() > 0, "{text}");
    }
    wait_lit(&mut h, &k);
    // pad, track, both lands and the hole of the via: the whole net, on every layer
    let r = ready(&h, &k);
    let p = r.picked.as_ref().unwrap();
    let side = r.side().unwrap();
    let lit = |x, y| {
        p.lit
            .as_ref()
            .unwrap()
            .covers(&side, side.to_screen(mm(x, y)))
    };
    assert!(lit(10.0, 12.0) && lit(12.0, 2.0) && lit(10.0, 22.0));
    assert!(!lit(20.0, 12.0) && !lit(12.0, 2.4), "another net");
}

#[test]
fn the_start_page_and_dropped_files_open_the_tab_too() {
    let mut h = harness(TracetiumApp::new());
    h.get_by_label("View Fabrication Files…").click();
    h.run_steps(3);
    assert!(h.state().fab.open.is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().fab.open.is_none(), "Esc closes the window");

    #[derive(Debug)]
    struct Drop(PathBuf);
    impl egui::DroppedFile for Drop {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }
    let dir = folder("drop");
    for f in ["copper_l1.gbr", "copper_l2.gbr"] {
        let d = std::sync::Arc::new(Drop(dir.join(f)));
        h.input_mut().dropped_files.push(d);
    }
    h.run_steps(2);
    let k = h.state().fab.views.keys().next().unwrap().clone();
    assert!(h.state_mut().fab_wait(&k));
    assert_eq!(ready(&h, &k).set.files.len(), 2, "only the dropped files");
    // one file = its whole folder, a second tab
    let d = std::sync::Arc::new(Drop(dir.join("copper_l1.gbr")));
    h.input_mut().dropped_files.push(d);
    h.run_steps(2);
    let all = dir.display().to_string();
    assert!(h.state_mut().fab_wait(&all));
    assert!(ready(&h, &all).set.files.len() > 5);
    assert_eq!(h.state().fab.views.len(), 2);
    // the same folder again: no second tab
    h.state_mut().open_input(&all).unwrap();
    h.run_steps(2);
    assert_eq!(h.state().fab.views.len(), 2);
    // a note dropped first does not hide the fabrication files dropped with it
    let mut h = harness(TracetiumApp::new());
    std::fs::write(dir.join("README.md"), "hello").unwrap();
    for f in ["README.md", "copper_l1.gbr", "copper_l2.gbr"] {
        let d = std::sync::Arc::new(Drop(dir.join(f)));
        h.input_mut().dropped_files.push(d);
    }
    h.run_steps(2);
    let k = h.state().fab.views.keys().next().unwrap().clone();
    assert!(h.state_mut().fab_wait(&k));
    assert_eq!(ready(&h, &k).set.files.len(), 2);
    let said = |m: &String| m == "[Info] not opened with the fabrication files: README.md";
    assert!(h.state().messages.iter().any(said));
}

#[test]
fn files_written_anew_are_read_when_the_folder_is_opened_again() {
    let (mut h, k) = opened("again");
    let dir = PathBuf::from(&k);
    let names = |h: &H| -> Vec<String> {
        let files = ready(h, &k).set.files.iter();
        files.map(|f| f.name.clone()).collect()
    };
    let before = names(&h).len();
    h.get_by_label("Flip Board").click();
    h.run_steps(3);
    // a DFM row of the former files, and a check of them that has not said its result yet
    h.state_mut().dfm_start_view(&k, "jlcpcb-2l").unwrap();
    assert!(h.state_mut().dfm_wait());
    let row = h.state().messages.len();
    let place = Target::Fabrication {
        key: k.clone(),
        at: mm(2.0, 2.0),
        bbox: Rect::new(mm(1.0, 1.0), mm(3.0, 3.0)),
    };
    let text = "[Error] a finding".to_string();
    let app = h.state_mut();
    app.messages.push(text.clone());
    app.message_targets.insert(row, text, place);
    assert!(h.state_mut().message_jump(row));
    h.run_steps(3);
    let scale = ready(&h, &k).side().unwrap().view.scale;
    let run = |h: &mut H| h.state_mut().dfm_start_view(&k, "jlcpcb-2l").unwrap();
    let copper = std::fs::read(dir.join("copper_l1.gbr")).unwrap();
    std::fs::write(dir.join("extra.gbr"), &copper).unwrap();
    h.state_mut().open_fabrication(&dir).unwrap();
    assert!(!h.state_mut().message_jump(row), "a place of former files");
    assert!(h.state_mut().fab_wait(&k));
    h.run_steps(3);
    assert_eq!(names(&h).len(), before + 1);
    assert_eq!(h.state().fab.views.len(), 1, "the same tab");
    let r = ready(&h, &k);
    assert!(r.flip && r.dfm.is_none());
    assert_eq!(r.side().unwrap().view.scale, scale, "the zoom stays");
    // the button of the tab does the same
    std::fs::remove_file(dir.join("extra.gbr")).unwrap();
    run(&mut h);
    h.get_by_label("Read Again").click();
    h.run_steps(2);
    assert!(!h.state_mut().dfm_wait(), "the check of the former files");
    assert!(h.state_mut().fab_wait(&k));
    h.run_steps(3);
    assert_eq!(names(&h).len(), before);
    // closing the tab ends both as well: the files opened there later are others
    let row = h.state().messages.len();
    let place = Target::Fabrication {
        key: k.clone(),
        at: mm(2.0, 2.0),
        bbox: Rect::new(mm(1.0, 1.0), mm(3.0, 3.0)),
    };
    let text = "[Error] a finding".to_string();
    let app = h.state_mut();
    app.messages.push(text.clone());
    app.message_targets.insert(row, text, place);
    app.close_fab(&k);
    app.open_fabrication(&dir).unwrap();
    assert!(app.fab_wait(&k) && !app.message_jump(row));
    run(&mut h);
    h.state_mut().close_fab(&k);
    h.state_mut().open_fabrication(&dir).unwrap();
    assert!(!h.state_mut().dfm_wait(), "the check of the closed tab");
}

#[test]
fn a_folder_with_a_project_still_opens_the_project() {
    let dir = std::env::temp_dir().join(format!("tr-ui-fab-{}-prj", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let prj = dir.join("Violations");
    std::fs::write(prj.join("a.gbr"), "%FSLAX46Y46*%\n%MOMM*%\nM02*\n").unwrap();
    let mut h = harness(TracetiumApp::new());
    h.state_mut()
        .open_input(&prj.display().to_string())
        .unwrap();
    assert!(h.state().project.is_some() && h.state().fab.views.is_empty());
    // a folder of other files is no fabrication data
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(empty.join("notes.txt"), "hello").unwrap();
    assert!(h
        .state_mut()
        .open_input(&empty.display().to_string())
        .is_err());
    let k = h.state_mut().open_fabrication(&empty).unwrap();
    assert!(!h.state_mut().fab_wait(&k));
    h.run_steps(2);
    let State::Failed(why) = &h.state().fab.views[&k].state else {
        panic!("no layer there")
    };
    assert!(why.starts_with("No Gerber or drill file in"), "{why}");
    assert!(h.query_by_label("Read Again").is_some());
}

#[test]
fn every_layer_of_the_list_changes_the_picture_when_it_is_switched() {
    let (mut h, k) = opened("layers");
    let n = ready(&h, &k).layers.len();
    let mut switched = 0;
    for i in 0..n {
        let r = ready(&h, &k);
        if !r.drawable(i) || r.layers[i].mesh.triangles() == 0 {
            continue;
        }
        let name = r.set.files[i].name.clone();
        let (was, before) = (r.layers[i].shown, drawn(&h));
        h.get_by_label(&format!("Show {name}")).click();
        h.run_steps(3);
        assert_eq!(ready(&h, &k).layers[i].shown, !was, "{name}");
        let after = drawn(&h);
        assert!(if was { after < before } else { after > before }, "{name}");
        switched += 1;
    }
    assert!(switched >= 6, "{switched}");
    h.get_by_label("All Off").click();
    h.run_steps(3);
    assert!(ready(&h, &k).layers.iter().all(|l| !l.shown));
    // nothing shown = nothing to click
    click(&mut h, &k, mm(10.0, 12.0));
    assert!(ready(&h, &k).picked.is_none());
    h.get_by_label("All On").click();
    h.run_steps(3);
    let r = ready(&h, &k);
    assert!((0..n).all(|i| r.layers[i].shown == r.drawable(i)));
}

#[test]
fn a_changed_function_counts_everywhere_and_can_be_reset() {
    let (mut h, k) = opened("function");
    let i = file(&h, &k, "copper_l1.gbr");
    let colour = ready(&h, &k).layers[i].colour;
    let change = |h: &mut H, f| {
        let d = h.state_mut().fab.views.get_mut(&k).unwrap();
        d.ready_mut().unwrap().set_function(i, f);
        h.run_steps(2);
    };
    change(&mut h, Some(FabFunction::Silk(Side::Top)));
    let r = ready(&h, &k);
    assert_eq!(r.set.files[i].source, FunctionSource::Manual);
    assert_ne!(r.layers[i].colour, colour, "the colour of the new layer");
    assert!(
        h.query_all_by_label("silkscreen top").count() > 0 || !r.set.what(i).contains("copper")
    );
    change(&mut h, None);
    let r = ready(&h, &k);
    assert_eq!(r.set.what(i), "copper L1");
    assert_eq!(r.layers[i].colour, colour);
}

#[test]
fn the_bottom_view_is_mirrored_and_a_click_still_finds_the_same_pad() {
    let (mut h, k) = opened("flip");
    let x = |h: &H, p| ready(h, &k).side().unwrap().to_screen(p).x;
    assert!(x(&h, mm(10.0, 12.0)) < x(&h, mm(20.0, 12.0)));
    h.get_by_label("Flip Board").click();
    h.run_steps(3);
    assert!(ready(&h, &k).flip);
    assert!(x(&h, mm(10.0, 12.0)) > x(&h, mm(20.0, 12.0)));
    click(&mut h, &k, mm(20.4, 12.2));
    let hit = ready(&h, &k).picked.as_ref().unwrap().hit();
    assert_eq!(hit.pin, Some(("U1".into(), "2".into())));
}

/// A hole whose tool has no diameter in the file is found, but nobody knows where its edge is.
#[test]
fn the_gap_to_a_hole_without_a_diameter_is_not_known() {
    let dir = folder("nodiameter");
    let path = dir.join("drill_pth.drl");
    let text = std::fs::read_to_string(&path).unwrap();
    let line = text.lines().find(|l| l.starts_with("T1C")).unwrap();
    std::fs::write(&path, text.replace(line, "T1")).unwrap();
    let mut h = harness(TracetiumApp::new());
    let k = h.state_mut().open_fabrication(&dir).unwrap();
    assert!(h.state_mut().fab_wait(&k));
    h.run_steps(4);
    h.get_by_label("drill_pth.drl").click();
    h.run_steps(2);
    h.get_by_label("Measure Clearance").click();
    h.run_steps(2);
    for _ in 0..2 {
        click(&mut h, &k, mm(10.0, 22.0));
    }
    let hole = "Hole of drill_pth.drl";
    assert_eq!(
        ready(&h, &k).result.clone().unwrap(),
        format!(
            "Measure Clearance: the file does not say the diameter of the hole ({hole} – {hole})"
        )
    );
    assert!(ready(&h, &k).measures.is_empty());
}

#[test]
fn distances_and_gaps_are_measured_and_said() {
    let (mut h, k) = opened("measure");
    h.get_by_label("Measure Distance").click();
    h.run_steps(2);
    assert_eq!(ready(&h, &k).measuring, Some(MeasureKind::Points));
    // near the pads: their centres are taken
    click(&mut h, &k, mm(10.05, 12.05));
    click(&mut h, &k, mm(19.95, 12.05));
    let want = "Measure Distance: 10mm (393.701mil) – X 10mm (393.701mil), Y 0mm (0mil)";
    assert_eq!(ready(&h, &k).result.as_deref(), Some(want));
    assert!(h.state().messages.iter().any(|m| m == want));
    h.get_by_label("Measure Clearance").click();
    h.run_steps(2);
    // the pads: 10 mm between their centres, each 3 mm wide
    click(&mut h, &k, mm(10.0, 12.0));
    click(&mut h, &k, mm(20.0, 12.0));
    let got = ready(&h, &k).result.clone().unwrap();
    assert!(
        got.starts_with("Measure Clearance: 7mm (275.591mil) (Flash of"),
        "{got}"
    );
    assert_eq!(ready(&h, &k).measures.len(), 2);
    h.get_by_label("Clear Measurements").click();
    h.run_steps(2);
    assert!(ready(&h, &k).measures.is_empty());
}

#[test]
fn esc_ends_the_measuring_then_the_selection_then_closes_the_tab() {
    let (mut h, k) = opened("esc");
    click(&mut h, &k, mm(10.0, 12.0));
    assert!(ready(&h, &k).picked.is_some());
    let esc = |h: &mut H| {
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
    };
    esc(&mut h);
    assert!(ready(&h, &k).picked.is_none());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::M);
    h.run_steps(3);
    assert!(ready(&h, &k).measuring.is_some());
    esc(&mut h);
    assert!(ready(&h, &k).measuring.is_none() && tab_open(&h, &k));
    // Esc in the X, Y field only leaves the field
    h.get_by_role(egui::accesskit::Role::TextInput).focus();
    h.run_steps(3);
    esc(&mut h);
    assert!(tab_open(&h, &k));
    esc(&mut h);
    assert!(!tab_open(&h, &k));
    assert!(h.state().fab.views.is_empty(), "the files are let go");
    let k = h.state_mut().open_fabrication(Path::new(&k)).unwrap();
    h.state_mut().fab_wait(&k);
    h.run_steps(3);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F4);
    h.run_steps(3);
    assert!(!tab_open(&h, &k));
    // Close All Documents closes it too
    let k = h.state_mut().open_fabrication(Path::new(&k)).unwrap();
    h.state_mut().fab_wait(&k);
    h.run_steps(3);
    let all = tr_ui::closecmd::CloseScope::AllDocuments;
    h.state_mut().close_scope(all);
    h.run_steps(3);
    assert!(!tab_open(&h, &k) && h.state().fab.views.is_empty());
}

#[test]
fn looking_at_the_files_writes_nothing() {
    let (mut h, k) = opened("readonly");
    let state = || {
        let mut v: Vec<_> = std::fs::read_dir(&k)
            .unwrap()
            .flatten()
            .map(|e| {
                let t = e.metadata().unwrap().modified().unwrap();
                (e.path(), std::fs::read(e.path()).unwrap(), t)
            })
            .collect();
        v.sort();
        v
    };
    let before = state();
    click(&mut h, &k, mm(10.0, 12.0));
    let i = file(&h, &k, "copper_l1.gbr");
    let r = h.state_mut().fab.views.get_mut(&k).unwrap();
    r.ready_mut()
        .unwrap()
        .set_function(i, Some(FabFunction::Copper(1)));
    h.state_mut().dfm_start_view(&k, "jlcpcb-2l").unwrap();
    assert!(h.state_mut().dfm_wait());
    h.run_steps(2);
    h.state_mut().close_fab(&k);
    h.run_steps(2);
    assert!(before == state());
}

#[test]
fn the_dfm_check_of_the_open_files_finds_what_the_check_of_the_folder_finds() {
    let dir = std::env::temp_dir().join(format!("tr-ui-fab-{}-dfm", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let doc = "Violations.PcbDoc";
    let mut h = harness(TracetiumApp::new());
    let prj = dir.join("Violations").join("Violations.PrjPcb");
    h.state_mut().open_project(&prj).unwrap();
    h.state_mut().open_document(doc);
    h.run_steps(3);
    let files = h.state_mut().generate_outputs(doc, OutputKind::Gerber);
    let folder = files[0].parent().unwrap().to_path_buf();
    let id = "jlcpcb-2l";
    let text = folder.display().to_string();
    h.state_mut().dfm_start_files(doc, &text, id).unwrap();
    assert!(h.state_mut().dfm_wait());
    let findings = |l: &tr_ui::dfm::LastDfm| -> Vec<String> {
        let f = l.result.findings.iter();
        f.map(|f| format!("{:?} {:?}", f.violation.at, f.violation.message))
            .collect()
    };
    let want = findings(&h.state().project.as_ref().unwrap().dfm[doc]);
    assert!(!want.is_empty());
    let k = h.state_mut().open_fabrication(&folder).unwrap();
    assert!(h.state_mut().fab_wait(&k));
    h.run_steps(4);
    // Tools › DFM Check… is about the tab in front
    h.get_by_label("Tools").click();
    h.run_steps(3);
    assert!(h.query_by_label("DFM Check…").is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(tab_open(&h, &k), "Esc closed the menu, not the tab");
    // a letter typed over the picture starts no command of the board behind the tab, View zooms the picture
    let scale = |h: &H| ready(h, &k).side().unwrap().view.scale;
    let before = scale(&h);
    h.key_press(egui::Key::P);
    h.key_press(egui::Key::V);
    h.run_steps(3);
    assert!(h.state().tool.is_none());
    h.get_by_label("View").click();
    h.run_steps(3);
    h.get_by_label("Zoom In  PgUp").click();
    h.run_steps(3);
    assert!(scale(&h) > before);
    h.get_by_label("Tools").click();
    h.run_steps(3);
    h.get_by_label("DFM Check…").click();
    h.run_steps(8);
    let w = h.state().dfm_dialog.as_ref().expect("the window");
    assert_eq!(w.view.as_deref(), Some(k.as_str()));
    assert!(h.query_by_label("Report file").is_none());
    h.state_mut().dfm_dialog = None;
    h.state_mut().dfm_start_view(&k, id).unwrap();
    assert!(h.state_mut().dfm_wait());
    h.run_steps(3);
    assert_eq!(findings(ready(&h, &k).dfm.as_ref().unwrap()), want);
    // a row of Messages shows its place in the tab
    let row = h.state().messages.iter();
    let row = row
        .enumerate()
        .find(|(_, m)| m.starts_with("[Error]"))
        .unwrap()
        .0;
    h.state_mut().open_document(doc);
    h.run_steps(2);
    assert!(h.state_mut().message_jump(row));
    h.run_steps(3);
    assert_eq!(h.state().focused_fab().as_deref(), Some(k.as_str()));
    let r = ready(&h, &k);
    let at = r.dfm.as_ref().unwrap().result.findings[0].violation.at;
    let side = r.side().unwrap();
    assert!(side.view.screen.contains(side.to_screen(at)));
    h.get_by_label("Clear DFM Marks").click();
    h.run_steps(2);
    assert!(ready(&h, &k).dfm.is_none());
    // marks found with other layers do not stay either
    h.state_mut().dfm_start_view(&k, id).unwrap();
    assert!(h.state_mut().dfm_wait());
    let i = file(&h, &k, "copper_l1.gbr");
    let r = h.state_mut().fab.views.get_mut(&k).unwrap();
    let r = r.ready_mut().unwrap();
    assert!(r.dfm.is_some());
    r.set_function(i, Some(FabFunction::Copper(1)));
    assert!(r.dfm.is_none());
}

#[test]
fn gerber_attributes_can_be_left_out() {
    let dir = std::env::temp_dir().join(format!("tr-ui-fab-{}-plain", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let doc = "Violations.PcbDoc";
    let mut h = harness(TracetiumApp::new());
    let prj = dir.join("Violations").join("Violations.PrjPcb");
    h.state_mut().open_project(&prj).unwrap();
    h.state_mut().open_document(doc);
    h.run_steps(3);
    let mut attributes = |plain: bool| {
        h.state_mut().fab.gerber_plain = plain;
        let files = h.state_mut().generate_outputs(doc, OutputKind::Gerber);
        let gerber = files
            .iter()
            .filter(|f| f.extension().is_some_and(|e| e == "gbr"));
        gerber
            .map(|f| std::fs::read_to_string(f).unwrap().matches("%T").count())
            .collect::<Vec<_>>()
    };
    let (x2, plain) = (attributes(false), attributes(true));
    assert!(x2.len() > 5 && x2.iter().all(|n| *n > 0));
    assert!(plain.len() == x2.len() && plain.iter().all(|n| *n == 0));
}

#[test]
fn gerber_files_get_the_usual_extensions_and_a_misleading_board_name_is_said() {
    let dir = std::env::temp_dir().join(format!("tr-ui-fab-{}-ext", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let prj = dir.join("Violations");
    // the same board under a name with "comp" in it
    std::fs::copy(prj.join("Violations.PcbDoc"), prj.join("Compact.PcbDoc")).unwrap();
    let prj_file = prj.join("Violations.PrjPcb");
    let text = std::fs::read_to_string(&prj_file).unwrap();
    std::fs::write(
        &prj_file,
        text.replace("Violations.PcbDoc", "Compact.PcbDoc"),
    )
    .unwrap();
    let doc = "Compact.PcbDoc";
    let mut h = harness(TracetiumApp::new());
    h.state_mut().open_project(&prj_file).unwrap();
    h.state_mut().open_document(doc);
    h.run_steps(3);
    let names = |files: &[PathBuf]| -> Vec<String> {
        let name = |f: &PathBuf| f.file_name().unwrap().to_string_lossy().to_string();
        files.iter().map(name).collect()
    };
    let usual = h.state_mut().generate_outputs(doc, OutputKind::Gerber);
    assert!(names(&usual).contains(&"copper_l1.gbr".into()));
    let warned = |h: &H| -> Vec<String> {
        let m = h.state().messages.iter();
        m.filter(|m| m.starts_with("[Warning]")).cloned().collect()
    };
    assert!(warned(&h).iter().all(|m| !m.contains("file names")));
    // the menu item
    h.get_by_label("File").click();
    h.run_steps(3);
    h.get_by_label_contains("Fabrication Outputs").click();
    h.run_steps(3);
    h.get_by_label("Usual Gerber Extensions (.GTL, .GBL, …)")
        .click();
    h.run_steps(2);
    assert!(h.state().fab.gerber_extensions);
    h.state_mut().generate_outputs(doc, OutputKind::Gerber);
    let folder = usual[0].parent().unwrap();
    for f in ["Compact.GTL", "Compact.GBL", "Compact.GKO", "drill_pth.drl"] {
        assert!(folder.join(f).is_file(), "{f}");
    }
    let said = warned(&h);
    assert!(said.iter().any(|m| m.contains("contains \"comp\"")));
    let old = |m: &String| m.contains("11 Gerber files with the other file names");
    assert!(said.iter().any(old), "{said:?}");
    // without the older files: only the name is said, and the folder reads as one set
    for f in usual.iter().filter(|f| f.extension().unwrap() == "gbr") {
        std::fs::remove_file(f).unwrap();
    }
    let files = h.state_mut().generate_outputs(doc, OutputKind::Gerber);
    assert_eq!(files.len(), usual.len());
    assert!(!warned(&h).iter().any(old));
    let k = h.state_mut().open_fabrication(folder).unwrap();
    assert!(h.state_mut().fab_wait(&k));
    let set = &ready(&h, &k).set;
    assert_eq!(set.copper_count(), 2);
    assert_eq!(set.what(file(&h, &k, "Compact.GTL")), "copper L1");
    // the folder is shared by the boards of a project: a file of another board and an inner layer this board no longer
    // has are said, notes and the set's own files are not
    let foreign = |m: &String| m.contains("of another board or of an older output");
    assert!(!warned(&h).iter().any(foreign));
    for f in ["Second.GTL", "Compact.G4", "readme.txt"] {
        std::fs::write(folder.join(f), "G04 other*\nM02*\n").unwrap();
    }
    h.state_mut().generate_outputs(doc, OutputKind::Gerber);
    let said = warned(&h);
    let line = said.iter().find(|m| foreign(m)).expect("said");
    assert!(line.contains(": 2 Gerber files of another board"), "{line}");
    assert!(line.contains("(Compact.G4, …)"), "{line}");
    for f in ["Second.GTL", "Compact.G4"] {
        assert!(folder.join(f).is_file(), "{f} is not deleted");
        std::fs::remove_file(folder.join(f)).unwrap();
    }
    h.state_mut().generate_outputs(doc, OutputKind::Gerber);
    assert!(!warned(&h).iter().any(foreign));
    // back to the default names: now those files are the older ones
    h.state_mut().fab.gerber_extensions = false;
    h.state_mut().generate_outputs(doc, OutputKind::Gerber);
    assert!(warned(&h).iter().any(old));
}

/// The board has its origin at 120 / 80 mil, so its files count from there. The check of the folder marks the places on
/// the board, the viewer marks them where its files draw them.
#[test]
fn the_viewer_marks_the_places_where_its_files_lie() {
    let dir = std::env::temp_dir().join(format!("tr-ui-fab-{}-origin", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let doc = "Violations.PcbDoc";
    let mut h = harness(TracetiumApp::new());
    let prj = dir.join("Violations").join("Violations.PrjPcb");
    h.state_mut().open_project(&prj).unwrap();
    h.state_mut().open_document(doc);
    h.run_steps(3);
    let origin = tr_model::Point::mil(120.0, 80.0);
    let project = h.state_mut().project.as_mut().unwrap();
    project.board_editor(doc).unwrap().edit_with("Test", |b| {
        b.origin(origin);
    });
    let files = h.state_mut().generate_outputs(doc, OutputKind::Gerber);
    let folder = files[0].parent().unwrap().to_path_buf();
    let id = "jlcpcb-2l";
    let text = folder.display().to_string();
    h.state_mut().dfm_start_files(doc, &text, id).unwrap();
    assert!(h.state_mut().dfm_wait());
    let k = h.state_mut().open_fabrication(&folder).unwrap();
    assert!(h.state_mut().fab_wait(&k));
    h.state_mut().dfm_start_view(&k, id).unwrap();
    assert!(h.state_mut().dfm_wait());
    let places = |l: &tr_ui::dfm::LastDfm| -> Vec<tr_model::Point> {
        l.result.findings.iter().map(|f| f.violation.at).collect()
    };
    let on_board = places(&h.state().project.as_ref().unwrap().dfm[doc]);
    let in_files = places(ready(&h, &k).dfm.as_ref().unwrap());
    assert!(!in_files.is_empty());
    let moved: Vec<_> = in_files.iter().map(|p| *p + origin).collect();
    assert_eq!(on_board, moved);
}

/// Separate files that differ from an output name only in ASCII case are not overwritten on a case-sensitive
/// filesystem, so Messages must warn about them without deleting or modifying them.
#[test]
fn a_case_distinct_stale_gerber_file_is_reported_when_separate_on_disk() {
    let dir = std::env::temp_dir().join(format!("tr-ui-fab-{}-case-stale", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let doc = "Violations.PcbDoc";
    let mut app = TracetiumApp::new();
    let prj = dir.join("Violations").join("Violations.PrjPcb");
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    app.fab.gerber_extensions = true;

    let foreign = |m: &String| m.contains("of another board or of an older output");
    let stale_bytes = b"G04 stale top*\nM02*\n";

    // Generate once to obtain the real output folder and the fresh bytes for Violations.GTL.
    let initial = app.generate_outputs(doc, OutputKind::Gerber);
    let folder = initial[0].parent().unwrap().to_path_buf();
    let current = folder.join("Violations.GTL");
    let fresh_bytes = std::fs::read(&current).unwrap();
    assert_ne!(fresh_bytes.as_slice(), stale_bytes);
    assert!(!app.messages.iter().any(foreign), "{:?}", app.messages);

    // Case A: only the lowercase-base spelling exists before export.
    std::fs::remove_file(&current).unwrap();
    let only_stale = folder.join("violations.GTL");
    std::fs::write(&only_stale, stale_bytes).unwrap();
    app.generate_outputs(doc, OutputKind::Gerber);
    let distinct_a = std::fs::read(&only_stale).unwrap() == stale_bytes
        && std::fs::read(&current).unwrap() == fresh_bytes;
    #[cfg(target_os = "linux")]
    assert!(distinct_a, "expected case-distinct files on Linux");
    if distinct_a {
        let line = app
            .messages
            .iter()
            .find(|m| foreign(m))
            .expect("case-distinct stale file before export must be warned");
        assert!(line.contains(": 1 Gerber files"), "{line}");
        assert!(line.contains("(violations.GTL, …)"), "{line}");
        std::fs::remove_file(&only_stale).unwrap();
        app.generate_outputs(doc, OutputKind::Gerber);
        assert!(!app.messages.iter().any(foreign), "{:?}", app.messages);
    } else {
        assert_eq!(std::fs::read(&only_stale).unwrap(), fresh_bytes);
        assert!(!app.messages.iter().any(foreign), "{:?}", app.messages);
    }

    // Case B: stale base-case and extension-case files exist alongside Violations.GTL.
    for stale in ["violations.GTL", "Violations.gtl"] {
        let stale_path = folder.join(stale);
        std::fs::write(&stale_path, stale_bytes).unwrap();
        let distinct_b = std::fs::read(&current).unwrap() == fresh_bytes
            && std::fs::read(&stale_path).unwrap() == stale_bytes;
        #[cfg(target_os = "linux")]
        assert!(distinct_b, "expected distinct files for {stale} on Linux");
        app.generate_outputs(doc, OutputKind::Gerber);
        if distinct_b {
            assert_eq!(std::fs::read(&stale_path).unwrap(), stale_bytes);
            assert_eq!(std::fs::read(&current).unwrap(), fresh_bytes);
            let line = app.messages.iter().find(|m| foreign(m)).unwrap_or_else(|| {
                panic!(
                    "stale {stale} alongside Violations.GTL must be warned: {:?}",
                    app.messages
                )
            });
            assert!(line.contains(": 1 Gerber files"), "{line}");
            assert!(line.contains(&format!("({stale}, …)")), "{line}");
            std::fs::remove_file(&stale_path).unwrap();
            app.generate_outputs(doc, OutputKind::Gerber);
            assert!(!app.messages.iter().any(foreign), "{:?}", app.messages);
        } else {
            assert_eq!(std::fs::read(&stale_path).unwrap(), fresh_bytes);
            assert!(!app.messages.iter().any(foreign), "{:?}", app.messages);
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}
