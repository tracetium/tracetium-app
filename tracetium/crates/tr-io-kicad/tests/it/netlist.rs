//! The sheets read by this crate, compiled by the project's connectivity engine, give the nets the other program's
//! own netlist export gives (reference results recorded in `fixtures/SOURCE.md`).

use std::collections::BTreeSet;
use std::path::Path;
use tr_io_kicad::project::{instance_designators, read_design, DesignSheet};
use tr_model::sch::SchKind;

fn nets(rel: &str) -> BTreeSet<String> {
    let (_, nl) = compiled(rel);
    nl.nets
        .iter()
        .map(|n| {
            n.pins
                .iter()
                .map(|p| format!("{}.{}", p.designator, p.pin))
                .filter(|p| !p.starts_with('#'))
                .collect::<BTreeSet<_>>()
        })
        .filter(|n| n.len() > 1)
        .map(|n| n.into_iter().collect::<Vec<_>>().join(" "))
        .collect()
}

fn compiled(rel: &str) -> (Vec<DesignSheet>, tr_conn::Netlist) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel);
    let design = read_design(&root).expect("design");
    let sheets: Vec<tr_conn::SheetIn<'_>> = design
        .iter()
        .map(|s| tr_conn::SheetIn {
            doc: &s.doc,
            sheet: &s.file.as_ref().expect("sheet reads").sheet,
        })
        .collect();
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
            instance_designators: instance_designators(&design),
            ..Default::default()
        },
    );
    (design, nl)
}

fn set(v: &[&str]) -> BTreeSet<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn demo_project_in_both_dialects() {
    // VOUT runs through the sheet pin into the child sheet; GND is a power symbol on both sheets; VIN has one pin
    let want = set(&["R1.2 R2.1 R3.1 R4.1", "R2.2 R3.2 R4.2"]);
    assert_eq!(nets("demo7/demo.kicad_sch"), want);
    assert_eq!(nets("demo10/demo.kicad_sch"), want);
}

#[test]
fn connectivity_probe_matches_the_reference() {
    assert_eq!(
        nets("probe/probe.kicad_sch"),
        set(&[
            "RC1.1 RC2.1",
            "RD1.1 RD2.1",
            "RF1.2 RF2.1",
            "RG1.1 RG2.1",
            "RH1.1 RH2.1"
        ])
    );
}

#[test]
fn bus_probe_matches_the_reference() {
    // members pair by POSITION: A0 with B0 (bus A[0..3], pin B[0..3]), C0 with the child's C2 (pin C[2..3]),
    // D0 with E0 (two pins on an unlabelled bus); the parent's own C2 stays alone
    assert_eq!(
        nets("busprobe/busprobe.kicad_sch"),
        set(&[
            "RP0.1 RQ0.1",
            "RP1.1 RQ1.1",
            "RS2.1 RT0.1",
            "RD0.1 RE0.1",
            "RD1.1 RE1.1",
            "RG0.1 RH0.1",
            "RG1.1 RH1.1",
            "RK0.1 RL0.1",
            "RK1.1 RL1.1"
        ])
    );
}

#[test]
fn design_structure() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo7/demo.kicad_sch");
    let d = read_design(&root).unwrap();
    assert_eq!(d.len(), 2);
    assert_eq!(d[0].doc, "demo.kicad_sch");
    assert_eq!(d[1].doc, "load.kicad_sch");
    assert_eq!(d[0].chains, [""]);
    assert_eq!(d[1].chains, ["/10000000-0000-4000-8000-0000000000aa"]);
    let f = d[0].file.as_ref().unwrap();
    assert_eq!(f.version, 20230121);
    assert_eq!(f.sheet.objects.len(), f.links.len());
    // A4 landscape, Y flipped about the page height rounded up to the 1.27 mm grid (166 steps = 210.82 mm): the
    // junction at file (101.6, 63.5) mm
    assert_eq!(f.sheet.width, 29_700_000_000);
    assert_eq!(f.page_height, 21_000_000_000);
    assert_eq!(f.flip_y, 21_082_000_000);
    assert_eq!(f.sheet.height, f.flip_y);
    let j = f
        .sheet
        .of_kind(tr_model::sch::SchKind::Junction)
        .next()
        .unwrap();
    assert_eq!(
        (j.location.x, j.location.y),
        (10_160_000_000, 21_082_000_000 - 6_350_000_000)
    );
    // what lies on the file's grid lies on the model sheet's snap grid (an object moved here stays on that grid)
    let g = f.sheet.snap_grid;
    assert_eq!(g, tr_io_kicad::sch_read::GRID);
    for o in f.sheet.objects.iter().filter(|o| {
        matches!(
            o.kind,
            tr_model::sch::SchKind::Component
                | tr_model::sch::SchKind::Junction
                | tr_model::sch::SchKind::NetLabel
                | tr_model::sch::SchKind::PowerPort
        )
    }) {
        assert_eq!(
            (o.location.x % g, o.location.y % g),
            (0, 0),
            "{:?} {}",
            o.kind,
            o.text
        );
    }
    let table = instance_designators(&d);
    assert_eq!(
        table.get(&(
            "/10000000-0000-4000-8000-0000000000aa".to_string(),
            "20000000-0000-4000-8000-000000000304".to_string()
        )),
        Some(&"R4".to_string())
    );
    assert_eq!(
        f.kept,
        [
            ("title_block".to_string(), 1),
            ("sheet_instances".to_string(), 1)
        ]
    );
}

/// Cross Probe of a bus (Q-233): its lines and entries stand for the nets of its members, and for nothing else.
#[test]
fn a_bus_stands_for_the_nets_of_its_members() {
    let (design, nl) = compiled("busprobe/busprobe.kicad_sch");
    // the parts on the nets of every bus line and entry of the root sheet, one text per object
    let sheet = &design[0].file.as_ref().unwrap().sheet;
    let parts_of = |kind| -> BTreeSet<String> {
        sheet
            .of_kind(kind)
            .map(|o| {
                let link = nl
                    .links
                    .iter()
                    .find(|l| l.doc == design[0].doc && l.object == o.id);
                let nets = link.map(|l| l.nets.as_slice()).unwrap_or_default();
                let of_net = |n: &String| {
                    let net = nl.nets.iter().find(|x| x.name == *n).unwrap();
                    let mut parts: Vec<&str> =
                        net.pins.iter().map(|p| p.designator.as_str()).collect();
                    parts.sort_unstable();
                    parts.join("+")
                };
                nets.iter().map(of_net).collect::<Vec<_>>().join(" ")
            })
            .collect()
    };
    // C[0..3] is on the pin C[2..3]: C0 is the child's C2 (RS2), C1 its C3; the C2 of the root sheet stays alone
    let labelled = [
        "RG0+RH0 RG1+RH1",
        "RK0+RL0 RK1+RL1",
        "RP0+RQ0 RP1+RQ1",
        "RS2+RT0 RS3 RT2",
    ];
    assert_eq!(parts_of(SchKind::BusEntry), set(&labelled));
    // the bus without a label or an entry, between two sheet pins
    let mut lines = set(&labelled);
    lines.insert("RD0+RE0 RD1+RE1".into());
    assert_eq!(parts_of(SchKind::Bus), lines);
}
