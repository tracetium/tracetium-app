//! Prediction for a held-out reference-wizard run (audit F-E10): reads every batch CSV given on the command line through
//! the product's batch import (tr_libgen::parse_batch_csv), generates the footprints with the reference profile and
//! prints one `FPX|name|pads|3D bodies|arcs` line per footprint and one `name|pad|x|y|sx|sy|rot` line per pad (mm, pads
//! relative to the pad centroid like the oracle comparison). With `--lib <out.PcbLib>` the footprints are also written
//! into a copy of the synthetic sample library. Run it BEFORE the reference generates the set – the printed lines are the
//! frozen expectation the held-out verdict is compared with.
//! Usage: `cargo run -p tr-libgen --example wizard_batch_predict -- [--lib out.PcbLib] a.csv b.csv …`
use tr_libgen::*;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let lib = args.iter().position(|a| a == "--lib").map(|i| {
        let p = std::path::PathBuf::from(args[i + 1].clone());
        args.drain(i..=i + 1);
        p
    });
    if let Some(out) = &lib {
        tr_io_refeda::sample::write_sample_pcblib(out).unwrap();
    }
    for f in &args {
        let text = std::fs::read_to_string(f).unwrap_or_else(|e| panic!("{f}: {e}"));
        for r in parse_batch_csv(&text).unwrap_or_else(|e| panic!("{f}: {e}")) {
            let r = match r {
                Ok(r) => r,
                Err(e) => {
                    println!("SKIP|{f}|{e}");
                    continue;
                }
            };
            let g = generate(&r.package, r.density, Profile::RefEda, r.name.as_deref());
            if let Some(out) = &lib {
                let t = std::fs::read(out).unwrap();
                add_to_library(&g, &t, out).unwrap();
            }
            println!(
                "FPX|{}|{}|{}|{}",
                g.name,
                g.pads.len(),
                g.bodies.len(),
                g.arcs.len()
            );
            let n = g.pads.len().max(1) as f64;
            let (cx, cy) = g
                .pads
                .iter()
                .fold((0.0, 0.0), |a, p| (a.0 + p.x / n, a.1 + p.y / n));
            for f in &g.fills {
                println!(
                    "FILL|{}|{:?}|{:.4}|{:.4}|{:.4}|{:.4}",
                    g.name,
                    f.layer,
                    f.x1 - cx,
                    f.y1 - cy,
                    f.x2 - cx,
                    f.y2 - cy
                );
            }
            for q in &g.pads {
                println!(
                    "{}|{}|{:.4}|{:.4}|{:.4}|{:.4}|{}",
                    g.name,
                    q.name,
                    q.x - cx,
                    q.y - cy,
                    q.size_x,
                    q.size_y,
                    q.rotation
                );
            }
        }
    }
}
