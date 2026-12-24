//! IPC-2581 `Stackup` like RefEDA's own export (oracle refout, 3 corpus boards): one `StackupLayer` per listed layer
//! in layer-list order, copper / dielectric thickness from the stack, the solder-mask coat on each SOLDERMASK layer,
//! 0 for paste / legend / document / drill layers; overall thickness = the sum (incl. both mask coats).

use tr_model::units::{mil, um};
use tr_model::{BoardBuilder, CopperKind, DielectricKind, MaskCoat, StackEntry, Stackup};
use tr_out::assembly::Variant;
use tr_out::ipc2581::{ipc2581, Ipc2581Options};

fn attr(tag: &str, k: &str) -> String {
    let tag = format!(" {tag}");
    let i = tag.find(&format!(" {k}=\"")).expect(k) + k.len() + 3;
    tag[i..].split('"').next().unwrap().to_string()
}

fn board(mask: bool) -> tr_model::Board {
    let cu = |index: u8, name: &str| StackEntry::Copper {
        index,
        name: name.into(),
        kind: CopperKind::Signal,
        thickness: um(35.0),
        plane_net: None,
    };
    let mut b = BoardBuilder::new(2, um(1600.0));
    let coat = || {
        Some(MaskCoat {
            thickness: mil(1.2),
            material: "SM-001".into(),
        })
    };
    b.stackup(Stackup {
        entries: vec![
            cu(0, "Top Layer"),
            StackEntry::Dielectric {
                name: "Dielectric 1".into(),
                kind: DielectricKind::Core,
                thickness: um(1530.0),
                dk: 4.5,
                df: 0.02,
                material: "FR-4".into(),
            },
            cu(1, "Bottom Layer"),
        ],
        mechanical: vec![(1, "Board".into())],
        plane_pullback: Default::default(),
        solder_mask: if mask { [coat(), coat()] } else { [None, None] },
        finished_thickness: None,
        mechanical_pairs: vec![],
        mechanical_names: Default::default(),
        mechanical_kinds: Default::default(),
    });
    b.build()
}

fn stack(xml: &str) -> (String, Vec<(String, String)>) {
    let i = xml.find("<Stackup ").expect("Stackup");
    let head = xml[i..].split('>').next().unwrap().to_string();
    let rows = xml
        .split("<StackupLayer ")
        .skip(1)
        .map(|t| {
            let t = t.split('>').next().unwrap();
            (attr(t, "layerOrGroupRef"), attr(t, "thickness"))
        })
        .collect();
    (attr(&head, "overallThickness"), rows)
}

#[test]
fn stackup_lists_every_layer_with_the_mask_coats() {
    let xml = String::from_utf8(
        ipc2581(
            &board(true),
            &Variant::default(),
            &Ipc2581Options::default(),
        )
        .bytes,
    )
    .unwrap();
    let (overall, rows) = stack(&xml);
    // 35 + 1530 + 35 µm + 2 × 1.2 mil (30.48 µm)
    assert_eq!(overall.parse::<f64>().unwrap(), 1.66096);
    let th = |n: &str| -> f64 {
        rows.iter()
            .find(|r| r.0 == n)
            .unwrap_or_else(|| panic!("{n} in {rows:?}"))
            .1
            .parse()
            .unwrap()
    };
    assert_eq!(th("Top Solder"), 0.03048);
    assert_eq!(th("Bottom Solder"), 0.03048);
    assert_eq!(th("Top Layer"), 0.035);
    assert_eq!(th("Dielectric 1"), 1.53);
    assert_eq!(th("Top Paste"), 0.0);
    assert_eq!(th("Top Overlay"), 0.0);
    assert_eq!(th("Keep-Out Layer"), 0.0);
    // order = layer list, sequence 1..n
    let first: Vec<&str> = rows.iter().take(4).map(|r| r.0.as_str()).collect();
    assert_eq!(
        first,
        ["Top Paste", "Top Overlay", "Top Solder", "Top Layer"]
    );
    let seqs: Vec<String> = xml
        .split("<StackupLayer ")
        .skip(1)
        .map(|t| attr(t.split('>').next().unwrap(), "sequence"))
        .collect();
    assert_eq!(seqs.last().unwrap(), &rows.len().to_string());
}

#[test]
fn without_mask_coats_the_stack_is_copper_plus_dielectric() {
    let xml = String::from_utf8(
        ipc2581(
            &board(false),
            &Variant::default(),
            &Ipc2581Options::default(),
        )
        .bytes,
    )
    .unwrap();
    let (overall, _) = stack(&xml);
    assert_eq!(overall.parse::<f64>().unwrap(), 1.6);
}
