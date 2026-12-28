//! The numbers of Reports › Net Lengths: by net, by net class and by differential pair.
use std::collections::BTreeMap;

use tr_model::{Board, NetId};
use tr_route::net_lengths::{net_lengths, NetLength};

use super::board_info::{Source, Unrouted};
use super::table::{Cell, Place, Row, Table};

/// The tables of the window, in the order of its tabs.
pub fn tables(s: &Source) -> Vec<Table> {
    let lengths = net_lengths(s.board);
    let l = Lengths {
        board: s.board,
        lengths: &lengths,
        unrouted: s.unrouted,
    };
    vec![nets(s, &l), classes(s, &l), pairs(s, &l)]
}

struct Lengths<'a> {
    board: &'a Board,
    lengths: &'a BTreeMap<NetId, NetLength>,
    unrouted: &'a Unrouted,
}

impl Lengths<'_> {
    fn of(&self, net: NetId) -> NetLength {
        self.lengths.get(&net).copied().unwrap_or_default()
    }
    fn open(&self, net: NetId) -> usize {
        self.unrouted.get(&net).map_or(0, Vec::len)
    }
    fn name(&self, net: NetId) -> &str {
        self.board.net_name(Some(net)).unwrap_or_default()
    }
}

fn nets(s: &Source, l: &Lengths) -> Table {
    let u = s.unit;
    let heads = [
        "Net".to_string(),
        "Classes".into(),
        u.head("Total"),
        u.head("Tracks"),
        u.head("In Vias"),
        "Vias".into(),
        "To Route".into(),
        u.head("Rule Min"),
        u.head("Rule Max"),
        "State".into(),
    ];
    let mut t = Table::new("Nets", &[], "The board has no nets");
    t.heads = heads.into();
    let mut classes: BTreeMap<NetId, Vec<&str>> = BTreeMap::new();
    for c in s.board.net_classes().iter() {
        for n in &c.nets {
            classes.entry(*n).or_default().push(&c.name);
        }
    }
    let has_rule = s
        .board
        .rules()
        .iter()
        .any(|r| matches!(r.kind, tr_model::RuleKind::Length { .. }));
    let mut pads: BTreeMap<NetId, usize> = BTreeMap::new();
    for n in s.board.pads().iter().filter_map(|p| p.net) {
        *pads.entry(n).or_default() += 1;
    }
    for n in s.board.nets().iter() {
        let (len, open) = (l.of(n.id), l.open(n.id));
        let rule = has_rule.then(|| s.board.length_rule(n.id)).flatten();
        // a maximum below the minimum is no limit, as in the tuner's window
        let max = rule.filter(|(min, max)| max > min).map(|r| r.1);
        let state = if open > 0 {
            "Not routed"
        } else if len.total() == 0.0 && pads.get(&n.id).is_none_or(|p| *p < 2) {
            // one pin or none: a length rule has nothing to measure
            "Nothing to route"
        } else if rule.is_some_and(|r| len.total() < r.0 as f64) {
            "Too short"
        } else if max.is_some_and(|m| len.total() > m as f64) {
            "Too long"
        } else if rule.is_some() {
            "Within the rule"
        } else {
            ""
        };
        let limit = |c: Option<i64>| c.map_or_else(Cell::default, |c| u.length(c));
        let of = classes.get(&n.id).map(|c| c.join("; "));
        let cells = vec![
            Cell::text(&n.name),
            Cell::text(of.unwrap_or_default()),
            u.long(len.total()),
            u.long(len.routed),
            u.long(len.in_vias),
            Cell::count(len.vias),
            Cell::count(open),
            limit(rule.map(|r| r.0)),
            limit(max),
            Cell::text(state),
        ];
        t.rows.push(Row::at(cells, Place::Nets(vec![n.id])));
    }
    t
}

fn classes(s: &Source, l: &Lengths) -> Table {
    let u = s.unit;
    let heads = [
        "Class".to_string(),
        "Nets".into(),
        u.head("Sum"),
        u.head("Shortest"),
        "Shortest Net".into(),
        u.head("Longest"),
        "Longest Net".into(),
        u.head("Difference"),
        "To Route".into(),
    ];
    let mut t = Table::new("Classes", &[], "The board has no net classes");
    t.heads = heads.into();
    for c in s.board.net_classes().iter() {
        let members = || c.nets.iter().map(|n| (l.of(*n).total(), *n));
        let short = members().min_by(|a, b| a.0.total_cmp(&b.0));
        let long = members().max_by(|a, b| a.0.total_cmp(&b.0));
        let mut cells = vec![
            Cell::text(&c.name),
            Cell::count(c.nets.len()),
            u.long(members().map(|m| m.0).sum()),
        ];
        for end in [short, long] {
            cells.push(end.map_or_else(Cell::default, |e| u.long(e.0)));
            cells.push(Cell::text(end.map_or("", |e| l.name(e.1))));
        }
        let difference = short.zip(long).map(|(a, b)| u.long(b.0 - a.0));
        cells.push(difference.unwrap_or_default());
        cells.push(Cell::count(c.nets.iter().map(|n| l.open(*n)).sum()));
        t.rows.push(Row::at(cells, Place::Nets(c.nets.clone())));
    }
    t
}

fn pairs(s: &Source, l: &Lengths) -> Table {
    let u = s.unit;
    let heads = [
        "Pair".to_string(),
        "Positive Net".into(),
        u.head("Positive"),
        "Negative Net".into(),
        u.head("Negative"),
        u.head("Difference"),
        "To Route".into(),
    ];
    let empty = "The board has no differential pairs";
    let mut t = Table::new("Differential Pairs", &[], empty);
    t.heads = heads.into();
    for d in s.board.diff_pairs().iter() {
        let [p, n] = [d.positive, d.negative].map(|n| l.of(n).total());
        let cells = vec![
            Cell::text(&d.name),
            Cell::text(l.name(d.positive)),
            u.long(p),
            Cell::text(l.name(d.negative)),
            u.long(n),
            u.long((p - n).abs()),
            Cell::count(l.open(d.positive) + l.open(d.negative)),
        ];
        let place = Place::Nets(vec![d.positive, d.negative]);
        t.rows.push(Row::at(cells, place));
    }
    t
}
