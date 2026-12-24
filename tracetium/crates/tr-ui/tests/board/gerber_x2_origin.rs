//! A Gerber X2 output of an output job counts from the relative origin of the board: copper and holes of one set agree.
use tr_model::Point;
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

/// The centres of the holes, in nm: the flashes of a Gerber drill file / the hits of an Excellon file.
fn holes(text: &str, number: impl Fn(&str) -> i64) -> Vec<(i64, i64)> {
    let mut v: Vec<(i64, i64)> = text
        .lines()
        .filter_map(|l| {
            let xy = l.strip_suffix("D03*").unwrap_or(l).strip_prefix('X')?;
            let (x, y) = xy.split_once('Y')?;
            Some((number(x), number(y)))
        })
        .collect();
    v.sort_unstable();
    v
}

#[test]
fn both_drill_formats_of_a_gerber_x2_set_count_from_the_origin() {
    let dir = std::env::temp_dir().join(format!("tr-ui-x2-drill-origin-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let set = |app: &mut TracetiumApp| {
        let files = app.generate_outjob("Demo.OutJob");
        let read = |end: &str| {
            let f = files.iter().find(|f| f.to_string_lossy().ends_with(end));
            std::fs::read_to_string(f.unwrap_or_else(|| panic!("{end} in {files:?}"))).unwrap()
        };
        let gerber = holes(&read("_PTH_Drill.gbr"), |s| s.parse().unwrap());
        let mm = |s: &str| (s.parse::<f64>().unwrap() * 1e6).round() as i64;
        (gerber, holes(&read("drill_pth.drl"), mm))
    };
    let (gerber, excellon) = set(&mut app);
    assert!(!gerber.is_empty());
    assert_eq!(gerber, excellon);
    let project = app.project.as_mut().unwrap();
    project.board_editor(DOC).unwrap().edit_with("Test", |b| {
        b.origin(Point::mm(25.4, -12.7));
    });
    let (moved_gerber, moved_excellon) = set(&mut app);
    let moved = gerber.iter().map(|(x, y)| (x - 25_400_000, y + 12_700_000));
    let want: Vec<_> = moved.collect();
    assert_eq!(moved_gerber, want);
    assert_eq!(moved_excellon, want);
    let _ = std::fs::remove_dir_all(dir);
}
