//! One bill of materials for a whole multi-board assembly (Assembly › Assembly BOM, the tab's button, Reports ›
//! Assembly BOM).
//!
//! * It lists the parts of every board entry, named with their board (`MB1:R5`). Parts are one line by the rule of the
//!   bill of materials of a single board ([`tr_out::assembly::bom_lines`]): same value, footprint and parameters. A
//!   board that is in the assembly twice is counted twice.
//! * Each board gives what Reports › Bill of Materials gives for it without a variant: its components, and the parts
//!   of the compiled schematic that have no footprint on it.
//! * The mechanical parts are listed with the name of their STEP file, the cables with their housings, contacts and
//!   wires (`W1:P1`, `W1:P1.3`, `W1:wire 2`); equal wires of equal length are one line.
//! * The projects are read from the disk, on a worker thread. A board that cannot be read is named and left out.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tr_conn::protel::SchPart;
use tr_model::harness::{End, Harness, Part};
use tr_model::harness_lookup::{mm2_text, mm_text};
use tr_model::sch::DocKind;
use tr_model::{Board, BoardBuilder, Point, Side};
use tr_out::assembly::{bom_csv, bom_lines, bom_xlsx, Variant};

use crate::assembly_cmds::AsmCmd;
use crate::assembly_doc::{board_file, AssemblyDoc};
use crate::assembly_job::{Done, ExportJob, CANCELLED};
use crate::project::{bom_board, OpenProject};
use crate::toast::{Toast, ToastAction, ToastKind};

/// Most lines of one kind per project in Messages; the rest is counted.
const MAX_LINES: usize = 5;

/// Something that is on no board.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Item {
    designator: String,
    value: String,
    /// Columns of its own (name, text); empty ones are left out.
    parameters: Vec<(&'static str, String)>,
}

#[derive(Debug, Clone)]
struct Entry {
    designator: String,
    project_file: PathBuf,
    board: String,
}

/// Everything the worker needs, from the open document.
#[derive(Debug, Clone)]
struct Plan {
    assembly: String,
    /// The written files without their extension.
    stem: PathBuf,
    entries: Vec<Entry>,
    parts: Vec<Item>,
    /// Designator and what the cable is made of, or why its file is not read.
    cables: Vec<(String, Result<Vec<Item>, String>)>,
}

fn maker(p: &Part) -> (&'static str, String) {
    ("Manufacturer", p.maker.clone())
}

/// What the harness `h`, used as `w`, is made of.
fn cable_items(w: &str, h: &Harness) -> Vec<Item> {
    let mut v = vec![];
    for c in &h.connectors {
        let housing = Part {
            mpn: c.mpn.clone(),
            maker: c.maker.clone(),
        };
        let value = match housing.mpn.as_str() {
            "" => format!("Connector, {}", count(c.pins.len(), "pin")),
            mpn => mpn.to_string(),
        };
        v.push(Item {
            designator: format!("{w}:{}", c.designator),
            value,
            parameters: vec![maker(&housing)],
        });
        for p in c.pins.iter().filter(|p| !p.contact.mpn.is_empty()) {
            v.push(Item {
                designator: format!("{w}:{}.{}", c.designator, p.number),
                value: p.contact.mpn.clone(),
                parameters: vec![maker(&p.contact)],
            });
        }
    }
    for (i, x) in h.wires_in_order().into_iter().enumerate() {
        let name = format!("{w}:wire {}", i + 1);
        let value = match x.part.mpn.as_str() {
            "" => "Wire",
            mpn => mpn,
        };
        let area = u64::try_from(x.area).ok().filter(|a| *a > 0);
        v.push(Item {
            designator: name.clone(),
            value: value.to_string(),
            parameters: vec![
                maker(&x.part),
                ("Wire colour", x.colour.clone()),
                ("Wire area", area.map(mm2_text).unwrap_or_default()),
                (
                    "Wire length",
                    h.wire_length(x).map(mm_text).unwrap_or_default(),
                ),
            ],
        });
        for (end, n) in [(&x.from, 1), (&x.to, 2)] {
            if let End::Free(p) = end {
                if !p.mpn.is_empty() {
                    v.push(Item {
                        designator: format!("{name} end {n}"),
                        value: p.mpn.clone(),
                        parameters: vec![maker(p)],
                    });
                }
            }
        }
    }
    v
}

/// What a mechanical part is called in the bill of materials: the name of its STEP file, or the whole path when `files`
/// (all files of the assembly, as it names them) has another file of that name.
fn part_value(file: &str, files: &[&str]) -> String {
    let stem = |f: &str| {
        let s = Path::new(f).file_stem().unwrap_or_default();
        s.to_string_lossy().into_owned()
    };
    let own = stem(file);
    match files.iter().any(|f| *f != file && stem(f) == own) {
        true => file.to_string(),
        false => own,
    }
}

fn plan(doc: &AssemblyDoc) -> Plan {
    let stem = doc.path.file_stem().unwrap_or_default().to_string_lossy();
    let files: Vec<&str> = doc.assembly().parts().map(|p| p.file.as_str()).collect();
    Plan {
        assembly: doc.assembly().name.clone(),
        stem: doc
            .dir()
            .join(format!("Project Outputs for {stem}"))
            .join("BOM")
            .join(format!("{stem} BOM")),
        entries: doc
            .rows()
            .into_iter()
            .filter_map(|id| doc.assembly().board(id))
            .map(|b| Entry {
                designator: b.designator.clone(),
                project_file: doc.project_path(&b.project),
                board: b.board.clone(),
            })
            .collect(),
        parts: doc
            .part_rows()
            .into_iter()
            .filter_map(|id| doc.assembly().part(id))
            .map(|p| Item {
                designator: p.designator.clone(),
                value: part_value(&p.file, &files),
                parameters: vec![],
            })
            .collect(),
        cables: doc
            .harness_rows()
            .into_iter()
            .filter_map(|id| {
                let w = &doc.assembly().harness(id)?.designator;
                let items = doc.harness_read(id).map(|h| cable_items(w, h));
                Some((w.clone(), items))
            })
            .collect(),
    }
}

fn read_board(project_file: &Path, board: &str) -> Result<Board, String> {
    let path = board_file(project_file, board);
    if crate::kicad::is_kicad_file(project_file) {
        crate::kicad::read_board(&path, board).map(|f| f.board)
    } else {
        tr_io_refeda::pcbdoc::read_pcbdoc(&path)
            .map(|(b, _)| b)
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// A board project as the bill of materials needs it: its boards, each once, and its schematic parts.
struct Source {
    boards: BTreeMap<String, Result<Board, String>>,
    /// The parts of the schematic that a board of this project may lack.
    parts: Vec<SchPart>,
    notes: Vec<String>,
}

impl Source {
    fn read(file: &Path, used: &BTreeSet<&str>) -> Source {
        let mut s = Source {
            boards: used
                .iter()
                .map(|b| (b.to_string(), read_board(file, b)))
                .collect(),
            parts: vec![],
            notes: vec![],
        };
        let mut project = match OpenProject::open(file) {
            Ok(p) => p,
            Err(e) => {
                s.notes.push(format!(
                    "[Warning] project not read, only the parts on the board are listed – {e}"
                ));
                return s;
            }
        };
        let (parts, errors) = project.compiled_parts();
        s.parts = parts;
        for e in errors.iter().take(MAX_LINES) {
            s.notes.push(format!("[Warning] {e}"));
        }
        if errors.len() > MAX_LINES {
            let more = errors.len() - MAX_LINES;
            s.notes
                .push(format!("[Warning] {more} more documents not read"));
        }
        let variants = project.variants().len();
        if variants > 0 {
            s.notes.push(format!(
                "[Info] the project has {}; the assembly BOM lists every part as fitted",
                count(variants, "variant")
            ));
        }
        s.share_schematic(file, &project);
        s
    }

    /// With several boards in one project the schematic does not say which board a part without a footprint is for.
    /// Such parts are named and not listed; the parts of another board are no parts of this one.
    fn share_schematic(&mut self, file: &Path, project: &OpenProject) {
        let all: Vec<&str> = project
            .project
            .documents
            .iter()
            .filter(|d| d.kind == DocKind::Pcb)
            .map(|d| d.path.as_str())
            .collect();
        if all.len() < 2 {
            return;
        }
        let mut unread = vec![];
        for b in all {
            let read = match self.boards.get(b) {
                Some(r) => r,
                None => &read_board(file, b),
            };
            let Ok(board) = read else {
                unread.push(b);
                continue;
            };
            self.parts
                .retain(|p| board.component_by_designator(&p.designator).is_none());
        }
        let free: Vec<&str> = self
            .parts
            .iter()
            .filter(|p| p.kind.in_bom())
            .map(|p| p.designator.as_str())
            .collect();
        if !free.is_empty() {
            let more = free.len().saturating_sub(MAX_LINES);
            let names = free[..free.len() - more].join(", ");
            let more = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            // a part of a board that cannot be read looks the same as a part of none
            let or = if unread.is_empty() {
                String::new()
            } else {
                format!(
                    ", or on a board that cannot be read ({})",
                    unread.join(", ")
                )
            };
            self.notes.push(format!(
                "[Warning] {} of the schematic on no board of the project{or}, not listed: {names}{more}",
                count(free.len(), "part")
            ));
        }
        self.parts.clear();
    }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// The result of an export.
#[derive(Debug, Default)]
struct BomDone {
    /// Folder of the written files (`None` = nothing was written).
    dir: Option<PathBuf>,
    messages: Vec<String>,
    boards_left_out: usize,
    cables_left_out: usize,
    parts: usize,
    lines: usize,
    cancelled: bool,
}

/// Reads the projects and writes the files. Blocks; runs on the worker.
fn run(plan: &Plan, cancel: &Arc<AtomicBool>, say: &dyn Fn(String)) -> BomDone {
    let t0 = std::time::Instant::now();
    let mut r = BomDone::default();
    let mut used: BTreeMap<&Path, BTreeSet<&str>> = BTreeMap::new();
    for e in &plan.entries {
        used.entry(&e.project_file).or_default().insert(&e.board);
    }
    let stopped = || cancel.load(Ordering::Relaxed);
    let cancelled = || BomDone {
        messages: vec![format!("BOM of {}: {CANCELLED}", plan.assembly)],
        cancelled: true,
        ..Default::default()
    };
    let mut sources: BTreeMap<&Path, Source> = BTreeMap::new();
    let mut all = BoardBuilder::new(2, tr_model::mm(1.6));
    let mut read = 0usize;
    for e in &plan.entries {
        if stopped() {
            return cancelled();
        }
        let d = &e.designator;
        let file = e.project_file.as_path();
        let source = sources.entry(file).or_insert_with(|| {
            say(format!("reading {d}"));
            let s = Source::read(file, &used[file]);
            // said once per project, by the first of its boards
            for n in &s.notes {
                r.messages.push(match n.split_once("] ") {
                    Some((level, text)) => format!("{level}] {d}: {text}"),
                    None => format!("{d}: {n}"),
                });
            }
            s
        });
        let board = match &source.boards[&e.board] {
            Ok(b) => b,
            Err(why) => {
                r.boards_left_out += 1;
                r.messages
                    .push(format!("[Error] {d}: board left out – {why}"));
                continue;
            }
        };
        read += 1;
        let with_schematic = bom_board(board, &source.parts);
        if let Some(b) = &with_schematic {
            let added = b
                .components()
                .iter()
                .filter(|c| c.kind.in_bom())
                .count()
                .saturating_sub(
                    board
                        .components()
                        .iter()
                        .filter(|c| c.kind.in_bom())
                        .count(),
                );
            if added > 0 {
                r.messages.push(format!(
                    "[Info] {d}: {} without a footprint on the board listed from the schematic",
                    count(added, "part")
                ));
            }
        }
        for c in with_schematic.as_ref().unwrap_or(board).components().iter() {
            let id = all.add_component(
                &format!("{d}:{}", c.designator),
                &c.footprint,
                Point::ORIGIN,
                0.0,
                Side::Top,
            );
            if let Some(to) = all.component_mut(id) {
                to.comment = c.comment.clone();
                to.kind = c.kind;
                to.parameters = c.parameters.clone();
            }
        }
    }
    let failed = |mut r: BomDone, why: &str| {
        let line = format!("[Error] BOM of {}: {why}, no file written", plan.assembly);
        r.messages.insert(0, line);
        r
    };
    if read == 0 && !plan.entries.is_empty() {
        return failed(r, "no board could be read");
    }
    if stopped() {
        return cancelled();
    }
    let mut items: Vec<&Item> = plan.parts.iter().collect();
    let mut cables = 0usize;
    for (w, made_of) in &plan.cables {
        match made_of {
            Ok(v) => {
                cables += 1;
                items.extend(v);
            }
            Err(why) => {
                r.cables_left_out += 1;
                r.messages
                    .push(format!("[Error] {w}: cable left out – {why}"));
            }
        }
    }
    for i in items {
        let id = all.add_component(&i.designator, "", Point::ORIGIN, 0.0, Side::Top);
        if let Some(to) = all.component_mut(id) {
            to.comment = i.value.clone();
            let known = i.parameters.iter().filter(|(_, v)| !v.is_empty());
            to.parameters = known.map(|(k, v)| (k.to_string(), v.clone())).collect();
        }
    }
    say("writing the files".into());
    let all = all.build();
    let fitted = Variant::default();
    let lines = bom_lines(&all, &fitted);
    r.lines = lines.len();
    r.parts = lines.iter().map(|l| l.designators.len()).sum();
    let dir = plan.stem.parent().unwrap_or(Path::new(""));
    if let Err(e) = std::fs::create_dir_all(dir) {
        return failed(r, &format!("{}: {e}", dir.display()));
    }
    // not with_extension: a dot in the assembly's name is part of it
    let file = |ext: &str| PathBuf::from(format!("{}.{ext}", plan.stem.display()));
    let mut written = vec![];
    for (ext, bytes) in [
        ("csv", Ok(bom_csv(&all, &fitted))),
        ("xlsx", bom_xlsx(&all, &fitted)),
    ] {
        let f = file(ext);
        match bytes.and_then(|b| crate::kicad::write_atomic(&f, &b)) {
            Ok(()) => written.push(f.display().to_string()),
            Err(why) => r.messages.push(format!("[Error] BOM {ext}: {why}")),
        }
    }
    if written.is_empty() {
        return failed(r, "neither file could be written");
    }
    r.dir = Some(dir.to_path_buf());
    let mut what = count(read, "board");
    for (n, name) in [(plan.parts.len(), "mechanical part"), (cables, "cable")] {
        if n > 0 {
            what.push_str(&format!(", {}", count(n, name)));
        }
    }
    let line = format!(
        "BOM of {}: {what}, {} in {} → {} ({} ms)",
        plan.assembly,
        count(r.parts, "part"),
        count(r.lines, "line"),
        written.join(", "),
        t0.elapsed().as_millis()
    );
    r.messages.insert(0, line);
    r
}

/// The note at the bottom right.
fn toast(r: &BomDone) -> Toast {
    let Some(dir) = &r.dir else {
        let (text, kind) = if r.cancelled {
            ("Assembly BOM: cancelled", ToastKind::Ok)
        } else {
            ("Assembly BOM: nothing written", ToastKind::Error)
        };
        return Toast::new(text, kind).with_action("Show", ToastAction::ShowMessages);
    };
    let mut text = format!(
        "Assembly BOM written · {} in {}",
        count(r.parts, "part"),
        count(r.lines, "line")
    );
    let failed = r.messages.iter().any(|m| m.starts_with("[Error]"));
    let left_out = [(r.boards_left_out, "board"), (r.cables_left_out, "cable")];
    for (n, what) in left_out.into_iter().filter(|(n, _)| *n > 0) {
        text.push_str(&format!(" · {} left out", count(n, what)));
    }
    if failed && r.boards_left_out + r.cables_left_out == 0 {
        text.push_str(" · one file not written (see Messages)");
    }
    let kind = if failed {
        ToastKind::Warning
    } else {
        ToastKind::Ok
    };
    Toast::new(text, kind).with_action("Open folder", ToastAction::OpenFolder(dir.clone()))
}

impl crate::TracetiumApp {
    /// Assembly › Assembly BOM on the assembly `key`: starts the export on a worker thread. False when it cannot start
    /// (not open, no board, an export already runs).
    pub fn assembly_export_bom(&mut self, key: &str) -> bool {
        // the open project with unsaved changes: the file on the disk is what is read
        let same = |p: &Path| std::fs::canonicalize(p).ok();
        let unsaved = self
            .project
            .as_ref()
            .filter(|p| {
                p.sheets
                    .keys()
                    .chain(p.boards.keys())
                    .any(|d| p.is_dirty(d))
            })
            .and_then(|p| same(&p.file));
        let Some(d) = self.assembly_docs.get_mut(key) else {
            return false;
        };
        if !AsmCmd::ExportBom.enabled(d) {
            return false;
        }
        let p = plan(d);
        if let Some(e) = p
            .entries
            .iter()
            .find(|e| unsaved.is_some() && same(&e.project_file) == unsaved)
        {
            self.messages.push(format!(
                "[Info] {}: its project has unsaved changes – the BOM lists the saved files",
                e.designator
            ));
        }
        d.export_job = Some(ExportJob::start("BOM", false, move |cancel, say| {
            let r = run(&p, cancel, say);
            Done {
                toast: toast(&r),
                messages: r.messages,
                step: None,
            }
        }));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::harness::Wire;

    #[test]
    fn a_cancelled_export_writes_nothing_and_says_so() {
        let dir = std::env::temp_dir().join(format!("tr-asm-bom-{}", std::process::id()));
        let plan = Plan {
            assembly: "Sys".into(),
            stem: dir.join("BOM").join("Sys BOM"),
            entries: vec![Entry {
                designator: "MB1".into(),
                project_file: dir.join("a.kicad_pro"),
                board: "a.kicad_pcb".into(),
            }],
            parts: vec![],
            cables: vec![],
        };
        let r = run(&plan, &Arc::new(AtomicBool::new(true)), &|_| {});
        assert!(r.cancelled && r.dir.is_none() && !dir.exists());
        assert_eq!(r.messages, ["BOM of Sys: cancelled, no file written"]);
        assert_eq!(toast(&r).text, "Assembly BOM: cancelled");
    }

    #[test]
    fn a_cable_is_its_housings_contacts_and_wires() {
        use tr_model::harness::HarnessConnector;
        use tr_model::our_id::SeededIds;
        use tr_model::units::UNITS_PER_MM as MM;
        let ids = &mut SeededIds::new(1);
        let part = |mpn: &str, maker: &str| Part {
            mpn: mpn.into(),
            maker: maker.into(),
        };
        let mut h = Harness::new("Motor", ids);
        let mut p1 = HarnessConnector::new(ids, "P1", &["1", "2"]);
        (p1.mpn, p1.maker) = ("PHR-2".into(), "JST".into());
        p1.pins[1].contact = part("SPH-002", "JST");
        let p2 = HarnessConnector::new(ids, "P2", &["1"]);
        let mut red = Wire::new(ids, End::at(p1.id, "1"), End::at(p2.id, "1"));
        (red.colour, red.area) = ("red".into(), 220_000);
        let mut loose = Wire::new(ids, End::at(p1.id, "2"), End::Free(part("RV1-4", "")));
        (loose.part, loose.length) = (part("1061", "Lapp"), 80 * MM);
        h.length = 150 * MM;
        h.connectors = vec![p1, p2];
        h.wires = vec![red, loose];
        let rows: Vec<(String, String, String)> = cable_items("W1", &h)
            .into_iter()
            .map(|i| {
                let known = i.parameters.iter().filter(|(_, v)| !v.is_empty());
                let text: Vec<_> = known.map(|(k, v)| format!("{k}={v}")).collect();
                (i.designator, i.value, text.join(", "))
            })
            .collect();
        let row = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        let want = [
            row("W1:P1", "PHR-2", "Manufacturer=JST"),
            row("W1:P1.2", "SPH-002", "Manufacturer=JST"),
            row("W1:P2", "Connector, 1 pin", ""),
            row(
                "W1:wire 1",
                "Wire",
                "Wire colour=red, Wire area=0.22 mm², Wire length=150 mm",
            ),
            row("W1:wire 2", "1061", "Manufacturer=Lapp, Wire length=80 mm"),
            row("W1:wire 2 end 2", "RV1-4", ""),
        ];
        assert_eq!(rows, want);
    }
}
