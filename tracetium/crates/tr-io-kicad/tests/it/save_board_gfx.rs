//! The board patch writer, Q-120 part 4: free graphics, texts, filled shapes and zones – new, edited, deleted – in
//! the three writing dialects of the fixtures (`board7`: 7.0, several lists per line, numbered nets; `board9`: 9.0,
//! one list per line, numbered nets; `board10`: 10.0, nets by name). With `TR_KICAD_DUMP=<folder>` every saved
//! board is also written there: the other program's command-line tools load those files (black-box proof, see
//! `fixtures/SOURCE.md`).

use tr_edit::BoardEditor;
use tr_io_kicad::pcb_read::{read_pcb_bytes, BoardFile};
use tr_io_kicad::pcb_write::patch;
use tr_io_kicad::sexpr::Doc;
use tr_model::units::{mm, Coord, Point};
use tr_model::{ConnectStyle, Layer, ObjectId, Side};

const DIALECTS: [&str; 3] = ["board7", "board9", "board10"];

fn text_of(name: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
        .join("board.kicad_pcb");
    // one line-end form: a Windows work tree checked out before `.gitattributes` holds the fixtures with CR LF,
    // and the fill edits below search for LF text
    std::fs::read_to_string(p).unwrap().replace("\r\n", "\n")
}

fn read(text: &str) -> BoardFile {
    read_pcb_bytes("board", text.as_bytes().to_vec()).unwrap()
}

fn board(name: &str) -> BoardFile {
    read(&text_of(name))
}

/// The fixture without its root-level lists named in `heads`: a new object of such a kind has no list to copy.
fn without(name: &str, heads: &[&str]) -> BoardFile {
    let mut doc = Doc::parse(text_of(name)).unwrap();
    let src = doc.src().to_string();
    let items = doc.root_mut().unwrap().items_mut().unwrap();
    items.retain(|n| !heads.iter().any(|h| n.is(&src, h)));
    read(&doc.write())
}

fn dump(name: &str, text: &str) {
    if let Ok(dir) = std::env::var("TR_KICAD_DUMP") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            std::path::Path::new(&dir).join(format!("{name}.kicad_pcb")),
            text,
        )
        .unwrap();
    }
}

/// Lines of `b` that `a` does not hold (trimmed), in order.
fn new_lines(a: &str, b: &str) -> Vec<String> {
    let have: std::collections::HashSet<&str> = a.lines().map(str::trim).collect();
    b.lines()
        .map(str::trim)
        .filter(|l| !have.contains(l))
        .map(str::to_string)
        .collect()
}

/// The text with every run of white space as one blank: the same assertion for a file that writes several lists
/// per line and for one that writes one list per line.
fn flat(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("( ", "(")
        .replace(" )", ")")
}

/// Every id (`uuid` / `tstamp`) of the text occurs once.
fn ids_unique(text: &str) {
    let f = flat(text);
    let mut seen = std::collections::HashSet::new();
    for key in ["(uuid ", "(tstamp "] {
        for part in f.split(key).skip(1) {
            let id = part
                .split(')')
                .next()
                .unwrap()
                .trim_matches('"')
                .to_string();
            assert!(seen.insert(id.clone()), "the id {id} occurs twice");
        }
    }
    assert!(seen.len() > 10);
}

/// A second save of the saved board changes nothing: the file reads back as the board it was written from.
fn settled(text: &str) -> BoardFile {
    let again = read(text);
    let p = patch(&again, &again.board).unwrap();
    assert_eq!((p.changed, p.added, p.deleted), (0, 0, 0));
    assert_eq!(p.text, text);
    again
}

const SILK: Layer = Layer::Overlay(Side::Top);
const SILK_B: Layer = Layer::Overlay(Side::Bottom);
/// `Dwgs.User` (the reader's fixed table).
const DRAWINGS: Layer = Layer::Mechanical(3);

/// One new object of every kind the writer saves since Q-120 part 4.
fn add_all(ed: &mut BoardEditor) {
    let net = ed.board.net_by_name("/VOUT").map(|n| n.id);
    ed.add_tracks(
        &[(
            SILK,
            Point::new(mm(101.0), mm(-74.0)),
            Point::new(mm(105.0), mm(-74.0)),
            mm(0.2),
            None,
        )],
        "Place Line",
    );
    ed.add_arc(
        SILK,
        Point::new(mm(111.0), mm(-70.0)),
        mm(1.0),
        180.0,
        0.0,
        mm(0.2),
        None,
        "Place Arc",
    );
    ed.add_arc(
        DRAWINGS,
        Point::new(mm(120.0), mm(-70.0)),
        mm(1.25),
        0.0,
        360.0,
        mm(0.15),
        None,
        "Place Circle",
    );
    ed.add_arc(
        Layer::Copper(0),
        Point::new(mm(114.0), mm(-60.0)),
        mm(2.0),
        90.0,
        180.0,
        mm(0.25),
        net,
        "Place Arc",
    );
    let t = ed.add_text(
        SILK,
        Point::new(mm(101.0), mm(-60.0)),
        mm(1.2),
        mm(0.18),
        "Hello",
        "Place String",
    );
    ed.edit_with("Rotate", |b| b.text_mut(t).unwrap().rotation = 90.0);
    let t = ed.add_text(
        SILK_B,
        Point::new(mm(110.0), mm(-68.0)),
        mm(1.0),
        mm(0.15),
        "Back",
        "Place String",
    );
    ed.edit_with("Mirror", |b| b.text_mut(t).unwrap().mirrored = true);
    ed.add_region(
        SILK,
        &[
            Point::new(mm(122.0), mm(-52.0)),
            Point::new(mm(126.0), mm(-52.0)),
            Point::new(mm(126.0), mm(-55.0)),
        ],
        None,
        "Place Region",
    );
    ed.add_fill(
        Layer::Copper(0),
        Point::new(mm(122.0), mm(-58.0)),
        Point::new(mm(126.0), mm(-56.0)),
        "Place Fill",
    );
}

#[test]
fn new_graphics_of_every_kind_are_saved_in_the_files_own_dialect() {
    for name in DIALECTS {
        // with lists to copy (the fixture), and with none (the band's templates)
        // (a file without graphics and one without copper: no list to copy, the band's templates)
        for variant in ["", "_bare", "_nocopper"] {
            let bare = variant == "_bare";
            let f = match variant {
                "_bare" => without(
                    name,
                    &[
                        "gr_line",
                        "gr_arc",
                        "gr_circle",
                        "gr_rect",
                        "gr_poly",
                        "gr_text",
                    ],
                ),
                "_nocopper" => without(name, &["segment", "arc", "via"]),
                _ => board(name),
            };
            let mut ed = BoardEditor::new(f.board.clone());
            add_all(&mut ed);
            let mut more = 0;
            if variant == "_nocopper" {
                // the first track and the first via of the file: templates too
                let net = ed.board.net_by_name("GND").map(|n| n.id);
                let at = Point::new(mm(104.0), mm(-62.0));
                ed.add_tracks(
                    &[(
                        Layer::Copper(0),
                        at,
                        Point::new(mm(104.0), mm(-66.0)),
                        mm(0.3),
                        net,
                    )],
                    "Route",
                );
                ed.add_via(at, mm(0.8), mm(0.4), net, "Place Via");
                ed.add_via(
                    Point::new(mm(104.0), mm(-68.0)),
                    mm(0.8),
                    mm(0.4),
                    None,
                    "Place Via",
                );
                more = 3;
            }
            let p = patch(&f, &ed.board).unwrap_or_else(|w| panic!("{name}{variant}: {w:?}"));
            assert_eq!((p.changed, p.added, p.deleted), (0, 8 + more, 0), "{name}");
            assert!(p.notes.is_empty());
            dump(&format!("gfx_{name}{variant}"), &p.text);
            if more > 0 {
                let t = flat(&p.text);
                let (gnd, none) = if name == "board10" {
                    ("(net \"GND\")", "(net \"\")")
                } else {
                    ("(net 1)", "(net 0)")
                };
                assert!(
                    t.contains(&format!(
                        "(segment (start 104 62) (end 104 66) (width 0.3) (layer \"F.Cu\") {gnd}"
                    )),
                    "{name}: {t}"
                );
                assert!(
                    t.contains(&format!(
                        "(via (at 104 62) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") {gnd}"
                    )),
                    "{name}: {t}"
                );
                assert!(
                    t.contains(&format!(
                        "(via (at 104 68) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") {none}"
                    )),
                    "{name}: {t}"
                );
            }
            let t = flat(&p.text);
            let old = name == "board7";
            // the line: a graphic line with its width in the list's own place
            assert!(
                t.contains("(gr_line (start 101 74) (end 105 74) (stroke (width 0.2) (type solid)) (layer \"F.SilkS\")"),
                "{name} {bare}: {t}"
            );
            // the arc: start, middle and end point
            assert!(
                t.contains("(gr_arc (start 110 70) (mid 111 71) (end 112 70) (stroke (width 0.2) (type solid)) (layer \"F.SilkS\")"),
                "{name} {bare}"
            );
            // the full circle: centre and one point of it
            let none = if old || name == "board8" {
                "none"
            } else {
                "no"
            };
            assert!(
                t.contains(&format!("(gr_circle (center 120 70) (end 121.25 70) (stroke (width 0.15) (type solid)) (fill {none}) (layer \"Dwgs.User\")")),
                "{name} {bare}: {t}"
            );
            // the copper arc: a track arc on its net
            let net = match name {
                "board10" => "(net \"/VOUT\")",
                _ => "(net 3)",
            };
            assert!(
                t.contains(&format!("(arc (start 114 58) (mid 112.585786 58.585786) (end 112 60) (width 0.25) (layer \"F.Cu\") {net}")),
                "{name} {bare}: {t}"
            );
            // the texts: anchored at the model's own point
            let id = if old { "(tstamp " } else { "(uuid \"" };
            assert!(
                t.contains(&format!(
                    "(gr_text \"Hello\" (at 101 60 90) (layer \"F.SilkS\") {id}"
                )),
                "{name} {bare}: {t}"
            );
            assert!(t.contains(
                "(effects (font (size 1.2 1.2) (thickness 0.18)) (justify left bottom))"
            ));
            assert!(t.contains("(gr_text \"Back\" (at 110 68) (layer \"B.SilkS\")"));
            assert!(t.contains(
                "(effects (font (size 1 1) (thickness 0.15)) (justify left bottom mirror))"
            ));
            // the filled shapes: corner points, no line around them
            let solid = if old { "solid" } else { "yes" };
            assert!(
                t.contains(&format!("(gr_poly (pts (xy 122 52) (xy 126 52) (xy 126 55)) (stroke (width 0) (type solid)) (fill {solid}) (layer \"F.SilkS\")")),
                "{name} {bare}: {t}"
            );
            assert!(
                t.contains(&format!("(gr_rect (start 122 58) (end 126 56) (stroke (width 0) (type solid)) (fill {solid}) (layer \"F.Cu\")")),
                "{name} {bare}: {t}"
            );
            ids_unique(&p.text);
            // nothing of the file changed: every line of the original is still there, in order
            let orig = f.doc.write();
            let mut it = p.text.lines();
            for l in orig.lines() {
                assert!(it.any(|x| x == l), "{name}: the line {l:?} is gone");
            }
            let again = settled(&p.text);
            assert_eq!(again.board.texts().len(), f.board.texts().len() + 2);
            assert_eq!(again.board.arcs().len(), f.board.arcs().len() + 3);
            // the rectangle and the triangle read back as filled shapes
            assert_eq!(
                again
                    .board
                    .regions()
                    .iter()
                    .filter(|r| r.component.is_none())
                    .count(),
                f.board
                    .regions()
                    .iter()
                    .filter(|r| r.component.is_none())
                    .count()
                    + 2
            );
            // a text reads back where it was put, exactly
            let hello = again
                .board
                .texts()
                .iter()
                .find(|t| t.text == "Hello")
                .unwrap();
            assert_eq!(hello.position, Point::new(mm(101.0), mm(-60.0)));
            assert_eq!(
                (hello.height, hello.stroke_width, hello.rotation),
                (mm(1.2), mm(0.18), 90.0)
            );
        }
    }
}

/// A file older than 7.0 writes the line width of a graphic as a bare `(width …)` behind the layer.
#[test]
fn a_new_graphic_in_a_six_zero_file_has_the_bare_width() {
    let text = text_of("board7")
        .replace("(version 20221018)", "(version 20211014)")
        .replace(
            "\n    (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\")",
            " (layer \"Edge.Cuts\") (width 0.1)",
        )
        .replace(
            "\n    (stroke (width 0.1) (type solid)) (fill none) (layer \"Edge.Cuts\")",
            " (layer \"Edge.Cuts\") (width 0.1) (fill none)",
        )
        .replace(
            "\n    (stroke (width 0.15) (type solid)) (fill none) (layer \"Dwgs.User\")",
            " (layer \"Dwgs.User\") (width 0.15) (fill none)",
        )
        .replace(
            "\n      (stroke (width 0.1) (type solid)) (layer \"F.Fab\")",
            " (layer \"F.Fab\") (width 0.1)",
        );
    assert!(!text.contains("(stroke"));
    let mut doc = Doc::parse(text).unwrap();
    let src = doc.src().to_string();
    doc.root_mut().unwrap().items_mut().unwrap().retain(|n| {
        !["gr_line", "gr_arc", "gr_circle", "gr_rect"]
            .iter()
            .any(|h| n.is(&src, h))
    });
    let f = read(&doc.write());
    let mut ed = BoardEditor::new(f.board.clone());
    add_all(&mut ed);
    let p = patch(&f, &ed.board).unwrap();
    dump("gfx_board6_bare", &p.text);
    let t = flat(&p.text);
    assert!(
        t.contains("(gr_line (start 101 74) (end 105 74) (layer \"F.SilkS\") (width 0.2) (tstamp "),
        "{t}"
    );
    assert!(t.contains(
        "(gr_arc (start 110 70) (mid 111 71) (end 112 70) (layer \"F.SilkS\") (width 0.2) (tstamp "
    ));
    assert!(t.contains("(gr_circle (center 120 70) (end 121.25 70) (layer \"Dwgs.User\") (width 0.15) (fill none) (tstamp "));
    assert!(t.contains("(gr_poly (pts (xy 122 52) (xy 126 52) (xy 126 55)) (layer \"F.SilkS\") (width 0) (fill solid) (tstamp "));
    assert!(!t.contains("(stroke"));
    settled(&p.text);
}

fn find_track(b: &tr_model::Board, layer: Layer, start: Point) -> tr_model::TrackId {
    b.tracks()
        .iter()
        .find(|t| t.layer == layer && t.component.is_none() && t.start == start)
        .unwrap()
        .id
}

#[test]
fn an_edited_graphic_changes_only_its_own_arguments() {
    for name in DIALECTS {
        let f = board(name);
        let orig = f.doc.write();
        // the first outline line: wider, on another layer
        let mut ed = BoardEditor::new(f.board.clone());
        let line = find_track(
            &ed.board,
            Layer::Mechanical(1),
            Point::new(mm(100.0), mm(-50.0)),
        );
        ed.edit_with("Line", |b| {
            let t = b.track_mut(line).unwrap();
            t.width = mm(0.3);
            t.layer = DRAWINGS;
        });
        let p = patch(&f, &ed.board).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0));
        let lines = new_lines(&orig, &p.text);
        if name == "board7" {
            assert_eq!(
                lines,
                ["(stroke (width 0.3) (type solid)) (layer \"Dwgs.User\") (tstamp 30000000-0000-4000-8000-000000000041))"]
            );
        } else {
            // (the layer line is one the file already holds elsewhere)
            assert_eq!(lines, ["(width 0.3)"], "{name}");
            assert!(flat(&p.text).contains("(gr_line (start 100 50) (end 128 50) (stroke (width 0.3) (type solid)) (layer \"Dwgs.User\")"));
        }
        // the corner arc of the outline: another radius = its three points; the circle: another radius = its end
        let mut ed = BoardEditor::new(f.board.clone());
        let (arc, circle) = {
            let mut a = ed
                .board
                .arcs()
                .iter()
                .filter(|a| a.layer == Layer::Mechanical(1));
            let x = a.next().unwrap();
            let y = a.next().unwrap();
            if x.end_angle - x.start_angle < 359.0 {
                (x.id, y.id)
            } else {
                (y.id, x.id)
            }
        };
        ed.edit_with("Arc", |b| {
            let a = b.arc_mut(arc).unwrap();
            // the same quarter around another centre: start (127, 50), end (130, 53)
            a.center = Point::new(mm(127.0), mm(-53.0));
            a.radius = mm(3.0);
            // (the angles as read come from three rounded points: a fraction of a millidegree off the quarter)
            a.start_angle = 0.0;
            a.end_angle = 90.0;
            let c = b.arc_mut(circle).unwrap();
            c.radius = mm(2.0);
            c.width = mm(0.2);
        });
        let p = patch(&f, &ed.board).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (2, 0, 0), "{name}");
        dump(&format!("arc_{name}"), &p.text);
        let t = flat(&p.text);
        assert!(
            t.contains("(start 127 50) (mid 129.12132 50.87868) (end 130 53) (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\")")
                || t.contains("(start 130 53) (mid 129.12132 50.87868) (end 127 50) (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\")"),
            "{name}: {t}"
        );
        assert!(
            t.contains("(gr_circle (center 105 70) (end 107 70) (stroke (width 0.2) (type solid))"),
            "{name}: {t}"
        );
        settled(&p.text);
        // the unfilled rectangle is ONE list of four model lines: moved as a whole it is two number pairs
        let mut ed = BoardEditor::new(f.board.clone());
        let ids: Vec<ObjectId> = ed
            .board
            .tracks()
            .iter()
            .filter(|t| t.layer == DRAWINGS && t.component.is_none())
            .map(|t| ObjectId::from(t.id))
            .collect();
        assert_eq!(ids.len(), 4);
        ed.move_by(&ids, Point::new(mm(1.0), mm(-0.5)), "Move");
        let p = patch(&f, &ed.board).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0), "{name}");
        assert!(
            flat(&p.text).contains("(gr_rect (start 109 66.5) (end 113 68.5)"),
            "{name}"
        );
        settled(&p.text);
        // one of its edges alone: refused; all four deleted: the list leaves
        let mut ed = BoardEditor::new(f.board.clone());
        ed.move_by(&ids[..1], Point::new(mm(1.0), 0), "Move");
        let why = patch(&f, &ed.board).unwrap_err();
        assert!(
            why[0].contains("an edge of a gr_rect graphic was changed"),
            "{why:?}"
        );
        let mut ed = BoardEditor::new(f.board.clone());
        assert_eq!(ed.delete(&ids, "Delete"), 4);
        let p = patch(&f, &ed.board).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (0, 0, 1));
        assert!(!p.text.contains("gr_rect"));
    }
}

#[test]
fn an_edited_text_keeps_its_point() {
    for name in DIALECTS {
        let f = board(name);
        let orig = f.doc.write();
        let id = f
            .board
            .texts()
            .iter()
            .find(|t| t.text == "Tracetium")
            .unwrap()
            .id;
        let was = f.board.texts().get(id).unwrap().clone();
        // moved only: one number pair, as before
        let mut ed = BoardEditor::new(f.board.clone());
        ed.move_by(&[ObjectId::from(id)], Point::new(mm(2.0), mm(1.0)), "Move");
        let p = patch(&f, &ed.board).unwrap();
        let lines = new_lines(&orig, &p.text);
        assert_eq!(lines.len(), 1, "{name}: {lines:?}");
        assert!(lines[0].contains("(at 117 72"), "{name}: {lines:?}");
        // everything the list holds: another string, size, line width, angle, layer, mirrored. The file's anchor
        // is the middle of the text – the model's point (lower left corner) must stay where it is
        let mut ed = BoardEditor::new(f.board.clone());
        ed.edit_with("Text", |b| {
            let t = b.text_mut(id).unwrap();
            t.text = "Tracetium rev 2".into();
            t.height = mm(2.0);
            t.stroke_width = mm(0.3);
            t.rotation = 90.0;
            t.layer = SILK_B;
            t.mirrored = true;
        });
        let p = patch(&f, &ed.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0));
        dump(&format!("text_{name}"), &p.text);
        let t = flat(&p.text);
        assert!(
            t.contains("(gr_text \"Tracetium rev 2\" (at "),
            "{name}: {t}"
        );
        assert!(t.contains(" 90) (layer \"B.SilkS\")"), "{name}: {t}");
        assert!(
            t.contains("(effects (font (size 2 2) (thickness 0.3)) (justify mirror))"),
            "{name}: {t}"
        );
        let again = settled(&p.text);
        let now = again
            .board
            .texts()
            .iter()
            .find(|t| t.text == "Tracetium rev 2")
            .unwrap();
        let near = |a: Coord, b: Coord| (a - b).abs() <= 100;
        assert!(
            near(now.position.x, was.position.x) && near(now.position.y, was.position.y),
            "{name}: {:?} against {:?}",
            now.position,
            was.position
        );
        assert_eq!(
            (
                now.height,
                now.stroke_width,
                now.rotation,
                now.mirrored,
                now.layer
            ),
            (mm(2.0), mm(0.3), 90.0, true, SILK_B)
        );
        // mirror off again on the saved file: the (justify mirror) list leaves, nothing empty stays
        let mut ed = BoardEditor::new(again.board.clone());
        let id2 = now.id;
        ed.edit_with("Text", |b| b.text_mut(id2).unwrap().mirrored = false);
        let p2 = patch(&again, &ed.board).unwrap();
        assert!(
            flat(&p2.text).contains("(effects (font (size 2 2) (thickness 0.3))))"),
            "{name}"
        );
        settled(&p2.text);
        // a system font has no place yet: refused by name
        let mut ed = BoardEditor::new(f.board.clone());
        ed.edit_with("Font", |b| {
            b.text_mut(id).unwrap().font = tr_model::Font::TrueType {
                name: "Arial".into(),
                bold: false,
                italic: false,
            }
        });
        let why = patch(&f, &ed.board).unwrap_err();
        assert!(why[0].contains("text Tracetium: changed font"), "{why:?}");
    }
}

#[test]
fn an_edited_filled_shape_is_its_points() {
    for name in DIALECTS {
        let f = board(name);
        let mut ed = BoardEditor::new(f.board.clone());
        add_all(&mut ed);
        let saved = read(&patch(&f, &ed.board).unwrap().text);
        let orig = saved.doc.write();
        let (tri, rect) = {
            let mut r = saved
                .board
                .regions()
                .iter()
                .filter(|r| r.component.is_none());
            let a = r.next().unwrap();
            let b = r.next().unwrap();
            if a.shape.outer.len() == 3 {
                (a.id, b.id)
            } else {
                (b.id, a.id)
            }
        };
        let mut ed = BoardEditor::new(saved.board.clone());
        ed.edit_with("Shape", |b| {
            // a fourth corner for the triangle; the rectangle one millimetre wider, on the back
            let t = b.region_mut(tri).unwrap();
            t.shape
                .outer
                .vertices
                .push(tr_model::Vertex::line(Point::new(mm(122.0), mm(-55.0))));
            let r = b.region_mut(rect).unwrap();
            for v in r.shape.outer.vertices.iter_mut() {
                if v.p.x == mm(126.0) {
                    v.p.x = mm(127.0);
                }
            }
            r.layer = Layer::Copper(1);
        });
        let p = patch(&saved, &ed.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        assert_eq!((p.changed, p.added, p.deleted), (2, 0, 0));
        let lines = new_lines(&orig, &p.text);
        let t = flat(&p.text);
        assert!(
            t.contains("(pts (xy 122 52) (xy 126 52) (xy 126 55) (xy 122 55))"),
            "{name}: {t}"
        );
        assert!(
            t.contains("(gr_rect (start 122 58) (end 127 56)"),
            "{name}: {t}"
        );
        assert!(lines.len() <= 4, "{name}: {lines:?}");
        settled(&p.text);
        // a rectangle that is no longer one, a hole, a net: refused with a sentence each
        let mut ed = BoardEditor::new(saved.board.clone());
        ed.edit_with("Shape", |b| {
            b.region_mut(rect).unwrap().shape.outer.vertices[0].p.x += mm(0.5);
        });
        let why = patch(&saved, &ed.board).unwrap_err();
        assert!(
            why[0].contains("a filled rectangle that is no longer one"),
            "{why:?}"
        );
        let mut ed = BoardEditor::new(saved.board.clone());
        ed.edit_with("Shape", |b| {
            let n = b.net("GND");
            b.region_mut(tri).unwrap().net = Some(n);
        });
        let why = patch(&saved, &ed.board).unwrap_err();
        assert!(why[0].contains("changed kind, net or lock"), "{why:?}");
    }
}

/// The fixture with its zone filled the way the other program stores a fill: the word `yes` and one
/// `filled_polygon` list.
fn filled(name: &str) -> BoardFile {
    let text = text_of(name);
    let text = if name == "board7" {
        text.replace(
            "    (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))\n    (polygon\n      (pts\n        (xy 101 51)\n        (xy 116 51)\n        (xy 116 56)\n        (xy 101 56)\n      )\n    )\n",
            "    (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))\n    (polygon\n      (pts\n        (xy 101 51)\n        (xy 116 51)\n        (xy 116 56)\n        (xy 101 56)\n      )\n    )\n    (filled_polygon\n      (layer \"B.Cu\")\n      (pts\n        (xy 101.5 51.5)\n        (xy 115.5 51.5)\n        (xy 115.5 55.5)\n        (xy 101.5 55.5)\n      )\n    )\n",
        )
    } else {
        text.replace(
            "\t\t(fill\n\t\t\t(thermal_gap 0.5)",
            "\t\t(fill yes\n\t\t\t(thermal_gap 0.5)",
        )
        .replace(
            "\t\t(polygon\n\t\t\t(pts\n\t\t\t\t(xy 101 51) (xy 116 51) (xy 116 56) (xy 101 56)\n\t\t\t)\n\t\t)\n",
            "\t\t(polygon\n\t\t\t(pts\n\t\t\t\t(xy 101 51) (xy 116 51) (xy 116 56) (xy 101 56)\n\t\t\t)\n\t\t)\n\t\t(filled_polygon\n\t\t\t(layer \"B.Cu\")\n\t\t\t(pts\n\t\t\t\t(xy 101.5 51.5) (xy 115.5 51.5) (xy 115.5 55.5) (xy 101.5 55.5)\n\t\t\t)\n\t\t)\n",
        )
    };
    assert!(text.contains("(filled_polygon"), "{name}");
    assert!(flat(&text).contains("(fill yes (thermal_gap"), "{name}");
    read(&text)
}

#[test]
fn an_edited_zone_is_its_arguments_and_goes_out_unfilled() {
    for name in DIALECTS {
        let f = filled(name);
        let orig = f.doc.write();
        let zone = f.board.polygons().iter().next().unwrap().id;
        assert!(f.board.polygon(zone).unwrap().fill.is_some());
        // only a name: the stored fill still holds
        let mut ed = BoardEditor::new(f.board.clone());
        ed.edit_with("Zone", |b| {
            b.polygon_mut(zone).unwrap().name = "GND plane".into()
        });
        let p = patch(&f, &ed.board).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0));
        assert!(p.notes.is_empty());
        assert_eq!(new_lines(&orig, &p.text).len(), 1, "{name}");
        let t = flat(&p.text);
        assert!(
            t.contains(") (name \"GND plane\") (hatch edge 0.5)"),
            "{name}: {t}"
        );
        assert!(t.contains("(filled_polygon") && t.contains("(fill yes"));
        settled(&p.text);
        // the outline: one corner moved, one added
        let mut ed = BoardEditor::new(f.board.clone());
        ed.edit_with("Zone", |b| {
            let z = b.polygon_mut(zone).unwrap();
            z.outline.vertices[2].p = Point::new(mm(117.0), mm(-57.0));
            z.outline
                .vertices
                .push(tr_model::Vertex::line(Point::new(mm(100.5), mm(-53.5))));
        });
        let p = patch(&f, &ed.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0));
        assert_eq!(
            p.notes,
            ["1 zone must be filled again in KiCad (Edit › Fill All Zones)"]
        );
        dump(&format!("zone_outline_{name}"), &p.text);
        let t = flat(&p.text);
        assert!(
            t.contains(
                "(polygon (pts (xy 101 51) (xy 116 51) (xy 117 57) (xy 101 56) (xy 100.5 53.5)))"
            ),
            "{name}: {t}"
        );
        assert!(
            !t.contains("(filled_polygon") && !t.contains("(fill yes"),
            "{name}: {t}"
        );
        assert!(t.contains("(fill (thermal_gap 0.5)"));
        let again = settled(&p.text);
        assert!(again.board.polygons().iter().next().unwrap().fill.is_none());
        // net, layer, priority, clearance, minimum width, connection
        let mut ed = BoardEditor::new(f.board.clone());
        ed.edit_with("Zone", |b| {
            let n = b.net("VIN");
            let z = b.polygon_mut(zone).unwrap();
            z.net = Some(n);
            z.layer = Layer::Copper(0);
            z.settings.priority = 0;
            z.settings.clearance = Some(mm(0.4));
            z.settings.min_neck = mm(0.2);
            z.settings.connect = Some(ConnectStyle::Direct);
        });
        let p = patch(&f, &ed.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0));
        assert_eq!(p.notes.len(), 1);
        dump(&format!("zone_settings_{name}"), &p.text);
        let t = flat(&p.text);
        match name {
            "board10" => assert!(
                t.contains("(zone (net \"VIN\") (layer \"F.Cu\") (uuid"),
                "{t}"
            ),
            "board9" => assert!(
                t.contains("(zone (net 2) (net_name \"VIN\") (layer \"F.Cu\") (uuid"),
                "{t}"
            ),
            _ => assert!(
                t.contains("(zone (net 2) (net_name \"VIN\") (layer \"F.Cu\") (tstamp"),
                "{t}"
            ),
        }
        assert!(!t.contains("(priority"), "{name}");
        assert!(
            t.contains("(connect_pads yes (clearance 0.4)) (min_thickness 0.2)"),
            "{name}: {t}"
        );
        let again = settled(&p.text);
        let z = again.board.polygons().iter().next().unwrap();
        assert_eq!(
            (
                z.layer,
                z.settings.priority,
                z.settings.clearance,
                z.settings.min_neck,
                z.settings.connect
            ),
            (
                Layer::Copper(0),
                0,
                Some(mm(0.4)),
                mm(0.2),
                Some(ConnectStyle::Direct)
            )
        );
        assert_eq!(again.board.net_name(z.net), Some("VIN"));
        // back to a relief with other values and a priority again, no net: on the saved file
        let mut ed = BoardEditor::new(again.board.clone());
        let zid = z.id;
        ed.edit_with("Zone", |b| {
            let z = b.polygon_mut(zid).unwrap();
            z.net = None;
            z.settings.priority = 5;
            z.settings.connect = Some(ConnectStyle::Relief {
                conductor_width: mm(0.3),
                entries: 4,
                air_gap: mm(0.35),
            });
        });
        let p = patch(&again, &ed.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        dump(&format!("zone_relief_{name}"), &p.text);
        let t = flat(&p.text);
        assert!(
            t.contains("(priority 5) (connect_pads (clearance 0.4))"),
            "{name}: {t}"
        );
        assert!(
            t.contains("(thermal_gap 0.35) (thermal_bridge_width 0.3)"),
            "{name}: {t}"
        );
        if name == "board10" {
            assert!(t.contains("(zone (layer \"F.Cu\") (uuid"), "{t}");
        } else {
            assert!(
                t.contains("(zone (net 0) (net_name \"\") (layer \"F.Cu\")"),
                "{t}"
            );
        }
        settled(&p.text);
        // what the format has no place for is refused by name
        for (what, edit) in [
            (
                "a pour setting a KiCad zone does not store",
                Box::new(|z: &mut tr_model::Polygon| z.settings.remove_dead_copper = false)
                    as Box<dyn Fn(&mut tr_model::Polygon)>,
            ),
            (
                "shelved, locked or 'ignore violations'",
                Box::new(|z: &mut tr_model::Polygon| z.shelved = true),
            ),
            (
                "pad connection 'from the rules'",
                Box::new(|z: &mut tr_model::Polygon| z.settings.connect = None),
            ),
            (
                "its outline holds arcs",
                Box::new(|z: &mut tr_model::Polygon| {
                    z.outline.vertices[0].arc = Some(tr_model::ArcEdge {
                        center: Point::new(mm(108.0), mm(-51.0)),
                        ccw: true,
                    })
                }),
            ),
        ] {
            let mut ed = BoardEditor::new(f.board.clone());
            ed.edit_with("Zone", |b| edit(b.polygon_mut(zone).unwrap()));
            let why = patch(&f, &ed.board).unwrap_err();
            assert!(why[0].contains(what), "{name}: {why:?}");
        }
    }
}

#[test]
fn a_zone_on_two_layers_is_one_list() {
    for name in DIALECTS {
        let text = text_of(name)
            .replace(
                "(layer \"B.Cu\")\n\t\t(uuid \"30000000-0000-4000-8000-000000000061\")",
                "(layers \"F.Cu\" \"B.Cu\")\n\t\t(uuid \"30000000-0000-4000-8000-000000000061\")",
            )
            .replace(
                "(layer \"B.Cu\") (tstamp 30000000-0000-4000-8000-000000000061)",
                "(layers \"F.Cu\" \"B.Cu\") (tstamp 30000000-0000-4000-8000-000000000061)",
            );
        let f = read(&text);
        let ids: Vec<tr_model::PolygonId> = f.board.polygons().iter().map(|z| z.id).collect();
        assert_eq!(ids.len(), 2, "{name}");
        // both pours moved alike: one list changes
        let mut ed = BoardEditor::new(f.board.clone());
        ed.edit_with("Zone", |b| {
            for id in &ids {
                for v in b.polygon_mut(*id).unwrap().outline.vertices.iter_mut() {
                    v.p.x += mm(1.0);
                }
            }
        });
        let p = patch(&f, &ed.board).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0));
        assert!(flat(&p.text).contains("(xy 102 51) (xy 117 51) (xy 117 56) (xy 102 56)"));
        settled(&p.text);
        // one of them alone: refused
        let mut ed = BoardEditor::new(f.board.clone());
        ed.edit_with("Zone", |b| {
            b.polygon_mut(ids[0]).unwrap().outline.vertices[0].p.x += mm(1.0)
        });
        let why = patch(&f, &ed.board).unwrap_err();
        assert!(
            why[0].contains("its layers were edited differently"),
            "{why:?}"
        );
        // one of them deleted: its layer leaves the list (object ids of a fresh read differ: counted as removed)
        let mut ed = BoardEditor::new(f.board.clone());
        let top = f
            .board
            .polygons()
            .iter()
            .find(|z| z.layer == Layer::Copper(0))
            .unwrap()
            .id;
        assert_eq!(ed.delete(&[ObjectId::from(top)], "Delete"), 1);
        let p = patch(&f, &ed.board).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 1), "{name}");
        assert!(p.structural());
        let t = flat(&p.text);
        let z = &t[t.find("(zone").unwrap()..];
        assert!(
            z.contains("(layer \"B.Cu\")") && !z.contains("(layers"),
            "{name}: {z}"
        );
        let again = settled(&p.text);
        assert_eq!(again.board.polygons().len(), 1);
        // both deleted: the list leaves
        let mut ed = BoardEditor::new(f.board.clone());
        let all: Vec<ObjectId> = ids.iter().map(|i| ObjectId::from(*i)).collect();
        assert_eq!(ed.delete(&all, "Delete"), 2);
        let p = patch(&f, &ed.board).unwrap();
        assert_eq!((p.changed, p.added, p.deleted), (0, 0, 1));
        assert!(!p.text.contains("(zone"));
    }
}

#[test]
fn a_new_zone_is_a_copy_of_a_zone_of_the_file_or_the_bands_template() {
    for name in DIALECTS {
        for bare in [false, true] {
            let f = if bare {
                without(name, &["zone"])
            } else {
                filled(name)
            };
            let mut ed = BoardEditor::new(f.board.clone());
            let net = ed.board.net_by_name("GND").map(|n| n.id);
            let pts = [
                Point::new(mm(118.0), mm(-66.0)),
                Point::new(mm(128.0), mm(-66.0)),
                Point::new(mm(128.0), mm(-74.0)),
                Point::new(mm(118.0), mm(-74.0)),
            ];
            ed.add_polygon(
                Layer::Copper(0),
                &pts,
                net,
                "Top GND",
                |_, _| None,
                "Place Polygon Pour",
            );
            // a second one without a net, direct connection and a clearance of its own
            let z = ed.add_polygon(
                Layer::Copper(1),
                &pts,
                None,
                "",
                |_, _| None,
                "Place Polygon Pour",
            );
            ed.edit_with("Zone", |b| {
                let z = b.polygon_mut(z).unwrap();
                z.settings.connect = Some(ConnectStyle::Direct);
                z.settings.clearance = Some(mm(0.25));
                z.settings.min_neck = mm(0.3);
            });
            let p = patch(&f, &ed.board).unwrap_or_else(|w| panic!("{name} {bare}: {w:?}"));
            assert_eq!((p.changed, p.added, p.deleted), (0, 2, 0));
            assert_eq!(
                p.notes,
                ["2 zones must be filled again in KiCad (Edit › Fill All Zones)"]
            );
            dump(
                &format!("zone_new_{name}{}", if bare { "_bare" } else { "" }),
                &p.text,
            );
            let t = flat(&p.text);
            let first_priority = if bare { 0 } else { 3 };
            let prio = |n: u32| {
                if n == 0 {
                    String::new()
                } else {
                    format!(" (priority {n})")
                }
            };
            let head = match name {
                "board10" => "(zone (net \"GND\") (layer \"F.Cu\") (uuid \"",
                "board9" => "(zone (net 1) (net_name \"GND\") (layer \"F.Cu\") (uuid \"",
                _ => "(zone (net 1) (net_name \"GND\") (layer \"F.Cu\") (tstamp ",
            };
            assert!(t.contains(head), "{name} {bare}: {t}");
            assert!(
                t.contains(&format!(
                    ") (name \"Top GND\") (hatch edge 0.5){} (connect_pads (clearance 0))",
                    prio(first_priority)
                )),
                "{name} {bare}: {t}"
            );
            let head = match name {
                "board10" => "(zone (layer \"B.Cu\") (uuid \"",
                "board9" => "(zone (net 0) (net_name \"\") (layer \"B.Cu\") (uuid \"",
                _ => "(zone (net 0) (net_name \"\") (layer \"B.Cu\") (tstamp ",
            };
            assert!(t.contains(head), "{name} {bare}: {t}");
            assert!(
                t.contains(&format!(
                    "(hatch edge 0.5){} (connect_pads yes (clearance 0.25)) (min_thickness 0.3)",
                    prio(first_priority + 1)
                )),
                "{name} {bare}: {t}"
            );
            assert_eq!(
                t.matches("(xy 118 66) (xy 128 66) (xy 128 74) (xy 118 74)")
                    .count(),
                2
            );
            // the copies carry no fill of the zone they were copied from
            assert_eq!(t.matches("(filled_polygon").count(), usize::from(!bare));
            ids_unique(&p.text);
            let again = settled(&p.text);
            assert_eq!(again.board.polygons().len(), f.board.polygons().len() + 2);
        }
    }
}

#[test]
fn what_a_board_file_cannot_hold_is_refused_by_name() {
    let f = board("board7");
    // the board shape changed in the model alone (no Edge.Cuts graphic changed)
    let mut ed = BoardEditor::new(f.board.clone());
    ed.edit_with("Shape", |b| {
        b.outline_rect(tr_model::units::Rect::new(
            Point::new(mm(100.0), mm(-80.0)),
            Point::new(mm(130.0), mm(-50.0)),
        ));
    });
    let why = patch(&f, &ed.board).unwrap_err();
    assert!(why[0].contains("the board shape was changed"), "{why:?}");
    // a region with a net, a text in a system font, a free pad
    let mut ed = BoardEditor::new(f.board.clone());
    let net = ed.board.net_by_name("GND").map(|n| n.id);
    ed.add_region(
        Layer::Copper(0),
        &[
            Point::new(mm(122.0), mm(-52.0)),
            Point::new(mm(126.0), mm(-52.0)),
            Point::new(mm(126.0), mm(-55.0)),
        ],
        net,
        "Place Region",
    );
    let t = ed.add_text(
        SILK,
        Point::new(mm(101.0), mm(-60.0)),
        mm(1.0),
        mm(0.15),
        "Arial",
        "Place String",
    );
    ed.edit_with("Font", |b| {
        b.text_mut(t).unwrap().font = tr_model::Font::TrueType {
            name: "Arial".into(),
            bold: false,
            italic: false,
        }
    });
    ed.edit_with("Pad", |b| {
        let like = b.board().pads().iter().next().unwrap().clone();
        b.add_pad_like(&like, Point::new(mm(105.0), mm(-65.0)), "X");
    });
    let why = patch(&f, &ed.board).unwrap_err();
    assert!(
        why.iter()
            .any(|w| w.contains("a new filled shape: a region with a net")),
        "{why:?}"
    );
    assert!(
        why.iter()
            .any(|w| w.contains("a new text Arial: a system font")),
        "{why:?}"
    );
    // a line on a layer the file's table does not have
    let mut ed = BoardEditor::new(f.board.clone());
    ed.add_tracks(
        &[(
            Layer::Mechanical(40),
            Point::new(0, 0),
            Point::new(mm(1.0), 0),
            mm(0.1),
            None,
        )],
        "Place Line",
    );
    let why = patch(&f, &ed.board).unwrap_err();
    assert!(
        why[0].contains("a new line: moved to a layer the file does not have"),
        "{why:?}"
    );
}

// ---- Q-120 part 4c: new nets, pad nets, a footprint copied from a footprint of the file

fn pad_of(b: &tr_model::Board, designator: &str, name: &str) -> tr_model::PadId {
    let c = b.component_by_designator(designator).unwrap().id;
    b.pads_of(c).find(|p| p.name == name).unwrap().id
}

#[test]
fn a_net_the_table_lacks_gets_a_row_and_pads_change_their_net() {
    for name in DIALECTS {
        let f = board(name);
        let orig = f.doc.write();
        let mut ed = BoardEditor::new(f.board.clone());
        let (r1_1, r2_2, slot) = (
            pad_of(&ed.board, "R1", "1"),
            pad_of(&ed.board, "R2", "2"),
            pad_of(&ed.board, "H1", ""),
        );
        ed.edit_with("Nets", |b| {
            let n = b.net("NEW_NET");
            let unused = b.net("NOT_USED");
            let _ = unused;
            b.add_track(
                Layer::Copper(0),
                Point::new(mm(104.0), mm(-62.0)),
                Point::new(mm(104.0), mm(-66.0)),
                mm(0.3),
                Some(n),
            );
            // R1.1 from VIN to the new net, R2.2 loses its net
            b.pad_mut(r1_1).unwrap().net = Some(n);
            b.pad_mut(r2_2).unwrap().net = None;
        });
        let p = patch(&f, &ed.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        dump(&format!("nets_{name}"), &p.text);
        let t = flat(&p.text);
        let numbered = name != "board10";
        // one table row (the net nothing uses gets none); the track; the two pad lists
        assert_eq!(
            (p.changed, p.added, p.deleted),
            (2, 1 + usize::from(numbered), 0),
            "{name}"
        );
        if numbered {
            assert!(
                t.contains("(net 3 \"/VOUT\") (net 4 \"NEW_NET\") (footprint"),
                "{name}: {t}"
            );
            assert!(!t.contains("NOT_USED"));
            assert!(
                t.contains("(end 104 66) (width 0.3) (layer \"F.Cu\") (net 4)"),
                "{name}"
            );
            assert!(
                t.contains("(roundrect_rratio 0.25) (net 4 \"NEW_NET\")"),
                "{name}: {t}"
            );
            assert_eq!(t.matches("(net 1 \"GND\")").count(), 3, "{name}: {t}");
        } else {
            assert!(
                t.contains("(end 104 66) (width 0.3) (layer \"F.Cu\") (net \"NEW_NET\")"),
                "{name}"
            );
            assert!(
                t.contains("(roundrect_rratio 0.25) (net \"NEW_NET\")"),
                "{name}: {t}"
            );
            assert_eq!(t.matches("(net \"GND\")").count(), 3, "{name}: {t}");
        }
        // only the pad lists, the row and the track differ (a file with one list per line: a few lines each)
        let lines = new_lines(&orig, &p.text);
        assert!(
            lines.len() <= if name == "board7" { 6 } else { 9 },
            "{name}: {lines:?}"
        );
        let again = settled(&p.text);
        let net_of = |d: &str, n: &str| {
            again
                .board
                .net_name(again.board.pad(pad_of(&again.board, d, n)).unwrap().net)
                .map(str::to_string)
        };
        assert_eq!(net_of("R1", "1").as_deref(), Some("NEW_NET"));
        assert_eq!(net_of("R2", "2"), None);
        // a pad without a net list gains one: the list comes in front of the pad's id
        let mut ed2 = BoardEditor::new(again.board.clone());
        let r2_2b = pad_of(&ed2.board, "R2", "2");
        ed2.edit_with("Net", |b| {
            let n = b.net("NEW_NET");
            b.pad_mut(r2_2b).unwrap().net = Some(n);
        });
        let p2 = patch(&again, &ed2.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        assert_eq!((p2.changed, p2.added, p2.deleted), (1, 0, 0), "{name}");
        dump(&format!("nets2_{name}"), &p2.text);
        let t2 = flat(&p2.text);
        if numbered {
            assert!(
                t2.contains("(layers \"B.Cu\" \"B.Paste\" \"B.Mask\") (roundrect_rratio 0.25) (net 4 \"NEW_NET\") (tstamp 30000000-0000-4000-8000-000000000017)")
                    || t2.contains("(roundrect_rratio 0.25) (net 4 \"NEW_NET\") (uuid \"30000000-0000-4000-8000-000000000017\")"),
                "{name}: {t2}"
            );
        } else {
            assert!(
                t2.contains("(roundrect_rratio 0.25) (net \"NEW_NET\") (uuid \"30000000-0000-4000-8000-000000000017\")"),
                "{name}: {t2}"
            );
        }
        settled(&p2.text);
        // an unplated hole carries no net in this format (the other program drops it): refused by name
        let mut ed3 = BoardEditor::new(f.board.clone());
        ed3.edit_with("Net", |b| {
            let gnd = b.net("GND");
            b.pad_mut(slot).unwrap().net = Some(gnd);
        });
        let why = patch(&f, &ed3.board).unwrap_err();
        assert!(
            why[0].contains("footprint H1: pad : an unplated hole carries no net"),
            "{why:?}"
        );
        // anything else of a footprint's own pad stays refused
        let mut ed = BoardEditor::new(f.board.clone());
        ed.edit_with("Pad", |b| b.pad_mut(r1_1).unwrap().name = "A".into());
        let why = patch(&f, &ed.board).unwrap_err();
        assert!(why[0].contains("one of its own pads"), "{why:?}");
    }
}

/// A copy of `designator` (the editor's own copy and paste), `d` beside it, under the reference `new`.
fn duplicate(ed: &mut BoardEditor, designator: &str, d: Point, new: &str) -> tr_model::ComponentId {
    let id = ed.board.component_by_designator(designator).unwrap().id;
    let clip = ed.copy(&[ObjectId::from(id)]);
    let before: std::collections::HashSet<u64> =
        ed.board.components().iter().map(|c| c.id.0).collect();
    ed.paste(&clip, d, "Paste");
    let copy = ed
        .board
        .components()
        .iter()
        .find(|c| !before.contains(&c.id.0))
        .unwrap()
        .id;
    ed.edit_with("Designator", |b| {
        b.component_mut(copy).unwrap().designator = new.into();
    });
    copy
}

#[test]
fn a_new_footprint_is_a_copy_of_a_footprint_of_the_file() {
    for name in DIALECTS {
        let f = board(name);
        let orig = f.doc.write();
        let mut ed = BoardEditor::new(f.board.clone());
        // R1 (front, 90°) once more 6 mm to the right; J1 once more, turned a quarter and put on the back (the file
        // has no J1-like footprint there: the measured flip of the list)
        let r9 = duplicate(&mut ed, "R1", Point::new(mm(6.0), 0), "R9");
        let j9 = duplicate(&mut ed, "J1", Point::new(mm(4.0), mm(-12.0)), "J9");
        assert!(ed.rotate_by(&[ObjectId::from(j9)], 90.0, "Rotate"));
        assert!(ed.flip_by(&[ObjectId::from(j9)], "Flip"));
        let p = patch(&f, &ed.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        assert_eq!((p.changed, p.added, p.deleted), (0, 2, 0), "{name}");
        dump(&format!("footprints_{name}"), &p.text);
        // every line of the original is still there, in order
        let mut it = p.text.lines();
        for l in orig.lines() {
            assert!(it.any(|x| x == l), "{name}: the line {l:?} is gone");
        }
        ids_unique(&p.text);
        let t = flat(&p.text);
        assert_eq!(t.matches("(footprint \"syn:R_0603\"").count(), 3, "{name}");
        assert_eq!(
            t.matches("(footprint \"syn:PinHeader_1x02\"").count(),
            2,
            "{name}"
        );
        // (the editor's paste leaves the copy a fraction of a nanometre off the whole millimetre)
        assert!(
            t.contains("(at 116 60 90)") || t.contains("(at 116.000001 60 90)"),
            "{name}: {t}"
        );
        assert!(t.contains("\"R9\"") && t.contains("\"J9\""), "{name}");
        let again = settled(&p.text);
        for (id, d) in [(r9, "R9"), (j9, "J9")] {
            let (a, b) = (
                ed.board.component(id).unwrap(),
                again.board.component_by_designator(d).unwrap(),
            );
            assert_eq!((a.side, &a.comment), (b.side, &b.comment), "{name} {d}");
            // (the editor's paste leaves the copy off the file's nanometre grid: within half a nanometre)
            assert!(
                (a.position.x - b.position.x).abs() <= 50
                    && (a.position.y - b.position.y).abs() <= 50,
                "{name} {d}: {:?} against {:?}",
                a.position,
                b.position
            );
            assert!(
                (a.rotation - b.rotation).rem_euclid(360.0) < 1e-9,
                "{name} {d}"
            );
            let (pa, pb): (Vec<_>, Vec<_>) = (
                ed.board.pads_of(a.id).collect(),
                again.board.pads_of(b.id).collect(),
            );
            assert_eq!(pa.len(), pb.len());
            for (x, y) in pa.iter().zip(&pb) {
                assert!(
                    (x.position.x - y.position.x).abs() <= 105
                        && (x.position.y - y.position.y).abs() <= 105,
                    "{name} {d}.{}: {:?} against {:?}",
                    x.name,
                    x.position,
                    y.position
                );
                assert_eq!(
                    ed.board.net_name(x.net),
                    again.board.net_name(y.net),
                    "{name} {d}.{}",
                    x.name
                );
            }
        }
        // the back copy of J1 is a footprint of the back
        assert_eq!(
            again.board.component_by_designator("J9").unwrap().side,
            Side::Bottom
        );
        // a footprint the file holds no list of: refused by name
        let mut ed = BoardEditor::new(f.board.clone());
        let x = duplicate(&mut ed, "R1", Point::new(mm(6.0), 0), "R9");
        ed.edit_with("Footprint", |b| {
            b.component_mut(x).unwrap().footprint = "R_0805".into()
        });
        let why = patch(&f, &ed.board).unwrap_err();
        assert!(
            why[0].contains(
                "footprint R9 (syn:R_0805): no footprint of that name in the file to copy"
            ),
            "{why:?}"
        );
    }
}
