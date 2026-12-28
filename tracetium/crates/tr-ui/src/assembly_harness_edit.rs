//! The selected harness of an assembly tab, edited in place: its designator and length, the parts and contacts of its
//! connectors, and its wires – signal, colour, cross-section, diameter, length, part and note – with Add Wire and
//! Remove Wires.
//!
//! * Every change is one undo step of the tab ([`tr_edit::assembly::AssemblyEditor::edit_harness_file`]) and is seen
//!   at once in the 3D view, the check and every other use of the same file in this assembly.
//! * The harness file is written by Save, together with the assembly. A file that another program changed since it was
//!   read is not written over; Reload Boards takes it once there are no changes of our own.
//! * A value typed into a cell of a selected wire goes to all selected wires.
//! * The column 3D way tells how long each wire is as the 3D view lays it, and Take Lengths from 3D makes these the
//!   lengths of the wires, with an addition for the ends.
//! * A cell is taken when it is left, also by a click that selects something else; Escape gives the old value back.

use crate::assembly_doc::{AssemblyDoc, DocReply};
use crate::assembly_harness::read_harness;
use egui::{Align, Button, TextEdit, Ui, WidgetInfo, WidgetType};
use std::collections::BTreeMap;
use tr_model::assembly::pin_order;
use tr_model::assembly_harness::HarnessUse;
use tr_model::harness::{End, Harness, HarnessConnector, Part, Wire, WireEnd, MAX_LENGTH};
use tr_model::our_id::{OsIds, OurId};
use tr_model::units::{to_mm, UNITS_PER_MM};

/// A value of a wire that is typed in the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Col {
    Signal,
    Colour,
    Area,
    Diameter,
    Length,
    Part,
    Note,
}

impl Col {
    const ALL: [Col; 7] = [
        Col::Signal,
        Col::Colour,
        Col::Area,
        Col::Diameter,
        Col::Length,
        Col::Part,
        Col::Note,
    ];

    fn title(self) -> &'static str {
        match self {
            Col::Signal => "Signal",
            Col::Colour => "Colour",
            Col::Area => "mm²",
            Col::Diameter => "Ø mm",
            Col::Length => "Length mm",
            Col::Part => "Part",
            Col::Note => "Note",
        }
    }

    /// The value in an undo step and in the name of its field.
    fn word(self) -> &'static str {
        match self {
            Col::Signal => "Signal",
            Col::Colour => "Colour",
            Col::Area => "Cross-section",
            Col::Diameter => "Diameter",
            Col::Length => "Length",
            Col::Part => "Part",
            Col::Note => "Note",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Col::Signal => "What runs through the wire",
            Col::Colour => {
                "Colour of the insulation, e.g. red or white/blue – the 3D view draws the first one"
            }
            Col::Area => "Cross-section of the conductor in mm², e.g. 0.35",
            Col::Diameter => {
                "Outer diameter with the insulation – the 3D view draws the cable from it"
            }
            Col::Length => "Length of this wire; empty = the length of the harness",
            Col::Part => "Order number of the wire",
            Col::Note => "For a free end: what it goes to",
        }
    }

    fn width(self) -> f32 {
        match self {
            Col::Area | Col::Diameter | Col::Length => 52.0,
            _ => 84.0,
        }
    }

    fn text(self, w: &Wire) -> String {
        match self {
            Col::Signal => w.signal.clone(),
            Col::Colour => w.colour.clone(),
            Col::Area => given(w.area as f64 / 1e6),
            Col::Diameter => given(to_mm(w.diameter)),
            Col::Length => given(to_mm(w.length)),
            Col::Part => w.part.mpn.clone(),
            Col::Note => w.note.clone(),
        }
    }

    fn set(self, w: &mut Wire, text: &str) -> Result<(), String> {
        match self {
            Col::Signal => w.signal = text.to_string(),
            Col::Colour => w.colour = text.to_string(),
            Col::Area if text.is_empty() => w.area = 0,
            Col::Area => {
                let area = crate::harness_doc::parse_area_um2(text)?;
                w.area = i64::try_from(area).map_err(|_| "the number is too large".to_string())?;
            }
            Col::Diameter => w.diameter = length(text)?,
            Col::Length => w.length = length(text)?,
            Col::Part => order(&mut w.part, text),
            Col::Note => w.note = text.to_string(),
        }
        Ok(())
    }
}

/// A text field of the selected harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cell {
    Designator,
    /// The length of every wire without one of its own.
    Length,
    /// Order number and maker of the housing of a connector, and the contact in all its cavities.
    Housing(OurId),
    Maker(OurId),
    Contact(OurId),
    Wire(OurId, Col),
}

/// The selected harness entry of a tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selected {
    pub harness: OurId,
    /// The selected wires; a check finding selects the one it points at.
    pub wires: Vec<OurId>,
    /// A cell that is being typed in, and why the last text was refused.
    typing: Option<(Cell, String)>,
    /// The cell being typed in was drawn in this frame.
    drawn: bool,
    refused: Option<String>,
    /// The ends picked for Add Wire.
    new_wire: [Option<End>; 2],
    /// What Take Lengths from 3D adds to every wire for its ends, as typed.
    addition: String,
}

impl Selected {
    pub(crate) fn new(harness: OurId) -> Selected {
        Selected {
            harness,
            wires: Vec::new(),
            typing: None,
            drawn: false,
            refused: None,
            new_wire: [None, None],
            addition: "20".to_string(),
        }
    }
}

/// Why there are no lengths to take.
const SHOW_3D: &str =
    "Show the 3D view first: the lengths are those of the cables it lays for the assembly as it is now";

/// Why Take Lengths from 3D has nothing to work on.
const NO_WIRES: &str = "The harness has no wires yet – add wires first, then take their lengths";

/// Why Take Lengths from 3D is not possible now (`None`: it is); `laid` = the 3D view lays the cables.
fn why_no_lengths(laid: bool, wires: usize) -> Option<&'static str> {
    if wires == 0 {
        Some(NO_WIRES)
    } else if !laid {
        Some(SHOW_3D)
    } else {
        None
    }
}

/// A number with at most three decimals, without trailing zeros; empty for 0 (not given).
pub(crate) fn given(v: f64) -> String {
    if v == 0.0 {
        return String::new();
    }
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A length of 0 or more; an empty text is 0 (not given).
fn length(text: &str) -> Result<i64, String> {
    if text.is_empty() {
        return Ok(0);
    }
    let v = crate::parse_length(text, UNITS_PER_MM)
        .filter(|v| *v >= 0)
        .ok_or_else(|| format!("\"{text}\" is not a length – type a number in mm, e.g. 120"))?;
    if v > MAX_LENGTH {
        return Err(format!("\"{text}\" is more than the greatest length, 1 km"));
    }
    Ok(v)
}

/// Another order number is not a part of the same maker.
fn order(part: &mut Part, mpn: &str) {
    if part.mpn != mpn {
        *part = Part {
            mpn: mpn.to_string(),
            maker: String::new(),
        };
    }
}

/// The one contact in all cavities of `c`, or that there are several.
fn contact_text(c: &HarnessConnector) -> String {
    let mut all = c.pins.iter().map(|p| p.contact.mpn.as_str());
    let first = all.next().unwrap_or_default();
    if all.all(|x| x == first) {
        first.to_string()
    } else {
        "several".to_string()
    }
}

impl AssemblyDoc {
    /// Changes the harness document of entry `id` by `change` as one undo step. Nothing is written to the disk.
    pub fn edit_harness(
        &mut self,
        id: OurId,
        label: &str,
        change: impl FnOnce(&mut Harness) -> Result<(), String>,
    ) -> Result<(), String> {
        let old = self.harness_read(id)?.clone();
        let file = self
            .assembly()
            .harness(id)
            .map(|h| h.file.clone())
            .ok_or("no such harness")?;
        let mut new = old.clone();
        change(&mut new)?;
        self.ed
            .edit_harness_file(label, &file, &old, new)
            .map_err(|e| e.message)?;
        self.refresh(false);
        Ok(())
    }

    /// Sets a value of the wires `wires` of harness `id`.
    pub fn set_wires(
        &mut self,
        id: OurId,
        wires: &[OurId],
        col: Col,
        text: &str,
    ) -> Result<(), String> {
        let label = format!("Change {} of {}", col.word(), self.wires_name(id, wires));
        self.edit_harness(id, &label, |h| {
            for w in h.wires.iter_mut().filter(|w| wires.contains(&w.id)) {
                col.set(w, text.trim())?;
            }
            Ok(())
        })
    }

    /// How long the wires of harness `id` are as the 3D view lays them, mm: the longest way of all uses of the harness
    /// file; `None` where there is no free way. A wire with a free end is absent. Nothing before the 3D view laid the
    /// cables of the assembly as it is now.
    pub fn wire_ways(&self, id: OurId) -> Option<BTreeMap<OurId, Option<f64>>> {
        let file = &self.assembly().harness(id)?.file;
        let mut longest: BTreeMap<OurId, Option<f64>> = BTreeMap::new();
        for ((entry, wire), way) in self.view3d.wire_ways(self)? {
            if self
                .assembly()
                .harness(entry)
                .is_some_and(|h| h.file == *file)
            {
                let now = longest.entry(wire).or_insert(way);
                *now = now.zip(way).map(|(a, b)| a.max(b));
            }
        }
        Some(longest)
    }

    /// The lengths of `wires` of harness `id` become those of the 3D view with `addition` for the ends, rounded up to
    /// whole millimetres. Returns how many wires have no way there and keep their length.
    pub fn take_lengths(
        &mut self,
        id: OurId,
        wires: &[OurId],
        addition: &str,
    ) -> Result<usize, String> {
        let addition = to_mm(length(addition.trim())?);
        if wires.is_empty() {
            return Err(NO_WIRES.to_string());
        }
        let ways = self.wire_ways(id).ok_or(SHOW_3D)?;
        let ways: BTreeMap<OurId, f64> = wires
            .iter()
            .filter_map(|w| Some((*w, ways.get(w).copied()??)))
            .collect();
        if ways.is_empty() {
            return Err("No free way is laid for these wires in the 3D view".to_string());
        }
        let label = format!("Take Lengths of {} from 3D", self.wires_name(id, wires));
        self.edit_harness(id, &label, |h| {
            for w in &mut h.wires {
                if let Some(way) = ways.get(&w.id) {
                    // too much is refused by the check of the harness
                    let mm = (way + addition - 1e-6).ceil() as i64;
                    w.length = mm.saturating_mul(UNITS_PER_MM);
                }
            }
            Ok(())
        })?;
        Ok(wires.len() - ways.len())
    }

    /// `W1 P1.3`, or `3 Wires of W1`.
    fn wires_name(&self, id: OurId, wires: &[OurId]) -> String {
        let name = self
            .assembly()
            .harness(id)
            .map(|h| h.designator.clone())
            .unwrap_or_default();
        let one = |w: &OurId| {
            let h = self.harness_read(id).ok()?;
            let wire = h.wires.iter().find(|x| x.id == *w)?;
            h.end_text(&wire.from).or_else(|| h.end_text(&wire.to))
        };
        match wires {
            [w] => format!("{name} {}", one(w).unwrap_or_default()),
            _ => format!("{} Wires of {name}", wires.len()),
        }
    }

    /// Takes the wires `wires` out of harness `id`.
    pub fn remove_wires(&mut self, id: OurId, wires: &[OurId]) -> Result<(), String> {
        let label = format!("Remove {}", self.wires_name(id, wires));
        self.edit_harness(id, &label, |h| {
            h.wires.retain(|w| !wires.contains(&w.id));
            Ok(())
        })
    }

    /// A new wire of harness `id` between two ends, named after the net it takes from a board. Selects it.
    pub fn add_wire(&mut self, id: OurId, from: End, to: End) -> Result<OurId, String> {
        let mut wire = Wire::new(&mut OsIds, from, to);
        wire.signal = [&wire.from, &wire.to]
            .map(|e| self.net_of_end(id, e))
            .into_iter()
            .find(|net| !net.is_empty())
            .unwrap_or_default();
        let new = wire.id;
        let name = self.wires_name(id, &[]).replacen("0 Wires of ", "", 1);
        self.edit_harness(id, &format!("Add Wire to {name}"), |h| {
            h.wires.push(wire);
            Ok(())
        })?;
        if let Some(sel) = self.sel_harness.as_mut().filter(|s| s.harness == id) {
            sel.wires = vec![new];
        }
        Ok(new)
    }

    /// Delete on the selected harness: its selected wires, else the harness itself.
    pub fn delete_in_harness(&mut self) -> Result<(), String> {
        match self.sel_harness.as_ref() {
            Some(sel) if !sel.wires.is_empty() => {
                let (id, wires) = (sel.harness, sel.wires.clone());
                self.remove_wires(id, &wires)
            }
            _ => self.remove_selected_harness(),
        }
    }

    fn set_cell(&mut self, id: OurId, cell: Cell, text: &str) -> Result<(), String> {
        let text = text.trim();
        let name = self
            .assembly()
            .harness(id)
            .map(|h| h.designator.clone())
            .unwrap_or_default();
        let part = |what: &str| format!("Change {what} of {name}");
        match cell {
            Cell::Designator if text == name => Ok(()),
            Cell::Designator => self.ed.rename_harness(id, text).map_err(|e| e.message),
            Cell::Length => self.edit_harness(id, &part("Length"), |h| {
                h.length = length(text)?;
                Ok(())
            }),
            Cell::Housing(c) | Cell::Maker(c) | Cell::Contact(c) => {
                let what = match cell {
                    Cell::Housing(_) => "Housing",
                    Cell::Maker(_) => "Maker",
                    _ => "Contacts",
                };
                self.edit_harness(id, &part(what), |h| {
                    let c = h.connectors.iter_mut().find(|x| x.id == c);
                    let c = c.ok_or("the connector is gone")?;
                    match cell {
                        Cell::Housing(_) => c.mpn = text.to_string(),
                        Cell::Maker(_) => c.maker = text.to_string(),
                        // the word for different contacts is not an order number
                        _ if text == contact_text(c) => {}
                        _ => {
                            for p in &mut c.pins {
                                order(&mut p.contact, text);
                            }
                        }
                    }
                    Ok(())
                })
            }
            Cell::Wire(w, col) => {
                let chosen = self.sel_harness.as_ref().map(|s| s.wires.clone());
                let wires = chosen.filter(|v| v.contains(&w)).unwrap_or_else(|| vec![w]);
                self.set_wires(id, &wires, col, text)
            }
        }
    }

    /// Takes the text of the cell that is being typed in. A refused one is shown beside the table.
    pub(crate) fn take_typed_cell(&mut self) -> Result<(), String> {
        let Some(sel) = &mut self.sel_harness else {
            return Ok(());
        };
        let Some((cell, text)) = sel.typing.take() else {
            return Ok(());
        };
        let id = sel.harness;
        let done = self.set_cell(id, cell, &text);
        if let Some(sel) = &mut self.sel_harness {
            sel.refused = done.as_ref().err().cloned();
        }
        done
    }

    /// The selection goes somewhere else: a cell being typed in is taken first, a refusal goes to Messages.
    pub(crate) fn leave_harness(&mut self) {
        if let Err(why) = self.take_typed_cell() {
            self.said.push(format!("Not changed: {why}"));
        }
        self.sel_harness = None;
    }

    /// A cell of the selected harness is being typed in.
    pub(crate) fn typing_in_harness(&self) -> bool {
        self.sel_harness
            .as_ref()
            .is_some_and(|s| s.typing.is_some())
    }

    /// The end of a frame: a cell being typed in that is not on the screen any more, because the view changed, is
    /// taken. A refusal goes to Messages.
    pub(crate) fn take_hidden_cell(&mut self) {
        let Some(sel) = &mut self.sel_harness else {
            return;
        };
        let drawn = std::mem::take(&mut sel.drawn);
        if !drawn {
            if let Err(why) = self.take_typed_cell() {
                self.said.push(format!("Not changed: {why}"));
            }
        }
    }

    /// The harness files of the assembly with changes that are not on the disk.
    fn harness_files_unsaved(&self) -> Vec<(&String, &Harness)> {
        let used = |file: &String| self.assembly().harnesses().any(|h| h.file == *file);
        let edited = self.ed.harness_files().iter();
        edited
            .filter(|(file, now)| used(file) && self.harness_disk.get(*file) != Some(now))
            .collect()
    }

    /// What Reload Boards says when it leaves the harness files as they are.
    pub(crate) fn not_reloaded(&self) -> Option<String> {
        let unsaved = self.harness_files_unsaved();
        let names: Vec<&str> = unsaved.iter().map(|(f, _)| f.as_str()).collect();
        (!names.is_empty()).then(|| {
            format!(
                "[Warning] Reload Boards: the harness files are not read again while there are changes that are not \
                 saved: {}",
                names.join(", ")
            )
        })
    }

    /// The harness file `file` is about to be used by a new entry: it is read as it is now, unless it has changes of
    /// our own.
    pub(crate) fn read_harness_anew(&mut self, file: &str) {
        // also when no entry uses the file any more: an entry taken out and added again keeps its changes
        let ours = self.ed.harness_files().get(file);
        if ours.is_some() && ours != self.harness_disk.get(file) {
            return;
        }
        self.harness_disk.remove(file);
        let now = read_harness(&self.project_path(file)).ok();
        let old = self.ed.harness_files().get(file);
        if old.is_some() && old != now.as_ref() {
            self.forget_harness_history(file);
        }
    }

    /// Another program wrote `file`: the steps of our history do not fit it any more.
    fn forget_harness_history(&mut self, file: &str) {
        if self.undo_label().is_some() || self.redo_label().is_some() {
            self.said.push(format!(
                "The harness file {file} was changed outside this tab. The steps before that cannot be undone any more."
            ));
        }
        self.ed.forget_history();
    }

    /// Reads the harness files again – all with `reread`, else only those not read yet. A file with changes of our
    /// own keeps them. True: a reading is not the one it was.
    pub(crate) fn refresh_harnesses(&mut self, reread: bool) -> bool {
        // with unsaved changes the files on the disk are compared at Save, not taken here
        let reread = reread && self.harness_files_unsaved().is_empty();
        let files: std::collections::BTreeSet<String> = self
            .assembly()
            .harnesses()
            .map(|h| h.file.clone())
            .collect();
        let mut fresh = std::collections::BTreeMap::new();
        for file in files {
            if reread || !self.harness_disk.contains_key(&file) {
                let read = read_harness(&self.project_path(&file));
                match &read {
                    Ok(h) => self.harness_disk.insert(file.clone(), h.clone()),
                    Err(_) => self.harness_disk.remove(&file),
                };
                fresh.insert(file, read);
            }
        }
        let other = |(file, now): &(&String, &Harness)| {
            fresh.get(*file).is_some_and(|r| r.as_ref() != Ok(*now))
        };
        let written = self.ed.harness_files().iter().find(other);
        if let Some(file) = written.map(|(file, _)| file.clone()) {
            self.forget_harness_history(&file);
        }
        let mut now = tr_model::assembly_check::Harnesses::new();
        for h in self.ed.assembly().harnesses() {
            let kept = self.ed.harness_files().get(&h.file);
            let read = match (kept.or(self.harness_disk.get(&h.file)), fresh.get(&h.file)) {
                (Some(h), _) => Ok(h.clone()),
                (None, Some(Err(why))) => Err(why.clone()),
                (None, _) => Err("harness not read".to_string()),
            };
            now.insert(h.id(), read);
        }
        let changed = now != self.harness_read;
        self.harness_read = now;
        if let Some(sel) = &mut self.sel_harness {
            match self.harness_read.get(&sel.harness) {
                None => self.sel_harness = None,
                Some(Ok(h)) => sel.wires.retain(|w| h.wires.iter().any(|x| x.id == *w)),
                Some(Err(_)) => sel.wires.clear(),
            }
        }
        changed
    }

    /// Another tab saved a harness file: takes it when this tab uses it.
    pub(crate) fn harness_saved_elsewhere(&mut self) {
        if self.refresh_harnesses(true) {
            self.read_generation += 1;
        }
    }

    /// Writes the harness files that were changed here. When one of them is not the one read last, none is written.
    pub(crate) fn save_harness_files(&mut self) -> Result<(), String> {
        let unsaved: Vec<(String, Harness)> = self
            .harness_files_unsaved()
            .into_iter()
            .map(|(f, h)| (f.clone(), h.clone()))
            .collect();
        let names: Vec<&str> = unsaved.iter().map(|(f, _)| f.as_str()).collect();
        let names = names.join(", ");
        let mut texts = Vec::new();
        for (file, now) in unsaved {
            let path = self.project_path(&file);
            if path.exists() && read_harness(&path).ok().as_ref() != self.harness_disk.get(&file) {
                return Err(format!(
                    "Not saved: the harness file {file} was changed by another program since it was read. To take \
                     that file, undo the changes that are not saved ({names}) and use Reload Boards."
                ));
            }
            let text = now
                .to_text()
                .map_err(|e| format!("{file} not saved: {e}"))?;
            texts.push((path, text, file, now));
        }
        for (path, text, file, now) in texts {
            crate::kicad::write_atomic(&path, text.as_bytes())?;
            self.harness_disk.insert(file, now);
        }
        Ok(())
    }
}

/// The selected harness: its designator and length, where each of its connectors is plugged in, and its wires.
pub(crate) fn detail(ui: &mut Ui, doc: &mut AssemblyDoc) -> Vec<DocReply> {
    let Some(id) = doc.sel_harness.as_ref().map(|s| s.harness) else {
        return Vec::new();
    };
    let Some(entry) = doc.assembly().harness(id).cloned() else {
        return Vec::new();
    };
    let read = doc.harness_read(id).cloned();
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.strong(format!("Harness {}", entry.designator));
        ui.label("Designator:");
        let name = entry.designator.as_str();
        cell(ui, doc, Cell::Designator, name, 80.0, "Harness designator");
        if let Ok(h) = &read {
            ui.label("Length of the wires in mm:");
            let shown = given(to_mm(h.length));
            cell(ui, doc, Cell::Length, &shown, 60.0, "Harness length").on_hover_text(
                "For every wire that has no length of its own, with what the ends need to be stripped and crimped",
            );
        }
    });
    let refused = doc.sel_harness.as_ref().and_then(|s| s.refused.clone());
    if let Some(why) = refused {
        ui.colored_label(ui.visuals().error_fg_color, why);
    }
    let harness = match read {
        Ok(h) => h,
        Err(why) => {
            ui.colored_label(ui.visuals().error_fg_color, why);
            return Vec::new();
        }
    };
    let plug = ends_table(ui, doc, &entry, &harness);
    wires_table(ui, doc, id, &harness);
    let Some((end, into)) = plug else {
        return Vec::new();
    };
    let done = doc.ed.plug_harness(id, end, into);
    doc.refresh(false);
    done.err()
        .map(|e| DocReply::Message(format!("Harness {}: {e}", entry.designator)))
        .into_iter()
        .collect()
}

/// A text field of the selected harness (module text).
fn cell(
    ui: &mut Ui,
    doc: &mut AssemblyDoc,
    cell: Cell,
    value: &str,
    width: f32,
    name: &str,
) -> egui::Response {
    let sel = doc.sel_harness.as_ref();
    let typed = sel.and_then(|s| s.typing.as_ref()).filter(|t| t.0 == cell);
    let mut buf = typed.map_or_else(|| value.to_string(), |t| t.1.clone());
    let id = egui::Id::new(("assembly_harness_cell", sel.map(|s| s.harness), cell));
    let edit = TextEdit::singleline(&mut buf).id(id).desired_width(width);
    let r = ui.add_sized([width, ui.spacing().interact_size.y], edit);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, name));
    let Some(sel) = &mut doc.sel_harness else {
        return r;
    };
    if r.changed() {
        sel.typing = Some((cell, buf));
        sel.refused = None;
    }
    let typing = sel.typing.as_ref().is_some_and(|t| t.0 == cell);
    sel.drawn |= typing;
    // without the keyboard: left just now, or while the tab was not shown
    if typing && !r.has_focus() {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            sel.typing = None;
        } else {
            // a refusal is shown above the table
            let _ = doc.take_typed_cell();
        }
    }
    r
}

/// One row for each connector of the harness with its parts and a list of the connectors it can be plugged into.
/// Returns the choice: the connector of the harness and the new place.
fn ends_table(
    ui: &mut Ui,
    doc: &mut AssemblyDoc,
    entry: &HarnessUse,
    harness: &Harness,
) -> Option<(OurId, Option<OurId>)> {
    let mut connectors: Vec<_> = harness.connectors.iter().collect();
    connectors.sort_by(|a, b| pin_order(&a.designator, &b.designator));
    let mut chosen = None;
    egui::Grid::new("assembly_harness_ends")
        .striped(true)
        .num_columns(6)
        .show(ui, |ui| {
            for h in [
                "Connector",
                "Pins",
                "Plugged into",
                "Housing",
                "Maker",
                "Contacts",
            ] {
                ui.strong(h);
            }
            ui.end_row();
            for c in connectors {
                ui.label(&c.designator);
                ui.label(c.pins.len().to_string());
                let now = entry.ends().get(&c.id).copied();
                let shown = now.map_or("–".to_string(), |x| doc.ed.end_name(x));
                let combo = egui::ComboBox::from_id_salt(("assembly_harness_end", c.id))
                    .selected_text(&shown)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(now.is_none(), "–").clicked() {
                            chosen = Some((c.id, None));
                        }
                        for to in doc.plug_rows() {
                            // a connector of a board takes one end of a harness
                            let free = entry.ends().values().all(|x| *x != to) || now == Some(to);
                            let row = Button::selectable(now == Some(to), doc.ed.end_name(to));
                            let r = ui.add_enabled(free, row).on_disabled_hover_text(
                                "Another connector of this harness is plugged in there",
                            );
                            if r.clicked() {
                                chosen = Some((c.id, Some(to)));
                            }
                        }
                    });
                let name = format!("{} is plugged into", c.designator);
                combo.response.widget_info(|| {
                    let mut info = WidgetInfo::labeled(WidgetType::ComboBox, true, &name);
                    info.current_text_value = Some(shown.clone());
                    info
                });
                let contact = contact_text(c);
                for (what, field, text) in [
                    ("housing", Cell::Housing(c.id), &c.mpn),
                    ("maker", Cell::Maker(c.id), &c.maker),
                    ("contacts", Cell::Contact(c.id), &contact),
                ] {
                    let name = format!("{} {what}", c.designator);
                    let r = cell(ui, doc, field, text, 110.0, &name);
                    if what == "contacts" {
                        r.on_hover_text("Order number of the crimp contact in all cavities");
                    }
                }
                ui.end_row();
            }
        });
    chosen
}

/// The wires in the order of the wire list, with the nets their ends reach.
fn wires_table(ui: &mut Ui, doc: &mut AssemblyDoc, id: OurId, harness: &Harness) {
    let end = |e: &End| match e {
        End::Pin(_) => harness.end_text(e).unwrap_or_default(),
        End::Free(part) if part.mpn.is_empty() => "free end".to_string(),
        End::Free(part) => format!("free end, {}", part.mpn),
    };
    let wires = harness.wires_in_order();
    let order: Vec<OurId> = wires.iter().map(|w| w.id).collect();
    ui.add_space(6.0);
    let ways = doc.wire_ways(id);
    wire_buttons(ui, doc, id, harness, &order);
    length_buttons(ui, doc, id, &order, ways.is_some());
    if wires.is_empty() {
        ui.label("The harness has no wires.");
        return;
    }
    egui::Grid::new("assembly_harness_wires")
        .striped(true)
        .num_columns(5 + Col::ALL.len())
        .show(ui, |ui| {
            for h in ["From", "Net", "To", "Net"] {
                ui.strong(h);
            }
            for col in Col::ALL {
                ui.strong(col.title()).on_hover_text(col.hint());
                if col == Col::Length {
                    ui.strong("3D way").on_hover_text(
                        "How long the wire is in the 3D view, mm, from connector to connector, without what is in \
                         the housings",
                    );
                }
            }
            ui.end_row();
            for w in wires {
                let Some(sel) = &doc.sel_harness else {
                    return;
                };
                let marked = sel.wires.contains(&w.id);
                let r = ui.selectable_label(marked, end(&w.from)).on_hover_text(
                    "A click selects the wire, Ctrl adds one, Shift all up to it; a value typed into a selected \
                     wire goes to all of them",
                );
                if marked && doc.reveal {
                    r.scroll_to_me(Some(Align::Center));
                }
                if r.clicked() {
                    let keys = ui.input(|i| i.modifiers);
                    let now = pick(&order, &sel.wires, w.id, keys);
                    if let Some(sel) = &mut doc.sel_harness {
                        sel.wires = now;
                    }
                }
                ui.label(doc.net_of_end(id, &w.from));
                ui.label(end(&w.to));
                ui.label(doc.net_of_end(id, &w.to));
                let from = match &w.from {
                    End::Pin(_) => end(&w.from),
                    End::Free(_) => end(&w.to),
                };
                for col in Col::ALL {
                    let name = format!("{from} {}", col.word().to_lowercase());
                    let field = Cell::Wire(w.id, col);
                    if col == Col::Colour {
                        ui.horizontal(|ui| {
                            cell(ui, doc, field, &w.colour, col.width(), &name);
                            if let Some(c) = colour_menu(ui, &w.colour, &name) {
                                let done = doc.set_cell(id, field, c);
                                if let Some(sel) = &mut doc.sel_harness {
                                    sel.refused = done.err();
                                }
                            }
                        });
                    } else {
                        cell(ui, doc, field, &col.text(w), col.width(), &name);
                    }
                    if col == Col::Length {
                        let way = ways.as_ref().map(|v| v.get(&w.id).copied());
                        way_cell(ui, way, harness.wire_length(w));
                    }
                }
                ui.end_row();
            }
        });
}

/// How long a wire is in the 3D view: `None` = no cables are laid, `Some(None)` = the wire is in no cable,
/// `Some(Some(None))` = no free way.
fn way_cell(ui: &mut Ui, way: Option<Option<Option<f64>>>, given: Option<i64>) {
    match way {
        None => ui.weak("show 3D").on_hover_text(SHOW_3D),
        Some(None) => ui.weak("no cable").on_hover_text(
            "The wire is in no cable: an end is free or its connector is not plugged in",
        ),
        Some(Some(None)) => ui
            .colored_label(ui.visuals().warn_fg_color, "no way")
            .on_hover_text("Boards, parts or other cables leave no room for the cable"),
        Some(Some(Some(mm))) => {
            let text = format!("{mm:.0}");
            if given.is_some_and(|l| to_mm(l) < mm) {
                ui.colored_label(ui.visuals().warn_fg_color, text)
                    .on_hover_text("The wire is shorter than its way")
            } else {
                ui.label(text)
            }
        }
    };
}

/// Take Lengths from 3D with the addition for the ends; for the selected wires, else for all.
fn length_buttons(ui: &mut Ui, doc: &mut AssemblyDoc, id: OurId, order: &[OurId], laid: bool) {
    let Some(sel) = &mut doc.sel_harness else {
        return;
    };
    let mut take = false;
    ui.horizontal(|ui| {
        let why_not = why_no_lengths(laid, order.len());
        let button = ui
            .add_enabled(why_not.is_none(), Button::new("Take Lengths from 3D"))
            .on_hover_text(
                "The length of the selected wires, else of all: their way in the 3D view and the addition for the \
                 ends, rounded up to whole millimetres",
            )
            .on_disabled_hover_text(why_not.unwrap_or(SHOW_3D));
        take = button.clicked();
        ui.label("+");
        let field = TextEdit::singleline(&mut sel.addition).desired_width(40.0);
        let r = ui.add(field).on_hover_text(
            "Added to every wire: what is in the housings, what is stripped and crimped, and some slack",
        );
        r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Addition for the ends"));
        ui.label("mm for the ends");
    });
    if !take {
        return;
    }
    let addition = sel.addition.clone();
    let wires = if sel.wires.is_empty() {
        order.to_vec()
    } else {
        sel.wires.clone()
    };
    let done = doc.take_lengths(id, &wires, &addition);
    if let Ok(left @ 1..) = done {
        doc.said.push(format!(
            "{left} of {} wires have no way in the 3D view and keep their length.",
            wires.len()
        ));
    }
    if let Some(sel) = &mut doc.sel_harness {
        sel.refused = done.err();
    }
}

/// The selection after a click on wire `on` in a table with the rows `order`.
fn pick(order: &[OurId], now: &[OurId], on: OurId, keys: egui::Modifiers) -> Vec<OurId> {
    let at = |id: &OurId| order.iter().position(|x| x == id);
    let mut out = now.to_vec();
    match (now.last().and_then(at), at(&on)) {
        (Some(a), Some(b)) if keys.shift => {
            // the row the range starts at stays the last one, so another Shift+click starts there again
            out = order[a.min(b)..=a.max(b)].to_vec();
            out.retain(|x| *x != order[a]);
            out.push(order[a]);
        }
        _ if keys.command || keys.ctrl => {
            out.retain(|x| *x != on);
            if out.len() == now.len() {
                out.push(on);
            }
        }
        _ => out = vec![on],
    }
    out
}

/// A button in the colour of the wire with the colours the 3D view knows. Returns the one chosen.
fn colour_menu(ui: &mut Ui, now: &str, name: &str) -> Option<&'static str> {
    use crate::assembly_cables::{colour, COLOURS};
    let swatch = |name: &str| {
        let [r, g, b] = colour(name);
        egui::RichText::new("⏹").color(egui::Color32::from(egui::Rgba::from_rgb(r, g, b)))
    };
    let mut chosen = None;
    let menu = ui.menu_button(swatch(now), |ui| {
        for c in COLOURS {
            ui.horizontal(|ui| {
                ui.label(swatch(c));
                if ui.button(c).clicked() {
                    chosen = Some(c);
                    ui.close();
                }
            });
        }
    });
    let name = format!("Pick {name}");
    menu.response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
    chosen
}

/// Select All Wires, Remove Wires, and Add Wire with its two ends.
fn wire_buttons(ui: &mut Ui, doc: &mut AssemblyDoc, id: OurId, harness: &Harness, order: &[OurId]) {
    let Some(mut sel) = doc.sel_harness.clone() else {
        return;
    };
    let mut connectors: Vec<_> = harness.connectors.iter().collect();
    connectors.sort_by(|a, b| pin_order(&a.designator, &b.designator));
    let mut pins: Vec<End> = Vec::new();
    for c in connectors {
        pins.extend(c.pins.iter().map(|p| {
            End::Pin(WireEnd {
                connector: c.id,
                pin: p.number.clone(),
            })
        }));
    }
    let text = |e: &End| {
        harness
            .end_text(e)
            .unwrap_or_else(|| "free end".to_string())
    };
    // a pin that is gone after an undo is no choice any more
    for e in &mut sel.new_wire {
        e.take_if(|e| matches!(e, End::Pin(_)) && !pins.contains(e));
    }
    let mut done = None;
    ui.horizontal(|ui| {
        let some = !order.is_empty();
        if ui
            .add_enabled(some, Button::new("Select All Wires"))
            .clicked()
        {
            sel.wires = order.to_vec();
        }
        let remove = ui
            .add_enabled(!sel.wires.is_empty(), Button::new("Remove Wires"))
            .on_hover_text("Take the selected wires out of the harness (Del)")
            .on_disabled_hover_text("Click a wire in the column From");
        if remove.clicked() {
            done = Some(None);
        }
        ui.separator();
        for (k, name) in ["New wire from", "New wire to"].into_iter().enumerate() {
            let now = &mut sel.new_wire[k];
            let shown = now.as_ref().map_or("–".to_string(), text);
            let combo = egui::ComboBox::from_id_salt((name, id))
                .selected_text(&shown)
                .width(80.0)
                .show_ui(ui, |ui| {
                    let free = (k == 1).then(|| End::Free(Part::default()));
                    for e in pins.iter().cloned().chain(free) {
                        let label = text(&e);
                        ui.selectable_value(now, Some(e), label);
                    }
                });
            combo.response.widget_info(|| {
                let mut info = WidgetInfo::labeled(WidgetType::ComboBox, true, name);
                info.current_text_value = Some(shown.clone());
                info
            });
        }
        let ends = match &sel.new_wire {
            [Some(a), Some(b)] => Some((a.clone(), b.clone())),
            _ => None,
        };
        let add = ui
            .add_enabled(ends.is_some(), Button::new("Add Wire"))
            .on_disabled_hover_text("Choose the two ends of the new wire");
        if add.clicked() {
            done = Some(ends);
        }
    });
    let Some(what) = done else {
        doc.sel_harness = Some(sel);
        return;
    };
    let wires = sel.wires.clone();
    if what.is_some() {
        sel.new_wire = [None, None];
    }
    doc.sel_harness = Some(sel);
    let done = match what {
        Some((from, to)) => doc.add_wire(id, from, to).map(|_| ()),
        None => doc.remove_wires(id, &wires),
    };
    if let Some(sel) = &mut doc.sel_harness {
        sel.refused = done.err();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;
    use tr_model::our_id::{mint, IdKind};

    #[test]
    fn values_of_a_wire_are_read_from_text() {
        let ids = &mut OsIds;
        let c = mint(IdKind::HarnessConnector, ids);
        let mut w = Wire::new(ids, End::at(c, "1"), End::at(c, "2"));
        Col::Area.set(&mut w, "0,35").unwrap();
        Col::Diameter.set(&mut w, "1.4").unwrap();
        Col::Length.set(&mut w, "12cm").unwrap_err();
        Col::Length.set(&mut w, "120").unwrap();
        assert_eq!((w.area, w.diameter), (350_000, 140_000_000));
        assert_eq!(w.length, 12_000_000_000);
        let shown = [Col::Area, Col::Diameter, Col::Length].map(|c| c.text(&w));
        assert_eq!(shown, ["0.35", "1.4", "120"]);
        assert!(Col::Diameter.set(&mut w, "-1").is_err());
        Col::Area.set(&mut w, "").unwrap();
        assert_eq!((w.area, Col::Area.text(&w)), (0, String::new()));
    }

    /// Q-530 (5): a harness without wires is told so, also with the 3D view shown.
    #[test]
    fn take_lengths_of_a_harness_without_wires_says_it_has_no_wires() {
        assert_eq!(why_no_lengths(true, 0), Some(NO_WIRES));
        assert_eq!(why_no_lengths(false, 0), Some(NO_WIRES));
        assert_eq!(why_no_lengths(false, 2), Some(SHOW_3D));
        assert_eq!(why_no_lengths(true, 2), None);
        assert!(!NO_WIRES.contains("3D view"));
    }

    #[test]
    fn clicks_select_wires_like_rows_of_a_list() {
        let v: Vec<OurId> = (0..5).map(|_| mint(IdKind::Wire, &mut OsIds)).collect();
        let one = pick(&v, &[], v[3], Modifiers::NONE);
        assert_eq!(one, [v[3]]);
        let range = pick(&v, &one, v[1], Modifiers::SHIFT);
        assert_eq!(range, [v[1], v[2], v[3]]);
        assert_eq!(pick(&v, &range, v[4], Modifiers::SHIFT), [v[4], v[3]]);
        assert_eq!(pick(&v, &one, v[0], Modifiers::CTRL), [v[3], v[0]]);
        assert_eq!(pick(&v, &one, v[3], Modifiers::CTRL), []);
    }
}
