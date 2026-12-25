//! Turning and mirroring a group of sheet objects, sheet symbols with their entries included (measured in the reference
//! tool): a sheet symbol keeps its upper left corner as the anchor, its entries go to the side the turn takes them to,
//! and its designator and file name return to their default places.
use crate::{mirror_object, rotate_object_quarters};
use std::collections::BTreeMap;
use tr_model::sch::{SchFont, SchId, SchKind, SchObject};
use tr_model::units::{mil, Coord, Point};

/// What the keys Space, Shift+Space, X and Y do to a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// This many quarter turns counter-clockwise.
    Quarters(u8),
    /// About a vertical line (key X).
    MirrorX,
    /// About a horizontal line (key Y).
    MirrorY,
}

impl Turn {
    fn object(self, o: &mut SchObject, center: Point) {
        match self {
            Turn::Quarters(n) => rotate_object_quarters(o, center, n % 4),
            Turn::MirrorX => mirror_object(o, center, true),
            Turn::MirrorY => mirror_object(o, center, false),
        }
    }

    /// Where an entry of a `w` × `h` sheet symbol goes: `side` 0 left, 1 right, 2 top, 3 bottom, `d` along it from the
    /// top or the left.
    pub fn entry(self, side: i32, d: Coord, w: Coord, h: Coord) -> (i32, Coord) {
        // an entry that a damaged file puts past the end of its side stays on the symbol
        let rest = |len: Coord| len.saturating_sub(d).max(0);
        match self {
            Turn::Quarters(n) => {
                let (mut at, mut size) = ((side, d), (w, h));
                for _ in 0..n % 4 {
                    let rest = size.0.saturating_sub(at.1).max(0);
                    at = match at.0 {
                        1 => (2, at.1),
                        2 => (0, rest),
                        3 => (1, rest),
                        _ => (3, at.1),
                    };
                    size = (size.1, size.0);
                }
                at
            }
            Turn::MirrorX => match side {
                1 => (0, d),
                2 | 3 => (side, rest(w)),
                _ => (1, d),
            },
            Turn::MirrorY => match side {
                2 => (3, d),
                3 => (2, d),
                _ => (side, rest(h)),
            },
        }
    }
}

/// Where the designator and the file name of a sheet symbol with the upper left corner `top_left` stand by default
/// (measured): the file name on the corner, the designator above it by the height of the file name's font.
pub fn default_text_places(top_left: Point, file_font_size: u16) -> (Point, Point) {
    let up = mil(10.0) * Coord::from(file_font_size);
    (Point::new(top_left.x, top_left.y + up), top_left)
}

/// A sheet symbol of the group before and after the turn.
struct Symbol {
    before: SchObject,
    file_font_size: u16,
    top_left: Point,
    bottom_left: Point,
}

/// Turn the objects of a group about `center`; `fonts` is the font table of their sheet. An owner that is in the group has its `id` there; a sheet entry whose
/// symbol is not in the group stays where it is, it lives on the symbol's edge.
pub fn turn_objects(objs: &mut [SchObject], fonts: &[SchFont], center: Point, turn: Turn) {
    let file_fonts: BTreeMap<SchId, u16> = objs
        .iter()
        .filter(|o| o.kind == SchKind::SheetFileName)
        .filter_map(|o| {
            let font = fonts.get(usize::from(o.font_id).wrapping_sub(1));
            Some((o.owner?, font.map_or(10, |f| f.size)))
        })
        .collect();
    let mut symbols: BTreeMap<SchId, Symbol> = BTreeMap::new();
    for o in objs.iter_mut().filter(|o| o.kind == SchKind::SheetSymbol) {
        let before = o.clone();
        turn.object(o, center);
        if let Some(c) = o.corner {
            // the anchor of a sheet symbol is its upper left corner, whichever corner came there
            let (a, b) = (o.location, c);
            o.location = Point::new(a.x.min(b.x), a.y.max(b.y));
            o.corner = Some(Point::new(a.x.max(b.x), a.y.min(b.y)));
        }
        let bottom_left = Point::new(o.location.x, o.corner.map_or(o.location.y, |c| c.y));
        let symbol = Symbol {
            before,
            file_font_size: file_fonts.get(&o.id).copied().unwrap_or(10),
            top_left: o.location,
            bottom_left,
        };
        symbols.insert(o.id, symbol);
    }
    for o in objs.iter_mut() {
        let symbol = o.owner.and_then(|w| symbols.get(&w));
        match (o.kind, symbol) {
            (SchKind::SheetSymbol, _) | (SchKind::SheetEntry, None) => continue,
            (SchKind::SheetEntry, Some(s)) => {
                let a = s.before.location;
                let c = s.before.corner.unwrap_or(a);
                let (w, h) = ((c.x - a.x).abs(), (c.y - a.y).abs());
                (o.style, o.radius) = turn.entry(o.style, o.radius, w, h);
            }
            (SchKind::SheetName | SchKind::SheetFileName, Some(s)) => {
                let name = o.kind == SchKind::SheetName;
                o.location = if o.name.is_empty() {
                    let (designator, file) = default_text_places(s.top_left, s.file_font_size);
                    if name {
                        designator
                    } else {
                        file
                    }
                } else {
                    // a KiCad sheet: these are named fields, the name above the sheet and the file below it. They keep
                    // their distance from that corner
                    let a = s.before.location;
                    let low = Point::new(a.x, s.before.corner.map_or(a.y, |c| c.y));
                    if name {
                        s.top_left + (o.location - a)
                    } else {
                        s.bottom_left + (o.location - low)
                    }
                };
            }
            _ => turn.object(o, center),
        }
    }
}
