//! Free places for the sheet entries and ports Synchronize Sheet Entries and Ports adds.

use super::{renamed, Key};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Coord, Point, Rect, UNITS_PER_MIL};

/// Entries and ports are put on this grid, entries of one edge at least this far apart.
const STEP: Coord = 100 * UNITS_PER_MIL;
/// Clear space around a new port.
const CLEARANCE: Coord = 50 * UNITS_PER_MIL;
/// Distance of the first port from the sheet edge (inside the border with its zones).
const MARGIN: Coord = 500 * UNITS_PER_MIL;
/// Rows a sheet symbol may gain in one step; more than any sheet has room for.
const MAX_ROWS: Coord = 1000;

/// Objects to replace and to add in one undo step.
pub(super) struct Made {
    pub changed: Vec<SchObject>,
    pub added: Vec<SchObject>,
    /// The taller sheet symbol lies over something that was below it.
    pub covers: bool,
}

/// The straight pieces of wires and buses as boxes.
fn runs(sheet: &Sheet) -> impl Iterator<Item = Rect> + '_ {
    sheet
        .live()
        .filter(|o| matches!(o.kind, SchKind::Wire | SchKind::Bus))
        .flat_map(|o| o.points.windows(2).map(|w| Rect::new(w[0], w[1])))
}

/// What a top-level object covers. The location of a line-like object is unused, so only its points count.
pub(super) fn drawn_box(sheet: &Sheet, o: &SchObject) -> Rect {
    if o.points.is_empty() {
        let b = tr_render::pick::object_box(sheet, o.id);
        return tr_render::pick::extent_box(sheet, o).map_or(b, |e| b.union(e));
    }
    let mut b = Rect::EMPTY;
    for p in &o.points {
        b.include(*p);
    }
    b
}

/// What the top-level objects other than wires, buses and `but` cover.
fn boxes(sheet: &Sheet, but: Option<SchId>) -> impl Iterator<Item = Rect> + '_ {
    let drawn = move |o: &&SchObject| {
        !o.hidden
            && o.owner.is_none()
            && Some(o.id) != but
            && !o.kind.is_non_graphical()
            && !matches!(o.kind, SchKind::Sheet | SchKind::Wire | SchKind::Bus)
    };
    sheet.live().filter(drawn).map(|o| drawn_box(sheet, o))
}

/// Would an entry at `p` join something already drawn there?
fn touched(sheet: &Sheet, p: Point) -> bool {
    runs(sheet).any(|r| r.contains(p))
        || sheet
            .live()
            .any(|o| tr_edit::connection_points(sheet, o).contains(&p))
}

/// New entries for `keys` on the left (outputs: right) edge of `symbol`, at free places of the 100 mil grid. When
/// both edges are full the symbol grows downwards.
pub(super) fn entries(
    sheet: &Sheet,
    symbol: SchId,
    keys: &[Key],
    kicad: bool,
) -> Result<Made, String> {
    let (sym, corner) = sheet
        .get(symbol)
        .filter(|s| !s.deleted)
        .and_then(|s| Some((s, s.corner?)))
        .ok_or("The sheet symbol is gone")?;
    let old: Vec<&SchObject> = sheet
        .children(symbol)
        .filter(|o| o.kind == SchKind::SheetEntry)
        .collect();
    let mut used: Vec<(i32, Coord)> = old.iter().map(|o| (o.style, o.radius)).collect();
    let top = sym.location.y;
    let mut bottom = corner.y;
    let mut added = Vec::new();
    for key in keys {
        let first = i32::from(key.io_type == 1);
        let free = |side: i32, d: Coord| {
            let x = if side == 1 { corner.x } else { sym.location.x };
            !used.iter().any(|(s, u)| *s == side && (u - d).abs() < STEP)
                && !touched(sheet, Point::new(x, top - d))
        };
        let rows = |to: Coord| {
            (1..=MAX_ROWS)
                .map(|k| k * STEP)
                .take_while(move |d| *d <= to)
        };
        let inside = |side: i32| rows(top - bottom - STEP).find(|d| free(side, *d));
        let found = inside(first)
            .map(|d| (first, d))
            .or_else(|| inside(1 - first).map(|d| (1 - first, d)));
        let (side, d) = match found {
            Some(f) => f,
            None if old.iter().any(|o| o.style == 3) => {
                return Err(
                    "The sheet symbol has no free place and entries on its lower edge: make it taller first".into(),
                )
            }
            None => rows(top - STEP)
                .find(|d| *d > top - bottom - STEP && free(first, *d))
                .map(|d| (first, d))
                .ok_or("The sheet has no room for a taller sheet symbol: enlarge the sheet first")?,
        };
        bottom = bottom.min(top - d - STEP);
        used.push((side, d));
        let (o, _) =
            crate::place::sheet_entry_object(kicad, symbol, side, d, &key.name, key.io_type);
        added.push(renamed(&o, key, kicad));
    }
    let mut changed = Vec::new();
    let mut covers = false;
    if bottom < corner.y {
        let gained = Rect::new(
            Point::new(sym.location.x, corner.y - 1),
            Point::new(corner.x, bottom),
        );
        covers = runs(sheet)
            .chain(boxes(sheet, Some(symbol)))
            .any(|r| r.intersects(&gained));
        let mut s = sym.clone();
        s.corner = Some(Point::new(corner.x, bottom));
        changed.push(s);
        // the texts under the symbol stay under it
        let texts = sheet.children(symbol).filter(|o| {
            matches!(o.kind, SchKind::SheetName | SchKind::SheetFileName)
                && o.location.y <= corner.y
        });
        for t in texts {
            let mut t = t.clone();
            t.location.y -= corner.y - bottom;
            changed.push(t);
        }
    }
    Ok(Made {
        changed,
        added,
        covers,
    })
}

/// New ports for `keys` on free places of the sheet, column by column from its upper left corner.
pub(super) fn ports(sheet: &Sheet, keys: &[Key], kicad: bool) -> Result<Vec<SchObject>, String> {
    let model = sheet.of_kind(SchKind::Port).next();
    if kicad && model.is_none() {
        return Err(
            "A new hierarchical label is saved as a copy of one of the same sheet, and this sheet holds none: \
             add the first one in KiCad"
                .into(),
        );
    }
    let mut taken: Vec<Rect> = runs(sheet).chain(boxes(sheet, None)).collect();
    let snap = |v: Coord| v.div_euclid(STEP) * STEP;
    let first_row = snap(sheet.height - MARGIN);
    let mut at = Point::new(MARGIN, first_row);
    let mut out = Vec::new();
    for key in keys {
        let letters = key.name.chars().count().min(256) as Coord;
        let width = (letters * mil(70.0) + mil(200.0)).max(mil(800.0));
        let body = |p: Point| {
            let half = Point::new(0, STEP / 2);
            Rect::new(p - half, p + Point::new(width, 0) + half)
        };
        loop {
            if at.x + width > sheet.width.max(width) - MARGIN {
                return Err(
                    "The child sheet has no free place for the ports: enlarge it first".into(),
                );
            }
            let clear = body(at).inflate(CLEARANCE);
            if !taken.iter().any(|r| r.intersects(&clear)) {
                break;
            }
            at.y -= STEP;
            if at.y < MARGIN {
                at = Point::new(at.x + STEP, first_row);
            }
        }
        taken.push(body(at));
        let o = match model {
            Some(m) if kicad => {
                let mut o = m.clone();
                o.location = at;
                o.orientation = 0;
                o.props.remove("UniqueID");
                let shape = ["passive", "output", "input", "bidirectional", "tri_state"];
                let shape = shape[(key.io_type as usize).min(4)];
                o.props.set("KiCadShape", shape);
                renamed(&o, key, true)
            }
            _ => {
                let new = tr_io_refeda::schdoc::new::port_typed;
                renamed(&new(at, &key.name, key.io_type, None), key, false)
            }
        };
        out.push(o);
    }
    Ok(out)
}
