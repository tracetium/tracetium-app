//! The Impedance part of Power Analysis in the application (docs/pdn-ui.md, section 3.10), on the sample board with a
//! supply area over a ground area (`tr_io_refeda::sample::write_planes_pcbdoc`): regulator U2, load U1, C1 of 10 µF,
//! C2 to C4 of 100 nF and C5, which is not fitted.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_edit::BoardEditor;
use tr_model::our_id::OurId;
use tr_model::Board;
use tr_pdn::Material;
use tr_pdn_ac::{Capacitor, DesignInput, Pdn, PlacedCapacitor, Site, Spreading, SweepRange};
use tr_pdn_ac_extract::{extract, AcInput, AcRequest, Dielectric};
use tr_pdn_tree::edit::{candidates, Part};
use tr_pdn_tree::impedance::{CandidatePart, CapacitorValues, ImpedanceInput, OutputModel};
use tr_pdn_tree::settings::{ComponentRef, NetRole, PowerNetwork};
use tr_ui::pdn::change::{Change, Field};
use tr_ui::pdn::impedance::{self, Answer};
use tr_ui::pdn::proposal::{self, Proposal};
use tr_ui::pdn::view::Step;
use tr_ui::TracetiumApp;

const DOC: &str = "PowerPlanes.PcbDoc";
type H = Harness<'static, TracetiumApp>;

/// The project of the sample folder, opened, in a window of this width.
fn open(tag: &str, width: f32) -> (H, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-pdnz-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_power_planes_project(&dir).unwrap();
    (window(&prj, width), prj)
}

fn window(prj: &std::path::Path, width: f32) -> H {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(width, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(4);
    h
}

fn change(h: &mut H, c: Change) {
    let app = h.state_mut();
    app.edit_power_setup(DOC, "Test", |doc, basis, ids| c.apply(doc, basis, ids))
        .unwrap();
    h.run_steps(3);
}

fn setup(h: &mut H) -> PowerNetwork {
    h.state_mut().power_setup(DOC).unwrap().unwrap().clone()
}

fn net(h: &mut H, name: &str) -> OurId {
    let doc = setup(h);
    doc.nets.iter().find(|n| n.net == name).unwrap().id
}

fn part(h: &mut H, name: &str) -> ComponentRef {
    let basis = h.state_mut().power_basis(DOC).unwrap();
    let mut all = basis.netlist.components.iter();
    let found = all.find(|c| c.designator == name).unwrap();
    tr_pdn_tree::edit::component_ref(found)
}

fn values(component: ComponentRef, esr_uohm: i64, esl_fh: i64) -> CapacitorValues {
    CapacitorValues {
        component,
        c_ff: None,
        esr_uohm: Some(esr_uohm),
        esl_fh: Some(esl_fh),
        left_out: false,
    }
}

/// P3V3 over GND seen from U1, every value given: C1 5 mΩ and 1 nH, C2 to C4 20 mΩ and 0.5 nH, target 82.5 mΩ.
fn full(h: &mut H) -> ImpedanceInput {
    let nets = vec![
        ("P3V3".to_string(), NetRole::Supply),
        ("GND".to_string(), NetRole::Ground),
    ];
    change(h, Change::Take(nets));
    let mut z = ImpedanceInput::new(net(h, "P3V3"));
    z.ret = Some(net(h, "GND"));
    z.load = Some(part(h, "U1"));
    z.dielectric.loss_tangent_ppm = Some(20_000);
    z.capacitors = vec![values(part(h, "C1"), 5_000, 1_000_000)];
    for name in ["C2", "C3", "C4"] {
        z.capacitors.push(values(part(h, name), 20_000, 500_000));
    }
    z.target.supply_uv = Some(3_300_000);
    z.target.ripple_ppm = Some(50_000);
    z.target.step_ua = Some(2_000_000);
    z
}

fn state(h: &mut H, z: &ImpedanceInput) {
    change(h, Change::Impedance(Box::new(z.clone())));
}

fn show(h: &mut H) {
    h.state_mut().show_power_analysis();
    h.state_mut().pdn.panel.step = Step::Impedance;
    h.run_steps(6);
}

fn button(h: &H) -> egui_kittest::Node<'_> {
    h.get_by_role_and_label(Role::Button, "Calculate Impedance")
}

/// Presses the button and waits for the worker.
fn calculate(h: &mut H) {
    button(h).click();
    h.run_steps(3);
    assert!(h.state_mut().wait_power_analysis(Duration::from_secs(120)));
    h.run_steps(6);
}

fn answer(h: &mut H) -> Arc<Answer> {
    let at = (DOC.to_string(), net(h, "P3V3"));
    let outcome = h.state().pdn.runs.impedance.get(&at);
    let answer = outcome.and_then(|o| o.answer.clone());
    answer.expect("an answer")
}

fn has(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn board(h: &mut H) -> &mut BoardEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    match p.boards.get_mut(DOC) {
        Some(Ok(lb)) => &mut lb.ed,
        _ => panic!("no board"),
    }
}

/// The network of [`full`] by the two crates alone, without anything of the application.
fn alone(b: &Board) -> (AcInput, Pdn) {
    let net = |name: &str| b.nets().iter().find(|n| n.name == name).unwrap().id;
    let request = AcRequest {
        supply: net("P3V3"),
        ret: net("GND"),
        load: Some(b.component_by_designator("U1").unwrap().id),
        regulators: Vec::new(),
        material: Material::annealed_copper(20.0),
        dielectric: Dielectric::default(),
        parts: BTreeMap::new(),
    };
    let input = extract(b, &request).unwrap();
    let mut plane = input.plane.clone();
    plane.loss_tangent = Some(0.02);
    let fitted = input.capacitors.iter().filter(|c| c.fitted);
    let capacitors = fitted
        .map(|c| {
            let (esr_ohm, esl_h) = match c.designator.as_str() {
                "C1" => (0.005, 1e-9),
                _ => (0.02, 0.5e-9),
            };
            PlacedCapacitor {
                part: Capacitor {
                    name: c.designator.clone(),
                    c_f: c.c_f.unwrap(),
                    esr_ohm,
                    esl_h,
                },
                port: c.port,
                mount_l_h: c.mount_l_h,
            }
        })
        .collect();
    let pdn = Pdn {
        spreading: Spreading::Planes(plane.pair().unwrap()),
        observe: input.load[0].port,
        regulators: Vec::new(),
        capacitors,
    };
    (input, pdn)
}

#[test]
fn the_panel_gives_the_numbers_of_the_calculation_alone() {
    let (mut h, _) = open("same", 1700.0);
    let z = full(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    let got = answer(&mut h);
    let swept = got.swept.as_ref().expect("a sweep");
    let (_, pdn) = alone(&board(&mut h).board);
    let range = SweepRange {
        f_min_hz: 1e4,
        f_max_hz: 1e9,
        per_decade: 100,
    };
    let want = pdn.sweep(range).unwrap();
    assert_eq!(want.points.len(), swept.sweep.points.len());
    for (a, b) in want.points.iter().zip(&swept.sweep.points) {
        assert!((a.f_hz / b.f_hz - 1.0).abs() < 1e-9);
        assert!((a.z - b.z).norm() <= 1e-9 * a.z.norm(), "{a:?} {b:?}");
    }
    assert_eq!(swept.capacitors, ["C1", "C2", "C3", "C4"]);
    assert!(has(&h, "Highest "));
    assert!(has(&h, "Above the target of 82.5 mOhm"));
    assert!(has(&h, "not yet against a measured board"));
}

/// Without `tr-pdn-ac`: at frequencies where the few nanohenries of the planes between the parts are nothing, the parts
/// are in parallel, each a series R, L and C.
#[test]
fn at_low_frequencies_the_parts_are_in_parallel() {
    let (mut h, _) = open("hand", 1700.0);
    let z = full(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    let got = answer(&mut h);
    let mut mounts = BTreeMap::new();
    for c in &got.read.input.capacitors {
        // two pads, a short track and a via over 1.5 mm of board: between a tenth and a few nanohenries
        assert!((0.1e-9..5e-9).contains(&c.mount_l_h), "{c:?}");
        mounts.insert(c.designator.clone(), c.mount_l_h);
    }
    let by_hand = |f_hz: f64| {
        let w = 2.0 * std::f64::consts::PI * f_hz;
        // 40 mm x 20 mm of εr 4.8 over 1.465 mm
        let planes = 4.8 * 8.854e-12 * 0.04 * 0.02 / 1.465e-3;
        let (mut g, mut b) = (0.0, w * planes);
        for (name, c, r, l) in [
            ("C1", 10e-6, 0.005, 1e-9),
            ("C2", 100e-9, 0.02, 0.5e-9),
            ("C3", 100e-9, 0.02, 0.5e-9),
            ("C4", 100e-9, 0.02, 0.5e-9),
        ] {
            let x = w * (l + mounts[name]) - 1.0 / (w * c);
            g += r / (r * r + x * x);
            b -= x / (r * r + x * x);
        }
        1.0 / g.hypot(b)
    };
    let swept = got.swept.as_ref().unwrap();
    let low: Vec<_> = swept.sweep.points.iter().filter(|p| p.f_hz < 3e4).collect();
    assert!(low.len() > 40);
    for p in low {
        let want = by_hand(p.f_hz);
        let share = (p.z.norm() / want - 1.0).abs();
        assert!(share < 0.005, "{} Hz: {} not {want}", p.f_hz, p.z.norm());
    }
}

#[test]
fn a_missing_value_is_named_and_nothing_is_calculated() {
    let (mut h, _) = open("missing", 1700.0);
    let mut z = full(&mut h);
    z.dielectric.loss_tangent_ppm = None;
    z.capacitors[1].esl_fh = None;
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    assert!(answer(&mut h).swept.is_none());
    assert!(!has(&h, "Highest "));
    assert!(button(&h).accesskit_node().is_disabled());
    let first = "Loss tangent between the planes missing";
    assert!(has(&h, first));
    let app = h.state_mut();
    let supply = z.supply;
    let e = app.run_impedance(DOC, supply).unwrap_err();
    assert_eq!(e, format!("{first}\nC2: ESL missing"));
    // the capacitor can be left out instead, and the permittivity of the board is no question
    z.dielectric.loss_tangent_ppm = Some(20_000);
    z.capacitors[1].left_out = true;
    state(&mut h, &z);
    calculate(&mut h);
    let swept = answer(&mut h);
    assert_eq!(swept.swept.as_ref().unwrap().capacitors, ["C1", "C3", "C4"]);
}

/// A part that is no capacitor for certain is asked about, one that is not fitted is not calculated.
#[test]
fn every_capacitor_says_how_it_was_known() {
    let (mut h, _) = open("evidence", 1700.0);
    let z = full(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    assert!(has(
        &h,
        "\"10uF\" is a capacitance; its designator starts with C"
    ));
    assert!(has(&h, "C2, C3, C4 (3)"));
    assert!(has(&h, "not fitted, not calculated"));
}

/// Values that change make the result outdated, and the reading of the board is not repeated for them.
#[test]
fn a_changed_value_marks_the_result() {
    let (mut h, _) = open("old", 1700.0);
    let mut z = full(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    let first = answer(&mut h);
    assert!(!has(&h, "Outdated"));
    z.capacitors[0].esr_uohm = Some(50_000);
    state(&mut h, &z);
    assert!(has(&h, "Outdated"));
    calculate(&mut h);
    assert!(!has(&h, "Outdated"));
    let second = answer(&mut h);
    assert!(Arc::ptr_eq(&first.read, &second.read));
    // the target is no part of the numbers
    z.target.step_ua = Some(1_000_000);
    state(&mut h, &z);
    assert!(!has(&h, "Outdated"));
    // a via taken off the board is
    let via = board(&mut h).board.vias().iter().next().unwrap().id;
    assert_eq!(board(&mut h).delete(&[via.into()], "Delete"), 1);
    h.run_steps(6);
    assert!(has(&h, "Outdated"));
}

/// One typed value for a group of equal capacitors is one step of Undo.
#[test]
fn a_value_for_equal_capacitors_is_one_undo_step() {
    let (mut h, _) = open("undo", 1700.0);
    let z = full(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    h.get_by_role_and_label(Role::TextInput, "C2 ESR").focus();
    h.run_steps(3);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    let field = h.get_by_role_and_label(Role::TextInput, "C2 ESR");
    field.type_text("30 mOhm");
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    let esr = |h: &mut H| -> Vec<Option<i64>> {
        let doc = setup(h);
        let z = doc.impedance_of(doc.impedance[0].supply).unwrap();
        z.capacitors.iter().map(|c| c.esr_uohm).collect()
    };
    let new = [5_000, 30_000, 30_000, 30_000].map(Some);
    assert_eq!(esr(&mut h), new);
    assert!(h.state_mut().undo_power_setup(DOC, true));
    h.run_steps(3);
    assert_eq!(setup(&mut h).impedance[0], z);
}

/// Far below everything else the regulator alone is left: 100 mΩ more in its output are 100 mΩ more at the load, on top
/// of the few milliohms of the way through planes and vias.
#[test]
fn a_regulator_holds_the_low_end() {
    let (mut h, _) = open("reg", 1700.0);
    let mut z = full(&mut h);
    z.f_min_hz = Some(10);
    z.f_max_hz = Some(1_000_000);
    let mut low = Vec::new();
    for r_uohm in [10_000, 110_000] {
        z.regulators = vec![OutputModel {
            component: part(&mut h, "U2"),
            r_uohm: Some(r_uohm),
            l_fh: Some(10_000_000),
        }];
        state(&mut h, &z);
        show(&mut h);
        calculate(&mut h);
        let first = answer(&mut h).swept.as_ref().unwrap().sweep.points[0];
        assert_eq!(first.f_hz, 10.0);
        low.push(first.z.re);
    }
    assert!((low[1] - low[0] - 0.1).abs() < 1e-5, "{low:?}");
    assert!((0.010..0.016).contains(&low[0]), "{low:?}");
}

#[test]
fn a_cancelled_run_gives_nothing() {
    let (mut h, _) = open("cancel", 1700.0);
    let z = full(&mut h);
    state(&mut h, &z);
    let doc = setup(&mut h);
    let basis = h.state_mut().power_basis(DOC).unwrap();
    let b = Arc::new(board(&mut h).board.clone());
    let what = || impedance::prepare(&doc, &z, &basis.netlist, &b).unwrap();
    let cancel = AtomicBool::new(true);
    assert!(impedance::calculate(b.clone(), what(), None, &cancel, &|_| {}).is_none());
    // and once the frequencies have begun
    let cancel = AtomicBool::new(false);
    let at_sweep = |s| {
        if s == tr_ui::pdn::run::Stage::Frequencies {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    assert!(impedance::calculate(b.clone(), what(), None, &cancel, &at_sweep).is_none());
    // in the window the panel is ready for the next run
    show(&mut h);
    h.state_mut().run_impedance(DOC, z.supply).unwrap();
    assert!(h.state_mut().cancel_power_analysis());
    h.state_mut().wait_power_analysis(Duration::from_secs(120));
    h.run_steps(4);
    let mut left = h.state().pdn.runs.impedance.values();
    assert!(left.all(|o| o.answer.is_none() && o.error.is_none()));
    assert!(!button(&h).accesskit_node().is_disabled());
}

/// Save and open again: the same values, and the same numbers from them.
#[test]
fn the_setup_comes_back_from_its_file() {
    let (mut h, prj) = open("file", 1700.0);
    let z = full(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    let first = answer(&mut h);
    assert!(h.state_mut().save_power_setup(DOC));
    let mut h = window(&prj, 1700.0);
    assert_eq!(setup(&mut h).impedance, [z]);
    show(&mut h);
    calculate(&mut h);
    let second = answer(&mut h);
    let points = |a: &Answer| a.swept.as_ref().unwrap().sweep.points.clone();
    assert_eq!(points(&first), points(&second));
}

/// Docked beside Properties the panel is about 220 points wide: every field and the button lie within it.
#[test]
fn everything_fits_the_docked_panel() {
    let (mut h, _) = open("narrow", 1280.0);
    let z = full(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    let right = h.ctx.content_rect().right();
    let names = [
        "Target Voltage",
        "Permittivity",
        "C1 Capacitance",
        "To Frequency",
    ];
    for name in names {
        let r = h.get_by_role_and_label(Role::TextInput, name).rect();
        assert!(r.width() > 60.0 && r.right() <= right, "{name} {r:?}");
    }
    assert!(button(&h).rect().right() <= right);
    let chart = h.get_by_label_contains("Impedance over frequency: highest");
    assert!(chart.rect().right() <= right);
}

/// The rail of [`full`] between 100 kHz and 2 MHz: C1 alone is too small at the low end.
fn narrow(h: &mut H) -> ImpedanceInput {
    let mut z = full(h);
    z.f_min_hz = Some(100_000);
    z.f_max_hz = Some(2_000_000);
    z
}

fn press(h: &mut H, label: &str) {
    let of = |h: &H| h.get_by_role_and_label(Role::Button, label).rect();
    h.get_by_role_and_label(Role::Button, label).scroll_to_me();
    h.run_steps(20);
    assert!(of(h).is_positive());
    h.get_by_role_and_label(Role::Button, label).click();
    h.run_steps(3);
}

fn propose(h: &mut H) -> Arc<Proposal> {
    press(h, "Propose Capacitors");
    assert!(h.state_mut().wait_power_analysis(Duration::from_secs(120)));
    h.run_steps(6);
    let at = (DOC.to_string(), net(h, "P3V3"));
    let proposal = h.state().pdn.runs.impedance[&at].proposal.clone();
    proposal.expect("a proposal")
}

/// The place that is not fitted gets the part the search of `tr-pdn-ac` alone picks; nothing on the board or in the
/// setup changes.
#[test]
fn a_proposal_is_that_of_the_search_and_changes_nothing() {
    let (mut h, _) = open("prop", 1700.0);
    let z = narrow(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    let before = (board(&mut h).board.clone(), setup(&mut h));
    let p = propose(&mut h);
    let (input, pdn) = alone(&board(&mut h).board);
    let c5 = input.capacitors.iter().find(|c| c.designator == "C5");
    let c5 = c5.unwrap();
    let part = |name: &str, c_f, esr_ohm, esl_h| Capacitor {
        name: name.into(),
        c_f,
        esr_ohm,
        esl_h,
    };
    let want = tr_pdn_ac::design(&DesignInput {
        pdn,
        target_ohm: 3.3 * 0.05 / 2.0,
        range: SweepRange {
            f_min_hz: 1e5,
            f_max_hz: 2e6,
            per_decade: 100,
        },
        parts: vec![
            part("10 µF like C1", 10e-6, 0.005, 1e-9),
            part("100 nF like C2", 100e-9, 0.02, 0.5e-9),
        ],
        sites: vec![Site {
            name: "C5".into(),
            port: c5.port,
            mount_l_h: c5.mount_l_h,
        }],
        max_added: 1,
    })
    .unwrap();
    assert!(want.met && p.design.met);
    let chosen = |d: &tr_pdn_ac::Design| -> Vec<(String, String)> {
        let steps = d.added.iter();
        steps
            .map(|s| (s.part_name.clone(), s.site_name.clone()))
            .collect()
    };
    assert_eq!(chosen(&p.design), [("10 µF like C1".into(), "C5".into())]);
    assert_eq!(chosen(&want), chosen(&p.design));
    let worst = |d: &tr_pdn_ac::Design| d.after.worst().z.norm();
    assert!((worst(&want) / worst(&p.design) - 1.0).abs() < 1e-9);
    // by hand: two of 10 µF and three of 100 nF at 100 kHz, less the few nanohenries of the way
    let by_hand = 1.0 / (2.0 * std::f64::consts::PI * 1e5 * 20.3e-6);
    assert!((worst(&p.design) / by_hand - 1.0).abs() < 0.05);

    assert!(has(&h, "With 1 capacitor the rail stays below 82.5 mOhm"));
    assert!(has(&h, "1. 10 µF like C1 at C5"));
    assert!(has(&h, "Dashed: with the proposed capacitors"));
    assert!(has(&h, "A proposal only"));
    assert_eq!((board(&mut h).board.clone(), setup(&mut h)), before);
    // a proposal for a new range is not drawn over the curve of the old one
    let mut z = z;
    z.f_max_hz = Some(1_500_000);
    state(&mut h, &z);
    let p = propose(&mut h);
    assert_eq!(p.input.range.f_max_hz, 1.5e6);
    assert!(!has(&h, "Dashed: with the proposed capacitors"));
    calculate(&mut h);
    assert!(has(&h, "Dashed: with the proposed capacitors"));
    // another target needs another search
    z.target.step_ua = Some(1_000_000);
    state(&mut h, &z);
    assert!(has(&h, "changed since this proposal"));
    assert!(!has(&h, "Dashed: with the proposed capacitors"));
}

#[test]
fn what_a_proposal_needs_is_named() {
    let (mut h, _) = open("propneeds", 1700.0);
    let mut z = narrow(&mut h);
    z.target.ripple_ppm = None;
    z.candidates = vec![CandidatePart {
        name: "22u".into(),
        c_ff: Some(22_000_000_000),
        esr_uohm: None,
        esl_fh: Some(500_000),
    }];
    state(&mut h, &z);
    show(&mut h);
    let supply = z.supply;
    let why = |h: &mut H| h.state_mut().run_proposal(DOC, supply).unwrap_err();
    assert_eq!(why(&mut h), "Calculate the impedance first");
    calculate(&mut h);
    let target = "The target needs voltage, ripple and current step";
    assert_eq!(why(&mut h), format!("{target}\n22u: ESR missing"));
    let b = h.get_by_role_and_label(Role::Button, "Propose Capacitors");
    assert!(b.accesskit_node().is_disabled());
    assert!(has(&h, target));
}

/// A capacitor the user calculates without is a free place too.
#[test]
fn a_part_left_out_is_a_free_place() {
    let (mut h, _) = open("propfree", 1700.0);
    let mut z = narrow(&mut h);
    z.capacitors[3].left_out = true;
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    assert!(has(&h, "Free places: C4 (left out), C5 (not fitted)"));
    let p = propose(&mut h);
    let places: Vec<&str> = p.input.sites.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(places, ["C4", "C5"]);
    assert!(p.design.met);
    assert_eq!(p.input.pdn.capacitors.len(), 3);
}

/// `Add Part` and its name, each one step of Undo; a name that is taken is not.
#[test]
fn a_part_to_choose_is_added_and_named() {
    let (mut h, _) = open("propadd", 1700.0);
    let z = narrow(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    let names = |h: &mut H| -> Vec<String> {
        let all = setup(h).impedance[0].candidates.clone();
        all.into_iter().map(|c| c.name).collect()
    };
    press(&mut h, "Add Part");
    press(&mut h, "Add Part");
    assert_eq!(names(&mut h), ["Part 1", "Part 2"]);
    let rename = |h: &mut H, from: &str, to: &str| {
        let field = format!("{from} Name");
        h.get_by_role_and_label(Role::TextInput, &field).focus();
        h.run_steps(3);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run_steps(2);
        h.get_by_role_and_label(Role::TextInput, &field)
            .type_text(to);
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(4);
    };
    rename(&mut h, "Part 2", "22u low ESR");
    assert_eq!(names(&mut h), ["Part 1", "22u low ESR"]);
    rename(&mut h, "Part 1", "22u low ESR");
    assert_eq!(
        names(&mut h),
        ["Part 1", "22u low ESR"],
        "the name is taken"
    );
    assert!(h.state_mut().undo_power_setup(DOC, true));
    assert_eq!(names(&mut h), ["Part 1", "Part 2"]);
}

#[test]
fn a_cancelled_search_gives_nothing() {
    let (mut h, _) = open("propcancel", 1700.0);
    let z = narrow(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    let view = h.state_mut().impedance_now(DOC, z.supply).unwrap();
    let input = view.search.unwrap();
    let cancel = AtomicBool::new(true);
    assert!(proposal::search(input, &cancel, &|_| {}).is_none());
}

/// `Write Report…` gives the page of the impedance alone, with the chart, the target, the proposal and what is assumed.
#[test]
fn the_report_holds_the_rail_and_its_proposal() {
    let (mut h, prj) = open("report", 1700.0);
    let z = narrow(&mut h);
    state(&mut h, &z);
    show(&mut h);
    let e = h.state_mut().write_impedance_report(DOC).unwrap_err();
    assert_eq!(e, "Calculate the impedance first");
    calculate(&mut h);
    propose(&mut h);
    press(&mut h, "Write Report…");
    let dir = prj.with_file_name("Project Outputs for PowerPlanes");
    let page = dir.join("Impedance - PowerPlanes.html");
    let text = std::fs::read_to_string(&page).unwrap();
    for part in [
        "<h1>Impedance – PowerPlanes.PcbDoc</h1>",
        "not yet against a measured board",
        "<h3>P3V3 seen from U1 pin 2</h3>",
        "<td>C1</td><td>10 µF</td>",
        "Proposed capacitors (1)",
        "10 µF like C1",
        "82.50 mΩ",
        "nominal values",
    ] {
        assert!(text.contains(part), "{part}");
    }
    let messages = h.state().messages.join("\n");
    assert!(messages.contains("Impedance - PowerPlanes.html"));
    // a changed value: the old numbers are not written as those of now
    let mut z = z;
    z.capacitors[0].esr_uohm = Some(6_000);
    state(&mut h, &z);
    let e = h.state_mut().write_impedance_report(DOC).unwrap_err();
    assert_eq!(e, "Calculate the impedance first");
}

/// The report of the voltage drop has the same section; a rail that is outdated is named there instead.
#[test]
fn the_power_report_holds_the_impedance_or_says_that_it_is_outdated() {
    let (mut h, _) = open("power-report", 1700.0);
    let mut z = full(&mut h);
    state(&mut h, &z);
    let supply = z.supply;
    for (name, part, field, value) in [
        ("U2", Part::Source, Field::Voltage, 3_300_000),
        ("U1", Part::Load, Field::Current, 2_000_000),
    ] {
        let doc = setup(&mut h);
        let basis = h.state_mut().power_basis(DOC).unwrap();
        let all = candidates(&doc, &basis.netlist);
        let found = all.iter().find(|c| c.component.designator == name);
        let component = found.unwrap().component.clone();
        change(&mut h, Change::AddPart(component, supply, part));
        let doc = setup(&mut h);
        let device = doc.devices.iter().find(|d| d.component.designator == name);
        let id = device.unwrap().id;
        change(&mut h, Change::Value(id, field, Some(value)));
    }
    change(&mut h, Change::Plating(Some(25_000)));
    show(&mut h);
    calculate(&mut h);
    let app = h.state_mut();
    let own = app.write_impedance_report(DOC).unwrap();
    app.run_power_analysis(DOC).unwrap();
    assert!(app.wait_power_analysis(Duration::from_secs(120)));
    let section = |path: PathBuf| {
        let page = std::fs::read_to_string(path).unwrap();
        let part = page
            .split("<h2>Impedance</h2>")
            .nth(1)
            .expect("the section");
        part.split("<h2>").next().unwrap().to_string()
    };
    let both = section(app.write_power_report(DOC).unwrap());
    assert!(both.contains("<h3>P3V3 seen from U1 pin 2</h3>"));
    assert_eq!(both, section(own));
    z.capacitors[0].esr_uohm = Some(6_000);
    state(&mut h, &z);
    h.state_mut().pdn.panel.step = Step::Results;
    h.run_steps(6);
    press(&mut h, "Write Report…");
    let messages = h.state().messages.join("\n");
    assert!(messages.contains("Impedance of P3V3: outdated and not in the report"));
    let later = section(h.state_mut().write_power_report(DOC).unwrap());
    assert!(later.contains("Not in this report: P3V3."));
    assert!(!later.contains("seen from U1"));
}

/// Looking at a setup changes nothing in it, also when it holds an entry without a value.
#[test]
fn an_empty_entry_of_the_file_stays() {
    let (mut h, _) = open("empty", 1700.0);
    let mut z = full(&mut h);
    let c5 = part(&mut h, "C5");
    z.capacitors.push(CapacitorValues {
        esr_uohm: None,
        esl_fh: None,
        ..values(c5, 1, 1)
    });
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    h.run_steps(10);
    assert_eq!(setup(&mut h).impedance, [z]);
}

#[test]
fn the_load_is_no_regulator() {
    let (mut h, _) = open("both", 1700.0);
    let mut z = full(&mut h);
    z.regulators = vec![OutputModel {
        component: part(&mut h, "U1"),
        r_uohm: Some(10_000),
        l_fh: Some(10_000_000),
    }];
    state(&mut h, &z);
    let e = h.state_mut().run_impedance(DOC, z.supply).unwrap_err();
    assert_eq!(e, "U1 is the load and a regulator: remove one of them");
}

/// In a low panel the button is far below the chart: a new result comes into view.
#[test]
fn a_new_result_comes_into_view() {
    let (mut h, _) = open("view", 1280.0);
    h.set_size(egui::vec2(1280.0, 700.0));
    let mut z = full(&mut h);
    state(&mut h, &z);
    show(&mut h);
    calculate(&mut h);
    h.get_by_role_and_label(Role::TextInput, "To Frequency")
        .scroll_to_me();
    h.run_steps(30);
    let chart = |h: &H| {
        h.get_by_label_contains("Impedance over frequency: highest")
            .rect()
    };
    let foot = button(&h).rect().top();
    assert!(chart(&h).bottom() < 100.0, "{:?}", chart(&h));
    z.capacitors[0].esr_uohm = Some(6_000);
    state(&mut h, &z);
    calculate(&mut h);
    h.run_steps(30);
    let r = chart(&h);
    assert!(r.top() > 60.0 && r.bottom() < foot + r.height(), "{r:?}");
}
