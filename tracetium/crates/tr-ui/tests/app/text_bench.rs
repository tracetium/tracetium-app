//! QUEUE Q-212 (Q-177 check 4): the headless text-render timing picks the most text-heavy sheet, measures every frame
//! and writes a report that names the sheet only by its alias. Synthetic sample.
use tr_ui::textbench;

#[test]
fn text_bench_measures_the_most_text_heavy_sample_sheet_and_hides_its_name() {
    let dir = std::env::temp_dir().join(format!("tr-ui-textbench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let r = textbench::run(&prj, 12).unwrap();
    assert!(r.ok(), "{:?}", r.lines());
    assert_eq!(r.ms.len(), 12);
    assert!(r.sheets >= 2, "every sample sheet ranked");
    assert_eq!(r.alias, format!("sheet 1 of {}", r.sheets));
    assert!(r.count.texts > 0 && r.drawn_texts > 0);
    assert!(r.p50() <= r.p95() && r.p95() <= r.max());
    // the winner has at least as many texts as every other sheet
    let mut app = tr_ui::TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let ranked = textbench::rank_sheets(&mut app);
    assert_eq!(ranked[0].0, r.doc);
    assert!(ranked.iter().all(|(_, c)| c.texts <= r.count.texts));
    // the JSON report: no file name, no path
    let j = r.to_json();
    let v: serde_json::Value = serde_json::from_str(&j).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["frames"], 12);
    assert!(v["ms_p95"].as_f64().unwrap() > 0.0);
    assert!(!j.contains(&r.doc) && !j.contains(".SchDoc") && !j.contains(dir.to_str().unwrap()));
}

#[test]
fn rotated_texts_are_counted() {
    use tr_model::sch::{SchId, SchKind, SchObject};
    let dir = std::env::temp_dir().join(format!("tr-ui-textbench-rot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut s = tr_io_refeda::schdoc::read_schdoc(&dir.join("Child.SchDoc")).unwrap();
    s.objects.clear();
    for (i, (k, o)) in [
        (SchKind::NetLabel, 0u8),
        (SchKind::NetLabel, 1),
        (SchKind::Port, 3),
        (SchKind::Wire, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let mut x = SchObject::new(SchId(i as u32 + 1), k);
        x.text = "N".into();
        x.orientation = o;
        s.objects.push(x);
    }
    let c = textbench::count_texts(&s);
    assert_eq!((c.texts, c.rotated, c.objects), (3, 2, 4));
}
