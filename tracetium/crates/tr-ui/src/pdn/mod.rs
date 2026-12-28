//! Tools › Power Analysis…: the panel with the nets, sources, loads and limits of a power analysis, its own document
//! beside the project, the calculation and its result (docs/pdn-ui.md).
//!
//! * [`setup`] – the documents, their undo steps and files; the only place that changes one;
//! * [`change`] – the changes the panel makes; [`view`] – what it shows; [`panel`] and [`field`] – how it is drawn;
//! * [`run`] – the calculation without the window; [`session`] – its worker thread, the results, Messages and report;
//! * [`tables`] and [`results`] – the tables of a result; [`map`] – the map on the board;
//! * [`impedance`], [`impedance_view`], `impedance_panel`, `z_chart` and [`impedance_session`] – the impedance over
//!   frequency in the same five parts: calculation, what is shown, how it is drawn, its chart, runs;
//! * [`app`] – menu entries, keys, opening, saving and questions.

pub mod app;
pub mod change;
pub mod field;
pub mod impedance;
mod impedance_panel;
mod impedance_report;
pub mod impedance_session;
pub mod impedance_view;
pub mod map;
pub mod panel;
pub mod proposal;
mod proposal_panel;
pub mod results;
pub mod run;
pub mod session;
pub mod setup;
pub mod tables;
pub mod value;
pub mod view;
mod z_chart;

/// State of the power analysis in the application.
pub struct Pdn {
    pub setups: setup::Setups,
    pub panel: panel::Panel,
    /// The calculation under way and the results of the boards.
    pub runs: session::Runs,
    /// What the panel shows now; `Err`: why it shows nothing.
    pub(crate) shown: Result<std::sync::Arc<view::View>, String>,
    /// The setup and the design `shown` was made from.
    pub(crate) shown_key: Option<app::ViewKey>,
    /// The same for the Impedance part, while it is shown.
    pub(crate) impedance: Option<(
        impedance_session::Key,
        std::sync::Arc<impedance_view::ImpedanceView>,
    )>,
    pub(crate) question: Option<app::Question>,
    pub(crate) open_window: Option<app::OpenWindow>,
    /// Ctrl+S while a field had the keyboard: save in the frame after the field has given its value.
    pub(crate) save_at: Option<u64>,
}

impl Default for Pdn {
    fn default() -> Pdn {
        Pdn {
            setups: setup::Setups::default(),
            panel: panel::Panel::default(),
            runs: session::Runs::default(),
            shown: Err(app::NO_BOARD.into()),
            shown_key: None,
            impedance: None,
            question: None,
            open_window: None,
            save_at: None,
        }
    }
}
