//! The board patch writer on the committed fixture. The proof against the other program's command-line tool
//! (position / drill / netlist exports of the saved boards) is recorded in `fixtures/SOURCE.md`.

use tr_edit::BoardEditor;
use tr_io_kicad::pcb_read::{read_pcb_bytes, BoardFile};
use tr_io_kicad::pcb_write::{flip_refusal, patch, shows};
use tr_model::units::{mm, Point};
use tr_model::ObjectId;

fn board() -> BoardFile {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/board7/board.kicad_pcb");
    read_pcb_bytes("board", std::fs::read(p).unwrap()).unwrap()
}

fn changed(a: &str, b: &str) -> Vec<(String, String)> {
    assert_eq!(a.lines().count(), b.lines().count());
    a.lines()
        .zip(b.lines())
        .filter(|(x, y)| x != y)
        .map(|(x, y)| (x.trim().to_string(), y.trim().to_string()))
        .collect()
}

#[test]
fn nothing_edited_writes_the_file_byte_for_byte() {
    let f = board();
    let p = patch(&f, &f.board).unwrap();
    assert_eq!((p.changed, p.added, p.deleted), (0, 0, 0));
    assert_eq!(p.text, f.doc.write());
}

#[test]
fn a_moved_footprint_is_one_line_and_a_turned_one_also_turns_its_children() {
    let f = board();
    let mut ed = BoardEditor::new(f.board.clone());
    let r1 = ObjectId::from(ed.board.component_by_designator("R1").unwrap().id);
    ed.move_by(&[r1], Point::new(mm(1.5), mm(0.25)), "Move");
    let p = patch(&f, &ed.board).unwrap();
    assert_eq!(
        changed(&f.doc.write(), &p.text),
        [(
            "(at 110 60 90)".to_string(),
            "(at 111.5 59.75 90)".to_string()
        )]
    );
    // a quarter turn of the footprint on the back: its own angle and the angle of both pads and both texts
    let mut ed = BoardEditor::new(f.board.clone());
    let r2 = ObjectId::from(ed.board.component_by_designator("R2").unwrap().id);
    assert!(ed.rotate_by(&[r2], 90.0, "Rotate"));
    let p = patch(&f, &ed.board).unwrap();
    let lines = changed(&f.doc.write(), &p.text);
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert_eq!(
        lines[0],
        ("(at 120 60 180)".to_string(), "(at 120 60 -90)".to_string())
    );
    assert!(
        lines[1]
            .1
            .starts_with("(fp_text reference \"R2\" (at 0 1.43 90)"),
        "{lines:?}"
    );
    assert!(
        lines[3]
            .1
            .starts_with("(pad \"1\" smd roundrect (at -0.825 0 270)"),
        "{lines:?}"
    );
    let again = read_pcb_bytes("board", p.text.into_bytes()).unwrap();
    let (a, b) = (
        ed.board.component_by_designator("R2").unwrap(),
        again.board.component_by_designator("R2").unwrap(),
    );
    assert_eq!((a.position, a.side), (b.position, b.side));
    assert!((a.rotation - b.rotation).rem_euclid(360.0) < 1e-9);
    for (x, y) in ed.board.pads_of(a.id).zip(again.board.pads_of(b.id)) {
        assert!(
            (x.position.x - y.position.x).abs() <= 1 && (x.position.y - y.position.y).abs() <= 1
        );
    }
}

#[test]
fn tracks_and_vias_change_are_added_and_leave() {
    let f = board();
    let mut ed = BoardEditor::new(f.board.clone());
    let via = ed.board.vias().iter().next().unwrap().id;
    let net = ed.board.net_by_name("/VOUT").map(|n| n.id);
    ed.edit_with("Via size", |b| {
        if let Some(v) = b.via_mut(via) {
            v.diameter = mm(1.0);
            v.hole = mm(0.5);
        }
    });
    let at = Point::new(mm(118.0), mm(-64.0));
    ed.add_tracks(
        &[(
            tr_model::Layer::Copper(1),
            at,
            Point::new(mm(118.0), mm(-70.0)),
            mm(0.4),
            net,
        )],
        "Route",
    );
    ed.add_via(
        Point::new(mm(118.0), mm(-70.0)),
        mm(0.8),
        mm(0.4),
        net,
        "Place Via",
    );
    let first = ObjectId::from(
        ed.board
            .tracks()
            .iter()
            .find(|t| t.component.is_none() && t.layer.is_copper())
            .unwrap()
            .id,
    );
    assert_eq!(ed.delete(&[first], "Delete"), 1);
    let p = patch(&f, &ed.board).unwrap();
    assert_eq!((p.changed, p.added, p.deleted), (1, 2, 1));
    assert!(p.structural());
    assert!(p.text.contains("(via (at 118 64) (size 1) (drill 0.5) (layers \"F.Cu\" \"B.Cu\") (net 3) (tstamp 30000000-0000-4000-8000-000000000056))"));
    assert!(p.text.contains(
        "(segment (start 118 64) (end 118 70) (width 0.4) (layer \"B.Cu\") (net 3) (tstamp "
    ));
    assert!(p.text.contains(
        "(via (at 118 70) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net 3) (tstamp "
    ));
    assert!(!p
        .text
        .contains("(segment (start 102.54 57.46) (end 110 57.46)"));
    // the new lists carry ids of their own
    assert_eq!(
        p.text
            .matches("30000000-0000-4000-8000-000000000056")
            .count(),
        1
    );
}

/// The router rebuilds what it drags: the dragged via and its tracks leave the board and new ones come. Such a new
/// object takes the list of the deleted one that differs only in where it lies – the id in the file stays the
/// object's id (and its lock, its group); only what has no deleted twin is a new list.
#[test]
fn a_track_or_via_drawn_again_keeps_its_list() {
    let f = board();
    let mut ed = BoardEditor::new(f.board.clone());
    let net = ed.board.net_by_name("/VOUT").map(|n| n.id);
    let via = ed.board.vias().iter().next().unwrap().id;
    let track = ed
        .board
        .tracks()
        .iter()
        .find(|t| t.start == Point::new(mm(112.0), mm(-64.0)) && t.layer.is_copper())
        .unwrap()
        .id;
    assert_eq!(
        ed.delete(&[ObjectId::from(via), ObjectId::from(track)], "Delete"),
        2
    );
    let to = Point::new(mm(118.0), mm(-66.0));
    ed.add_tracks(
        &[
            (
                tr_model::Layer::Copper(0),
                Point::new(mm(112.0), mm(-64.0)),
                to,
                mm(0.25),
                net,
            ),
            // a second piece: no deleted twin is left for it
            (
                tr_model::Layer::Copper(0),
                to,
                Point::new(mm(119.0), mm(-66.0)),
                mm(0.25),
                net,
            ),
        ],
        "Route",
    );
    ed.add_via(to, mm(0.8), mm(0.4), net, "Place Via");
    let p = patch(&f, &ed.board).unwrap();
    assert_eq!((p.changed, p.added, p.deleted), (2, 1, 0));
    assert!(p.text.contains("(segment (start 112 64) (end 118 66) (width 0.25) (layer \"F.Cu\") (net 3) (tstamp 30000000-0000-4000-8000-000000000055))"), "{}", p.text);
    assert!(p.text.contains("(via (at 118 66) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net 3) (tstamp 30000000-0000-4000-8000-000000000056))"));
    assert!(p.text.contains(
        "(segment (start 118 66) (end 119 66) (width 0.25) (layer \"F.Cu\") (net 3) (tstamp "
    ));
    // every list of the file is still there: one line more, two lines changed
    assert_eq!(p.text.lines().count(), f.doc.write().lines().count() + 1);
    // another width or another net is another object: the deleted list goes, a new one comes
    let mut ed = BoardEditor::new(f.board.clone());
    assert_eq!(ed.delete(&[ObjectId::from(via)], "Delete"), 1);
    ed.add_via(to, mm(1.0), mm(0.4), net, "Place Via");
    let p = patch(&f, &ed.board).unwrap();
    assert_eq!((p.changed, p.added, p.deleted), (0, 1, 1));
    assert!(!p.text.contains("30000000-0000-4000-8000-000000000056"));
}

#[test]
fn what_cannot_be_written_is_refused_as_a_whole() {
    let f = board();
    // a pad of a footprint moved on its own
    let mut ed = BoardEditor::new(f.board.clone());
    let pad = ed.board.pads().iter().next().unwrap().id;
    ed.edit_with("Pad", |b| {
        if let Some(p) = b.pad_mut(pad) {
            p.position = p.position + Point::new(mm(0.1), 0);
        }
    });
    let why = patch(&f, &ed.board).unwrap_err();
    assert!(why[0].contains("one of its own pads"), "{why:?}");
    // (a track on a net the file's table does not have gets a table row since Q-120 part 4c:
    // tests/save_board_gfx.rs)
}

/// Lines of `b` that `a` does not hold (trimmed), in order.
fn new_lines(a: &str, b: &str) -> Vec<String> {
    let old: std::collections::HashSet<&str> = a.lines().map(str::trim).collect();
    b.lines()
        .map(str::trim)
        .filter(|l| !old.contains(l))
        .map(str::to_string)
        .collect()
}

fn flip(f: &BoardFile, names: &[&str]) -> BoardEditor {
    let mut ed = BoardEditor::new(f.board.clone());
    for n in names {
        let id = ObjectId::from(ed.board.component_by_designator(n).unwrap().id);
        assert!(ed.flip_by(&[id], "Flip"));
    }
    ed
}

/// A footprint flipped by the editor is written the way the other program stores a footprint of that side
/// (measured on boards that hold one library footprint on both sides, `tools/kicad/flipcmp.py`): layers `F.*` ↔
/// `B.*`, the children's y negated, the footprint and its pads at `180° − angle`, texts at `−angle` with
/// `(justify mirror)` switched.
#[test]
fn a_flipped_footprint_is_written_as_a_footprint_of_the_other_side() {
    let f = board();
    let before = f.doc.write();
    // front → back: R1 (at 110 60 90) keeps its place and its angle (180 − 90)
    let ed = flip(&f, &["R1"]);
    let p = patch(&f, &ed.board).unwrap();
    assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0));
    assert_eq!(before.lines().count(), p.text.lines().count());
    let lines = changed(&before, &p.text);
    let want = [
        "(footprint \"syn:R_0603\" (layer \"B.Cu\")",
        "(fp_text reference \"R1\" (at 0 1.43 270) (layer \"B.SilkS\")",
        "(effects (font (size 1 1) (thickness 0.15)) (justify mirror))",
        "(fp_text value \"10k\" (at 0 -1.43 270) (layer \"B.Fab\")",
        "(effects (font (size 1 1) (thickness 0.15)) (justify mirror))",
        "(fp_line (start -0.8 0.4) (end 0.8 0.4)",
        "(stroke (width 0.1) (type solid)) (layer \"B.Fab\") (tstamp 30000000-0000-4000-8000-000000000004))",
        "(fp_line (start -0.8 -0.4) (end 0.8 -0.4)",
        "(stroke (width 0.1) (type solid)) (layer \"B.Fab\") (tstamp 30000000-0000-4000-8000-000000000005))",
        "(pad \"1\" smd roundrect (at -0.825 0 90) (size 0.8 0.95) (layers \"B.Cu\" \"B.Paste\" \"B.Mask\") (roundrect_rratio 0.25)",
        "(pad \"2\" smd roundrect (at 0.825 0 90) (size 0.8 0.95) (layers \"B.Cu\" \"B.Paste\" \"B.Mask\") (roundrect_rratio 0.25)",
    ];
    assert_eq!(
        lines.iter().map(|l| l.1.as_str()).collect::<Vec<_>>(),
        want,
        "{lines:#?}"
    );
    // the saved board read again shows the edited board: side, place, pads on the back copper, mirrored in x
    let again = read_pcb_bytes("board", p.text.clone().into_bytes()).unwrap();
    let (a, b) = (
        ed.board.component_by_designator("R1").unwrap(),
        again.board.component_by_designator("R1").unwrap(),
    );
    assert_eq!(b.side, tr_model::Side::Bottom);
    assert_eq!(
        (a.position, a.side, a.rotation),
        (b.position, b.side, b.rotation)
    );
    let was: Vec<_> = f
        .board
        .pads_of(f.board.component_by_designator("R1").unwrap().id)
        .map(|p| p.position)
        .collect();
    for ((x, y), w) in ed
        .board
        .pads_of(a.id)
        .zip(again.board.pads_of(b.id))
        .zip(&was)
    {
        assert_eq!(
            (x.position, x.rotation, &x.stack),
            (y.position, y.rotation, &y.stack)
        );
        // (110, −60) is the footprint's point: the pad is where it was, mirrored left ↔ right about it
        assert_eq!(
            (y.position.x - mm(110.0), y.position.y),
            (mm(110.0) - w.x, w.y)
        );
    }
    // flipped back in a second session: the file is the original again, byte for byte
    let ed2 = flip(&again, &["R1"]);
    assert_eq!(patch(&again, &ed2.board).unwrap().text, before);

    // back → front: R2 becomes what a front footprint looks like (the mirror word goes, pads at 180 − 180)
    let ed = flip(&f, &["R2"]);
    let p = patch(&f, &ed.board).unwrap();
    let lines = new_lines(&before, &p.text);
    assert_eq!(
        lines,
        [
            "(at 120 60 0)",
            "(fp_text reference \"R2\" (at 0 -1.43) (layer \"F.SilkS\")",
            "(fp_text value \"10k\" (at 0 1.43) (layer \"F.Fab\")",
            "(pad \"1\" smd roundrect (at -0.825 0 0) (size 0.8 0.95) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\") (roundrect_rratio 0.25)",
            "(pad \"2\" smd roundrect (at 0.825 0 0) (size 0.8 0.95) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\") (roundrect_rratio 0.25)",
        ],
        "{lines:#?}"
    );
    assert_eq!(p.text.matches("(justify mirror)").count(), 0);

    // a flip together with a move and a quarter turn, at an angle that is no multiple of 90°, and a through-hole
    // footprint (its pads keep `*.Cu`): all in one save
    let mut ed = flip(&f, &["H1", "J1"]);
    let h1 = ObjectId::from(ed.board.component_by_designator("H1").unwrap().id);
    ed.move_by(&[h1], Point::new(mm(-2.0), mm(1.0)), "Move");
    assert!(ed.rotate_by(&[h1], 90.0, "Rotate"));
    let p = patch(&f, &ed.board).unwrap();
    let lines = new_lines(&before, &p.text);
    // H1: 30° → 150° on the back, + 90° = −120°; its pads 150° + 90°
    assert!(
        lines.contains(&"(at 123 69 -120)".to_string()),
        "{lines:#?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("(pad \"1\" thru_hole oval (at 5 0 240) (size 1.6 3.2) (drill oval 0.8 2.4) (layers \"*.Cu\" \"*.Mask\")")),
        "{lines:#?}"
    );
    // J1: −90° → 270° ≡ −90°: the footprint's own line stays, the second pad is on the other side of its point
    assert!(lines.contains(&"(footprint \"syn:PinHeader_1x02\" (layer \"B.Cu\")".to_string()));
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("(pad \"2\" thru_hole oval (at 0 -2.54 270)")),
        "{lines:#?}"
    );
    assert!(
        !lines.iter().any(|l| l.starts_with("(at 102.54")),
        "{lines:#?}"
    );
}

/// The newer writing dialect (one list per line, `property` texts, quoted ids): a custom pad's outline and an arc
/// are mirrored, the arc with its start and end swapped; a cached text outline is dropped; `unlocked` stays.
#[test]
fn a_flipped_footprint_of_the_newer_dialect() {
    let text = [
        "(kicad_pcb",
        "\t(version 20241229)",
        "\t(generator \"pcbnew\")",
        "\t(layers",
        "\t\t(0 \"F.Cu\" signal)",
        "\t\t(2 \"B.Cu\" signal)",
        "\t\t(5 \"F.SilkS\" user \"F.Silkscreen\")",
        "\t\t(7 \"B.SilkS\" user \"B.Silkscreen\")",
        "\t\t(1 \"F.Mask\" user)",
        "\t\t(3 \"B.Mask\" user)",
        "\t\t(35 \"F.Fab\" user)",
        "\t\t(34 \"B.Fab\" user)",
        "\t\t(17 \"Dwgs.User\" user)",
        "\t)",
        "\t(net 0 \"\")",
        "\t(net 1 \"A\")",
        "\t(footprint \"syn:Q\"",
        "\t\t(layer \"F.Cu\")",
        "\t\t(uuid \"40000000-0000-4000-8000-000000000001\")",
        "\t\t(at 50 40 90)",
        "\t\t(property \"Reference\" \"Q1\"",
        "\t\t\t(at 0.5 2.69 180)",
        "\t\t\t(layer \"F.SilkS\")",
        "\t\t\t(uuid \"40000000-0000-4000-8000-000000000002\")",
        "\t\t\t(effects",
        "\t\t\t\t(font",
        "\t\t\t\t\t(size 1 1)",
        "\t\t\t\t\t(thickness 0.15)",
        "\t\t\t\t)",
        "\t\t\t\t(justify left bottom)",
        "\t\t\t)",
        "\t\t)",
        "\t\t(property \"Value\" \"FET\"",
        "\t\t\t(at 0 -2.5 90)",
        "\t\t\t(unlocked yes)",
        "\t\t\t(layer \"F.Fab\")",
        "\t\t\t(uuid \"40000000-0000-4000-8000-000000000003\")",
        "\t\t\t(effects",
        "\t\t\t\t(font",
        "\t\t\t\t\t(size 1 1)",
        "\t\t\t\t\t(thickness 0.15)",
        "\t\t\t\t)",
        "\t\t\t)",
        "\t\t\t(render_cache \"FET\" 90",
        "\t\t\t\t(polygon",
        "\t\t\t\t\t(pts (xy 52 40) (xy 53 40) (xy 53 41))",
        "\t\t\t\t)",
        "\t\t\t)",
        "\t\t)",
        "\t\t(fp_arc",
        "\t\t\t(start 1.25 0.575)",
        "\t\t\t(mid 1.206066 0.681066)",
        "\t\t\t(end 1.1 0.725)",
        "\t\t\t(stroke (width 0.05) (type solid))",
        "\t\t\t(layer \"F.SilkS\")",
        "\t\t\t(uuid \"40000000-0000-4000-8000-000000000004\")",
        "\t\t)",
        "\t\t(fp_rect",
        "\t\t\t(start -1 -1.5)",
        "\t\t\t(end 1 1.25)",
        "\t\t\t(stroke (width 0.05) (type solid))",
        "\t\t\t(fill no)",
        "\t\t\t(layer \"Dwgs.User\")",
        "\t\t\t(uuid \"40000000-0000-4000-8000-000000000005\")",
        "\t\t)",
        "\t\t(pad \"1\" smd custom",
        "\t\t\t(at 0.557 0.3 90)",
        "\t\t\t(size 1.725 2.235)",
        "\t\t\t(layers \"F.Cu\" \"F.Mask\")",
        "\t\t\t(net 1 \"A\")",
        "\t\t\t(options (clearance outline) (anchor rect))",
        "\t\t\t(primitives",
        "\t\t\t\t(gr_poly",
        "\t\t\t\t\t(pts (xy 0.8625 0.1275) (xy 0.8625 -0.1275) (xy 1.3725 -0.1275) (xy 1.3725 0))",
        "\t\t\t\t\t(width 0)",
        "\t\t\t\t\t(fill yes)",
        "\t\t\t\t)",
        "\t\t\t)",
        "\t\t\t(uuid \"40000000-0000-4000-8000-000000000006\")",
        "\t\t)",
        "\t\t(model \"${KICAD9_3DMODEL_DIR}/q.step\"",
        "\t\t\t(offset (xyz -1 0.96 0))",
        "\t\t\t(rotate (xyz 0 0 90))",
        "\t\t)",
        "\t)",
        ")",
        "",
    ]
    .join("\n");
    let f = read_pcb_bytes("q", text.clone().into_bytes()).unwrap();
    assert_eq!(patch(&f, &f.board).unwrap().text, text);
    let q1 = f.board.component_by_designator("Q1").unwrap().id;
    assert_eq!(flip_refusal(&f, q1), None);
    let ed = flip(&f, &["Q1"]);
    let p = patch(&f, &ed.board).unwrap();
    let lines = new_lines(&text, &p.text);
    assert_eq!(
        lines,
        [
            "(layer \"B.Cu\")",
            "(at 0.5 -2.69 180)",
            "(layer \"B.SilkS\")",
            "(justify left bottom mirror)",
            "(at 0 2.5 270)",
            "(layer \"B.Fab\")",
            "(justify mirror)",
            "(start 1.1 -0.725)",
            "(mid 1.206066 -0.681066)",
            "(end 1.25 -0.575)",
            "(layer \"B.SilkS\")",
            "(start -1 1.5)",
            "(end 1 -1.25)",
            "(at 0.557 -0.3 90)",
            "(layers \"B.Cu\" \"B.Mask\")",
            "(pts (xy 0.8625 -0.1275) (xy 0.8625 0.1275) (xy 1.3725 0.1275) (xy 1.3725 0))",
        ],
        "{lines:#?}"
    );
    assert!(!p.text.contains("render_cache"));
    assert!(p.text.contains("\t\t\t(unlocked yes)\n"));
    assert!(p.text.contains("\t\t\t(offset (xyz -1 0.96 0))\n"));
    assert!(p
        .text
        .contains("\t\t\t\t)\n\t\t\t\t(justify mirror)\n\t\t\t)\n"));
    // flipped back in a second session: all as it was but the dropped cache of the drawn text
    let again = read_pcb_bytes("q", p.text.into_bytes()).unwrap();
    let ed2 = flip(&again, &["Q1"]);
    let back = patch(&again, &ed2.board).unwrap().text;
    let a = text.find("\t\t\t(render_cache").unwrap();
    let b = text.find("\t\t(fp_arc").unwrap() - "\t\t)\n".len();
    assert_eq!(back, format!("{}{}", &text[..a], &text[b..]));
}

/// What was not measured is refused by name, and nothing is written.
#[test]
fn a_footprint_whose_mirrored_form_is_not_known_is_refused_by_name() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/board7/board.kicad_pcb");
    let text = String::from_utf8(std::fs::read(p).unwrap())
        .unwrap()
        .replace("\r\n", "\n");
    for (old, new, why) in [
        (
            "(size 1.7 1.7) (drill 1) (layers \"*.Cu\" \"*.Mask\")\n      (net 2",
            "(size 1.7 1.7) (drill 1 (offset 0.2 0)) (layers \"*.Cu\" \"*.Mask\")\n      (net 2",
            "footprint J1: moved to the other side of the board – pad 1 has its hole off the middle",
        ),
        (
            "(at 0 2.54 270) (size 1.7 1.7) (drill 1) (layers \"*.Cu\" \"*.Mask\")",
            "(at 0 2.54 270) (size 1.7 1.7) (drill 1) (layers \"*.Cu\" \"*.Mask\") (chamfer_ratio 0.2) (chamfer top_left)",
            "pad 2 has chamfered corners",
        ),
        (
            "(at 0 2.54 270) (size 1.7 1.7) (drill 1) (layers \"*.Cu\" \"*.Mask\")",
            "(at 0 2.54 270) (size 1.7 1.7) (drill 1) (layers \"*.Cu\" \"In1.Cu\")",
            "pad 2: something on the inner layer In1.Cu",
        ),
        (
            "    (attr through_hole)\n    (fp_text reference \"J1\"",
            "    (attr through_hole)\n    (fp_curve (pts (xy 0 0) (xy 1 0) (xy 1 1) (xy 2 1)) (layer \"F.SilkS\"))\n    (fp_text reference \"J1\"",
            "it holds a (fp_curve …) list",
        ),
    ] {
        assert!(text.contains(old), "{old}");
        let f = read_pcb_bytes("board", text.replace(old, new).into_bytes()).unwrap();
        let j1 = f.board.component_by_designator("J1").unwrap().id;
        assert!(flip_refusal(&f, j1).is_some(), "{why}");
        let ed = flip(&f, &["J1", "R1"]);
        let e = patch(&f, &ed.board).unwrap_err();
        assert!(e.iter().any(|w| w.contains(why)), "{e:?}");
        // R1 alone can be flipped on the same board
        assert!(patch(&f, &flip(&f, &["R1"]).board).is_ok());
    }
}

/// Another program's re-save of a saved board may list the pads of a footprint in another order (MEASURED: the
/// re-save of release 10.0 sorts them – two holes without a name changed places). `shows` takes the pads of one
/// name by place; a pad that really stands elsewhere is still named.
#[test]
fn a_resave_that_sorts_the_pads_of_one_name_still_shows_the_board() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/board10/board.kicad_pcb");
    let text = std::fs::read_to_string(p).unwrap().replace("\r\n", "\n");
    // the fixture's footprint with a hole without a name and a pad "1": the pad loses its name too
    let hole = "\t\t(pad \"\" np_thru_hole oval\n";
    let pad = "\t\t(pad \"1\" thru_hole oval\n\t\t\t(at 5 0 30)\n";
    let (a, b) = (text.find(hole).unwrap(), text.find(pad).unwrap());
    assert!(a < b && !text[a + hole.len()..b].contains("(pad "));
    let end = b + text[b..].find("\n\t\t)\n").unwrap() + "\n\t\t)\n".len();
    let second = text[b..end].replacen("(pad \"1\"", "(pad \"\"", 1);
    let ours = format!("{}{}{}{}", &text[..a], &text[a..b], second, &text[end..]);
    let theirs = format!("{}{}{}{}", &text[..a], second, &text[a..b], &text[end..]);
    assert_ne!(ours, theirs);
    let f = read_pcb_bytes("board", ours.clone().into_bytes()).unwrap();
    assert_eq!(shows(&ours, &f.board), Ok(()));
    assert_eq!(shows(&theirs, &f.board), Ok(()));
    // one of the two moved by a millimetre: not the same board
    let moved = theirs.replacen("\t\t\t(at 5 0 30)\n", "\t\t\t(at 6 0 30)\n", 1);
    assert_ne!(moved, theirs);
    let why = shows(&moved, &f.board).unwrap_err();
    assert!(
        why[0].contains("pad ") && why[0].contains("against"),
        "{why:?}"
    );
}
