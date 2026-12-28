//! Values a damaged record can hold: an error or a drawing, never a panic.

use crate::*;
use tr_dim::{
    Angular, Center, Datum, DatumItem, DimError, Finding, Leader, Linear, Radial, RadialDiameter,
    Standard, StandardStyle, StoredText,
};
use tr_model::units::Coord;

const SIZES: [Coord; 6] = [0, 1, -1, 1_000_000_000_000_000, i64::MAX, i64::MIN];
const ANGLES: [f64; 6] = [0.0, 90.0, -1e5, f64::NAN, f64::INFINITY, 1e300];
const POSITIONS: [TextPosition; 10] = [
    TextPosition::Auto,
    TextPosition::Center,
    TextPosition::Top,
    TextPosition::Bottom,
    TextPosition::Right,
    TextPosition::Left,
    TextPosition::InsideRight,
    TextPosition::InsideLeft,
    TextPosition::UniDirectional,
    TextPosition::Manual,
];

#[test]
fn extreme_values_in_every_kind_never_panic() {
    let huge = |_: &str| TextBox {
        width: i64::MAX,
        height: i64::MIN,
    };
    let zero = Point::ORIGIN;
    let mut drawn = 0;
    for size in SIZES {
        for angle in ANGLES {
            for position in POSITIONS {
                let far = Point::new(size, size.wrapping_neg());
                let mut style = outside(position);
                style.text_height = size;
                style.arrow_length = size;
                style.format.precision = u32::MAX;
                let r = Reference {
                    point: far,
                    edge: Some(size),
                };
                let stored_text = Some(StoredText { corner: far, angle });
                let radial = Radial {
                    center: zero,
                    radius: size,
                    knee: far,
                    text_at: zero,
                    angle_step: angle,
                    stored_text,
                    style: style.clone(),
                };
                let results = [
                    Linear {
                        references: [Reference::free(zero), r],
                        at: far,
                        angle,
                        stored_text,
                        style: style.clone(),
                    }
                    .draw(&huge),
                    radial.draw(&huge),
                    RadialDiameter(radial).draw(&huge),
                    Leader {
                        points: vec![zero, far],
                        attached: true,
                        words: String::new(),
                        stored_text: None,
                        shape: Some(tr_dim::LeaderShape::Square),
                        shape_size: size,
                        dot: Some(size),
                        style: style.clone(),
                    }
                    .draw(&huge),
                    Datum {
                        items: vec![DatumItem {
                            reference: r,
                            stored_text,
                        }],
                        row: zero,
                        angle,
                        style: style.clone(),
                    }
                    .draw(&huge),
                    Center {
                        center: far,
                        size,
                        angle,
                        line_width: size,
                    }
                    .draw(),
                    Standard {
                        start: zero,
                        end: far,
                        tick: size,
                        line_width: size,
                        text_height: size,
                        text_stroke: size,
                        style: StandardStyle::None,
                    }
                    .draw(&huge),
                    Angular {
                        references: [
                            Reference::free(zero),
                            r,
                            Reference::free(Point::new(1, 5)),
                            Reference {
                                point: Point::new(3, size),
                                edge: Some(size),
                            },
                        ],
                        radius: size,
                        sector: 2,
                        stored_text,
                        style,
                    }
                    .draw(&huge),
                ];
                drawn += results.iter().filter(|r| r.is_ok()).count();
                if size < 0 {
                    assert!(results.iter().all(|r| *r == Err(DimError::OutOfRange)));
                }
            }
        }
    }
    assert!(drawn > 0);
}

#[test]
fn a_value_that_cannot_be_used_is_reported() {
    let mut d = Linear {
        references: [free(0.0, 0.0), free(500.0, 0.0)],
        at: Point::mil(0.0, 200.0),
        angle: f64::NAN,
        stored_text: None,
        style: style(TextPosition::Center),
    };
    assert_eq!(d.draw(&hundred_by_thirty), Err(DimError::OutOfRange));
    assert!(!DimError::OutOfRange.to_string().is_empty());
    d.angle = 0.0;
    d.stored_text = Some(StoredText {
        corner: Point::ORIGIN,
        angle: f64::NAN,
    });
    assert_eq!(d.draw(&hundred_by_thirty), Err(DimError::OutOfRange));
    d.stored_text = None;
    d.style.format.precision = 9;
    d.style.format.prefix = "~".into();
    let g = d.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_eq!(g.findings, [Finding::PrefixText, Finding::Precision]);
}
