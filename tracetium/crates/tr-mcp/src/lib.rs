//! The application as an MCP server (Model Context Protocol) over stdin / stdout.
//!
//! `tracetium --mcp` shows the normal window and, in the same process, answers a chat client's tool calls. There is no
//! listening port, no sidecar and no second copy of the model: a reader thread only splits stdin into lines and wakes
//! the UI; every tool runs on the UI thread between two frames ([`pump::Pump::frame`]) and calls the same commands the
//! menus call ([`session`]). stdout carries protocol lines only.
//!
//! Layers: [`proto`] (JSON-RPC framing) → [`server`] (initialize / tools/list / tools/call) → [`tools`] (the tool
//! table with JSON schemas, checked by [`schema`]) → [`session`] (one function per tool) with the limits of [`safety`].
//! [`client`] is the test client of the installed-app proof. [`export`] writes the same design facts without a window
//! (`tracetium --export-design`, Q-225) with the sheet tiles of [`tiles`]. [`mcad`] writes the boards for a mechanical
//! design program (`tracetium --mcad-snapshot`, Q-237).

pub mod assembly;
mod board_footprints;
pub mod client;
mod client_harness;
mod client_kicad;
mod client_lib;
mod client_pict;
mod client_power;
pub mod export;
pub mod harness;
pub mod image;
pub mod library;
pub mod library_symbol;
pub mod mcad;
mod power;
pub mod proto;
pub mod pump;
pub mod safety;
pub mod schema;
pub mod server;
pub mod session;
pub mod tiles;
pub mod tools;

pub use pump::Pump;
pub use server::Server;
