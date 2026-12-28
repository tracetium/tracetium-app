//! Plain Gerber (`GerberOptions::attributes` = false): the same files without the X2 attribute commands. An independent
//! reader finds the same objects at the same coordinates in both sets, and the Gerber job file is the same.
//! The independent-reader part is skipped when python3 + gerbonara are missing, unless TR_OUT_REQUIRE_GERBONARA=1.

use std::path::Path;
use std::process::Command;

use tr_model::Board;
use tr_out::gerber::GerberOptions;
use tr_out::{fabrication_set, gbrjob::gerber_job, synth::synth_board, OutFile};

fn opts(attributes: bool) -> GerberOptions {
    GerberOptions {
        creation_date: Some("2026-01-02T03:04:05Z".into()),
        project_id: Some("plain".into()),
        attributes,
        ..Default::default()
    }
}

/// Every Gerber and drill file: the fabrication set, the drill files in Gerber format, two mechanical layers.
fn set(board: &Board, attributes: bool) -> Vec<OutFile> {
    let o = opts(attributes);
    let mut files = fabrication_set(board, &o);
    files.extend(tr_out::gerber_drill::gerber_drill_set(board, &o));
    files.extend(tr_out::mechanical_layer_files(board, &[1, 77], &o));
    files
}

fn attribute_lines(f: &OutFile) -> usize {
    String::from_utf8_lossy(&f.bytes)
        .lines()
        .filter(|l| l.starts_with("%T"))
        .count()
}

#[test]
fn plain_gerber_is_the_x2_file_without_its_attribute_lines() {
    let board = synth_board(7, 6, 1500);
    let (x2, plain) = (set(&board, true), set(&board, false));
    assert_eq!(x2.len(), plain.len());
    for (a, b) in x2.iter().zip(&plain) {
        assert_eq!((&a.name, &a.skipped), (&b.name, &b.skipped));
        if a.name.ends_with(".drl") {
            // the attributes of a drill file are comments
            assert_eq!(a.bytes, b.bytes, "{}", a.name);
            continue;
        }
        assert!(attribute_lines(a) > 3, "{}", a.name);
        assert_eq!(attribute_lines(b), 0, "{}", b.name);
        let text = |f: &OutFile| String::from_utf8(f.bytes.clone()).unwrap();
        let kept: Vec<String> = text(a)
            .lines()
            .filter(|l| !l.starts_with("%T"))
            .map(|l| l.replace("tr-out Gerber X2*", "tr-out Gerber*"))
            .collect();
        assert_eq!(kept.join("\n") + "\n", text(b), "{}", a.name);
    }
}

#[test]
fn the_job_file_of_a_plain_set_lists_the_same_functions() {
    let board = synth_board(5, 6, 1500);
    let (x2, plain) = (set(&board, true), set(&board, false));
    let job = gerber_job(&board, &x2, &opts(true));
    let text = String::from_utf8(job.bytes.clone()).unwrap();
    assert_eq!(text.matches("\"Path\"").count(), x2.len());
    assert_eq!(
        text,
        String::from_utf8(gerber_job(&board, &plain, &opts(false)).bytes).unwrap()
    );
    // a file of another origin has no function to list
    let other = OutFile {
        name: "other.gbr".into(),
        bytes: b"%FSLAX46Y46*%\nM02*\n".to_vec(),
        skipped: Vec::new(),
    };
    let job = gerber_job(&board, &[other], &opts(false));
    assert!(!String::from_utf8(job.bytes).unwrap().contains("\"Path\""));
}

#[test]
fn a_plain_output_package_has_no_attribute_in_any_gerber_file() {
    let board = synth_board(3, 4, 300);
    let package =
        |attributes| tr_out::output_package(&board, &Default::default(), &opts(attributes));
    let (x2, plain) = (package(true), package(false));
    for f in plain.iter().filter(|f| f.name.ends_with(".gbr")) {
        assert_eq!(attribute_lines(f), 0, "{}", f.name);
    }
    // the component layers are nothing but attributes: left out, and the report says so
    let gone: Vec<&str> = x2
        .iter()
        .filter(|f| plain.iter().all(|p| p.name != f.name))
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(gone, ["component_bot.gbr", "component_top.gbr"]);
    let report = |v: &[OutFile]| {
        let f = v.iter().find(|f| f.name == "outputs_report.txt").unwrap();
        String::from_utf8(f.bytes.clone()).unwrap()
    };
    assert!(report(&plain).contains("component layers not written"));
    assert!(!report(&x2).contains("component layers not written"));
}

/// What the independent reader finds in every file of `files`: name → counts, region points, coordinate sum, clear
/// objects; without the attribute columns.
fn independent(files: &[OutFile], dir: &Path) -> Vec<String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    for f in files {
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/gerbonara_check.py");
    let out = Command::new("python3")
        .args(["-I", script])
        .arg(dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| {
            let v: Vec<&str> = l.split(' ').collect();
            [&v[..7], &v[9..10]].concat().join(" ")
        })
        .collect()
}

#[test]
fn an_independent_reader_finds_the_same_objects_in_both_sets() {
    let have = Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !have {
        assert!(std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err());
        eprintln!("SKIP: gerbonara missing");
        return;
    }
    let board = synth_board(7, 6, 1500);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("plain_gerber");
    let x2 = independent(&set(&board, true), &dir.join("x2"));
    let plain = independent(&set(&board, false), &dir.join("plain"));
    assert_eq!(x2.len(), set(&board, true).len());
    assert_eq!(x2, plain);
}
