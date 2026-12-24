//! Tools › Power Analysis…: the panel with the nets, sources, loads and limits of a power analysis, its own document
//! beside the project, the calculation and its result (docs/pdn-ui.md). Nothing in the menus leads here until
//! [`IN_MENUS`] is switched on.
//!
//! * [`setup`] – the documents, their undo steps and files; the only place that changes one;
//! * [`change`] – the changes the panel makes; [`view`] – what it shows; [`panel`] and [`field`] – how it is drawn;
//! * [`run`] – the calculation without the window; [`session`] – its worker thread, the results, Messages and report;
//! * [`tables`] and [`results`] – the tables of a result; [`map`] – the map on the board;
//! * [`app`] – menu entries, keys, opening, saving and questions.

pub mod app;
pub mod change;
pub mod field;
pub mod map;
pub mod panel;
pub mod results;
pub mod run;
pub mod session;
pub mod setup;
pub mod tables;
pub mod value;
pub mod view;

/// The menus, the Start page and the Projects panel lead to the power analysis. Off until the solver is part of
/// the main branch; tests switch [`Pdn::in_menus`] on.
pub const IN_MENUS: bool = false;

/// State of the power analysis in the application.
pub struct Pdn {
    pub in_menus: bool,
    pub setups: setup::Setups,
    pub panel: panel::Panel,
    /// The calculation under way and the results of the boards.
    pub runs: session::Runs,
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
            runs: session::Runs::default(),
            shown: Err(app::NO_BOARD.into()),
            shown_key: None,
            question: None,
            given_up: Default::default(),
            open_window: None,
            save_at: None,
        }
    }
}
