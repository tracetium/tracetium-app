//! Q-383: `=CurrentDate`, `=DocumentFullPathAndName`, `=ProjectName`, … show their value in the window, in the Smart PDF
//! and to Find Text. The project has two sheets of one name in two folders: each shows its own path. No file changes.
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_ui::find_text::{Query, Scope};
use tr_ui::replace_text::{Job, Which};
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;

const SHEETS: [&str; 2] = ["a\\Power.SchDoc", "b\\Power.SchDoc"];

fn text(y: i32, text: &str) -> String {
    format!("|RECORD=4|Location.X=100|Location.Y={y}|Text={text}|Color=8388608|FontID=1")
}

/// The sample project with only the two sheets in it; the stored parameters are `*`, as on a new sheet.
fn project(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-systexts-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    for folder in ["a", "b"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        let mut records: Vec<String> = ["CurrentDate", "ProjectName", "SheetNumber"]
            .iter()
            .map(|n| {
                format!("|RECORD=41|Location.X=0|Location.Y=0|Text=*|Name={n}|IsHidden=T|FontID=1")
            })
            .collect();
        records.push(text(700, "=CurrentDate"));
        records.push(text(660, "=CurrentTime"));
        records.push(text(620, "=ModifiedDate"));
        records.push(text(580, "=DocumentFullPathAndName"));
        records.push(text(540, "=ProjectName+' '+VariantName"));
        records.push(text(500, "=Application_BuildNumber"));
        records.push(text(460, "='Sheet '+SheetNumber"));
        let records: Vec<&str> = records.iter().map(String::as_str).collect();
        let file = dir.join(folder).join("Power.SchDoc");
        tr_io_refeda::sample::write_schdoc_records(&file, &records).unwrap();
    }
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=a\\Power.SchDoc\r\n\
         [Document2]\r\nDocumentPath=b\\Power.SchDoc\r\n",
    )
    .unwrap();
    prj
}

fn window(prj: &Path, open: &str) -> H {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(open);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

/// The texts of the last frame.
fn drawn(h: &H) -> Vec<String> {
    fn of(s: &egui::Shape, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => out.push(t.galley.job.text.clone()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| of(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    h.output()
        .shapes
        .iter()
        .for_each(|s| of(&s.shape, &mut out));
    out
}

fn is_date(s: &str) -> bool {
    let len: Vec<usize> = s.split('.').map(str::len).collect();
    len == [2, 2, 4] && s.chars().all(|c| c == '.' || c.is_ascii_digit())
}

fn is_time(s: &str) -> bool {
    let p: Vec<&str> = s.split(':').collect();
    p.len() == 3
        && p[0].parse::<u8>().is_ok_and(|h| h.to_string() == p[0])
        && p[1..].iter().all(|x| x.len() == 2)
}

/// The full path of the sheet in `folder`.
fn path(prj: &Path, folder: &str) -> String {
    let file = prj.parent().unwrap().join(folder).join("Power.SchDoc");
    file.display().to_string()
}

#[test]
fn the_window_shows_the_values_of_the_sheet_in_front() {
    let prj = project("window");
    let before = SHEETS.map(|d| std::fs::read(path(&prj, &d[..1])).unwrap());
    let mut h = window(&prj, SHEETS[0]);
    let count = |h: &H, t: &str| drawn(h).iter().filter(|x| *x == t).count();
    assert_eq!(count(&h, &path(&prj, "a")), 1);
    assert_eq!(count(&h, &path(&prj, "b")), 0);
    assert_eq!(count(&h, "Demo.PrjPcb [No Variations]"), 1);
    assert_eq!(count(&h, "Sheet *"), 1, "the sheet numbering fills it");
    let all = drawn(&h);
    assert_eq!(all.iter().filter(|t| is_date(t)).count(), 2, "{all:?}");
    assert_eq!(all.iter().filter(|t| is_time(t)).count(), 1, "{all:?}");
    assert!(all.iter().any(|t| t == env!("CARGO_PKG_VERSION")));
    // the variant chosen in the Projects panel, and the other sheet
    h.state_mut().variant = Some("Lite".into());
    h.state_mut().open_document(SHEETS[1]);
    h.run();
    h.run();
    assert_eq!(count(&h, &path(&prj, "a")), 0);
    assert_eq!(count(&h, &path(&prj, "b")), 1);
    assert_eq!(count(&h, "Demo.PrjPcb Lite"), 1);
    // nothing of it is an edit
    let p = h.state().project.as_ref().unwrap();
    assert!(SHEETS.iter().all(|d| !p.is_dirty(d)));
    assert!(h.state_mut().save_all_documents().is_empty());
    let after = SHEETS.map(|d| std::fs::read(path(&prj, &d[..1])).unwrap());
    assert!(before == after, "the sheet files stay byte for byte");
}

#[test]
fn the_smart_pdf_shows_each_sheets_own_path() {
    let prj = project("pdf");
    let mut h = window(&prj, SHEETS[0]);
    let pdf = h.state_mut().smart_pdf_now().expect("written");
    let pdf = String::from_utf8_lossy(&std::fs::read(pdf).unwrap()).into_owned();
    let texts = tr_out::pdf::written_texts(&pdf);
    let count = |t: &str| texts.iter().filter(|x| *x == t).count();
    assert_eq!(count(&path(&prj, "a")), 1, "{texts:?}");
    assert_eq!(count(&path(&prj, "b")), 1);
    assert_eq!(count("Demo.PrjPcb [No Variations]"), 2);
    assert_eq!(texts.iter().filter(|t| is_date(t)).count(), 4);
    assert_eq!(count("*"), 0);
}

/// Find Text searches what the sheet shows; Replace Text leaves a computed text alone.
#[test]
fn find_text_finds_the_value_and_replace_text_keeps_it() {
    let prj = project("find");
    let mut h = window(&prj, SHEETS[0]);
    let query = Query {
        text: path(&prj, "b"),
        scope: Scope::Project,
        ..Default::default()
    };
    h.state_mut().find_text.query = query.clone();
    assert_eq!(h.state_mut().find_text_run(), 1);
    h.state_mut().replace_text.job = Job {
        query,
        with: "x".into(),
        which: Which::All,
        ..Default::default()
    };
    h.state_mut().replace_text.prompt = false;
    h.state_mut().replace_text_run();
    let p = h.state().project.as_ref().unwrap();
    assert!(SHEETS.iter().all(|d| !p.is_dirty(d)));
}
