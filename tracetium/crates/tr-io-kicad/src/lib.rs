//! # tr-io-kicad – native KiCad project files
//!
//! Tracetium opens and saves KiCad projects as they are: no conversion step, and a file saved here stays a KiCad file
//! of the format version it was read in.
//!
//! Clean room (ARCHITECTURE.md §1.3): written only from the published file-format documentation, release notes and
//! black-box observation of files and of the command-line tool's behaviour – no GPL / AGPL source was read.
//!
//! * [`sexpr`] – lossless S-expression tree: every byte of a file is kept, an unedited tree writes the file back
//!   exactly.
//! * [`num`] – exact decimal millimetres ↔ model units.
//! * [`symbols`] – library symbols (units, body styles, pins, graphics, properties) and the symbol library file
//!   reader with its format-version gate.
//! * [`sch_read`] – a schematic sheet file → the model's sheet, with a link from every object to its list.
//! * [`pcb_read`] – a board file → the model's board (layers, nets, footprints with pads, tracks, vias, zones,
//!   graphics, texts, outline), with a link from every object to its list.
//! * [`sch_write`] – an edited sheet saved by patching the file's own tree (moves, texts, deletions, new wires /
//!   junctions / labels); what cannot be written yet is refused, never dropped.
//! * [`sch_place`] – a symbol that is new on a sheet (Place › Part): from the sheet's own library symbols or from a
//!   symbol library file, embedded on the way.
//! * [`pcb_write`] – an edited board saved the same way (footprints moved / turned, tracks, vias, deletions, new
//!   tracks and vias).
//! * [`pcb_lib`] – a footprint of a library file as the list and the model a board holds for it.
//! * [`libfile`] – a footprint library file read on its own: the model of its footprint and what the model lacks.
//! * [`project`] – the sheet files of a design, found through the sheet symbols from the root sheet.
//! * [`rules`] – net classes and board constraints of the project file → net classes and design rules.
//! * [`rules_write`] – edited rule values written back into the project file's own text (value spans only).
//! * [`libtable`] – the library tables beside a project file (read only).
//! * [`lockfile`] – the lock file the other program leaves beside a sheet or board it has open (read only).

pub mod blank;
pub mod libfile;
pub mod libtable;
pub mod lockfile;
pub mod num;
pub mod pcb_lib;
pub mod pcb_read;
mod pcb_stack;
pub mod pcb_write;
pub mod prl;
pub mod project;
pub mod range;
mod rule_area;
pub mod rules;
pub mod rules_write;
mod sch_fields;
pub mod sch_place;
pub mod sch_read;
pub mod sch_write;
pub mod sexpr;
pub mod symbols;
