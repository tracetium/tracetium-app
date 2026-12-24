//! Limits every tool obeys (spec R3 §5): where a tool may write, and when the application is waiting for the person
//! in front of it – a tool never answers a question for the user.

use std::path::{Component, Path, PathBuf};
use tr_ui::TracetiumApp;

/// Largest page of a list a tool returns.
pub const MAX_LIMIT: u64 = 1000;

/// What the application is waiting for the user to finish, or `None` when a tool may change documents now:
/// an open question or window, a placement / routing tool in progress, a running batch check.
pub fn waiting_for_user(app: &TracetiumApp) -> Option<String> {
    let w = |s: &str| Some(s.to_string());
    if app.close_prompt.is_some() {
        return w("the question about unsaved changes (Save / Don't Save / Cancel)");
    }
    if app.unapplied_ask.is_some() {
        return w("the question about windows with unapplied changes (Discard Changes / Cancel)");
    }
    if app.recover.is_some() {
        return w("the Recover Documents window");
    }
    if matches!(app.ws_ask, Some(tr_ui::wslink::WsAsk::Save(_))) {
        return w("the warning about a project linked to a Workspace (Save Anyway / Cancel)");
    }
    if app.new_project.is_some() {
        return w("the Create Project window");
    }
    if app.save_as.is_some() {
        return w("the Save As window");
    }
    if app.add_existing.is_some() {
        return w("the Add Existing to Project window");
    }
    if app.annotate.is_some() || app.annotate_confirm.is_some() {
        return w("the Annotate window");
    }
    if app.annotate_eco.is_some() {
        return w("the Engineering Change Order window of the annotation");
    }
    if app.sheet_numbering.is_some() {
        return w("the Sheet Numbering For Project window");
    }
    if app.project_options.is_some() {
        return w("the Project Options window");
    }
    if app.eco.is_some() {
        return w("the Engineering Change Order window");
    }
    if app.differences.is_some() || app.differences_choose.is_some() {
        return w("the Differences window");
    }
    if app.complinks.is_some() {
        return w("the Edit Component Links window");
    }
    if app.rules_editor.is_some() {
        return w("the PCB Rules and Constraints Editor");
    }
    if app.drc_dialog.is_some() {
        return w("the Design Rule Checker window");
    }
    if app.drc_run.is_some() {
        return w("the running design rule check");
    }
    if app.grid_editor.is_some() || app.snap_grid_dialog.is_some() || app.grid_delete.is_some() {
        return w("a grid window");
    }
    if app.prefs_edit.is_some() {
        return w("the Preferences window");
    }
    if app.fp_wizard.is_some() {
        return w("the Footprint Wizard");
    }
    if app.matched.is_some() {
        return w("the Matched Lengths window");
    }
    if app.paste_special.is_some() {
        return w("the Paste Special window");
    }
    if app.show_place_part || app.kicad_part.is_some() {
        return w("the Place Part window");
    }
    if app.palette_is_open() {
        return w("the command palette");
    }
    if app.route.is_some() || app.tune.is_some() || app.pair.is_some() || app.drag_route.is_some() {
        return w("an interactive routing session");
    }
    if let Some(t) = &app.tool {
        return Some(format!("the placement tool {} (Esc ends it)", t.name()));
    }
    if let Some(p) = &app.project {
        if p.sheets
            .values()
            .any(|e| matches!(e, Ok(ed) if ed.dragging()))
            || p.boards
                .values()
                .any(|b| matches!(b, Ok(lb) if lb.ed.dragging()))
        {
            return w("a drag in progress");
        }
    }
    None
}

/// A file name without any folder part, as the first save of a new document takes it: no separators, no `..`, no
/// drive or root, not empty, no control characters.
pub fn bare_file_name(name: &str) -> Result<&str, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("the file name is empty".into());
    }
    if n.contains(['/', '\\', ':']) || n == "." || n == ".." || n.chars().any(char::is_control) {
        return Err(format!(
            "{n:?} is not a plain file name – documents are saved in the project folder, give the name only"
        ));
    }
    Ok(n)
}

/// `target` (absolute or relative to `folder`) resolved, and refused unless it lies inside `folder`. Symbolic links
/// are followed for the part that exists; `..` never leaves the folder. The file itself need not exist yet.
pub fn inside_folder(folder: &Path, target: &Path) -> Result<PathBuf, String> {
    let root = folder
        .canonicalize()
        .map_err(|_| format!("the project folder {} does not exist", folder.display()))?;
    let joined = if target.is_absolute() {
        target.to_path_buf()
    } else {
        root.join(target)
    };
    // resolve the longest existing ancestor (follows links), then apply the rest lexically
    let mut existing = joined.clone();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let resolved = loop {
        match existing.canonicalize() {
            Ok(c) => break c,
            Err(_) => {
                let Some(name) = existing.file_name().map(|n| n.to_os_string()) else {
                    return Err(outside(target));
                };
                rest.push(name);
                if !existing.pop() {
                    return Err(outside(target));
                }
            }
        }
    };
    let mut out = resolved;
    for r in rest.iter().rev() {
        out.push(r);
    }
    if out.components().any(|c| matches!(c, Component::ParentDir)) || !out.starts_with(&root) {
        return Err(outside(target));
    }
    Ok(out)
}

fn outside(target: &Path) -> String {
    format!(
        "{} is outside the open project's folder – tools write only inside it",
        target.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tr-mcp-safety-{name}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d
    }

    #[test]
    fn bare_names_only() {
        assert_eq!(bare_file_name(" Main.SchDoc "), Ok("Main.SchDoc"));
        for bad in [
            "",
            "  ",
            "a/b.SchDoc",
            "..\\x.SchDoc",
            "..",
            "C:x.SchDoc",
            "a\nb",
        ] {
            assert!(bare_file_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn inside_and_outside() {
        let root = temp("inside");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        let c = root.canonicalize().unwrap();
        assert_eq!(
            inside_folder(&root, Path::new("New.SchDoc")).unwrap(),
            c.join("New.SchDoc")
        );
        assert_eq!(
            inside_folder(&root, Path::new("sub/deeper/x.txt")).unwrap(),
            c.join("sub").join("deeper").join("x.txt")
        );
        assert_eq!(
            inside_folder(&root, &c.join("sub").join("a.PcbDoc")).unwrap(),
            c.join("sub").join("a.PcbDoc")
        );
        for bad in ["../x.SchDoc", "sub/../../x.SchDoc", "missing/../../x"] {
            let e = inside_folder(&root, Path::new(bad)).unwrap_err();
            assert!(
                e.contains("outside the open project's folder"),
                "{bad}: {e}"
            );
        }
        let other = temp("other");
        assert!(inside_folder(&root, &other.join("x.SchDoc")).is_err());
        assert!(inside_folder(&root.join("nope"), Path::new("x")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_refused() {
        let root = temp("link");
        let other = temp("link-target");
        let link = root.join("out");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&other, &link).unwrap();
        assert!(inside_folder(&root, Path::new("out/x.SchDoc")).is_err());
    }
}
