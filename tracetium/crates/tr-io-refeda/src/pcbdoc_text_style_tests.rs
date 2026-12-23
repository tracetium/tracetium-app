//! Unit tests of the text style of `pcbdoc` (moved out of pcbdoc.rs for its G23 size ceiling, Q-121).
use super::*;

fn geom() -> Vec<u8> {
    vec![0u8; 252]
}

#[test]
fn stroke_by_default() {
    let (f, inv) = text_style(&geom());
    assert_eq!(f, Font::Stroke);
    assert_eq!(inv, None);
}

#[test]
fn truetype_name_bold_italic_and_inverted_border() {
    let mut g = geom();
    g[43] = 1;
    g[44] = 1;
    g[45] = 1;
    for (k, u) in "Consolas".encode_utf16().enumerate() {
        g[46 + 2 * k..48 + 2 * k].copy_from_slice(&u.to_le_bytes());
    }
    // stack garbage after the NUL terminator must not leak into the name
    g[64] = 0xff;
    g[110] = 1;
    g[111..115].copy_from_slice(&39370i32.to_le_bytes()); // 0.1 mm in RefEDA units
    let (f, inv) = text_style(&g);
    assert_eq!(
        f,
        Font::TrueType {
            name: "Consolas".into(),
            bold: true,
            italic: true
        }
    );
    let b = from_refeda(39370);
    assert_eq!(inv, Some((b, b)));
}

#[test]
fn wide_strings_with_empty_entry_without_payload() {
    let mut d = Vec::new();
    for (ix, s) in [(0u32, "A\u{3a9}"), (1, ""), (2, "x")] {
        d.extend_from_slice(&ix.to_le_bytes());
        if s.is_empty() {
            d.extend_from_slice(&2u32.to_le_bytes());
            continue;
        }
        let mut u: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        u.extend_from_slice(&[0, 0]);
        d.extend_from_slice(&(u.len() as u32).to_le_bytes());
        d.extend_from_slice(&u);
    }
    let w = wide_strings(&d);
    assert_eq!(w.len(), 3);
    assert_eq!(w[&0], "A\u{3a9}");
    assert_eq!(w[&1], "");
    assert_eq!(w[&2], "x");
}

#[test]
fn q131_free_linear_turns_with_its_handle() {
    let mil = tr_model::units::mil;
    let h = LinearHandles {
        refs: [Point::new(0, 0), Point::new(mil(1000.0), 0)],
        line: Point::new(mil(500.0), mil(200.0)),
        angle: 0.0,
        attached: [false, false],
        text: None,
    };
    // reference 2 dragged straight up-right: 45°, the line still 200 mil off the fixed reference
    let (a, l) = turned_free_linear(&h, 1, Point::new(mil(1000.0), mil(1000.0))).unwrap();
    assert!((a - 45.0).abs() < 1e-9, "{a}");
    let off = (l.x as f64) * -(45f64.to_radians().sin()) + (l.y as f64) * 45f64.to_radians().cos();
    assert!((off - mil(200.0) as f64).abs() < 2.0, "{off}");
    // dragged behind the fixed point: turned by 180° so the dimension does not flip over (still near 0°)
    let (a, _) = turned_free_linear(&h, 1, Point::new(mil(-1000.0), mil(10.0))).unwrap();
    assert!(!(1.0..=359.0).contains(&a), "{a}");
    // reference 1 dragged: measured from reference 2
    let (a, _) = turned_free_linear(&h, 0, Point::new(0, mil(-1000.0))).unwrap();
    assert!((a - 45.0).abs() < 1e-9, "{a}");
    // onto the other point: no direction
    assert!(turned_free_linear(&h, 1, Point::new(0, 0)).is_none());
}

#[test]
fn q131_text_center_of_a_dimension_text() {
    let t = tr_model::DimText {
        text: "10.00mm".into(),
        position: Point::new(0, 0),
        height: 1_000_000,
        stroke_width: 0,
        rotation: 90.0,
        font: Font::Stroke,
    };
    let c = dim_text_center(&t);
    // turned 90°: half the width up (+y), half the box to the left (-x)
    let w = NEW_DIM_CHAR_WIDTH * 7.0 * 1e6;
    assert!((c.y as f64 - w / 2.0).abs() < 2.0, "{c:?}");
    assert!((c.x as f64 + DIM_TEXT_BOX * 1e6 / 2.0).abs() < 2.0, "{c:?}");
}
