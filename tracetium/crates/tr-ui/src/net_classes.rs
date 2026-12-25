//! Design › Classes… (QUEUE Q-384): the net classes of a board – new, renamed, deleted, their members – and Design ›
//! Create NetClass from Selected Nets, the same window with a new class of these nets. The window works on a copy; OK
//! or Apply makes ONE undo step "Edit Net Classes".
//!
//! A class that a design rule names is neither renamed nor deleted, the window names the rule. All Nets and the other
//! classes the reference tool keeps itself are shown read only, and so is every class of a KiCad board.
use crate::propfield::{text_reason, TextLimits};
use crate::TracetiumApp;
use std::collections::BTreeSet;
use tr_model::{Board, NetClassId, NetId};

/// Title of the window and of its entry in the question about unapplied changes.
pub const TITLE: &str = "Net Classes";
/// Menu text of the second command.
pub const FROM_SELECTED: &str = "Create NetClass from Selected Nets";
/// The class of every net, which each board has.
pub const ALL_NETS: &str = "All Nets";
const LABEL: &str = "Edit Net Classes";
const KICAD: &str =
    "The net classes of a KiCad project are shown only, they cannot be changed here yet.";
/// Height of a list of nets.
const LIST: f32 = 260.0;

/// One class as the window holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The class of the board; `None` = a new one.
    pub id: Option<NetClassId>,
    pub name: String,
    pub nets: Vec<NetId>,
    /// Members the board has no net for ([`tr_model::NetClass::absent`]).
    pub absent: Vec<String>,
    pub auto: bool,
}

/// One member in a list.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Member {
    Net(NetId),
    Absent(String),
}

/// What OK did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub new: usize,
    pub renamed: usize,
    pub deleted: usize,
    pub members: usize,
}

impl std::fmt::Display for Counts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts = [
            (self.new, "new"),
            (self.renamed, "renamed"),
            (self.deleted, "deleted"),
            (self.members, "with other members"),
        ];
        let parts = parts.iter().filter(|(n, _)| *n > 0);
        let text: Vec<String> = parts.map(|(n, what)| format!("{n} {what}")).collect();
        f.write_str(&text.join(", "))
    }
}

/// The open window.
#[derive(Clone, Debug)]
pub struct NetClasses {
    pub doc: String,
    rev: u64,
    base: Vec<Row>,
    pub rows: Vec<Row>,
    /// The class shown; `None` = All Nets.
    pub pick: Option<usize>,
    read_only: bool,
    /// The name as typed and why it is not taken.
    name: String,
    name_error: Option<String>,
    focus_name: bool,
    filter_in: String,
    filter_out: String,
    marked_in: BTreeSet<Member>,
    marked_out: BTreeSet<Member>,
    status: String,
}

/// The classes of `board` in file order.
fn rows_of(board: &Board) -> Vec<Row> {
    let row = |c: &tr_model::NetClass| Row {
        id: Some(c.id),
        name: c.name.clone(),
        nets: c.nets.clone(),
        absent: c.absent.clone(),
        auto: c.auto,
    };
    board.net_classes().iter().map(row).collect()
}

impl NetClasses {
    pub fn new(doc: &str, board: &Board, rev: u64, read_only: bool) -> NetClasses {
        let base = rows_of(board);
        let mut w = NetClasses {
            doc: doc.to_string(),
            rev,
            rows: base.clone(),
            base,
            pick: None,
            read_only,
            name: String::new(),
            name_error: None,
            focus_name: false,
            filter_in: String::new(),
            filter_out: String::new(),
            marked_in: BTreeSet::new(),
            marked_out: BTreeSet::new(),
            status: String::new(),
        };
        w.show(w.rows.iter().position(|r| !r.auto));
        w
    }

    /// Changes wait for OK.
    pub fn pending(&self) -> bool {
        self.rows != self.base || self.name_error.is_some()
    }

    /// Show the class `pick`. A name that was not taken is given up.
    pub fn show(&mut self, pick: Option<usize>) {
        self.pick = pick.filter(|i| *i < self.rows.len());
        self.name = self.row().map_or(ALL_NETS, |r| &r.name).to_string();
        self.name_error = None;
        self.marked_in.clear();
        self.marked_out.clear();
    }

    fn row(&self) -> Option<&Row> {
        self.pick.and_then(|i| self.rows.get(i))
    }

    fn base_of(&self, r: &Row) -> Option<&Row> {
        self.base.iter().find(|b| b.id == r.id && r.id.is_some())
    }

    /// The members of the class shown can be changed.
    fn editable(&self) -> bool {
        !self.read_only && self.row().is_some_and(|r| !r.auto)
    }

    /// Rules that name the class shown, by its name on the board: it can be neither renamed nor deleted.
    pub fn rules<'b>(&self, board: &'b Board) -> Vec<&'b str> {
        let base = self.row().and_then(|r| self.base_of(r));
        base.map_or_else(Vec::new, |b| board.rules_of_net_class(&b.name))
    }

    /// Why a class cannot be named `name`; `Ok` = the name as it is stored.
    fn check_name(&self, name: &str) -> Result<String, String> {
        let limits = TextLimits {
            latin1: true,
            ..TextLimits::NAME
        };
        let name = text_reason(name.trim(), limits)?;
        if name.starts_with('<') || name.to_lowercase().starts_with("all ") {
            return Err(
                "names with \"All …\" or \"<\" belong to classes the board keeps itself".into(),
            );
        }
        let same = |(i, r): (usize, &Row)| {
            Some(i) != self.pick && r.name.to_lowercase() == name.to_lowercase()
        };
        if self.rows.iter().enumerate().any(same) {
            return Err(format!("the board has a net class {name} already"));
        }
        Ok(name)
    }

    /// Name the class shown; an unusable name is kept as typed with the reason and the class keeps its last one.
    pub fn rename(&mut self, name: &str) {
        self.name = name.to_string();
        let old = self.row().map(|r| r.name.clone());
        // the name it has on the board is always taken back, even one this window would not give
        let taken = match self.row().and_then(|r| self.base_of(r)) {
            Some(b) if b.name == name => Ok(name.to_string()),
            _ => self.check_name(name),
        };
        match (taken, self.pick) {
            (Ok(n), Some(i)) => {
                self.name_error = None;
                self.rows[i].name = n;
            }
            (Err(_), _) if old.as_deref() == Some(name) => self.name_error = None,
            (Err(why), _) => self.name_error = Some(why),
            (Ok(_), None) => {}
        }
    }

    /// A new class with these nets, shown with its name selected.
    pub fn add_class(&mut self, nets: Vec<NetId>) {
        let taken = |n: &str| self.rows.iter().any(|r| r.name.eq_ignore_ascii_case(n));
        let name = (1..)
            .map(|i| match i {
                1 => "New Class".to_string(),
                i => format!("New Class {i}"),
            })
            .find(|n| !taken(n))
            .unwrap_or_default();
        self.rows.push(Row {
            id: None,
            name,
            nets,
            absent: Vec::new(),
            auto: false,
        });
        self.show(Some(self.rows.len() - 1));
        self.focus_name = true;
    }

    /// Delete the class shown; false when a rule names it or it is not one of the user.
    pub fn delete(&mut self, board: &Board) -> bool {
        let Some(i) = self.pick.filter(|_| self.editable()) else {
            return false;
        };
        if !self.rules(board).is_empty() {
            return false;
        }
        self.rows.remove(i);
        let user = |i: usize| self.rows.get(i).is_some_and(|r| !r.auto);
        let next = (i..self.rows.len()).chain((0..i).rev()).find(|i| user(*i));
        self.show(next);
        true
    }

    /// Add nets to the class shown, each once; returns how many are new in it.
    pub fn add_nets(&mut self, nets: &[NetId]) -> usize {
        let Some(i) = self.pick.filter(|_| self.editable()) else {
            return 0;
        };
        let mut n = 0;
        for net in nets {
            if !self.rows[i].nets.contains(net) {
                self.rows[i].nets.push(*net);
                n += 1;
            }
        }
        n
    }

    fn remove_members(&mut self, gone: &BTreeSet<Member>) {
        if let Some(i) = self.pick.filter(|_| self.editable()) {
            let r = &mut self.rows[i];
            r.nets.retain(|n| !gone.contains(&Member::Net(*n)));
            r.absent
                .retain(|a| !gone.contains(&Member::Absent(a.clone())));
        }
    }

    /// The members of the class shown and the nets outside of it, by name.
    fn lists(&self, board: &Board) -> [Vec<(Member, String)>; 2] {
        let row = self.row();
        let inside: BTreeSet<NetId> = row.map_or_else(
            || board.nets().iter().map(|n| n.id).collect(),
            |r| r.nets.iter().copied().collect(),
        );
        let nets = board
            .nets()
            .iter()
            .map(|n| (Member::Net(n.id), n.name.clone()));
        let (mut members, mut others): (Vec<_>, Vec<_>) =
            nets.partition(|(m, _)| matches!(m, Member::Net(n) if inside.contains(n)));
        let absent = row.map_or(&[][..], |r| &r.absent);
        members.extend(
            absent
                .iter()
                .map(|a| (Member::Absent(a.clone()), format!("{a} (not on the board)"))),
        );
        for list in [&mut members, &mut others] {
            list.sort_by(|a, b| tr_conn::natural(&a.1, &b.1));
        }
        [members, others]
    }

    /// Write the waiting changes as one undo step. `Err` = nothing was written, with the reason.
    pub fn apply(&self, ed: &mut tr_edit::BoardEditor) -> Result<Counts, String> {
        if let Some(why) = &self.name_error {
            return Err(format!("The name {:?} is not taken: {why}", self.name));
        }
        // the board changed behind the window (undo, Update PCB Document): the copy is of classes that are gone
        if rows_of(&ed.board) != self.base {
            return Err("The net classes of the board changed while this window was open. Cancel and open it again.".into());
        }
        let on_board = |n: &NetId| ed.board.net(*n).is_some();
        let mut counts = Counts::default();
        let mut rows = self.rows.clone();
        rows.iter_mut().for_each(|r| r.nets.retain(on_board));
        let gone: Vec<&Row> = self
            .base
            .iter()
            .filter(|b| !rows.iter().any(|r| r.id == b.id))
            .collect();
        counts.deleted = gone.len();
        for r in &rows {
            match self.base_of(r) {
                None => counts.new += 1,
                Some(b) => {
                    counts.renamed += usize::from(b.name != r.name);
                    counts.members += usize::from(b.nets != r.nets || b.absent != r.absent);
                }
            }
        }
        // a rule made meanwhile can name a class that is about to go
        let renamed = |b: &&Row| rows.iter().any(|r| r.id == b.id && r.name != b.name);
        for b in gone.iter().copied().chain(self.base.iter().filter(renamed)) {
            if let Some(rule) = ed.board.rules_of_net_class(&b.name).first() {
                return Err(format!(
                    "The rule {rule} names the net class {}: it can be neither renamed nor deleted.",
                    b.name
                ));
            }
        }
        if counts == Counts::default() {
            return Ok(counts);
        }
        let gone: Vec<NetClassId> = gone.iter().filter_map(|b| b.id).collect();
        ed.edit_with(LABEL, |b| {
            for id in gone {
                b.remove(id);
            }
            for r in rows {
                let Some(id) = r.id else {
                    b.add_net_class(&r.name, r.nets);
                    continue;
                };
                if self.base_of(&r) == Some(&r) {
                    continue;
                }
                if let Some(c) = b.net_class_mut(id) {
                    (c.name, c.nets, c.absent) = (r.name, r.nets, r.absent);
                }
            }
        });
        Ok(counts)
    }
}

/// The nets of the board objects in `selection`, by name; a component gives the nets of its pads.
fn nets_of(board: &Board, selection: &[tr_model::ObjectId]) -> Vec<NetId> {
    let mut nets = crate::route::autotune::selected_nets(board, selection);
    let areas = selection
        .iter()
        .filter_map(|id| crate::cross_probe::net_of(board, *id));
    for n in areas {
        if !nets.contains(&n) {
            nets.push(n);
        }
    }
    nets
}

/// A list of nets with its filter; a click marks a row or takes the mark off. True = a double click.
fn net_list(
    ui: &mut egui::Ui,
    title: &str,
    list: &[(Member, String)],
    filter: &mut String,
    marked: &mut BTreeSet<Member>,
    enabled: bool,
) -> bool {
    let mut twice = false;
    ui.vertical(|ui| {
        ui.set_width(210.0);
        ui.strong(format!("{title} ({})", list.len()));
        let hint = format!("Filter {}", title.to_lowercase());
        let field = egui::TextEdit::singleline(filter).hint_text(hint);
        ui.add(field.desired_width(200.0));
        let part = filter.trim().to_lowercase();
        let shown: Vec<_> = list
            .iter()
            .filter(|(_, n)| n.to_lowercase().contains(&part))
            .collect();
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .id_salt(title)
            .max_height(LIST)
            .min_scrolled_height(LIST)
            .auto_shrink([false, false])
            .show_rows(ui, height, shown.len(), |ui, rows| {
                for (m, name) in &shown[rows] {
                    let label = egui::Button::selectable(marked.contains(m), name.as_str());
                    let r = ui.add_enabled(enabled, label.min_size(egui::vec2(180.0, height)));
                    if r.double_clicked() {
                        marked.insert(m.clone());
                        twice = true;
                    } else if r.clicked() && !marked.remove(m) {
                        marked.insert(m.clone());
                    }
                }
            });
    });
    twice
}

/// What the buttons of the window ask for.
#[derive(Default)]
struct Asked {
    ok: bool,
    apply: bool,
    cancel: bool,
}

impl NetClasses {
    /// The classes: All Nets first, then those of the board.
    fn class_list(&mut self, ui: &mut egui::Ui, board: &Board) {
        ui.vertical(|ui| {
            ui.set_width(200.0);
            ui.strong("Classes");
            let mut pick = None;
            egui::ScrollArea::vertical()
                .id_salt("net_classes")
                .max_height(LIST)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if ui.selectable_label(self.pick.is_none(), ALL_NETS).clicked() {
                        pick = Some(None);
                    }
                    for (i, r) in self.rows.iter().enumerate() {
                        if r.auto && r.name.eq_ignore_ascii_case(ALL_NETS) {
                            continue;
                        }
                        let on = self.pick == Some(i);
                        if ui.selectable_label(on, r.name.as_str()).clicked() && !on {
                            pick = Some(Some(i));
                        }
                    }
                });
            if let Some(p) = pick {
                self.show(p);
            }
            let new = ui.add_enabled(!self.read_only, egui::Button::new("New Class"));
            if new.on_disabled_hover_text(KICAD).clicked() {
                self.add_class(Vec::new());
            }
            let rules = self.rules(board);
            let why = match rules.first() {
                _ if self.read_only => KICAD.to_string(),
                Some(rule) => format!("The rule {rule} names this class."),
                None => "The board keeps this class itself.".to_string(),
            };
            let can = self.editable() && rules.is_empty();
            let delete = ui.add_enabled(can, egui::Button::new("Delete Class"));
            if delete.on_disabled_hover_text(why).clicked() {
                self.delete(board);
            }
        });
    }

    /// Name and members of the class shown; true while a text field takes the Enter key.
    fn class_form(&mut self, ui: &mut egui::Ui, board: &Board, selected: &[NetId]) {
        let rules = self.rules(board);
        ui.horizontal(|ui| {
            let label = ui.label("Class Name").id;
            let mut text = self.name.clone();
            let field = egui::TextEdit::singleline(&mut text).desired_width(260.0);
            let r = ui
                .add_enabled(self.editable() && rules.is_empty(), field)
                .labelled_by(label);
            if std::mem::take(&mut self.focus_name) {
                r.request_focus();
                let mut state = egui::TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
                let all = egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(text.chars().count()),
                );
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), r.id);
            }
            if r.changed() {
                self.rename(&text);
            }
        });
        if let Some(why) = &self.name_error {
            ui.colored_label(ui.visuals().error_fg_color, format!("Not taken: {why}"));
        }
        if !rules.is_empty() {
            let names = rules.join(", ");
            ui.label(format!(
                "Named by {names}: the class can be neither renamed nor deleted."
            ));
        }
        let can = self.editable();
        let [members, others] = self.lists(board);
        ui.horizontal_top(|ui| {
            let mut take = net_list(
                ui,
                "Members",
                &members,
                &mut self.filter_in,
                &mut self.marked_in,
                can,
            );
            let mut give = false;
            ui.vertical(|ui| {
                ui.set_width(170.0);
                ui.add_space(50.0);
                let some = |m: &BTreeSet<Member>| can && !m.is_empty();
                let add = egui::Button::new("Add to Class");
                give = ui.add_enabled(some(&self.marked_out), add).clicked();
                let remove = egui::Button::new("Remove from Class");
                take |= ui.add_enabled(some(&self.marked_in), remove).clicked();
                ui.add_space(12.0);
                let button = egui::Button::new("Add Nets of Selection");
                let r = ui
                    .add_enabled(can && !selected.is_empty(), button)
                    .on_hover_text("The nets of the objects selected on the board join the class")
                    .on_disabled_hover_text(if can {
                        "Select tracks, pads, vias or components with a net on the board first."
                    } else {
                        "This class cannot be changed here."
                    });
                if r.clicked() {
                    let n = self.add_nets(selected);
                    self.status = match n {
                        0 => "The nets of the selection are members already.".into(),
                        1 => "1 net added.".into(),
                        n => format!("{n} nets added."),
                    };
                }
            });
            give |= net_list(
                ui,
                "Other nets",
                &others,
                &mut self.filter_out,
                &mut self.marked_out,
                can,
            );
            if give {
                let nets: Vec<NetId> = std::mem::take(&mut self.marked_out)
                    .into_iter()
                    .filter_map(|m| match m {
                        Member::Net(n) => Some(n),
                        Member::Absent(_) => None,
                    })
                    .collect();
                self.add_nets(&nets);
            }
            if take {
                let gone = std::mem::take(&mut self.marked_in);
                self.remove_members(&gone);
            }
        });
    }

    fn window_ui(&mut self, ui: &mut egui::Ui, board: &Board, selected: &[NetId]) -> Asked {
        let mut asked = Asked::default();
        // Enter in a text field confirms the field, the next one is OK
        let typing = crate::focused_text_field(ui.ctx()).is_some();
        if self.read_only {
            ui.label(KICAD);
        }
        ui.horizontal_top(|ui| {
            self.class_list(ui, board);
            // no separator here: it takes the free height and the window would grow over the screen
            ui.add_space(12.0);
            ui.vertical(|ui| self.class_form(ui, board, selected));
        });
        ui.separator();
        let wait = self.pending();
        if !self.status.is_empty() {
            ui.label(&self.status);
        }
        if wait {
            ui.label("Changes wait – OK or Apply makes them one undo step.");
        }
        let valid = self.name_error.is_none();
        ui.horizontal(|ui| {
            asked.ok = ui.add_enabled(valid, egui::Button::new("OK")).clicked();
            asked.apply = ui
                .add_enabled(valid && wait, egui::Button::new("Apply"))
                .clicked();
            asked.cancel = ui.button("Cancel").clicked();
        });
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        asked.ok |= enter && !typing && valid && wait;
        asked
    }
}

impl TracetiumApp {
    /// The board `doc` with its edit revision and the nets of what is selected on it.
    fn net_class_board(&self, doc: &str) -> Option<(&Board, u64, Vec<NetId>)> {
        let p = self.project.as_ref()?;
        let lb = p.boards.get(doc)?.as_ref().ok()?;
        let selection = p.board_selection.get(doc).map_or(&[][..], |s| s);
        Some((lb.board(), lb.ed.revision, nets_of(lb.board(), selection)))
    }

    /// Design › Classes… on the board `doc`. A window that is open on it stays as it is.
    pub fn open_net_classes(&mut self, doc: &str) -> bool {
        if self.net_classes.as_ref().is_some_and(|w| w.doc == doc) {
            return true;
        }
        let kicad = self.project.as_ref().is_some_and(|p| p.is_kicad());
        let w = self
            .net_class_board(doc)
            .map(|(b, rev, _)| NetClasses::new(doc, b, rev, kicad));
        if let Some(w) = w {
            self.net_classes = Some(w);
            return true;
        }
        false
    }

    /// Why Create NetClass from Selected Nets is not offered; `None` = it is.
    pub fn net_class_from_selected_refused(&self, doc: Option<&str>) -> Option<&'static str> {
        let Some((_, _, nets)) = doc.and_then(|d| self.net_class_board(d)) else {
            return Some("Open a board first.");
        };
        if self.project.as_ref().is_some_and(|p| p.is_kicad()) {
            return Some(KICAD);
        }
        nets.is_empty()
            .then_some("Select tracks, pads, vias or components with a net first.")
    }

    /// Design › Create NetClass from Selected Nets: the window with a new class of these nets, its name to be typed.
    pub fn net_class_from_selected(&mut self, doc: &str) {
        if self.net_class_from_selected_refused(Some(doc)).is_some() || !self.open_net_classes(doc)
        {
            return;
        }
        let nets = self.net_class_board(doc).map(|(_, _, nets)| nets);
        if let (Some(w), Some(nets)) = (self.net_classes.as_mut(), nets) {
            w.add_class(nets);
        }
    }

    /// The two items of the Design menu.
    pub(crate) fn net_class_menu(&mut self, ui: &mut egui::Ui) {
        let board = self.active_board.clone();
        let classes = ui
            .add_enabled(board.is_some(), egui::Button::new("Classes…"))
            .on_hover_text("The net classes of the board and their members")
            .on_disabled_hover_text("Open a board first.");
        let refused = self.net_class_from_selected_refused(board.as_deref());
        let create = ui
            .add_enabled(refused.is_none(), egui::Button::new(FROM_SELECTED))
            .on_hover_text("A new net class with the nets of the objects selected on the board")
            .on_disabled_hover_text(refused.unwrap_or_default());
        let Some(b) = board else {
            return;
        };
        if classes.clicked() {
            self.open_net_classes(&b);
            ui.close();
        }
        if create.clicked() {
            self.net_class_from_selected(&b);
            ui.close();
        }
    }

    /// OK / Apply; false = nothing was written because of what the window says now.
    pub fn net_classes_apply(&mut self) -> bool {
        let Some(mut w) = self.net_classes.take() else {
            return false;
        };
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(&w.doc)) else {
            return false;
        };
        let done = match w.apply(&mut lb.ed) {
            Ok(counts) => {
                if counts != Counts::default() {
                    lb.refresh();
                    let line = format!("{TITLE} {}: {counts} (one undo step)", w.doc);
                    self.messages.push(line);
                }
                let name = w.row().map(|r| r.name.clone());
                w = NetClasses {
                    filter_in: w.filter_in,
                    filter_out: w.filter_out,
                    ..NetClasses::new(&w.doc, lb.board(), lb.ed.revision, w.read_only)
                };
                if let Some(i) = w.rows.iter().position(|r| Some(&r.name) == name.as_ref()) {
                    w.show(Some(i));
                }
                true
            }
            Err(why) => {
                w.status = why;
                false
            }
        };
        self.net_classes = Some(w);
        done
    }

    /// The Net Classes window (not modal).
    pub(crate) fn net_classes_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.net_classes.take() else {
            return;
        };
        let Some((board, rev, selected)) = self.net_class_board(&w.doc) else {
            return;
        };
        if rev != w.rev && !w.pending() {
            // the board behind the window changed: read again, the class shown stays
            let shown = w.row().and_then(|r| r.id);
            let all = w.pick.is_none();
            let status = std::mem::take(&mut w.status);
            w = NetClasses {
                filter_in: w.filter_in,
                filter_out: w.filter_out,
                status,
                ..NetClasses::new(&w.doc, board, rev, w.read_only)
            };
            let same = w.rows.iter().position(|r| r.id == shown && shown.is_some());
            if all || same.is_some() {
                w.show(same);
            }
        }
        let mut open = true;
        let title = format!("{TITLE} – {}", crate::tab_name(&w.doc));
        let shown = crate::dialog_window(ui.ctx(), title)
            .id(egui::Id::new("net_classes"))
            .open(&mut open)
            .collapsible(false)
            .default_width(860.0)
            .show(ui.ctx(), |ui| w.window_ui(ui, board, &selected));
        crate::esc_closes(ui.ctx(), &shown, &mut open);
        let asked = shown.and_then(|r| r.inner).unwrap_or_default();
        if !open || asked.cancel {
            return;
        }
        self.net_classes = Some(w);
        if (asked.ok || asked.apply) && self.net_classes_apply() && asked.ok {
            self.net_classes = None;
        }
    }
}
