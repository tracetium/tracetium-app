//! Verification (a), second independent reader: every Gerber of the output package is rendered by pygerber
//! (MIT) and, independently, from gerbonara's (Apache-2.0) parse; the two rasters must agree to within the
//! rasterisers' edge rounding (`tests/pygerber_check.py`). Together with `gerbonara.rs` (gerbonara parse == model,
//! exact coordinate sums) this checks the *meaning* of every construct tr-out writes against a second reader:
//! macro rotations, region arcs, clear polarity runs, donut holes, cut-in regions.
//!
//! Known reader bugs are handled in the script, each pinned by a canonical file (`--quirk`): pygerber 2.4.3 draws
//! region arcs clockwise and ignores the rotation of macro circle primitives; gerbonara 1.6.3 turns a rotated
//! rectangle into its bounding box in `to_arc_poly` and paints the hole of a donut flash dark.
//! Skipped when python3 + pygerber + gerbonara are missing, unless TR_OUT_REQUIRE_PYGERBER=1.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pygerber_check.py");
/// 30 pixels per mm, tolerance 3 pixels = 0.1 mm. pygerber ends the straight edge of a rectangle flash up to 2.5 pixels
/// early at any resolution, so 2 pixels at 20 per mm (the same 0.1 mm) are not enough since copper fills are flashed as
/// rectangles, several millimetres long.
const DPMM: &str = "30:3";

fn have_readers() -> bool {
    Command::new("python3")
        .args(["-I", "-c", "import pygerber, gerbonara, numpy, PIL"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[derive(Debug)]
struct Row {
    pg_dark: u64,
    gb_dark: u64,
    bad: u64,
}

fn run(args: &[&str]) -> String {
    let out = Command::new("python3")
        .arg("-I")
        .arg(SCRIPT)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "pygerber_check.py {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn rows(stdout: &str) -> HashMap<String, Row> {
    stdout
        .lines()
        .map(|l| {
            let v: Vec<&str> = l.split(' ').collect();
            assert_eq!(v.len(), 12, "{l}");
            let n = |i: usize| v[i].parse::<u64>().unwrap();
            (
                v[0].to_string(),
                Row {
                    pg_dark: n(9),
                    gb_dark: n(10),
                    bad: n(11),
                },
            )
        })
        .collect()
}

/// Allowed disagreement after registration (the script removes pygerber's constant ~1 px bias, the dilation
/// absorbs 3 px of per-flash snapping): a few pixels plus a tiny relative share.
fn limit(r: &Row) -> u64 {
    32 + r.pg_dark.max(r.gb_dark) / 20000
}

/// Every `RotObround` aperture turned by +60° (a writer rotation bug).
fn turn_obrounds(text: &str) -> String {
    let key = "RotObround,";
    let mut out = String::new();
    let mut rest = text;
    let mut n = 0;
    while let Some(i) = rest.find(key) {
        let start = i + key.len();
        let end = start + rest[start..].find('*').unwrap();
        let mut v: Vec<f64> = rest[start..end]
            .split('X')
            .map(|x| x.parse().unwrap())
            .collect();
        v[2] += 60.0;
        out.push_str(&rest[..start]);
        out.push_str(&format!("{}X{}X{}", v[0], v[1], v[2]));
        rest = &rest[end..];
        n += 1;
    }
    out.push_str(rest);
    assert!(n > 0, "board has no rotated obround pads");
    out
}

#[test]
fn pygerber_agrees_with_gerbonara() {
    if !have_readers() {
        assert!(
            std::env::var("TR_OUT_REQUIRE_PYGERBER").is_err(),
            "pygerber + gerbonara required but not installed"
        );
        eprintln!("SKIP: python3 -m pip install pygerber==2.4.3 gerbonara==1.6.3 to run the second-reader check");
        return;
    }

    // The reader quirks the script works around are still there (if a reader gets fixed, drop its adapter).
    assert_eq!(run(&["--quirk"]).trim(), "quirk 0 1 0 1 1");

    let (b, v) = tr_out::synth::synth_board_variant(8, 6, 3000);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pygerber");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut gbr = Vec::new();
    for f in tr_out::output_package(&b, &v, &Default::default()) {
        if f.name.ends_with(".gbr") {
            gbr.push(f.name.clone());
        }
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
    let dir_s = dir.to_str().unwrap();
    let got = rows(&run(&[dir_s, DPMM]));
    assert_eq!(got.len(), gbr.len(), "every Gerber checked: {gbr:?}");
    for name in &gbr {
        let r = &got[name];
        assert!(r.pg_dark > 0 && r.gb_dark > 0, "{name}: empty image {r:?}");
        eprintln!("{name}: {r:?} limit {}", limit(r));
        assert!(
            r.bad <= limit(r),
            "{name}: readers disagree {r:?} (limit {})",
            limit(r)
        );
    }
    for want in [
        "copper_l1.gbr",
        "copper_l2.gbr",
        "paste_top.gbr",
        "component_top.gbr",
    ] {
        assert!(got.contains_key(want), "{want} missing");
    }

    // Mutations: pygerber reads a damaged copy, gerbonara the original – the comparison must notice.
    let l1 = std::fs::read_to_string(dir.join("copper_l1.gbr")).unwrap();
    let arcs = l1.replace("G03X", "G02X");
    assert!(arcs != l1, "board has no CCW arcs");
    std::fs::write(dir.join("mut_arcs.gbr"), arcs).unwrap();
    std::fs::write(dir.join("mut_rot.gbr"), turn_obrounds(&l1)).unwrap();
    // output lines are named after the gerbonara file, so one run per mutation
    let out = run(&[dir_s, DPMM, "mut_arcs.gbr=copper_l1.gbr"]);
    let arcs_row = rows(&out).remove("copper_l1.gbr").unwrap();
    let out = run(&[dir_s, DPMM, "mut_rot.gbr=copper_l1.gbr"]);
    let rot_row = rows(&out).remove("copper_l1.gbr").unwrap();
    for (what, r) in [("arc direction", &arcs_row), ("macro rotation", &rot_row)] {
        eprintln!("mutation {what}: {r:?} limit {}", limit(r));
        assert!(
            r.bad > 10 * limit(r),
            "{what} mutation not detected: {r:?} (limit {})",
            limit(r)
        );
    }
}
