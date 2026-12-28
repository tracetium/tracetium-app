//! Tools › Component Placement › Arrange Within Rectangle (Q-398): the selected components of a board are put in rows
//! into a rectangle given by two corner clicks, as ONE undo step.
//!
//! From the public documentation of the reference tool: the command arranges the selected components within a
//! rectangle the user defines, and a rectangle too small for the group is enlarged to hold it. Everything else is OUR
//! choice: rows from the upper-left corner, tallest components first (equal ones in designator order); the spacing
//! (the Component Clearance rule, [`DEFAULT_GAP_MIL`] without one); reference points on the snap grid; the
//! enlargement keeps the upper-left corner and the proportions, a very thin rectangle grows on its short side first,
//! and it stops at [`MAX_SIDE_MM`]; a locked component stays where it is; the rows go around components that stay.
//! Rotation and board side are kept, routed tracks do not follow.

use crate::project::LoadedBoard;
use std::collections::{BTreeSet, HashMap};
use tr_geom::index::{LayerMask, Placement, SpatialIndex};
use tr_model::grid::BoardGrid;
use tr_model::rule_types::RuleType;
use tr_model::units::{Coord, Point, UNITS_PER_NM};
use tr_model::{Board, ComponentId, ObjKind, ObjectId, Rect, RuleKind, Side};

/// The command's name: menu item, tool, undo step and the head of its Messages lines.
pub const NAME: &str = "Arrange Within Rectangle";
/// Space between two components when no Component Clearance rule applies to them (our choice).
pub const DEFAULT_GAP_MIL: f64 = 10.0;
/// Rounding of the file grid (1e-4 mil = 2.54 nm) that is not counted as "too close" / "outside".
const TOL: Coord = 3 * UNITS_PER_NM;
/// The enlarged rectangle never gets a side longer than this (or than the drawn one); the command then gives up and
/// says so.
pub const MAX_SIDE_MM: f64 = 1_000.0;
/// A rectangle thinner than this (long : short side) is enlarged on its short side first, up to this proportion.
const MAX_ASPECT: f64 = 4.0;

/// What the command did.
#[derive(Debug, Clone, PartialEq)]
pub struct Arranged {
    /// Components put into the rectangle.
    pub count: usize,
    /// How many of them changed their place (0 = no undo step).
    pub moved: usize,
    /// The rectangle used: the drawn one, or the enlarged one.
    pub rect: Rect,
    /// The drawn rectangle was too small.
    pub enlarged: bool,
    /// The drawn rectangle lay within the board shape, the enlarged one reaches beyond it.
    pub beyond_board: bool,
    /// Designators of the selected components that are locked and stayed.
    pub locked: Vec<String>,
}

impl Arranged {
    /// The Messages line.
    pub fn text(&self) -> String {
        let mm = tr_model::units::to_mm;
        let (w, h) = (mm(self.rect.width()), mm(self.rect.height()));
        let mut s = format!("{NAME}: {} component(s) in {w:.2} × {h:.2} mm", self.count);
        if self.enlarged {
            s += " – the drawn rectangle was too small and was enlarged from its upper-left corner";
        }
        if self.beyond_board {
            s += " and reaches beyond the board shape";
        }
        if self.moved == 0 {
            s += " – already there, nothing changed";
        }
        if !self.locked.is_empty() {
            s += &format!("; locked, not moved: {}", names(&self.locked));
        }
        s
    }
}

/// At most ten designators, then how many more there are.
pub(crate) fn names(list: &[String]) -> String {
    let head = list.iter().take(10).cloned().collect::<Vec<_>>().join(", ");
    match list.len().saturating_sub(10) {
        0 => head,
        n => format!("{head} and {n} more"),
    }
}

/// The board area of every component: its pads, tracks, arcs, fills, regions, vias and body outlines (not its texts);
/// a component without any gets 10 mil around its reference point. One pass over the board.
fn areas(board: &Board) -> HashMap<ComponentId, Rect> {
    use tr_render::board_pick::{fill_box, region_box};
    let mut m: HashMap<ComponentId, Rect> = HashMap::new();
    let mut add = |c: Option<ComponentId>, r: Rect| {
        if let Some(c) = c.filter(|_| !r.is_empty()) {
            let e = m.entry(c).or_insert(Rect::EMPTY);
            *e = e.union(r);
        }
    };
    board.pads().iter().for_each(|x| add(x.component, x.bbox()));
    board
        .tracks()
        .iter()
        .for_each(|x| add(x.component, x.bbox()));
    board.arcs().iter().for_each(|x| add(x.component, x.bbox()));
    board.vias().iter().for_each(|x| add(x.component, x.bbox()));
    for x in board.fills().iter().filter(|x| x.component.is_some()) {
        add(x.component, fill_box(x));
    }
    for x in board.regions().iter().filter(|x| x.component.is_some()) {
        add(x.component, region_box(x));
    }
    for x in board.bodies().iter().filter(|x| x.component.is_some()) {
        add(x.component, x.outline.bbox());
    }
    for c in board.components().iter() {
        m.entry(c.id)
            .or_insert_with(|| Rect::new(c.position, c.position).inflate(tr_model::mil(10.0)));
    }
    m
}

/// The largest Component Clearance gap that applies between a component to be placed and any other one. A pair without
/// a rule counts as [`DEFAULT_GAP_MIL`], a pair the rule switches off (negative gap) as 0.
fn spacing(board: &Board, moving: &[ComponentId]) -> Coord {
    let default = tr_model::mil(DEFAULT_GAP_MIL);
    let ty = RuleType::ComponentClearance;
    let gap_of = |k: &RuleKind| match k {
        RuleKind::ComponentClearance { gap, .. } => Some((*gap).max(0)),
        _ => None,
    };
    let largest = board
        .rules_of_type(&ty)
        .iter()
        .filter(|r| r.enabled)
        .filter_map(|r| gap_of(&r.kind))
        .max();
    let Some(largest) = largest else {
        return default;
    };
    let facts = tr_check::BoardFacts::build(board);
    let rules = tr_check::RuleSet::compile(&facts);
    // components the scopes of all these rules treat alike are one class: (a member's row, members, members to place)
    let mut classes: HashMap<Vec<Option<bool>>, (usize, usize, usize)> = HashMap::new();
    let placed: BTreeSet<ComponentId> = moving.iter().copied().collect();
    for c in board.components().iter() {
        let Some(row) = facts.index_of(c.id) else {
            continue;
        };
        let scopes = rules.of_type(&ty).iter().filter(|r| r.enabled);
        let key = scopes
            .flat_map(|r| [Some(&r.scope1), r.scope2.as_ref()])
            .flatten()
            .map(|s| s.bits.get(row))
            .collect();
        let e = classes.entry(key).or_insert((row, 0, 0));
        e.1 += 1;
        e.2 += usize::from(placed.contains(&c.id));
    }
    let list: Vec<(usize, usize, usize)> = classes.into_values().collect();
    let mut best = 0;
    for (i, a) in list.iter().enumerate().filter(|(_, a)| a.2 > 0) {
        for (k, b) in list.iter().enumerate() {
            if i == k && b.1 < 2 {
                continue; // no pair within a class of one
            }
            let gap = rules
                .rule_for_pair(&ty, a.0, b.0)
                .rule
                .and_then(|r| board.rules().get(r.id))
                .and_then(|r| gap_of(&r.kind));
            best = best.max(gap.unwrap_or(default));
            if best >= largest.max(default) {
                return best;
            }
        }
    }
    best
}

/// A component to be placed.
struct Part {
    id: ComponentId,
    at: Point,
    area: Rect,
    side: Side,
    drilled: bool,
}

/// The components that stay, by place: layer 0 = the top side, 1 = the bottom side, one with holes on both.
struct Fixed {
    areas: Vec<Rect>,
    index: SpatialIndex,
}

/// The board sides a component takes: its own, both when it has holes through the board.
fn sides(side: Side, drilled: bool) -> &'static [u8] {
    match (drilled, side) {
        (true, _) => &[0, 1],
        (_, Side::Top) => &[0],
        (_, Side::Bottom) => &[1],
    }
}

impl Fixed {
    fn new(list: Vec<(Rect, Side, bool)>) -> Fixed {
        let place = |r: &Rect, on: &[u8]| {
            let mask = LayerMask(on.iter().fold(0, |m, l| m | LayerMask::single(*l).0));
            Placement::one(mask, (*r).into())
        };
        let items = list
            .iter()
            .enumerate()
            .map(|(k, (r, s, d))| (k as u64, place(r, sides(*s, *d))));
        Fixed {
            index: SpatialIndex::bulk(2, items),
            areas: list.iter().map(|x| x.0).collect(),
        }
    }
    /// The right edge of the components in the way within `area`, `None` = the place is free.
    fn hit(&self, area: Rect, on: &[u8]) -> Option<Coord> {
        on.iter()
            .flat_map(|l| self.index.query_box(*l, area.into()))
            .filter_map(|k| self.areas.get(k as usize))
            .filter(|r| r.intersects(&area))
            .map(|r| r.max.x)
            .max()
    }
}

/// The nearest reference point right of / below `p` (or on it) on the snap grid that applies there; on a polar or
/// turned grid, where rows make no sense, only the file grid.
fn grid_point(grids: &[BoardGrid], p: Point) -> Point {
    let len = crate::route::file_len;
    let i = tr_model::grid::grid_index_at(grids, p, true).unwrap_or(0);
    let q = match grids.get(i) {
        Some(g) if g.polar.is_none() && g.rotation == 0.0 => {
            let (sx, sy) = (g.step_x.max(1), g.step_y.max(1));
            Point::new(
                g.origin.x - (g.origin.x - p.x + TOL).div_euclid(sx) * sx,
                g.origin.y + (p.y - g.origin.y + TOL).div_euclid(sy) * sy,
            )
        }
        _ => p,
    };
    Point::new(len(q.x), len(q.y))
}

/// The parts in rows within `to` from its top down; every row takes the parts that still fit, in order, and goes
/// around the fixed components. Gives the move of every part (same order), `None` when they do not all fit.
fn rows(
    grids: &[BoardGrid],
    parts: &[Part],
    fixed: &Fixed,
    gap: Coord,
    to: Rect,
) -> Option<Vec<Point>> {
    let (left, right, bottom) = (to.min.x, to.max.x, to.min.y);
    // where a row blocked over its whole width may start again: below the fixed components of the column
    let mut below: Vec<Coord> = fixed
        .areas
        .iter()
        .filter(|f| f.max.x + gap > left && f.min.x - gap < right)
        .map(|f| f.min.y - gap)
        .collect();
    below.sort_unstable_by(|a, b| b.cmp(a));
    below.dedup();
    let mut moves: Vec<Option<Point>> = vec![None; parts.len()];
    let mut open = parts.len();
    let mut y = to.max.y;
    while open > 0 {
        let mut row_x = left;
        let mut row_low = None;
        // sizes that found no place in this row: a part at least as large on the same sides finds none either
        let mut failed: Vec<(Coord, Coord, &[u8])> = Vec::new();
        for (p, slot) in parts.iter().zip(moves.iter_mut()) {
            let (w, h) = (p.area.width(), p.area.height());
            let on = sides(p.side, p.drilled);
            if slot.is_some()
                || failed
                    .iter()
                    .any(|f| w >= f.0 && h >= f.1 && f.2.iter().all(|l| on.contains(l)))
            {
                continue;
            }
            let mut x = row_x;
            loop {
                let to = grid_point(
                    grids,
                    Point::new(x + p.at.x - p.area.min.x, y + p.at.y - p.area.max.y),
                );
                let d = to - p.at;
                let a = Rect::new(p.area.min + d, p.area.max + d);
                if a.max.x > right + TOL {
                    failed.retain(|f| f.0 < w || f.1 < h || f.2 != on);
                    failed.push((w, h, on));
                    break;
                }
                if let Some(edge) = fixed.hit(a.inflate(gap - TOL), on) {
                    x = (edge + gap).max(x + 1);
                    continue;
                }
                if a.min.y < bottom - TOL {
                    return None;
                }
                *slot = Some(d);
                open -= 1;
                row_x = a.max.x + gap;
                row_low = Some(row_low.map_or(a.min.y, |l: Coord| l.min(a.min.y)));
                break;
            }
        }
        y = match row_low {
            Some(l) => l - gap,
            None => *below.get(below.partition_point(|b| *b >= y))?,
        };
        if y < bottom {
            break;
        }
    }
    moves.into_iter().collect()
}

/// The enlarged rectangle for a short side of `short` (upper-left corner kept): the long side stays until the short
/// one has grown to 1 : [`MAX_ASPECT`] of it (a less thin rectangle: to its own proportion), then both grow.
fn enlarged(drawn: Rect, short: Coord, widest: Coord) -> Rect {
    let (w, h) = (drawn.width(), drawn.height());
    let aspect = (w.max(h) as f64 / w.min(h) as f64).min(MAX_ASPECT);
    let long = w.max(h).max((short as f64 * aspect) as Coord);
    let (w, h) = if w >= h { (long, short) } else { (short, long) };
    let (left, top) = (drawn.min.x, drawn.max.y);
    Rect::new(
        Point::new(left, top - h),
        Point::new(left + w.max(widest), top),
    )
}

/// Arrange the components among `ids` within the rectangle `a` – `b` (any two opposite corners) as one undo step
/// [`NAME`]. Refused with the reason when nothing can be arranged; the board is then unchanged.
pub fn arrange(
    lb: &mut LoadedBoard,
    ids: &[ObjectId],
    a: Point,
    b: Point,
) -> Result<Arranged, String> {
    let board = lb.board();
    if let Some(why) = refused(board, ids) {
        return Err(why);
    }
    let drawn = Rect::new(a, b);
    if drawn.width() <= 0 || drawn.height() <= 0 {
        return Err("the rectangle has no area".into());
    }
    let chosen: BTreeSet<ComponentId> = ids.iter().map(|i| ComponentId(i.0)).collect();
    let mut drilled: BTreeSet<ComponentId> = board
        .pads()
        .iter()
        .filter(|p| p.hole.is_some())
        .filter_map(|p| p.component)
        .collect();
    drilled.extend(board.vias().iter().filter_map(|v| v.component));
    let area = areas(board);
    let (mut parts, mut fixed, mut locked) = (Vec::new(), Vec::new(), Vec::new());
    for c in board.components().iter() {
        let (area, side, drilled) = (area[&c.id], c.side, drilled.contains(&c.id));
        if chosen.contains(&c.id) && !c.locked {
            parts.push(Part {
                id: c.id,
                at: c.position,
                area,
                side,
                drilled,
            });
            continue;
        }
        if chosen.contains(&c.id) {
            locked.push(c.designator.clone());
        }
        fixed.push((area, side, drilled));
    }
    let des = |p: &Part| {
        board
            .component(p.id)
            .map_or("", |c| c.designator.as_str())
            .to_string()
    };
    parts.sort_by(|p, q| {
        (q.area.height(), q.area.width())
            .cmp(&(p.area.height(), p.area.width()))
            .then_with(|| tr_out::assembly::natural_cmp(&des(p), &des(q)))
            .then_with(|| p.id.cmp(&q.id))
    });
    locked.sort_by(|p, q| tr_out::assembly::natural_cmp(p, q));
    let moving: Vec<ComponentId> = parts.iter().map(|p| p.id).collect();
    let gap = spacing(board, &moving);

    let grids = board.grids_or_default();
    let fixed = Fixed::new(fixed);
    let content: f64 = parts
        .iter()
        .map(|p| p.area.width() as f64 * p.area.height() as f64)
        .sum();
    let try_in = |r: Rect| {
        // the sum of the areas alone tells that most rectangles are too small
        (r.width() as f64 * r.height() as f64 >= content)
            .then(|| rows(&grids, &parts, &fixed, gap, r))
            .flatten()
            .map(|moves| (r, moves))
    };
    // the drawn rectangle first; then its short side is doubled until the parts fit, and halved in between down to 1 %
    let (rect, moves) = match try_in(drawn) {
        Some(found) => found,
        None => {
            let widest = parts.iter().map(|p| p.area.width()).max().unwrap_or(0);
            let limit = tr_model::units::mm(MAX_SIDE_MM);
            let short = drawn.width().min(drawn.height());
            let size = |s: Coord| enlarged(drawn, s, widest);
            let allowed = |s: Coord| {
                let r = size(s);
                r.width() <= limit.max(drawn.width()) && r.height() <= limit.max(drawn.height())
            };
            // the largest allowed short side; one over every limit is never allowed
            let (mut most, mut over) = (short, limit.max(drawn.width()).max(drawn.height()) + 1);
            while over - most > 1 {
                let mid = most + (over - most) / 2;
                if allowed(mid) {
                    most = mid;
                } else {
                    over = mid;
                }
            }
            let (mut low, mut high) = (short, short);
            let mut found = loop {
                high = high.saturating_mul(2).min(most);
                match try_in(size(high)) {
                    Some(f) => break f,
                    None if high < most => low = high,
                    None => {
                        return Err(format!(
                            "no room for the components in a rectangle with sides up to {MAX_SIDE_MM:.0} mm here – draw it larger, at a free place, or select fewer components"
                        ));
                    }
                }
            };
            while high - low > high / 100 {
                let mid = low + (high - low) / 2;
                match try_in(size(mid)) {
                    Some(f) => (found, high) = (f, mid),
                    None => low = mid,
                }
            }
            found
        }
    };
    let shape = board.outline().bbox();
    let within = |r: Rect| shape.contains(r.min) && shape.contains(r.max);
    let steps: Vec<(ComponentId, Point)> = moving
        .iter()
        .copied()
        .zip(moves)
        .filter(|(_, d)| *d != Point::ORIGIN)
        .collect();
    let done = Arranged {
        count: moving.len(),
        moved: steps.len(),
        rect,
        enlarged: rect != drawn,
        beyond_board: within(drawn) && !within(rect),
        locked,
    };
    if !steps.is_empty() {
        let depth = lb.ed.undo_depth();
        let assoc = crate::assoc_before(lb.board());
        lb.ed.edit_with(NAME, |b| {
            for (id, d) in &steps {
                b.translate(*id, *d);
            }
        });
        crate::follow_associative_dims(&mut lb.ed, assoc.as_ref(), depth);
    }
    Ok(done)
}

/// Why the command cannot run on this selection (`None` = it can).
pub fn refused(board: &Board, ids: &[ObjectId]) -> Option<String> {
    let mut comps = ids
        .iter()
        .filter(|i| board.kind_of(**i) == Some(ObjKind::Component))
        .filter_map(|i| board.component(ComponentId(i.0)))
        .peekable();
    if comps.peek().is_none() {
        return Some("select the components to arrange first".into());
    }
    comps
        .all(|c| c.locked)
        .then(|| "every selected component is locked – unlock it in Properties first".into())
}

/// Hover text of the command in the menus.
pub const HINT: &str = "Click two corners of a rectangle: the selected components are put into it in rows, spaced by the Component Clearance rule. One undo step. Locked components stay; routed tracks do not follow.";

impl crate::TracetiumApp {
    /// Tools › Component Placement ⏵ – listed always; its commands need selected components on the active board.
    pub(crate) fn component_placement_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Component Placement", |ui| {
            let board = self
                .active_board
                .as_ref()
                .filter(|b| self.active_doc.as_ref() == Some(*b));
            let of = |refused: fn(&Board, &[ObjectId]) -> Option<String>| match board
                .zip(self.project.as_ref())
                .and_then(|(b, p)| Some((p.boards.get(b)?.as_ref().ok()?, p, b)))
            {
                Some((lb, p, b)) => {
                    let sel = p.board_selection.get(b).map(Vec::as_slice);
                    refused(lb.board(), sel.unwrap_or_default())
                }
                None => Some("open a board first".into()),
            };
            let (why, why_not_one_by_one) = (of(refused), of(crate::reposition::refused));
            let r = ui
                .add_enabled(why.is_none(), egui::Button::new(NAME))
                .on_hover_text(HINT)
                .on_disabled_hover_text(why.unwrap_or_default());
            if r.clicked() {
                self.tool = Some(crate::Tool::BoardArrange(None));
                ui.close();
            }
            let one_by_one = egui::Button::new(crate::reposition::NAME);
            let r = ui
                .add_enabled(why_not_one_by_one.is_none(), one_by_one)
                .on_hover_text(crate::reposition::HINT)
                .on_disabled_hover_text(why_not_one_by_one.unwrap_or_default());
            if r.clicked() {
                self.reposition_selected();
                ui.close();
            }
        });
    }

    /// The second corner of the rectangle: arrange the board's selected components and say what was done.
    pub(crate) fn arrange_here(&mut self, doc: &str, a: Point, b: Point) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let ids = p.board_selection.get(doc).cloned().unwrap_or_default();
        let Some(Ok(lb)) = p.boards.get_mut(doc) else {
            return;
        };
        self.messages.push(match arrange(lb, &ids, a, b) {
            Ok(done) => done.text(),
            Err(why) => format!("{NAME}: {why} – nothing changed"),
        });
    }
}

/// The tool on the board: the first click / Enter sets a corner, the second one gives the rectangle back; Esc /
/// right-click drops the corner, without one it leaves the tool. Returns (rectangle, leave the tool).
pub(crate) fn tool_input(
    corner: &mut Option<Point>,
    cursor: Option<Point>,
    click: bool,
    esc: bool,
) -> (Option<(Point, Point)>, bool) {
    if esc {
        return (None, corner.take().is_none());
    }
    if let Some(c) = cursor.filter(|_| click) {
        match *corner {
            None => *corner = Some(c),
            Some(a) if a.x != c.x && a.y != c.y => return (Some((a, c)), true),
            Some(_) => {} // zero width or height: wait for a real corner
        }
    }
    (None, false)
}
