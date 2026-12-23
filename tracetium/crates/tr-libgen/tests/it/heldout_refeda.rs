//! Held-out oracle (local only, never committed): RefEDA's IPC footprint wizard batch-generated 22 footprints from the
//! same batch CSVs our wizard reads. `TR_W54H` = that folder (`in/*.csv`, `refeda/heldout_pads.txt` = RefEDA's pad
//! dump `PAD|footprint|pad|x|y|size_x|size_y|shape|rotation`, coordinates in 1e-4 mil). Every pad is compared
//! centroid-relative (centre, size, shape kind, rotation) to 0.0006 mm; a per-footprint summary is printed.
//! The test is `#[ignore]` (shows as IGNORED, never as passed, in a normal run – audit F-E10 (2)); run it with
//! `TR_W54H=<folder> cargo test -p tr-libgen --test heldout_refeda -- --include-ignored --nocapture`. A missing
//! `TR_W54H`, a missing `in/` folder or a missing pad dump is a FAILURE. The dump is `refeda/heldout_pads.txt`, or the
//! single `refeda/heldout*_pads.txt` of a later held-out set (`TR_W54H_DUMP` names another file).
use std::collections::BTreeMap;
use std::path::PathBuf;
use tr_libgen::*;

const TOL: f64 = 0.0006;

/// Fills of one footprint: (on a paste layer, [x1, y1, x2, y2] mm relative to the pad centroid).
type Fills = Vec<(bool, [f64; 4])>;

/// One pad of the dump: name, x, y, size_x, size_y, shape code, rotation (mm / degrees).
type DumpPad = (String, f64, f64, f64, f64, u32, f64);

fn units_to_mm(v: &str) -> f64 {
    v.trim().parse::<f64>().unwrap() * 0.0254 / 10000.0
}

fn read_dump(path: &std::path::Path) -> BTreeMap<String, Vec<DumpPad>> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut m: BTreeMap<String, Vec<DumpPad>> = BTreeMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('|').collect();
        if f.len() < 9 || f[0] != "PAD" {
            continue;
        }
        m.entry(f[1].replace(',', ".")).or_default().push((
            f[2].to_string(),
            units_to_mm(f[3]),
            units_to_mm(f[4]),
            units_to_mm(f[5]),
            units_to_mm(f[6]),
            f[7].trim().parse().unwrap(),
            f[8].trim().parse().unwrap(),
        ));
    }
    m
}

/// Shape code of the dump for our pad form (1 round / obround, 2 rectangle, 9 rounded rectangle).
fn shape_code(f: PadForm) -> u32 {
    match f {
        PadForm::Round => 1,
        PadForm::Rect => 2,
        PadForm::RoundedRect(_) => 9,
    }
}

/// Rotations equal for the copper: modulo 180, and modulo 90 for a square pad.
fn same_rotation(a: f64, b: f64, square: bool) -> bool {
    let m = if square { 90.0 } else { 180.0 };
    let d = (a - b).rem_euclid(m);
    d < 1e-6 || (m - d) < 1e-6
}

/// The RefEDA pad dump of the held-out folder; panics when it cannot be found unambiguously.
fn dump_path(dir: &std::path::Path) -> PathBuf {
    if let Some(name) = std::env::var_os("TR_W54H_DUMP") {
        let p = dir.join(name);
        assert!(p.is_file(), "TR_W54H_DUMP {} missing", p.display());
        return p;
    }
    let fixed = dir.join("refeda/heldout_pads.txt");
    if fixed.is_file() {
        return fixed;
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir.join("refeda"))
        .unwrap_or_else(|e| panic!("{}/refeda: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("heldout") && n.ends_with("_pads.txt"))
        })
        .collect();
    found.sort();
    assert_eq!(
        found.len(),
        1,
        "need exactly one refeda/heldout*_pads.txt in {}, found {found:?}",
        dir.display()
    );
    found.remove(0)
}

#[test]
#[ignore = "oracle: set TR_W54H (held-out folder), run with --include-ignored"]
fn heldout_pads_equal_refeda() {
    let dir = std::env::var_os("TR_W54H")
        .map(PathBuf::from)
        .expect("TR_W54H must name the held-out folder when this ignored test is run");
    assert!(dir.join("in").is_dir(), "{}/in missing", dir.display());
    let reference = read_dump(&dump_path(&dir));
    assert!(!reference.is_empty(), "RefEDA pad dump has no PAD lines");
    let mut csvs: Vec<PathBuf> = std::fs::read_dir(dir.join("in"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "csv"))
        .collect();
    csvs.sort();
    assert!(!csvs.is_empty(), "no batch CSV in {}/in", dir.display());
    // RefEDA's library itself (paste arrays are fill records – not in the pad dump): refeda/heldout*_wizard.PcbLib
    let lib_fills: Option<BTreeMap<String, Fills>> = std::fs::read_dir(dir.join("refeda"))
        .ok()
        .and_then(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path())).find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("heldout") && n.ends_with("_wizard.PcbLib"))
            })
        })
        .map(|lib| {
            let mm = |c: i64| c as f64 / tr_model::units::UNITS_PER_MM as f64;
            tr_io_refeda::pcblib::read_pcblib(&lib)
                .unwrap_or_else(|e| panic!("{}: {e}", lib.display()))
                .iter()
                .map(|f| {
                    let pads: Vec<_> = f.board.pads().iter().collect();
                    let n = pads.len().max(1) as f64;
                    let (ox, oy) = pads.iter().fold((0.0, 0.0), |a, p| {
                        (a.0 + mm(p.position.x) / n, a.1 + mm(p.position.y) / n)
                    });
                    let fills = f
                        .board
                        .fills()
                        .iter()
                        .map(|q| {
                            (
                                matches!(q.layer, tr_model::Layer::Paste(_)),
                                [
                                    mm(q.corner1.x) - ox,
                                    mm(q.corner1.y) - oy,
                                    mm(q.corner2.x) - ox,
                                    mm(q.corner2.y) - oy,
                                ],
                            )
                        })
                        .collect();
                    (f.name.replace(',', "."), fills)
                })
                .collect()
        });
    let (mut fill_ok, mut fill_n) = (0, 0);
    let (mut fp_ok, mut fp_n, mut pad_ok, mut pad_n) = (0, 0, 0, 0);
    for f in &csvs {
        let text = std::fs::read_to_string(f).unwrap();
        for r in parse_batch_csv(&text).unwrap() {
            let r = r.unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            let name = r.name.clone().expect("FootprintName");
            fp_n += 1;
            let Some(refp) = reference.get(&name) else {
                println!("FP {name}: not in the RefEDA dump");
                continue;
            };
            let g = generate(&r.package, r.density, Profile::RefEda, Some(&name));
            let n = refp.len().max(1) as f64;
            let (ox, oy) = refp
                .iter()
                .fold((0.0, 0.0), |a, p| (a.0 + p.1 / n, a.1 + p.2 / n));
            let gn = g.pads.len().max(1) as f64;
            let (gx, gy) = g
                .pads
                .iter()
                .fold((0.0, 0.0), |a, p| (a.0 + p.x / gn, a.1 + p.y / gn));
            let mut diffs = Vec::new();
            if refp.len() != g.pads.len() {
                diffs.push(format!("pad count ours {} vs {}", g.pads.len(), refp.len()));
            }
            let mut good = 0;
            for gp in &g.pads {
                pad_n += 1;
                let Some(rp) = refp.iter().find(|p| p.0 == gp.name) else {
                    diffs.push(format!("pad {} missing", gp.name));
                    continue;
                };
                let square = (gp.size_x - gp.size_y).abs() <= TOL;
                let mut d = Vec::new();
                for (k, a, b) in [
                    ("x", gp.x - gx, rp.1 - ox),
                    ("y", gp.y - gy, rp.2 - oy),
                    ("sx", gp.size_x, rp.3),
                    ("sy", gp.size_y, rp.4),
                ] {
                    if (a - b).abs() > TOL {
                        d.push(format!("{k} {a:.4}/{b:.4}"));
                    }
                }
                if shape_code(gp.form) != rp.5 {
                    d.push(format!("shape {:?}/{}", gp.form, rp.5));
                }
                if !same_rotation(gp.rotation, rp.6, square) {
                    d.push(format!("rot {}/{}", gp.rotation, rp.6));
                }
                if d.is_empty() {
                    good += 1;
                } else {
                    diffs.push(format!("pad {} (ours/RefEDA) {}", gp.name, d.join(" ")));
                }
            }
            pad_ok += good;
            if let Some(lf) = &lib_fills {
                let theirs = lf.get(&name).cloned().unwrap_or_default();
                let ours: Fills = g
                    .fills
                    .iter()
                    .map(|q| {
                        (
                            q.layer == FillLayer::Paste,
                            [q.x1 - gx, q.y1 - gy, q.x2 - gx, q.y2 - gy],
                        )
                    })
                    .collect();
                if !theirs.is_empty() || !ours.is_empty() {
                    fill_n += 1;
                    if theirs.len() == ours.len()
                        && theirs.iter().zip(&ours).all(|(a, b)| {
                            a.0 == b.0 && a.1.iter().zip(&b.1).all(|(x, y)| (x - y).abs() <= TOL)
                        })
                    {
                        fill_ok += 1;
                    } else {
                        diffs.push(format!(
                            "fills (paste?, corners) ours {ours:.4?} vs RefEDA {theirs:.4?}"
                        ));
                    }
                }
            }
            if diffs.is_empty() {
                fp_ok += 1;
                println!("FP {name}: {} pads equal", g.pads.len());
            } else {
                println!(
                    "FP {name}: {good}/{} pads equal; first: {}",
                    g.pads.len(),
                    diffs.iter().take(2).cloned().collect::<Vec<_>>().join("; ")
                );
            }
        }
    }
    println!("held-out: {fp_ok}/{fp_n} footprints, {pad_ok}/{pad_n} pads equal to RefEDA");
    match &lib_fills {
        Some(_) => println!(
            "fills (paste arrays + MELF cathode bands, read from RefEDA's library): {fill_ok}/{fill_n} footprints equal"
        ),
        None => println!("fills: no refeda/heldout*_wizard.PcbLib – not compared"),
    }
    assert_eq!(fp_ok, fp_n, "held-out footprints differ from RefEDA");
}
