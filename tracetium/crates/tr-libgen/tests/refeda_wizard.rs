//! Oracle (local only): the reference tool's own IPC Compliant Footprint Wizard, batch mode, on the same package
//! data (oracle/work/R20261026T1941_W54: input CSVs in `in/`, its libraries W54_wizard.PcbLib (10 packages) and
//! W54_fit.PcbLib (123 footprints, densities M / N / L)). Every pad of every footprint we generate must equal the
//! wizard's – name, centre, size, rotation, shape – to 1 µm. Set `AE_W54` to that folder and run with
//! `cargo test -p tr-libgen -- --include-ignored`; without it the oracle tests show as IGNORED (never as passed) – audit
//! F-E10. With `AE_W54` set, both reference libraries and the input CSVs must exist (a missing file fails the test).
//! Held-out set (audit F-E10 (1)): `AE_W54H` = a folder with `in/*.csv` (packages never used to fit the land maths)
//! and the reference wizard's `[refeda/]heldout_wizard.PcbLib` for them – compared with the SAME code, no re-fit.
//! (Generic package data and the reference's output – not private data, but kept local like every oracle file.)
use std::collections::BTreeMap;
use std::path::PathBuf;
use tr_libgen::*;
use tr_model::pcb::{PadShape, PadShapeKind, PadStack};
use tr_model::units::UNITS_PER_MM;

/// The W54 oracle folder. Only called from `#[ignore]` tests: a missing `AE_W54` or missing file is a FAILURE here.
fn oracle() -> PathBuf {
    let d = PathBuf::from(
        std::env::var_os("AE_W54")
            .expect("AE_W54 must point at oracle/work/R20261026T1941_W54 for the oracle tests"),
    );
    for f in [
        "W54_wizard.PcbLib",
        "W54_fit.PcbLib",
        "in/W54_chip.csv",
        "in/W54_melf.csv",
        "in/W54_qfn.csv",
        "in/W54_soic.csv",
        "in/W54_sot23.csv",
        "in/W54_qfp.csv",
        "in/W54F_chip.csv",
        "in/W54F_melf.csv",
        "in/W54F_soic.csv",
    ] {
        assert!(
            d.join(f).exists(),
            "AE_W54 is set but {f} is missing in {}",
            d.display()
        );
    }
    d
}

/// Every row of the given batch CSVs (through the product's batch import).
fn csv_packages(files: &[PathBuf]) -> Vec<(String, Package, Density)> {
    let mut v = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        for r in parse_batch_csv(&text).unwrap() {
            let r = r.unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            v.push((r.name.expect("FootprintName"), r.package, r.density));
        }
    }
    v
}

fn packages(dir: &std::path::Path, fit: bool) -> Vec<(String, Package, Density)> {
    let pre = if fit { "W54F_" } else { "W54_" };
    let mut v = Vec::new();
    // the batch CSVs go through the product's own batch import (tr_libgen::parse_batch_csv)
    let fams: &[&str] = if fit {
        &["chip", "melf", "soic"]
    } else {
        &["chip", "melf", "qfn"]
    };
    for f in fams {
        let text = std::fs::read_to_string(dir.join("in").join(format!("{pre}{f}.csv"))).unwrap();
        for r in parse_batch_csv(&text).unwrap() {
            let r = r.unwrap_or_else(|e| panic!("{pre}{f}.csv: {e}"));
            v.push((r.name.expect("FootprintName"), r.package, r.density));
        }
    }
    if !fit {
        // the four packages that were entered in the wizard's dialog (no CSV)
        let r = Range::new;
        let dual = |pins,
                    pitch,
                    span,
                    foot,
                    lead,
                    bl,
                    bw,
                    h: f64,
                    so: f64,
                    pos: Option<Vec<usize>>,
                    pre: &str| {
            Package::DualRow {
                pins,
                pitch,
                span,
                foot,
                lead,
                body_len: bl,
                body_wid: bw,
                h: Range::nom(h),
                standoff: so,
                positions: pos,
                prefix: pre.into(),
            }
        };
        v.push((
            "W54_SOT23".into(),
            dual(
                3,
                0.95,
                r(2.10, 2.64),
                r(0.30, 0.55),
                r(0.30, 0.50),
                r(2.80, 3.04),
                r(1.20, 1.40),
                1.12,
                0.01,
                Some(vec![1, 3, 5]),
                "SOT",
            ),
            Density::Nominal,
        ));
        for (n, pins, bl) in [
            ("W54_SOIC8", 8, r(4.8, 5.0)),
            ("W54_SOIC16", 16, r(9.8, 10.0)),
        ] {
            v.push((
                n.into(),
                dual(
                    pins,
                    1.27,
                    r(5.80, 6.20),
                    r(0.40, 1.27),
                    r(0.31, 0.51),
                    bl,
                    r(3.80, 4.00),
                    1.75,
                    0.1,
                    None,
                    "SOIC",
                ),
                Density::Nominal,
            ));
        }
        v.push((
            "W54_TQFP48".into(),
            Package::Quad {
                pins: 48,
                pitch: 0.5,
                span: r(8.8, 9.2),
                foot: r(0.45, 0.75),
                lead: r(0.17, 0.27),
                body: r(6.9, 7.1),
                h: Range::nom(1.2),
                standoff: 0.05,
                no_lead: false,
                ep: None,
            },
            Density::Nominal,
        ));
    }
    v
}

thread_local! {
    static ARCS: std::cell::RefCell<(usize, usize, Vec<String>)> = Default::default();
}

fn mm(c: i64) -> f64 {
    c as f64 / UNITS_PER_MM as f64
}

fn compare(
    lib: &std::path::Path,
    fit: bool,
    dir: &std::path::Path,
) -> (usize, Vec<String>, usize, Vec<String>) {
    compare_list(lib, packages(dir, fit))
}

fn compare_list(
    lib: &std::path::Path,
    list: Vec<(String, Package, Density)>,
) -> (usize, Vec<String>, usize, Vec<String>) {
    let fps = tr_io_refeda::pcblib::read_pcblib(lib).unwrap();
    let by_name: BTreeMap<String, &tr_io_refeda::pcblib::LibFootprint> =
        fps.iter().map(|f| (f.name.replace(',', "."), f)).collect();
    let mut ok = 0;
    let mut bad = Vec::new();
    let (mut lines_ok, mut lines_bad) = (0usize, Vec::new());
    for (name, pkg, d) in list {
        let Some(f) = by_name.get(&name) else {
            bad.push(format!("{name}: not in the reference library"));
            continue;
        };
        let g = generate(&pkg, d, Profile::RefEda, Some(&name));
        let pads = f.board.pads();
        // the wizard placed one footprint's origin away from the body centre – compare centred
        let n = pads.iter().count().max(1) as f64;
        let (ox, oy) = pads.iter().fold((0.0, 0.0), |a, p| {
            (a.0 + mm(p.position.x) / n, a.1 + mm(p.position.y) / n)
        });
        let (gx, gy) = g
            .pads
            .iter()
            .fold((0.0, 0.0), |a, p| (a.0 + p.x / n, a.1 + p.y / n));
        let mut diffs = Vec::new();
        if pads.iter().count() != g.pads.len() {
            diffs.push(format!(
                "pad count {} vs {}",
                g.pads.len(),
                pads.iter().count()
            ));
        }
        for gp in &g.pads {
            let Some(rp) = pads.iter().find(|p| p.name == gp.name) else {
                diffs.push(format!("pad {} missing", gp.name));
                continue;
            };
            let PadStack::Smd {
                shape:
                    PadShape::Simple {
                        kind,
                        size_x,
                        size_y,
                        ..
                    },
                ..
            } = &rp.stack
            else {
                diffs.push(format!("pad {} not a simple SMD pad", gp.name));
                continue;
            };
            let form = match kind {
                PadShapeKind::Round => PadForm::Round,
                PadShapeKind::Rect => PadForm::Rect,
                PadShapeKind::RoundedRect { radius_pct } => PadForm::RoundedRect(*radius_pct),
                other => {
                    diffs.push(format!("pad {}: shape {other:?}", gp.name));
                    continue;
                }
            };
            let e = 0.001 + 1e-9;
            let checks = [
                ("x", gp.x - gx, mm(rp.position.x) - ox),
                ("y", gp.y - gy, mm(rp.position.y) - oy),
                ("size_x", gp.size_x, mm(*size_x)),
                ("size_y", gp.size_y, mm(*size_y)),
                ("rotation", gp.rotation, rp.rotation),
            ];
            for (k, a, b) in checks {
                if (a - b).abs() > e {
                    diffs.push(format!("pad {} {k}: ours {a:.4} vs ref {b:.4}", gp.name));
                }
            }
            // paste-mask expansion: manual on the exposed pad (40 % paste area), from the rules elsewhere
            let rp_paste = match rp.paste_mask {
                tr_model::Expansion::Manual(e) => Some(mm(e)),
                _ => None,
            };
            match (gp.paste, rp_paste) {
                (None, None) => {}
                (Some(a), Some(b)) if (a - b).abs() <= e => {}
                (a, b) => diffs.push(format!("pad {} paste: ours {a:?} vs ref {b:?}", gp.name)),
            }
            if form != gp.form {
                diffs.push(format!(
                    "pad {} form: ours {:?} vs ref {form:?}",
                    gp.name, gp.form
                ));
            }
        }
        // separate paste openings (exposed-pad paste array, fill records): same count, layer, corners in file order
        let their_fills: Vec<(String, [f64; 4])> = f
            .board
            .fills()
            .iter()
            .map(|q| {
                (
                    format!("{:?}", q.layer),
                    [
                        mm(q.corner1.x) - ox,
                        mm(q.corner1.y) - oy,
                        mm(q.corner2.x) - ox,
                        mm(q.corner2.y) - oy,
                    ],
                )
            })
            .collect();
        let our_fills: Vec<(String, [f64; 4])> = g
            .fills
            .iter()
            .map(|q| {
                (
                    match q.layer {
                        FillLayer::Paste => "Paste(Top)".to_string(),
                        FillLayer::Assembly => "Mechanical(13)".to_string(),
                    },
                    [q.x1 - gx, q.y1 - gy, q.x2 - gx, q.y2 - gy],
                )
            })
            .collect();
        let fills_eq = their_fills.len() == our_fills.len()
            && their_fills.iter().zip(&our_fills).all(|(a, b)| {
                a.0 == b.0 && a.1.iter().zip(&b.1).all(|(x, y)| (x - y).abs() <= 0.002)
            });
        if !fills_eq {
            diffs.push(format!("fills: ours {our_fills:?} vs ref {their_fills:?}"));
        }
        if diffs.is_empty() {
            ok += 1;
        } else {
            bad.push(format!("{name}: {}", diffs.join("; ")));
        }
        // graphics: every line (layer, ends in either direction, width) within 2 µm, centred like the pads
        type L = (String, [f64; 5]);
        let canon = |l: tr_model::Layer, a: (f64, f64), b: (f64, f64), w: f64| -> L {
            let (a, b) = if (a.0, a.1) <= (b.0, b.1) {
                (a, b)
            } else {
                (b, a)
            };
            (format!("{l:?}"), [a.0, a.1, b.0, b.1, w])
        };
        let theirs: Vec<L> = f
            .board
            .tracks()
            .iter()
            .map(|t| {
                canon(
                    t.layer,
                    (mm(t.start.x) - ox, mm(t.start.y) - oy),
                    (mm(t.end.x) - ox, mm(t.end.y) - oy),
                    mm(t.width),
                )
            })
            .collect();
        let b = to_board(&g);
        let mut ours: Vec<Option<L>> = b
            .tracks()
            .iter()
            .map(|t| {
                Some(canon(
                    t.layer,
                    (mm(t.start.x) - gx, mm(t.start.y) - gy),
                    (mm(t.end.x) - gx, mm(t.end.y) - gy),
                    mm(t.width),
                ))
            })
            .collect();
        let mut miss = Vec::new();
        for t in &theirs {
            let hit = ours.iter_mut().find(|o| {
                o.as_ref().is_some_and(|o| {
                    o.0 == t.0 && o.1.iter().zip(&t.1).all(|(a, b)| (a - b).abs() <= 0.002)
                })
            });
            match hit {
                Some(h) => *h = None,
                None => miss.push(t.clone()),
            }
        }
        let extra: Vec<L> = ours.into_iter().flatten().collect();
        // pin-1 marks (arcs): silkscreen dot + assembly circle of the reference wizard (asserted below)
        let arcs_eq = f.board.arcs().iter().count() == g.arcs.len()
            && f.board.arcs().iter().all(|a| {
                g.arcs.iter().any(|q| {
                    (q.centre.0 - gx - (mm(a.center.x) - ox)).abs() <= 0.002
                        && (q.centre.1 - gy - (mm(a.center.y) - oy)).abs() <= 0.002
                        && (q.radius - mm(a.radius)).abs() <= 0.002
                })
            });
        ARCS.with(|c| {
            let mut c = c.borrow_mut();
            c.0 += 1;
            if arcs_eq {
                c.1 += 1;
            } else {
                let th: Vec<String> = f
                    .board
                    .arcs()
                    .iter()
                    .map(|a| {
                        format!(
                            "{:?} ({:.4},{:.4}) r{:.4} w{:.4}",
                            a.layer,
                            mm(a.center.x) - ox,
                            mm(a.center.y) - oy,
                            mm(a.radius),
                            mm(a.width)
                        )
                    })
                    .collect();
                let ou: Vec<String> = g
                    .arcs
                    .iter()
                    .map(|q| {
                        format!(
                            "{:?} ({:.4},{:.4}) r{:.4} w{:.4}",
                            q.layer,
                            q.centre.0 - gx,
                            q.centre.1 - gy,
                            q.radius,
                            q.width
                        )
                    })
                    .collect();
                if std::env::var_os("W54_ARCS").is_some() {
                    let p1 = g.pads.iter().find(|p| p.name == "1").map(|p| {
                        format!(
                            "p1 ({:.4},{:.4}) ext {:?} body {:?}",
                            p.x - gx,
                            p.y - gy,
                            p.extent(),
                            g.body
                        )
                    });
                    eprintln!("ARC {name}: {p1:?}\n   ref {th:?}\n   our {ou:?}");
                }
                c.2.push(name.clone());
            }
        });
        if miss.is_empty() && extra.is_empty() {
            lines_ok += 1;
        } else {
            lines_bad.push(format!("{name}: missing {miss:?} extra {extra:?}"));
        }
    }
    (ok, bad, lines_ok, lines_bad)
}

#[test]
#[ignore = "oracle: set AE_W54, run with --include-ignored"]
fn ten_packages_equal_the_reference_wizard() {
    let dir = oracle();
    let (ok, bad, lok, lbad) = compare(&dir.join("W54_wizard.PcbLib"), false, &dir);
    eprintln!(
        "wizard library: {ok} equal, {} different; lines {lok} equal",
        bad.len()
    );
    for b in bad.iter().chain(&lbad) {
        eprintln!("  {b}");
    }
    ARCS.with(|c| {
        eprintln!(
            "pin-1 marks equal: {}/{} – different: {:?}",
            c.borrow().1,
            c.borrow().0,
            c.borrow().2
        )
    });
    assert!(lbad.is_empty(), "graphics differ");
    assert!(bad.is_empty() && ok == 10, "{bad:#?}");
    ARCS.with(|c| assert!(c.borrow().2.is_empty(), "pin-1 marks differ"));
}

/// The fit set: 123 footprints (chip R / C / inductor, MELF, SOIC) over densities M / N / L – every one equal.
#[test]
#[ignore = "oracle: set AE_W54, run with --include-ignored"]
fn fit_set_equals_the_reference_wizard() {
    let dir = oracle();
    let (ok, bad, lok, lbad) = compare(&dir.join("W54_fit.PcbLib"), true, &dir);
    eprintln!(
        "fit library: {ok} equal, {} different; lines {lok} equal",
        bad.len()
    );
    for b in bad.iter().chain(&lbad) {
        eprintln!("  {b}");
    }
    ARCS.with(|c| {
        eprintln!(
            "pin-1 marks equal: {}/{} – different: {:?}",
            c.borrow().1,
            c.borrow().0,
            c.borrow().2
        )
    });
    assert!(lbad.is_empty(), "graphics differ");
    assert!(bad.is_empty() && ok == 123, "{bad:#?}");
    ARCS.with(|c| assert!(c.borrow().2.is_empty(), "pin-1 marks differ"));
}

/// Component-body records (type 12) of every footprint in a PcbLib: footprint → list of (|K=V| map, vertices in mil).
type RawBody = (BTreeMap<String, String>, Vec<(f64, f64)>);
fn raw_bodies(path: &std::path::Path) -> BTreeMap<String, Vec<RawBody>> {
    use std::io::Read;
    let mut c = cfb::open(path).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream() && e.name() == "Data")
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .filter(|p| !p.starts_with("/Library") && !p.starts_with("/FileVersionInfo"))
        .collect();
    let mut out = BTreeMap::new();
    for n in names {
        let mut d = Vec::new();
        c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
        let fp = n
            .trim_start_matches('/')
            .trim_end_matches("/Data")
            .to_string();
        let mut v = Vec::new();
        let key = b"V7_LAYER=";
        let mut i = 27;
        while i + key.len() <= d.len() {
            if &d[i..i + key.len()] == key && d[i - 27] == 12 {
                let rec = i - 27;
                let l = u32::from_le_bytes(d[rec + 1..rec + 5].try_into().unwrap()) as usize;
                let b = &d[rec + 5..rec + 5 + l];
                let pl = u32::from_le_bytes(b[18..22].try_into().unwrap()) as usize;
                let text = String::from_utf8_lossy(&b[22..22 + pl])
                    .trim_end_matches('\0')
                    .to_string();
                let kv: BTreeMap<String, String> = text
                    .split('|')
                    .filter_map(|s| s.split_once('='))
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect();
                let r = &b[22 + pl..];
                let nv = u32::from_le_bytes(r[..4].try_into().unwrap()) as usize;
                let pts = (0..nv)
                    .map(|k| {
                        let o = 4 + 16 * k;
                        (
                            f64::from_le_bytes(r[o..o + 8].try_into().unwrap()) / 1e4,
                            f64::from_le_bytes(r[o + 8..o + 16].try_into().unwrap()) / 1e4,
                        )
                    })
                    .collect();
                v.push((kv, pts));
                i = rec + 5 + l;
            } else {
                i += 1;
            }
        }
        out.insert(fp.replace(',', "."), v);
    }
    out
}

/// "62.4016mil" → 62.4016; other values unchanged (None).
fn mil(v: &str) -> Option<f64> {
    v.strip_suffix("mil")?.trim().parse().ok()
}

/// One body equal to the reference's: every key except the ids (MODELID, MODEL.CHECKSUM) equal – lengths within
/// 0.08 mil (2 µm) after centring like the pads – and the same outline (closing vertex ignored).
fn body_eq(a: &RawBody, b: &RawBody, da: (f64, f64), db: (f64, f64)) -> bool {
    let skip = ["MODELID", "MODEL.CHECKSUM"];
    let keys: std::collections::BTreeSet<&String> = a.0.keys().chain(b.0.keys()).collect();
    for k in keys {
        if skip.contains(&k.as_str()) {
            continue;
        }
        let (Some(x), Some(y)) = (a.0.get(k), b.0.get(k)) else {
            return false;
        };
        match (mil(x), mil(y)) {
            (Some(p), Some(q)) => {
                let (p, q) = match k.as_str() {
                    "MODEL.2D.X" => (p - da.0, q - db.0),
                    "MODEL.2D.Y" => (p - da.1, q - db.1),
                    _ => (p, q),
                };
                if (p - q).abs() > 0.08 {
                    return false;
                }
            }
            _ if x.trim() == y.trim() => {}
            _ => return false,
        }
    }
    let ring = |v: &Vec<(f64, f64)>, d: (f64, f64)| -> Vec<(f64, f64)> {
        let mut v: Vec<(f64, f64)> = v.iter().map(|p| (p.0 - d.0, p.1 - d.1)).collect();
        if v.len() > 1
            && (v[0].0 - v[v.len() - 1].0).abs() < 0.01
            && (v[0].1 - v[v.len() - 1].1).abs() < 0.01
        {
            v.pop();
        }
        v
    };
    let (ra, rb) = (ring(&a.1, da), ring(&b.1, db));
    ra.len() == rb.len()
        && ra.iter().all(|p| {
            rb.iter()
                .any(|q| (p.0 - q.0).abs() <= 0.08 && (p.1 - q.1).abs() <= 0.08)
        })
}

/// 3D bodies: every generated footprint written by the library writer (add_to_library) carries the same component-body
/// records as the reference wizard's footprint – extruded chip end caps + body, MELF cylinders (+ diode band), IC body
/// with its standoff – all 133.
#[test]
#[ignore = "oracle: set AE_W54, run with --include-ignored"]
fn bodies_equal_the_reference_wizard() {
    let dir = oracle();
    let tmp = std::env::temp_dir().join(format!("tr_libgen_bodies_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let mut ok = 0;
    let mut bad = Vec::new();
    for (lib, fit) in [("W54_wizard.PcbLib", false), ("W54_fit.PcbLib", true)] {
        let ours = tmp.join(format!("ours_{lib}"));
        tr_io_refeda::sample::write_sample_pcblib(&ours).unwrap();
        let ref_fps = tr_io_refeda::pcblib::read_pcblib(&dir.join(lib)).unwrap();
        let centre = |b: &tr_model::Board| {
            let n = b.pads().iter().count().max(1) as f64;
            b.pads().iter().fold((0.0, 0.0), |a, p| {
                (
                    a.0 + mm(p.position.x) / n / 0.0254,
                    a.1 + mm(p.position.y) / n / 0.0254,
                )
            })
        };
        let mut gens = Vec::new();
        for (name, pkg, d) in packages(&dir, fit) {
            let mut g = generate(&pkg, d, Profile::RefEda, Some(&name));
            g.name = name.replace('.', "_");
            let t = std::fs::read(&ours).unwrap();
            add_to_library(&g, &t, &ours).unwrap_or_else(|e| panic!("{name}: {e}"));
            gens.push((name, g.name.clone()));
        }
        let theirs = raw_bodies(&dir.join(lib));
        if std::env::var_os("W54_DEBUG").is_some() {
            let m = raw_bodies(&ours);
            eprintln!(
                "ours keys {:?}",
                m.iter()
                    .take(5)
                    .map(|(k, v)| (k.clone(), v.len()))
                    .collect::<Vec<_>>()
            );
        }
        let mine = raw_bodies(&ours);
        let our_fps = tr_io_refeda::pcblib::read_pcblib(&ours).unwrap();
        for (name, stored) in gens {
            let rf = ref_fps
                .iter()
                .find(|f| f.name.replace(',', ".") == name)
                .unwrap();
            let of = our_fps.iter().find(|f| f.name == stored).unwrap();
            let (rc, oc) = (centre(&rf.board), centre(&of.board));
            let (Some(a), Some(b)) = (theirs.get(&name), mine.get(&stored)) else {
                bad.push(format!("{name}: no Data stream"));
                continue;
            };
            let mut left: Vec<&RawBody> = b.iter().collect();
            let mut miss = 0;
            for x in a {
                match left.iter().position(|y| body_eq(x, y, rc, oc)) {
                    Some(i) => {
                        left.remove(i);
                    }
                    None => miss += 1,
                }
            }
            if miss == 0 && left.is_empty() && !a.is_empty() {
                ok += 1;
            } else {
                bad.push(format!(
                    "{name}: {} reference bodies, {} ours, {miss} unmatched; first ref {:?}; first ours {:?}",
                    a.len(),
                    b.len(),
                    a.first(),
                    b.first()
                ));
            }
        }
    }
    eprintln!("bodies: {ok} footprints equal, {} different", bad.len());
    for b in &bad {
        eprintln!("  {b}");
    }
    assert!(bad.is_empty() && ok == 133, "{} different", bad.len());
}

/// The SOT-23, QFP and SOIC packages of the ten-package library, this time read from the reference's own batch CSVs
/// (W54_sot23.csv with its quoted PinOrder field, W54_qfp.csv, W54_soic.csv) through the batch import – same pads as the
/// reference wizard.
#[test]
#[ignore = "oracle: set AE_W54, run with --include-ignored"]
fn sot23_qfp_soic_batch_rows_equal_the_reference_wizard() {
    let dir = oracle();
    let list = csv_packages(&[
        dir.join("in/W54_sot23.csv"),
        dir.join("in/W54_qfp.csv"),
        dir.join("in/W54_soic.csv"),
    ]);
    assert_eq!(list.len(), 4);
    let (ok, bad, lok, lbad) = compare_list(&dir.join("W54_wizard.PcbLib"), list);
    eprintln!(
        "batch SOT23 / QFP / SOIC: {ok} equal, {} different; lines {lok} equal",
        bad.len()
    );
    for b in bad.iter().chain(&lbad) {
        eprintln!("  {b}");
    }
    assert!(bad.is_empty() && ok == 4, "{bad:#?}");
    assert!(lbad.is_empty(), "graphics differ");
}

/// Held-out set (audit F-E10 (1)): packages that were NOT used to fit the land maths, generated by the reference
/// wizard's batch generator on the RefEDA lane. Same comparison, same code – a difference here is a real finding.
#[test]
#[ignore = "oracle: set AE_W54H (held-out folder), run with --include-ignored"]
fn heldout_set_equals_the_reference_wizard() {
    let dir = PathBuf::from(
        std::env::var_os("AE_W54H").expect("AE_W54H must point at the held-out folder"),
    );
    // the RefEDA lane stores its result under refeda/ (REFEDA_STANDING S3); a flat folder works too
    let lib = ["refeda/heldout_wizard.PcbLib", "heldout_wizard.PcbLib"]
        .iter()
        .map(|f| dir.join(f))
        .find(|p| p.exists())
        .unwrap_or_else(|| panic!("heldout_wizard.PcbLib missing in {}", dir.display()));
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join("in"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("csv")))
        .collect();
    files.sort();
    let list = csv_packages(&files);
    let n = list.len();
    let (ok, bad, lok, lbad) = compare_list(&lib, list);
    eprintln!(
        "held-out: {ok}/{n} pad-equal, {} different; lines {lok} equal, {} different",
        bad.len(),
        lbad.len()
    );
    for b in bad.iter().chain(&lbad) {
        eprintln!("  {b}");
    }
    ARCS.with(|c| {
        eprintln!(
            "pin-1 marks equal: {}/{} – different: {:?}",
            c.borrow().1,
            c.borrow().0,
            c.borrow().2
        )
    });
    assert!(bad.is_empty() && ok == n, "{bad:#?}");
    assert!(lbad.is_empty(), "graphics differ");
}
