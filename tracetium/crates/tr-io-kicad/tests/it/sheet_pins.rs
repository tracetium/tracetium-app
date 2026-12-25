//! Pins of sheet symbols (the model's sheet entries): where a pin sits is its SIDE of the sheet symbol and its
//! distance along that side – the editor slides a pin by changing those two, and the writer must put the new point
//! (and, on another side, the pin's angle and text side) into the file. Reference (the other program's command-line
//! tool 10.0.6, black box; `fixtures/SOURCE.md`): the files this test writes load there and give the netlists named
//! below.
use std::collections::BTreeSet;
use std::path::Path;
use tr_edit::SheetEditor;
use tr_io_kicad::project::{instance_designators, read_design, DesignSheet};
use tr_io_kicad::sch_read::{read_sch_bytes, GRID};
use tr_io_kicad::sch_write::patch;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::Point;

fn design(folder: &str) -> Vec<DesignSheet> {
    read_design(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(folder)
            .join("demo.kicad_sch"),
    )
    .unwrap()
}

/// The nets of two and more pins of the design with the root sheet's text replaced by `root`.
fn nets(folder: &str, root: &str) -> BTreeSet<String> {
    let mut d = design(folder);
    d[0].file =
        read_sch_bytes("demo.kicad_sch", root.as_bytes().to_vec()).map_err(|e| e.to_string());
    let sheets: Vec<tr_conn::SheetIn<'_>> = d
        .iter()
        .map(|s| tr_conn::SheetIn {
            doc: &s.doc,
            sheet: &s.file.as_ref().unwrap().sheet,
        })
        .collect();
    let nl = tr_conn::compile(
        &sheets,
        &tr_conn::Options {
            scope: tr_conn::Scope::Hierarchical,
            end_points_only: true,
            units_by_designator: true,
            positional_buses: true,
            sheet_files_by_name: true,
            instance_units: tr_io_kicad::project::instance_units(&d),
            instance_designators: instance_designators(&d),
            ..Default::default()
        },
    );
    nl.nets
        .iter()
        .map(|n| {
            n.pins
                .iter()
                .map(|p| format!("{}.{}", p.designator, p.pin))
                .filter(|p| !p.starts_with('#'))
                .collect::<BTreeSet<_>>()
        })
        .filter(|n| n.len() > 1)
        .map(|n| n.into_iter().collect::<Vec<_>>().join(" "))
        .collect()
}

/// With `TR_KICAD_DUMP=<dir>` the saved root sheet goes to `<dir>/<folder>_<case>/` beside a copy of the child
/// sheet – the files the other program's command-line tool was run on (results in `fixtures/SOURCE.md`).
fn dump(folder: &str, case: &str, root: &str) {
    let Ok(dir) = std::env::var("TR_KICAD_DUMP") else {
        return;
    };
    let out = Path::new(&dir).join(format!("{folder}_{case}"));
    std::fs::create_dir_all(&out).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(folder);
    std::fs::copy(src.join("load.kicad_sch"), out.join("load.kicad_sch")).unwrap();
    std::fs::write(out.join("demo.kicad_sch"), root).unwrap();
}

fn set(v: &[&str]) -> BTreeSet<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn pin(s: &Sheet) -> SchId {
    s.of_kind(SchKind::SheetEntry).next().unwrap().id
}

/// The lines of `b` that `a` does not hold (trimmed).
fn new_lines(a: &str, b: &str) -> Vec<String> {
    let old: BTreeSet<&str> = a.lines().map(str::trim).collect();
    b.lines()
        .map(str::trim)
        .filter(|l| !old.contains(l) && !l.starts_with("(uuid"))
        .map(str::to_string)
        .collect()
}

/// A pin slid two grid steps down its side (its wire follows with two new pieces): the pin's `(at …)` holds the
/// new point – the wire still ends on the pin, the netlist is the original one (tool: R1.2 R2.1 R3.1 R4.1).
#[test]
fn a_pin_slid_along_its_side_keeps_its_wire() {
    for folder in ["demo7", "demo10"] {
        let d = design(folder);
        let f = d[0].file.as_ref().unwrap();
        let mut ed = SheetEditor::new(f.sheet.clone());
        let id = pin(&ed.sheet);
        ed.move_by(&[id], Point::new(0, -2 * GRID), "Move");
        let p = patch(f, &ed.sheet).unwrap();
        dump(folder, "slide", &p.text);
        let text = p.text.replace("\r\n", "\n").replace("\n\t\t\t", " ");
        assert!(
            text.contains("(pin \"IN\" input (at 152.4 60.96 180)"),
            "{folder}"
        );
        assert_eq!((p.added, p.deleted), (2, 0), "{folder}");
        assert_eq!(
            nets(folder, &p.text),
            set(&["R1.2 R2.1 R3.1 R4.1", "R2.2 R3.2 R4.2"]),
            "{folder}"
        );
        // read again: the pin is where the editor shows it
        let again = read_sch_bytes("demo.kicad_sch", p.text.into_bytes()).unwrap();
        let (a, b) = (
            tr_edit::sheet_entry_point(&again.sheet, again.sheet.get(pin(&again.sheet)).unwrap()),
            tr_edit::sheet_entry_point(&ed.sheet, ed.sheet.get(id).unwrap()),
        );
        assert_eq!(a, b, "{folder}");
    }
}

/// A pin put on the right side of its symbol: the point on the right edge, angle 0, text side `right` (the angle
/// is the side for the other program); a sheet symbol made wider takes its right-side pins along.
#[test]
fn another_side_is_another_angle_and_a_wider_symbol_takes_its_pins_along() {
    for folder in ["demo7", "demo10"] {
        let d = design(folder);
        let f = d[0].file.as_ref().unwrap();
        let mut s = f.sheet.clone();
        let id = pin(&s);
        s.objects[id.0 as usize].style = 1;
        let p = patch(f, &s).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0), "{folder}");
        dump(folder, "side", &p.text);
        let fresh = new_lines(&f.doc.write(), &p.text);
        let joined = fresh.join(" ");
        assert!(joined.contains("(at 177.8 58.42 0)"), "{folder}: {fresh:?}");
        assert!(joined.contains("(justify right)"), "{folder}: {fresh:?}");
        // wider by 5.08 mm: the pin on the right edge follows, nothing else of it changes
        let mid = read_sch_bytes("demo.kicad_sch", p.text.into_bytes()).unwrap();
        let mut s = mid.sheet.clone();
        let sym = s.of_kind(SchKind::SheetSymbol).next().unwrap().id.0 as usize;
        let c = s.objects[sym].corner.unwrap();
        s.objects[sym].corner = Some(Point::new(c.x + 4 * GRID, c.y));
        let p = patch(&mid, &s).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (2, 0, 0), "{folder}");
        dump(folder, "wider", &p.text);
        let fresh = new_lines(&mid.doc.write(), &p.text).join(" ");
        assert!(fresh.contains("(size 30.48 15.24)"), "{folder}: {fresh}");
        assert!(fresh.contains("(at 182.88 58.42 0)"), "{folder}: {fresh}");
    }
}

/// A deleted pin leaves its symbol's list (and nothing else); a new pin is a copy of a pin of the same list with
/// its own name, shape, point, side and uuid. Tool: with the pin IN gone the child sheet's net is cut off
/// (R1.2 R2.1 R3.1); a second pin OUT2 beside IN changes no net.
#[test]
fn pins_are_deleted_and_added_inside_their_symbol() {
    for folder in ["demo7", "demo10"] {
        let d = design(folder);
        let f = d[0].file.as_ref().unwrap();
        let before = f.doc.write();
        // delete
        let mut s = f.sheet.clone();
        let id = pin(&s);
        s.objects[id.0 as usize].deleted = true;
        let p = patch(f, &s).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (0, 0, 1), "{folder}");
        dump(folder, "delete", &p.text);
        assert!(!p.text.contains("(pin \"IN\""), "{folder}");
        assert!(new_lines(&before, &p.text).is_empty(), "{folder}");
        assert_eq!(
            nets(folder, &p.text),
            set(&["R1.2 R2.1 R3.1", "R2.2 R3.2 R4.2"]),
            "{folder}"
        );
        // add: on the left side, two grid steps below IN
        let mut s = f.sheet.clone();
        let model = s.objects[id.0 as usize].clone();
        let mut o = SchObject::new(SchId(s.objects.len() as u32), SchKind::SheetEntry);
        o.owner = model.owner;
        o.style = 0;
        o.radius = model.radius + 2 * GRID;
        o.text = "OUT2".into();
        o.name = "OUT2".into();
        o.props.set("KiCadShape", "output".to_string());
        s.objects.push(o);
        let p = patch(f, &s).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (0, 1, 0), "{folder}");
        dump(folder, "add", &p.text);
        let fresh = new_lines(&before, &p.text).join(" ");
        assert!(fresh.contains("(pin \"OUT2\" output"), "{folder}: {fresh}");
        assert!(fresh.contains("(at 152.4 60.96 180)"), "{folder}: {fresh}");
        assert_eq!(p.text.matches("(pin \"IN\" input").count(), 1, "{folder}");
        let uuids: Vec<&str> = p
            .text
            .matches("20000000-0000-4000-8000-000000000201")
            .collect();
        assert_eq!(uuids.len(), 1, "{folder}: the new pin has its own uuid");
        assert_eq!(
            nets(folder, &p.text),
            set(&["R1.2 R2.1 R3.1 R4.1", "R2.2 R3.2 R4.2"]),
            "{folder}"
        );
        // both files read again as sheets with the pins asked for
        let again = read_sch_bytes("demo.kicad_sch", p.text.into_bytes()).unwrap();
        let names: Vec<&str> = again
            .sheet
            .of_kind(SchKind::SheetEntry)
            .map(|o| o.text.as_str())
            .collect();
        assert_eq!(names, ["IN", "OUT2"], "{folder}");
    }
}

/// Place › Sheet Entry on a KiCad sheet (Q-120): the pin the tool makes (`sch_read::new_sheet_pin` at the slot
/// `tr_edit::entry_slot` gives for a cursor point) on each of the four sides of the sheet symbol – saved as four
/// new pin lists with the side's angle, each with its own uuid; the file's own pin and the netlist are untouched;
/// read again the pins sit where they were placed.
#[test]
fn pins_placed_by_the_tool_on_all_four_sides_are_saved() {
    for folder in ["demo7", "demo10"] {
        let d = design(folder);
        let f = d[0].file.as_ref().unwrap();
        let before = f.doc.write();
        let mut ed = SheetEditor::new(f.sheet.clone());
        let sym = ed
            .sheet
            .of_kind(SchKind::SheetSymbol)
            .next()
            .unwrap()
            .clone();
        let (a, c) = (sym.location, sym.corner.unwrap());
        // symbol: 25.4 × 15.24 mm = 20 × 12 grid steps; cursor points just inside each edge
        let cases = [
            (
                "P_RIGHT",
                "output",
                Point::new(c.x - GRID, a.y - 8 * GRID),
                1,
                "(at 177.8 60.96 0)",
            ),
            (
                "P_TOP",
                "bidirectional",
                Point::new(a.x + 6 * GRID, a.y - GRID),
                2,
                "(at 160.02 50.8 90)",
            ),
            (
                "P_BOTTOM",
                "passive",
                Point::new(a.x + 10 * GRID, c.y + GRID),
                3,
                "(at 165.1 66.04 270)",
            ),
            (
                "P_LEFT",
                "input",
                Point::new(a.x + GRID, a.y - 10 * GRID),
                0,
                "(at 152.4 63.5 180)",
            ),
        ];
        let mut ids = Vec::new();
        for (name, shape, cursor, side, _) in cases {
            let (owner, s, dist) = tr_edit::entry_slot(&ed.sheet, cursor, true).unwrap();
            assert_eq!((owner, s), (sym.id, side), "{folder} {name}");
            let o = tr_io_kicad::sch_read::new_sheet_pin(owner, s, dist, name, shape);
            ids.push(ed.add(o, "Place Sheet Entry"));
        }
        let p = patch(f, &ed.sheet).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (0, 4, 0), "{folder}");
        dump(folder, "place4", &p.text);
        let fresh = new_lines(&before, &p.text).join(" ");
        for (name, shape, _, _, at) in cases {
            assert!(
                p.text.contains(&format!("(pin \"{name}\" {shape}")),
                "{folder}: {fresh}"
            );
            assert!(fresh.contains(at), "{folder} {name}: {fresh}");
        }
        assert_eq!(p.text.matches("(pin \"IN\" input").count(), 1, "{folder}");
        // every pin list has its own uuid
        let uuids: BTreeSet<&str> = p
            .text
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("(uuid"))
            .collect();
        let all = p
            .text
            .lines()
            .filter(|l| l.trim().starts_with("(uuid"))
            .count();
        assert_eq!(uuids.len(), all, "{folder}: uuids are unique");
        assert_eq!(
            nets(folder, &p.text),
            set(&["R1.2 R2.1 R3.1 R4.1", "R2.2 R3.2 R4.2"]),
            "{folder}"
        );
        // read again: five pins, each where the editor shows it, with its shape
        let again = read_sch_bytes("demo.kicad_sch", p.text.into_bytes()).unwrap();
        let pins: Vec<&SchObject> = again.sheet.of_kind(SchKind::SheetEntry).collect();
        assert_eq!(pins.len(), 5, "{folder}");
        for ((name, shape, _, side, _), id) in cases.iter().zip(&ids) {
            let b = pins.iter().find(|o| o.text == *name).unwrap();
            assert_eq!(b.style, *side, "{folder} {name}");
            assert_eq!(b.props.get("KiCadShape"), Some(*shape), "{folder} {name}");
            assert_eq!(
                tr_edit::sheet_entry_point(&again.sheet, b),
                tr_edit::sheet_entry_point(&ed.sheet, ed.sheet.get(*id).unwrap()),
                "{folder} {name}"
            );
        }
        // saving the read-again sheet unchanged changes nothing
        let p2 = patch(&again, &again.sheet).unwrap();
        assert_eq!((p2.changed, p2.added, p2.deleted), (0, 0, 0), "{folder}");
    }
}

/// A sheet symbol turned or mirrored with its pins and fields is saved: read again, the box, the pins and both fields
/// are where the editor shows them.
#[test]
fn a_turned_symbol_is_saved_with_its_pins_and_fields() {
    type Do = fn(&mut SheetEditor, SchId, Point);
    let turns: [Do; 4] = [
        |e, id, c| e.rotate90(&[id], c, "Rotate"),
        |e, id, c| e.rotate90_cw(&[id], c, "Rotate"),
        |e, id, c| e.mirror(&[id], c, true, "Mirror X"),
        |e, id, c| e.mirror(&[id], c, false, "Mirror Y"),
    ];
    for folder in ["demo7", "demo10"] {
        let d = design(folder);
        let f = d[0].file.as_ref().unwrap();
        for (k, turn) in turns.iter().enumerate() {
            let mut ed = SheetEditor::new(f.sheet.clone());
            let sym = ed.sheet.of_kind(SchKind::SheetSymbol).next().unwrap();
            let (id, center) = (sym.id, sym.location + Point::new(4 * GRID, -3 * GRID));
            turn(&mut ed, id, center);
            let look = |s: &Sheet| {
                let sym = s.of_kind(SchKind::SheetSymbol).next().unwrap();
                let at = |kind| s.of_kind(kind).next().unwrap().location;
                let pin = s.get(pin(s)).unwrap();
                (
                    (sym.location, sym.corner),
                    (pin.style, tr_edit::sheet_entry_point(s, pin)),
                    (at(SchKind::SheetName), at(SchKind::SheetFileName)),
                )
            };
            assert_ne!(look(&ed.sheet), look(&f.sheet), "{folder} {k}");
            let p = patch(f, &ed.sheet).unwrap();
            let again = read_sch_bytes("demo.kicad_sch", p.text.into_bytes()).unwrap();
            assert_eq!(look(&again.sheet), look(&ed.sheet), "{folder} {k}");
        }
    }
}
