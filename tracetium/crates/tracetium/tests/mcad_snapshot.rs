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

fn kicad_board(dir: &Path, name: &str, edge: &str) -> PathBuf {
    let rect = |a: &str, b: &str| {
        format!(
            "(gr_rect (start {a}) (end {b}) (stroke (width 0.1) (type solid)) (fill none) (layer \"Edge.Cuts\"))"
        )
    };
    let edges = match edge {
        "cut" => rect("0 0", "40 30") + &rect("35 10", "45 20"),
        _ => String::new(),
    };
    let p = dir.join(format!("{name}.kicad_pcb"));
    let text = format!(
        "(kicad_pcb (version 20221018) (generator pcbnew) (general (thickness 1.6)) (paper \"A4\") \
         (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user)) \
         (setup (pad_to_mask_clearance 0)) (net 0 \"\") {edges})"
    );
    std::fs::write(&p, text).unwrap();
    std::fs::write(dir.join(format!("{name}.kicad_pro")), "{}").unwrap();
    p
}

/// What the STEP files do not show is said, one bad board does not take the others along, and `--out` never writes over
/// the design.
#[test]
fn openings_left_out_unreadable_boards_and_the_design_as_output() {
    let dir = Folder(std::env::temp_dir().join(format!("tr-mcad-bad-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let cut = kicad_board(&dir.0, "cut", "cut");
    kicad_board(&dir.0, "bare", "none");
    let mut asm = Assembly::new("Mix", &mut OsIds).unwrap();
    for (name, file) in [("MB1", "cut"), ("MB2", "gone"), ("MB3", "bare")] {
        let id = asm
            .add_board(
                &mut OsIds,
                &format!("{file}.kicad_pro"),
                &format!("{file}.kicad_pcb"),
            )
            .unwrap();
        asm.board_mut(id).unwrap().designator = name.into();
    }
    let trmbd = dir.0.join("Mix.TrMbd");
    std::fs::write(&trmbd, asm.to_text().unwrap()).unwrap();

    let o = run(&[&trmbd, Path::new("--models-dir"), &dir.0.join("step")]);
    assert!(o.status.success(), "{o:?}");
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let about = |id: &str| {
        let own = v["boards"].as_array().unwrap().iter();
        let own = own.filter(|b| b["board_id"] == id).map(|b| &b["warnings"]);
        let all: Vec<&Value> = own.chain([&v["warnings"]]).collect();
        serde_json::to_string(&all).unwrap()
    };
    assert_eq!(
        v["boards"][0]["board_spec"]["cutouts"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert!(about("MB1").contains("cut-out"), "{}", about("MB1"));
    assert!(about("MB2").contains("board left out"), "{}", about("MB2"));
    assert!(about("MB3").contains("no STEP file"), "{}", about("MB3"));
    assert_eq!(v["files"]["board:MB1"], "board_MB1.step");
    assert!(v["files"].get("board:MB3").is_none());

    for design in [&trmbd, &cut] {
        let before = std::fs::read(design).unwrap();
        let o = run(&[&trmbd, Path::new("--out"), design]);
        assert_eq!(o.status.code(), Some(2), "{o:?}");
        assert_eq!(std::fs::read(design).unwrap(), before);
    }
}

/// A model of the design may have the name an exported file gets: a folder with design files is refused, and so is a
/// JSON file under the name of a STEP file.
#[test]
fn the_step_files_do_not_replace_files_of_the_design() {
    let dir = Folder(std::env::temp_dir().join(format!("tr-mcad-own-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    let design = dir.0.join("design");
    std::fs::create_dir_all(&design).unwrap();
    let prj = tr_io_refeda::sample::write_sample_project(&design).unwrap();
    std::fs::write(design.join("board_Demo.step"), "mine").unwrap();
    let before = files(&design);
    let models = Path::new("--models-dir");
    let refused = |args: &[&Path], what: &str| {
        let o = run(args);
        assert_eq!(o.status.code(), Some(2), "{o:?}");
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(said.contains(what), "{said}");
    };
    refused(&[&prj, models, &design], "files of the design");
    assert_eq!(files(&design), before);

    let step = dir.0.join("step");
    let twice = step.join("board_Demo.step");
    assert!(run(&[&prj, models, &step]).status.success());
    assert!(run(&[&prj, models, &step]).status.success(), "again");
    refused(
        &[&prj, models, &step, Path::new("--out"), &twice],
        "STEP file",
    );
}
