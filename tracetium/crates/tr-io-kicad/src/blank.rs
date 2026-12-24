//! Blank files for Add New to Project on a KiCad project (Q-354): an empty sheet, an empty board, and the sheet
//! symbol that links a new child sheet into the root sheet.
//!
//! Only lists this crate's readers read and the public file-format documentation describes are written; the
//! layout of each dialect is the one of the crate's own fixtures (`tests/fixtures/SOURCE.md`): `demo7/` and
//! `board7/` for the 7.0 dialect (several lists per line, two-space indent, bare uuids), `demo10/` and `board10/`
//! for the newer one (one list per line, tab indent, quoted uuids). A sheet symbol of a 8.0 / 9.0 sheet leaves out
//! the lists only the 10.0 fixture shows (simulation / BOM / board / DNP flags, field `show_name` /
//! `do_not_autoplace`); they are optional in the format and read with their default – UNPROVEN in the other
//! program for 8.0 / 9.0 (no fixture of those releases).

use crate::num::{coord_to_mm, mm_to_coord};
use crate::range::MAX_COORD;
use crate::sch_read::SheetFile;
use crate::sch_write::{new_uuid, place_after, DECIMALS, INSTANCES_IN_SYMBOL, NEW_DIALECT};
use crate::sexpr::{quote, Doc, Node};
use tr_model::units::{Coord, UNITS_PER_MM};

/// Generator name written into a new file.
pub const GENERATOR: &str = "tracetium";

/// Size of a new sheet symbol in file millimetres: 16 × 12 steps of the 1.27 mm grid.
pub const SYMBOL_SIZE: (&str, &str) = ("20.32", "15.24");
/// Where a new sheet symbol goes on a root sheet that holds nothing yet, in file millimetres.
pub const EMPTY_ROOT_SPOT: (&str, &str) = ("25.4", "25.4");
/// `Sheetname` field: this far ABOVE the symbol's top edge (file y grows downwards), left-bottom justified.
/// Measured from the sheet symbols of `demo7/` and `demo10/` (`(at 152.4 50.8)` → `(at 152.4 50.0884 0)`).
pub const NAME_ABOVE: &str = "0.7116";
/// `Sheetfile` field: this far BELOW the symbol's bottom edge, left-top justified (fixtures: 66.04 → 66.6246).
pub const FILE_BELOW: &str = "0.5846";

/// Board format versions a blank board is written for: the two fixture boards' versions.
pub const BOARD_VERSIONS: [u32; 2] = [20_221_018, 20_260_206];

fn new_dialect(version: u32) -> bool {
    version >= NEW_DIALECT
}

/// Release 10.0 sheet format and later (the `demo10/` fixture's band).
fn band10(version: u32) -> bool {
    version >= 20_260_101
}

fn mm(c: Coord) -> String {
    coord_to_mm(c, DECIMALS)
}

fn num(s: &str) -> Coord {
    mm_to_coord(s).unwrap_or(0)
}

/// An empty sheet (no objects, empty `lib_symbols`) of format `version` with the sheet uuid `uuid`, A4. A child
/// sheet holds no `sheet_instances` (the root does). Format 6.0 and older are refused: their annotation lives in
/// the root's `symbol_instances`, which is not written.
pub fn sheet_text(uuid: &str, version: u32) -> Result<String, String> {
    if version < INSTANCES_IN_SYMBOL {
        return Err(format!(
            "a new sheet in format {version} (6.0) is not written - its annotation would live in the root sheet"
        ));
    }
    Ok(if new_dialect(version) {
        format!(
            "(kicad_sch\n\t(version {version})\n\t(generator {g})\n\t(uuid {u})\n\t(paper \"A4\")\n\t(lib_symbols\n\t)\n)\n",
            g = quote(GENERATOR),
            u = quote(uuid)
        )
    } else {
        format!(
            "(kicad_sch (version {version}) (generator {GENERATOR})\n\n  (uuid {uuid})\n\n  (paper \"A4\")\n\n  (lib_symbols\n  )\n)\n"
        )
    })
}

/// An empty board (two copper layers, no nets, no objects) of format `version`, one of [`BOARD_VERSIONS`]; the
/// layer table and setup are the fixture boards' own, without their title block.
pub fn board_text(version: u32) -> Result<String, String> {
    match version {
        20_260_206 => Ok(BOARD10
            .replace("{VERSION}", &version.to_string())
            .replace("{GEN}", &quote(GENERATOR))),
        20_221_018 => Ok(BOARD7
            .replace("{VERSION}", &version.to_string())
            .replace("{GEN}", GENERATOR)),
        _ => Err(format!(
            "a new board in format {version} is not written (known: {})",
            BOARD_VERSIONS.map(|v| v.to_string()).join(", ")
        )),
    }
}

const BOARD7: &str = "(kicad_pcb (version {VERSION}) (generator {GEN})

  (general
    (thickness 1.6)
  )

  (paper \"A4\")
  (layers
    (0 \"F.Cu\" signal)
    (31 \"B.Cu\" signal)
    (34 \"B.Paste\" user)
    (35 \"F.Paste\" user)
    (36 \"B.SilkS\" user \"B.Silkscreen\")
    (37 \"F.SilkS\" user \"F.Silkscreen\")
    (38 \"B.Mask\" user)
    (39 \"F.Mask\" user)
    (40 \"Dwgs.User\" user \"User.Drawings\")
    (44 \"Edge.Cuts\" user)
    (46 \"B.CrtYd\" user \"B.Courtyard\")
    (47 \"F.CrtYd\" user \"F.Courtyard\")
    (48 \"B.Fab\" user)
    (49 \"F.Fab\" user)
  )

  (setup
    (pad_to_mask_clearance 0)
  )

  (net 0 \"\")

)
";

const BOARD10: &str = "(kicad_pcb
\t(version {VERSION})
\t(generator {GEN})
\t(general
\t\t(thickness 1.6)
\t\t(legacy_teardrops no)
\t)
\t(paper \"A4\")
\t(layers
\t\t(0 \"F.Cu\" signal)
\t\t(2 \"B.Cu\" signal)
\t\t(13 \"F.Paste\" user)
\t\t(15 \"B.Paste\" user)
\t\t(5 \"F.SilkS\" user \"F.Silkscreen\")
\t\t(7 \"B.SilkS\" user \"B.Silkscreen\")
\t\t(1 \"F.Mask\" user)
\t\t(3 \"B.Mask\" user)
\t\t(17 \"Dwgs.User\" user \"User.Drawings\")
\t\t(25 \"Edge.Cuts\" user)
\t\t(27 \"Margin\" user)
\t\t(31 \"F.CrtYd\" user \"F.Courtyard\")
\t\t(29 \"B.CrtYd\" user \"B.Courtyard\")
\t\t(35 \"F.Fab\" user)
\t\t(33 \"B.Fab\" user)
\t)
\t(setup
\t\t(pad_to_mask_clearance 0)
\t)
\t(embedded_fonts no)
)
";

/// A root sheet with one more sheet symbol: [`with_sheet_symbol`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedSheet {
    /// The root sheet's whole new text (every other byte as it was).
    pub text: String,
    /// The new sheet symbol's uuid (the child's placement chain is `/<uuid>`).
    pub uuid: String,
    /// The page number written for the new placement.
    pub page: String,
}

/// Largest x and smallest y of every `(at …)` / `(xy …)` on the root sheet outside `lib_symbols` (file mm).
fn extent(n: &Node, src: &str, out: &mut Option<(Coord, Coord)>) {
    if n.is(src, "lib_symbols") {
        return;
    }
    if n.is(src, "at") || n.is(src, "xy") {
        if let (Some(x), Some(y)) = (
            n.arg(src, 0).and_then(|v| mm_to_coord(&v)),
            n.arg(src, 1).and_then(|v| mm_to_coord(&v)),
        ) {
            *out = Some(out.map_or((x, y), |(mx, my)| (mx.max(x), my.min(y))));
        }
        return;
    }
    for c in n.items() {
        extent(c, src, out);
    }
}

/// `c` rounded up to the 1.27 mm grid.
fn grid_up(c: Coord) -> Coord {
    let g = crate::sch_read::GRID;
    (c + g - 1).div_euclid(g) * g
}

/// The root sheet `root` with a new sheet symbol (no pins) named `sheet_name` that points at `file_name`, placed
/// right of everything on the sheet (12.7 mm gap, on the grid; [`EMPTY_ROOT_SPOT`] on an empty sheet), with one
/// stored placement `(project "<project>" (path "/<root uuid>" (page …)))`. The page is one more than the number
/// of sheet symbols the root already holds, plus one for the root. Refused below format 7.0
/// ([`INSTANCES_IN_SYMBOL`]).
pub fn with_sheet_symbol(
    root: &SheetFile,
    project: &str,
    sheet_name: &str,
    file_name: &str,
) -> Result<AddedSheet, String> {
    let version = root.version;
    if version < INSTANCES_IN_SYMBOL {
        return Err(format!(
            "the root sheet is a format {version} (6.0) file - adding a sheet needs a newer file version"
        ));
    }
    let src = root.doc.src();
    let Some(top) = root.doc.root() else {
        return Err("the root sheet holds no list".into());
    };
    let mut ext = None;
    for c in top.items().iter().skip(1) {
        extent(c, src, &mut ext);
    }
    let (x, y) = match ext {
        Some((mx, my)) => (grid_up(mx + 1270 * UNITS_PER_MM / 100), grid_up(my.max(0))),
        None => (num(EMPTY_ROOT_SPOT.0), num(EMPTY_ROOT_SPOT.1)),
    };
    let (w, h) = (num(SYMBOL_SIZE.0), num(SYMBOL_SIZE.1));
    let name_y = y - num(NAME_ABOVE);
    let file_y = y + h + num(FILE_BELOW);
    if x > MAX_COORD || file_y > MAX_COORD {
        return Err("the root sheet has no room for a sheet symbol right of its objects".into());
    }
    let sheets = top.items().iter().filter(|c| c.is(src, "sheet")).count();
    let page = (sheets + 2).to_string();
    let uuid = new_uuid();
    let le = root.doc.line_end();
    let node = sheet_symbol_node(
        version,
        le,
        &NewSymbol {
            at: (x, y),
            size: (w, h),
            name: (sheet_name, (x, name_y)),
            file: (file_name, (x, file_y)),
            project,
            path: &format!("/{}", root.uuid),
            page: &page,
            uuid: &uuid,
        },
    )?;
    let indent = if new_dialect(version) { "\t" } else { "  " };
    let mut doc = root.doc.clone();
    let src = doc.src().to_owned();
    let Some(items) = doc.root_mut().and_then(Node::items_mut) else {
        return Err("the root sheet holds no list".into());
    };
    let at = place_after(items, &src, "sheet").map_or(items.len(), |k| k as usize + 1);
    items.insert(at, node.with_lead(format!("{le}{indent}")));
    Ok(AddedSheet {
        text: doc.write(),
        uuid,
        page,
    })
}

/// A new sheet symbol (no pins) in file millimetres: [`sheet_symbol_node`].
pub struct NewSymbol<'a> {
    /// Top-left corner (file y grows downwards).
    pub at: (Coord, Coord),
    /// Width and height.
    pub size: (Coord, Coord),
    /// `Sheetname` text and where the field sits.
    pub name: (&'a str, (Coord, Coord)),
    /// `Sheetfile` text and where the field sits.
    pub file: (&'a str, (Coord, Coord)),
    pub project: &'a str,
    /// The stored placement path of the sheet the symbol is on (`/<root uuid>` on the root sheet).
    pub path: &'a str,
    pub page: &'a str,
    pub uuid: &'a str,
}

/// The list of a new sheet symbol in the layout of the `version` dialect (fixture `demo7/` or `demo10/`), with
/// line ends `le`, detached from its own text so it can move into a sheet's document. Refused below 7.0.
pub fn sheet_symbol_node(version: u32, le: &str, s: &NewSymbol) -> Result<Node, String> {
    if version < INSTANCES_IN_SYMBOL {
        return Err(format!(
            "the sheet is a format {version} (6.0) file - a new sheet symbol needs a newer file version"
        ));
    }
    let (xs, ys, ws, hs) = (mm(s.at.0), mm(s.at.1), mm(s.size.0), mm(s.size.1));
    let (sn, sf, pr) = (quote(s.name.0), quote(s.file.0), quote(s.project));
    let (nx, ny, fx, fy) = (
        mm(s.name.1 .0),
        mm(s.name.1 .1),
        mm(s.file.1 .0),
        mm(s.file.1 .1),
    );
    let root_path = quote(s.path);
    let pg = quote(s.page);
    let uuid = s.uuid;
    let text = if new_dialect(version) {
        let b10 = band10(version);
        let flags = if b10 {
            "\t\t(exclude_from_sim no)\n\t\t(in_bom yes)\n\t\t(on_board yes)\n\t\t(dnp no)\n\t\t(fields_autoplaced yes)\n"
        } else {
            ""
        };
        let field_flags = if b10 {
            "\t\t\t(show_name no)\n\t\t\t(do_not_autoplace no)\n"
        } else {
            ""
        };
        let field = |name: &str, value: &str, fx: &str, fy: &str, justify: &str| {
            format!(
                "\t\t(property {name} {value}\n\t\t\t(at {fx} {fy} 0)\n{field_flags}\t\t\t(effects\n\t\t\t\t(font\n\t\t\t\t\t(size 1.27 1.27)\n\t\t\t\t)\n\t\t\t\t(justify left {justify})\n\t\t\t)\n\t\t)\n"
            )
        };
        format!(
            "\t(sheet\n\t\t(at {xs} {ys})\n\t\t(size {ws} {hs})\n{flags}\t\t(stroke\n\t\t\t(width 0.1524)\n\t\t\t(type solid)\n\t\t)\n\t\t(fill\n\t\t\t(color 0 0 0 0)\n\t\t)\n\t\t(uuid {u})\n{f1}{f2}\t\t(instances\n\t\t\t(project {pr}\n\t\t\t\t(path {root_path}\n\t\t\t\t\t(page {pg})\n\t\t\t\t)\n\t\t\t)\n\t\t)\n\t)",
            u = quote(uuid),
            f1 = field(&quote("Sheetname"), &sn, &nx, &ny, "bottom"),
            f2 = field(&quote("Sheetfile"), &sf, &fx, &fy, "top"),
        )
    } else {
        format!(
            "  (sheet (at {xs} {ys}) (size {ws} {hs}) (fields_autoplaced)\n    (stroke (width 0.1524) (type solid))\n    (fill (color 0 0 0 0.0000))\n    (uuid {uuid})\n    (property \"Sheetname\" {sn} (at {nx} {ny} 0)\n      (effects (font (size 1.27 1.27)) (justify left bottom))\n    )\n    (property \"Sheetfile\" {sf} (at {fx} {fy} 0)\n      (effects (font (size 1.27 1.27)) (justify left top))\n    )\n    (instances\n      (project {pr}\n        (path {root_path} (page {pg}))\n      )\n    )\n  )"
        )
    };
    let text = if le == "\r\n" {
        text.replace('\n', "\r\n")
    } else {
        text
    };
    let piece = Doc::parse(text.clone()).map_err(|e| format!("new sheet symbol: {e}"))?;
    let Some(mut node) = piece.nodes.into_iter().next() else {
        return Err("new sheet symbol: no list".into());
    };
    node.detach(&text);
    Ok(node)
}
