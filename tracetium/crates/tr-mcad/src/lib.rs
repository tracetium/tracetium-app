//! tr-mcad – read-only MCAD live-link core (assembly snapshot, lightweight 3D
//! model references, structural diff, and content-addressed file watcher).
//!
//! Clean room (`MIT OR Apache-2.0`): reads project and board files through
//! `tr-io-refeda` and `tr-io-kicad` without modifying any design file on disk.

pub mod diff;
pub mod kicad_models;
pub mod snapshot;
pub mod solidcraft;
#[cfg(not(target_arch = "wasm32"))]
pub mod solidcraft_link;
#[cfg(not(target_arch = "wasm32"))]
mod solidcraft_outline;
pub mod source;
pub mod watcher;

pub use diff::{BoardChangeKind, McadBoardDiff, McadDiff, McadPartChange, PartChangeKind};
pub use snapshot::{
    export_models_dir, transform_from_3d, transform_to_3d, ExportedModels, HarnessSegment3d,
    McadBoardEntry, McadBoardSpec, McadCutout, McadHole, McadModelKind, McadModelRef,
    McadPlacedPart, McadProfile, McadProfileSeg, McadSide, McadSlot, McadSnapshot, McadWarning,
    McadWarningKind, Transform4x4, DEFAULT_PLACEHOLDER_BBOX_MM, IDENTITY_4X4,
};
pub use source::{AssemblyBoardInput, LoadedProject, McadError, ProjectKind, ProjectSource};
pub use watcher::{ProjectWatcher, WatchEvent, WatcherConfig};
