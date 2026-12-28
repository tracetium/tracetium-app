//! The Power Analysis panel by itself (docs/pdn-ui.md, sections 3.2 to 3.4), on a synthetic design with three supply
//! levels: every acceptance line of the tables of nets, devices and limits. The panel is drawn and its changes are
//! made as the application does it; `pdn_app.rs` tests the panel inside the application.
use std::sync::Arc;

use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::our_id::SeededIds;
use tr_pdn_tree::problem;
use tr_pdn_tree::propose::{propose, Design, Options};
use tr_pdn_tree::settings::{Detail, DeviceKind, Limit, LoadCurrent, NetRole, PowerNetwork};
use tr_ui::pdn::change::Change;
use tr_ui::pdn::panel::{self, Cmd, Panel};
use tr_ui::pdn::setup::Basis;
use tr_ui::pdn::view::{Step, View, NAME_ONLY};

#[path = "../../../tr-pdn-tree/tests/it/sample.rs"]
#[allow(dead_code)]
mod sample;

/// The panel with a setup; the changes it asks for are made, the other commands kept.
struct Bench {
    panel: Panel,
    doc: PowerNetwork,
    basis: Arc<Basis>,
    ids: SeededIds,
    cmds: Vec<Cmd>,
    /// Number of changes made, each of them one undo step.
    changes: usize,
}

type H = Harness<'static, Bench>;

fn basis() -> Basis {
    let s = sample::three_levels(str::to_string);
    let classes = [("PowerNets".to_string(), vec!["SCL".to_string()])];
    let proposals = propose(
        Design {
            netlist: &s.netlist,
            sheets: &s.inputs(),
            net_classes: &classes,
        },
        &Options::default(),
    );
    let mut b = Basis::default();
    b.board_nets = s.netlist.nets.iter().map(|n| n.name.clone()).collect();
    b.layers = vec![("Top".into(), 35_000), ("Bottom".into(), 35_000)];
    b.netlist = Arc::new(s.netlist);
    b.proposals = proposals;
    b
}

fn bench(basis: Basis, taken: &[(&str, NetRole)]) -> H {
    let mut ids = SeededIds::new(7);
    let mut doc = PowerNetwork::new(&mut ids);
    let nets = taken.iter().map(|(n, r)| (n.to_string(), *r)).collect();
    Change::Take(nets)
        .apply(&mut doc, &basis, &mut ids)
        .unwrap();
    let b = Bench {
        panel: Panel::default(),
        doc,
        basis: Arc::new(basis),
        ids,
        cmds: Vec::new(),
        changes: 0,
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1100.0, 900.0))
        .build_ui_state(
            |ui, b: &mut Bench| {
                let v = View::new("Board.PcbDoc", b.doc.clone(), b.basis.clone());
                for c in panel::show(ui, &mut b.panel, &v, None, Default::default()) {
                    match c {
                        Cmd::Change(c) => {
                            c.apply(&mut b.doc, &b.basis, &mut b.ids).unwrap();
                            b.doc.validate().unwrap();
                            b.changes += 1;
                        }
                        other => b.cmds.push(other),
                    }
                }
            },
            b,
        );
    h.run();
    h
}

const RAILS: [(&str, NetRole); 3] = [
    ("RET", NetRole::Ground),
    ("MAIN", NetRole::Supply),
    ("CORE", NetRole::Supply),
];

fn press(h: &mut H, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    h.run();
}

/// Text of the hover window of a button.
fn hover(h: &mut H, role: Role, label: &str) {
    h.get_by_role_and_label(role, label).hover();
    h.run_steps(60);
}

fn has(h: &H, text: &str) -> bool {
    h.query_by_label_contains(text).is_some()
}

/// Types into a field and leaves it with Enter.
fn enter(h: &mut H, field: &str, text: &str) {
    h.get_by_role_and_label(Role::TextInput, field).focus();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    match text.is_empty() {
        true => h.key_press(egui::Key::Delete),
        false => h
            .get_by_role_and_label(Role::TextInput, field)
            .type_text(text),
    }
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
}

fn field(h: &H, name: &str) -> String {
    let n = h.get_by_role_and_label(Role::TextInput, name);
    n.accesskit_node().value().unwrap_or_default()
}

/// Opens a list and takes an entry.
fn choose(h: &mut H, list: &str, entry: &str) {
    h.get_by_role_and_label(Role::ComboBox, list).click();
    h.run();
    pick(h, entry);
}

/// The entry of an open list or menu: drawn last, so above what the panel shows with the same text.
fn pick(h: &mut H, entry: &str) {
    h.query_all_by_label(entry)
        .rfind(|n| n.accesskit_node().role() != Role::ComboBox)
        .unwrap()
        .click();
    h.run_steps(8);
}

fn ready(h: &H) -> bool {
    let run = h.get_by_role_and_label(Role::Button, "Run Analysis");
    !run.accesskit_node().is_disabled()
}

fn step(h: &mut H, name: &str) {
    h.get_by_label(name).click();
    h.run();
}

/// R1: the reason of a net class is shown; a name alone ticks nothing and asks to confirm.
#[test]
fn nets_are_listed_with_their_reason_and_a_name_alone_is_not_ticked() {
    let mut h = bench(basis(), &[]);
    assert!(has(&h, "PowerNets"), "the net class of SCL");
    assert!(h.query_by_label(NAME_ONLY).is_some());
    // nothing is ticked before the user says so
    assert_eq!(h.state().doc.nets.len(), 0);
    let tick = "Tick ";
    h.get_by_label_contains(tick).click();
    h.run();
    let doc = &h.state().doc;
    let role = |n: &str| doc.nets.iter().find(|x| x.net == n).map(|x| x.role);
    assert_eq!(role("CORE"), Some(NetRole::Supply));
    assert_eq!(role("RET"), Some(NetRole::Ground), "its symbol says so");
    assert_eq!(role("VCC"), None);
    assert_eq!(h.state().changes, 1);
}

/// A ground net drawn with the bar symbol of a supply is not taken as a supply.
#[test]
fn a_ground_name_with_a_supply_symbol_is_left_to_the_user() {
    let mut d = sample::Draw::new();
    let on = [("1", sample::POWER, sample::Port("GND", sample::BAR))];
    d.part("U1", "", &on);
    let s = sample::Sample::of(vec![d]);
    let mut b = Basis::default();
    b.proposals = propose(
        Design {
            netlist: &s.netlist,
            sheets: &s.inputs(),
            net_classes: &[],
        },
        &Options::default(),
    );
    b.netlist = Arc::new(s.netlist);
    let v = View::new("B", PowerNetwork::new(&mut SeededIds::new(1)), Arc::new(b));
    let gnd = v.nets.iter().find(|n| n.net == "GND").unwrap();
    assert_eq!((gnd.role, gnd.sure), (NetRole::Ground, false));
}

/// R2: typing filters the list, Enter takes the first hit.
#[test]
fn add_net_searches_and_enter_ticks_the_first_hit() {
    let mut h = bench(basis(), &[]);
    press(&mut h, "Add Net…");
    assert!(h.query_by_label("Take SCL").is_some());
    let field = h.get_by_role_and_label(Role::TextInput, "Net:");
    assert!(field.is_focused());
    // Enter without a text takes nothing and leaves the search open
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert_eq!(h.state().doc.nets.len(), 0);
    let field = h.get_by_role_and_label(Role::TextInput, "Net:");
    assert!(field.is_focused());
    field.type_text("cor");
    h.run();
    assert!(h.query_by_label("Take SCL").is_none());
    assert!(h.query_by_label("Take CORE").is_some());
    assert!(h.query_by_label("Take CORE_A").is_some());
    h.key_press(egui::Key::Enter);
    h.run();
    let nets: Vec<_> = h.state().doc.nets.iter().map(|n| &n.net).collect();
    assert_eq!(nets, ["CORE"]);
    assert!(
        h.query_by_label("Take CORE_A").is_none(),
        "the search closed"
    );
}

/// R3: a design that proposes nothing.
#[test]
fn an_empty_table_says_so_and_offers_add_net() {
    let mut b = basis();
    b.proposals = Default::default();
    let h = bench(b, &[]);
    assert!(h.query_by_label("No power nets chosen").is_some());
    assert!(h
        .query_by_role_and_label(Role::Button, "Add Net…")
        .is_some());
}

/// R4: a supply without a return blocks the run by name; choosing a return enables it. The return is 0 V.
#[test]
fn a_supply_without_a_return_blocks_the_run() {
    let mut h = complete();
    assert!(ready(&h));
    step(&mut h, "1 Rails");
    assert!(h
        .query_by_role_and_label(Role::Button, "Choose Return Net…")
        .is_none());
    h.get_by_role_and_label(Role::CheckBox, "RET").click();
    h.run();
    assert!(!ready(&h));
    hover(&mut h, Role::Button, "Run Analysis");
    assert!(has(&h, "MAIN has no return net") && has(&h, "CORE has no return net"));
    press(&mut h, "Choose Return Net…");
    h.get_by_role_and_label(Role::TextInput, "Return net:")
        .type_text("ret");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(!has(&h, "has no return net"));
    assert!(h
        .query_by_label("Voltages are counted from RET (0 V).")
        .is_some());
    assert!(h.query_by_label("0 V").is_some());
}

/// J1 12 V – F1 – U1 5 V – U2 3.3 V – U3 1 A, made in the panel.
fn complete() -> H {
    let nets = ["VIN_RAW", "MAIN", "CORE"].map(|n| (n, NetRole::Supply));
    let mut h = bench(basis(), &[&[("RET", NetRole::Ground)], &nets[..]].concat());
    step(&mut h, "2 Sources and Loads");
    add(&mut h, "J1", "Voltage Source");
    enter(&mut h, "J1 Voltage", "12");
    add(&mut h, "F1", "Resistor");
    enter(&mut h, "F1 Resistance", "10 mOhm");
    for (part, v, efficiency) in [("U1", "5", "80"), ("U2", "3.3 V", "90 %")] {
        choose(&mut h, &format!("Kind of {part}"), "Regulator");
        enter(&mut h, &format!("{part} Output voltage"), v);
        enter(&mut h, &format!("{part} Efficiency"), efficiency);
    }
    enter(&mut h, "U3 Current", "1 A");
    h
}

/// `Add … as` a kind, from the list of the other parts.
fn add(h: &mut H, part: &str, kind: &str) {
    press(h, &format!("Add {part} as"));
    pick(h, kind);
}

/// The device of a component.
fn kind(h: &H, part: &str) -> DeviceKind {
    let mut all = h.state().doc.devices.iter();
    let d = all.find(|d| d.component.designator == part);
    d.unwrap_or_else(|| panic!("{part} is no device"))
        .kind
        .clone()
}

fn current(h: &H, part: &str) -> Option<i64> {
    match kind(h, part) {
        DeviceKind::Load {
            current: LoadCurrent::Total(ua),
            ..
        } => ua,
        other => panic!("{part}: {other:?}"),
    }
}

/// D1: source, regulator, load from top to bottom, each level further to the right.
#[test]
fn the_tree_shows_the_levels_in_order() {
    let h = complete();
    let at = |part: &str| {
        let r = h.get_by_label(part).rect();
        (r.top(), r.left())
    };
    let row = ["J1", "F1", "U1", "U2", "U3"].map(at);
    for (above, below) in row.iter().zip(&row[1..]) {
        assert!(above.0 < below.0 && above.1 < below.1, "{row:?}");
    }
    // the voltage of each rail stands in its row
    for volts in ["12 V", "5 V", "3.3 V"] {
        assert!(h.query_all_by_label(volts).next().is_some(), "{volts}");
    }
}

/// D2: the fields follow the kind, and `Ignored` is one of the list.
#[test]
fn the_kind_decides_the_fields() {
    let mut h = bench(basis(), &RAILS);
    step(&mut h, "2 Sources and Loads");
    let fields = |h: &H, part: &str| -> Vec<String> {
        h.query_all_by_role(Role::TextInput)
            .filter_map(|n| n.accesskit_node().label())
            .filter_map(|l| l.strip_prefix(&format!("{part} ")).map(str::to_string))
            .collect()
    };
    choose(&mut h, "Kind of U3", "Voltage Source");
    assert_eq!(fields(&h, "U3"), ["Voltage", "Resistance", "Can deliver"]);
    choose(&mut h, "Kind of U3", "Load");
    assert_eq!(fields(&h, "U3"), ["Current"]);
    choose(&mut h, "Kind of U2", "Regulator");
    let regulator = ["Output voltage", "Efficiency", "Resistance", "Can deliver"];
    assert_eq!(fields(&h, "U2"), regulator);
    choose(&mut h, "Losses of U2", "Linear");
    assert_eq!(fields(&h, "U2")[1], "Own consumption");
    add(&mut h, "FB1", "Resistor");
    assert_eq!(fields(&h, "FB1"), ["Resistance"]);
    choose(&mut h, "Kind of FB1", "Series Element");
    assert_eq!(fields(&h, "FB1"), ["Resistance", "Fixed drop"]);
    // a drop below zero would make voltage out of nothing
    enter(&mut h, "FB1 Fixed drop", "-0.7");
    assert!(has(&h, "-0.7 is below 0"));
    let DeviceKind::Series { v_drop_uv, .. } = kind(&h, "FB1") else {
        panic!("a series part")
    };
    assert_eq!(v_drop_uv, None);
    choose(&mut h, "Kind of U3", "Ignored");
    assert!(fields(&h, "U3").is_empty());
    assert_eq!(h.state().doc.ignored.len(), 1);
    choose(&mut h, "Kind of U3", "Load");
    assert_eq!(fields(&h, "U3"), ["Current"]);
    assert_eq!(h.state().doc.ignored, []);
}

/// D3: units are read, and a text that is no value keeps the old one and says why.
#[test]
fn values_take_units_and_a_wrong_text_keeps_the_old_value() {
    let mut h = bench(basis(), &RAILS);
    step(&mut h, "2 Sources and Loads");
    let before = h.state().changes;
    enter(&mut h, "U3 Current", "350mA");
    assert_eq!(current(&h, "U3"), Some(350_000));
    assert_eq!(h.state().changes, before + 1, "one step for one edit");
    enter(&mut h, "U3 Current", "abc");
    assert_eq!(current(&h, "U3"), Some(350_000));
    assert!(has(&h, "U3 Current: "), "the reason is shown");
    assert_eq!(field(&h, "U3 Current"), "350 mA");
    enter(&mut h, "U3 Current", "2.5 A");
    assert_eq!(current(&h, "U3"), Some(2_500_000));
    assert!(!has(&h, "U3 Current: "));
    enter(&mut h, "U3 Current", "-1");
    assert_eq!(current(&h, "U3"), Some(2_500_000));
    enter(&mut h, "U3 Current", "2.5");
    assert_eq!(current(&h, "U3"), Some(2_500_000));
    add(&mut h, "FB1", "Resistor");
    enter(&mut h, "FB1 Resistance", "10 mOhm");
    let DeviceKind::Series { r_uohm, .. } = kind(&h, "FB1") else {
        panic!("a series part")
    };
    assert_eq!(r_uohm, Some(10_000));
}

/// D4: a load without a current is marked, stays without one and blocks the run by name.
#[test]
fn a_load_without_a_current_blocks_the_run_and_is_never_zero() {
    let mut h = complete();
    assert!(ready(&h));
    enter(&mut h, "U3 Current", "");
    assert_eq!(current(&h, "U3"), None);
    assert!(h.query_by_label("Current missing").is_some());
    let open = h.query_all_by_label_contains("+ unknown").count();
    assert!(open >= 1, "the total says that it is not whole");
    assert!(!ready(&h));
    hover(&mut h, Role::Button, "Run Analysis");
    // the line at the foot of the panel and the hover text
    let named = h.query_all_by_label_contains("U3: Current missing").count();
    assert_eq!(named, 2);
    // a current of 0 is an answer of the user, not a gap
    enter(&mut h, "U3 Current", "0");
    assert_eq!(current(&h, "U3"), Some(0));
    assert!(ready(&h));
    press(&mut h, "Run Analysis");
    assert_eq!(h.state().cmds, [Cmd::Run]);
}

/// D5: the total below a rail follows an edit in the next frame, and is compared with what the source can give.
#[test]
fn the_total_of_a_rail_follows_an_edit() {
    let mut h = complete();
    assert!(has(&h, "Loads 1 A"));
    enter(&mut h, "U3 Current", "2 A");
    assert!(has(&h, "Loads 2 A"));
    enter(&mut h, "U2 Can deliver", "3 A");
    assert!(h.query_by_label("Loads 2 A of 3 A").is_some());
    // through both regulators: 3.3 V · 2 A / 90 % = 7.334 W; / 80 % = 9.167 W from 12 V
    let v = View::new("B", h.state().doc.clone(), h.state().basis.clone());
    let raw = v.doc.nets.iter().find(|n| n.net == "VIN_RAW").unwrap().id;
    let ua = v.draws[&raw].ua;
    assert!((763_800..764_100).contains(&ua), "{ua}");
}

/// D7: the right-click menu of a row.
#[test]
fn the_menu_of_a_device_row_selects_sets_and_ignores() {
    let mut h = bench(basis(), &RAILS);
    step(&mut h, "2 Sources and Loads");
    let menu = |h: &mut H, entry: &str| {
        h.get_by_label("U3").click_secondary();
        h.run();
        press(h, entry);
    };
    menu(&mut h, "Select on Board");
    let Some(Cmd::Select(c, pins)) = h.state().cmds.first() else {
        panic!("{:?}", h.state().cmds)
    };
    assert_eq!(
        (c.designator.as_str(), &pins[..]),
        ("U3", &["1".into(), "2".into()][..])
    );
    menu(&mut h, "Set Current…");
    let current = h.get_by_role_and_label(Role::TextInput, "U3 Current");
    assert!(current.is_focused());
    menu(&mut h, "Ignore Device");
    assert_eq!(h.state().doc.ignored[0].designator, "U3");
    assert!(h
        .query_by_role_and_label(Role::TextInput, "U3 Current")
        .is_none());
}

/// L1, L1a, L1b: three estimates with their source; a typed value or `Confirm` ends the mark of that field only; an
/// emptied field is not checked.
#[test]
fn limits_start_as_estimates_that_say_where_they_come_from() {
    let mut h = complete();
    step(&mut h, "3 Limits");
    let shown = [
        "Allowed drop",
        "Allowed current density",
        "Allowed via current",
    ];
    let values = shown.map(|f| field(&h, f));
    assert_eq!(values, ["2.5 %", "30 A/mm²", "800 mA"]);
    assert_eq!(h.query_all_by_label("Estimate").count(), 3);
    h.query_all_by_label("Estimate").next().unwrap().hover();
    h.run_steps(60);
    assert!(has(&h, "SPRAC76"), "the hover text names the source");
    let limits = |h: &H| h.state().doc.limits.entries().map(|(_, l)| l);
    let first = limits(&h);
    enter(&mut h, "Allowed drop", "3");
    assert_eq!(limits(&h), [Limit::Set(30_000), first[1], first[2]]);
    h.query_all_by_label("Confirm").next().unwrap().click();
    h.run();
    assert_eq!(limits(&h)[1], Limit::Set(first[1].value().unwrap()));
    assert_eq!(h.query_all_by_label("Estimate").count(), 1);
    enter(&mut h, "Allowed drop", "");
    assert_eq!(limits(&h)[0], Limit::Off);
    assert!(h.query_by_label("No limit").is_some());
    assert!(ready(&h), "a limit that is off stops nothing");
    h.get_by_role_and_label(Role::TextInput, "Allowed drop")
        .click_secondary();
    h.run();
    press(&mut h, "Reset to Estimate");
    assert_eq!(limits(&h)[0], first[0]);
    assert_eq!(field(&h, "Allowed drop"), "2.5 %");
}

/// L2, L5: the temperature is assumed until it is given; both reach the problem of the solver.
#[test]
fn temperature_and_detail_reach_the_problem() {
    let mut h = complete();
    step(&mut h, "3 Limits");
    assert_eq!(field(&h, "Copper temperature"), "20 °C");
    assert!(h.query_by_label("assumed").is_some());
    let cold = problem::material(&h.state().doc.copper);
    enter(&mut h, "Copper temperature", "80");
    assert!(h.query_by_label("assumed").is_none());
    let hot = problem::material(&h.state().doc.copper);
    assert_ne!(format!("{cold:?}"), format!("{hot:?}"));
    let edge = |h: &H| problem::mesh(h.state().doc.detail).max_edge_m;
    let normal = edge(&h);
    h.get_by_label("Fine").click();
    h.run();
    assert_eq!(h.state().doc.detail, Detail::Fine);
    let fine = edge(&h);
    h.get_by_label("Coarse").click();
    h.run();
    assert!(fine < normal && normal < edge(&h));
}

/// L3: a layer without a thickness blocks the run by name and offers the layer stack.
#[test]
fn a_layer_without_a_thickness_blocks_the_run() {
    let mut h = complete();
    let mut b = basis();
    b.layers[1].1 = 0;
    h.state_mut().basis = Arc::new(b);
    h.run();
    assert!(!ready(&h));
    assert!(h
        .query_by_label("Bottom: copper thickness missing")
        .is_some());
    step(&mut h, "3 Limits");
    assert!(h
        .query_by_label("35 um")
        .or(h.query_by_label("35 µm"))
        .is_some());
    press(&mut h, "Layer Stack…");
    assert_eq!(h.state().cmds, [Cmd::LayerStack]);
}

/// L4: the plating is asked for only when a ticked net has a plated hole.
#[test]
fn missing_plating_blocks_only_with_a_hole_on_a_ticked_net() {
    let mut h = complete();
    let mut b = basis();
    b.plated_nets = ["SCL".to_string()].into();
    h.state_mut().basis = Arc::new(b);
    h.run();
    assert!(ready(&h), "no hole on a ticked net");
    let mut b = basis();
    b.plated_nets = ["CORE".to_string()].into();
    h.state_mut().basis = Arc::new(b);
    h.run();
    assert!(!ready(&h));
    assert!(has(&h, "Via plating missing: CORE"));
    step(&mut h, "3 Limits");
    enter(&mut h, "Via plating", "25");
    assert!(ready(&h));
    assert_eq!(h.state().doc.copper.plating_nm, Some(25_000));
}

/// The way through: each step leads to the next one, and the line of what is missing goes to its step.
#[test]
fn the_steps_lead_on() {
    let mut h = bench(basis(), &RAILS);
    press(&mut h, "Next: Sources and Loads");
    assert_eq!(h.state().panel.step, Step::Devices);
    press(&mut h, "Next: Limits");
    assert_eq!(h.state().panel.step, Step::Limits);
    h.get_by_label_contains("more)").click();
    h.run();
    assert_eq!(h.state().panel.step, Step::Devices);
    assert!(h.query_by_label(panel::DC_ONLY).is_some());
}
