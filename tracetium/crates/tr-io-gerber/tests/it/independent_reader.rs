//! Differential test of the readers: the files of a synthetic board (every aperture kind, regions, arcs, a plane with
//! clear objects, slots, blind and buried drills), with and without X2 attributes, read by this crate and by gerbonara
//! (Apache-2.0, run as a black box): the same objects, coordinates to the nanometre and clear objects in every file.
//! Skipped when python3 + gerbonara are missing, unless TR_OUT_REQUIRE_GERBONARA=1.

use std::path::Path;
use std::process::Command;

use tr_io_gerber::{read_excellon, read_gerber, DrillHit, GShape, Image};
use tr_model::{mm, units::UNITS_PER_NM, Point};
use tr_out::{gerber::GerberOptions, OutFile};

/// Flashes, lines, arcs, regions, region points, sum of all coordinates in nm, clear objects.
type Stat = [i64; 7];

fn sum(p: Point) -> i64 {
    // every coordinate of our files is a whole nanometre
    assert_eq!((p.x % UNITS_PER_NM, p.y % UNITS_PER_NM), (0, 0));
    (p.x + p.y) / UNITS_PER_NM
}

fn stat_of_image(img: &Image) -> Stat {
    let mut s = Stat::default();
    for o in &img.objects {
        match &o.shape {
            GShape::Flash { at, .. } => {
                s[0] += 1;
                s[5] += sum(*at);
            }
            GShape::Line { a, b, .. } => {
                s[1] += 1;
                s[5] += sum(*a) + sum(*b);
            }
            GShape::Arc {
                start, end, center, ..
            } => {
                s[2] += 1;
                // the other reader keeps the centre relative to the start
                s[5] += sum(*start) + sum(*end) + sum(*center) - sum(*start);
            }
            GShape::Region(c) => {
                s[3] += 1;
                s[4] += c.vertices.len() as i64;
                s[5] += c.vertices.iter().map(|v| sum(v.p)).sum::<i64>();
            }
        }
        s[6] += i64::from(!o.dark);
    }
    s
}

fn stat_of(f: &OutFile) -> Stat {
    if !f.name.ends_with(".drl") {
        let img = read_gerber(&f.bytes, mm(0.001));
        assert!(img.notes.is_empty(), "{}: {:?}", f.name, img.notes);
        return stat_of_image(&img);
    }
    let d = read_excellon(&f.bytes);
    assert!(d.notes.is_empty(), "{}: {:?}", f.name, d.notes);
    let mut s = Stat::default();
    for h in &d.hits {
        match h {
            DrillHit::Drill { at, .. } => {
                s[0] += 1;
                s[5] += sum(*at);
            }
            DrillHit::Slot { a, b, .. } => {
                s[1] += 1;
                s[5] += sum(*a) + sum(*b);
            }
        }
    }
    s
}

#[test]
fn an_independent_reader_finds_the_same_objects() {
    let have = Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !have {
        assert!(std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err());
        eprintln!("SKIP: gerbonara missing");
        return;
    }
    let board = tr_out::synth::synth_board(7, 6, 1500);
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tr-out/tests/gerbonara_check.py"
    );
    for attributes in [true, false] {
        let opts = GerberOptions {
            attributes,
            ..Default::default()
        };
        let mut files = tr_out::fabrication_set(&board, &opts);
        files.extend(tr_out::gerber_drill::gerber_drill_set(&board, &opts));
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("independent_{attributes}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in &files {
            std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
        }
        let out = Command::new("python3")
            .args(["-I", script])
            .arg(&dir)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(text.lines().count(), files.len());
        let mut total = Stat::default();
        for l in text.lines() {
            let v: Vec<&str> = l.split(' ').collect();
            let f = files.iter().find(|f| f.name == v[0]).unwrap();
            // columns 7 and 8 count attributes
            let want: Stat = [1, 2, 3, 4, 5, 6, 9].map(|i| v[i].parse().unwrap());
            let got = stat_of(f);
            assert_eq!(got, want, "{}", f.name);
            for (t, g) in total.iter_mut().zip(got) {
                *t += g.abs();
            }
        }
        assert!(total.iter().all(|t| *t > 0), "{total:?}");
    }
}
