//! tr-3d – 3D side of Tracetium.
//!
//! * [`p21`]: ISO 10303-21 reader/writer (own implementation).
//! * [`brep`]: direct B-rep entity writer (extruded profiles, hand-built faces).
//! * [`assembly`]: PCB → STEP AP214 assembly export without a CAD kernel.
//! * [`check`]: syntax, reference and topology validator.
//! * [`scene`]: body/placement resolution for STEP shape structure.
//! * [`mesh`], [`glb`], [`cache`]: truck tessellation, glTF writer, mesh cache.
//! * [`collide`]: collisions between placed solids and cables.
//! * [`route`]: the ways of cables around placed solids and around each other.
//! * [`synth`]: synthetic test models.

pub mod assembly;
pub mod boardcheck;
pub mod brep;
pub mod cache;
pub mod cbs;
pub mod check;
pub mod collide;
pub mod facemesh;
pub mod facet;
pub mod font;
pub mod from_model;
pub mod fuzz;
pub mod geom;
pub mod glb;
pub mod layers;
pub mod mask;
pub mod mesh;
pub mod p21;
pub mod perf;
pub mod pgeom;
pub mod recolour;
pub mod reseam;
pub mod route;
pub mod scene;
pub mod stl;
pub mod style;
pub mod subface;
pub mod synth;
pub mod tess;
pub mod units;
pub mod uvfix;
pub mod vet;
pub mod view;
