//! Netlist comparison against the other program's own export (black box):
//! `kicad_netcmp <root.kicad_sch> <reference.net>` where the reference was written by
//! `kicad-cli sch export netlist --format kicadsexpr`.
//!
//! Ours = the sheets read by this crate, compiled by tr-conn. Compared: the components (reference, value,
//! footprint; references starting with `#` are power symbols and are left out on both sides) and the nets as sets
//! of `reference.pin` (net names are tool-specific for unnamed nets, so sets are compared; nets of one pin are
//! compared as part of the pin universe). Prints one line of numbers; exit code 1 when anything differs.

use std::collections::{BTreeMap, BTreeSet};
use tr_io_kicad::sexpr::Doc;
use tr_model::sch::SchKind;

type Comp = (String, String, String);

fn reference(
    path: &str,
) -> (
    BTreeSet<Comp>,
    BTreeSet<BTreeSet<String>>,
    BTreeMap<String, String>,
) {
    let d =
        Doc::parse_bytes(std::fs::read(path).expect("read reference")).expect("parse reference");
    let s = d.src();
    let root = d.root().expect("root");
    let mut comps = BTreeSet::new();
    if let Some(c) = root.child(s, "components") {
        for comp in c.children(s, "comp") {
            let get = |k: &str| comp.prop(s, k).map(|v| v.into_owned()).unwrap_or_default();
            if !get("ref").starts_with('#') {
                comps.insert((get("ref"), get("value"), get("footprint")));
            }
        }
    }
    let mut nets = BTreeSet::new();
    let mut names = BTreeMap::new();
    if let Some(n) = root.child(s, "nets") {
        for net in n.children(s, "net") {
            let pins: BTreeSet<String> = net
                .children(s, "node")
                .map(|node| {
                    format!(
                        "{}.{}",
                        node.prop(s, "ref").unwrap_or_default(),
                        node.prop(s, "pin").unwrap_or_default()
                    )
                })
                .filter(|p| !p.starts_with('#'))
                .collect();
            if let Some(first) = pins.iter().next() {
                names.insert(
                    first.clone(),
                    net.prop(s, "name").unwrap_or_default().into_owned(),
                );
            }
            if !pins.is_empty() {
                nets.insert(pins);
            }
        }
    }
    (comps, nets, names)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: kicad_netcmp <root.kicad_sch> <reference.net> [-v]");
        std::process::exit(2);
    }
    let verbose = a.iter().any(|x| x == "-v");
    let design = match tr_io_kicad::project::read_design(std::path::Path::new(&a[1])) {
        Ok(d) => d,
        Err(e) => {
            println!("problems=1 read: {e}");
            std::process::exit(1);
        }
    };
    let mut problems = 0usize;
    let mut sheets = Vec::new();
    let mut kept: BTreeMap<String, usize> = BTreeMap::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    for s in &design {
        match &s.file {
            Ok(f) => {
                sheets.push(tr_conn::SheetIn {
                    doc: &s.doc,
                    sheet: &f.sheet,
                });
                for (k, n) in &f.kept {
                    *kept.entry(k.clone()).or_default() += n;
                }
                for l in &f.lib {
                    for (k, n) in &l.skipped {
                        *skipped.entry(k.clone()).or_default() += n;
                    }
                }
            }
            Err(e) => {
                problems += 1;
                println!("SHEET {e}");
            }
        }
    }
    let nl = tr_conn::compile(
        &sheets,
        &tr_conn::Options {
            scope: tr_conn::Scope::Hierarchical,
            end_points_only: true,
            units_by_designator: true,
            positional_buses: true,
            sheet_files_by_name: true,
            instance_units: tr_io_kicad::project::instance_units(&design),
            bus_aliases: tr_io_kicad::project::bus_aliases(&design),
            instance_designators: tr_io_kicad::project::instance_designators(&design),
            kicad_names: Some(
                design
                    .first()
                    .and_then(|s| s.file.as_ref().ok())
                    .map_or(0, |f| f.version),
            ),
            single_pin_nets: true,
            ..Default::default()
        },
    );
    let mut our_comps: BTreeSet<Comp> = BTreeSet::new();
    let table = tr_io_kicad::project::placements(&design);
    // designators of symbols marked "not on the board": not in the reference netlist, neither they nor their pins
    let mut off_board: BTreeSet<String> = BTreeSet::new();
    for ds in &design {
        let Ok(f) = &ds.file else { continue };
        for c in f.sheet.of_kind(SchKind::Component) {
            let child = |name: &str| {
                f.sheet
                    .children(c.id)
                    .find(|o| o.name == name)
                    .map(|o| o.text.clone())
                    .unwrap_or_default()
            };
            let uid = c.props.get("UniqueID").unwrap_or_default().to_string();
            for chain in &ds.chains {
                let placed = table.get(&(chain.clone(), uid.clone()));
                let des = placed
                    .map(|p| p.reference.clone())
                    .unwrap_or_else(|| child("Designator"));
                if c.props.get("KiCadOnBoard") == Some("no") {
                    off_board.insert(des);
                } else if !des.starts_with('#') {
                    our_comps.insert((
                        des,
                        placed
                            .and_then(|p| p.value.clone())
                            .unwrap_or_else(|| child("Comment")),
                        placed
                            .and_then(|p| p.footprint.clone())
                            .unwrap_or_else(|| child("Footprint")),
                    ));
                }
            }
        }
    }
    let our_nets: BTreeSet<BTreeSet<String>> = nl
        .nets
        .iter()
        .map(|n| {
            n.pins
                .iter()
                .filter(|p| !p.designator.starts_with('#') && !off_board.contains(&p.designator))
                .map(|p| format!("{}.{}", p.designator, p.pin))
                .collect::<BTreeSet<String>>()
        })
        .filter(|p| !p.is_empty())
        .collect();
    let (ref_comps, ref_nets, ref_names) = reference(&a[2]);
    // net NAMES: every net both sides hold with the same pins must carry the reference's name
    let (mut names_equal, mut names_differ) = (0usize, 0usize);
    for n in &nl.nets {
        let pins: BTreeSet<String> = n
            .pins
            .iter()
            .filter(|p| !p.designator.starts_with('#') && !off_board.contains(&p.designator))
            .map(|p| format!("{}.{}", p.designator, p.pin))
            .collect();
        if pins.is_empty() || !ref_nets.contains(&pins) {
            continue;
        }
        let want = pins.iter().next().and_then(|p| ref_names.get(p));
        let name = n.name.as_str();
        if want.map(String::as_str) == Some(name) {
            names_equal += 1;
        } else {
            names_differ += 1;
            if verbose || a.iter().any(|x| x == "-n") {
                println!(
                    "NAME ref {:?} ours {:?} ids {:?}: {}",
                    want.cloned().unwrap_or_default(),
                    n.name,
                    n.identifiers,
                    n.pins
                        .iter()
                        .take(8)
                        .map(|p| format!("{}.{}({})", p.designator, p.pin, p.name))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
        }
    }
    problems += names_differ;
    // a value that is a text variable is shown resolved by the other program; resolving is not this reader's job
    // yet, so such a component is matched by reference and footprint and counted
    let mut variables = 0usize;
    let our_comps: BTreeSet<Comp> = our_comps
        .into_iter()
        .map(|c| {
            if c.1.contains("${") {
                if let Some(r) = ref_comps.iter().find(|r| r.0 == c.0 && r.2 == c.2) {
                    variables += 1;
                    return r.clone();
                }
            }
            c
        })
        .collect();
    let comps_equal = our_comps.intersection(&ref_comps).count();
    let multi = |s: &BTreeSet<BTreeSet<String>>| -> BTreeSet<BTreeSet<String>> {
        s.iter().filter(|n| n.len() > 1).cloned().collect()
    };
    let (om, rm) = (multi(&our_nets), multi(&ref_nets));
    let nets_equal = om.intersection(&rm).count();
    let pins = |s: &BTreeSet<BTreeSet<String>>| -> BTreeSet<String> {
        s.iter().flatten().cloned().collect()
    };
    let (op, rp) = (pins(&our_nets), pins(&ref_nets));
    let pins_equal = op.intersection(&rp).count();
    problems += (our_comps.len() - comps_equal) + (ref_comps.len() - comps_equal);
    problems += (om.len() - nets_equal) + (rm.len() - nets_equal);
    problems += (op.len() - pins_equal) + (rp.len() - pins_equal);
    if verbose {
        for c in our_comps.symmetric_difference(&ref_comps).take(12) {
            let side = if our_comps.contains(c) {
                "ours"
            } else {
                "ref "
            };
            println!("COMP {side} {c:?}");
        }
        for p in op.symmetric_difference(&rp).take(12) {
            let side = if op.contains(p) { "ours" } else { "ref " };
            println!("PIN  {side} {p}");
        }
        for n in rm.difference(&om).take(8) {
            let name = n
                .iter()
                .next()
                .and_then(|p| ref_names.get(p))
                .cloned()
                .unwrap_or_default();
            println!(
                "NET  ref  {name}: {}",
                n.iter().take(14).cloned().collect::<Vec<_>>().join(" ")
            );
        }
        for n in om.difference(&rm).take(8) {
            println!(
                "NET  ours {}",
                n.iter().take(14).cloned().collect::<Vec<_>>().join(" ")
            );
        }
        println!(
            "kept {kept:?} skipped-graphics {skipped:?} unsupported {:?}",
            nl.unsupported
        );
    }
    println!(
        "names equal={names_equal} differ={names_differ} | sheets={} components ours={} ref={} equal={} (values by variable: {variables}) | nets(2+ pins) ours={} ref={} equal={} | pins ours={} ref={} equal={} | problems={}",
        design.len(),
        our_comps.len(),
        ref_comps.len(),
        comps_equal,
        om.len(),
        rm.len(),
        nets_equal,
        op.len(),
        rp.len(),
        pins_equal,
        problems
    );
    if problems > 0 {
        std::process::exit(1);
    }
}
