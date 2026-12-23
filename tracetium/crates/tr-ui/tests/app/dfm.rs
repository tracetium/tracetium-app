//! QUEUE Q-118: Tools › DFM Check… – the window (maker profile, its limits), the check on its worker thread, the
//! kept result with Messages rows that jump and markers on the board, Cancel / Esc, Tools › Reset DFM Markers, a
//! broken user profile and the remembered profile. Synthetic sample project (its Violations board).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::{dfm, messages, TracetiumApp};

const DOC: &str = "Violations.PcbDoc";

fn harness(tag: &str, config: Option<&std::path::Path>) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-dfm-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let prj = dir.join("Violations").join("Violations.PrjPcb");
    let mut app = TracetiumApp::new();
    app.config_dir = config.map(|c| c.to_path_buf());
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

fn open_window(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("DFM Check…").click();
    // the window grows to its full height over a few frames (its limit list is a scroll area)
    h.run_steps(8);
    assert!(h.state().dfm_dialog.is_some());
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards.get(DOC).unwrap().as_ref().unwrap().board().clone()
}

/// The window names the board and the profile's limits; Run lists the engine's findings in Messages, each row
/// with its place, and draws their markers; a row jumps to its finding; Reset forgets the result.
#[test]
fn run_lists_the_findings_marks_them_and_a_row_jumps() {
    let mut h = harness("a", None);
    let before = board(&h);
    open_window(&mut h);
    assert!(h.query_by_label("DFM Check – Violations.PcbDoc").is_some());
    assert!(h.query_by_label("Board: Violations.PcbDoc").is_some());
    // a 2-layer board opens with the first 2-layer profile; every value was read on the maker's page (Q-214, N-068)
    let w = h.state().dfm_dialog.as_ref().unwrap();
    assert_eq!(w.profiles.len(), 8);
    assert_eq!(w.profiles[w.chosen].id, "jlcpcb-2l");
    assert!(h
        .query_by_label(
            "Not verified: compare the limits below with the maker's capability page before you order."
        )
        .is_none());
    assert!(h
        .query_by_label(
            "For 1 / 2-layer boards · limits checked against the maker's public page on 2026-11-20"
        )
        .is_some());
    // N-068: the profiles are the makers' standard processes; a special board gets its own profile
    assert!(h.query_by_label(tr_ui::dfm::SPECIAL_BOARD_NOTE).is_some());
    assert!(h.query_by_label("Track width").is_some());
    // Q-161: track width, copper clearance and mask bridge as the maker's page states them; Q-214: the annular
    // ring band of the page; no value is marked
    assert_eq!(h.query_all_by_label("0.100 mm").count(), 3);
    // Q-244: the annular ring row shows both the PTH and the via minimum; Q-261: and both recommended values
    assert!(
        h.query_by_label("0.180 mm (pad) / 0.050 mm (via)")
            .is_some()
            && h.query_by_label("0.250 mm (pad) / 0.075 mm (via)")
                .is_some()
    );
    assert!(h.query_by_label("0.250 mm (pad)").is_none());
    assert_eq!(h.query_all_by_label("0.127 mm (not verified)").count(), 0);
    assert_eq!(h.query_all_by_label("0.130 mm (not verified)").count(), 0);
    assert!(h.query_by_label("Silkscreen text height").is_some());
    // Q-160 (D-077): the maker's real name and a link to its capability page; no upload
    assert!(h
        .query_by_label(
            "Capability page of JLCPCB: https://jlcpcb.com/capabilities/pcb-capabilities"
        )
        .is_some());
    for word in ["Upload", "Send", "Order"] {
        assert!(h.query_by_label(word).is_none());
    }
    // the pointer comes from the menu: move it onto the button first (a frame), then click
    h.get_by_label("Run DFM Check").hover();
    h.run();
    h.get_by_label("Run DFM Check").click();
    h.run_steps(2);
    assert!(h.state().dfm_dialog.is_none(), "Run closes the window");
    assert!(h.state_mut().dfm_wait());
    h.run();
    h.run();
    assert!(h.state().dfm_run.is_none());
    // the result = what the engine returns for this board and profile
    let profile = tr_check::dfm::bundled_profiles().remove(0);
    let want = tr_check::dfm::run(
        &before,
        &profile,
        &std::sync::atomic::AtomicBool::new(false),
        &mut |_| {},
    );
    assert!(want.errors() > 0, "the violations board has DFM errors");
    let p = h.state().project.as_ref().unwrap();
    let last = &p.dfm[DOC];
    assert_eq!(last.result, want);
    assert_eq!(last.profile.id, "jlcpcb-2l");
    let m = h.state().messages.clone();
    assert!(
        m[0].starts_with(&format!(
            "DFM Check Violations.PcbDoc: {} errors, {} warning",
            want.errors(),
            want.warnings()
        )) && m[0].contains(" – JLCPCB – standard 2-layer ("),
        "{}",
        m[0]
    );
    assert!(m[1].starts_with("[Info] checked: Track width "), "{}", m[1]);
    assert!(m
        .iter()
        .any(|l| l.starts_with("[Info] board: 2 copper layer(s), ")));
    // every limit is verified: no trust warning; the checks no page states are named as not checked (D-106)
    assert!(!m.iter().any(|l| l.contains("not verified")), "{m:?}");
    assert!(m.contains(
        &"[Info] not checked – no limit in the profile: Hole aspect ratio, Copper sliver, Acid trap".to_string()
    ));
    let rows: Vec<usize> = (0..m.len())
        .filter(|i| h.state().message_target(*i).is_some())
        .collect();
    assert_eq!(rows.len(), want.findings.len());
    for (i, f) in rows.iter().zip(&want.findings) {
        let tag = match f.violation.severity {
            tr_check::Severity::Error => "[Error] ",
            tr_check::Severity::Warning => "[Warning] ",
        };
        assert!(
            m[*i].starts_with(&format!("{tag}{} at (", f.violation.message)),
            "{}",
            m[*i]
        );
    }
    // the Messages panel reads the rows: source DFM, the board as document, a location
    let r = messages::rows(&m);
    assert_eq!(r[0].source, "DFM");
    let first = &r[rows[0]];
    assert_eq!(
        (first.source.as_str(), first.document.as_str()),
        ("DFM", "Violations.PcbDoc")
    );
    assert!(first.location.is_some() && first.code.starts_with("DFM-"));
    // markers: every finding place whose layer is shown, errors and warnings apart
    let pts = dfm::marker_points(last, &|_| true);
    let (e, w) = dfm::painted(&h.ctx, DOC);
    assert!(e > 0 && e + w <= pts.len(), "{e} {w} {}", pts.len());
    let errors_marked = pts
        .iter()
        .filter(|p| p.1 == tr_check::Severity::Error)
        .count();
    assert!(errors_marked >= e);
    // a hidden layer hides its markers; a finding without a layer (a hole) stays
    let hidden = dfm::marker_points(last, &|_| false);
    assert!(hidden.len() < pts.len());
    assert!(want
        .findings
        .iter()
        .any(|f| f.violation.layer.is_none() && hidden.iter().any(|p| p.0 == f.violation.at)));
    assert_eq!(board(&h), before, "the check changes nothing on the board");
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC));
    let t = h.state().toast.as_ref().expect("toast");
    assert!(t.text.starts_with("DFM finished · "), "{}", t.text);

    // jump: the row's place comes to the centre of the view
    assert!(messages::focus(&h.ctx).is_none());
    assert!(h.state_mut().message_jump(rows[0]));
    h.run_steps(4);
    let f = messages::focus(&h.ctx).expect("jump focus");
    assert_eq!(f.doc, DOC);
    assert_eq!(f.at, want.findings[0].violation.at);

    // Tools › Reset DFM Markers
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Reset DFM Markers").click();
    h.run_steps(3);
    assert!(h.state().project.as_ref().unwrap().dfm.is_empty());
    assert!(h.state().messages.is_empty());
    assert_eq!(dfm::painted(&h.ctx, DOC), (0, 0));
    assert!(!h.state_mut().reset_dfm_markers(DOC));
}

/// Acceptance 5: a dropped run shows nothing – Cancel and Esc take the run away before its result is looked at,
/// the previous result stays and the board is unchanged. The window itself closes by Esc and Close without a run.
#[test]
fn timing_cancel_and_esc_drop_the_run_and_the_window_closes_without_one() {
    let mut h = harness("b", None);
    let before = board(&h);
    h.state_mut().dfm_start(DOC, "pcbway-2l").unwrap();
    assert!(h.state_mut().dfm_wait());
    h.run();
    let kept = h.state().project.as_ref().unwrap().dfm[DOC].result.clone();
    assert_eq!(
        h.state().project.as_ref().unwrap().dfm[DOC].profile.id,
        "pcbway-2l"
    );

    h.state_mut().dfm_start(DOC, "jlcpcb-2l").unwrap();
    assert!(h.state().dfm_run.is_some());
    let t = std::time::Instant::now();
    assert!(h.state_mut().dfm_cancel());
    // 200 ms × `TR_PERF_SLACK` (Q-304): asserted in debug builds too, so it is a timing test
    let limit = tr_3d::perf::budget_ms(200.0);
    assert!(
        (t.elapsed().as_secs_f64() * 1000.0) < limit,
        "the run is dropped at once (limit {limit:.0} ms)"
    );
    assert!(h.state().dfm_run.is_none());
    assert_eq!(
        h.state().messages,
        ["DFM Check Violations.PcbDoc: cancelled – no result (the previous result, if any, is unchanged)"]
    );
    assert!(!h.state_mut().dfm_wait(), "nothing left to wait for");
    h.run();
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(p.dfm[DOC].result, kept);
    assert_eq!(p.dfm[DOC].profile.id, "pcbway-2l");
    // Esc at the start of a frame cancels before the result is taken
    h.state_mut().dfm_start(DOC, "jlcpcb-2l").unwrap();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().dfm_run.is_none());
    assert!(h.state().messages[0].contains("cancelled"));
    assert_eq!(board(&h), before);

    // the window: Esc and Close close it, nothing runs; the menu entry of the reset is greyed without a result
    open_window(&mut h);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().dfm_dialog.is_none() && h.state().dfm_run.is_none());
    open_window(&mut h);
    h.get_by_label("Close").click();
    h.run_steps(3);
    assert!(h.state().dfm_dialog.is_none() && h.state().dfm_run.is_none());
    // Enter in the window = Run DFM Check. The run is on a worker thread: on a fast machine its result is already
    // taken within the two frames (desktop run 44150948027 failed here on `dfm_wait()` = false), so the proof is the
    // result itself – after waiting, the "cancelled" line of the Esc above is replaced by the run's own messages.
    assert!(h.state().messages[0].contains("cancelled"));
    open_window(&mut h);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert!(h.state().dfm_dialog.is_none());
    h.state_mut().dfm_wait();
    assert!(h.state().dfm_run.is_none());
    assert!(
        !h.state()
            .messages
            .first()
            .is_some_and(|m| m.contains("cancelled")),
        "Enter started no DFM run: {:?}",
        h.state().messages
    );
    // an id that does not exist is said, nothing runs
    let e = h.state_mut().dfm_start(DOC, "nobody").unwrap_err();
    assert_eq!(e, "DFM Check: there is no profile \"nobody\"");
    assert!(h.state().dfm_run.is_none());
}

/// Acceptance 7: a user profile file that does not parse is named with its path and reason and cannot be run; a
/// good one is offered as "(user)"; the bundled ones still work. The profile of the last run is remembered across
/// a restart (dfm.json in the config folder).
#[test]
fn user_profiles_a_broken_file_and_the_remembered_choice() {
    let cfg = std::env::temp_dir().join(format!("tr-ui-dfm-cfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cfg);
    let dir = cfg.join(dfm::PROFILE_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("broken.json"), "{ \"id\": \"broken\", ").unwrap();
    std::fs::write(
        dir.join("mine.json"),
        r#"{"id":"mine","name":"My maker","process":"2-layer","copper_layers":[2],"verified":"2026-11-01",
            "limits":{"track_width":{"min":0.3}}}"#,
    )
    .unwrap();
    let mut h = harness("c", Some(&cfg));
    open_window(&mut h);
    let w = h.state().dfm_dialog.as_ref().unwrap();
    assert_eq!(w.profiles.len(), 9);
    assert_eq!(w.problems.len(), 1);
    assert!(w.problems[0].contains("broken.json: "), "{:?}", w.problems);
    let line = format!("Profile file not used – {}", w.problems[0]);
    assert!(h.query_by_label(&line).is_some(), "{line}");
    h.get_by_label("Close").click();
    h.run_steps(3);
    let e = h.state_mut().dfm_start(DOC, "broken").unwrap_err();
    assert!(
        e.starts_with("DFM Check: the profile file cannot be used – ") && e.contains("broken.json"),
        "{e}"
    );
    assert!(h.state().dfm_run.is_none());
    // the user's profile runs: one limit, fourteen checks said to be not checked
    h.state_mut().dfm_start(DOC, "mine").unwrap();
    assert!(h.state_mut().dfm_wait());
    h.run();
    let m = h.state().messages.clone();
    assert!(m[0].contains(" – My maker – 2-layer ("), "{}", m[0]);
    assert!(m[1].starts_with("[Info] checked: Track width "), "{}", m[1]);
    assert!(
        m[2].starts_with(
            "[Info] not checked – no limit in the profile: Copper clearance, Annular ring, "
        ),
        "{}",
        m[2]
    );
    assert!(!m.iter().any(|l| l.contains("NOT verified")));
    let stored = std::fs::read_to_string(cfg.join(dfm::PREFS_FILE)).unwrap();
    assert_eq!(stored, r#"{"profile":"mine"}"#);
    // a new session opens the window with it
    let mut h = harness("c2", Some(&cfg));
    open_window(&mut h);
    let w = h.state().dfm_dialog.as_ref().unwrap();
    assert_eq!(w.profiles[w.chosen].id, "mine");
    assert!(w.profiles[w.chosen].user);
    assert!(h
        .query_by_label(
            "For 2-layer boards · limits checked against the maker's public page on 2026-11-01"
        )
        .is_some());
    let _ = std::fs::remove_dir_all(&cfg);
}

/// Without a board the command is greyed.
#[test]
fn the_command_is_greyed_without_a_board() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), TracetiumApp::new());
    h.run();
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("DFM Check…").click();
    h.run_steps(3);
    assert!(h.state().dfm_dialog.is_none());
}

/// QUEUE Q-151: the window checks the fabrication files of a folder – the board's own Gerber / drill / job files
/// (File › Fabrication Outputs) are read back and give what the engine gives for those files; the rows name the
/// files, jump to the place only, the markers land on the board and the report file is written. A folder that
/// does not exist is said in the window and in Messages.
#[test]
fn the_window_checks_the_fabrication_files_of_a_folder_and_writes_the_report() {
    let mut h = harness("files", None);
    let before = board(&h);
    let written = h
        .state_mut()
        .generate_outputs(DOC, tr_ui::OutputKind::Gerber);
    assert!(written
        .iter()
        .any(|f| f.extension().is_some_and(|e| e == "gbrjob")));
    let folder = h.state().dfm_default_folder().unwrap();
    assert!(std::path::Path::new(&folder).is_dir(), "{folder}");
    open_window(&mut h);
    assert!(
        h.query_by_label("Folder").is_none(),
        "the design is checked by default"
    );
    h.get_by_label("Fabrication files in a folder").click();
    h.run_steps(2);
    assert!(h.state().dfm_dialog.as_ref().unwrap().files);
    assert!(h.query_by_label("Folder").is_some());
    assert_eq!(
        h.state().dfm_dialog.as_ref().unwrap().folder,
        folder,
        "the Gerber output folder is offered"
    );
    assert!(h
        .query_by_label("The findings are marked on this board (same coordinates). A finding's jump goes to its place; the files' objects are not the board's.")
        .is_some());
    h.get_by_label("Report file").click();
    h.run();
    h.get_by_label("Run DFM Check").hover();
    h.run();
    h.get_by_label("Run DFM Check").click();
    h.run_steps(2);
    assert!(h.state().dfm_dialog.is_none());
    assert!(h.state_mut().dfm_wait());
    h.run_steps(2);
    // the result = the engine on the files of the folder
    let profile = tr_check::dfm::bundled_profiles().remove(0);
    let fab =
        tr_check::fab::read_fab_dir(std::path::Path::new(&folder), before.stackup().thickness())
            .unwrap();
    let want = tr_check::fab::run_fab(
        &fab,
        &profile,
        &std::sync::atomic::AtomicBool::new(false),
        &mut |_| {},
    );
    assert!(want.errors() > 0);
    let p = h.state().project.as_ref().unwrap();
    let last = &p.dfm[DOC];
    assert_eq!(last.result, want);
    assert_eq!(last.files.as_ref().unwrap().folder, folder);
    let m = h.state().messages.clone();
    assert!(
        m[0].starts_with(&format!(
            "DFM Check Violations.PcbDoc: {} errors",
            want.errors()
        )),
        "{}",
        m[0]
    );
    assert!(
        m[0].contains(&format!(
            " – JLCPCB – standard 2-layer – fabrication files in {folder} ("
        )),
        "{}",
        m[0]
    );
    assert!(
        m.iter().any(|l| l.starts_with("[Info] files read: ")
            && l.contains("copper_l1.gbr = copper L1")
            && l.contains("drill_pth.drl = drill plated L1–L2")),
        "{m:?}"
    );
    assert!(
        m.iter().any(
            |l| l.starts_with("[Info] files not used: ") && l.contains("paste_top.gbr (paste)")
        ),
        "{m:?}"
    );
    assert!(
        m.iter()
            .any(|l| l.starts_with("[Info] copper balance: L1 ")),
        "{m:?}"
    );
    // the report
    let report = last.report.clone().expect("report written");
    assert!(
        report.ends_with("DFM Check - Violations.html"),
        "{}",
        report.display()
    );
    let page = std::fs::read_to_string(&report).unwrap();
    assert!(page.contains(&format!("the fabrication files in {folder}")));
    assert!(m
        .iter()
        .any(|l| *l == format!("[Info] report: {}", report.display())));
    // rows jump to the place only
    let rows: Vec<usize> = (0..m.len())
        .filter(|i| h.state().message_target(*i).is_some())
        .collect();
    assert_eq!(rows.len(), want.findings.len());
    for i in &rows {
        match h.state().message_target(*i).unwrap() {
            tr_ui::messages::Target::Board { objects, doc, .. } => {
                assert!(objects.is_empty());
                assert_eq!(doc, DOC);
            }
            t => panic!("{t:?}"),
        }
    }
    let (e, _) = dfm::painted(&h.ctx, DOC);
    assert!(e > 0);
    assert_eq!(board(&h), before);
    // the choices are kept for the next window
    open_window(&mut h);
    let w = h.state().dfm_dialog.as_ref().unwrap();
    assert!(w.report);
    assert_eq!(w.folder, folder);
    // a folder that does not exist
    h.get_by_label("Fabrication files in a folder").click();
    h.run();
    h.state_mut().dfm_dialog.as_mut().unwrap().folder = "/no/such/folder".into();
    h.run_steps(2);
    assert!(h
        .query_by_label("The folder does not exist – write the files first (File › Fabrication Outputs › Gerber Files + NC Drill) or type another folder.")
        .is_some());
    h.get_by_label("Run DFM Check").hover();
    h.run();
    h.get_by_label("Run DFM Check").click();
    h.run_steps(2);
    h.state_mut().dfm_wait();
    h.run();
    let m = h.state().messages.clone();
    assert!(
        m[0].starts_with(
            "[Error] DFM Check Violations.PcbDoc: cannot read the folder /no/such/folder"
        ),
        "{m:?}"
    );
    // the previous result stays
    assert!(h.state().project.as_ref().unwrap().dfm.contains_key(DOC));
}
