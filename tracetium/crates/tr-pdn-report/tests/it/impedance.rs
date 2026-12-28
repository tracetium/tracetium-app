//! The impedance section. The expected values come from hand formulas in this file, not from the crate.

use std::f64::consts::TAU;

use tr_pdn::NetKey;
use tr_pdn_ac::{
    design, Capacitor, Caution, Complex64, Design, DesignInput, Pdn, PlacedCapacitor,
    PlacedRegulator, PlanePair, Port, Regulator, Site, Spreading, Sweep, SweepRange,
    TargetImpedance, ZPoint, RELATIONS,
};
use tr_pdn_report::{
    html, html_with_impedance, impedance_file_name, impedance_html, LimitBasis, PageAbout,
    RailImpedance,
};

use crate::report::{confirmed, info, key, problem, result, row, section, ESTIMATE};

const RANGE: SweepRange = SweepRange {
    f_min_hz: 1e4,
    f_max_hz: 1e9,
    per_decade: 60,
};
/// Capacitance, ESR and total inductance of the two capacitors of [`two_capacitors`].
const BIG: (f64, f64, f64) = (10e-6, 5e-3, 1e-9);
const SMALL: (f64, f64, f64) = (100e-9, 5e-3, 0.5e-9);
/// Plot area of a chart.
const X: (f64, f64) = (70.0, 744.0);
const Y: (f64, f64) = (372.0, 40.0);

const PORT: Port = Port {
    x_m: 0.01,
    y_m: 0.01,
    radius_m: 1e-4,
};

fn part(name: &str, c_f: f64, esr_ohm: f64, esl_h: f64) -> Capacitor {
    Capacitor {
        name: name.into(),
        c_f,
        esr_ohm,
        esl_h,
    }
}

/// Two capacitors on one node: one parallel resonance between their series resonances.
fn two_capacitors() -> Pdn {
    let placed = |name: &str, (c, r, l): (f64, f64, f64)| PlacedCapacitor {
        part: part(name, c, r, l - 0.25e-9),
        port: PORT,
        mount_l_h: 0.25e-9,
    };
    Pdn {
        spreading: Spreading::Lumped { c_f: 0.0 },
        observe: PORT,
        regulators: vec![],
        capacitors: vec![placed("10 µF 0805", BIG), placed("100 nF 0402", SMALL)],
    }
}

/// |Z| of the two branches in parallel: |Z₁|·|Z₂| / |Z₁ + Z₂|.
fn by_hand(f: f64) -> f64 {
    let x = |(c, _, l): (f64, f64, f64)| TAU * f * l - 1.0 / (TAU * f * c);
    let (x1, x2) = (x(BIG), x(SMALL));
    BIG.1.hypot(x1) * SMALL.1.hypot(x2) / (BIG.1 + SMALL.1).hypot(x1 + x2)
}

fn parallel_resonance() -> f64 {
    let c = BIG.0 * SMALL.0 / (BIG.0 + SMALL.0);
    1.0 / (TAU * ((BIG.2 + SMALL.2) * c).sqrt())
}

/// 3.3 V · 5 % / 2 A = 82.5 mΩ
fn volts_and_amperes() -> TargetImpedance {
    TargetImpedance {
        supply_v: 3.3,
        ripple: 0.05,
        step_a: 2.0,
    }
}

struct Rail {
    net: NetKey,
    from: String,
    pdn: Pdn,
    names: Vec<String>,
    sweep: Sweep,
    target: Option<(TargetImpedance, LimitBasis)>,
    design: Option<(DesignInput, Design)>,
    assumptions: Vec<String>,
}

impl Rail {
    fn new(pdn: Pdn) -> Self {
        Self {
            net: key("net:1"),
            from: "U1".into(),
            names: vec!["C1".into(), "C2".into()],
            sweep: pdn.sweep(RANGE).expect("a valid rail"),
            pdn,
            target: Some((volts_and_amperes(), LimitBasis::Confirmed)),
            design: None,
            assumptions: vec![],
        }
    }

    fn propose(self, parts: Vec<Capacitor>, sites: Vec<Site>) -> Self {
        self.propose_up_to(8, parts, sites)
    }

    fn propose_up_to(mut self, max_added: usize, parts: Vec<Capacitor>, sites: Vec<Site>) -> Self {
        let input = DesignInput {
            pdn: self.pdn.clone(),
            target_ohm: 0.0825,
            range: SweepRange {
                f_max_hz: 5e7,
                ..RANGE
            },
            parts,
            sites,
            max_added,
        };
        let proposal = design(&input).expect("a valid input");
        self.design = Some((input, proposal));
        self
    }

    fn view(&self) -> RailImpedance<'_> {
        RailImpedance {
            net: &self.net,
            seen_from: &self.from,
            pdn: &self.pdn,
            capacitor_names: &self.names,
            sweep: &self.sweep,
            target: self.target.as_ref().map(|(t, b)| (*t, b)),
            design: self.design.as_ref().map(|(i, d)| (i, d)),
            assumptions: &self.assumptions,
        }
    }

    fn page(&self) -> String {
        html_with_impedance(&problem(), &result(), &confirmed(), &[self.view()], &[])
    }
}

fn sites(n: usize) -> Vec<Site> {
    (1..=n)
        .map(|i| Site {
            name: format!("Place {i}"),
            port: PORT,
            mount_l_h: 0.3e-9,
        })
        .collect()
}

fn impedance(page: &str) -> &str {
    section(page, "Impedance")
}

/// Value of an attribute of the first element that starts with `element`.
fn attribute<'a>(text: &'a str, element: &str, name: &str) -> &'a str {
    let tag = text
        .split_once(element)
        .unwrap_or_else(|| panic!("no {element}"))
        .1;
    tag.split_once(&format!("{name}=\""))
        .and_then(|(_, v)| v.split_once('"'))
        .expect("the attribute")
        .0
}

fn number(s: &str) -> f64 {
    s.parse().expect("a number")
}

/// Points of a drawn line.
fn drawn(text: &str, class: &str) -> Vec<(f64, f64)> {
    attribute(text, &format!("<path class=\"{class}\""), "d")[1..]
        .split('L')
        .map(|p| p.split_once(' ').expect("two numbers"))
        .map(|(x, y)| (number(x), number(y)))
        .collect()
}

/// Horizontal place of a frequency for an axis over [`RANGE`].
fn x_of(f: f64) -> f64 {
    X.0 + (X.1 - X.0) * (f / RANGE.f_min_hz).log10() / 5.0
}

#[test]
fn without_a_rail_the_page_is_the_same_byte_for_byte() {
    let dc = html(&problem(), &result(), &info());
    assert_eq!(
        dc,
        html_with_impedance(&problem(), &result(), &info(), &[], &[])
    );
    assert!(!dc.contains("mpedance"));
}

/// An outdated result is not shown, and the page says so, with or without another rail.
#[test]
fn a_rail_left_out_is_named() {
    let old = ["VCC <1>".to_string()];
    let rail = Rail::new(two_capacitors());
    for rails in [vec![], vec![rail.view()]] {
        let page = html_with_impedance(&problem(), &result(), &confirmed(), &rails, &old);
        let part = impedance(&page);
        assert!(part.contains("Not in this report: VCC &lt;1&gt;."));
        assert_eq!(part.contains("Seen from"), !rails.is_empty());
    }
}

#[test]
fn a_rail_only_adds_to_the_page() {
    let dc = html(&problem(), &result(), &confirmed());
    let with = Rail::new(two_capacitors()).page();
    let mut added = with.lines();
    for line in dc.lines() {
        assert!(added.any(|l| l == line), "missing or moved: {line}");
    }
    let place = |h: &str| with.find(h).expect("the heading");
    assert!(place("<h2>Tables") < place("<h2>Impedance"));
    assert!(place("<h2>Impedance") < place("<h2>Inputs"));
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let page = || {
        Rail::new(two_capacitors())
            .propose(vec![part("1 µF", 1e-6, 0.02, 0.4e-9)], sites(3))
            .page()
    };
    assert_eq!(page(), page());
}

#[test]
fn the_parallel_resonance_of_two_capacitors_sits_at_its_frequency() {
    let page = Rail::new(two_capacitors()).page();
    // of the three rings, the filled one is the maximum
    let ring = impedance(&page)
        .split("<circle")
        .find(|c| c.contains("Local maximum"))
        .expect("the maximum");
    assert_eq!(impedance(&page).matches("<circle").count(), 3);
    let x = number(attribute(ring, "", "cx"));
    assert!((x - x_of(parallel_resonance())).abs() < 0.5, "{x}");
}

#[test]
fn the_curve_is_the_impedance_on_two_logarithmic_axes() {
    let page = Rail::new(two_capacitors()).page();
    let part = impedance(&page);
    // |Z| runs from about 4 mΩ to 3.1 Ω, so the axis has the decades 1 mΩ to 10 Ω
    for label in ["1 mΩ", "10 mΩ", "100 mΩ", "1 Ω", "10 Ω", "10 kHz", "1 GHz"] {
        assert!(part.contains(&format!(">{label}</text>")), "{label}");
    }
    let y_of = |z: f64| Y.0 + (Y.1 - Y.0) * (z / 1e-3).log10() / 4.0;
    let points = drawn(part, "rail");
    assert!(points.len() > 200);
    for (x, y) in points {
        let f = RANGE.f_min_hz * 10f64.powf(5.0 * (x - X.0) / (X.1 - X.0));
        // the place is rounded to 0.1 px; at a resonance that already changes |Z| a little
        let near = [-0.06, 0.0, 0.06].map(|d| {
            let shifted = f * 10f64.powf(5.0 * d / (X.1 - X.0));
            y_of(by_hand(shifted))
        });
        let (lo, hi) = near
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!(y > lo - 0.2 && y < hi + 0.2, "{x} {y}: {lo} to {hi}");
    }
    let line = attribute(part, "<path class=\"target\"", "d");
    assert!(
        line.starts_with(&format!("M70 {:.1}H", y_of(0.0825))),
        "{line}"
    );
}

#[test]
fn bands_above_the_target_are_hatched_numbered_and_listed() {
    let rail = Rail::new(two_capacitors());
    let page = rail.page();
    let part = impedance(&page);
    // low end, parallel resonance, high end
    assert_eq!(part.matches("<g class=\"above\">").count(), 3);
    assert!(part.contains("|Z| of the rail is above the target"));
    for (i, band) in part.split("<g class=\"above\">").skip(1).enumerate() {
        let l = number(attribute(band, "<rect", "x"));
        let r = l + number(attribute(band, "<rect", "width"));
        let f = |x: f64| RANGE.f_min_hz * 10f64.powf(5.0 * (x - X.0) / (X.1 - X.0));
        // the inner edges lie where the impedance crosses the target
        for (edge, outer) in [(l, i == 0), (r, i == 2)] {
            let z = by_hand(f(edge));
            assert!(outer || (z / 0.0825 - 1.0).abs() < 0.03, "{edge}: {z}");
        }
        assert!(band.contains(&format!(">{}</text>", i + 1)));
        assert!(attribute(band, "<path", "d").contains('L'));
    }
    let listed = part.split("Times the target").nth(1).expect("the table");
    let listed = listed.split("</table>").next().expect("its end");
    assert_eq!(listed.matches("<tr>").count(), 3);
    assert_eq!(rail.sweep.bands_above(0.0825).len(), 3);
}

#[test]
fn the_state_follows_the_target() {
    let mut rail = Rail::new(two_capacitors());
    let state = |r: &Rail| {
        let page = r.page();
        row(impedance(&page), "<td>U1</td>").to_string()
    };
    assert!(state(&rail).contains("Above target<"));
    assert!(state(&rail).contains("82.50 mΩ"));

    let loose = TargetImpedance {
        step_a: 0.01,
        ..volts_and_amperes()
    };
    rail.target = Some((loose, LimitBasis::Confirmed));
    assert!(state(&rail).contains("<td>OK</td>"));
    assert!(rail.page().contains("nowhere above the target"));
    assert!(!rail.page().contains("class=\"above\""));

    rail.target = None;
    assert!(state(&rail).contains("No target"));
    assert!(!state(&rail).contains("OK"));

    let none = TargetImpedance {
        step_a: 0.0,
        ..loose
    };
    rail.target = Some((none, LimitBasis::Confirmed));
    assert!(state(&rail).contains("not available"));
    assert!(rail
        .page()
        .contains("current step must be greater than zero"));
}

#[test]
fn an_estimated_target_is_called_so_everywhere() {
    let mut rail = Rail::new(two_capacitors());
    assert!(!rail.page().contains(ESTIMATE));
    rail.target = Some((
        volts_and_amperes(),
        LimitBasis::Estimate {
            reason: "half the load current".into(),
        },
    ));
    let page = rail.page();
    let part = impedance(&page);
    assert_eq!(page.matches(ESTIMATE).count(), 1);
    assert!(part.contains("half the load current"));
    assert!(row(part, "<td>U1</td>").contains("Above target (estimate)"));
    assert!(section(&page, "Assumptions").contains("Impedance of P3V3 at U1: target (estimate)"));
}

#[test]
fn assumptions_of_the_rail_are_listed_with_the_others() {
    let mut rail = Rail::new(two_capacitors());
    rail.assumptions = vec!["the plane of net:1 is taken as a rectangle".into()];
    let page = rail.page();
    let part = section(&page, "Assumptions (2)");
    assert!(part.contains("Impedance of P3V3 at U1</td><td>the plane of P3V3 is taken"));
}

#[test]
fn the_violations_section_points_to_the_impedance() {
    let page = Rail::new(two_capacitors()).page();
    assert!(section(&page, "Violations")
        .contains("see the section Impedance (above the target: 1 of 1)"));
}

#[test]
fn capacitors_are_listed_with_their_values() {
    let mut rail = Rail::new(two_capacitors());
    rail.names.pop();
    let page = rail.page();
    let part = impedance(&page);
    let first = row(part, "<td>C1</td>");
    // 1 / (2π √(1 nH · 10 µF)) = 1.592 MHz
    for cell in [
        "10 µF 0805",
        "10 µF<",
        "5 mΩ",
        "750 pH",
        "250.0 pH",
        "1.592 MHz",
    ] {
        assert!(first.contains(cell), "{cell} in {first}");
    }
    // a capacitor without a designator is not left out
    assert!(row(part, "100 nF 0402").contains("<td>–</td>"));
}

#[test]
fn a_proposal_that_reaches_the_target_says_so_with_its_reasons() {
    let rail = Rail::new(two_capacitors()).propose_up_to(
        12,
        vec![
            part("22 µF", 22e-6, 0.02, 0.4e-9),
            part("1 µF", 1e-6, 0.03, 0.3e-9),
        ],
        sites(12),
    );
    let (_, proposal) = rail.design.as_ref().expect("a proposal");
    let page = rail.page();
    let part = impedance(&page);
    assert!(part.contains(&format!("Proposed capacitors ({})", proposal.added.len())));
    assert!(part.contains("stands the voltage is not checked"));
    assert!(proposal.met);
    assert!(part.contains(
        "With these capacitors |Z| stays at or below 82.50 mΩ from 10 kHz to 50 MHz, highest "
    ));
    assert!(!part.contains("Target not reached"));
    for s in &proposal.added {
        assert!(part.contains(&format!("<td>{}</td><td>{}</td>", s.part_name, s.site_name)));
    }
    // the search ran to 50 MHz, the sweep to 1 GHz
    assert!(part.contains("covers only a part of the range"));
    assert!(part.contains("times the target at"));
    assert!(part.contains("With proposed capacitors"));
    assert!(drawn(part, "proposal").len() > 50);
}

#[test]
fn a_rail_that_needs_nothing_gets_no_capacitor() {
    // 10 kHz: 1 / (2π · 10 kHz · 1 mF) = 16 mΩ; 50 MHz: 2π · 50 MHz · 0.2 nH = 63 mΩ
    let mut pdn = two_capacitors();
    pdn.capacitors.truncate(1);
    pdn.capacitors[0].part = part("1 mF", 1e-3, 5e-3, 0.1e-9);
    pdn.capacitors[0].mount_l_h = 0.1e-9;
    let rail = Rail::new(pdn).propose(vec![part("1 µF", 1e-6, 0.03, 0.3e-9)], sites(3));
    let page = rail.page();
    let part = impedance(&page);
    assert!(part.contains("Proposed capacitors (0)"));
    assert!(part.contains(
        "Nothing to add: |Z| stays at or below 82.50 mΩ from 10 kHz to 50 MHz, highest "
    ));
    assert!(!part.contains("With these capacitors"));
    // the curve would be the same
    assert!(!part.contains("With proposed capacitors"));
}

#[test]
fn a_proposal_for_a_rail_without_a_target_says_so() {
    let mut rail =
        Rail::new(two_capacitors()).propose(vec![part("1 pF", 1e-12, 1.0, 1e-9)], sites(1));
    rail.target = None;
    let page = rail.page();
    let part = impedance(&page);
    assert!(part.contains("made for a target of 82.50 mΩ. This rail has no target of its own."));
    assert!(!part.contains("not for the target of this section"));
}

#[test]
fn a_range_without_two_powers_of_ten_names_its_ends() {
    let labels = |lo: f64, hi: f64| {
        let mut rail = Rail::new(two_capacitors());
        rail.sweep = rail
            .pdn
            .sweep(SweepRange {
                f_min_hz: lo,
                f_max_hz: hi,
                per_decade: 60,
            })
            .expect("a valid range");
        let page = rail.page();
        let svg = impedance(&page).split_once("<svg").expect("a chart").1;
        let svg = svg.split_once("</svg>").expect("its end").0;
        svg.split("<text ")
            .filter(|t| t.contains("Hz</text>") && t.contains("y=\"388\""))
            .map(|t| {
                let text = t.split_once('>').expect("a text").1;
                text.split_once('<').expect("its end").0.to_string()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(2e6, 9e6), ["2 MHz", "9 MHz"]);
    assert_eq!(labels(2e6, 5e7), ["2 MHz", "50 MHz", "10 MHz"]);
    // no room for the power of ten beside the end
    assert_eq!(labels(9.5e6, 5e7), ["9.5 MHz", "50 MHz"]);
    assert_eq!(labels(1e6, 1e7), ["1 MHz", "10 MHz"]);
}

#[test]
fn a_search_without_success_is_no_proof() {
    let rail = Rail::new(two_capacitors()).propose(vec![part("1 pF", 1e-12, 1.0, 1e-9)], sites(1));
    assert!(!rail.design.as_ref().expect("a proposal").1.met);
    let page = rail.page();
    assert!(impedance(&page)
        .contains("It was allowed to add at most 8. That is no proof that there is none."));
    assert!(!impedance(&page).contains("stays at or below"));
}

#[test]
fn a_proposal_is_not_praised_beyond_its_own_sweep() {
    let mut rail =
        Rail::new(two_capacitors()).propose(vec![part("1 pF", 1e-12, 1.0, 1e-9)], sites(1));
    let set = |rail: &mut Rail, change: &dyn Fn(&mut DesignInput, &mut Design)| {
        let (i, d) = rail.design.as_mut().expect("a proposal");
        change(i, d);
    };
    // the flag alone does not count
    set(&mut rail, &|_, d| d.met = true);
    assert!(rail.page().contains("Target not reached"));
    // another target, another rail
    set(&mut rail, &|i, _| i.target_ohm = 0.2);
    assert!(rail.page().contains("made for a target of 200.0 mΩ"));
    set(&mut rail, &|i, _| {
        i.pdn.capacitors.pop();
    });
    assert!(rail.page().contains("another state of this rail"));
    set(&mut rail, &|_, d| d.after.points.clear());
    assert!(rail.page().contains("Not judged"));
}

#[test]
fn cautions_and_the_connection_limit_are_said_in_plain_words() {
    let mut rail =
        Rail::new(two_capacitors()).propose(vec![part("1 pF", 1e-12, 1.0, 1e-9)], sites(1));
    assert!(!rail.page().contains("Limits of the calculation"));
    let all = [
        Caution::PlanesTooFarApart { above_hz: 2e9 },
        Caution::ViaTooWide { above_hz: 7.5e8 },
        Caution::ViasClose { distance_m: 0.4e-3 },
    ];
    rail.sweep.cautions = all.to_vec();
    if let Some((_, d)) = rail.design.as_mut() {
        // the same again and one of its own
        d.after.cautions = vec![all[0], Caution::ViasClose { distance_m: 0.2e-3 }];
        d.connection_limit_hz = Some(3e7);
    }
    let page = rail.page();
    let part = impedance(&page);
    for text in [
        "Above 2.000 GHz the planes are too far apart",
        "Above 750.0 MHz a via is too wide",
        "Two vias are only 0.4 mm apart",
        "Two vias are only 0.2 mm apart",
        "From 30.00 MHz up even ideal capacitors",
    ] {
        assert_eq!(part.matches(text).count(), 1, "{text}");
    }
    assert!(row(part, "<td>U1</td>").contains("see the limits of the calculation"));
}

#[test]
fn planes_and_regulators_are_named() {
    let mut pdn = two_capacitors();
    pdn.spreading = Spreading::Planes(PlanePair {
        a_m: 0.1,
        b_m: 0.08,
        separation_m: 1e-4,
        eps_r: 4.2,
        loss_tangent: 0.02,
        copper_m: 35e-6,
        sigma_s_per_m: 5.8e7,
    });
    pdn.capacitors[0].port.x_m = 0.03;
    pdn.capacitors[1].port.x_m = 0.05;
    pdn.regulators = vec![PlacedRegulator {
        regulator: Regulator {
            r_ohm: 0.01,
            l_h: 1e-8,
        },
        port: Port { x_m: 0.09, ..PORT },
    }];
    let page = Rail::new(pdn).page();
    let part = impedance(&page);
    // 8.854 pF/m · 4.2 · 0.1 m · 0.08 m / 0.1 mm = 2.975 nF
    for text in [
        "100 mm x 80 mm, 0.1 mm apart",
        "2.975 nF",
        "output resistance 10 mΩ, output inductance 10 nH",
    ] {
        assert!(part.contains(text), "{text}");
    }
    for r in RELATIONS {
        assert!(part.contains(r.name), "{}", r.name);
    }
}

#[test]
fn a_sweep_without_usable_values_is_neither_drawn_nor_judged() {
    let good = Rail::new(two_capacitors());
    let point = |f_hz, z| ZPoint {
        f_hz,
        z: Complex64::new(z, 0.0),
        extremum: None,
    };
    for points in [
        vec![],
        vec![point(1e3, 0.01)],
        vec![point(1e3, 0.01), point(1e3, 0.01)],
        vec![point(1e3, 0.01), point(1e4, f64::NAN)],
        vec![point(1e3, 0.01), point(1e4, f64::INFINITY)],
        vec![point(1e3, 0.0), point(1e4, 0.01)],
        vec![point(0.0, 0.01), point(1e4, 0.01)],
        vec![point(1e4, 0.01), point(1e3, 0.01), point(1e5, 0.01)],
    ] {
        let mut rail = Rail::new(good.pdn.clone());
        rail.sweep.points = points;
        let page = rail.page();
        let part = impedance(&page);
        assert!(part.contains("Not drawn: the sweep holds no usable values."));
        assert!(row(part, "<td>U1</td>").contains("<td class=\"unknown\">not available</td>"));
        assert!(!part.contains("<svg") && !part.contains(">OK"));
        assert!(page.contains("not available: 1 of 1"));
    }
}

#[test]
fn extreme_values_draw_a_chart_without_a_panic() {
    let mut rail = Rail::new(two_capacitors());
    let point = |f_hz, z| ZPoint {
        f_hz,
        z: Complex64::new(z, 0.0),
        extremum: None,
    };
    rail.sweep.points = vec![point(1e-300, 1e-300), point(1e300, 1e300)];
    let page = rail.page();
    let part = impedance(&page);
    assert!(
        part.contains("<svg")
            && !part.contains("NaN")
            && !part.contains("inf\"")
            && !part.contains("inf ")
    );
    // a flat line exactly on a power of ten still gets an axis
    rail.sweep.points = vec![point(1e3, 0.1), point(1e6, 0.1)];
    rail.target = None;
    assert!(!rail.page().contains("NaN"));
}

#[test]
fn names_cannot_add_markup_and_nothing_is_loaded() {
    let page = |text: &str| {
        let mut pdn = two_capacitors();
        pdn.capacitors[0].part.name = text.into();
        let mut places = sites(3);
        places[0].name = text.into();
        let mut rail = Rail::new(pdn).propose(vec![part(text, 1e-6, 0.02, 0.4e-9)], places);
        if let Some((_, d)) = rail.design.as_mut() {
            d.removed = vec![tr_pdn_ac::Removal {
                part_name: text.into(),
                site_name: text.into(),
            }];
        }
        rail.net = key(text);
        rail.from = text.into();
        rail.names[0] = text.into();
        rail.assumptions = vec![text.into()];
        rail.target = Some((
            volts_and_amperes(),
            LimitBasis::Estimate {
                reason: text.into(),
            },
        ));
        rail.page()
    };
    let bad = page("<script>alert('x')</script>\"&");
    let escaped = "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;&quot;&amp;";
    assert!(!bad.contains("<script"));
    assert_eq!(bad.replace(escaped, "name"), page("name"));
    for word in ["http:", "https:", "<link", "url("] {
        assert!(!bad.contains(word), "{word}");
    }
}

/// The page without a voltage drop has the same section and nothing that needs a result of the drop.
#[test]
fn the_impedance_has_a_page_of_its_own() {
    let mut rail = Rail::new(two_capacitors());
    rail.assumptions = vec!["C1 < C2".into()];
    rail.target = Some((
        volts_and_amperes(),
        LimitBasis::Estimate {
            reason: "typical".into(),
        },
    ));
    let about = PageAbout {
        board: "A & B.PcbDoc",
        project: "",
        date: "2026-01-02 03:04",
        version: "1.2",
    };
    let page = impedance_html(&about, &[rail.view()], &[]);
    assert!(page.starts_with("<!DOCTYPE html>") && page.ends_with("</body></html>\n"));
    assert!(page.contains("<h1>Impedance – A &amp; B.PcbDoc</h1>"));
    assert!(page.contains(tr_pdn_report::NOT_MEASURED));
    assert!(!page.contains("<th>Project</th>"));
    let heads: Vec<&str> = page
        .split("<h2>")
        .skip(1)
        .filter_map(|p| p.split("</h2>").next())
        .collect();
    assert_eq!(heads, ["Impedance", "Assumptions (2)", "Version"]);
    let list = section(&page, "Assumptions (2)");
    assert!(list.contains("Impedance of net:1 at U1</td><td>C1 &lt; C2"));
    assert!(list.contains("target (estimate)"));
    // the same section as on the page of the voltage drop, but for the name of the net
    let own = impedance(&page).replace("net:1", "P3V3");
    assert_eq!(own, impedance(&rail.page()));
    let name = impedance_file_name("boards/Main.PcbDoc");
    assert_eq!(name, "Impedance - Main.html");
}
