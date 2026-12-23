//! Owner click-test #4 item 3 (Windows, two monitors with different scaling – notebook 125 %, external 100 %):
//! dragging the window to the other monitor stuttered, the window jumped back and ended up as wide as all monitors.
//! Tester issue #2 (old repository; N-044, D-093 point 5): the window still jumped back and forth while it was dragged
//! across the border of monitors with different scale factors.
//!
//! Microsoft's rule for per-monitor-DPI-aware windows (WM_DPICHANGED documentation): on WM_DPICHANGED the window
//! must take the rectangle the system suggests in `lParam`, otherwise the OS move loop and the window fight over the
//! position (the window's size in the new scale puts its centre back on the old monitor → another DPI change …).
//! The windowing library may replace that rectangle with a stale position / size (reported upstream), so the main
//! window is subclassed: the library still handles the message first (it updates the scale factor the UI uses), then
//! the suggested rectangle is applied again. WHILE the user drags or sizes the window (the system's move loop,
//! WM_ENTERSIZEMOVE … WM_EXITSIZEMOVE) the suggestion is taken EXACTLY – moving it into a work area mid-drag fought
//! the move loop (issue #2, cause UNVERIFIED on a real two-monitor desktop). Only when the drag ends (WM_EXITSIZEMOVE)
//! a window whose scale changed during the drag is kept inside the work area of the monitor it overlaps most.
//! Outside a move loop (e.g. a scale change in the system settings) the suggestion is kept inside the work area at
//! once, as before. Nothing is done on plain move events, no size is ever derived from the virtual desktop.

// the geometry is used by the Windows hook only (and the tests everywhere)
#![cfg_attr(not(windows), allow(dead_code))]

/// Screen rectangle in physical pixels (left, top, right, bottom – right / bottom exclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PxRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PxRect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> PxRect {
        PxRect {
            left,
            top,
            right,
            bottom,
        }
    }
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    fn overlap(&self, o: &PxRect) -> i64 {
        let w = (self.right.min(o.right) - self.left.max(o.left)).max(0) as i64;
        let h = (self.bottom.min(o.bottom) - self.top.max(o.top)).max(0) as i64;
        w * h
    }
}

/// The rectangle a window takes after a DPI change: the system's `suggested` rectangle, placed on ONE monitor – the
/// work area it overlaps most (ties: the first) – shrunk to fit that work area and moved inside it. A rectangle that
/// spans several monitors (e.g. as wide as the whole virtual desktop) can never come out.
pub fn fit_to_work_area(suggested: PxRect, work_areas: &[PxRect]) -> PxRect {
    let Some(wa) = work_areas
        .iter()
        .copied()
        .enumerate()
        .max_by_key(|(k, w)| (suggested.overlap(w), -(*k as i64)))
        .map(|(_, w)| w)
    else {
        return suggested;
    };
    let w = suggested.width().clamp(1, wa.width().max(1));
    let h = suggested.height().clamp(1, wa.height().max(1));
    let left = suggested.left.clamp(wa.left, wa.right - w);
    let top = suggested.top.clamp(wa.top, wa.bottom - h);
    PxRect::new(left, top, left + w, top + h)
}

/// The system's move / size loop of the main window (WM_ENTERSIZEMOVE … WM_EXITSIZEMOVE) and whether the window's
/// scale changed inside it – decides what a WM_DPICHANGED and the end of a drag do (tester issue #2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MoveState {
    pub in_move: bool,
    pub dpi_changed_in_move: bool,
}

impl MoveState {
    /// WM_ENTERSIZEMOVE: the user starts dragging / sizing the window.
    pub fn enter(&mut self) {
        self.in_move = true;
        self.dpi_changed_in_move = false;
    }

    /// WM_DPICHANGED with the system's `suggested` rectangle: the rectangle the window takes. In a move loop the
    /// suggestion itself (Microsoft's rule – the move loop goes on with it); otherwise kept inside a work area.
    pub fn dpi_changed(&mut self, suggested: PxRect, work_areas: &[PxRect]) -> PxRect {
        if self.in_move {
            self.dpi_changed_in_move = true;
            suggested
        } else {
            fit_to_work_area(suggested, work_areas)
        }
    }

    /// WM_EXITSIZEMOVE with the window's `current` rectangle: the rectangle to apply now, if any – only after a drag
    /// that changed the scale, and only when the window is not already inside the work area it overlaps most.
    pub fn exit(&mut self, current: PxRect, work_areas: &[PxRect]) -> Option<PxRect> {
        let changed = self.in_move && self.dpi_changed_in_move;
        *self = MoveState::default();
        if !changed {
            return None;
        }
        let f = fit_to_work_area(current, work_areas);
        (f != current).then_some(f)
    }
}

/// The installed-app proof of tester issue #2 (ui-script `dpimove`) on a model desktop – what the window takes in
/// each step of a drag across monitors of different scale. Errors name the first step that went wrong.
pub fn model_sequence() -> Result<String, String> {
    // notebook 1920×1080 at 125 % (work area without the task bar) left of an external 2560×1440 at 100 %
    let work = [
        PxRect::new(0, 0, 1920, 1032),
        PxRect::new(1920, 0, 4480, 1400),
    ];
    let mut st = MoveState::default();
    st.enter();
    // dragged across the border: the suggestion straddles both monitors and must be taken exactly
    let s1 = PxRect::new(1700, 100, 2980, 900);
    let r1 = st.dpi_changed(s1, &work);
    if r1 != s1 {
        return Err(format!("in the drag: suggestion {s1:?} changed to {r1:?}"));
    }
    // and back within the same drag
    let s2 = PxRect::new(1000, 100, 2600, 1100);
    let r2 = st.dpi_changed(s2, &work);
    if r2 != s2 {
        return Err(format!(
            "in the drag (back): suggestion {s2:?} changed to {r2:?}"
        ));
    }
    // released straddling the border, mostly on the notebook: kept whole inside the notebook's work area
    let end = st.exit(s2, &work);
    let want = PxRect::new(320, 32, 1920, 1032);
    if end != Some(want) {
        return Err(format!("drag end: {end:?}, want {want:?}"));
    }
    // a drag without a scale change ends without a correction
    st.enter();
    if let Some(r) = st.exit(s1, &work) {
        return Err(format!(
            "drag without a scale change moved the window to {r:?}"
        ));
    }
    // a scale change outside a drag (system settings): inside the work area at once
    let r3 = st.dpi_changed(s1, &work);
    if r3.left < 1920 || r3 != fit_to_work_area(s1, &work) {
        return Err(format!("scale change outside a drag: {r3:?}"));
    }
    Ok(format!(
        "model desktop: drag keeps {s1:?} and {s2:?}, release → {want:?}, plain drag → none, settings change → {r3:?}"
    ))
}

/// Install the WM_DPICHANGED fix on the main window (Windows only; a no-op elsewhere).
#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 window subclassing of the main window
pub fn install(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(h) = cc.window_handle() else {
        return;
    };
    if let RawWindowHandle::Win32(w) = h.as_raw() {
        let _ = MAIN_HWND.set(w.hwnd.get());
        // SAFETY: the handle is the live main window of this process; the subclass is removed on WM_NCDESTROY.
        unsafe {
            windows_sys::Win32::UI::Shell::SetWindowSubclass(
                w.hwnd.get() as _,
                Some(subclass_proc),
                SUBCLASS_ID,
                0,
            );
            set_exe_icons(w.hwnd.get() as _);
        }
    }
}

/// Brand slice 1 (BRAND.md §1): the windowing library sets only the small window icon (and only from pixels we
/// would hand it); the taskbar / Alt+Tab use the BIG icon. Both come from the executable's own icon resource
/// (group id 1, linked by build.rs), each in the size the system asks for – no scaled bitmap.
#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 icon calls on the main window handle
unsafe fn set_exe_icons(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON,
        LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, WM_SETICON,
    };
    // SAFETY: plain Win32 calls on this process's module and its live main window; a missing resource gives a
    // null handle, which is skipped (the window then keeps the library's icon).
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        for (which, cx, cy) in [
            (ICON_BIG, SM_CXICON, SM_CYICON),
            (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
        ] {
            let icon = LoadImageW(
                module,
                std::ptr::without_provenance::<u16>(1), // MAKEINTRESOURCE(1)
                IMAGE_ICON,
                GetSystemMetrics(cx),
                GetSystemMetrics(cy),
                LR_DEFAULTCOLOR,
            );
            if !icon.is_null() {
                SendMessageW(hwnd, WM_SETICON, which as usize, icon as isize);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn install(_cc: &eframe::CreationContext<'_>) {}

#[cfg(windows)]
const SUBCLASS_ID: usize = 0x0E5E_D91C;

/// The move loop state of the main window (one main window per process).
#[cfg(windows)]
static MOVE: std::sync::Mutex<MoveState> = std::sync::Mutex::new(MoveState {
    in_move: false,
    dpi_changed_in_move: false,
});

/// The main window's handle, remembered by [`install`] for the `dpimove` ui-script.
#[cfg(windows)]
static MAIN_HWND: std::sync::OnceLock<isize> = std::sync::OnceLock::new();

#[cfg(windows)]
fn px(r: &windows_sys::Win32::Foundation::RECT) -> PxRect {
    PxRect::new(r.left, r.top, r.right, r.bottom)
}

/// Work area of the monitor `r` overlaps most (empty when the system does not answer).
#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 monitor enumeration
fn work_area_of(r: &windows_sys::Win32::Foundation::RECT) -> Vec<PxRect> {
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    // SAFETY: plain monitor queries; MONITORINFO is plain data with its size set
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let mon = MonitorFromRect(r, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(mon, &mut mi) != 0 {
            vec![px(&mi.rcWork)]
        } else {
            Vec::new()
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 GetWindowRect
fn window_rect(hwnd: windows_sys::Win32::Foundation::HWND) -> Option<PxRect> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: query of a window rectangle into a local RECT
    (unsafe { GetWindowRect(hwnd, &mut r) } != 0).then(|| px(&r))
}

#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 SetWindowPos
fn place(hwnd: windows_sys::Win32::Foundation::HWND, f: PxRect) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};
    // SAFETY: moving this process's own live main window, without activating it
    unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            f.left,
            f.top,
            f.width(),
            f.height(),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 window procedure (subclass callback)
unsafe extern "system" fn subclass_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsZoomed, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCDESTROY,
    };
    if msg == WM_DPICHANGED && lparam != 0 {
        // SAFETY: for WM_DPICHANGED lParam points to the suggested RECT (Win32 contract).
        let s: RECT = unsafe { *(lparam as *const RECT) };
        // SAFETY: forwards the unchanged message of this subclassed window to the next procedure in the chain.
        let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
        let work = work_area_of(&s);
        let f = match MOVE.lock() {
            Ok(mut st) => st.dpi_changed(px(&s), &work),
            Err(_) => fit_to_work_area(px(&s), &work),
        };
        place(hwnd, f);
        return res;
    }
    if msg == WM_ENTERSIZEMOVE {
        if let Ok(mut st) = MOVE.lock() {
            st.enter();
        }
    }
    if msg == WM_EXITSIZEMOVE {
        // SAFETY: forwards the unchanged message of this subclassed window to the next procedure in the chain.
        let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
        // SAFETY: plain query of this window's maximized state
        let zoomed = unsafe { IsZoomed(hwnd) } != 0;
        if let (Some(cur), Ok(mut st)) = (window_rect(hwnd), MOVE.lock()) {
            let r = RECT {
                left: cur.left,
                top: cur.top,
                right: cur.right,
                bottom: cur.bottom,
            };
            let to = st.exit(cur, &work_area_of(&r));
            drop(st);
            if let (Some(f), false) = (to, zoomed) {
                place(hwnd, f);
            }
        }
        return res;
    }
    if msg == WM_NCDESTROY {
        // SAFETY: removes the subclass this module installed (same procedure and id) while the window still exists.
        unsafe {
            RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
        }
    }
    // SAFETY: forwards the unchanged message of this subclassed window to the next procedure in the chain.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// The installed-app proof of tester issue #2 (ui-script `dpimove`). Windows: the main window gets the messages of a
/// drag with a scale change (WM_ENTERSIZEMOVE, WM_DPICHANGED with a suggestion that sticks out of its monitor's work
/// area, WM_EXITSIZEMOVE) and must take the suggestion exactly during the drag, then come back whole inside the work
/// area; a WM_DPICHANGED outside a drag is kept inside at once; the window's rectangle is restored at the end. The
/// system's own modal move loop and a real second monitor are not part of it. `dpi` = the window's current DPI (the
/// scale is not changed). Elsewhere: the same decisions on a model desktop ([`model_sequence`]).
#[cfg(windows)]
pub fn check_sequence(dpi: u32) -> Result<String, String> {
    use windows_sys::Win32::Foundation::RECT;
    let model = model_sequence()?;
    let Some(h) = MAIN_HWND.get().copied() else {
        return Err("the main window is not known".into());
    };
    let hwnd = h as windows_sys::Win32::Foundation::HWND;
    let orig = window_rect(hwnd).ok_or("no window rectangle")?;
    let o = RECT {
        left: orig.left,
        top: orig.top,
        right: orig.right,
        bottom: orig.bottom,
    };
    let wa = *work_area_of(&o).first().ok_or("no monitor work area")?;
    let (w, ht) = (orig.width().min(wa.width()), orig.height().min(wa.height()));
    // half of the window sticks out of the right edge of its monitor's work area
    let s = RECT {
        left: wa.right - w / 2,
        top: wa.top,
        right: wa.right - w / 2 + w,
        bottom: wa.top + ht,
    };
    let wp = (((dpi & 0xFFFF) << 16) | (dpi & 0xFFFF)) as usize;
    let result = live_steps(hwnd, s, wp, &model);
    place(hwnd, orig);
    result
}

/// The messages of [`check_sequence`] and the window's answers to them.
#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 SendMessageW to the own window
fn live_steps(
    hwnd: windows_sys::Win32::Foundation::HWND,
    s: windows_sys::Win32::Foundation::RECT,
    wp: usize,
    model: &str,
) -> Result<String, String> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageW, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE,
    };
    let send = |m: u32| {
        let (w, l) = if m == WM_DPICHANGED {
            (wp, &s as *const RECT as isize)
        } else {
            (0, 0)
        };
        // SAFETY: plain messages to this process's own live main window; lParam of WM_DPICHANGED points to the
        // local RECT `s`, alive until SendMessageW returns
        unsafe { SendMessageW(hwnd, m, w, l) };
    };
    send(WM_ENTERSIZEMOVE);
    send(WM_DPICHANGED);
    let during = window_rect(hwnd).ok_or("no rectangle in the drag")?;
    send(WM_EXITSIZEMOVE);
    if during != px(&s) {
        return Err(format!(
            "in the drag: suggestion {:?}, window {during:?}",
            px(&s)
        ));
    }
    let after = window_rect(hwnd).ok_or("no rectangle after the drag")?;
    let want = fit_to_work_area(during, &work_area_of(&s));
    if after != want || want == during {
        return Err(format!(
            "drag end: window {after:?}, want {want:?} (suggestion {during:?})"
        ));
    }
    // outside a drag: inside the work area at once
    send(WM_DPICHANGED);
    let plain = window_rect(hwnd).ok_or("no rectangle after a plain scale change")?;
    if plain != want {
        return Err(format!(
            "scale change outside a drag: window {plain:?}, want {want:?}"
        ));
    }
    Ok(format!(
        "Win32 window: drag keeps {:?}, release → {after:?}, plain change → {plain:?}; {model}",
        px(&s)
    ))
}

#[cfg(not(windows))]
pub fn check_sequence(_dpi: u32) -> Result<String, String> {
    model_sequence().map(|m| format!("no Win32 window here – {m}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Notebook 1920×1080 at 125 % (work area without the task bar) left of an external 2560×1440 at 100 %.
    fn desktop() -> [PxRect; 2] {
        [
            PxRect::new(0, 0, 1920, 1032),
            PxRect::new(1920, 0, 4480, 1400),
        ]
    }

    #[test]
    fn suggested_rect_on_the_target_monitor_is_kept() {
        // 1280×800 logical at 125 % = 1600×1000 px; moved to the 100 % monitor the system suggests 1280×800 there
        let s = PxRect::new(2100, 200, 3380, 1000);
        assert_eq!(fit_to_work_area(s, &desktop()), s);
    }

    #[test]
    fn a_rect_as_wide_as_all_monitors_lands_on_one_monitor() {
        let s = PxRect::new(0, 0, 4480, 1032);
        let f = fit_to_work_area(s, &desktop());
        assert!(
            f.width() <= 2560 && f.left >= 1920 && f.right <= 4480,
            "{f:?}"
        );
    }

    #[test]
    fn scale_125_to_100_keeps_the_window_inside_the_new_monitor() {
        // the window straddles the border while dragged: mostly on the external monitor → it stays there, whole
        let s = PxRect::new(1700, 100, 2980, 900);
        let f = fit_to_work_area(s, &desktop());
        assert_eq!((f.width(), f.height()), (1280, 800));
        assert!(f.left >= 1920, "{f:?}");
        // and back: 1280×800 at 100 % becomes 1600×1000 at 125 %, mostly on the notebook → inside its work area
        let s = PxRect::new(100, 100, 1700, 1100);
        let f = fit_to_work_area(s, &desktop());
        assert!(
            f.bottom <= 1032 && f.right <= 1920 && f.left >= 0 && f.top >= 0,
            "{f:?}"
        );
        assert_eq!(f.width(), 1600);
    }

    #[test]
    fn no_monitor_info_keeps_the_suggestion() {
        let s = PxRect::new(5, 5, 50, 50);
        assert_eq!(fit_to_work_area(s, &[]), s);
    }

    /// Tester issue #2: during a drag the suggestion is taken exactly (also across the monitor border), at the
    /// end of the drag the window comes back whole inside the work area it overlaps most.
    #[test]
    fn drag_keeps_the_suggestion_and_fits_at_the_end() {
        let mut st = MoveState::default();
        st.enter();
        let s = PxRect::new(1700, 100, 2980, 900);
        assert_eq!(st.dpi_changed(s, &desktop()), s);
        let s2 = PxRect::new(1000, 100, 2600, 1100);
        assert_eq!(st.dpi_changed(s2, &desktop()), s2);
        assert_eq!(
            st.exit(s2, &desktop()),
            Some(PxRect::new(320, 32, 1920, 1032))
        );
        assert_eq!(st, MoveState::default());
    }

    #[test]
    fn drag_without_scale_change_or_already_inside_is_left_alone() {
        let mut st = MoveState::default();
        st.enter();
        assert_eq!(st.exit(PxRect::new(1700, 100, 2980, 900), &desktop()), None);
        st.enter();
        let inside = PxRect::new(2100, 200, 3380, 1000);
        assert_eq!(st.dpi_changed(inside, &desktop()), inside);
        assert_eq!(st.exit(inside, &desktop()), None);
        // an end-of-move without a start (e.g. a lost message) does nothing
        assert_eq!(st.exit(PxRect::new(-50, 0, 100, 100), &desktop()), None);
    }

    #[test]
    fn scale_change_outside_a_drag_is_fitted_at_once() {
        let mut st = MoveState::default();
        let s = PxRect::new(0, 0, 4480, 1032);
        assert_eq!(
            st.dpi_changed(s, &desktop()),
            fit_to_work_area(s, &desktop())
        );
        assert!(!st.dpi_changed_in_move);
    }

    #[test]
    fn model_sequence_of_the_ui_script_passes() {
        let d = model_sequence().unwrap();
        assert!(d.starts_with("model desktop: drag keeps"), "{d}");
        // Windows: check_sequence drives the live main window, which a unit test does not have (desktop run
        // 44568745802); the installed app proves it through the ui-script dpimove
        #[cfg(not(windows))]
        assert!(check_sequence(96)
            .unwrap()
            .contains("model desktop: drag keeps"));
        #[cfg(windows)]
        assert_eq!(
            check_sequence(96).unwrap_err(),
            "the main window is not known"
        );
    }
}
