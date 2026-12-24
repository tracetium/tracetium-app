//! The welcome tour: a few cards that point at the parts of the window (Help › Welcome Tour…, Start page › Take the
//! Tour). The program shows it by itself once, at its first start. Nothing is blocked while it is open; Skip Tour, × and
//! Esc end it.
use crate::{prompt_window, theme};
use std::path::Path;

/// Help menu item that starts the tour.
pub const MENU_LABEL: &str = "Welcome Tour…";

/// Start page button that starts the tour (unlike the menu label, so a menu entry is never found twice).
pub const START_LABEL: &str = "Take the Tour";

/// Marker file in the per-user config folder: the tour was shown by itself.
const SEEN_FILE: &str = "tour_shown.txt";

/// The part of the window a card points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    FileMenu,
    Projects,
    Properties,
    Messages,
    Search,
    Bulb,
}

pub struct Card {
    pub title: &'static str,
    pub text: &'static str,
    pub target: Option<Target>,
}

pub const CARDS: &[Card] = &[
    Card {
        title: "Welcome to Tracetium",
        text: "This short tour shows where the main things are. You can start it again from the Help menu.",
        target: None,
    },
    Card {
        title: "Open or create a project",
        text: "The File menu opens a project or creates a new one. The Start page has a button for opening one too.",
        target: Some(Target::FileMenu),
    },
    Card {
        title: "Projects",
        text: "The sheets, boards and libraries of the open project. Double-click one to open it, right-click for more. \
               If the panel is closed, View › Panels › Projects brings it back.",
        target: Some(Target::Projects),
    },
    Card {
        title: "Properties",
        text: "Select an object on a sheet or a board and change its values here. \
               If the panel is closed, View › Panels › Properties brings it back.",
        target: Some(Target::Properties),
    },
    Card {
        title: "Messages",
        text: "Results of checks, warnings and errors. \
               If the panel is closed, View › Panels › Messages brings it back.",
        target: Some(Target::Messages),
    },
    Card {
        title: "Search for anything",
        text: "Type a part of a command's name, a part or a net. Ctrl+Shift+P does the same.",
        target: Some(Target::Search),
    },
    Card {
        title: "The light bulb",
        text: "Quick guides: how to place parts, route the board, check it and make the production files.",
        target: Some(Target::Bulb),
    },
];

/// The running tour: the index of the card shown.
#[derive(Debug, Default)]
pub struct Tour {
    at: Option<usize>,
}

/// What the user asked for on the last card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    None,
    OpenGuides,
}

impl Tour {
    pub fn start(&mut self) {
        self.at = Some(0);
    }

    pub fn is_open(&self) -> bool {
        self.at.is_some()
    }

    /// Start the tour if it has never shown itself for this user. Without a config folder it does not start: it could
    /// not be remembered and would come back at every start.
    pub fn start_once(&mut self, config_dir: Option<&Path>) -> Result<bool, String> {
        let Some(dir) = config_dir else {
            return Ok(false);
        };
        let file = dir.join(SEEN_FILE);
        if file.exists() {
            return Ok(false);
        }
        std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::write(&file, "The welcome tour was shown.\n"))
            .map_err(|e| format!("{}: {e}", file.display()))?;
        self.start();
        Ok(true)
    }
}

fn key(target: Target) -> egui::Id {
    egui::Id::new(("tr_tour_target", target))
}

/// Remember where `target` is drawn in this frame (main window only: the cards are drawn there).
pub(crate) fn mark(ctx: &egui::Context, target: Target, rect: egui::Rect) {
    if ctx.viewport_id() == egui::ViewportId::ROOT {
        let frame = ctx.cumulative_frame_nr();
        ctx.data_mut(|d| d.insert_temp(key(target), (frame, rect)));
    }
}

/// Where `target` was drawn in this frame; `None` for a closed panel or one in a window of its own.
fn rect_of(ctx: &egui::Context, target: Target) -> Option<egui::Rect> {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<(u64, egui::Rect)>(key(target)))
        .filter(|(f, r)| *f == frame && r.is_positive())
        .map(|(_, r)| r)
}

/// Outer size of a card, enough for the longest text (the window itself fits its content).
const SIZE: egui::Vec2 = egui::vec2(360.0, 170.0);
const GAP: f32 = 12.0;

/// Upper left corner of the card: below the target, else above it, right of it or left of it (a panel: beside it first),
/// whatever fits into `screen`; in the middle without a target.
fn place(screen: egui::Rect, target: Option<egui::Rect>) -> egui::Pos2 {
    let Some(t) = target else {
        return screen.center() - SIZE * 0.5;
    };
    let x = t.center().x - SIZE.x * 0.5;
    // beside a tall panel the card stands at its head, where its content begins
    let y = t.top() + GAP;
    let inner = screen.shrink(GAP);
    let mut spots = [
        (
            t.bottom() + GAP + SIZE.y <= inner.bottom(),
            egui::pos2(x, t.bottom() + GAP),
        ),
        (
            t.top() - GAP - SIZE.y >= inner.top(),
            egui::pos2(x, t.top() - GAP - SIZE.y),
        ),
        (
            t.right() + GAP + SIZE.x <= inner.right(),
            egui::pos2(t.right() + GAP, y),
        ),
        (
            t.left() - GAP - SIZE.x >= inner.left(),
            egui::pos2(t.left() - GAP - SIZE.x, y),
        ),
    ];
    // a panel is taller than the card: beside it, not over the next panel of its column
    if t.height() > SIZE.y {
        spots.rotate_left(2);
    }
    let at = spots
        .iter()
        .find(|(fits, _)| *fits)
        .map_or(screen.center() - SIZE * 0.5, |(_, p)| *p);
    let max = (inner.max - SIZE).max(inner.min);
    at.clamp(inner.min, max)
}

/// The card of the running tour and the frame around what it points at.
pub(crate) fn window(ctx: &egui::Context, tour: &mut Tour) -> Outcome {
    let Some(at) = tour.at else {
        return Outcome::None;
    };
    let Some(card) = CARDS.get(at) else {
        tour.at = None;
        return Outcome::None;
    };
    let pal = theme::palette(ctx);
    let target = card.target.and_then(|t| rect_of(ctx, t));
    if let Some(r) = target {
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("tr_tour_frame"));
        ctx.layer_painter(layer).rect_stroke(
            r,
            4.0,
            egui::Stroke::new(2.0, pal.ac),
            egui::StrokeKind::Inside,
        );
    }
    let mut open = true;
    let mut next = Some(at);
    let mut outcome = Outcome::None;
    let last = at + 1 == CARDS.len();
    let dlg = prompt_window(ctx, card.title)
        // one window for all cards, whatever its title
        .id(egui::Id::new("tr_tour_card"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .constrain_to(ctx.content_rect())
        // fixed: egui puts a window that can be dragged by its title bar back to where it was
        .fixed_pos(place(ctx.content_rect(), target))
        .show(ctx, |ui| {
            ui.set_width(SIZE.x - 24.0);
            ui.label(card.text);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.weak(format!("{} of {}", at + 1, CARDS.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let main = |text: &str| {
                        egui::Button::new(egui::RichText::new(text).color(pal.ac_tx)).fill(pal.ac)
                    };
                    if last {
                        if ui.add(main("Finish Tour")).clicked() {
                            next = None;
                        }
                        if ui.button("Show the Guides").clicked() {
                            next = None;
                            outcome = Outcome::OpenGuides;
                        }
                    } else if ui.add(main("Next")).clicked() {
                        next = Some(at + 1);
                    }
                    if at > 0 && ui.button("Back").clicked() {
                        next = Some(at - 1);
                    }
                    if !last && ui.button("Skip Tour").clicked() {
                        next = None;
                    }
                });
            });
        });
    crate::esc_closes(ctx, &dlg, &mut open);
    tour.at = next.filter(|_| open);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tour_shows_itself_once() {
        let dir = std::env::temp_dir().join(format!("tr_tour_once_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut t = Tour::default();
        assert_eq!(t.start_once(None), Ok(false));
        assert!(!t.is_open(), "no folder to remember it in");
        assert_eq!(t.start_once(Some(&dir)), Ok(true));
        assert!(t.is_open());
        let mut second = Tour::default();
        assert_eq!(second.start_once(Some(&dir)), Ok(false));
        assert!(!second.is_open());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_card_stays_on_the_screen_and_off_its_target() {
        let r = |x0, y0, x1, y1| egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
        let screen = r(0.0, 0.0, 1280.0, 800.0);
        for t in [
            r(4.0, 2.0, 40.0, 22.0),        // File menu
            r(0.0, 30.0, 220.0, 780.0),     // left column
            r(1000.0, 30.0, 1280.0, 780.0), // right column
            r(220.0, 600.0, 1000.0, 780.0), // bottom panel
            r(1250.0, 2.0, 1276.0, 22.0),   // light bulb
        ] {
            let card = egui::Rect::from_min_size(place(screen, Some(t)), SIZE);
            assert!(screen.contains_rect(card), "{t:?}: {card:?}");
            assert!(!card.intersects(t), "{t:?}: {card:?}");
        }
        // a window smaller than the card
        let tiny = r(0.0, 0.0, 200.0, 100.0);
        assert!(place(tiny, Some(r(0.0, 0.0, 10.0, 10.0))).x.is_finite());
    }
}
