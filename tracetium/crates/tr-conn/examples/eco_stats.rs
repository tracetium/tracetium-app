//! Schematic → PCB comparison of every project under a folder – COUNTS ONLY (no names, no design data), for checking
//! the matching rules of `tr_conn::sync` on real projects that must stay on the machine they are on (QUEUE Q-044
//! phase 1: an unchanged project must compare to no rows, or the residue must be explained).
//!
//! `cargo run --release -p tr-conn --example eco_stats -- [--sample] <folder>`
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tr_conn::sync::{diff, ChangeKind, SyncOptions};
use tr_conn::{compile, Options, SheetIn};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("prjpcb"))
        {
            out.push(p);
        }
    }
}

fn main() {
    let mut root = std::env::args().nth(1).expect("folder");
    // `--sample <folder>`: write the built-in sample project there first (a smoke run without any real project)
    if root == "--sample" {
        root = std::env::args().nth(2).expect("folder");
        std::fs::create_dir_all(&root).unwrap();
        tr_io_refeda::sample::write_sample_project(Path::new(&root)).unwrap();
    }
    let mut prjs = Vec::new();
    walk(Path::new(&root), &mut prjs);
    prjs.sort();
    for (pi, prj) in prjs.iter().enumerate() {
        let dir = prj.parent().unwrap();
        let Ok(proj) = tr_io_refeda::project::read_prjpcb(prj) else {
            println!("P{pi}: project not readable");
            continue;
        };
        let mut loaded = Vec::new();
        for d in proj
            .documents
            .iter()
            .filter(|d| d.kind == tr_model::sch::DocKind::Schematic)
        {
            if let Ok(s) = tr_io_refeda::schdoc::read_schdoc(&dir.join(d.path.replace('\\', "/"))) {
                loaded.push((d.path.clone(), s));
            }
        }
        let ins: Vec<SheetIn> = loaded
            .iter()
            .map(|(d, s)| SheetIn { doc: d, sheet: s })
            .collect();
        let text = String::from_utf8_lossy(&std::fs::read(prj).unwrap_or_default()).into_owned();
        let t0 = std::time::Instant::now();
        let nl = compile(&ins, &Options::from_prjpcb(&text));
        let t_compile = t0.elapsed();
        println!(
            "P{pi}: sheets={} design components={} nets={} unannotated={} duplicates={} compile={:.1} ms",
            loaded.len(),
            nl.components.len(),
            nl.nets.len(),
            nl.unannotated,
            nl.duplicates.len(),
            t_compile.as_secs_f64() * 1e3
        );
        for d in proj
            .documents
            .iter()
            .filter(|d| d.kind == tr_model::sch::DocKind::Pcb)
        {
            let Ok((board, _)) =
                tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(d.path.replace('\\', "/")))
            else {
                println!("   board not readable");
                continue;
            };
            let t0 = std::time::Instant::now();
            let l = diff(&nl, &board, &SyncOptions::default());
            let t_diff = t0.elapsed();
            let mut groups: BTreeMap<&str, usize> = BTreeMap::new();
            let mut why: BTreeMap<String, usize> = BTreeMap::new();
            let by_des = |d: &str| nl.components.iter().find(|c| c.designator == d);
            let origin = |kind: tr_conn::sync::ClassKind, name: &str| -> String {
                let v = match kind {
                    tr_conn::sync::ClassKind::Component => &nl.classes.component_classes,
                    tr_conn::sync::ClassKind::Net => &nl.classes.net_classes,
                    tr_conn::sync::ClassKind::DiffPair => &nl.classes.diff_pair_classes,
                };
                v.iter()
                    .find(|c| c.name == name)
                    .map(|c| format!("{:?}", c.origin))
                    .unwrap_or_default()
            };
            for c in &l.changes {
                *groups.entry(c.kind.group().title()).or_default() += 1;
                let reason = match &c.kind {
                    ChangeKind::AddPinToNet { pin, board: Some(b), .. } => {
                        let pads: Vec<_> = board.pads_of(*b).filter(|p| p.name == pin.1).collect();
                        if pads.is_empty() {
                            let npads = board.pads_of(*b).count();
                            let npins = by_des(&pin.0).map(|d| d.pins.len()).unwrap_or(0);
                            let numeric_pin = pin.1.chars().all(|c| c.is_ascii_digit());
                            let numeric_pads = board.pads_of(*b).all(|p| p.name.chars().all(|c| c.is_ascii_digit()));
                            format!("add pin: the footprint has no pad of that name; pins {} pads; pin name numeric={numeric_pin} pad names numeric={numeric_pads}", match npins.cmp(&npads) { std::cmp::Ordering::Less => "<", std::cmp::Ordering::Equal => "=", _ => ">" })
                        } else if pads.iter().all(|p| p.net.is_none()) {
                            "add pin: pad has no net".to_string()
                        } else {
                            "add pin: pad on another net".to_string()
                        }
                    }
                    ChangeKind::AddPinToNet { .. } => "add pin: of an added component".into(),
                    ChangeKind::RemovePinFromNet { pin, board: b, .. } => {
                        match by_des(&pin.0) {
                            None => "remove pin: of a removed component".to_string(),
                            Some(dc) => match dc.pins.iter().find(|p| p.0 == pin.1) {
                                None => {
                                    // is there such a pin object at all (hidden, other part, other display mode)?
                                    let mut what = "no pin object of that designator";
                                    for (doc, id) in &dc.objects {
                                        let Some((_, sh)) = loaded.iter().find(|(d, _)| d == doc) else {
                                            continue;
                                        };
                                        let owner = sh.get(*id).unwrap();
                                        for p in sh.children(*id).filter(|o| {
                                            o.kind == tr_model::sch::SchKind::Pin && o.text == pin.1
                                        }) {
                                            what = if p.owner_display_mode != owner.display_mode {
                                                "pin of another display mode"
                                            } else if p.owner_part > 0 && p.owner_part != owner.current_part {
                                                "pin of a part that is not placed"
                                            } else {
                                                "visible pin (?)"
                                            };
                                        }
                                    }
                                    let same_net_as_other_pad = board
                                        .pads_of(*b)
                                        .filter(|p| p.name != pin.1)
                                        .any(|p| {
                                            board.pads_of(*b).any(|q| q.name == pin.1 && q.net == p.net)
                                        });
                                    format!("remove pin: the design part has no such pin – {what}; parts placed={} of {}; another pad of the component is on the same net={same_net_as_other_pad}", dc.objects.len(), loaded.iter().find(|(d, _)| *d == dc.objects[0].0).and_then(|(_, sh)| sh.get(dc.objects[0].1)).map(|o| o.part_count - 1).unwrap_or(0))
                                }
                                Some((_, None)) => "remove pin: the design pin touches nothing".to_string(),
                                Some(_) => {
                                    let _ = b;
                                    "remove pin: the design pin is on another net".to_string()
                                }
                            },
                        }
                    }
                    ChangeKind::RemoveNet { free, .. } => {
                        format!("remove net: free copper {}", if *free > 0 { "yes" } else { "no" })
                    }
                    ChangeKind::RemoveComponent { board: b, .. } => {
                        let c = board.component(*b).unwrap();
                        format!(
                            "remove component: linked={} kind={:?} pads={}",
                            c.source.as_ref().is_some_and(|s| !s.unique_id.is_empty()),
                            c.kind,
                            board.pads_of(*b).count().min(3)
                        )
                    }
                    ChangeKind::AddComponent { component, .. } => {
                        let dc = &nl.components[*component];
                        format!(
                            "add component: footprint set={} pins={} kind={:?}",
                            !dc.footprint.is_empty(),
                            dc.pins.len().min(3),
                            dc.kind
                        )
                    }
                    ChangeKind::ChangeComment { from, to, .. } => format!(
                        "comment: same ignoring case={} same trimmed={} design starts with '='={} board is a special string={}",
                        from.eq_ignore_ascii_case(to),
                        from.trim() == to.trim(),
                        to.starts_with('='),
                        from.starts_with('.') || from.starts_with('='),
                    ),
                    ChangeKind::ChangeDesignator { .. } => "designator".into(),
                    ChangeKind::ChangeFootprint { .. } => "footprint".into(),
                    ChangeKind::UpdateLink { .. } => "link".into(),
                    ChangeKind::AddNet { .. } => "add net".into(),
                    ChangeKind::ChangeNetName { from, to, .. } => format!(
                        "rename net: board auto name={} design auto name={}",
                        from.starts_with("Net"),
                        to.starts_with("Net")
                    ),
                    ChangeKind::AddClass { kind, name } => {
                        format!("add class: {kind:?} origin={}", origin(*kind, name))
                    }
                    ChangeKind::AddClassMember { kind, class, .. } => {
                        format!("add member: {kind:?} origin={}", origin(*kind, class))
                    }
                    ChangeKind::RemoveClassMember { kind, class, member } => {
                        let known = match kind {
                            tr_conn::sync::ClassKind::Component => {
                                if by_des(member).is_some() {
                                    "a design component (of another sheet / class)"
                                } else if board.components().iter().any(|c| c.designator == *member) {
                                    "a board component the design does not have"
                                } else {
                                    "no component of the board"
                                }
                            }
                            _ => "-",
                        };
                        format!("remove member: {kind:?} origin={} member is {known}", origin(*kind, class))
                    }
                    ChangeKind::AddDiffPair { .. } => "add pair".into(),
                    ChangeKind::ChangeDiffPair { .. } => "change pair".into(),
                    ChangeKind::ChangeParameters { .. } => "parameters".into(),
                    ChangeKind::RemoveDiffPair { .. } => "remove pair".into(),
                    ChangeKind::AddRoom { .. } => "add room".into(),
                    ChangeKind::AddRule { .. } => "add rule".into(),
                };
                *why.entry(reason).or_default() += 1;
            }
            println!(
                "   board: components={} nets={} matched={} rows={} mass_removal={:?} diff={:.1} ms",
                board.components().len(),
                board.nets().len(),
                l.matched.len(),
                l.changes.len(),
                l.mass_removal,
                t_diff.as_secs_f64() * 1e3
            );
            // Q-054: classes and pairs of both sides (counts), component parameters of matched components
            {
                let dcl = &nl.classes;
                let by = |v: &[tr_conn::classes::DesignClass], o: tr_conn::classes::ClassOrigin| {
                    v.iter().filter(|c| c.origin == o).count()
                };
                use tr_conn::classes::ClassOrigin as O;
                println!(
                    "   design: directives={} (touching nothing={}) component classes sheet={} (of top sheets={}) parameter={} net classes directive={} bus={} pairs={} pair classes={} warnings={}",
                    nl.directives.len(),
                    nl.directives.iter().filter(|d| d.nets().is_empty()).count(),
                    by(&dcl.component_classes, O::Sheet),
                    dcl.component_classes
                        .iter()
                        .filter(|c| c.origin == O::Sheet
                            && c.members.iter().any(|m| by_des(m).is_some_and(|d| d.hierarchy.is_empty())))
                        .count(),
                    by(&dcl.component_classes, O::Parameter),
                    by(&dcl.net_classes, O::Directive),
                    by(&dcl.net_classes, O::Bus),
                    dcl.diff_pairs.len(),
                    dcl.diff_pair_classes.len(),
                    dcl.warnings.len()
                );
                let named = |n: &str| dcl.component_classes.iter().any(|c| c.name == n);
                println!(
                    "   board: component classes user={} (named by the design={}) kept by the tool={} net classes={} pairs={} pair classes user={} nets ending _Nets classes={}",
                    board.component_classes().iter().filter(|c| !c.auto).count(),
                    board.component_classes().iter().filter(|c| !c.auto && named(&c.name)).count(),
                    board.component_classes().iter().filter(|c| c.auto).count(),
                    board.net_classes().len(),
                    board.diff_pairs().len(),
                    board.diff_pair_classes().iter().filter(|c| !c.auto).count(),
                    board.net_classes().iter().filter(|c| c.name.ends_with("_Nets")).count(),
                );
                let mut ps: BTreeMap<String, usize> = BTreeMap::new();
                let mut names_design_only: BTreeMap<String, usize> = BTreeMap::new();
                let mut names_board_only: BTreeMap<String, usize> = BTreeMap::new();
                for (b, i) in &l.matched {
                    let (Some(bc), d) = (board.component(*b), &nl.components[*i]) else {
                        continue;
                    };
                    let Some(up) = &bc.user_parameters else {
                        *ps.entry("components: board has no parameter list".into())
                            .or_default() += 1;
                        continue;
                    };
                    *ps.entry("components: compared".into()).or_default() += 1;
                    let mut all_same = true;
                    for (n, v) in &d.parameters {
                        let key = match up.iter().find(|(bn, _)| bn == n) {
                            Some((_, bv)) if bv == v => {
                                "parameter: same name, same text".to_string()
                            }
                            Some((_, bv)) if bv.trim() == v.trim() => {
                                "parameter: same but for blanks".into()
                            }
                            Some((_, bv)) if bv.eq_ignore_ascii_case(v) => {
                                "parameter: same but for case".into()
                            }
                            Some((_, bv)) => {
                                let strip = |t: &str| {
                                    t.chars()
                                        .filter(|c| c.is_ascii_alphanumeric())
                                        .collect::<String>()
                                        .to_ascii_lowercase()
                                };
                                // which characters other than letters and digits one text has and the other
                                // has not (the characters only – no text of a parameter is printed)
                                let marks = |t: &str| -> std::collections::BTreeSet<u32> {
                                    t.chars()
                                        .filter(|c| !c.is_ascii_alphanumeric())
                                        .map(|c| c as u32)
                                        .collect()
                                };
                                let (mb, md) = (marks(bv), marks(v));
                                let only = |a: &std::collections::BTreeSet<u32>,
                                            b: &std::collections::BTreeSet<u32>| {
                                    a.difference(b)
                                        .map(|c| format!("U+{c:04X}"))
                                        .collect::<Vec<_>>()
                                        .join(" ")
                                };
                                if strip(bv) == strip(v) {
                                    *ps.entry(format!(
                                        "parameter: same letters+digits, marks only on the board [{}] only in the design [{}] lengths differ by {}",
                                        only(&mb, &md),
                                        only(&md, &mb),
                                        (bv.chars().count() as i64 - v.chars().count() as i64).abs()
                                    ))
                                    .or_default() += 1;
                                }
                                format!(
                                    "parameter: other text (board empty={} ascii both={} same ascii letters+digits={} one starts with the other={} both numbers={})",
                                    bv.is_empty(),
                                    bv.is_ascii() && v.is_ascii(),
                                    strip(bv) == strip(v),
                                    !bv.is_empty() && (bv.starts_with(v.as_str()) || v.starts_with(bv.as_str())),
                                    bv.trim().parse::<f64>().is_ok() && v.trim().parse::<f64>().is_ok()
                                )
                            }
                            None => {
                                *names_design_only.entry(n.clone()).or_default() += 1;
                                format!("parameter: design only (empty text={})", v.is_empty())
                            }
                        };
                        if !key.ends_with("same text") {
                            all_same = false;
                        }
                        *ps.entry(key).or_default() += 1;
                    }
                    for (n, v) in up {
                        if !d.parameters.iter().any(|(dn, _)| dn == n) {
                            all_same = false;
                            *names_board_only.entry(n.clone()).or_default() += 1;
                            *ps.entry(format!(
                                "parameter: board only (empty text={})",
                                v.is_empty()
                            ))
                            .or_default() += 1;
                        }
                    }
                    let order = d.parameters.iter().map(|p| &p.0).collect::<Vec<_>>()
                        == up.iter().map(|p| &p.0).collect::<Vec<_>>();
                    *ps.entry(format!(
                        "components: all parameters equal={all_same} same order={order}"
                    ))
                    .or_default() += 1;
                }
                for (g, n) in ps {
                    println!("         {n:6} {g}");
                }
                // parameter NAMES are the library's schema, not design values; still only the well-known ones are
                // printed, the rest is counted
                let generic = [
                    "Comment",
                    "Value",
                    "Description",
                    "ClassName",
                    "Component Kind",
                    "Library Reference",
                    "Library Name",
                    "Footprint",
                    "Designator",
                    "PCB3D",
                    "Ibis Model",
                    "Signal Integrity",
                    "Simulation",
                ];
                let strip = |n: &str| {
                    n.chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .collect::<String>()
                        .to_ascii_lowercase()
                };
                println!(
                    "         board-only names: ascii={} of {}; equal to a design-only name ignoring case={} ignoring everything but ascii letters and digits={}",
                    names_board_only.keys().filter(|n| n.is_ascii()).count(),
                    names_board_only.len(),
                    names_board_only.keys().filter(|n| names_design_only.keys().any(|d| d.eq_ignore_ascii_case(n))).count(),
                    names_board_only.keys().filter(|n| names_design_only.keys().any(|d| strip(d) == strip(n))).count(),
                );
                println!(
                    "         design-only names (without Comment): ascii={} of {}",
                    names_design_only
                        .keys()
                        .filter(|n| n.is_ascii() && *n != "Comment")
                        .count(),
                    names_design_only.keys().filter(|n| *n != "Comment").count(),
                );
                // where do board-only names without a design partner (by case) come from? – counts per place
                {
                    let lone: Vec<&String> = names_board_only
                        .keys()
                        .filter(|n| !names_design_only.keys().any(|d| d.eq_ignore_ascii_case(n)))
                        .collect();
                    let mut on: BTreeMap<String, usize> = BTreeMap::new();
                    for n in &lone {
                        let mut found = false;
                        for (_, sh) in &loaded {
                            for o in sh.live().filter(|o| {
                                o.kind == tr_model::sch::SchKind::Parameter
                                    && o.name.eq_ignore_ascii_case(n)
                            }) {
                                found = true;
                                let owner = o
                                    .owner
                                    .and_then(|id| sh.get(id))
                                    .map(|x| format!("{:?}", x.kind))
                                    .unwrap_or_else(|| "the sheet".into());
                                *on.entry(format!(
                                    "a lone board-only name is a parameter of: {owner}"
                                ))
                                .or_default() += 1;
                            }
                        }
                        if !found {
                            let mut key = false;
                            for (_, sh) in &loaded {
                                key |= sh
                                    .of_kind(tr_model::sch::SchKind::Component)
                                    .any(|c| c.props.get(n).is_some());
                            }
                            *on.entry(format!(
                                "a lone board-only name is no parameter of any sheet (a key of component records={key}; {} uses; ascii words={})",
                                names_board_only[*n],
                                n.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ')
                            ))
                            .or_default() += 1;
                        }
                    }
                    for (g, c) in on {
                        println!("         {c:6} {g}");
                    }
                    let (mut same, mut other) = (0usize, 0usize);
                    for (b, i) in &l.matched {
                        let (Some(bc), d) = (board.component(*b), &nl.components[*i]) else {
                            continue;
                        };
                        let Some(up) = &bc.user_parameters else {
                            continue;
                        };
                        for (n, v) in up {
                            if d.parameters.iter().any(|(dn, _)| dn == n) {
                                continue;
                            }
                            if let Some((_, dv)) = d
                                .parameters
                                .iter()
                                .find(|(dn, _)| dn.eq_ignore_ascii_case(n))
                            {
                                if dv == v {
                                    same += 1
                                } else {
                                    other += 1
                                }
                            }
                        }
                    }
                    println!("         names that differ in case only: same text {same}, other text {other}");
                    let dup = nl
                        .components
                        .iter()
                        .filter(|c| {
                            let mut seen = std::collections::HashSet::new();
                            c.parameters
                                .iter()
                                .any(|(n, _)| !seen.insert(n.to_ascii_lowercase()))
                        })
                        .count();
                    println!("         design components that list a parameter name twice (case ignored): {dup}");
                }
                for (label, m) in [
                    ("design only", names_design_only),
                    ("board only", names_board_only),
                ] {
                    let known: Vec<String> = m
                        .iter()
                        .filter(|(n, _)| generic.contains(&n.as_str()))
                        .map(|(n, c)| format!("{n}×{c}"))
                        .collect();
                    println!(
                        "         names {label}: {} distinct; well-known: {}",
                        m.len(),
                        known.join(", ")
                    );
                }
            }
            for (g, n) in groups {
                println!("      {n:5} {g}");
            }
            for (g, n) in why {
                println!("         {n:5} {g}");
            }
        }
    }
}
