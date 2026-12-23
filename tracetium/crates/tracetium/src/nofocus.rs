//! QUEUE Q-139 / DECISIONS D-069: a test window never takes the user's focus.
//!
//! The installed-app test opens ~180 windows one after the other (one per ui-script, plus the smoke runs and the
//! window of the MCP proof) on the build machine while its owner works there. Each one used to come up as the active
//! window and took the keyboard away from whatever the owner was typing in. A TEST window (ui-script, `--smoke`, or
//! the `--mcp` child the MCP test client starts with [`ENV`]) therefore:
//!
//! - is created INACTIVE (`with_active(false)`: the windowing library shows it with SW_SHOWNOACTIVATE on Windows), at
//!   the normal window level (never topmost), in the top-left corner of the screen, never maximized (maximizing
//!   activates the window on Windows);
//! - cannot be activated by the system on Windows (WS_EX_NOACTIVATE, set again after every frame – [`NoFocusPlugin`]);
//! - never asks to be brought to the front ([`NoFocusPlugin`] removes `ViewportCommand::Focus` /
//!   `RequestUserAttention` from every frame's output, e.g. the one a location link hand-over sends);
//! - ignores the REAL pointer and keyboard of the operating system: a pointer that happens to pass over the window,
//!   a click into it or keys typed while it is active are dropped before egui sees them – the script's own events are
//!   added after this filter, so a run behaves the same whatever the owner does with the mouse ([`is_os_user_input`]);
//! - counts as focused for egui (text fields take the script's typing although the OS window is not active).
//!
//! The installed proof is the ui-script `nofocus`: the window is not the foreground window, real OS input (posted
//! window messages on Windows, XTest events on X11 – never the user's cursor on Windows) is counted and dropped, a
//! real click on File does not open the menu while the script's click does. install_test.ps1 also watches the
//! foreground window during every step and fails when a test window became it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// Environment switch for a window started by a test program (the MCP test client sets it on its `--mcp` child).
pub const ENV: &str = "TRACETIUM_TEST_WINDOW";

/// Top-left corner of the primary screen (logical points).
pub const CORNER: [f32; 2] = [0.0, 0.0];

/// True when the environment asks for a test window ([`ENV`] = `1`).
pub fn env_requested() -> bool {
    std::env::var(ENV).ok().as_deref() == Some("1")
}

/// The viewport of a test window: inactive, normal level, in the corner, not maximized.
pub fn test_viewport(vb: egui::ViewportBuilder) -> egui::ViewportBuilder {
    vb.with_active(false)
        .with_window_level(egui::WindowLevel::Normal)
        .with_position(CORNER)
        .with_maximized(false)
}

/// Real input of the operating system's pointer, keyboard, touch, IME or accessibility clients – everything a person
/// at the machine can cause. Screenshots (requested by the program itself) pass.
pub fn is_os_user_input(e: &egui::Event) -> bool {
    use egui::Event;
    match e {
        Event::Copy
        | Event::Cut
        | Event::Paste(_)
        | Event::Text(_)
        | Event::Key { .. }
        | Event::ModifiersChanged(_)
        | Event::PointerMoved(_)
        | Event::MouseMoved(_)
        | Event::PointerButton { .. }
        | Event::PointerGone
        | Event::Zoom(_)
        | Event::Rotate(_)
        | Event::Ime(_)
        | Event::Touch { .. }
        | Event::MouseWheel { .. }
        | Event::WindowFocused(_)
        | Event::AccessKitActionRequest(_) => true,
        Event::Screenshot { .. } => false,
    }
}

/// Which kind of user input an event is, for the counters.
fn is_pointer(e: &egui::Event) -> bool {
    use egui::Event;
    matches!(
        e,
        Event::PointerMoved(_)
            | Event::MouseMoved(_)
            | Event::PointerButton { .. }
            | Event::PointerGone
            | Event::MouseWheel { .. }
            | Event::Zoom(_)
            | Event::Rotate(_)
            | Event::Touch { .. }
    )
}

fn is_key(e: &egui::Event) -> bool {
    use egui::Event;
    matches!(
        e,
        Event::Key { .. }
            | Event::Text(_)
            | Event::ModifiersChanged(_)
            | Event::Copy
            | Event::Cut
            | Event::Paste(_)
            | Event::Ime(_)
    )
}

/// Dropped real OS input since start: (pointer, keyboard, other).
static DROPPED: [AtomicUsize; 3] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];

/// Real OS input dropped so far: (pointer, keyboard, other – focus changes, accessibility requests).
pub fn dropped() -> (usize, usize, usize) {
    (
        DROPPED[0].load(Ordering::Relaxed),
        DROPPED[1].load(Ordering::Relaxed),
        DROPPED[2].load(Ordering::Relaxed),
    )
}

/// Remove the OS user input from a frame's raw input (counted in [`dropped`]) and mark the viewport focused.
pub fn filter_raw_input(input: &mut egui::RawInput) {
    input.events.retain(|e| {
        if !is_os_user_input(e) {
            return true;
        }
        let k = if is_pointer(e) {
            0
        } else if is_key(e) {
            1
        } else {
            2
        };
        DROPPED[k].fetch_add(1, Ordering::Relaxed);
        false
    });
    input.hovered_files.clear();
    input.dropped_files.clear();
    // egui only lets the focused widget take typed text while the window has the focus
    input.focused = true;
}

/// Remove every request to bring the window to the front from a frame's output.
pub fn strip_focus_requests(output: &mut egui::FullOutput) -> usize {
    let mut n = 0;
    for v in output.viewport_output.values_mut() {
        let before = v.commands.len();
        v.commands.retain(|c| {
            !matches!(
                c,
                egui::ViewportCommand::Focus | egui::ViewportCommand::RequestUserAttention(_)
            )
        });
        n += before - v.commands.len();
    }
    n
}

/// The egui plugin of a test window. Added BEFORE the ui-script driver's plugin, so the script's events (appended by
/// the driver) are never filtered.
pub struct NoFocusPlugin;

impl egui::Plugin for NoFocusPlugin {
    fn debug_name(&self) -> &'static str {
        "tracetium-no-focus"
    }
    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        filter_raw_input(input);
    }
    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        strip_focus_requests(output);
        keep_no_activate();
    }
}

/// Windows: a test window carries the extended style WS_EX_NOACTIVATE, so the system never makes it the active
/// window by itself – e.g. when the active window of another program closes and the system activates the next window
/// in the z-order, or on a click. Desktop run 44138276080 (Q-158): three test windows became the foreground window at
/// moments when other scheduled programs started / ended on the build machine (the activation path is UNVERIFIED).
/// The windowing library writes the whole extended style again whenever its own window flags change (it shows the
/// window after the first frame), so the bit is checked after every frame and set again when it is missing.
///
/// The same holds for every other visible top-level window of the UI thread: native dialog viewports (e.g. "Open
/// Project by Path…", which the ui-scripts vertexedit and titleblock open first) are created inactive but without the
/// style, and desktop runs 47326964840 (titleblock) and 47668676213 (vertexedit) saw one become the foreground window.
#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 window style change of the own windows
fn keep_no_activate() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, GetWindowThreadProcessId,
    };
    let Some(Native::Win32(h)) = NATIVE.get().copied() else {
        return;
    };
    // SAFETY: the main window is this process's own live window; its creating thread is the UI thread
    let tid = unsafe { GetWindowThreadProcessId(h as _, std::ptr::null_mut()) };
    set_no_activate(h);
    if tid != 0 {
        // SAFETY: enumerates only the windows of this process's own UI thread; the callback touches nothing else
        unsafe {
            EnumThreadWindows(tid, Some(no_activate_cb), 0);
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 EnumThreadWindows callback (own windows only)
unsafe extern "system" fn no_activate_cb(
    w: windows_sys::Win32::Foundation::HWND,
    _: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::BOOL {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    // SAFETY: `w` is a live window of this process's UI thread, handed over by EnumThreadWindows
    if unsafe { IsWindowVisible(w) } != 0 {
        set_no_activate(w as isize);
    }
    1 // continue the enumeration
}

#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 window style change of an own window
fn set_no_activate(h: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetWindowLongW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
    };
    // SAFETY: style query / update of a live window of this process, on its UI thread
    unsafe {
        let ex = GetWindowLongW(h as _, GWL_EXSTYLE) as u32;
        if ex & WS_EX_NOACTIVATE == 0 {
            SetWindowLongW(h as _, GWL_EXSTYLE, (ex | WS_EX_NOACTIVATE) as i32);
        }
    }
}

#[cfg(not(windows))]
fn keep_no_activate() {}

/// The native window of this process, remembered at start for the `nofocus` ui-script.
#[derive(Clone, Copy, Debug)]
enum Native {
    #[cfg_attr(not(windows), allow(dead_code))]
    Win32(isize),
    #[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
    X11(u64),
    Other,
}

static NATIVE: OnceLock<Native> = OnceLock::new();

/// Remember the main window's native handle (call once from the creation context).
pub fn remember_window(cc: &eframe::CreationContext<'_>) {
    let _ = NATIVE.set(native_of(cc));
}

#[cfg(any(windows, all(unix, not(target_os = "macos"))))]
fn native_of(cc: &eframe::CreationContext<'_>) -> Native {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(h) = cc.window_handle() else {
        return Native::Other;
    };
    match h.as_raw() {
        RawWindowHandle::Win32(w) => Native::Win32(w.hwnd.get()),
        // c_ulong: 64 bits on Linux (the conversion is for other targets)
        #[allow(clippy::useless_conversion)]
        RawWindowHandle::Xlib(w) => Native::X11(u64::from(w.window)),
        RawWindowHandle::Xcb(w) => Native::X11(u64::from(w.window.get())),
        _ => Native::Other,
    }
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
fn native_of(_cc: &eframe::CreationContext<'_>) -> Native {
    Native::Other
}

/// Is this process's window the foreground (active) window? `Ok(Some(_))` from the operating system (Windows);
/// `Ok(None)` where the program cannot ask (other window systems – the caller falls back to egui's focus flag).
#[allow(unsafe_code)] // G6: Win32 GetForegroundWindow
pub fn is_foreground() -> Result<Option<bool>, String> {
    match NATIVE.get().copied() {
        None => Err("the native window is not known yet".into()),
        #[cfg(windows)]
        Some(Native::Win32(h)) => {
            // SAFETY: plain query of the foreground window handle
            let fg = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
            Ok(Some(fg as isize == h))
        }
        Some(_) => Ok(None),
    }
}

/// Send REAL operating-system input to this window at `local` (physical pixels inside the client area): pointer move,
/// left click, the key A. Windows: posted window messages (WM_MOUSEMOVE / WM_LBUTTONDOWN / WM_LBUTTONUP / WM_KEYDOWN /
/// WM_CHAR / WM_KEYUP) – the user's cursor and keyboard are not touched. X11: XTest events at the window's screen
/// position (the X server's pointer moves – under the test's own Xvfb). Returns what was sent.
pub fn send_os_input(local: (i32, i32)) -> Result<String, String> {
    match NATIVE.get().copied() {
        None => Err("the native window is not known yet".into()),
        #[cfg(windows)]
        Some(Native::Win32(h)) => send_win32(h, local),
        #[cfg(all(unix, not(target_os = "macos")))]
        Some(Native::X11(w)) => send_x11(w, local),
        Some(n) => Err(format!(
            "no OS input injector for this window system ({n:?})"
        )),
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 PostMessageW to the own window
fn send_win32(hwnd: isize, (x, y): (i32, i32)) -> Result<String, String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PostMessageW, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    };
    const MK_LBUTTON: usize = 0x0001;
    const VK_A: usize = 0x41;
    let pos = (((y as u32 & 0xFFFF) << 16) | (x as u32 & 0xFFFF)) as isize;
    let scan = 0x1E_isize << 16; // scan code of A
    let msgs: [(u32, usize, isize); 7] = [
        (WM_MOUSEMOVE, 0, pos),
        (WM_MOUSEMOVE, 0, pos),
        (WM_LBUTTONDOWN, MK_LBUTTON, pos),
        (WM_LBUTTONUP, 0, pos),
        (WM_KEYDOWN, VK_A, 1 | scan),
        (WM_CHAR, 0x61, 1 | scan), // 'a'
        (WM_KEYUP, VK_A, 1 | scan | 0xC000_0000_u32 as isize),
    ];
    let mut sent = 0;
    for (m, w, l) in msgs {
        // SAFETY: posting plain messages to this process's own live main window
        if unsafe { PostMessageW(hwnd as _, m, w, l) } != 0 {
            sent += 1;
        }
    }
    if sent == msgs.len() {
        Ok(format!(
            "posted {sent} window messages (move ×2, left click, key A) at client ({x}, {y})"
        ))
    } else {
        Err(format!("only {sent} of {} messages posted", msgs.len()))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
#[allow(unsafe_code)] // G6: X11 XTest input to the own window
fn send_x11(window: u64, (x, y): (i32, i32)) -> Result<String, String> {
    use x11_dl::{xlib, xtest};
    let xl = xlib::Xlib::open().map_err(|e| format!("libX11: {e}"))?;
    let xt = xtest::Xf86vmode::open().map_err(|e| format!("libXtst: {e}"))?;
    // SAFETY: a private display connection, closed below; the window id is this process's live main window
    unsafe {
        let d = (xl.XOpenDisplay)(std::ptr::null());
        if d.is_null() {
            return Err("cannot open the X display".into());
        }
        let root = (xl.XDefaultRootWindow)(d);
        let (mut sx, mut sy, mut child) = (0, 0, 0);
        (xl.XTranslateCoordinates)(d, window, root, x, y, &mut sx, &mut sy, &mut child);
        let key = (xl.XKeysymToKeycode)(d, x11_dl::keysym::XK_a as _);
        (xt.XTestFakeMotionEvent)(d, -1, sx - 3, sy - 3, 0);
        (xt.XTestFakeMotionEvent)(d, -1, sx, sy, 0);
        (xt.XTestFakeButtonEvent)(d, 1, 1, 0);
        (xt.XTestFakeButtonEvent)(d, 1, 0, 0);
        if key != 0 {
            (xt.XTestFakeKeyEvent)(d, u32::from(key), 1, 0);
            (xt.XTestFakeKeyEvent)(d, u32::from(key), 0, 0);
        }
        (xl.XSync)(d, 0);
        (xl.XCloseDisplay)(d);
        Ok(format!(
            "XTest: pointer move ×2, left click, key a (keycode {key}) at screen ({sx}, {sy}) = window ({x}, {y})"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_kinds() -> Vec<egui::Event> {
        use egui::{Event, Key, Modifiers, PointerButton, Pos2};
        vec![
            Event::PointerMoved(Pos2::new(5.0, 5.0)),
            Event::MouseMoved(egui::vec2(1.0, 1.0)),
            Event::PointerButton {
                pos: Pos2::new(5.0, 5.0),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerGone,
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, 1.0),
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
            },
            Event::Zoom(1.1),
            Event::Key {
                key: Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            Event::Text("a".into()),
            Event::ModifiersChanged(Modifiers::SHIFT),
            Event::Copy,
            Event::Paste("x".into()),
            Event::WindowFocused(true),
        ]
    }

    #[test]
    fn os_pointer_keys_and_focus_changes_are_dropped_and_counted() {
        let before = dropped();
        let mut raw = egui::RawInput {
            focused: false,
            events: all_kinds(),
            ..Default::default()
        };
        filter_raw_input(&mut raw);
        assert!(raw.events.is_empty(), "left: {:?}", raw.events);
        assert!(raw.focused, "a test window counts as focused for egui");
        let after = dropped();
        // other tests may run in parallel: at least this test's events were counted
        assert!(after.0 - before.0 >= 6, "pointer {before:?} → {after:?}");
        assert!(after.1 - before.1 >= 5, "keys {before:?} → {after:?}");
        assert!(after.2 > before.2, "focus change {before:?} → {after:?}");
    }

    #[test]
    fn script_events_added_after_the_filter_stay() {
        // the driver plugin runs after NoFocusPlugin and appends its events: the filter never sees them
        let mut raw = egui::RawInput {
            events: vec![egui::Event::PointerMoved(egui::pos2(1.0, 1.0))],
            ..Default::default()
        };
        filter_raw_input(&mut raw);
        raw.events
            .push(egui::Event::Text("typed by the script".into()));
        assert_eq!(raw.events.len(), 1);
    }

    #[test]
    fn focus_and_attention_requests_are_removed_title_stays() {
        let mut out = egui::FullOutput::default();
        out.viewport_output.insert(
            egui::ViewportId::ROOT,
            egui::ViewportOutput {
                parent: egui::ViewportId::ROOT,
                class: egui::ViewportClass::Root,
                builder: egui::ViewportBuilder::default(),
                viewport_ui_cb: None,
                commands: vec![
                    egui::ViewportCommand::Focus,
                    egui::ViewportCommand::Title("Tracetium".into()),
                    egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical),
                ],
                repaint_delay: std::time::Duration::ZERO,
            },
        );
        assert_eq!(strip_focus_requests(&mut out), 2);
        let left = &out.viewport_output[&egui::ViewportId::ROOT].commands;
        assert_eq!(left.len(), 1);
        assert!(matches!(left[0], egui::ViewportCommand::Title(_)));
    }

    #[test]
    fn test_viewport_is_inactive_normal_level_in_the_corner() {
        let vb = test_viewport(egui::ViewportBuilder::default().with_maximized(true));
        assert_eq!(vb.active, Some(false));
        assert_eq!(vb.window_level, Some(egui::WindowLevel::Normal));
        assert_eq!(vb.position, Some(egui::pos2(CORNER[0], CORNER[1])));
        assert_eq!(vb.maximized, Some(false));
    }
}
