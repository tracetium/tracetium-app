//! Tools › Live Link to Fusion… (QUEUE Q-237): puts the Fusion add-in that comes with this program where Fusion finds
//! it, and says what to click there. The link itself is the add-in (`tools/mcad/tracetium_fusion_live`): it runs this
//! program with `--mcad-snapshot` after a save. Fusion is not touched otherwise; Remove takes the folder away again.

use std::path::{Path, PathBuf};

use crate::solidcraft_live::{open_buttons, Open};
use crate::toast::{Toast, ToastAction, ToastKind};
use crate::TracetiumApp;

/// The window.
pub const TITLE: &str = "Live Link to Fusion";
/// The item of the Tools and the Assembly menu.
pub const MENU_LABEL: &str = "Live Link to Fusion…";
/// What the menu item says under the pointer.
pub const MENU_HINT: &str =
    "Install the add-in that shows this board or assembly in a Fusion design and follows every save";
/// Puts the add-in where Fusion finds it.
pub const INSTALL: &str = "Install Add-In";
/// The same button when another version is there.
pub const UPDATE: &str = "Update Add-In";
/// Takes the add-in away again.
pub const REMOVE: &str = "Remove Add-In";
/// The state of an add-in that is there and of this version.
pub const INSTALLED: &str = "installed; Fusion starts it with its next start";

const NAME: &str = "tracetium_fusion_live";

/// The files of the add-in. Fusion wants the folder, the script and the manifest under one name.
const FILES: [(&str, &str); 3] = [
    (
        "link_core.py",
        include_str!("../../../tools/mcad/tracetium_fusion_live/link_core.py"),
    ),
    (
        "tracetium_fusion_live.manifest",
        include_str!("../../../tools/mcad/tracetium_fusion_live/tracetium_fusion_live.manifest"),
    ),
    (
        "tracetium_fusion_live.py",
        include_str!("../../../tools/mcad/tracetium_fusion_live/tracetium_fusion_live.py"),
    ),
];
/// Where the add-in looks for this program.
const SETTINGS: &str = "settings.json";

/// The folder of Autodesk for this user; `None`: no Fusion for this system. Its `FusionAddins` is the place for add-ins
/// that are not from the store of Autodesk, and Fusion always searches it when it starts ("Default Folders for Scripts
/// and Add-Ins" in <https://help.autodesk.com/cloudhelp/ENU/Fusion-360-API/files/WritingDebugging_UM.htm>).
/// `TRACETIUM_AUTODESK_DIR` replaces it in the tests of the installed program.
fn autodesk_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = var("TRACETIUM_AUTODESK_DIR") {
        return Some(dir);
    }
    if cfg!(windows) {
        Some(var("APPDATA")?.join("Autodesk"))
    } else if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library/Application Support/Autodesk"))
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Missing,
    /// From another version, or it looks for Tracetium somewhere else.
    Other,
    Installed,
}

fn settings(program: &str) -> String {
    serde_json::json!({ "program": program }).to_string()
}

fn state(folder: &Path, program: &str) -> State {
    let is = |name: &str, text: &str| {
        std::fs::read_to_string(folder.join(name)).is_ok_and(|t| t == text)
    };
    // the add-in writes the settings too, with other spaces
    let of = || {
        let text = std::fs::read_to_string(folder.join(SETTINGS)).ok()?;
        let kept: serde_json::Value = serde_json::from_str(&text).ok()?;
        Some(kept["program"].as_str()? == program)
    };
    if !folder.join(FILES[2].0).is_file() {
        State::Missing
    } else if FILES.iter().all(|(n, t)| is(n, t)) && of() == Some(true) {
        State::Installed
    } else {
        State::Other
    }
}

fn install(folder: &Path, program: &str) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let settings = settings(program);
    for (name, text) in FILES.iter().copied().chain([(SETTINGS, settings.as_str())]) {
        let file = folder.join(name);
        std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(())
}

/// Takes away what [`install`] and Python put there, and the folder when nothing else is in it.
fn remove(folder: &Path) -> Result<(), String> {
    for name in FILES.iter().map(|(n, _)| *n).chain([SETTINGS]) {
        match std::fs::remove_file(folder.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{}: {e}", folder.join(name).display()));
            }
            _ => {}
        }
    }
    let _ = std::fs::remove_dir_all(folder.join("__pycache__"));
    let _ = std::fs::remove_dir(folder);
    Ok(())
}

/// The window; what is installed is looked up when it opens and after a click.
#[derive(Default)]
pub struct FusionAddin {
    /// Whether the window is shown.
    pub open: bool,
    state: Option<State>,
}

impl TracetiumApp {
    /// The item of the Tools and the Assembly menu.
    pub(crate) fn fusion_addin_item(&mut self, ui: &mut egui::Ui) {
        if ui.button(MENU_LABEL).on_hover_text(MENU_HINT).clicked() {
            self.fusion = FusionAddin {
                open: true,
                state: None,
            };
            ui.close();
        }
    }

    pub(crate) fn fusion_addin_window(&mut self, ctx: &egui::Context) {
        if !self.fusion.open {
            return;
        }
        let document = self.mcad_front();
        let mut open = true;
        let mut done = None;
        let mut to_open = None;
        let shown = crate::dialog_window(ctx, TITLE)
            .open(&mut open)
            .collapsible(false)
            .default_size([560.0, 400.0])
            .show(ctx, |ui| {
                ui.label(
                    "An add-in in Fusion shows the boards of a project or assembly in the open design and changes \
                     them after every save here. It reads the project itself; no STEP file is exported by hand.",
                );
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Beta: it has not been tried in a running Fusion yet.",
                );
                ui.add_space(6.0);
                let Some(autodesk) = autodesk_dir() else {
                    ui.label("Fusion runs on Windows and macOS only, so there is nothing to install here.");
                    return;
                };
                let folder = autodesk.join("FusionAddins").join(NAME);
                let program = crate::mcp_guide::current().exe;
                let state = *self.fusion.state.get_or_insert_with(|| state(&folder, &program));
                done = addin(ui, &autodesk, &folder, &program, state);
                ui.add_space(6.0);
                to_open = steps(ui, document.as_deref());
            });
        crate::esc_closes(ctx, &shown, &mut open);
        self.fusion.open = open;
        if let Some(what) = to_open {
            self.open_from_window(what);
        }
        if let Some(r) = done {
            self.fusion.state = None;
            let (text, kind) = match &r {
                Ok(text) => (text.to_string(), ToastKind::Ok),
                Err(_) => (
                    "The Fusion add-in was not changed".to_string(),
                    ToastKind::Error,
                ),
            };
            self.toast =
                Some(Toast::new(text, kind).with_action("Show", ToastAction::ShowMessages));
            self.messages.push(r.map_or_else(
                |why| format!("[Error] Fusion add-in: {why}"),
                |text| format!("Fusion: {text}"),
            ));
        }
    }
}

/// The add-in and its buttons; the answer is what was done.
fn addin(
    ui: &mut egui::Ui,
    autodesk: &Path,
    folder: &Path,
    program: &str,
    state: State,
) -> Option<Result<&'static str, String>> {
    let mut done = None;
    ui.horizontal_wrapped(|ui| {
        ui.strong("Add-in");
        ui.label(match state {
            State::Missing => "not installed yet",
            State::Other => "installed, but from another version of Tracetium",
            State::Installed => INSTALLED,
        })
        .on_hover_text(folder.display().to_string());
    });
    if state == State::Missing && !autodesk.join("Autodesk Fusion 360").is_dir() {
        ui.label("Fusion was not found for this user. The add-in can be installed before it.");
    }
    ui.horizontal(|ui| {
        let put = match state {
            State::Missing => Some(INSTALL),
            State::Other => Some(UPDATE),
            State::Installed => None,
        };
        if put.is_some_and(|b| ui.button(b).clicked()) {
            done = Some(install(folder, program).map(|()| "the add-in is installed"));
        }
        if state != State::Missing && ui.button(REMOVE).clicked() {
            done = Some(remove(folder).map(|()| "the add-in is removed"));
        }
    });
    done
}

fn steps(ui: &mut egui::Ui, document: Option<&Path>) -> Option<Open> {
    let mut to_open = None;
    ui.strong("Then in Fusion");
    ui.label("1. Start Fusion again and open a design.");
    ui.label(
        "2. Choose Utilities › Add-Ins › Link Tracetium Boards… and pick the project or assembly:",
    );
    ui.horizontal(|ui| {
        let Some(doc) = document else {
            ui.label("Open it here to copy its path:");
            to_open = open_buttons(ui);
            return;
        };
        let text = doc.display().to_string();
        if ui
            .button("Copy Path")
            .on_hover_text("For the file dialog in Fusion")
            .clicked()
        {
            ui.ctx().copy_text(text.clone());
        }
        ui.add(egui::Label::new(text).truncate());
    });
    ui.label("3. Draw around the boards. After a save here they change in the design within a few seconds.");
    to_open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_add_in_is_put_there_and_taken_away() {
        let dir = std::env::temp_dir().join(format!("tr-fusion-addin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("FusionAddins").join(NAME);
        assert_eq!(state(&folder, "/a/tracetium"), State::Missing);
        install(&folder, "/a/tracetium").unwrap();
        assert_eq!(state(&folder, "/a/tracetium"), State::Installed);
        // as the add-in writes it
        let kept = "{\"program\": \"/a/tracetium\"}";
        std::fs::write(folder.join(SETTINGS), kept).unwrap();
        assert_eq!(state(&folder, "/a/tracetium"), State::Installed);
        // the program moved, or a file is an older one
        assert_eq!(state(&folder, "/b/tracetium"), State::Other);
        std::fs::write(folder.join("link_core.py"), "old").unwrap();
        assert_eq!(state(&folder, "/a/tracetium"), State::Other);
        install(&folder, "/a/tracetium").unwrap();
        assert_eq!(state(&folder, "/a/tracetium"), State::Installed);
        // a file of the user stays
        std::fs::write(folder.join("notes.txt"), "mine").unwrap();
        remove(&folder).unwrap();
        assert_eq!(state(&folder, "/a/tracetium"), State::Missing);
        assert!(folder.join("notes.txt").is_file());
        std::fs::remove_file(folder.join("notes.txt")).unwrap();
        remove(&folder).unwrap();
        assert!(!folder.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Fusion wants one name for the folder, the script and the manifest, and starts only what asks for it.
    #[test]
    fn the_add_in_is_named_and_started_as_fusion_wants_it() {
        for end in ["py", "manifest"] {
            assert!(FILES.iter().any(|(n, _)| *n == format!("{NAME}.{end}")));
        }
        let manifest: serde_json::Value = serde_json::from_str(FILES[1].1).unwrap();
        assert_eq!(manifest["runOnStartup"], true);
        assert_eq!(manifest["type"], "addin");
    }
}
