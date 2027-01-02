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

/// `job` ([`with_nc_drill`], the NC Drill as output `n`) with the NC Drill set to the absolute origin.
fn absolute_drill(job: &str, n: u8) -> String {
    let name = format!("OutputEnabled{n}=1\r\n");
    assert!(job.contains(&name));
    let item = "Record=DrillView|OriginPosition=Absolute";
    let config = format!(
        "Configuration{n}_Name1=OutputConfigurationParameter1\r\nConfiguration{n}_Item1={item}\r\n"
    );
    job.replace(&name, &format!("{name}{config}"))
}

/// Q-395, measured with RefEDA 26.10: an NC Drill output counts from the board origin like the Gerber X2 output, in its
/// own folder and in a shared one, in either order. Set to the absolute origin it does so in its own folder, with a
/// warning; in the folder of the Gerber X2 output, where its files replace that output's, it keeps the board origin.
#[test]
fn the_holes_of_an_nc_drill_output_lie_on_the_copper_of_a_gerber_x2_output() {
    let mm = |s: &str| (s.parse::<f64>().unwrap() * 1e6).round() as i64;
    for case in 0..8 {
        let (same, drill_first, absolute) = (case & 1 != 0, case & 2 != 0, case & 4 != 0);
        let what = format!("same folder {same}, drill first {drill_first}, absolute {absolute}");
        let dir = std::env::temp_dir().join(format!("tr-ui-x2-nc-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let job = std::fs::read_to_string(dir.join("Demo.OutJob")).unwrap();
        let mut job = with_nc_drill(&job, same, drill_first);
        if absolute {
            job = absolute_drill(&job, if drill_first { 1 } else { 4 });
        }
        let mut app = moved_board(&dir, &[("Both", job)]);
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
            if absolute && d.parent() != gerber.parent() {
                found = found
                    .iter()
                    .map(|(x, y)| (x - 25_400_000, y + 12_700_000))
                    .collect();
            }
            assert_eq!(found, copper, "{d:?}, {what}");
        }
        let told = |t: &str| {
            app.messages
                .iter()
                .any(|m| m.starts_with("[Warning]") && m.contains(t))
        };
        assert_eq!(
            told("do not lie on each other"),
            absolute && !same,
            "{what}: {:?}",
            app.messages
        );
        assert_eq!(
            told("set to the absolute origin"),
            absolute && same,
            "{what}: {:?}",
            app.messages
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// An ODB++ output counts from the board origin: next to an output set to the absolute origin that is said.
#[test]
fn an_odb_output_beside_an_absolute_one_is_said() {
    for absolute in [false, true] {
        let dir = std::env::temp_dir().join(format!("tr-ui-odb-{absolute}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let job = std::fs::read_to_string(dir.join("Demo.OutJob")).unwrap();
        let mut job = with_nc_drill(&job, false, false);
        if absolute {
            job = absolute_drill(&job, 4);
        }
        let job = job.replace("OutputType1=Gerber X2", "OutputType1=ODB");
        let job = job.replace("OutputName1=Gerber X2 Files", "OutputName1=ODB++ Files");
        let mut app = moved_board(&dir, &[("Both", job)]);
        app.generate_outjob("Both.OutJob");
        let said = app.messages.iter().any(|m| {
            m.starts_with("[Warning]")
                && m.contains("do not lie on each other")
                && m.contains("ODB")
        });
        assert_eq!(said, absolute, "{:?}", app.messages);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The outputs of the menus lie on each other on a board with its own origin: a hole of the Excellon file, of the test
/// point report and of the drill drawing, all minus the origin.
#[test]
fn the_outputs_of_the_menus_count_from_the_origin() {
    let dir = std::env::temp_dir().join(format!("tr-ui-origin-menu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = moved_board(&dir, &[]);
    let project = app.project.as_mut().unwrap();
    project.board_editor(DOC).unwrap().edit_with("Test", |b| {
        b.add_via(
            Point::mm(20.0, 9.0),
            tr_model::mm(0.6),
            tr_model::mm(0.3),
            None,
        );
    });
    let mut text = |kind, end: &str| {
        let files = app.generate_outputs(DOC, kind);
        let f = files.iter().find(|f| f.to_string_lossy().ends_with(end));
        std::fs::read_to_string(f.unwrap_or_else(|| panic!("{end} in {files:?}"))).unwrap()
    };
    // (20; 9) − (25.4; −12.7) mm
    assert!(text(tr_ui::OutputKind::Gerber, "drill_pth.drl").contains("X-5.400000Y21.700000\n"));
    assert!(text(tr_ui::OutputKind::TestPoint, ".ipc").contains("X-005400Y+021700"));
    let drawing = text(tr_ui::OutputKind::DrillDrawing, "Drill Guide.gbr");
    assert!(drawing.contains("G04 Board_Origin=10000000|-5000000*"));
    let _ = std::fs::remove_dir_all(dir);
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

/// Files an earlier run left in the folder with another origin are named in Messages: after the NC Drill output alone,
/// now set to the absolute origin, and after the origin was moved.
#[test]
fn old_files_with_another_origin_in_the_folder_are_named() {
    let dir = std::env::temp_dir().join(format!("tr-ui-x2-old-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let job = std::fs::read_to_string(dir.join("Demo.OutJob")).unwrap();
    let both = with_nc_drill(&job, true, false);
    let alone = both.replace("OutputEnabled1=1", "OutputEnabled1=0");
    let absolute = absolute_drill(&alone, 4);
    let jobs = [("Both", both), ("Alone", alone), ("Absolute", absolute)];
    let mut app = moved_board(&dir, &jobs);
    let run = |app: &mut TracetiumApp, job: &str| -> Vec<String> {
        app.generate_outjob(job);
        let all = app.messages.iter().filter(|m| m.contains("another origin"));
        all.cloned().collect()
    };
    let none: Vec<String> = Vec::new();
    assert_eq!(run(&mut app, "Both.OutJob"), none);
    assert_eq!(run(&mut app, "Alone.OutJob"), none);
    let said = run(&mut app, "Absolute.OutJob");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("[Warning]") && said[0].contains("_PTH_Drill.gbr"),
        "{said:?}"
    );
    // both again: the folder agrees again
    assert_eq!(run(&mut app, "Both.OutJob"), none);
    let project = app.project.as_mut().unwrap();
    project.board_editor(DOC).unwrap().edit_with("Test", |b| {
        b.origin(Point::mm(1.0, 1.0));
    });
    let said = run(&mut app, "Alone.OutJob");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("_PTH_Drill.gbr"), "{said:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The menu's choices "Usual Gerber Extensions" and no "Gerber X2 Attributes" stay with the menu: an output job, also one
/// without a folder medium, writes its own names and attributes, all of it from the board origin. The menu's `.GTL`
/// files from before the origin moved are named in Messages.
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
    let origin = |app: &mut TracetiumApp, at: Point| {
        let project = app.project.as_mut().unwrap();
        project.board_editor(DOC).unwrap().edit_with("Test", |b| {
            b.origin(at);
        });
    };
    origin(&mut app, Point::mm(1.0, 2.0));
    let menu = app.generate_outputs(DOC, tr_ui::OutputKind::Gerber);
    origin(&mut app, Point::mm(25.4, -12.7));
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

#[test]
fn an_output_job_warns_about_other_gerber_names_even_at_the_same_origin() {
    let dir = std::env::temp_dir().join(format!("tr-ui-x2-same-origin-{}", std::process::id()));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let job = std::fs::read_to_string(dir.join("Demo.OutJob")).unwrap();
    let bare = job.replace(
        "OutputEnabled1_OutputMedium1=1",
        "OutputEnabled1_OutputMedium1=0",
    );
    let mut app = moved_board(&dir, &[("Bare", bare)]);
    app.project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .edit_with("Test", |b| {
            b.origin(Point::ORIGIN);
        });
    app.fab.gerber_extensions = true;
    let menu = app.generate_outputs(DOC, tr_ui::OutputKind::Gerber);
    let old = menu.iter().find(|f| f.ends_with("Demo.GTL")).unwrap();
    let before = std::fs::read(old).unwrap();
    let files = app.generate_outjob("Bare.OutJob");
    assert!(files.iter().any(|f| f.ends_with("copper_l1.gbr")));
    assert_eq!(std::fs::read(old).unwrap(), before, "the older file stays");
    assert!(!app.messages.iter().any(|m| m.contains("another origin")));
    assert!(
        app.messages.iter().any(|m| m.starts_with("[Warning]")
            && m.contains("Gerber files with the other file names are still there")
            && m.contains("Demo.G")),
        "{:?}",
        app.messages
    );
}

/// DFM Check over the folder of the menu's Gerber files marks the same places of the board whatever its origin is, also
/// when the origin moved after the files were written; the rows of Messages count from the origin of the files. Files
/// with different origins are said.
#[test]
fn the_findings_in_the_files_lie_on_the_board() {
    let mut seen = Vec::new();
    for origin in [Point::ORIGIN, Point::mm(25.4, -12.7)] {
        let dir = std::env::temp_dir().join(format!("tr-ui-origin-dfm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let mut app = moved_board(&dir, &[]);
        let set = |app: &mut TracetiumApp, p: Point| {
            let project = app.project.as_mut().unwrap();
            project.board_editor(DOC).unwrap().edit_with("Test", |b| {
                b.origin(p);
            });
        };
        let project = app.project.as_mut().unwrap();
        project.board_editor(DOC).unwrap().edit_with("Test", |b| {
            b.add_via(
                Point::mm(20.0, 9.0),
                tr_model::mm(0.12),
                tr_model::mm(0.1),
                None,
            );
        });
        set(&mut app, origin);
        app.generate_outputs(DOC, tr_ui::OutputKind::Gerber);
        set(&mut app, Point::mm(1.0, 2.0));
        let folder = app.dfm_default_folder().unwrap();
        let id = app.dfm_profiles().0[0].id.clone();
        app.dfm_start_files(DOC, &folder, &id).unwrap();
        assert!(app.dfm_wait());
        let result = &app.project.as_ref().unwrap().dfm[DOC].result;
        let places: Vec<_> = result
            .findings
            .iter()
            .map(|f| (f.violation.at, f.violation.bbox))
            .collect();
        assert!(places
            .iter()
            .any(|(at, _)| (*at - Point::mm(20.0, 9.0)).x.abs() < 1000));
        let x = 20.0 - tr_model::units::to_mm(origin.x);
        let row = format!(" at ({x:.3}, ");
        assert!(
            app.messages.iter().any(|m| m.contains(&row)),
            "{row}: {:?}",
            app.messages
        );
        assert!(!app.messages.iter().any(|m| m.contains("different origins")));
        seen.push(places);

        let old =
            "%TF.GenerationSoftware,Tracetium,x*%\n%FSLAX46Y46*%\nG04 Board_Origin=5|5*\nM02*\n";
        std::fs::write(std::path::Path::new(&folder).join("old.gbr"), old).unwrap();
        app.dfm_start_files(DOC, &folder, &id).unwrap();
        assert!(app.dfm_wait());
        assert!(
            app.messages.iter().any(|m| m.contains("different origins")),
            "{:?}",
            app.messages
        );
        let _ = std::fs::remove_dir_all(dir);
    }
    assert_eq!(seen[0], seen[1]);
}
