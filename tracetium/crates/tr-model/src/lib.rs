//! # tr-model – Tracetium document model
//!
//! v0 covers the **PCB side** (the schematic side follows in R1/R2): units, layers + stack-up, nets, net classes,
//! differential pairs, components, pads (simple + custom shapes, holes, slots, plated / non-plated, per-pad mask and
//! clearance overrides), tracks, arcs, vias (through / blind / buried), fills, regions, polygon pours with settings,
//! texts, board outline + cut-outs, keepouts and design rules – with stable object IDs, a read-only query API
//! ([`Board`]) and a builder / edit entry ([`BoardBuilder`]).
//!
//! Conventions (see `README.md`):
//! * coordinates: `i64`, 1 unit = 10 pm ([`units`]); Y up; angles in degrees CCW.
//! * copper layers: `Layer::Copper(0)` = top … `Copper(n-1)` = bottom.
//! * all primitive positions are absolute (component transforms already applied).
//! * IDs: one counter per board for all kinds, never reused ([`ids`]).
//!
//! Licence: MIT OR Apache-2.0. Clean room – written from file observations and public documentation only.

#![doc = ""]
#[doc = include_str!("../README.md")]
#[cfg(doctest)]
pub struct ReadmeDoctests;

mod absent_members;
pub mod assembly;
pub mod assembly_check;
pub mod assembly_connector;
pub mod assembly_file;
pub mod assembly_harness;
pub mod assembly_link;
pub mod assembly_mate;
pub mod assembly_part;
pub mod assembly_part_connector;
pub mod assembly_tubes;
pub mod assembly_view;
pub mod board;
pub mod bounds;
pub mod component_texts;
pub mod contour_edit;
pub mod dimension;
pub mod drc_options;
pub mod grid;
pub mod harness;
pub mod harness_file;
pub mod harness_lib;
pub mod harness_lib_file;
pub mod harness_lookup;
pub mod ids;
pub mod layer;
pub mod line_dots;
mod mask_opening;
mod mask_reach;
pub mod our_id;
pub mod our_json;
pub mod outline;
mod part_regions;
pub mod pcb;
mod pour_edge;
pub mod query;
pub mod rule_factory;
pub mod rule_fields;
pub mod rule_lengths;
pub mod rule_record;
pub mod rule_types;
pub mod rules;
pub mod sch;
pub mod shape;
pub mod simple_scope;
pub mod store;
pub mod tuning;
pub mod units;

pub use board::{
    Board, BoardBuilder, Change, ComponentParts, CopperRef, Defaults, DrillMark, DrillSymbols,
    FootprintRecords, ObjDesc, ObjKind, SmartUnion,
};
pub use dimension::{DimArc, DimLine, DimText, Dimension};
pub use drc_options::{DrcFlag, DrcList, DrcOptions};
pub use grid::{BoardGrid, GridDraw, GuideKind, PolarGrid, SnapGuide};
pub use ids::*;
pub use layer::{CopperKind, DielectricKind, Layer, LayerSet, MaskCoat, Side, StackEntry, Stackup};
pub use pcb::*;
pub use rule_types::{RuleCategory, RuleType, RuleTypeInfo, RuleUse, RULE_TYPES};
pub use rules::{NetScope, PlaneConnection, Range3, Rule, RuleKind, Scope};
pub use shape::{ArcEdge, Contour, Shape, Vertex};
pub use simple_scope::SimpleScope;
pub use store::{HasId, Store};
pub use units::{mil, mm, Angle, Coord, Point, Rect};

/// Model version (bump on any change; breaking changes are listed in CHANGES.md).
pub const MODEL_VERSION: &str = "0.8.0";
