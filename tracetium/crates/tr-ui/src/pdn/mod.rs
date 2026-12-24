//! The power analysis setup of a board as a document of the application (docs/pdn-ui.md, step 6c). Its panel comes
//! with the next change; nothing in the menus leads here yet.

pub mod setup;

/// State of the power analysis in the application.
#[derive(Default)]
pub struct Pdn {
    pub setups: setup::Setups,
}
