//! Component models of a KiCad board stand where `kicad-cli pcb export step` (7.0.11) puts them.
//!
//! The board below has a box of 1 × 2 × 3 mm with a corner at its origin on parts of both sides, turned by 0°, 90°
//! and 30°, each with six offsets and rotations of the model, plus two scaled models. `MEASURED` holds the bounding
//! box of every part read from the exported STEP file with OpenCascade (mm).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tr_3d::from_model::body_transform;
use tr_3d::geom::v3;
use tr_mcad::kicad_models::{board_with_models, find, footprint_models, KicadFolders, Unusable};
use tr_model::BodyModel;

/// Part, then min x, y, z and max x, y, z.
const MEASURED: &str = "\
U0 10.000 -10.000 1.650 11.000 -8.000 4.650
U1 26.000 -8.000 2.150 27.000 -6.000 5.150
U2 40.000 -10.000 -0.350 41.000 -7.000 1.650
U3 52.000 -10.000 1.650 55.000 -8.000 2.650
U4 70.000 -11.000 1.650 72.000 -10.000 4.650
U5 85.747 -8.628 1.590 88.218 -5.194 5.033
U6 8.000 -25.000 1.650 10.000 -24.000 4.650
U7 21.000 -24.000 2.150 23.000 -23.000 5.150
U8 37.000 -25.000 -0.350 40.000 -24.000 1.650
U9 53.000 -28.000 1.650 55.000 -25.000 2.650
U10 70.000 -25.000 1.650 71.000 -23.000 4.650
U11 80.194 -24.253 1.590 83.628 -21.782 5.033
U12 9.000 -40.000 1.650 10.866 -37.768 4.650
U13 23.866 -37.768 2.150 25.732 -35.536 5.150
U14 38.500 -40.000 -0.350 40.866 -36.902 1.650
U15 51.402 -41.500 1.650 55.000 -38.268 2.650
U16 70.000 -40.866 1.650 72.232 -39.000 4.650
U17 83.698 -38.048 1.590 86.647 -34.619 5.033
U18 10.000 -57.000 -3.050 11.000 -55.000 -0.050
U19 26.000 -59.000 -3.550 27.000 -57.000 -0.550
U20 40.000 -58.000 -0.050 41.000 -55.000 1.950
U21 52.000 -57.000 -1.050 55.000 -55.000 -0.050
U22 70.000 -55.000 -3.050 72.000 -54.000 -0.050
U23 85.747 -59.806 -3.433 88.218 -56.372 0.010
U24 10.000 -70.000 -3.050 12.000 -69.000 -0.050
U25 27.000 -69.000 -3.550 29.000 -68.000 -0.550
U26 40.000 -70.000 -0.050 43.000 -69.000 1.950
U27 55.000 -73.000 -1.050 57.000 -70.000 -0.050
U28 69.000 -70.000 -3.050 70.000 -68.000 -0.050
U29 86.372 -69.253 -3.433 89.806 -66.782 0.010
U30 10.000 -86.732 -3.050 11.866 -84.500 -0.050
U31 26.866 -87.964 -3.550 28.732 -85.732 -0.550
U32 40.000 -87.598 -0.050 42.366 -84.500 1.950
U33 52.402 -88.232 -1.050 56.000 -85.000 -0.050
U34 69.500 -85.000 -3.050 71.732 -83.134 -0.050
U35 86.866 -88.003 -3.433 89.657 -85.365 0.010
S0 11.000 -103.000 2.150 13.000 -99.000 8.150
S1 26.000 -103.500 2.150 28.866 -99.536 11.150
";

/// The exporter stands every model 0.05 mm above the board surface; here it stands on it.
const LIFT: f64 = 0.05;
const THICKNESS: f64 = 1.6;
const BOX: [f64; 3] = [1.0, 2.0, 3.0];

fn part(name: &str, side: &str, at: [f64; 3], model: &str) -> String {
    let [x, y, rot] = at;
    format!(
        "(footprint \"t:{name}\" (layer \"{side}.Cu\") (at {x} {y} {rot})
          (fp_text reference \"{name}\" (at 0 0) (layer \"{side}.SilkS\"))
          (pad \"1\" smd rect (at 0 0 {rot}) (size 1 1) (layers \"{side}.Cu\"))
          {model})\n"
    )
}

fn model(path: &str, offset: &str, scale: &str, rotate: &str) -> String {
    format!(
        "(model \"{path}\" (offset (xyz {offset})) (scale (xyz {scale})) (rotate (xyz {rotate})))"
    )
}

fn board(parts: &str) -> tr_io_kicad::pcb_read::BoardFile {
    let text = format!(
        "(kicad_pcb (version 20221018) (generator pcbnew) (general (thickness 1.6)) (paper \"A4\")
          (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (36 \"B.SilkS\" user) (37 \"F.SilkS\" user)
            (44 \"Edge.Cuts\" user))
          (setup (pad_to_mask_clearance 0)) (net 0 \"\")
          {parts}
          (gr_rect (start 0 0) (end 100 120) (stroke (width 0.1) (type solid)) (fill none) (layer \"Edge.Cuts\")))"
    );
    tr_io_kicad::pcb_read::read_pcb_bytes("t.kicad_pcb", text.into_bytes()).unwrap()
}

struct Folder(PathBuf);
impl Folder {
    fn new(tag: &str, files: &[&str]) -> Folder {
        let d = std::env::temp_dir().join(format!("tr-kicad-models-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for f in files {
            std::fs::write(d.join(f), "x").unwrap();
        }
        Folder(d)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn no_env(_: &str) -> Option<String> {
    None
}

#[test]
fn models_stand_where_kicad_exports_them() {
    let dir = Folder::new("place", &["box.step"]);
    let path = "${KIPRJMOD}/box.step";
    let turned = [
        ("0 0 0", "0 0 0"),
        ("1 2 0.5", "0 0 0"),
        ("0 0 0", "90 0 0"),
        ("0 0 0", "0 90 0"),
        ("0 0 0", "0 0 90"),
        ("1 2 0.5", "20 35 50"),
    ];
    let mut parts = String::new();
    for i in 0..36usize {
        let (offset, rotate) = turned[i % 6];
        let side = if i < 18 { "F" } else { "B" };
        let at = [
            10.0 + 15.0 * (i % 6) as f64,
            10.0 + 15.0 * (i / 6) as f64,
            [0.0, 90.0, 30.0][i / 6 % 3],
        ];
        parts += &part(
            &format!("U{i}"),
            side,
            at,
            &model(path, offset, "1 1 1", rotate),
        );
    }
    let m = model(path, "1 2 0.5", "2 2 2", "0 0 0");
    parts += &part("S0", "F", [10.0, 105.0, 0.0], &m);
    let m = model(path, "1 2 0.5", "1 2 3", "0 0 30");
    parts += &part("S1", "F", [25.0, 105.0, 0.0], &m);

    let file = board(&parts);
    let models = footprint_models(&file);
    let got = board_with_models(
        &file.board,
        &models,
        &dir.0,
        &KicadFolders::default(),
        &no_env,
    );
    assert_eq!(got.missing, []);

    let mut boxes = BTreeMap::new();
    for body in got.board.bodies().iter() {
        let BodyModel::Step { model_id } = &body.model else {
            panic!("a model is a STEP body");
        };
        let scale = got.files[model_id].scale;
        let t = body_transform(body, THICKNESS);
        let mut b = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
        for corner in 0..8 {
            let c = [0, 1, 2].map(|k| f64::from(corner >> k & 1) * BOX[k] * scale[k]);
            let p = t.apply(v3(c[0], c[1], c[2])).arr();
            for k in 0..3 {
                b[k] = b[k].min(p[k]);
                b[k + 3] = b[k + 3].max(p[k]);
            }
        }
        let c = file.board.component(body.component.unwrap()).unwrap();
        let lift = if c.side == tr_model::Side::Top {
            LIFT
        } else {
            -LIFT
        };
        b[2] += lift;
        b[5] += lift;
        boxes.insert(c.designator.clone(), b);
    }
    assert_eq!(boxes.len(), 38);
    for line in MEASURED.lines() {
        let mut w = line.split(' ');
        let name = w.next().unwrap();
        let want: Vec<f64> = w.map(|v| v.parse().unwrap()).collect();
        let near = boxes[name]
            .iter()
            .zip(&want)
            .all(|(a, b)| (a - b).abs() < 0.002);
        assert!(near, "{name}: {:?}, measured {want:?}", boxes[name]);
    }
}

#[test]
fn a_model_follows_its_part_and_a_new_part_has_none() {
    let dir = Folder::new("move", &["box.step"]);
    let m = model("${KIPRJMOD}/box.step", "0 0 0", "1 1 1", "0 0 0");
    let file = board(&part("U1", "F", [10.0, 10.0, 0.0], &m));
    let models = footprint_models(&file);
    let mut b = tr_model::BoardBuilder::from_board(file.board.clone());
    let id = file.board.components().iter().next().unwrap().id;
    assert!(b.translate(id, tr_model::Point::mm(5.0, 0.0)));
    b.add_component(
        "U2",
        "t:U2",
        tr_model::Point::mm(1.0, 1.0),
        0.0,
        tr_model::Side::Top,
    );
    let got = board_with_models(
        &b.build(),
        &models,
        &dir.0,
        &KicadFolders::default(),
        &no_env,
    );
    let at: Vec<_> = got.board.bodies().iter().map(|b| b.position).collect();
    assert_eq!(at, [tr_model::Point::mm(15.0, -10.0)]);
    assert_eq!(got.missing, []);
}

#[test]
fn a_missing_model_names_its_part_and_the_reason() {
    let dir = Folder::new("missing", &["drawn.wrl"]);
    let one = |name: &str, path: &str, offset: &str, x: f64| {
        part(
            name,
            "F",
            [x, 10.0, 0.0],
            &model(path, offset, "1 1 1", "0 0 0"),
        )
    };
    let parts = one("U1", "${KICAD8_3DMODEL_DIR}/a.step", "0 0 0", 10.0)
        + &one("U2", "gone.step", "0 0 0", 20.0)
        + &one("U3", "drawn.wrl", "0 0 0", 30.0)
        + &one("U4", "kicad-embed://a.step", "0 0 0", 40.0)
        + &one("U5", "drawn.wrl", "0 0 1e300", 50.0);
    let file = board(&parts);
    let models = footprint_models(&file);
    let got = board_with_models(
        &file.board,
        &models,
        &dir.0,
        &KicadFolders::default(),
        &no_env,
    );
    assert_eq!(got.board.bodies().iter().count(), 0);
    let why: Vec<_> = got
        .missing
        .iter()
        .map(|m| (m.designator.as_str(), m.why.clone()))
        .collect();
    assert_eq!(
        why[..4],
        [
            ("U1", Unusable::Unset(vec!["KICAD8_3DMODEL_DIR".into()])),
            ("U2", Unusable::Missing(dir.0.join("gone.step"))),
            ("U3", Unusable::NotStep(dir.0.join("drawn.wrl"))),
            ("U4", Unusable::InBoardFile),
        ]
    );
}

#[test]
fn damaged_numbers_of_a_model_are_reported() {
    let dir = Folder::new("damaged", &["box.step"]);
    let path = "${KIPRJMOD}/box.step";
    let bad = [
        ("0 0 9e9", "1 1 1"),
        ("0 0 0", "0 1 1"),
        ("0 0 0", "1 -1 1"),
    ];
    let parts: String = (0..3)
        .map(|i| {
            let m = model(path, bad[i].0, bad[i].1, "0 0 0");
            part(
                &format!("U{i}"),
                "F",
                [10.0 + 10.0 * i as f64, 10.0, 0.0],
                &m,
            )
        })
        .collect();
    let file = board(&parts);
    let models = footprint_models(&file);
    let got = board_with_models(
        &file.board,
        &models,
        &dir.0,
        &KicadFolders::default(),
        &no_env,
    );
    assert_eq!(got.board.bodies().iter().count(), 0);
    assert_eq!(got.missing.len(), 3);
    assert!(got.missing.iter().all(|m| m.why == Unusable::BadNumbers));
}

#[test]
fn the_model_folder_of_any_version_serves_a_board_of_another() {
    let dir = Folder::new("folder", &["a.step", "b.wrl", "b.step"]);
    let at = dir.0.to_string_lossy().into_owned();
    let none = KicadFolders::default();
    let file = |folders: &KicadFolders, env: &dyn Fn(&str) -> Option<String>, path: &str| {
        find(path, Path::new("/nowhere"), folders, env)
    };
    // the environment, KiCad's own settings, the installation
    let env = |n: &str| (n == "KICAD9_3DMODEL_DIR").then(|| at.clone());
    let set = KicadFolders {
        vars: [("KICAD7_3DMODEL_DIR".to_string(), at.clone())].into(),
        models: None,
    };
    let installed = KicadFolders {
        vars: BTreeMap::new(),
        models: Some(dir.0.clone()),
    };
    let want = Ok(dir.0.join("a.step"));
    for name in ["KICAD6_3DMODEL_DIR", "KICAD8_3DMODEL_DIR", "KISYS3DMOD"] {
        let path = format!("${{{name}}}/a.step");
        assert_eq!(file(&none, &env, &path), want, "{name}, environment");
        assert_eq!(file(&set, &no_env, &path), want, "{name}, settings");
        assert_eq!(
            file(&installed, &no_env, &path),
            want,
            "{name}, installation"
        );
    }
    // another variable is not guessed
    assert_eq!(
        file(&installed, &no_env, "${MY_MODELS}/a.step"),
        Err(Unusable::Unset(vec!["MY_MODELS".into()]))
    );
    // a model for the screen has its STEP file beside it
    assert_eq!(
        file(&installed, &no_env, "${KICAD6_3DMODEL_DIR}/b.wrl"),
        Ok(dir.0.join("b.step"))
    );
    // a path without a folder: the project first, then the model folder
    assert_eq!(file(&installed, &no_env, "a.step"), want);
    let project = Folder::new("folder-project", &["a.step"]);
    assert_eq!(
        find("a.step", &project.0, &installed, &no_env),
        Ok(project.0.join("a.step"))
    );
}
