//! QUEUE Q-232 ph4 (spec §3.8): tool windows as native windows.
//!
//! [`crate::dialog_window`] returns a [`ToolWindow`] – the subset of `egui::Window`'s builder its callers use – whose
//! `show` opens a native window of its own (an immediate viewport: same `&mut` state as the caller, no second code
//! path). Where the backend embeds viewports (kittest, a platform without multi-window) or native tool windows are
//! switched off (the UI driver's existing scripts, [`set_native`]), it is the old in-app `egui::Window`, unchanged.
//! Blocking prompts never become native ([`crate::prompt_window`]): a question on another monitor is missed.

/// Memory keys (temporary data of the main context).
const NATIVE: &str = "tr_tool_native";
const HOOK: &str = "tr_window_hook";
const FRAME: &str = "tr_tool_windows_frame";
const LAST: &str = "tr_tool_windows_last";

/// Size of a native tool window whose caller gave none (logical points).
const DEFAULT_SIZE: egui::Vec2 = egui::vec2(420.0, 320.0);

/// A viewport builder hook (the test window's no-focus settings, `TracetiumApp::window_hook`).
pub type WindowHook = fn(egui::ViewportBuilder) -> egui::ViewportBuilder;

/// Start of a main-window frame: whether tool windows are native, the builder hook, and the tool windows drawn in
/// the previous frame become [`tool_windows`].
pub fn begin_frame(ctx: &egui::Context, native: bool, hook: Option<WindowHook>) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new(NATIVE), native);
        match hook {
            Some(h) => {
                d.insert_temp(egui::Id::new(HOOK), h);
            }
            None => d.remove::<WindowHook>(egui::Id::new(HOOK)),
        }
        let drawn: Vec<(String, egui::ViewportId)> =
            d.get_temp(egui::Id::new(FRAME)).unwrap_or_default();
        d.insert_temp(egui::Id::new(LAST), drawn);
        d.remove::<Vec<(String, egui::ViewportId)>>(egui::Id::new(FRAME));
    });
}

/// The native tool windows open in the last complete frame: title, viewport.
pub fn tool_windows(ctx: &egui::Context) -> Vec<(String, egui::ViewportId)> {
    ctx.data(|d| d.get_temp(egui::Id::new(LAST)))
        .unwrap_or_default()
}

/// Tool windows are native in this frame: the backend has native windows and the app did not switch them off.
fn native(ctx: &egui::Context) -> bool {
    !ctx.embed_viewports()
        && ctx
            .data(|d| d.get_temp::<bool>(egui::Id::new(NATIVE)))
            .unwrap_or(false)
}

/// The viewport of a native tool window (its window id, else its title).
pub fn viewport_of(key: egui::Id) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("tr-tool", key))
}

/// Builder of a tool window: an `egui::Window` (in-app fallback) plus what a native window needs.
pub struct ToolWindow<'a> {
    win: egui::Window<'a>,
    title: String,
    key: egui::Id,
    open: Option<&'a mut bool>,
    size: egui::Vec2,
    resizable: bool,
}

impl<'a> ToolWindow<'a> {
    pub fn new(win: egui::Window<'a>, title: String) -> Self {
        ToolWindow {
            win,
            key: egui::Id::new(&title),
            title,
            open: None,
            size: egui::Vec2::ZERO,
            resizable: true,
        }
    }
    pub fn id(mut self, id: egui::Id) -> Self {
        self.win = self.win.id(id);
        self.key = id;
        self
    }
    pub fn open(mut self, open: &'a mut bool) -> Self {
        self.open = Some(open);
        self
    }
    pub fn collapsible(mut self, collapsible: bool) -> Self {
        self.win = self.win.collapsible(collapsible);
        self
    }
    pub fn resizable(mut self, resizable: impl Into<egui::Vec2b>) -> Self {
        let r: egui::Vec2b = resizable.into();
        self.resizable = r.any();
        self.win = self.win.resizable(r);
        self
    }
    pub fn default_pos(mut self, pos: impl Into<egui::Pos2>) -> Self {
        self.win = self.win.default_pos(pos);
        self
    }
    pub fn anchor(mut self, align: egui::Align2, offset: impl Into<egui::Vec2>) -> Self {
        self.win = self.win.anchor(align, offset);
        self
    }
    pub fn default_width(mut self, w: f32) -> Self {
        self.size.x = w;
        self.win = self.win.default_width(w);
        self
    }
    pub fn default_height(mut self, h: f32) -> Self {
        self.size.y = h;
        self.win = self.win.default_height(h);
        self
    }
    pub fn default_size(mut self, size: impl Into<egui::Vec2>) -> Self {
        let s: egui::Vec2 = size.into();
        self.size = s;
        self.win = self.win.default_size(s);
        self
    }
    pub fn min_width(mut self, w: f32) -> Self {
        self.size.x = self.size.x.max(w);
        self.win = self.win.min_width(w);
        self
    }
    pub fn max_height(mut self, h: f32) -> Self {
        self.win = self.win.max_height(h);
        self
    }

    /// Show the window: native where possible, else the in-app window. Same result type as `egui::Window::show`;
    /// in a native window the response is that window's (background) panel – [`crate::esc_closes`] leaves it alone,
    /// Esc and the window's × close it here.
    pub fn show<R>(
        self,
        ctx: &egui::Context,
        add: impl FnOnce(&mut egui::Ui) -> R,
    ) -> Option<egui::InnerResponse<Option<R>>> {
        let ToolWindow {
            win,
            title,
            key,
            open,
            size,
            resizable,
        } = self;
        if !native(ctx) {
            let win = match open {
                Some(o) => win.open(o),
                None => win,
            };
            return win.show(ctx, add);
        }
        let vid = viewport_of(key);
        let seen = egui::Id::new(("tr_tool_seen", vid));
        if open.as_ref().is_some_and(|o| !**o) {
            // opened again later: placed and sized like a new window
            ctx.data_mut(|d| d.remove::<u32>(seen));
            return None;
        }
        let shown_before: Option<u32> = ctx.data(|d| d.get_temp(seen));
        let start = egui::vec2(
            if size.x > 0.0 { size.x } else { DEFAULT_SIZE.x },
            if size.y > 0.0 { size.y } else { DEFAULT_SIZE.y },
        );
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title.clone())
            .with_window_level(egui::WindowLevel::Normal)
            .with_resizable(resizable);
        if shown_before.is_none() {
            builder = builder.with_inner_size(start);
            // first frame: near the main window's top left corner (the menu path has no pointer position)
            if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                builder = builder.with_position(r.min + egui::vec2(80.0, 80.0));
            }
        }
        if let Some(h) = ctx.data(|d| d.get_temp::<WindowHook>(egui::Id::new(HOOK))) {
            builder = h(builder);
        }
        let mut add = Some(add);
        let (resp, close) = ctx.show_viewport_immediate(vid, builder, |ui, class| {
            if class == egui::ViewportClass::EmbeddedWindow {
                // a backend without native windows: egui already put the viewport into an in-app window
                let r = add.take().map(|f| f(ui));
                return (egui::InnerResponse::new(r, ui.response()), false);
            }
            let panel = egui::CentralPanel::default().show(ui, |ui| {
                let r = add.take().map(|f| f(ui));
                (r, ui.min_rect().size())
            });
            let (inner, used) = panel.inner;
            let esc = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            let close = ui.input(|i| i.viewport().close_requested());
            // a window whose caller gave no height (or that may not be resized) takes its content's height in its
            // first frames – a native window does not size itself to its content like an in-app window
            let frames = shown_before.unwrap_or(0);
            if (size.y <= 0.0 && frames < 3) || !resizable {
                let want = egui::vec2(start.x.max(used.x + 16.0), used.y + 16.0);
                let now = ui.input(|i| i.viewport().inner_rect.map(|r| r.size()));
                if now.is_none_or(|n| (n - want).length() > 1.5) {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::InnerSize(want));
                }
            }
            (
                egui::InnerResponse::new(inner, panel.response),
                esc || close,
            )
        });
        ctx.data_mut(|d| {
            d.insert_temp(seen, shown_before.unwrap_or(0).saturating_add(1));
            let mut v: Vec<(String, egui::ViewportId)> =
                d.get_temp(egui::Id::new(FRAME)).unwrap_or_default();
            v.push((title, vid));
            d.insert_temp(egui::Id::new(FRAME), v);
        });
        if close {
            match open {
                Some(o) => {
                    *o = false;
                    ctx.data_mut(|d| d.remove::<u32>(seen));
                }
                // the caller closes it with its own buttons only: the window stays
                None => ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::CancelClose),
            }
        }
        Some(resp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame; the font atlas upload is dropped on purpose (no renderer here).
    fn frame(ctx: &egui::Context, f: impl FnMut(&mut egui::Ui)) {
        let mut out = ctx.run_ui(egui::RawInput::default(), f);
        out.textures_delta.clear();
    }

    #[test]
    fn embedded_backend_keeps_the_in_app_window() {
        // kittest-like context: viewports are embedded, so even with native tool windows switched on the window is
        // the old egui::Window and no native tool window is registered
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(true);
        let mut open = true;
        let mut drawn = false;
        frame(&ctx, |ui| {
            begin_frame(ui.ctx(), true, None);
            let r = ToolWindow::new(egui::Window::new("Tool"), "Tool".into())
                .open(&mut open)
                .show(ui.ctx(), |_| drawn = true);
            assert!(r.is_some());
        });
        assert!(drawn);
        frame(&ctx, |ui| {
            begin_frame(ui.ctx(), true, None);
        });
        assert!(tool_windows(&ctx).is_empty());
    }

    #[test]
    fn closed_window_is_not_drawn() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let mut open = false;
        let mut drawn = false;
        frame(&ctx, |ui| {
            begin_frame(ui.ctx(), true, None);
            let r = ToolWindow::new(egui::Window::new("Tool"), "Tool".into())
                .open(&mut open)
                .show(ui.ctx(), |_| drawn = true);
            assert!(r.is_none());
        });
        assert!(!drawn);
    }

    #[test]
    fn native_window_is_registered_for_the_next_frame() {
        // a context that is not embedding viewports (here without a native backend, so egui draws it embedded after
        // all) runs the tool window's content once and lists the window for the next frame
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let mut open = true;
        let mut drawn = 0;
        frame(&ctx, |ui| {
            begin_frame(ui.ctx(), true, None);
            ToolWindow::new(egui::Window::new("Tool"), "Tool".into())
                .default_width(300.0)
                .open(&mut open)
                .show(ui.ctx(), |_| drawn += 1);
        });
        assert_eq!(drawn, 1);
        frame(&ctx, |ui| {
            begin_frame(ui.ctx(), true, None);
        });
        let list = tool_windows(&ctx);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0, "Tool");
        assert_eq!(list[0].1, viewport_of(egui::Id::new("Tool")));
    }
}
