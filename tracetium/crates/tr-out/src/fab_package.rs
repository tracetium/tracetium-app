//! The fabrication package of a board (QUEUE Q-116, File › Fabrication Outputs › Order PCB…): what a board maker
//! needs in ONE set – the Gerber X2 layers, the drill files and the Gerber job file, the bill of materials and the
//! pick-and-place file – plus the board's parameters as data (what a maker's order form asks for) and a
//! `manifest.json` that lists every file. Built in memory by the functions the single output commands call, so the
//! package cannot differ from them. Nothing here touches the network or the disk.
//!
//! Licence: MIT OR Apache-2.0.

use crate::assembly::Variant;
use crate::gerber::GerberOptions;
use crate::{FabOptions, OutFile};
use tr_model::units::{to_mm, Coord};
use tr_model::{Board, Layer, PadShape, PadStack, RuleKind, Side};

/// What a board maker's order form asks about a board, each value computed from the model by the rule in its
/// comment. A value the model cannot give is `None` – never a guess. Lengths in model units.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BoardParameters {
    /// Copper layers of the stack.
    pub copper_layers: u8,
    /// Width (X) and height (Y) of the bounding box of the board outline; `None` without an outline.
    pub size: Option<(Coord, Coord)>,
    /// Thickness of the stack (every layer of it); `None` when the stack says 0.
    pub thickness: Option<Coord>,
    /// The smallest width of a track or arc on a copper layer – MEASURED on the copper (pour fill primitives and
    /// keep-outs are not routed copper and are left out); `None` without such copper.
    pub min_track_width: Option<Coord>,
    /// The smallest gap of the ENABLED Clearance rules – the rule's own gap and every value of its per object-kind
    /// table (a pair's value replaces the gap for that pair of kinds, so a table value below the gap is what the
    /// design allows there): what the design allows, NOT a measured distance (the design rule check measures);
    /// `None` without such a rule.
    pub min_clearance_rule: Option<Coord>,
    /// The smallest drilled hole of a pad or via (a slot by its width); `None` without holes.
    pub min_hole: Option<Coord>,
    /// The smallest annular ring – (land − hole) / 2 – over the vias and the through pads with a simple land (the
    /// smaller side of the land on any layer); `None` when no such object has a hole.
    pub min_annular_ring: Option<Coord>,
    /// Drilled holes: pads with a hole + vias.
    pub holes: usize,
    /// Of [`BoardParameters::holes`]: slots.
    pub slots: usize,
    /// Vias (every span).
    pub vias: usize,
    /// Fitted components of the variant by the side they are placed on (top, bottom).
    pub components: (usize, usize),
    /// Surface-mount pads of the fitted components by copper side (top, bottom).
    pub smd_pads: (usize, usize),
}

/// The smaller side of a simple pad land; `None` for a free shape.
fn land_min(s: &PadShape) -> Option<Coord> {
    match s {
        PadShape::Simple { size_x, size_y, .. } => Some((*size_x).min(*size_y)),
        PadShape::Custom { .. } => None,
    }
}

/// The parameters of `board` for the parts `variant` fits – see [`BoardParameters`]. The ONE function the Order
/// PCB window, the package manifest and the manufacturability check (R5) take them from.
pub fn board_parameters(board: &Board, variant: &Variant) -> BoardParameters {
    let n = board.copper_count();
    let mut p = BoardParameters {
        copper_layers: n,
        ..Default::default()
    };
    let outline = &board.shape().outline;
    if !outline.is_empty() {
        let r = outline.bbox();
        if !r.is_empty() && r.width() > 0 && r.height() > 0 {
            p.size = Some((r.width(), r.height()));
        }
    }
    let t = board.stackup().board_thickness();
    p.thickness = (t > 0).then_some(t);
    let min_of = |slot: &mut Option<Coord>, v: Coord| {
        if v > 0 {
            *slot = Some(slot.map_or(v, |m| m.min(v)));
        }
    };
    let copper = |l: Layer| matches!(l, Layer::Copper(_));
    for t in board.tracks().iter() {
        if copper(t.layer) && !t.flags.polygon_fill && !t.flags.keepout {
            min_of(&mut p.min_track_width, t.width);
        }
    }
    for a in board.arcs().iter() {
        if copper(a.layer) && !a.flags.polygon_fill && !a.flags.keepout {
            min_of(&mut p.min_track_width, a.width);
        }
    }
    for r in board.rules().iter().filter(|r| r.enabled) {
        match &r.kind {
            RuleKind::Clearance { gap } => min_of(&mut p.min_clearance_rule, *gap),
            // the per object-kind table of a clearance rule (read as a twin rule of the same name): only with
            // its rule – a table whose rule is gone or disabled allows nothing
            RuleKind::ClearanceObjects { pairs }
                if board.rules().iter().any(|x| {
                    x.enabled && x.name == r.name && matches!(x.kind, RuleKind::Clearance { .. })
                }) =>
            {
                for (_, _, gap) in pairs {
                    min_of(&mut p.min_clearance_rule, *gap);
                }
            }
            _ => {}
        }
    }
    let fitted = |c: Option<tr_model::ComponentId>| {
        c.and_then(|c| board.component(c))
            .is_some_and(|c| variant.fitted(c))
    };
    for pad in board.pads().iter() {
        if let Some(h) = pad.hole.filter(|h| h.diameter > 0) {
            p.holes += 1;
            if matches!(h.kind, tr_model::HoleKind::Slot { .. }) {
                p.slots += 1;
            }
            min_of(&mut p.min_hole, h.diameter);
            if let PadStack::Through {
                top,
                mid,
                bottom,
                per_layer,
                ..
            } = &pad.stack
            {
                // the lands the stack really has: top and bottom, the inner one only with inner layers
                let mut lands: Vec<&PadShape> = vec![top, bottom];
                if n > 2 {
                    lands.push(mid);
                }
                lands.extend(per_layer.values());
                if h.plated {
                    for land in lands.into_iter().filter_map(land_min) {
                        if land > h.diameter {
                            min_of(&mut p.min_annular_ring, (land - h.diameter) / 2);
                        }
                    }
                }
            }
        }
        if let PadStack::Smd { layer, .. } = &pad.stack {
            if fitted(pad.component) {
                match layer {
                    Layer::Copper(0) => p.smd_pads.0 += 1,
                    Layer::Copper(i) if n > 0 && *i == n - 1 => p.smd_pads.1 += 1,
                    _ => {}
                }
            }
        }
    }
    for v in board.vias().iter() {
        p.vias += 1;
        if v.hole > 0 {
            p.holes += 1;
            min_of(&mut p.min_hole, v.hole);
            let land = v.per_layer.values().copied().fold(v.diameter, Coord::min);
            if land > v.hole {
                min_of(&mut p.min_annular_ring, (land - v.hole) / 2);
            }
        }
    }
    for c in board.components().iter().filter(|c| variant.fitted(c)) {
        match c.side {
            Side::Top => p.components.0 += 1,
            Side::Bottom => p.components.1 += 1,
        }
    }
    p
}

/// The package: the board's parameters and every file, names with their folder inside the package (`gerber/…`,
/// `assembly/…`), sorted by name.
#[derive(Debug, Clone)]
pub struct FabPackage {
    pub parameters: BoardParameters,
    pub files: Vec<OutFile>,
}

impl FabPackage {
    /// Size of all files.
    pub fn bytes(&self) -> usize {
        self.files.iter().map(|f| f.bytes.len()).sum()
    }
}

/// Folder of the Gerber / drill set inside a package.
pub const GERBER_DIR: &str = "gerber";
/// Folder of the BOM and the pick-and-place file inside a package.
pub const ASSEMBLY_DIR: &str = "assembly";
/// Name of the manifest inside a package.
pub const MANIFEST_NAME: &str = "manifest.json";

/// Build the fabrication package of `board` for `variant`: `gerber/` = the fabrication set (every Gerber layer, the
/// drill files; paste only for the fitted parts) and its Gerber job file, `assembly/bom.csv` and
/// `assembly/pick_place.csv` of the fitted parts.
pub fn build(
    board: &Board,
    variant: &Variant,
    opts: &GerberOptions,
    fab: &FabOptions,
) -> FabPackage {
    let mut set = crate::fabrication_set_variant(board, variant, opts, fab);
    let job = crate::gbrjob::gerber_job(board, &set, opts);
    set.push(job);
    let mut files: Vec<OutFile> = set
        .into_iter()
        .map(|mut f| {
            f.name = format!("{GERBER_DIR}/{}", f.name);
            f
        })
        .collect();
    let plain = |name: &str, bytes: Vec<u8>| OutFile {
        name: format!("{ASSEMBLY_DIR}/{name}"),
        bytes,
        skipped: Vec::new(),
    };
    files.push(plain("bom.csv", crate::assembly::bom_csv(board, variant)));
    files.push(plain(
        "pick_place.csv",
        crate::assembly::pick_and_place_csv(
            board,
            variant,
            &crate::assembly::PnpOptions::beside_gerber(),
        ),
    ));
    files.sort_by(|a, b| a.name.cmp(&b.name));
    FabPackage {
        parameters: board_parameters(board, variant),
        files,
    }
}

/// Where the bill of materials of a package comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BomSource {
    /// The components placed on the board – what a maker assembles.
    #[default]
    Board,
    /// The parts of the compiled schematic, as Reports › Bill of Materials lists them: parts without a footprint
    /// on the board are included.
    Schematic,
}

impl BomSource {
    /// The word of the manifest (`bom_source`).
    pub fn key(self) -> &'static str {
        match self {
            BomSource::Board => "board",
            BomSource::Schematic => "schematic",
        }
    }
    /// The choice as the Order PCB window names it.
    pub fn label(self) -> &'static str {
        match self {
            BomSource::Board => "Board components",
            BomSource::Schematic => "Compiled schematic",
        }
    }
}

/// What a manifest says beyond the package itself.
#[derive(Debug, Clone, Default)]
pub struct ManifestMeta<'a> {
    /// `<name> <version>` of the program that wrote the package.
    pub generator: &'a str,
    pub project: &'a str,
    /// Board document name.
    pub board: &'a str,
    /// Variant name; empty = no variations.
    pub variant: &'a str,
    pub quantity: u32,
    /// What `assembly/bom.csv` was made from.
    pub bom_source: BomSource,
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// A length in millimetres with 4 decimals, or `null`.
fn mm(v: Option<Coord>) -> String {
    match v {
        Some(v) => format!("{:.4}", to_mm(v)),
        None => "null".into(),
    }
}

/// `manifest.json` of `pkg`: `schema` 1, who wrote it, project / board / variant / quantity, what the bill of
/// materials was made from (`bom_source`: "board" | "schematic"), the board parameters
/// (millimetres, `null` = the board does not say), every file with its size and SHA-256 (`sha256(bytes)` = the
/// lower-case hex digest – the caller owns the hash function, this crate has none) and the constructs a file
/// format could not represent. Deterministic: the same package gives the same text.
pub fn manifest_json(
    pkg: &FabPackage,
    meta: &ManifestMeta,
    sha256: &dyn Fn(&[u8]) -> String,
) -> String {
    let p = &pkg.parameters;
    let mut s = String::from("{\n");
    s += "  \"schema\": 1,\n";
    s += &format!("  \"generator\": {},\n", json_str(meta.generator));
    s += &format!("  \"project\": {},\n", json_str(meta.project));
    s += &format!("  \"board\": {},\n", json_str(meta.board));
    s += &format!("  \"variant\": {},\n", json_str(meta.variant));
    s += &format!("  \"quantity\": {},\n", meta.quantity);
    s += &format!("  \"bom_source\": {},\n", json_str(meta.bom_source.key()));
    s += "  \"parameters\": {\n";
    let rows = [
        ("copper_layers", p.copper_layers.to_string()),
        ("board_width_mm", mm(p.size.map(|x| x.0))),
        ("board_height_mm", mm(p.size.map(|x| x.1))),
        ("thickness_mm", mm(p.thickness)),
        ("min_track_width_mm", mm(p.min_track_width)),
        ("min_clearance_rule_mm", mm(p.min_clearance_rule)),
        ("min_hole_mm", mm(p.min_hole)),
        ("min_annular_ring_mm", mm(p.min_annular_ring)),
        ("holes", p.holes.to_string()),
        ("slots", p.slots.to_string()),
        ("vias", p.vias.to_string()),
        ("components_top", p.components.0.to_string()),
        ("components_bottom", p.components.1.to_string()),
        ("smd_pads_top", p.smd_pads.0.to_string()),
        ("smd_pads_bottom", p.smd_pads.1.to_string()),
    ];
    let lines: Vec<String> = rows
        .iter()
        .map(|(k, v)| format!("    {}: {v}", json_str(k)))
        .collect();
    s += &lines.join(",\n");
    s += "\n  },\n  \"files\": [\n";
    let files: Vec<String> = pkg
        .files
        .iter()
        .map(|f| {
            format!(
                "    {{\"name\": {}, \"bytes\": {}, \"sha256\": {}}}",
                json_str(&f.name),
                f.bytes.len(),
                json_str(&sha256(&f.bytes))
            )
        })
        .collect();
    s += &files.join(",\n");
    s += "\n  ],\n  \"not_represented\": [";
    let skipped: Vec<String> = pkg
        .files
        .iter()
        .flat_map(|f| {
            f.skipped.iter().map(move |(what, count)| {
                format!(
                    "\n    {{\"file\": {}, \"what\": {}, \"count\": {count}}}",
                    json_str(&f.name),
                    json_str(what)
                )
            })
        })
        .collect();
    if skipped.is_empty() {
        s += "]\n}\n";
    } else {
        s += &skipped.join(",");
        s += "\n  ]\n}\n";
    }
    s
}
