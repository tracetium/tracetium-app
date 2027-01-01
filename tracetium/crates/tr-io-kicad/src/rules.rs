//! Net classes and board constraints of a project file (`.kicad_pro`, JSON) → the model's net classes and design
//! rules (read only in this build; R-kicad §8).
//!
//! Where the values live (observed on the project files of release 7.0.11): `net_settings.classes` (one object per
//! class: `name`, `clearance`, `track_width`, `via_diameter`, `via_drill`, `diff_pair_width`, `diff_pair_gap` … in
//! millimetres), `net_settings.netclass_patterns` (`{"netclass", "pattern"}` in file order) and
//! `board.design_settings.rules` (`min_clearance`, `min_track_width`, `min_via_diameter` …).
//!
//! The rules are handed to the model as rule records ([`tr_model::rule_record`]), so the rules editor, the checks
//! and the router read them like every other rule. Every record carries the project-file key it came from in its
//! `COMMENT`, and nothing of it is written back yet.
//!
//! Not measured yet: how a net that matches several patterns is classed (first pattern in file order here), pattern
//! forms other than a plain name and the `*` / `?` wildcards, the older `nets` list inside a class.

use crate::num::coord_to_mm;
use crate::range::MAX_COORD;
use tr_model::units::{Coord, UNITS_PER_MM};
use tr_model::{Board, BoardBuilder, NetId};

/// One class of `net_settings.classes`: its name and the lengths it carries (key as the file spells it).
#[derive(Debug, Clone, PartialEq)]
pub struct ClassRow {
    pub name: String,
    pub values: Vec<(String, Coord)>,
    /// Net names listed inside the class (older project files; unverified form).
    pub nets: Vec<String>,
}

impl ClassRow {
    pub fn value(&self, key: &str) -> Option<Coord> {
        self.values.iter().find(|(k, _)| k == key).map(|(_, v)| *v)
    }
}

/// What a project file says about net classes and board constraints.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectRules {
    pub classes: Vec<ClassRow>,
    /// `(pattern, class)` in file order.
    pub patterns: Vec<(String, String)>,
    /// `(net, class)` of `netclass_assignments`.
    pub assignments: Vec<(String, String)>,
    /// The numeric keys of `board.design_settings.rules` that are lengths, in file order.
    pub constraints: Vec<(String, Coord)>,
    /// Keys of `board.design_settings.rules` that are no lengths (switches, counts): kept in the file, not mapped.
    pub other_keys: Vec<String>,
}

impl ProjectRules {
    pub fn constraint(&self, key: &str) -> Option<Coord> {
        self.constraints
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| *v)
    }
    /// Nothing to map (a project file without classes and constraints, or a sheet / board opened alone).
    pub fn is_empty(&self) -> bool {
        self.classes.is_empty() && self.constraints.is_empty()
    }
}

/// The class every net without another class belongs to.
pub const DEFAULT_CLASS: &str = "Default";

/// Keys of `board.design_settings.rules` that hold no length.
const NOT_A_LENGTH: [&str; 3] = [
    "min_resolved_spokes",
    "max_error",
    "solder_paste_margin_ratio",
];

/// A JSON number of millimetres → internal units. The files spell 0.2 as `0.19999999999999998`: rounding to the
/// nanometre gives the value the user typed. `Ok(None)` = no number, `Err` = a number beyond [`MAX_COORD`]; `key` and
/// `owner` name it in the sentence.
fn length(v: &serde_json::Value, key: &str, owner: &str) -> Result<Option<Coord>, String> {
    let Some(mm) = v.as_f64() else {
        return Ok(None);
    };
    // the cast saturates, so a huge number stays beyond the limit
    let c = ((mm * 1e6).round() as Coord).saturating_mul(100);
    if (-MAX_COORD..=MAX_COORD).contains(&c) {
        Ok(Some(c))
    } else {
        Err(format!(
            "the project file is damaged – {key} of {owner} is {v} mm, beyond the {} mm a size is read up to",
            MAX_COORD / UNITS_PER_MM
        ))
    }
}

/// Read the net classes and constraints of a project file's text.
pub fn read_project_rules(text: &str) -> Result<ProjectRules, String> {
    let j: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("not a readable project file: {e}"))?;
    let mut out = ProjectRules::default();
    let ns = &j["net_settings"];
    for c in ns["classes"].as_array().into_iter().flatten() {
        let Some(o) = c.as_object() else { continue };
        let name = o
            .get("name")
            .and_then(|n| n.as_str())
            .unwrap_or(DEFAULT_CLASS)
            .to_string();
        let mut values = Vec::new();
        for (k, v) in o {
            // widths of schematic wires and buses are in another unit and belong to the sheets
            if matches!(
                k.as_str(),
                "wire_width" | "bus_width" | "line_style" | "priority"
            ) {
                continue;
            }
            if let Some(l) = length(v, k, &format!("net class \"{name}\""))? {
                values.push((k.clone(), l));
            }
        }
        let nets = o
            .get("nets")
            .and_then(|n| n.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        out.classes.push(ClassRow { name, values, nets });
    }
    for p in ns["netclass_patterns"].as_array().into_iter().flatten() {
        if let (Some(c), Some(p)) = (p["netclass"].as_str(), p["pattern"].as_str()) {
            out.patterns.push((p.to_string(), c.to_string()));
        }
    }
    if let Some(m) = ns["netclass_assignments"].as_object() {
        for (net, c) in m {
            // one class name, or a list of them (the first one is taken)
            let class = c.as_str().or_else(|| {
                c.as_array()
                    .and_then(|a| a.first())
                    .and_then(|s| s.as_str())
            });
            if let Some(class) = class {
                out.assignments.push((net.clone(), class.to_string()));
            }
        }
    }
    if let Some(r) = j["board"]["design_settings"]["rules"].as_object() {
        for (k, v) in r {
            let l = if NOT_A_LENGTH.contains(&k.as_str()) {
                None
            } else {
                length(v, k, "the board constraints")?
            };
            match l {
                Some(l) => out.constraints.push((k.clone(), l)),
                None => out.other_keys.push(k.clone()),
            }
        }
    }
    Ok(out)
}

/// Does a class pattern name this net? A plain name, or `*` (any run of characters) and `?` (one character).
pub fn pattern_matches(pattern: &str, net: &str) -> bool {
    fn rec(p: &[char], n: &[char]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some(('*', rest)) => (0..=n.len()).any(|i| rec(rest, &n[i..])),
            Some(('?', rest)) => !n.is_empty() && rec(rest, &n[1..]),
            Some((c, rest)) => n.first() == Some(c) && rec(rest, &n[1..]),
        }
    }
    if !pattern.contains(['*', '?']) {
        return pattern == net;
    }
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), net.chars().collect());
    rec(&p, &n)
}

/// What [`apply`] did, for the open report and the rules window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    /// Rules added to the board.
    pub rules: usize,
    /// Net classes added (the default class included) with their member counts.
    pub classes: Vec<(String, usize)>,
    /// Patterns and assignments that name no net of the board.
    pub unmatched: Vec<String>,
    /// Patterns and assignments that name a class the file does not define.
    pub unknown_class: Vec<String>,
    /// Keys of the project file's constraints that have no rule here (kept in the file, not checked here).
    pub not_mapped: Vec<String>,
}

impl Applied {
    /// One line for the Messages panel.
    pub fn summary(&self) -> String {
        let mut s = format!(
            "{} design rules and {} net classes read from the project file",
            self.rules,
            self.classes.len()
        );
        if !self.not_mapped.is_empty() {
            s.push_str(&format!(
                "; {} of its constraints are not evaluated here ({})",
                self.not_mapped.len(),
                self.not_mapped.join(", ")
            ));
        }
        s
    }
}

fn mm_text(c: Coord) -> String {
    format!("{}mm", coord_to_mm(c, 6))
}

/// A rule record: the common keys in the order the model's records use, then the kind's own keys.
#[allow(clippy::too_many_arguments)]
fn record(
    kind: &str,
    name: &str,
    priority: usize,
    scope1: &str,
    scope2: &str,
    net_scope: &str,
    comment: &str,
    values: &[(&str, String)],
) -> Vec<(String, String)> {
    let mut r: Vec<(String, String)> = [
        ("RULEKIND", kind),
        ("NETSCOPE", net_scope),
        ("LAYERKIND", "SameLayer"),
        ("SCOPE1EXPRESSION", scope1),
        ("SCOPE2EXPRESSION", scope2),
        ("NAME", name),
        ("ENABLED", "TRUE"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    r.push(("PRIORITY".into(), priority.to_string()));
    r.push(("COMMENT".into(), comment.to_string()));
    r.extend(values.iter().map(|(k, v)| (k.to_string(), v.clone())));
    r
}

fn class_scope(name: &str) -> String {
    // a quote cannot stand inside the scope text: such a class is scoped by nothing it could match
    format!("InNetClass('{}')", name.replace('\'', "_"))
}

/// Add the net classes and rules of `r` to a board that was read from the project's board file.
///
/// * Classes: every class of the file becomes a net class; a net belongs to the class of the first pattern (file
///   order) that names it, else to its assignment, else to [`DEFAULT_CLASS`].
/// * Clearance: one rule per class (`InNetClass` against everything), the larger value first – so between two
///   nets the larger of their classes' clearances is found; copper without a net has the default class's value;
///   no value is below the board's `min_clearance`, which is also the last rule, for everything.
/// * Width, via size, differential pair: one rule per class with the class's value as the preferred value and the
///   board's minimum (`min_track_width`, `min_via_diameter`) as the lower limit; the
///   default class's rule is scoped to everything and comes last, so a class that lacks a value uses it.
/// * Board constraints: hole size, hole to hole, copper to board edge, via annular ring, solder mask sliver.
pub fn apply(board: Board, r: &ProjectRules) -> (Board, Applied) {
    let mut done = Applied::default();
    if r.is_empty() {
        return (board, done);
    }
    let mut b = BoardBuilder::from_board(board);
    // ---- class members
    let nets: Vec<(NetId, String)> = b
        .board()
        .nets()
        .iter()
        .map(|n| (n.id, n.name.clone()))
        .collect();
    let known = |c: &str| r.classes.iter().any(|k| k.name == c);
    let mut class_of: Vec<Option<&str>> = vec![None; nets.len()];
    let mut claim = |what: &str, class: &'_ str, hit: &dyn Fn(&str) -> bool, done: &mut Applied| {
        if !known(class) {
            done.unknown_class.push(format!("{what} → {class}"));
            return;
        }
        let mut any = false;
        for (i, (_, n)) in nets.iter().enumerate() {
            if hit(n) {
                any = true;
                if class_of[i].is_none() {
                    class_of[i] = r
                        .classes
                        .iter()
                        .find(|k| k.name == class)
                        .map(|k| k.name.as_str());
                }
            }
        }
        if !any {
            done.unmatched.push(what.to_string());
        }
    };
    for (p, c) in &r.patterns {
        claim(p, c, &|n| pattern_matches(p, n), &mut done);
    }
    for (net, c) in &r.assignments {
        claim(net, c, &|n| n == net, &mut done);
    }
    for k in &r.classes {
        for net in &k.nets {
            claim(net, &k.name, &|n| n == net, &mut done);
        }
    }
    for k in &r.classes {
        let members: Vec<NetId> = nets
            .iter()
            .zip(&class_of)
            .filter(|(_, c)| c.unwrap_or(DEFAULT_CLASS) == k.name)
            .map(|((id, _), _)| *id)
            .collect();
        done.classes.push((k.name.clone(), members.len()));
        b.add_net_class(&k.name, members);
    }
    // ---- rules
    let default = r.classes.iter().find(|k| k.name == DEFAULT_CLASS);
    let others = || r.classes.iter().filter(|k| k.name != DEFAULT_CLASS);
    let from = |key: &str, class: &str| format!("KiCad project file: net class {class}, {key}");
    let mut add = |b: &mut BoardBuilder, rec: Vec<(String, String)>| {
        b.add_rule_record(None, rec);
        done.rules += 1;
    };

    // clearance: larger first (ties in file order), the board minimum last. Measured with the command-line tool
    // 10.0.6 on a seeded board: between two nets the larger class value counts, two nets of one class use that
    // class's value, copper without a net counts as the default class, and `min_clearance` is a floor under
    // every class value.
    let floor = r.constraint("min_clearance").unwrap_or(0);
    let mut cl: Vec<(&ClassRow, Coord)> = r
        .classes
        .iter()
        .filter_map(|k| {
            k.value("clearance")
                .or_else(|| default.and_then(|d| d.value("clearance")))
                .map(|v| (k, v))
        })
        .collect();
    cl.sort_by_key(|(_, v)| std::cmp::Reverse(*v));
    let mut prio = 0;
    if !cl.is_empty() || r.constraint("min_clearance").is_some() {
        // two pieces of copper without a net are not checked against each other by the other program (measured):
        // said as a rule of its own, first, so that no other clearance rule or default is used for that pair
        prio += 1;
        add(
            &mut b,
            record(
                "Clearance",
                "Clearance_no_net_pair",
                prio,
                "Not InAnyNet",
                "Not InAnyNet",
                "DifferentNets",
                "KiCad project file: two pieces of copper without a net are not checked against each other",
                &[("GAP", mm_text(0))],
            ),
        );
    }
    for (k, v) in &cl {
        let mut comment = from("clearance", &k.name);
        if k.value("clearance").is_none() {
            comment.push_str(" (the class has no value of its own: the default class's)");
        }
        if *v < floor {
            comment.push_str(&format!(
                " = {} mm, raised to the board constraint min_clearance",
                coord_to_mm(*v, 6)
            ));
        }
        let gap = mm_text((*v).max(floor));
        // copper without a net against copper WITH a net: two pieces without a net are not checked against each
        // other by the other program (measured), so no rule here names that pair
        let mut scopes = vec![(format!("Clearance_{}", k.name), class_scope(&k.name), "All")];
        if k.name == DEFAULT_CLASS {
            scopes.push((
                "Clearance_no_net".to_string(),
                "Not InAnyNet".to_string(),
                "InAnyNet",
            ));
        }
        for (name, scope, other) in scopes {
            prio += 1;
            add(
                &mut b,
                record(
                    "Clearance",
                    &name,
                    prio,
                    &scope,
                    other,
                    "DifferentNets",
                    &comment,
                    &[("GAP", gap.clone())],
                ),
            );
        }
    }
    if let Some(v) = r.constraint("min_clearance") {
        add(
            &mut b,
            record(
                "Clearance",
                "Clearance_board_minimum",
                prio + 1,
                "InAnyNet",
                "All",
                "DifferentNets",
                "KiCad project file: board constraint min_clearance",
                &[("GAP", mm_text(v))],
            ),
        );
    }

    // unary class rules: the other classes in file order, the default class (scoped to everything) last
    let unary: Vec<(&ClassRow, String)> = others()
        .map(|k| (k, class_scope(&k.name)))
        .chain(default.map(|d| (d, "All".to_string())))
        .collect();
    let min_width = r.constraint("min_track_width");
    let mut prio = 0;
    for (k, scope) in &unary {
        let Some(w) = k.value("track_width") else {
            continue;
        };
        prio += 1;
        let mut v = vec![("PREFEREDWIDTH", mm_text(w))];
        if let Some(m) = min_width {
            v.insert(0, ("MINLIMIT", mm_text(m)));
        }
        add(
            &mut b,
            record(
                "Width",
                &format!("Width_{}", k.name),
                prio,
                scope,
                "All",
                "DifferentNets",
                &from("track_width", &k.name),
                &v,
            ),
        );
    }
    // the smallest hole is a constraint of its own in the other program (measured: a via with a small hole is
    // reported once, as a hole) – it is the hole-size rule below, not a second limit inside the via rules
    let min_via = r.constraint("min_via_diameter");
    let mut prio = 0;
    for (k, scope) in &unary {
        let (Some(d), Some(h)) = (k.value("via_diameter"), k.value("via_drill")) else {
            continue;
        };
        prio += 1;
        let mut v = Vec::new();
        if let Some(m) = min_via {
            v.push(("MINWIDTH", mm_text(m)));
        }
        v.push(("WIDTH", mm_text(d)));
        v.push(("HOLEWIDTH", mm_text(h)));
        add(
            &mut b,
            record(
                "RoutingVias",
                &format!("Vias_{}", k.name),
                prio,
                scope,
                "All",
                "DifferentNets",
                &from("via_diameter / via_drill", &k.name),
                &v,
            ),
        );
    }
    let mut prio = 0;
    for (k, scope) in &unary {
        let (Some(w), Some(g)) = (k.value("diff_pair_width"), k.value("diff_pair_gap")) else {
            continue;
        };
        prio += 1;
        add(
            &mut b,
            record(
                "DiffPairsRouting",
                &format!("DiffPairs_{}", k.name),
                prio,
                scope,
                "All",
                "DifferentNets",
                &from("diff_pair_width / diff_pair_gap", &k.name),
                &[
                    ("TOPLAYER_PREFWIDTH", mm_text(w)),
                    ("MOSTFREQGAP", mm_text(g)),
                ],
            ),
        );
    }

    // board constraints with a rule kind of their own
    let board_rules: [(&str, &str, &str, &str, &str); 5] = [
        (
            "min_through_hole_diameter",
            "HoleSize",
            "HoleSize_board_minimum",
            "All",
            "MINLIMIT",
        ),
        (
            "min_hole_to_hole",
            "HoleToHoleClearance",
            "HoleToHole_board_minimum",
            "All",
            "GAP",
        ),
        (
            "min_copper_edge_clearance",
            "BoardOutlineClearance",
            "BoardEdge_board_minimum",
            "All",
            "GAP",
        ),
        (
            "min_via_annular_width",
            "MinimumAnnularRing",
            "ViaAnnularRing_board_minimum",
            "IsVia",
            "MINIMUMRING",
        ),
        (
            "solder_mask_min_width",
            "MinimumSolderMaskSliver",
            "SolderMaskSliver_board_minimum",
            "All",
            "MINSOLDERMASKWIDTH",
        ),
    ];
    for (key, kind, name, scope, value_key) in board_rules {
        let Some(v) = r.constraint(key) else { continue };
        let mut values = vec![(value_key, mm_text(v))];
        if kind == "HoleSize" {
            values.insert(0, ("ABSOLUTEVALUES", "TRUE".to_string()));
        }
        add(
            &mut b,
            record(
                kind,
                name,
                1,
                scope,
                "All",
                "AnyNet",
                &format!("KiCad project file: board constraint {key}"),
                &values,
            ),
        );
    }
    const MAPPED: [&str; 8] = [
        "min_clearance",
        "min_track_width",
        "min_via_diameter",
        "min_through_hole_diameter",
        "min_hole_to_hole",
        "min_copper_edge_clearance",
        "min_via_annular_width",
        "solder_mask_min_width",
    ];
    done.not_mapped = r
        .constraints
        .iter()
        .map(|(k, _)| k.clone())
        .chain(r.other_keys.iter().cloned())
        .filter(|k| !MAPPED.contains(&k.as_str()))
        .collect();
    (b.build(), done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::mm;
    use tr_model::{Layer, RuleKind};

    const PRO: &str = r#"{
  "board": {
    "design_settings": {
      "rules": {
        "allow_microvias": false,
        "min_clearance": 0.09999999999999999,
        "min_copper_edge_clearance": 0.5,
        "min_hole_to_hole": 0.25,
        "min_resolved_spokes": 2,
        "min_silk_clearance": 0.0,
        "min_through_hole_diameter": 0.3,
        "min_track_width": 0.19999999999999998,
        "min_via_annular_width": 0.049999999999999996,
        "min_via_diameter": 0.5
      }
    }
  },
  "net_settings": {
    "classes": [
      {
        "bus_width": 12.0,
        "clearance": 0.2,
        "diff_pair_gap": 0.25,
        "diff_pair_width": 0.2,
        "name": "Default",
        "track_width": 0.25,
        "via_diameter": 0.8,
        "via_drill": 0.4,
        "wire_width": 6.0
      },
      {
        "clearance": 0.4,
        "name": "pwr",
        "track_width": 0.5,
        "via_diameter": 1.0,
        "via_drill": 0.6
      },
      {
        "name": "bare"
      }
    ],
    "meta": {
      "version": 3
    },
    "net_colors": null,
    "netclass_assignments": null,
    "netclass_patterns": [
      {
        "netclass": "pwr",
        "pattern": "+5V"
      },
      {
        "netclass": "pwr",
        "pattern": "/sup/*"
      },
      {
        "netclass": "bare",
        "pattern": "B?"
      },
      {
        "netclass": "gone",
        "pattern": "X"
      },
      {
        "netclass": "pwr",
        "pattern": "nowhere"
      }
    ]
  }
}"#;

    fn board() -> Board {
        let mut b = BoardBuilder::new(2, mm(1.6));
        for n in ["GND", "+5V", "/sup/a", "B1", "B12", "SIG"] {
            b.net(n);
        }
        b.build()
    }

    #[test]
    fn the_values_of_a_project_file_are_read_to_the_nanometre() {
        let r = read_project_rules(PRO).unwrap();
        assert_eq!(r.classes.len(), 3);
        assert_eq!(r.classes[0].value("clearance"), Some(mm(0.2)));
        assert_eq!(r.classes[0].value("wire_width"), None);
        assert_eq!(r.classes[1].value("track_width"), Some(mm(0.5)));
        assert_eq!(r.constraint("min_clearance"), Some(mm(0.1)));
        assert_eq!(r.constraint("min_track_width"), Some(mm(0.2)));
        assert_eq!(r.constraint("min_via_annular_width"), Some(mm(0.05)));
        assert_eq!(r.other_keys, ["allow_microvias", "min_resolved_spokes"]);
        assert_eq!(r.patterns.len(), 5);
        assert!(read_project_rules("{").is_err());
        assert!(read_project_rules("{}").unwrap().is_empty());
    }

    #[test]
    fn patterns_are_names_or_wildcards() {
        assert!(pattern_matches("+5V", "+5V"));
        assert!(!pattern_matches("+5V", "+5VA"));
        assert!(pattern_matches("/sup/*", "/sup/a"));
        assert!(pattern_matches("*", ""));
        assert!(pattern_matches("B?", "B1"));
        assert!(!pattern_matches("B?", "B12"));
        assert!(pattern_matches("*1*", "B12"));
    }

    #[test]
    fn classes_and_rules_reach_the_board() {
        let r = read_project_rules(PRO).unwrap();
        let (b, done) = apply(board(), &r);
        assert_eq!(
            done.classes,
            [
                ("Default".to_string(), 3),
                ("pwr".to_string(), 2),
                ("bare".to_string(), 1)
            ]
        );
        assert_eq!(done.unmatched, ["nowhere"]);
        assert_eq!(done.unknown_class, ["X → gone"]);
        assert_eq!(
            done.not_mapped,
            [
                "min_silk_clearance",
                "allow_microvias",
                "min_resolved_spokes"
            ]
        );
        let net = |n: &str| b.nets().iter().find(|x| x.name == n).map(|x| x.id);
        let top = Layer::Copper(0);
        // the larger clearance of the two classes; copper without a net counts as the default class
        assert_eq!(b.clearance(net("+5V"), net("SIG"), top), mm(0.4));
        assert_eq!(b.clearance(net("GND"), net("SIG"), top), mm(0.2));
        assert_eq!(b.clearance(net("B1"), net("SIG"), top), mm(0.2));
        assert_eq!(b.clearance(None, net("SIG"), top), mm(0.2));
        assert_eq!(b.clearance(None, net("+5V"), top), mm(0.4));
        // width and vias: the class's value, the board minimum as the lower limit; a class without a value
        // uses the default class's
        let w = b.width_rule(net("+5V"), top);
        assert_eq!((w.min, w.preferred, w.max), (mm(0.2), mm(0.5), 0));
        assert_eq!(b.width_rule(net("B1"), top).preferred, mm(0.25));
        assert_eq!(b.width_rule(None, top).preferred, mm(0.25));
        let (d, h) = b.via_style(net("/sup/a"));
        assert_eq!(
            (d.min, d.preferred, h.preferred),
            (mm(0.5), mm(1.0), mm(0.6))
        );
        // the smallest hole is the hole-size rule's, not the via rule's
        assert!(h.min < mm(0.3), "{h:?}");
        assert!(b.rules().iter().any(|r| r.name == "HoleSize_board_minimum"));
        let kinds: Vec<&str> = b
            .rules()
            .iter()
            .filter(|r| !r.is_derived())
            .map(|r| r.kind.name())
            .collect();
        assert_eq!(done.rules, kinds.len());
        for k in [
            "HoleSize",
            "HoleToHoleClearance",
            "BoardOutlineClearance",
            "MinimumAnnularRing",
            "DiffPairsRouting",
        ] {
            assert!(kinds.contains(&k), "{k} in {kinds:?}");
        }
        assert!(b.rules().iter().any(|r| r.name == "BoardEdge_board_minimum"
            && r.kind == RuleKind::BoardOutlineClearance { gap: mm(0.5) }));
        // every rule says where its value came from
        assert!(b
            .rules()
            .iter()
            .all(|r| r.comment.starts_with("KiCad project file: ")));
        // copper without a net: the default class's clearance, as a rule of its own
        assert!(b.rules().iter().any(|r| r.name == "Clearance_no_net"
            && r.kind == RuleKind::Clearance { gap: mm(0.2) }
            && r.scope_text(1) == Some("Not InAnyNet")
            && r.scope_text(2) == Some("InAnyNet")));
        // the board minimum is a floor under the class values
        let mut high = r.clone();
        high.constraints
            .iter_mut()
            .find(|(k, _)| k == "min_clearance")
            .unwrap()
            .1 = mm(0.3);
        let (b3, _) = apply(board(), &high);
        assert_eq!(b3.clearance(net("GND"), net("SIG"), top), mm(0.3));
        assert_eq!(b3.clearance(net("+5V"), net("SIG"), top), mm(0.4));
        assert!(b3
            .rules()
            .iter()
            .any(|r| r.name == "Clearance_Default" && r.comment.contains("raised to")));
        // a project file without rules changes nothing
        let (b2, none) = apply(board(), &ProjectRules::default());
        assert_eq!((b2.rules().len(), none.rules), (0, 0));
    }
}
