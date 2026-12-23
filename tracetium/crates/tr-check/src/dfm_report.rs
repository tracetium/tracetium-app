//! The DFM report file (R5 phase 5, QUEUE Q-151): one HTML page of own layout – what was checked (board or
//! fabrication files, profile, how far the profile is verified), the notes, one row per check with its limit and
//! counts, the copper balance, then every finding with its place as a `tracetium://` link. Built from a finished
//! [`DfmResult`]; nothing is checked here and nothing is written (the caller writes the file when the user asks
//! for a report).

use crate::dfm::{CheckState, DfmResult, Profile};
use crate::report::{esc, location_link};
use crate::violation::Severity;
use std::fmt::Write as _;
use tr_model::Board;

/// What the page says about the run besides the result.
#[derive(Debug, Clone, Default)]
pub struct DfmReportInfo<'a> {
    /// Board document name (`Main.PcbDoc`).
    pub board: &'a str,
    pub project: &'a str,
    /// Date and time of the run as text.
    pub date: &'a str,
    pub elapsed_ms: Option<f64>,
    /// `None` = the board was checked; `Some(folder)` = the fabrication files of that folder.
    pub files: Option<&'a str>,
}

/// File name of the report of a board: `DFM Check - <board without extension>.html`.
pub fn file_name(board_doc: &str) -> String {
    let base = board_doc.rsplit(['/', '\\']).next().unwrap_or(board_doc);
    let stem = match base.rfind('.') {
        Some(i) if i > 0 => &base[..i],
        _ => base,
    };
    format!("DFM Check - {stem}.html")
}

/// The report page. `board` = what was checked (the board, or the board read from the files) – its origin turns
/// the places into board coordinates.
pub fn html(board: &Board, info: &DfmReportInfo, profile: &Profile, res: &DfmResult) -> String {
    let mm = tr_model::units::to_mm;
    let o = board.origin();
    let mut h = String::with_capacity(4096 + res.findings.len() * 300);
    let title = format!("DFM Check – {}", info.board);
    let _ = write!(
        h,
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{}</title>\n<style>\
body{{font-family:sans-serif;margin:24px;color:#222}}table{{border-collapse:collapse;margin:8px 0 20px}}\
td,th{{border:1px solid #bbb;padding:3px 8px;text-align:left;vertical-align:top}}th{{background:#eee}}\
.err{{color:#b00020}}.wrn{{color:#8a5a00}}.note{{background:#fff6d6;padding:6px 10px;border-left:4px solid #e0b000}}\
</style></head><body>\n<h1>{}</h1>\n",
        esc(&title),
        esc(&title)
    );
    let _ = writeln!(h, "<table>");
    let row = |h: &mut String, k: &str, v: &str| {
        let _ = writeln!(h, "<tr><th>{}</th><td>{}</td></tr>", esc(k), esc(v));
    };
    row(&mut h, "Board", info.board);
    if !info.project.is_empty() {
        row(&mut h, "Project", info.project);
    }
    row(
        &mut h,
        "Checked",
        &match info.files {
            None => "the board design".to_string(),
            Some(f) => format!("the fabrication files in {f}"),
        },
    );
    row(&mut h, "Profile", &profile.title());
    row(&mut h, "Profile trust", &profile.trust_text());
    if let Some(u) = &profile.capability_page {
        row(&mut h, "Capability page", u);
    }
    row(&mut h, "Date", info.date);
    if let Some(ms) = info.elapsed_ms {
        row(&mut h, "Duration", &format!("{ms:.0} ms"));
    }
    row(
        &mut h,
        "Result",
        &format!("{} errors, {} warnings", res.errors(), res.warnings()),
    );
    let _ = writeln!(h, "</table>");
    if !res.notes.is_empty() {
        let _ = writeln!(h, "<h2>Notes – how far to trust the result</h2>");
        for n in &res.notes {
            let _ = writeln!(h, "<p class=\"note\">{}</p>", esc(n));
        }
    }
    let _ = writeln!(h, "<h2>Checks</h2>\n<table><tr><th>Check</th><th>Minimum</th><th>Recommended</th><th>Errors</th><th>Warnings</th></tr>");
    for s in &res.summary {
        let (min, rec) = match s.state {
            CheckState::Checked => (
                s.limit.0.clone(),
                if s.limit.1.is_empty() {
                    "–".into()
                } else {
                    s.limit.1.clone()
                },
            ),
            CheckState::NoLimit => ("not checked – no limit in the profile".into(), "–".into()),
            CheckState::NotInFiles => {
                ("not checked – the files do not carry it".into(), "–".into())
            }
        };
        let _ = writeln!(
            h,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(s.check.name()),
            esc(&min),
            esc(&rec),
            s.errors,
            s.warnings
        );
    }
    let _ = writeln!(h, "</table>");
    if !res.copper.is_empty() {
        let _ = writeln!(
            h,
            "<h2>Copper balance</h2>\n<table><tr><th>Layer</th><th>Copper</th></tr>"
        );
        for (i, pct) in &res.copper {
            let _ = writeln!(h, "<tr><td>L{}</td><td>{pct:.1} %</td></tr>", i + 1);
        }
        let _ = writeln!(h, "</table>");
        if let Some(t) = balance_text(&res.copper) {
            let _ = writeln!(h, "<p>{}</p>", esc(&t));
        }
    }
    let _ = writeln!(h, "<h2>Findings ({})</h2>", res.findings.len());
    if res.findings.is_empty() {
        let _ = writeln!(h, "<p>None.</p>");
    } else {
        let _ = writeln!(
            h,
            "<table><tr><th>Severity</th><th>Check</th><th>Message</th><th>Location (mm)</th></tr>"
        );
        for f in &res.findings {
            let v = &f.violation;
            let (cls, sev) = match v.severity {
                Severity::Error => ("err", "Error"),
                Severity::Warning => ("wrn", "Warning"),
            };
            let (x, y) = (mm(v.at.x - o.x), mm(v.at.y - o.y));
            let _ = writeln!(
                h,
                "<tr><td class=\"{cls}\">{sev}</td><td>{}</td><td>{}</td><td><a href=\"{}\">({x:.3}, {y:.3})</a></td></tr>",
                esc(f.check.name()),
                esc(&v.message),
                esc(&location_link(info.board, x, y))
            );
        }
        let _ = writeln!(h, "</table>");
    }
    h.push_str("<p><small>Tracetium DFM Check – offline; nothing was uploaded.</small></p>\n</body></html>\n");
    h
}

/// The copper balance in one sentence: every layer's share and the largest difference of two opposite layers
/// (L1 / Ln, L2 / Ln-1 …). `None` without layers.
pub fn balance_text(copper: &[(u8, f64)]) -> Option<String> {
    if copper.is_empty() {
        return None;
    }
    let list: Vec<String> = copper
        .iter()
        .map(|(i, p)| format!("L{} {p:.0} %", i + 1))
        .collect();
    let n = copper.len();
    let mut worst: Option<(usize, f64)> = None;
    for k in 0..n / 2 {
        let d = (copper[k].1 - copper[n - 1 - k].1).abs();
        if worst.is_none_or(|(_, w)| d > w) {
            worst = Some((k, d));
        }
    }
    Some(match worst {
        Some((k, d)) => format!(
            "copper balance: {}; opposite layers differ by at most {d:.0} % (L{} / L{})",
            list.join(", "),
            copper[k].0 + 1,
            copper[n - 1 - k].0 + 1
        ),
        None => format!("copper balance: {}", list.join(", ")),
    })
}
