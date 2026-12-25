//! Automatic places of 144 more strings read from boards the reference tool 26.10.1 saved (2026-12-25, Q-137): text
//! heights of 30 and 100 mil, both strings on the bottom side, and Arial, plain and inverted with a border of 20 mil.
//! `auto_text_more.csv` has the letters of the Arial strings as they were measured (from the position of the string to
//! the right, down and up), so that the places are held to the unit without the font being installed.
use super::auto_text_measured::{lopsided, place, string};
use std::collections::BTreeMap;
use tr_model::{mil, Font, Point, Rect, Text, TextRole};

const ROWS: &str = include_str!("auto_text_more.csv");

type Row = BTreeMap<&'static str, &'static str>;

fn rows() -> Vec<Row> {
    let mut lines = ROWS.lines();
    let head: Vec<&str> = lines.next().unwrap().split(',').collect();
    let row = |l: &'static str| head.iter().copied().zip(l.split(',')).collect();
    lines.map(row).collect()
}

fn number(r: &Row, key: &str) -> f64 {
    r[key].parse().unwrap()
}

/// The measured letters of an Arial string, found by its words.
fn measured_letters(t: &Text) -> Option<Rect> {
    let rows = rows();
    let of = |r: &&Row| r["font"] == "outline" && r["words"] == t.text;
    let r = rows.iter().find(of)?;
    let [w, low, high] = ["ink_width", "ink_low", "ink_high"].map(|k| mil(number(r, k)));
    Some(Rect::new(Point::new(0, low), Point::new(w, high)))
}

#[test]
fn more_heights_and_an_outline_font_stand_where_they_were_measured() {
    tr_model::auto_text::set_letters_of(measured_letters);
    let mut parts: BTreeMap<(&str, &str), Vec<Row>> = BTreeMap::new();
    for r in rows() {
        parts.entry((r["x"], r["y"])).or_default().push(r);
    }
    assert_eq!(parts.len(), 90);
    for strings in parts.values() {
        let first = &strings[0];
        let (mut b, c) = lopsided((number(first, "x"), number(first, "y")));
        let mut put = Vec::new();
        for r in strings {
            let role = match r["role"] {
                "D" => TextRole::Designator,
                _ => TextRole::Comment,
            };
            let t = string(&mut b, c, role, r["words"], number(r, "place") as i64);
            put.push((t, r));
        }
        if first["side"] == "B" {
            let axis = b.board().component(c).unwrap().position.x;
            b.flip_component(c, axis);
        }
        for (t, r) in &put {
            let x = b.text_mut(*t).unwrap();
            (x.rotation, x.height) = (number(r, "angle"), mil(number(r, "height")));
            let border = mil(number(r, "border"));
            x.inverted = (border > 0).then_some((border, border));
            if r["font"] == "outline" {
                x.font = Font::TrueType {
                    name: "Arial".into(),
                    bold: false,
                    italic: false,
                };
            }
        }
        place(&mut b, c);
        for (t, r) in put {
            let t = b.board().texts().get(t).unwrap();
            let at = Point::mil(number(r, "at_x"), number(r, "at_y"));
            assert_eq!(t.position, at, "{r:?}");
            assert_eq!(t.rotation, number(r, "angle"), "{r:?}");
        }
    }
}
