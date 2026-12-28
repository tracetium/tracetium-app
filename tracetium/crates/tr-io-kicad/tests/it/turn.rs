//! Turned and mirrored symbols, power symbols and labels: read as the other program draws them, and saved by the
//! patch writer as that program stores them. The proof against its command-line tool (the whole content of every
//! sheet of the shipped projects a quarter turn / mirrored about one point: netlist equal to the original) is the
//! `spin` / `flip` mode of `tools/kicad/blackbox.sh`.

use std::path::Path;
use tr_edit::{mirror_object, rotate_object_quarters, translate};
use tr_io_kicad::project::read_design;
use tr_io_kicad::sch_read::{read_sch_bytes, SheetFile};
use tr_io_kicad::sch_write::patch;
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_model::Point;

fn fixture(folder: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(folder)
            .join("demo.kicad_sch"),
    )
    .unwrap()
    .replace("\r\n", "\n")
}

fn read(text: &str) -> SheetFile {
    read_sch_bytes("demo.kicad_sch", text.as_bytes().to_vec()).unwrap()
}

/// The symbol whose reference is `reference`, with everything it owns.
fn family(s: &Sheet, reference: &str) -> Vec<usize> {
    let top = s
        .live()
        .find(|o| o.kind == SchKind::Designator && o.text == reference)
        .and_then(|o| o.owner)
        .unwrap();
    let mut v = vec![top.0 as usize];
    v.extend(
        s.objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.owner == Some(top))
            .map(|(i, _)| i),
    );
    v
}

fn turn(s: &mut Sheet, reference: &str, quarters: u8) {
    let members = family(s, reference);
    let c = s.objects[members[0]].location;
    for i in members {
        rotate_object_quarters(&mut s.objects[i], c, quarters);
    }
}

fn mirror(s: &mut Sheet, reference: &str, horizontal: bool) {
    let members = family(s, reference);
    let c = s.objects[members[0]].location;
    for i in members {
        mirror_object(&mut s.objects[i], c, horizontal);
    }
}

fn differing(a: &str, b: &str) -> Vec<(String, String)> {
    assert_eq!(a.lines().count(), b.lines().count());
    a.lines()
        .zip(b.lines())
        .filter(|(x, y)| x != y)
        .map(|(x, y)| (x.trim().to_string(), y.trim().to_string()))
        .collect()
}

const R1_OLD: &str = r#"(symbol (lib_id "syn:R") (at 101.6 54.61 0) (unit 1)"#;
const R1_FIELD: &str = r#"(property "Reference" "R1" (at 104.14 53.339999999999996 0)"#;

#[test]
fn a_field_reads_as_the_other_program_draws_it() {
    // (symbol angle, field angle, mirror) → (direction of the text: 0 right / 1 up, anchored side: 0 left / 2 right);
    // the field says `(justify left)`, vertical centre. Rows of the measurement: the centre of the drawn text
    // against the anchor.
    let cases = [
        (0, 0, "", 0, 0),
        (0, 90, "", 1, 0),
        (90, 0, "", 1, 0),
        (90, 90, "", 0, 2),
        (180, 0, "", 0, 2),
        (270, 0, "", 1, 2),
        (270, 90, "", 0, 0),
        (0, 0, "(mirror y) ", 0, 2),
        (0, 0, "(mirror x) ", 0, 0),
        (0, 90, "(mirror x) ", 1, 2),
        (90, 90, "(mirror y) ", 0, 0),
    ];
    let text = fixture("demo7");
    assert!(text.contains(R1_OLD) && text.contains(R1_FIELD));
    for (symbol, field, mirror, direction, side) in cases {
        let t = text
            .replace(
                R1_OLD,
                &format!(r#"(symbol (lib_id "syn:R") (at 101.6 54.61 {symbol}) {mirror}(unit 1)"#),
            )
            .replace(
                R1_FIELD,
                &format!(r#"(property "Reference" "R1" (at 104.14 53.34 {field})"#),
            );
        let f = read(&t);
        let r1 = f
            .sheet
            .live()
            .find(|o| o.kind == SchKind::Designator && o.text == "R1")
            .unwrap();
        assert_eq!(
            (r1.orientation, r1.justification),
            (direction, 3 + side),
            "symbol {symbol} field {field} {mirror}"
        );
    }
}

#[test]
fn a_turned_symbol_is_its_angle_and_the_places_of_its_fields() {
    let text = fixture("demo7");
    let f = read(&text);
    let mut s = f.sheet.clone();
    turn(&mut s, "R1", 1);
    let p = patch(&f, &s).unwrap();
    let d = differing(&text, &p.text);
    assert_eq!(
        d[0],
        (
            R1_OLD.to_string(),
            r#"(symbol (lib_id "syn:R") (at 101.6 54.61 90) (unit 1)"#.to_string()
        )
    );
    // the fields went round the symbol's point; their own angle (relative to the symbol) stays
    assert!(d[1..].iter().all(|(a, b)| a.starts_with("(property")
        && b.starts_with("(property")
        && a.rsplit(' ').next() == b.rsplit(' ').next()));
    assert!(d.len() >= 3 && d.len() <= 5, "{d:?}");
    // what was written reads back as the turned symbol: pins included (the writer checks it, and so does this)
    let again = read(&p.text);
    let pins = |s: &Sheet| {
        let mut v: Vec<_> = family(s, "R1")
            .into_iter()
            .map(|i| &s.objects[i])
            .filter(|o| o.kind == SchKind::Pin)
            .map(|o| (o.text.clone(), o.location, o.orientation))
            .collect();
        v.sort();
        v
    };
    assert_eq!(pins(&again.sheet), pins(&s));
    assert_ne!(pins(&again.sheet), pins(&f.sheet));
}

#[test]
fn a_mirrored_symbol_gains_a_mirror_list_in_the_dialect_of_its_file_and_loses_it_again() {
    for (folder, wanted) in [
        ("demo7", r#"(at 101.6 54.61 0) (mirror y) (unit 1)"#),
        (
            "demo10",
            "\t\t(at 101.6 54.61 0)\n\t\t(mirror y)\n\t\t(unit 1)",
        ),
    ] {
        let text = fixture(folder);
        let f = read(&text);
        let mut s = f.sheet.clone();
        mirror(&mut s, "R1", true);
        let p = patch(&f, &s).unwrap();
        assert!(p.text.contains(wanted), "{folder}");
        assert_eq!(p.text.matches("(mirror").count(), 1, "{folder}");
        // mirrored again from the saved file: the list goes, the file is the original again but for the spelling
        // of the numbers that were written twice
        let f2 = read(&p.text);
        let mut s2 = f2.sheet.clone();
        mirror(&mut s2, "R1", true);
        let p2 = patch(&f2, &s2).unwrap();
        assert_eq!(p2.text.matches("(mirror").count(), 0, "{folder}");
        let f3 = read(&p2.text);
        let place = |f: &SheetFile| {
            let mut v: Vec<_> = f
                .sheet
                .live()
                .map(|o| (o.kind, o.location, o.text.clone()))
                .collect();
            v.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
            v
        };
        assert_eq!(place(&f3), place(&f), "{folder}");
    }
}

#[test]
fn turn_mirror_mirror_turn_changes_only_the_side_word_of_the_fields() {
    for folder in ["demo7", "demo10"] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(folder)
            .join("demo.kicad_sch");
        for sheet in read_design(&root).unwrap() {
            let f = sheet.file.as_ref().unwrap();
            let mut s = f.sheet.clone();
            let tops: Vec<SchId> = s
                .live()
                .filter(|o| {
                    o.owner.is_none() && matches!(o.kind, SchKind::Component | SchKind::PowerPort)
                })
                .map(|o| o.id)
                .collect();
            assert!(!tops.is_empty());
            for t in tops {
                let c = s.objects[t.0 as usize].location;
                let members: Vec<usize> = (0..s.objects.len())
                    .filter(|i| s.objects[*i].id == t || s.objects[*i].owner == Some(t))
                    .collect();
                for i in members {
                    let o = &mut s.objects[i];
                    rotate_object_quarters(o, c, 1);
                    mirror_object(o, c, true);
                    mirror_object(o, c, false);
                    rotate_object_quarters(o, c, 1);
                }
            }
            let p = patch(f, &s).unwrap();
            // The symbols are back where they were. Their fields are not: the editor turns a field with its symbol
            // and keeps its side through a mirror, so after these four steps every field stands on its old anchor
            // but hangs to the other side – the file says so with the other word of `(justify …)`, nothing else.
            let before = f.doc.write();
            assert_eq!(before.lines().count(), p.text.lines().count());
            let changed: Vec<(&str, &str)> = before
                .lines()
                .zip(p.text.lines())
                .filter(|(x, y)| x != y)
                .collect();
            assert!(!changed.is_empty(), "{folder}/{}", sheet.doc);
            for (x, y) in changed {
                assert!(x.contains("(justify left"), "{folder}/{}: {x}", sheet.doc);
                assert_eq!(
                    x.replace("(justify left", "(justify right"),
                    y,
                    "{folder}/{}",
                    sheet.doc
                );
            }
            // read again: pins as in the file, fields as the editor shows them
            let again =
                tr_io_kicad::sch_read::read_sch_bytes(&sheet.doc, p.text.into_bytes()).unwrap();
            let view = |sh: &tr_model::sch::Sheet, kinds: &[SchKind]| {
                let mut v: Vec<String> = sh
                    .live()
                    .filter(|o| kinds.contains(&o.kind) && o.owner.is_some())
                    .map(|o| {
                        let (turn, side) = if o.orientation % 4 >= 2 && o.kind != SchKind::Pin {
                            (o.orientation % 4 - 2, 8 - o.justification)
                        } else {
                            (o.orientation % 4, o.justification)
                        };
                        format!(
                            "{:?} {:?} {},{} {turn} {side}",
                            o.kind, o.text, o.location.x, o.location.y
                        )
                    })
                    .collect();
                v.sort();
                v
            };
            assert_eq!(
                view(&again.sheet, &[SchKind::Pin]),
                view(&f.sheet, &[SchKind::Pin])
            );
            let fields = [SchKind::Designator, SchKind::Parameter];
            assert_eq!(view(&again.sheet, &fields), view(&s, &fields));
        }
    }
}

#[test]
fn a_turned_label_takes_the_angle_and_the_side_word() {
    let text = fixture("demo7");
    let f = read(&text);
    let mut s = f.sheet.clone();
    let i = s
        .objects
        .iter()
        .position(|o| o.kind == SchKind::NetLabel && !o.deleted)
        .unwrap();
    let before = s.objects[i].orientation;
    let c = s.objects[i].location;
    rotate_object_quarters(&mut s.objects[i], c, 2);
    let p = patch(&f, &s).unwrap();
    let d = differing(&text, &p.text);
    assert_eq!(d.len(), 2, "{d:?}");
    assert!(d[0]
        .1
        .contains(&format!(" {})", (before as u32 + 2) % 4 * 90)));
    assert!(d[1].0.contains("(justify left") && d[1].1.contains("(justify right"));
    let again = read(&p.text);
    assert_eq!(again.sheet.objects[i].orientation, (before + 2) % 4);
}

#[test]
fn a_turned_power_symbol_keeps_its_pin_on_the_spot_and_reads_back_turned() {
    let text = fixture("demo7");
    let f = read(&text);
    let mut s = f.sheet.clone();
    let i = s
        .objects
        .iter()
        .position(|o| {
            o.kind == SchKind::PowerPort && o.props.get("KiCadKind") == Some("power_symbol")
        })
        .unwrap();
    // a ground symbol hangs below its connection point
    assert_eq!(s.objects[i].orientation, 3);
    let c = s.objects[i].location;
    rotate_object_quarters(&mut s.objects[i], c, 1);
    let p = patch(&f, &s).unwrap();
    assert!(p
        .text
        .contains(r#"(symbol (lib_id "syn:GND") (at 101.6 81.28 90) (unit 1)"#));
    let again = read(&p.text);
    assert_eq!(again.sheet.objects[i].location, c);
    assert_eq!(again.sheet.objects[i].orientation, 0);
}

/// A line of a symbol whose first point lies at the origin of the sheet: its location says nothing then, and the
/// symbol is still found as moved and turned.
#[test]
fn a_symbol_with_a_line_from_the_sheet_origin_is_moved_and_turned() {
    let shift = |s: &mut Sheet, members: &[usize], d: Point| {
        for i in members {
            translate(&mut s.objects[*i], d);
        }
    };
    let body = r#"(symbol "R_0_1""#;
    let text = fixture("demo7");
    assert!(text.contains(body));
    let line = "(polyline (pts (xy -1.27 0) (xy 1.27 0) (xy 1.27 1.27)) (stroke (width 0) (type default)) (fill (type none)))";
    let f = read(&text.replace(body, &format!("{body} {line}")));
    let line = (f.sheet.live())
        .find(|o| o.kind == SchKind::Polyline && o.owner.is_some())
        .unwrap();
    let top = line.owner.unwrap();
    let members: Vec<usize> = (0..f.sheet.objects.len())
        .filter(|i| *i == top.0 as usize || f.sheet.objects[*i].owner == Some(top))
        .collect();
    let at = line.id.0 as usize;
    let mut s = f.sheet.clone();
    shift(&mut s, &members, Point::default() - line.points[0]);
    let f = read(&patch(&f, &s).unwrap().text);
    assert_eq!(f.sheet.objects[at].points[0], Point::default());

    let mut s = f.sheet.clone();
    shift(&mut s, &members, Point::mil(1000.0, 1000.0));
    let centre = s.objects[top.0 as usize].location;
    for i in &members {
        rotate_object_quarters(&mut s.objects[*i], centre, 1);
    }
    let again = read(&patch(&f, &s).unwrap().text);
    assert_eq!(again.sheet.objects[at].points, s.objects[at].points);
}

/// A pinless symbol whose only graphic is a rectangle symmetric about the symbol's x axis, 1..3 mm right of its
/// origin: moved 4 mm left alone, it lies where a half turn or a mirror of the symbol would put it.
const SYMMETRIC: &str = r#"(kicad_sch (version 20230121) (generator eeschema)
 (uuid 10000000-0000-4000-8000-000000000001) (paper "A4")
 (lib_symbols (symbol "syn:Graphic" (in_bom yes) (on_board yes)
  (symbol "Graphic_0_1" (rectangle (start 1 -1) (end 3 1)
    (stroke (width 0.254) (type default)) (fill (type none))))))
 (symbol (lib_id "syn:Graphic") (at 100 100 0) (unit 1)
  (in_bom yes) (on_board yes)
  (uuid 10000000-0000-4000-8000-000000000002)
  (property "Reference" "G1" (at 100 95 0) (effects (font (size 1.27 1.27))))
  (property "Value" "Graphic" (at 100 96 0) (effects (font (size 1.27 1.27))))
  (property "MPN" "TEST" (at 100 97 0) (effects (font (size 1.27 1.27)) hide))
  (instances (project "demo" (path "/10000000-0000-4000-8000-000000000001" (reference "G1") (unit 1)))))
)
"#;

/// PR 35 review r1-1: a graphic moved alone onto the place some other turn of its symbol would give it is refused,
/// alone and next to a field rename – the symbol itself keeps its placement, so nothing would carry the move.
#[test]
fn a_graphic_moved_alone_onto_a_turned_place_is_refused_not_lost() {
    let f = read(SYMMETRIC);
    assert_eq!(patch(&f, &f.sheet).unwrap().text, SYMMETRIC);
    let k = f.sheet.of_kind(SchKind::Rectangle).next().unwrap().id.0 as usize;
    let mm4 = tr_model::units::Point::new(-4 * tr_model::units::UNITS_PER_MM, 0);
    let mut s = f.sheet.clone();
    s.objects[k].location = s.objects[k].location + mm4;
    s.objects[k].corner = s.objects[k].corner.map(|c| c + mm4);
    let why = patch(&f, &s).unwrap_err().join("; ");
    assert!(why.contains("moved alone"), "{why}");

    let m = s
        .of_kind(SchKind::Parameter)
        .find(|o| o.name == "MPN")
        .unwrap()
        .id
        .0 as usize;
    s.objects[m].name = "Part No".into();
    s.objects[m].props.set("Name", "Part No");
    let why = patch(&f, &s).unwrap_err().join("; ");
    assert!(why.contains("moved alone"), "{why}");

    // the rename alone still saves, and the whole symbol turned half round still saves as a half turn
    let mut s = f.sheet.clone();
    s.objects[m].name = "Part No".into();
    s.objects[m].props.set("Name", "Part No");
    let p = patch(&f, &s).unwrap();
    assert_eq!(
        p.text,
        SYMMETRIC.replace(r#"(property "MPN""#, r#"(property "Part No""#)
    );
    let mut s = f.sheet.clone();
    turn(&mut s, "G1", 2);
    let p = patch(&f, &s).unwrap();
    assert!(p.text.contains(r#"(at 100 100 180)"#), "{}", p.text);
    let again = read(&p.text);
    let boxed = |o: &tr_model::sch::SchObject| {
        let (p, q) = (o.location, o.corner.unwrap());
        (p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y))
    };
    let r = again.sheet.of_kind(SchKind::Rectangle).next().unwrap();
    assert_eq!(boxed(r), boxed(&s.objects[k]));
}
