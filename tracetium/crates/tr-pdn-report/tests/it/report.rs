//! The report page on a small synthetic result: a 3.3 V rail on two layers with one via, and its ground return.

use std::collections::BTreeMap;

use tr_pdn::*;
use tr_pdn_report::{file_name, html, LimitBases, LimitBasis, ReportInfo};

const MM: f64 = 1e-3;
pub(crate) const ESTIMATE: &str = "Estimate - change it to the value of your design";

pub(crate) fn key(s: &str) -> NetKey {
    NetKey(s.into())
}

fn at(net: &str, layer: u32, x: f64, y: f64) -> Location {
    Location {
        net: key(net),
        layer: LayerIndex(layer),
        at: Point::new(x * MM, y * MM),
    }
}

fn ends(net: &str, pins: &[(&str, &str)]) -> DeviceTerminal {
    DeviceTerminal {
        net: key(net),
        pins: pins.iter().map(|(c, p)| PinRef::new(*c, *p)).collect(),
    }
}

/// Copper of `net` on `layers`, a 20 x 2 mm strip each.
fn copper(net: &str, layers: &[u32], barrels: Vec<Barrel>) -> NetCopper {
    NetCopper {
        net: key(net),
        areas: layers
            .iter()
            .map(|l| LayerCopper {
                layer: LayerIndex(*l),
                polys: vec![Poly::rect(
                    Point::new(0.0, 0.0),
                    Point::new(20.0 * MM, 2.0 * MM),
                )],
            })
            .collect(),
        barrels,
        terminals: vec![],
    }
}

pub(crate) fn problem() -> DcProblem {
    let via = |id: &str, x: f64| Barrel {
        id: id.into(),
        at: Point::new(x * MM, MM),
        drill_m: 0.3 * MM,
        plating_m: 25e-6,
        from: LayerIndex(0),
        to: LayerIndex(1),
    };
    let layer = |index, z_m| CopperLayer {
        index: LayerIndex(index),
        thickness_m: 35e-6,
        z_m,
    };
    DcProblem {
        layers: vec![layer(0, 1.5 * MM), layer(1, 0.0)],
        nets: vec![
            copper(
                "net:1",
                &[0, 1],
                vec![via("via:7", 9.0), via("via:8", 11.0)],
            ),
            copper("net:12", &[1], vec![]),
        ],
        devices: vec![
            Device {
                id: DeviceId("PS1".into()),
                kind: DeviceKind::VoltageSource {
                    v: 3.3,
                    r_out: 0.0,
                    pos: ends("net:1", &[("J1", "1")]),
                    neg: ends("net:12", &[("J1", "2")]),
                },
            },
            Device {
                id: DeviceId("LOAD1".into()),
                kind: DeviceKind::CurrentSink {
                    i: 2.0,
                    pos: ends("net:1", &[("U1", "1"), ("U1", "3")]),
                    neg: ends("net:12", &[("U1", "2")]),
                },
            },
        ],
        material: Material::annealed_copper(20.0),
        mesh: MeshSettings {
            max_edge_m: 0.5 * MM,
            min_edge_m: 0.05 * MM,
        },
        limits: Limits {
            max_drop_fraction: Some(0.025),
            max_current_density: Some(30e6),
            max_barrel_current: Some(0.8),
        },
    }
}

/// Field of a 20 x 2 mm strip with a voltage falling from `v0` to `v1` and the densities of its two triangles.
fn field(net: &str, layer: u32, v0: f64, v1: f64, j: [f64; 2]) -> LayerField {
    LayerField {
        net: key(net),
        layer: LayerIndex(layer),
        nodes: vec![
            Point::new(0.0, 0.0),
            Point::new(20.0 * MM, 0.0),
            Point::new(20.0 * MM, 2.0 * MM),
            Point::new(0.0, 2.0 * MM),
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        voltage: vec![v0, v1, v1, v0],
        current_density: vec![[j[0], 0.0], [j[1], 0.0]],
    }
}

/// The return pin of J1 at 0 V; `target`: what J1 delivers against it.
fn from_j1(target: f64, role: RailRole) -> RailReference {
    RailReference {
        device: DeviceId("PS1".into()),
        terminal: ends("net:12", &[("J1", "2")]),
        voltage: 0.0,
        target,
        role,
    }
}

pub(crate) fn result() -> DcResult {
    let pin = |net: &str, c: &str, p: &str, voltage, current| PinResult {
        pin: PinRef::new(c, p),
        net: key(net),
        voltage,
        current,
    };
    let barrel = |id: &str, current| BarrelResult {
        id: id.into(),
        net: key("net:1"),
        current,
        voltage_drop: 0.000_9,
    };
    DcResult {
        fields: vec![
            field("net:1", 0, 3.3, 3.25, [28e6, 45e6]),
            field("net:1", 1, 3.25, 3.2, [28e6, 28e6]),
            field("net:12", 1, 0.0, 0.013, [5e6, 5e6]),
        ],
        pins: vec![
            pin("net:1", "J1", "1", 3.3, -2.0),
            pin("net:1", "U1", "1", 3.2, 1.25),
            pin("net:1", "U1", "3", 3.21, 0.75),
            pin("net:12", "J1", "2", 0.0, 2.0),
            pin("net:12", "U1", "2", 0.013, -2.0),
        ],
        barrels: vec![barrel("via:7", 0.75), barrel("via:8", 1.25)],
        rails: vec![
            RailResult {
                net: key("net:12"),
                nominal: 0.0,
                worst_drop: 0.013,
                worst_at: at("net:12", 1, 20.0, 1.0),
                copper_power: 0.026,
                limit_basis: 3.3,
                measured_from: vec![from_j1(0.0, RailRole::Return)],
            },
            RailResult {
                net: key("net:1"),
                nominal: 3.3,
                worst_drop: 0.1,
                worst_at: at("net:1", 1, 20.0, 1.0),
                copper_power: 0.17,
                limit_basis: 3.3,
                measured_from: vec![from_j1(3.3, RailRole::Output)],
            },
        ],
        violations: vec![
            Violation {
                kind: ViolationKind::VoltageDrop,
                at: at("net:1", 1, 20.0, 1.0),
                value: 0.1 / 3.3,
                limit: 0.025,
            },
            Violation {
                kind: ViolationKind::BarrelCurrent,
                at: at("net:1", 0, 11.0, 1.0),
                value: 1.25,
                limit: 0.8,
            },
        ],
        assumptions: vec![Assumption::new(
            Assumption::PIN_CURRENT_SHARED,
            "device LOAD1: the current of its 2 pins on net net:1 is shared by the copper, net:12 has one pin",
        )],
        residual: 3.2e-11,
    }
}

fn estimate() -> LimitBasis {
    LimitBasis::Estimate {
        reason: "a general value".into(),
    }
}

pub(crate) fn info() -> ReportInfo {
    ReportInfo {
        board: "Main.PcbDoc".into(),
        project: "Demo".into(),
        date: "2026-12-23 15:00".into(),
        version: "0.8.0".into(),
        detail: "Normal".into(),
        outdated: false,
        origin: Point::new(-10.0 * MM, 0.0),
        net_names: BTreeMap::from([
            (key("net:1"), "P3V3".to_string()),
            (key("net:12"), "GND".to_string()),
        ]),
        layer_names: vec!["Top Layer".into(), "Bottom Layer".into()],
        limits: LimitBases {
            drop: estimate(),
            current_density: estimate(),
            barrel_current: estimate(),
        },
        temperature_assumed: true,
    }
}

pub(crate) fn confirmed() -> ReportInfo {
    ReportInfo {
        limits: LimitBases {
            drop: LimitBasis::Confirmed,
            current_density: LimitBasis::Confirmed,
            barrel_current: LimitBasis::Confirmed,
        },
        temperature_assumed: false,
        ..info()
    }
}

/// The page from the heading `from` up to the next heading of the same level.
pub(crate) fn section<'a>(page: &'a str, from: &str) -> &'a str {
    let start = page
        .find(&format!("<h2>{from}"))
        .unwrap_or_else(|| panic!("no section {from}"));
    let end = page[start + 4..]
        .find("<h2>")
        .map_or(page.len(), |e| start + 4 + e);
    &page[start..end]
}

/// The table row that holds `cell`.
pub(crate) fn row<'a>(part: &'a str, cell: &str) -> &'a str {
    part.split("<tr>")
        .find(|r| r.contains(cell))
        .unwrap_or_else(|| panic!("no row with {cell}"))
}

#[test]
fn all_sections_are_present_in_the_designed_order() {
    let page = html(&problem(), &result(), &info());
    let mut from = 0;
    for heading in [
        "<h2>Result per rail</h2>",
        "<h2>Violations (2)</h2>",
        "<h2>Maps</h2>",
        "<h3>Voltage</h3>",
        "<h3>Drop</h3>",
        "<h3>Current density</h3>",
        "<h2>Tables</h2>",
        "<h3>Pins</h3>",
        "<h3>Vias</h3>",
        "<h2>Inputs</h2>",
        "<h2>Limits</h2>",
        "<h2>Assumptions (5)</h2>",
        "<h2>Detail and residual</h2>",
        "<h2>Version</h2>",
    ] {
        from += page[from..]
            .find(heading)
            .unwrap_or_else(|| panic!("{heading} is missing or out of order"));
    }
    // one picture per map kind, net and layer
    assert_eq!(page.matches("data:image/png;base64,").count(), 9);
    // three limits, the temperature and the solver's own assumption
    assert_eq!(section(&page, "Assumptions").matches("<tr><td>").count(), 5);
}

#[test]
fn the_words_for_an_estimate_appear_once_per_unconfirmed_limit_and_only_there() {
    let (p, r) = (problem(), result());
    let count = |i: &ReportInfo| html(&p, &r, i).matches(ESTIMATE).count();
    assert_eq!(count(&info()), 3);
    assert_eq!(count(&confirmed()), 0);

    let mut one = confirmed();
    one.limits.current_density = estimate();
    let page = html(&p, &r, &one);
    assert_eq!(page.matches(ESTIMATE).count(), 1);
    assert!(row(section(&page, "Limits"), "Allowed current density").contains(ESTIMATE));
    assert!(row(section(&page, "Limits"), "Allowed drop").contains("Set by the user"));

    // a limit that is not set is no estimate, whatever its basis says
    let mut open = p.clone();
    open.limits.max_drop_fraction = None;
    assert_eq!(html(&open, &r, &info()).matches(ESTIMATE).count(), 2);
}

#[test]
fn assumed_inputs_and_estimated_limits_are_listed_as_assumptions() {
    let assumed = html(&problem(), &result(), &info());
    let part = section(&assumed, "Assumptions");
    assert!(part.contains("Copper temperature 20 °C (assumed)"));
    assert!(part.contains("Allowed drop 2.5 % (estimate)"));
    assert!(part.contains("Allowed current density 30 A/mm² (estimate)"));
    assert!(part.contains("Allowed via current 0.8 A (estimate)"));
    assert!(section(&assumed, "Inputs").contains("20 °C (assumed)"));

    let known = html(&problem(), &result(), &confirmed());
    assert!(section(&known, "Assumptions").contains("(1)"));
    assert!(!known.contains("(assumed)") && !known.contains("(estimate)"));
}

#[test]
fn an_estimate_that_the_settings_report_too_gets_one_row() {
    let (p, mut r) = (problem(), result());
    let rows = |r: &DcResult, i: &ReportInfo| {
        let page = html(&p, r, i);
        section(&page, "Assumptions").matches("<tr><td>").count()
    };
    let before = rows(&r, &info());
    for limit in ["drop", "density", "via"] {
        r.assumptions
            .push(Assumption::new("limit-estimate", format!("{limit}: guess")));
    }
    assert_eq!(rows(&r, &info()), before);
    // the caller says the limits are confirmed, the settings do not: nothing is hidden
    assert_eq!(rows(&r, &confirmed()), 1 + 3);
}

#[test]
fn a_verdict_against_an_estimate_says_so() {
    let (p, mut r) = (problem(), result());
    let page = html(&p, &r, &info());
    assert!(row(section(&page, "Result"), "<td>P3V3").contains(">Over limit (estimate)</td>"));
    assert!(row(&page, "<td>via:8").contains(">Over limit (estimate)</td>"));
    assert!(row(&page, "<td>via:7").contains("<td>OK (estimate)</td>"));
    assert!(row(section(&page, "Violations"), "Voltage drop").contains("2.5 % (estimate)</td>"));

    r.rails[1].worst_drop = 0.01;
    r.violations.remove(0);
    let page = html(&p, &r, &confirmed());
    assert!(row(section(&page, "Result"), "<td>P3V3").contains("<td>OK</td>"));
}

#[test]
fn nothing_is_called_ok_without_a_limit() {
    let (mut p, mut r) = (problem(), result());
    p.limits = Limits::default();
    r.violations.clear();
    let page = html(&p, &r, &info());
    assert!(!page.contains(">OK"));
    assert!(section(&page, "Violations").contains("No limits set"));
    assert!(row(section(&page, "Result"), "<td>P3V3").contains(">No limit</td>"));

    // with only one limit set the other two are named as not checked
    p.limits.max_barrel_current = Some(5.0);
    let page = html(&p, &r, &info());
    let part = section(&page, "Violations");
    assert!(part.contains("None above the limits that are set"));
    assert!(part.contains("no limit is set: Allowed drop, Allowed current density."));
}

#[test]
fn values_that_are_not_numbers_are_never_ok() {
    let (p, mut r) = (problem(), result());
    r.barrels[0].current = f64::NAN;
    r.violations.remove(0);
    for drop in [f64::NAN, f64::INFINITY, -0.1] {
        r.rails[1].worst_drop = drop;
        let page = html(&p, &r, &info());
        assert!(
            row(section(&page, "Result"), "<td>P3V3").contains(">not available</td>"),
            "drop {drop}"
        );
        assert!(!page.contains("NaN") && !row(&page, "<td>via:7").contains("<td>OK"));
    }
}

#[test]
fn an_outdated_result_is_named_in_the_first_line() {
    let mut i = info();
    let first = |i: &ReportInfo| {
        let page = html(&problem(), &result(), i);
        let body = page.split("<body>").nth(1).unwrap().trim_start();
        (page.clone(), body.lines().next().unwrap().to_string())
    };
    let (page, line) = first(&i);
    assert!(line.starts_with("<h1>") && !page.contains("Outdated"));
    i.outdated = true;
    let (page, line) = first(&i);
    assert!(line.contains("Outdated: the board or an input changed"));
    assert!(page.contains("<title>Outdated – Power Analysis – Main.PcbDoc</title>"));
}

#[test]
fn the_same_result_gives_the_same_bytes_apart_from_the_date_line() {
    let a = html(&problem(), &result(), &info());
    assert_eq!(a, html(&problem(), &result(), &info()));
    let mut later = info();
    later.date = "2027-01-01 08:00".into();
    let b = html(&problem(), &result(), &later);
    let different: Vec<&str> = a
        .lines()
        .zip(b.lines())
        .filter(|(x, y)| x != y)
        .map(|(x, _)| x)
        .collect();
    assert_eq!(a.lines().count(), b.lines().count());
    assert_eq!(
        different,
        ["<tr><th>Date</th><td>2026-12-23 15:00</td></tr>"]
    );
}

/// The page with `text` in every place that takes a name or a sentence from outside.
fn page_with_everything_named(text: &str) -> String {
    let (mut p, mut r, mut i) = (problem(), result(), info());
    p.nets[0].barrels[0].id = text.into();
    r.barrels[0].id = text.into();
    p.devices[0].id = DeviceId(text.into());
    if let DeviceKind::CurrentSink { pos, .. } = &mut p.devices[1].kind {
        pos.pins[0] = PinRef::new(text, text);
    }
    r.pins[1].pin = PinRef::new(text, text);
    r.assumptions.push(Assumption::new(text, text));
    for name in i.net_names.values_mut() {
        *name = text.into();
    }
    i.layer_names = vec![text.into(), text.into()];
    for field in [
        &mut i.board,
        &mut i.project,
        &mut i.date,
        &mut i.version,
        &mut i.detail,
    ] {
        *field = text.into();
    }
    i.limits.drop = LimitBasis::Estimate {
        reason: text.into(),
    };
    html(&p, &r, &i)
}

#[test]
fn names_from_the_board_cannot_add_markup() {
    let page = page_with_everything_named("<script>alert('x')</script>\"&");
    let escaped = "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;&quot;&amp;";
    assert!(page.contains(escaped) && !page.contains("<script"));
    // apart from the escaped text the page is the one with harmless names
    assert_eq!(
        page.replace(escaped, "name"),
        page_with_everything_named("name")
    );
}

#[test]
fn the_page_loads_nothing_and_runs_nothing() {
    let page = html(&problem(), &result(), &info());
    for word in ["http:", "https:", "<script", "<link", "url("] {
        assert!(!page.contains(word), "{word}");
    }
}

#[test]
fn tables_start_with_the_worst_row() {
    let page = html(&problem(), &result(), &info());
    let tables = section(&page, "Tables");
    let order = |cells: &[&str]| {
        let at: Vec<usize> = cells
            .iter()
            .map(|c| tables.find(c).unwrap_or_else(|| panic!("no {c}")))
            .collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{cells:?}: {at:?}");
    };
    // drops of 100, 90, 13 and 0 mV
    order(&["<td>U1.1<", "<td>U1.3<", "<td>U1.2<", "<td>J1.1<"]);
    order(&["<td>via:8<", "<td>via:7<"]);
    // the largest excess over its limit first: 1.25 of 0.8 A before 3.03 of 2.5 %
    let list = section(&page, "Violations");
    assert!(list.find("Via current").unwrap() < list.find("Voltage drop").unwrap());
}

#[test]
fn values_and_places_are_shown_in_the_units_of_the_board() {
    let page = html(&problem(), &result(), &info());
    let rail = row(section(&page, "Result"), "<td>P3V3");
    // places count from the board origin, which lies at x = -10 mm here
    for text in [
        "3.3000 V",
        "3.2000 V",
        "100.0 mV",
        "3.030 %",
        "Bottom Layer (30.000, 1.000 mm)",
        "170.0 mW",
    ] {
        assert!(rail.contains(text), "{text} in {rail}");
    }
    let via = row(section(&page, "Tables"), "<td>via:8");
    for text in ["Top Layer – Bottom Layer", "21.000, 1.000 mm", "1.250 A"] {
        assert!(via.contains(text), "{text} in {via}");
    }
    assert!(row(&page, "<td>U1.2<").contains("13.00 mV"));
}

#[test]
fn violations_are_marked_in_the_picture_of_their_quantity_and_layer() {
    let page = html(&problem(), &result(), &info());
    let marked = |label: &str| {
        let start = page.find(&format!("aria-label=\"{label}\"")).unwrap();
        let svg = &page[start..start + page[start..].find("</svg>").unwrap()];
        svg.matches("<text").count()
    };
    assert_eq!(marked("Drop of P3V3 on Bottom Layer"), 1);
    assert_eq!(marked("Drop of P3V3 on Top Layer"), 0);
    assert_eq!(marked("Current density of P3V3 on Top Layer"), 1);
    assert_eq!(marked("Voltage of P3V3 on Bottom Layer"), 0);
}

#[test]
fn sentences_of_the_solver_name_nets_as_the_user_knows_them() {
    let page = html(&problem(), &result(), &info());
    let part = section(&page, "Assumptions");
    assert!(part.contains("pins on net P3V3 is shared by the copper, GND has one pin"));
    assert!(!page.contains("net:1"));
}

#[test]
fn nets_with_the_same_name_can_be_told_apart() {
    let mut i = info();
    i.net_names.insert(key("net:12"), "P3V3".into());
    let page = html(&problem(), &result(), &i);
    assert!(page.contains("P3V3 [net:1]") && page.contains("P3V3 [net:12]"));
}

#[test]
fn a_return_net_is_judged_by_the_voltage_of_its_source() {
    let (mut p, mut r) = (problem(), result());
    let state = |p: &DcProblem, r: &DcResult| {
        let page = html(p, r, &confirmed());
        row(section(&page, "Result"), "<td>GND").to_string()
    };
    // 13 mV of 3.3 V, not of the nominal 0 V
    let gnd = state(&p, &r);
    assert!(
        gnd.contains("0.0130 V")
            && gnd.contains("13.00 mV")
            && gnd.contains("0.3939 %")
            && gnd.contains("<td>OK</td>")
    );
    p.limits.max_drop_fraction = Some(0.003);
    assert!(state(&p, &r).contains(">Over limit</td>"));
    // a result that does not say what the limit is a share of
    r.rails[0].limit_basis = 0.0;
    assert!(state(&p, &r).contains(">not available</td>"));
}

#[test]
fn the_drop_is_a_share_of_the_nominal_voltage_of_the_rail_itself() {
    let (p, mut r) = (problem(), result());
    // a rail of 4.7 V behind a part with a fixed drop of 0.3 V on a 5 V source
    r.rails[1].nominal = 4.7;
    r.rails[1].limit_basis = 4.7;
    r.rails[1].worst_drop = 0.115;
    r.violations.clear();
    let page = html(&p, &r, &confirmed());
    let rail = row(section(&page, "Result"), "<td>P3V3");
    assert!(
        rail.contains("2.447 %") && rail.contains("<td>OK</td>"),
        "{rail}"
    );
    assert!(page.contains("the limit of 117.5 mV"));
}

#[test]
fn the_drop_is_measured_from_the_voltage_the_source_delivers() {
    let (p, mut r) = (problem(), result());
    // the source loses 50 mV in its output resistance: 3.25 V at its pin, 3.15 V at the worst place
    for v in r.fields[..2].iter_mut().flat_map(|f| &mut f.voltage) {
        *v -= 0.05;
    }
    for v in r.pins.iter_mut().filter(|x| x.net == key("net:1")) {
        v.voltage -= 0.05;
    }
    r.rails[1].measured_from[0].target = 3.25;
    let page = html(&p, &r, &info());
    let rail = row(section(&page, "Result"), "<td>P3V3");
    assert!(
        rail.contains("3.1500 V") && rail.contains("100.0 mV"),
        "{rail}"
    );
    let tables = section(&page, "Tables");
    assert!(row(tables, "<td>U1.1<").contains(">100.0 mV<"));
    assert!(row(tables, "<td>J1.1<").contains(">0 mV<"));
    assert!(page.contains("<h4>P3V3, measured from 3.2500 V</h4>"));
}

#[test]
fn a_return_net_is_measured_from_the_source_its_result_names() {
    let (p, mut r) = (problem(), result());
    // a source of 12 V that returns at 4 mV on the same ground decides; the drop of 9 mV counts from there
    r.rails[0].limit_basis = 12.0;
    r.rails[0].measured_from[0].device = DeviceId("PS2".into());
    r.rails[0].measured_from[0].voltage = 0.004;
    r.rails[0].worst_drop = 0.009;
    let page = html(&p, &r, &info());
    assert!(row(section(&page, "Result"), "<td>GND").contains("0.07500 %"));
    assert!(page.contains("<h4>GND, measured from 0.0040 V</h4>"));

    assert!(row(section(&page, "Tables"), "<td>U1.2<").contains(">9.000 mV<"));

    // two sources of that voltage tie: the drop at a place is the larger one
    let mut other = r.rails[0].measured_from[0].clone();
    other.voltage = 0.02;
    r.rails[0].measured_from.push(other);
    let page = html(&p, &r, &info());
    assert!(row(section(&page, "Tables"), "<td>J1.2<").contains(">20.00 mV<"));

    // a source the result does not name is not guessed
    r.rails[0].measured_from.clear();
    let page = html(&p, &r, &info());
    assert!(page.contains("<h4>GND</h4>\n<p>Not drawn: the result does not tell"));
}

#[test]
fn holes_of_component_pins_are_named_as_not_checked() {
    let (mut p, mut r) = (problem(), result());
    let plain = html(&p, &r, &info());
    assert!(!plain.contains("component pin"));
    // the pad of a pin around via:7 touches both layers
    let patch = |layer| LayerContact {
        layer: LayerIndex(layer),
        poly: Poly::rect(
            Point::new(8.0 * MM, 0.5 * MM),
            Point::new(10.0 * MM, 1.5 * MM),
        ),
    };
    p.nets[0].terminals.push(Terminal {
        soldered: None,
        pad_id: "pad:1".into(),
        pin: PinRef::new("J1", "1"),
        contacts: vec![patch(0), patch(1)],
    });
    r.barrels[0].current = 0.0;
    let page = html(&p, &r, &info());
    assert!(row(&page, "<td>via:7").contains(">Not checked (component pin)</td>"));
    assert!(row(&page, "<td>via:8").contains(">Over limit (estimate)</td>"));
    assert!(section(&page, "Assumptions").contains("hold a component pin: 1."));
}

#[test]
fn a_hole_whose_soldered_layer_the_solve_used_is_judged_like_a_via() {
    let (mut p, mut r) = (problem(), result());
    let patch = |layer| LayerContact {
        layer: LayerIndex(layer),
        poly: Poly::rect(
            Point::new(8.0 * MM, 0.5 * MM),
            Point::new(10.0 * MM, 1.5 * MM),
        ),
    };
    p.nets[0].terminals.push(Terminal {
        soldered: Some(LayerIndex(1)),
        pad_id: "pad:1".into(),
        pin: PinRef::new("J1", "1"),
        contacts: vec![patch(0), patch(1)],
    });
    r.barrels[0].current = 0.0;
    // the solve used the soldered layer: the wall current is a result
    let page = html(&p, &r, &info());
    assert!(!row(&page, "<td>via:7").contains("component pin"));
    assert!(!section(&page, "Assumptions").contains("hold a component pin"));
    // the solve could not use it and says so: not checked, as without a soldered layer
    r.assumptions.push(Assumption::new(
        Assumption::PAD_PLATING_NOT_CHECKED,
        "through-hole pads J1.1 (pad:1): the plating inside the pad does not join all its layers",
    ));
    let page = html(&p, &r, &info());
    assert!(row(&page, "<td>via:7").contains(">Not checked (component pin)</td>"));
    assert!(section(&page, "Assumptions").contains("hold a component pin: 1."));
}

#[test]
fn a_via_current_is_judged_by_its_magnitude() {
    let (p, mut r) = (problem(), result());
    r.barrels[1].current = -1.25;
    let page = html(&p, &r, &confirmed());
    assert!(row(&page, "<td>via:8").contains(">Over limit</td>"));
    let tables = section(&page, "Tables");
    assert!(tables.find("<td>via:8").unwrap() < tables.find("<td>via:7").unwrap());
}

#[test]
fn a_load_on_a_negative_net_without_a_rail_is_named_as_not_checked() {
    let (mut p, mut r) = (problem(), result());
    // the load draws from ground and returns into the negative net
    if let DeviceKind::CurrentSink { pos, neg, .. } = &mut p.devices[1].kind {
        std::mem::swap(pos, neg);
    }
    r.rails.remove(1);
    let page = html(&p, &r, &info());
    assert!(section(&page, "Result").contains("Drop not checked on P3V3:"));
}

#[test]
fn a_negative_rail_drops_towards_zero() {
    let (p, mut r) = (problem(), result());
    r.rails[1].nominal = -3.3;
    r.rails[1].measured_from[0].target = -3.3;
    for v in r.pins.iter_mut().filter(|x| x.net == key("net:1")) {
        v.voltage = -v.voltage;
    }
    for v in r.fields[..2].iter_mut().flat_map(|f| &mut f.voltage) {
        *v = -*v;
    }
    let page = html(&p, &r, &info());
    assert!(row(section(&page, "Result"), "<td>P3V3").contains("-3.2000 V"));
    assert!(row(section(&page, "Tables"), "<td>U1.1<").contains("100.0 mV"));
}

#[test]
fn a_loaded_net_without_a_rail_is_named_as_not_checked() {
    let (p, mut r) = (problem(), result());
    assert!(!html(&p, &r, &info()).contains("Drop not checked"));
    r.rails.clear();
    let page = html(&p, &r, &info());
    assert!(section(&page, "Result").contains("Drop not checked on P3V3, GND:"));
}

#[test]
fn a_net_that_is_no_rail_gets_no_drop_map_and_no_drop() {
    let (p, mut r) = (problem(), result());
    r.rails.clear();
    let page = html(&p, &r, &info());
    assert_eq!(page.matches("aria-label=\"Drop of").count(), 0);
    assert_eq!(page.matches("Not drawn: no source fixes").count(), 2);
    assert_eq!(page.matches("aria-label=\"Voltage of").count(), 3);
    assert!(!row(section(&page, "Tables"), "<td>U1.1<").contains("mV"));
}

#[test]
fn an_empty_or_inconsistent_result_gives_a_page_without_a_panic() {
    let empty = DcResult {
        fields: vec![],
        pins: vec![],
        barrels: vec![],
        rails: vec![],
        violations: vec![],
        assumptions: vec![],
        residual: f64::NAN,
    };
    let page = html(&problem(), &empty, &info());
    assert!(page.contains("The result holds no field to draw") && page.contains("</html>"));

    let mut r = result();
    r.fields[0].voltage.clear();
    r.fields[0].current_density.clear();
    r.fields[1].triangles = vec![[0, 1, u32::MAX]];
    r.fields[2].net = key("not in the problem");
    r.violations[0].at = at("nowhere", 77, f64::NAN, 0.0);
    r.violations[0].limit = 0.0;
    r.barrels[0].id = "unknown".into();
    let page = html(&problem(), &r, &info());
    assert!(page.contains("L78 (not available)") && page.contains("</html>"));
}

#[test]
fn many_violations_are_all_listed_but_not_all_marked() {
    let (p, mut r) = (problem(), result());
    let one = r.violations[1].clone();
    r.violations = vec![one; 60];
    let page = html(&p, &r, &info());
    assert_eq!(
        section(&page, "Violations")
            .matches("<td>Via current")
            .count(),
        60
    );
    assert!(page.contains("10 more violations are only in the table"));
}

#[test]
fn the_file_name_follows_the_board() {
    assert_eq!(file_name("Main.PcbDoc"), "Power Analysis - Main.html");
    assert_eq!(
        file_name("C:\\work\\Rev.2.PcbDoc"),
        "Power Analysis - Rev.2.html"
    );
}
