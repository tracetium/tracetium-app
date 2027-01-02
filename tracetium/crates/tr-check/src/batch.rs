//! Batch design rule check (spec Q-041 §4.2, §4.5): the geometric checks of tr-geom and the simple scans of this
//! crate, per rule type, on a board snapshot. Runs only when called (D-049).
//!
//! Every ticked type is always evaluated and counted; [`BatchOptions::stop_after`] limits only how many violations
//! are listed ([`BatchResult::violations`]) – the summary keeps the full count per type and never hides one.

use crate::facts::BoardFacts;
use crate::ruleset::RuleSet;
use crate::violation::{f64_against_limit, mm_pair, mm_text, Severity, Violation, ViolationKind};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use tr_geom::check::{
    check_all, chord_slack, CheckOpts, Finding, FindingKind, GAP_SLACK, WIDTH_SLACK,
};
use tr_model::{
    Board, Coord, Layer, ObjDesc, ObjKind, ObjectId, Point, PolygonId, Rect, RuleKind, RuleType,
    RuleUse, RULE_TYPES,
};

#[derive(Debug, Clone)]
pub struct BatchOptions {
    /// Rule types ticked for the batch check.
    pub types: BTreeSet<RuleType>,
    /// How many violations are listed (0 = all). Counting is never limited.
    pub stop_after: usize,
    /// Report option: polygon pour copper thinner than the polygon's own minimum width.
    pub polygon_necks: bool,
    /// Report option "starved thermals": `Some(percent)` = every polygon is poured again on a scratch copy of the
    /// board (the board itself is not touched) and a thermal relief that keeps less than `percent` % of the spokes
    /// it asks for is reported; a relief without any connected spoke is always reported. Costs one full pour.
    /// `None` = not looked at.
    pub starved_thermals: Option<u32>,
    /// Report option "Report Drilled SMT Pads": every surface-mount pad with a hole is listed (Q-074).
    pub drilled_smt_pads: bool,
    /// Report option "Report Multilayer Pads with 0 size Hole": every through (multilayer) pad without a hole (Q-074).
    pub zero_hole_pads: bool,
    /// Report option "Report Broken Planes": plane copper of a net cut off from the rest of that net's plane on the
    /// same layer while it still holds connections (Q-074). Needs Un-Routed Net ticked, as in the reference.
    pub broken_planes: bool,
    /// Report option "Report Dead Copper larger than": `Some(min area)` in square internal units – pour and plane
    /// islands that touch no other copper of their net from that size on, and every free copper object without a
    /// net (Q-074). Needs Un-Routed Net ticked, as in the reference. `None` = not looked at.
    pub dead_copper: Option<f64>,
    /// Acute Angle: degrees below the limit that still pass. 0 = as measured in the reference tool; the DFM check
    /// gives the rounding of coordinates to the file grid, which turns a drawn 90° into 89.999…°.
    pub angle_tolerance: f64,
    /// Geometry checks on scoped threads (same result).
    pub parallel: bool,
}

/// Rule types this version has a check for.
pub fn checked_types() -> impl Iterator<Item = RuleType> {
    RULE_TYPES
        .iter()
        .filter(|t| t.usage == RuleUse::Checked)
        .map(|t| t.ty.clone())
}

impl Default for BatchOptions {
    /// Every type that has a check, 500 listed violations, polygon necks on, starved thermals off.
    fn default() -> Self {
        BatchOptions {
            types: checked_types().collect(),
            stop_after: 500,
            polygon_necks: true,
            starved_thermals: None,
            drilled_smt_pads: false,
            zero_hole_pads: false,
            broken_planes: false,
            dead_copper: None,
            angle_tolerance: 0.0,
            parallel: true,
        }
    }
}

impl BatchOptions {
    /// The batch check the board itself asks for (its Design Rule Checker options, `Board::drc_options`): the rule
    /// types ticked for Batch among those this version checks, and the board's listing limit. A board without an
    /// options record gets the defaults (every checked type, 500 listed, no starved thermals). The record's
    /// Report Starved Thermal Connections flag and its percentage switch the starved-thermal option on. Polygon
    /// necks have no option in the file and stay on.
    pub fn for_board(board: &Board) -> BatchOptions {
        let o = board.drc_options();
        let mut out = BatchOptions::default();
        if o.in_file() {
            out.types
                .retain(|t| o.ticked(tr_model::DrcList::Batch, t) != Some(false));
            out.stop_after = o.stop_after();
            out.starved_thermals = o
                .flag(tr_model::DrcFlag::ReportStarvedThermals)
                .then(|| o.starved_percent());
            out.drilled_smt_pads = o.flag(tr_model::DrcFlag::ReportDrilledSmtPads);
            out.zero_hole_pads = o.flag(tr_model::DrcFlag::ReportZeroHoleMultilayerPads);
            out.broken_planes = o.flag(tr_model::DrcFlag::ReportBrokenPlanes);
            out.dead_copper = o
                .flag(tr_model::DrcFlag::ReportDeadCopper)
                .then(|| o.dead_copper_min_area());
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeState {
    /// Ticked and evaluated.
    Checked,
    /// The board has enabled rules of the type, a check exists, but the type is not ticked for batch.
    NotTicked,
    /// The board has enabled rules of the type, but this version has no check for it.
    NoCheck,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeSummary {
    pub ty: RuleType,
    pub state: TypeState,
    /// Enabled rules of the type on the board.
    pub rules: usize,
    /// Their names, in priority order (the report names every rule).
    pub rule_names: Vec<String>,
    /// Violations found (all of them, also beyond the listing limit).
    pub count: usize,
}

/// Progress callback argument: the step that starts now (`step` of `steps`).
#[derive(Debug, Clone, Copy)]
pub struct Progress<'a> {
    pub step: usize,
    pub steps: usize,
    pub what: &'a str,
}

#[derive(Debug, Clone, Default)]
pub struct BatchResult {
    /// The listed violations: shorts first, then by rule type, layer and location.
    pub violations: Vec<Violation>,
    /// Number of violations found (≥ `violations.len()`).
    pub total: usize,
    /// One row per rule type that is ticked or has enabled rules on the board, in catalogue order.
    pub summary: Vec<TypeSummary>,
    /// Count per violation kind over ALL found violations (a rule type can hold several kinds).
    pub kinds: BTreeMap<ViolationKind, usize>,
    /// Count per report option (`Polygon neck` …).
    pub report_options: Vec<(String, usize)>,
    /// What the user must know to trust the result: scope errors, rules not evaluated, limits not evaluated.
    pub warnings: Vec<String>,
    /// The run was cancelled: the result is incomplete and must not be shown as a check result.
    pub cancelled: bool,
}

impl BatchResult {
    /// Number of violations of one kind (all found, also beyond the listing limit).
    pub fn count(&self, k: ViolationKind) -> usize {
        self.kinds.get(&k).copied().unwrap_or(0)
    }
    /// `listed 500 of 2 314` style sentence for the summary row.
    pub fn listed_text(&self) -> String {
        if self.violations.len() == self.total {
            format!("{} violations", self.total)
        } else {
            format!(
                "{} violations, listed {} of them",
                self.total,
                self.violations.len()
            )
        }
    }
}

/// The board with every stored pour fill as copper regions (the polygon itself removed) and, for every such
/// region, the polygon it came from.
pub fn poured_board(board: &Board) -> (Board, HashMap<u64, PolygonId>) {
    let mut e = tr_model::BoardBuilder::from_board(board.clone());
    let mut owner = HashMap::new();
    let polys: Vec<_> = board
        .polygons()
        .iter()
        .filter(|p| p.fill.is_some())
        .cloned()
        .collect();
    for p in polys {
        for sh in p.fill.clone().unwrap_or_default() {
            let id = e.add_region(p.layer, sh, tr_model::RegionKind::Copper, p.net);
            owner.insert(id.0, p.id);
        }
        e.remove(p.id);
    }
    (e.build(), owner)
}

/// Board copy used for pouring: every enabled `BoardOutlineClearance` rule whose first scope is a query that names
/// object kinds (`IsPoly`, `IsElectrical` …) and is true for a polygon is given scope `All` – tr-geom resolves the
/// board-edge rule with a net-only context, where such queries cannot be evaluated (without this a pour ignores the
/// board-edge clearance of such a rule). Other rules are unchanged.
pub fn pour_view(board: &Board) -> Board {
    use tr_model::rules::{eval_query, ObjCtx, Scope};
    let fix: Vec<tr_model::rules::Rule> = board
        .rules()
        .iter()
        .filter(|r| r.enabled && matches!(r.kind, RuleKind::BoardOutlineClearance { .. }))
        .filter(|r| match &r.scope1 {
            Scope::Query(q) => {
                let ctx = ObjCtx {
                    net: None,
                    classes: &[],
                    layer: None,
                    component: None,
                    diff_pair: None,
                };
                eval_query(q, &ctx, None).is_none()
                    && eval_query(q, &ctx, Some("Polygon")) == Some(true)
            }
            _ => false,
        })
        .cloned()
        .collect();
    if fix.is_empty() {
        return board.clone();
    }
    let mut b = tr_model::BoardBuilder::from_board(board.clone());
    for r in fix {
        b.remove(r.id);
        b.add_rule(
            &r.name,
            r.priority,
            Scope::All,
            r.scope2.clone(),
            r.kind.clone(),
        );
    }
    b.build()
}

/// One sentence for each pour whose narrow places are not looked for.
pub(crate) fn too_large_pours(board: &Board) -> Vec<String> {
    board
        .polygons()
        .iter()
        .filter(|p| p.fill.as_deref().is_some_and(tr_geom::neck::too_large))
        .map(|p| {
            format!(
                "Polygon {}: larger than 2 m – its narrow places are not checked",
                p.name
            )
        })
        .collect()
}

/// The starved thermal reliefs of `board` (report option, [`BatchOptions::starved_thermals`]): every polygon is
/// poured again by tr-geom on a scratch copy – the stored copper of the board says nothing about spokes – and the
/// reliefs of the fresh pours (and of plane layers) are counted. A relief is listed when it keeps less than
/// `percent` % of its spokes or none at all. The object ids of the findings are the board's own.
pub fn starved_thermal_findings(board: &Board, percent: u32, parallel: bool) -> Vec<Finding> {
    let planes = board.stackup().entries.iter().any(|e| {
        matches!(
            e,
            tr_model::StackEntry::Copper {
                kind: tr_model::CopperKind::Plane,
                ..
            }
        )
    });
    if board.polygons().is_empty() && !planes {
        return Vec::new();
    }
    let view = pour_view(&board.within_reach().0);
    let mut g = tr_geom::model::from_model(&view);
    let rule = tr_geom::model::ModelClearance::new(&view);
    let mut scratch = tr_model::BoardBuilder::from_board(view);
    let mut cache = tr_geom::model::PourCache::new(tr_geom::model::PourCache::RECOMMENDED_TILE);
    cache.pour_all(&mut g, &mut scratch, &rule);
    let opts = CheckOpts {
        thermals: true,
        parallel,
        ..CheckOpts::none()
    };
    check_all(&g, scratch.board(), Some(&cache), &opts)
        .into_iter()
        .filter(|f| f.kind == FindingKind::StarvedThermal)
        .filter(|f| {
            let (connected, expected) = (f.actual.max(0.0), f.required.max(0) as f64);
            connected <= 0.0 || connected * 100.0 < expected * f64::from(percent)
        })
        .collect()
}

/// Copper clearance and board-edge clearance as Tools › Design Rule Check has reported them since R3 (also used by
/// the RefEDA DRC series generator, tr-ui example drc_ladder): the board with every stored pour fill as copper
/// regions, the copper-clearance violations (per-pair rule with evaluated queries, 50 nm tolerance, pour arc
/// resolution for poured copper) and the board-edge violations.
pub fn drc_violations(
    board: &Board,
) -> (
    Board,
    Vec<tr_geom::drc::Violation>,
    Vec<tr_geom::drc::Violation>,
) {
    let board = &*board.bounded().0;
    let (poured, _) = poured_board(board);
    let g = tr_geom::model::from_model(&poured);
    let (v, edge) = clearance_and_edge(board, &poured, &g, true, true, false);
    (poured, v, edge)
}

/// `g` = the geometry of `poured`.
fn clearance_and_edge(
    board: &Board,
    poured: &Board,
    g: &tr_geom::board::GeomBoard,
    clearance: bool,
    edge: bool,
    parallel: bool,
) -> (Vec<tr_geom::drc::Violation>, Vec<tr_geom::drc::Violation>) {
    let b = poured;
    let mut v = Vec::new();
    if clearance {
        let mut rule = tr_geom::model::ModelClearance::new(b);
        // the regions `poured_board` added are poured copper
        let pieces = b.regions().iter().map(|r| r.id);
        if let Some(id) = pieces.filter(|id| board.region(*id).is_none()).min() {
            rule.pour_pieces_from(id.0);
        }
        // tolerance: pour-arc resolution for poured copper, `pair_slack` for other pairs
        let arc_tol = pour_tolerance(board);
        let is_pour = |id: u64| matches!(b.kind_of(ObjectId(id)), Some(ObjKind::Region));
        let all = if parallel {
            tr_geom::drc::check_board_par(g, &rule)
        } else {
            tr_geom::drc::check_board(g, &rule)
        };
        v = all
            .into_iter()
            .filter(|x| {
                // the rule the reference tool applies to THIS pair (queries such as InComponent / IsPad evaluated)
                let need =
                    b.clearance_between(ObjectId(x.a), ObjectId(x.b), Layer::Copper(x.layer));
                let need = kind_table_need(&rule, x, need);
                clearance_violates(b, x, is_pour(x.a) || is_pour(x.b), need, arc_tol)
            })
            .collect();
    }
    let e = if edge {
        tr_geom::model::check_board_edge(g, b)
    } else {
        Vec::new()
    };
    (v, e)
}

/// The clearance a pair needs (Q-439): `Board::clearance_between` knows the base value of a rule only, so on a board
/// whose rules have a clearance matrix the value of the geometry counts, which takes the pair's own cell – a cell
/// above the base value would be lost otherwise.
pub(crate) fn kind_table_need(
    rule: &tr_geom::model::ModelClearance,
    x: &tr_geom::drc::Violation,
    base: Coord,
) -> Coord {
    if rule.has_kind_tables() {
        x.required
    } else {
        base
    }
}

/// Is a copper-clearance finding of the geometry a violation to report? The gap must be short of the rule by more
/// than the tolerance: the pour-arc resolution when a region is involved (`pour`), [`GAP_SLACK`] for other pairs (plus
/// what flattened arcs of `b`'s objects may be off). `need` = `Board::clearance_between` of the pair, or its matrix value
/// ([`kind_table_need`]). One function for the batch and the online check, so both list the
/// same rows for the same board.
pub(crate) fn clearance_violates(
    b: &Board,
    x: &tr_geom::drc::Violation,
    pour: bool,
    need: Coord,
    arc_tol: Coord,
) -> bool {
    let tol = if pour {
        arc_tol
    } else {
        pair_slack(b, x.a, x.b, x.layer)
    };
    x.actual + (tol as f64) < need.min(x.required) as f64
}

/// [`GAP_SLACK`] plus [`chord_slack`] of both objects.
fn pair_slack(b: &Board, x: u64, y: u64, layer: u8) -> Coord {
    GAP_SLACK + chord_slack(b, x, layer) + chord_slack(b, y, layer)
}

/// What turns findings into [`Violation`]s (texts, rule names, jump boxes) – shared by the batch and the online
/// check. `facts` may hold only the rows of the objects asked about ([`BoardFacts::build_for`]) with `rules`
/// compiled for them.
pub(crate) struct Ctx<'a> {
    pub(crate) board: &'a Board,
    pub(crate) facts: &'a BoardFacts<'a>,
    pub(crate) rules: &'a RuleSet,
    /// Region of the poured board → its polygon.
    pub(crate) owner: &'a HashMap<u64, PolygonId>,
    /// Tolerance for stored pour copper (see [`pour_tolerance`]).
    pub(crate) arc_tol: Coord,
}

/// Tolerance for gaps to stored pour copper: the fill in the file is polygonised by the pour's arc resolution, so
/// a gap may read up to that much short of the rule although the reference tool passes it (at least 1 µm).
pub(crate) fn pour_tolerance(board: &Board) -> Coord {
    board
        .polygons()
        .iter()
        .map(|p| p.settings.arc_tolerance)
        .max()
        .unwrap_or(0)
        .max(tr_model::units::um(1.0))
}

fn pt(p: tr_geom::shape::Pt) -> Point {
    Point::new(p.x, p.y)
}

impl Ctx<'_> {
    /// A geometry object id as a board object (pour regions of the poured board map to their polygon); `None` for
    /// the board outline, plane copper and anything else without a board object.
    pub(crate) fn object(&self, id: u64) -> Option<ObjectId> {
        if let Some(p) = self.owner.get(&id) {
            return Some((*p).into());
        }
        self.facts.index_of(ObjectId(id)).map(|_| ObjectId(id))
    }

    pub(crate) fn text(&self, id: u64) -> String {
        if id == tr_geom::model::OUTLINE_ID {
            return "Board outline".into();
        }
        match self.object(id) {
            Some(o) => {
                let d = self.facts.describe(o);
                let net = self
                    .facts
                    .index_of(o)
                    .and_then(|i| self.board.net_name(self.facts.row(i).net));
                match net {
                    Some(n) => format!("{d} ({n})"),
                    None => d,
                }
            }
            None if tr_geom::plane::is_plane_id(id) => "Plane copper".into(),
            None => match self.board.kind_of(ObjectId(id)) {
                Some(ObjKind::Cutout) => "Board cut-out".into(),
                Some(ObjKind::Keepout) => "Keep-out".into(),
                Some(k) => format!("{k:?}"),
                None => "Object".into(),
            },
        }
    }

    pub(crate) fn bbox_of(&self, o: ObjectId) -> Rect {
        if let Some(c) = tr_geom::model::copper_ref(self.board, o) {
            return c.bbox();
        }
        match self.board.kind_of(o) {
            Some(ObjKind::Component) => self
                .board
                .pads_of(tr_model::ComponentId(o.0))
                .fold(Rect::EMPTY, |r, p| r.union(p.bbox())),
            Some(ObjKind::Polygon) => self
                .board
                .polygon(PolygonId(o.0))
                .map_or(Rect::EMPTY, |p| p.outline.bbox()),
            _ => Rect::EMPTY,
        }
    }

    pub(crate) fn layer_text(&self, l: Option<Layer>) -> String {
        l.map(|l| format!(" on {}", self.board.stackup().layer_name(l)))
            .unwrap_or_default()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn violation(
        &self,
        ty: Option<RuleType>,
        detail: ViolationKind,
        layer: Option<Layer>,
        ids: &[u64],
        actual: Option<Coord>,
        required: Option<Coord>,
        at: Point,
        nets: Vec<String>,
        message: String,
    ) -> Violation {
        let objects: Vec<ObjectId> = ids.iter().filter_map(|id| self.object(*id)).collect();
        let object_text = ids.iter().map(|id| self.text(*id)).collect();
        // the rule that applies, by the rule set (pair lookup for two objects of a binary type)
        let rows: Vec<usize> = objects
            .iter()
            .filter_map(|o| self.facts.index_of(*o))
            .collect();
        let found = ty.as_ref().and_then(|t| match rows.as_slice() {
            [a, b] => self.rules.rule_for_pair(t, *a, *b).rule,
            [a] => self.rules.rule_for(t, *a).rule,
            _ => None,
        });
        let mut rule = found.map(|r| r.id);
        let mut rule_name = found.map(|r| r.name.clone()).unwrap_or_default();
        if matches!(
            detail,
            ViolationKind::Clearance
                | ViolationKind::AnnularRing
                | ViolationKind::BoardEdge
                | ViolationKind::HoleToHole
                | ViolationKind::Keepout
        ) && objects
            .iter()
            .any(|o| self.board.kind_of(*o) == Some(ObjKind::Via))
            && !self.board.vias_span_all()
        {
            // These geometry checks skip ExistsOnLayer for every via when a blind/buried via exists.
            // BoardFacts knows each span, so its rule lookup can name a rule the check passed over.
            let descs: Vec<_> = ids
                .iter()
                .filter_map(|id| {
                    // The online facts may omit the keep-out primitive; it still participates in pair scopes.
                    let o = self.object(*id).or_else(|| {
                        let o = ObjectId(*id);
                        self.board.kind_of(o).map(|_| o)
                    })?;
                    Some(ObjDesc::of(self.board, o))
                })
                .collect();
            let applied = descs.first().and_then(|a| {
                if matches!(
                    detail,
                    ViolationKind::AnnularRing
                        | ViolationKind::BoardEdge
                        | ViolationKind::HoleToHole
                ) {
                    // Match each geometry resolver's context: edge checks omit components/diff pairs,
                    // and hole-to-hole checks have no layer context (their marker has a shared layer).
                    let net = self.board.net_name(a.net);
                    let classes: Vec<&str> = a
                        .net
                        .map(|n| self.board.classes_of(n).map(|c| c.name.as_str()).collect())
                        .unwrap_or_default();
                    let diff_pair = a
                        .net
                        .and_then(|n| self.board.diff_pair_of(n))
                        .map(|d| d.name.as_str());
                    let ctx = tr_model::rules::ObjCtx {
                        net,
                        classes: &classes,
                        layer: if detail == ViolationKind::HoleToHole {
                            None
                        } else {
                            layer
                        },
                        component: if detail == ViolationKind::BoardEdge {
                            None
                        } else {
                            a.component
                                .and_then(|id| self.board.component(id))
                                .map(|c| c.designator.as_str())
                        },
                        diff_pair: if detail == ViolationKind::BoardEdge {
                            None
                        } else {
                            diff_pair
                        },
                    };
                    if detail == ViolationKind::HoleToHole {
                        let b = descs.get(1)?;
                        let classes: Vec<&str> = b
                            .net
                            .map(|n| self.board.classes_of(n).map(|c| c.name.as_str()).collect())
                            .unwrap_or_default();
                        let other = tr_model::rules::ObjCtx {
                            net: self.board.net_name(b.net),
                            classes: &classes,
                            layer: None,
                            component: b
                                .component
                                .and_then(|id| self.board.component(id))
                                .map(|c| c.designator.as_str()),
                            diff_pair: b
                                .net
                                .and_then(|n| self.board.diff_pair_of(n))
                                .map(|d| d.name.as_str()),
                        };
                        return self.board.rule_for_kind(
                            |k| matches!(k, RuleKind::HoleToHoleClearance { .. }),
                            (&ctx, Some(a.query_kind())),
                            Some((&other, Some(b.query_kind()))),
                        );
                    }
                    self.board.rule_for_kind(
                        |k| match detail {
                            ViolationKind::BoardEdge => {
                                matches!(k, RuleKind::BoardOutlineClearance { .. })
                            }
                            _ => matches!(k, RuleKind::MinAnnularRing { .. }),
                        },
                        (&ctx, Some(a.query_kind())),
                        None,
                    )
                } else {
                    let mut other = descs.get(1).copied();
                    if detail == ViolationKind::Keepout {
                        // keepout_gap_for treats the primitive as netless and excludes SameNet rules.
                        other.as_mut()?.net = None;
                    }
                    self.board.rule_for_descs(
                        |k| matches!(k, RuleKind::Clearance { .. }),
                        a,
                        other.as_ref(),
                        layer,
                    )
                }
            });
            rule = applied.map(|r| r.id);
            rule_name = applied.map(|r| r.name.clone()).unwrap_or_default();
        }
        // jump target: the objects when the violation is local to them, else the marker (a whole-board object such
        // as a pour must not take the view to its far corner – KB-0058)
        let near = Rect::new(at, at).inflate(tr_model::units::mm(1.0));
        let mut bbox = objects
            .iter()
            .map(|o| self.bbox_of(*o))
            .filter(|r| !r.is_empty())
            .fold(Rect::EMPTY, |r, x| r.union(x));
        let big = tr_model::units::mm(20.0);
        if bbox.is_empty() || bbox.width() > big || bbox.height() > big {
            bbox = near;
        }
        Violation {
            rule_type: ty,
            rule,
            rule_name,
            detail,
            layer,
            objects,
            object_text,
            nets,
            actual,
            required,
            at,
            bbox,
            severity: Severity::Error,
            message,
            line: None,
        }
    }

    fn net_names(&self, nets: &[tr_model::NetId]) -> Vec<String> {
        nets.iter()
            .filter_map(|n| self.board.net_name(Some(*n)))
            .map(str::to_string)
            .collect()
    }

    /// A pair finding of the geometry (clearance, keep-out, board edge, hole to hole).
    pub(crate) fn pair(
        &self,
        ty: RuleType,
        detail: ViolationKind,
        word: &str,
        v: &tr_geom::drc::Violation,
    ) -> Violation {
        let layer = Some(Layer::Copper(v.layer));
        let (a, b) = (self.text(v.a), self.text(v.b));
        let actual = v.actual.round().max(0.0) as Coord;
        let (act_s, req_s) = mm_pair(actual, v.required);
        let message = format!(
            "{word}: {act_s} < {req_s} between {a} and {b}{}",
            self.layer_text(layer)
        );
        let nets = [v.a, v.b]
            .iter()
            .filter_map(|id| self.object(*id))
            .filter_map(|o| self.facts.index_of(o))
            .filter_map(|i| self.board.net_name(self.facts.row(i).net))
            .map(str::to_string)
            .collect();
        self.violation(
            Some(ty),
            detail,
            layer,
            &[v.a, v.b],
            Some(actual),
            Some(v.required),
            pt(v.at),
            nets,
            message,
        )
    }

    /// A finding of tr-geom `check_all` (the kinds this function asks it for).
    pub(crate) fn finding(&self, f: &Finding) -> Option<Violation> {
        let layer = f.layer.map(Layer::Copper);
        let nets = self.net_names(&f.nets);
        let at = pt(f.at);
        let actual = f.actual.round().max(0.0) as Coord;
        let on = self.layer_text(layer);
        let first = f.objs.first().map(|id| self.text(*id)).unwrap_or_default();
        Some(match f.kind {
            FindingKind::Keepout | FindingKind::HoleToHole => {
                let (ty, detail, word) = if f.kind == FindingKind::Keepout {
                    (
                        RuleType::Clearance,
                        ViolationKind::Keepout,
                        "Keep-out clearance",
                    )
                } else {
                    (
                        RuleType::HoleToHoleClearance,
                        ViolationKind::HoleToHole,
                        "Hole To Hole Clearance",
                    )
                };
                if f.kind == FindingKind::Keepout {
                    // same tolerance as copper clearance: pour-arc resolution when a pour is involved, else 50 nm
                    let pour = f
                        .objs
                        .iter()
                        .any(|id| self.board.kind_of(ObjectId(*id)) == Some(ObjKind::Polygon));
                    let tol = if pour {
                        self.arc_tol
                    } else {
                        let other = f.objs.get(1).unwrap_or(&f.objs[0]);
                        pair_slack(self.board, f.objs[0], *other, f.layer.unwrap_or(0))
                    };
                    if f.actual + tol as f64 >= f.required as f64 {
                        return None;
                    }
                }
                let v = tr_geom::drc::Violation {
                    layer: f.layer.unwrap_or(0),
                    a: f.objs[0],
                    b: *f.objs.get(1).unwrap_or(&f.objs[0]),
                    actual: f.actual,
                    required: f.required,
                    at: f.at,
                };
                self.pair(ty, detail, word, &v)
            }
            FindingKind::AnnularRing => {
                let (act_s, req_s) = mm_pair(actual, f.required);
                self.violation(
                    Some(RuleType::MinimumAnnularRing),
                    ViolationKind::AnnularRing,
                    layer,
                    &f.objs,
                    Some(actual),
                    Some(f.required),
                    at,
                    nets,
                    format!("Minimum Annular Ring: {act_s} < {req_s} at {first}{on}"),
                )
            }
            FindingKind::Short => {
                let second = f.objs.get(1).map(|id| self.text(*id)).unwrap_or_default();
                let v = self.violation(
                    Some(RuleType::ShortCircuit),
                    ViolationKind::Short,
                    layer,
                    &f.objs,
                    None,
                    None,
                    at,
                    nets,
                    format!("Short-Circuit: {first} touches {second}{on}"),
                );
                // a Short-Circuit rule that allows the pair
                let allowed = v
                    .rule
                    .and_then(|id| self.board.rules().get(id))
                    .is_some_and(|r| matches!(r.kind, RuleKind::ShortCircuit { allowed: true }));
                if allowed {
                    return None;
                }
                v
            }
            FindingKind::Open => {
                let name = nets.first().cloned().unwrap_or_default();
                // one object per piece; the rule is looked up for the first
                let mut v = self.violation(
                    Some(RuleType::UnRoutedNet),
                    ViolationKind::UnroutedNet,
                    None,
                    &f.objs[..1],
                    None,
                    None,
                    at,
                    nets,
                    format!(
                        "Un-Routed Net: net {name} is in {} pieces that are not connected",
                        f.objs.len()
                    ),
                );
                v.objects = f.objs.iter().filter_map(|id| self.object(*id)).collect();
                v.object_text = f.objs.iter().map(|id| self.text(*id)).collect();
                v.bbox = Rect::new(at, at).inflate(tr_model::units::mm(1.0));
                v
            }
            FindingKind::Width => {
                let sign = if actual < f.required { "<" } else { ">" };
                let (act_s, req_s) = mm_pair(actual, f.required);
                self.violation(
                    Some(RuleType::Width),
                    ViolationKind::Width,
                    layer,
                    &f.objs,
                    Some(actual),
                    Some(f.required),
                    at,
                    nets,
                    format!("Width: {act_s} {sign} {req_s} at {first}{on}"),
                )
            }
            FindingKind::Neck => {
                let (act_s, req_s) = mm_pair(actual, f.required);
                self.violation(
                    None,
                    ViolationKind::Neck,
                    layer,
                    &f.objs,
                    Some(actual),
                    Some(f.required),
                    at,
                    nets,
                    format!("Polygon neck: copper {act_s} wide, minimum {req_s} in {first}{on}"),
                )
            }
            FindingKind::StarvedThermal => {
                // the spokes are those of a fresh pour (see `starved_thermal_findings`) – the text says so
                let pour = match f.objs.get(1) {
                    Some(id) => format!(" to {} when it is poured", self.text(*id)),
                    None => String::new(),
                };
                self.violation(
                    None,
                    ViolationKind::StarvedThermal,
                    layer,
                    &f.objs[..1],
                    None,
                    None,
                    at,
                    nets,
                    format!(
                        "Starved thermal: {} of {} spokes connect {first}{pour}{on}",
                        f.actual as i64, f.required
                    ),
                )
            }
            // clearance and board edge are taken from the poured-board path, not from check_all
            FindingKind::Clearance | FindingKind::BoardEdge => return None,
        })
    }
}

/// The simple scans (spec §4.5): limits that need no geometry beyond the object's own values. Returns the
/// violations and warnings about limits that could not be evaluated.
pub(crate) fn scans(
    c: &Ctx,
    types: &BTreeSet<RuleType>,
    warnings: &mut Vec<String>,
) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut percent_rules: BTreeSet<String> = BTreeSet::new();
    for i in 0..c.facts.len() {
        scan_row(c, types, i, &mut out, &mut percent_rules);
    }
    for name in percent_rules {
        warnings.push(format!(
            "Rule \"{name}\": hole size in percent is checked against the smaller land size of the pad (via \
             diameter) – the reference tool's base for the percentage is UNVERIFIED"
        ));
    }
    out
}

/// The rules of the ticked checks that are passed over for vias: their scope asks for `ExistsOnLayer` and the board has
/// blind or buried vias. Only the checks that ask the board for the rule of a via; the others know its layers.
fn via_scope_warnings(board: &Board, types: &BTreeSet<RuleType>) -> Vec<String> {
    let has = |t: &RuleType| types.contains(t);
    let looks_at_vias = |t: RuleType| match t {
        RuleType::Clearance
        | RuleType::BoardOutlineClearance
        | RuleType::HoleToHoleClearance
        | RuleType::MinimumAnnularRing => has(&t),
        // the mask opening of a via
        RuleType::SolderMaskExpansion => {
            has(&RuleType::MinimumSolderMaskSliver) || has(&RuleType::SilkToSolderMaskClearance)
        }
        _ => false,
    };
    let mut rules: Vec<_> = board
        .rules()
        .iter()
        .filter(|r| r.enabled && looks_at_vias(r.rule_type()))
        // named by `clearance_warnings`: not checked at all
        .filter(|r| {
            !matches!(r.kind, RuleKind::Clearance { .. })
                || r.net_scope != tr_model::NetScope::SameNet
        })
        .filter(|r| {
            board.scope_unknown_for_vias(&r.scope1) || board.scope_unknown_for_vias(&r.scope2)
        })
        .collect();
    rules.sort_by_key(|r| (r.rule_type(), r.priority, r.id));
    let say = |r: &tr_model::Rule| {
        format!(
            "Rule \"{}\": ExistsOnLayer is not evaluated for vias, the board has blind or buried ones",
            r.name
        )
    };
    rules.into_iter().map(say).collect()
}

/// What the copper clearance check leaves out: rules for objects of the same net and rules beyond the number the
/// geometry takes.
fn clearance_warnings(board: &Board) -> Vec<String> {
    use tr_geom::model::MAX_CLEARANCE_RULES;
    let (same, rest): (Vec<_>, Vec<_>) = board
        .rules()
        .iter()
        .filter(|r| r.enabled && matches!(r.kind, RuleKind::Clearance { .. }))
        .partition(|r| r.net_scope == tr_model::NetScope::SameNet);
    let mut out: Vec<String> = same
        .iter()
        .map(|r| {
            format!(
                "Rule \"{}\" is for objects of the same net: not checked in this version",
                r.name
            )
        })
        .collect();
    if rest.len() > MAX_CLEARANCE_RULES {
        out.push(format!(
            "Clearance: {} rules are enabled, only the {MAX_CLEARANCE_RULES} with the highest priority are checked",
            rest.len()
        ));
    }
    out
}

/// The smaller land size of a pad: the smaller side of its top shape (a surface-mount pad: its one shape).
fn pad_land(p: &tr_model::Pad) -> Option<Coord> {
    let shape = match &p.stack {
        tr_model::PadStack::Smd { shape, .. } => shape,
        tr_model::PadStack::Through { top, .. } => top,
    };
    let (hx, hy, _) = shape.half_extent();
    Some(2 * hx.min(hy))
}

/// The two pad report options (Q-074): "Report Drilled SMT Pads" lists every surface-mount pad that has a hole,
/// "Report Multilayer Pads with 0 size Hole" every through (multilayer) pad without a hole (or a 0 size one).
pub(crate) fn pad_hole_options(c: &Ctx, opts: &BatchOptions) -> Vec<Violation> {
    let mut out = Vec::new();
    if !opts.drilled_smt_pads && !opts.zero_hole_pads {
        return out;
    }
    let b = c.board;
    for p in b.pads().iter() {
        let id = tr_model::ObjectId::from(p.id).0;
        let hole = p.hole.as_ref().map(|h| h.diameter).unwrap_or(0);
        let nets: Vec<String> = b.net_name(p.net).map(str::to_string).into_iter().collect();
        match &p.stack {
            tr_model::PadStack::Smd { layer, .. } if opts.drilled_smt_pads && hole > 0 => {
                out.push(c.violation(
                    None,
                    ViolationKind::DrilledSmtPad,
                    Some(*layer),
                    &[id],
                    Some(hole),
                    None,
                    p.position,
                    nets,
                    format!(
                        "Drilled SMT pad: {} has a {} hole",
                        c.text(id),
                        mm_text(hole)
                    ),
                ));
            }
            tr_model::PadStack::Through { .. } if opts.zero_hole_pads && hole == 0 => {
                out.push(c.violation(
                    None,
                    ViolationKind::ZeroHolePad,
                    None,
                    &[id],
                    Some(0),
                    None,
                    p.position,
                    nets,
                    format!("Multilayer pad with 0 size hole: {}", c.text(id)),
                ));
            }
            _ => {}
        }
    }
    out
}

/// The scans of [`scans`] for the object of facts row `i`: its violations are appended to `out` in a fixed order
/// (hole size, via diameter, via hole, un-connected pin – or the one violation of another object kind); names of
/// hole-size rules given in percent (not evaluated) go to `percent_rules`.
pub(crate) fn scan_row(
    c: &Ctx,
    types: &BTreeSet<RuleType>,
    i: usize,
    out: &mut Vec<Violation>,
    percent_rules: &mut BTreeSet<String>,
) {
    let b = c.board;
    let model_rule = |ty: &RuleType, row: usize| {
        c.rules
            .rule_for(ty, row)
            .rule
            .and_then(|r| b.rules().get(r.id))
    };
    let below = |v: Coord, min: Coord| v + WIDTH_SLACK < min;
    let above = |v: Coord, max: Coord| max > 0 && v > max + WIDTH_SLACK;
    let r = c.facts.row(i);
    {
        let id = r.id.0;
        let nets: Vec<String> = b.net_name(r.net).map(str::to_string).into_iter().collect();
        match r.obj_kind {
            ObjKind::Pad | ObjKind::Via => {
                let hole = r.hole.unwrap_or(0);
                let at = match r.obj_kind {
                    ObjKind::Pad => b.pad(tr_model::PadId(id)).map(|p| p.position),
                    _ => b.via(tr_model::ViaId(id)).map(|v| v.position),
                }
                .unwrap_or(Point::ORIGIN);
                if types.contains(&RuleType::HoleSize) && hole > 0 {
                    match model_rule(&RuleType::HoleSize, i).map(|m| (&m.kind, &m.name)) {
                        Some((RuleKind::HoleSize { min, max }, _)) => {
                            let bound = if below(hole, *min) {
                                Some(("<", *min))
                            } else if above(hole, *max) {
                                Some((">", *max))
                            } else {
                                None
                            };
                            if let Some((sign, lim)) = bound {
                                let (hole_s, lim_s) = mm_pair(hole, lim);
                                out.push(c.violation(
                                    Some(RuleType::HoleSize),
                                    ViolationKind::HoleSize,
                                    None,
                                    &[id],
                                    Some(hole),
                                    Some(lim),
                                    at,
                                    nets.clone(),
                                    format!("Hole Size: {hole_s} {sign} {lim_s} at {}", c.text(id)),
                                ));
                            }
                        }
                        Some((RuleKind::HoleSizePercent { min, max }, name)) => {
                            // Q-074: percent of the pad's (via's) smaller land size – the base the reference
                            // tool uses is UNVERIFIED; the warning says so once per rule
                            percent_rules.insert(name.clone());
                            let land = match r.obj_kind {
                                ObjKind::Pad => b.pad(tr_model::PadId(id)).and_then(pad_land),
                                _ => b.via(tr_model::ViaId(id)).map(|v| v.diameter),
                            };
                            if let Some(land) = land.filter(|l| *l > 0) {
                                let pct = hole as f64 * 100.0 / land as f64;
                                let bound = if pct + 1e-6 < *min {
                                    Some(("<", *min))
                                } else if *max > 0.0 && pct > *max + 1e-6 {
                                    Some((">", *max))
                                } else {
                                    None
                                };
                                if let Some((sign, lim)) = bound {
                                    let (pct_s, lim_s) = f64_against_limit(pct, lim, 1, 6);
                                    out.push(c.violation(
                                        Some(RuleType::HoleSize),
                                        ViolationKind::HoleSize,
                                        None,
                                        &[id],
                                        Some(hole),
                                        Some((land as f64 * lim / 100.0).round() as Coord),
                                        at,
                                        nets.clone(),
                                        format!(
                                            "Hole Size: {} = {pct_s} % of the land {} {sign} {lim_s} % at {}",
                                            mm_text(hole),
                                            mm_text(land),
                                            c.text(id)
                                        ),
                                    ));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if r.obj_kind == ObjKind::Via && types.contains(&RuleType::RoutingVias) {
                    if let Some(RuleKind::ViaStyle { diameter, hole: h }) =
                        model_rule(&RuleType::RoutingVias, i).map(|m| &m.kind)
                    {
                        let d = r.via_size.unwrap_or(0);
                        let checks = [
                            ("diameter", d, diameter.min, diameter.max),
                            ("hole", hole, h.min, h.max),
                        ];
                        for (what, v, min, max) in checks {
                            let bound = if below(v, min) {
                                Some(("<", min))
                            } else if above(v, max) {
                                Some((">", max))
                            } else {
                                None
                            };
                            if let Some((sign, lim)) = bound {
                                let (v_s, lim_s) = mm_pair(v, lim);
                                out.push(c.violation(
                                    Some(RuleType::RoutingVias),
                                    ViolationKind::ViaStyle,
                                    None,
                                    &[id],
                                    Some(v),
                                    Some(lim),
                                    at,
                                    nets.clone(),
                                    format!(
                                        "Routing Via Style: {what} {v_s} {sign} {lim_s} at {}",
                                        c.text(id)
                                    ),
                                ));
                            }
                        }
                    }
                }
                // a component pin without a net that no track or arc ends on
                if r.obj_kind == ObjKind::Pad
                    && types.contains(&RuleType::UnConnectedPin)
                    && r.net.is_none()
                    && r.component.is_some()
                    && model_rule(&RuleType::UnConnectedPin, i).is_some()
                {
                    let Some(p) = b.pad(tr_model::PadId(id)) else {
                        return;
                    };
                    let has_copper = p.is_smd() || p.hole.as_ref().is_none_or(|h| h.plated);
                    let bb = p.bbox();
                    let same_layer = |l: Layer| match r.layer {
                        Some(Layer::MultiLayer) => l.is_copper(),
                        pl => pl == Some(l),
                    };
                    let touched = b.tracks().iter().any(|t| {
                        same_layer(t.layer) && (bb.contains(t.start) || bb.contains(t.end))
                    }) || b.arcs().iter().any(|a| {
                        same_layer(a.layer)
                            && (bb.contains(a.point_at(a.start_angle))
                                || bb.contains(a.point_at(a.end_angle)))
                    });
                    if has_copper && !touched {
                        out.push(c.violation(
                            Some(RuleType::UnConnectedPin),
                            ViolationKind::UnconnectedPin,
                            r.layer,
                            &[id],
                            None,
                            None,
                            p.position,
                            Vec::new(),
                            format!("Un-Connected Pin: {} has no net and no track", c.text(id)),
                        ));
                    }
                }
            }
            ObjKind::Track | ObjKind::Arc if types.contains(&RuleType::RoutingLayers) => {
                let Some(Layer::Copper(l)) = r.layer else {
                    return;
                };
                if r.keepout || r.net.is_none() {
                    return;
                }
                if let Some(RuleKind::RoutingLayers { layers }) =
                    model_rule(&RuleType::RoutingLayers, i).map(|m| &m.kind)
                {
                    if !layers.is_empty() && !layers.contains(&l) {
                        let at = c.bbox_of(r.id).center();
                        out.push(c.violation(
                            Some(RuleType::RoutingLayers),
                            ViolationKind::RoutingLayer,
                            r.layer,
                            &[id],
                            None,
                            None,
                            at,
                            nets,
                            format!(
                                "Routing Layers: {} is routed{}, which the rule does not allow",
                                c.text(id),
                                c.layer_text(r.layer)
                            ),
                        ));
                    }
                }
            }
            ObjKind::Component if types.contains(&RuleType::Height) => {
                let Some(comp) = b.component(tr_model::ComponentId(id)) else {
                    return;
                };
                if let Some(RuleKind::Height { height }) =
                    model_rule(&RuleType::Height, i).map(|m| &m.kind)
                {
                    let h = comp.height;
                    let bound = if below(h, height.min) {
                        Some(("<", height.min))
                    } else if above(h, height.max) {
                        Some((">", height.max))
                    } else {
                        None
                    };
                    if let Some((sign, lim)) = bound {
                        let (h_s, lim_s) = mm_pair(h, lim);
                        out.push(c.violation(
                            Some(RuleType::Height),
                            ViolationKind::Height,
                            None,
                            &[id],
                            Some(h),
                            Some(lim),
                            comp.position,
                            Vec::new(),
                            format!("Height: {h_s} {sign} {lim_s} at {}", c.text(id)),
                        ));
                    }
                }
            }
            ObjKind::Polygon if types.contains(&RuleType::ModifiedPolygon) => {
                let Some(p) = b.polygon(PolygonId(id)) else {
                    return;
                };
                if p.fill.is_none() && model_rule(&RuleType::ModifiedPolygon, i).is_some() {
                    out.push(c.violation(
                        Some(RuleType::ModifiedPolygon),
                        ViolationKind::UnpouredPolygon,
                        r.layer,
                        &[id],
                        None,
                        None,
                        p.outline.bbox().center(),
                        nets,
                        format!(
                            "Modified Polygon: {} is not poured{}",
                            c.text(id),
                            c.layer_text(r.layer)
                        ),
                    ));
                }
            }
            _ => {}
        }
    }
}

/// Sort key: shorts first (a short must never drown in other violations – KB-0029), then catalogue order of the
/// rule type, report options last; then layer and location.
pub(crate) fn order_key(v: &Violation) -> (u8, u16, Option<Layer>, Coord, Coord, &str) {
    let ord = match &v.rule_type {
        Some(t) => t.info().map_or(254, |i| i.ordinal as u16),
        None => 255,
    };
    (
        u8::from(v.detail != ViolationKind::Short),
        ord,
        v.layer,
        v.at.x,
        v.at.y,
        v.message.as_str(),
    )
}

/// Run the batch check on `board` (a snapshot: nothing is modified). `cancel` is looked at between the steps (a
/// running geometry step is not interrupted – the caller may simply drop the result); `progress` is called at the
/// start of every step.
pub fn run_batch(
    board: &Board,
    opts: &BatchOptions,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> BatchResult {
    let mut res = BatchResult::default();
    // what a damaged file put outside the coordinate range is left out and said
    let (board, damaged) = board.bounded();
    let board = &*board;
    res.warnings.extend(damaged);
    let steps = 6;
    let mut step = 0;
    let mut next = |what: &str, progress: &mut dyn FnMut(Progress)| -> bool {
        step += 1;
        progress(Progress { step, steps, what });
        cancel.load(Ordering::Relaxed)
    };
    macro_rules! stop_if_cancelled {
        ($what:expr) => {
            if next($what, progress) {
                res.cancelled = true;
                return res;
            }
        };
    }
    let has = |t: RuleType| opts.types.contains(&t);

    stop_if_cancelled!("Design rules");
    let facts = BoardFacts::build(board);
    let rules = RuleSet::compile(&facts);
    let (poured, owner) = poured_board(board);
    let ctx = Ctx {
        board,
        facts: &facts,
        rules: &rules,
        owner: &owner,
        arc_tol: pour_tolerance(board),
    };
    let mut all: Vec<Violation> = Vec::new();

    stop_if_cancelled!("Clearance");
    let (clearance, outline) = (
        has(RuleType::Clearance),
        has(RuleType::BoardOutlineClearance),
    );
    // the geometry of the poured board; the next step makes the one of `board` out of it
    let geometry = (clearance || outline).then(|| tr_geom::model::from_model(&poured));
    let (clr, edge) = geometry.as_ref().map_or_else(Default::default, |g| {
        clearance_and_edge(board, &poured, g, clearance, outline, opts.parallel)
    });
    all.extend(clr.iter().map(|v| {
        ctx.pair(
            RuleType::Clearance,
            ViolationKind::Clearance,
            "Clearance",
            v,
        )
    }));
    all.extend(edge.iter().map(|v| {
        ctx.pair(
            RuleType::BoardOutlineClearance,
            ViolationKind::BoardEdge,
            "Board Outline Clearance",
            v,
        )
    }));

    // the board edge check is not ticked: poured copper past the outline is said anyway
    if !outline {
        res.warnings.extend(crate::past_outline::warning(board));
    }

    stop_if_cancelled!("Connectivity, holes and widths");
    let geo = CheckOpts {
        keepouts: has(RuleType::Clearance),
        hole_to_hole: has(RuleType::HoleToHoleClearance),
        annular_ring: has(RuleType::MinimumAnnularRing),
        shorts: has(RuleType::ShortCircuit),
        opens: has(RuleType::UnRoutedNet),
        widths: has(RuleType::Width),
        necks: opts.polygon_necks,
        parallel: opts.parallel,
        ..CheckOpts::none()
    };
    let any_geo = geo.keepouts
        || geo.hole_to_hole
        || geo.annular_ring
        || geo.shorts
        || geo.opens
        || geo.widths
        || geo.necks;
    if any_geo {
        if geo.necks {
            res.warnings.extend(too_large_pours(board));
        }
        let g = match geometry {
            Some(g) => {
                let regions = owner.keys().map(|id| ObjectId(*id));
                let pours = board.polygons().iter().filter(|p| p.fill.is_some());
                tr_geom::model::with_other_objects(g, board, regions, pours.map(|p| p.id.into()))
            }
            None => tr_geom::model::from_model(board),
        };
        let found = check_all(&g, board, None, &geo);
        all.extend(found.iter().filter_map(|f| ctx.finding(f)));
    }
    if let Some(percent) = opts.starved_thermals {
        let said = board.within_reach().1;
        if !said.is_empty() && !board.polygons().is_empty() {
            res.warnings.push(
                "Starved thermals: only copper up to 0.95 m from the origin is checked".into(),
            );
        }
        let found = starved_thermal_findings(board, percent, opts.parallel);
        all.extend(found.iter().filter_map(|f| ctx.finding(f)));
    }

    stop_if_cancelled!("Object limits");
    all.extend(scans(&ctx, &opts.types, &mut res.warnings));
    res.warnings.extend(via_scope_warnings(board, &opts.types));
    if has(RuleType::Clearance) {
        res.warnings.extend(clearance_warnings(board));
    }
    all.extend(pad_hole_options(&ctx, opts));
    all.extend(crate::copper::copper_options(
        &ctx,
        &poured,
        opts,
        &mut res.warnings,
    ));

    stop_if_cancelled!("Manufacturing, placement and SMT checks");
    all.extend(crate::more::connectivity_family(&ctx, opts));
    all.extend(crate::surface::surface_family(
        &ctx,
        &opts.types,
        &mut res.warnings,
    ));

    stop_if_cancelled!("Summary");
    // per type: count everything, list up to the limit
    let mut counts: BTreeMap<RuleType, usize> = BTreeMap::new();
    let mut options: BTreeMap<String, usize> = BTreeMap::new();
    for v in &all {
        *res.kinds.entry(v.detail).or_default() += 1;
        match &v.rule_type {
            Some(t) => *counts.entry(t.clone()).or_default() += 1,
            None => *options.entry(v.type_name().to_string()).or_default() += 1,
        }
    }
    for info in RULE_TYPES {
        let rule_names: Vec<String> = rules
            .of_type(&info.ty)
            .iter()
            .filter(|r| r.enabled)
            .map(|r| r.name.clone())
            .collect();
        let enabled = rule_names.len();
        let ticked = opts.types.contains(&info.ty);
        let state = match info.usage {
            RuleUse::Checked if ticked => TypeState::Checked,
            RuleUse::Checked if enabled > 0 => TypeState::NotTicked,
            RuleUse::NotYet if enabled > 0 => TypeState::NoCheck,
            _ => continue,
        };
        res.summary.push(TypeSummary {
            ty: info.ty.clone(),
            state,
            rules: enabled,
            rule_names,
            count: counts.get(&info.ty).copied().unwrap_or(0),
        });
    }
    res.report_options = options.into_iter().collect();
    // scope problems of the rules of checked types
    for i in rules.issues() {
        let checked = rules
            .rule(i.rule)
            .is_some_and(|r| r.enabled && opts.types.contains(&r.ty));
        if checked {
            res.warnings.push(i.message.clone());
        }
    }
    // a rule whose limit could not be read from its record was not evaluated: said, never passed over
    for ty in [RuleType::AcuteAngle, RuleType::SmdNeckDown] {
        if !opts.types.contains(&ty) {
            continue;
        }
        for r in rules.of_type(&ty).iter().filter(|r| r.enabled) {
            let kind = board.rules().get(r.id).map(|m| &m.kind);
            if matches!(kind, Some(RuleKind::Other { .. })) {
                res.warnings.push(format!(
                    "{}: rule {} not checked – its limit is missing or cannot be read",
                    ty.display_name(),
                    r.name
                ));
            }
        }
    }
    if opts.types.contains(&RuleType::AcuteAngle) {
        for r in rules.without_a_net(&RuleType::AcuteAngle, &facts) {
            res.warnings.push(format!(
                "Acute Angle: rule {} is not used – its scope selects no net, and this rule type is chosen by net (InNet, InNetClass)",
                r.name
            ));
        }
    }
    for s in &res.summary {
        match s.state {
            TypeState::NotTicked => res.warnings.push(format!(
                "{}: {} rule(s) enabled, but the type is not ticked for the batch check",
                s.ty.display_name(),
                s.rules
            )),
            TypeState::NoCheck => res.warnings.push(format!(
                "{}: {} rule(s) enabled – not checked in this version",
                s.ty.display_name(),
                s.rules
            )),
            TypeState::Checked => {}
        }
    }
    all.sort_by(|a, b| order_key(a).cmp(&order_key(b)));
    res.total = all.len();
    if opts.stop_after > 0 && all.len() > opts.stop_after {
        all.truncate(opts.stop_after);
    }
    res.violations = all;
    res
}
