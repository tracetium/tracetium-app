//! The section on the impedance over frequency: charts, capacitors, the proposal and what limits the result.

use std::fmt::Write as _;

use tr_pdn::NetKey;
use tr_pdn_ac::{Caution, Design, DesignInput, Extremum, Pdn, Spreading, Step, Sweep, RELATIONS};

use crate::page::DASH;
use crate::text::{esc, given, si, si_given, NOT_AVAILABLE};
use crate::{LimitBasis, RailImpedance};

/// Size of a chart and the edges of its plot area.
const WIDTH: f64 = 760.0;
const HEIGHT: f64 = 420.0;
const LEFT: f64 = 70.0;
const RIGHT: f64 = 744.0;
const TOP: f64 = 40.0;
const BOTTOM: f64 = 372.0;
/// Distance of the hatch lines.
const HATCH: f64 = 8.0;
/// Most decades of an axis that all get a label.
const LABELLED_DECADES: i32 = 9;
/// Room of a label at the end of the frequency axis.
const END_LABEL: f64 = 120.0;

const INK: &str = "#222";
const RAIL_COLOUR: &str = "#257de0";
const PROPOSAL_COLOUR: &str = "#f47230";
const OVER_COLOUR: &str = "#b00020";

/// Appends one line to a text.
macro_rules! line {
    ($out:expr, $($arg:tt)*) => {
        // writing to a String cannot fail
        let _ = writeln!($out, $($arg)*);
    };
}

/// One point of a curve: frequency, |Z| and what it is an extremum of.
#[derive(Clone, Copy)]
struct Point {
    f: f64,
    z: f64,
    extremum: Option<Extremum>,
}

/// A sweep whose numbers can all be drawn and judged.
struct Curve(Vec<Point>);

/// Frequencies between which |Z| is above the target, and the worst point there.
struct Band {
    from: f64,
    to: f64,
    worst: Point,
}

impl Curve {
    /// `None` when a value is missing, not finite or not positive, or when the frequencies do not rise: then nothing
    /// is said about the sweep.
    fn of(sweep: &Sweep) -> Option<Self> {
        let points: Vec<Point> = sweep
            .points
            .iter()
            .map(|p| Point {
                f: p.f_hz,
                z: p.z.norm(),
                extremum: p.extremum,
            })
            .collect();
        let good = |v: f64| v.is_normal() && v > 0.0;
        let usable = points.iter().all(|p| good(p.f) && good(p.z))
            && points.windows(2).all(|w| w[0].f <= w[1].f)
            && points.first()?.f < points.last()?.f;
        usable.then_some(Self(points))
    }

    fn range(&self) -> (f64, f64) {
        let f = |p: Option<&Point>| p.map_or(f64::NAN, |p| p.f);
        (f(self.0.first()), f(self.0.last()))
    }

    /// The point with the largest |Z| (the first of equal ones).
    fn worst(&self) -> Point {
        worst(&self.0)
    }

    /// Every band above `target`. It ends where the drawn line, straight between two points of the logarithmic chart,
    /// meets the target.
    fn bands(&self, target: f64) -> Vec<Band> {
        let mut out = Vec::new();
        let mut start = 0;
        for run in self.0.chunk_by(|a, b| (a.z > target) == (b.z > target)) {
            let end = start + run.len();
            if run[0].z > target {
                let edge = |outside: Option<&Point>, inside: Point| {
                    outside.map_or(inside.f, |o| crossing(*o, inside, target))
                };
                let before = start.checked_sub(1).and_then(|i| self.0.get(i));
                out.push(Band {
                    from: edge(before, run[0]),
                    to: edge(self.0.get(end), run[run.len() - 1]),
                    worst: worst(run),
                });
            }
            start = end;
        }
        out
    }
}

/// The point with the largest |Z| of a part of a curve.
fn worst(points: &[Point]) -> Point {
    let mut w = points[0];
    for p in points {
        if p.z > w.z {
            w = *p;
        }
    }
    w
}

/// Where a straight line in the logarithmic chart from `a` to `b` has the height `target`.
fn crossing(a: Point, b: Point, target: f64) -> f64 {
    // differences of logarithms: the ratio of two extreme values can overflow
    let t = (target.ln() - a.z.ln()) / (b.z.ln() - a.z.ln());
    (a.f.ln() + t * (b.f.ln() - a.f.ln())).exp()
}

/// What the sweep of a rail says about its target.
#[derive(Clone, Copy, PartialEq)]
enum Verdict {
    Met,
    Over,
    NoTarget,
    NotAvailable,
}

/// Target in ohms; `None` without one, `NaN` when its inputs give none.
fn target(r: &RailImpedance<'_>) -> Option<f64> {
    r.target.map(|(t, _)| t.ohms().unwrap_or(f64::NAN))
}

pub(crate) fn target_is_estimate(r: &RailImpedance<'_>) -> bool {
    matches!(r.target, Some((_, LimitBasis::Estimate { .. })))
}

fn verdict(r: &RailImpedance<'_>) -> Verdict {
    match (target(r), Curve::of(r.sweep)) {
        (None, _) => Verdict::NoTarget,
        (Some(t), Some(c)) if t.is_finite() => {
            if c.worst().z > t {
                Verdict::Over
            } else {
                Verdict::Met
            }
        }
        _ => Verdict::NotAvailable,
    }
}

/// The sentence of the violations section that sends the reader here.
pub(crate) fn pointer(rails: &[RailImpedance<'_>]) -> String {
    let count = |v: Verdict| rails.iter().filter(|r| verdict(r) == v).count();
    let mut parts = vec![format!("above the target: {}", count(Verdict::Over))];
    for (v, what) in [
        (Verdict::NoTarget, "without a target"),
        (Verdict::NotAvailable, "not available"),
    ] {
        if count(v) > 0 {
            parts.push(format!("{what}: {}", count(v)));
        }
    }
    format!(
        "<p>The impedance is not counted here; see the section Impedance ({} of {}).</p>",
        parts.join(", "),
        rails.len()
    )
}

/// The whole section, empty without a rail. `net` gives the escaped display name of a net. `left_out`: nets whose
/// result is outdated and not shown.
pub(crate) fn section(
    rails: &[RailImpedance<'_>],
    left_out: &[String],
    net: impl Fn(&NetKey) -> String,
) -> String {
    let mut out = String::new();
    if rails.is_empty() && left_out.is_empty() {
        return out;
    }
    line!(out, "<h2>Impedance</h2>");
    if !left_out.is_empty() {
        line!(
            out,
            "<p class=\"note\">Not in this report: {}. The board or a value changed after its impedance was \
             calculated.</p>",
            esc(&left_out.join(", "))
        );
    }
    if rails.is_empty() {
        return out;
    }
    line!(
        out,
        "<p>Size of the impedance |Z| between supply and return, seen from a load, over frequency. The target is the \
         allowed ripple divided by the current step of the load. Package and die of the load are not part of it.</p>"
    );
    line!(
        out,
        "<table><tr><th>Net</th><th>Seen from</th><th>Range</th><th>Target</th><th>Highest |Z|</th><th>At</th>\
         <th>State</th></tr>"
    );
    for r in rails {
        summary(&mut out, r, &net(r.net));
    }
    line!(out, "</table>");
    for r in rails {
        rail(&mut out, r, &net(r.net));
    }
    line!(out, "<h3>Formulas of the impedance</h3>");
    line!(
        out,
        "<table><tr><th>What</th><th>Formula</th><th>Source</th><th>Valid for</th></tr>"
    );
    for r in RELATIONS {
        line!(
            out,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(r.name),
            esc(r.formula),
            esc(r.source),
            esc(r.validity)
        );
    }
    line!(out, "</table>");
    out
}

fn mark(r: &RailImpedance<'_>) -> &'static str {
    if target_is_estimate(r) {
        " (estimate)"
    } else {
        ""
    }
}

fn summary(out: &mut String, r: &RailImpedance<'_>, name: &str) {
    let na = || NOT_AVAILABLE.to_string();
    let (range, worst, place) = Curve::of(r.sweep).map_or_else(
        || (na(), na(), na()),
        |c| {
            let (lo, hi) = c.range();
            let w = c.worst();
            (
                format!("{} to {}", si_given(lo, "Hz"), si_given(hi, "Hz")),
                si(w.z, "Ω"),
                si(w.f, "Hz"),
            )
        },
    );
    let limits = if r.sweep.cautions.is_empty() {
        ""
    } else {
        "<br>see the limits of the calculation"
    };
    let state = match verdict(r) {
        Verdict::Met => format!("<td>OK{}{limits}</td>", mark(r)),
        Verdict::Over => format!("<td class=\"over\">Above target{}{limits}</td>", mark(r)),
        Verdict::NoTarget => "<td class=\"unknown\">No target</td>".into(),
        Verdict::NotAvailable => format!("<td class=\"unknown\">{NOT_AVAILABLE}</td>"),
    };
    line!(
        out,
        "<tr><td>{name}</td><td>{}</td><td>{range}</td><td class=\"n\">{}</td><td class=\"n\">{worst}</td>\
         <td class=\"n\">{place}</td>{state}</tr>",
        esc(r.seen_from),
        target(r).map_or_else(|| "No target".into(), |t| format!("{}{}", si(t, "Ω"), mark(r))),
    );
}

fn rail(out: &mut String, r: &RailImpedance<'_>, name: &str) {
    let title = format!("{name} seen from {}", esc(r.seen_from));
    line!(out, "<h3>{title}</h3>");
    target_text(out, r);
    let after = r.design.and_then(|(_, d)| {
        // without a change the second curve would only hide the first
        (!d.added.is_empty()).then(|| Curve::of(&d.after)).flatten()
    });
    let target = target(r).filter(|t| t.is_finite());
    match Curve::of(r.sweep) {
        None => {
            line!(
                out,
                "<p class=\"note\">Not drawn: the sweep holds no usable values.</p>"
            );
        }
        Some(curve) => {
            let bands = target.map(|t| curve.bands(t)).unwrap_or_default();
            chart(out, &title, &curve, after.as_ref(), target, &bands);
            if let Some(t) = target {
                band_table(out, &bands, t);
            }
            line!(
                out,
                "<p>A resonance narrower than the steps of the sweep can be missing.</p>"
            );
        }
    }
    cautions(out, r);
    network(out, r.pdn);
    capacitors(out, r);
    if let Some((input, design)) = r.design {
        proposal(out, r, input, design);
    }
}

fn target_text(out: &mut String, r: &RailImpedance<'_>) {
    let Some((t, basis)) = &r.target else {
        line!(
            out,
            "<p class=\"note\">No target set: the impedance is shown, but not judged.</p>"
        );
        return;
    };
    let ohms = match t.ohms() {
        Ok(z) => si(z, "Ω"),
        Err(e) => {
            line!(
                out,
                "<p class=\"note\">Target not available: {}.</p>",
                esc(&e.to_string())
            );
            return;
        }
    };
    let basis = match basis {
        LimitBasis::Confirmed => "Set by the user.".into(),
        LimitBasis::Estimate { reason } => format!(
            "<strong>Estimate - change it to the value of your design</strong> {}",
            esc(reason)
        ),
    };
    line!(
        out,
        "<p>Target {ohms}: {} · {} allowed ripple / {} current step. {basis}</p>",
        given(t.supply_v, 1.0, "V"),
        given(t.ripple, 100.0, "%"),
        given(t.step_a, 1.0, "A"),
    );
}

fn band_table(out: &mut String, bands: &[Band], target: f64) {
    if bands.is_empty() {
        line!(out, "<p>|Z| is nowhere above the target in this range.</p>");
        return;
    }
    line!(
        out,
        "<table><tr><th>No.</th><th>Above the target from</th><th>To</th><th>Highest |Z|</th><th>At</th>\
         <th>Times the target</th></tr>"
    );
    for (i, b) in bands.iter().enumerate() {
        line!(
            out,
            "<tr><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n over\">{}</td>\
             <td class=\"n\">{}</td><td class=\"n\">{}</td></tr>",
            i + 1,
            si(b.from, "Hz"),
            si(b.to, "Hz"),
            si(b.worst.z, "Ω"),
            si(b.worst.f, "Hz"),
            times(b.worst.z / target),
        );
    }
    line!(out, "</table>");
}

/// A ratio that never rounds a value above 1 down to it.
fn times(ratio: f64) -> String {
    if !ratio.is_finite() {
        NOT_AVAILABLE.into()
    } else if ratio > 1.0 && ratio < 1.005 {
        "just above 1".into()
    } else {
        format!("{ratio:.2}")
    }
}

/// Everything the sweeps of a rail warn about, in plain words.
fn cautions(out: &mut String, r: &RailImpedance<'_>) {
    let mut all: Vec<Caution> = Vec::new();
    let proposed = r.design.map(|(_, d)| &d.after.cautions);
    for c in r
        .sweep
        .cautions
        .iter()
        .chain(proposed.into_iter().flatten())
    {
        if !all.contains(c) {
            all.push(*c);
        }
    }
    if all.is_empty() {
        return;
    }
    line!(
        out,
        "<h4>Limits of the calculation</h4>\n<ul class=\"note\" style=\"padding-left:28px\">"
    );
    for c in all {
        let text = match c {
            Caution::PlanesTooFarApart { above_hz } => format!(
                "Above {} the planes are too far apart for the wavelength (more than 1/20 of it). The values there \
                 are less accurate.",
                si(above_hz, "Hz")
            ),
            Caution::ViaTooWide { above_hz } => format!(
                "Above {} a via is too wide for the wavelength (more than 1/20 of it). The values there are less \
                 accurate.",
                si(above_hz, "Hz")
            ),
            Caution::ViasClose { distance_m } => format!(
                "Two vias are only {} apart, centre to centre. The current crowds between them, which is not \
                 calculated: the real impedance there can differ at every frequency.",
                given(distance_m, 1e3, "mm")
            ),
        };
        line!(out, "<li>{text}</li>");
    }
    line!(out, "</ul>");
}

/// Planes and regulators the sweep was calculated with.
fn network(out: &mut String, pdn: &Pdn) {
    line!(out, "<h4>Calculated with</h4>\n<table>");
    match pdn.spreading {
        Spreading::Planes(p) => {
            line!(
                out,
                "<tr><th>Planes</th><td>{} x {}, {} apart, copper {}, relative permittivity {}, loss tangent {}, \
                 capacitance {}</td></tr>",
                given(p.a_m, 1e3, "mm"),
                given(p.b_m, 1e3, "mm"),
                given(p.separation_m, 1e3, "mm"),
                given(p.copper_m, 1e6, "µm"),
                given(p.eps_r, 1.0, "").trim_end(),
                given(p.loss_tangent, 1.0, "").trim_end(),
                si(p.capacitance_f(), "F"),
            );
        }
        Spreading::Lumped { c_f } => {
            line!(
                out,
                "<tr><th>Planes</th><td>Not calculated: all parts are taken to sit at one point, capacitance of the \
                 copper {}</td></tr>",
                si_given(c_f, "F")
            );
        }
    }
    for r in &pdn.regulators {
        line!(
            out,
            "<tr><th>Regulator</th><td>output resistance {}, output inductance {}</td></tr>",
            si_given(r.regulator.r_ohm, "Ω"),
            si_given(r.regulator.l_h, "H")
        );
    }
    if pdn.regulators.is_empty() {
        line!(out, "<tr><th>Regulator</th><td>None</td></tr>");
    }
    line!(out, "</table>");
}

/// Series resonance as text; a branch without inductance has none.
fn resonance(f: f64) -> String {
    if f == f64::INFINITY {
        "none".into()
    } else {
        si(f, "Hz")
    }
}

fn capacitors(out: &mut String, r: &RailImpedance<'_>) {
    line!(out, "<h4>Capacitors ({})</h4>", r.pdn.capacitors.len());
    if r.pdn.capacitors.is_empty() {
        line!(out, "<p>None.</p>");
        return;
    }
    line!(
        out,
        "<table><tr><th>Capacitor</th><th>Part</th><th>Capacitance</th><th>ESR</th><th>ESL</th>\
         <th>Inductance of the connection</th><th>Series resonance</th></tr>"
    );
    for (i, c) in r.pdn.capacitors.iter().enumerate() {
        let name = r.capacitor_names.get(i).filter(|n| !n.is_empty());
        line!(
            out,
            "<tr><td>{}</td><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td>\
             <td class=\"n\">{}</td><td class=\"n\">{}</td></tr>",
            name.map_or_else(|| DASH.into(), |n| esc(n)),
            esc(&c.part.name),
            si_given(c.part.c_f, "F"),
            si_given(c.part.esr_ohm, "Ω"),
            si_given(c.part.esl_h, "H"),
            si(c.mount_l_h, "H"),
            resonance(c.part.resonance_hz(c.mount_l_h)),
        );
    }
    line!(out, "</table>");
}

fn proposal(out: &mut String, r: &RailImpedance<'_>, input: &DesignInput, design: &Design) {
    line!(out, "<h4>Proposed capacitors ({})</h4>", design.added.len());
    let goal = si(input.target_ohm, "Ω");
    if input.pdn != *r.pdn {
        line!(
            out,
            "<p class=\"note\">The proposal was made for another state of this rail than the one shown above.</p>"
        );
    }
    let same = |t: f64| (t - input.target_ohm).abs() <= 1e-9 * t;
    if r.target.is_none() {
        line!(
            out,
            "<p class=\"note\">The proposal was made for a target of {goal}. This rail has no target of its own.</p>"
        );
    } else if !target(r).is_some_and(same) {
        line!(
            out,
            "<p class=\"note\">The proposal was made for a target of {goal}, not for the target of this section.</p>"
        );
    }
    let after = Curve::of(&design.after);
    let worst = after.as_ref().map(|c| (c.worst(), c.range()));
    match worst {
        None => {
            line!(
                out,
                "<p class=\"note\">Not judged: the sweep with the proposal holds no usable values.</p>"
            );
        }
        Some((w, (lo, hi))) => {
            let range = format!("from {} to {}", si_given(lo, "Hz"), si_given(hi, "Hz"));
            let highest = format!("highest {} at {}", si(w.z, "Ω"), si(w.f, "Hz"));
            // the sweep has the last word
            if design.met && w.z <= input.target_ohm {
                let with = if design.added.is_empty() {
                    "Nothing to add: "
                } else {
                    "With these capacitors "
                };
                line!(
                    out,
                    "<p>{with}|Z| stays at or below {goal}{} {range}, {highest}.</p>",
                    mark(r)
                );
            } else {
                let with = if design.added.is_empty() {
                    "Without a change"
                } else {
                    "With the capacitors below"
                };
                line!(
                    out,
                    "<p class=\"note\">Target not reached: this search found no set of capacitors that keeps |Z| at or \
                     below {goal}{} {range}. It was allowed to add at most {}. That is no proof that there is none. \
                     {with}: {highest}.</p>",
                    mark(r),
                    input.max_added,
                );
            }
        }
    }
    let shown = Curve::of(r.sweep).map(|c| c.range());
    if let (Some((_, (lo, hi))), Some((from, to))) = (worst, shown) {
        if lo > from || hi < to {
            line!(
                out,
                "<p class=\"note\">The proposal covers only a part of the range shown above. It says nothing about the \
                 rest.</p>"
            );
        }
    }
    if let Some(f) = design.connection_limit_hz {
        line!(
            out,
            "<p class=\"note\">From {} up even ideal capacitors at every offered place would miss the target. Other or \
             more parts do not help there; closer places, shorter connections or a thinner dielectric do.</p>",
            si(f, "Hz")
        );
    }
    steps(out, input, &design.added);
    if !design.removed.is_empty() {
        let list: Vec<String> = design
            .removed
            .iter()
            .map(|r| format!("{} at {}", esc(&r.part_name), esc(&r.site_name)))
            .collect();
        line!(
            out,
            "<p>Tried and taken out again, because later capacitors made them unnecessary: {}.</p>",
            list.join(", ")
        );
    }
    if !design.added.is_empty() {
        line!(
            out,
            "<p>Whether a part fits the pads of its place and stands the voltage is not checked.</p>"
        );
    }
}

/// The added capacitors with their reasons, and how many of each part to buy.
fn steps(out: &mut String, input: &DesignInput, added: &[Step]) {
    if added.is_empty() {
        return;
    }
    line!(
        out,
        "<table><tr><th>No.</th><th>Part</th><th>Place</th><th>Capacitance</th><th>ESR</th><th>ESL</th>\
         <th>Series resonance</th><th>Why</th></tr>"
    );
    for (i, s) in added.iter().enumerate() {
        let part = input.parts.get(s.part);
        let value = |v: Option<f64>, unit| v.map_or_else(|| DASH.into(), |v| si_given(v, unit));
        line!(
            out,
            "<tr><td class=\"n\">{}</td><td>{}</td><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td>\
             <td class=\"n\">{}</td><td class=\"n\">{}</td><td>Before: {} times the target at {}. After: at most {} \
             times at {}.</td></tr>",
            i + 1,
            esc(&s.part_name),
            esc(&s.site_name),
            value(part.map(|p| p.c_f), "F"),
            value(part.map(|p| p.esr_ohm), "Ω"),
            value(part.map(|p| p.esl_h), "H"),
            resonance(s.resonance_hz),
            times(s.worst_before.1),
            si(s.worst_before.0, "Hz"),
            times(s.worst_after.1),
            si(s.worst_after.0, "Hz"),
        );
    }
    line!(out, "</table>");
    // counted from the rows, so the two cannot disagree
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for s in added {
        match counts.iter_mut().find(|c| c.0 == s.part_name) {
            Some(c) => c.1 += 1,
            None => counts.push((&s.part_name, 1)),
        }
    }
    let counts: Vec<String> = counts
        .iter()
        .map(|(name, n)| format!("{n} x {}", esc(name)))
        .collect();
    line!(out, "<p>Parts: {}.</p>", counts.join(", "));
}

// ---- chart -----------------------------------------------------------------------------------------------------

/// One logarithmic axis: values `lo` to `hi` on the pixels `from` to `to`.
struct Axis {
    lo: f64,
    hi: f64,
    from: f64,
    to: f64,
}

impl Axis {
    fn at(&self, v: f64) -> f64 {
        let t = (v.log10() - self.lo.log10()) / (self.hi.log10() - self.lo.log10());
        self.from + t * (self.to - self.from)
    }

    /// Powers of ten on the axis, and whether each gets a label.
    fn decades(&self) -> impl Iterator<Item = (f64, bool)> + '_ {
        let (first, last) = (floor_decade(self.lo), floor_decade(self.hi));
        let step = (last - first) / LABELLED_DECADES + 1;
        (first..=last)
            .map(move |e| (power(e), (e - first) % step == 0))
            .filter(|(v, _)| *v >= self.lo && *v <= self.hi)
    }

    /// The lines between the powers of ten.
    fn minor(&self) -> impl Iterator<Item = f64> + '_ {
        (floor_decade(self.lo)..=floor_decade(self.hi))
            .flat_map(|e| (2..10).map(move |k| f64::from(k) * power(e)))
            .filter(|v| *v > self.lo && *v < self.hi)
    }
}

/// Exponent of the power of ten at or below `v`. Read from the shortest text of the number, so it is exact for a power
/// of ten.
fn floor_decade(v: f64) -> i32 {
    format!("{v:e}")
        .split_once('e')
        .and_then(|(_, e)| e.parse().ok())
        .unwrap_or(0)
}

/// The number a literal `1e<e>` stands for.
fn power(e: i32) -> f64 {
    format!("1e{e}").parse().unwrap_or(f64::NAN)
}

fn chart(
    out: &mut String,
    title: &str,
    curve: &Curve,
    after: Option<&Curve>,
    target: Option<f64>,
    bands: &[Band],
) {
    let curves = || std::iter::once(curve).chain(after);
    let values = || curves().flat_map(|c| c.0.iter().map(|p| p.z)).chain(target);
    let low = floor_decade(values().fold(f64::INFINITY, f64::min));
    let high = values().fold(0.0, f64::max);
    let mut top = floor_decade(high);
    if power(top) < high || top == low {
        top += 1;
    }
    let (from, to) = curves()
        .map(Curve::range)
        .fold((f64::INFINITY, 0.0_f64), |(lo, hi), (a, b)| {
            (lo.min(a), hi.max(b))
        });
    let x = Axis {
        lo: from,
        hi: to,
        from: LEFT,
        to: RIGHT,
    };
    let y = Axis {
        lo: power(low),
        hi: power(top),
        from: BOTTOM,
        to: TOP,
    };
    line!(
        out,
        "<figure><svg viewBox=\"0 0 {WIDTH} {HEIGHT}\" width=\"{WIDTH}\" height=\"{HEIGHT}\" role=\"img\" \
         aria-label=\"Impedance over frequency of {title}\" font-size=\"12\" fill=\"{INK}\">"
    );
    grid(out, &x, &y);
    if let Some(t) = target {
        hatch(out, bands, &x, y.at(t));
    }
    if let Some(t) = target {
        let ty = y.at(t);
        line!(
            out,
            "<path class=\"target\" d=\"M{LEFT} {ty:.1}H{RIGHT}\" stroke=\"{INK}\" stroke-width=\"1.5\" \
             fill=\"none\"/>"
        );
    }
    trace(out, "rail", curve, &x, &y, RAIL_COLOUR, "");
    if let Some(a) = after {
        trace(
            out,
            "proposal",
            a,
            &x,
            &y,
            PROPOSAL_COLOUR,
            " stroke-dasharray=\"7 4\"",
        );
    }
    extrema(out, curve, &x, &y);
    legend(out, after.is_some(), target, !bands.is_empty());
    line!(out, "</svg>");
    let marks = if curve.0.iter().any(|p| p.extremum.is_some()) {
        " Rings mark resonances of the rail: filled = a local maximum, open = a local minimum."
    } else {
        ""
    };
    let hatched = if bands.is_empty() {
        ""
    } else {
        " Hatched and numbered: |Z| of the rail is above the target, see the table."
    };
    line!(
        out,
        "<figcaption>|Z| over frequency, both axes logarithmic.{hatched}{marks}</figcaption></figure>"
    );
}

fn grid(out: &mut String, x: &Axis, y: &Axis) {
    let mut minor = String::new();
    for v in x.minor() {
        let _ = write!(minor, "M{:.1} {TOP}V{BOTTOM}", x.at(v));
    }
    for v in y.minor() {
        let _ = write!(minor, "M{LEFT} {:.1}H{RIGHT}", y.at(v));
    }
    line!(
        out,
        "<path d=\"{minor}\" stroke=\"#f0f0f0\" fill=\"none\"/>"
    );
    let mut major = String::new();
    let mut labels = String::new();
    let mut label = |px: f64, v: f64, anchor: &str| {
        let _ = write!(
            labels,
            "<text x=\"{px:.1}\" y=\"{}\" text-anchor=\"{anchor}\">{}</text>",
            BOTTOM + 16.0,
            si_given(v, "Hz")
        );
    };
    // one power of ten or none does not say how wide the range is: then the ends are named
    let ends = x.decades().count() < 2;
    if ends {
        label(LEFT, x.lo, "start");
        label(RIGHT, x.hi, "end");
    }
    for (v, labelled) in x.decades() {
        let px = x.at(v);
        let _ = write!(major, "M{px:.1} {TOP}V{BOTTOM}");
        let room = !ends || (LEFT + END_LABEL..=RIGHT - END_LABEL).contains(&px);
        if labelled && room {
            label(px, v, "middle");
        }
    }
    for (v, labelled) in y.decades() {
        let py = y.at(v);
        let _ = write!(major, "M{LEFT} {py:.1}H{RIGHT}");
        if labelled {
            let _ = write!(
                labels,
                "<text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\">{}</text>",
                LEFT - 6.0,
                py + 4.0,
                si_given(v, "Ω")
            );
        }
    }
    line!(
        out,
        "<path d=\"{major}\" stroke=\"#ccc\" fill=\"none\"/>\n<path d=\"M{LEFT} {TOP}V{BOTTOM}H{RIGHT}\" \
         stroke=\"#888\" fill=\"none\"/>\n{labels}"
    );
    line!(
        out,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\">Frequency</text>",
        (LEFT + RIGHT) / 2.0,
        BOTTOM + 36.0
    );
    line!(
        out,
        "<text transform=\"translate(14 {}) rotate(-90)\" text-anchor=\"middle\">|Z|</text>",
        (TOP + BOTTOM) / 2.0
    );
}

/// Hatches the part of the plot above the target in every band and numbers the bands where there is room.
fn hatch(out: &mut String, bands: &[Band], x: &Axis, bottom: f64) {
    let mut free = LEFT;
    for (i, b) in bands.iter().enumerate() {
        let (l, mut r) = (x.at(b.from), x.at(b.to));
        if r - l < 2.0 {
            r = l + 2.0;
        }
        let mut lines = String::new();
        // lines at 45°, on one raster for all bands: x + y = k · HATCH
        let mut sum = ((l + TOP) / HATCH).ceil() * HATCH;
        while sum < r + bottom {
            let (x0, x1) = ((sum - bottom).max(l), (sum - TOP).min(r));
            if x1 > x0 {
                let _ = write!(lines, "M{x0:.1} {:.1}L{x1:.1} {:.1}", sum - x0, sum - x1);
            }
            sum += HATCH;
        }
        line!(
            out,
            "<g class=\"above\"><rect x=\"{l:.1}\" y=\"{TOP}\" width=\"{:.1}\" height=\"{:.1}\" \
             fill=\"{OVER_COLOUR}\" fill-opacity=\"0.07\"/><path d=\"{lines}\" stroke=\"{OVER_COLOUR}\" \
             stroke-opacity=\"0.45\" fill=\"none\"/></g>",
            r - l,
            bottom - TOP
        );
        let number = (i + 1).to_string();
        let half = 5.0 * number.len() as f64;
        let middle = (l + r) / 2.0;
        if middle - half >= free {
            free = middle + half;
            line!(
                out,
                "<text x=\"{middle:.1}\" y=\"{}\" text-anchor=\"middle\" font-size=\"14\" font-weight=\"bold\" \
                 fill=\"{OVER_COLOUR}\" stroke=\"#fff\" stroke-width=\"4\" paint-order=\"stroke\">{number}</text>",
                TOP + 16.0
            );
        }
    }
}

fn trace(
    out: &mut String,
    class: &str,
    curve: &Curve,
    x: &Axis,
    y: &Axis,
    colour: &str,
    dash: &str,
) {
    let mut path = String::new();
    let mut last = String::new();
    for p in &curve.0 {
        let place = format!("{:.1} {:.1}", x.at(p.f), y.at(p.z));
        // a dense sweep has many points on one spot
        if place != last {
            path.push(if path.is_empty() { 'M' } else { 'L' });
            path.push_str(&place);
            last = place;
        }
    }
    line!(
        out,
        "<path class=\"{class}\" d=\"{path}\" stroke=\"{colour}\" stroke-width=\"2\"{dash} \
         stroke-linejoin=\"round\" fill=\"none\"/>"
    );
}

/// Rings at the resonances of the rail, with their values as a tooltip.
fn extrema(out: &mut String, curve: &Curve, x: &Axis, y: &Axis) {
    for p in &curve.0 {
        let (fill, what) = match p.extremum {
            None => continue,
            Some(Extremum::Peak) => (RAIL_COLOUR, "Local maximum"),
            Some(Extremum::Dip) => ("#fff", "Local minimum"),
        };
        line!(
            out,
            "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"4\" fill=\"{fill}\" stroke=\"{RAIL_COLOUR}\" stroke-width=\"1.5\">\
             <title>{what}: {} at {}</title></circle>",
            x.at(p.f),
            y.at(p.z),
            si(p.z, "Ω"),
            si(p.f, "Hz"),
        );
    }
}

/// Names of the lines, above the plot.
fn legend(out: &mut String, proposal: bool, target: Option<f64>, over: bool) {
    let mut entries = vec![(
        format!("stroke=\"{RAIL_COLOUR}\" stroke-width=\"2\""),
        "Rail as calculated".to_string(),
        150.0,
    )];
    if proposal {
        entries.push((
            format!("stroke=\"{PROPOSAL_COLOUR}\" stroke-width=\"2\" stroke-dasharray=\"7 4\""),
            "With proposed capacitors".into(),
            190.0,
        ));
    }
    if let Some(t) = target {
        entries.push((
            format!("stroke=\"{INK}\" stroke-width=\"1.5\""),
            format!("Target {}", si(t, "Ω")),
            150.0,
        ));
    }
    if over {
        entries.push((
            format!("stroke=\"{OVER_COLOUR}\" stroke-opacity=\"0.45\" stroke-width=\"10\" stroke-dasharray=\"1.5 4\""),
            "Above target".into(),
            110.0,
        ));
    }
    let mut left = LEFT;
    for (stroke, name, width) in entries {
        line!(
            out,
            "<path d=\"M{left} 18h26\" {stroke} fill=\"none\"/><text x=\"{}\" y=\"22\">{name}</text>",
            left + 32.0
        );
        left += width;
    }
}
