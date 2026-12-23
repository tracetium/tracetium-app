//! Dock layout + window geometry kept across restarts (RUNBOOK §4g gap 13 [UX-BASE layout persist]).
//! Stored as JSON in `layout.json` in the per-user config folder (see [`crate::recent::config_dir`]). Document tabs are
//! not stored (a restart opens no documents): their place in the layout is kept by the Start tab. A file that does not
//! parse or breaks the layout rule ([`crate::layout_ok`]) is ignored – the default layout applies.
//!
//! Version 2 (QUEUE Q-232 ph3, spec `Q-232-native-windows-dock.md` §3.10) adds the extra native windows that hold
//! panels ([`StoredWindow`]: their panels, outer position + inner size and the monitor scale), where closed panels
//! reopen ([`Extras::panel_homes`]) and the F4 state. A window that held only documents is not stored. Version 1 files
//! are read as before (main window only). The main window's fields keep their version 1 names, so both versions
//! share one reader. Spec §3.10's monitor index is not stored: egui / winit report no monitor list (spec "Measured").
use crate::Tab;
use egui_dock::DockState;
use std::path::Path;

const FILE: &str = "layout.json";

/// Window geometry in logical points (outer position + inner size) and the maximized state.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WindowGeom {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub maximized: bool,
}

impl WindowGeom {
    /// A geometry worth restoring: a usable size, a position not far off any screen.
    pub fn plausible(&self) -> bool {
        let ok = |v: f32| v.is_finite();
        ok(self.x)
            && ok(self.y)
            && ok(self.w)
            && ok(self.h)
            && (320.0..=20000.0).contains(&self.w)
            && (240.0..=20000.0).contains(&self.h)
            && (-20000.0..=20000.0).contains(&self.x)
            && (-20000.0..=20000.0).contains(&self.y)
    }
}

/// Position stored for a window whose position the platform never reported (Wayland, embedded): implausible on
/// purpose, so the window opens next to the main window at the next start.
pub const UNKNOWN_POS: f32 = -99999.0;

/// Offset of a restored window without a usable position from the main window's position (spec §3.10).
pub const NEXT_TO_MAIN: f32 = 40.0;

/// One extra native window holding panels (layout version 2).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct StoredWindow {
    /// Its panels (document tabs and the Start page left out).
    pub dock: DockState<Tab>,
    /// Outer position (logical points of its monitor) + inner size; `maximized` unused.
    pub window: WindowGeom,
    /// Native pixels per point of its monitor at exit: physical position = logical × `ppp` (spec "Measured").
    #[serde(default = "one")]
    pub ppp: f32,
}

fn one() -> f32 {
    1.0
}

/// What layout version 2 stores besides the main window.
#[derive(Clone, Default)]
pub struct Extras {
    pub windows: Vec<StoredWindow>,
    /// Panel → index into [`Self::windows`] of the window View › Panels reopens it in.
    pub panel_homes: Vec<(Tab, usize)>,
    /// F4 state at exit (informative: every window is shown again at start, spec §3.11).
    pub floating_hidden: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    version: u32,
    #[serde(default)]
    dock: Option<DockState<Tab>>,
    #[serde(default)]
    window: Option<WindowGeom>,
    #[serde(default)]
    windows: Vec<StoredWindow>,
    #[serde(default)]
    panel_homes: Vec<(Tab, usize)>,
    #[serde(default)]
    floating_hidden: bool,
}

/// The layout to store: document tabs removed; when the Start tab is closed it takes the first document's place so
/// the document area survives. `None` when no document area is left.
pub fn storable(dock: &DockState<Tab>) -> Option<DockState<Tab>> {
    let mut d = dock.clone();
    if d.find_tab(&Tab::Start).is_none() {
        let first = d.find_tab_from(|t| matches!(t, Tab::Document(_)))?;
        d.set_focused_node_and_surface(first.node_path());
        d.push_to_focused_leaf(Tab::Start);
    }
    while let Some(p) = d.find_tab_from(|t| matches!(t, Tab::Document(_))) {
        d.remove_tab(p);
    }
    (d.find_tab(&Tab::Start).is_some() && crate::layout_ok(&d)).then_some(d)
}

/// The part of an extra window's dock to store: its panels (documents and the Start page removed). `None` when no
/// panel is left (a window that held only documents is not restored, spec §3.10).
pub fn storable_window(dock: &DockState<Tab>) -> Option<DockState<Tab>> {
    let mut d = dock.clone();
    while let Some(p) = d.find_tab_from(Tab::is_document_area) {
        d.remove_tab(p);
    }
    (d.iter_all_tabs().next().is_some() && crate::layout_ok(&d)).then_some(d)
}

/// Write the layout file, version 2 (creates the config folder). Errors are returned as a readable sentence.
pub fn save(
    dir: &Path,
    dock: &DockState<Tab>,
    window: Option<WindowGeom>,
    extras: &Extras,
) -> Result<(), String> {
    let s = Saved {
        version: 2,
        dock: storable(dock),
        window: window.filter(WindowGeom::plausible),
        windows: extras.windows.clone(),
        panel_homes: extras.panel_homes.clone(),
        floating_hidden: extras.floating_hidden,
    };
    let text = serde_json::to_string(&s).map_err(|e| format!("Layout not saved: {e}"))?;
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("Layout not saved ({}): {e}", dir.display()))?;
    std::fs::write(dir.join(FILE), text)
        .map_err(|e| format!("Layout not saved ({}): {e}", dir.join(FILE).display()))
}

/// Parse the file. egui_dock keeps node rectangles that were never laid out as NaN, which JSON writes as `null`:
/// those coordinates read back as 0 (the next frame lays the nodes out again).
fn read(dir: &Path) -> Option<Saved> {
    fn fix(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, x) in m.iter_mut() {
                    if (k == "x" || k == "y") && x.is_null() {
                        *x = serde_json::json!(0.0);
                    } else {
                        fix(x);
                    }
                }
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(fix),
            _ => {}
        }
    }
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).ok()?).ok()?;
    fix(&mut v);
    serde_json::from_value(v).ok()
}

/// The stored dock layout, if any and valid.
pub fn load_dock(dir: &Path) -> Option<DockState<Tab>> {
    let s = read(dir)?;
    let d = s.dock?;
    let docs_free = d
        .iter_all_tabs()
        .all(|(_, t)| !matches!(t, Tab::Document(_)));
    (docs_free && d.find_tab(&Tab::Start).is_some() && crate::layout_ok(&d)).then_some(d)
}

/// The stored window geometry, if any and plausible.
pub fn load_window(dir: &Path) -> Option<WindowGeom> {
    let s = read(dir)?;
    s.window.filter(WindowGeom::plausible)
}

/// The stored extra windows (version 2; a version 1 file has none). A window whose dock holds a document area tab,
/// no tab or breaks the layout rule is dropped, and so are the panel homes that pointed at it.
pub fn load_extras(dir: &Path) -> Extras {
    let Some(s) = read(dir) else {
        return Extras::default();
    };
    let mut out = Extras {
        floating_hidden: s.floating_hidden,
        ..Extras::default()
    };
    let mut index = Vec::new();
    for w in s.windows {
        let ok = w.dock.iter_all_tabs().next().is_some()
            && w.dock.iter_all_tabs().all(|(_, t)| !t.is_document_area())
            && crate::layout_ok(&w.dock);
        index.push(ok.then_some(out.windows.len()));
        if ok {
            out.windows.push(w);
        }
    }
    out.panel_homes = s
        .panel_homes
        .into_iter()
        .filter_map(|(t, i)| Some((t, (*index.get(i)?)?)))
        .collect();
    out
}

/// Where a stored extra window opens: (outer position in logical points of a monitor with scale `ppp`, inner size,
/// that scale). A plausible stored geometry is used as it is (the caller converts the position with the main
/// window's scale, spec "Measured"); otherwise the window opens at the main window's position + (40, 40) – or where
/// the system puts it when the main window's position is unknown – with the default size.
pub fn restore_geom(
    w: &StoredWindow,
    main: Option<WindowGeom>,
) -> (Option<egui::Pos2>, egui::Vec2, Option<f32>) {
    let g = w.window;
    let ppp = if w.ppp.is_finite() && (0.25..=8.0).contains(&w.ppp) {
        w.ppp
    } else {
        1.0
    };
    if g.plausible() {
        return (Some(egui::pos2(g.x, g.y)), egui::vec2(g.w, g.h), Some(ppp));
    }
    let size = if g.w.is_finite()
        && g.h.is_finite()
        && g.w >= 120.0
        && g.h >= 80.0
        && g.w <= 20000.0
        && g.h <= 20000.0
    {
        egui::vec2(g.w, g.h)
    } else {
        crate::windows::DEFAULT_SIZE
    };
    (
        main.map(|m| egui::pos2(m.x + NEXT_TO_MAIN, m.y + NEXT_TO_MAIN)),
        size,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TracetiumApp;

    #[test]
    fn layout_round_trip_drops_documents_and_keeps_panels() {
        let dir = std::env::temp_dir().join(format!("tr-layout-{}", std::process::id()));
        let mut dock = TracetiumApp::default_layout();
        // a document next to Start, Start closed, Messages moved below Projects
        let start = dock.find_tab(&Tab::Start).unwrap();
        dock.set_focused_node_and_surface(start.node_path());
        dock.push_to_focused_leaf(Tab::Document("Demo.PcbDoc".into()));
        let s = dock.find_tab(&Tab::Start).unwrap();
        dock.remove_tab(s);
        let m = dock.find_tab(&Tab::Messages).unwrap();
        dock.remove_tab(m);
        let pr = dock.find_tab(&Tab::Projects).unwrap();
        dock.main_surface_mut()
            .split_below(pr.node, 0.5, vec![Tab::Messages]);
        assert!(crate::layout_ok(&dock));
        let g = WindowGeom {
            x: 100.0,
            y: -900.0,
            w: 1400.0,
            h: 900.0,
            maximized: false,
        };
        save(&dir, &dock, Some(g), &Extras::default()).unwrap();
        let back = load_dock(&dir).expect("stored layout loads");
        let tabs: Vec<Tab> = back.iter_all_tabs().map(|(_, t)| t.clone()).collect();
        assert!(tabs.contains(&Tab::Start), "Start holds the document area");
        assert!(!tabs.iter().any(|t| matches!(t, Tab::Document(_))));
        assert_eq!(tabs.len(), 4);
        assert_eq!(
            load_window(&dir),
            Some(g),
            "window on a monitor above (y < 0)"
        );
        // garbage → nothing (the default layout applies)
        std::fs::write(dir.join(FILE), "{not json").unwrap();
        assert!(load_dock(&dir).is_none() && load_window(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn view_configuration_tab_survives_the_round_trip() {
        // Q-232 ph1 (d): the View Configuration dock tab beside Properties is stored and read back
        let dir = std::env::temp_dir().join(format!("tr-layout-vc-{}", std::process::id()));
        let mut dock = TracetiumApp::default_layout();
        let p = dock.find_tab(&Tab::Properties).unwrap();
        dock.set_focused_node_and_surface(p.node_path());
        dock.push_to_focused_leaf(Tab::ViewConfiguration);
        assert!(crate::layout_ok(&dock));
        save(&dir, &dock, None, &Extras::default()).unwrap();
        let back = load_dock(&dir).expect("stored layout loads");
        let vc = back.find_tab(&Tab::ViewConfiguration).expect("tab kept");
        let pr = back.find_tab(&Tab::Properties).unwrap();
        assert_eq!(
            (vc.surface, vc.node),
            (pr.surface, pr.node),
            "still beside Properties"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn geom(x: f32, y: f32, w: f32, h: f32) -> WindowGeom {
        WindowGeom {
            x,
            y,
            w,
            h,
            maximized: false,
        }
    }

    #[test]
    fn version_2_round_trip_of_two_extra_windows() {
        // Q-232 ph3 (a): two extra windows with panels, a panel home, F4 state; documents never stored
        let dir = std::env::temp_dir().join(format!("tr-layout-v2-{}", std::process::id()));
        let mut dock = TracetiumApp::default_layout();
        let m = dock.find_tab(&Tab::Messages).unwrap();
        dock.remove_tab(m);
        // window 1: Messages + View Configuration (one group) next to a document
        let mut w1 = DockState::new(vec![Tab::Messages, Tab::ViewConfiguration]);
        crate::windows::push_into(&mut w1, Tab::Document("C:/p/a.SchDoc".into()));
        assert!(crate::layout_ok(&w1));
        let s1 = storable_window(&w1).expect("panels kept");
        assert!(s1.iter_all_tabs().all(|(_, t)| !t.is_document_area()));
        // window 2: Filter alone
        let s2 = storable_window(&DockState::new(vec![Tab::Filter])).unwrap();
        let ex = Extras {
            windows: vec![
                StoredWindow {
                    dock: s1,
                    window: geom(250.0, -1125.0, 700.0, 500.0),
                    ppp: 1.25,
                },
                StoredWindow {
                    dock: s2,
                    window: geom(UNKNOWN_POS, UNKNOWN_POS, 640.0, 480.0),
                    ppp: 1.0,
                },
            ],
            panel_homes: vec![(Tab::Properties, 1), (Tab::Projects, 7)],
            floating_hidden: true,
        };
        let main = geom(100.0, 50.0, 1400.0, 900.0);
        save(&dir, &dock, Some(main), &ex).unwrap();
        assert!(std::fs::read_to_string(dir.join(FILE))
            .unwrap()
            .contains("\"version\":2"));
        let back = load_extras(&dir);
        assert_eq!(back.windows.len(), 2);
        let tabs: Vec<Tab> = back.windows[0]
            .dock
            .iter_all_tabs()
            .map(|(_, t)| t.clone())
            .collect();
        assert_eq!(tabs, vec![Tab::Messages, Tab::ViewConfiguration]);
        assert_eq!(back.windows[0].window, geom(250.0, -1125.0, 700.0, 500.0));
        assert_eq!(back.windows[0].ppp, 1.25);
        // a home pointing at no stored window is dropped (the panel opens in the main window's default column)
        assert_eq!(back.panel_homes, vec![(Tab::Properties, 1)]);
        assert!(back.floating_hidden);
        // the main window as in version 1
        assert_eq!(load_window(&dir), Some(main));
        assert!(load_dock(&dir).unwrap().find_tab(&Tab::Messages).is_none());
        // geometry: plausible as stored (+ its scale); unknown → main + (40, 40), default size kept from the file
        let (p, s, k) = restore_geom(&back.windows[0], Some(main));
        assert_eq!(
            (p, s, k),
            (
                Some(egui::pos2(250.0, -1125.0)),
                egui::vec2(700.0, 500.0),
                Some(1.25)
            )
        );
        let (p, s, k) = restore_geom(&back.windows[1], Some(main));
        assert_eq!(
            (p, s, k),
            (
                Some(egui::pos2(140.0, 90.0)),
                egui::vec2(640.0, 480.0),
                None
            )
        );
        // no main position either: the system places it
        let (p, _, _) = restore_geom(&back.windows[1], None);
        assert_eq!(p, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn document_only_window_is_dropped_and_version_1_loads() {
        // Q-232 ph3 (a)
        assert!(
            storable_window(&DockState::new(vec![Tab::Document("C:/p/b.PcbDoc".into())])).is_none()
        );
        assert!(storable_window(&DockState::new(vec![Tab::Start])).is_none());
        let dir = std::env::temp_dir().join(format!("tr-layout-v1-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // a version 1 file (no windows): main dock + geometry load, no extra window
        let dock = TracetiumApp::default_layout();
        let v1 = serde_json::json!({
            "version": 1,
            "dock": serde_json::to_value(storable(&dock).unwrap()).unwrap(),
            "window": {"x": 10.0, "y": 20.0, "w": 1200.0, "h": 800.0}
        });
        std::fs::write(dir.join(FILE), v1.to_string()).unwrap();
        assert!(load_dock(&dir).is_some());
        assert_eq!(load_window(&dir), Some(geom(10.0, 20.0, 1200.0, 800.0)));
        let ex = load_extras(&dir);
        assert!(ex.windows.is_empty() && ex.panel_homes.is_empty() && !ex.floating_hidden);
        // a stored window holding a document (hand-edited file) is dropped with its homes; the next one moves up
        let bad = StoredWindow {
            dock: DockState::new(vec![Tab::Document("C:/p/b.PcbDoc".into())]),
            window: geom(0.0, 0.0, 640.0, 480.0),
            ppp: 1.0,
        };
        let good = StoredWindow {
            dock: DockState::new(vec![Tab::Messages]),
            window: geom(0.0, 0.0, 640.0, 480.0),
            ppp: 1.0,
        };
        let ex = Extras {
            windows: vec![bad, good],
            panel_homes: vec![(Tab::Filter, 0), (Tab::Properties, 1)],
            floating_hidden: false,
        };
        save(&dir, &dock, None, &ex).unwrap();
        let back = load_extras(&dir);
        assert_eq!(back.windows.len(), 1);
        assert_eq!(back.panel_homes, vec![(Tab::Properties, 0)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn implausible_window_is_not_stored() {
        let g = WindowGeom {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
            maximized: false,
        };
        assert!(!g.plausible());
    }
}
