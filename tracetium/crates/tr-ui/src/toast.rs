//! Toasts (BRAND.md §5, Workspace v2): a short note at the bottom right after a user command finished, with an action –
//! "Gerber Files written · 14 files – Open folder", "DRC finished · 1 violation – Show". Severity glyph in its status
//! colour, the text, the action button and a close cross; the toast goes away by itself after a few seconds (not while
//! the pointer is on it). Only user commands make toasts – nothing runs by itself (D-049).

use egui::{Color32, RichText};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Ok,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToastAction {
    /// bring the Messages panel to the front (Messages tab)
    ShowMessages,
    /// open this folder in the system file manager
    OpenFolder(PathBuf),
    /// open Live Link to SolidCraft for this document
    SolidCraft(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    /// (button label, action)
    pub action: Option<(String, ToastAction)>,
    /// `egui` time of the first frame that showed it (set by [`show`])
    pub born: Option<f64>,
}

/// Seconds a toast stays (the design's 3.6 s plus time to reach the action button).
pub const LIFETIME_S: f64 = 6.0;

impl Toast {
    pub fn new(text: impl Into<String>, kind: ToastKind) -> Self {
        Toast {
            text: text.into(),
            kind,
            action: None,
            born: None,
        }
    }
    pub fn with_action(mut self, label: &str, action: ToastAction) -> Self {
        self.action = Some((label.to_string(), action));
        self
    }
}

/// Toast for a finished check: `<what> finished · <n> errors, <m> warnings` (or "no violations"), action Show.
pub fn check_finished(what: &str, errors: usize, warnings: usize) -> Toast {
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let (text, kind) = match (errors, warnings) {
        (0, 0) => (format!("{what} finished · no violations"), ToastKind::Ok),
        (0, w) => (
            format!("{what} finished · {}", plural(w, "warning")),
            ToastKind::Warning,
        ),
        (e, 0) => (
            format!("{what} finished · {}", plural(e, "error")),
            ToastKind::Error,
        ),
        (e, w) => (
            format!(
                "{what} finished · {}, {}",
                plural(e, "error"),
                plural(w, "warning")
            ),
            ToastKind::Error,
        ),
    };
    Toast::new(text, kind).with_action("Show", ToastAction::ShowMessages)
}

/// Toast for written output files: `<what> written · <n> files` + Open folder (the folder of the first file), or an
/// error toast with Show when nothing was written.
pub fn files_written(what: &str, files: &[PathBuf]) -> Toast {
    match files.first().and_then(|f| f.parent()) {
        Some(dir) => Toast::new(
            format!(
                "{what} written · {} file{}",
                files.len(),
                if files.len() == 1 { "" } else { "s" }
            ),
            ToastKind::Ok,
        )
        .with_action("Open folder", ToastAction::OpenFolder(dir.to_path_buf())),
        None => Toast::new(format!("{what}: nothing written"), ToastKind::Error)
            .with_action("Show", ToastAction::ShowMessages),
    }
}

/// `file://` URL of a folder (the system file manager opens it).
pub fn folder_url(dir: &std::path::Path) -> String {
    let s = dir.to_string_lossy().replace('\\', "/");
    let s = if s.starts_with('/') {
        s
    } else {
        format!("/{s}")
    };
    let mut out = String::from("file://");
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Draw the toast (if any) at the bottom right of `area`; returns the action the user clicked. Clears the toast when it
/// timed out, was closed or its action was used.
pub fn show(
    ctx: &egui::Context,
    area: egui::Rect,
    toast: &mut Option<Toast>,
) -> Option<ToastAction> {
    let t = toast.as_mut()?;
    let now = ctx.input(|i| i.time);
    let born = *t.born.get_or_insert(now);
    let pal = crate::theme::palette(ctx);
    let (col, glyph) = match t.kind {
        ToastKind::Ok => (pal.ok, "check"),
        ToastKind::Warning => (pal.wrn, "wrn"),
        ToastKind::Error => (pal.err, "err"),
    };
    let mut clicked = None;
    let mut close = false;
    let r = egui::Area::new(egui::Id::new("tr_toast"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .fixed_pos(area.right_bottom() - egui::vec2(16.0, 16.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(pal.bg2)
                .stroke(egui::Stroke::new(1.0, pal.ln2))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(12, 9))
                .shadow(egui::Shadow {
                    offset: [0, 4],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_black_alpha(90),
                })
                .show(ui, |ui| {
                    ui.set_min_width(280.0);
                    ui.horizontal(|ui| {
                        let (g, _) =
                            ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        crate::icons::paint(ui.painter(), g, glyph, col);
                        let l = ui.label(RichText::new(&t.text).color(pal.tx));
                        l.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Label,
                                true,
                                format!("Toast: {}", t.text),
                            )
                        });
                        if let Some((label, action)) = &t.action {
                            let b = ui.add(
                                egui::Button::new(RichText::new(label).color(pal.ac)).frame(false),
                            );
                            b.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    format!("Toast › {label}"),
                                )
                            });
                            if b.clicked() {
                                clicked = Some(action.clone());
                            }
                        }
                        let (x, xr) =
                            ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::click());
                        crate::icons::paint(
                            ui.painter(),
                            x.shrink(1.0),
                            "close",
                            if xr.hovered() { pal.tx } else { pal.tx3 },
                        );
                        xr.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Close toast")
                        });
                        if xr.clicked() {
                            close = true;
                        }
                    });
                });
        });
    let hovered = r.response.contains_pointer();
    if hovered {
        // keep it while the pointer rests on it
        t.born = Some(now);
    }
    let expired = !hovered && now - born > LIFETIME_S;
    if clicked.is_some() || close || expired {
        *toast = None;
    } else {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_texts() {
        assert_eq!(
            check_finished("ERC", 0, 0).text,
            "ERC finished · no violations"
        );
        assert_eq!(check_finished("ERC", 0, 0).kind, ToastKind::Ok);
        assert_eq!(check_finished("DRC", 1, 0).text, "DRC finished · 1 error");
        assert_eq!(
            check_finished("ERC", 2, 1).text,
            "ERC finished · 2 errors, 1 warning"
        );
        assert_eq!(check_finished("ERC", 0, 3).kind, ToastKind::Warning);
        assert_eq!(
            check_finished("ERC", 0, 3).action,
            Some(("Show".into(), ToastAction::ShowMessages))
        );
    }

    #[test]
    fn files_and_url() {
        let t = files_written(
            "Gerber Files",
            &[
                PathBuf::from("/a b/out/x.gtl"),
                PathBuf::from("/a b/out/x.gbl"),
            ],
        );
        assert_eq!(t.text, "Gerber Files written · 2 files");
        assert_eq!(
            t.action,
            Some((
                "Open folder".into(),
                ToastAction::OpenFolder(PathBuf::from("/a b/out"))
            ))
        );
        assert_eq!(files_written("BOM", &[]).kind, ToastKind::Error);
        assert_eq!(
            folder_url(std::path::Path::new("/a b/out")),
            "file:///a%20b/out"
        );
        assert_eq!(
            folder_url(std::path::Path::new("C:\\Users\\x\\Project Outputs")),
            "file:///C:/Users/x/Project%20Outputs"
        );
    }
}
