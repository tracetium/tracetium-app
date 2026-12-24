//! QUEUE Q-227 phase 2: what the user and a script learn about objects the sheet painter has no look for.
//!
//! * [`placeholder_message`]: the ONE Messages line a sheet gets when it is opened and holds objects shown as the
//!   placeholder `unsupported: record <n>` (its target = the first such object).
//! * [`board_message`] (phase 5c): the ONE Messages line a board gets when it is loaded and holds objects shown as
//!   placeholders, objects the 2D view does not draw, or records its reader left out.
//! * [`run`]: the headless `--render-inventory <project|document> <out.json>` – every schematic sheet is painted by
//!   the canvas painter itself (no window), every board is judged by the canvas scene builder, and every stored
//!   object gets one verdict; the report holds record numbers, kind / layer names of ours and counts only (no file
//!   names, no texts), so it may be made over any file.

use crate::messages::{Message, Target};
use tr_model::sch::Sheet;
use tr_model::units::{mil, Rect};
use tr_render::board_inventory::{BoardInventory, BoardItem, BoardKind};
use tr_render::sheet::{Inventory, PaintStats};

/// Exit code of `--render-inventory` when an object is neither drawn nor explained (verdict silent).
pub const EXIT_SILENT: i32 = 3;

/// The text of the Messages line: `[Warning] <file>: <n> objects of an unsupported kind are shown as placeholders
/// (record 215 × 3, record 9999 × 1)`. None without a placeholder.
pub fn placeholder_text(file: &str, inv: &Inventory) -> Option<String> {
    let recs = inv.placeholder_records();
    let n: usize = recs.iter().map(|r| r.1).sum();
    if n == 0 {
        return None;
    }
    let list = recs
        .iter()
        .map(|(r, c)| format!("record {r} × {c}"))
        .collect::<Vec<_>>()
        .join(", ");
    Some(if n == 1 {
        format!(
            "[Warning] {file}: 1 object of an unsupported kind is shown as a placeholder ({list})"
        )
    } else {
        format!(
            "[Warning] {file}: {n} objects of an unsupported kind are shown as placeholders ({list})"
        )
    })
}

/// QUEUE Q-240 / D-112: the Messages line of a sheet whose Standard title block is on but has no measured look on its
/// sheet form (drawn as the placeholder `unsupported: standard title block`). None otherwise.
pub fn title_block_message(doc: &str, sheet: &Sheet) -> Option<Message> {
    if tr_render::sheet::title_block(sheet) != tr_render::sheet::TitleBlock::Unmeasured {
        return None;
    }
    let file = doc.rsplit(['/', '\\']).next().unwrap_or(doc);
    let at = tr_render::sheet::title_block_placeholder_at(sheet);
    Some(Message::at(
        format!(
            "[Warning] {file}: the standard title block of this sheet size / style is not measured yet and is shown as a placeholder (the file is not changed)"
        ),
        Target::Sheet {
            doc: doc.to_string(),
            objects: Vec::new(),
            // the placeholder square and its text to the right of it
            bbox: Rect::new(at, at).inflate(mil(600.0)),
        },
    ))
}

/// The Messages line of `sheet` (document `doc` of the open project) with its target, None when every object has a
/// look. The inventory (one whole-sheet paint) is made only when the sheet holds an unsupported object at all.
pub fn placeholder_message(doc: &str, sheet: &Sheet) -> Option<Message> {
    if !tr_render::sheet::has_unsupported(sheet) {
        return None;
    }
    let (inv, _) = tr_render::sheet::inventory_headless(sheet, None);
    let file = doc.rsplit(['/', '\\']).next().unwrap_or(doc);
    let text = placeholder_text(file, &inv)?;
    let first = inv.first_placeholder().and_then(|id| sheet.get(id));
    Some(match first {
        Some(o) => {
            let at = tr_render::sheet::unsupported_anchor(o);
            Message::at(
                text,
                Target::Sheet {
                    doc: doc.to_string(),
                    objects: vec![o.id],
                    // the placeholder square (± 20 mil) and its text beside it
                    bbox: Rect::new(at, at).inflate(mil(100.0)),
                },
            )
        }
        None => Message::plain(text),
    })
}

/// `1 object is …` / `<n> objects are …`.
fn objects_are(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 object is {one}")
    } else {
        format!("{n} objects are {many}")
    }
}

/// `a × 2, b × 1` – equal texts counted, in the order of first appearance.
fn counted(texts: &[String]) -> String {
    let mut v: Vec<(&str, usize)> = Vec::new();
    for t in texts {
        match v.iter_mut().find(|x| x.0 == t) {
            Some(x) => x.1 += 1,
            None => v.push((t, 1)),
        }
    }
    v.iter()
        .map(|(t, n)| format!("{t} × {n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The text of the Messages line of a board (QUEUE Q-227 phase 5c), None when there is nothing to say. Up to three
/// parts, joined by `; `:
/// `[Warning] <file>: 2 objects are shown as placeholders (keepout × 1, polygon pour without copper × 1); 3 objects
/// are not drawn in the 2D view (3D body × 3); file reader: region with a malformed outline × 1`.
/// `skipped` = what the reader of the file left out or took over in part ([`tr_io_refeda::pcbdoc::PcbReadStats`]).
pub fn board_text(file: &str, inv: &BoardInventory, skipped: &[String]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let ph = inv.placeholder_kinds();
    let n: usize = ph.iter().map(|x| x.1).sum();
    if n > 0 {
        let list = ph
            .iter()
            .map(|(w, c)| format!("{w} × {c}"))
            .collect::<Vec<_>>()
            .join(", ");
        parts.push(format!(
            "{} ({list})",
            objects_are(n, "shown as a placeholder", "shown as placeholders")
        ));
    }
    let silent = inv.silent_kinds();
    let n: usize = silent.iter().map(|x| x.1).sum();
    if n > 0 {
        let list = silent
            .iter()
            .map(|(k, c)| format!("{} × {c}", k.name()))
            .collect::<Vec<_>>()
            .join(", ");
        let what = "not drawn in the 2D view";
        parts.push(format!("{} ({list})", objects_are(n, what, what)));
    }
    if !skipped.is_empty() {
        parts.push(format!("file reader: {}", counted(skipped)));
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("[Warning] {file}: {}", parts.join("; ")))
}

/// The Messages line about values of the board `doc` that its file does not state, or that cannot be used
/// ([`tr_io_refeda::pcbdoc::PcbReadStats::notes`]). They are no lost objects, so the inventory does not count them.
pub fn reader_notes(doc: &str, notes: &[String]) -> Option<String> {
    const SAID: usize = 12;
    let file = doc.rsplit(['/', '\\']).next().unwrap_or(doc);
    let mut text = notes[..notes.len().min(SAID)].join("; ");
    if notes.len() > SAID {
        text.push_str(&format!("; and {} more", notes.len() - SAID));
    }
    (!notes.is_empty()).then(|| format!("[Warning] {file}: {text}"))
}

/// The Messages line of the board `doc` with its target: the first placeholder, else the first object the 2D view
/// does not draw (when the model knows where it is), else no target. `placeholders` = those of the board's scene.
pub fn board_message(
    doc: &str,
    board: &tr_model::Board,
    placeholders: &[tr_render::board::BoardPlaceholder],
    skipped: &[String],
) -> Option<Message> {
    // nothing can be said about a board without such objects: no whole-board inventory for it
    if placeholders.is_empty() && board.bodies().is_empty() && skipped.is_empty() {
        return None;
    }
    let inv = tr_render::board_inventory::inventory(board);
    let file = doc.rsplit(['/', '\\']).next().unwrap_or(doc);
    let text = board_text(file, &inv, skipped)?;
    let place = match inv.first_placeholder() {
        Some(BoardItem::Object(id)) => placeholders
            .iter()
            .find(|p| p.id == id)
            .map(|p| (id, p.at, p.layer)),
        _ => inv.silent_items().into_iter().find_map(|i| match i {
            BoardItem::Object(id) => board
                .bodies()
                .get(tr_model::BodyId(id))
                .map(|b| (id, b.position, b.layer)),
            BoardItem::Dimension(_) => None,
        }),
    };
    Some(match place {
        Some((id, at, layer)) => Message::at(
            text,
            Target::Board {
                doc: doc.to_string(),
                at,
                // the placeholder square (± 20 mil) and the start of its text
                bbox: Rect::new(at, at).inflate(mil(100.0)),
                layer: Some(layer),
                objects: vec![tr_model::ObjectId(id)],
            },
        ),
        None => Message::plain(text),
    })
}

/// The inventory of one board document.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardDoc {
    pub inventory: BoardInventory,
    /// Records the reader of the file left out or took over in part (counted, never quoted in the report).
    pub skipped: usize,
}

/// The inventory of one document.
#[derive(Debug, Clone, PartialEq)]
pub struct DocInventory {
    /// `sheet` (a schematic document) – the only kind so far.
    pub kind: &'static str,
    pub inventory: Inventory,
    pub stats: PaintStats,
}

/// The result of [`run`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// One entry per schematic sheet that opened, in project order.
    pub documents: Vec<DocInventory>,
    /// One entry per board that opened, in project order (phase 5c).
    pub boards: Vec<BoardDoc>,
    /// Schematic sheets and boards that did not open (counted, never named).
    pub unreadable: usize,
}

impl Report {
    pub fn silent(&self) -> usize {
        self.documents
            .iter()
            .map(|d| d.inventory.silent())
            .chain(self.boards.iter().map(|b| b.inventory.silent()))
            .sum()
    }
    pub fn placeholders(&self) -> usize {
        self.documents
            .iter()
            .map(|d| d.inventory.placeholders())
            .chain(self.boards.iter().map(|b| b.inventory.placeholders()))
            .sum()
    }
    pub fn objects(&self) -> usize {
        self.documents
            .iter()
            .map(|d| d.inventory.objects())
            .chain(self.boards.iter().map(|b| b.inventory.objects()))
            .sum()
    }
    /// Records the board readers left out or took over in part.
    pub fn skipped(&self) -> usize {
        self.boards.iter().map(|b| b.skipped).sum()
    }
    /// 0 = every object drawn or explained, [`EXIT_SILENT`] = a silent object, 2 = a sheet did not open.
    pub fn exit_code(&self) -> i32 {
        if self.silent() > 0 {
            EXIT_SILENT
        } else if self.unreadable > 0 {
            2
        } else {
            0
        }
    }
    /// Console lines: one per document (by its index) and the total.
    pub fn lines(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .documents
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let t = |f: fn(&tr_render::sheet::InventoryRow) -> usize| -> usize {
                    d.inventory.rows.iter().map(f).sum()
                };
                format!(
                    "{} {}: objects {} drawn {} placeholder {} container {} hidden {} silent {}",
                    d.kind,
                    i + 1,
                    d.inventory.objects(),
                    t(|r| r.drawn),
                    t(|r| r.placeholder),
                    t(|r| r.container),
                    t(|r| r.hidden),
                    t(|r| r.silent),
                )
            })
            .collect();
        for (i, b) in self.boards.iter().enumerate() {
            let t = |f: fn(&tr_render::board_inventory::BoardInventoryRow) -> usize| -> usize {
                b.inventory.rows.iter().map(f).sum()
            };
            v.push(format!(
                "board {}: objects {} drawn {} placeholder {} container {} hidden {} silent {} reader-skipped {}",
                i + 1,
                b.inventory.objects(),
                t(|r| r.drawn),
                t(|r| r.placeholder),
                t(|r| r.container),
                t(|r| r.hidden),
                t(|r| r.silent),
                b.skipped,
            ));
        }
        v.push(format!(
            "render inventory: {} document(s), {} objects, {} placeholder, {} silent, {} unreadable",
            self.documents.len() + self.boards.len(),
            self.objects(),
            self.placeholders(),
            self.silent(),
            self.unreadable
        ));
        v
    }
    /// The report file: numbers only.
    pub fn to_json(&self) -> String {
        let docs: Vec<String> = self
            .documents
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let rows: Vec<String> = d
                    .inventory
                    .rows
                    .iter()
                    .map(|r| {
                        format!(
                            "{{\"record\":{},\"drawn\":{},\"placeholder\":{},\"container\":{},\"hidden\":{},\"silent\":{}}}",
                            r.record, r.drawn, r.placeholder, r.container, r.hidden, r.silent
                        )
                    })
                    .collect();
                format!(
                    "{{\"index\":{},\"kind\":\"{}\",\"objects\":{},\"placeholder\":{},\"silent\":{},\
                     \"paint\":{{\"objects\":{},\"shapes\":{},\"texts\":{},\"unsupported\":{}}},\"rows\":[{}]}}",
                    i + 1,
                    d.kind,
                    d.inventory.objects(),
                    d.inventory.placeholders(),
                    d.inventory.silent(),
                    d.stats.objects,
                    d.stats.shapes,
                    d.stats.texts,
                    d.stats.unsupported,
                    rows.join(",")
                )
            })
            .collect();
        let boards: Vec<String> = self
            .boards
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let rows: Vec<String> = b
                    .inventory
                    .rows
                    .iter()
                    .map(|r| {
                        let layer = match r.layer {
                            Some(l) => format!("\"{l:?}\""),
                            None => "null".to_string(),
                        };
                        format!(
                            "{{\"kind\":\"{}\",\"layer\":{layer},\"drawn\":{},\"placeholder\":{},\"container\":{},\"hidden\":{},\"silent\":{}}}",
                            r.kind.name(), r.drawn, r.placeholder, r.container, r.hidden, r.silent
                        )
                    })
                    .collect();
                format!(
                    "{{\"index\":{},\"kind\":\"board\",\"objects\":{},\"placeholder\":{},\"silent\":{},\"skipped\":{},\"rows\":[{}]}}",
                    i + 1,
                    b.inventory.objects(),
                    b.inventory.placeholders(),
                    b.inventory.silent(),
                    b.skipped,
                    rows.join(",")
                )
            })
            .collect();
        format!(
            "{{\"ok\":{},\"documents\":{},\"objects\":{},\"placeholder\":{},\"silent\":{},\"skipped\":{},\"unreadable\":{},\"sheets\":[{}],\"boards\":[{}]}}\n",
            self.exit_code() == 0,
            self.documents.len() + self.boards.len(),
            self.objects(),
            self.placeholders(),
            self.silent(),
            self.skipped(),
            self.unreadable,
            docs.join(","),
            boards.join(",")
        )
    }
}

/// The inventory of every schematic sheet and every board of the project `path`, or of the one sheet / board file
/// `path` (decided by what the file is, not by the letter case of its name). `undrawn` / `undrawn_kind` = the gate's
/// own test hooks ([`tr_render::sheet::inventory_with_stats`] for sheets,
/// [`tr_render::board_inventory::inventory_with`] for boards). Err: the project / document does not open at all.
pub fn run(
    path: &std::path::Path,
    undrawn: Option<u32>,
    undrawn_kind: Option<BoardKind>,
) -> Result<Report, String> {
    let mut rep = Report::default();
    let one = |sheet: &Sheet| {
        let (inventory, stats) = tr_render::sheet::inventory_headless(sheet, undrawn);
        DocInventory {
            kind: "sheet",
            inventory,
            stats,
        }
    };
    let one_board = |board: &tr_model::Board, skipped: usize| BoardDoc {
        inventory: tr_render::board_inventory::inventory_with(board, undrawn_kind),
        skipped,
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match tr_io_refeda::project::kind_of(&name) {
        tr_model::sch::DocKind::Schematic => {
            let sheet = tr_io_refeda::schdoc::read_schdoc(path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            rep.documents.push(one(&sheet));
            return Ok(rep);
        }
        tr_model::sch::DocKind::Pcb => {
            let (board, stats) = tr_io_refeda::pcbdoc::read_pcbdoc(path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            rep.boards.push(one_board(&board, stats.skipped.len()));
            return Ok(rep);
        }
        _ => {}
    }
    let mut p = crate::project::OpenProject::open(path)?;
    let docs: Vec<(String, tr_model::sch::DocKind)> = p
        .project
        .documents
        .iter()
        .map(|d| (d.path.clone(), p.kind(&d.path)))
        .collect();
    for (d, kind) in docs {
        match kind {
            tr_model::sch::DocKind::Schematic => match p.load(&d) {
                Ok(sheet) => rep.documents.push(one(sheet)),
                Err(_) => rep.unreadable += 1,
            },
            tr_model::sch::DocKind::Pcb => match p.load_board(&d) {
                Ok(lb) => rep
                    .boards
                    .push(one_board(&lb.ed.board, lb.stats.skipped.len())),
                Err(_) => rep.unreadable += 1,
            },
            _ => {}
        }
    }
    Ok(rep)
}
