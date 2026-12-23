//! Fields of a symbol (reference, value, …) through the patch writer: the file stores a field's angle and its
//! `(justify …)` words in the SYMBOL's frame, the editor shows and edits them on the sheet. What is saved must read
//! back as the editor showed it (reader rule: `sch_read::field_view`, measured on the other program's drawings).

use tr_io_kicad::sch_read::read_sch_bytes;
use tr_io_kicad::sch_write::patch;
use tr_model::sch::SchKind;

/// A sheet with one three-pin symbol whose pins tell every placement apart (7.0 dialect), written for this test.
const TURN_SHEET: &str = r#"(kicad_sch (version 20230121) (generator eeschema)

  (uuid 30000000-0000-4000-8000-000000000001)

  (paper "A4")

  (lib_symbols
    (symbol "syn:T" (in_bom yes) (on_board yes)
      (property "Reference" "Q" (at 5.08 1.27 0)
        (effects (font (size 1.27 1.27)) (justify left))
      )
      (property "Value" "T" (at 5.08 -1.27 0)
        (effects (font (size 1.27 1.27)) (justify left))
      )
      (symbol "T_0_1"
        (polyline
          (pts (xy 0 -1.27) (xy 0 1.27) (xy 2.54 2.54))
          (stroke (width 0) (type default))
          (fill (type none))
        )
      )
      (symbol "T_1_1"
        (pin input line (at -2.54 0 0) (length 2.54)
          (name "B" (effects (font (size 1.27 1.27))))
          (number "1" (effects (font (size 1.27 1.27))))
        )
        (pin passive line (at 2.54 5.08 270) (length 2.54)
          (name "C" (effects (font (size 1.27 1.27))))
          (number "2" (effects (font (size 1.27 1.27))))
        )
        (pin passive line (at 2.54 -5.08 90) (length 2.54)
          (name "E" (effects (font (size 1.27 1.27))))
          (number "3" (effects (font (size 1.27 1.27))))
        )
      )
    )
  )

  (symbol (lib_id "syn:T") (at 101.6 76.2 0) (unit 1)
    (in_bom yes) (on_board yes) (dnp no)
    (uuid 30000000-0000-4000-8000-000000000101)
    (property "Reference" "Q1" (at 106.68 74.93 0)
      (effects (font (size 1.27 1.27)) (justify left))
    )
    (property "Value" "T" (at 106.68 77.47 0)
      (effects (font (size 1.27 1.27)))
    )
    (pin "1" (uuid 30000000-0000-4000-8000-0000000001a1))
    (pin "2" (uuid 30000000-0000-4000-8000-0000000001a2))
    (pin "3" (uuid 30000000-0000-4000-8000-0000000001a3))
    (instances
      (project "turn"
        (path "/30000000-0000-4000-8000-000000000001"
          (reference "Q1") (unit 1)
        )
      )
    )
  )

  (sheet_instances
    (path "/" (page "1"))
  )
)
"#;

/// Pins (number, place, direction) and fields (name, place, readable orientation, justification) of a sheet.
fn pins_and_fields(s: &tr_model::sch::Sheet) -> Vec<String> {
    let mut v: Vec<String> = s
        .live()
        .filter_map(|o| match o.kind {
            SchKind::Pin => Some(format!(
                "pin {:?} {:?} {},{} {}",
                o.name, o.text, o.location.x, o.location.y, o.orientation
            )),
            SchKind::Designator | SchKind::Parameter => {
                let (t, j) = if o.orientation >= 2 {
                    (o.orientation - 2, 8 - o.justification)
                } else {
                    (o.orientation, o.justification)
                };
                Some(format!(
                    "field {:?} {},{} {t} {j}",
                    o.name, o.location.x, o.location.y
                ))
            }
            _ => None,
        })
        .collect();
    v.sort();
    v
}

/// The editor's turn (Space) and mirrors (X, Y) on a symbol with its pins, body and fields.
fn turn_family(s: &mut tr_model::sch::Sheet, turns: u8, mirror: Option<bool>) {
    let (id, c) = {
        let o = s.of_kind(SchKind::Component).next().unwrap();
        (o.id, o.location)
    };
    for o in s
        .objects
        .iter_mut()
        .filter(|o| o.id == id || o.owner == Some(id))
    {
        tr_edit::rotate_object_quarters(o, c, turns);
        if let Some(horizontal) = mirror {
            tr_edit::mirror_object(o, c, horizontal);
        }
    }
}

#[test]
fn every_placement_reads_back_with_its_pins_and_its_fields_as_edited() {
    let f = read_sch_bytes("turn.kicad_sch", TURN_SHEET.as_bytes().to_vec()).unwrap();
    assert_eq!(f.doc.write(), TURN_SHEET);
    let mut seen = std::collections::BTreeSet::new();
    let mut side_words = 0;
    for turns in 0..4u8 {
        for mirror in [None, Some(true), Some(false)] {
            let mut s = f.sheet.clone();
            turn_family(&mut s, turns, mirror);
            let p = patch(&f, &s).unwrap_or_else(|e| panic!("{turns} {mirror:?}: {e:?}"));
            let again = read_sch_bytes("turn.kicad_sch", p.text.clone().into_bytes()).unwrap();
            assert_eq!(
                pins_and_fields(&again.sheet),
                pins_and_fields(&s),
                "{turns} {mirror:?}\n{}",
                p.text
            );
            assert_eq!(p.added + p.deleted, 0);
            // the editor keeps a field's side through a mirror; the file stores the side in the symbol's frame
            if p.text.contains("(property \"Reference\" \"Q1\"")
                && p.text.contains("(justify right)")
            {
                side_words += 1;
                assert!(mirror.is_some(), "{turns} {mirror:?}");
            }
            seen.insert(pins_and_fields(&s));
        }
    }
    // twelve edits, twelve different pictures; four of them need the other side word (X, turn + Y, half turn + X,
    // three quarters + Y)
    assert_eq!(seen.len(), 12);
    assert_eq!(side_words, 4);
}

#[test]
fn a_field_side_set_in_the_editor_is_the_word_in_the_file() {
    let f = read_sch_bytes("turn.kicad_sch", TURN_SHEET.as_bytes().to_vec()).unwrap();
    let lines = |a: &str, b: &str| a.lines().zip(b.lines()).filter(|(x, y)| x != y).count();
    let r = f
        .sheet
        .objects
        .iter()
        .position(|o| o.kind == SchKind::Designator)
        .unwrap();
    // read: `(justify left)` = middle-left
    assert_eq!(f.sheet.objects[r].justification, 3);
    // right: the word changes in place
    let mut s = f.sheet.clone();
    s.objects[r].justification = 5;
    let p = patch(&f, &s).unwrap();
    assert_eq!(lines(TURN_SHEET, &p.text), 1);
    assert!(p.text.contains(
        "(property \"Reference\" \"Q1\" (at 106.68 74.93 0)\n      (effects (font (size 1.27 1.27)) (justify right))"
    ));
    // centred: the list leaves
    s.objects[r].justification = 4;
    let p = patch(&f, &s).unwrap();
    assert!(p.text.contains(
        "(property \"Reference\" \"Q1\" (at 106.68 74.93 0)\n      (effects (font (size 1.27 1.27)))"
    ));
    // the centred Value field to top-left: the list arrives after (font …)
    let v = f
        .sheet
        .objects
        .iter()
        .position(|o| o.kind == SchKind::Parameter && o.name == "Comment")
        .unwrap();
    let mut s = f.sheet.clone();
    s.objects[v].justification = 6;
    let p = patch(&f, &s).unwrap();
    assert_eq!(lines(TURN_SHEET, &p.text), 1);
    assert!(p.text.contains(
        "(property \"Value\" \"T\" (at 106.68 77.47 0)\n      (effects (font (size 1.27 1.27)) (justify left top))"
    ));
    let again = read_sch_bytes("turn.kicad_sch", p.text.into_bytes()).unwrap();
    assert_eq!(pins_and_fields(&again.sheet), pins_and_fields(&s));
}
