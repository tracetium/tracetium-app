//! IPC-2581: the solder-mask / paste opening of a custom-shape pad is written as that pin's pad with a contour
//! standard primitive (relative to the pad position) – like RefEDA's export (oracle refout, two corpus boards:
//! `LayerPad` → `POLYLINE_<n>` entry on Top Paste / Top Solder) – not as a free region feature.
use tr_model::{
    units::mm, Board, Contour, Expansion, Layer, PadShape, Point, Rect, RegionKind, Shape, Side,
};
use tr_out::assembly::Variant;
use tr_out::ipc2581::{ipc2581, Ipc2581Options};

fn feature(xml: &str, layer: &str) -> String {
    let i = xml
        .find(&format!("<LayerFeature layerRef=\"{layer}\""))
        .unwrap_or_else(|| panic!("feature on {layer}"));
    let j = i + xml[i..].find("</LayerFeature>").unwrap();
    xml[i..j].to_string()
}

#[test]
fn custom_pad_mask_and_paste_openings_are_contour_pads_of_the_pin() {
    let mut b = Board::builder(2, mm(1.6));
    let c = b.add_component("U1", "X", Point::mm(10.0, 10.0), 0.0, Side::Top);
    // 1 mil anchor pad + its 2 × 1 mm copper region (RefEDA custom pad shape, PADINDEX)
    let p = b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(10.0, 10.0),
        Layer::Copper(0),
        PadShape::round(mm(0.0254)),
        None,
    );
    let r = b.add_region(
        Layer::Copper(0),
        Shape::new(Contour::rect(Rect::new(
            Point::mm(9.0, 9.5),
            Point::mm(11.0, 10.5),
        ))),
        RegionKind::Copper,
        None,
    );
    b.region_mut(r).unwrap().pad = Some(p);
    b.pad_mut(p).unwrap().paste_mask = Expansion::Manual(mm(-0.2));
    let board = b.build();
    let xml =
        String::from_utf8(ipc2581(&board, &Variant::default(), &Ipc2581Options::default()).bytes)
            .unwrap();
    for layer in ["Top Solder", "Top Paste"] {
        let f = feature(&xml, layer);
        assert_eq!(f.matches("<Pad>").count(), 1, "{layer}: one pad\n{f}");
        assert!(
            f.contains("<PinRef pin=\"1\" componentRef=\"U1\"/>"),
            "{layer}: pin ref\n{f}"
        );
        assert!(
            f.contains("<Location x=\"10\" y=\"10\"/>"),
            "{layer}: at the pad\n{f}"
        );
        assert!(!f.contains("<Contour>"), "{layer}: no free region\n{f}");
    }
    // paste: the shape eroded by the manual expansion (−0.2 mm) as a contour entry relative to the pad
    assert!(
        xml.contains("<PolyBegin x=\"-0.8\" y=\"-0.3\"/>")
            || xml.contains("x=\"-0.8\" y=\"-0.3\"/>"),
        "eroded corner relative to the pad: {xml}"
    );
}
