//! ODB++: the solder-mask / paste opening of a custom-shape pad is a PAD flashing a user symbol at the pad position
//! (RefEDA's export – a reference board top paste / top solder: one `shape…` user-symbol pad each), not a
//! free surface. R20261107T0608.
use tr_model::{
    units::mm, Board, Contour, Expansion, Layer, PadShape, Point, Rect, RegionKind, Shape, Side,
};

#[test]
fn custom_pad_mask_and_paste_openings_are_user_symbol_pads() {
    let mut b = Board::builder(2, mm(1.6));
    let c = b.add_component("U1", "X", Point::mm(10.0, 10.0), 0.0, Side::Top);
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
    let j = tr_out::odbpp::odbpp(&board, &Default::default());
    let file = |pat: &str| -> String {
        let (_, f) = j
            .files
            .iter()
            .find(|(p, _)| p.contains(pat))
            .unwrap_or_else(|| panic!("{pat}"));
        String::from_utf8(f.clone()).unwrap()
    };
    for layer in ["top_solder", "top_paste"] {
        let f = file(&format!("/layers/{layer}/features"));
        let surfaces = f.lines().filter(|l| l.starts_with("S ")).count();
        let pads: Vec<&str> = f.lines().filter(|l| l.starts_with("P ")).collect();
        assert_eq!(surfaces, 0, "{layer}: no free surface\n{f}");
        assert_eq!(pads.len(), 1, "{layer}: one pad\n{f}");
        // symbol index of the pad → a user symbol (tr_sym_*), at the pad position (relative to the board origin)
        let w: Vec<&str> = pads[0].split_whitespace().collect();
        let sym = f
            .lines()
            .find(|l| l.starts_with(&format!("${} ", w[3])))
            .expect("symbol row");
        assert!(sym.contains("tr_sym_"), "{layer}: user symbol\n{f}");
    }
    // the user symbols exist as job symbols (solder, paste and the copper shape differ in size)
    assert!(j.files.iter().any(|(p, _)| p.contains("/symbols/tr_sym_")));
}
