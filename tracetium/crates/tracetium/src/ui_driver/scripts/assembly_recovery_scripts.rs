//! The ui-scripts of auto save and recovery of a multi-board assembly (QUEUE Q-262).
use super::*;

/// The scripts of this module by name.
pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    match name {
        "autosave_assembly" => Some(copy_then_kill(arg)),
        "autosave_assembly_recover" => Some(recover(arg)),
        _ => None,
    }
}

fn sk(path: &str, s: Step) -> (String, Step) {
    (c(path), s)
}

fn folder(arg: &str) -> std::path::PathBuf {
    std::path::absolute(arg)
        .unwrap_or_else(|_| std::path::PathBuf::from(arg))
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default()
}

/// Tools › Preferences… auto save every 0.05 min, no project open; File › New › Multi-board Assembly… Rec; the board
/// project `main` is added (MB1) and not saved; Messages say that the assembly was auto-saved; the program is killed.
/// `autosave_assembly_recover` restores the copy (the test scripts read the files).
fn copy_then_kill(arg: &str) -> Vec<(String, Step)> {
    let dir = folder(arg);
    let mut v = vec![
        sk("settle", Step::Frames(10)),
        sk("Tools", Step::Click(c("Tools"))),
        sk("Tools › Preferences…", Step::Click(c("Preferences…"))),
        sk(
            "Preferences window",
            Step::WaitLabel(c("SYSTEM · AUTO SAVE"), 1),
        ),
        sk("minutes field", Step::ClickFieldRightOf(c("Every"))),
        sk("settle (field focused)", Step::Frames(3)),
        sk(
            "select all",
            Step::Key(egui::Key::A, egui::Modifiers::COMMAND),
        ),
        sk("type 0.05 (3 s)", Step::Type(c("0.05"))),
        sk("Preferences › OK", Step::Click(c("OK"))),
        sk(
            "Preferences closed",
            Step::WaitGone(c("SYSTEM · AUTO SAVE")),
        ),
    ];
    v.extend(assembly_scripts::new_assembly(&dir, "Rec"));
    v.extend(assembly_scripts::add_board(
        &dir,
        vec![sk(
            "empty block view › + Add Board Project…",
            Step::Click(c("+ Add Board Project…")),
        )],
        "MB1",
        "main",
    ));
    v.extend([
        sk(
            "Messages: the modified assembly was auto-saved",
            Step::WaitPrefix(c("Auto-saved 1 assembly (Rec.TrMbd)")),
        ),
        sk("kill the program (no normal end)", Step::Kill),
    ]);
    v
}

/// The second half: Rec.TrMbd opens without the board, Recover Documents offers the copy, Restore brings MB1 back and
/// the assembly is not modified.
fn recover(arg: &str) -> Vec<(String, Step)> {
    let file = folder(arg)
        .join("Rec")
        .join("Rec.TrMbd")
        .to_string_lossy()
        .into_owned();
    vec![
        sk("settle", Step::Frames(10)),
        sk("File", Step::Click(c("File"))),
        sk(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        sk("Open Project › path field", Step::ClickTextInput),
        sk("Open Project › type the .TrMbd path", Step::Type(file)),
        sk("Open Project › Open", Step::Click(c("Open"))),
        sk("Rec.TrMbd tab open", Step::WaitTab(c("Rec.TrMbd"))),
        sk(
            "Recover Documents offered",
            Step::WaitLabel(c("Recover Documents"), 1),
        ),
        sk("the copy is listed", Step::WaitContains(c("auto-saved"))),
        sk(
            "the saved file has no board",
            Step::WaitLabel(c("Boards (0)"), 1),
        ),
        sk("Recover Documents › Restore", Step::Click(c("Restore"))),
        sk(
            "Messages: restored",
            Step::WaitPrefix(c("Restored Rec.TrMbd from the auto-saved copy")),
        ),
        sk("window closed", Step::WaitGone(c("Recover Documents"))),
        sk(
            "the board is back in the table",
            Step::WaitLabel(c("Boards (1)"), 1),
        ),
        sk("block view: Block MB1", Step::WaitLabel(c("Block MB1"), 1)),
        sk("File", Step::Click(c("File"))),
        sk(
            "File › Save is disabled (nothing to save)",
            Step::WaitEnabled(c("Save  Ctrl+S"), false),
        ),
        sk(
            "close the menu (Escape)",
            Step::Key(egui::Key::Escape, egui::Modifiers::NONE),
        ),
        sk("settle", Step::Frames(3)),
    ]
}
