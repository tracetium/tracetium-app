//! The linear dimension the reader of PcbDoc files draws today, next to the one of this crate. The reader is not
//! changed: these tests hold what is equal and each difference, so that connecting the crate changes nothing unseen.

use tr_dim::{ArrowPosition, Drawing, Line, Linear, Reference, Style, TextBox, TextPosition};
use tr_io_refeda::pcbdoc::{dimension_length_text, edit_dimension, new_linear_dimension};
use tr_model::units::{mil, to_mil, Coord, Point};
use tr_model::{BoardBuilder, DimLine, Dimension, Layer};

/// Width of the text box: with the 10 mil gap the text and its gaps take 170.
const TEXT_WIDTH: f64 = 150.0;

fn measure(_: &str) -> TextBox {
    TextBox {
        width: mil(TEXT_WIDTH),
        height: mil(40.0),
    }
}

/// The settings of a dimension placed in the editor.
fn editor_style(position: TextPosition) -> Style {
    let mut s = crate::style(position);
    s.text_stroke = 0;
    s.arrow_size = mil(47.2441);
    s.arrow_length = mil(100.0);
    s.arrow_line_width = mil(10.0);
    s.extension_line_width = mil(10.0);
    s.extension_offset = mil(10.0);
    s.extension_pick_gap = mil(10.0);
    s
}

/// The same dimension from both: `word` is the stored text position; the stored text place is the one computed here.
fn both(
    ends: [Point; 2],
    at: Point,
    angle: f64,
    word: &str,
    changes: &[(&str, &str)],
) -> (Dimension, Drawing) {
    let board = BoardBuilder::new(2, mil(62.0)).build();
    let layer = Layer::Mechanical(1);
    let (d, rec) = new_linear_dimension(&board, layer, ends[0], ends[1], at, angle)
        .expect("a dimension of some length");
    let mut b = BoardBuilder::from_board(board);
    b.add_dimension(d, rec);
    let board = b.build();

    let mut style = editor_style(TextPosition::from_word(word).expect("a known word"));
    for (key, value) in changes {
        match (*key, *value) {
            ("ARROWPOSITION", "Outside") => style.arrow_position = ArrowPosition::Outside,
            ("ARROWLINEWIDTH", "4mil") => style.arrow_line_width = mil(4.0),
            other => panic!("not handled: {other:?}"),
        }
    }
    let mut dim = Linear {
        references: ends.map(Reference::free),
        at,
        angle,
        stored_text: None,
        style,
    };
    let new = if word == "Manual" {
        dim.stored_text = Some(tr_dim::StoredText {
            corner: at,
            angle: 0.0,
        });
        dim.draw(&measure)
    } else {
        dim.draw(&measure)
    }
    .expect("a valid dimension");
    let corner = new.texts[0].corner;
    let mut all = vec![
        ("TEXTPOSITION".to_string(), word.to_string()),
        ("TEXT1X".to_string(), dimension_length_text(corner.x)),
        ("TEXT1Y".to_string(), dimension_length_text(corner.y)),
    ];
    all.extend(changes.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let (present, _) = edit_dimension(&board, 0, &all).expect("an edited dimension");
    (present, new)
}

/// Every stroke with its lower end first, sorted, in units of a hundredth of a mil.
fn sorted(lines: impl Iterator<Item = (Point, Point, Coord)>) -> Vec<[i64; 5]> {
    let c = |v: Coord| (to_mil(v) * 100.0).round() as i64;
    let mut v: Vec<[i64; 5]> = lines
        .map(|(a, b, w)| {
            let (a, b) = if (a.x, a.y) <= (b.x, b.y) {
                (a, b)
            } else {
                (b, a)
            };
            [c(a.x), c(a.y), c(b.x), c(b.y), c(w)]
        })
        .collect();
    v.sort_unstable();
    v
}

fn present_strokes(d: &Dimension) -> Vec<[i64; 5]> {
    sorted(d.lines.iter().map(|l: &DimLine| (l.start, l.end, l.width)))
}

fn new_strokes(d: &Drawing) -> Vec<[i64; 5]> {
    sorted(d.strokes().map(|l: Line| (l.start, l.end, l.width)))
}

fn flat(len: f64, word: &str, changes: &[(&str, &str)]) -> (Dimension, Drawing) {
    let ends = [Point::mil(0.0, 0.0), Point::mil(len, 0.0)];
    both(ends, Point::mil(0.0, 300.0), 0.0, word, changes)
}

#[test]
fn an_auto_dimension_with_room_and_a_manual_one_have_the_same_strokes() {
    for word in ["Auto", "Manual"] {
        for (end, at, angle) in [
            ((1000.0, 0.0), (0.0, 300.0), 0.0),
            ((1000.0, 200.0), (0.0, -300.0), 180.0),
            ((0.0, 1000.0), (300.0, 0.0), 90.0),
            ((0.0, 1000.0), (-300.0, 0.0), 270.0),
            ((800.0, 600.0), (-300.0, 400.0), 0.75f64.atan().to_degrees()),
        ] {
            let ends = [Point::ORIGIN, Point::mil(end.0, end.1)];
            let (present, new) = both(ends, Point::mil(at.0, at.1), angle, word, &[]);
            assert_eq!(
                present_strokes(&present),
                new_strokes(&new),
                "{word} at {angle}"
            );
        }
    }
}

#[test]
fn an_auto_dimension_far_too_short_has_the_same_strokes() {
    let (present, new) = flat(100.0, "Auto", &[]);
    assert_eq!(present_strokes(&present), new_strokes(&new));
}

/// The present rule keeps an Auto text on the line until its gaps touch the ends; the measured one needs 80 mil more.
#[test]
fn difference_an_auto_dimension_with_little_room() {
    let (present, new) = flat(200.0, "Auto", &[]);
    assert_ne!(present_strokes(&present), new_strokes(&new));
    assert_eq!(new.heads[0].wings[0].x, mil(-47.2441));
}

/// The present rule breaks the line for every word but Manual; measured, a text beside the line leaves it whole.
#[test]
fn difference_a_text_beside_the_line() {
    for word in ["Top", "Bottom", "Right", "Left"] {
        let (present, new) = flat(1000.0, word, &[]);
        assert_ne!(present_strokes(&present), new_strokes(&new), "{word}");
    }
}

/// The present rule does not read `ARROWPOSITION`.
#[test]
fn difference_outside_arrows() {
    let (present, new) = flat(1000.0, "Auto", &[("ARROWPOSITION", "Outside")]);
    let (inside, _) = flat(1000.0, "Auto", &[]);
    assert_eq!(present_strokes(&present), present_strokes(&inside));
    assert_ne!(present_strokes(&present), new_strokes(&new));
}

/// The present rule draws the dimension line `LINEWIDTH` wide; measured, that value has no effect on this kind.
#[test]
fn difference_the_width_of_the_dimension_line() {
    let (present, new) = flat(1000.0, "Auto", &[("ARROWLINEWIDTH", "4mil")]);
    assert_eq!(present.lines.last().map(|l| l.width), Some(mil(10.0)));
    assert_eq!(new.lines.last().map(|l| l.width), Some(mil(4.0)));
}
