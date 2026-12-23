//! Q-375 (S1 data loss, owner's MCP session on 0.8.129): a SchDoc saved again after delete / move / place lost wires
//! and ports, brought deleted objects back and doubled new ones. After every save the reopened file must equal the
//! sheet in memory – also after an undo of a delete that came before a save.

use tr_io_refeda::schdoc::{self, new};
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_model::units::Point;
use tr_ui::TracetiumApp;

const CHILD: &str = "Child.SchDoc";

/// What a reopen must give back for one live object: kind, place, geometry, texts and its owner as a live index.
fn shape(sheet: &Sheet) -> Vec<String> {
    let mut idx = std::collections::HashMap::new();
    for (k, o) in sheet.live().enumerate() {
        idx.insert(o.id, k);
    }
    sheet
        .live()
        .map(|o| {
            format!(
                "{:?} at {:?} pts {:?} corner {:?} text {:?} name {:?} owner {:?}",
                o.kind,
                o.location,
                o.points,
                o.corner,
                o.text,
                o.name,
                o.owner.map(|w| idx.get(&w).copied())
            )
        })
        .collect()
}

fn top_level(sheet: &Sheet) -> Vec<SchId> {
    sheet
        .live()
        .filter(|o| o.owner.is_none() && !o.kind.is_non_graphical() && o.kind != SchKind::Sheet)
        .map(|o| o.id)
        .collect()
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn check_on_disk(app: &mut TracetiumApp, path: &std::path::Path, step: &str) {
    let p = app.project.as_mut().unwrap();
    p.save(CHILD).unwrap();
    let mem = shape(&p.editor(CHILD).unwrap().sheet);
    let disk = shape(&schdoc::read_schdoc(path).unwrap());
    assert_eq!(disk.len(), mem.len(), "{step}: object count on disk");
    for (k, (d, m)) in disk.iter().zip(&mem).enumerate() {
        assert_eq!(d, m, "{step}: live object {k} differs after save + reopen");
    }
}

fn session(seed: u64) {
    let dir = std::env::temp_dir().join(format!("tr-ui-q375-{seed}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = dir.join(CHILD);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(CHILD);
    let mut rng = Rng(seed);
    for round in 0..40 {
        let p = app.project.as_mut().unwrap();
        let ed = p.editor(CHILD).unwrap();
        let tops = top_level(&ed.sheet);
        let x = 1000 + 100 * rng.next(60) as i64;
        let y = 1000 + 100 * rng.next(40) as i64;
        match rng.next(7) {
            0 | 1 if !tops.is_empty() => {
                let id = tops[rng.next(tops.len())];
                ed.delete(&[id], "Delete");
            }
            2 if !tops.is_empty() => {
                let id = tops[rng.next(tops.len())];
                ed.move_by(&[id], Point::mil(100.0, -200.0), "Move");
            }
            3 => {
                ed.add(
                    new::wire(&[
                        Point::mil(x as f64, y as f64),
                        Point::mil(x as f64 + 600.0, y as f64),
                    ]),
                    "Place",
                );
            }
            4 => {
                ed.add(
                    new::port(Point::mil(x as f64, y as f64), &format!("P{round}")),
                    "Place",
                );
            }
            5 => {
                // a copy of a part brings owned children (pins, designator, parameters) behind the deleted slots
                let part = ed
                    .sheet
                    .live()
                    .find(|o| o.kind == SchKind::Component)
                    .map(|o| o.id);
                if let Some(c) = part {
                    let clip = ed.copy(&[c]);
                    ed.paste(&clip, Point::mil(300.0, 300.0), "Paste");
                }
            }
            _ => {
                // undo of whatever came last – after a save this brings a deleted object back
                ed.undo();
            }
        }
        if rng.next(3) == 0 {
            check_on_disk(&mut app, &path, &format!("seed {seed} round {round}"));
        }
    }
    check_on_disk(&mut app, &path, &format!("seed {seed} end"));
    // a fresh open of the project reads the same sheet
    let mem = shape(&app.project.as_mut().unwrap().editor(CHILD).unwrap().sheet);
    let mut again = TracetiumApp::new();
    again.open_project(&prj).unwrap();
    again.open_document(CHILD);
    let reopened = shape(&again.project.as_mut().unwrap().editor(CHILD).unwrap().sheet);
    assert_eq!(reopened, mem, "seed {seed}: reopened project");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn q375_save_after_delete_move_place_reopens_exactly_what_was_in_memory() {
    for seed in [0x9E37_79B9_u64, 0x1234_5678, 0xDEAD_BEEF, 0x0BAD_F00D, 42] {
        session(seed);
    }
}

#[test]
fn q375_undo_of_a_delete_saved_before_keeps_the_owners_of_later_parts() {
    let dir = std::env::temp_dir().join(format!("tr-ui-q375-undo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = dir.join(CHILD);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(CHILD);
    {
        let ed = app.project.as_mut().unwrap().editor(CHILD).unwrap();
        // delete the first top-level object: every part behind it moves one record up in the file
        let first = top_level(&ed.sheet)[0];
        ed.delete(&[first], "Delete");
    }
    check_on_disk(&mut app, &path, "after delete");
    // save again unchanged (the raw records read back after the first save are written now)
    check_on_disk(&mut app, &path, "second save");
    assert!(app.project.as_mut().unwrap().editor(CHILD).unwrap().undo());
    check_on_disk(&mut app, &path, "after undo of the delete");
    let _ = std::fs::remove_dir_all(&dir);
}
