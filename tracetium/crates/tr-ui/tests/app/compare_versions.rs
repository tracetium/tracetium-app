//! QUEUE Q-505: Project › Compare Versions… on the sample project – the choice of the two versions, the list, the way
//! from difference to difference, the fade, the report, and that comparing leaves files and documents as they are.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_edit::versions::Change;
use tr_model::sch::SchKind;
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const CHILD: &str = "Child.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-compare-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(CHILD);
    app.open_document(BOARD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

/// R1 two millimetres to the right.
fn move_r1(app: &mut TracetiumApp) {
    let p = app.project.as_mut().unwrap();
    let ed = p.board_editor(BOARD).unwrap();
    let c = ed.board.component_by_designator("R1").unwrap();
    let id = c.id;
    let by = tr_model::Point::new(tr_model::mm(2.0), 0);
    ed.edit_with("Move", |b| b.translate(id, by));
}

/// Take the finished comparison and draw a few frames.
fn finish(h: &mut Harness<'_, TracetiumApp>) {
    h.state_mut().compare_versions_take(true);
    h.run_steps(4);
}

fn rows(h: &Harness<'_, TracetiumApp>) -> Vec<(Change, String)> {
    let w = h.state().compare_versions.window.as_ref();
    let w = w.unwrap_or_else(|| panic!("{:?}", h.state().compare_versions.choose));
    let rows = w.comparison.rows.iter();
    rows.map(|r| (r.diff.change, r.diff.summary())).collect()
}

fn files(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| (p.clone(), std::fs::read(&p).unwrap()))
        .collect();
    v.sort();
    v
}

#[test]
fn the_edited_board_against_its_saved_file_is_one_change_and_nothing_is_saved() {
    let (mut h, dir) = harness("board");
    move_r1(h.state_mut());
    let before = files(&dir);
    let revision = |h: &Harness<'_, TracetiumApp>| {
        let p = h.state().project.as_ref().unwrap();
        let ed = &p.boards[BOARD].as_ref().ok().unwrap().ed;
        (ed.revision, ed.is_dirty())
    };
    let was = revision(&h);
    h.get_by_label("Project").click();
    h.run();
    h.get_by_label("Compare Versions…").click();
    h.run();
    // the open board against its saved file is offered: one click is enough
    h.get_by_label("Demo.PcbDoc as it is in the editor");
    h.get_by_label("Compare").click();
    h.run_steps(2);
    finish(&mut h);
    let list = rows(&h);
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].0, Change::Changed);
    assert!(list[0].1.starts_with("R1 moved 2.000 mm"), "{list:?}");
    h.get_by_label("Next").click();
    h.run_steps(3);
    let w = h.state().compare_versions.window.as_ref().unwrap();
    assert_eq!(w.selected, Some(0));
    assert!(w.comparison.rows[0].old_box != w.comparison.rows[0].new_box);
    assert_eq!(files(&dir), before);
    assert_eq!(revision(&h), was);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_with_itself_has_no_difference() {
    let (mut h, dir) = harness("same");
    for doc in [BOARD, CHILD] {
        h.state_mut().compare_versions_command();
        let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
        (c.new_open, c.old_saved) = (false, false);
        c.old_path = doc.to_string();
        c.new_path = dir.join(doc).display().to_string();
        h.state_mut().compare_versions_start().unwrap();
        finish(&mut h);
        assert_eq!(rows(&h), [], "{doc}");
        h.get_by_label("No differences. The two versions are the same.");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_open_sheet_shows_a_removed_a_changed_and_an_added_object() {
    let (mut h, dir) = harness("sheet");
    h.state_mut().open_document(CHILD);
    h.run();
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor(CHILD).unwrap();
    let wires: Vec<_> = ed.sheet.of_kind(SchKind::Wire).map(|o| o.id).collect();
    let part = ed.sheet.of_kind(SchKind::Component).next().unwrap().id;
    let copy = ed.copy(&wires[..1]);
    ed.delete(&wires[..1], "Delete");
    ed.move_by(
        &[part],
        tr_model::Point::new(tr_model::mil(300.0), 0),
        "Move",
    );
    let away = tr_model::Point::new(0, tr_model::mil(2000.0));
    ed.paste(&copy, away, "Paste");
    h.state_mut().compare_versions_command();
    h.state_mut().compare_versions_start().unwrap();
    finish(&mut h);
    let list = rows(&h);
    let is = |k: Change, s: &str| list.iter().filter(|r| r.0 == k && r.1.contains(s)).count();
    assert_eq!(is(Change::Removed, "Wire"), 1, "{list:?}");
    assert_eq!(is(Change::Added, "Wire"), 1, "{list:?}");
    // the part is one change, not one taken away and one added
    assert_eq!(is(Change::Changed, "R1 moved"), 1, "{list:?}");
    // and so is the wire that follows it
    assert_eq!(is(Change::Changed, "Wire"), 1, "{list:?}");
    assert_eq!(list.len(), 4, "{list:?}");
    // the picture at both ends of the fade and between them
    for fade in [0.0, 0.3, 1.0] {
        let w = h.state_mut().compare_versions.window.as_mut().unwrap();
        w.look.fade = fade;
        h.run_steps(2);
    }
    // a jump to an object the shown version does not have brings both versions back
    let i = list.iter().position(|r| r.0 == Change::Removed).unwrap();
    let w = h.state_mut().compare_versions.window.as_mut().unwrap();
    assert!(w.go(i));
    assert_eq!(w.look.fade, 0.5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sheet_and_a_board_are_refused_with_the_reason() {
    let (mut h, dir) = harness("kinds");
    h.state_mut().compare_versions_command();
    let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
    c.old_saved = false;
    // nothing typed: Compare is off and says why
    h.run();
    h.get_by_label("Choose the file of the old version");
    assert!(h.state_mut().compare_versions_start().is_err());
    let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
    c.old_path = CHILD.to_string();
    let e = h.state_mut().compare_versions_start().unwrap_err();
    assert_eq!(
        e,
        "Child.SchDoc is a schematic sheet, Demo.PcbDoc is a board. Only two documents of one kind can be compared."
    );
    // a file that is not there comes back to the choice with the reason
    let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
    c.old_path = "Gone.PcbDoc".to_string();
    h.state_mut().compare_versions_start().unwrap();
    finish(&mut h);
    let c = h.state().compare_versions.choose.as_ref().unwrap();
    assert!(c.error.is_some() && c.old_path == "Gone.PcbDoc");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_damaged_file_is_reported_not_a_crash() {
    let (mut h, dir) = harness("damaged");
    let good = std::fs::read(dir.join(BOARD)).unwrap();
    for (name, bytes) in [
        ("Cut.PcbDoc", good[..good.len() / 2].to_vec()),
        ("Text.PcbDoc", b"no board".to_vec()),
    ] {
        std::fs::write(dir.join(name), bytes).unwrap();
        h.state_mut().compare_versions_command();
        let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
        c.old_saved = false;
        c.old_path = name.to_string();
        h.state_mut().compare_versions_start().unwrap();
        finish(&mut h);
        let app = &h.state().compare_versions;
        let said = app.choose.as_ref().and_then(|c| c.error.clone());
        assert!(said.is_some_and(|e| e.contains(name)), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_report_holds_the_picture_and_a_row_for_each_difference() {
    let (mut h, dir) = harness("report");
    move_r1(h.state_mut());
    h.state_mut().compare_versions_command();
    h.state_mut().compare_versions_start().unwrap();
    finish(&mut h);
    h.get_by_label("Export Report…").click();
    h.run_steps(3);
    let app = h.state();
    let w = app.compare_versions.window.as_ref().unwrap();
    let path = app.compare_report_path(w).unwrap();
    assert!(path.ends_with("Project Outputs for Demo/Version Comparison - Demo.PcbDoc.html"));
    let html = std::fs::read_to_string(&path).unwrap();
    for part in [
        "<b>Old:</b> Demo.PcbDoc (saved)",
        "<b>New:</b> Demo.PcbDoc (in the editor)",
        "<td>1</td><td>≠ Changed</td><td>Component R1</td><td>moved 2.000 mm",
        "src=\"data:image/png;base64,iVBOR",
    ] {
        assert!(html.contains(part), "{part}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn closing_the_project_closes_the_comparison() {
    let (mut h, dir) = harness("close");
    h.state_mut().compare_versions_command();
    h.state_mut().compare_versions_start().unwrap();
    finish(&mut h);
    assert!(h.state().compare_versions.window.is_some());
    h.state_mut().close_project_now();
    h.run();
    assert!(h.state().compare_versions.window.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_physical_differences_open_as_a_picture() {
    let (mut h, dir) = harness("panel");
    move_r1(h.state_mut());
    assert_eq!(h.state_mut().physical_compare(BOARD, ""), Ok(1));
    h.run();
    h.get_by_label("Show in a Picture…").click();
    h.run_steps(2);
    finish(&mut h);
    assert_eq!(rows(&h).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Compare the files `old` and `new` (paths beside the project).
fn compare_files(h: &mut Harness<'_, TracetiumApp>, old: &str, new: &str) {
    h.state_mut().compare_versions_command();
    let c = h.state_mut().compare_versions.choose.as_mut().unwrap();
    c.old_saved = false;
    c.old_path = old.to_string();
    c.new_open = false;
    c.new_path = new.to_string();
    h.state_mut().compare_versions_start().unwrap();
    finish(h);
}

/// The page Export Report… writes for the window, and its text.
fn report(h: &mut Harness<'_, TracetiumApp>) -> (std::path::PathBuf, String) {
    let app = h.state();
    let path = app
        .compare_report_path(app.compare_versions.window.as_ref().unwrap())
        .unwrap();
    h.get_by_label("Export Report…").click();
    h.run_steps(3);
    let html = std::fs::read_to_string(&path).unwrap();
    (path, html)
}

/// A copy of the compound file `from` with the stream `name` replaced by `data`.
fn with_stream(from: &std::path::Path, to: &std::path::Path, name: &str, data: &[u8]) {
    use std::io::Write;
    let bytes = std::io::Cursor::new(std::fs::read(from).unwrap());
    let mut c = cfb::CompoundFile::open(bytes).unwrap();
    c.create_stream(name).unwrap().write_all(data).unwrap();
    c.flush().unwrap();
    std::fs::write(to, c.into_inner().into_inner()).unwrap();
}

/// A valid file with a stream nobody can read: the comparison says which version is incomplete and never calls the
/// two the same.
#[test]
fn versions_with_a_part_that_cannot_be_read_are_never_called_the_same() {
    let (mut h, dir) = harness("incomplete");
    with_stream(
        &dir.join(CHILD),
        &dir.join("Damaged.SchDoc"),
        "/Additional",
        &[9, 9, 9],
    );
    for (old, new) in [(CHILD, "Damaged.SchDoc"), ("Damaged.SchDoc", CHILD)] {
        h.state_mut().messages.clear();
        compare_files(&mut h, old, new);
        assert!(rows(&h).is_empty());
        let start =
            "Damaged.SchDoc: not everything of the file could be read, and this is not compared – \
                     harness objects not loaded";
        let lines = &h.state().messages;
        let warned = |m: &&String| m.starts_with(&format!("[Warning] Compare Versions: {start}"));
        assert_eq!(lines.iter().filter(warned).count(), 1, "{lines:?}");
        assert!(lines
            .iter()
            .any(|m| m.ends_with("no differences in what could be read")));
        assert!(h.query_all_by_label_contains(start).count() == 2); // the window and Messages
        h.get_by_label_contains("The versions may still differ");
        let (_, html) = report(&mut h);
        assert!(html.contains(start) && html.contains("may still differ, see above"));
        assert!(!html.contains("are the same"), "{old} {new}");
    }
    // the panel of Show Physical Differences: the file typed, then the open document's own file
    h.state_mut().open_document(CHILD);
    assert_eq!(
        h.state_mut().physical_compare(CHILD, "Damaged.SchDoc"),
        Ok(0)
    );
    h.run();
    assert!(h.state().messages.iter().any(|m| {
        m.starts_with("[Warning] Show Physical Differences: Damaged.SchDoc: not everything")
    }));
    h.get_by_label("No differences in what could be read.");
    // two sound files are the same
    compare_files(&mut h, CHILD, CHILD);
    h.get_by_label("No differences. The two versions are the same.");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The open document's file has a part that was not read: the comparison with its saved version says so too.
#[test]
fn an_open_sheet_of_a_damaged_file_is_not_called_the_same() {
    let dir = std::env::temp_dir().join(format!("tr-ui-compare-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let child = dir.join(CHILD);
    with_stream(&child, &child, "/Additional", &[9, 9, 9]);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(CHILD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.state_mut().compare_versions_command();
    h.state_mut().compare_versions_start().unwrap();
    finish(&mut h);
    let c = &h.state().compare_versions.window.as_ref().unwrap();
    let gaps = c.comparison.incomplete();
    assert!(
        gaps.len() == 2 && gaps[1].starts_with("Child.SchDoc (in the editor): "),
        "{gaps:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two versions of a sheet embed different pictures under one name: the page shows both.
#[test]
fn the_report_shows_the_embedded_picture_of_each_version() {
    let (mut h, dir) = harness("pictures");
    let sheet = |name: &str, x: i32, rgb: [u8; 3]| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::write_buffer_with_format(
            &mut bytes,
            &rgb,
            1,
            1,
            image::ExtendedColorType::Rgb8,
            image::ImageFormat::Png,
        )
        .unwrap();
        let logo = tr_io_refeda::storage::EmbeddedImage {
            file_name: "logo.png".into(),
            bytes: bytes.into_inner(),
        };
        let rec = |x: i32, id: &str| {
            format!(
                "|RECORD=30|Location.X={x}|Location.Y=400|Corner.X={}|Corner.Y=600|EmbedImage=T|FileName=logo.png|UniqueID={id}",
                x + 200
            )
        };
        let own = if x < 500 { "OLDIMAGE" } else { "NEWIMAGE" };
        let recs = [rec(x, own), rec(500, "SAMEPLCE")];
        let recs: Vec<&str> = recs.iter().map(String::as_str).collect();
        tr_io_refeda::sample::write_schdoc_records_with_images(&dir.join(name), &recs, &[logo])
            .unwrap();
    };
    sheet("Old.SchDoc", 200, [230, 0, 0]);
    sheet("New.SchDoc", 800, [0, 0, 230]);
    compare_files(&mut h, "Old.SchDoc", "New.SchDoc");
    let (_, html) = report(&mut h);
    let data = html.split("base64,").nth(1).unwrap();
    let data = data.split('"').next().unwrap();
    let png = decode64(data);
    let pic = image::load_from_memory(&png).unwrap().to_rgb8();
    let count = |f: &dyn Fn([i32; 3]) -> bool| {
        let px = pic.pixels().map(|p| p.0.map(i32::from));
        px.filter(|p| f(*p)).count()
    };
    // the removed picture, the added one, and the one replaced in its place as a mixture of both
    let red = count(&|[r, g, b]| r > 200 && g < 30 && b < 30);
    let blue = count(&|[r, g, b]| b > 200 && r < 30 && g < 30);
    let both = count(&|[r, g, b]| r > 80 && b > 80 && g < 30);
    let square = (pic.width() as usize / 6).pow(2);
    for (what, n) in [("old", red), ("new", blue), ("both", both)] {
        assert!(n > square / 2, "{what}: {n} of {square}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn decode64(s: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let four = |c: &[u8]| {
        let sound = c.iter().filter(|c| **c != b'=').count();
        let n = c.iter().fold(0u32, |n, c| n << 6 | u32::from(value(*c)));
        n.to_be_bytes()[1..sound].to_vec()
    };
    s.as_bytes().chunks(4).flat_map(four).collect()
}

/// A sheet and a board of one name, two files of one name in two folders, another old version: each has its own page;
/// the same comparison again replaces its own.
#[test]
fn another_comparison_never_writes_over_a_report() {
    let (mut h, dir) = harness("pages");
    for d in ["a", "b"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
        std::fs::copy(dir.join(CHILD), dir.join(d).join("Demo.SchDoc")).unwrap();
    }
    std::fs::copy(dir.join(BOARD), dir.join("Before.PcbDoc")).unwrap();
    let pairs = [
        (BOARD, BOARD, "Version Comparison - Demo.PcbDoc.html"),
        (
            "Before.PcbDoc",
            BOARD,
            "Version Comparison - Demo.PcbDoc (2).html",
        ),
        (
            CHILD,
            "a/Demo.SchDoc",
            "Version Comparison - Demo.SchDoc.html",
        ),
        (
            CHILD,
            "b/Demo.SchDoc",
            "Version Comparison - Demo.SchDoc (2).html",
        ),
    ];
    let mut pages = Vec::new();
    for (old, new, name) in pairs {
        compare_files(&mut h, old, new);
        let (path, html) = report(&mut h);
        assert_eq!(path.file_name().unwrap(), name);
        // the page is handed on: it does not say where the files are
        assert!(!html.contains(dir.to_str().unwrap()));
        pages.push((path, html));
    }
    for ((path, html), (old, new, _)) in pages.iter().zip(pairs) {
        assert_eq!(&std::fs::read_to_string(path).unwrap(), html);
        compare_files(&mut h, old, new);
        let app = h.state();
        let w = app.compare_versions.window.as_ref().unwrap();
        assert_eq!(&app.compare_report_path(w).unwrap(), path);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A KiCad board has lists this program does not show. They are no gap when both versions spell them alike; a changed
/// one is said.
#[test]
fn a_changed_part_of_a_kicad_board_that_is_not_shown_is_said() {
    let (mut h, dir) = harness("kicad");
    let board = |clearance: &str| {
        format!(
            "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) \
             (44 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance {clearance}))\n  (net 0 \"\")\n  \
             (segment (start 10 10) (end 20 10) (width 0.2) (layer \"F.Cu\") (net 0)))\n"
        )
    };
    for (name, clearance) in [("a", "0"), ("b", "0"), ("c", "0.1")] {
        std::fs::write(dir.join(format!("{name}.kicad_pcb")), board(clearance)).unwrap();
    }
    compare_files(&mut h, "a.kicad_pcb", "b.kicad_pcb");
    let incomplete = |h: &Harness<'_, TracetiumApp>| {
        let w = h.state().compare_versions.window.as_ref().unwrap();
        (w.comparison.rows.len(), w.comparison.incomplete())
    };
    let (n, gaps) = incomplete(&h);
    println!("{gaps:?}");
    assert_eq!((n, gaps.len()), (0, 0));
    compare_files(&mut h, "a.kicad_pcb", "c.kicad_pcb");
    let (n, gaps) = incomplete(&h);
    assert_eq!((n, gaps.len()), (0, 2), "{gaps:?}");
    assert!(gaps[0].starts_with("a.kicad_pcb: ") && gaps[0].contains("not shown: setup (1)"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A value inside an object of a KiCad sheet that the model does not hold: the comparison names both versions as not
/// wholly compared. New ids, spaces and another writing program are no difference.
#[test]
fn a_changed_value_in_a_kicad_sheet_that_is_not_shown_is_said() {
    let (mut h, dir) = harness("kicad-sheet");
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tr-io-kicad/tests/fixtures/demo10/demo.kicad_sch"
    );
    let text = std::fs::read_to_string(fixture).unwrap();
    std::fs::write(dir.join("old.kicad_sch"), &text).unwrap();
    let mut check = |from: &str, to: &str, same: bool| {
        assert!(text.contains(from), "{from}");
        std::fs::write(dir.join("new.kicad_sch"), text.replacen(from, to, 1)).unwrap();
        compare_files(&mut h, "old.kicad_sch", "new.kicad_sch");
        assert!(rows(&h).is_empty(), "{to}");
        let c = &h
            .state()
            .compare_versions
            .window
            .as_ref()
            .unwrap()
            .comparison;
        assert_eq!(c.incomplete().len(), if same { 0 } else { 2 }, "{to}");
        let said = h.query_by_label("No differences. The two versions are the same.");
        assert_eq!(said.is_some(), same, "{to}");
        let (_, html) = report(&mut h);
        assert_eq!(html.contains("are the same"), same, "{to}");
    };
    check("(dnp no)", "(dnp yes)", false);
    check("(in_bom yes)", "(in_bom no)", false);
    check("(size 1.27 1.27)", "(size 2.54 2.54)", false);
    check("(dnp no)", "(dnp   no)", true);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two files that differ in something nobody compares are not called the same.
#[test]
fn files_that_are_not_identical_are_not_called_the_same() {
    let (mut h, dir) = harness("unread");
    with_stream(
        &dir.join(CHILD),
        &dir.join("Other.SchDoc"),
        "/Unknown",
        &[1, 2, 3],
    );
    compare_files(&mut h, CHILD, "Other.SchDoc");
    assert!(rows(&h).is_empty());
    h.get_by_label_contains("No differences found in what is compared.");
    let (_, html) = report(&mut h);
    assert!(!html.contains("are the same"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A damaged sheet whose designator owns itself, or where two objects own each other: a row, no crash.
#[test]
fn a_sheet_whose_object_owns_itself_is_compared_and_drawn() {
    use std::io::Read;
    let (mut h, dir) = harness("circle");
    let bytes = std::fs::read(dir.join(CHILD)).unwrap();
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut data = Vec::new();
    let mut s = c.open_stream("/FileHeader").unwrap();
    s.read_to_end(&mut data).unwrap();
    // the records after the header, in the order `OwnerIndex` counts
    let (mut at, mut recs) = (0, Vec::new());
    while at + 4 <= data.len() {
        let n = u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        recs.push(String::from_utf8_lossy(&data[at + 4..at + 3 + n]).into_owned());
        at += 4 + n;
    }
    let i = recs.iter().position(|r| r.contains("|RECORD=14|")).unwrap();
    let own = recs[i].split('|').find(|k| k.starts_with("OwnerIndex="));
    let own = own.unwrap().to_string();
    recs[i] = recs[i].replace(&own, &format!("OwnerIndex={}", i - 1));
    let mut out = Vec::new();
    for r in &recs {
        out.extend((r.len() as u32 + 1).to_le_bytes());
        out.extend(r.as_bytes());
        out.push(0);
    }
    with_stream(
        &dir.join(CHILD),
        &dir.join("Circle.SchDoc"),
        "/FileHeader",
        &out,
    );
    for (old, new) in [(CHILD, "Circle.SchDoc"), ("Circle.SchDoc", CHILD)] {
        compare_files(&mut h, old, new);
        assert!(!rows(&h).is_empty());
        report(&mut h);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_long_document_name_exports_a_bounded_report_and_keeps_existing_pages() {
    let (mut h, dir) = harness("long-name");
    let long_a = format!("{}.PcbDoc", "a".repeat(233));
    let long_b = format!("{}b.PcbDoc", "a".repeat(232));
    std::fs::copy(dir.join(BOARD), dir.join(&long_a)).unwrap();
    std::fs::copy(dir.join(BOARD), dir.join(&long_b)).unwrap();

    compare_files(&mut h, BOARD, &long_a);
    let p1 = {
        let app = h.state();
        let w = app.compare_versions.window.as_ref().unwrap();
        app.compare_report_path(w).unwrap()
    };
    assert!(p1.file_name().unwrap().len() <= 255, "{p1:?}");
    let (written_1, html_1) = report(&mut h);
    assert_eq!(written_1, p1);
    assert!(html_1.contains("data:image/png;base64,iVBOR"));

    compare_files(&mut h, BOARD, &long_b);
    let p2 = {
        let app = h.state();
        let w = app.compare_versions.window.as_ref().unwrap();
        app.compare_report_path(w).unwrap()
    };
    assert_ne!(p2, p1);
    assert!(p2.file_name().unwrap().len() <= 255, "{p2:?}");
    let (written_2, _) = report(&mut h);
    assert_eq!(written_2, p2);
    assert_eq!(std::fs::read_to_string(&p1).unwrap(), html_1);

    compare_files(&mut h, BOARD, &long_a);
    let app = h.state();
    let w = app.compare_versions.window.as_ref().unwrap();
    assert_eq!(app.compare_report_path(w).unwrap(), p1);

    h.state_mut().close_project_now();
    h.run();
    let abs_a = dir.join(&long_a).to_string_lossy().to_string();
    let abs_b = dir.join(&long_b).to_string_lossy().to_string();
    compare_files(&mut h, &abs_a, &abs_b);
    let p3 = {
        let app = h.state();
        let w = app.compare_versions.window.as_ref().unwrap();
        app.compare_report_path(w).unwrap()
    };
    assert!(p3.file_name().unwrap().len() <= 255, "{p3:?}");
    assert_eq!(p3.parent(), Some(dir.as_path()));
    h.get_by_label("Export Report…").click();
    h.run_steps(3);
    assert!(p3.is_file(), "{p3:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unreadable_report_folder_reports_an_error_instead_of_hanging() {
    let (mut h, dir) = harness("blocked-dir");
    let out_dir = dir.join("Project Outputs for Demo");
    std::fs::write(&out_dir, b"blocking file").unwrap();
    compare_files(&mut h, BOARD, BOARD);
    #[cfg(unix)]
    {
        let app = h.state();
        let w = app.compare_versions.window.as_ref().unwrap();
        assert!(app.compare_report_path(w).is_err());
    }
    let before = h.state().messages.len();
    h.get_by_label("Export Report…").click();
    h.run_steps(3);
    assert!(
        h.state().messages[before..]
            .iter()
            .any(|m| m.starts_with("[Error] Version Comparison:")),
        "{:?}",
        &h.state().messages[before..]
    );
    assert_eq!(std::fs::read(&out_dir).unwrap(), b"blocking file");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        struct RestoreMode(std::path::PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }
        std::fs::remove_file(&out_dir).unwrap();
        std::fs::create_dir(&out_dir).unwrap();
        std::fs::set_permissions(&out_dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _restore = RestoreMode(out_dir.clone());
        let is_denied = std::fs::read(out_dir.join("probe"))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
        if is_denied {
            let err = {
                let app = h.state();
                let w = app.compare_versions.window.as_ref().unwrap();
                app.compare_report_path(w).unwrap_err()
            };
            assert!(err.contains("Access denied"), "{err}");
            let before = h.state().messages.len();
            h.get_by_label("Export Report…").click();
            h.run_steps(3);
            assert!(
                h.state().messages[before..]
                    .iter()
                    .any(|m| m.starts_with("[Error] Version Comparison: Access denied")),
                "{:?}",
                &h.state().messages[before..]
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
