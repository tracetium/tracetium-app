//! QUEUE Q-227 phase 2 (render regression gate): the user is told about objects the sheet painter has no look for.
//! Opening a sheet that holds such objects writes ONE Messages line naming their record numbers, its row jumps to the
//! first placeholder; the headless inventory (`--render-inventory`) reports them by number only and fails on an
//! object that is neither drawn nor explained. The fixture is the synthetic sample with two records changed to
//! numbers the model has no kind for – by the very byte patch the installed-app step `unsupported` applies
//! (tools/install_steps.json), so a sample change that breaks that patch fails here first. Test input only.
use tr_model::sch::SchKind;
use tr_ui::inventory;
use tr_ui::messages::Target;
use tr_ui::TracetiumApp;

const LINE: &str = "[Warning] Top.SchDoc: 2 objects of an unsupported kind are shown as placeholders (record 97 × 1, record 98 × 1)";

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// The sample project with the patches of the install step `unsupported` applied; every patch must hit exactly once.
fn patched_sample(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-unsupported-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let steps: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/install_steps.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let step = steps["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["script"] == "unsupported")
        .expect("install step `unsupported`");
    let patches = step["patch"].as_array().unwrap();
    assert_eq!(patches.len(), 2);
    for p in patches {
        let rel = p["path"].as_str().unwrap();
        let file = dir.join(rel.split_once('/').unwrap().1);
        let (find, rep) = (
            hex(p["find"].as_str().unwrap()),
            hex(p["replace"].as_str().unwrap()),
        );
        assert_eq!(find.len(), rep.len());
        let mut b = std::fs::read(&file).unwrap();
        let hits: Vec<usize> = (0..=b.len() - find.len())
            .filter(|i| b[*i..*i + find.len()] == find[..])
            .collect();
        assert_eq!(hits.len(), 1, "patch of {rel} must hit exactly once");
        b[hits[0]..hits[0] + rep.len()].copy_from_slice(&rep);
        std::fs::write(&file, b).unwrap();
    }
    prj
}

fn placeholder_lines(app: &TracetiumApp) -> Vec<(usize, String)> {
    app.messages
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains("unsupported kind"))
        .map(|(i, l)| (i, l.clone()))
        .collect()
}

#[test]
fn opening_a_sheet_with_unsupported_objects_writes_one_messages_line_that_jumps_to_the_first() {
    let prj = patched_sample("open");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    assert!(
        placeholder_lines(&app).is_empty(),
        "nothing is said before a sheet is opened"
    );
    app.open_document("Child.SchDoc");
    assert!(
        placeholder_lines(&app).is_empty(),
        "a sheet whose every object has a look gets no line"
    );
    app.open_document("Top.SchDoc");
    let lines = placeholder_lines(&app);
    assert_eq!(lines.len(), 1, "{:?}", app.messages);
    assert_eq!(lines[0].1, LINE);
    // the target: the first unsupported object of that sheet
    let Some(Target::Sheet { doc, objects, bbox }) = app.message_target(lines[0].0).cloned() else {
        panic!("the line has no sheet target");
    };
    assert_eq!(doc, "Top.SchDoc");
    assert_eq!(objects.len(), 1);
    let sheet = &app.project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet;
    let first = sheet
        .objects
        .iter()
        .find(|o| matches!(o.kind, SchKind::Other(_)))
        .unwrap();
    assert_eq!(objects[0], first.id);
    assert_eq!(first.kind, SchKind::Other(97));
    assert!(bbox.contains(tr_render::sheet::unsupported_anchor(first)));
    // coming back to the sheet says nothing again
    app.open_document("Child.SchDoc");
    app.open_document("Top.SchDoc");
    assert_eq!(placeholder_lines(&app).len(), 1);
    // the row's jump: the sheet in front, the object selected
    app.open_document("Child.SchDoc");
    assert!(app.message_jump(lines[0].0));
    let p = app.project.as_ref().unwrap();
    assert_eq!(
        p.selection.get("Top.SchDoc").map(|s| s.to_vec()),
        Some(vec![first_id(&app)])
    );
}

fn first_id(app: &TracetiumApp) -> tr_model::sch::SchId {
    app.project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .objects
        .iter()
        .find(|o| matches!(o.kind, SchKind::Other(_)))
        .unwrap()
        .id
}

#[test]
fn the_line_is_written_also_when_another_command_loaded_the_sheet_first() {
    let prj = patched_sample("palette");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    // the command palette loads every sheet of the project without opening a tab
    app.open_palette();
    assert!(placeholder_lines(&app).is_empty());
    app.open_document("Top.SchDoc");
    assert_eq!(
        placeholder_lines(&app)
            .into_iter()
            .map(|l| l.1)
            .collect::<Vec<_>>(),
        vec![LINE.to_string()]
    );
    // a project opened again starts over
    app.open_project(&prj).unwrap();
    assert!(placeholder_lines(&app).is_empty());
    app.open_document("Top.SchDoc");
    assert_eq!(placeholder_lines(&app).len(), 1);
}

#[test]
fn one_object_is_named_in_the_singular() {
    let prj = patched_sample("one");
    let mut s = tr_io_refeda::schdoc::read_schdoc(&prj.with_file_name("Top.SchDoc")).unwrap();
    s.objects.retain(|o| o.kind != SchKind::Other(98));
    let (inv, stats) = tr_render::sheet::inventory_headless(&s, None);
    assert_eq!(stats.unsupported, 1);
    assert_eq!(
        inventory::placeholder_text("A.SchDoc", &inv).as_deref(),
        Some("[Warning] A.SchDoc: 1 object of an unsupported kind is shown as a placeholder (record 97 × 1)")
    );
    s.objects.retain(|o| !matches!(o.kind, SchKind::Other(_)));
    assert!(!tr_render::sheet::has_unsupported(&s));
    assert!(inventory::placeholder_message("A.SchDoc", &s).is_none());
}

#[test]
fn the_headless_inventory_counts_by_record_number_and_fails_on_a_silent_object() {
    // the untouched sample: every object drawn or explained, no placeholder
    let dir = std::env::temp_dir().join(format!("tr-ui-unsupported-fresh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let fresh = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let r = inventory::run(&fresh, None, None).unwrap();
    assert!(r.documents.len() >= 2, "every sample sheet");
    assert_eq!(
        (r.silent(), r.placeholders(), r.unreadable),
        (0, 0, 0),
        "{:?}",
        r.lines()
    );
    assert!(r.objects() > 0);
    assert_eq!(r.exit_code(), 0);

    // the patched project: two placeholders on one sheet, still no silent object
    let prj = patched_sample("inv");
    let r = inventory::run(&prj, None, None).unwrap();
    assert_eq!((r.silent(), r.placeholders()), (0, 2));
    assert_eq!(r.exit_code(), 0);
    let with: Vec<_> = r
        .documents
        .iter()
        .filter(|d| d.inventory.placeholders() > 0)
        .collect();
    assert_eq!(with.len(), 1);
    assert_eq!(
        with[0].inventory.placeholder_records(),
        vec![(97, 1), (98, 1)]
    );
    assert_eq!(with[0].stats.unsupported, 2);

    // one sheet file given directly
    let top = prj.with_file_name("Top.SchDoc");
    let one = inventory::run(&top, None, None).unwrap();
    assert_eq!(one.documents.len(), 1);
    assert_eq!(one.documents[0], *with[0]);

    // the gate's test hook: record 97 judged as not drawn → one silent object, exit code 3
    let bad = inventory::run(&top, Some(97), None).unwrap();
    assert_eq!((bad.silent(), bad.placeholders()), (1, 1));
    assert_eq!(bad.exit_code(), inventory::EXIT_SILENT);
    assert_eq!(bad.documents[0].inventory.silent_ids.len(), 1);
    // … the same for a kind that has a look
    let wires = inventory::run(&fresh, Some(SchKind::Wire.record()), None).unwrap();
    assert!(wires.silent() > 0);
    assert_eq!(wires.exit_code(), 3);

    // the report: numbers only – no file name, no path, no text of the sheet
    for rep in [&r, &one, &bad] {
        let j = rep.to_json();
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        assert_eq!(v["ok"], rep.exit_code() == 0);
        assert_eq!(v["silent"], rep.silent());
        assert_eq!(v["sheets"].as_array().unwrap().len(), rep.documents.len());
        assert!(!j.contains("SchDoc") && !j.contains("PrjPcb") && !j.contains("SIG"));
        assert!(!j.contains(prj.parent().unwrap().to_str().unwrap()));
        assert!(rep.lines().iter().all(|l| !l.contains("SchDoc")));
    }
    let v: serde_json::Value = serde_json::from_str(&one.to_json()).unwrap();
    assert_eq!(v["sheets"][0]["paint"]["unsupported"], 2);
    assert_eq!(v["placeholder"], 2);

    // a file that is no project and no sheet does not open
    assert!(inventory::run(&dir.join("nothing-here.PrjPcb"), None, None).is_err());
}
