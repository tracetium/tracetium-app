//! The Design Rule Check report page (spec Q-041 §4.4, acceptance §8.3: the report names each rule).
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::report::{file_name, html, location_link, ReportInfo};
use tr_check::{run_batch, BatchOptions, TypeState};
use tr_model::RuleType;

fn run(b: &tr_model::Board, o: &BatchOptions) -> tr_check::BatchResult {
    run_batch(b, o, &AtomicBool::new(false), &mut |_| {})
}

fn info<'a>() -> ReportInfo<'a> {
    ReportInfo {
        board: "Zoo <1>.PcbDoc",
        project: "Demo & Co",
        date: "2026-11-12 15:00",
        elapsed_ms: Some(12.4),
    }
}

#[test]
fn zoo_report_names_every_rule_type_rule_and_violation() {
    let b = zoo_board();
    let o = BatchOptions::default();
    let r = run(&b, &o);
    let page = html(&b, &info(), &o, &r);
    assert!(page.starts_with("<!DOCTYPE html>"));
    assert!(page.trim_end().ends_with("</html>"));
    // header: escaped names, date, units, options
    assert!(page.contains("<h1>Design Rule Check - Zoo &lt;1&gt;.PcbDoc</h1>"));
    assert!(page.contains("Project: Demo &amp; Co"));
    assert!(page.contains("Date: 2026-11-12 15:00"));
    assert!(page.contains("Units: mm"));
    assert!(page.contains("Time: 12 ms"));
    assert!(page.contains("at most 500 violations listed"));
    assert!(page.contains(&format!("{} violations", r.total)));
    // every summary row: the type and the names of its enabled rules
    assert!(!r.summary.is_empty());
    for s in &r.summary {
        assert!(
            page.contains(&format!("<tr><td>{}</td>", s.ty.display_name())),
            "{:?}",
            s.ty
        );
        assert_eq!(s.rules, s.rule_names.len());
        for n in &s.rule_names {
            assert!(page.contains(n.as_str()), "rule {n}");
        }
    }
    // every listed violation: message, rule heading, location link
    for v in &r.violations {
        let text = v
            .message
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        assert!(page.contains(&text), "{}", v.message);
        if !v.rule_name.is_empty() {
            assert!(
                page.contains(&format!("Rule \"{}\"", v.rule_name)),
                "{}",
                v.rule_name
            );
        }
        let x = tr_model::units::to_mm(v.at.x - b.origin().x);
        let y = tr_model::units::to_mm(v.at.y - b.origin().y);
        let link = location_link("Zoo <1>.PcbDoc", x, y);
        assert!(link.starts_with("tracetium://Zoo%20%3C1%3E.PcbDoc?at="));
        assert!(page.contains(&format!("href=\"{link}\"")), "{link}");
    }
    assert_eq!(page.matches("<a href=").count(), r.violations.len());
    // one section per type that has listed violations, with its count
    let clr = r
        .summary
        .iter()
        .find(|s| s.ty == RuleType::Clearance)
        .unwrap();
    assert!(page.contains(&format!("<h3>Clearance ({})</h3>", clr.count)));
    assert!(page.contains("<h3>Short-Circuit (1)</h3>"));
    assert_eq!(file_name("Zoo.PcbDoc"), "Design Rule Check - Zoo.html");
}

#[test]
fn report_states_the_listing_limit_and_what_was_not_evaluated() {
    let b = zoo_board();
    let mut o = BatchOptions {
        stop_after: 3,
        ..BatchOptions::default()
    };
    o.types.remove(&RuleType::Width);
    let r = run(&b, &o);
    assert!(r.total > 3);
    let page = html(&b, &info(), &o, &r);
    assert!(page.contains("at most 3 violations listed (every violation is counted)"));
    assert!(page.contains(&format!("{} violations, listed 3 of them", r.total)));
    assert_eq!(page.matches("<a href=").count(), 3);
    // the unticked type is in the table and in the warning block (KB-0106)
    assert!(r
        .summary
        .iter()
        .any(|s| s.ty == RuleType::Width && s.state == TypeState::NotTicked));
    assert!(page.contains("<td>Width</td>"));
    assert!(page.contains("no – not ticked for the batch check"));
    assert!(page.contains("id=\"warnings\""));
    for w in &r.warnings {
        assert!(
            page.contains(&w.replace('"', "&quot;").replace('\'', "&#39;")),
            "{w}"
        );
    }
    // a section whose list was cut says so
    let clr = r
        .summary
        .iter()
        .find(|s| s.ty == RuleType::Clearance)
        .unwrap();
    let listed = r
        .violations
        .iter()
        .filter(|v| v.rule_type == Some(RuleType::Clearance))
        .count();
    if listed > 0 && listed < clr.count {
        assert!(page.contains(&format!(
            "<h3>Clearance ({listed} listed of {})</h3>",
            clr.count
        )));
    }
}

#[test]
fn clean_board_report_has_no_violation_section() {
    let b = clean_board();
    let o = BatchOptions {
        stop_after: 0,
        ..BatchOptions::default()
    };
    let r = run(&b, &o);
    let page = html(&b, &ReportInfo::default(), &o, &r);
    assert!(page.contains("<p id=\"total\" class=\"ok\">0 violations</p>"));
    assert!(page.contains("all violations listed"));
    assert!(!page.contains("<h2>Violations</h2>"));
    assert!(!page.contains("id=\"warnings\""));
    assert!(!page.contains("Project:"));
    assert!(page.contains("<h1>Design Rule Check - </h1>"));
}
