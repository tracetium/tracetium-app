//! ODB++ writes every stroke-font text of an overlay layer as ONE surface (union of its strokes with round caps;
//! islands = glyph blobs, holes = counters) like RefEDA's export (oracle refout, 3 boards: overlay texts are surfaces,
//! no stroke lines). The Gerber image keeps the strokes.
use tr_model::{units::mm, Board, Layer, Point, Side};

fn features(b: &Board, layer_dir: &str) -> String {
    let j = tr_out::odbpp::odbpp(b, &Default::default());
    let (_, f) = j
        .files
        .iter()
        .find(|(p, _)| p.contains(&format!("/layers/{layer_dir}/features")))
        .expect(layer_dir);
    String::from_utf8(f.clone()).unwrap()
}

#[test]
fn stroke_text_is_one_surface_with_counter_holes() {
    let mut b = Board::builder(2, mm(1.6));
    b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(10.0, 10.0),
        mm(1.5),
        "OB8",
    );
    b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(10.0, 20.0),
        mm(1.0),
        "X",
    );
    // a free silk line stays a line
    b.add_track(
        Layer::Overlay(Side::Top),
        Point::mm(0.0, 0.0),
        Point::mm(5.0, 0.0),
        mm(0.2),
        None,
    );
    let board = b.build();
    let f = features(&board, "top_overlay");
    let surfaces = f.lines().filter(|l| l.starts_with("S ")).count();
    let lines = f.lines().filter(|l| l.starts_with("L ")).count();
    assert_eq!(surfaces, 2, "one surface per text:\n{f}");
    assert_eq!(lines, 1, "only the free track stays a line:\n{f}");
    // "OB8": O, B, 8 are separate glyph islands; O has 1 counter, B 2, 8 2 → holes present
    let islands = f
        .lines()
        .filter(|l| l.starts_with("OB") && l.ends_with(" I"))
        .count();
    let holes = f
        .lines()
        .filter(|l| l.starts_with("OB") && l.ends_with(" H"))
        .count();
    assert!(islands >= 4, "glyph islands (3 + X): {islands}\n{f}");
    assert!(holes >= 3, "counters as holes: {holes}\n{f}");
    // the Gerber silk keeps the strokes
    let set = tr_out::fabrication_set(&board, &tr_out::gerber::GerberOptions::default());
    let silk = set
        .iter()
        .map(|o| String::from_utf8_lossy(&o.bytes).to_string())
        .find(|s| s.contains("%TF.FileFunction,Legend,Top*%"))
        .unwrap();
    assert!(silk.matches("D01*").count() > 10, "strokes in the Gerber");
    assert_eq!(silk.matches("G36*").count(), 0, "no regions in the Gerber");
}

/// R20261107T0508: a TrueType text drawn from the installed font's outlines is ONE surface too (its glyph regions are
/// the islands) – oracle refout with the reference font installed: RefEDA's bottom overlay of a reference board 14 surfaces, ours 72
/// (one per glyph) before. Skipped when no TrueType font of the family is installed (CI images without fonts).
#[test]
fn truetype_text_is_one_surface() {
    let mut b = Board::builder(2, mm(1.6));
    let t = b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(10.0, 10.0),
        mm(1.5),
        "TT 10uF",
    );
    b.text_mut(t).expect("just added").font = tr_model::Font::TrueType {
        name: "DejaVu Sans".into(),
        bold: false,
        italic: false,
    };
    let board = b.build();
    let set = tr_out::fabrication_set(&board, &tr_out::gerber::GerberOptions::default());
    let silk = set
        .iter()
        .find(|o| String::from_utf8_lossy(&o.bytes).contains("%TF.FileFunction,Legend,Top*%"))
        .unwrap();
    if !silk
        .skipped
        .iter()
        .any(|(k, _)| *k == tr_out::image::TEXT_TRUETYPE_OUTLINED)
    {
        eprintln!("DejaVu Sans not installed – skipped");
        return;
    }
    // the Gerber keeps one region per glyph piece
    let g = String::from_utf8_lossy(&silk.bytes);
    assert!(
        g.matches("G36*").count() >= 5,
        "glyph regions in the Gerber"
    );
    let f = features(&board, "top_overlay");
    let surfaces = f.lines().filter(|l| l.starts_with("S ")).count();
    let islands = f
        .lines()
        .filter(|l| l.starts_with("OB") && l.ends_with(" I"))
        .count();
    assert_eq!(surfaces, 1, "one surface for the whole text:\n{f}");
    assert!(islands >= 5, "every glyph piece an island of it: {islands}");
}

/// R20261107T0508: an INVERTED TrueType text (image: dark box, clear glyph outlines, dark counters) is ONE surface in
/// ODB++ – the box as island, the glyph outlines as holes, the counters as islands (a reference board top overlay:
/// RefEDA one positive surface per inverted text, ours one surface per contour with negative glyphs before).
#[test]
fn inverted_truetype_text_is_one_surface() {
    let mut b = Board::builder(2, mm(1.6));
    let t = b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(10.0, 10.0),
        mm(1.5),
        "OB 8",
    );
    {
        let tx = b.text_mut(t).expect("just added");
        tx.font = tr_model::Font::TrueType {
            name: "DejaVu Sans".into(),
            bold: false,
            italic: false,
        };
        tx.inverted = Some((mm(0.2), mm(0.2)));
    }
    let board = b.build();
    let set = tr_out::fabrication_set(&board, &tr_out::gerber::GerberOptions::default());
    let silk = set
        .iter()
        .find(|o| String::from_utf8_lossy(&o.bytes).contains("%TF.FileFunction,Legend,Top*%"))
        .unwrap();
    if !silk
        .skipped
        .iter()
        .any(|(k, _)| *k == tr_out::image::TEXT_TRUETYPE_OUTLINED)
    {
        eprintln!("DejaVu Sans not installed – skipped");
        return;
    }
    let f = features(&board, "top_overlay");
    let s: Vec<&str> = f.lines().filter(|l| l.starts_with("S ")).collect();
    assert_eq!(s, vec!["S P 0"], "one positive surface:\n{f}");
    let ob = |end: &str| {
        f.lines()
            .filter(|l| l.starts_with("OB") && l.ends_with(end))
            .count()
    };
    // box + counters (O 1, B 2, 8 2) as islands; glyph outlines (O, B, 8) as holes
    assert_eq!(ob(" H"), 3, "glyph outlines as holes:\n{f}");
    assert_eq!(ob(" I"), 6, "box + 5 counters as islands:\n{f}");
}

/// R20261107T0608: a net-less region whose outline touches itself at one vertex (a figure eight – traced logo pixels)
/// is repaired into two regions for the Gerber image, but RefEDA's ODB++ export writes it as ONE surface with two
/// islands (a reference board top overlay: a 26-vertex region of the board logo). A valid region stays one surface.
#[test]
fn self_touching_region_is_one_surface() {
    use tr_model::{Contour, RegionKind, Shape};
    let mut b = Board::builder(2, mm(1.6));
    // two 1 mm squares joined only at the corner (11, 11)
    let eight = Contour::from_points([
        Point::mm(10.0, 10.0),
        Point::mm(11.0, 10.0),
        Point::mm(11.0, 11.0),
        Point::mm(12.0, 11.0),
        Point::mm(12.0, 12.0),
        Point::mm(11.0, 12.0),
        Point::mm(11.0, 11.0),
        Point::mm(10.0, 11.0),
    ]);
    b.add_region(
        Layer::Overlay(Side::Top),
        Shape::new(eight),
        RegionKind::Copper,
        None,
    );
    let square = Contour::from_points([
        Point::mm(20.0, 10.0),
        Point::mm(21.0, 10.0),
        Point::mm(21.0, 11.0),
        Point::mm(20.0, 11.0),
    ]);
    b.add_region(
        Layer::Overlay(Side::Top),
        Shape::new(square),
        RegionKind::Copper,
        None,
    );
    let board = b.build();
    let f = features(&board, "top_overlay");
    let surfaces = f.lines().filter(|l| l.starts_with("S ")).count();
    let islands = f
        .lines()
        .filter(|l| l.starts_with("OB") && l.ends_with(" I"))
        .count();
    assert_eq!(
        surfaces, 2,
        "figure eight = one surface, square = one:\n{f}"
    );
    assert_eq!(
        islands, 3,
        "2 islands of the figure eight + the square:\n{f}"
    );
    // the Gerber image keeps the two repaired regions of the figure eight
    let set = tr_out::fabrication_set(&board, &tr_out::gerber::GerberOptions::default());
    let silk = set
        .iter()
        .map(|o| String::from_utf8_lossy(&o.bytes).to_string())
        .find(|s| s.contains("%TF.FileFunction,Legend,Top*%"))
        .unwrap();
    assert_eq!(silk.matches("G36*").count(), 3, "Gerber regions:\n{silk}");
}

/// R20261107T0608: a multi-line TrueType text is one surface per LINE in RefEDA's ODB++ export (a reference board
/// bottom overlay: one 4-line text = 4 surfaces, ours 1 before). Skipped without the font.
#[test]
fn multiline_truetype_text_is_one_surface_per_line() {
    let mut b = Board::builder(2, mm(1.6));
    let t = b.add_text(
        Layer::Overlay(Side::Top),
        Point::mm(10.0, 20.0),
        mm(1.5),
        "AB 12\nCD\nEF 3",
    );
    b.text_mut(t).expect("just added").font = tr_model::Font::TrueType {
        name: "DejaVu Sans".into(),
        bold: false,
        italic: false,
    };
    let board = b.build();
    let set = tr_out::fabrication_set(&board, &tr_out::gerber::GerberOptions::default());
    let silk = set
        .iter()
        .find(|o| String::from_utf8_lossy(&o.bytes).contains("%TF.FileFunction,Legend,Top*%"))
        .unwrap();
    if !silk
        .skipped
        .iter()
        .any(|(k, _)| *k == tr_out::image::TEXT_TRUETYPE_OUTLINED)
    {
        eprintln!("DejaVu Sans not installed – skipped");
        return;
    }
    let f = features(&board, "top_overlay");
    let surfaces = f.lines().filter(|l| l.starts_with("S ")).count();
    assert_eq!(surfaces, 3, "one surface per text line:\n{f}");
}
