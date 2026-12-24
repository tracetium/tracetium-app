//! The preset views of a board's 3D view: Top, Bottom, Front, Back, Left, Right, Isometric – View › 3D View Control, the
//! right-click menu of the 3D view and its keys. Each preset shows the whole board.
//!
//! RefEDA has two rows of keys, one on the main keyboard and one on the number pad. The UI library reports a digit of
//! the number pad as the same key as the digit above the letters, so one set of keys serves both here:
//! * 0, 7, 9 and Ctrl+1, 3, 7 are RefEDA's keys, and so is 1 (its number pad).
//! * 8 is "orthogonal" there, without a documented direction: the isometric view here (UNVERIFIED).
//! * 3 without Ctrl stays 3D Layout Mode, so Left has no key; the menus have it.
//!
//! UNVERIFIED (not documented for RefEDA): the angles of the isometric views, the direction of the 90° turn and which
//! way up the bottom view is.
use crate::assembly_3d::fit_oriented;
use crate::view3d::{Camera, Scene3d, View3d};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

/// Tilt of a true isometric view: the angle between a cube's diagonal and its edge, acos(1 / √3).
const ISOMETRIC_TILT: f32 = 0.955_316_6;

/// A preset direction of the 3D view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// From above, the board as the 2D view draws it.
    Top,
    /// From above, turned clockwise by 90°.
    TopTurned,
    /// From below, turned over about the vertical axis of the 2D view: +Y stays up, as the 2D view's flipped board.
    Bottom,
    /// Onto the −Y edge, the top side up.
    Front,
    /// Onto the +Y edge, the top side up.
    Back,
    /// Onto the −X edge, the top side up.
    Left,
    /// Onto the +X edge, the top side up.
    Right,
    /// From above onto the front right corner.
    Isometric,
    /// From below onto the front right corner.
    IsometricBelow,
}

impl Preset {
    /// Every preset, in menu order.
    pub const ALL: [Preset; 9] = [
        Preset::Top,
        Preset::TopTurned,
        Preset::Bottom,
        Preset::Front,
        Preset::Back,
        Preset::Left,
        Preset::Right,
        Preset::Isometric,
        Preset::IsometricBelow,
    ];

    /// Menu text: the name and the key, as the other entries of the View menu.
    pub fn label(self) -> &'static str {
        match self {
            Preset::Top => "Top  0",
            Preset::TopTurned => "Top, Turned 90°  9",
            Preset::Bottom => "Bottom  Ctrl+1",
            Preset::Front => "Front  7",
            Preset::Back => "Back  Ctrl+7",
            Preset::Left => "Left",
            Preset::Right => "Right  Ctrl+3",
            Preset::Isometric => "Isometric  8",
            Preset::IsometricBelow => "Isometric from Below  Ctrl+8",
        }
    }

    /// Yaw and pitch of [`Camera`] for this view.
    pub fn angles(self) -> (f32, f32) {
        match self {
            Preset::Top => (0.0, 0.0),
            Preset::TopTurned => (FRAC_PI_2, 0.0),
            Preset::Bottom => (PI, PI),
            Preset::Front => (0.0, FRAC_PI_2),
            Preset::Back => (PI, FRAC_PI_2),
            Preset::Left => (-FRAC_PI_2, FRAC_PI_2),
            Preset::Right => (FRAC_PI_2, FRAC_PI_2),
            Preset::Isometric => (FRAC_PI_4, ISOMETRIC_TILT),
            Preset::IsometricBelow => (FRAC_PI_4, PI - ISOMETRIC_TILT),
        }
    }

    /// The camera of this view with the whole scene in `rect`.
    pub fn camera(self, scene: &Scene3d, rect: egui::Rect) -> Camera {
        let (yaw, pitch) = self.angles();
        fit_oriented(scene, rect, yaw, pitch)
    }

    /// The preset whose key was pressed in this frame.
    fn pressed(i: &egui::InputState) -> Option<Preset> {
        use egui::Key;
        let keys: &[(Key, Preset)] = if !i.modifiers.any() {
            &[
                (Key::Num0, Preset::Top),
                (Key::Num1, Preset::Top),
                (Key::Num7, Preset::Front),
                (Key::Num8, Preset::Isometric),
                (Key::Num9, Preset::TopTurned),
            ]
        } else if i.modifiers.command_only() {
            &[
                (Key::Num1, Preset::Bottom),
                (Key::Num3, Preset::Right),
                (Key::Num7, Preset::Back),
                (Key::Num8, Preset::IsometricBelow),
            ]
        } else {
            &[]
        };
        keys.iter()
            .find(|(k, _)| i.key_pressed(*k))
            .map(|(_, p)| *p)
    }
}

/// The menu entries of the presets; the one clicked in this frame.
fn entries(ui: &mut egui::Ui) -> Option<Preset> {
    let mut chosen = None;
    for p in Preset::ALL {
        if matches!(p, Preset::Front | Preset::Isometric) {
            ui.separator();
        }
        if ui.button(p.label()).clicked() {
            chosen = Some(p);
            ui.close();
        }
    }
    chosen
}

/// View › 3D View Control. `view` is the 3D view of the active board; a board shown in 2D changes to 3D Layout Mode.
pub fn view_menu(ui: &mut egui::Ui, view: Option<&mut View3d>) {
    ui.add_enabled_ui(view.is_some(), |ui| {
        let menu = ui.menu_button("3D View Control", entries);
        menu.response
            .on_hover_text("Turn the 3D view of the board to a preset direction")
            .on_disabled_hover_text("Open a board (PCB document) first");
        if let (Some(p), Some(v)) = (menu.inner.flatten(), view) {
            v.on = true;
            v.preset = Some(p);
        }
    });
}

/// The keys and the right-click menu of the 3D view drawn at `resp`, and a preset chosen in the View menu.
pub fn apply(ui: &egui::Ui, resp: &egui::Response, view: &mut View3d, scene: &Scene3d) {
    if resp.hovered() && !ui.ctx().egui_wants_keyboard_input() {
        if let Some(p) = ui.input(Preset::pressed) {
            view.preset = Some(p);
        }
    }
    resp.context_menu(|ui| {
        if let Some(p) = entries(ui) {
            view.preset = Some(p);
        }
    });
    if let Some(p) = view.preset.take() {
        view.camera = Some(p.camera(scene, resp.rect));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 100 × 60 × 2 mm box with a corner at (10, 20, 0).
    fn scene() -> Scene3d {
        Scene3d {
            min: [10.0, 20.0, 0.0],
            max: [110.0, 80.0, 2.0],
            ..Default::default()
        }
    }

    fn rect() -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(50.0, 30.0), egui::vec2(800.0, 600.0))
    }

    /// Where a step of 1 mm along the world direction `d` goes in the view: right, up, towards the viewer.
    fn seen(p: Preset, d: [f32; 3]) -> [i32; 3] {
        let cam = p.camera(&scene(), rect());
        let at = [0, 1, 2].map(|k| cam.target[k] + d[k]);
        cam.view(at).map(|v| (v * 1000.0).round() as i32)
    }

    #[test]
    fn every_straight_preset_shows_its_side_with_the_right_edge_up() {
        const X: [f32; 3] = [1.0, 0.0, 0.0];
        const Y: [f32; 3] = [0.0, 1.0, 0.0];
        const Z: [f32; 3] = [0.0, 0.0, 1.0];
        let neg = |v: [f32; 3]| v.map(|c| -c);
        // (preset, world direction to the right, up, towards the viewer)
        for (p, right, up, near) in [
            (Preset::Top, X, Y, Z),
            (Preset::TopTurned, Y, neg(X), Z),
            (Preset::Bottom, neg(X), Y, neg(Z)),
            (Preset::Front, X, Z, neg(Y)),
            (Preset::Back, neg(X), Z, Y),
            (Preset::Left, neg(Y), Z, neg(X)),
            (Preset::Right, Y, Z, X),
        ] {
            assert_eq!(seen(p, right), [1000, 0, 0], "{p:?}: right");
            assert_eq!(seen(p, up), [0, 1000, 0], "{p:?}: up");
            assert_eq!(seen(p, near), [0, 0, 1000], "{p:?}: towards the viewer");
        }
    }

    #[test]
    fn the_isometric_presets_shorten_the_three_axes_alike() {
        for (p, z_near) in [(Preset::Isometric, 577), (Preset::IsometricBelow, -577)] {
            // towards the viewer: +X (right edge), −Y (front edge) and the top or the bottom side, 1 / √3 each
            assert_eq!(seen(p, [1.0, 0.0, 0.0])[2], 577, "{p:?}");
            assert_eq!(seen(p, [0.0, -1.0, 0.0])[2], 577, "{p:?}");
            assert_eq!(seen(p, [0.0, 0.0, 1.0])[2], z_near, "{p:?}");
            // the board's thickness direction is vertical on the screen, the top side up
            let z = seen(p, [0.0, 0.0, 1.0]);
            assert!(z[0] == 0 && z[1] > 0, "{p:?}: {z:?}");
        }
    }

    #[test]
    fn every_preset_fits_the_whole_board_into_the_view() {
        let (s, r) = (scene(), rect());
        for p in Preset::ALL {
            let cam = p.camera(&s, r);
            let mut seen = egui::Rect::NOTHING;
            for i in 0..8 {
                let c = [0, 1, 2].map(|k| if i >> k & 1 == 0 { s.min[k] } else { s.max[k] });
                seen.extend_with(cam.project(c, r).0);
            }
            assert!(r.contains_rect(seen), "{p:?}: {seen:?}");
            let used = (seen.width() / r.width()).max(seen.height() / r.height());
            assert!((used - 0.9).abs() < 1e-3, "{p:?}: {used}");
            assert!((seen.center() - r.center()).length() < 1e-2, "{p:?}");
        }
    }

    /// From the bottom preset a drag to the right turns the board the same way as after a small tilt.
    #[test]
    fn a_drag_from_the_bottom_view_does_not_change_its_direction_with_the_first_tilt() {
        let start = Preset::Bottom.camera(&scene(), rect());
        let mut flat = start;
        flat.orbit(egui::vec2(10.0, 0.0));
        let mut tilted = start;
        tilted.orbit(egui::vec2(0.0, 10.0));
        let before = tilted.yaw;
        tilted.orbit(egui::vec2(10.0, 0.0));
        assert_eq!(flat.yaw - start.yaw, tilted.yaw - before);
    }

    /// An L on the bottom overlay (mirrored in the board's coordinates, as a board stores it) reads as an L in the
    /// bottom view – the stem on the left, the foot at the bottom right – and is mirrored seen through from above.
    #[test]
    fn a_text_of_the_bottom_side_is_not_mirrored_seen_from_below() {
        use tr_model::{units::mm, Layer, Point, Side};
        let mut b = tr_model::Board::builder(2, mm(1.6));
        b.outline_rect(tr_model::Rect::new(
            Point::new(0, 0),
            Point::new(mm(40.0), mm(30.0)),
        ));
        let t = b.add_text(
            Layer::Overlay(Side::Bottom),
            Point::new(mm(20.0), mm(12.0)),
            mm(6.0),
            "L",
        );
        b.text_mut(t).unwrap().mirrored = true;
        let scene = crate::view3d::build_scene(&b.build(), None);
        // the letter's points in the view: (x to the right, y up)
        let points = |p: Preset| -> Vec<[f32; 2]> {
            let cam = p.camera(&scene, rect());
            scene
                .tris
                .iter()
                .filter(|t| t.color == tr_3d::layers::SILK)
                .flat_map(|t| t.p.map(|q| cam.view(q)))
                .map(|v| [v[0], v[1]])
                .collect()
        };
        // how far right (0 … 1 of the letter's width) its upper half reaches: the stem alone
        let stem = |pts: &[[f32; 2]]| -> (f32, f32) {
            let range = |k: usize, f: &dyn Fn(&&[f32; 2]) -> bool| {
                pts.iter()
                    .filter(f)
                    .map(|p| p[k])
                    .fold((f32::MAX, f32::MIN), |(a, z), v| (a.min(v), z.max(v)))
            };
            let (x, y) = (range(0, &|_| true), range(1, &|_| true));
            let upper = range(0, &|p| p[1] > (y.0 + y.1) / 2.0);
            let part = |v: f32| (v - x.0) / (x.1 - x.0);
            (part(upper.0), part(upper.1))
        };
        let below = points(Preset::Bottom);
        assert!(!below.is_empty(), "the letter is drawn");
        let (from, to) = stem(&below);
        assert!(from < 0.05 && to < 0.5, "from below: {from} … {to}");
        let (from, to) = stem(&points(Preset::Top));
        assert!(from > 0.5 && to > 0.95, "from above: {from} … {to}");
    }
}
