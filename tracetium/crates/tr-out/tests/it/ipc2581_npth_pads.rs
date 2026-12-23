//! IPC-2581: the pad of an unplated hole whose land the hole swallows (mounting hole) is listed on every copper layer
//! like RefEDA's own export does (refout on 3 corpus boards: 12 / 15 / 9 such pads per copper layer, with the
//! component pin), although the Gerber-derived image has no copper for it.

use tr_model::units::mm;
use tr_model::{BoardBuilder, Contour, Hole, PadShape, Point, Rect, Side};
use tr_out::assembly::Variant;
use tr_out::ipc2581::{ipc2581, Ipc2581Options};

/// (layerRef, pin) of every `Pad` with a `PinRef` inside a `LayerFeature`.
fn feature_pads(xml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for lf in xml.split("<LayerFeature").skip(1) {
        let layer = lf
            .split("layerRef=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let body = lf.split("</LayerFeature>").next().unwrap();
        for pad in body.split("<Pad>").skip(1) {
            let pad = pad.split("</Pad>").next().unwrap();
            if let Some(p) = pad.split("<PinRef ").nth(1) {
                let pin = p.split("pin=\"").nth(1).unwrap().split('"').next().unwrap();
                let comp = p
                    .split("componentRef=\"")
                    .nth(1)
                    .unwrap()
                    .split('"')
                    .next()
                    .unwrap();
                out.push((layer.to_string(), format!("{comp}-{pin}")));
            }
        }
    }
    out
}

#[test]
fn unplated_mounting_hole_pad_is_listed_on_every_copper_layer() {
    let mut b = BoardBuilder::new(4, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(30.0, 30.0),
    )));
    let c = b.add_component("P2", "CONN", Point::mm(10.0, 10.0), 0.0, Side::Top);
    // land 0.9 mm inside a 2.375 mm unplated hole – RefEDA's corpus mounting holes look like this
    b.add_th_pad(
        Some(c),
        "MH",
        Point::mm(10.0, 10.0),
        PadShape::round(mm(0.9)),
        Hole::round(mm(2.375), false),
        None,
    );
    // a plated through pad as a control: listed once per copper layer as before
    b.add_th_pad(
        Some(c),
        "1",
        Point::mm(14.0, 10.0),
        PadShape::round(mm(1.6)),
        Hole::round(mm(0.8), true),
        None,
    );
    let board = b.build();
    let xml =
        String::from_utf8(ipc2581(&board, &Variant::default(), &Ipc2581Options::default()).bytes)
            .unwrap();
    let pads = feature_pads(&xml);
    let mh: Vec<_> = pads
        .iter()
        .filter(|(_, p)| p == "P2-MH")
        .map(|(l, _)| l.clone())
        .collect();
    let one: Vec<_> = pads
        .iter()
        .filter(|(_, p)| p == "P2-1")
        .map(|(l, _)| l.clone())
        .collect();
    assert_eq!(mh.len(), 4, "MH pad on every copper layer: {mh:?}");
    let mut a = mh.clone();
    a.sort();
    let mut b2 = one.clone();
    b2.sort();
    assert_eq!(a, b2, "same copper layers as the plated pad");
}
