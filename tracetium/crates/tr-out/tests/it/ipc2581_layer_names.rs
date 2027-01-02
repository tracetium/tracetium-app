//! IPC-2581 layer list like RefEDA's own export (compared on 3 boards): the board's own layer names, every layer in
//! stack order – top paste / overlay / solder, copper with the stack-up dielectrics between (side NONE), bottom
//! solder / overlay / paste, keep-out, the board's mechanical layers, drill drawing / drill guide pair – and pads,
//! components and the stack-up reference the same names.

use tr_model::units::{mm, um};
use tr_model::{
    BoardBuilder, Contour, CopperKind, DielectricKind, Hole, Layer, PadShape, PadShapeKind, Point,
    Rect, Side, StackEntry, Stackup,
};
use tr_out::assembly::Variant;
use tr_out::ipc2581::{ipc2581, Ipc2581Options};

fn attr(tag: &str, k: &str) -> String {
    let tag = format!(" {tag}");
    let i = tag.find(&format!(" {k}=\"")).expect(k) + k.len() + 3;
    tag[i..].split('"').next().unwrap().to_string()
}

fn cu(index: u8, name: &str) -> StackEntry {
    StackEntry::Copper {
        index,
        name: name.into(),
        kind: CopperKind::Signal,
        thickness: um(35.0),
        plane_net: None,
    }
}

fn diel(name: &str, kind: DielectricKind) -> StackEntry {
    StackEntry::Dielectric {
        name: name.into(),
        kind,
        thickness: mm(0.5),
        dk: 4.5,
        df: 0.02,
        material: "FR-4".into(),
    }
}

#[test]
fn layers_use_board_names_in_refeda_order() {
    let mut b = BoardBuilder::new(4, mm(1.6));
    b.stackup(Stackup {
        entries: vec![
            cu(0, "Top Signal"),
            diel("Dielectric 2", DielectricKind::Core),
            cu(1, "GND Inner"),
            diel("Dielectric 3", DielectricKind::Core),
            cu(2, "PWR Inner"),
            diel("Dielectric 1", DielectricKind::Other),
            cu(3, "Bottom Layer"),
        ],
        mechanical: vec![
            (13, "Mechanical 13".into()),
            (1, "Board".into()),
            (3, "Top Courtyard".into()),
        ],
        plane_pullback: Default::default(),
        solder_mask: Default::default(),
        finished_thickness: None,
        // Top Courtyard (3, enabled) ↔ Bottom Courtyard (4, disabled) → both listed; 7 ↔ 8 unused → neither
        mechanical_pairs: vec![(3, 4), (7, 8)],
        mechanical_names: [
            (4, "Bottom Courtyard".to_string()),
            (7, "Top Glue".to_string()),
            (8, "Bottom Glue".to_string()),
            (20, "Route Notes".to_string()),
        ]
        .into(),
        mechanical_kinds: Default::default(),
    });
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(20.0, 20.0),
    )));
    let c = b.add_component("R1", "RES", Point::mm(10.0, 10.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(10.0, 10.0),
        Layer::Copper(0),
        PadShape::Simple {
            kind: PadShapeKind::Rect,
            size_x: mm(1.0),
            size_y: mm(0.6),
            offset: Point::ORIGIN,
        },
        None,
    );
    // plated through via, non-plated mounting hole, blind via top → inner 1
    b.add_via(Point::mm(5.0, 5.0), mm(0.6), mm(0.3), None);
    // a track on (disabled) mechanical 20 → the layer is used and listed under its name
    b.add_track(
        Layer::Mechanical(20),
        Point::mm(1.0, 1.0),
        Point::mm(2.0, 1.0),
        mm(0.1),
        None,
    );
    b.add_th_pad(
        None,
        "MH",
        Point::mm(15.0, 15.0),
        PadShape::round(mm(3.0)),
        Hole::round(mm(3.0), false),
        None,
    );
    b.add_via_span(Point::mm(6.0, 6.0), mm(0.5), mm(0.2), 0, 1, None);
    let board = b.build();
    let xml =
        String::from_utf8(ipc2581(&board, &Variant::default(), &Ipc2581Options::default()).bytes)
            .unwrap();

    let layers: Vec<(String, String, String)> = xml
        .split("<Layer ")
        .skip(1)
        .map(|t| {
            let tag = t.split('>').next().unwrap();
            (
                attr(tag, "name"),
                attr(tag, "layerFunction"),
                attr(tag, "side"),
            )
        })
        .collect();
    let want = [
        ("Top Paste", "PASTEMASK", "TOP"),
        ("Top Overlay", "LEGEND", "TOP"),
        ("Top Solder", "SOLDERMASK", "TOP"),
        ("Top Signal", "SIGNAL", "TOP"),
        ("Dielectric 2", "DIELCORE", "NONE"),
        ("GND Inner", "SIGNAL", "INTERNAL"),
        ("Dielectric 3", "DIELCORE", "NONE"),
        ("PWR Inner", "SIGNAL", "INTERNAL"),
        ("Dielectric 1", "DIELCORE", "NONE"),
        ("Bottom Layer", "SIGNAL", "BOTTOM"),
        ("Bottom Solder", "SOLDERMASK", "BOTTOM"),
        ("Bottom Overlay", "LEGEND", "BOTTOM"),
        ("Bottom Paste", "PASTEMASK", "BOTTOM"),
        ("Keep-Out Layer", "DOCUMENT", "INTERNAL"),
        ("Board", "DOCUMENT", "INTERNAL"),
        ("Top Courtyard", "DOCUMENT", "INTERNAL"),
        ("Bottom Courtyard", "DOCUMENT", "INTERNAL"),
        ("Mechanical 13", "DOCUMENT", "INTERNAL"),
        ("Route Notes", "DOCUMENT", "INTERNAL"),
        (
            "Drill Drawing (Top Signal - Bottom Layer)",
            "DOCUMENT",
            "INTERNAL",
        ),
        (
            "Drill Guide (Top Signal - Bottom Layer)",
            "DRILL",
            "INTERNAL",
        ),
        (
            "Drill Drawing (Top Signal - GND Inner)",
            "DOCUMENT",
            "INTERNAL",
        ),
        ("Drill Guide (Top Signal - GND Inner)", "DRILL", "INTERNAL"),
    ];
    let got: Vec<(&str, &str, &str)> = layers
        .iter()
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
        .collect();
    assert_eq!(got, want, "no separate drill-hole layers");

    // Holes live on the drill guide pair layers (with the Span); plating via platingStatus.
    {
        let i = xml
            .find("Drill Guide (Top Signal - Bottom Layer)\" layerFunction")
            .unwrap();
        let j = i + xml[i..].find("</Layer>").unwrap();
        assert!(xml[i..j].contains("<Span fromLayer=\"Top Signal\" toLayer=\"Bottom Layer\"/>"));
    }
    let feat = |layer: &str| -> String {
        let i = xml
            .find(&format!("<LayerFeature layerRef=\"{layer}\""))
            .unwrap_or_else(|| panic!("feature on {layer}"));
        let j = i + xml[i..].find("</LayerFeature>").unwrap();
        xml[i..j].to_string()
    };
    let thru = feat("Drill Guide (Top Signal - Bottom Layer)");
    assert_eq!(thru.matches("<Hole ").count(), 2, "{thru}");
    assert!(thru.contains("platingStatus=\"VIA\""), "{thru}");
    assert!(thru.contains("platingStatus=\"NONPLATED\""), "{thru}");
    let blind = feat("Drill Guide (Top Signal - GND Inner)");
    assert_eq!(blind.matches("<Hole ").count(), 1, "{blind}");
    let i = xml
        .find("Drill Guide (Top Signal - GND Inner)\" layerFunction")
        .unwrap();
    let j = i + xml[i..].find("</Layer>").unwrap();
    assert!(xml[i..j].contains("<Span fromLayer=\"Top Signal\" toLayer=\"GND Inner\"/>"));
    assert!(!xml.contains("DRILL_PTH") && !xml.contains("DRILL_NPTH"));

    // Pads reference the board's layer name.
    let at = xml
        .find("<LayerFeature layerRef=\"Top Signal\"")
        .expect("feature on the renamed top layer");
    assert!(xml[at..].contains("<Pad"));
    assert!(!xml.contains("layerRef=\"TOP\""));
    // Component placement layer and stack-up use the same names; the stack-up lists every layer in layer-list
    // order like RefEDA's export (oracle refout, 3 boards), not only the physical copper + dielectrics.
    assert!(xml.contains("layerRef=\"Top Signal\" mountType=\"SMT\""));
    let stack: Vec<String> = xml
        .split("<StackupLayer ")
        .skip(1)
        .map(|t| attr(t.split('>').next().unwrap(), "layerOrGroupRef"))
        .collect();
    let names: Vec<String> = layers.iter().map(|l| l.0.clone()).collect();
    assert_eq!(stack, names);
    // Content LayerRefs list every layer under the same names.
    for (n, _, _) in &layers {
        assert!(
            xml.contains(&format!("<LayerRef name=\"{n}\"/>")),
            "LayerRef {n}"
        );
    }
}

#[test]
fn prepreg_and_unnamed_fall_back() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.stackup(Stackup {
        entries: vec![cu(0, ""), diel("", DielectricKind::Prepreg), cu(1, "")],
        mechanical: vec![],
        plane_pullback: Default::default(),
        solder_mask: Default::default(),
        finished_thickness: None,
        mechanical_pairs: vec![],
        mechanical_names: Default::default(),
        mechanical_kinds: Default::default(),
    });
    let board = b.build();
    let xml =
        String::from_utf8(ipc2581(&board, &Variant::default(), &Ipc2581Options::default()).bytes)
            .unwrap();
    assert!(xml.contains("<Layer name=\"TOP\" layerFunction=\"SIGNAL\" side=\"TOP\""));
    assert!(xml.contains("<Layer name=\"Dielectric 1\" layerFunction=\"DIELCORE\" side=\"NONE\""));
    assert!(xml.contains("<Layer name=\"BOTTOM\" layerFunction=\"SIGNAL\" side=\"BOTTOM\""));
    assert!(xml.contains("<Layer name=\"Drill Guide (TOP - BOTTOM)\" layerFunction=\"DRILL\""));
}
