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
const RAISE: &str = "tr_tool_windows_raise";

/// Size of a native tool window whose caller gave none (logical points).
const DEFAULT_SIZE: egui::Vec2 = egui::vec2(420.0, 320.0);

/// Room left free on the monitor for a taskbar or dock when a tool window is made smaller to fit (logical points).
const TASKBAR: f32 = 48.0;

/// Least inner size of a native tool window that can be resized (logical points).
const MIN_SIZE: egui::Vec2 = egui::vec2(160.0, 160.0);

/// Size and place of a new native tool window that wants the inner size `want`: never larger than the monitor (the
/// buttons at the bottom of a taller window lie off the screen, e.g. at 150 % scaling on a 1366×768 monitor), near
/// the top left corner of the main window `main` and moved back inside it as far as it fits. `frame` = what the
/// window manager adds around a window. The place is taken from the main window, not from the monitor, whose origin
/// is not known here.
fn fitted(
    want: egui::Vec2,
    main: egui::Rect,
    frame: egui::Vec2,
    monitor: Option<egui::Vec2>,
) -> (egui::Vec2, egui::Pos2) {
    let size = match monitor {
        Some(m) if m.x > 0.0 && m.y > 0.0 => {
            let room = m - frame - egui::vec2(0.0, TASKBAR);
            want.min(room.max(MIN_SIZE))
        }
        _ => want,
    };
    let last = main.max - size - frame;
    let at = (main.min + egui::vec2(80.0, 80.0)).min(last);
    (size, at.max(main.min))
}

/// Both margins of a native tool window's panel together (`CentralPanel` leaves 8 points on every side).
const MARGINS: f32 = 16.0;

/// How many frames in a row a native tool window may ask for more height. A list with a largest height gets there in
/// far fewer; content that always asks for more than it has stops here.
const MOST_GROWTH: u32 = 40;

/// What a native tool window keeps from frame to frame while it is open.
#[derive(Clone, Copy, Default)]
struct Shown {
    /// Frames drawn since it opened.
    frames: u32,
    /// Times in a row it asked for more height without fitting yet, and the height it asked for last.
    grown: u32,
    asked: f32,
}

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
        // a request lives until the end of the next frame: a command may run after this frame's windows were drawn
        let mut asked: Vec<(String, u32)> = d.get_temp(egui::Id::new(RAISE)).unwrap_or_default();
        asked.retain_mut(|(_, age)| {
            *age += 1;
            *age < 2
        });
        d.insert_temp(egui::Id::new(RAISE), asked);
    });
}

/// A command wants the tool window whose title starts with `title`: one that is open already comes to the front when
/// it is drawn next (it may be behind the main window, where the command would seem to do nothing). A window that
/// opens now is in front anyway.
pub fn raise(ctx: &egui::Context, title: &str) {
    ctx.data_mut(|d| {
        let asked: &mut Vec<(String, u32)> = d.get_temp_mut_or_default(egui::Id::new(RAISE));
        asked.push((title.to_string(), 0));
    });
    ctx.request_repaint();
}

/// Takes the requests of [`raise`] that mean the window `title`.
fn take_raise(ctx: &egui::Context, title: &str) -> bool {
    ctx.data_mut(|d| {
        let asked: &mut Vec<(String, u32)> = d.get_temp_mut_or_default(egui::Id::new(RAISE));
        let all = asked.len();
        asked.retain(|(t, _)| !title.starts_with(t.as_str()));
        asked.len() < all
    })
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

impl Shown {
    /// The height to ask for when the content needs `need` and the window is `now` high (`screen` = the most it may
    /// take). `None` = leave it as it is.
    fn grow(&mut self, now: f32, need: f32, screen: Option<f32>) -> Option<f32> {
        if need <= now + 1.5 {
            self.grown = 0;
            return None;
        }
        let want = need.min(screen.unwrap_or(need)).max(now);
        // the window system answers some frames later: the same wish again is not counted
        if (want - self.asked).abs() > 1.5 || self.grown == 0 {
            if self.grown >= MOST_GROWTH {
                return None;
            }
            self.grown += 1;
            self.asked = want;
        }
        (want > now + 1.5).then_some(want)
    }
}

/// Builder of a tool window: an `egui::Window` (in-app fallback) plus what a native window needs.
pub struct ToolWindow<'a> {
    win: egui::Window<'a>,
    title: String,
    key: egui::Id,
    /// Id of the in-app window (egui makes it from the title as an `Option`, so it is not `key`).
    area: egui::Id,
    open: Option<&'a mut bool>,
    size: egui::Vec2,
    min_width: f32,
    resizable: bool,
}

impl<'a> ToolWindow<'a> {
    pub fn new(win: egui::Window<'a>, title: String) -> Self {
        ToolWindow {
            win,
            key: egui::Id::new(&title),
            area: egui::Id::new(Some(title.as_str())),
            title,
            open: None,
            size: egui::Vec2::ZERO,
            min_width: 0.0,
            resizable: true,
        }
    }
    pub fn id(mut self, id: egui::Id) -> Self {
        self.win = self.win.id(id);
        self.key = id;
        self.area = id;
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
        self.min_width = w;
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
            area,
            open,
            size,
            min_width,
            resizable,
        } = self;
        let raise = take_raise(ctx, &title);
        if !native(ctx) {
            if raise {
                ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, area));
            }
            let win = match open {
                Some(o) => win.open(o),
                None => win,
            };
            return win.show(ctx, add);
        }
        if open.as_ref().is_some_and(|o| !**o) {
            return None;
        }
        let vid = viewport_of(key);
        let state = egui::Id::new(("tr_tool_shown", vid));
        // not drawn in the last frame = the window opens now, however it was closed before (×, Esc or a button of its
        // own): egui has dropped the native window, the new one needs its place and size again
        let was_open = tool_windows(ctx).iter().any(|(_, v)| *v == vid);
        let before: Option<Shown> = ctx.data(|d| d.get_temp(state)).filter(|_| was_open);
        if raise && before.is_some() {
            ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Focus);
        }
        let mut shown = before.unwrap_or_default();
        let start = egui::vec2(
            if size.x > 0.0 { size.x } else { DEFAULT_SIZE.x },
            if size.y > 0.0 { size.y } else { DEFAULT_SIZE.y },
        );
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title.clone())
            .with_window_level(egui::WindowLevel::Normal)
            .with_resizable(resizable);
        if before.is_none() {
            // first frame: near the main window's top left corner (the menu path has no pointer position)
            let (outer, inner, monitor) = ctx.input(|i| {
                let v = i.viewport();
                (v.outer_rect, v.inner_rect, v.monitor_size)
            });
            let main = outer.unwrap_or(egui::Rect::ZERO);
            let frame = inner.map_or(egui::Vec2::ZERO, |i| main.size() - i.size());
            let (size, at) = fitted(start, main, frame.max(egui::Vec2::ZERO), monitor);
            builder = builder.with_inner_size(size);
            if min_width > 0.0 && resizable {
                let least = egui::vec2(min_width, MIN_SIZE.y);
                builder = builder.with_min_inner_size(least.min(size));
            }
            if outer.is_some() {
                builder = builder.with_position(at);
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
            let need = used.y + MARGINS;
            let now = ui.input(|i| i.viewport().inner_rect.map(|r| r.size()));
            let want = if (size.y <= 0.0 && shown.frames < 3) || !resizable {
                Some(egui::vec2(start.x.max(used.x + MARGINS), need))
            } else if size.y > 0.0 {
                // the caller gave the height: its content fits itself to the window
                None
            } else {
                // later it only grows, like an in-app window: what no longer fits (a list that got its space, a line
                // that came in) would push the buttons at the bottom out of the window
                let screen = ui.input(|i| i.viewport().monitor_size.map(|m| m.y * 0.9));
                now.and_then(|n| shown.grow(n.y, need, screen).map(|h| egui::vec2(n.x, h)))
            };
            if let Some(want) = want {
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
            shown.frames = shown.frames.saturating_add(1);
            d.insert_temp(state, shown);
            let mut v: Vec<(String, egui::ViewportId)> =
                d.get_temp(egui::Id::new(FRAME)).unwrap_or_default();
            v.push((title, vid));
            d.insert_temp(egui::Id::new(FRAME), v);
        });
        if close {
            match open {
                Some(o) => *o = false,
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
    fn a_new_window_fits_the_monitor_and_stays_inside_the_main_window() {
        let main = |x: f32, y: f32, w: f32, h: f32| {
            egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
        };
        let (want, frame) = (egui::vec2(900.0, 520.0), egui::vec2(2.0, 24.0));
        // room for all of it: as asked, near the corner
        let monitor = Some(egui::vec2(1920.0, 1080.0));
        let got = fitted(want, main(100.0, 50.0, 1280.0, 800.0), frame, monitor);
        assert_eq!(got, (want, egui::pos2(180.0, 130.0)));
        // 1366×768 with the main window maximized above a taskbar of 40 pixels
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let m = egui::vec2(1366.0, 768.0) / scale;
            let work = main(0.0, 0.0, m.x, m.y - 40.0 / scale);
            let (size, at) = fitted(want, work, frame, Some(m));
            assert!(size.x <= want.x && size.y <= want.y);
            let outer = egui::Rect::from_min_size(at, size + frame);
            assert!(work.contains_rect(outer), "{scale}: {outer:?} in {work:?}");
        }
        // a main window on a second monitor keeps the tool window there
        let right = main(1920.0, 0.0, 1366.0, 728.0);
        let (_, at) = fitted(want, right, frame, Some(egui::vec2(1366.0, 768.0)));
        assert!(right.contains(at));
        // the size of the monitor is not known
        assert_eq!(fitted(want, right, frame, None).0, want);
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

    /// Frames of an open window; `raised` = a command asked for it before the frame. Returns the viewport commands.
    fn commands(ctx: &egui::Context, open: &mut bool, raised: bool) -> Vec<egui::ViewportCommand> {
        // a backend with native windows: every immediate viewport runs a pass of its own
        egui::Context::set_immediate_viewport_renderer(|ctx, v| {
            let mut input = egui::RawInput {
                viewport_id: v.ids.this,
                ..Default::default()
            };
            input.viewports.insert(v.ids.this, Default::default());
            let mut draw = v.viewport_ui_cb;
            let mut out = ctx.run_ui(input, |ui| draw(ui));
            out.textures_delta.clear();
        });
        if raised {
            raise(ctx, "Tool");
        }
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            begin_frame(ui.ctx(), true, None);
            ToolWindow::new(egui::Window::new("Tool"), "Tool – A".into())
                .open(open)
                .show(ui.ctx(), |_| ());
        });
        out.textures_delta.clear();
        let vid = viewport_of(egui::Id::new("Tool – A"));
        out.viewport_output
            .get(&vid)
            .map(|v| v.commands.clone())
            .unwrap_or_default()
    }

    #[test]
    fn a_command_brings_its_open_window_to_the_front() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let focus = |c: &[egui::ViewportCommand]| c.contains(&egui::ViewportCommand::Focus);
        let mut open = true;
        // it opens: in front anyway
        assert!(!focus(&commands(&ctx, &mut open, true)));
        assert!(!focus(&commands(&ctx, &mut open, false)));
        // the command again
        assert!(focus(&commands(&ctx, &mut open, true)));
        assert!(!focus(&commands(&ctx, &mut open, false)));
    }

    #[test]
    fn a_window_closed_by_its_own_button_opens_like_a_new_one() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let state = egui::Id::new(("tr_tool_shown", viewport_of(egui::Id::new("Tool – A"))));
        let frames = || ctx.data(|d| d.get_temp::<Shown>(state)).unwrap().frames;
        let mut open = true;
        for _ in 0..5 {
            commands(&ctx, &mut open, false);
        }
        assert_eq!(frames(), 5);
        // closed by OK: the caller stops calling `show`, nobody clears anything
        frame(&ctx, |ui| begin_frame(ui.ctx(), true, None));
        frame(&ctx, |ui| begin_frame(ui.ctx(), true, None));
        commands(&ctx, &mut open, false);
        assert_eq!(frames(), 1);
    }

    #[test]
    fn a_window_grows_until_its_buttons_fit() {
        // a list of at most 380 points over a footer of 60, in a window that starts 320 high
        let (mut s, mut h) = (Shown::default(), 320.0_f32);
        for _ in 0..30 {
            let need = MARGINS + (h - MARGINS).min(380.0) + 60.0;
            h = s.grow(h, need, Some(900.0)).unwrap_or(h);
        }
        assert_eq!(h, MARGINS + 380.0 + 60.0);
        // a line comes in
        assert_eq!(s.grow(h, h + 20.0, Some(900.0)), Some(h + 20.0));
        // never higher than the screen allows, and content that always wants more comes to an end
        assert_eq!(s.grow(800.0, 2000.0, Some(900.0)), Some(900.0));
        let (mut s, mut h) = (Shown::default(), 320.0_f32);
        for _ in 0..200 {
            h = s.grow(h, h + 10.0, None).unwrap_or(h);
        }
        assert_eq!(h, 320.0 + 10.0 * MOST_GROWTH as f32);
    }
}
