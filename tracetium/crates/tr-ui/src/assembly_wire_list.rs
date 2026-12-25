//! The wire list of an assembly (Assembly › Wire List): two tables to make the cables from, written
//! into `Project Outputs for <assembly>/Wire List/`.
//!
//! * `<assembly> Wire List.csv`: every wire of every harness entry with both ends, where they are plugged in and the
//!   nets there, its colour, cross-section and length.
//! * `<assembly> Harness Parts.csv`: housings, a contact for every cavity a wire goes to, the parts at free ends, and
//!   the metres of each wire. A harness file used twice counts twice. What has no order number, and a wire without a
//!   length, has a line of its own, so nothing is missing without being seen.
//! * It takes the harnesses as they are in the tab, saved or not.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use tr_model::harness::{End, Harness, Part, Wire};
use tr_model::our_id::OurId;
use tr_model::units::to_mm;
use tr_out::assembly::{csv_field, natural_cmp};

use crate::assembly_doc::AssemblyDoc;
use crate::assembly_harness_edit::given;

const WIRE_COLUMNS: [&str; 15] = [
    "Harness",
    "From",
    "Plugged into",
    "Net",
    "To",
    "Plugged into",
    "Net",
    "Signal",
    "Colour",
    "Cross-section mm2",
    "Diameter mm",
    "Length mm",
    "Part",
    "Maker",
    "Note",
];
const PART_COLUMNS: [&str; 7] = [
    "Kind",
    "Part",
    "Maker",
    "Description",
    "Quantity",
    "Unit",
    "Harnesses",
];

/// The two tables, and what has to be said about them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct WireList {
    pub wires: String,
    pub parts: String,
    /// Wires and harnesses in the tables.
    pub counts: [usize; 2],
    /// Wires without a length.
    pub no_length: usize,
    /// Harness entries whose file is not read, with the reason.
    pub left_out: Vec<String>,
}

fn row(out: &mut String, fields: &[&str]) {
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        csv_field(out, f);
    }
    out.push_str("\r\n");
}

/// Kind, order number, maker and description of a line of the parts.
type Line = (Kind, String, String, String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Housing,
    Contact,
    FreeEnd,
    /// By length.
    Wire,
    /// By number: their length is not given.
    WireNoLength,
}

#[derive(Default)]
struct Parts {
    /// Pieces, or the sum of the lengths in internal units; the harnesses.
    lines: BTreeMap<Line, (i128, Vec<String>)>,
}

impl Parts {
    fn add(&mut self, line: Line, much: i128, harness: &str) {
        let (sum, of) = self.lines.entry(line).or_default();
        *sum += much;
        if of.last().is_none_or(|h| h != harness) {
            of.push(harness.to_string());
        }
    }

    fn part(&mut self, kind: Kind, part: &Part, what: &str, harness: &str) {
        let line = (kind, part.mpn.clone(), part.maker.clone(), what.to_string());
        self.add(line, 1, harness);
    }

    fn harness(&mut self, name: &str, h: &Harness) {
        for c in &h.connectors {
            let housing = Part {
                mpn: c.mpn.clone(),
                maker: c.maker.clone(),
            };
            let n = c.pins.len();
            let what = format!("{n} cavit{}", if n == 1 { "y" } else { "ies" });
            self.part(Kind::Housing, &housing, &what, name);
            let wired: BTreeSet<&str> = h
                .wires
                .iter()
                .flat_map(Wire::ends)
                .filter(|e| e.connector == c.id)
                .map(|e| e.pin.as_str())
                .collect();
            for p in c.pins.iter().filter(|p| wired.contains(p.number.as_str())) {
                self.part(Kind::Contact, &p.contact, "", name);
            }
        }
        for w in &h.wires {
            for end in [&w.from, &w.to] {
                if let End::Free(part) = end {
                    self.part(Kind::FreeEnd, part, "", name);
                }
            }
            let mut what = vec![w.colour.clone()];
            if w.area > 0 {
                what.push(format!("{} mm2", given(w.area as f64 / 1e6)));
            }
            what.retain(|t| !t.is_empty());
            let line = |kind| {
                let part = &w.part;
                (kind, part.mpn.clone(), part.maker.clone(), what.join(", "))
            };
            match h.wire_length(w) {
                Some(long) => self.add(line(Kind::Wire), i128::from(long), name),
                None => self.add(line(Kind::WireNoLength), 1, name),
            }
        }
    }

    fn csv(&self) -> String {
        let mut out = String::new();
        row(&mut out, &PART_COLUMNS);
        for ((kind, mpn, maker, what), (much, of)) in &self.lines {
            let metres = || {
                // to the next centimetre, so the sum of what is cut off is not short
                let mm = *much as f64 / tr_model::units::UNITS_PER_MM as f64;
                given((mm / 10.0 - 1e-9).ceil() / 100.0)
            };
            let (name, quantity, unit) = match kind {
                Kind::Housing => ("Housing", much.to_string(), "pcs"),
                Kind::Contact => ("Contact", much.to_string(), "pcs"),
                Kind::FreeEnd => ("Free end", much.to_string(), "pcs"),
                Kind::Wire => ("Wire", metres(), "m"),
                Kind::WireNoLength => ("Wire without a length", much.to_string(), "pcs"),
            };
            let of = of.join(", ");
            row(&mut out, &[name, mpn, maker, what, &quantity, unit, &of]);
        }
        out
    }
}

impl AssemblyDoc {
    /// The wire list and the parts of all harnesses (module text).
    pub fn wire_list(&self) -> WireList {
        let mut list = WireList::default();
        let mut parts = Parts::default();
        row(&mut list.wires, &WIRE_COLUMNS);
        let mut entries: Vec<_> = self.assembly().harnesses().collect();
        entries.sort_by(|a, b| natural_cmp(&a.designator, &b.designator));
        for entry in entries {
            let name = entry.designator.as_str();
            let h = match self.harness_read(entry.id()) {
                Ok(h) => h,
                Err(why) => {
                    list.left_out.push(format!("{name}: {why}"));
                    continue;
                }
            };
            list.counts[1] += 1;
            parts.harness(name, h);
            for w in h.wires_in_order() {
                list.counts[0] += 1;
                let long = h.wire_length(w);
                list.no_length += usize::from(long.is_none());
                let [from, to] = [&w.from, &w.to].map(|e| self.end_fields(entry.id(), h, e));
                let fields = [
                    name,
                    &from[0],
                    &from[1],
                    &from[2],
                    &to[0],
                    &to[1],
                    &to[2],
                    &w.signal,
                    &w.colour,
                    &given(w.area as f64 / 1e6),
                    &given(to_mm(w.diameter)),
                    &given(to_mm(long.unwrap_or_default())),
                    &w.part.mpn,
                    &w.part.maker,
                    &w.note,
                ];
                row(&mut list.wires, &fields);
            }
        }
        list.parts = parts.csv();
        list
    }

    /// `P1.3`, `MB1:J1` and the net there of a wire end; of a free end what is on it.
    fn end_fields(&self, entry: OurId, h: &Harness, end: &End) -> [String; 3] {
        match end {
            End::Free(p) if p.mpn.is_empty() => ["free end".into(), String::new(), String::new()],
            End::Free(p) => [format!("free end, {}", p.mpn), String::new(), String::new()],
            End::Pin(at) => {
                let into = self
                    .assembly()
                    .harness(entry)
                    .and_then(|e| e.ends().get(&at.connector))
                    .map(|c| self.ed.end_name(*c));
                [
                    h.end_text(end).unwrap_or_default(),
                    into.unwrap_or_default(),
                    self.net_of_end(entry, end),
                ]
            }
        }
    }
}

impl crate::TracetiumApp {
    /// Assembly › Wire List: writes both tables; the result goes to Messages and into a toast. Returns the files.
    pub fn assembly_wire_list(&mut self, key: &str) -> Vec<PathBuf> {
        let Some(doc) = self.assembly_docs.get_mut(key) else {
            return Vec::new();
        };
        // a cell that is being typed in belongs to the list
        if let Err(why) = doc.take_typed_cell() {
            self.messages.push(format!("Not changed: {why}"));
        }
        let list = doc.wire_list();
        let stem = doc.path.file_stem().unwrap_or_default().to_string_lossy();
        let dir = doc
            .dir()
            .join(format!("Project Outputs for {stem}"))
            .join("Wire List");
        let mut files = Vec::new();
        let mut lines = Vec::new();
        for why in &list.left_out {
            lines.push(format!("[Error] Wire List: harness left out – {why}"));
        }
        let [wires, harnesses] = list.counts;
        if harnesses > 0 {
            if let Err(e) = std::fs::create_dir_all(&dir) {
                lines.push(format!("[Error] Wire List: {}: {e}", dir.display()));
            } else {
                for (what, text) in [("Wire List", &list.wires), ("Harness Parts", &list.parts)] {
                    let file = dir.join(format!("{stem} {what}.csv"));
                    match crate::kicad::write_atomic(&file, text.as_bytes()) {
                        Ok(()) => files.push(file),
                        Err(why) => lines.push(format!("[Error] {what}: {why}")),
                    }
                }
            }
        }
        if !files.is_empty() {
            let s = |n: usize| if n == 1 { "" } else { "s" };
            let names: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
            let done = format!(
                "Wire List of {stem}: {wires} wire{} of {harnesses} harness{} → {}",
                s(wires),
                if harnesses == 1 { "" } else { "es" },
                names.join(", ")
            );
            lines.insert(0, done);
        }
        if list.no_length > 0 && !files.is_empty() {
            let n = list.no_length;
            lines.push(format!(
                "[Warning] Wire List: {n} wire{} without a length; type it in the table of the harness or use Take \
                 Lengths from 3D",
                if n == 1 { " is" } else { "s are" }
            ));
        }
        self.messages.extend(lines);
        self.toast = Some(crate::toast::files_written("Wire List", &files));
        files
    }
}
