//! Tools › Power Analysis…: the panel with the nets, sources, loads and limits of a power analysis, and its own
//! document beside the project (docs/pdn-ui.md, sections 3.1 to 3.4). The calculation comes with a later step: until
//! then nothing in the menus leads here ([`IN_MENUS`]).
//!
//! * [`setup`] – the documents, their undo steps and files; the only place that changes one;
//! * [`change`] – the changes the panel makes; [`view`] – what it shows; [`panel`] and [`field`] – how it is drawn;
//! * [`app`] – menu entries, keys, opening, saving and questions.

pub mod app;
pub mod change;
pub mod field;
pub mod panel;
pub mod run;
pub mod setup;
pub mod tables;
pub mod value;
pub mod view;

/// The menus, the Start page and the Projects panel lead to the power analysis. Off until the calculation is part of
/// the program; tests switch [`Pdn::in_menus`] on.
pub const IN_MENUS: bool = false;

/// State of the power analysis in the application.
pub struct Pdn {
    pub in_menus: bool,
    pub setups: setup::Setups,
    pub panel: panel::Panel,
    /// What the panel shows now; `Err`: why it shows nothing.
    pub(crate) shown: Result<std::sync::Arc<view::View>, String>,
    /// The setup and the design `shown` was made from.
    pub(crate) shown_key: Option<app::ViewKey>,
    pub(crate) question: Option<app::Question>,
    /// Boards whose changes the user gives up when the close under way goes through; a cancelled one keeps them.
    pub(crate) given_up: std::collections::BTreeSet<String>,
    pub(crate) open_window: Option<app::OpenWindow>,
    /// Ctrl+S while a field had the keyboard: save in the frame after the field has given its value.
    pub(crate) save_at: Option<u64>,
}

impl Default for Pdn {
    fn default() -> Pdn {
        Pdn {
            in_menus: IN_MENUS,
            setups: setup::Setups::default(),
            panel: panel::Panel::default(),
            shown: Err(app::NO_BOARD.into()),
            shown_key: None,
            question: None,
            given_up: Default::default(),
            open_window: None,
            save_at: None,
        }
    }
}
