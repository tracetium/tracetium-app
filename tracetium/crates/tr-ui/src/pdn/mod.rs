//! Tools › Power Analysis…

pub mod setup;
pub mod value;

/// State of the power analysis in the application.
#[derive(Default)]
pub struct Pdn {
    pub setups: setup::Setups,
}
