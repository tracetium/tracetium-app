//! Verification (b): reference comparison.  The frozen reference (Python legacy prototype under `legacy/`) is run as a
//! black box (module [`LEGACY_MODULE`]): it writes its synthetic sample board (CLI command `sample`) and that board's
//! Gerber + drill set (`gerber`).  The same PcbDoc is read by tr-io-refeda and written by tr-out; `reference_check.py`
//! (gerbonara) compares the two sets layer by layer.  Only output files are compared – the reference's writer
//! source is never read (DESIGN §7.4).
//!
//! Opt-in: `TR_OUT_REFERENCE_PY=<python with the reference installed>` (e.g. a venv made with
//! `pip install` of the dependencies listed in `legacy/pyproject.toml` + `pip install --no-deps -e legacy`).
//! Skipped otherwise, unless `TR_OUT_REQUIRE_REFERENCE=1`.
//! gerbonara + numpy + Pillow in `python3` are needed for the comparison itself.
//!
//! Known differences are listed in `KNOWN` with their cause; a known pair that starts to match is reported (not
//! failed) so the list can be trimmed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// (reference file, tr-out file) pairs that must match exactly (raster 20 px/mm, 1 px edge tolerance).
const EXACT: &[(&str, &str)] = &[
    ("Copper_Top.gbr", "copper_l1.gbr"),
    ("Copper_Bot.gbr", "copper_l2.gbr"),
    ("Paste_Top.gbr", "paste_top.gbr"),
    ("Paste_Bot.gbr", "paste_bot.gbr"),
    ("Legend_Bot.gbr", "silk_bot.gbr"),
    ("Profile.gbr", "profile.gbr"),
    // the reference ignores the SolderMaskExpansion rule: its masks = tr-out's masks of the same board with a
    // top-priority 0-expansion rule added (`zero/`, run 11)
    ("Soldermask_Top.gbr", "zero/mask_top.gbr"),
    ("Soldermask_Bot.gbr", "zero/mask_bot.gbr"),
];

/// Explanations proven by a cross pair: the reference's top mask is its top copper without expansion, i.e. equal
/// to tr-out's copper L1, while tr-out applies the board's SolderMaskExpansion rule (4 mil, scope All).
const CROSS: &[(&str, &str)] = &[
    ("Soldermask_Top.gbr", "copper_l1.gbr"),
    ("Soldermask_Bot.gbr", "copper_l2.gbr"),
];

/// Pairs that differ today, with the cause (REPORT run 9; the bottom copper pair left with tr-model 0.7.0 = #20).
const KNOWN: &[(&str, &str, &str)] = &[
    (
        "Soldermask_Top.gbr",
        "mask_top.gbr",
        "reference ignores the SolderMaskExpansion rule (4 mil)",
    ),
    (
        "Soldermask_Bot.gbr",
        "mask_bot.gbr",
        "mask expansion as above",
    ),
    (
        "Legend_Top.gbr",
        "silk_top.gbr",
        "reference does not render texts (5 designators); tr-out strokes them",
    ),
];

const DRILLS: &[(&str, &str)] = &[("PTH.drl", "drill_pth.drl"), ("NPTH.drl", "drill_npth.drl")];

/// Python module of the frozen first prototype that serves as the reference (archive repository, `legacy/`): it kept
/// its name when the product was renamed (N-058), so the module is NOT called tracetium (R-Q-140).
const LEGACY_MODULE: &str = "esencium"; // module of the frozen legacy/ oracle

fn reference_python() -> Option<String> {
    let py = std::env::var("TR_OUT_REFERENCE_PY").ok()?;
    let ok = Command::new(&py)
        .args(["-c", &format!("import {LEGACY_MODULE}.cli")])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    ok.then_some(py)
}

fn have_checker() -> bool {
    Command::new("python3")
        .args(["-I", "-c", "import gerbonara, numpy, PIL"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn run_ref(py: &str, args: &[&str], cwd: &Path) {
    let out = Command::new(py)
        .arg("-m")
        .arg(LEGACY_MODULE)
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run reference");
    assert!(
        out.status.success(),
        "reference {args:?} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn file_function(path: &Path) -> String {
    let s = String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned();
    s.lines()
        .find_map(|l| {
            l.split("TF.FileFunction,").nth(1).map(|r| {
                r.trim_end_matches("*%")
                    .trim_end_matches('*')
                    .trim()
                    .to_string()
            })
        })
        .unwrap_or_default()
}

#[test]
fn reference_sample_board() {
    let (Some(py), true) = (reference_python(), have_checker()) else {
        assert!(
            std::env::var("TR_OUT_REQUIRE_REFERENCE").is_err(),
            "reference comparison required but TR_OUT_REFERENCE_PY / gerbonara are not available"
        );
        eprintln!("SKIP: set TR_OUT_REFERENCE_PY to a python with the reference installed");
        return;
    };
    let ready = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tr-io-refeda/READY"
    ))
    .exists();
    eprintln!("tr-io-refeda READY: {ready}");

    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("reference");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    run_ref(&py, &["sample", "samp"], &dir);
    let pcb = dir.join("samp/Sample.PcbDoc");
    run_ref(
        &py,
        &["gerber", pcb.to_str().unwrap(), "ref", "--stem", "S"],
        &dir,
    );

    let (board, stats) =
        tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).expect("tr-io-refeda reads the sample");
    assert!(stats.skipped.is_empty(), "{stats:?}");
    assert_eq!(board.copper_count(), 2);
    let es = dir.join("es");
    std::fs::create_dir_all(&es).unwrap();
    for f in tr_out::fabrication_set(&board, &Default::default()) {
        std::fs::write(es.join(&f.name), &f.bytes).unwrap();
    }

    let mut zb = tr_model::BoardBuilder::from_board(board.clone());
    zb.add_rule(
        "lout_zero_mask",
        0,
        tr_model::Scope::All,
        tr_model::Scope::All,
        tr_model::RuleKind::SolderMaskExpansion { expansion: 0 },
    );
    std::fs::create_dir_all(es.join("zero")).unwrap();
    for f in tr_out::fabrication_set(&zb.build(), &Default::default()) {
        std::fs::write(es.join("zero").join(&f.name), &f.bytes).unwrap();
    }

    // Sensitivity: tr-out's copper L1 with the first flash moved by 0.1 mm (2 px) must be reported.
    let l1 = String::from_utf8(std::fs::read(es.join("copper_l1.gbr")).unwrap()).unwrap();
    let mut moved = String::new();
    let mut done = false;
    for line in l1.lines() {
        let flash = line.starts_with('X') && line.ends_with("D03*") && line.contains('Y');
        if flash && !done {
            let (x, rest) = line[1..].split_once('Y').unwrap();
            let x: i64 = x.parse().unwrap();
            moved.push_str(&format!("X{}Y{rest}", x + 100_000));
            done = true;
        } else {
            moved.push_str(line);
        }
        moved.push('\n');
    }
    assert!(done, "no flash in copper_l1");
    std::fs::write(es.join("mutated_l1.gbr"), moved).unwrap();

    let mut pairs: Vec<String> = vec!["S_Copper_Top.gbr=mutated_l1.gbr".into()];
    for (r, e) in EXACT.iter().chain(CROSS) {
        pairs.push(format!("S_{r}={e}"));
    }
    for (r, e, _) in KNOWN {
        pairs.push(format!("S_{r}={e}"));
    }
    for (r, e) in DRILLS {
        pairs.push(format!("S_{r}={e}"));
    }
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/reference_check.py"
        ))
        .arg(dir.join("ref"))
        .arg(&es)
        .arg("20")
        .args(&pairs)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    eprintln!("{text}");
    // key: (ref, es) → fields after the names
    let rows: HashMap<(String, String), Vec<String>> = text
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 5).then(|| {
                (
                    (f[1].trim_start_matches("S_").to_string(), f[2].to_string()),
                    f[3..].iter().map(|s| s.to_string()).collect(),
                )
            })
        })
        .collect();
    let row = |r: &str, e: &str| -> &Vec<String> {
        rows.get(&(r.to_string(), e.to_string()))
            .unwrap_or_else(|| panic!("no result for {r} / {e}"))
    };

    for (r, e) in EXACT.iter().chain(CROSS) {
        let f = row(r, e);
        assert_eq!(f[2], "0", "{r} vs {e}: {f:?}");
    }
    for (r, e, why) in KNOWN {
        let f = row(r, e);
        if f[2] == "0" {
            eprintln!(
                "NOTE: known difference {r} / {e} now matches – remove it from KNOWN ({why})"
            );
        } else {
            eprintln!("known difference {r} / {e}: {} px ({why})", f[2]);
        }
    }
    let m = row("Copper_Top.gbr", "mutated_l1.gbr");
    assert!(
        m[2].parse::<i64>().unwrap() > 0,
        "a 0.1 mm pad shift is not detected: {m:?}"
    );
    // the reference's top copper must be non-trivial, otherwise the comparison proves nothing
    assert!(row(EXACT[0].0, EXACT[0].1)[0].parse::<i64>().unwrap() > 1000);

    for (r, e) in DRILLS {
        let f = row(r, e);
        assert_eq!(f[0], f[1], "{r} vs {e} hole count: {f:?}");
        assert_eq!(f[2], "0", "{r} vs {e} unmatched holes: {f:?}");
        assert!(
            f[3].parse::<f64>().unwrap() <= 1.0,
            "{r} vs {e} diameter: {f:?}"
        );
    }
    assert!(row("PTH.drl", "drill_pth.drl")[0] != "0");

    // FileFunction: tr-out's value starts with the reference's (tr-out adds the copper type `Signal`).
    for (r, e) in EXACT
        .iter()
        .copied()
        .chain(KNOWN.iter().map(|&(r, e, _)| (r, e)))
    {
        let fr = file_function(&dir.join("ref").join(format!("S_{r}")));
        let fe = file_function(&es.join(e));
        assert!(
            fe.starts_with(&fr),
            "{r}: reference {fr:?} vs tr-out {fe:?}"
        );
    }

    assembly_vs_reference(&py, &dir, &pcb, &board);
    netlist_vs_reference(&py, &dir, &board);
    ipc_vs_reference(&py, &dir, &dir.join("samp"), &board, true);
}

/// Board netlist (tr-out `netlist_csv`) against the reference's Protel netlist of the project (schematic side):
/// same nets with the same pins.
fn netlist_vs_reference(py: &str, dir: &Path, board: &tr_model::Board) {
    use std::collections::{BTreeMap, BTreeSet};
    let prj = dir.join("samp/Sample.PrjPcb");
    run_ref(
        py,
        &[
            "netlist",
            prj.to_str().unwrap(),
            "nl.NET",
            "--format",
            "protel",
        ],
        dir,
    );
    let text = std::fs::read_to_string(dir.join("nl.NET")).unwrap();
    let mut r: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut cur: Option<Vec<String>> = None;
    for line in text.lines().map(str::trim) {
        match line {
            "(" => cur = Some(Vec::new()),
            ")" => {
                if let Some(v) = cur.take() {
                    if let Some((name, pins)) = v.split_first() {
                        r.insert(name.clone(), pins.iter().cloned().collect());
                    }
                }
            }
            _ => {
                if let Some(v) = cur.as_mut() {
                    v.push(line.to_string());
                }
            }
        }
    }
    let ecsv = csv(&String::from_utf8(tr_out::netlist::netlist_csv(board)).unwrap());
    let (n, d, p) = (
        col(&ecsv[0], "Net"),
        col(&ecsv[0], "Designator"),
        col(&ecsv[0], "Pin"),
    );
    let mut e: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in &ecsv[1..] {
        if !row[n].is_empty() {
            e.entry(row[n].clone())
                .or_default()
                .insert(format!("{}-{}", row[d], row[p]));
        }
    }
    assert!(!r.is_empty(), "empty reference netlist:\n{text}");
    assert_eq!(
        r, e,
        "netlist: reference (Protel, schematic) vs tr-out (board)"
    );
    // tr-out's own Protel netlist of the board: byte-identical to the reference's except for the component blocks'
    // empty lines – known: the reference writes two, tr-out (like tr-conn, the classic layout) three
    let ours = String::from_utf8(tr_out::netlist::protel_netlist(board)).unwrap();
    std::fs::write(dir.join("tr_out.NET"), &ours).unwrap();
    assert_ne!(
        ours, text,
        "Protel netlist: reference now writes three empty lines – drop the normalisation"
    );
    let two = ours.replace("\r\n\r\n\r\n\r\n]", "\r\n\r\n\r\n]");
    assert_eq!(
        two, text,
        "Protel netlist: tr-out (board) vs reference (schematic), byte for byte after the known difference"
    );
    eprintln!(
        "SAME protel netlist bytes ({} bytes; known: 3 vs 2 empty lines per component block)",
        text.len()
    );
}

/// RFC 4180 CSV → rows of fields (quotes, doubled quotes, commas inside quotes).
fn csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let mut row = Vec::new();
        let mut f = String::new();
        let mut q = false;
        let mut it = line.chars().peekable();
        while let Some(ch) = it.next() {
            match (ch, q) {
                ('"', true) if it.peek() == Some(&'"') => {
                    f.push('"');
                    it.next();
                }
                ('"', _) => q = !q,
                (',', false) => row.push(std::mem::take(&mut f)),
                _ => f.push(ch),
            }
        }
        row.push(f);
        rows.push(row);
    }
    rows
}

fn col(header: &[String], name: &str) -> usize {
    header
        .iter()
        .position(|h| h == name)
        .unwrap_or_else(|| panic!("no column {name} in {header:?}"))
}

/// Pick and place + BOM against the reference's `assembly` command (same project, no variant).
fn assembly_vs_reference(py: &str, dir: &Path, pcb: &Path, board: &tr_model::Board) {
    use tr_out::assembly::{bom_lines, pick_and_place_csv, PlacePoint, PnpOptions, Variant};
    let prj = dir.join("samp/Sample.PrjPcb");
    run_ref(
        py,
        &[
            "assembly",
            prj.to_str().unwrap(),
            pcb.to_str().unwrap(),
            "asm",
        ],
        dir,
    );
    let rtext = std::fs::read_to_string(dir.join("asm/PickPlace.csv")).unwrap();
    let r = csv(&rtext);
    let (rd, rx, ry, rl, rr) = (
        col(&r[0], "Designator"),
        col(&r[0], "Center-X(mm)"),
        col(&r[0], "Center-Y(mm)"),
        col(&r[0], "Layer"),
        col(&r[0], "Rotation"),
    );
    // The reference reports the pad centre in absolute board coordinates.
    let opts = PnpOptions {
        origin: Some(tr_model::Point::ORIGIN),
        point: PlacePoint::PadCenter,
        ..Default::default()
    };
    let etext = String::from_utf8(pick_and_place_csv(board, &Variant::default(), &opts)).unwrap();
    let e = csv(&etext);
    let (ed, ex, ey, el, er) = (
        col(&e[0], "Designator"),
        col(&e[0], "X"),
        col(&e[0], "Y"),
        col(&e[0], "Layer"),
        col(&e[0], "Rotation"),
    );
    assert_eq!(r.len(), e.len(), "PnP rows:\n{rtext}\n{etext}");
    assert!(r.len() > 1);
    let num = |s: &str| s.parse::<f64>().unwrap();
    for rrow in &r[1..] {
        let erow = e[1..]
            .iter()
            .find(|x| x[ed] == rrow[rd])
            .unwrap_or_else(|| panic!("{} missing in tr-out PnP", rrow[rd]));
        assert!(
            (num(&rrow[rx]) - num(&erow[ex])).abs() <= 0.0001
                && (num(&rrow[ry]) - num(&erow[ey])).abs() <= 0.0001,
            "{}: reference {},{} vs tr-out {},{}",
            rrow[rd],
            rrow[rx],
            rrow[ry],
            erow[ex],
            erow[ey]
        );
        let side = |s: &str| s.to_ascii_lowercase().starts_with("top");
        assert_eq!(side(&rrow[rl]), side(&erow[el]), "{} side", rrow[rd]);
        let rot = |s: &str| num(s).rem_euclid(360.0);
        assert!(
            (rot(&rrow[rr]) - rot(&erow[er])).abs() < 0.001,
            "{} rotation {} vs {}",
            rrow[rd],
            rrow[rr],
            erow[er]
        );
    }

    // BOM: the same grouping of designators, footprint, Comment (tr-model 0.8.0: the comment text, #21a) and
    // Description (SOURCEDESCRIPTION, kept as parameter `Description`) per line.
    type Line = (Vec<String>, String, String, String);
    let rb = csv(&std::fs::read_to_string(dir.join("asm/BOM.csv")).unwrap());
    let (bd, bf) = (col(&rb[0], "Designator"), col(&rb[0], "Footprint"));
    let (bc, bs) = (col(&rb[0], "Comment"), col(&rb[0], "Description"));
    let mut rg: Vec<Line> = rb[1..]
        .iter()
        .map(|x| {
            let mut d: Vec<String> = x[bd].split(',').map(|s| s.trim().to_string()).collect();
            d.sort();
            (d, x[bf].clone(), x[bc].clone(), x[bs].clone())
        })
        .collect();
    let mut eg: Vec<Line> = bom_lines(board, &Variant::default())
        .into_iter()
        .map(|l| {
            let mut d = l.designators.clone();
            d.sort();
            let desc = l
                .params
                .iter()
                .find(|(k, _)| k == "Description")
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            (d, l.footprint.clone(), l.value.clone(), desc)
        })
        .collect();
    rg.sort();
    eg.sort();
    assert_eq!(
        rg, eg,
        "BOM lines (designators, footprint, comment, description): reference vs tr-out"
    );
}

/// IPC-2581 against the reference's `release` package of the project in `prj_dir` (`Sample.PrjPcb` + its
/// `Sample.PcbDoc`): `reference_ipc_check.py` compares layer roles, copper pads per side (land, rotation, net, pin),
/// pin nets, holes, components (package, side, position, rotation), packages (pins) and the profile box – every line
/// must be `SAME` (no known differences). With `sensitivity`, one tr-out pad moved by 0.1 mm must turn `pads TOP`
/// into a `DIFF`.
fn ipc_vs_reference(
    py: &str,
    dir: &Path,
    prj_dir: &Path,
    board: &tr_model::Board,
    sensitivity: bool,
) {
    let rel = dir.join("ipc_rel");
    let _ = std::fs::remove_dir_all(&rel);
    run_ref(
        py,
        &[
            "release",
            prj_dir.join("Sample.PrjPcb").to_str().unwrap(),
            "A",
            rel.to_str().unwrap(),
        ],
        dir,
    );
    let ref_xml = rel.join("Sample_A/package/ipc2581/Sample.xml");
    assert!(ref_xml.exists(), "reference release has no IPC-2581");
    let f = tr_out::ipc2581::ipc2581_file(board, &Default::default(), &Default::default());
    let tr_xml = dir.join("tr_ipc2581.xml");
    std::fs::write(&tr_xml, &f.bytes).unwrap();
    let check = |es: &Path| -> String {
        let out = Command::new("python3")
            .arg("-I")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/reference_ipc_check.py"
            ))
            .arg(&ref_xml)
            .arg(es)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "{text}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        text
    };
    let text = check(&tr_xml);
    eprintln!("IPC-2581 vs reference:\n{text}");
    let diffs: Vec<&str> = text
        .lines()
        .filter(|l| !l.starts_with("SAME") && !l.starts_with("NOTE"))
        .collect();
    assert!(
        diffs.is_empty(),
        "IPC-2581 differs from the reference:\n{}",
        diffs.join("\n")
    );
    for must in [
        "SAME pads TOP",
        "SAME holes",
        "SAME components",
        "SAME packages",
        "SAME pin nets",
    ] {
        assert!(
            text.lines().any(|l| l.starts_with(must)),
            "{must} missing:\n{text}"
        );
    }
    if sensitivity {
        let xml = String::from_utf8(f.bytes.clone()).unwrap();
        // first top-layer pad location after the top copper LayerFeature (layers carry the board's names)
        let sig = xml
            .find("layerFunction=\"SIGNAL\" side=\"TOP\"")
            .expect("top signal layer");
        let ns = xml[..sig].rfind("name=\"").unwrap() + "name=\"".len();
        let top = &xml[ns..ns + xml[ns..].find('"').unwrap()];
        let at = xml
            .find(&format!("<LayerFeature layerRef=\"{top}\""))
            .expect("top layer feature");
        let p = at + xml[at..].find("<Pad").unwrap();
        let l = p + xml[p..].find("<Location x=\"").unwrap() + "<Location x=\"".len();
        let end = l + xml[l..].find('"').unwrap();
        let x: f64 = xml[l..end].parse().unwrap();
        let moved = format!("{}{:.6}{}", &xml[..l], x + 0.1, &xml[end..]);
        let mp = dir.join("tr_ipc2581_moved.xml");
        std::fs::write(&mp, moved).unwrap();
        let t = check(&mp);
        assert!(
            t.lines().any(|l| l.starts_with("DIFF pads TOP")),
            "a 0.1 mm pad shift is not detected in IPC-2581:\n{t}"
        );
    }
}

/// ODB++ comparisons that differ today, by the line prefix `reference_odb_check.py` prints, with the cause
/// (REPORT run 10). Every other `DIFF` line fails the test; a known one that turns `SAME` is reported.
const ODB_KNOWN: &[(&str, &str)] = &[
    ("layer SOLDER_MASK:top", "tr-out applies the SolderMaskExpansion rule (4 mil), the reference does not"),
    ("layer SOLDER_MASK:bot", "mask expansion as above"),
    ("layer SILK_SCREEN:top", "tr-out strokes the 5 shown designator texts (49 lines; the hidden comments are skipped since tr-model 0.8.0), the reference writes none"),
    (
        "no-net convention",
        "tr-out lists unconnected pins under ODB++'s `$NONE$` net, the reference writes net -1 (same meaning)",
    ),
    ("cadnet netlist present", "tr-out writes no netlists/cadnet yet (spec text of the record not available)"),
];

/// Reference `odb` job of `pcb` vs tr-out's ODB++ of `board` (written under `dir`), classified with `ODB_KNOWN`:
/// fails on any unexplained `DIFF`; returns the checker's output and both job directories.
fn odb_vs_reference(
    py: &str,
    dir: &Path,
    pcb: &Path,
    board: &tr_model::Board,
    extra_known: &[(&str, &str)],
) -> (String, PathBuf, PathBuf) {
    std::fs::create_dir_all(dir).unwrap();
    run_ref(py, &["odb", pcb.to_str().unwrap(), "ref"], dir);
    let ref_job = std::fs::read_dir(dir.join("ref"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.is_dir())
        .expect("reference ODB++ job directory");

    let job = tr_out::odbpp::odbpp(board, &Default::default());
    let es = dir.join("es");
    for (name, bytes) in &job.files {
        let p = es.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    let tr_job = std::fs::read_dir(&es)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.is_dir())
        .expect("tr-out job directory");
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/reference_odb_check.py"
        ))
        .arg(&ref_job)
        .arg(&tr_job)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut fails = vec![];
    let mut same = 0;
    for l in text.lines() {
        let (verdict, rest) = l.split_once(' ').unwrap_or((l, ""));
        let known = ODB_KNOWN
            .iter()
            .chain(extra_known)
            .find(|(k, _)| rest.starts_with(k));
        match (verdict, known) {
            ("SAME", None) => same += 1,
            ("SAME", Some((k, _))) => {
                eprintln!("known ODB++ difference now matches – trim ODB_KNOWN: {k}")
            }
            ("DIFF", Some((_, why))) => {
                eprintln!("known ODB++ difference: {rest}\n    cause: {why}")
            }
            _ => fails.push(l.to_string()),
        }
    }
    eprintln!("ODB++ comparisons equal: {same}");
    assert!(
        fails.is_empty(),
        "unexplained ODB++ differences:\n{}",
        fails.join("\n")
    );
    (text, ref_job, tr_job)
}

/// ODB++ at feature level: the reference's `odb` job against tr-out's `.tgz` of the same PcbDoc.
#[test]
fn reference_sample_odbpp() {
    let Some(py) = reference_python() else {
        assert!(
            std::env::var("TR_OUT_REQUIRE_REFERENCE").is_err(),
            "reference comparison required but TR_OUT_REFERENCE_PY is not available"
        );
        eprintln!("SKIP: set TR_OUT_REFERENCE_PY to a python with the reference installed");
        return;
    };
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("reference_odb");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    run_ref(&py, &["sample", "samp"], &dir);
    let pcb = dir.join("samp/Sample.PcbDoc");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).expect("read sample");
    let (text, ref_job, tr_job) = odb_vs_reference(&py, &dir, &pcb, &board, &[]);
    // the core geometry must be among the equal comparisons
    for must in [
        "SAME layer COPPER:0",
        "SAME layer DRILL:0",
        "SAME layer SOLDER_PASTE:top",
        "SAME profile",
        "SAME packages",
        "SAME components top",
    ] {
        assert!(
            text.lines().any(|l| l.starts_with(must)),
            "{must} missing:\n{text}"
        );
    }
    // Sensitivity: one top copper pad of tr-out moved by 0.1 mm must be reported.
    // top copper = the first SIGNAL row of the matrix (layer names follow the stack-up since R20261104T0908)
    let mx = std::fs::read_to_string(tr_job.join("matrix/matrix")).unwrap();
    let top = mx
        .split("LAYER {")
        .find(|b| b.contains("TYPE=SIGNAL") || b.contains("TYPE=POWER_GROUND"))
        .and_then(|b| b.lines().find_map(|l| l.trim().strip_prefix("NAME=")))
        .expect("signal layer")
        .to_lowercase();
    let f = tr_job.join(format!("steps/pcb/layers/{top}/features"));
    let t = std::fs::read_to_string(&f).unwrap();
    let mut done = false;
    let moved: String = t
        .lines()
        .map(|l| {
            if !done && l.starts_with("P ") {
                done = true;
                let mut w: Vec<String> = l.split(' ').map(String::from).collect();
                w[1] = format!("{:.6}", w[1].parse::<f64>().unwrap() + 0.1);
                w.join(" ")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&f, moved).unwrap();
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/reference_odb_check.py"
        ))
        .arg(&ref_job)
        .arg(&tr_job)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.lines().any(|l| l.starts_with("DIFF layer COPPER:0")),
        "mutation not seen:\n{text}"
    );
}

const EDITED_EXACT: &[(&str, &str)] = &[
    ("Copper_Top.gbr", "copper_l1.gbr"),
    ("Copper_Bot.gbr", "copper_l2.gbr"),
    ("Paste_Top.gbr", "paste_top.gbr"),
    ("Paste_Bot.gbr", "paste_bot.gbr"),
    ("Profile.gbr", "profile.gbr"),
    // the reference ignores the SolderMaskExpansion rule: its masks = tr-out's masks of the same board with a
    // top-priority 0-expansion rule added (`zero/`)
    ("Soldermask_Top.gbr", "zero/mask_top.gbr"),
    ("Soldermask_Bot.gbr", "zero/mask_bot.gbr"),
];
/// ODB++ differences of the edited board on top of `ODB_KNOWN` (run 11). The reference's ODB++ paste / mask symbols
/// of a part rotated by 90° / 270° keep the unrotated land size (e.g. `rect1300x600` where its own copper layer has
/// `rect599.999x1300` at the same place, orient 0) – a reference defect: its Gerber paste of the same file equals
/// tr-out's (`EDITED_EXACT`), and tr-out's ODB++ paste uses the copper's rotated size.
const EDITED_ODB_KNOWN: &[(&str, &str)] = &[
    (
        "layer SOLDER_PASTE:top",
        "reference ODB++ paste ignores the 90/270 deg part rotation (w/h not swapped); its Gerber paste agrees with tr-out",
    ),
    (
        "mask top = reference + 0.1016 mm",
        "reference ODB++ mask ignores the 90/270 deg part rotation as the paste does",
    ),
];

const EDITED_DRILLS: &[(&str, &str)] = &[("PTH.drl", "drill_pth.drl")];

fn ref_reads(py: &str, pcb: &Path, cwd: &Path) -> bool {
    Command::new(py)
        .args(["-m", LEGACY_MODULE, "gerber"])
        .arg(pcb)
        .args(["probe_out", "--stem", "P"])
        .current_dir(cwd)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// On the file's own 1e-4 mil grid, so the written file holds exactly the edited coordinates.
fn g(v: i64) -> i64 {
    tr_model::units::from_refeda(tr_model::units::to_refeda(v))
}

/// Reference comparison (b) on an EDITED board – corpus-free and richer than the plain sample: the reference's own
/// sample PcbDoc (its CLI command `sample`) is edited through tr-model (components rotated by 90° / 180° / 270° and
/// moved, a free track and a via added where the file allows) and written back with tr-io-refeda's patch writer
/// (`pcbwrite::write_pcbdoc`). The reference (Python legacy prototype, black box) writes Gerber + drill of that edited file,
/// tr-out writes them from tr-io-refeda's reading of the same file; `reference_check.py` compares the rasters.
///
/// Opt-in exactly like `tests/reference.rs` (`TR_OUT_REFERENCE_PY`, `TR_OUT_REQUIRE_REFERENCE=1` makes it mandatory).
/// Mask layers: the reference ignores the SolderMaskExpansion rule, so its masks are compared with tr-out's copper
/// (cross pairs, as in `reference.rs`); the top legend is not compared (the reference renders no texts).
#[test]
fn reference_edited_sample() {
    let (Some(py), true) = (reference_python(), have_checker()) else {
        assert!(
            std::env::var("TR_OUT_REQUIRE_REFERENCE").is_err(),
            "reference comparison required but TR_OUT_REFERENCE_PY / gerbonara are not available"
        );
        eprintln!("SKIP: set TR_OUT_REFERENCE_PY to a python with the reference installed");
        return;
    };
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("reference_edited");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    run_ref(&py, &["sample", "samp"], &dir);
    let src = dir.join("samp/Sample.PcbDoc");
    let template = std::fs::read(&src).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&src).expect("read sample");

    // --- edit: rotate every component by a different angle, move two of them ---
    let mut b = tr_model::BoardBuilder::from_board(board.clone());
    // Orthogonal only: a 30° / 45° rotation puts owned pads off the file's 1e-4 mil grid and the writer's self-check
    // refuses the file (MODEL_REQUESTS #22); the non-orthogonal case is covered by tr-out's own tests.
    let angles = [90.0, 180.0, 270.0, 90.0, 270.0];
    let mut rotated = Vec::new();
    for (i, c) in board.components().iter().enumerate() {
        let a = angles[i % angles.len()];
        assert!(
            b.rotate_component(c.id, c.position, a),
            "rotate {}",
            c.designator
        );
        rotated.push((c.designator.clone(), a));
        if i % 2 == 1 {
            let d = tr_model::Point::new(g(tr_model::mil(37.0)), g(-tr_model::mil(11.5)));
            assert!(b.translate(c.id, d));
        }
    }
    let rotate_only = b.clone().build();

    // Add a free track and a via of a signal net. Writer v1 copies a free record of the same kind – the sample may
    // have none; then the next smaller edit is tried and the reduction is reported.
    let net = board
        .nets()
        .iter()
        .find(|n| !n.name.is_empty())
        .map(|n| n.id);
    let bb = board.bbox();
    let at = tr_model::Point::new(
        g(bb.min.x + (bb.max.x - bb.min.x) / 3),
        g(bb.min.y + (bb.max.y - bb.min.y) / 3),
    );
    let end = at + tr_model::Point::new(g(tr_model::mil(150.0)), g(tr_model::mil(50.0)));
    let mut bt = b.clone();
    bt.add_track(
        tr_model::Layer::Copper(0),
        at,
        end,
        tr_model::mil(10.0),
        net,
    );
    let with_track = bt.clone().build();
    bt.add_via(end, tr_model::mil(24.0), tr_model::mil(12.0), net);
    let with_both = bt.build();

    let pcb = dir.join("Edited.PcbDoc");
    let mut chosen = None;
    for (what, cand) in [
        ("track + via", &with_both),
        ("track", &with_track),
        ("rotations / moves", &rotate_only),
    ] {
        match tr_io_refeda::pcbwrite::write_pcbdoc(cand, &template, &pcb) {
            Ok(st) => {
                eprintln!(
                    "written: {what} ({} patched, {} added)",
                    st.patched, st.added
                );
                chosen = Some((cand.clone(), st.added));
                break;
            }
            Err(e) => eprintln!("NOTE: writer refused {what}: {e}"),
        }
    }
    let (edited, added) = chosen.expect("writer accepts at least the rotations / moves");
    eprintln!("edited: {rotated:?}, added records {added}");

    // MODEL_REQUESTS #22a (fixed in 0.8.0): the writer keeps the template's CFB version (3) and CLSIDs, so the
    // reference reads the written file as is – no re-wrap any more.
    assert_eq!(
        cfb::open(&pcb).unwrap().version(),
        cfb::CompoundFile::open(std::io::Cursor::new(&template[..]))
            .unwrap()
            .version(),
        "written PcbDoc must keep the template's CFB version"
    );
    assert!(
        ref_reads(&py, &pcb, &dir),
        "the reference must read the writer's file"
    );
    let (back, stats) = tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).expect("read edited");
    assert!(stats.skipped.is_empty(), "{stats:?}");
    assert_eq!(back.pads().len(), edited.pads().len());
    assert_eq!(back.vias().len(), edited.vias().len());
    // the edit really happened: some pad changed its rotation
    assert!(back
        .pads()
        .iter()
        .zip(board.pads())
        .any(|(p, q)| (p.rotation - q.rotation).abs() > 1.0));

    run_ref(
        &py,
        &["gerber", pcb.to_str().unwrap(), "ref", "--stem", "S"],
        &dir,
    );
    let es = dir.join("es");
    std::fs::create_dir_all(&es).unwrap();
    for f in tr_out::fabrication_set(&back, &Default::default()) {
        std::fs::write(es.join(&f.name), &f.bytes).unwrap();
    }

    let mut zb = tr_model::BoardBuilder::from_board(back.clone());
    zb.add_rule(
        "lout_zero_mask",
        0,
        tr_model::rules::Scope::All,
        tr_model::rules::Scope::All,
        tr_model::rules::RuleKind::SolderMaskExpansion { expansion: 0 },
    );
    let zero = zb.build();
    std::fs::create_dir_all(es.join("zero")).unwrap();
    for f in tr_out::fabrication_set(&zero, &Default::default()) {
        std::fs::write(es.join("zero").join(&f.name), &f.bytes).unwrap();
    }
    // the 0-expansion board really opens less than the board's own rule
    assert!(
        std::fs::read(es.join("zero/mask_top.gbr")).unwrap()
            != std::fs::read(es.join("mask_top.gbr")).unwrap()
    );

    let mut pairs: Vec<String> = EDITED_EXACT
        .iter()
        .map(|(r, e)| format!("S_{r}={e}"))
        .collect();
    pairs.extend(EDITED_DRILLS.iter().map(|(r, e)| format!("S_{r}={e}")));
    let out = Command::new("python3")
        .arg("-I")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/reference_check.py"
        ))
        .arg(dir.join("ref"))
        .arg(&es)
        .arg("20")
        .args(&pairs)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    eprintln!("{text}");
    let rows: HashMap<(String, String), Vec<String>> = text
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 5).then(|| {
                (
                    (f[1].trim_start_matches("S_").to_string(), f[2].to_string()),
                    f[3..].iter().map(|s| s.to_string()).collect(),
                )
            })
        })
        .collect();
    let row = |r: &str, e: &str| -> &Vec<String> {
        rows.get(&(r.to_string(), e.to_string()))
            .unwrap_or_else(|| panic!("no result for {r} / {e}"))
    };
    let mut bad = Vec::new();
    for (r, e) in EDITED_EXACT {
        let f = row(r, e);
        if f[2] != "0" {
            bad.push(format!("{r} / {e}: {f:?}"));
        }
    }
    for (r, e) in EDITED_DRILLS {
        let f = row(r, e);
        if f[0] != f[1] || f[2] != "0" || f[3].parse::<f64>().unwrap() > 1.0 {
            bad.push(format!("{r} / {e}: {f:?}"));
        }
    }
    assert!(bad.is_empty(), "edited board differs:\n{}", bad.join("\n"));
    assert!(
        row("Copper_Top.gbr", "copper_l1.gbr")[0]
            .parse::<i64>()
            .unwrap()
            > 1000
    );
    // pick and place of the rotated / moved parts against the reference's `assembly` of the edited file
    assembly_vs_reference(&py, &dir, &pcb, &back);
    // ODB++ of the edited board: rotated toeprints / packages, the added track (known differences as on the sample
    // plus EDITED_ODB_KNOWN)
    let (odb, _, _) = odb_vs_reference(&py, &dir.join("odb"), &pcb, &back, EDITED_ODB_KNOWN);
    for must in [
        "SAME layer COPPER:0",
        "SAME layer COPPER:1",
        "SAME layer DRILL:0",
        "SAME packages",
        "SAME components top",
    ] {
        assert!(
            odb.lines().any(|l| l.starts_with(must)),
            "edited ODB++: {must} missing:\n{odb}"
        );
    }
    // IPC-2581 of the edited board: the reference's release of a copy of the project with the edited PcbDoc
    let se = dir.join("samp_edited");
    std::fs::create_dir_all(&se).unwrap();
    for e in std::fs::read_dir(dir.join("samp")).unwrap().flatten() {
        if e.path().is_file() {
            std::fs::copy(e.path(), se.join(e.file_name())).unwrap();
        }
    }
    std::fs::copy(&pcb, se.join("Sample.PcbDoc")).unwrap();
    ipc_vs_reference(&py, &dir, &se, &back, false);
    if added > 0 {
        assert!(row("PTH.drl", "drill_pth.drl")[0].parse::<usize>().unwrap() > 0);
    }
}

/// Library footprints of the reference sample (run 12, DESIGN §4a): the reference writes `Sample.PcbLib` next to
/// its sample board; tr-io-refeda reads both. The placed parts must equal their library footprints in pin names,
/// positions (≤ 1 µm) and holes. Observed and asserted: the only difference is the corner radius of the
/// rounded-rectangle lands (library 25 %, board 50 % – the file bytes say so; the reference's own `footprints`
/// check does not compare radii). The findings must not change when every part is rotated (0 / 90 / 180 / 270 /
/// 30 / 45°) – the check's frame transform on real data. Needs only the reference (no gerbonara).
#[test]
fn reference_sample_footprints() {
    use tr_out::footprint::{footprint_check, FootprintDiff, FootprintLib};
    use tr_out::ipc2581::StdEntry;
    let Some(py) = reference_python() else {
        assert!(
            std::env::var("TR_OUT_REQUIRE_REFERENCE").is_err(),
            "reference comparison required but TR_OUT_REFERENCE_PY is not available"
        );
        eprintln!("SKIP: set TR_OUT_REFERENCE_PY to a python with the reference installed");
        return;
    };
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("reference_footprints");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    run_ref(&py, &["sample", "samp"], &dir);
    let (board, _) =
        tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join("samp/Sample.PcbDoc")).expect("read sample");
    let fps = tr_io_refeda::pcblib::read_pcblib(&dir.join("samp/Sample.PcbLib")).expect("read lib");
    // MODEL_REQUESTS #23 (fixed in tr-io-refeda, the model notes round 8): no non-footprint storage is returned
    assert_eq!(
        fps.len(),
        4,
        "{:?}",
        fps.iter().map(|f| &f.name).collect::<Vec<_>>()
    );
    assert!(fps.iter().all(|f| !f.name.contains('|')));
    let mut lib = FootprintLib::new();
    for f in &fps {
        lib.add(&f.name, &f.description, f.height, &f.board);
    }
    assert_eq!(lib.len(), 4, "{:?}", lib.names().collect::<Vec<_>>());
    for c in board.components().iter() {
        assert!(
            lib.get(&c.footprint).is_some(),
            "{} {}",
            c.designator,
            c.footprint
        );
    }

    // library vs the placed instances, land by land: equal up to the rounded-rect radius
    let placed = FootprintLib::from_placed(&board);
    let strip = |e: &StdEntry| match e {
        StdEntry::RectRound(w, h, _) => StdEntry::RectRound(*w, *h, 0),
        e => e.clone(),
    };
    let mut radius_pairs = std::collections::BTreeSet::new();
    for name in placed.names() {
        let (a, b) = (placed.get(name).unwrap(), lib.get(name).unwrap());
        assert_eq!(a.pins.len(), b.pins.len(), "{name}");
        for (p, q) in a.pins.iter().zip(&b.pins) {
            assert_eq!(p.name, q.name, "{name}");
            assert!(
                (p.at.x - q.at.x).abs() <= 1_000 && (p.at.y - q.at.y).abs() <= 1_000,
                "{name} pin {} at {:?} vs {:?}",
                p.name,
                p.at,
                q.at
            );
            assert_eq!(p.thru, q.thru, "{name} pin {}", p.name);
            assert_eq!(strip(&p.land), strip(&q.land), "{name} pin {}", p.name);
            if let (StdEntry::RectRound(w, h, r1), StdEntry::RectRound(_, _, r2)) =
                (&p.land, &q.land)
            {
                if r1 != r2 {
                    let pct = |r: i64| (200.0 * r as f64 / (*w).min(*h) as f64).round() as i64;
                    radius_pairs.insert((pct(*r1), pct(*r2)));
                }
            }
        }
    }
    assert_eq!(
        radius_pairs.into_iter().collect::<Vec<_>>(),
        [(50, 25)],
        "board vs library corner radius (percent of the shorter side)"
    );

    // the check reports exactly those lands, and the same set for every rotation
    let summary = |b: &tr_model::Board| -> Vec<String> {
        footprint_check(b, &lib)
            .into_iter()
            .map(|f| {
                assert!(matches!(f.diff, FootprintDiff::LandDiffers { .. }), "{f:?}");
                format!("{} {:?}", f.designator, f.diff)
            })
            .collect()
    };
    let base = summary(&board);
    let lands: usize = placed
        .names()
        .map(|n| {
            let k = board
                .components()
                .iter()
                .filter(|c| c.footprint == n)
                .count();
            k * placed
                .get(n)
                .unwrap()
                .pins
                .iter()
                .filter(|p| matches!(p.land, StdEntry::RectRound(..)))
                .count()
        })
        .sum();
    assert_eq!(base.len(), lands, "{base:#?}");
    for a in [90.0, 180.0, 270.0, 30.0, 45.0] {
        let mut b = tr_model::BoardBuilder::from_board(board.clone());
        for c in board.components().iter() {
            assert!(b.rotate_component(c.id, c.position, a));
        }
        assert_eq!(summary(&b.build()), base, "rotated {a}°");
    }
}

/// Realistic land patterns as a footprint library (run 12): the reference's IPC-7351B generator (CLI command
/// `footprint`, black box) writes chip, MELF, SOIC, QFP, BGA and 2-row header PcbLibs; tr-io-refeda reads them. Each
/// footprint is placed through tr-model at 0 / 90 / 180 / 270 / 30 / 45° on both sides (bottom = mirror Y, then
/// rotate): `footprint_check` must be clean, `from_placed` must equal the library pins, and the IPC-2581 / ODB++
/// packages must take the library body outline and height. Needs only the reference.
#[test]
fn reference_generated_footprints() {
    use tr_model::{BoardBuilder, Contour, Layer, PadStack, Point, Rect, Side};
    use tr_out::footprint::{footprint_check, FootprintLib};
    let Some(py) = reference_python() else {
        assert!(
            std::env::var("TR_OUT_REQUIRE_REFERENCE").is_err(),
            "reference comparison required but TR_OUT_REFERENCE_PY is not available"
        );
        eprintln!("SKIP: set TR_OUT_REFERENCE_PY to a python with the reference installed");
        return;
    };
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("reference_generated_fp");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let gens: &[(&str, &[&str])] = &[
        (
            "chip",
            &["kind=R", "L=1.5,1.7", "W=0.7,0.9", "T=0.2,0.4", "H=0.55"],
        ),
        ("melf", &["kind=D", "L=3.3,3.7", "D=1.4,1.6", "T=0.3,0.5"]),
        (
            "dual_row",
            &[
                "pins=8",
                "pitch=1.27",
                "E=5.8,6.2",
                "L=0.4,1.27",
                "b=0.31,0.51",
                "D=4.8,5.0",
                "E1=3.8,4.0",
                "H=1.75",
            ],
        ),
        (
            "quad",
            &[
                "pins=32",
                "pitch=0.8",
                "E=8.8,9.2",
                "L=0.45,0.75",
                "b=0.3,0.45",
                "D=6.9,7.1",
                "H=1.6",
            ],
        ),
        (
            "bga",
            &[
                "cols=4",
                "rows=4",
                "pitch=0.8",
                "ball=0.4",
                "D=4",
                "E=4",
                "H=1.0",
            ],
        ),
        (
            "tht_rows",
            &[
                "pins=6",
                "rows=2",
                "pitch=2.54",
                "row_pitch=2.54",
                "lead=0.64",
                "body=7.6,5.1",
                "H=8.5",
            ],
        ),
    ];
    let mut lib = FootprintLib::new();
    let mut fps = Vec::new();
    for (kind, params) in gens {
        let out = format!("{kind}.PcbLib");
        let mut args = vec!["footprint", kind];
        for p in *params {
            args.push("--p");
            args.push(p);
        }
        args.push(&out);
        run_ref(&py, &args, &dir);
        for f in tr_io_refeda::pcblib::read_pcblib(&dir.join(&out)).expect("read generated lib") {
            assert!(!f.board.pads().is_empty(), "{kind}: {} has no pads", f.name);
            lib.add(&f.name, &f.description, f.height, &f.board);
            fps.push(f);
        }
    }
    assert_eq!(fps.len(), gens.len(), "one footprint per generator");

    let n = 4;
    let mut b = BoardBuilder::new(n, tr_model::mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(200.0, 200.0),
    )));
    let mut k = 0;
    for (fi, f) in fps.iter().enumerate() {
        let o = f.board.origin();
        for (si, side) in [Side::Top, Side::Bottom].into_iter().enumerate() {
            for (ai, rot) in [0.0, 90.0, 180.0, 270.0, 30.0, 45.0]
                .into_iter()
                .enumerate()
            {
                k += 1;
                let at = Point::mm(10.0 + 15.0 * (ai + 6 * si) as f64, 10.0 + 30.0 * fi as f64);
                let c = b.add_component(&format!("U{k}"), &f.name, at, 0.0, side);
                for p in f.board.pads().iter() {
                    assert_eq!(p.rotation, 0.0, "{}: generated pads are unrotated", f.name);
                    let mut off = p.position - o;
                    if side == Side::Bottom {
                        // tr-model 0.13.1 bottom convention (RefEDA's own flip): T · Rz(θ) · MirrorY
                        off = Point::new(off.x, -off.y);
                    }
                    match (&p.stack, p.hole) {
                        (PadStack::Through { top, .. }, Some(h)) => {
                            b.add_th_pad(Some(c), &p.name, at + off, top.clone(), h, None);
                        }
                        (PadStack::Smd { shape, .. }, None) => {
                            let l = if side == Side::Bottom { n - 1 } else { 0 };
                            b.add_smd_pad(
                                Some(c),
                                &p.name,
                                at + off,
                                Layer::Copper(l),
                                shape.clone(),
                                None,
                            );
                        }
                        other => panic!("{}: unexpected pad {other:?}", f.name),
                    }
                }
                if rot != 0.0 {
                    assert!(b.rotate_component(c, at, rot));
                }
            }
        }
    }
    let board = b.build();
    let f = footprint_check(&board, &lib);
    assert!(f.is_empty(), "{f:#?}");
    let placed = FootprintLib::from_placed(&board);
    for name in lib.names() {
        let (a, l) = (placed.get(name).unwrap(), lib.get(name).unwrap());
        assert_eq!(
            a.pins, l.pins,
            "{name}: first placement (0°, top) = library"
        );
    }
    // packages: every library footprint has an outline (its 3D body outline, else silk box ∪ pin box) and a
    // height, and every IPC-2581 package carries the height
    let opts = tr_out::ipc2581::Ipc2581Options {
        footprints: Some(std::sync::Arc::new(lib.clone())),
        ..Default::default()
    };
    let doc = tr_out::ipc2581::ipc2581(&board, &Default::default(), &opts);
    let doc = String::from_utf8(doc.bytes).unwrap();
    let pk: Vec<&str> = doc.split("<Package ").skip(1).collect();
    assert_eq!(
        pk.len(),
        gens.len(),
        "one package per footprint across rotations and sides"
    );
    for p in &pk {
        assert!(
            p.split('>').next().unwrap().contains("height=\""),
            "{}",
            &p[..80.min(p.len())]
        );
    }
    for name in lib.names() {
        let l = lib.get(name).unwrap();
        assert!(l.outline.is_some() && l.height > 0, "{name}");
    }
}
