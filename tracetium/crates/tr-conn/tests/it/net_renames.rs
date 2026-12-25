//! Update PCB: nets that pass their names on or exchange them in one list.
use super::sync::{bcomp, board, dcomp, design, lib, rows, run_all, shape};
use std::collections::{BTreeMap, BTreeSet};
use tr_conn::sync::*;
use tr_conn::Netlist;
use tr_model::{mm, Board, BoardBuilder, Layer, NetId, Point};

/// `parts` components of one pad per net: pad `i + 1` is on `nets[i]`.
fn design_of(parts: usize, nets: &[Option<&str>]) -> Netlist {
    let pins: Vec<(String, Option<&str>)> =
        (1..).map(|i| i.to_string()).zip(nets.to_vec()).collect();
    let pins: Vec<(&str, Option<&str>)> = pins.iter().map(|(p, n)| (p.as_str(), *n)).collect();
    design(
        (1..=parts)
            .map(|k| dcomp(&format!("U{k}"), &format!("\\U{k}"), "X", &pins))
            .collect(),
    )
}

/// The board of [`design_of`], every net with a track.
fn board_of(parts: usize, nets: &[Option<&str>]) -> BoardBuilder {
    let mut b = board();
    let pins: Vec<(String, Option<&str>)> =
        (1..).map(|i| i.to_string()).zip(nets.to_vec()).collect();
    let pins: Vec<(&str, Option<&str>)> = pins.iter().map(|(p, n)| (p.as_str(), *n)).collect();
    for k in 1..=parts {
        let (des, uid) = (format!("U{k}"), format!("\\U{k}"));
        bcomp(&mut b, &des, &uid, "X", (5.0, 5.0 * k as f64), &pins);
    }
    let ids: Vec<NetId> = b.board().nets().iter().map(|n| n.id).collect();
    for (i, n) in (0..).zip(ids) {
        let p = Point::new(mm(5.0 + 2.0 * i as f64), mm(5.0));
        let q = Point::new(p.x, mm(10.0));
        b.add_track(Layer::Copper(0), p, q, mm(0.2), Some(n));
    }
    b
}

fn names(b: &Board) -> Vec<String> {
    b.nets().iter().map(|n| n.name.clone()).collect()
}

/// Net of every pad and track; the names may change, these may not.
fn copper(b: &Board) -> Vec<Option<NetId>> {
    let pads = b.pads().iter().map(|p| p.net);
    pads.chain(b.tracks().iter().map(|t| t.net)).collect()
}

/// What became of every row that was tried; a refused row is not carried out, its check says why.
fn done(l: &ChangeList) -> Vec<(String, Result<(), String>)> {
    l.changes
        .iter()
        .filter_map(|c| Some((c.kind.object(), c.done.clone().or(c.check.clone())?)))
        .collect()
}

#[test]
fn two_nets_exchange_their_names_and_the_copper_stays_on_its_pads() {
    let mut b = board_of(2, &[Some("A"), Some("B")]);
    let d = design_of(2, &[Some("B"), Some("A")]);
    let before = copper(b.board());
    let l = run_all(&d, &mut b);
    assert_eq!(
        rows(&l),
        ["Change Net Names: A -> B", "Change Net Names: B -> A"]
    );
    assert!(done(&l).iter().all(|(_, r)| r.is_ok()), "{:?}", done(&l));
    assert_eq!(names(b.board()), ["B", "A"]);
    assert_eq!(copper(b.board()), before);
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn a_chain_and_a_ring_of_names_are_done_with_the_rows_that_need_them() {
    // A takes B, B takes C, and a new pin goes to the net that is B now
    let mut b = board_of(3, &[Some("A"), Some("B"), None]);
    let mut d = design_of(3, &[Some("B"), Some("C"), None]);
    d.components[0].pins[2].1 = Some("B".into());
    let l = run_all(&d, &mut b);
    assert_eq!(
        done(&l),
        [
            ("A -> B".to_string(), Ok(())),
            ("B -> C".to_string(), Ok(())),
            ("U1-3 to B".to_string(), Ok(())),
        ]
    );
    assert_eq!(names(b.board()), ["B", "C"]);
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());

    let mut b = board_of(2, &[Some("A"), Some("B"), Some("C")]);
    let d = design_of(2, &[Some("B"), Some("C"), Some("A")]);
    let l = run_all(&d, &mut b);
    assert_eq!(l.changes.len(), 3);
    assert_eq!(names(b.board()), ["B", "C", "A"]);
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn a_new_net_takes_the_name_another_one_gives_up() {
    let mut b = board_of(2, &[Some("A"), None]);
    let d = design_of(2, &[Some("B"), Some("A")]);
    let l = run_all(&d, &mut b);
    assert!(done(&l).iter().all(|(_, r)| r.is_ok()), "{:?}", done(&l));
    assert_eq!(names(b.board()), ["B", "A"]);
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn a_name_that_stays_on_another_net_is_refused_and_so_is_what_needs_it() {
    // C is on a free pad the design does not know: B cannot take it, keeps its name, and A cannot take that
    let mut b = board_of(2, &[Some("A"), Some("B")]);
    let c = b.net("C");
    let at = Point::new(mm(30.0), mm(30.0));
    b.add_smd_pad(None, "1", at, Layer::Copper(0), shape(), Some(c));
    let d = design_of(2, &[Some("B"), Some("C")]);
    let l = run_all(&d, &mut b);
    assert_eq!(
        done(&l),
        [
            ("A -> B".to_string(), Err("net B exists already".into())),
            ("B -> C".to_string(), Err("net C exists already".into())),
        ]
    );
    assert_eq!(names(b.board()), ["A", "B", "C"]);
}

#[test]
fn a_rename_switched_off_keeps_its_name_taken() {
    let mut b = board_of(2, &[Some("A"), Some("B"), Some("D")]);
    let d = design_of(2, &[Some("B"), Some("C"), Some("E")]);
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    let off = |l: &ChangeList, o: &str| l.changes.iter().find(|c| c.kind.object() == o).unwrap().id;
    let id = off(&l, "B -> C");
    l.set_enabled(id, false);
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    assert_eq!(names(b.board()), ["A", "B", "E"]);
    assert_eq!(
        done(&l),
        [
            ("A -> B".to_string(), Err("net B exists already".into())),
            ("D -> E".to_string(), Ok(())),
        ]
    );
}

/// U1 with two pads on A and two on B, every net with a track, and U2 with its pad 1 on A. In the design the pads of U1
/// are swapped and U2-1 stays on A; `joins` puts U2-2 there too.
fn swapped_pins(joins: bool) -> (Netlist, BoardBuilder) {
    let mut b = board_of(1, &[Some("A"), Some("A"), Some("B"), Some("B")]);
    let two = [("1", Some("A")), ("2", None), ("3", None), ("4", None)];
    bcomp(&mut b, "U2", "\\U2", "X", (5.0, 20.0), &two);
    let mut d = design_of(2, &[Some("B"), Some("B"), Some("A"), Some("A")]);
    for (i, pin) in d.components[1].pins.iter_mut().enumerate() {
        pin.1 = (i == 0 || i == 1 && joins).then(|| "A".to_string());
    }
    (d, b)
}

#[test]
fn a_couple_matched_by_hand_exchanges_its_names_even_after_a_pin_swap() {
    let (d, b) = swapped_pins(false);
    let mut o = SyncOptions::default();
    let l = diff(&d, b.board(), &o);
    assert_eq!(l.changes.len(), 8, "{:?}", rows(&l));
    assert!(rows(&l).iter().all(|r| r.contains("Pins")));
    o.net_pairs = vec![("A".into(), "B".into()), ("B".into(), "A".into())];
    let l = diff(&d, b.board(), &o);
    let renames = ["Change Net Names: A -> B", "Change Net Names: B -> A"];
    assert!(renames.iter().all(|r| rows(&l).iter().any(|x| x == r)));
}

/// Measured in the reference tool: the names are exchanged also when all pads of the two nets are on one component.
#[test]
fn two_nets_of_one_component_exchange_their_names_and_the_copper_stays() {
    let mut b = board_of(1, &[Some("A"), Some("B")]);
    let d = design_of(1, &[Some("B"), Some("A")]);
    let before = copper(b.board());
    let l = run_all(&d, &mut b);
    let renames = ["Change Net Names: A -> B", "Change Net Names: B -> A"];
    assert_eq!(rows(&l), renames);
    assert_eq!(copper(b.board()), before);
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
    // Show Differences and Update Schematics can take the same difference back into the sheet: there it is a pin swap
    let b = board_of(1, &[Some("A"), Some("B")]);
    let x = tr_conn::compare::compare(&d, b.board(), &SyncOptions::default());
    let text = x.items[0].board.as_deref().unwrap_or_default();
    assert_eq!(x.items.len(), 1);
    assert!(text.contains("U1-1 on A, U1-2 on B"), "{text}");
}

#[test]
fn a_net_class_follows_the_net_not_the_name() {
    let mut b = board_of(2, &[Some("A"), Some("B")]);
    let a = b.net("A");
    let id = b.add_net_class("PWR", vec![a]);
    // the design has the class with the net that was A, B now
    let mut d = design_of(2, &[Some("B"), Some("C")]);
    d.classes.net_classes = vec![tr_conn::classes::DesignClass {
        name: "PWR".into(),
        members: vec!["B".into()],
        origin: tr_conn::classes::ClassOrigin::Sheet,
        sources: Vec::new(),
    }];
    run_all(&d, &mut b);
    let class = |b: &Board| {
        b.net_classes()
            .iter()
            .find(|c| c.id == id)
            .unwrap()
            .nets
            .clone()
    };
    assert_eq!(class(b.board()), [a]);
    // the class has no member any more, but A -> B is switched off: the other net B stays in the class
    let mut b = board_of(2, &[Some("A"), Some("B")]);
    let (a, other) = (b.net("A"), b.net("B"));
    let id = b.add_net_class("PWR", vec![a, other]);
    d.classes.net_classes[0].members = vec!["C".into()];
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    let first = l
        .changes
        .iter()
        .find(|c| c.kind.object() == "A -> B")
        .unwrap()
        .id;
    l.set_enabled(first, false);
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    let class = b.board().net_classes().iter().find(|c| c.id == id).unwrap();
    assert_eq!(class.nets, [a, other]);
}

/// Every assignment of names to three nets out of five, with every choice of rows switched off, against a search for
/// the largest set of renames that leaves no name twice.
#[test]
fn every_small_case_gives_each_name_to_one_net() {
    let pool = ["A", "B", "C", "D", "E"];
    let start = ["A", "B", "C"];
    let mut cases = 0;
    for code in 0..125usize {
        let to: Vec<&str> = [code / 25, code / 5 % 5, code % 5]
            .map(|i| pool[i])
            .to_vec();
        if to.iter().collect::<BTreeSet<_>>().len() < 3 {
            continue;
        }
        let nets: Vec<Option<&str>> = to.iter().map(|n| Some(*n)).collect();
        let d = design_of(2, &nets);
        let b = board_of(2, &start.map(Some));
        let list = diff(&d, b.board(), &SyncOptions::default());
        let renames: Vec<usize> = (0..3).filter(|i| start[*i] != to[*i]).collect();
        assert_eq!(list.changes.len(), renames.len(), "{:?}", rows(&list));
        for off in 0..1u32 << renames.len() {
            let mut l = list.clone();
            let mut on: Vec<usize> = Vec::new();
            for (bit, i) in renames.iter().enumerate() {
                if off >> bit & 1 == 1 {
                    let object = format!("{} -> {}", start[*i], to[*i]);
                    let id = l.changes.iter().find(|c| c.kind.object() == object);
                    let id = id.unwrap().id;
                    l.set_enabled(id, false);
                } else {
                    on.push(*i);
                }
            }
            let mut b = board_of(2, &start.map(Some));
            execute(&mut l, &d, &mut b, &lib(), &Placement::default());
            let best = (0..1u32 << on.len())
                .filter_map(|pick| {
                    let mut names: BTreeMap<usize, &str> = (0..3).map(|i| (i, start[i])).collect();
                    for (bit, i) in on.iter().enumerate() {
                        if pick >> bit & 1 == 1 {
                            names.insert(*i, to[*i]);
                        }
                    }
                    let unique = names.values().collect::<BTreeSet<_>>().len() == 3;
                    unique.then(|| (pick.count_ones(), names.into_values().collect::<Vec<_>>()))
                })
                .max_by_key(|x| x.0)
                .unwrap();
            assert_eq!(names(b.board()), best.1, "to {to:?}, on {on:?}");
            cases += 1;
        }
    }
    assert!(cases > 200, "{cases}");
}

/// A project that ignores Change Net Names; its number in the project file comes from the table.
fn renames_ignored() -> SyncOptions {
    let mut types = tr_conn::options::ECO_TYPES.iter();
    let n = types.find(|t| t.1 == "Change Net Names").unwrap().0;
    SyncOptions::from_prjpcb(&format!("[Modification Levels]\r\nType{n}=0\r\n"))
}

/// The project ignores Change Net Names: the exchange is done with the pins, also with one pin more.
#[test]
fn an_exchange_is_done_with_the_pins_where_the_project_ignores_renames() {
    let o = renames_ignored();
    for more in [false, true] {
        let mut b = board_of(2, &[Some("A"), Some("B"), None]);
        let mut d = design_of(2, &[Some("B"), Some("A"), None]);
        if more {
            d.components[0].pins[2].1 = Some("A".into());
        }
        let mut l = diff(&d, b.board(), &o);
        execute(&mut l, &d, &mut b, &lib(), &Placement::default());
        assert!(done(&l).iter().all(|(_, r)| r.is_ok()), "{:?}", done(&l));
        assert_eq!(names(b.board()), ["A", "B"]);
        for c in b.board().components().iter() {
            let nets: Vec<_> = b
                .board()
                .pads_of(c.id)
                .map(|p| b.board().net_name(p.net).map(String::from))
                .collect();
            let third = (more && c.designator == "U1").then(|| "A".to_string());
            assert_eq!(nets, [Some("B".into()), Some("A".into()), third]);
        }
        assert!(diff(&d, b.board(), &o).is_empty());
    }
}

/// A chain whose renames the project ignores: a row that needs one of the names must not take the net that has it now.
#[test]
fn a_row_that_needs_an_ignored_rename_is_refused_with_the_reason() {
    let o = renames_ignored();
    let mut b = board_of(2, &[Some("A"), Some("B"), None]);
    let mut d = design_of(2, &[Some("B"), Some("C"), None]);
    d.components[0].pins[2].1 = Some("B".into());
    let before = copper(b.board());
    let mut l = diff(&d, b.board(), &o);
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    let why = "net A keeps its name instead of B: Change Net Names is ignored (Project Options › ECO Generation)";
    assert_eq!(done(&l), [("U1-3 to B".to_string(), Err(why.to_string()))]);
    assert_eq!(copper(b.board()), before);
}

/// The same for a pin that has a net: it keeps that net, it is not left without one.
#[test]
fn a_pin_that_cannot_go_to_an_ignored_name_keeps_its_net() {
    let o = renames_ignored();
    let mut b = board_of(2, &[Some("A"), Some("B"), Some("D"), Some("D")]);
    let mut d = design_of(2, &[Some("B"), Some("C"), Some("D"), Some("D")]);
    d.components[0].pins[2].1 = Some("B".into());
    let before = copper(b.board());
    let mut l = diff(&d, b.board(), &o);
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    let why = "net A keeps its name instead of B: Change Net Names is ignored (Project Options › ECO Generation)";
    let refused: Vec<_> = done(&l).into_iter().map(|(_, r)| r).collect();
    assert_eq!(refused, [Err(why.to_string()), Err(why.to_string())]);
    assert_eq!(copper(b.board()), before);
}

#[test]
fn swapped_pins_stay_a_pin_swap_when_another_part_joins_one_of_the_nets() {
    let (d, mut b) = swapped_pins(true);
    let l = run_all(&d, &mut b);
    assert!(
        rows(&l).iter().all(|r| r.contains("Pins")),
        "{:?}",
        rows(&l)
    );
    assert!(done(&l).iter().all(|(_, r)| r.is_ok()), "{:?}", done(&l));
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

fn pair(name: &str, positive: &str, negative: &str) -> tr_conn::classes::DesignPair {
    tr_conn::classes::DesignPair {
        name: name.into(),
        positive: positive.into(),
        negative: negative.into(),
        sources: Vec::new(),
    }
}

fn pairs(b: &Board) -> Vec<(String, String, String)> {
    let name = |n: NetId| b.net(n).unwrap().name.clone();
    b.diff_pairs()
        .iter()
        .map(|p| (p.name.clone(), name(p.positive), name(p.negative)))
        .collect()
}

#[test]
fn two_differential_pairs_exchange_a_net_after_an_exchange_of_names() {
    let start = [Some("A"), Some("B"), Some("C"), Some("D")];
    let mut b = board_of(2, &start);
    let ids = ["A", "B", "C", "D"].map(|n| b.net(n));
    b.add_diff_pair("P1", ids[0], ids[1]);
    b.add_diff_pair("P2", ids[2], ids[3]);
    let mut d = design_of(2, &[Some("A"), Some("C"), Some("B"), Some("D")]);
    d.classes.diff_pairs = vec![pair("P1", "A", "B"), pair("P2", "C", "D")];
    let l = run_all(&d, &mut b);
    assert!(done(&l).iter().all(|(_, r)| r.is_ok()), "{:?}", done(&l));
    let want = |n: &str, p: &str, q: &str| (n.to_string(), p.to_string(), q.to_string());
    assert_eq!(
        pairs(b.board()),
        [want("P1", "A", "B"), want("P2", "C", "D")]
    );
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn a_pair_change_switched_off_keeps_its_net_taken() {
    let nets = [Some("A"), Some("B"), Some("C"), Some("D")];
    let mut b = board_of(2, &nets);
    let ids = ["A", "B", "C", "D"].map(|n| b.net(n));
    b.add_diff_pair("P1", ids[0], ids[1]);
    b.add_diff_pair("P2", ids[2], ids[3]);
    let mut d = design_of(2, &nets);
    d.classes.diff_pairs = vec![pair("P1", "A", "C"), pair("P2", "B", "D")];
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    assert_eq!(l.changes.len(), 2, "{:?}", rows(&l));
    let second = l.changes[1].id;
    l.set_enabled(second, false);
    execute(&mut l, &d, &mut b, &lib(), &Placement::default());
    let refused = &done(&l)[0].1;
    let why = "net C is in differential pair P2 already";
    assert_eq!(refused, &Err(why.to_string()));
    let want = |n: &str, p: &str, q: &str| (n.to_string(), p.to_string(), q.to_string());
    assert_eq!(
        pairs(b.board()),
        [want("P1", "A", "B"), want("P2", "C", "D")]
    );
}
