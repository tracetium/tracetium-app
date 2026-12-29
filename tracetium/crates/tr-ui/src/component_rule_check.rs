//! Reports › Component Rule Check (QUEUE Q-508): the checks of [`tr_check::library`] over the library in front.
//!
//! What is open in an editor is checked as it is there, unsaved edits included. A click on a finding opens the
//! component and selects the objects. Nothing is changed. The set of checks, the two limits and the CSV file are OUR
//! choices, UNVERIFIED against the reference tool.
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use tr_check::library::{self, LibCheck, LibFinding, Limits, Place};
use tr_model::sch::{DocKind, SchKind, Sheet};
use tr_model::units::{mil, mm, to_mil, to_mm};
use tr_model::{Board, Rect};

use crate::messages::Target;
use crate::project::OpenProject;

/// The entry of the Reports menu.
pub const MENU: &str = "Component Rule Check…";
const TITLE: &str = "Component Rule Check";

/// One finding: the component (symbol or footprint) and which side of an integrated library it is from.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub component: String,
    /// The component is a symbol, not a footprint.
    pub symbol: bool,
    /// For a symbol compared with its footprint: (library document, name) of that footprint. A finding placed in a
    /// footprint is shown there.
    pub footprint: Option<(String, String)>,
    pub finding: LibFinding,
}

/// The result of one run.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    /// The library document.
    pub library: String,
    pub symbols: usize,
    pub footprints: usize,
    /// Findings of all checks, the switched off ones too.
    pub rows: Vec<Row>,
    /// What could not be checked.
    pub notes: Vec<String>,
}

/// The window. The switches and limits stay for the session, the result only as long as its project.
#[derive(Debug, Clone, Default)]
pub struct ComponentRuleCheck {
    pub result: Option<Outcome>,
    pub off: BTreeSet<LibCheck>,
    pub limits: Limits,
    /// The row clicked last.
    selected: Option<usize>,
    /// Where the CSV file went, or why not.
    exported: Option<Result<PathBuf, String>>,
}

impl ComponentRuleCheck {
    /// The findings of the checks that are on, with their index in the result.
    fn shown(&self) -> Vec<(usize, &Row)> {
        let rows = self.result.iter().flat_map(|r| r.rows.iter().enumerate());
        rows.filter(|(_, r)| !self.off.contains(&r.finding.check))
            .collect()
    }

    pub(crate) fn project_changed(&mut self) {
        self.result = None;
        self.selected = None;
        self.exported = None;
    }
}

fn has_extension(doc: &str, extensions: &[&str]) -> bool {
    let end = doc.rsplit_once('.').map_or("", |(_, e)| e);
    extensions.iter().any(|e| end.eq_ignore_ascii_case(e))
}

/// "1 symbol", "2 symbols".
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl OpenProject {
    /// Checks every symbol and footprint of the library document `library`.
    pub fn component_rule_check(
        &mut self,
        library: &str,
        limits: &Limits,
    ) -> Result<Outcome, String> {
        let mut out = Outcome {
            library: library.to_string(),
            ..Outcome::default()
        };
        if has_extension(library, &["SchLib", "IntLib"]) {
            self.check_symbols(library, limits, &mut out)?;
        }
        if has_extension(library, &["PcbLib", "IntLib"]) {
            let names: Vec<(String, usize)> = (self.load_fplib(library).as_ref())
                .map_err(|e| e.clone())?
                .iter()
                .map(|f| (f.name.clone(), f.skipped.values().sum()))
                .collect();
            out.footprints = names.len();
            for (i, (name, unread)) in names.into_iter().enumerate() {
                out.unread(&name, unread);
                let Some(board) = self.library_footprint(library, i) else {
                    continue;
                };
                let found = library::check_footprint(board, limits);
                out.add(&name, false, None, found);
            }
        }
        Ok(out)
    }

    fn check_symbols(
        &mut self,
        library: &str,
        limits: &Limits,
        out: &mut Outcome,
    ) -> Result<(), String> {
        let components = self.load_lib(library).as_ref().map_err(|e| e.clone())?;
        let mut symbols: Vec<(String, usize, Sheet)> = (components.iter())
            .map(|c| {
                let sheet = crate::project::lib_component_sheet(c);
                (c.name.clone(), c.undecoded, sheet)
            })
            .collect();
        out.symbols = symbols.len();
        let mut absent: BTreeSet<String> = BTreeSet::new();
        for (name, unread, sheet) in &mut symbols {
            if let Some(Ok(open)) = self.sheets.get(&format!("{library}|{name}")) {
                *sheet = open.sheet.clone();
            }
            out.unread(name, *unread);
            let part = |o: &&tr_model::sch::SchObject| !o.deleted && o.kind == SchKind::Component;
            let Some(component) = sheet.objects.iter().find(part) else {
                out.notes.push(format!("{name}: no component record"));
                continue;
            };
            let description = component.props.get("ComponentDescription").unwrap_or("");
            let (footprint, from) = tr_conn::protel::footprint_model(sheet, component);
            let found = library::check_symbol(sheet, description, &footprint, limits);
            out.add(name, true, None, found);
            if footprint.trim().is_empty() {
                continue;
            }
            let (map, miscounted): (BTreeMap<_, _>, _) =
                tr_conn::protel::pin_map_checked(sheet, component);
            if !miscounted.is_empty() {
                out.notes.push(format!(
                    "{name}: the pin map of pin {} does not hold as many pads as it counts",
                    library::short_list(&miscounted)
                ));
            }
            match self.find_footprint(library, &footprint, &from, &mut out.notes) {
                Some((doc, i)) => {
                    let lib = self.load_fplib(&doc).as_ref().ok();
                    let stored = lib.and_then(|l| Some(l.get(i)?.name.clone()));
                    if let Some(board) = self.library_footprint(&doc, i) {
                        let found = library::check_pair(sheet, &map, &footprint, board);
                        out.add(name, true, stored.map(|n| (doc, n)), found);
                    }
                }
                None => {
                    absent.insert(footprint);
                }
            }
        }
        if !absent.is_empty() {
            let absent: Vec<String> = absent.into_iter().collect();
            out.notes.push(format!(
                "pins not compared with pads, the project has no library with {}",
                library::short_list(&absent)
            ));
        }
        Ok(())
    }

    /// The footprint `i` of a library, as it is in its editor when it is open.
    fn library_footprint(&mut self, library: &str, i: usize) -> Option<&Board> {
        let name = self.load_fplib(library).as_ref().ok()?.get(i)?.name.clone();
        if let Some(Ok(open)) = self.boards.get(&format!("{library}|{name}")) {
            return Some(&open.ed.board);
        }
        let Some(Ok(lib)) = self.fplibs.get(library) else {
            return None;
        };
        lib.get(i).map(|f| &f.board)
    }

    /// Where the footprint `name` is: in the library itself (an integrated one), in the library file the model names,
    /// else in the first library of the project that has it.
    fn find_footprint(
        &mut self,
        library: &str,
        name: &str,
        from: &str,
        notes: &mut Vec<String>,
    ) -> Option<(String, usize)> {
        let file = |d: &str| crate::tab_name(d).to_lowercase();
        let mut docs: Vec<String> = (self.project.documents.iter())
            .filter(|d| d.kind == DocKind::Library)
            .map(|d| d.path.clone())
            .filter(|d| has_extension(d, &["PcbLib", "IntLib"]))
            .collect();
        docs.sort_by_key(|d| (d != library, file(d) != file(from)));
        for doc in docs {
            match self.load_fplib(&doc) {
                Ok(l) => {
                    let same = |f: &tr_io_refeda::pcblib::LibFootprint| {
                        f.name.to_uppercase() == name.to_uppercase()
                    };
                    if let Some(i) = l.iter().position(same) {
                        return Some((doc, i));
                    }
                }
                Err(e) => {
                    let note = format!("{doc} is not read – {e}");
                    if !notes.contains(&note) {
                        notes.push(note);
                    }
                }
            }
        }
        None
    }
}

impl Outcome {
    fn add(
        &mut self,
        component: &str,
        symbol: bool,
        footprint: Option<(String, String)>,
        found: Vec<LibFinding>,
    ) {
        self.rows.extend(found.into_iter().map(|finding| Row {
            component: component.to_string(),
            symbol,
            footprint: footprint.clone(),
            finding,
        }));
    }

    fn unread(&mut self, component: &str, records: usize) {
        if records > 0 {
            self.notes.push(format!(
                "{component}: {} could not be read and is not checked",
                count(records, "record")
            ));
        }
    }

    /// "2 symbols and 3 footprints".
    fn size(&self) -> String {
        let symbols = count(self.symbols, "symbol");
        let footprints = count(self.footprints, "footprint");
        match (self.symbols, self.footprints) {
            (_, 0) if has_extension(&self.library, &["SchLib"]) => symbols,
            (0, _) if has_extension(&self.library, &["PcbLib"]) => footprints,
            _ => format!("{symbols} and {footprints}"),
        }
    }
}

impl crate::TracetiumApp {
    /// The library the command works on, or why it is not possible now.
    fn component_rule_library(&self) -> Result<String, &'static str> {
        const NO_LIBRARY: &str = "Open a schematic or footprint library first";
        let p = self.project.as_ref().ok_or(NO_LIBRARY)?;
        let doc = self.active_doc.as_deref().ok_or(NO_LIBRARY)?;
        let library = crate::recent::library_of(doc);
        if !has_extension(library, &["SchLib", "PcbLib", "IntLib"]) {
            return Err(NO_LIBRARY);
        }
        if p.is_new(library) {
            return Err("Save the library first");
        }
        Ok(library.to_string())
    }

    /// Reports › Component Rule Check…: the menu entry.
    pub(crate) fn component_rule_check_menu_item(&mut self, ui: &mut egui::Ui) {
        let why = self.component_rule_library().err();
        let r = ui
            .add_enabled(why.is_none(), egui::Button::new(MENU))
            .on_hover_text("Looks for mistakes in the components of the library; changes nothing")
            .on_disabled_hover_text(why.unwrap_or_default());
        if r.clicked() {
            self.component_rule_check_open();
            ui.close();
        }
    }

    /// Checks the library in front and shows the result.
    pub fn component_rule_check_open(&mut self) {
        match self.component_rule_library() {
            Ok(library) => self.component_rule_check_run(&library),
            Err(why) => self.messages.push(format!("{TITLE}: {why}")),
        }
    }

    /// Checks `library`; one line about the result goes to Messages.
    fn component_rule_check_run(&mut self, library: &str) {
        self.component_rule_check_again(library);
        let w = &self.component_rule_check;
        let Some(r) = &w.result else {
            return;
        };
        let found = w.shown().len();
        let mut line = format!(
            "{}{TITLE}: {} in {library}, {}",
            if found > 0 { "[Warning] " } else { "" },
            r.size(),
            count(found, "finding")
        );
        for n in &r.notes {
            line += "; ";
            line += n;
        }
        self.messages.push(line);
    }

    fn component_rule_check_again(&mut self, library: &str) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let w = &mut self.component_rule_check;
        w.selected = None;
        w.exported = None;
        match p.component_rule_check(library, &w.limits) {
            Ok(r) => w.result = Some(r),
            Err(e) => {
                w.result = None;
                self.messages
                    .push(format!("[Error] {TITLE}: {library} is not checked – {e}"));
            }
        }
    }

    /// The window, while there is a result.
    pub(crate) fn component_rule_check_window(&mut self, ui: &mut egui::Ui) {
        let Some(result) = self.component_rule_check.result.take() else {
            return;
        };
        let library = result.library.clone();
        self.component_rule_check.result = Some(result);
        let w = &mut self.component_rule_check;
        let (mut open, mut again, mut limits_changed, mut export) = (true, false, false, false);
        let mut go = None;
        let dlg = crate::dialog_window(ui.ctx(), TITLE)
            .open(&mut open)
            .collapsible(false)
            .default_size([820.0, 560.0])
            .show(ui.ctx(), |ui| {
                switches(ui, w, &library, &mut limits_changed);
                ui.separator();
                let shown = w.shown();
                let total = w.result.as_ref().map_or(0, |r| r.rows.len());
                let size = w.result.as_ref().map(Outcome::size).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{} in {}: {}",
                        size,
                        crate::tab_name(&library),
                        count(shown.len(), "finding")
                    ));
                    if total > shown.len() {
                        ui.weak(format!("{} more switched off", total - shown.len()));
                    }
                });
                for n in w.result.iter().flat_map(|r| &r.notes) {
                    ui.colored_label(ui.visuals().warn_fg_color, n);
                }
                go = table(ui, &shown, w.selected);
                ui.separator();
                ui.horizontal(|ui| {
                    again = ui
                        .button("Check Again")
                        .on_hover_text("After an edit of the library")
                        .clicked();
                    export = ui
                        .button("Export CSV")
                        .on_hover_text(
                            "The findings listed here, into the output folder of the project",
                        )
                        .clicked();
                    match &w.exported {
                        Some(Ok(p)) => {
                            ui.label(format!("Written to {}", p.display()));
                        }
                        Some(Err(e)) => {
                            ui.colored_label(ui.visuals().error_fg_color, e);
                        }
                        None => {}
                    }
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open {
            w.project_changed();
            return;
        }
        if let Some(i) = go {
            self.component_rule_check_show(i);
        }
        if again {
            self.component_rule_check_run(&library);
        } else if limits_changed {
            self.component_rule_check_again(&library);
        }
        if export {
            let written = self.component_rule_check_csv();
            self.component_rule_check.exported = Some(written);
        }
    }

    /// Opens the component of row `i` of the result and selects the objects of the finding.
    pub fn component_rule_check_show(&mut self, i: usize) {
        let w = &mut self.component_rule_check;
        let Some((library, row)) =
            (w.result.as_ref()).and_then(|r| Some((r.library.clone(), r.rows.get(i)?.clone())))
        else {
            return;
        };
        w.selected = Some(i);
        // a pad that has no pin is in the footprint the symbol names, not in the symbol
        let in_footprint = matches!(row.finding.place, Place::Footprint { .. });
        let (library, component, symbol) = match row.footprint.filter(|_| in_footprint) {
            Some((doc, name)) => (doc, name, false),
            None => (library, row.component, row.symbol),
        };
        // the parts of an integrated library have no editor: the library shows the component
        if has_extension(&library, &["IntLib"]) {
            if let Some(p) = self.project.as_mut() {
                let at = if symbol {
                    let lib = p.load_lib(&library).as_ref().ok();
                    lib.and_then(|l| l.iter().position(|c| c.name == component))
                } else {
                    let lib = p.load_fplib(&library).as_ref().ok();
                    lib.and_then(|l| l.iter().position(|f| f.name == component))
                };
                p.intlib_symbols.insert(library.clone(), symbol);
                p.lib_filter.remove(&library);
                p.lib_pick.insert(library.clone(), at.unwrap_or(0));
            }
            self.open_document(&library);
            return;
        }
        let doc = format!("{library}|{component}");
        let shown = match row.finding.place {
            Place::Component => {
                self.open_document(&doc);
                true
            }
            Place::Symbol(objects) => self.show_target(Target::Sheet {
                doc: doc.clone(),
                objects,
                bbox: Rect::EMPTY,
            }),
            Place::Footprint { objects, at } => self.show_target(Target::Board {
                doc: doc.clone(),
                at,
                bbox: Rect::new(at, at),
                layer: None,
                objects,
            }),
        };
        if !shown {
            self.messages.push(format!(
                "[Warning] {TITLE}: {doc} does not open – check the library again"
            ));
        }
    }

    /// Writes the findings of the checks that are on into
    /// `<project folder>/Project Outputs for <project>/Component Rule Check - <library>.csv`; a library in a folder
    /// of the project gets its file in the same folder there (see [`csv_place`]), so that two libraries of one file
    /// name keep a report each. Should two libraries of the project still lead to one file, nothing is written.
    pub fn component_rule_check_csv(&self) -> Result<PathBuf, String> {
        let p = self.project.as_ref().ok_or("no project is open")?;
        let w = &self.component_rule_check;
        let library = &w.result.as_ref().ok_or("nothing is checked")?.library;
        let rows: Vec<(String, LibFinding)> = (w.shown().into_iter())
            .map(|(_, r)| (r.component.clone(), r.finding.clone()))
            .collect();
        let project = p.file.file_stem().unwrap_or_default().to_string_lossy();
        let dir = p.dir.join(format!("Project Outputs for {project}"));
        let path = dir.join(csv_place(library));
        let same = |d: &str| {
            d.replace('\\', "/")
                .eq_ignore_ascii_case(&library.replace('\\', "/"))
        };
        let libraries = p.project.documents.iter();
        let mut others = libraries.filter(|d| d.kind == DocKind::Library && !same(&d.path));
        let lower = |p: PathBuf| p.to_string_lossy().to_lowercase();
        if let Some(other) = others.find(|d| lower(csv_place(&d.path)) == lower(csv_place(library)))
        {
            return Err(format!(
                "Not written – the report of {} has the same file, {}",
                other.path,
                path.display()
            ));
        }
        let dir = path.parent().unwrap_or(&dir);
        std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(&path, library::csv(&rows)))
            .map_err(|e| format!("Not written – {}: {e}", path.display()))?;
        Ok(path)
    }
}

/// Where the CSV file of a library document goes in the output folder: the folders of the document as they are in
/// the project, then the file name. `..` becomes `up` and a drive letter loses its colon, to stay inside.
fn csv_place(library: &str) -> PathBuf {
    let mut parts: Vec<&str> = library.split(['\\', '/']).collect();
    let file = parts.pop().unwrap_or_default();
    let mut place = PathBuf::new();
    for part in parts.into_iter().filter(|p| !p.is_empty() && *p != ".") {
        place.push(if part == ".." {
            "up".to_string()
        } else {
            part.replace(':', "")
        });
    }
    place.join(format!("{TITLE} - {file}.csv"))
}

/// The switches of the checks this library has, in columns, and the two limits beside their checks.
fn switches(
    ui: &mut egui::Ui,
    w: &mut ComponentRuleCheck,
    library: &str,
    limits_changed: &mut bool,
) {
    let symbols = has_extension(library, &["SchLib", "IntLib"]);
    let footprints = has_extension(library, &["PcbLib", "IntLib"]);
    let groups: [(&str, &[LibCheck], bool); 3] = [
        ("Symbols", &LibCheck::SYMBOL, symbols),
        ("Symbol against footprint", &LibCheck::PAIR, symbols),
        ("Footprints", &LibCheck::FOOTPRINT, footprints),
    ];
    ui.horizontal_top(|ui| {
        for (title, checks, _) in groups.into_iter().filter(|g| g.2) {
            ui.vertical(|ui| {
                ui.strong(title);
                for c in checks {
                    ui.horizontal(|ui| {
                        let mut on = !w.off.contains(c);
                        let r = ui.checkbox(&mut on, c.name()).on_hover_text(c.what());
                        if r.changed() {
                            w.exported = None;
                            if on {
                                w.off.remove(c);
                            } else {
                                w.off.insert(*c);
                            }
                        }
                        *limits_changed |= limit(ui, *c, &mut w.limits);
                    });
                }
            });
            ui.add_space(24.0);
        }
    });
}

/// The field of the limit of a check that has one. True when it was changed; while it is dragged nothing is checked.
fn limit(ui: &mut egui::Ui, check: LibCheck, limits: &mut Limits) -> bool {
    let (value, unit, range, step, hover) = match check {
        LibCheck::PinOffGrid => (
            to_mil(limits.pin_grid),
            " mil",
            1.0..=1000.0,
            1.0,
            "The grid the pin ends must be on",
        ),
        LibCheck::AnnularRing => (
            to_mm(limits.ring),
            " mm",
            0.0..=5.0,
            0.01,
            "The least copper around a plated hole",
        ),
        _ => return false,
    };
    // the value being dragged lives in the field until the button is released
    let id = ui.id().with(check);
    let mut v = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(value);
    let field = egui::DragValue::new(&mut v)
        .speed(step)
        .range(range)
        .max_decimals(3)
        .suffix(unit)
        .update_while_editing(false);
    let r = ui.add(field).on_hover_text(hover);
    if r.dragged() {
        ui.data_mut(|d| d.insert_temp(id, v));
        return false;
    }
    ui.data_mut(|d| d.remove::<f64>(id));
    let new = match check {
        LibCheck::PinOffGrid => Limits {
            pin_grid: mil(v),
            ..*limits
        },
        _ => Limits {
            ring: mm(v),
            ..*limits
        },
    };
    std::mem::replace(limits, new) != new
}

/// The findings in rows; returns the index of the clicked one.
fn table(ui: &mut egui::Ui, shown: &[(usize, &Row)], selected: Option<usize>) -> Option<usize> {
    const WIDTHS: [f32; 2] = [180.0, 190.0];
    let mut clicked = None;
    let height = ui.spacing().interact_size.y;
    ui.horizontal(|ui| {
        for (title, width) in ["Component", "Check"].into_iter().zip(WIDTHS) {
            cell(
                ui,
                [width, height],
                egui::Label::new(egui::RichText::new(title).strong()),
            );
        }
        ui.strong("Finding");
    });
    let space = (ui.available_height() - 48.0).max(120.0);
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .max_height(space)
        .show_rows(ui, height, shown.len(), |ui, range| {
            for (i, row) in shown.get(range).into_iter().flatten() {
                ui.horizontal(|ui| {
                    let check = row.finding.check.name();
                    for (text, width) in [row.component.as_str(), check].into_iter().zip(WIDTHS) {
                        cell(ui, [width, height], egui::Label::new(text).truncate());
                    }
                    let text = row.finding.text.as_str();
                    let r = ui
                        .add(egui::Button::selectable(selected == Some(*i), text).truncate())
                        .on_hover_text("Opens the component and selects the objects");
                    if r.clicked() {
                        clicked = Some(*i);
                    }
                    r.context_menu(|ui| {
                        if ui.button("Show in the Library").clicked() {
                            clicked = Some(*i);
                            ui.close();
                        }
                        if ui.button("Copy Finding").clicked() {
                            ui.ctx().copy_text(format!("{}: {text}", row.component));
                            ui.close();
                        }
                    });
                });
            }
        });
    if shown.is_empty() {
        ui.weak("Nothing found.");
    }
    clicked
}

/// A cell of fixed width with its text on the left.
fn cell(ui: &mut egui::Ui, size: [f32; 2], what: egui::Label) {
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(size.into(), layout, |ui| {
        ui.set_min_width(size[0]);
        ui.add(what);
    });
}
