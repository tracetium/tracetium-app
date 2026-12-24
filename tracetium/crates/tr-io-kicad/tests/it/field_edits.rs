//! Renamed, deleted and new fields of a symbol through the patch writer, and the rule that no edit is lost without
//! a word: a change is in the saved text, or the save is refused, or a note says what a KiCad sheet cannot hold.

use std::path::Path;
use tr_edit::SheetEditor;
use tr_io_kicad::sch_read::{read_sch_bytes, SheetFile};
use tr_io_kicad::sch_write::{patch, Patched};
use tr_model::sch::{PinElectrical, SchId, SchKind, SchObject, Sheet};
use tr_model::units::Point;

const FOLDERS: [&str; 4] = ["demo7", "demo10", "inst7", "inst10"];

fn fixture(folder: &str, name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(folder)
        .join(name);
    std::fs::read_to_string(p).unwrap().replace("\r\n", "\n")
}

fn read(text: &str) -> SheetFile {
    read_sch_bytes("demo.kicad_sch", text.as_bytes().to_vec()).unwrap()
}

fn part(s: &Sheet, reference: &str) -> SchId {
    s.of_kind(SchKind::Designator)
        .find(|d| d.text == reference)
        .and_then(|d| d.owner)
        .unwrap()
}

fn field(s: &Sheet, owner: SchId, name: &str) -> SchId {
    s.children(owner)
        .find(|c| c.kind == SchKind::Parameter && c.name == name)
        .unwrap_or_else(|| panic!("no field {name}"))
        .id
}

/// Name, value, visibility and place of the fields of a symbol, in file order.
fn fields(s: &Sheet, reference: &str) -> Vec<(String, String, bool, Point)> {
    s.children(part(s, reference))
        .filter(|c| c.kind == SchKind::Parameter)
        .map(|c| (c.name.clone(), c.text.clone(), c.hidden, c.location))
        .collect()
}

/// What Properties › Parameters › Add makes: a parameter at the symbol's own place.
fn new_field(s: &mut Sheet, owner: SchId, name: &str, value: &str, hidden: bool) -> SchId {
    let id = SchId(s.objects.len() as u32);
    let mut o = SchObject::new(id, SchKind::Parameter);
    o.owner = Some(owner);
    o.location = s.get(owner).unwrap().location;
    o.name = name.into();
    o.text = value.into();
    o.hidden = hidden;
    s.objects.push(o);
    id
}

fn with_field(text: &str, reference: &str, name: &str, value: &str, hidden: bool) -> Patched {
    let f = read(text);
    let mut s = f.sheet.clone();
    let p = part(&s, reference);
    new_field(&mut s, p, name, value, hidden);
    patch(&f, &s).unwrap()
}

fn changed_lines(a: &str, b: &str) -> Vec<(String, String)> {
    assert_eq!(a.lines().count(), b.lines().count());
    a.lines()
        .zip(b.lines())
        .filter(|(x, y)| x != y)
        .map(|(x, y)| (x.trim().to_string(), y.trim().to_string()))
        .collect()
}

/// With `TR_KICAD_DUMP=<dir>` a saved root sheet goes to `<dir>/<folder>_<case>/` beside its child sheet – the
/// files the other program's command-line tool was run on (results in `fixtures/SOURCE.md`).
fn dump(folder: &str, case: &str, root: &str) {
    let Ok(dir) = std::env::var("TR_KICAD_DUMP") else {
        return;
    };
    let out = Path::new(&dir).join(format!("{folder}_{case}"));
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        out.join("load.kicad_sch"),
        fixture(folder, "load.kicad_sch"),
    )
    .unwrap();
    std::fs::write(out.join("demo.kicad_sch"), root).unwrap();
}

#[test]
fn a_renamed_field_is_one_changed_line_of_the_file() {
    for folder in FOLDERS {
        let start = with_field(
            &fixture(folder, "demo.kicad_sch"),
            "R1",
            "MPN",
            "RC-10k",
            true,
        )
        .text;
        let f = read(&start);
        let id = field(&f.sheet, part(&f.sheet, "R1"), "MPN");
        // the reported sequence: only the name is edited, as Properties › Parameters does it
        let mut ed = SheetEditor::new(f.sheet.clone());
        ed.modify(id, "Rename Parameter", |x| {
            x.name = "Part \"No\"".into();
            x.props.set("Name", "Part \"No\"");
        });
        let p = patch(&f, &ed.sheet).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0), "{folder}");
        let lines = changed_lines(&start, &p.text);
        assert_eq!(lines.len(), 1, "{folder}: {lines:?}");
        assert!(lines[0].0.starts_with(r#"(property "MPN" "RC-10k""#));
        assert!(lines[0]
            .1
            .starts_with(r#"(property "Part \"No\"" "RC-10k""#));
        assert_eq!(fields(&read(&p.text).sheet, "R1"), fields(&ed.sheet, "R1"));
        dump(folder, "field_renamed", &p.text);
        // name and value in one save
        ed.modify(id, "Change", |x| x.text = "RC-22k".into());
        let p = patch(&f, &ed.sheet).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0), "{folder}");
        assert!(p.text.contains(r#"(property "Part \"No\"" "RC-22k""#));
    }
}

#[test]
fn a_new_field_is_written_behind_the_others_and_its_deletion_gives_the_old_file_back() {
    for folder in FOLDERS {
        let start = fixture(folder, "demo.kicad_sch");
        for hidden in [true, false] {
            let p = with_field(&start, "R1", "MPN", "RC-10k", hidden);
            assert_eq!((p.changed, p.added, p.deleted), (0, 1, 0), "{folder}");
            let f = read(&p.text);
            let (before, now) = (fields(&read(&start).sheet, "R1"), fields(&f.sheet, "R1"));
            assert_eq!(now[..before.len()], before[..]);
            let place = f.sheet.get(part(&f.sheet, "R1")).unwrap().location;
            assert_eq!(
                now[before.len()..],
                [("MPN".into(), "RC-10k".into(), hidden, place)]
            );
            if hidden {
                dump(folder, "field_added", &p.text);
            }
            let mut s = f.sheet.clone();
            let id = field(&s, part(&s, "R1"), "MPN");
            s.objects[id.0 as usize].deleted = true;
            let p = patch(&f, &s).unwrap();
            assert_eq!((p.changed, p.added, p.deleted), (0, 0, 1), "{folder}");
            assert_eq!(p.text, start, "{folder}");
        }
    }
}

/// Deleting a field while its symbol is mirrored: the `(mirror …)` list that comes in must not shift what is taken
/// out; a field added in the same save hangs in the frame of the mirrored symbol.
#[test]
fn fields_go_and_come_while_their_symbol_is_mirrored() {
    for folder in ["demo7", "demo10"] {
        let start = with_field(
            &fixture(folder, "demo.kicad_sch"),
            "R3",
            "OLD",
            "gone",
            true,
        )
        .text;
        let start = with_field(&start, "R3", "KEPT", "stays", true).text;
        let f = read(&start);
        let mut s = f.sheet.clone();
        let p = part(&s, "R3");
        let at = s.get(p).unwrap().location;
        for o in s
            .objects
            .iter_mut()
            .filter(|o| o.id == p || o.owner == Some(p))
        {
            tr_edit::mirror_object(o, at, true);
        }
        let old = field(&s, p, "OLD");
        s.objects[old.0 as usize].deleted = true;
        let id = new_field(&mut s, p, "NEW", "came", false);
        s.objects[id.0 as usize].location = at + Point::new(500_000, 0);
        let saved = patch(&f, &s).unwrap_or_else(|e| panic!("{folder}: {e:?}"));
        assert_eq!((saved.added, saved.deleted), (1, 1), "{folder}");
        assert_eq!(fields(&read(&saved.text).sheet, "R3"), fields(&s, "R3"));
        assert!(!saved.text.contains("\"OLD\""));
    }
}

fn refusal(f: &SheetFile, s: &Sheet) -> String {
    patch(f, s).unwrap_err().join(" | ")
}

#[test]
fn names_a_symbol_cannot_take_are_refused() {
    let start = with_field(&fixture("demo10", "demo.kicad_sch"), "R1", "MPN", "a", true).text;
    let start = with_field(&start, "R1", "Maker", "b", true).text;
    let f = read(&start);
    let r1 = part(&f.sheet, "R1");
    for (name, why) in [
        ("", "needs a name"),
        (" MPN", "space"),
        ("M\nPN", "line break"),
        ("maker", "another field"),
        ("Reference", "every symbol has"),
        ("value", "every symbol has"),
        ("Comment", "every symbol has"),
        ("ki_keywords", "program itself"),
    ] {
        let mut s = f.sheet.clone();
        let id = field(&s, r1, "MPN");
        s.objects[id.0 as usize].name = name.into();
        assert!(refusal(&f, &s).contains(why), "rename to {name:?}");
        let mut s = f.sheet.clone();
        new_field(&mut s, r1, name, "x", true);
        assert!(refusal(&f, &s).contains(why), "new {name:?}");
    }
    // two fields that change their names with each other are fine
    let mut s = f.sheet.clone();
    let (a, b) = (field(&s, r1, "MPN"), field(&s, r1, "Maker"));
    s.objects[a.0 as usize].name = "Maker".into();
    s.objects[b.0 as usize].name = "MPN".into();
    assert_eq!(patch(&f, &s).unwrap().changed, 2);
}

#[test]
fn the_fields_every_symbol_has_keep_their_name_and_stay() {
    for (folder, names) in [
        ("demo7", &["Comment", "Footprint", "Datasheet"][..]),
        (
            "demo10",
            &["Comment", "Footprint", "Datasheet", "Description"][..],
        ),
    ] {
        let f = read(&fixture(folder, "demo.kicad_sch"));
        let r1 = part(&f.sheet, "R1");
        for name in names {
            let id = field(&f.sheet, r1, name).0 as usize;
            let mut s = f.sheet.clone();
            s.objects[id].name = "Other".into();
            assert!(refusal(&f, &s).contains("keeps this field"), "{name}");
            let mut s = f.sheet.clone();
            s.objects[id].deleted = true;
            assert!(refusal(&f, &s).contains("keeps this field"), "{name}");
        }
    }
}

/// The 6.0 format numbers the fields of a symbol: a rename is one word, a list more or less is refused.
#[test]
fn a_file_of_the_older_format_takes_a_new_name_only() {
    let start = with_field(&fixture("demo7", "demo.kicad_sch"), "R1", "MPN", "a", true)
        .text
        .replacen("(version 20230121)", "(version 20211123)", 1);
    let f = read(&start);
    let r1 = part(&f.sheet, "R1");
    let id = field(&f.sheet, r1, "MPN").0 as usize;
    let mut s = f.sheet.clone();
    s.objects[id].name = "Part".into();
    assert_eq!(
        patch(&f, &s).unwrap().text,
        start.replace("\"MPN\"", "\"Part\"")
    );
    let mut s = f.sheet.clone();
    s.objects[id].deleted = true;
    assert!(refusal(&f, &s).contains("6.0 format"));
    let mut s = f.sheet.clone();
    new_field(&mut s, r1, "Maker", "b", true);
    assert!(refusal(&f, &s).contains("6.0 format"));
}

/// `(property private "name" "value" …)`: the word is not the name, an edit reaches the right argument.
#[test]
fn a_private_field_keeps_its_word_when_its_name_and_value_change() {
    let start = with_field(&fixture("demo10", "demo.kicad_sch"), "R1", "MPN", "a", true)
        .text
        .replace("(property \"MPN\"", "(property private \"MPN\"");
    let f = read(&start);
    let mut s = f.sheet.clone();
    let id = field(&s, part(&s, "R1"), "MPN").0 as usize;
    assert_eq!(s.objects[id].text, "a");
    s.objects[id].name = "Part".into();
    s.objects[id].text = "b".into();
    let p = patch(&f, &s).unwrap();
    assert_eq!(
        p.text,
        start.replace("private \"MPN\" \"a\"", "private \"Part\" \"b\"")
    );
}

/// A design variant that speaks about a field by its name would lose it.
#[test]
fn a_field_a_design_variant_uses_keeps_its_name() {
    let start = with_field(&fixture("demo10", "demo.kicad_sch"), "R1", "MPN", "a", true).text;
    let at = start.find("(property \"MPN\"").unwrap();
    let end = at + start[at..].find("(reference \"R1\")").unwrap();
    let variant = r#"(variant (name "Lite") (field (name "MPN") (value "z"))) "#;
    let start = format!("{}{variant}{}", &start[..end], &start[end..]);
    let f = read(&start);
    let id = field(&f.sheet, part(&f.sheet, "R1"), "MPN").0 as usize;
    let mut s = f.sheet.clone();
    s.objects[id].name = "Part".into();
    assert!(refusal(&f, &s).contains("variant"));
    let mut s = f.sheet.clone();
    s.objects[id].deleted = true;
    assert!(refusal(&f, &s).contains("variant"));
}

type Edit = (&'static str, fn(&mut SchObject));

/// Every member of a sheet object an edit could change, on every object of the sheets: the change is written, or
/// refused, or named in a note. Before, a renamed field or an edited pin counted as saved with nothing written.
#[test]
fn no_changed_member_of_any_object_is_lost_without_a_word() {
    let edits: [Edit; 27] = [
        ("location", |o| o.location.x += 12_700),
        ("corner", |o| o.corner = Some(Point::new(1, 1))),
        ("points", |o| o.points.push(Point::new(1, 1))),
        ("radius", |o| o.radius += 12_700),
        ("radius2", |o| o.radius2 += 12_700),
        ("start_angle", |o| o.start_angle += 45.0),
        ("end_angle", |o| o.end_angle += 45.0),
        ("color", |o| o.color ^= 0xFF),
        ("area_color", |o| o.area_color ^= 0xFF),
        ("solid", |o| o.solid = !o.solid),
        ("line_width", |o| o.line_width += 1),
        ("text", |o| o.text.push('X')),
        ("name", |o| o.name.push('X')),
        ("font_id", |o| o.font_id += 1),
        ("orientation", |o| o.orientation = (o.orientation + 1) % 4),
        ("justification", |o| {
            o.justification = (o.justification + 1) % 9
        }),
        ("hidden", |o| o.hidden = !o.hidden),
        ("mirrored", |o| o.mirrored = !o.mirrored),
        ("current_part", |o| o.current_part += 1),
        ("part_count", |o| o.part_count += 1),
        ("display_mode", |o| o.display_mode += 1),
        ("electrical", |o| {
            o.electrical = Some(PinElectrical::OpenEmitter)
        }),
        ("shown pin texts", |o| o.show_name = !o.show_name),
        ("param_name_shown", |o| {
            o.param_name_shown = !o.param_name_shown
        }),
        ("locked", |o| o.locked = !o.locked),
        ("style", |o| o.style += 1),
        ("props", |o| o.props.set("Alignment", "2")),
    ];
    let mut silent = std::collections::BTreeSet::new();
    let mut seen = 0;
    for folder in ["demo7", "demo10"] {
        for file in ["demo.kicad_sch", "load.kicad_sch"] {
            let f = read(&fixture(folder, file));
            let before = f.doc.write();
            for i in 0..f.sheet.objects.len() {
                for (what, edit) in &edits {
                    let mut s = f.sheet.clone();
                    edit(&mut s.objects[i]);
                    // where these lie is stored elsewhere (their points; side and distance on the symbol)
                    let kind = s.objects[i].kind;
                    let unused = matches!(kind, SchKind::Wire | SchKind::SheetEntry);
                    if unused && *what == "location" {
                        continue;
                    }
                    if let Ok(p) = patch(&f, &s) {
                        if p.text == before && p.notes.is_empty() {
                            silent.insert(format!("{:?} {what}", s.objects[i].kind));
                        }
                    }
                    seen += 1;
                }
                let mut s = f.sheet.clone();
                s.objects[i].deleted = true;
                if patch(&f, &s).is_ok_and(|p| p.text == before) {
                    silent.insert(format!("{:?} deleted", s.objects[i].kind));
                }
            }
        }
    }
    assert!(seen > 2_000, "{seen}");
    assert!(silent.is_empty(), "{silent:#?}");
}

#[test]
fn locks_and_grids_are_left_out_with_a_note_and_do_not_block_the_save() {
    let f = read(&fixture("demo7", "demo.kicad_sch"));
    let mut s = f.sheet.clone();
    let r1 = part(&s, "R1");
    let id = field(&s, r1, "Comment").0 as usize;
    s.objects[id].text = "22k".into();
    s.objects[id].locked = true;
    s.objects[r1.0 as usize].props.set("DesignatorLocked", "T");
    s.objects[0].props.set("SnapGridSize", "5");
    let p = patch(&f, &s).unwrap();
    assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0));
    assert_eq!(p.notes.len(), 2, "{:?}", p.notes);
    assert!(p.notes[0].contains("2 changed locks"), "{:?}", p.notes);
    assert!(p.notes[1].contains("grids"), "{:?}", p.notes);
    // another option of the sheet has no such excuse
    s.objects[0].props.set("SheetStyle", "3");
    assert!(refusal(&f, &s).contains("sheet options: changed SheetStyle"));
    let mut s = f.sheet.clone();
    s.width += 1;
    assert!(refusal(&f, &s).contains("sheet options: changed size"));
}

/// The properties an ordinary edit keeps beside the members do not get in its way.
#[test]
fn a_property_that_only_mirrors_an_edited_member_is_no_change_of_its_own() {
    let f = read(&fixture("demo7", "demo.kicad_sch"));
    let mut s = f.sheet.clone();
    let l = s.of_kind(SchKind::NetLabel).next().unwrap().id.0 as usize;
    s.objects[l].text = "VOUT2".into();
    s.objects[l].name = "VOUT2".into();
    s.objects[l].props.set("Text", "VOUT2");
    assert_eq!(patch(&f, &s).unwrap().changed, 1);
    // the mirrored key alone says something the drawing does not
    let mut s = f.sheet.clone();
    s.objects[l].props.set("Text", "VOUT2");
    assert!(refusal(&f, &s).contains("changed property Text"));
}

/// The sheet `folder` with R2 made the second unit of R1; both have the field "MPN".
fn two_units(folder: &str) -> String {
    let text = fixture(folder, "demo.kicad_sch").replace("\"R2\"", "\"R1\"");
    let f = read(&text);
    let mut s = f.sheet.clone();
    for unit in units(&s) {
        new_field(&mut s, unit, "MPN", "ABC", true);
    }
    patch(&f, &s).unwrap().text
}

fn units(s: &Sheet) -> Vec<SchId> {
    s.of_kind(SchKind::Designator)
        .filter(|d| d.text == "R1")
        .filter_map(|d| d.owner)
        .collect()
}

/// A field renamed or deleted on one unit stays on the other: the save says so instead of leaving two names unseen.
#[test]
fn a_field_that_stays_on_another_unit_is_named_in_the_save() {
    for folder in ["demo7", "demo10"] {
        let f = read(&two_units(folder));
        let [first, second] = units(&f.sheet)[..] else {
            panic!("two units expected in {folder}")
        };
        let mut s = f.sheet.clone();
        let (a, b) = (
            field(&s, first, "MPN").0 as usize,
            field(&s, second, "MPN").0 as usize,
        );
        let said = ["R1: 1 other unit still has the field \"MPN\""];
        s.objects[a].name = "Part".into();
        assert_eq!(patch(&f, &s).unwrap().notes, said, "{folder} renamed");
        // the same on both units leaves nothing behind
        s.objects[b].name = "Part".into();
        assert!(patch(&f, &s).unwrap().notes.is_empty(), "{folder} both");

        let mut s = f.sheet.clone();
        s.objects[a].deleted = true;
        assert_eq!(patch(&f, &s).unwrap().notes, said, "{folder} deleted");
        // a changed value or another part's field is no reason for a note
        let mut s = f.sheet.clone();
        s.objects[a].text = "DEF".into();
        assert!(patch(&f, &s).unwrap().notes.is_empty(), "{folder} value");
    }
}

#[test]
fn units_without_a_number_are_not_taken_for_one_part() {
    let f = read(&two_units("demo7").replace("\"R1\"", "\"R?\""));
    let mut s = f.sheet.clone();
    let id = s
        .of_kind(SchKind::Parameter)
        .find(|p| p.name == "MPN")
        .unwrap()
        .id;
    s.objects[id.0 as usize].name = "Part".into();
    assert!(patch(&f, &s).unwrap().notes.is_empty());
}
