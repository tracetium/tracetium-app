//! Drill files in Gerber X2 format: the same holes as the Excellon set (both parsed by gerbonara and compared
//! hole by hole), the right `.FileFunction` per span, drill aperture functions; a shifted hole is detected.
//! Skipped without python3 + gerbonara unless TR_OUT_REQUIRE_GERBONARA=1.

use std::process::Command;

use tr_out::excellon::{drill_sets, write_excellon, DrillFunc};
use tr_out::gerber_drill::{file_name, gerber_drill_set, labelled_file_function};
use tr_out::synth::synth_board;

#[test]
fn attributes_and_counts() {
    let b = synth_board(11, 6, 3000);
    let files = gerber_drill_set(&b, &Default::default());
    let sets = drill_sets(&b);
    assert_eq!(files.len(), sets.len());
    assert!(sets.len() > 2, "synthetic board has blind / buried spans");
    for (f, s) in files.iter().zip(&sets) {
        assert_eq!(f.name, file_name(s.span));
        let t = String::from_utf8(f.bytes.clone()).unwrap();
        assert!(t.contains(&format!(
            "%TF.FileFunction,{}*%",
            labelled_file_function(s, 6)
        )));
        assert!(t.contains("%TF.FilePolarity,Positive*%"));
        assert!(t.ends_with("M02*\n"));
        // one flash or draw per hit
        let ops = t
            .lines()
            .filter(|l| l.ends_with("D03*") || l.ends_with("D01*"))
            .count();
        assert_eq!(ops, s.hit_count(), "{}", f.name);
        for (func, name) in [
            (DrillFunc::ViaDrill, "ViaDrill"),
            (DrillFunc::ComponentDrill, "ComponentDrill"),
            (DrillFunc::MechanicalDrill, "MechanicalDrill"),
        ] {
            let has = s
                .tools
                .iter()
                .any(|((_, f), h)| *f == func && !h.is_empty());
            assert_eq!(
                t.contains(&format!("%TA.AperFunction,{name}*%")),
                has,
                "{} {name}",
                f.name
            );
        }
    }
}

fn run_check(dir: &std::path::Path) -> std::process::Output {
    Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/gerber_drill_check.py"
        ))
        .arg(dir)
        .output()
        .unwrap()
}

#[test]
fn gerbonara_same_holes_as_excellon() {
    let ok = Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required"
        );
        eprintln!("SKIP: gerbonara not installed");
        return;
    }
    let b = synth_board(11, 6, 3000);
    let opts = Default::default();
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("gerber_drill");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for s in drill_sets(&b) {
        std::fs::write(dir.join(s.span.file_name()), write_excellon(&s, 6, &opts)).unwrap();
    }
    let files = gerber_drill_set(&b, &opts);
    for f in &files {
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
    let out = run_check(&dir);
    let so = String::from_utf8_lossy(&out.stdout);
    eprintln!("{so}");
    assert!(
        out.status.success(),
        "{so}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(so.lines().count(), files.len());

    // mutation: move the first flash of the PTH file by 1 um in X -> must be reported
    let p = dir.join("drill_pth.gbr");
    let t = std::fs::read_to_string(&p).unwrap();
    let line = t
        .lines()
        .find(|l| l.ends_with("D03*") && l.starts_with('X'))
        .unwrap();
    let y = line.find('Y').unwrap();
    let x: i64 = line[1..y].parse().unwrap();
    let moved = format!("X{}{}", x + 1000, &line[y..]);
    std::fs::write(&p, t.replacen(line, &moved, 1)).unwrap();
    let out = run_check(&dir);
    assert!(!out.status.success(), "shifted hole not detected");
}
