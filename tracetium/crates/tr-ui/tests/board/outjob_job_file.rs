//! The Gerber job file of an output job lists the files that lie beside it, under the names they have there.
use std::collections::BTreeSet;
use tr_model::{mm, Layer, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

#[test]
fn the_job_file_of_an_output_job_lists_the_files_beside_it() {
    let dir = std::env::temp_dir().join(format!("tr-ui-outjob-job-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    // the Gerber X2 output also plots Mechanical 1 to 3
    let job = dir.join("Demo.OutJob");
    let text = std::fs::read_to_string(&job).unwrap();
    let plot = [1, 2, 3]
        .map(|n| format!("{}~1", 0x0102_0000 + n))
        .join(",");
    let view = format!(
        "OutputDefault1=0\r\nConfiguration1_Name1=OutputConfigurationParameter1\r\nConfiguration1_Item1=Record=GerberX2View|PlotX2.Set={plot}\r\n"
    );
    std::fs::write(&job, text.replace("OutputDefault1=0\r\n", &view)).unwrap();

    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let project = app.project.as_mut().unwrap();
    project.board_editor(DOC).unwrap().edit_with("Test", |b| {
        // a name with characters no file name can have, and one name for two layers
        let mut stack = b.board().stackup().clone();
        for (n, name) in [(1, "Top/Bottom: 3D"), (2, "Notes"), (3, "NOTES")] {
            stack.mechanical.retain(|(k, _)| *k != n);
            stack.mechanical.push((n, name.into()));
            let at = f64::from(n);
            let (from, to) = (Point::mm(at, 1.0), Point::mm(at, 5.0));
            b.add_track(Layer::Mechanical(n), from, to, mm(0.2), None);
        }
        b.stackup(stack);
    });

    let files = app.generate_outjob("Demo.OutJob");
    let errors: Vec<_> = app
        .messages
        .iter()
        .filter(|m| m.contains("[Error]"))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let job = files
        .iter()
        .find(|f| f.extension().is_some_and(|e| e == "gbrjob"));
    let job = job.expect("a job file");
    let beside: BTreeSet<String> = std::fs::read_dir(job.parent().unwrap())
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .filter(|f| !f.ends_with(".gbrjob"))
        .collect();
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(job).unwrap()).unwrap();
    let listed: BTreeSet<String> = value["FilesAttributes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["Path"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(listed, beside);
    // copper under the output's name, and every mechanical layer has a file of its own
    let stem = "Demo_Gerber X2 Files";
    for name in [
        format!("{stem}_Copper_Signal_Top.gbr"),
        format!("{stem}_Top_Bottom__3D.gbr"),
        format!("{stem}_Notes.gbr"),
        "mech_3.gbr".into(),
    ] {
        assert!(beside.contains(&name), "{name} in {beside:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
