//! Rule areas of a board file against the other program's own design rule check. `fixtures/rule_areas/` holds two
//! synthetic boards saved by the program 7.0.11 and, in the `.txt` beside each, the `items_not_allowed` lines of its
//! rule check of that board (run as a black box): `<area> | <object>`. `kinds`: every restriction alone and all
//! together, layers, blind vias, a hole in an area, areas in footprints. `edges`: objects 200–700 nm inside an area,
//! tracks 20 µm inside and outside a round area, a fill that is older than the areas in it.
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, BatchResult, ViolationKind};
use tr_io_kicad::pcb_read::{read_pcb_bytes, BoardFile};
use tr_io_kicad::pcb_write::patch;
use tr_model::{Board, BoardBuilder, LayerSet};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/rule_areas")
        .join(name)
}

fn board_file(name: &str) -> BoardFile {
    read_pcb_bytes(name, std::fs::read(fixture(name)).unwrap()).unwrap()
}

fn check(b: &Board) -> BatchResult {
    run_batch(
        b,
        &BatchOptions::for_board(b),
        &AtomicBool::new(false),
        &mut |_| {},
    )
}

/// The objects our check finds in a keep-out: the net, for an unplated hole the footprint (every object of the
/// fixtures has a net of its own).
fn ours(b: &Board) -> Vec<String> {
    let mut v: Vec<String> = check(b)
        .violations
        .iter()
        .filter(|v| v.detail == ViolationKind::Keepout)
        .map(|v| match v.nets.first() {
            Some(n) => n.clone(),
            None => {
                let pad = v.objects.iter().find_map(|o| b.pad(tr_model::PadId(o.0)));
                let c = pad.and_then(|p| p.component).unwrap();
                b.component(c).unwrap().designator.clone()
            }
        })
        .collect();
    v.sort();
    v
}

/// The same from the program's lines; areas inside footprints (`fp…`) are not read here yet.
fn theirs(name: &str) -> BTreeSet<String> {
    let text = std::fs::read_to_string(fixture(name)).unwrap();
    text.lines()
        .filter(|l| !l.starts_with("fp"))
        .map(|l| match l.split_once('[') {
            Some((_, r)) => r.split(']').next().unwrap().to_string(),
            None => l.rsplit("of ").next().unwrap().to_string(),
        })
        .collect()
}

#[test]
fn objects_in_rule_areas_are_the_ones_the_other_program_reports() {
    for (name, count) in [("kinds", 23), ("edges", 21)] {
        let want = theirs(&format!("{name}.txt"));
        assert_eq!(want.len(), count, "{name}: the recorded lines");
        let got = ours(&board_file(&format!("{name}.kicad_pcb")).board);
        let set: BTreeSet<String> = got.iter().cloned().collect();
        assert_eq!(set, want, "{name}");
        // one line per object and area: the track D crosses two areas, a via in an area on four layers is one line
        let twice: Vec<_> = got.windows(2).filter(|w| w[0] == w[1]).collect();
        assert!(twice.iter().all(|w| w[0] == "D"), "{name}: {twice:?}");
    }
}

#[test]
fn a_finding_says_what_lies_in_which_area() {
    let res = check(&board_file("kinds.kicad_pcb").board);
    let v = res
        .violations
        .iter()
        .find(|v| v.nets == ["T0"] && v.detail == ViolationKind::Keepout)
        .unwrap();
    assert_eq!(v.message, "Keep-out: Track (T0) is inside Keep-out on F.Cu");
    assert_eq!((v.actual, v.required), (None, None));
}

#[test]
fn areas_are_read_and_what_is_not_checked_is_named() {
    let f = board_file("kinds.kicad_pcb");
    let b = &f.board;
    assert_eq!(b.keepouts().len(), 16);
    let layers = |n: usize| {
        let on = |k: &&tr_model::Keepout| matches!(&k.layers, LayerSet::List(v) if v.len() == n);
        b.keepouts().iter().filter(on).count()
    };
    assert_eq!((layers(2), layers(4)), (1, 1));
    let note = |t: &str| {
        let row = f.approximated.iter().find(|(k, _)| k.contains(t));
        row.map(|(_, n)| *n)
    };
    assert_eq!(note("forbids footprints: not checked"), Some(2));
    assert_eq!(note("inside a footprint not read"), Some(2));
}

#[test]
fn a_deleted_area_is_saved_and_nothing_else_changes() {
    for name in ["kinds.kicad_pcb", "edges.kicad_pcb"] {
        let file = board_file(name);
        let k = file.board.keepouts().iter().next().unwrap().clone();
        let mut edited = BoardBuilder::from_board(file.board.clone());
        assert!(edited.remove(k.id).is_some());
        let out = patch(&file, edited.board()).unwrap();
        assert_eq!((out.changed, out.added, out.deleted), (0, 0, 1), "{name}");
        // the rest of the file keeps its bytes: what is left out is one run of text that holds one rule area
        let text = std::fs::read_to_string(fixture(name)).unwrap();
        let same = |(a, b): &(u8, u8)| a == b;
        let head = text.bytes().zip(out.text.bytes()).take_while(same).count();
        let gone = text.len() - out.text.len();
        assert!(text[head + gone..] == out.text[head..], "{name}");
        let cut = &text[head..head + gone];
        assert_eq!(cut.matches("(keepout ").count(), 1, "{name}: {cut}");
        assert_eq!(cut.matches("(zone ").count(), 1, "{name}: {cut}");
        let again = read_pcb_bytes(name, out.text.into_bytes()).unwrap();
        assert_eq!(
            again.board.keepouts().len() + 1,
            file.board.keepouts().len()
        );
    }
}

#[test]
fn a_changed_area_is_refused_not_dropped() {
    let file = board_file("kinds.kicad_pcb");
    let id = file.board.keepouts().iter().next().unwrap().id;
    let mut b = BoardBuilder::from_board(file.board.clone());
    b.keepout_mut(id).unwrap().restrict.vias ^= true;
    let why = patch(&file, b.board()).unwrap_err().join("; ");
    assert!(why.contains("a keep-out was added or changed"), "{why}");
}

#[test]
fn an_area_with_a_damaged_outline_is_named_and_not_guessed() {
    let text = std::fs::read_to_string(fixture("kinds.kicad_pcb")).unwrap();
    // a corner of the hole without its number, a corner with one number, an outline of two corners
    for (from, to) in [
        ("(xy 42 18)", "(xy 42 x)"),
        ("(xy 53 23)", "(xy 53)"),
        ("(xy 77 5)\n        (xy 79 5)\n", ""),
    ] {
        assert!(text.contains(from), "{from}");
        let damaged = text.replacen(from, to, 1).into_bytes();
        let f = read_pcb_bytes("d.kicad_pcb", damaged).unwrap();
        assert_eq!(f.board.keepouts().len(), 15, "{from}");
        let note = "rule area without a usable outline: not checked";
        assert!(f.approximated.iter().any(|(k, n)| k == note && *n == 1));
    }
}
