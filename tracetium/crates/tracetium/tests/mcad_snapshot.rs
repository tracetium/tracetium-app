//! QUEUE Q-237 step 2: `tracetium --mcad-snapshot` – the boards of an assembly with their placement as JSON and as STEP
//! files, without a window. Checked in the program itself, as another program starts it.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tr_model::assembly::{Assembly, Transform, ROTATION_ONE};
use tr_model::our_id::OsIds;

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tracetium"))
        .arg("--mcad-snapshot")
        .args(args)
        .output()
        .unwrap()
}

fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .map(|p| (p.clone(), std::fs::read(p).unwrap()))
        .collect();
    v.sort();
    v
}

#[test]
fn an_assembly_with_placed_boards_as_json_and_step() {
    let dir = Folder(std::env::temp_dir().join(format!("tr-mcad-cli-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    let design = dir.0.join("design");
    std::fs::create_dir_all(&design).unwrap();
    tr_io_refeda::sample::write_sample_project(&design).unwrap();
    // the same board twice: at the origin, and turned by 90° about Z, 100 mm to the right and 20 mm up
    let mut asm = Assembly::new("Pair", &mut OsIds).unwrap();
    for name in ["MB1", "MB2 b"] {
        let id = asm
            .add_board(&mut OsIds, "Demo.PrjPcb", "Demo.PcbDoc")
            .unwrap();
        asm.board_mut(id).unwrap().designator = name.into();
        if name == "MB2 b" {
            asm.board_mut(id).unwrap().transform = Transform {
                origin: [100, 0, 20].map(|v| v * tr_model::units::UNITS_PER_MM),
                rotation: [
                    [0, -ROTATION_ONE, 0],
                    [ROTATION_ONE, 0, 0],
                    [0, 0, ROTATION_ONE],
                ],
            };
        }
    }
    let trmbd = design.join("Pair.TrMbd");
    std::fs::write(&trmbd, asm.to_text().unwrap()).unwrap();
    let before = files(&design);

    let (json, models) = (dir.0.join("live.json"), dir.0.join("step"));
    let o = run(&[
        &trmbd,
        Path::new("--out"),
        &json,
        Path::new("--models-dir"),
        &models,
    ]);
    let said = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(o.status.success(), "{o:?}");
    assert!(
        said.starts_with("mcad-snapshot: Pair – 2 boards, "),
        "{said}"
    );

    let v: Value = serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
    let ids: Vec<&str> = v["boards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["board_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["MB1", "MB2 b"]);
    assert_eq!(
        v["boards"][1]["transform_4x4"],
        serde_json::json!([
            [0.0, -1.0, 0.0, 100.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 20.0],
            [0.0, 0.0, 0.0, 1.0]
        ])
    );
    let watched = v["watched_files"].to_string();
    for name in ["Pair.TrMbd", "Demo.PcbDoc"] {
        assert!(watched.contains(name), "{watched}");
    }
    // every file named in the JSON is there and is a STEP file
    assert_eq!(v["files"]["board:MB1"], "board_MB1.step");
    assert_eq!(v["files"]["board:MB2 b"], "board_MB2_b.step");
    for name in v["files"].as_object().unwrap().values() {
        let text = std::fs::read_to_string(models.join(name.as_str().unwrap())).unwrap();
        assert!(text.starts_with("ISO-10303-21;"), "{name}");
    }
    assert_eq!(files(&dir.0).len(), 1, "no half-written file is left");
    assert_eq!(files(&design), before, "the design is only read");

    // without --out the JSON goes to stdout; the same state gives the same checksum
    let o = run(&[&trmbd]);
    let again: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(again["content_sha256"], v["content_sha256"]);

    for bad in [
        &[][..],
        &[Path::new("/no/such/a.PrjPcb")],
        &[Path::new("a.txt")],
    ] {
        let o = run(bad);
        assert_eq!(o.status.code(), Some(2), "{o:?}");
        assert!(String::from_utf8_lossy(&o.stderr).starts_with("mcad-snapshot: "));
    }
}
