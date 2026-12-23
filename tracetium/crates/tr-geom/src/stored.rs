//! On-demand design rule check of a board **as stored** (D-049: Tools ›
//! Design Rule Check): copper clearance by the board's rules and board-edge
//! clearance, with the poured copper taken from the fills stored in the file.
//!
//! Stored fills were polygonised by the pour's own arc resolution
//! (`PourSettings::arc_tolerance`), so a gap to poured copper may read up to
//! that much short of the rule although the tool that poured it passes it.
//! [`check_stored`] therefore accepts, per pair, a tolerance of
//! max([`StoredOpts::tol`], arc tolerance of each polygon in the pair); other
//! pairs get [`StoredOpts::tol`]. Each poured polygon is **one** object (all
//! its fill pieces), so a violation names the polygon id, never a fill piece.
//!
//! Copper outside the board / in a cut-out / touching the outline
//! (`actual == 0`) and touching / overlapping copper of different nets are
//! always reported.
//!
//! Copper ↔ keep-out (run 36, [`StoredDrc::keepout`]): RefEDA's DRC reports
//! copper too close to a Keep-Out-layer primitive / flagged copper primitive /
//! keep-out object as a clearance violation; the stored check reports them
//! with [`crate::model::check_keepouts`] under the same per-pair tolerance
//! (the keep-out side has none: it is not poured). Keep-out *objects* are
//! overlap-only (`required == 0`) and always kept. Hole-to-hole and minimum
//! annular ring ([`StoredDrc::holes`], [`StoredDrc::annular`]) come from
//! [`crate::holes`] unchanged (drill data, no pour tolerance), so one call
//! gives every rule category of the reference DRC that tr-geom checks.
//! Track / arc widths against the `Width` rules ([`StoredDrc::width`],
//! [`crate::check::width_findings`]) likewise.

use crate::drc::{check_board, check_board_par, Violation};
use crate::index::ObjId;
use crate::model::{check_board_edge, check_keepouts, from_model, ModelClearance, OUTLINE_ID};
use crate::shape::{Coord, UM};
use tr_model::{Board, ObjKind, ObjectId, PolygonId};

/// Options of [`check_stored`].
#[derive(Clone, Copy, Debug)]
pub struct StoredOpts {
    /// Tolerance for every pair (default 1 µm): a gap counts as a violation
    /// only when `actual + tol < required`.
    pub tol: Coord,
    /// Raise the tolerance of pairs with poured copper to the polygon's
    /// `arc_tolerance` (default true).
    pub pour_arc_tol: bool,
    /// Check the layers on worker threads (same result, sorted).
    pub parallel: bool,
    /// Remove unused inner pad shapes of flagged pads first, as the outputs
    /// do ([`crate::unused`]; default true).
    pub remove_unused: bool,
    /// Copper ↔ keep-out check ([`StoredDrc::keepout`]; default true).
    pub keepouts: bool,
    /// Hole-to-hole and annular-ring checks (default true).
    pub holes: bool,
    /// Track / arc width check (default true).
    pub widths: bool,
}

impl Default for StoredOpts {
    fn default() -> Self {
        StoredOpts {
            tol: UM,
            pour_arc_tol: true,
            parallel: true,
            remove_unused: true,
            keepouts: true,
            holes: true,
            widths: true,
        }
    }
}

/// Result of [`check_stored`]; lists sorted by (layer, a, b) unless noted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoredDrc {
    /// Copper–copper clearance violations (`a < b`, model object ids; a
    /// poured polygon reports its `PolygonId`).
    pub clearance: Vec<Violation>,
    /// Board-edge violations: `a` = copper object, `b` = [`OUTLINE_ID`] or
    /// the cut-out id.
    pub edge: Vec<Violation>,
    /// Copper ↔ keep-out violations: `a` = copper object (a poured polygon
    /// reports its `PolygonId`), `b` = the keep-out primitive / object.
    pub keepout: Vec<Violation>,
    /// Hole-to-hole violations (sorted by (a, b), see [`crate::holes::check_hole_to_hole`]).
    pub holes: Vec<Violation>,
    /// Minimum-annular-ring violations (`a` = `b` = pad / via id).
    pub annular: Vec<Violation>,
    /// Track / arc widths outside their `Width` rule: `a` = `b` = the track /
    /// arc id, `actual` = its width, `required` = the violated bound (min, or
    /// max when too wide), `at` = its middle.
    pub width: Vec<Violation>,
}

impl StoredDrc {
    pub fn len(&self) -> usize {
        self.clearance.len()
            + self.edge.len()
            + self.keepout.len()
            + self.holes.len()
            + self.annular.len()
            + self.width.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Tolerance accepted for object `id` (see the module docs).
pub fn tolerance_of(b: &Board, id: ObjId, o: &StoredOpts) -> Coord {
    if !o.pour_arc_tol || id == OUTLINE_ID {
        return o.tol;
    }
    match b.kind_of(ObjectId(id)) {
        Some(ObjKind::Polygon) => b
            .polygon(PolygonId(id))
            .map_or(o.tol, |p| p.settings.arc_tolerance.max(o.tol)),
        _ => o.tol,
    }
}

/// Clearance, board-edge, keep-out, hole and width checks of the stored board
/// (see the module docs).
pub fn check_stored(b: &Board, o: &StoredOpts) -> StoredDrc {
    let g = if o.remove_unused {
        crate::unused::from_model_resolved(b)
    } else {
        from_model(b)
    };
    let rule = ModelClearance::new(b);
    let raw = if o.parallel {
        check_board_par(&g, &rule)
    } else {
        check_board(&g, &rule)
    };
    let tol = |v: &Violation| tolerance_of(b, v.a, o).max(tolerance_of(b, v.b, o)) as f64;
    let clearance = raw
        .into_iter()
        .filter(|v| v.actual <= 0.0 || v.actual + tol(v) < v.required as f64)
        .collect();
    let edge = check_board_edge(&g, b)
        .into_iter()
        .filter(|v| v.actual <= 0.0 || v.actual + tol(v) < v.required as f64)
        .collect();
    let keepout = if o.keepouts {
        let ka = |v: &Violation| tolerance_of(b, v.a, o) as f64;
        check_keepouts(&g, b)
            .into_iter()
            .filter(|v| v.actual <= 0.0 || v.actual + ka(v) < v.required as f64)
            .collect()
    } else {
        Vec::new()
    };
    let (holes, annular) = if o.holes {
        (
            crate::holes::check_hole_to_hole(b),
            crate::holes::check_annular_ring(b),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let mut width: Vec<Violation> = if o.widths {
        crate::check::width_findings(b)
            .into_iter()
            .filter_map(|f| {
                Some(Violation {
                    layer: f.layer?,
                    a: f.objs[0],
                    b: f.objs[0],
                    actual: f.actual,
                    required: f.required,
                    at: f.at,
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    width.sort_by_key(|v| (v.layer, v.a));
    StoredDrc {
        clearance,
        edge,
        keepout,
        holes,
        annular,
        width,
    }
}
