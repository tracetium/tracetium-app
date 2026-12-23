//! Q-232 ph2: torn-off panels and document tabs as NATIVE windows of the same process (spec
//! `docs/features/Q-232-native-windows-dock.md` §3.1–3.6).
//!
//! The main window keeps its own [`DockState`] (`TracetiumApp::dock`); every extra native window owns one more
//! `DockState` ([`ExtraWindow::dock`]) whose main surface is the window's whole content. egui_dock itself only knows
//! floating surfaces drawn inside the hosting viewport: a tab released outside every drop zone becomes such a surface,
//! and at the end of the same frame [`WindowSet::promote`] moves every floating surface into a new `ExtraWindow` (the
//! tree is moved as is, so a torn-off group stays a group). The in-app floating surface is therefore never visible.
//!
//! Rules kept here (pure logic, unit-tested without a window):
//! - inside ONE window documents and panels never share a leaf and no panel sits inside the document area
//!   ([`crate::layout_ok`] per window); a window may hold only documents, only panels, or both;
//! - the MAIN window always keeps a document area – the Start tab takes its place when the last document leaves
//!   ([`ensure_document_area`]);
//! - closing an extra window closes its panels (their home is remembered) and MOVES its documents to the main window –
//!   nothing is closed, no save prompt ([`WindowSet::close`]);
//! - an extra window whose dock became empty disappears ([`WindowSet::drop_empty`]);
//! - ph3 (§3.6, §3.11): a panel closed in an extra window that stays open reopens there ([`WindowSet::home_of`]);
//!   F4 hides every extra window that holds no document ([`WindowSet::toggle_floating`]).
use crate::Tab;
use egui_dock::{DockState, NodeIndex, SurfaceIndex};

/// Which window a tab lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WinRef {
    Main,
    Extra(u64),
}

/// Where a tab of the tab menu goes ("Move to New Window", "Move to Main Window", "Move to Window ▸ <title>").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveTo {
    New,
    Main,
    Window(u64),
}

/// The egui viewport of extra window `id` (the ui driver addresses a window's input and tree by it).
pub fn viewport_of(id: u64) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("tr-win", id))
}

/// One extra native window: its own dock tree, last known outer position (screen, logical points) and inner size.
#[derive(Clone)]
pub struct ExtraWindow {
    /// Never reused in a session (viewport id = hash of ("tr-win", id)).
    pub id: u64,
    pub dock: DockState<Tab>,
    /// Outer position on the screen; `None` = let the system place it (Wayland reports no global positions).
    pub pos: Option<egui::Pos2>,
    pub size: egui::Vec2,
    /// The viewport reported OS focus in the previous frame (focus changes are taken on the rising edge only).
    pub had_focus: bool,
    /// Created on screen already: position and size go to the system only in the first frame, afterwards the user
    /// moves / resizes the window and [`Self::pos`] / [`Self::size`] follow what the system reports.
    pub shown: bool,
    /// Native pixels per point of the monitor the window was on in the last frame (layout v2 stores the position in
    /// physical pixels = logical × this, spec "Measured").
    pub ppp: f32,
    /// Q-232 ph3: restored from the layout file – [`Self::pos`] is in logical points of a monitor with this scale and is
    /// converted with the main window's scale when the window is first created (`OuterPosition` / `with_position`
    /// use the scale of the window that asks, spec "Measured" PITFALL).
    pub restore_ppp: Option<f32>,
}

impl ExtraWindow {
    /// egui viewport of the window.
    pub fn viewport_id(&self) -> egui::ViewportId {
        viewport_of(self.id)
    }

    /// Native window title "<tab> – Tracetium": the active tab of the window's first document leaf, else of its first
    /// leaf (spec §8.4).
    pub fn title(&self) -> String {
        let leaf = self
            .dock
            .iter_leaves()
            .find(|(_, l)| l.tabs().iter().any(Tab::is_document_area))
            .or_else(|| self.dock.iter_leaves().find(|(_, l)| !l.tabs().is_empty()));
        let name = leaf
            .and_then(|(_, l)| {
                l.tabs()
                    .get(l.active.0)
                    .or_else(|| l.tabs().first())
                    .map(|t| t.title().to_string())
            })
            .unwrap_or_default();
        format!("{name} – Tracetium")
    }

    pub fn is_empty(&self) -> bool {
        self.dock.iter_all_tabs().next().is_none()
    }

    pub fn has_documents(&self) -> bool {
        self.dock
            .iter_all_tabs()
            .any(|(_, t)| matches!(t, Tab::Document(_)))
    }

    /// Hidden by F4 (spec §3.11): only windows without a document are hidden.
    pub fn hidden(&self, floating_hidden: bool) -> bool {
        floating_hidden && !self.has_documents()
    }

    fn new(id: u64, dock: DockState<Tab>, pos: Option<egui::Pos2>, size: egui::Vec2) -> Self {
        ExtraWindow {
            id,
            dock,
            pos,
            size,
            had_focus: false,
            shown: false,
            ppp: 1.0,
            restore_ppp: None,
        }
    }
}

/// The extra windows of the main window, in creation order.
#[derive(Clone, Default)]
pub struct WindowSet {
    pub extra: Vec<ExtraWindow>,
    next_id: u64,
    /// Window that had OS focus last (`None` = main); keyboard shortcuts and "active document" follow it (§3.9).
    pub focused: Option<u64>,
    /// The main viewport reported OS focus in the previous frame.
    pub main_had_focus: bool,
    /// Q-232 ph3, F4 / View › Floating Windows (spec §3.11): extra windows without a document are hidden.
    pub floating_hidden: bool,
    /// Q-232 ph3 (spec §3.6): the extra window a panel was closed in while that window stayed open – View › Panels
    /// reopens it there. A panel without an entry, or whose window is gone, opens in the main window.
    pub homes: Vec<(Tab, u64)>,
}

/// Default size of a new window (logical points) when the torn-off surface reported none.
pub const DEFAULT_SIZE: egui::Vec2 = egui::vec2(640.0, 480.0);

fn dock_of(tree: egui_dock::Tree<Tab>) -> DockState<Tab> {
    let mut d = DockState::new(Vec::new());
    *d.main_surface_mut() = tree;
    d
}

impl WindowSet {
    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn get(&self, id: u64) -> Option<&ExtraWindow> {
        self.extra.iter().find(|w| w.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut ExtraWindow> {
        self.extra.iter_mut().find(|w| w.id == id)
    }

    /// Ids and titles of the extra windows (tab menu "Move to Window ▸").
    pub fn list(&self) -> Vec<(u64, String)> {
        self.extra.iter().map(|w| (w.id, w.title())).collect()
    }

    /// Open a new window holding `tabs` (one leaf).
    pub fn open(&mut self, tabs: Vec<Tab>, pos: Option<egui::Pos2>, size: egui::Vec2) -> u64 {
        let id = self.new_id();
        self.floating_hidden = false;
        self.extra
            .push(ExtraWindow::new(id, DockState::new(tabs), pos, size));
        id
    }

    /// Take over a dock tree as a new window (a tear-off promoted inside another window).
    pub fn adopt(
        &mut self,
        dock: DockState<Tab>,
        pos: Option<egui::Pos2>,
        size: egui::Vec2,
    ) -> u64 {
        let id = self.new_id();
        self.floating_hidden = false;
        self.extra.push(ExtraWindow::new(id, dock, pos, size));
        id
    }

    /// Move every floating surface of `dock` into a new extra window (tree moved as is). `origin` = screen position
    /// of the hosting viewport's inner rect (`None` when the platform reports none – the system places the window);
    /// `pointer` = where the tab was released, in the hosting viewport (a surface torn off in this frame has no
    /// rectangle yet – the window opens at the pointer, spec §3.3). Returns the ids of the new windows.
    pub fn promote(
        &mut self,
        dock: &mut DockState<Tab>,
        origin: Option<egui::Pos2>,
        pointer: Option<egui::Pos2>,
    ) -> Vec<u64> {
        let idx: Vec<SurfaceIndex> = dock
            .iter_surfaces_indexed()
            .filter(|(i, s)| !i.is_main() && matches!(s, egui_dock::Surface::Window(..)))
            .map(|(i, _)| i)
            .collect();
        let mut out = Vec::new();
        for i in idx {
            let Some(egui_dock::Surface::Window(tree, state)) = dock.remove_surface(i) else {
                continue;
            };
            if tree.iter().all(|n| n.tabs().is_none_or(|t| t.is_empty())) {
                continue;
            }
            let r = state.rect();
            let size = if r.width().is_finite() && r.width() >= 120.0 && r.height() >= 80.0 {
                r.size()
            } else {
                DEFAULT_SIZE
            };
            let at = if r.min.x.is_finite() && r.min.y.is_finite() {
                Some(r.min)
            } else {
                pointer
            };
            let pos = origin.zip(at).map(|(o, a)| o + a.to_vec2());
            let id = self.new_id();
            self.floating_hidden = false;
            self.extra
                .push(ExtraWindow::new(id, dock_of(tree), pos, size));
            out.push(id);
        }
        out
    }

    /// The window holding `tab`.
    pub fn locate(&self, main: &DockState<Tab>, tab: &Tab) -> Option<WinRef> {
        if main.find_tab(tab).is_some() {
            return Some(WinRef::Main);
        }
        self.extra
            .iter()
            .find(|w| w.dock.find_tab(tab).is_some())
            .map(|w| WinRef::Extra(w.id))
    }

    /// Remove `tab` from whatever window holds it (an extra window left empty disappears). Returns where it was.
    pub fn take(&mut self, main: &mut DockState<Tab>, tab: &Tab) -> Option<WinRef> {
        if let Some(loc) = main.find_tab(tab) {
            main.remove_tab(loc);
            return Some(WinRef::Main);
        }
        let w = self
            .extra
            .iter_mut()
            .find(|w| w.dock.find_tab(tab).is_some())?;
        let id = w.id;
        if let Some(loc) = w.dock.find_tab(tab) {
            w.dock.remove_tab(loc);
        }
        self.drop_empty();
        Some(WinRef::Extra(id))
    }

    /// Make `tab` the active tab of its leaf (any window). Returns the window, `None` when no window holds it.
    pub fn activate(&mut self, main: &mut DockState<Tab>, tab: &Tab) -> Option<WinRef> {
        if let Some(loc) = main.find_tab(tab) {
            main.set_focused_node_and_surface(loc.node_path());
            let _ = main.set_active_tab(loc);
            return Some(WinRef::Main);
        }
        let w = self
            .extra
            .iter_mut()
            .find(|w| w.dock.find_tab(tab).is_some())?;
        if let Some(loc) = w.dock.find_tab(tab) {
            w.dock.set_focused_node_and_surface(loc.node_path());
            let _ = w.dock.set_active_tab(loc);
        }
        Some(WinRef::Extra(w.id))
    }

    /// Move `tab` into a new window. `None` when no window holds it or it is the main window's last tab.
    pub fn move_to_new(
        &mut self,
        main: &mut DockState<Tab>,
        tab: &Tab,
        pos: Option<egui::Pos2>,
    ) -> Option<u64> {
        let from = self.locate(main, tab)?;
        if from == WinRef::Main && main.iter_all_tabs().count() <= 1 {
            return None;
        }
        if let WinRef::Extra(id) = from {
            // already alone in its own window: nothing to do
            if self.get(id).map(|w| w.dock.iter_all_tabs().count()) == Some(1) {
                return Some(id);
            }
        }
        self.take(main, tab)?;
        ensure_document_area(main);
        Some(self.open(vec![tab.clone()], pos, DEFAULT_SIZE))
    }

    /// Move `tab` into the extra window `id`: a document goes into that window's document leaf (a new leaf left of
    /// its panels when it has none), a panel into its first panel leaf (a new column right of its documents when it
    /// has none). False when the target does not exist or already holds the tab.
    pub fn move_to_window(&mut self, main: &mut DockState<Tab>, tab: &Tab, id: u64) -> bool {
        if self.get(id).is_none() || self.locate(main, tab) == Some(WinRef::Extra(id)) {
            return false;
        }
        if self.locate(main, tab).is_none() {
            return false;
        }
        // keep the target alive even when the source is an extra window that becomes empty
        let t = tab.clone();
        if let Some(loc) = main.find_tab(&t) {
            main.remove_tab(loc);
            ensure_document_area(main);
        } else if let Some(w) = self
            .extra
            .iter_mut()
            .find(|w| w.dock.find_tab(&t).is_some())
        {
            if let Some(loc) = w.dock.find_tab(&t) {
                w.dock.remove_tab(loc);
            }
        }
        if let Some(w) = self.get_mut(id) {
            push_into(&mut w.dock, t);
        }
        self.drop_empty();
        true
    }

    /// Close extra window `id`: returns (documents, panels) it held – the caller moves the documents to the main
    /// window's document area and remembers where the panels were (§3.6).
    pub fn close(&mut self, id: u64) -> (Vec<Tab>, Vec<Tab>) {
        let Some(i) = self.extra.iter().position(|w| w.id == id) else {
            return (Vec::new(), Vec::new());
        };
        let w = self.extra.remove(i);
        if self.focused == Some(id) {
            self.focused = None;
        }
        let tabs: Vec<Tab> = w.dock.iter_all_tabs().map(|(_, t)| t.clone()).collect();
        let (docs, panels): (Vec<Tab>, Vec<Tab>) = tabs
            .into_iter()
            .partition(|t| matches!(t, Tab::Document(_)));
        // the Start page of a closed window is dropped (the main window has its own document area)
        (
            docs,
            panels.into_iter().filter(|t| *t != Tab::Start).collect(),
        )
    }

    /// Forget windows whose dock holds no tab any more.
    pub fn drop_empty(&mut self) {
        let gone: Vec<u64> = self
            .extra
            .iter()
            .filter(|w| w.is_empty())
            .map(|w| w.id)
            .collect();
        self.extra.retain(|w| !w.is_empty());
        if self.focused.is_some_and(|f| gone.contains(&f)) {
            self.focused = None;
        }
    }

    /// Every tab of every extra window.
    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.extra
            .iter()
            .flat_map(|w| w.dock.iter_all_tabs().map(|(_, t)| t))
    }

    /// Extra windows on screen now (F4 hides the ones without a document).
    pub fn shown_count(&self) -> usize {
        self.extra
            .iter()
            .filter(|w| !w.hidden(self.floating_hidden))
            .count()
    }

    /// F4 / View › Floating Windows: hide or show every extra window that holds no document. A window shown again
    /// gets its last position and size from [`ExtraWindow::pos`] / [`ExtraWindow::size`]. Returns true when they are
    /// shown now.
    pub fn toggle_floating(&mut self) -> bool {
        self.floating_hidden = !self.floating_hidden;
        for w in self.extra.iter_mut() {
            if !w.has_documents() {
                w.shown = false;
            }
        }
        !self.floating_hidden
    }

    /// Remember that `tab` was closed in extra window `id` (replaces an older entry of the tab).
    pub fn set_home(&mut self, tab: Tab, id: u64) {
        self.homes.retain(|(t, _)| *t != tab);
        self.homes.push((tab, id));
    }

    /// The extra window `tab` was closed in, when that window is still open.
    pub fn home_of(&self, tab: &Tab) -> Option<u64> {
        self.homes
            .iter()
            .find(|(t, _)| t == tab)
            .map(|(_, id)| *id)
            .filter(|id| self.get(*id).is_some())
    }

    /// Forget the home of `tab` (it is open again).
    pub fn clear_home(&mut self, tab: &Tab) {
        self.homes.retain(|(t, _)| t != tab);
    }
}

/// Put a tab into a window's dock by the per-window layout rule: documents with documents, panels with panels.
pub fn push_into(dock: &mut DockState<Tab>, tab: Tab) {
    if dock.iter_all_tabs().next().is_none() {
        *dock = DockState::new(vec![tab]);
        return;
    }
    let doc = tab.is_document_area();
    let home = dock
        .iter_leaves()
        .find(|(p, l)| {
            p.surface.is_main()
                && !l.tabs().is_empty()
                && l.tabs().iter().all(|t| t.is_document_area() == doc)
        })
        .map(|(p, _)| p);
    if let Some(p) = home {
        dock.set_focused_node_and_surface(p);
        dock.push_to_focused_leaf(tab);
        return;
    }
    let surface = dock.main_surface_mut();
    if doc {
        surface.split_left(NodeIndex::root(), 0.7, vec![tab]);
    } else {
        surface.split_right(NodeIndex::root(), 0.7, vec![tab]);
    }
}

/// The main window always keeps a document area: with no Start / document tab left the Start page takes its place
/// (§3.5). Returns true when the Start tab was added.
pub fn ensure_document_area(main: &mut DockState<Tab>) -> bool {
    if main.iter_all_tabs().any(|(_, t)| t.is_document_area()) {
        return false;
    }
    if main.iter_all_tabs().next().is_none() {
        *main = DockState::new(vec![Tab::Start]);
        return true;
    }
    main.push_to_first_leaf(Tab::Start);
    crate::repair_layout(main);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(n: &str) -> Tab {
        Tab::Document(format!("C:/p/{n}"))
    }

    fn main_dock() -> DockState<Tab> {
        // Projects | documents | Properties over Messages – as the default layout
        let mut d = DockState::new(vec![Tab::Start, doc("a.SchDoc"), doc("b.PcbDoc")]);
        let s = d.main_surface_mut();
        let [docs, _] = s.split_left(NodeIndex::root(), 0.2, vec![Tab::Projects]);
        let [_, right] = s.split_right(docs, 0.75, vec![Tab::Properties]);
        s.split_below(right, 0.6, vec![Tab::Messages]);
        d
    }

    #[test]
    fn promote_moves_a_torn_off_group_as_one_window() {
        let mut main = main_dock();
        let mut set = WindowSet::default();
        // egui_dock's tear-off: a floating surface with two tabs (a group)
        let loc = main.find_tab(&Tab::Messages).unwrap();
        main.remove_tab(loc);
        let loc = main.find_tab(&Tab::Properties).unwrap();
        main.remove_tab(loc);
        // a surface torn off in this frame has no rectangle yet: the window opens at the pointer
        main.add_window(vec![Tab::Messages, Tab::Properties]);
        let ids = set.promote(
            &mut main,
            Some(egui::pos2(1000.0, 0.0)),
            Some(egui::pos2(100.0, 50.0)),
        );
        assert_eq!(ids.len(), 1);
        let w = set.get(ids[0]).unwrap();
        let tabs: Vec<Tab> = w.dock.iter_all_tabs().map(|(_, t)| t.clone()).collect();
        assert_eq!(tabs, vec![Tab::Messages, Tab::Properties]);
        assert_eq!(w.dock.iter_leaves().count(), 1, "one leaf = still a group");
        assert_eq!(w.pos, Some(egui::pos2(1100.0, 50.0)));
        assert!(main
            .iter_surfaces()
            .all(|s| !matches!(s, egui_dock::Surface::Window(..))));
        assert_eq!(
            set.locate(&main, &Tab::Messages),
            Some(WinRef::Extra(ids[0]))
        );
        assert_eq!(set.locate(&main, &Tab::Projects), Some(WinRef::Main));
        // no origin (Wayland): the system places the window
        let s = main.add_window(vec![Tab::Filter]);
        let _ = s;
        let ids = set.promote(&mut main, None, Some(egui::pos2(5.0, 5.0)));
        assert_eq!(set.get(ids[0]).unwrap().pos, None);
    }

    #[test]
    fn documents_and_panels_move_between_windows_both_ways() {
        let mut main = main_dock();
        let mut set = WindowSet::default();
        let w = set.move_to_new(&mut main, &doc("b.PcbDoc"), None).unwrap();
        assert_eq!(set.locate(&main, &doc("b.PcbDoc")), Some(WinRef::Extra(w)));
        assert_eq!(set.get(w).unwrap().title(), "b.PcbDoc – Tracetium");
        // a panel joins that window in its own column, never in the document leaf
        assert!(set.move_to_window(&mut main, &Tab::Messages, w));
        let win = &set.get(w).unwrap().dock;
        assert!(crate::layout_ok(win));
        assert_eq!(win.iter_leaves().count(), 2);
        // a second document goes into the window's document leaf
        assert!(set.move_to_window(&mut main, &doc("a.SchDoc"), w));
        let win = &set.get(w).unwrap().dock;
        assert!(crate::layout_ok(win));
        assert_eq!(win.iter_leaves().count(), 2);
        // and back: the source window stays while it has tabs
        let loc = set.take(&mut main, &doc("a.SchDoc")).unwrap();
        assert_eq!(loc, WinRef::Extra(w));
        crate::windows::push_into(&mut main, doc("a.SchDoc"));
        assert!(crate::layout_ok(&main));
        assert_eq!(set.locate(&main, &doc("a.SchDoc")), Some(WinRef::Main));
        // moving a tab into the window that holds it is refused
        assert!(!set.move_to_window(&mut main, &Tab::Messages, w));
        // a window left without tabs disappears
        set.take(&mut main, &Tab::Messages);
        set.take(&mut main, &doc("b.PcbDoc"));
        assert!(set.extra.is_empty());
    }

    #[test]
    fn closing_moves_documents_and_closes_panels() {
        let mut main = main_dock();
        let mut set = WindowSet::default();
        let w = set.move_to_new(&mut main, &doc("a.SchDoc"), None).unwrap();
        assert!(set.move_to_window(&mut main, &Tab::Properties, w));
        set.focused = Some(w);
        let (docs, panels) = set.close(w);
        assert_eq!(docs, vec![doc("a.SchDoc")]);
        assert_eq!(panels, vec![Tab::Properties]);
        assert!(set.extra.is_empty());
        assert_eq!(set.focused, None, "focus returns to the main window");
        assert_eq!(set.close(99), (vec![], vec![]));
    }

    #[test]
    fn main_always_keeps_a_document_area() {
        let mut main = DockState::new(vec![doc("a.SchDoc")]);
        main.main_surface_mut()
            .split_right(NodeIndex::root(), 0.7, vec![Tab::Properties]);
        let mut set = WindowSet::default();
        let w = set.move_to_new(&mut main, &doc("a.SchDoc"), None).unwrap();
        assert!(set.get(w).is_some());
        assert!(
            main.find_tab(&Tab::Start).is_some(),
            "Start takes the place"
        );
        assert!(crate::layout_ok(&main));
        // the main window's very last tab never leaves
        let mut lone = DockState::new(vec![Tab::Start]);
        assert_eq!(set.move_to_new(&mut lone, &Tab::Start, None), None);
        // an empty main dock gets the Start page
        let mut empty: DockState<Tab> = DockState::new(Vec::new());
        assert!(ensure_document_area(&mut empty));
        assert!(empty.find_tab(&Tab::Start).is_some());
    }

    #[test]
    fn panel_home_and_floating_toggle() {
        // Q-232 ph3 (spec §3.6, §3.11)
        let mut main = main_dock();
        let mut set = WindowSet::default();
        let w = set.move_to_new(&mut main, &Tab::Messages, None).unwrap();
        assert!(set.move_to_window(&mut main, &Tab::Properties, w));
        let d = set.move_to_new(&mut main, &doc("a.SchDoc"), None).unwrap();
        // a panel closed in a window that stays open has that window as its home
        set.take(&mut main, &Tab::Properties);
        set.set_home(Tab::Properties, w);
        assert_eq!(set.home_of(&Tab::Properties), Some(w));
        // unknown panel: no home (the main window's default column)
        assert_eq!(set.home_of(&Tab::Filter), None);
        // F4: the panel window hides, the document window stays
        assert_eq!(set.shown_count(), 2);
        set.get_mut(w).unwrap().shown = true;
        assert!(!set.toggle_floating());
        assert_eq!(set.shown_count(), 1);
        assert!(set.get(w).unwrap().hidden(set.floating_hidden));
        assert!(!set.get(d).unwrap().hidden(set.floating_hidden));
        assert!(
            !set.get(w).unwrap().shown,
            "shown again at its stored place"
        );
        assert!(set.toggle_floating());
        assert_eq!(set.shown_count(), 2);
        // a new window is never born hidden
        set.toggle_floating();
        set.open(vec![Tab::Filter], None, DEFAULT_SIZE);
        assert!(!set.floating_hidden);
        // the window closes: its id is dead, the home falls back to the main window
        set.close(w);
        assert_eq!(set.home_of(&Tab::Properties), None);
        set.set_home(Tab::Properties, d);
        set.clear_home(&Tab::Properties);
        assert_eq!(set.home_of(&Tab::Properties), None);
    }

    #[test]
    fn per_window_rule_and_repair() {
        // a window may hold documents and panels, never in one leaf, never a panel inside its document area
        let mut d = DockState::new(vec![doc("a.SchDoc")]);
        push_into(&mut d, Tab::Messages);
        push_into(&mut d, doc("b.SchDoc"));
        push_into(&mut d, Tab::Filter);
        assert!(crate::layout_ok(&d));
        assert_eq!(d.iter_leaves().count(), 2);
        // a leaf mixing both is repaired by the shared rule
        let mut bad = DockState::new(vec![doc("a.SchDoc"), Tab::Messages]);
        assert!(!crate::layout_ok(&bad));
        assert!(crate::repair_layout(&mut bad));
        assert!(crate::layout_ok(&bad));
        // panels-only and documents-only windows are fine
        assert!(crate::layout_ok(&DockState::new(vec![Tab::Messages])));
        assert!(crate::layout_ok(&DockState::new(vec![doc("x.PcbDoc")])));
    }
}
