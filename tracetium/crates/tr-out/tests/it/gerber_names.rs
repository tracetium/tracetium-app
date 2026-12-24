//! Q-435: Gerber files with the usual extensions (`<base>.GTL` …): which file is which layer, that only the names differ
//! from the default set, the job file, and the base names that make a reader that goes by names take a file for
//! another layer. The reader is rebuilt here from its measured rule, without the code under test.

use std::process::Command;

use tr_model::{Board, Side};
use tr_out::gerber::GerberOptions;
use tr_out::gerber_names::{misleading_parts, unknown_inner_extensions, GerberNames};
use tr_out::image::OutLayer;
use tr_out::{fabrication_set, gbrjob::gerber_job, synth::synth_board, OutFile};

fn opts(base: Option<&str>, attributes: bool) -> GerberOptions {
    GerberOptions {
        creation_date: Some("2026-01-02T03:04:05Z".into()),
        project_id: Some("names".into()),
        attributes,
        names: base.map_or(GerberNames::Layers, GerberNames::with_extensions),
        ..Default::default()
    }
}

/// The fabrication set with two mechanical layers.
fn set(board: &Board, o: &GerberOptions) -> Vec<OutFile> {
    let mut files = fabrication_set(board, o);
    files.extend(tr_out::mechanical_layer_files(board, &[1, 77], o));
    files
}

fn text(f: &OutFile) -> String {
    String::from_utf8(f.bytes.clone()).unwrap()
}

#[test]
fn every_layer_has_its_usual_extension() {
    let n = GerberNames::with_extensions("Main Board");
    let ext = |l: OutLayer, copper: u8| {
        let name = n.file_name(l, copper);
        name.strip_prefix("Main Board.").unwrap().to_string()
    };
    let copper = |of: u8| (0..of).map(|i| ext(OutLayer::Copper(i), of)).collect();
    let inner: Vec<String> = copper(6);
    assert_eq!(inner, ["GTL", "G1", "G2", "G3", "G4", "GBL"]);
    let two: Vec<String> = copper(2);
    assert_eq!(two, ["GTL", "GBL"]);
    let one: Vec<String> = copper(1);
    assert_eq!(one, ["GTL"]);
    for (layer, want) in [
        (OutLayer::Mask(Side::Top), "GTS"),
        (OutLayer::Mask(Side::Bottom), "GBS"),
        (OutLayer::Paste(Side::Top), "GTP"),
        (OutLayer::Paste(Side::Bottom), "GBP"),
        (OutLayer::Silk(Side::Top), "GTO"),
        (OutLayer::Silk(Side::Bottom), "GBO"),
        (OutLayer::Profile, "GKO"),
        (OutLayer::DrillMap, "GD1"),
        (OutLayer::DrillGuide, "GG1"),
        (OutLayer::Mechanical(13), "GM13"),
    ] {
        assert_eq!(ext(layer, 6), want);
    }
    // a name that is none, and one with a folder in it
    let file = |base: &str| GerberNames::with_extensions(base).file_name(OutLayer::Profile, 2);
    assert_eq!(file("  "), "board.GKO");
    assert_eq!(file("a/b\\c"), "a_b_c.GKO");
}

#[test]
fn only_the_names_differ_from_the_default_set_and_the_job_file_follows() {
    let board = synth_board(7, 6, 1500);
    for attributes in [true, false] {
        let (o, e) = (opts(None, attributes), opts(Some("Main Board"), attributes));
        let (usual, named) = (set(&board, &o), set(&board, &e));
        let layers = tr_out::gerber_layers(&board);
        let own = tr_out::gerber_layers_named(&board, &e.names);
        let mech = ["mech_1.gbr", "mech_77.gbr"].map(String::from);
        let mech = mech.into_iter().zip(["GM1", "GM77"]);
        let mut pairs: Vec<(String, String)> = layers
            .into_iter()
            .zip(own)
            .map(|((_, a), (_, b))| (a, b))
            .chain(mech.map(|(a, b)| (a, format!("Main Board.{b}"))))
            .collect();
        let drills = usual.iter().filter(|f| f.name.ends_with(".drl"));
        pairs.extend(drills.map(|f| (f.name.clone(), f.name.clone())));
        assert_eq!((pairs.len(), usual.len()), (named.len(), named.len()));
        let of = |files: &[OutFile], n: &str| {
            let f = files.iter().find(|f| f.name == n);
            f.unwrap_or_else(|| panic!("no file {n}")).bytes.clone()
        };
        for (a, b) in &pairs {
            assert!(of(&usual, a) == of(&named, b), "{a} / {b}");
        }
        // the job file: the same functions under the new names
        let entries = |files: &[OutFile], o: &GerberOptions| {
            let job = text(&gerber_job(&board, files, o));
            let list = job.split("\"FilesAttributes\": [").nth(1).unwrap();
            let list = list.split("\"MaterialStackup\"").next().unwrap();
            let mut v: Vec<[String; 3]> = list
                .split("\"Path\": ")
                .skip(1)
                .map(|e| {
                    let q: Vec<&str> = e.split('"').collect();
                    // "<path>", "FileFunction": "<f>", "FilePolarity": "<p>"
                    [q[1], q[5], q[9]].map(String::from)
                })
                .collect();
            v.sort();
            v
        };
        let mut want = entries(&usual, &o);
        assert_eq!(want.len(), usual.len());
        for e in &mut want {
            e[0] = pairs.iter().find(|(a, _)| *a == e[0]).unwrap().1.clone();
        }
        want.sort();
        assert_eq!(entries(&named, &e), want);
    }
}

#[test]
fn a_fabrication_package_uses_the_names_too() {
    let board = synth_board(5, 4, 200);
    let o = opts(Some("Main"), true);
    let pkg = tr_out::fab_package::build(&board, &Default::default(), &o, &Default::default());
    let has = |n: &str| pkg.files.iter().any(|f| f.name == n);
    assert!(has("gerber/Main.GTL") && has("gerber/Main.G2") && has("gerber/Main.GBL"));
    assert!(!pkg.files.iter().any(|f| f.name.contains("copper_l")));
    let job = pkg.files.iter().find(|f| f.name.ends_with(".gbrjob"));
    assert!(text(job.unwrap()).contains("\"Main.GTL\""));
}

/// The measured rule: the types in their order with the parts that are known.
fn type_by_name(file: &str) -> &'static str {
    let types: [(&str, &[&str]); 13] = [
        ("top", &["top.", "comp", ".gtl"]),
        ("bottom", &["bottom", ".gbl"]),
        (
            "inner",
            &[
                "art", "signal", "internal", ".g1", ".g2", ".g3", ".g4", ".g5", ".g6",
            ],
        ),
        ("plane", &["gnd", "ground", ".gp1", ".gp2"]),
        ("silk top", &["silk", ".gto"]),
        ("silk bottom", &[".gbo"]),
        ("mask top", &["mask", ".gts"]),
        ("mask bottom", &["sm", ".gbs"]),
        ("paste top", &["paste", ".gtp"]),
        ("paste bottom", &[".gbp"]),
        ("drill top", &[".gd1", ".gg1"]),
        ("drill bottom", &[".gd2", ".gg2"]),
        ("border", &["out", ".gko"]),
    ];
    let name = file.to_lowercase().replace(' ', "_");
    let hit = types
        .iter()
        .find(|(_, parts)| parts.iter().any(|p| name.contains(p)));
    hit.map_or("temporary", |t| t.0)
}

/// The files of a board with 8 copper layers that the reader takes for something else.
fn wrong(base: &str) -> usize {
    let names = GerberNames::with_extensions(base);
    let want = |l: OutLayer| match l {
        OutLayer::Copper(0) => "top",
        OutLayer::Copper(7) => "bottom",
        OutLayer::Copper(_) => "inner",
        OutLayer::Silk(Side::Top) => "silk top",
        OutLayer::Silk(Side::Bottom) => "silk bottom",
        OutLayer::Mask(Side::Top) => "mask top",
        OutLayer::Mask(Side::Bottom) => "mask bottom",
        OutLayer::Paste(Side::Top) => "paste top",
        OutLayer::Paste(Side::Bottom) => "paste bottom",
        OutLayer::Profile => "border",
        _ => "drill top",
    };
    let board = synth_board(3, 8, 100);
    tr_out::gerber_layers_named(&board, &names)
        .iter()
        .filter(|(l, n)| type_by_name(n) != want(*l))
        .count()
}

#[test]
fn a_base_name_that_spoils_the_layers_is_found() {
    // measured names with the part that decided
    for (base, part) in [
        ("desktop", "top."),
        ("stop", "top."),
        ("Compact", "comp"),
        ("computer", "comp"),
        ("start", "art"),
        ("signal", "signal"),
        ("internal", "internal"),
        ("gnd", "gnd"),
        ("background", "ground"),
        ("Bottom", "bottom"),
        ("silk", "silk"),
        ("mask", "mask"),
        ("sma", "sm"),
        ("small", "sm"),
        ("paste", "paste"),
        ("x.gtl", ".g"),
    ] {
        assert!(misleading_parts(base).contains(&part), "{base}");
        assert!(
            wrong(base) > 0,
            "{base}: no file is taken for another layer"
        );
    }
    // names that do no harm: every file is what it should be
    for base in [
        "board",
        "Main Board",
        "stop-v2",
        "top silk no",
        "layout",
        "psu_rev-2.1",
    ] {
        let harmless = misleading_parts(base).is_empty();
        assert_eq!(harmless, wrong(base) == 0, "{base}");
    }
    assert!(misleading_parts("layout").is_empty() && misleading_parts("stop-v2").is_empty());
}

#[test]
fn inner_layers_the_reader_does_not_know_are_named() {
    assert!(unknown_inner_extensions(1).is_empty());
    assert!(unknown_inner_extensions(8).is_empty());
    assert_eq!(unknown_inner_extensions(9), [".G7"]);
    assert_eq!(unknown_inner_extensions(16), [".G7", ".G8", ".G9"]);
    for i in 7..=9 {
        assert_eq!(type_by_name(&format!("board.G{i}")), "temporary");
    }
}

/// An independent reader that sorts files into layers by their names alone.
#[test]
fn gerbonara_finds_every_layer_by_the_names() {
    let required = std::env::var("TR_OUT_REQUIRE_GERBONARA").is_ok_and(|v| v == "1");
    let there = Command::new("python3")
        .args(["-c", "import gerbonara"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !there {
        assert!(!required, "gerbonara is required but missing");
        eprintln!("skipped: python3 + gerbonara are missing");
        return;
    }
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("gerber_names");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // no attributes and no job file: only the names say what a file is
    for f in fabrication_set(&synth_board(7, 4, 300), &opts(Some("board"), false)) {
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
    let script = r#"
import sys, warnings
warnings.simplefilter("ignore")
from gerbonara import LayerStack
s = LayerStack.open_dir(sys.argv[1])
for k, l in sorted(s.graphic_layers.items(), key=str):
    print(k[0], k[1], l.original_path.name)
"#;
    let out = Command::new("python3")
        .args(["-c", script])
        .arg(&dir)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    let errors = String::from_utf8_lossy(&out.stderr);
    for line in [
        "top copper board.GTL",
        "inner_1 copper board.G1",
        "inner_2 copper board.G2",
        "bottom copper board.GBL",
        "top mask board.GTS",
        "bottom mask board.GBS",
        "top paste board.GTP",
        "bottom paste board.GBP",
        "top silk board.GTO",
        "bottom silk board.GBO",
        "mechanical outline board.GKO",
    ] {
        assert!(said.lines().any(|l| l == line), "{line}\n{said}\n{errors}");
    }
}

/// Counting from the board origin goes by what is in a file: a set with the usual extensions moves like the default set,
/// file by file, and its holes stay on its copper.
#[test]
fn the_usual_extensions_move_to_the_board_origin_like_the_default_names() {
    let board = synth_board(7, 6, 1500);
    let origin = (25_400_000, -12_700_000);
    for attributes in [true, false] {
        let moved = |base: Option<&str>| {
            let mut files = set(&board, &opts(base, attributes));
            let move_one = |f: &mut OutFile| {
                let before = text(f);
                tr_out::count_from_origin(f, origin);
                assert!(before != text(f), "{} did not move", f.name);
                text(f)
            };
            let mut texts: Vec<String> = files.iter_mut().map(move_one).collect();
            texts.sort(); // the files come in the order of their names
            texts
        };
        let (usual, named) = (moved(None), moved(Some("Main Board")));
        assert!(usual.len() > 8);
        assert!(usual == named, "attributes {attributes}");
    }
}
