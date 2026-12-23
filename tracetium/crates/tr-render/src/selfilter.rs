//! Selection Filter (UX baseline gap 16 [UX-BASE selection filter], parity P-env-0183 / P-pcb-0323 /
//! P-schematic-0294): which object kinds a click, a selection frame, a drag start and Select All may pick. Kinds that
//! are switched off stay drawn but cannot be selected (and so not moved or edited). One filter per editor kind
//! (schematic / board), shared by the Properties panel (nothing selected) and the Active Bar pop-up.

use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::{Board, ObjKind, ObjectId};

/// Board kinds in the order of the reference tool's PCB Selection Filter (only kinds the board editor can select).
pub const BOARD_KINDS: [&str; 11] = [
    "Components",
    "Keepouts",
    "Tracks",
    "Arcs",
    "Pads",
    "Vias",
    "Regions",
    "Polygons",
    "Fills",
    "Texts",
    "Other",
];

/// Schematic kinds in the order of the reference tool's schematic Selection Filter.
pub const SHEET_KINDS: [&str; 12] = [
    "Components",
    "Wires",
    "Buses",
    "Sheet Symbols",
    "Sheet Entries",
    "Net Labels",
    "Parameters",
    "Ports",
    "Power Ports",
    "Texts",
    "Drawing Objects",
    "Other",
];

const B_COMPONENTS: usize = 0;
const B_KEEPOUTS: usize = 1;
const B_TRACKS: usize = 2;
const B_ARCS: usize = 3;
const B_PADS: usize = 4;
const B_VIAS: usize = 5;
const B_REGIONS: usize = 6;
const B_POLYGONS: usize = 7;
const B_FILLS: usize = 8;
const B_TEXTS: usize = 9;
/// Dimensions (and every later board kind without its own button).
pub const B_OTHER: usize = 10;

/// The filter: one bit per kind, set = selectable. Default: everything selectable ("All - On").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelFilter {
    pub board: u32,
    pub sheet: u32,
}

impl Default for SelFilter {
    fn default() -> Self {
        SelFilter {
            board: all(BOARD_KINDS.len()),
            sheet: all(SHEET_KINDS.len()),
        }
    }
}

fn all(n: usize) -> u32 {
    (1u32 << n) - 1
}

impl SelFilter {
    pub fn board_on(&self, k: usize) -> bool {
        self.board & (1 << k) != 0
    }
    pub fn sheet_on(&self, k: usize) -> bool {
        self.sheet & (1 << k) != 0
    }
    pub fn set_board(&mut self, k: usize, on: bool) {
        if on {
            self.board |= 1 << k;
        } else {
            self.board &= !(1 << k);
        }
    }
    pub fn set_sheet(&mut self, k: usize, on: bool) {
        if on {
            self.sheet |= 1 << k;
        } else {
            self.sheet &= !(1 << k);
        }
    }
    pub fn board_all(&mut self, on: bool) {
        self.board = if on { all(BOARD_KINDS.len()) } else { 0 };
    }
    pub fn sheet_all(&mut self, on: bool) {
        self.sheet = if on { all(SHEET_KINDS.len()) } else { 0 };
    }
    pub fn board_is_all(&self) -> bool {
        self.board == all(BOARD_KINDS.len())
    }
    pub fn sheet_is_all(&self) -> bool {
        self.sheet == all(SHEET_KINDS.len())
    }

    /// May the board object `id` be selected?
    pub fn allows_board(&self, board: &Board, id: ObjectId) -> bool {
        board_kind(board, id).is_none_or(|k| self.board_on(k))
    }
    /// May a board object of kind `k` be selected (keep-out flags not considered – see [`SelFilter::allows_board`])?
    pub fn allows_board_kind(&self, k: ObjKind) -> bool {
        self.board_on(board_kind_of(k))
    }
    /// May dimensions be selected (they belong to "Other")?
    pub fn allows_dimensions(&self) -> bool {
        self.board_on(B_OTHER)
    }
    /// May polygon pours be selected?
    pub fn allows_polygons(&self) -> bool {
        self.board_on(B_POLYGONS)
    }
    /// May the schematic object `o` (a top-level object or a part's own text) be selected?
    pub fn allows_sheet(&self, sheet: &Sheet, o: &SchObject) -> bool {
        self.sheet_on(sheet_kind(sheet, o))
    }
}

fn board_kind_of(k: ObjKind) -> usize {
    match k {
        ObjKind::Component | ObjKind::Body => B_COMPONENTS,
        ObjKind::Keepout => B_KEEPOUTS,
        ObjKind::Track => B_TRACKS,
        ObjKind::Arc => B_ARCS,
        ObjKind::Pad => B_PADS,
        ObjKind::Via => B_VIAS,
        ObjKind::Region | ObjKind::Cutout => B_REGIONS,
        ObjKind::Polygon => B_POLYGONS,
        ObjKind::Fill => B_FILLS,
        ObjKind::Text => B_TEXTS,
        _ => B_OTHER,
    }
}

/// Filter kind (index into [`BOARD_KINDS`]) of a board object; keep-out tracks / arcs / fills / regions count as
/// Keepouts (reference behaviour).
pub fn board_kind(board: &Board, id: ObjectId) -> Option<usize> {
    let k = board.kind_of(id)?;
    let keepout = match k {
        ObjKind::Track => board
            .track(tr_model::TrackId(id.0))
            .is_some_and(|t| t.flags.keepout),
        ObjKind::Arc => board
            .arc(tr_model::ArcId(id.0))
            .is_some_and(|a| a.flags.keepout),
        ObjKind::Fill => board
            .fills()
            .get(tr_model::FillId(id.0))
            .is_some_and(|f| f.flags.keepout),
        ObjKind::Region => board
            .regions()
            .get(tr_model::RegionId(id.0))
            .is_some_and(|r| r.flags.keepout),
        _ => false,
    };
    Some(if keepout {
        B_KEEPOUTS
    } else {
        board_kind_of(k)
    })
}

/// Filter kind (index into [`SHEET_KINDS`]) of a schematic object.
pub fn sheet_kind(_sheet: &Sheet, o: &SchObject) -> usize {
    use SchKind::*;
    match o.kind {
        Component => 0,
        Wire => 1,
        Bus | BusEntry => 2,
        SheetSymbol | SheetName | SheetFileName => 3,
        SheetEntry => 4,
        NetLabel => 5,
        Designator | Parameter => 6,
        Port => 7,
        PowerPort => 8,
        Label | TextFrame => 9,
        Line | Polyline | Polygon | Rectangle | RoundRect | Ellipse | Arc | EllipticalArc
        | Bezier | Piechart | Image => 10,
        _ => 11,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_all_on_and_toggles_work() {
        let mut f = SelFilter::default();
        assert!(f.board_is_all() && f.sheet_is_all());
        f.set_board(B_TRACKS, false);
        assert!(!f.board_on(B_TRACKS) && f.board_on(B_VIAS) && !f.board_is_all());
        assert!(!f.allows_board_kind(ObjKind::Track));
        assert!(f.allows_board_kind(ObjKind::Component));
        f.board_all(false);
        assert_eq!(f.board, 0);
        assert!(!f.allows_dimensions() && !f.allows_polygons());
        f.board_all(true);
        assert!(f.board_is_all());
        f.set_sheet(1, false);
        assert!(!f.sheet_on(1) && f.sheet_on(0));
        f.sheet_all(false);
        assert_eq!(f.sheet, 0);
    }
}
