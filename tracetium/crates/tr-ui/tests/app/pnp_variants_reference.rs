//! R4: pick and place PER PROJECT VARIANT vs the reference tool's own per-variant P&P files (black box; private data –
//! local only, counts are printed / asserted, nothing is written). `AE_W49_PNP` = a project folder holding the PrjPcb,
//! its PcbDoc and `Project Outputs for <project>/PnP_<variant>/PnP_<variant>.csv` from a reduced OutJob run of the
//! reference tool (one output per variant). Skipped when unset.
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;
use tr_out::assembly::{pick_and_place_csv, PlacePoint, PnpOptions, Variant};

fn xml_text(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// Rows of the first worksheet as strings (shared / inline strings and numbers).
fn xlsx_rows(p: &Path) -> Vec<Vec<String>> {
    let f = std::fs::File::open(p).unwrap();
    let mut z = zip::ZipArchive::new(f).unwrap();
    let mut read = |name: &str| -> String {
        let mut s = String::new();
        if let Ok(mut e) = z.by_name(name) {
            e.read_to_string(&mut s).unwrap();
        }
        s
    };
    let ss = read("xl/sharedStrings.xml");
    let sheet = read("xl/worksheets/sheet1.xml");
    let shared: Vec<String> = ss
        .split("<si>")
        .skip(1)
        .map(|si| {
            let si = si.split("</si>").next().unwrap_or("");
            let mut out = String::new();
            for part in si.split("<t").skip(1) {
                if let Some(start) = part.find('>') {
                    let rest = &part[start + 1..];
                    out.push_str(&xml_text(rest.split("</t>").next().unwrap_or("")));
                }
            }
            out
        })
        .collect();
    let col = |r: &str| -> usize {
        r.chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .fold(0, |a, c| a * 26 + (c as usize - 'A' as usize + 1))
            - 1
    };
    let mut rows = Vec::new();
    for row in sheet.split("<row").skip(1) {
        let row = row.split("</row>").next().unwrap_or("");
        let mut cells: Vec<String> = Vec::new();
        for c in row.split("<c ").skip(1) {
            let head = c.split('>').next().unwrap_or("");
            let r = head
                .split("r=\"")
                .nth(1)
                .and_then(|x| x.split('"').next())
                .unwrap_or("A1");
            let t = head
                .split("t=\"")
                .nth(1)
                .and_then(|x| x.split('"').next())
                .unwrap_or("");
            let v = c.split("<v>").nth(1).and_then(|x| x.split("</v>").next());
            let inl = c.split("<t>").nth(1).and_then(|x| x.split("</t>").next());
            let val = match (t, v, inl) {
                ("s", Some(v), _) => shared
                    .get(v.parse::<usize>().unwrap_or(usize::MAX))
                    .cloned()
                    .unwrap_or_default(),
                (_, _, Some(i)) => xml_text(i),
                (_, Some(v), _) => xml_text(v),
                _ => String::new(),
            };
            let k = col(r);
            if cells.len() <= k {
                cells.resize(k + 1, String::new());
            }
            cells[k] = val;
        }
        rows.push(cells);
    }
    rows
}

fn designators_of_csv(t: &str) -> Vec<(String, f64, f64)> {
    let mut out = Vec::new();
    let mut header = false;
    for l in t.lines() {
        let f: Vec<&str> = l.split("\",\"").map(|x| x.trim_matches('"')).collect();
        if f.first() == Some(&"Designator") {
            header = true;
            continue;
        }
        if header && f.len() >= 3 {
            let mm = |s: &str| {
                s.trim_end_matches("mm")
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(f64::NAN)
            };
            out.push((f[0].to_string(), mm(f[1]), mm(f[2])));
        }
    }
    out
}

#[test]
fn pick_and_place_per_variant_matches_the_reference() {
    let Ok(dir) = std::env::var("AE_W49_PNP") else {
        eprintln!("AE_W49_PNP unset – skipped");
        return;
    };
    let dir = Path::new(&dir);
    let prj = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("PrjPcb"))
        })
        .expect("PrjPcb");
    let stem = prj.file_stem().unwrap().to_string_lossy().into_owned();
    let (board, _) =
        tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(format!("{stem}.PcbDoc"))).unwrap();
    let variants = tr_io_refeda::project::parse_variants(&String::from_utf8_lossy(
        &std::fs::read(&prj).unwrap(),
    ));
    let mut checked = 0;
    for v in &variants {
        if v.name.is_empty() {
            continue;
        }
        let csv = dir
            .join(format!("Project Outputs for {stem}"))
            .join(format!("PnP_{}", v.name))
            .join(format!("PnP_{}.csv", v.name));
        let Ok(reference) = std::fs::read_to_string(&csv) else {
            eprintln!("{}: no reference output – skipped", v.name);
            continue;
        };
        // the same path as File › Assembly Outputs › Pick and Place with Project › Variants set to this variant
        let vb = tr_ui::variant_board(&board, v);
        let ours = String::from_utf8(pick_and_place_csv(
            &vb,
            &Variant {
                not_fitted: v.not_fitted.clone(),
            },
            &PnpOptions {
                point: PlacePoint::PadCenter,
                ..Default::default()
            },
        ))
        .unwrap();
        let r = designators_of_csv(&reference);
        // ours: Designator,Value,Footprint,Layer,X,Y,Rotation (mm, unquoted)
        let o: Vec<(String, f64, f64)> = ours
            .lines()
            .skip(1)
            .filter_map(|l| {
                let f: Vec<&str> = l.split(',').collect();
                (f.len() >= 6).then(|| {
                    (
                        f[0].to_string(),
                        f[4].parse().unwrap_or(f64::NAN),
                        f[5].parse().unwrap_or(f64::NAN),
                    )
                })
            })
            .collect();
        let rs: BTreeSet<&str> = r.iter().map(|x| x.0.as_str()).collect();
        let os: BTreeSet<&str> = o.iter().map(|x| x.0.as_str()).collect();
        let only_ref: Vec<_> = rs.difference(&os).collect();
        let only_ours: Vec<_> = os.difference(&rs).collect();
        let pos_ok = r
            .iter()
            .filter(|(d, x, y)| {
                o.iter()
                    .any(|(e, a, b)| e == d && (a - x).abs() < 0.0015 && (b - y).abs() < 0.0015)
            })
            .count();
        eprintln!(
            "variant {}: reference {} parts, ours {}; only in reference {}, only ours {}; positions equal {pos_ok}",
            v.name,
            rs.len(),
            os.len(),
            only_ref.len(),
            only_ours.len()
        );
        assert!(only_ref.is_empty(), "{}: parts missing in ours", v.name);
        assert!(
            only_ours.is_empty(),
            "{}: parts the reference leaves out",
            v.name
        );
        // positions: the known pad-centre differences of the model notes Round 11 (through-hole connectors, a module …)
        // – 88–90 % here; the variant feature itself is the part SET above
        assert!(
            pos_ok * 100 >= r.len() * 85,
            "{}: positions {pos_ok} / {}",
            v.name,
            r.len()
        );
        checked += 1;
    }
    assert!(checked > 0, "no variant output found");
}

/// The same per-variant outputs' BOM (`BOM_<variant>/BOM_<variant>.xlsx`): the designators the reference lists equal
/// the fitted BOM parts of ours (not fitted and non-BOM component types left out; schematic-only parts from the compiled
/// schematic included).
#[test]
fn bom_per_variant_lists_the_reference_parts() {
    let Ok(dir) = std::env::var("AE_W49_PNP") else {
        eprintln!("AE_W49_PNP unset – skipped");
        return;
    };
    let dir = Path::new(&dir);
    let prj = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("PrjPcb"))
        })
        .expect("PrjPcb");
    let stem = prj.file_stem().unwrap().to_string_lossy().into_owned();
    let (board, _) =
        tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(format!("{stem}.PcbDoc"))).unwrap();
    let variants = tr_io_refeda::project::parse_variants(&String::from_utf8_lossy(
        &std::fs::read(&prj).unwrap(),
    ));
    // the reference BOM comes from the compiled SCHEMATIC: so does ours since R20261103T0108 (Reports › Bill of
    // Materials adds parts without a footprint on the board – tr_ui::project::bom_board over the compiled parts)
    let mut op = tr_ui::project::OpenProject::open(&prj).unwrap();
    let (parts, errs) = op.compiled_parts();
    assert!(errs.is_empty(), "{errs:?}");
    let full = tr_ui::project::bom_board(&board, &parts);
    let added = full
        .as_ref()
        .map_or(0, |b| b.components().len() - board.components().len());
    eprintln!(
        "compiled schematic: {} parts, {added} not on the board",
        parts.len()
    );
    let board = full.unwrap_or(board);
    let mut checked = 0;
    for v in variants.iter().filter(|v| !v.name.is_empty()) {
        let x = dir
            .join(format!("Project Outputs for {stem}"))
            .join(format!("BOM_{}", v.name))
            .join(format!("BOM_{}.xlsx", v.name));
        if !x.exists() {
            continue;
        }
        let rows = xlsx_rows(&x);
        let Some(hi) = rows
            .iter()
            .position(|r| r.iter().any(|c| c.trim() == "Designator"))
        else {
            panic!("{}: no Designator column", v.name)
        };
        let dc = rows[hi]
            .iter()
            .position(|c| c.trim() == "Designator")
            .unwrap();
        let reference: BTreeSet<String> = rows[hi + 1..]
            .iter()
            .filter_map(|r| r.get(dc))
            .flat_map(|d| {
                d.split(',')
                    .map(|x| x.trim().to_string())
                    .collect::<Vec<_>>()
            })
            .filter(|d| !d.is_empty())
            .collect();
        let vb = tr_ui::variant_board(&board, v);
        let variant = Variant {
            not_fitted: v.not_fitted.clone(),
        };
        let ours: BTreeSet<String> = tr_out::assembly::bom_lines(&vb, &variant)
            .iter()
            .filter(|l| l.fitted)
            .flat_map(|l| l.designators.clone())
            .collect();
        let only_ref: Vec<_> = reference.difference(&ours).collect();
        let only_ours: Vec<_> = ours.difference(&reference).collect();
        eprintln!(
            "BOM {}: reference {} designators, ours {}; only reference {}, only ours {}",
            v.name,
            reference.len(),
            ours.len(),
            only_ref.len(),
            only_ours.len()
        );
        assert!(only_ref.is_empty(), "{}: {only_ref:?}", v.name);
        assert!(only_ours.is_empty(), "{}: {only_ours:?}", v.name);
        checked += 1;
    }
    assert!(checked > 0);
}

/// The text file beside the CSV of the pick and place output: as many rows, its own name in the head.
pub fn text_file_beside(dir: &std::path::Path, want: usize) {
    let name = "Demo_Generates pick and place files.txt";
    let text = std::fs::read_to_string(dir.join(name)).unwrap();
    let rows: Vec<&str> = text.split("\r\n").collect();
    assert_eq!(rows.len(), want);
    assert!(rows[1].ends_with(name), "{}", rows[1]);
    assert!(rows[12].starts_with("Designator ") && rows[12].ends_with("Rotation "));
    assert!(rows
        .iter()
        .any(|l| l.starts_with("R1 ") && l.contains(" TopLayer ")));
}
