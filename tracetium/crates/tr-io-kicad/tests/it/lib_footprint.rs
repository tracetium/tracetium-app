//! Footprints from a library file (QUEUE Q-120 part 5, `pcb_lib` + `pcb_write::patch_with`) in the three writing
//! dialects of the fixtures (`board7`: 7.0, `board9`: 9.0, `board10`: 10.0): a library footprint placed on the
//! top side, on the bottom side and turned is saved from the LIBRARY's list and reads back with the library's pads
//! and graphics, the given reference, value, pad nets and link to its symbol; what cannot be placed is refused by
//! a sentence; a link changed alone is one line of the file. With `TR_KICAD_DUMP=<folder>` every saved board is
//! also written there for the other program's command-line tools (black-box proof, see `fixtures/SOURCE.md`).

use tr_edit::BoardEditor;
use tr_io_kicad::pcb_lib;
use tr_io_kicad::pcb_read::{read_pcb_bytes, BoardFile};
use tr_io_kicad::pcb_write::{patch, patch_with};
use tr_model::units::{mm, Point};
use tr_model::{ComponentId, Side, TextRole};

const DIALECTS: [&str; 3] = ["board7", "board9", "board10"];

/// `C_0603` as a 7.0 library file spells a footprint: a description, two texts, a silk line, a fab rectangle and
/// two pads. No footprint of the fixture boards has this name, this description or a rectangle – a saved board
/// that shows them took them from this text.
const LIB7: &str = r#"(footprint "C_0603" (version 20221018) (generator pcbnew)
  (layer "F.Cu")
  (descr "Capacitor 0603")
  (attr smd)
  (fp_text reference "REF**" (at 0 -1.43) (layer "F.SilkS")
      (effects (font (size 1 1) (thickness 0.15)))
    (tstamp 40000000-0000-4000-8000-000000000001)
  )
  (fp_text value "C_0603" (at 0 1.43) (layer "F.Fab")
      (effects (font (size 1 1) (thickness 0.15)))
    (tstamp 40000000-0000-4000-8000-000000000002)
  )
  (fp_line (start -0.24 -0.52) (end 0.24 -0.52)
    (stroke (width 0.12) (type solid)) (layer "F.SilkS") (tstamp 40000000-0000-4000-8000-000000000003))
  (fp_rect (start -0.8 -0.4) (end 0.8 0.4)
    (stroke (width 0.1) (type solid)) (fill none) (layer "F.Fab") (tstamp 40000000-0000-4000-8000-000000000004))
  (pad "1" smd roundrect (at -0.775 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25) (tstamp 40000000-0000-4000-8000-000000000005))
  (pad "2" smd roundrect (at 0.775 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25) (tstamp 40000000-0000-4000-8000-000000000006))
)
"#;

/// The same footprint in the one-list-per-line dialect (8.0 and newer); `head` = the lines between the name and
/// `layer` (format version, generator, generator version), `pad_x` = half the pad pitch.
fn lib_tabs(head: &str, pad_x: &str) -> String {
    let text = |kind: &str, value: &str, y: &str, layer: &str, n: u8| {
        format!(
            "\t(property \"{kind}\" \"{value}\"\n\t\t(at 0 {y} 0)\n\t\t(layer \"{layer}\")\n\t\t(uuid \"40000000-0000-4000-8000-00000000000{n}\")\n\t\t(effects\n\t\t\t(font\n\t\t\t\t(size 1 1)\n\t\t\t\t(thickness 0.15)\n\t\t\t)\n\t\t)\n\t)\n"
        )
    };
    let pad = |name: &str, x: &str, n: u8| {
        format!(
            "\t(pad \"{name}\" smd roundrect\n\t\t(at {x} 0)\n\t\t(size 0.9 0.95)\n\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")\n\t\t(roundrect_rratio 0.25)\n\t\t(uuid \"40000000-0000-4000-8000-00000000000{n}\")\n\t)\n"
        )
    };
    let mut s =
        format!("(footprint \"C_0603\"\n{head}\t(layer \"F.Cu\")\n\t(descr \"Capacitor 0603\")\n");
    s += &text("Reference", "REF**", "-1.43", "F.SilkS", 1);
    s += &text("Value", "C_0603", "1.43", "F.Fab", 2);
    s += "\t(attr smd)\n";
    s += "\t(fp_line\n\t\t(start -0.24 -0.52)\n\t\t(end 0.24 -0.52)\n\t\t(stroke\n\t\t\t(width 0.12)\n\t\t\t(type solid)\n\t\t)\n\t\t(layer \"F.SilkS\")\n\t\t(uuid \"40000000-0000-4000-8000-000000000003\")\n\t)\n";
    s += "\t(fp_rect\n\t\t(start -0.8 -0.4)\n\t\t(end 0.8 0.4)\n\t\t(stroke\n\t\t\t(width 0.1)\n\t\t\t(type solid)\n\t\t)\n\t\t(fill no)\n\t\t(layer \"F.Fab\")\n\t\t(uuid \"40000000-0000-4000-8000-000000000004\")\n\t)\n";
    s += &pad("1", &format!("-{pad_x}"), 5);
    s += &pad("2", pad_x, 6);
    s += "\t(embedded_fonts no)\n)\n";
    s
}

/// The header lines a board of the fixture carries behind `(kicad_pcb` – a library file of the same release
/// carries the same three behind its name.
fn head_of(name: &str) -> String {
    text_of(name)
        .lines()
        .skip(1)
        .take_while(|l| {
            let t = l.trim_start();
            t.starts_with("(version") || t.starts_with("(generator")
        })
        .map(|l| format!("{l}\n"))
        .collect()
}

fn lib_pads(name: &str, pad_x: &str) -> String {
    if name == "board7" {
        LIB7.replace("0.775", pad_x)
    } else {
        lib_tabs(&head_of(name), pad_x)
    }
}

fn lib(name: &str) -> String {
    lib_pads(name, "0.775")
}

fn text_of(name: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
        .join("board.kicad_pcb");
    std::fs::read_to_string(p).unwrap()
}

fn read(text: &str) -> BoardFile {
    read_pcb_bytes("board", text.as_bytes().to_vec()).unwrap()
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

/// What one placement asks for.
struct Want {
    designator: &'static str,
    value: &'static str,
    at: Point,
    side: Side,
    turn: f64,
    nets: [&'static str; 2],
    link: &'static str,
}

/// Place library footprint `lib_text` the way the change order does: the library's model (the board reader's view
/// of the library list with the reference and value in place), moved, flipped, turned, pad nets by pad name, the
/// link.
fn place(ed: &mut BoardEditor, f: &BoardFile, lib_text: &str, w: &Want) -> ComponentId {
    let (lb, lc) =
        pcb_lib::footprint_with_texts(f, lib_text, "syn", w.designator, w.value).unwrap();
    let fp = tr_conn::sync::Footprint::from_board_with_texts(&lb, lc).unwrap();
    assert!(fp.own_texts);
    ed.edit_with("Place from library", |b| {
        let mut comp = fp.component.clone();
        comp.designator = w.designator.into();
        comp.comment = w.value.into();
        let id = b.add_component_copy(&comp, &fp.parts);
        let texts: Vec<(tr_model::TextId, TextRole)> = b
            .board()
            .texts()
            .iter()
            .filter(|t| t.component == Some(id))
            .map(|t| (t.id, t.role))
            .collect();
        for (t, role) in texts {
            let new = match role {
                TextRole::Designator => w.designator,
                TextRole::Comment => w.value,
                _ => continue,
            };
            b.text_mut(t).unwrap().text = new.into();
        }
        b.translate(id, w.at);
        if w.side == Side::Bottom {
            b.flip_component(id, w.at.x);
        }
        if w.turn != 0.0 {
            b.rotate_component(id, w.at, w.turn);
        }
        let pads: Vec<(tr_model::PadId, String)> = b
            .board()
            .pads_of(id)
            .map(|p| (p.id, p.name.clone()))
            .collect();
        for (p, name) in pads {
            let net = b.net(w.nets[if name == "1" { 0 } else { 1 }]);
            b.pad_mut(p).unwrap().net = Some(net);
        }
        let c = b.component_mut(id).unwrap();
        c.source.get_or_insert_with(Default::default).unique_id = w.link.into();
        id
    })
}

/// Everything of component `designator` a save must keep, as text: place, side, angle, names, link, pads (place,
/// size, layer, net), graphics and texts.
fn picture(b: &tr_model::Board, designator: &str) -> Vec<String> {
    let c = b
        .component_by_designator(designator)
        .unwrap_or_else(|| panic!("no component {designator}"));
    let mut v = vec![format!(
        "{} {}:{} at {:?} {:?} {} value {:?} link {:?}",
        c.designator,
        c.library,
        c.footprint,
        c.position,
        c.side,
        c.rotation.rem_euclid(360.0),
        c.comment,
        c.source.as_ref().map(|s| s.unique_id.as_str())
    )];
    let mut pads: Vec<String> = b
        .pads_of(c.id)
        .map(|p| {
            format!(
                "pad {} at {:?} turn {} {:?} net {:?}",
                p.name,
                p.position,
                // a roundrect looks the same after half a turn; the file may spell a back-side pad that way
                p.rotation.rem_euclid(180.0),
                p.stack,
                p.net.and_then(|n| b.net(n)).map(|n| n.name.as_str())
            )
        })
        .collect();
    pads.sort();
    v.extend(pads);
    let mut lines: Vec<String> = b
        .tracks()
        .iter()
        .filter(|t| t.component == Some(c.id))
        .map(|t| {
            let (a, z) = if (t.start.x, t.start.y) <= (t.end.x, t.end.y) {
                (t.start, t.end)
            } else {
                (t.end, t.start)
            };
            format!("line {:?} {a:?} {z:?} {}", t.layer, t.width)
        })
        .collect();
    lines.sort();
    v.extend(lines);
    let mut texts: Vec<String> = b
        .texts()
        .iter()
        .filter(|t| t.component == Some(c.id))
        .filter(|t| matches!(t.role, TextRole::Designator | TextRole::Comment))
        .map(|t| {
            format!(
                "text {:?} {:?} {:?} {:?}",
                t.role, t.text, t.position, t.layer
            )
        })
        .collect();
    texts.sort();
    v.extend(texts);
    v
}

fn wants() -> [Want; 3] {
    [
        Want {
            designator: "C7",
            value: "100n",
            at: Point::new(mm(104.0), mm(-66.0)),
            side: Side::Top,
            turn: 0.0,
            nets: ["VIN", "GND"],
            link: "\\50000000-0000-4000-8000-000000000007",
        },
        Want {
            designator: "C8",
            value: "1u",
            at: Point::new(mm(114.0), mm(-68.0)),
            side: Side::Bottom,
            turn: 0.0,
            nets: ["/VOUT", "GND"],
            link: "\\50000000-0000-4000-8000-0000000000aa\\50000000-0000-4000-8000-000000000008",
        },
        Want {
            designator: "C9",
            value: "22p",
            at: Point::new(mm(122.0), mm(-55.0)),
            side: Side::Top,
            turn: 90.0,
            nets: ["NEW_NET", "GND"],
            link: "\\50000000-0000-4000-8000-000000000009",
        },
    ]
}

#[test]
fn a_library_footprint_placed_top_bottom_and_turned_is_saved_from_the_library_and_reads_back() {
    let wants = wants();
    for name in DIALECTS {
        let f = read(&text_of(name));
        let orig = f.doc.write();
        let lib_text = lib(name);
        let mut ed = BoardEditor::new(f.board.clone());
        for w in &wants {
            place(&mut ed, &f, &lib_text, w);
        }
        let library =
            |nick: &str, fp: &str| (nick == "syn" && fp == "C_0603").then(|| lib_text.clone());
        let p = patch_with(&f, &ed.board, &library).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        dump(&format!("library_{name}"), &p.text);
        // 10.0 names a net at its pads: no table, so no row for NEW_NET
        let rows = usize::from(name != "board10");
        assert_eq!(
            (p.changed, p.added, p.deleted),
            (0, 3 + rows, 0),
            "{name}: 3 footprints (and the row of NEW_NET)"
        );
        // every line of the original is still there, in order
        let mut it = p.text.lines();
        for l in orig.lines() {
            assert!(it.any(|x| x == l), "{name}: the line {l:?} is gone");
        }
        // from the library: its name with the nickname, its description, its rectangle; no placeholder, no
        // library header inside the board
        assert_eq!(
            p.text.matches("(footprint \"syn:C_0603\"").count(),
            3,
            "{name}"
        );
        assert_eq!(
            p.text.matches("(descr \"Capacitor 0603\")").count(),
            3,
            "{name}"
        );
        assert_eq!(p.text.matches("(fp_rect").count(), 3, "{name}");
        assert!(!p.text.contains("REF**"), "{name}");
        assert_eq!(p.text.matches("(version ").count(), 1, "{name}");
        assert_eq!(p.text.matches("(generator ").count(), 1, "{name}");
        for w in &wants {
            let path = format!("(path \"{}\")", w.link.replace('\\', "/"));
            assert_eq!(p.text.matches(&path).count(), 1, "{name}: {path}");
        }
        // ids: the library's are not repeated
        let mut ids: Vec<&str> = p
            .text
            .split(['(', ')'])
            .filter_map(|l| {
                l.strip_prefix("uuid ")
                    .or_else(|| l.strip_prefix("tstamp "))
            })
            .map(|s| s.trim().trim_matches('"'))
            .collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "{name}: an id twice");
        // read back: what was placed, to the last pad
        let back = read(&p.text);
        for w in &wants {
            assert_eq!(
                picture(&back.board, w.designator),
                picture(&ed.board, w.designator),
                "{name}: {}",
                w.designator
            );
            let c = back.board.component_by_designator(w.designator).unwrap();
            assert_eq!((c.side, c.position), (w.side, w.at), "{name}");
            assert_eq!(c.source.as_ref().unwrap().unique_id, w.link, "{name}");
            assert_eq!(back.board.pads_of(c.id).count(), 2, "{name}");
            // the rectangle of the library is four lines of the model, the silk line a fifth
            assert_eq!(
                back.board
                    .tracks()
                    .iter()
                    .filter(|t| t.component == Some(c.id))
                    .count(),
                5,
                "{name}: {}",
                w.designator
            );
        }
        // the footprints of the file are what they were
        for d in ["R1", "R2", "J1", "H1"] {
            assert_eq!(picture(&back.board, d), picture(&f.board, d), "{name}: {d}");
        }
        // a second save of the read-back board changes nothing
        let again = patch(&back, &back.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        assert_eq!(again.text, p.text, "{name}");
    }
}

#[test]
fn what_cannot_be_placed_from_a_library_is_refused_by_a_sentence() {
    // a library written by a newer release than the board
    let f7 = read(&text_of("board7"));
    for newer in ["board9", "board10"] {
        let e = pcb_lib::footprint(&f7, &lib(newer), "syn").unwrap_err();
        assert!(
            e.starts_with("the footprint library was written by a newer KiCad (format ")
                && e.ends_with(
                    "than this board (format 20221018) – save the board in that KiCad first"
                ),
            "{e}"
        );
    }
    let f9 = read(&text_of("board9"));
    let e = pcb_lib::footprint(&f9, &lib("board10"), "syn").unwrap_err();
    assert!(e.contains("newer KiCad"), "{e}");
    // a file of release 5 or older, and a file that is no footprint
    let e = pcb_lib::footprint(
        &f7,
        "(module C_0603 (layer F.Cu) (tedit 5A0FFFFF))\n",
        "syn",
    )
    .unwrap_err();
    assert_eq!(
        e,
        "the footprint file was written by KiCad 5 or older – save the library in KiCad 6 or newer first"
    );
    // an arc given by its centre, an end and an angle (library files of before release 6.0): releases 9.0 and
    // 10.0 load no board that holds one (MEASURED, fixtures/SOURCE.md) – refused there, placed on a 7.0 board
    let old_arc = LIB7.replace("(version 20221018)", "(version 20210126)").replace(
        "  (pad \"1\"",
        "  (fp_arc (start 0 0) (end 0.5 0) (angle -90) (layer \"F.SilkS\") (width 0.12) (tstamp 40000000-0000-4000-8000-000000000007))\n  (pad \"1\"",
    );
    assert!(old_arc.contains("(angle -90)"));
    for newer in ["board9", "board10"] {
        let e = pcb_lib::footprint(&read(&text_of(newer)), &old_arc, "syn").unwrap_err();
        assert_eq!(
            e,
            "the footprint file gives an arc by its angle (a form of before release 6.0) and a board of release 9.0 or newer cannot hold one – save the library in a current release first",
            "{newer}"
        );
        // the same file without the arc is placed there
        assert!(
            pcb_lib::footprint(&read(&text_of(newer)), LIB7, "syn").is_ok(),
            "{newer}"
        );
    }
    let (b, id) = pcb_lib::footprint(&f7, &old_arc, "syn").unwrap();
    assert_eq!(
        b.arcs().iter().filter(|a| a.component == Some(id)).count(),
        1
    );
    let e = pcb_lib::footprint(&f7, "(kicad_symbol_lib (version 20220914))\n", "syn").unwrap_err();
    assert_eq!(e, "the file is not a footprint");
    assert!(pcb_lib::footprint(&f7, "(footprint \"C_0603\"", "syn").is_err());

    for name in DIALECTS {
        let f = read(&text_of(name));
        let orig = f.doc.write();
        let lib_text = lib(name);
        let mut ed = BoardEditor::new(f.board.clone());
        place(&mut ed, &f, &lib_text, &wants()[0]);
        // no such file in the project's libraries, and no footprint of that name on the board
        let w = patch_with(&f, &ed.board, &|_, _| None).unwrap_err();
        assert_eq!(
            w,
            ["footprint C7 (syn:C_0603): no footprint of that name in the file to copy, and no file of it in the project's footprint libraries"],
            "{name}"
        );
        // the library file has other pads now than the footprint that was placed
        let other = lib_pads(name, "0.9");
        let w = patch_with(&f, &ed.board, &|_, _| Some(other.clone())).unwrap_err();
        assert_eq!(
            w,
            ["footprint C7 (syn:C_0603): no footprint of that name in the file to copy, and no file of it in the project's footprint libraries (library: its library file holds other pads than the placed footprint)"],
            "{name}"
        );
        // nothing was written into the document on the way
        assert_eq!(f.doc.write(), orig, "{name}");
    }
}

#[test]
fn band_is_the_release_of_a_format_version() {
    for (version, band) in [
        (20_211_014, 6),
        (20_221_018, 7),
        (20_240_108, 8),
        (20_241_229, 9),
        (20_260_206, 10),
    ] {
        assert_eq!(pcb_lib::band(version), band, "{version}");
    }
    assert_eq!(
        pcb_lib::file_of(std::path::Path::new("lib.pretty"), "C_0603"),
        std::path::Path::new("lib.pretty").join("C_0603.kicad_mod")
    );
}

/// The differing lines of two texts of equal line count.
fn changed_lines<'a>(a: &'a str, b: &'a str) -> Vec<(&'a str, &'a str)> {
    assert_eq!(a.lines().count(), b.lines().count());
    a.lines().zip(b.lines()).filter(|(x, y)| x != y).collect()
}

#[test]
fn a_link_set_or_changed_alone_is_one_line() {
    for name in DIALECTS {
        let f = read(&text_of(name));
        let orig = f.doc.write();
        assert!(!orig.contains("(path "), "{name}: the fixture has no links");
        let r1 = f.board.component_by_designator("R1").unwrap().id;
        // no link yet: one line more, nothing else
        let mut ed = BoardEditor::new(f.board.clone());
        ed.edit_with("Link", |b| {
            b.component_mut(r1)
                .unwrap()
                .source
                .get_or_insert_with(Default::default)
                .unique_id = "\\aaaaaaaa-0000-4000-8000-000000000001".into();
        });
        let p = patch(&f, &ed.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        assert_eq!((p.changed, p.added, p.deleted), (1, 0, 0), "{name}");
        let have: std::collections::HashSet<&str> = orig.lines().collect();
        let new: Vec<&str> = p.text.lines().filter(|l| !have.contains(l)).collect();
        if name == "board7" {
            // 7.0 writes several lists per line; the link still is a line of its own
            assert_eq!(new.len(), 1, "{name}: {new:?}");
        }
        assert_eq!(
            new.iter().map(|l| l.trim()).collect::<Vec<_>>(),
            ["(path \"/aaaaaaaa-0000-4000-8000-000000000001\")"],
            "{name}"
        );
        assert_eq!(p.text.lines().count(), orig.lines().count() + 1, "{name}");
        let back = read(&p.text);
        let c = back.board.component_by_designator("R1").unwrap();
        assert_eq!(
            c.source.as_ref().unwrap().unique_id,
            "\\aaaaaaaa-0000-4000-8000-000000000001",
            "{name}"
        );
        // the link changed (the part moved below a sheet symbol): that one line, nothing else
        let mut ed = BoardEditor::new(back.board.clone());
        ed.edit_with("Link", |b| {
            b.component_mut(c.id)
                .unwrap()
                .source
                .as_mut()
                .unwrap()
                .unique_id =
                "\\bbbbbbbb-0000-4000-8000-000000000002\\aaaaaaaa-0000-4000-8000-000000000001"
                    .into();
        });
        let q = patch(&back, &ed.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        assert_eq!((q.changed, q.added, q.deleted), (1, 0, 0), "{name}");
        let d = changed_lines(&p.text, &q.text);
        assert_eq!(d.len(), 1, "{name}: {d:?}");
        assert_eq!(
            d[0].1.trim(),
            "(path \"/bbbbbbbb-0000-4000-8000-000000000002/aaaaaaaa-0000-4000-8000-000000000001\")",
            "{name}"
        );
        // unchanged link: the same bytes
        let same = patch(&back, &back.board).unwrap_or_else(|w| panic!("{name}: {w:?}"));
        assert_eq!(same.text, p.text, "{name}");
    }
}
