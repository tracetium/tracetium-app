//! RefEDA DRC series (REFEDA_STANDING S3): the synthetic sample board (tr_io_refeda::sample, 40 × 30 mm, no rules →
//! RefEDA's and Tracetium's default clearance 10 mil) plus a "clearance ladder" on the Top layer, written by the PcbDoc
//! writer (File › Save path: pcbwrite::write_pcbdoc, the sample as template):
//! - 8 parallel pairs DP_P / DP_N, 0.254 mm wide, 6 mm long, edge gaps 8 / 9 / 9.8 / 9.95 / 10 / 10.05 / 10.2 / 12 mil;
//! - 4 collinear butt pairs (round ends facing), end gaps 9 / 9.95 / 10 / 11 mil;
//! - 2 pairs at 45°, perpendicular gaps 9.5 / 10.5 mil.
//!
//! All coordinates in whole 1/10000 mil (the file grid). Expected values = Tracetium's own DRC (tr_ui::drc_violations,
//! the same function Tools › Design Rule Check runs) on the written file read back: `expected_drc.tsv` (one line per
//! violation: layer, object kinds, actual mm, required mm, x / y mm) + `ladder.tsv` (pair, kind, gap mil, Tracetium
//! verdict). RefEDA's DRC of the same file (as stored, no repour) is the oracle.
//! Usage: `cargo run -p tr-ui --example drc_ladder -- <out dir>`
use std::fmt::Write as _;
use tr_model::units::{mil, Point, UNITS_PER_MM};
use tr_model::{BoardBuilder, Layer};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("out dir"));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let pcb = prj.parent().unwrap().join("Demo.PcbDoc");
    let bytes = std::fs::read(&pcb).unwrap();
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo", &bytes).unwrap();
    let net = |n: &str| b.nets().iter().find(|x| x.name == n).map(|x| x.id);
    let (np, nn) = (net("DP_P"), net("DP_N"));
    let mut e = BoardBuilder::from_board(b.clone());
    let w = mil(10.0);
    let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let mut ladder = String::from("pair\tkind\tgap_mil\tx0_mil\ty0_mil\tx1_mil\ty1_mil\n");
    // parallel pairs: x 560..800 mil (14.2..20.3 mm), y from 700 mil (17.8 mm) up, pitch 45 mil
    let gaps = [8.0, 9.0, 9.8, 9.95, 10.0, 10.05, 10.2, 12.0];
    for (i, g) in gaps.iter().enumerate() {
        let y = 700.0 + 45.0 * i as f64;
        e.add_track(Layer::Copper(0), p(560.0, y), p(800.0, y), w, np);
        e.add_track(
            Layer::Copper(0),
            p(560.0, y + 10.0 + g),
            p(800.0, y + 10.0 + g),
            w,
            nn,
        );
        writeln!(
            ladder,
            "P{}\tparallel\t{g}\t560\t{y}\t800\t{}",
            i + 1,
            y + 10.0 + g
        )
        .unwrap();
    }
    // butt pairs: horizontal, x 900.. ; the round ends face each other, end-to-end gap = distance − width
    let butts = [9.0, 9.95, 10.0, 11.0];
    for (i, g) in butts.iter().enumerate() {
        let y = 720.0 + 70.0 * i as f64;
        let x2 = 1000.0 + 10.0 + g;
        e.add_track(Layer::Copper(0), p(900.0, y), p(1000.0, y), w, np);
        e.add_track(Layer::Copper(0), p(x2, y), p(x2 + 100.0, y), w, nn);
        writeln!(
            ladder,
            "B{}\tbutt\t{g}\t900\t{y}\t{}\t{y}",
            i + 1,
            x2 + 100.0
        )
        .unwrap();
    }
    // 45° pairs: offset along the normal (1, −1)/√2 by (w + gap); coordinates rounded to the file grid
    let diag = [9.5, 10.5];
    for (i, g) in diag.iter().enumerate() {
        let (x0, y0) = (1200.0 + 150.0 * i as f64, 700.0);
        let d = (10.0 + g) / std::f64::consts::SQRT_2;
        let r = |v: f64| (v * 10000.0).round() / 10000.0;
        e.add_track(
            Layer::Copper(0),
            p(x0, y0),
            p(x0 + 100.0, y0 + 100.0),
            w,
            np,
        );
        e.add_track(
            Layer::Copper(0),
            p(r(x0 + d), r(y0 - d)),
            p(r(x0 + 100.0 + d), r(y0 + 100.0 - d)),
            w,
            nn,
        );
        writeln!(
            ladder,
            "D{}\tdiagonal45\t{g}\t{x0}\t{}\t{}\t{}",
            i + 1,
            y0 - d,
            x0 + 100.0 + d,
            y0 + 100.0
        )
        .unwrap();
    }
    let edited = e.build();
    let st = tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &bytes, &pcb).unwrap();
    let (back, _) =
        tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo", &std::fs::read(&pcb).unwrap()).unwrap();
    let (poured, v, edge) = tr_ui::drc_violations(&back);
    let mm = |c: f64| c / UNITS_PER_MM as f64;
    let mut out = String::from("layer\ta\tb\tactual_mm\trequired_mm\tx_mm\ty_mm\n");
    for x in v.iter().chain(&edge) {
        let k = |id: u64| {
            if id == tr_geom::model::OUTLINE_ID {
                "BoardOutline".to_string()
            } else {
                format!("{:?}", poured.kind_of(tr_model::ObjectId(id)).unwrap())
            }
        };
        writeln!(
            out,
            "{}\t{}\t{}\t{:.5}\t{:.5}\t{:.4}\t{:.4}",
            poured.stackup().layer_name(Layer::Copper(x.layer)),
            k(x.a),
            k(x.b),
            mm(x.actual),
            mm(x.required as f64),
            mm(x.at.x as f64),
            mm(x.at.y as f64)
        )
        .unwrap();
    }
    std::fs::write(dir.join("expected_drc.tsv"), &out).unwrap();
    // per ladder pair: does Tracetium flag it (a violation inside the pair's box + 8 mil)?
    let mut lt = String::from("pair\tkind\tgap_mil\ttracetium_violation\n");
    for l in ladder.lines().skip(1) {
        let c: Vec<&str> = l.split('\t').collect();
        let f = |i: usize| mil(c[i].parse::<f64>().unwrap());
        let (x0, y0, x1, y1) = (f(3), f(4), f(5), f(6));
        let m = mil(8.0);
        let hit = v
            .iter()
            .any(|q| q.at.x >= x0 - m && q.at.x <= x1 + m && q.at.y >= y0 - m && q.at.y <= y1 + m);
        writeln!(
            lt,
            "{}\t{}\t{}\t{}",
            c[0],
            c[1],
            c[2],
            if hit { "VIOLATION" } else { "ok" }
        )
        .unwrap();
    }
    std::fs::write(dir.join("ladder.tsv"), &lt).unwrap();
    print!("{lt}");
    println!(
        "tracks added {}, patched {}, violations: clearance {}, edge {}",
        back.tracks().iter().count() - b.tracks().iter().count(),
        st.patched,
        v.len(),
        edge.len()
    );
}
