//! Values as words and the box of the stroke font.

use tr_dim::{stroke_box, TextBox, TextPosition, Unit, ValueFormat};
use tr_model::units::{mil, mm};

#[test]
fn a_length_is_rounded_half_up_in_the_unit_of_the_record() {
    let f = |unit, precision| ValueFormat {
        prefix: "~".into(),
        suffix: "u".into(),
        unit,
        precision,
    };
    let len = mm(25.4) as f64;
    assert_eq!(f(Unit::Mils, 0).length(len), "~1000u");
    assert_eq!(f(Unit::Inches, 3).length(len), "~1.000u");
    assert_eq!(f(Unit::Millimeters, 2).length(len), "~25.40u");
    assert_eq!(f(Unit::Centimeters, 1).length(len), "~2.5u");
    assert_eq!(f(Unit::Meters, 4).length(len), "~0.0254u");
    // 1.005 is held a little below: it still rounds up
    assert_eq!(f(Unit::Millimeters, 2).length(mm(1.005) as f64), "~1.01u");
    assert_eq!(f(Unit::Millimeters, 99).length(len), "~25.40000u");
}

#[test]
fn an_exact_angle_survives_cutting() {
    let f = ValueFormat::default();
    assert_eq!(f.angle(90.0), "90");
    assert_eq!(f.angle(90.0 - 1e-12), "90");
    assert_eq!(f.angle(89.999), "89");
}

#[test]
fn stroke_digits_have_the_measured_widths() {
    // 795 in a height of 60: three digits of 0.99968 * 60 = 59.9808
    let b = |words| stroke_box(words, mil(60.0));
    assert_eq!(
        b("795"),
        Some(TextBox {
            width: mil(179.9424),
            height: mil(59.9808)
        })
    );
    // 5/6 for a 1, 2/3 for a 1 at the end, half for the point, a full one for the space
    let units = 5.0 / 6.0 + 0.5 + 1.0 + 1.0 + 2.0 / 3.0;
    assert_eq!(b("1. 01").map(|b| b.width), Some(mil(units * 59.9808)));
    assert_eq!(b("795mil"), None);
    assert_eq!(b(""), None);
}

#[test]
fn the_ten_stored_position_words_are_known() {
    for (word, position) in [
        ("Auto", TextPosition::Auto),
        ("Center", TextPosition::Center),
        ("Top", TextPosition::Top),
        ("Bottom", TextPosition::Bottom),
        ("Right", TextPosition::Right),
        ("Left", TextPosition::Left),
        ("InsideRight", TextPosition::InsideRight),
        ("InsideLeft", TextPosition::InsideLeft),
        ("UniDirectional", TextPosition::UniDirectional),
        ("Manual", TextPosition::Manual),
    ] {
        assert_eq!(TextPosition::from_word(word), Some(position));
    }
    assert_eq!(TextPosition::from_word("Middle"), None);
}
