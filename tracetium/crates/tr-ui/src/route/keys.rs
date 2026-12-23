//! The in-command shortcuts of the routing sessions – ONE table (Q-042 spec §2): [`pressed`] reads the keys for
//! [`super::Frame::read`], and the Shift+F1 list ([`shortcuts_window`]) shows the same rows, so a key cannot work
//! without being listed or be listed without working. Rows whose `test` is `None` are pointer / canvas gestures every
//! board tool shares (click, Esc / right-click, Tab, the layer wheel): the board canvas reads them, the table only
//! names them.

use super::SessionKind;

/// What a shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    /// Next routing mode (Walkaround → Push → Ignore).
    NextMode,
    /// Next corner style (45° → 90° → Arc).
    NextCorner,
    /// A via here, routing goes on on the next signal layer.
    NextLayer,
    /// Show / hide the heads-up display at the cursor.
    ToggleHud,
    /// Show / hide the list of these shortcuts.
    Shortcuts,
    /// Look-ahead mode on / off (the last piece of the preview is not placed by a click).
    ToggleLookAhead,
    /// Take the last placed piece of this route back into the preview.
    StepBack,
    /// Automatic loop removal on / off (the old copper between the two ends of a re-route).
    ToggleLoops,
    /// Follow mode: the next click picks an object, the head then runs along its contour.
    ToggleFollow,
    /// Pair routing: the head starts with its other piece (straight ↔ diagonal).
    FlipStart,
    /// Pair routing: arc radius −10 % (Shift: two steps).
    RadiusDown,
    /// Pair routing: arc radius +10 % (Shift: two steps).
    RadiusUp,
    /// Tuning: largest bump height −10 % / +10 %.
    AmplitudeDown,
    AmplitudeUp,
    /// Tuning: space between the pattern legs −10 % / +10 %.
    SpaceDown,
    SpaceUp,
    /// Tuning: miter of the bump corners −5 / +5 points.
    MiterDown,
    MiterUp,
    /// Tuning: show / hide the length gauge line of the heads-up display.
    Gauge,
    /// Fix the previewed copper (pointer).
    Place,
    /// A via here, next / previous signal layer (wheel).
    WheelLayer,
    /// Routing: next track width of the Width rule (Min → Preferred → Max → the typed width).
    WidthNext,
    /// Routing: next via size of the Routing Via Style rule (Min → Preferred → Max → the typed size).
    ViaNext,
    /// Pair routing: next width / gap of the Differential Pairs Routing rule (Min → Preferred → Max → typed).
    PairWidthGapNext,
    /// Dragging a corner: next vertex action (Keep 45° ↔ Deform).
    VertexAction,
    /// Routing: show / hide the clearance boundaries around the copper near the cursor.
    ClearanceBoundary,
    /// Pause: the tool's settings in Properties.
    Pause,
    /// Drop the route in progress; again: leave the tool.
    Cancel,
}

/// One row of the table.
pub struct Shortcut {
    pub command: Command,
    /// The keys as shown to the user.
    pub keys: &'static str,
    /// What happens, one sentence.
    pub what: &'static str,
    /// The sessions the row belongs to.
    pub kinds: &'static [SessionKind],
    /// Key test of this frame's input; `None` = read by the board canvas for every tool.
    pub test: Option<fn(&egui::InputState) -> bool>,
}

const ALL: &[SessionKind] = &[
    SessionKind::Route,
    SessionKind::PairRoute,
    SessionKind::Tune,
    SessionKind::PairTune,
    SessionKind::SkewTune,
];
const EVERY: &[SessionKind] = &[
    SessionKind::Route,
    SessionKind::PairRoute,
    SessionKind::Tune,
    SessionKind::PairTune,
    SessionKind::SkewTune,
    SessionKind::Drag,
];
const TUNES: &[SessionKind] = &[
    SessionKind::Tune,
    SessionKind::PairTune,
    SessionKind::SkewTune,
];
/// The tuning commands whose bumps can have arc corners (a pair keeps miters).
const TUNES_ARCS: &[SessionKind] = &[SessionKind::Tune, SessionKind::SkewTune];

fn plain(i: &egui::InputState, key: egui::Key) -> bool {
    !i.modifiers.any() && i.key_pressed(key)
}
const DRAG: &[SessionKind] = &[SessionKind::Drag];
const ROUTE: &[SessionKind] = &[SessionKind::Route];
const ROUTES: &[SessionKind] = &[SessionKind::Route, SessionKind::PairRoute];
const PAIR: &[SessionKind] = &[SessionKind::PairRoute];

/// `key` pressed with no modifier or with Shift alone.
fn plain_or_shift(i: &egui::InputState, key: egui::Key) -> bool {
    let m = i.modifiers;
    !m.ctrl && !m.command && !m.alt && i.key_pressed(key)
}

fn shift_only(i: &egui::InputState, key: egui::Key) -> bool {
    let m = i.modifiers;
    m.shift && !m.ctrl && !m.command && !m.alt && i.key_pressed(key)
}

/// The table, in the order the list shows it.
pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        command: Command::Place,
        keys: "Click",
        what: "Fix the previewed copper (one undo step)",
        kinds: ALL,
        test: None,
    },
    Shortcut {
        command: Command::NextMode,
        keys: "Shift+R",
        what: "Next routing mode: Walkaround → Push → HugNPush → Stop At First Obstacle → Ignore",
        kinds: ROUTE,
        test: Some(|i| i.modifiers.shift && !i.modifiers.ctrl && i.key_pressed(egui::Key::R)),
    },
    Shortcut {
        command: Command::NextCorner,
        keys: "Shift+Space",
        what: "Next corner style: 45° → 90° → Arc",
        kinds: ROUTE,
        test: Some(|i| {
            i.modifiers.shift
                && !i.modifiers.ctrl
                && !i.modifiers.alt
                && i.key_pressed(egui::Key::Space)
        }),
    },
    Shortcut {
        command: Command::NextCorner,
        keys: "Shift+Space",
        what: "Corner style: 45° ↔ 45° with arcs (the members' arcs share one centre)",
        kinds: PAIR,
        test: Some(|i| shift_only(i, egui::Key::Space)),
    },
    Shortcut {
        command: Command::FlipStart,
        keys: "Space",
        what: "Start the pair with its other piece: straight ↔ diagonal",
        kinds: PAIR,
        test: Some(|i| !i.modifiers.any() && i.key_pressed(egui::Key::Space)),
    },
    Shortcut {
        command: Command::RadiusDown,
        keys: ", (Shift+,)",
        what: "Arc radius −10 % (with Shift: two steps)",
        kinds: PAIR,
        test: Some(|i| plain_or_shift(i, egui::Key::Comma)),
    },
    Shortcut {
        command: Command::RadiusUp,
        keys: ". (Shift+.)",
        what: "Arc radius +10 % (with Shift: two steps)",
        kinds: PAIR,
        test: Some(|i| plain_or_shift(i, egui::Key::Period)),
    },
    Shortcut {
        command: Command::NextCorner,
        keys: "Space",
        what: "Corners of the bumps: mitered ↔ arcs",
        kinds: TUNES_ARCS,
        test: Some(|i| plain(i, egui::Key::Space)),
    },
    Shortcut {
        command: Command::AmplitudeDown,
        keys: ",",
        what: "Largest bump height −10 %",
        kinds: TUNES,
        test: Some(|i| plain(i, egui::Key::Comma)),
    },
    Shortcut {
        command: Command::AmplitudeUp,
        keys: ".",
        what: "Largest bump height +10 %",
        kinds: TUNES,
        test: Some(|i| plain(i, egui::Key::Period)),
    },
    Shortcut {
        command: Command::SpaceDown,
        keys: "3",
        what: "Space between the pattern legs −10 % (never under width + clearance)",
        kinds: TUNES,
        test: Some(|i| plain(i, egui::Key::Num3)),
    },
    Shortcut {
        command: Command::SpaceUp,
        keys: "4",
        what: "Space between the pattern legs +10 %",
        kinds: TUNES,
        test: Some(|i| plain(i, egui::Key::Num4)),
    },
    Shortcut {
        command: Command::MiterDown,
        keys: "1",
        what: "Miter of the bump corners −5 % of the space",
        kinds: TUNES,
        test: Some(|i| plain(i, egui::Key::Num1)),
    },
    Shortcut {
        command: Command::MiterUp,
        keys: "2",
        what: "Miter of the bump corners +5 % of the space (50 % at most)",
        kinds: TUNES,
        test: Some(|i| plain(i, egui::Key::Num2)),
    },
    Shortcut {
        command: Command::Gauge,
        keys: "Shift+G",
        what: "Show / hide the length gauge of the heads-up display",
        kinds: TUNES,
        test: Some(|i| shift_only(i, egui::Key::G)),
    },
    Shortcut {
        command: Command::Place,
        keys: "Release",
        what: "Place the dragged copper (one undo step)",
        kinds: DRAG,
        test: None,
    },
    Shortcut {
        command: Command::NextMode,
        keys: "Shift+R",
        what: "Next conflict mode: Ignore Obstacles → Push → HugNPush Obstacles → Stop At Obstacle",
        kinds: DRAG,
        test: Some(|i| i.modifiers.shift && !i.modifiers.ctrl && i.key_pressed(egui::Key::R)),
    },
    Shortcut {
        command: Command::NextCorner,
        keys: "Shift+Space",
        what: "Next Hugging Style: 45 Degree → Mixed (arcs round round obstacles) → Rounded (an arc at every corner)",
        kinds: DRAG,
        test: Some(|i| {
            i.modifiers.shift
                && !i.modifiers.ctrl
                && !i.modifiers.alt
                && i.key_pressed(egui::Key::Space)
        }),
    },
    Shortcut {
        command: Command::VertexAction,
        keys: "Space",
        what: "Dragging a corner: vertex action Keep 45° ↔ Deform (the legs go straight to the corner)",
        kinds: DRAG,
        test: Some(|i| plain(i, egui::Key::Space)),
    },
    Shortcut {
        command: Command::NextLayer,
        keys: "*",
        what: "A via here; routing goes on on the next signal layer",
        kinds: ROUTES,
        test: Some(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Text(t) if t == "*"))
        }),
    },
    Shortcut {
        command: Command::ToggleLookAhead,
        keys: "1",
        what: "Look-ahead on / off: the last piece (drawn hollow) is not placed by a click",
        kinds: ROUTES,
        test: Some(|i| !i.modifiers.any() && i.key_pressed(egui::Key::Num1)),
    },
    Shortcut {
        command: Command::StepBack,
        keys: "Backspace",
        what: "Take the last placed piece of this route back into the preview",
        kinds: ROUTES,
        test: Some(|i| !i.modifiers.any() && i.key_pressed(egui::Key::Backspace)),
    },
    Shortcut {
        command: Command::ToggleFollow,
        keys: "Shift+F",
        what: "Follow mode: click an object – the route runs along its contour at the rule clearance; the next click places it",
        kinds: ROUTES,
        test: Some(|i| shift_only(i, egui::Key::F)),
    },
    Shortcut {
        command: Command::ToggleLoops,
        keys: "Shift+D",
        what:
            "Automatic loop removal on / off: a re-route takes the old copper between its ends out",
        kinds: ROUTE,
        test: Some(|i| shift_only(i, egui::Key::D)),
    },
    Shortcut {
        command: Command::ClearanceBoundary,
        keys: "Ctrl+W",
        what: "Show / hide the clearance boundaries of the copper near the cursor (where the new copper may not go)",
        kinds: ROUTES,
        test: Some(|i| {
            (i.modifiers.ctrl || i.modifiers.command)
                && !i.modifiers.shift
                && !i.modifiers.alt
                && i.key_pressed(egui::Key::W)
        }),
    },
    Shortcut {
        command: Command::WidthNext,
        keys: "3",
        what: "Next track width of the Width rule: Min → Preferred → Max → the width typed in the panel",
        kinds: ROUTE,
        test: Some(|i| plain(i, egui::Key::Num3)),
    },
    Shortcut {
        command: Command::ViaNext,
        keys: "4",
        what: "Next via size of the Routing Via Style rule: Min → Preferred → Max → the size typed in the panel",
        kinds: ROUTE,
        test: Some(|i| plain(i, egui::Key::Num4)),
    },
    Shortcut {
        command: Command::PairWidthGapNext,
        keys: "Shift+B",
        what: "Next width and gap of the Differential Pairs Routing rule: Min → Preferred → Max → the values typed in Properties",
        kinds: PAIR,
        test: Some(|i| shift_only(i, egui::Key::B)),
    },
    Shortcut {
        command: Command::WheelLayer,
        keys: "Ctrl+Shift+Wheel",
        what: "A via here; next / previous signal layer",
        kinds: ROUTES,
        test: None,
    },
    Shortcut {
        command: Command::Pause,
        keys: "Tab",
        what: "Pause: the tool's settings in Properties; Tab again continues",
        kinds: ALL,
        test: None,
    },
    Shortcut {
        command: Command::ToggleHud,
        keys: "Shift+H",
        what: "Show / hide the heads-up display at the cursor",
        kinds: EVERY,
        test: Some(|i| shift_only(i, egui::Key::H)),
    },
    Shortcut {
        command: Command::Shortcuts,
        keys: "Shift+F1",
        what: "Show / hide this list",
        kinds: EVERY,
        test: Some(|i| shift_only(i, egui::Key::F1)),
    },
    Shortcut {
        command: Command::Cancel,
        keys: "Esc / Right-click",
        what: "Drop the route in progress; again: leave the tool",
        kinds: ALL,
        test: None,
    },
    Shortcut {
        command: Command::Cancel,
        keys: "Esc / Right-click",
        what: "Cancel the drag: the copper stays where it was",
        kinds: DRAG,
        test: None,
    },
];

/// The rows of one session kind, in table order.
pub fn shortcuts_of(kind: SessionKind) -> impl Iterator<Item = &'static Shortcut> {
    SHORTCUTS.iter().filter(move |s| s.kinds.contains(&kind))
}

/// The key commands of `kind` pressed in this frame's input.
pub fn pressed(i: &egui::InputState, kind: SessionKind) -> Vec<Command> {
    shortcuts_of(kind)
        .filter(|s| s.test.is_some_and(|t| t(i)))
        .map(|s| s.command)
        .collect()
}

/// Window title of the list for a session kind.
pub fn window_title(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::Route => "Shortcuts – Interactive Routing",
        SessionKind::PairRoute => "Shortcuts – Interactive Differential Pair Routing",
        SessionKind::Tune => "Shortcuts – Interactive Length Tuning",
        SessionKind::PairTune => "Shortcuts – Interactive Differential Pair Length Tuning",
        SessionKind::SkewTune => "Shortcuts – Interactive Pair Skew Tuning",
        SessionKind::Drag => "Shortcuts – Dragging",
    }
}

const OPEN: &str = "tr_route_shortcuts_open";

/// Whether the list is open (it belongs to the running command and is closed with it).
pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new(OPEN)).unwrap_or(false))
}

pub fn set_open(ctx: &egui::Context, open: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(OPEN), open));
}

/// The Shift+F1 list of `kind` while it is open: one row per shortcut – keys, what they do. Closed by ×, Esc (the
/// route behind it keeps its head) or Shift+F1 again.
pub fn shortcuts_window(ctx: &egui::Context, kind: SessionKind) {
    if !is_open(ctx) {
        return;
    }
    let mut open = true;
    let dlg = crate::prompt_window(ctx, window_title(kind))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            egui::Grid::new("route_shortcuts")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    for s in shortcuts_of(kind) {
                        ui.label(egui::RichText::new(s.keys).monospace().strong());
                        ui.label(s.what);
                        ui.end_row();
                    }
                });
        });
    crate::esc_closes(ctx, &dlg, &mut open);
    if !open {
        set_open(ctx, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_session_lists_its_keys_once_and_only_its_own() {
        for kind in [
            SessionKind::Route,
            SessionKind::PairRoute,
            SessionKind::Tune,
            SessionKind::PairTune,
            SessionKind::SkewTune,
        ] {
            let rows: Vec<&Shortcut> = shortcuts_of(kind).collect();
            let mut keys: Vec<&str> = rows.iter().map(|s| s.keys).collect();
            keys.sort_unstable();
            let n = keys.len();
            keys.dedup();
            assert_eq!(keys.len(), n, "{kind:?}: a key combination is listed twice");
            for must in [
                Command::Place,
                Command::Pause,
                Command::ToggleHud,
                Command::Shortcuts,
                Command::Cancel,
            ] {
                assert!(rows.iter().any(|s| s.command == must), "{kind:?} {must:?}");
            }
        }
        let has = |kind, c| shortcuts_of(kind).any(|s| s.command == c);
        assert!(has(SessionKind::Route, Command::NextMode));
        assert!(has(SessionKind::Route, Command::NextCorner));
        assert!(!has(SessionKind::PairRoute, Command::NextMode));
        // the pair's own corner keys (spec §5), and only the pair's
        for c in [
            Command::NextCorner,
            Command::FlipStart,
            Command::RadiusDown,
            Command::RadiusUp,
        ] {
            assert!(has(SessionKind::PairRoute, c), "{c:?}");
        }
        for kind in [
            SessionKind::Route,
            SessionKind::Tune,
            SessionKind::PairTune,
            SessionKind::SkewTune,
            SessionKind::Drag,
        ] {
            for c in [Command::FlipStart, Command::RadiusDown, Command::RadiusUp] {
                assert!(!has(kind, c), "{kind:?} {c:?}");
            }
        }
        assert!(has(SessionKind::PairRoute, Command::NextLayer));
        assert!(!has(SessionKind::Tune, Command::NextLayer));
        // the tuning commands: pattern keys on all three, arc corners not on a pair, no routing keys
        for kind in [
            SessionKind::Tune,
            SessionKind::PairTune,
            SessionKind::SkewTune,
        ] {
            for c in [
                Command::AmplitudeDown,
                Command::AmplitudeUp,
                Command::SpaceDown,
                Command::SpaceUp,
                Command::MiterDown,
                Command::MiterUp,
                Command::Gauge,
            ] {
                assert!(has(kind, c), "{kind:?} {c:?}");
            }
            assert!(!has(kind, Command::NextMode), "{kind:?}");
            assert!(!has(kind, Command::RadiusUp), "{kind:?}");
        }
        assert!(has(SessionKind::Tune, Command::NextCorner));
        assert!(has(SessionKind::SkewTune, Command::NextCorner));
        assert!(!has(SessionKind::PairTune, Command::NextCorner));
        assert!(!has(SessionKind::Route, Command::AmplitudeUp));
        assert!(!has(SessionKind::PairRoute, Command::Gauge));
        for kind in [SessionKind::Route, SessionKind::PairRoute] {
            assert!(has(kind, Command::ToggleLookAhead), "{kind:?}");
            assert!(has(kind, Command::StepBack), "{kind:?}");
        }
        assert!(!has(SessionKind::Tune, Command::ToggleLookAhead));
        assert!(!has(SessionKind::Tune, Command::StepBack));
        // Q-095: width / via keys of a single route, width-gap of a pair – nowhere else
        assert!(has(SessionKind::Route, Command::WidthNext));
        assert!(has(SessionKind::Route, Command::ViaNext));
        assert!(has(SessionKind::PairRoute, Command::PairWidthGapNext));
        for kind in [SessionKind::PairRoute, SessionKind::Tune, SessionKind::Drag] {
            assert!(!has(kind, Command::WidthNext), "{kind:?}");
            assert!(!has(kind, Command::ViaNext), "{kind:?}");
        }
        assert!(!has(SessionKind::Route, Command::PairWidthGapNext));
        assert!(has(SessionKind::Route, Command::ClearanceBoundary));
        assert!(has(SessionKind::PairRoute, Command::ClearanceBoundary));
        assert!(!has(SessionKind::Tune, Command::ClearanceBoundary));
        // a drag: no click, no pause – release, mode, arcs, vertex action, display, list, cancel; every key once
        let rows: Vec<&Shortcut> = shortcuts_of(SessionKind::Drag).collect();
        let cmds: Vec<Command> = rows.iter().map(|s| s.command).collect();
        assert_eq!(
            cmds,
            [
                Command::Place,
                Command::NextMode,
                Command::NextCorner,
                Command::VertexAction,
                Command::ToggleHud,
                Command::Shortcuts,
                Command::Cancel
            ]
        );
        let mut keys: Vec<&str> = rows.iter().map(|s| s.keys).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), rows.len());
    }
}
