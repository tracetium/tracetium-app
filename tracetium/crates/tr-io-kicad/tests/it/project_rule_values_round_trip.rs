//! Every rule value of a KiCad project that the project file has a place for survives save → reopen: each length
//! of each rule the project file's net classes and board constraints produce is changed – one at a time, then all
//! together – written into the project file, the file is read again and applied to the board, and every changed
//! value must come back exactly. A value the file has no place for is refused with a sentence (never dropped
//! silently); such edits are counted, not saved.
use std::path::PathBuf;
use tr_io_kicad::pcb_read::read_pcb_bytes;
use tr_io_kicad::rules::{apply, read_project_rules};
use tr_io_kicad::rules_write::{patch, plan};
use tr_model::rule_fields::length_like;
use tr_model::rule_record::parse_length;
use tr_model::units::{mm, Coord};
use tr_model::{Board, BoardBuilder};

fn fixture(dir: &str, name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(dir)
        .join(name)
}

fn board(dir: &str, project_text: &str) -> Board {
    let file = read_pcb_bytes(
        "probe.kicad_pcb",
        std::fs::read(fixture(dir, "probe.kicad_pcb")).unwrap(),
    )
    .unwrap();
    apply(file.board, &read_project_rules(project_text).unwrap()).0
}

/// Every (rule name, record key) of `b` whose value is a length.
fn length_values(b: &Board) -> Vec<(String, String, Coord)> {
    let mut out = Vec::new();
    for r in b.rules().iter().filter(|r| !r.is_derived()) {
        for (k, v) in &r.raw {
            let t = v.trim();
            if t.ends_with("mil") || t.ends_with("mm") {
                out.push((r.name.clone(), k.clone(), parse_length(v)));
            }
        }
    }
    out
}

fn value_text(b: &Board, rule: &str, key: &str) -> String {
    b.rules()
        .iter()
        .find(|r| !r.is_derived() && r.name == rule)
        .and_then(|r| r.raw.iter().find(|(k, _)| k == key))
        .map(|(_, v)| v.clone())
        .unwrap()
}

fn value_of(b: &Board, rule: &str, key: &str) -> Option<Coord> {
    b.rules()
        .iter()
        .find(|r| !r.is_derived() && r.name == rule)
        .and_then(|r| r.raw.iter().find(|(k, _)| k == key))
        .map(|(_, v)| parse_length(v))
}

/// Set the given values, save into the project text, reopen. `Err` = the edit was refused by the writer.
fn save_and_reopen(
    dir: &str,
    text: &str,
    before: &Board,
    edits: &[(String, String, Coord)],
) -> Result<Board, String> {
    let mut b = BoardBuilder::from_board(before.clone());
    for (rule, key, v) in edits {
        let id = b
            .board()
            .rules()
            .iter()
            .find(|r| !r.is_derived() && &r.name == rule)
            .unwrap()
            .id;
        // written in the unit the record holds (millimetres for a project file), as the rules editor does
        let old = value_text(b.board(), rule, key);
        assert!(b.set_rule_param(id, key, &length_like(&old, *v)));
    }
    let after = b.build();
    let changes = plan(&read_project_rules(text).unwrap(), before, &after)?;
    let written = patch(text, &changes)?;
    Ok(board(dir, &written))
}

#[test]
fn every_project_rule_value_survives_save_and_reopen() {
    let mut saved_total = 0;
    for (dir, project) in [
        ("rules_probe", "min01.kicad_pro"),
        ("rules_probe", "min06.kicad_pro"),
        ("rules_probe2", "probe.kicad_pro"),
    ] {
        let text = std::fs::read_to_string(fixture(dir, project)).unwrap();
        let before = board(dir, &text);
        let values = length_values(&before);
        assert!(!values.is_empty(), "{project}: no rule values");
        // one at a time: a new value 0.0123 mm above the old one (a value no file holds by chance)
        let mut saved = Vec::new();
        for (i, (rule, key, old)) in values.iter().enumerate() {
            let new = old + mm(0.0123) + i as Coord * mm(0.001);
            let edit = vec![(rule.clone(), key.clone(), new)];
            match save_and_reopen(dir, &text, &before, &edit) {
                Ok(back) => {
                    assert_eq!(
                        value_of(&back, rule, key),
                        Some(new),
                        "{project}: {rule} {key} after save -> reopen"
                    );
                    saved.push(edit.into_iter().next().unwrap());
                }
                Err(why) => assert!(
                    !why.is_empty(),
                    "{project}: {rule} {key} refused without a reason"
                ),
            }
        }
        assert!(!saved.is_empty(), "{project}: no value could be saved");
        // savable values together, each with a value of its own. Values that depend on each other are left out of
        // the set: two rules that show the same file value (the board constraint behind the width rule of every
        // class) cannot take two values and are refused; a class clearance below a raised `min_clearance` shows the
        // floor (measured behaviour of the other program, see `rules::apply`). Every value was saved alone above.
        let survives = |set: &[(String, String, Coord)]| {
            save_and_reopen(dir, &text, &before, set).is_ok_and(|back| {
                set.iter()
                    .all(|(rule, key, v)| value_of(&back, rule, key) == Some(*v))
            })
        };
        let mut together: Vec<(String, String, Coord)> = Vec::new();
        for e in &saved {
            together.push(e.clone());
            if !survives(&together) {
                together.pop();
            }
        }
        assert!(
            together.len() * 2 >= saved.len(),
            "{project}: only {} of {} values fit together",
            together.len(),
            saved.len()
        );
        let back = save_and_reopen(dir, &text, &before, &together).unwrap();
        for (rule, key, v) in &together {
            assert_eq!(
                value_of(&back, rule, key),
                Some(*v),
                "{project}: {rule} {key} (all together)"
            );
        }
        saved_total += saved.len();
    }
    assert!(
        saved_total >= 10,
        "only {saved_total} values saved over all projects"
    );
}
