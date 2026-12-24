//! The Design Rule Check report (spec Q-041 §4.4): one HTML page of own layout – header (board, date, units,
//! options), a warning block (everything that was NOT evaluated), the table rule type → count that names every
//! enabled rule, then the listed violations per rule type and rule (message, layer, location).
//!
//! Every location is a link `tracetium://<board>?at=x,y` (millimetres from the board origin). The text is built
//! from a finished [`BatchResult`]; nothing is checked here and nothing is written to disk (the caller decides
//! whether a file is wanted – Create Report File).

use crate::batch::{BatchOptions, BatchResult, TypeState};
use crate::violation::Violation;
use std::fmt::Write as _;
use tr_model::Board;

/// What the page says about the run besides the result.
#[derive(Debug, Clone, Default)]
pub struct ReportInfo<'a> {
    /// Board document name (`Main.PcbDoc`).
    pub board: &'a str,
    /// Project name; empty = a board without a project.
    pub project: &'a str,
    /// Date and time of the run as text (the caller's clock and format).
    pub date: &'a str,
    /// Duration of the check in milliseconds.
    pub elapsed_ms: Option<f64>,
}

/// File name of the report of a board: `Design Rule Check - <board without extension>.html`.
pub fn file_name(board_doc: &str) -> String {
    let base = board_doc.rsplit(['/', '\\']).next().unwrap_or(board_doc);
    let stem = match base.rfind('.') {
        Some(i) if i > 0 => &base[..i],
        _ => base,
    };
    format!("Design Rule Check - {stem}.html")
}

/// Text → HTML text.
pub(crate) fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

/// Text → the path part of a link (everything but unreserved characters percent-encoded).
fn url(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            let _ = write!(o, "%{b:02X}");
        }
    }
    o
}

/// The link of a board location: `tracetium://<board>?at=x,y` with x, y in millimetres from the board origin.
pub fn location_link(board_doc: &str, x_mm: f64, y_mm: f64) -> String {
    format!("tracetium://{}?at={x_mm:.3},{y_mm:.3}", url(board_doc))
}

const STYLE: &str = "body{font:14px/1.45 system-ui,sans-serif;margin:24px;color:#1c2128;background:#fff}\
h1{font-size:20px;margin:0 0 4px}h2{font-size:16px;margin:28px 0 8px}h3{font-size:14px;margin:18px 0 6px}\
table{border-collapse:collapse;margin:6px 0}th,td{border:1px solid #c9d1d9;padding:3px 9px;text-align:left;\
vertical-align:top}th{background:#eef1f4}td.n{text-align:right}.meta{color:#57606a}\
.warn{background:#fff8c5;border:1px solid #d4a72c;padding:8px 14px;margin:14px 0}.warn ul{margin:4px 0 0 18px;\
padding:0}.ok{color:#1a7f37}.bad{color:#b42318;font-weight:600}.muted{color:#57606a}";

/// The report page. `board` is the checked board (layer names, origin), `opts` the options the run used.
pub fn html(board: &Board, info: &ReportInfo, opts: &BatchOptions, res: &BatchResult) -> String {
    let mut o = String::new();
    let title = format!("Design Rule Check - {}", info.board);
    let _ = write!(
        o,
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n\
         <style>{STYLE}</style>\n</head>\n<body>\n<h1>{}</h1>\n",
        esc(&title),
        esc(&title)
    );
    // header
    let mut meta: Vec<String> = Vec::new();
    if !info.project.is_empty() {
        meta.push(format!("Project: {}", esc(info.project)));
    }
    if !info.date.is_empty() {
        meta.push(format!("Date: {}", esc(info.date)));
    }
    meta.push("Units: mm (locations from the board origin)".into());
    if let Some(ms) = info.elapsed_ms {
        meta.push(format!("Time: {ms:.0} ms"));
    }
    let _ = writeln!(o, "<p class=\"meta\">{}</p>", meta.join(" · "));
    let limit = if opts.stop_after == 0 {
        "all violations listed".to_string()
    } else {
        format!("at most {} violations listed", opts.stop_after)
    };
    let necks = if opts.polygon_necks { "on" } else { "off" };
    let thermals = match opts.starved_thermals {
        Some(p) => format!("on (below {p} % of the spokes, on a fresh pour of every polygon)"),
        None => "off".to_string(),
    };
    let broken = if opts.broken_planes { "on" } else { "off" };
    let dead = match opts.dead_copper {
        Some(a) => {
            let mil = tr_model::units::mil(1.0) as f64;
            format!(
                "on (islands from {:.0} sq mil = {}, copper without a net always)",
                a / (mil * mil),
                crate::copper::area_text(a)
            )
        }
        None => "off".to_string(),
    };
    let _ = writeln!(
        o,
        "<p class=\"meta\">Options: {} rule types ticked for the batch check · {limit} (every violation is \
         counted) · polygon necks {necks} · starved thermals {thermals} · broken planes {broken} · dead copper \
         {}</p>",
        opts.types.len(),
        esc(&dead)
    );
    if res.cancelled {
        o.push_str(
            "<div class=\"warn\"><b>The check was cancelled – this result is incomplete.</b></div>\n",
        );
    }
    let class = if res.total == 0 { "ok" } else { "bad" };
    let _ = writeln!(
        o,
        "<p id=\"total\" class=\"{class}\">{}</p>",
        esc(&res.listed_text())
    );
    // everything the reader must know to trust the result
    if !res.warnings.is_empty() {
        o.push_str("<div class=\"warn\" id=\"warnings\"><b>Not evaluated</b>\n<ul>\n");
        for w in &res.warnings {
            let _ = writeln!(o, "<li>{}</li>", esc(w));
        }
        o.push_str("</ul>\n</div>\n");
    }
    // rule type → count
    o.push_str(
        "<h2>Rules</h2>\n<table id=\"summary\">\n<tr><th>Rule type</th><th>Rules</th><th>Checked</th>\
         <th>Violations</th></tr>\n",
    );
    for s in &res.summary {
        let (state, count) = match s.state {
            TypeState::Checked => ("yes", s.count.to_string()),
            TypeState::NotTicked => ("no – not ticked for the batch check", "–".to_string()),
            TypeState::NoCheck => ("no – not checked in this version", "–".to_string()),
        };
        let rules = if s.rule_names.is_empty() {
            "<span class=\"muted\">no enabled rule</span>".to_string()
        } else {
            s.rule_names
                .iter()
                .map(|n| esc(n))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            o,
            "<tr><td>{}</td><td>{rules}</td><td>{state}</td><td class=\"n\">{count}</td></tr>",
            esc(s.ty.display_name())
        );
    }
    for (name, count) in &res.report_options {
        let _ = writeln!(
            o,
            "<tr><td>{}</td><td><span class=\"muted\">report option</span></td><td>yes</td>\
             <td class=\"n\">{count}</td></tr>",
            esc(name)
        );
    }
    o.push_str("</table>\n");
    // the listed violations: type (list order), then rule
    if !res.violations.is_empty() {
        o.push_str("<h2>Violations</h2>\n");
    }
    let mut types: Vec<&str> = Vec::new();
    for v in &res.violations {
        if !types.contains(&v.type_name()) {
            types.push(v.type_name());
        }
    }
    for ty in types {
        let group: Vec<&Violation> = res
            .violations
            .iter()
            .filter(|v| v.type_name() == ty)
            .collect();
        let found = match &group[0].rule_type {
            Some(t) => res.summary.iter().find(|s| &s.ty == t).map(|s| s.count),
            None => res
                .report_options
                .iter()
                .find(|(n, _)| n == ty)
                .map(|(_, c)| *c),
        }
        .unwrap_or(group.len());
        let listed = if found == group.len() {
            format!("{found}")
        } else {
            format!("{} listed of {found}", group.len())
        };
        let _ = writeln!(o, "<h3>{} ({listed})</h3>", esc(ty));
        // rules of the type in order of first appearance
        let mut names: Vec<&str> = Vec::new();
        for v in &group {
            if !names.contains(&v.rule_name.as_str()) {
                names.push(&v.rule_name);
            }
        }
        for name in names {
            let rows: Vec<&Violation> = group
                .iter()
                .copied()
                .filter(|v| v.rule_name == name)
                .collect();
            let head = if name.is_empty() {
                "no rule named".to_string()
            } else {
                format!("Rule \"{}\"", esc(name))
            };
            let _ = writeln!(
                o,
                "<table>\n<tr><th colspan=\"3\">{head} – {}</th></tr>\n\
                 <tr><th>Violation</th><th>Layer</th><th>Location</th></tr>",
                rows.len()
            );
            for v in rows {
                let layer = v
                    .layer
                    .map(|l| board.stackup().layer_name(l).to_string())
                    .unwrap_or_default();
                let x = tr_model::units::to_mm(v.at.x.saturating_sub(board.origin().x));
                let y = tr_model::units::to_mm(v.at.y.saturating_sub(board.origin().y));
                let _ = writeln!(
                    o,
                    "<tr><td>{}</td><td>{}</td><td><a href=\"{}\">{x:.3}, {y:.3}</a></td></tr>",
                    esc(&v.message),
                    esc(&layer),
                    esc(&location_link(info.board, x, y))
                );
            }
            o.push_str("</table>\n");
        }
    }
    o.push_str("</body>\n</html>\n");
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_links() {
        assert_eq!(file_name("Main.PcbDoc"), "Design Rule Check - Main.html");
        assert_eq!(
            file_name("sub/dir\\My Board.v2.PcbDoc"),
            "Design Rule Check - My Board.v2.html"
        );
        assert_eq!(file_name(".PcbDoc"), "Design Rule Check - .PcbDoc.html");
        assert_eq!(
            location_link("My Board.PcbDoc", 1.0, -2.5),
            "tracetium://My%20Board.PcbDoc?at=1.000,-2.500"
        );
        assert_eq!(
            esc("a<b & \"c\" > 'd'"),
            "a&lt;b &amp; &quot;c&quot; &gt; &#39;d&#39;"
        );
    }
}
