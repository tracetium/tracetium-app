//! Help › Connect an AI Assistant (MCP)… (also a Start page button): a quick guide that lets a chat assistant work
//! in Tracetium through MCP (docs/mcp.md). Every setup text is ready to copy and names the path of the running
//! executable, so the user never has to find it. The window only shows text and fills the clipboard: no network.

use std::path::PathBuf;

/// Window title (also the accessible name the tests look for).
pub const TITLE: &str = "Connect an AI Assistant (MCP)";

/// Help menu item that opens the window.
pub const MENU_LABEL: &str = "Connect an AI Assistant (MCP)…";

/// Start page button that opens the window (unlike the menu label, so a menu entry is never found twice).
pub const START_LABEL: &str = "Set Up an AI Assistant…";

/// A first request to try once the assistant is connected.
pub const EXAMPLE_PROMPT: &str =
    "Create a project named Ldo3v3, draw a 3.3 V regulator with two 0805 capacitors, \
     make the footprints with the footprint wizard, then route the board and run DRC.";

/// The ready-to-copy setup texts for one executable path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippets {
    /// The executable path as shown to the user (native separators).
    pub exe: String,
    /// One command line for Claude Code.
    pub claude_code: String,
    /// The `mcpServers` entry of Claude Desktop's `claude_desktop_config.json`.
    pub desktop_json: String,
    /// Command, arguments and transport for any other MCP client.
    pub other: String,
    /// A sentence for an assistant that can run commands and installs the server itself.
    pub self_install: String,
}

/// `exe` quoted for a command line. Windows: double quotes, which PowerShell and the Command Prompt both take – unless
/// the path holds a character one of them still reads inside them (`$`, a backtick, `%`, a typographic double quote);
/// then PowerShell's single quotes, where only single quotes (the typographic ones too) are special and are doubled.
/// Elsewhere: double quotes with the characters a POSIX shell still expands escaped.
fn quoted(exe: &str, windows: bool) -> String {
    if windows {
        if !exe.contains(['$', '`', '%', '\u{201c}', '\u{201d}', '\u{201e}']) {
            return format!("\"{exe}\"");
        }
        let mut s = String::from("'");
        for c in exe.chars() {
            if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
                s.push(c);
            }
            s.push(c);
        }
        s.push('\'');
        return s;
    }
    let mut s = String::with_capacity(exe.len() + 2);
    s.push('"');
    for c in exe.chars() {
        if matches!(c, '"' | '\\' | '$' | '`') {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('"');
    s
}

/// The setup texts for the executable `exe` (`windows`: the command line follows Windows quoting).
pub fn snippets(exe: &str, windows: bool) -> Snippets {
    let q = quoted(exe, windows);
    let entry = serde_json::json!({
        "mcpServers": { "tracetium": { "command": exe, "args": ["--mcp"] } }
    });
    let desktop_json = serde_json::to_string_pretty(&entry).unwrap_or_else(|_| String::from("{}"));
    Snippets {
        exe: exe.to_string(),
        claude_code: format!("claude mcp add --scope user tracetium -- {q} --mcp"),
        desktop_json,
        other: format!("Command:   {exe}\nArguments: --mcp\nTransport: stdio"),
        self_install: format!(
            "Add an MCP server named tracetium, for all my projects (user scope), that runs the program \
             {exe} with the single argument --mcp (stdio), then restart and call its get_status tool."
        ),
    }
}

/// The path a client can start later. Inside an AppImage the running executable lies in a mount folder (`APPDIR`) that
/// is gone once the program ends, so the AppImage file itself (`APPIMAGE`) is named. Both variables are inherited by
/// child processes, so they count only when `exe` really lies in that folder.
fn program_path(exe: PathBuf, appimage: Option<PathBuf>, appdir: Option<PathBuf>) -> PathBuf {
    match (appimage, appdir) {
        (Some(file), Some(dir))
            if file.is_absolute() && dir.is_absolute() && exe.starts_with(&dir) =>
        {
            file
        }
        _ => exe,
    }
}

/// The setup texts for the running program (`tracetium` from the PATH if the system cannot tell its path).
pub fn current() -> Snippets {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let exe = std::env::current_exe()
        .map(|p| {
            program_path(p, var("APPIMAGE"), var("APPDIR"))
                .display()
                .to_string()
        })
        .unwrap_or_else(|_| String::from("tracetium"));
    snippets(&exe, cfg!(windows))
}

/// One titled block: a short explanation, the read-only text and its Copy button.
fn block(ui: &mut egui::Ui, heading: &str, note: &str, text: &str, copy_name: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.strong(heading);
        let r = ui
            .button("Copy")
            .on_hover_text("Copy this text to the clipboard");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, copy_name));
        if r.clicked() {
            ui.ctx().copy_text(text.to_string());
        }
    });
    if !note.is_empty() {
        ui.label(note);
    }
    let mut shown = text;
    ui.add(
        egui::TextEdit::multiline(&mut shown)
            .code_editor()
            .desired_rows(1)
            .desired_width(f32::INFINITY),
    );
}

/// The guide window; `open` is cleared by × or Esc.
pub(crate) fn window(ui: &mut egui::Ui, open: &mut bool) {
    if !*open {
        return;
    }
    let s = current();
    let dlg = crate::dialog_window(ui.ctx(), TITLE)
        .open(open)
        .collapsible(false)
        .default_size([640.0, 560.0])
        .show(ui.ctx(), |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.label(
                    "A chat assistant can work in Tracetium through MCP (Model Context Protocol): its client starts \
                     Tracetium with --mcp in a window of its own and talks to it over standard input / output. \
                     Nothing listens on a network port; you watch every change in that window. Edits in an open \
                     document can be undone with Ctrl+Z; footprints and symbols written into a library are saved \
                     at once.",
                );
                ui.add_space(4.0);
                ui.label(format!("This program: {}", s.exe));
                ui.add_space(4.0);
                ui.strong("Three steps");
                ui.label("1. Copy the block for your assistant below.");
                ui.label("2. Paste it (command line or config file), then restart the assistant's app.");
                ui.label("3. Ask the assistant to do something in Tracetium, for example:");
                block(ui, "Example first request", "", EXAMPLE_PROMPT, "Copy example request");
                block(
                    ui,
                    "Claude Code",
                    if cfg!(windows) {
                        "Run this in PowerShell; it sets Tracetium up for all your projects:"
                    } else {
                        "Run this in a terminal; it sets Tracetium up for all your projects:"
                    },
                    &s.claude_code,
                    "Copy Claude Code command",
                );
                block(
                    ui,
                    "Claude Desktop",
                    "Settings › Developer › Edit Config opens claude_desktop_config.json (Windows: \
                     %APPDATA%\\Claude\\claude_desktop_config.json). Put this in it – if it already has \
                     \"mcpServers\", add only the \"tracetium\" entry – then restart Claude Desktop.",
                    &s.desktop_json,
                    "Copy Claude Desktop config",
                );
                block(
                    ui,
                    "Other MCP clients",
                    "Any client that starts a local server over stdio:",
                    &s.other,
                    "Copy command and arguments",
                );
                block(
                    ui,
                    "Let the assistant set it up",
                    "Paste this sentence into an assistant that can run commands on this computer:",
                    &s.self_install,
                    "Copy setup sentence",
                );
                ui.add_space(6.0);
                ui.label(
                    "New projects go into Documents/Tracetium/Projects; to allow another folder add \
                     --mcp-root <folder> after --mcp. The window title shows \"assistant connected\" while a \
                     client is attached.",
                );
                ui.label(
                    "Every tool the assistant can call is listed in docs/mcp.md of the Tracetium source \
                     repository.",
                );
            });
        });
    crate::esc_closes(ui.ctx(), &dlg, open);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_path_with_spaces_gives_valid_json_and_quoted_command() {
        let exe = r"C:\Program Files\Tracetium\tracetium.exe";
        let s = snippets(exe, true);
        assert_eq!(
            s.claude_code,
            r#"claude mcp add --scope user tracetium -- "C:\Program Files\Tracetium\tracetium.exe" --mcp"#
        );
        let v: serde_json::Value = serde_json::from_str(&s.desktop_json).expect("valid JSON");
        assert_eq!(v["mcpServers"]["tracetium"]["command"], exe);
        assert_eq!(v["mcpServers"]["tracetium"]["args"][0], "--mcp");
        assert!(s
            .desktop_json
            .contains(r"C:\\Program Files\\Tracetium\\tracetium.exe"));
        assert!(s.other.contains(exe) && s.other.contains("--mcp") && s.other.contains("stdio"));
        assert!(s.self_install.contains(
            r"runs the program C:\Program Files\Tracetium\tracetium.exe with the single argument --mcp (stdio)"
        ));
        assert!(s.self_install.contains("get_status"));
    }

    #[test]
    fn a_windows_path_stays_literal_in_powershell() {
        let cmd = |exe: &str| snippets(exe, true).claude_code;
        let head = "claude mcp add --scope user tracetium -- ";
        assert_eq!(
            cmd(r"C:\Apps $b\tracetium.exe"),
            format!(r"{head}'C:\Apps $b\tracetium.exe' --mcp")
        );
        assert_eq!(
            cmd(r"C:\it's `n 100%\tracetium.exe"),
            format!(r"{head}'C:\it''s `n 100%\tracetium.exe' --mcp")
        );
        // an apostrophe alone needs no change inside double quotes
        assert_eq!(
            cmd(r"C:\it's\tracetium.exe"),
            format!("{head}\"C:\\it's\\tracetium.exe\" --mcp")
        );
    }

    #[test]
    fn linux_path_is_quoted_and_kept_verbatim_in_json() {
        let exe = "/usr/bin/tracetium";
        let s = snippets(exe, false);
        assert_eq!(
            s.claude_code,
            r#"claude mcp add --scope user tracetium -- "/usr/bin/tracetium" --mcp"#
        );
        let v: serde_json::Value = serde_json::from_str(&s.desktop_json).expect("valid JSON");
        assert_eq!(v["mcpServers"]["tracetium"]["command"], exe);
        assert_eq!(s.exe, exe);
    }

    #[test]
    fn shell_characters_in_a_unix_path_are_escaped_for_the_command_line() {
        let s = snippets("/home/a $b/\"x\"/tracetium", false);
        assert_eq!(
            s.claude_code,
            r#"claude mcp add --scope user tracetium -- "/home/a \$b/\"x\"/tracetium" --mcp"#
        );
        let v: serde_json::Value = serde_json::from_str(&s.desktop_json).expect("valid JSON");
        assert_eq!(
            v["mcpServers"]["tracetium"]["command"],
            "/home/a $b/\"x\"/tracetium"
        );
    }

    #[test]
    #[cfg(unix)]
    fn an_appimage_is_named_instead_of_its_mount_folder() {
        let p = |s: &str| PathBuf::from(s);
        let file = p("/home/u/tracetium.AppImage");
        let dir = p("/tmp/.mount_tracet1");
        let inside = p("/tmp/.mount_tracet1/usr/bin/tracetium");
        let some = |x: &PathBuf| Some(x.clone());
        assert_eq!(program_path(inside.clone(), some(&file), some(&dir)), file);
        // variables inherited from another AppImage (a terminal, an editor) change nothing
        let installed = p("/usr/bin/tracetium");
        assert_eq!(
            program_path(installed.clone(), some(&file), some(&dir)),
            installed
        );
        assert_eq!(program_path(inside.clone(), None, some(&dir)), inside);
    }

    #[test]
    fn current_names_the_running_executable() {
        let exe = std::env::current_exe().expect("test binary path");
        assert_eq!(current().exe, exe.display().to_string());
    }
}
