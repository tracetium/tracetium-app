//! # tr-render – 2D drawing of schematic sheets (R1 v0)
//!
//! v0 emits `egui` shapes (tessellated by epaint, drawn by egui-wgpu – one GPU pipeline inside the app). The view keeps
//! world → screen transform; culling by bounding box keeps big sheets cheap. A dedicated instanced wgpu pipeline
//! replaces the shape path when the frame budget (p95 < 16 ms on the largest sheet) needs it.

pub mod area_mesh;
pub mod big_text;
pub mod board;
pub mod board_body;
mod board_cull;
mod board_cuts;
pub mod board_hover;
pub mod board_inventory;
pub mod board_part;
pub mod board_pick;
pub mod board_sink;
pub mod directive;
pub mod harness;
pub mod line_ends;
pub mod linestyle;
pub mod net_colours;
pub mod net_label;
pub mod noerc;
pub mod off_sheet;
pub mod palette;
pub mod pick;
pub mod pinsym;
pub mod port;
pub mod power;
pub mod power_map;
pub mod raster;
pub mod selfilter;
pub mod sheet;
pub mod sheet_entry;
pub mod sheet_fonts;
pub mod sheet_pdf;
pub mod special;
pub mod textlayout;
mod triangulate;
pub mod view;
pub mod viewcfg;

pub use sheet::{
    inventory, inventory_headless, inventory_with_stats, paint_sheet, Inventory, InventoryRow,
    KindClass, PaintStats, Verdict,
};
pub use view::View;
