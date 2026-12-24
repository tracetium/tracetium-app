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

/// The sample's OutJob with an NC Drill output in place of the test point report, both drilling outputs enabled in the
/// folder medium: in one folder `Fab` (`same`) or in a folder per output type, the NC Drill after or before the X2 set.
fn with_nc_drill(job: &str, same: bool, drill_first: bool) -> String {
    let edit = |s: String, from: &str, to: &str| {
        assert!(s.contains(from), "{from}");
        s.replace(from, to)
    };
    let mut s = job.to_string();
    s = edit(s, "OutputEnabled4=0", "OutputEnabled4=1");
    let medium = "OutputEnabled3_OutputMedium1=3\r\n";
    let more = format!("{medium}OutputEnabled4_OutputMedium1=4\r\n");
    s = edit(s, medium, &more);
    if same {
        let folder = "OutputPathOutputerValue1=='Fab'";
        s = edit(
            s,
            "OutputPathOutputerValue1==ProjectName+'_'+OutputType",
            folder,
        );
    }
    let (x2, drill) = if drill_first { (4, 1) } else { (1, 4) };
    s = edit(s, "OutputType1=Gerber X2", "OutputType1=?");
    s = edit(s, "OutputType4=Test Points For Assembly", "OutputType4=?");
    s = edit(
        s,
        &format!("OutputType{x2}=?"),
        &format!("OutputType{x2}=Gerber X2"),
    );
    edit(
        s,
        &format!("OutputType{drill}=?"),
        &format!("OutputType{drill}=NC Drill"),
    )
}

/// Q-395: an NC Drill output writes drill files of the same names as the Gerber X2 output. In one folder the later
/// output replaces them, so both count from the board origin, in either order; in a folder of its own it stays
/// absolute.
#[test]
fn an_nc_drill_output_in_the_folder_of_a_gerber_x2_output_keeps_the_holes_on_the_copper() {
    let mm = |s: &str| (s.parse::<f64>().unwrap() * 1e6).round() as i64;
    for (same, drill_first) in [(true, false), (true, true), (false, false)] {
        let tag = format!("tr-ui-x2-nc-{same}-{drill_first}-{}", std::process::id());
        let dir = std::env::temp_dir().join(tag);
        let _ = std::fs::remove_dir_all(&dir);
        let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let job = std::fs::read_to_string(dir.join("Demo.OutJob")).unwrap();
        let job = with_nc_drill(&job, same, drill_first);
        std::fs::write(dir.join("Both.OutJob"), job).unwrap();
        let mut app = TracetiumApp::new();
        app.open_project(&prj).unwrap();
        app.open_document(DOC);
        let project = app.project.as_mut().unwrap();
        project.board_editor(DOC).unwrap().edit_with("Test", |b| {
            b.origin(Point::mm(25.4, -12.7));
        });
        let files = app.generate_outjob("Both.OutJob");
        let mut drills: Vec<_> = files
            .iter()
            .filter(|f| f.ends_with("drill_pth.drl"))
            .collect();
        drills.sort();
        drills.dedup();
        assert_eq!(drills.len(), if same { 1 } else { 2 }, "{files:?}");
        let gerber = files
            .iter()
            .find(|f| f.to_string_lossy().ends_with("_PTH_Drill.gbr"));
        let gerber = gerber.unwrap();
        let read = |f: &std::path::Path| std::fs::read_to_string(f).unwrap();
        let copper = holes(&read(gerber), |s| s.parse().unwrap());
        assert!(!copper.is_empty());
        for d in drills {
            let mut found = holes(&read(d), mm);
            if d.parent() != gerber.parent() {
                // its own folder: absolute coordinates
                found = found
                    .iter()
                    .map(|(x, y)| (x - 25_400_000, y + 12_700_000))
                    .collect();
            }
            assert_eq!(
                found, copper,
                "{d:?}, same folder {same}, drill first {drill_first}"
            );
        }
        let told = app
            .messages
            .iter()
            .any(|m| m.contains("same folder as a Gerber X2 output"));
        assert_eq!(told, same, "{:?}", app.messages);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A Gerber X2 output without a Folder Structure medium (the engine's own folder and names) counts from the board
/// origin as well.
#[test]
fn a_gerber_x2_output_without_a_folder_medium_counts_from_the_origin() {
    let dir = std::env::temp_dir().join(format!("tr-ui-x2-no-medium-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let job = std::fs::read_to_string(dir.join("Demo.OutJob")).unwrap();
    let medium = "OutputEnabled1_OutputMedium1=1";
    assert!(job.contains(medium));
    let job = job.replace(medium, "OutputEnabled1_OutputMedium1=0");
    std::fs::write(dir.join("Bare.OutJob"), job).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let set = |app: &mut TracetiumApp| {
        let files = app.generate_outjob("Bare.OutJob");
        let f = files.iter().find(|f| f.ends_with("Gerber/drill_pth.drl"));
        let drill = std::fs::read_to_string(f.unwrap_or_else(|| panic!("{files:?}"))).unwrap();
        let mm = |s: &str| (s.parse::<f64>().unwrap() * 1e6).round() as i64;
        let gerbers = files
            .iter()
            .filter(|f| f.extension().is_some_and(|e| e == "gbr"));
        let copper: Vec<String> = gerbers
            .map(|f| std::fs::read_to_string(f).unwrap())
            .collect();
        (holes(&drill, mm), copper)
    };
    let (at_zero, _) = set(&mut app);
    let project = app.project.as_mut().unwrap();
    project.board_editor(DOC).unwrap().edit_with("Test", |b| {
        b.origin(Point::mm(25.4, -12.7));
    });
    let (moved, copper) = set(&mut app);
    let want: Vec<_> = at_zero
        .iter()
        .map(|(x, y)| (x - 25_400_000, y + 12_700_000))
        .collect();
    assert!(!want.is_empty());
    assert_eq!(moved, want);
    assert!(!copper.is_empty());
    assert!(copper
        .iter()
        .all(|g| g.contains("G04 Board_Origin=10000000|-5000000*")));
    let _ = std::fs::remove_dir_all(dir);
}

/// The sample project with a job `<name>.OutJob` per text and the board origin at (25.4; −12.7) mm.
fn moved_board(dir: &std::path::Path, jobs: &[(&str, String)]) -> TracetiumApp {
    for (name, text) in jobs {
        std::fs::write(dir.join(format!("{name}.OutJob")), text).unwrap();
    }
    let mut app = TracetiumApp::new();
    app.open_project(&dir.join("Demo.PrjPcb")).unwrap();
    app.open_document(DOC);
    let project = app.project.as_mut().unwrap();
    project.board_editor(DOC).unwrap().edit_with("Test", |b| {
        b.origin(Point::mm(25.4, -12.7));
    });
    app
}

/// A Drill Drawing output in the folder of a Gerber X2 output counts from the board origin too, every Gerber file of
/// the folder says so, and nothing is left to warn about.
#[test]
fn a_drill_drawing_in_the_folder_of_a_gerber_x2_output_counts_from_the_origin() {
    for drill_first in [false, true] {
        let tag = format!("tr-ui-x2-drawing-{drill_first}-{}", std::process::id());
        let dir = std::env::temp_dir().join(tag);
        let _ = std::fs::remove_dir_all(&dir);
        tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let job = std::fs::read_to_string(dir.join("Demo.OutJob")).unwrap();
        let job = with_nc_drill(&job, true, drill_first).replace("=NC Drill", "=Drill Drawing");
        let mut app = moved_board(&dir, &[("Drawing", job)]);
        let files = app.generate_outjob("Drawing.OutJob");
        let gerbers: Vec<_> = files
            .iter()
            .filter(|f| f.extension().is_some_and(|e| e == "gbr"))
            .collect();
        assert!(
            gerbers
                .iter()
                .any(|f| f.to_string_lossy().contains("Drill Drawing")),
            "{files:?}"
        );
        for f in gerbers {
            let text = std::fs::read_to_string(f).unwrap();
            assert!(
                text.contains("G04 Board_Origin=10000000|-5000000*"),
                "{f:?}"
            );
        }
        assert!(
            !app.messages.iter().any(|m| m.contains("another origin")),
            "{:?}",
            app.messages
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Files an earlier run left in the folder with another origin are named in Messages: the NC Drill output alone after a
/// run with the Gerber X2 output, and the menu's Gerber set after a Gerber X2 output without a folder medium.
#[test]
fn old_files_with_another_origin_in_the_folder_are_named() {
    let dir = std::env::temp_dir().join(format!("tr-ui-x2-old-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let job = std::fs::read_to_string(dir.join("Demo.OutJob")).unwrap();
    let both = with_nc_drill(&job, true, false);
    let alone = both.replace("OutputEnabled1=1", "OutputEnabled1=0");
    let bare = job.replace(
        "OutputEnabled1_OutputMedium1=1",
        "OutputEnabled1_OutputMedium1=0",
    );
    let mut app = moved_board(&dir, &[("Both", both), ("Alone", alone), ("Bare", bare)]);
    let warned = |app: &TracetiumApp| -> Vec<String> {
        let all = app.messages.iter().filter(|m| m.contains("another origin"));
        all.cloned().collect()
    };
    app.generate_outjob("Both.OutJob");
    assert!(warned(&app).is_empty(), "{:?}", app.messages);
    app.generate_outjob("Alone.OutJob");
    let said = warned(&app);
    assert_eq!(said.len(), 1, "{:?}", app.messages);
    assert!(
        said[0].starts_with("[Warning]") && said[0].contains("_PTH_Drill.gbr"),
        "{said:?}"
    );
    // both again: the folder agrees again
    app.generate_outjob("Both.OutJob");
    assert!(warned(&app).is_empty(), "{:?}", app.messages);

    app.generate_outputs(DOC, tr_ui::OutputKind::Gerber);
    assert!(warned(&app).is_empty(), "{:?}", app.messages);
    app.generate_outjob("Bare.OutJob");
    assert!(warned(&app).is_empty(), "{:?}", app.messages);
    app.generate_outputs(DOC, tr_ui::OutputKind::Gerber);
    let said = warned(&app);
    assert_eq!(said.len(), 1, "{:?}", app.messages);
    assert!(said[0].contains("drill_pth.gbr"), "{said:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The menu's choices "Usual Gerber Extensions" and no "Gerber X2 Attributes" stay with the menu: an output job, also one
/// without a folder medium, writes its own names and attributes, all of it from the board origin. The menu's `.GTL`
/// files of another origin in its folder are named in Messages.
#[test]
fn the_name_and_attribute_choices_of_the_menu_do_not_reach_an_output_job() {
    let dir = std::env::temp_dir().join(format!("tr-ui-x2-usual-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let job = std::fs::read_to_string(dir.join("Demo.OutJob")).unwrap();
    let bare = job.replace(
        "OutputEnabled1_OutputMedium1=1",
        "OutputEnabled1_OutputMedium1=0",
    );
    let mut app = moved_board(&dir, &[("Bare", bare)]);
    app.fab.gerber_extensions = true;
    app.fab.gerber_plain = true;
    let menu = app.generate_outputs(DOC, tr_ui::OutputKind::Gerber);
    assert!(menu.iter().any(|f| f.ends_with("Demo.GTL")), "{menu:?}");
    let files = app.generate_outjob("Bare.OutJob");
    assert!(app.fab.gerber_extensions && app.fab.gerber_plain);
    let copper = files.iter().find(|f| f.ends_with("copper_l1.gbr"));
    let copper = std::fs::read_to_string(copper.unwrap_or_else(|| panic!("{files:?}"))).unwrap();
    assert!(copper.contains("%TF.FileFunction,Copper,L1,Top"));
    assert!(copper.contains("G04 Board_Origin=10000000|-5000000*"));
    let told = |m: &&String| m.contains("another origin");
    let said: Vec<_> = app.messages.iter().filter(told).collect();
    assert_eq!(said.len(), 1, "{:?}", app.messages);
    for old in ["Demo.GTL", "Demo.GBL", "Demo.GKO", "Demo.GD1"] {
        assert!(said[0].contains(old), "{old}: {said:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
