//! The STEP export of a `.PcbDoc`: Messages names every 3D model that is not in the written file.
use std::io::Write;
use std::path::Path;
use tr_ui::TracetiumApp;

const GOOD: &str = "{0A1B2C3D-0000-4000-8000-000000000001}";
/// Listed in the board file without data.
const NO_DATA: &str = "{0A1B2C3D-0000-4000-8000-000000000002}";
/// Its data is no STEP file.
const DAMAGED: &str = "{0A1B2C3D-0000-4000-8000-000000000003}";
/// Named by a body and not listed.
const UNLISTED: &str = "{0A1B2C3D-0000-4000-8000-000000000004}";
/// A body that belongs to the board.
const NO_PART: u16 = 0xffff;

fn with_length(b: &[u8]) -> Vec<u8> {
    let mut out = (b.len() as u32).to_le_bytes().to_vec();
    out.extend(b);
    out
}

/// The record of a STEP body without an outline.
fn body(component: u16, model: &str) -> Vec<u8> {
    let mut r = vec![57u8, 0x0c, 0, 0xff, 0xff, 0xff, 0xff];
    r.extend(component.to_le_bytes());
    r.extend([0xff; 9]);
    let props = format!(
        "|V7_LAYER=MECHANICAL13|MODEL.MODELTYPE=1|MODELID={model}|MODEL.2D.X=600mil|MODEL.2D.Y=600mil|MODEL.3D.ROTX=0\
         |MODEL.3D.ROTY=0|MODEL.3D.ROTZ=0|MODEL.3D.DZ=0mil|STANDOFFHEIGHT=0mil|OVERALLHEIGHT=20mil\0"
    );
    r.extend(with_length(props.as_bytes()));
    r.extend(0u32.to_le_bytes());
    let mut out = vec![12u8];
    out.extend(with_length(&r));
    out
}

/// The sample board with `bodies` (index of the part, model).
fn write_board(path: &Path, bodies: &[(u16, &str)]) {
    tr_io_refeda::sample::write_sample_pcbdoc(path).unwrap();
    let mut c = cfb::open_rw(path).unwrap();
    let model = |id: &str, name: &str| {
        with_length(format!("|ID={id}|NAME={name}|EMBED=TRUE|DZ=0mil\0").as_bytes())
    };
    let models = [
        model(GOOD, "good.step"),
        model(DAMAGED, "damaged.step"),
        model(NO_DATA, "empty.step"),
    ];
    let bodies: Vec<u8> = bodies.iter().flat_map(|(c, m)| body(*c, m)).collect();
    c.create_storage("/ComponentBodies6").unwrap();
    c.create_storage("/Models").unwrap();
    let mut write = |stream: &str, data: &[u8]| {
        c.create_stream(stream).unwrap().write_all(data).unwrap();
    };
    write("/ComponentBodies6/Data", &bodies);
    write("/Models/Data", &models.concat());
    let step = tr_3d::synth::box_part(4.0, 2.0, 3.0).to_step();
    write("/Models/0", step.as_bytes());
    write("/Models/1", b"this is no STEP file");
    c.flush().unwrap();
}

/// What the export of a board with `bodies` says about models.
fn said(tag: &str, bodies: &[(u16, &str)]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("tr-ui-step-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_board(&dir.join("B.PcbDoc"), bodies);
    let project = dir.join("B.PrjPcb");
    std::fs::write(
        &project,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=B.PcbDoc\r\n",
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&project).unwrap();
    app.open_document("B.PcbDoc");
    let written = app.generate_outputs("B.PcbDoc", tr_ui::OutputKind::Step);
    assert_eq!(written.len(), 1, "{:?}", app.messages);
    let _ = std::fs::remove_dir_all(&dir);
    app.messages
        .iter()
        .filter(|m| m.contains("3D model of ") || m.contains("not provided"))
        .cloned()
        .collect()
}

#[test]
fn a_part_that_loses_one_of_its_models_is_named() {
    assert_eq!(
        said("part", &[(0, GOOD), (0, NO_DATA)]),
        ["[Warning] B: 3D model of R1 has no data in the board file: empty.step"]
    );
}

#[test]
fn a_body_of_the_board_without_its_model_is_named() {
    assert_eq!(
        said("board", &[(0, GOOD), (NO_PART, NO_DATA)]),
        ["[Warning] B: 3D model of the board itself has no data in the board file: empty.step"]
    );
    let line = said("unlisted", &[(0, GOOD), (NO_PART, UNLISTED)]);
    assert_eq!(
        line,
        [format!(
            "[Warning] B: 3D model of the board itself has no data in the board file: {UNLISTED}"
        )]
    );
}

#[test]
fn a_damaged_model_of_the_board_is_named() {
    let line = said("damaged", &[(0, GOOD), (NO_PART, DAMAGED)]);
    assert_eq!(line.len(), 1, "{line:?}");
    assert!(
        line[0].starts_with("[Warning] B: 3D model of the board itself could not be read: "),
        "{line:?}"
    );
}

#[test]
fn a_board_with_all_its_models_says_nothing_about_them() {
    assert_eq!(said("good", &[(0, GOOD), (NO_PART, GOOD)]), [""; 0]);
}
