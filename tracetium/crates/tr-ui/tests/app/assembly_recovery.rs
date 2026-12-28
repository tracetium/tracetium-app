//! QUEUE Q-262 – auto save and recovery of a multi-board assembly: a modified assembly is copied into
//! `.tracetium-recovery` beside it with no board project open, the user's file is untouched; saving, closing without
//! saving and a normal end drop the copy; after a kill the next opening offers it in Recover Documents – Restore puts
//! it in place (the replaced file is kept), Discard deletes it, Later keeps it.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_ui::assembly_recovery::copy_path;
use tr_ui::closecmd::CloseThen;
use tr_ui::TracetiumApp;

type App = Harness<'static, TracetiumApp>;

/// A folder with the assembly `Sys.TrMbd` holding one board entry MB1 (its board project is missing, which is a
/// state an assembly may have).
fn sample(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-asmrec-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut ids = tr_model::our_id::SeededIds::new(5);
    let mut asm = tr_model::assembly::Assembly::new("Sys", &mut ids).unwrap();
    asm.add_board(&mut ids, "main/Main.PrjPcb", "Main.PcbDoc")
        .unwrap();
    let file = dir.join("Sys.TrMbd");
    std::fs::write(&file, asm.to_text().unwrap()).unwrap();
    file
}

fn open(file: &Path) -> App {
    let mut app = TracetiumApp::new();
    app.autosave.prefs.autosave_minutes = 0.05;
    app.open_assembly(file).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.1)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(3);
    h
}

fn rename(h: &mut App, file: &Path, to: &str) {
    let key = file.to_string_lossy().to_string();
    let d = h.state_mut().assembly_docs.get_mut(&key).unwrap();
    let id = d.rows()[0];
    d.rename_board(id, to).unwrap();
}

fn designator(text: &str) -> String {
    let asm = tr_model::assembly::Assembly::from_text(text).unwrap();
    let d = asm.boards().next().unwrap().designator.clone();
    d
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

/// More than one interval of 0.05 min in simulated time.
fn pass_interval(h: &mut App) {
    h.run_steps(40);
}

fn said(h: &App, start: &str) -> usize {
    h.state()
        .messages
        .iter()
        .filter(|m| m.starts_with(start))
        .count()
}

/// The program is gone with the assembly renamed to PWR and its copy written.
fn killed(tag: &str) -> PathBuf {
    let file = sample(tag);
    let mut h = open(&file);
    rename(&mut h, &file, "PWR");
    pass_interval(&mut h);
    assert!(copy_path(&file).is_file());
    file
}

#[test]
fn a_modified_assembly_is_copied_and_restored_after_a_kill() {
    let file = sample("restore");
    let original = read(&file);
    let mut h = open(&file);
    pass_interval(&mut h);
    assert!(!copy_path(&file).exists(), "nothing changed, no copy");
    rename(&mut h, &file, "PWR");
    pass_interval(&mut h);
    assert_eq!(said(&h, "Auto-saved 1 assembly (Sys.TrMbd)"), 1);
    assert_eq!(designator(&read(&copy_path(&file))), "PWR");
    assert_eq!(read(&file), original, "the user's file is untouched");
    pass_interval(&mut h);
    assert_eq!(said(&h, "Auto-saved"), 1, "unchanged since: no new copy");
    rename(&mut h, &file, "PSU");
    pass_interval(&mut h);
    assert_eq!(designator(&read(&copy_path(&file))), "PSU");
    drop(h);

    let mut h = open(&file);
    h.get_by_label("Recover Documents");
    assert!(h.query_all_by_label("Sys.TrMbd").next().is_some());
    h.get_by_label("Restore").click();
    h.run_steps(3);
    assert_eq!(said(&h, "Restored Sys.TrMbd from the auto-saved copy"), 1);
    assert_eq!(designator(&read(&file)), "PSU");
    let key = file.to_string_lossy().to_string();
    let doc = &h.state().assembly_docs[&key];
    assert_eq!(doc.assembly().boards().next().unwrap().designator, "PSU");
    assert!(!doc.is_dirty());
    assert!(!copy_path(&file).exists());
    let backup = copy_path(&file).with_extension("TrMbd.before-restore");
    assert_eq!(read(&backup), original, "the replaced file is kept");
    assert!(h.query_by_label("Recover Documents").is_none());
}

#[test]
fn saving_undoing_and_closing_drop_the_copy() {
    let file = sample("drop");
    let folder = copy_path(&file).parent().unwrap().to_path_buf();
    let key = file.to_string_lossy().to_string();
    let mut h = open(&file);
    rename(&mut h, &file, "A");
    pass_interval(&mut h);
    assert!(copy_path(&file).is_file());
    assert!(h.state_mut().save_assembly(&key));
    h.run_steps(2);
    assert!(!folder.exists(), "saved");
    rename(&mut h, &file, "B");
    pass_interval(&mut h);
    assert!(copy_path(&file).is_file());
    h.state_mut().assembly_docs.get_mut(&key).unwrap().undo();
    h.run_steps(2);
    assert!(!folder.exists(), "undone to the saved state");
    rename(&mut h, &file, "C");
    pass_interval(&mut h);
    assert!(copy_path(&file).is_file());
    h.state_mut()
        .close_tabs(vec![tr_ui::Tab::Assembly(key)], CloseThen::Nothing);
    h.run_steps(3);
    h.get_by_label("Don't Save").click();
    h.run_steps(3);
    assert!(!folder.exists(), "closed without saving");
    assert_eq!(designator(&read(&file)), "A");
}

#[test]
fn discard_deletes_the_copy_and_later_keeps_it() {
    let file = killed("discard");
    let mut h = open(&file);
    h.get_by_label("Later").click();
    h.run_steps(3);
    assert!(h.query_by_label("Recover Documents").is_none());
    assert!(copy_path(&file).is_file());
    drop(h);
    let mut h = open(&file);
    h.get_by_label("Discard").click();
    h.run_steps(3);
    assert_eq!(said(&h, "Discarded the auto-saved copy of Sys.TrMbd"), 1);
    assert!(!copy_path(&file).exists());
    assert_eq!(designator(&read(&file)), "MB1");
}

#[test]
fn a_waiting_copy_is_neither_written_over_nor_put_over_new_changes() {
    let file = killed("newer");
    let mut h = open(&file);
    rename(&mut h, &file, "NEW");
    pass_interval(&mut h);
    assert_eq!(designator(&read(&copy_path(&file))), "PWR");
    h.get_by_label("Restore").click();
    h.run_steps(3);
    assert_eq!(said(&h, "Not restored – Sys.TrMbd was changed"), 1);
    let key = file.to_string_lossy().to_string();
    let doc = &h.state().assembly_docs[&key];
    assert_eq!(doc.assembly().boards().next().unwrap().designator, "NEW");
    assert_eq!(designator(&read(&file)), "MB1");
}

#[test]
fn an_equal_copy_goes_silently_and_a_damaged_one_is_named() {
    let file = sample("equal");
    let copy = copy_path(&file);
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::copy(&file, &copy).unwrap();
    let h = open(&file);
    assert!(h.query_by_label("Recover Documents").is_none());
    assert!(!copy.exists());
    drop(h);
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(&copy, "{ \"format\": ").unwrap();
    let h = open(&file);
    assert!(h.query_by_label("Recover Documents").is_none());
    assert_eq!(said(&h, "[Warning] The auto-saved copy "), 1);
    assert!(copy.is_file(), "kept");
}

#[test]
fn switched_off_writes_no_copy() {
    let file = sample("off");
    let mut h = open(&file);
    h.state_mut().autosave.prefs.autosave = false;
    rename(&mut h, &file, "PWR");
    pass_interval(&mut h);
    assert!(!copy_path(&file).exists());
}

/// A board project and an assembly in one folder: both copies are listed in one window, one Restore puts both back.
#[test]
fn a_project_and_an_assembly_in_one_folder_are_restored_together() {
    let file = killed("both");
    let dir = file.parent().unwrap();
    let prj = tr_io_refeda::sample::write_sample_project(dir).unwrap();
    let rec = copy_path(&file).parent().unwrap().to_path_buf();
    std::fs::copy(dir.join("Demo.PcbDoc"), rec.join("Demo.PcbDoc")).unwrap();
    std::fs::write(
        rec.join("recovery.json"),
        r#"{"version":1,"project":"Demo.PrjPcb","entries":[{"doc":"Demo.PcbDoc","file":"Demo.PcbDoc","saved_unix":1}]}"#,
    )
    .unwrap();
    let mut h = open(&file);
    h.state_mut().open_project(&prj).unwrap();
    h.run_steps(3);
    assert!(h.query_all_by_label("Demo.PcbDoc").next().is_some());
    h.get_by_label("Restore").click();
    h.run_steps(3);
    assert_eq!(said(&h, "Restored Demo.PcbDoc"), 1);
    assert_eq!(said(&h, "Restored Sys.TrMbd"), 1);
    assert_eq!(designator(&read(&file)), "PWR");
    assert!(!rec.join("recovery.json").exists());
}

/// A copy the user kept with Later, or one that cannot be read, outlives the copies and the saves of this session.
#[test]
fn a_kept_copy_survives_the_next_changes_and_saves() {
    for damaged in [false, true] {
        let file = killed(if damaged { "keptbad" } else { "kept" });
        let copy = copy_path(&file);
        if damaged {
            std::fs::write(&copy, "{ \"format\": ").unwrap();
        }
        let old = read(&copy);
        let key = file.to_string_lossy().to_string();
        for (name, kept) in [("NEW", "TrMbd.kept"), ("NEWER", "TrMbd.kept-2")] {
            let mut h = open(&file);
            if let Some(later) = h.query_by_label("Later") {
                later.click();
            }
            h.run_steps(3);
            rename(&mut h, &file, name);
            pass_interval(&mut h);
            assert_eq!(designator(&read(&copy)), name);
            assert_eq!(
                said(&h, "The earlier auto-saved copy of Sys.TrMbd is kept"),
                1
            );
            assert_eq!(read(&copy.with_extension(kept)), old);
            assert!(h.state_mut().save_assembly(&key));
            h.run_steps(3);
            assert!(
                !copy.exists(),
                "the copy of this session goes with the save"
            );
            assert_eq!(read(&copy.with_extension(kept)), old);
            drop(h);
            // the same copy left once more: the first kept one is not written over
            std::fs::write(&copy, &old).unwrap();
        }
    }
}

/// Restore writes into the file a link points to, the link stays.
#[cfg(unix)]
#[test]
fn restore_goes_through_a_link_to_the_assembly() {
    let file = killed("link");
    let real = file.with_file_name("Real.TrMbd");
    std::fs::rename(&file, &real).unwrap();
    std::os::unix::fs::symlink(&real, &file).unwrap();
    let mut h = open(&file);
    h.get_by_label("Restore").click();
    h.run_steps(3);
    assert_eq!(said(&h, "Restored Sys.TrMbd"), 1);
    assert!(std::fs::symlink_metadata(&file).unwrap().is_symlink());
    assert_eq!(designator(&read(&real)), "PWR");
}
