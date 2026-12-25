//! Values as words and the box of the stroke font.

use tr_dim::{stroke_box, TextPosition, Unit, ValueFormat};
use tr_model::units::{mil, mm};

#[test]
fn a_length_is_rounded_half_up_in_the_unit_of_the_record() {
    let f = |unit, precision| ValueFormat {
        prefix: "~".into(),
        suffix: "u".into(),
        unit,
        precision,
        no_value: false,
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
fn a_length_rounds_in_two_steps() {
    let f = |v: f64, precision| {
        let format = ValueFormat {
            precision,
            ..Default::default()
        };
        format.length(v * mm(1.0) as f64)
    };
    assert_eq!(f(2.004_999_6, 2), "2.01");
    assert_eq!(f(3.25, 4), "3.2500");
    assert_eq!(f(0.125, 3), "0.125");
    assert_eq!(f(12.0, 0), "12");
}

#[test]
fn an_exact_angle_survives_cutting() {
    let f = ValueFormat::default();
    assert_eq!(f.angle(90.0), "90");
    assert_eq!(f.angle(90.0 - 1e-12), "90");
    assert_eq!(f.angle(89.999), "89");
}

#[test]
fn stroke_texts_have_the_measured_boxes() {
    // measured at a height of 1000 with a stroke of 50, whose double is not part of the box here
    for (words, width) in [
        ("0", 666.451),
        ("00", 1666.128),
        ("000", 2665.805),
        ("0.0", 2499.192),
        ("0°", 1166.290),
        ("010", 2499.192),
        ("01", 1332.902),
        ("0r0", 2665.805),
        ("0r", 1499.515),
        ("0j", 1332.902),
        ("Fiducial", 6997.738),
    ] {
        let b = stroke_box(words, mil(1000.0)).expect(words);
        // the digit height has five places: 0.00003 of the text height
        assert!((b.width - mil(width)).abs() <= mil(0.03), "{words} {b:?}");
    }
    let height = |words| stroke_box(words, mil(60.0)).map(|b| b.height);
    assert_eq!(height("795"), Some(mil(59.9808)));
    assert_eq!(height("45°"), Some(mil(69.9776)));
    assert_eq!(height("String"), Some(mil(79.9744)));
    for words in ["", ".", "mm", "795 (mil)", "g 45°"] {
        assert_eq!(height(words), None, "{words}");
    }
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
