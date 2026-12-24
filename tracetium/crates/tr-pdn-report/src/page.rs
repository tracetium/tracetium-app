//! Layout of the page: the sections in the order of the user interface design (`docs/pdn-ui.md`, O2).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use tr_pdn::{
    Assumption, BarrelResult, DcProblem, DcResult, DeviceKind, DeviceTerminal, LayerField,
    LayerIndex, Location, NetKey, PinRef, Point, RailResult, RegulatorInput, Terminal, Violation,
    ViolationKind,
};

use crate::ac;
use crate::map::{self, Frame, Value, Zero};
use crate::text::{esc, fixed, given, percent, quantity, step_labels, volts, NOT_AVAILABLE};
use crate::{LimitBasis, RailImpedance, ReportInfo};

/// Violations marked in one picture; the tables hold all of them.
const MARKS_PER_PICTURE: usize = 50;
/// The colour scale of a density map ends at the value this share of the copper area stays below (as on the board).
const DENSITY_SHARE: f64 = 0.995;
/// Code of the assumptions the settings add for limits nobody confirmed (`LIMIT_ESTIMATE` of `tr-pdn-tree`).
const LIMIT_ESTIMATE: &str = "limit-estimate";
pub(crate) const DASH: &str = "–";

const STYLE: &str = "\
body{font-family:sans-serif;margin:24px auto;padding:0 24px;max-width:1040px;color:#222;line-height:1.4}\
h1{font-size:24px}h2{font-size:19px;margin-top:32px;border-bottom:1px solid #bbb;padding-bottom:4px}\
h3{font-size:16px;margin:24px 0 6px}h4{font-size:14px;margin:18px 0 6px}\
table{border-collapse:collapse;margin:8px 0 16px}\
td,th{border:1px solid #bbb;padding:3px 8px;text-align:left;vertical-align:top}th{background:#eee}\
.n{text-align:right;white-space:nowrap}\
.over{color:#b00020;font-weight:bold}.unknown{color:#8a5a00}\
.note{background:#fff6d6;padding:6px 10px;border-left:4px solid #e0b000}\
.old{background:#fde7ea;padding:8px 10px;border-left:4px solid #b00020;font-weight:bold}\
figure{margin:8px 0 16px;break-inside:avoid}figure svg{max-width:100%;height:auto;display:block}\
figcaption{font-size:13px;color:#444}.scale{width:100%;max-width:480px;font-size:13px}\
.scale i{display:block;height:12px;print-color-adjust:exact;-webkit-print-color-adjust:exact}\
.scale div{display:flex;justify-content:space-between}";

/// One of the three limits with everything the page says about it.
struct Limit<'a> {
    kind: ViolationKind,
    name: &'static str,
    value: Option<f64>,
    basis: &'a LimitBasis,
}

impl Limit<'_> {
    /// Solved value in the unit of this kind.
    fn show(&self, value: f64) -> String {
        match self.kind {
            ViolationKind::VoltageDrop => percent(value),
            ViolationKind::CurrentDensity => quantity(value, 1e-6, "A/mm²"),
            ViolationKind::BarrelCurrent => quantity(value, 1.0, "A"),
        }
    }

    /// The limit itself in the unit of this kind.
    fn show_limit(&self, limit: f64) -> String {
        match self.kind {
            ViolationKind::VoltageDrop => given(limit, 100.0, "%"),
            ViolationKind::CurrentDensity => given(limit, 1e-6, "A/mm²"),
            ViolationKind::BarrelCurrent => given(limit, 1.0, "A"),
        }
    }

    /// The limit rests on a value nobody confirmed.
    fn estimate(&self) -> bool {
        self.value.is_some() && matches!(self.basis, LimitBasis::Estimate { .. })
    }

    /// ` (estimate)` when it applies.
    fn mark(&self) -> &'static str {
        if self.estimate() {
            " (estimate)"
        } else {
            ""
        }
    }

    /// Table cell with the verdict on `value`. `OK` needs a limit and a finite value.
    fn verdict(&self, value: f64) -> String {
        let (class, text) = match self.value {
            None => ("unknown", "No limit"),
            Some(_) if !value.is_finite() => ("unknown", NOT_AVAILABLE),
            Some(l) if value > l => ("over", "Over limit"),
            Some(_) => return format!("<td>OK{}</td>", self.mark()),
        };
        let mark = if text == "Over limit" {
            self.mark()
        } else {
            ""
        };
        format!("<td class=\"{class}\">{text}{mark}</td>")
    }
}

/// Which quantity a map section shows.
#[derive(Clone, Copy, PartialEq)]
enum MapKind {
    Voltage,
    Drop,
    Density,
}

pub(crate) struct Page<'a> {
    problem: &'a DcProblem,
    result: &'a DcResult,
    info: &'a ReportInfo,
    impedance: &'a [RailImpedance<'a>],
    limits: [Limit<'a>; 3],
    /// Violations, the largest excess first; their place in this list is their number on the page.
    violations: Vec<&'a Violation>,
    /// What each rail's drop is measured from and compared with.
    bases: BTreeMap<&'a NetKey, Base>,
    /// Net names used by more than one net.
    ambiguous: BTreeSet<&'a str>,
    out: String,
}

/// Appends one line to the page.
macro_rules! line {
    ($page:expr, $($arg:tt)*) => {
        // writing to a String cannot fail
        let _ = writeln!($page.out, $($arg)*);
    };
}

impl<'a> Page<'a> {
    pub(crate) fn new(
        problem: &'a DcProblem,
        result: &'a DcResult,
        info: &'a ReportInfo,
        impedance: &'a [RailImpedance<'a>],
    ) -> Self {
        let l = &problem.limits;
        let limits = [
            Limit {
                kind: ViolationKind::VoltageDrop,
                name: "Allowed drop",
                value: l.max_drop_fraction,
                basis: &info.limits.drop,
            },
            Limit {
                kind: ViolationKind::CurrentDensity,
                name: "Allowed current density",
                value: l.max_current_density,
                basis: &info.limits.current_density,
            },
            Limit {
                kind: ViolationKind::BarrelCurrent,
                name: "Allowed via current",
                value: l.max_barrel_current,
                basis: &info.limits.barrel_current,
            },
        ];
        let mut violations: Vec<&Violation> = result.violations.iter().collect();
        violations.sort_by(|a, b| largest_first(a.value / a.limit, b.value / b.limit));
        let mut seen = BTreeSet::new();
        let ambiguous = info
            .net_names
            .values()
            .map(String::as_str)
            .filter(|n| !seen.insert(*n))
            .collect();
        Self {
            problem,
            result,
            info,
            impedance,
            limits,
            violations,
            bases: result
                .rails
                .iter()
                .map(|r| (&r.net, Base::of(problem, result, r)))
                .collect(),
            ambiguous,
            out: String::with_capacity(16 * 1024),
        }
    }

    pub(crate) fn build(mut self) -> String {
        self.head();
        self.rails();
        self.violation_table();
        self.maps();
        self.tables();
        self.impedance();
        self.inputs();
        self.limit_table();
        self.assumptions();
        self.numerics();
        line!(self, "<h2>Version</h2>");
        line!(self, "<p>Tracetium {}</p>", esc(&self.info.version));
        line!(self, "</body></html>");
        self.out
    }

    fn head(&mut self) {
        let info = self.info;
        let title = esc(&format!("Power Analysis – {}", info.board));
        let old = if info.outdated { "Outdated – " } else { "" };
        line!(
            self,
            "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{old}{title}</title>\n\
             <style>{STYLE}</style></head><body>"
        );
        if info.outdated {
            line!(
                self,
                "<p class=\"old\">Outdated: the board or an input changed after this analysis. Run it again before \
                 using these values.</p>"
            );
        }
        line!(self, "<h1>{title}</h1>");
        line!(
            self,
            "<table><tr><th>Board</th><td>{}</td></tr>",
            esc(&info.board)
        );
        if !info.project.is_empty() {
            line!(
                self,
                "<tr><th>Project</th><td>{}</td></tr>",
                esc(&info.project)
            );
        }
        line!(self, "<tr><th>Date</th><td>{}</td></tr>", esc(&info.date));
        line!(self, "</table>");
    }

    // ---- names -------------------------------------------------------------------------------------------------

    /// Display name of a net, not escaped. Nets that share a name also show their key.
    fn net_name(&self, net: &NetKey) -> String {
        match self.info.net_names.get(net) {
            Some(n) if self.ambiguous.contains(n.as_str()) => format!("{n} [{}]", net.0),
            Some(n) if !n.is_empty() => n.clone(),
            _ => net.0.clone(),
        }
    }

    fn net(&self, net: &NetKey) -> String {
        esc(&self.net_name(net))
    }

    fn net_list(&self, nets: &[&NetKey]) -> String {
        let names: Vec<String> = nets.iter().map(|n| self.net(n)).collect();
        names.join(", ")
    }

    fn layer(&self, layer: LayerIndex) -> String {
        usize::try_from(layer.0)
            .ok()
            .and_then(|i| self.info.layer_names.get(i))
            .filter(|n| !n.is_empty())
            .map_or_else(|| format!("L{}", u64::from(layer.0) + 1), |n| esc(n))
    }

    /// `x, y` in millimetres from the board origin.
    fn point(&self, p: Point) -> String {
        let (x, y) = (
            (p.x - self.info.origin.x) * 1e3,
            (p.y - self.info.origin.y) * 1e3,
        );
        if x.is_finite() && y.is_finite() {
            format!("{}, {} mm", fixed(x, 3), fixed(y, 3))
        } else {
            NOT_AVAILABLE.into()
        }
    }

    fn place(&self, at: &Location) -> String {
        format!("{} ({})", self.layer(at.layer), self.point(at.at))
    }

    // ---- sections ----------------------------------------------------------------------------------------------

    fn rails(&mut self) {
        line!(self, "<h2>Result per rail</h2>");
        line!(
            self,
            "<p>DC only - no ripple, no noise, no heating by the current itself.</p>"
        );
        if self.result.rails.is_empty() {
            line!(self, "<p>The result holds no rail.</p>");
        } else {
            line!(
                self,
                "<table><tr><th>Net</th><th>Nominal</th><th>Worst voltage</th><th>Drop</th><th>Drop, %</th>\
                 <th>Where</th><th>Copper loss</th><th>State of the drop</th><th>Other violations</th></tr>"
            );
            let mut rails: Vec<_> = self
                .result
                .rails
                .iter()
                .map(|r| (self.drop_fraction(r), r))
                .collect();
            rails.sort_by(|a, b| largest_first(a.0, b.0));
            for (fraction, r) in rails {
                line!(
                    self,
                    "<tr><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td>\
                     <td class=\"n\">{}</td><td>{}</td><td class=\"n\">{}</td>{}<td>{}</td></tr>",
                    self.net(&r.net),
                    volts(r.nominal),
                    voltage_at(self.result, &r.worst_at).map_or_else(|| NOT_AVAILABLE.into(), volts),
                    quantity(r.worst_drop, 1e3, "mV"),
                    percent(fraction),
                    self.place(&r.worst_at),
                    quantity(r.copper_power, 1e3, "mW"),
                    self.limits[0].verdict(fraction),
                    self.other_violations(&r.net),
                );
            }
            line!(self, "</table>");
            line!(
                self,
                "<p>Drop is what the voltage at the worst place of the copper falls short of the voltage the source \
                 delivers at its pins, in % of the nominal voltage. What the source loses inside (its output \
                 resistance) is not part of it. On a return net (nominal 0 V) it is the distance from the return pin \
                 of the source, in % of the voltage of that source; it adds to the drop of the supply. The worst \
                 voltage counts from the return pin of the first source of the circuit, the drop from that of the rail's \
                 own source.</p>"
            );
        }
        let unchecked = self.nets_without_verdict();
        if !unchecked.is_empty() {
            line!(
                self,
                "<p class=\"note\">Drop not checked on {}: loads are connected, but no source fixes the voltage of \
                 the net, so it is no rail.</p>",
                self.net_list(&unchecked)
            );
        }
    }

    /// Drop of a rail as a share of the voltage the limit refers to. NaN when it cannot be told: a drop is never
    /// negative by its definition, so such a value is not turned into a good verdict either.
    fn drop_fraction(&self, r: &RailResult) -> f64 {
        // where the limit is exceeded, the result holds the share it was compared with
        let compared = self
            .violations
            .iter()
            .find(|v| v.kind == ViolationKind::VoltageDrop && v.at.net == r.net);
        if let Some(v) = compared {
            return v.value;
        }
        let f = r.worst_drop / self.bases.get(&r.net).map_or(f64::NAN, |b| b.share_of);
        // rounding may leave a few nanovolts below zero
        if f.is_finite() && r.worst_drop > -1e-9 {
            f
        } else {
            f64::NAN
        }
    }

    /// Nets of loads (either side, for negative rails) that have no rail in the result, in the order of the problem.
    fn nets_without_verdict(&self) -> Vec<&'a NetKey> {
        let loaded: BTreeSet<&NetKey> = self
            .problem
            .devices
            .iter()
            .filter_map(|d| match &d.kind {
                DeviceKind::CurrentSink { pos, neg, .. } => Some([&pos.net, &neg.net]),
                DeviceKind::Regulator { in_pos, in_neg, .. } => Some([&in_pos.net, &in_neg.net]),
                _ => None,
            })
            .flatten()
            .collect();
        self.problem
            .nets
            .iter()
            .map(|n| &n.net)
            .filter(|n| loaded.contains(n) && self.result.rails.iter().all(|r| r.net != **n))
            .collect()
    }

    fn other_violations(&self, net: &NetKey) -> String {
        let count = |limit: &Limit, what: &str| {
            if limit.value.is_none() {
                return format!("{what}: no limit");
            }
            let n = self
                .violations
                .iter()
                .filter(|v| v.kind == limit.kind && v.at.net == *net)
                .count();
            let class = if n > 0 { " class=\"over\"" } else { "" };
            format!("{what}: <span{class}>{n}{}</span>", limit.mark())
        };
        format!(
            "{}<br>{}",
            count(&self.limits[1], "current density"),
            count(&self.limits[2], "via current")
        )
    }

    fn impedance(&mut self) {
        let text = ac::section(self.impedance, |net| self.net(net));
        self.out.push_str(&text);
    }

    fn violation_table(&mut self) {
        line!(self, "<h2>Violations ({})</h2>", self.violations.len());
        if !self.impedance.is_empty() {
            line!(self, "{}", ac::pointer(self.impedance));
        }
        if self.limits.iter().all(|l| l.value.is_none()) {
            line!(
                self,
                "<p class=\"note\">No limits set: nothing was checked.</p>"
            );
        } else {
            let open: Vec<&str> = self
                .limits
                .iter()
                .filter(|l| l.value.is_none())
                .map(|l| l.name)
                .collect();
            if self.violations.is_empty() {
                line!(self, "<p>None above the limits that are set.</p>");
            }
            if !open.is_empty() {
                line!(
                    self,
                    "<p class=\"note\">Not checked, because no limit is set: {}.</p>",
                    open.join(", ")
                );
            }
        }
        if self.violations.is_empty() {
            return;
        }
        line!(
            self,
            "<table><tr><th>No.</th><th>Kind</th><th>Net</th><th>Place</th><th>Value</th><th>Limit</th></tr>"
        );
        for (i, v) in self.violations.iter().enumerate() {
            let limit = &self.limits[limit_index(v.kind)];
            let kind = match v.kind {
                ViolationKind::VoltageDrop => "Voltage drop",
                ViolationKind::CurrentDensity => "Current density",
                ViolationKind::BarrelCurrent => "Via current",
            };
            line!(
                self,
                "<tr><td class=\"n\">{}</td><td>{kind}</td><td>{}</td><td>{}</td><td class=\"n over\">{}</td>\
                 <td class=\"n\">{}{}</td></tr>",
                i + 1,
                self.net(&v.at.net),
                self.place(&v.at),
                limit.show(v.value),
                limit.show_limit(v.limit),
                limit.mark(),
            );
        }
        line!(self, "</table>");
    }

    // ---- maps --------------------------------------------------------------------------------------------------

    fn maps(&mut self) {
        line!(self, "<h2>Maps</h2>");
        let nets = self.nets_with_fields();
        if nets.is_empty() {
            line!(self, "<p>The result holds no field to draw.</p>");
            return;
        }
        line!(
            self,
            "<p>Top view, one picture per net and copper layer. Colours run from dark (low) to light (high); each net \
             has its own scale. Rings carry the number of the violation.</p>"
        );
        for (kind, title) in [
            (MapKind::Voltage, "Voltage"),
            (MapKind::Drop, "Drop"),
            (MapKind::Density, "Current density"),
        ] {
            line!(self, "<h3>{title}</h3>");
            for (net, fields) in &nets {
                self.net_map(kind, title, net, fields);
            }
        }
    }

    /// Fields per net: nets in the order of the problem, then any other; layers from the top.
    fn nets_with_fields(&self) -> Vec<(&'a NetKey, Vec<&'a LayerField>)> {
        let mut nets: Vec<&NetKey> = self.problem.nets.iter().map(|n| &n.net).collect();
        for f in &self.result.fields {
            if !nets.contains(&&f.net) {
                nets.push(&f.net);
            }
        }
        nets.into_iter()
            .filter_map(|net| {
                let mut fields: Vec<&LayerField> = self
                    .result
                    .fields
                    .iter()
                    .filter(|f| f.net == *net && !f.triangles.is_empty())
                    .collect();
                fields.sort_by_key(|f| f.layer);
                (!fields.is_empty()).then_some((net, fields))
            })
            .collect()
    }

    fn net_map(&mut self, kind: MapKind, title: &str, net: &NetKey, fields: &[&LayerField]) {
        let name = self.net(net);
        let (value, limit, from) = match kind {
            MapKind::Voltage => (Value::Voltage, None, String::new()),
            MapKind::Drop => {
                let base = self.bases.get(net).copied();
                let Some((base, zero)) = base.and_then(|b| Some((b, b.zero?))) else {
                    let why = if base.is_some() {
                        "the result does not tell what voltage its source delivers"
                    } else {
                        "no source fixes the voltage of this net, so it is no rail"
                    };
                    line!(self, "<h4>{name}</h4>\n<p>Not drawn: {why}.</p>");
                    return;
                };
                let allowed = self.limits[0].value.map(|l| l * base.share_of);
                (
                    Value::Drop(zero),
                    allowed.filter(|v| v.is_finite()),
                    format!(", measured from {}", volts(zero.volts())),
                )
            }
            MapKind::Density => (Value::Density, self.limits[1].value, String::new()),
        };
        line!(self, "<h4>{name}{from}</h4>");
        let mut values: Vec<f64> = fields
            .iter()
            .flat_map(|f| (0..f.triangles.len()).filter_map(|t| value.corners(f, t)))
            .flatten()
            .collect();
        values.sort_by(f64::total_cmp);
        let (Some(frame), Some(low), Some(peak)) =
            (Frame::around(fields), values.first(), values.last())
        else {
            line!(self, "<p>Not drawn: the field holds no usable values.</p>");
            return;
        };
        let (low, peak) = (*low, *peak);
        let range = match kind {
            MapKind::Voltage => (low, peak),
            MapKind::Drop => (0.0, peak.max(0.0)),
            MapKind::Density => {
                let high = map::density_at_share(fields, DENSITY_SHARE);
                (0.0, high.unwrap_or(peak))
            }
        };
        self.scale(kind, range);
        if kind == MapKind::Density {
            line!(
                self,
                "<p>Highest value {}. The scale ends at the value that 99.5 % of the copper area stays \
                 below. Peak at a corner depends on \
                 Detail.</p>",
                quantity(peak, 1e-6, "A/mm²")
            );
        }
        if let Some(l) = limit {
            let (text, mark) = match kind {
                MapKind::Density => (given(l, 1e-6, "A/mm²"), self.limits[1].mark()),
                _ => (quantity(l, 1e3, "mV"), self.limits[0].mark()),
            };
            let over = if peak > l {
                "Hatched: copper above"
            } else {
                "No copper is above"
            };
            line!(self, "<p>{over} the limit of {text}{mark}.</p>");
        }
        for layer in fields.chunk_by(|a, b| a.layer == b.layer) {
            let index = layer[0].layer;
            let png = map::base64(&map::png(&frame, layer, value, range, limit));
            let (w, h) = (frame.width, frame.height);
            let layer_name = self.layer(index);
            line!(
                self,
                "<figure><svg viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=\"img\" \
                 aria-label=\"{title} of {name} on {layer_name}\">\
                 <image width=\"{w}\" height=\"{h}\" href=\"data:image/png;base64,{png}\"/>"
            );
            let hidden = self.marks(kind, net, index, &frame);
            line!(self, "</svg>");
            let more = if hidden > 0 {
                format!("; {hidden} more violations are only in the table")
            } else {
                String::new()
            };
            line!(self, "<figcaption>{layer_name}{more}</figcaption></figure>");
        }
    }

    /// Colour scale with five labelled steps.
    fn scale(&mut self, kind: MapKind, (low, high): (f64, f64)) {
        let (factor, unit) = match kind {
            MapKind::Density => (1e-6, "A/mm²"),
            MapKind::Drop => (1e3, "mV"),
            MapKind::Voltage if low.abs().max(high.abs()) < 0.5 => (1e3, "mV"),
            MapKind::Voltage => (1.0, "V"),
        };
        let stops: Vec<String> = (0..=20)
            .map(|i| {
                let [r, g, b] = map::scale_colour(f64::from(i) / 20.0);
                format!("#{r:02x}{g:02x}{b:02x}")
            })
            .collect();
        let mut labels = step_labels(low * factor, high * factor, 5);
        if let Some(last) = labels.last_mut() {
            let _ = write!(last, " {unit}");
        }
        let labels: String = labels.iter().map(|l| format!("<span>{l}</span>")).collect();
        line!(
            self,
            "<div class=\"scale\"><i style=\"background:linear-gradient(to right,{})\"></i><div>{labels}</div></div>",
            stops.join(",")
        );
    }

    /// Numbered rings at the violations a picture shows; returns how many did not get one.
    fn marks(&mut self, kind: MapKind, net: &NetKey, layer: LayerIndex, frame: &Frame) -> usize {
        let shown = |v: &Violation| {
            v.at.net == *net
                && v.at.layer == layer
                && match v.kind {
                    ViolationKind::VoltageDrop => kind == MapKind::Drop,
                    ViolationKind::CurrentDensity | ViolationKind::BarrelCurrent => {
                        kind == MapKind::Density
                    }
                }
        };
        let mut hidden = 0;
        let mut drawn = 0;
        for (i, v) in self.violations.iter().enumerate().filter(|(_, v)| shown(v)) {
            if drawn == MARKS_PER_PICTURE || !frame.contains(v.at.at) {
                hidden += 1;
                continue;
            }
            drawn += 1;
            let (x, y) = frame.place(v.at.at);
            // the number stands beside the ring, on the side with more room
            let (tx, anchor) = if x * 2.0 > frame.width as f64 {
                (x - 13.0, "end")
            } else {
                (x + 13.0, "start")
            };
            let ring = format!("cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"9\" fill=\"none\"");
            line!(
                self,
                "<circle {ring} stroke=\"#fff\" stroke-width=\"5\"/><circle {ring} stroke=\"#b00020\" \
                 stroke-width=\"2.5\"/><text x=\"{tx:.1}\" y=\"{:.1}\" text-anchor=\"{anchor}\" font-size=\"15\" \
                 font-weight=\"bold\" fill=\"#b00020\" stroke=\"#fff\" stroke-width=\"4\" \
                 paint-order=\"stroke\">{}</text>",
                y + 5.0,
                i + 1
            );
        }
        hidden
    }

    // ---- tables ------------------------------------------------------------------------------------------------

    fn tables(&mut self) {
        line!(self, "<h2>Tables</h2>\n<h3>Pins</h3>");
        let mut devices: BTreeMap<(&NetKey, &PinRef), Vec<&str>> = BTreeMap::new();
        for d in &self.problem.devices {
            for t in d.kind.terminals() {
                for p in &t.pins {
                    // a regulator may use one pin as the return of both sides
                    let ids = devices.entry((&t.net, p)).or_default();
                    if ids.last() != Some(&d.id.0.as_str()) {
                        ids.push(&d.id.0);
                    }
                }
            }
        }
        let mut pins: Vec<_> = self
            .result
            .pins
            .iter()
            .map(|p| {
                let zero = self.bases.get(&p.net).and_then(|b| b.zero);
                let drop = zero.map(|z| z.drop_at(p.voltage));
                (drop, p)
            })
            .collect();
        // pins of nets that are no rail last
        pins.sort_by(|a, b| match (a.0, b.0) {
            (Some(x), Some(y)) => largest_first(x, y),
            (a, b) => b.is_some().cmp(&a.is_some()),
        });
        if pins.is_empty() {
            line!(self, "<p>None.</p>");
        } else {
            line!(
                self,
                "<p>Drop as in the result per rail. Voltages count from the return pin of the first source of each \
                 circuit. A positive current flows from the copper into the pin.</p>"
            );
            line!(
                self,
                "<table><tr><th>Device</th><th>Pin</th><th>Net</th><th>Voltage</th><th>Drop</th><th>Current</th></tr>"
            );
            for (drop, p) in pins {
                line!(
                    self,
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td>\
                     <td class=\"n\">{}</td></tr>",
                    devices
                        .get(&(&p.net, &p.pin))
                        .map_or_else(|| DASH.into(), |d| esc(&d.join(", "))),
                    pin(&p.pin),
                    self.net(&p.net),
                    volts(p.voltage),
                    drop.map_or_else(|| DASH.into(), |d| quantity(d, 1e3, "mV")),
                    quantity(p.current, 1.0, "A"),
                );
            }
            line!(self, "</table>");
        }

        line!(self, "<h3>Vias</h3>");
        if self.result.barrels.is_empty() {
            line!(self, "<p>None.</p>");
            return;
        }
        let known: BTreeMap<(&NetKey, &str), &tr_pdn::Barrel> = self
            .problem
            .nets
            .iter()
            .flat_map(|n| n.barrels.iter().map(|b| ((&n.net, b.id.as_str()), b)))
            .collect();
        let filled = self.filled_holes();
        let mut barrels: Vec<_> = self.result.barrels.iter().collect();
        barrels.sort_by(|a, b| largest_first(a.current.abs(), b.current.abs()));
        line!(
            self,
            "<table><tr><th>Via</th><th>Net</th><th>Layers</th><th>Place</th><th>Current</th>\
             <th>Voltage across</th><th>State</th></tr>"
        );
        for b in barrels {
            let (layers, place) = known.get(&(&b.net, b.id.as_str())).map_or_else(
                || (DASH.to_string(), DASH.to_string()),
                |k| {
                    (
                        format!("{} – {}", self.layer(k.from), self.layer(k.to)),
                        self.point(k.at),
                    )
                },
            );
            line!(
                self,
                "<tr><td>{}</td><td>{}</td><td>{layers}</td><td>{place}</td><td class=\"n\">{}</td>\
                 <td class=\"n\">{}</td>{}</tr>",
                esc(&b.id),
                self.net(&b.net),
                quantity(b.current, 1.0, "A"),
                quantity(b.voltage_drop, 1e3, "mV"),
                self.via_verdict(b, &filled),
            );
        }
        line!(self, "</table>");
    }

    /// State of a via. The current of a hole filled by a component pin does not go through its wall in the result, so
    /// a small value there is no proof.
    fn via_verdict(&self, b: &BarrelResult, filled: &BTreeSet<(&NetKey, &str)>) -> String {
        let current = b.current.abs();
        let limit = &self.limits[2];
        let below = limit.value.is_some_and(|l| current <= l);
        if below && filled.contains(&(&b.net, b.id.as_str())) {
            "<td class=\"unknown\">Not checked (component pin)</td>".into()
        } else {
            limit.verdict(current)
        }
    }

    /// Plated holes inside a pad that touches several layers where the component's pin joins these layers: no
    /// soldered layer given, or one the solve could not use (it names the pad in a
    /// [`Assumption::PAD_PLATING_NOT_CHECKED`] entry). Where it used the soldered layer, the wall's current is in the
    /// result like any via's.
    fn filled_holes(&self) -> BTreeSet<(&'a NetKey, &'a str)> {
        let named = |t: &Terminal| {
            let tag = format!("({})", t.pad_id);
            self.result
                .assumptions
                .iter()
                .any(|a| a.code == Assumption::PAD_PLATING_NOT_CHECKED && a.detail.contains(&tag))
        };
        let mut out = BTreeSet::new();
        for net in &self.problem.nets {
            let pads: Vec<_> = net
                .terminals
                .iter()
                .filter(|t| t.contacts.len() > 1 && (t.soldered.is_none() || named(t)))
                .collect();
            for b in &net.barrels {
                let inside = |t: &&Terminal| t.contacts.iter().any(|c| in_box(b.at, &c.poly.outer));
                if pads.iter().any(inside) {
                    out.insert((&net.net, b.id.as_str()));
                }
            }
        }
        out
    }

    fn inputs(&mut self) {
        let p = self.problem;
        line!(self, "<h2>Inputs</h2>\n<h3>Sources and loads</h3>");
        if p.devices.is_empty() {
            line!(self, "<p>None.</p>");
        } else {
            line!(
                self,
                "<table><tr><th>Device</th><th>Kind</th><th>Value</th><th>Connections</th></tr>"
            );
            for d in &p.devices {
                let (kind, value, ends) = self.device(&d.kind);
                let ends: Vec<String> = ends
                    .iter()
                    .map(|(role, t)| {
                        let pins: Vec<String> = t.pins.iter().map(pin).collect();
                        format!("{role}: {} ({})", self.net(&t.net), pins.join(", "))
                    })
                    .collect();
                line!(
                    self,
                    "<tr><td>{}</td><td>{kind}</td><td>{value}</td><td>{}</td></tr>",
                    esc(&d.id.0),
                    ends.join("<br>")
                );
            }
            line!(self, "</table>");
        }

        line!(self, "<h3>Copper of the nets</h3>");
        line!(
            self,
            "<table><tr><th>Net</th><th>Layers</th><th>Copper area</th><th>Vias and plated holes</th><th>Plating</th>\
             <th>Pads</th></tr>"
        );
        for n in &p.nets {
            let layers: Vec<String> = n.areas.iter().map(|a| self.layer(a.layer)).collect();
            let area: f64 = n
                .areas
                .iter()
                .flat_map(|a| &a.polys)
                .map(|q| q.area_m2())
                .sum();
            let plating = n.barrels.iter().map(|b| b.plating_m);
            let plating = match (
                plating.clone().min_by(f64::total_cmp),
                plating.max_by(f64::total_cmp),
            ) {
                (Some(a), Some(b)) if a == b => given(a, 1e6, "µm"),
                (Some(a), Some(b)) => {
                    format!("{} to {}", given(a, 1e6, "µm"), given(b, 1e6, "µm"))
                }
                _ => DASH.into(),
            };
            line!(
                self,
                "<tr><td>{}</td><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{plating}</td>\
                 <td class=\"n\">{}</td></tr>",
                self.net(&n.net),
                layers.join(", "),
                quantity(area, 1e6, "mm²"),
                n.barrels.len(),
                n.terminals.len(),
            );
        }
        line!(self, "</table>\n<h3>Copper layers and material</h3>");
        line!(self, "<table><tr><th>Layer</th><th>Thickness</th></tr>");
        for l in &p.layers {
            line!(
                self,
                "<tr><td>{}</td><td class=\"n\">{}</td></tr>",
                self.layer(l.index),
                given(l.thickness_m, 1e6, "µm")
            );
        }
        line!(self, "</table>");
        let m = &p.material;
        line!(
            self,
            "<p>Conductivity at 20 °C: {}. Temperature coefficient: {}. Copper temperature: {}{}.</p>",
            given(m.sigma_20, 1e-6, "MS/m"),
            given(m.alpha, 100.0, "%/K"),
            given(m.temp_c, 1.0, "°C"),
            if self.info.temperature_assumed {
                " (assumed)"
            } else {
                ""
            }
        );
    }

    /// Kind, value and connections of a device in words.
    fn device<'d>(
        &self,
        kind: &'d DeviceKind,
    ) -> (
        &'static str,
        String,
        Vec<(&'static str, &'d DeviceTerminal)>,
    ) {
        let ohm = |r: f64| given(r, 1e3, "mΩ");
        match kind {
            DeviceKind::VoltageSource { v, r_out, pos, neg } => (
                "Voltage Source",
                format!("{}, output resistance {}", volts(*v), ohm(*r_out)),
                vec![("Supply", pos), ("Return", neg)],
            ),
            DeviceKind::CurrentSink { i, pos, neg } => (
                "Load",
                given(*i, 1.0, "A"),
                vec![("Supply", pos), ("Return", neg)],
            ),
            DeviceKind::Resistor { r, a, b } => {
                ("Resistor", ohm(*r), vec![("Side 1", a), ("Side 2", b)])
            }
            DeviceKind::Series { r, v_drop, a, b } => (
                "Series Element",
                format!("{}, fixed drop {}", ohm(*r), given(*v_drop, 1e3, "mV")),
                vec![("Input", a), ("Output", b)],
            ),
            DeviceKind::Regulator {
                v_out,
                r_out,
                input,
                in_pos,
                in_neg,
                out_pos,
                out_neg,
            } => (
                "Regulator",
                format!(
                    "{}, output resistance {}, {}",
                    volts(*v_out),
                    ohm(*r_out),
                    match input {
                        RegulatorInput::Efficiency(e) => format!("efficiency {}", percent(*e)),
                        RegulatorInput::Bias(i) => format!("bias current {}", given(*i, 1e3, "mA")),
                    }
                ),
                vec![
                    ("Input", in_pos),
                    ("Input return", in_neg),
                    ("Output", out_pos),
                    ("Output return", out_neg),
                ],
            ),
        }
    }

    fn limit_table(&mut self) {
        line!(self, "<h2>Limits</h2>");
        line!(
            self,
            "<table><tr><th>Limit</th><th>Value</th><th>Where it comes from</th></tr>"
        );
        for l in &self.limits {
            let (value, basis) = match (l.value, l.basis) {
                (None, _) => ("No limit".into(), "Not checked".into()),
                (Some(v), LimitBasis::Confirmed) => (l.show_limit(v), "Set by the user".into()),
                (Some(v), LimitBasis::Estimate { reason }) => (
                    l.show_limit(v),
                    format!(
                        "<strong>Estimate - change it to the value of your design</strong>{}{}",
                        if reason.is_empty() { "" } else { "<br>" },
                        esc(reason)
                    ),
                ),
            };
            line!(
                self,
                "<tr><td>{}</td><td class=\"n\">{value}</td><td>{basis}</td></tr>",
                l.name
            );
        }
        line!(self, "</table>");
    }

    fn assumptions(&mut self) {
        let mut rows: Vec<(String, String)> = Vec::new();
        if self.info.temperature_assumed {
            rows.push((
                format!(
                    "Copper temperature {} (assumed)",
                    given(self.problem.material.temp_c, 1.0, "°C")
                ),
                "Not entered by the user. On a board that runs warmer the drop is larger.".into(),
            ));
        }
        for l in self.limits.iter().filter(|l| l.estimate()) {
            rows.push((
                format!(
                    "{} {} (estimate)",
                    l.name,
                    l.value.map_or_else(String::new, |v| l.show_limit(v))
                ),
                "Not a value of this design: every verdict against it is an estimate, too.".into(),
            ));
        }
        for r in self.impedance {
            let of = format!("Impedance of {} at {}", self.net(r.net), esc(r.seen_from));
            if ac::target_is_estimate(r) {
                rows.push((
                    format!("{of}: target (estimate)"),
                    "Not a value of this design: every verdict against it is an estimate, too."
                        .into(),
                ));
            }
            for a in r.assumptions {
                rows.push((of.clone(), esc(&self.with_net_names(a))));
            }
        }
        let filled = self.filled_holes().len();
        if filled > 0 {
            rows.push((
                "Holes of component pins not checked".into(),
                format!(
                    "Plated holes that hold a component pin: {filled}. The pin is taken to join all layers it touches. The \
                     current in the wall of these holes is not known and not compared with the allowed via current."
                ),
            ));
        }
        // the same limits may come as assumptions of the settings, too: one row for each is enough, unless the two
        // sides disagree on their number
        let given = self.result.assumptions.iter();
        let repeated = given.filter(|a| a.code == LIMIT_ESTIMATE).count()
            == self.limits.iter().filter(|l| l.estimate()).count();
        for a in &self.result.assumptions {
            if repeated && a.code == LIMIT_ESTIMATE {
                continue;
            }
            let what = match a.code.as_str() {
                Assumption::SLOT_AS_ROUND_BARREL => "Slot calculated as a round hole",
                Assumption::PLATING_DEFAULT => "Hole plating assumed",
                Assumption::ISLAND_WITHOUT_TERMINAL => "Copper without a connected pin",
                Assumption::PIN_CURRENT_SHARED => "Current split over several pins",
                Assumption::BARREL_NOT_CONNECTED => "Via that joins no layers",
                Assumption::NET_NOT_A_RAIL => "Drop not checked",
                LIMIT_ESTIMATE => "Limit is an estimate",
                other => other,
            };
            rows.push((esc(what), esc(&self.with_net_names(&a.detail))));
        }
        line!(self, "<h2>Assumptions ({})</h2>", rows.len());
        if rows.is_empty() {
            line!(self, "<p>None reported.</p>");
            return;
        }
        line!(
            self,
            "<table><tr><th>What</th><th>Why, and what it means</th></tr>"
        );
        for (what, why) in rows {
            line!(self, "<tr><td>{what}</td><td>{why}</td></tr>");
        }
        line!(self, "</table>");
    }

    /// Net keys in a sentence of the extractor or the solver, replaced by the names the user knows. Only whole words
    /// are replaced (`net:1` is not part of `net:12`).
    fn with_net_names(&self, sentence: &str) -> String {
        let mut out = String::with_capacity(sentence.len());
        let mut rest = sentence;
        let mut before = None;
        while let Some(c) = rest.chars().next() {
            let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            let hit = if word(before) {
                None
            } else {
                self.info
                    .net_names
                    .keys()
                    .filter(|k| !k.0.is_empty())
                    .find_map(|k| {
                        let tail = rest.strip_prefix(k.0.as_str())?;
                        (!word(tail.chars().next())).then_some((k, tail))
                    })
            };
            if let Some((key, tail)) = hit {
                out.push_str(&self.net_name(key));
                before = key.0.chars().last();
                rest = tail;
            } else {
                out.push(c);
                before = Some(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        out
    }

    fn numerics(&mut self) {
        let m = &self.problem.mesh;
        let nodes: usize = self.result.fields.iter().map(|f| f.nodes.len()).sum();
        let triangles: usize = self.result.fields.iter().map(|f| f.triangles.len()).sum();
        let residual = if self.result.residual.is_finite() {
            format!("{:.1e}", self.result.residual)
        } else {
            NOT_AVAILABLE.into()
        };
        line!(self, "<h2>Detail and residual</h2>");
        line!(
            self,
            "<table><tr><th>Detail</th><td>{}, mesh edges {} to {}</td></tr>",
            esc(&self.info.detail),
            given(m.min_edge_m, 1e3, "mm"),
            given(m.max_edge_m, 1e3, "mm")
        );
        line!(
            self,
            "<tr><th>Mesh</th><td>{nodes} nodes, {triangles} triangles</td></tr>"
        );
        line!(
            self,
            "<tr><th>Residual of the solver</th><td>{residual} (relative)</td></tr></table>"
        );
    }
}

/// `J1.2`, escaped.
fn pin(p: &PinRef) -> String {
    esc(&format!("{}.{}", p.component, p.pin))
}

fn limit_index(kind: ViolationKind) -> usize {
    match kind {
        ViolationKind::VoltageDrop => 0,
        ViolationKind::CurrentDensity => 1,
        ViolationKind::BarrelCurrent => 2,
    }
}

/// Order of a table that starts with the worst row; a value that is not a number counts as the worst.
fn largest_first(a: f64, b: f64) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (false, false) => b.total_cmp(&a),
        (a, b) => b.cmp(&a),
    }
}

/// The point lies in the bounding box of the ring.
fn in_box(p: Point, ring: &[Point]) -> bool {
    let within = |v: f64, of: fn(&Point) -> f64| {
        ring.iter().any(|q| of(q) <= v) && ring.iter().any(|q| of(q) >= v)
    };
    within(p.x, |q| q.x) && within(p.y, |q| q.y)
}

/// Voltage of the mesh node nearest to a place the solver reports.
fn voltage_at(result: &DcResult, at: &Location) -> Option<f64> {
    let away = |p: &Point| {
        let (dx, dy) = (p.x - at.at.x, p.y - at.at.y);
        dx * dx + dy * dy
    };
    result
        .fields
        .iter()
        .filter(|f| f.net == at.net && f.layer == at.layer)
        .flat_map(|f| f.nodes.iter().zip(&f.voltage))
        .filter(|(p, v)| away(p).is_finite() && v.is_finite())
        .min_by(|a, b| away(a.0).total_cmp(&away(b.0)))
        .map(|(_, v)| *v)
}

/// What the drop of a rail is measured from and compared with.
#[derive(Clone, Copy)]
struct Base {
    /// `None` when the result does not tell it.
    zero: Option<Zero>,
    /// The voltage the allowed drop is a share of: |nominal| of the rail, for a return net that of its source. NaN
    /// when it is not known.
    share_of: f64,
}

impl Base {
    fn of(problem: &DcProblem, result: &DcResult, rail: &RailResult) -> Self {
        let worst = voltage_at(result, &rail.worst_at).filter(|_| rail.worst_drop.is_finite());
        if rail.nominal != 0.0 {
            let sign = rail.nominal.signum();
            return Self {
                zero: worst.map(|v| Zero::Supply {
                    volts: v + rail.worst_drop * sign,
                    sign,
                }),
                share_of: rail.nominal.abs(),
            };
        }
        // The result does not name the source a return net belongs to. It is the first one with a pin that lies
        // `worst_drop` away from the worst place; pins on the net itself go first (a series part may lie between).
        let source = |own: bool| {
            let worst = worst?;
            problem.devices.iter().find_map(|d| {
                let (v, pos, neg) = match &d.kind {
                    DeviceKind::VoltageSource { v, pos, neg, .. } => (*v, pos, neg),
                    DeviceKind::Regulator {
                        v_out,
                        out_pos,
                        out_neg,
                        ..
                    } => (*v_out, out_pos, out_neg),
                    _ => return None,
                };
                [neg, pos]
                    .into_iter()
                    .filter(|t| (t.net == rail.net) == own)
                    .find_map(|t| {
                        let pin = result
                            .pins
                            .iter()
                            .find(|p| p.net == t.net && t.pins.contains(&p.pin))?;
                        let miss = ((worst - pin.voltage).abs() - rail.worst_drop).abs();
                        (miss <= 1e-6 + rail.worst_drop.abs() * 1e-3)
                            .then_some((pin.voltage, v.abs()))
                    })
            })
        };
        match source(true).or_else(|| source(false)) {
            Some((volts, share_of)) => Self {
                zero: Some(Zero::Return { volts }),
                share_of,
            },
            None => Self {
                zero: None,
                share_of: f64::NAN,
            },
        }
    }
}
