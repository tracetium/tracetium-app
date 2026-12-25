//! The layer stack-up of a board file: thicknesses, dielectric constants and loss tangents come from the file; what is
//! not there, or cannot be used, is said in a sentence for the user.

use tr_io_kicad::pcb_read::{read_pcb_bytes, BoardFile};
use tr_model::units::{mm, um};
use tr_model::{Coord, DielectricKind, Side, StackEntry, Stackup};

const BOARD: &str = include_str!("../fixtures/stackup/board.kicad_pcb");

fn read(text: &str) -> BoardFile {
    read_pcb_bytes("board", text.as_bytes().to_vec()).unwrap()
}

/// `BOARD` with `from` (which must be there once) replaced.
fn changed(from: &str, to: &str) -> BoardFile {
    assert_eq!(BOARD.matches(from).count(), 1, "{from}");
    read(&BOARD.replace(from, to))
}

type Ply = (String, DielectricKind, Coord, f64, f64, String);

fn plies(st: &Stackup) -> Vec<Ply> {
    st.entries
        .iter()
        .filter_map(|e| match e {
            StackEntry::Dielectric {
                name,
                kind,
                thickness,
                dk,
                df,
                material,
            } => Some((name.clone(), *kind, *thickness, *dk, *df, material.clone())),
            _ => None,
        })
        .collect()
}

fn copper(st: &Stackup) -> Vec<(u8, String, Coord)> {
    st.entries
        .iter()
        .filter_map(|e| match e {
            StackEntry::Copper {
                index,
                name,
                thickness,
                ..
            } => Some((*index, name.clone(), *thickness)),
            _ => None,
        })
        .collect()
}

/// The default stack of a four-layer board, under the file's copper names.
fn assert_default(f: &BoardFile, note: &str) {
    let want = Stackup::simple(4, mm(1.6));
    let st = f.board.stackup();
    assert_eq!(plies(st), plies(&want), "{note}");
    let cu: Vec<_> = copper(st).into_iter().map(|c| (c.0, c.2)).collect();
    assert_eq!(cu, [0, 1, 2, 3].map(|i| (i, um(35.0))), "{note}");
    assert_eq!(st.solder_mask, [None, None], "{note}");
    assert_eq!(f.stack_notes.len(), 1, "{:?}", f.stack_notes);
    assert!(f.stack_notes[0].contains(note), "{:?}", f.stack_notes);
}

#[test]
fn every_value_of_the_stackup_comes_from_the_file() {
    let f = read(BOARD);
    let st = f.board.stackup();
    let cu = [
        (0, "F.Cu", 0.035),
        (1, "In1.Cu", 0.0152),
        (2, "In2.Cu", 0.0152),
        (3, "B.Cu", 0.07),
    ];
    assert_eq!(
        copper(st),
        cu.map(|(i, n, t)| (i, n.to_string(), mm(t))).to_vec()
    );
    use DielectricKind::{Core, Prepreg};
    let want = [
        ("dielectric 1 (1/2)", Prepreg, 0.1164, 4.16, 0.021, "2116"),
        ("dielectric 1 (2/2)", Prepreg, 0.2, 4.6, 0.015, "7628"),
        ("dielectric 2", Core, 0.8, 4.4, 0.02, "FR4"),
        ("dielectric 3 (1/2)", Prepreg, 0.25, 1.0, 0.0, ""),
        ("dielectric 3 (2/2)", Prepreg, 0.05, 1.0, 0.0, ""),
    ];
    assert_eq!(
        plies(st),
        want.map(|(n, k, t, dk, df, m)| (n.to_string(), k, mm(t), dk, df, m.to_string()))
            .to_vec()
    );
    // copper and dielectrics, without the masks
    assert_eq!(st.thickness(), mm(1.5518));
    let coat = |s| {
        st.solder_mask_coat(s)
            .map(|c| (c.thickness, c.material.as_str()))
    };
    assert_eq!(coat(Side::Top), Some((mm(0.012), "Epoxy")));
    assert_eq!(coat(Side::Bottom), Some((mm(0.01), "")));
    // the two plies without values are named, nothing else is
    assert_eq!(f.stack_notes.len(), 4, "{:?}", f.stack_notes);
    assert!(f.stack_notes.iter().all(|n| n.contains("dielectric 3 (")));
}

/// Differential: the `MaterialStackup` list of the job file the tool itself makes from the same board.
#[test]
fn layers_and_dielectric_values_as_the_tools_job_file_lists_them() {
    let job: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/stackup/job_stackup.json")).unwrap();
    let list = job["MaterialStackup"].as_array().unwrap();
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let f = read(BOARD);
    let st = f.board.stackup();
    let inner: Vec<_> = list
        .iter()
        .filter(|l| matches!(l["Type"].as_str(), Some("Copper" | "Dielectric")))
        .collect();
    assert_eq!(inner.len(), st.entries.len());
    for (l, e) in inner.iter().zip(&st.entries) {
        match e {
            StackEntry::Copper { name, .. } => {
                assert_eq!(
                    (text(&l["Type"]), text(&l["Name"])),
                    ("Copper".into(), name.clone())
                );
            }
            StackEntry::Dielectric {
                name,
                dk,
                df,
                material,
                ..
            } => {
                assert_eq!(l["Type"], "Dielectric", "{name}");
                // values the file does not have: the tool fills in FR4 / 4.5 / 0.02 for the first ply, the model keeps
                // it as not set (1 / 0) with a note, as the tool lists the second ply
                if name == "dielectric 3 (1/2)" {
                    continue;
                }
                assert_eq!(text(&l["Material"]), *material, "{name}");
                let num = |k: &str| text(&l[k]).parse::<f64>().unwrap();
                assert_eq!(
                    (num("DielectricConstant"), num("LossTangent")),
                    (*dk, *df),
                    "{name}"
                );
            }
        }
    }
    let mask = |n: &str| list.iter().find(|l| l["Name"] == n).unwrap();
    assert_eq!(
        text(&mask("Top Solder Mask")["Material"]),
        st.solder_mask_coat(Side::Top).unwrap().material
    );
}

/// Newer versions write one list per line, tab-indented.
#[test]
fn the_dialect_with_one_list_per_line_reads_the_same() {
    let spread = BOARD
        .replace(") (", ")\n\t\t\t\t(")
        .replace(") addsublayer (", ")\n\t\t\t\taddsublayer\n\t\t\t\t(");
    assert_ne!(spread, BOARD);
    let (a, b) = (read(BOARD), read(&spread));
    assert_eq!(a.board.stackup(), b.board.stackup());
    assert_eq!(a.stack_notes, b.stack_notes);
}

#[test]
fn a_board_without_a_stackup_keeps_the_default_and_says_so() {
    let start = BOARD.find("    (stackup").unwrap();
    let end = BOARD.find("    (pad_to_mask_clearance").unwrap();
    let f = read(&format!("{}{}", &BOARD[..start], &BOARD[end..]));
    assert_default(&f, "no layer stack-up in the file");
}

#[test]
fn an_unusable_stackup_is_not_taken_over_in_part() {
    let core = "(thickness 0.8)";
    for (from, to, note) in [
        (core, "", "no usable thickness of dielectric 2"),
        (core, "(thickness 0)", "no usable thickness of dielectric 2"),
        (core, "(thickness -0.8)", "no usable thickness of dielectric 2"),
        (core, "(thickness 1e300)", "no usable thickness of dielectric 2"),
        (core, "(thickness)", "no usable thickness of dielectric 2"),
        (core, "(thickness 92233720368547758079999)", "no usable thickness of dielectric 2"),
        ("(layer \"In2.Cu\" (type \"copper\") (thickness 0.0152))", "", "B.Cu stands where copper layer 3 is expected"),
        ("(layer \"In2.Cu\" (type", "(layer \"In1.Cu\" (type", "In1.Cu stands where copper layer 3 is expected"),
        ("(layer \"In1.Cu\" (type", "(layer \"B.Cu\" (type", "B.Cu stands where copper layer 2 is expected"),
        (
            "(layer \"dielectric 2\" (type \"core\") (thickness 0.8) (material \"FR4\") (epsilon_r 4.4) (loss_tangent 0.02))",
            "",
            "no dielectric above In2.Cu",
        ),
        // copper the layer list does not have, and other layers among the copper
        (
            "(layer \"dielectric 2\" (type \"core\")",
            "(layer \"In7.Cu\" (type \"copper\")",
            "the board has no copper layer In7.Cu",
        ),
        (
            "(layer \"dielectric 2\" (type \"core\")",
            "(layer \"In7.Cu\"",
            "the board has no copper layer In7.Cu",
        ),
        (
            "(layer \"dielectric 2\" (type \"core\")",
            "(layer \"F.Mask\" (type \"Top Solder Mask\")",
            "F.Mask between the copper layers is no dielectric",
        ),
        (
            "(layer \"dielectric 2\" (type \"core\")",
            "(layer \"Inner\" (type \"other\")",
            "Inner between the copper layers is no dielectric",
        ),
        (
            "(layer \"F.Cu\" (type \"copper\")",
            "(layer \"In7.Cu\" (type \"copper\")) (layer \"F.Cu\" (type \"copper\")",
            "the board has no copper layer In7.Cu",
        ),
        (
            "(layer \"In2.Cu\" (type \"copper\")",
            "(layer \"In2.Cu\" (type \"core\")",
            "In2.Cu is listed as core",
        ),
    ] {
        assert_default(&changed(from, to), note);
    }
}

#[test]
fn the_general_board_thickness_is_kept_beside_the_layers() {
    let finished = |f: &BoardFile| f.board.stackup().finished_thickness;
    let f = read(BOARD);
    assert_eq!(finished(&f), Some(mm(1.6)));
    assert_eq!(f.board.stackup().board_thickness(), mm(1.6));
    let f = changed("(general (thickness 1.6))", "(general)");
    assert_eq!(finished(&f), None);
    assert_eq!(f.board.stackup().board_thickness(), mm(1.5518));
}

/// A file of about 1 MB with one dielectric name in every line; the search for a free name must not grow with the
/// square of the list. The old search needed minutes for a tenth of it.
#[test]
fn thousands_of_dielectrics_with_one_name_are_read_and_stay_apart() {
    let line = "(layer \"dielectric 2\" (type \"core\") (thickness 0.001) (epsilon_r 4) (loss_tangent 0.02))";
    let n = 10_000;
    let start = "(layer \"In2.Cu\" (type \"copper\")";
    let f = changed(start, &format!("{}{start}", format!("{line}\n").repeat(n)));
    let names: std::collections::HashSet<_> =
        plies(f.board.stackup()).into_iter().map(|p| p.0).collect();
    assert_eq!(names.len(), n + 5);
    assert!(names.contains("dielectric 2 #10001"));
}

#[test]
fn an_empty_stackup_keeps_the_default() {
    let start = BOARD.find("(layer \"F.SilkS\" (type").unwrap();
    let end = BOARD.find("(copper_finish").unwrap();
    let f = read(&format!("{}{}", &BOARD[..start], &BOARD[end..]));
    assert_default(&f, "it lists 0 of 4 copper layers");
}

#[test]
fn single_missing_or_damaged_values_are_named_and_the_rest_stays() {
    for (from, to, note) in [
        ("(epsilon_r 4.4)", "", "dielectric constant of dielectric 2"),
        (
            "(epsilon_r 4.4)",
            "(epsilon_r nan)",
            "dielectric constant of dielectric 2",
        ),
        (
            "(epsilon_r 4.4)",
            "(epsilon_r 0)",
            "dielectric constant of dielectric 2",
        ),
        (
            "(epsilon_r 4.4) (loss_tangent 0.02)",
            "(epsilon_r 4.4) (loss_tangent -1)",
            "loss tangent of dielectric 2",
        ),
        (
            "(layer \"B.Cu\" (type \"copper\") (thickness 0.07))",
            "(layer \"B.Cu\" (type \"copper\"))",
            "copper thickness of B.Cu",
        ),
        ("(thickness 0.012)", "(thickness x)", "thickness of F.Mask"),
    ] {
        let f = changed(from, to);
        let st = f.board.stackup();
        assert_eq!(plies(st).len(), 5, "{to}: the rest of the stack-up stays");
        assert_eq!(f.stack_notes.len(), 5, "{to}: {:?}", f.stack_notes);
        assert!(
            f.stack_notes.iter().any(|n| n.contains(note)),
            "{to}: {:?}",
            f.stack_notes
        );
        let core = plies(st).remove(2);
        let dk = if note.contains("constant") { 1.0 } else { 4.4 };
        let df = if note.contains("loss") { 0.0 } else { 0.02 };
        assert_eq!((core.2, core.3, core.4), (mm(0.8), dk, df), "{to}");
        let bottom = if note.contains("B.Cu") { 35.0 } else { 70.0 };
        assert_eq!(copper(st)[3].2, um(bottom), "{to}");
    }
}

#[test]
fn a_board_thickness_that_contradicts_the_stackup_is_said() {
    let said = |f: &BoardFile| {
        f.stack_notes
            .iter()
            .any(|n| n.contains("adds up to 1.574 mm"))
    };
    assert!(!said(&read(BOARD)), "1.6 mm is within the tolerance");
    let f = changed("(general (thickness 1.6))", "(general (thickness 0.8))");
    assert!(said(&f), "{:?}", f.stack_notes);
    assert_eq!(f.board.stackup().thickness(), mm(1.5518));
}

/// The manufacturing outputs look a dielectric up by its name.
#[test]
fn dielectrics_with_the_same_name_stay_apart() {
    let f = changed("(layer \"dielectric 3\"", "(layer \"dielectric 1\"");
    let names: Vec<_> = plies(f.board.stackup()).into_iter().map(|p| p.0).collect();
    let set: std::collections::BTreeSet<_> = names.iter().collect();
    assert_eq!(set.len(), 5, "{names:?}");
}

/// Reading does not touch the file: the setup list is not a model object and is written back as it was.
#[test]
fn the_file_is_written_back_unchanged() {
    assert_eq!(read(BOARD).doc.write(), BOARD);
}

/// `BOARD` without its stack-up, with the general thickness `t`.
fn without_stackup(t: &str) -> BoardFile {
    let start = BOARD.find("    (stackup").unwrap();
    let end = BOARD.find("    (pad_to_mask_clearance").unwrap();
    let text = format!("{}{}", &BOARD[..start], &BOARD[end..]);
    read(&text.replace(
        "(general (thickness 1.6))",
        &format!("(general (thickness {t}))"),
    ))
}

const DAMAGED: [&str; 7] = ["-1.6", "0", "0.000001", "100.001", "1000000", "nan", ""];

#[test]
fn a_damaged_board_thickness_is_said_and_never_used() {
    let note = "the board thickness of the file cannot be used";
    for t in DAMAGED {
        let f = changed("(thickness 1.6)", &format!("(thickness {t})"));
        let st = f.board.stackup();
        assert_eq!(st.finished_thickness, None, "{t}");
        assert_eq!(st.board_thickness(), mm(1.5518), "{t}");
        assert!(f.stack_notes.iter().any(|n| n.contains(note)), "{t}");

        let f = without_stackup(t);
        let st = f.board.stackup();
        assert_eq!(st.finished_thickness, None, "{t}");
        assert_eq!(plies(st), plies(&Stackup::simple(4, mm(1.6))), "{t}");
        assert!(f.stack_notes.iter().any(|n| n.contains(note)), "{t}");
    }
    // beyond the range of any size the whole file is refused
    let huge = BOARD.replace("(general (thickness 1.6))", "(general (thickness 1e300))");
    assert_ne!(huge, BOARD);
    assert!(read_pcb_bytes("board", huge.into_bytes()).is_err());
    for t in ["0.01", "100"] {
        let f = changed("(thickness 1.6)", &format!("(thickness {t})"));
        let stated = f.board.stackup().finished_thickness;
        assert_eq!(stated, Some(mm(t.parse().unwrap())));
        assert!(!f.stack_notes.iter().any(|n| n.contains(note)), "{t}");
    }
}

/// Four layers of 35 µm do not fit into 0.1 mm: no dielectric of the default stack gets a negative thickness.
#[test]
fn a_board_thinner_than_the_default_copper_keeps_positive_dielectrics() {
    for (t, fits) in [("0.1", false), ("0.14", false), ("0.15", true)] {
        let f = without_stackup(t);
        let st = f.board.stackup();
        assert_eq!(st.finished_thickness, Some(mm(t.parse().unwrap())));
        assert!(plies(st).iter().all(|p| p.2 > 0), "{t}");
        let said = f.stack_notes.iter().any(|n| n.contains("too small"));
        assert_eq!(said, !fits, "{t}: {:?}", f.stack_notes);
    }
}

#[test]
fn a_solder_mask_on_the_wrong_side_or_listed_twice_is_said() {
    let coat = |f: &BoardFile, s| f.board.stackup().solder_mask_coat(s).map(|c| c.thickness);
    let said = |f: &BoardFile, note: &str| f.stack_notes.iter().any(|n| n.contains(note));
    // the first one of a side stays
    let copper = "(layer \"F.Cu\" (type \"copper\")";
    let second = "(layer \"F.Mask\" (type \"Top Solder Mask\") (thickness 0.05))";
    let f = changed(copper, &format!("{second} {copper}"));
    assert_eq!(coat(&f, Side::Top), Some(mm(0.012)));
    assert_eq!(coat(&f, Side::Bottom), Some(mm(0.01)));
    assert!(
        said(&f, "a second solder mask on the top side"),
        "{:?}",
        f.stack_notes
    );
    // a top mask below the copper
    let f = changed(
        "(type \"Bottom Solder Mask\")",
        "(type \"Top Solder Mask\")",
    );
    assert_eq!(coat(&f, Side::Top), Some(mm(0.012)));
    assert_eq!(coat(&f, Side::Bottom), None);
    assert!(
        said(&f, "on the other side of the copper"),
        "{:?}",
        f.stack_notes
    );
}

/// A damaged file with more copper layers than fit into 1.6 mm.
#[test]
fn a_board_of_a_hundred_copper_layers_keeps_positive_dielectrics() {
    let inner: String = (1..99)
        .map(|i| format!("({i} \"In{i}.Cu\" signal) "))
        .collect();
    let f = read(&format!(
        "(kicad_pcb (version 20221018) (layers (0 \"F.Cu\" signal) {inner}(31 \"B.Cu\" signal)))"
    ));
    let st = f.board.stackup();
    assert_eq!(copper(st).len(), 100);
    assert!(plies(st).iter().all(|p| p.2 > 0));
}
