//! Tools › Polygon Pours › Polygon Manager… (QUEUE Q-023, P-pcb-0761 / P-pcb-0763): every polygon pour of a board in
//! one grid – Name (editable; cleared + Enter = Auto Naming), Layer, Net, Area, Shelved, Modified, Locked, Ignore On-Line
//! DRC Violations – sortable by a click on a column head, Ctrl / Shift multi-selection; bulk Shelve / Restore, Lock /
//! Unlock, Ignore / Keep violations for the selected rows or all; the pour order of the layer of the first selected
//! row with Move Up / Move Down and Auto Generate (smallest area first). The changes wait in the window until OK or
//! Apply, which make them ONE undo step "Polygon Manager" (with the repour of the changed pours when Tools › PCB
//! Preferences › Repour Polygons After Modification is on). Repour Modified / Selected / Violating / Force Repour All
//! apply the waiting changes first and pour at once (their own undo step).
//! QUEUE Q-101 (P-pcb-0761 / P-pcb-0762 / P-pcb-0763): New Clearance Rule… / New Connect Style Rule… (the rules
//! editor opens with a new rule scoped to the selected pours, `InNamedPolygon('…')`), New Polygon Class… (Object Class
//! Name), New Polygon from › Selected Polygon (a copy of its outline and settings) / Board Outline (the board shape on
//! the selected pour's layer), drag and drop in the pour order list, Animate Pour Order (the pours of the layer appear
//! in their pour order in the preview), the grid's right-click menu (the same commands + Delete).

use tr_model::{Board, Layer, PolygonId};

/// One row of the grid: the pour's values as the window holds them (changed values wait for OK / Apply).
#[derive(Debug, Clone, PartialEq)]
pub struct ManagerRow {
    pub id: PolygonId,
    pub name: String,
    pub auto_name: bool,
    pub layer: Layer,
    pub net: String,
    /// Outline area in mm².
    pub area: f64,
    pub shelved: bool,
    pub modified: bool,
    pub locked: bool,
    pub ignore_violations: bool,
    /// Pour order on its layer (0 = poured first, wins the overlaps).
    pub priority: u32,
}

/// Grid column a click on its head sorts by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Order,
    Name,
    Layer,
    Net,
    Area,
}

/// A bulk command of the window's buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bulk {
    Shelve,
    Restore,
    Lock,
    Unlock,
    IgnoreViolations,
    KeepViolations,
}

impl Bulk {
    pub fn label(self, all: bool) -> String {
        let verb = match self {
            Bulk::Shelve => "Shelve",
            Bulk::Restore => "Restore",
            Bulk::Lock => "Lock",
            Bulk::Unlock => "Unlock",
            Bulk::IgnoreViolations => "Ignore Violations",
            Bulk::KeepViolations => "Keep Violations",
        };
        format!("{verb} {}", if all { "All" } else { "Selected" })
    }
    fn apply(self, r: &mut ManagerRow) {
        match self {
            Bulk::Shelve => r.shelved = true,
            Bulk::Restore => r.shelved = false,
            Bulk::Lock => r.locked = true,
            Bulk::Unlock => r.locked = false,
            Bulk::IgnoreViolations => r.ignore_violations = true,
            Bulk::KeepViolations => r.ignore_violations = false,
        }
    }
}

/// Repour commands of the window (they pour at once).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagerRepour {
    Modified,
    Selected,
    Violating,
    All,
}

/// State of the Polygon Pour Manager window.
#[derive(Debug, Clone)]
pub struct PourManager {
    pub doc: String,
    /// Board revision the rows were read at (an edit behind the window reads them again when nothing waits).
    pub rev: u64,
    pub rows: Vec<ManagerRow>,
    /// The rows as read from the board (what Apply compares with).
    pub base: Vec<ManagerRow>,
    pub selected: Vec<PolygonId>,
    /// Last row clicked without Shift (the start of a Shift range).
    pub anchor: Option<PolygonId>,
    pub sort: SortBy,
    pub ascending: bool,
    /// Name field being typed: (row, text).
    pub editing: Option<(PolygonId, String)>,
    /// Q-101: Object Class Name being typed for New Polygon Class (None = the field is not shown).
    pub class_name: Option<String>,
    /// Q-101: Animate Pour Order started at this time (seconds of the egui clock).
    pub anim: Option<f64>,
}

/// A command of the window that changes the board at once (Q-101) – handled by the app after the window.
#[derive(Debug, Clone, PartialEq)]
pub enum ManagerCmd {
    /// New Clearance Rule (false) / New Connect Style Rule (true) scoped to the selected pours.
    NewRule(bool),
    /// New Polygon Class with this name listing the selected pours.
    NewClass(String),
    /// New Polygon from › Selected Polygon (false) / Board Outline (true).
    NewFrom(bool),
    /// Delete the selected pours.
    Delete,
}

/// Seconds one pour takes to appear in Animate Pour Order.
pub const ANIM_STEP: f64 = 0.6;

/// The query that names the pours `names` (`InNamedPolygon('a') Or InNamedPolygon('b')`) – the scope of a rule made
/// by New Clearance Rule / New Connect Style Rule.
pub fn polygons_scope(names: &[String]) -> String {
    if names.is_empty() {
        return "All".into();
    }
    names
        .iter()
        .map(|n| format!("InNamedPolygon('{}')", n.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(" Or ")
}

/// Where a new pour from New Polygon from goes in the pour order of `layer` (Q-101, reference: "source same layer →
/// below it; another layer → above"): the priorities of every pour of `layer` with `new` inserted directly after
/// `source` when the source is on that layer, else first.
pub fn insert_order(
    board: &Board,
    layer: Layer,
    new: PolygonId,
    source: Option<PolygonId>,
) -> Vec<(PolygonId, u32)> {
    let mut order: Vec<PolygonId> = tr_geom::model::pour_order(board)
        .into_iter()
        .filter(|x| *x != new && board.polygon(*x).is_some_and(|p| p.layer == layer))
        .collect();
    let at = source
        .and_then(|s| order.iter().position(|x| *x == s))
        .map(|k| k + 1)
        .unwrap_or(0);
    order.insert(at.min(order.len()), new);
    order
        .into_iter()
        .enumerate()
        .map(|(k, id)| (id, k as u32))
        .collect()
}

/// The rows of `board` in pour order (layer, then priority).
pub fn manager_rows(
    board: &Board,
    modified: &std::collections::BTreeSet<PolygonId>,
) -> Vec<ManagerRow> {
    let order = tr_geom::model::pour_order(board);
    let mm2 = tr_model::units::to_mm(1) * tr_model::units::to_mm(1);
    let mut rows: Vec<ManagerRow> = board
        .polygons()
        .iter()
        .map(|p| ManagerRow {
            id: p.id,
            name: p.name.clone(),
            auto_name: p.auto_name,
            layer: p.layer,
            net: board.net_name(p.net).unwrap_or("No Net").to_string(),
            area: p.outline.signed_area().abs() * mm2,
            shelved: p.shelved,
            modified: modified.contains(&p.id),
            locked: p.flags.locked,
            ignore_violations: p.ignore_violations,
            priority: p.settings.priority,
        })
        .collect();
    let pos = |id: PolygonId| order.iter().position(|x| *x == id).unwrap_or(usize::MAX);
    rows.sort_by_key(|r| (r.layer, pos(r.id)));
    rows
}

impl PourManager {
    pub fn new(
        doc: &str,
        board: &Board,
        rev: u64,
        modified: &std::collections::BTreeSet<PolygonId>,
    ) -> PourManager {
        let rows = manager_rows(board, modified);
        PourManager {
            doc: doc.to_string(),
            rev,
            base: rows.clone(),
            rows,
            selected: Vec::new(),
            anchor: None,
            sort: SortBy::Order,
            ascending: true,
            editing: None,
            class_name: None,
            anim: None,
        }
    }

    /// Drag and drop in the pour order list (Q-101): pour `id` goes directly before `before` (None = last) in the
    /// order of its layer; false when nothing moves (other layer, same place).
    pub fn move_to(&mut self, id: PolygonId, before: Option<PolygonId>) -> bool {
        let Some(layer) = self.row(id).map(|r| r.layer) else {
            return false;
        };
        if before.is_some_and(|b| b == id || self.row(b).is_none_or(|r| r.layer != layer)) {
            return false;
        }
        let old: Vec<PolygonId> = self.order_of(layer).iter().map(|r| r.id).collect();
        let mut ids: Vec<PolygonId> = old.iter().copied().filter(|x| *x != id).collect();
        let at = before
            .and_then(|b| ids.iter().position(|x| *x == b))
            .unwrap_or(ids.len());
        ids.insert(at, id);
        if ids == old {
            return false;
        }
        self.renumber(layer, &ids);
        true
    }

    /// Animate Pour Order: how many pours of the layer are shown at time `now` (all when no animation runs).
    pub fn anim_shown(&self, now: f64, n: usize) -> usize {
        match self.anim {
            Some(t0) => (((now - t0) / ANIM_STEP).floor().max(0.0) as usize + 1).min(n),
            None => n,
        }
    }

    /// Changes wait for OK / Apply.
    pub fn pending(&self) -> bool {
        self.rows != self.base
    }

    /// The board was read again after a save: the rows and the selection name the same pours by their new ids, and
    /// the changes that wait stay with them. A pour that is gone leaves the window.
    pub(crate) fn follow_new_ids(&mut self, ids: &crate::new_ids::NewIds) {
        for rows in [&mut self.rows, &mut self.base] {
            *rows = (rows.drain(..))
                .filter_map(|r| ids.polygon(r.id).map(|id| ManagerRow { id, ..r }))
                .collect();
        }
        self.selected = (self.selected.iter())
            .filter_map(|id| ids.polygon(*id))
            .collect();
        self.anchor = self.anchor.and_then(|id| ids.polygon(id));
        let editing = self.editing.take();
        self.editing = editing.and_then(|(id, text)| Some((ids.polygon(id)?, text)));
    }

    pub fn row(&self, id: PolygonId) -> Option<&ManagerRow> {
        self.rows.iter().find(|r| r.id == id)
    }

    fn row_mut(&mut self, id: PolygonId) -> Option<&mut ManagerRow> {
        self.rows.iter_mut().find(|r| r.id == id)
    }

    /// The rows in the order the grid shows them.
    pub fn shown(&self) -> Vec<ManagerRow> {
        let mut v = self.rows.clone();
        match self.sort {
            SortBy::Order => v.sort_by_key(|r| (r.layer, r.priority)),
            SortBy::Name => v.sort_by(|a, b| a.name.cmp(&b.name)),
            SortBy::Layer => v.sort_by_key(|r| r.layer),
            SortBy::Net => v.sort_by(|a, b| a.net.cmp(&b.net)),
            SortBy::Area => v.sort_by(|a, b| a.area.total_cmp(&b.area)),
        }
        if !self.ascending {
            v.reverse();
        }
        v
    }

    /// A click on the head of `col`: sort by it, a second click reverses.
    pub fn sort_by(&mut self, col: SortBy) {
        if self.sort == col {
            self.ascending = !self.ascending;
        } else {
            self.sort = col;
            self.ascending = true;
        }
    }

    /// A click on a row: plain = only this row, Ctrl = add / remove it, Shift = the range from the last plain click.
    pub fn click_row(&mut self, id: PolygonId, ctrl: bool, shift: bool) {
        if shift {
            let shown: Vec<PolygonId> = self.shown().iter().map(|r| r.id).collect();
            let a = self
                .anchor
                .and_then(|a| shown.iter().position(|x| *x == a))
                .unwrap_or(0);
            let b = shown.iter().position(|x| *x == id).unwrap_or(0);
            let (lo, hi) = (a.min(b), a.max(b));
            self.selected = shown[lo..=hi].to_vec();
        } else if ctrl {
            if let Some(k) = self.selected.iter().position(|x| *x == id) {
                self.selected.remove(k);
            } else {
                self.selected.push(id);
            }
            self.anchor = Some(id);
        } else {
            self.selected = vec![id];
            self.anchor = Some(id);
        }
    }

    /// A bulk button: the selected rows or every row.
    pub fn bulk(&mut self, cmd: Bulk, all: bool) {
        let sel = self.selected.clone();
        for r in self.rows.iter_mut() {
            if all || sel.contains(&r.id) {
                cmd.apply(r);
            }
        }
    }

    /// The Name field of a row was confirmed: a new name turns Auto Naming off; an empty one turns it on (the name
    /// follows the scheme again at Apply).
    pub fn rename(&mut self, id: PolygonId, text: &str) {
        let t = text.trim().to_string();
        if let Some(r) = self.row_mut(id) {
            if t.is_empty() {
                r.auto_name = true;
            } else if t != r.name {
                r.name = t;
                r.auto_name = false;
            }
        }
    }

    /// The layer whose pour order the order list shows: the first selected row's (else the first row's).
    pub fn order_layer(&self) -> Option<Layer> {
        self.selected
            .first()
            .and_then(|id| self.row(*id))
            .or(self.rows.first())
            .map(|r| r.layer)
    }

    /// The pours of `layer` in pour order.
    pub fn order_of(&self, layer: Layer) -> Vec<ManagerRow> {
        let mut v: Vec<ManagerRow> = self
            .rows
            .iter()
            .filter(|r| r.layer == layer)
            .cloned()
            .collect();
        v.sort_by_key(|r| (r.priority, r.id));
        v
    }

    fn renumber(&mut self, layer: Layer, order: &[PolygonId]) {
        for (k, id) in order.iter().enumerate() {
            if let Some(r) = self.row_mut(*id) {
                if r.layer == layer {
                    r.priority = k as u32;
                }
            }
        }
    }

    /// Move Up (`up`) / Move Down of the first selected pour in its layer's pour order; false when it cannot move.
    pub fn move_in_order(&mut self, up: bool) -> bool {
        let Some(id) = self.selected.first().copied() else {
            return false;
        };
        let Some(layer) = self.row(id).map(|r| r.layer) else {
            return false;
        };
        let mut ids: Vec<PolygonId> = self.order_of(layer).iter().map(|r| r.id).collect();
        let Some(k) = ids.iter().position(|x| *x == id) else {
            return false;
        };
        let j = if up {
            match k.checked_sub(1) {
                Some(j) => j,
                None => return false,
            }
        } else if k + 1 < ids.len() {
            k + 1
        } else {
            return false;
        };
        ids.swap(k, j);
        self.renumber(layer, &ids);
        true
    }

    /// Auto Generate: on every layer the smallest pour is poured first (the reference's "smallest to largest").
    pub fn auto_generate(&mut self) {
        let mut layers: Vec<Layer> = self.rows.iter().map(|r| r.layer).collect();
        layers.sort();
        layers.dedup();
        for layer in layers {
            let mut v = self.order_of(layer);
            v.sort_by(|a, b| a.area.total_cmp(&b.area).then(a.priority.cmp(&b.priority)));
            let ids: Vec<PolygonId> = v.iter().map(|r| r.id).collect();
            self.renumber(layer, &ids);
        }
    }

    /// The rows Apply changes, with their new values.
    pub fn changed(&self) -> Vec<ManagerRow> {
        self.rows
            .iter()
            .filter(|r| self.base.iter().find(|b| b.id == r.id) != Some(*r))
            .cloned()
            .collect()
    }
}

impl crate::TracetiumApp {
    /// Tools › Polygon Pours › Polygon Manager… (or right-click › Polygon Actions › Polygon Manager…) for board `doc`.
    pub fn open_pour_manager(&mut self, doc: &str) {
        let Some(lb) = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(doc))
            .and_then(|b| b.as_ref().ok())
        else {
            return;
        };
        let mut m = PourManager::new(doc, lb.board(), lb.ed.revision, &lb.modified_pours);
        // the pours selected on the board come selected in the grid
        m.selected = self.selected_polygons(doc);
        m.anchor = m.selected.first().copied();
        self.pour_manager = Some(m);
    }

    /// OK / Apply: the waiting changes of the window as ONE undo step "Polygon Manager" (+ repour of the pours whose
    /// shelving or pour order changed, auto repour on); returns how many pours changed.
    pub fn apply_pour_manager(&mut self, m: &mut PourManager) -> usize {
        let changed = m.changed();
        if changed.is_empty() {
            return 0;
        }
        let auto = !self.board_defaults.no_auto_repour;
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(&m.doc)) else {
            return 0;
        };
        // a pour poured again: shelving or pour order changed (a name, lock or violations tick changes no copper)
        let base = m.base.clone();
        let repour: Vec<PolygonId> = changed
            .iter()
            .filter(|r| {
                base.iter()
                    .find(|b| b.id == r.id)
                    .is_some_and(|b| b.shelved != r.shelved || b.priority != r.priority)
            })
            .map(|r| r.id)
            .collect();
        let ids: Vec<PolygonId> = changed.iter().map(|r| r.id).collect();
        let rows = changed.clone();
        crate::pour_edit::apply(
            lb,
            auto && !repour.is_empty(),
            "Polygon Manager",
            &repour,
            move |b| {
                for r in &rows {
                    if let Some(x) = b.polygon_mut(r.id) {
                        x.name = r.name.clone();
                        x.auto_name = r.auto_name;
                        x.shelved = r.shelved;
                        if r.shelved {
                            x.fill = None;
                        }
                        x.flags.locked = r.locked;
                        x.ignore_violations = r.ignore_violations;
                        x.settings.priority = r.priority;
                    }
                }
                for r in &rows {
                    crate::pour_edit::auto_rename(b, r.id);
                }
            },
        );
        let n = ids.len();
        let lb_rev = lb.ed.revision;
        let board = lb.board().clone();
        let modified = lb.modified_pours.clone();
        let sel = m.selected.clone();
        *m = PourManager {
            selected: sel,
            anchor: m.anchor,
            sort: m.sort,
            ascending: m.ascending,
            ..PourManager::new(&m.doc, &board, lb_rev, &modified)
        };
        self.messages = vec![format!(
            "Polygon Manager {}: {n} polygon pour(s) changed (one undo step)",
            m.doc
        )];
        n
    }

    /// A repour button of the window: the waiting changes are applied first, then the pours are poured again.
    pub fn pour_manager_repour(&mut self, m: &mut PourManager, what: ManagerRepour) {
        self.apply_pour_manager(m);
        let doc = m.doc.clone();
        let ids: Vec<PolygonId> = match what {
            ManagerRepour::Modified => m.rows.iter().filter(|r| r.modified).map(|r| r.id).collect(),
            ManagerRepour::Selected => m.selected.clone(),
            ManagerRepour::Violating => self.violating_polygons(&doc).unwrap_or_default(),
            ManagerRepour::All => m.rows.iter().map(|r| r.id).collect(),
        };
        let label = match what {
            ManagerRepour::Modified => "Repour Modified",
            ManagerRepour::Selected => "Repour Selected",
            ManagerRepour::Violating => "Repour Violating Polygons",
            ManagerRepour::All => "Force Repour All",
        };
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(&doc)) else {
            return;
        };
        if ids.is_empty() {
            self.messages = vec![format!("{label}: no polygon pour to pour")];
            return;
        }
        let set = crate::pour_edit::repour_set(lb.board(), &ids, tr_model::Rect::EMPTY);
        let n = lb
            .ed
            .edit_with(label, |b| crate::pour_edit::repour_in(b, &set));
        lb.modified_pours.retain(|id| !set.contains(id));
        let board = lb.board().clone();
        let rev = lb.ed.revision;
        let modified = lb.modified_pours.clone();
        let keep = (m.selected.clone(), m.anchor, m.sort, m.ascending);
        *m = PourManager::new(&doc, &board, rev, &modified);
        (m.selected, m.anchor, m.sort, m.ascending) = keep;
        self.messages = vec![format!("{label} {doc}: {n} polygon(s) poured")];
    }

    /// A command of the window that changes the board at once (Q-101): the waiting changes are applied first, then
    /// the command runs as its own undo step and the grid is read again.
    pub fn pour_manager_cmd(&mut self, m: &mut PourManager, cmd: ManagerCmd) {
        self.apply_pour_manager(m);
        let doc = m.doc.clone();
        let sel = m.selected.clone();
        let names: Vec<String> = sel
            .iter()
            .filter_map(|id| m.row(*id).map(|r| r.name.clone()))
            .collect();
        let auto = !self.board_defaults.no_auto_repour;
        match cmd {
            ManagerCmd::NewRule(connect) => {
                let ty = if connect {
                    tr_model::rule_types::RuleType::PolygonConnect
                } else {
                    tr_model::rule_types::RuleType::Clearance
                };
                let what = if connect {
                    "New Connect Style Rule"
                } else {
                    "New Clearance Rule"
                };
                if names.is_empty() {
                    self.messages = vec![format!("{what}: select a polygon pour first")];
                    return;
                }
                let scope = polygons_scope(&names);
                self.open_rules_editor(&doc);
                let Some(w) = self.rules_editor.as_mut() else {
                    return;
                };
                match w.new_rule(&ty) {
                    Ok(key) => {
                        w.set_param(key, "SCOPE1EXPRESSION", &scope);
                        w.selected = crate::rules_editor::Node::Rule(key);
                        let name = w
                            .rule(key)
                            .map(|r| r.name().to_string())
                            .unwrap_or_default();
                        w.status =
                            format!("{what}: {name} scoped to {scope} – OK or Apply saves it");
                        self.messages = vec![format!(
                            "{what}: {name} for {} pour(s) – the rules editor is open",
                            names.len()
                        )];
                    }
                    Err(why) => {
                        w.status = format!("{what}: {why}");
                        self.messages = vec![format!("{what}: {why}")];
                    }
                }
            }
            ManagerCmd::NewClass(name) => {
                let name = name.trim().to_string();
                let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(&doc))
                else {
                    return;
                };
                if name.is_empty() || lb.board().polygon_classes().iter().any(|c| c.name == name) {
                    self.messages = vec![format!(
                        "New Polygon Class: {} – type another name",
                        if name.is_empty() {
                            "the name is empty"
                        } else {
                            "a polygon class of that name exists"
                        }
                    )];
                    return;
                }
                let members = names.clone();
                let nm = name.clone();
                lb.ed.edit_with("New Polygon Class", move |b| {
                    b.new_polygon_class(&nm, members)
                });
                self.messages = vec![format!(
                    "New Polygon Class: {name} with {} pour(s) (one undo step)",
                    names.len()
                )];
            }
            ManagerCmd::NewFrom(outline) => {
                let what = if outline {
                    "New Polygon from Board Outline"
                } else {
                    "New Polygon from Selected Polygon"
                };
                let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(&doc))
                else {
                    return;
                };
                let src = sel.first().and_then(|id| lb.board().polygon(*id)).cloned();
                if src.is_none() && !outline {
                    self.messages = vec![format!("{what}: select a polygon pour first")];
                    return;
                }
                let layer = src.as_ref().map_or(Layer::Copper(0), |p| p.layer);
                let net = src.as_ref().and_then(|p| p.net);
                let contour = if outline {
                    crate::outline_edit::on_file_grid(lb.board().outline())
                } else {
                    src.as_ref().map(|p| p.outline.clone()).unwrap_or_default()
                };
                if contour.flatten(tr_model::units::mm(0.05)).len() < 3 {
                    self.messages = vec![format!("{what}: no outline to copy")];
                    return;
                }
                let settings = src.as_ref().map(|p| p.settings).unwrap_or_default();
                let source = src.as_ref().map(|p| p.id);
                let src2 = src.clone();
                let id = lb.ed.edit_with(what, move |b| {
                    let name = b.board().free_polygon_name(layer, net);
                    let id = b.add_polygon(&name, layer, contour, net, settings);
                    if let Some(p) = b.polygon_mut(id) {
                        p.auto_name = true;
                        if let Some(s) = &src2 {
                            p.ignore_violations = s.ignore_violations;
                        }
                    }
                    for (pid, k) in insert_order(b.board(), layer, id, source) {
                        if let Some(p) = b.polygon_mut(pid) {
                            p.settings.priority = k;
                        }
                    }
                    if auto {
                        let set =
                            crate::pour_edit::repour_set(b.board(), &[id], tr_model::Rect::EMPTY);
                        crate::pour_edit::repour_in(b, &set);
                    }
                    id
                });
                if !auto {
                    lb.modified_pours.insert(id);
                }
                let name = lb
                    .board()
                    .polygon(id)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                m.selected = vec![id];
                m.anchor = Some(id);
                self.messages = vec![format!("{what}: {name} (one undo step)")];
            }
            ManagerCmd::Delete => {
                let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(&doc))
                else {
                    return;
                };
                if sel.is_empty() {
                    self.messages = vec!["Delete: select a polygon pour first".into()];
                    return;
                }
                let ids: Vec<tr_model::ObjectId> = sel.iter().map(|id| (*id).into()).collect();
                let n = lb.ed.delete(&ids, "Delete Polygon");
                lb.modified_pours.retain(|id| !sel.contains(id));
                m.selected.clear();
                m.anchor = None;
                self.messages = vec![format!(
                    "Delete: {n} polygon pour(s) deleted (one undo step)"
                )];
            }
        }
        // the grid reads the board again (the selection stays)
        if let Some(Some(Ok(lb))) = self.project.as_ref().map(|p| p.boards.get(&doc)) {
            let keep = (m.selected.clone(), m.anchor, m.sort, m.ascending);
            *m = PourManager::new(&doc, lb.board(), lb.ed.revision, &lb.modified_pours);
            (m.selected, m.anchor, m.sort, m.ascending) = keep;
            m.selected.retain(|id| lb.board().polygon(*id).is_some());
        }
    }

    /// The Polygon Pour Manager window (not modal).
    pub(crate) fn pour_manager_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut m) = self.pour_manager.take() else {
            return;
        };
        // the board behind the window changed (edit, undo): read again unless changes wait
        let now = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(&m.doc))
            .and_then(|b| b.as_ref().ok())
            .map(|lb| {
                (
                    lb.ed.revision,
                    lb.board().clone(),
                    lb.modified_pours.clone(),
                )
            });
        let Some((rev, board, modified)) = now else {
            return;
        };
        if rev != m.rev && !m.pending() {
            let keep = (m.selected.clone(), m.anchor, m.sort, m.ascending);
            m = PourManager::new(&m.doc, &board, rev, &modified);
            (m.selected, m.anchor, m.sort, m.ascending) = keep;
            m.selected.retain(|id| board.polygon(*id).is_some());
        }
        let violating = self.violating_polygons(&m.doc).map(|v| v.len());
        let mut open = true;
        let mut ok = false;
        let mut apply = false;
        let mut cancel = false;
        let mut repour: Option<ManagerRepour> = None;
        // Q-101: a command that changes the board at once (rules, class, new pour, delete)
        let mut mcmd: Option<ManagerCmd> = None;
        let now = ui.input(|i| i.time);
        // Enter that confirmed a Name field is not also the default button
        let mut name_enter = false;
        let layer_name = |l: Layer| board.stackup().layer_name(l);
        let dlg = crate::dialog_window(
            ui.ctx(),
            format!("Polygon Pour Manager – {}", crate::tab_name(&m.doc)),
        )
        .id(egui::Id::new("pour_manager"))
        .open(&mut open)
        .collapsible(false)
        .default_width(760.0)
        .show(ui.ctx(), |ui| {
            if m.rows.is_empty() {
                ui.label("This board has no polygon pour. Place › Polygon Pour (P, G) adds one.");
            }
            // ── grid ──
            egui::ScrollArea::vertical()
                .id_salt("pour_manager_grid")
                .max_height(260.0)
                .show(ui, |ui| {
                    egui::Grid::new("pour_manager_rows")
                        .num_columns(9)
                        .striped(true)
                        .show(ui, |ui| {
                            for (head, col) in [
                                ("Order", Some(SortBy::Order)),
                                ("Name", Some(SortBy::Name)),
                                ("Layer", Some(SortBy::Layer)),
                                ("Net", Some(SortBy::Net)),
                                ("Area (mm²)", Some(SortBy::Area)),
                                ("Shelved", None),
                                ("Modified", None),
                                ("Locked", None),
                                ("Ignore DRC", None),
                            ] {
                                match col {
                                    Some(c) => {
                                        let mark = if m.sort == c {
                                            if m.ascending {
                                                " ▲"
                                            } else {
                                                " ▼"
                                            }
                                        } else {
                                            ""
                                        };
                                        if ui
                                            .button(format!("{head}{mark}"))
                                            .on_hover_text("Sort by this column (again: reverse)")
                                            .clicked()
                                        {
                                            m.sort_by(c);
                                        }
                                    }
                                    None => {
                                        ui.strong(head);
                                    }
                                }
                            }
                            ui.end_row();
                            for r in m.shown() {
                                let is_sel = m.selected.contains(&r.id);
                                let resp = ui.selectable_label(is_sel, format!("{}", r.priority + 1));
                                if resp.clicked() {
                                    let mods = ui.input(|i| i.modifiers);
                                    m.click_row(r.id, mods.ctrl || mods.command, mods.shift);
                                }
                                row_menu(&resp, &mut m, r.id, &mut repour, &mut mcmd);
                                // Name: a field; cleared + Enter = Auto Naming
                                let editing = m.editing.as_ref().filter(|(id, _)| *id == r.id).cloned();
                                match editing {
                                    Some((id, mut text)) => {
                                        let te = ui.add(
                                            egui::TextEdit::singleline(&mut text)
                                                .id(egui::Id::new(("pour_manager_name", id.0)))
                                                .desired_width(150.0),
                                        );
                                        if te.lost_focus() {
                                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                                m.rename(id, &text);
                                                name_enter = true;
                                            }
                                            m.editing = None;
                                        } else {
                                            m.editing = Some((id, text));
                                            te.request_focus();
                                        }
                                    }
                                    None => {
                                        let shown = if r.auto_name {
                                            format!("{} (auto)", r.name)
                                        } else {
                                            r.name.clone()
                                        };
                                        let resp = ui
                                            .selectable_label(is_sel, shown)
                                            .on_hover_text("Click: select · Double-click: type a new name (empty + Enter = Auto Naming)");
                                        if resp.double_clicked() {
                                            m.editing = Some((r.id, r.name.clone()));
                                        } else if resp.clicked() {
                                            let mods = ui.input(|i| i.modifiers);
                                            m.click_row(r.id, mods.ctrl || mods.command, mods.shift);
                                        }
                                        row_menu(&resp, &mut m, r.id, &mut repour, &mut mcmd);
                                    }
                                }
                                ui.label(layer_name(r.layer));
                                ui.label(&r.net);
                                ui.label(format!("{:.3}", r.area));
                                let mut t = r.shelved;
                                if ui
                                    .checkbox(&mut t, "")
                                    .on_hover_text(format!("Shelved: {}", r.name))
                                    .changed()
                                {
                                    if let Some(x) = m.row_mut(r.id) {
                                        x.shelved = t;
                                    }
                                }
                                ui.label(if r.modified { "yes" } else { "–" });
                                let mut t = r.locked;
                                if ui
                                    .checkbox(&mut t, "")
                                    .on_hover_text(format!("Locked: {}", r.name))
                                    .changed()
                                {
                                    if let Some(x) = m.row_mut(r.id) {
                                        x.locked = t;
                                    }
                                }
                                let mut t = r.ignore_violations;
                                if ui
                                    .checkbox(&mut t, "")
                                    .on_hover_text(format!("Ignore On-Line DRC Violations: {}", r.name))
                                    .changed()
                                {
                                    if let Some(x) = m.row_mut(r.id) {
                                        x.ignore_violations = t;
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
            ui.label(format!(
                "{} polygon pour(s), {} selected",
                m.rows.len(),
                m.selected.len()
            ));
            ui.separator();
            // ── bulk buttons ──
            let any_sel = !m.selected.is_empty();
            let n_mod = m.rows.iter().filter(|r| r.modified).count();
            ui.horizontal_wrapped(|ui| {
                ui.menu_button("Repour", |ui| {
                    for (what, text, en, why) in [
                        (
                            ManagerRepour::Modified,
                            format!("Repour Modified ({n_mod})"),
                            n_mod > 0,
                            "No pour was edited since its last pour.",
                        ),
                        (
                            ManagerRepour::Selected,
                            format!("Repour Selected ({})", m.selected.len()),
                            any_sel,
                            "Select a row first.",
                        ),
                        (
                            ManagerRepour::Violating,
                            format!("Repour Violating ({})", violating.unwrap_or(0)),
                            violating.unwrap_or(0) > 0,
                            "No rule check named a pour in a violation (or no check has run).",
                        ),
                        (
                            ManagerRepour::All,
                            "Force Repour All".to_string(),
                            !m.rows.is_empty(),
                            "No pour on this board.",
                        ),
                    ] {
                        if ui
                            .add_enabled(en, egui::Button::new(text))
                            .on_disabled_hover_text(why)
                            .clicked()
                        {
                            repour = Some(what);
                            ui.close();
                        }
                    }
                });
                for (menu, cmds) in [
                    ("Shelving", [Bulk::Shelve, Bulk::Restore]),
                    ("Locking", [Bulk::Lock, Bulk::Unlock]),
                    ("Violations", [Bulk::IgnoreViolations, Bulk::KeepViolations]),
                ] {
                    ui.menu_button(menu, |ui| {
                        for cmd in cmds {
                            for all in [false, true] {
                                if ui
                                    .add_enabled(all || any_sel, egui::Button::new(cmd.label(all)))
                                    .on_disabled_hover_text("Select a row first.")
                                    .clicked()
                                {
                                    m.bulk(cmd, all);
                                    ui.close();
                                }
                            }
                        }
                    });
                }
            });
            // ── Q-101: rules, class, new pours ──
            ui.horizontal_wrapped(|ui| {
                for (text, connect) in [("New Clearance Rule…", false), ("New Connect Style Rule…", true)] {
                    if ui
                        .add_enabled(any_sel, egui::Button::new(text))
                        .on_hover_text("Open the rules editor with a new rule scoped to the selected pours.")
                        .on_disabled_hover_text("Select a row first.")
                        .clicked()
                    {
                        mcmd = Some(ManagerCmd::NewRule(connect));
                    }
                }
                if ui
                    .add_enabled(any_sel, egui::Button::new("New Polygon Class…"))
                    .on_hover_text("A polygon class listing the selected pours.")
                    .on_disabled_hover_text("Select a row first.")
                    .clicked()
                {
                    m.class_name = Some(String::new());
                }
                ui.menu_button("New Polygon from", |ui| {
                    if ui
                        .add_enabled(any_sel, egui::Button::new("Selected Polygon"))
                        .on_hover_text("A new pour with the outline and settings of the first selected pour, poured directly after it.")
                        .on_disabled_hover_text("Select a row first.")
                        .clicked()
                    {
                        mcmd = Some(ManagerCmd::NewFrom(false));
                        ui.close();
                    }
                    if ui
                        .button("Board Outline")
                        .on_hover_text("A new pour over the board shape on the selected pour's layer (else the top layer).")
                        .clicked()
                    {
                        mcmd = Some(ManagerCmd::NewFrom(true));
                        ui.close();
                    }
                });
            });
            if let Some(mut name) = m.class_name.take() {
                let mut keep = true;
                ui.horizontal(|ui| {
                    ui.label("Object Class Name");
                    let te = ui.add(
                        egui::TextEdit::singleline(&mut name)
                            .id(egui::Id::new("pour_manager_class_name"))
                            .desired_width(180.0),
                    );
                    let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Create Class").clicked() || enter {
                        mcmd = Some(ManagerCmd::NewClass(name.clone()));
                        keep = false;
                        name_enter = true;
                    }
                    if ui.button("Cancel Class").clicked() {
                        keep = false;
                    }
                });
                if keep {
                    m.class_name = Some(name);
                }
            }
            ui.separator();
            // ── pour order of one layer ──
            if let Some(layer) = m.order_layer() {
                ui.strong(format!("Pour Order – {}", layer_name(layer)));
                ui.weak("First in the list = poured first: it wins where pours overlap.");
                let order = m.order_of(layer);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        // Q-101: a row dragged onto another row goes directly before it (onto the end space: last)
                        let mut dropped: Option<(PolygonId, Option<PolygonId>)> = None;
                        for (k, r) in order.iter().enumerate() {
                            let is_sel = m.selected.first() == Some(&r.id);
                            let resp = ui
                                .add(
                                    egui::Button::selectable(is_sel, format!("{}. {}", k + 1, r.name))
                                        .sense(egui::Sense::click_and_drag()),
                                )
                                .on_hover_text("Click: select · Drag onto another row: pour it directly before that one");
                            if resp.clicked() {
                                m.click_row(r.id, false, false);
                            }
                            if resp.drag_started() {
                                resp.dnd_set_drag_payload(r.id);
                            }
                            if let Some(from) = resp.dnd_release_payload::<PolygonId>() {
                                dropped = Some((*from, Some(r.id)));
                            }
                        }
                        let (_, end) = ui.allocate_exact_size(egui::vec2(160.0, 12.0), egui::Sense::hover());
                        if let Some(from) = end.dnd_release_payload::<PolygonId>() {
                            dropped = Some((*from, None));
                        }
                        if let Some((from, before)) = dropped {
                            m.move_to(from, before);
                            m.selected = vec![from];
                        }
                    });
                    ui.vertical(|ui| {
                        let first = m.selected.first().and_then(|id| order.iter().position(|r| r.id == *id));
                        if ui
                            .add_enabled(first.is_some_and(|k| k > 0), egui::Button::new("Move Up"))
                            .on_disabled_hover_text("Select a pour that is not first in the order.")
                            .clicked()
                        {
                            m.move_in_order(true);
                        }
                        if ui
                            .add_enabled(
                                first.is_some_and(|k| k + 1 < order.len()),
                                egui::Button::new("Move Down"),
                            )
                            .on_disabled_hover_text("Select a pour that is not last in the order.")
                            .clicked()
                        {
                            m.move_in_order(false);
                        }
                        if ui
                            .button("Auto Generate")
                            .on_hover_text("On every layer the smallest pour is poured first.")
                            .clicked()
                        {
                            m.auto_generate();
                        }
                        if ui
                            .add_enabled(!order.is_empty(), egui::Button::new("Animate Pour Order"))
                            .on_hover_text("The pours of this layer appear in the preview one after another, in their pour order.")
                            .clicked()
                        {
                            m.anim = Some(now);
                        }
                    });
                    // preview: the board shape and the pours of the layer, later pours under earlier ones
                    let shown = m.anim_shown(now, order.len());
                    preview(ui, &board, &order, shown);
                    if m.anim.is_some() {
                        if shown >= order.len() && m.anim.is_some_and(|t0| now - t0 > ANIM_STEP * (order.len() as f64 + 1.0)) {
                            m.anim = None;
                        }
                        ui.ctx().request_repaint();
                    }
                });
                if m.anim.is_some() {
                    ui.weak(format!("Animate Pour Order: {} of {} poured", m.anim_shown(now, order.len()), order.len()));
                }
            }
            ui.separator();
            if m.pending() {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("{} change(s) wait – OK or Apply makes them one undo step", m.changed().len()),
                );
            }
            ui.horizontal(|ui| {
                if ui.button("OK").clicked() {
                    ok = true;
                }
                if ui
                    .add_enabled(m.pending(), egui::Button::new("Apply"))
                    .clicked()
                {
                    apply = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Enter))
                && !name_enter
                && m.editing.is_none()
                && m.pending()
            {
                ok = true;
            }
        });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if let Some(what) = repour {
            self.pour_manager_repour(&mut m, what);
        }
        if let Some(cmd) = mcmd {
            self.pour_manager_cmd(&mut m, cmd);
        }
        if ok || apply {
            self.apply_pour_manager(&mut m);
        }
        if open && !ok && !cancel {
            self.pour_manager = Some(m);
        }
    }
}

/// The right-click menu of a grid row (Q-101): the row joins the selection first; the commands of the buttons + Delete.
fn row_menu(
    resp: &egui::Response,
    m: &mut PourManager,
    id: PolygonId,
    repour: &mut Option<ManagerRepour>,
    mcmd: &mut Option<ManagerCmd>,
) {
    if resp.secondary_clicked() && !m.selected.contains(&id) {
        m.click_row(id, false, false);
    }
    resp.context_menu(|ui| {
        if ui.button("Repour Selected").clicked() {
            *repour = Some(ManagerRepour::Selected);
            ui.close();
        }
        for cmd in [Bulk::Shelve, Bulk::Restore, Bulk::Lock, Bulk::Unlock] {
            if ui.button(cmd.label(false)).clicked() {
                m.bulk(cmd, false);
                ui.close();
            }
        }
        ui.separator();
        for (text, c) in [
            ("New Clearance Rule…", ManagerCmd::NewRule(false)),
            ("New Connect Style Rule…", ManagerCmd::NewRule(true)),
            ("New Polygon from Selected", ManagerCmd::NewFrom(false)),
        ] {
            if ui.button(text).clicked() {
                *mcmd = Some(c);
                ui.close();
            }
        }
        if ui.button("New Polygon Class…").clicked() {
            m.class_name = Some(String::new());
            ui.close();
        }
        ui.separator();
        if ui.button("Delete Selected").clicked() {
            *mcmd = Some(ManagerCmd::Delete);
            ui.close();
        }
    });
}

/// Preview of the pour order of one layer (Q-101): the board shape and the first `shown` pours in pour order, each
/// filled over the ones poured after it (the first poured wins and is drawn last) and numbered.
fn preview(ui: &mut egui::Ui, board: &Board, order: &[ManagerRow], shown: usize) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(200.0, 140.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, tr_render::palette::PCB_BG);
    let outline = board.outline().flatten(tr_model::units::mm(0.1));
    let mut bb = tr_model::Rect::EMPTY;
    for q in &outline {
        bb.include(*q);
    }
    for r in order {
        if let Some(pg) = board.polygon(r.id) {
            for q in pg.outline.flatten(tr_model::units::mm(0.1)) {
                bb.include(q);
            }
        }
    }
    if bb.is_empty() || bb.width() == 0 || bb.height() == 0 {
        return;
    }
    let inner = rect.shrink(6.0);
    let s =
        (inner.width() as f64 / bb.width() as f64).min(inner.height() as f64 / bb.height() as f64);
    let to = |q: tr_model::Point| {
        egui::pos2(
            inner.left() + ((q.x - bb.min.x) as f64 * s) as f32,
            inner.bottom() - ((q.y - bb.min.y) as f64 * s) as f32,
        )
    };
    if outline.len() >= 2 {
        p.add(egui::Shape::closed_line(
            outline.iter().map(|q| to(*q)).collect(),
            egui::Stroke::new(1.0, egui::Color32::from_gray(160)),
        ));
    }
    // poured later first, so the first in the order ends on top
    for (k, r) in order.iter().enumerate().take(shown).rev() {
        let Some(pg) = board.polygon(r.id) else {
            continue;
        };
        let pts: Vec<egui::Pos2> = pg
            .outline
            .flatten(tr_model::units::mm(0.1))
            .into_iter()
            .map(to)
            .collect();
        if pts.len() < 3 {
            continue;
        }
        let hue = (k as f32 * 0.17) % 1.0;
        let col: egui::Color32 = egui::ecolor::Hsva::new(hue, 0.6, 0.8, 0.55).into();
        // a convex fill (an inward corner of a concave outline is filled over – a preview only) and the outline
        p.add(egui::Shape::convex_polygon(
            pts.clone(),
            col,
            egui::Stroke::NONE,
        ));
        p.add(egui::Shape::closed_line(
            pts.clone(),
            egui::Stroke::new(1.5, col.to_opaque()),
        ));
        let c = pts.iter().fold(egui::Vec2::ZERO, |a, q| a + q.to_vec2()) / pts.len() as f32;
        p.text(
            c.to_pos2(),
            egui::Align2::CENTER_CENTER,
            format!("{}", k + 1),
            egui::FontId::proportional(12.0),
            egui::Color32::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::{BoardBuilder, Contour, Point, PourSettings};

    fn sq(x: f64, s: f64) -> Contour {
        Contour::from_points([
            Point::mm(x, 0.0),
            Point::mm(x + s, 0.0),
            Point::mm(x + s, s),
            Point::mm(x, s),
        ])
    }

    fn board() -> (Board, [PolygonId; 3]) {
        let mut b = BoardBuilder::new(2, tr_model::units::mm(1.6));
        let st = |priority| PourSettings {
            priority,
            ..Default::default()
        };
        let big = b.add_polygon("big", Layer::Copper(0), sq(0.0, 20.0), None, st(0));
        let small = b.add_polygon("small", Layer::Copper(0), sq(5.0, 4.0), None, st(1));
        let other = b.add_polygon("other", Layer::Copper(1), sq(0.0, 10.0), None, st(0));
        (b.build(), [big, small, other])
    }

    #[test]
    fn rows_in_pour_order_with_area() {
        let (b, [big, small, other]) = board();
        let m = PourManager::new("x", &b, 0, &Default::default());
        let ids: Vec<PolygonId> = m.rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![big, small, other]);
        assert!((m.rows[0].area - 400.0).abs() < 1e-6, "{}", m.rows[0].area);
        assert!((m.rows[1].area - 16.0).abs() < 1e-6);
        assert!(!m.pending());
    }

    #[test]
    fn select_sort_bulk_rename_order() {
        let (b, [big, small, other]) = board();
        let mut m = PourManager::new("x", &b, 0, &Default::default());
        // sort by area: small, other, big; reverse on the second click
        m.sort_by(SortBy::Area);
        let ids: Vec<PolygonId> = m.shown().iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![small, other, big]);
        m.sort_by(SortBy::Area);
        assert_eq!(m.shown()[0].id, big);
        // plain click, Ctrl toggles, Shift range over the shown order (big, other, small)
        m.click_row(big, false, false);
        m.click_row(small, false, true);
        assert_eq!(m.selected, vec![big, other, small]);
        m.click_row(other, true, false);
        assert_eq!(m.selected, vec![big, small]);
        m.bulk(Bulk::Lock, false);
        assert!(m.row(big).unwrap().locked && m.row(small).unwrap().locked);
        assert!(!m.row(other).unwrap().locked);
        m.bulk(Bulk::IgnoreViolations, true);
        assert!(m.rows.iter().all(|r| r.ignore_violations));
        assert!(m.pending());
        // rename: a name turns Auto Naming off, an empty one on
        m.rename(other, "MINE");
        assert_eq!(m.row(other).unwrap().name, "MINE");
        m.rename(other, " ");
        assert!(m.row(other).unwrap().auto_name);
        // pour order: Move Down of big on its layer, Move Up refuses at the top
        m.selected = vec![big];
        assert!(!m.move_in_order(true));
        assert!(m.move_in_order(false));
        let o: Vec<PolygonId> = m.order_of(Layer::Copper(0)).iter().map(|r| r.id).collect();
        assert_eq!(o, vec![small, big]);
        assert!(!m.move_in_order(false), "already last");
        // Auto Generate: smallest first (already)
        m.move_in_order(true);
        m.auto_generate();
        let o: Vec<PolygonId> = m.order_of(Layer::Copper(0)).iter().map(|r| r.id).collect();
        assert_eq!(o, vec![small, big]);
        assert_eq!(m.changed().len(), 3);
    }

    #[test]
    fn drag_drop_animation_scope_and_insert_order() {
        // QUEUE Q-101
        let (b, [big, small, other]) = board();
        let mut m = PourManager::new("x", &b, 0, &Default::default());
        // small dropped before big = first; dropped on itself / another layer = nothing
        assert!(m.move_to(small, Some(big)));
        let o: Vec<PolygonId> = m.order_of(Layer::Copper(0)).iter().map(|r| r.id).collect();
        assert_eq!(o, vec![small, big]);
        assert!(!m.move_to(small, Some(small)));
        assert!(!m.move_to(small, Some(other)), "another layer");
        assert!(!m.move_to(small, Some(big)), "already there");
        // dropped on the end space = last
        assert!(m.move_to(small, None));
        let o: Vec<PolygonId> = m.order_of(Layer::Copper(0)).iter().map(|r| r.id).collect();
        assert_eq!(o, vec![big, small]);
        // Animate Pour Order: one pour more every ANIM_STEP seconds, all without animation
        assert_eq!(m.anim_shown(5.0, 3), 3);
        m.anim = Some(10.0);
        assert_eq!(m.anim_shown(10.0, 3), 1);
        assert_eq!(m.anim_shown(10.0 + ANIM_STEP * 1.5, 3), 2);
        assert_eq!(m.anim_shown(99.0, 3), 3);
        // rule scope of the selected pours
        assert_eq!(polygons_scope(&[]), "All");
        assert_eq!(
            polygons_scope(&["GND".into(), "A'B".into()]),
            "InNamedPolygon('GND') Or InNamedPolygon('A''B')"
        );
        // a new pour goes directly after its source on the same layer, first on another layer
        let mut bb = BoardBuilder::from_board(b.clone());
        let new = bb.add_polygon(
            "n",
            Layer::Copper(0),
            sq(1.0, 2.0),
            None,
            PourSettings::default(),
        );
        let b2 = bb.build();
        let o = insert_order(&b2, Layer::Copper(0), new, Some(big));
        assert_eq!(o, vec![(big, 0), (new, 1), (small, 2)]);
        let o = insert_order(&b2, Layer::Copper(0), new, Some(other));
        assert_eq!(o[0], (new, 0), "source on another layer: first");
    }
}
