//! The preview budget of the router sessions (Q-042 spec §7: "preview within 16 ms p95"): every session kind is
//! driven through a scripted cursor path on the dense synthetic board of `tr_route::gen` – with the SAME per-frame
//! functions the board canvas calls ([`BoardSession::frame`], [`drag::update`]) – and the wall times its
//! [`FrameProf`] kept are reported as median / 95th percentile / maximum.
//!
//! Used by the test `tests/route_budget.rs` and by the installed program (`tracetium --route-budget <file>`), so the
//! numbers of the installed-app test come from the release binary the user gets, on both operating systems.
//! The board: `dense_two_layer_board` of 100 × 100 mm (1 mm pitch, 60 % fill, 600 vias, 600 rotated SMD pads, 60
//! junctions and, above y = 80 mm, a hatched copper stripe on both layers made of 12 800 short tracks, like the
//! fill tracks of a poured polygon – the lane's own frame-budget board) with four corridors cleared on the top layer for the copper the sessions need – a routed differential pair (pair and skew tuning), a pair routed by
//! the pair session itself up to a via pair (via pair drag), the pads of an unrouted pair (pair routing) and one long
//! track (length tuning). Everything else of the dense field stays in the way.
use super::{
    drag, BoardSession, DragMode, DragPrefs, Frame, FrameProf, PairPrefs, PairState, RouteSession,
    RouteUiMode, TuneKind, TunePattern, TunePrefs, TuneState,
};
use crate::project::LoadedBoard;
use tr_model::{Coord, Layer, Point};
use tr_route::gen::{dense_two_layer_board, DenseBoardSpec, Rng, MM};

/// The budget of one preview update, in milliseconds (95th percentile).
pub const BUDGET_MS: f64 = 16.0;
/// Updates per session kind (spec §7).
pub const UPDATES: usize = FrameProf::CAPACITY;

const DOC: &str = "Budget.PcbDoc";
/// Corridor centres on the top layer (grid lines of the dense field): routed pair, session-routed pair with its via
/// pair, unrouted pair, single track.
const Y_PAIR: Coord = 36 * MM;
const Y_VIA: Coord = 20 * MM;
const Y_ROUTE: Coord = 52 * MM;
const Y_TUNE: Coord = 68 * MM;
const BANDS: [Coord; 4] = [Y_PAIR, Y_VIA, Y_ROUTE, Y_TUNE];
/// Half height of a corridor (three grid lines) and of the strips its vias and pads are taken from.
const BAND: Coord = 16 * MM / 10;
const BAND_VIAS: Coord = 22 * MM / 10;
const BAND_PADS: Coord = 3 * MM;
/// Where the session-routed pair gets its via pair (bottom-layer tracks are cleared around it).
const X_VIA: Coord = 30 * MM;

/// Where the hatched stripe starts (the dense field ends 1 mm below).
const Y_STRIPE: Coord = 80 * MM;

/// The dense field.
fn spec() -> DenseBoardSpec {
    DenseBoardSpec {
        size: 100 * MM,
        pitch: MM,
        fill_percent: 60,
        vias: 600,
        pads: 600,
        junctions: 60,
        seed: 11,
        ..DenseBoardSpec::default()
    }
}

/// The numbers of one session kind.
#[derive(Debug, Clone, PartialEq)]
pub struct BudgetRow {
    /// `route`, `pair route`, `drag segment`, `drag via pair`, `tune`, `pair tune`, `skew`.
    pub kind: &'static str,
    /// Timed preview updates.
    pub updates: usize,
    /// How many of the scripted cursors gave a preview that changes the board (the session did real work).
    pub with_preview: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

impl BudgetRow {
    fn of(kind: &'static str, prof: &FrameProf, with_preview: usize) -> BudgetRow {
        let (p50_ms, p95_ms, max_ms) = prof.summary_ms().unwrap_or((0.0, 0.0, 0.0));
        BudgetRow {
            kind,
            updates: prof.len(),
            with_preview,
            p50_ms,
            p95_ms,
            max_ms,
        }
    }

    /// The row keeps the budget: all its updates were made and their 95th percentile is under [`BUDGET_MS`].
    pub fn ok(&self, updates: usize) -> bool {
        self.updates >= updates && self.p95_ms < BUDGET_MS
    }
}

/// The whole measurement.
#[derive(Debug, Clone, PartialEq)]
pub struct Budget {
    /// Router items of the board (tracks, vias, pads, outline pieces).
    pub items: usize,
    /// One import of the board into the router world, in milliseconds (once per edit – outside the preview budget).
    pub import_ms: f64,
    pub rows: Vec<BudgetRow>,
}

impl Budget {
    /// Every kind made `updates` updates within the budget.
    pub fn ok(&self, updates: usize) -> bool {
        self.rows.len() == 7 && self.rows.iter().all(|r| r.ok(updates))
    }

    /// The report the installed-app test reads (`tracetium --route-budget <file>`).
    pub fn to_json(&self, updates: usize) -> String {
        let rows: Vec<String> = self
            .rows
            .iter()
            .map(|r| {
                format!(
                    "{{\"kind\":{:?},\"updates\":{},\"with_preview\":{},\"p50_ms\":{:.3},\"p95_ms\":{:.3},\"max_ms\":{:.3},\"ok\":{}}}",
                    r.kind,
                    r.updates,
                    r.with_preview,
                    r.p50_ms,
                    r.p95_ms,
                    r.max_ms,
                    r.ok(updates)
                )
            })
            .collect();
        format!(
            "{{\"budget_ms\":{BUDGET_MS:.1},\"updates_per_kind\":{updates},\"board\":{{\"items\":{},\"import_ms\":{:.2}}},\"ok\":{},\"rows\":[{}]}}\n",
            self.items,
            self.import_ms,
            self.ok(updates),
            rows.join(",")
        )
    }

    /// One line per kind, for test output and logs.
    pub fn lines(&self) -> Vec<String> {
        let mut v = vec![format!(
            "router preview budget {BUDGET_MS:.0} ms p95 – dense board: {} items, import {:.1} ms",
            self.items, self.import_ms
        )];
        v.extend(self.rows.iter().map(|r| {
            format!(
                "{:<14} {:>4} updates ({:>3} with a preview)  p50 {:>7.3} ms  p95 {:>7.3} ms  max {:>7.3} ms",
                r.kind, r.updates, r.with_preview, r.p50_ms, r.p95_ms, r.max_ms
            )
        }));
        v
    }
}

fn pitch(board: &tr_model::Board) -> Coord {
    board.defaults().width.preferred + board.defaults().clearance
}

/// The board of the measurement (see the module text).
pub fn board() -> tr_model::Board {
    let dense = dense_two_layer_board(&spec());
    // a y range reaches into a corridor widened to `half`
    let in_band =
        |lo: Coord, hi: Coord, half: Coord| BANDS.iter().any(|c| lo <= c + half && hi >= c - half);
    let mut b = tr_model::BoardBuilder::from_board(dense.clone());
    for t in dense.tracks().iter() {
        let top = t.layer == Layer::Copper(0);
        let (lo, hi) = (t.start.y.min(t.end.y), t.start.y.max(t.end.y));
        // top layer: the corridors; bottom layer: the tracks that pass under the via pair
        let under_vias = !top
            && (t.start.x.min(t.end.x) <= X_VIA + 2 * MM
                && t.start.x.max(t.end.x) >= X_VIA - 2 * MM)
            && lo <= Y_VIA + 2 * MM
            && hi >= Y_VIA - 2 * MM;
        if (top && in_band(lo, hi, BAND)) || under_vias || hi >= Y_STRIPE - MM {
            b.remove(t.id);
        }
    }
    for v in dense.vias().iter() {
        if in_band(v.position.y, v.position.y, BAND_VIAS) || v.position.y >= Y_STRIPE - MM {
            b.remove(v.id);
        }
    }
    for pd in dense.pads().iter() {
        let near_vias =
            (pd.position.x - X_VIA).abs() <= 3 * MM && (pd.position.y - Y_VIA).abs() <= BAND_PADS;
        let top = matches!(&pd.stack, tr_model::PadStack::Smd { layer, .. } if *layer == Layer::Copper(0));
        if (top && in_band(pd.position.y, pd.position.y, BAND_PADS))
            || near_vias
            || pd.position.y >= Y_STRIPE - 3 * MM
        {
            b.remove(pd.id);
        }
    }
    // the hatched stripe: 80 rows of 80 short tracks on each layer
    let gnd = b.net("GND");
    for layer in 0..2u8 {
        for row in 0..80 {
            let y = Y_STRIPE + row * MM / 4;
            for col in 0..80 {
                let x = col * MM * 5 / 4;
                b.add_track(
                    Layer::Copper(layer),
                    Point::new(x, y),
                    Point::new(x + MM * 5 / 4, y),
                    MM / 8,
                    Some(gnd),
                );
            }
        }
    }
    let p = pitch(&dense);
    let w = dense.defaults().width.preferred;
    let top = Layer::Copper(0);
    let pad = || tr_model::PadShape::rect(w, w);
    // a routed pair, the positive member 1 mm longer (skew tuning has something to do)
    let (dp_p, dp_n) = (b.net("DP_P"), b.net("DP_N"));
    b.add_diff_pair("DP", dp_p, dp_n);
    let (yp, yn) = (Y_PAIR + p / 2, Y_PAIR + p / 2 - p);
    b.add_smd_pad(None, "1", Point::new(3 * MM, yp), top, pad(), Some(dp_p));
    b.add_smd_pad(None, "2", Point::new(4 * MM, yn), top, pad(), Some(dp_n));
    b.add_smd_pad(None, "3", Point::new(60 * MM, yp), top, pad(), Some(dp_p));
    b.add_smd_pad(None, "4", Point::new(60 * MM, yn), top, pad(), Some(dp_n));
    b.add_track(
        top,
        Point::new(3 * MM, yp),
        Point::new(60 * MM, yp),
        w,
        Some(dp_p),
    );
    b.add_track(
        top,
        Point::new(4 * MM, yn),
        Point::new(60 * MM, yn),
        w,
        Some(dp_n),
    );
    // two pairs with pads only: one is routed up to a via pair by the pair session (see `route_via_pair`), the
    // other is the pair-routing measurement itself
    for (name, y) in [("DQ", Y_VIA), ("DR", Y_ROUTE)] {
        let (np, nn) = (b.net(&format!("{name}_P")), b.net(&format!("{name}_N")));
        b.add_diff_pair(name, np, nn);
        b.add_smd_pad(
            None,
            "1",
            Point::new(4 * MM, y + p / 2),
            top,
            pad(),
            Some(np),
        );
        b.add_smd_pad(
            None,
            "2",
            Point::new(4 * MM, y + p / 2 - p),
            top,
            pad(),
            Some(nn),
        );
    }
    // one long track for length tuning
    let tune = b.net("TUNE");
    b.add_smd_pad(
        None,
        "1",
        Point::new(4 * MM, Y_TUNE),
        top,
        pad(),
        Some(tune),
    );
    b.add_smd_pad(
        None,
        "2",
        Point::new(80 * MM, Y_TUNE),
        top,
        pad(),
        Some(tune),
    );
    b.add_track(
        top,
        Point::new(4 * MM, Y_TUNE),
        Point::new(80 * MM, Y_TUNE),
        w,
        Some(tune),
    );
    b.build()
}

fn loaded(board: tr_model::Board) -> LoadedBoard {
    let scene = tr_render::board::build_scene(&board);
    let ed = tr_edit::BoardEditor::new(board);
    LoadedBoard {
        scene_rev: ed.revision,
        modified_pours: Default::default(),
        cutout_watch: Default::default(),
        ghost: Vec::new(),
        ghost_meshes: Vec::new(),
        cursor_info: Default::default(),
        route_sizes: Default::default(),
        ed,
        scene,
        stats: Default::default(),
    }
}

/// A frame of the board canvas with the pointer at `at` on the top layer and no key pressed.
fn frame(at: Point) -> Frame {
    Frame {
        cursor: Some(at),
        raw: Some(at),
        click: false,
        esc: false,
        star: false,
        layer_wheel: 0,
        layer: Layer::Copper(0),
        tol: MM / 10,
        next_mode: false,
        next_corner: false,
        toggle_hud: false,
        shortcuts: false,
        toggle_lookahead: false,
        toggle_loops: false,
        toggle_follow: false,
        lookahead: false,
        back: false,
        flip: false,
        radius_steps: 0,
        pair: PairPrefs::default(),
        routing: crate::route::RoutePrefs::default(),
        amp_steps: 0,
        space_steps: 0,
        miter_steps: 0,
        toggle_gauge: false,
        width_next: false,
        via_next: false,
        pair_next: false,
        toggle_boundary: false,
    }
}

fn click(at: Point) -> Frame {
    Frame {
        click: true,
        ..frame(at)
    }
}

fn esc() -> Frame {
    Frame {
        cursor: None,
        raw: None,
        esc: true,
        ..frame(Point::new(0, 0))
    }
}

/// Route pair DQ from its pads along its corridor and drop a via pair at [`X_VIA`] with the pair session (`*`), so
/// the via pair drag works on copper the program itself made. `false` = the session could not place it.
fn route_via_pair(lb: &mut LoadedBoard) -> bool {
    let p = pitch(lb.board());
    let vias_before = lb.board().vias().len();
    let mut slot: Option<PairState> = None;
    let mut s = BoardSession::PairRoute(&mut slot);
    s.frame(DOC, lb, &click(Point::new(4 * MM, Y_VIA + p / 2)));
    let end = Point::new(X_VIA, Y_VIA);
    s.frame(DOC, lb, &frame(end));
    s.frame(
        DOC,
        lb,
        &Frame {
            star: true,
            ..frame(end)
        },
    );
    s.frame(DOC, lb, &esc());
    s.frame(DOC, lb, &esc());
    lb.board().vias().len() == vias_before + 2
}

fn route(lb: &mut LoadedBoard, updates: usize) -> BudgetRow {
    let spec = spec();
    let lines = spec.size / spec.pitch;
    let mut rng = Rng::new(42);
    let mut slot: Option<RouteSession> = None;
    let mut with_preview = 0;
    let mut legs = 0;
    while slot.as_ref().map_or(0, |s| s.prof.len()) < updates && legs < updates {
        legs += 1;
        // a free spot between the grid lines of the dense field
        let s0 = Point::new(
            rng.range(2, lines - 2) * spec.pitch + spec.pitch / 2,
            rng.range(2, lines - 2) * spec.pitch + spec.pitch / 2,
        );
        let mut s = BoardSession::Route(&mut slot);
        s.frame(DOC, lb, &click(s0));
        if let BoardSession::Route(slot) = &mut s {
            if let Some(rs) = slot.as_mut() {
                // every second head in Push mode
                rs.mode = if legs % 2 == 0 {
                    RouteUiMode::Push
                } else {
                    RouteUiMode::Walkaround
                };
            }
        }
        for _ in 0..24 {
            // anywhere within 12 mm: a dozen grid lines of the dense field lie between
            let c = Point::new(
                s0.x + rng.range(-12 * MM, 12 * MM),
                s0.y + rng.range(-12 * MM, 12 * MM),
            );
            s.frame(DOC, lb, &frame(c));
            if let BoardSession::Route(slot) = &s {
                let rs = slot.as_ref();
                with_preview += usize::from(rs.is_some_and(|r| !r.preview.is_empty()));
                if rs.is_some_and(|r| r.prof.len() >= updates) {
                    break;
                }
            }
        }
        // Esc drops the head; the session (and its timings) stays
        s.frame(DOC, lb, &esc());
    }
    let prof = slot.map(|s| s.prof).unwrap_or_default();
    BudgetRow::of("route", &prof, with_preview)
}

fn pair_route(lb: &mut LoadedBoard, updates: usize) -> BudgetRow {
    let p = pitch(lb.board());
    let mut rng = Rng::new(43);
    let mut slot: Option<PairState> = None;
    let mut s = BoardSession::PairRoute(&mut slot);
    s.frame(DOC, lb, &click(Point::new(4 * MM, Y_ROUTE + p / 2)));
    let mut with_preview = 0;
    for k in 0..updates {
        // along the corridor and out of it into the dense field; every second hundred with arc corners
        let x = 6 * MM + (60 * MM) * (k as Coord % 150) / 150;
        let c = Point::new(x, Y_ROUTE + rng.range(-3 * MM, 3 * MM));
        let mut f = frame(c);
        f.pair.arcs = (k / 100) % 2 == 1;
        s.frame(DOC, lb, &f);
        if let BoardSession::PairRoute(slot) = &s {
            with_preview += usize::from(slot.as_ref().is_some_and(|r| !r.preview.is_empty()));
        }
    }
    let prof = slot.map(|s| s.prof).unwrap_or_default();
    BudgetRow::of("pair route", &prof, with_preview)
}

fn drag_segment(lb: &LoadedBoard, updates: usize) -> BudgetRow {
    let prefs = DragPrefs {
        mode: DragMode::Push,
        ..DragPrefs::default()
    };
    // long horizontal tracks of the dense field, spread over the board
    let tracks: Vec<(tr_model::ObjectId, Point)> = lb
        .board()
        .tracks()
        .iter()
        .filter(|t| {
            t.layer == Layer::Copper(0)
                && t.start.y == t.end.y
                && (t.end.x - t.start.x).abs() >= 4 * MM
                && BANDS.iter().all(|c| (t.start.y - c).abs() > 4 * MM)
        })
        .map(|t| {
            (
                tr_model::ObjectId::from(t.id),
                Point::new((t.start.x + t.end.x) / 2, t.start.y),
            )
        })
        .collect();
    let mut prof = FrameProf::default();
    let mut with_preview = 0;
    let per = 50;
    let want = updates.div_ceil(per);
    let step = (tracks.len() / want.max(1)).max(1);
    for (id, mid) in tracks.iter().step_by(step) {
        if prof.len() >= updates {
            break;
        }
        let Some(mut ds) = drag::begin(DOC, lb, *id, *mid, &prefs) else {
            continue;
        };
        for k in 0..per {
            // up over three neighbours, back and down the same way
            let tri = |k: Coord| -> Coord {
                let q = k % 50;
                if q < 13 {
                    q
                } else if q < 38 {
                    25 - q
                } else {
                    q - 50
                }
            };
            let c = Point::new(mid.x, mid.y + tri(k as Coord) * MM / 5);
            drag::update(&mut ds, lb, c, &prefs);
            with_preview += usize::from(ds.moves());
        }
        prof.merge(&ds.prof, updates);
    }
    BudgetRow::of("drag segment", &prof, with_preview)
}

fn drag_via_pair(lb: &LoadedBoard, updates: usize) -> BudgetRow {
    let prefs = DragPrefs {
        mode: DragMode::Push,
        ..DragPrefs::default()
    };
    let board = lb.board();
    let via = board.net_by_name("DQ_P").map(|n| n.id).and_then(|n| {
        board
            .vias()
            .iter()
            .find(|v| v.net == Some(n))
            .map(|v| (tr_model::ObjectId::from(v.id), v.position))
    });
    let mut prof = FrameProf::default();
    let mut with_preview = 0;
    if let Some((id, at)) = via {
        if let Some(mut ds) = drag::begin(DOC, lb, id, at, &prefs)
            .filter(|d| matches!(d.target, tr_route::drag::DragTarget::PairVia { .. }))
        {
            let mut rng = Rng::new(44);
            for _ in 0..updates {
                let c = Point::new(
                    at.x + rng.range(-3 * MM, 3 * MM),
                    at.y + rng.range(-2 * MM, 2 * MM),
                );
                drag::update(&mut ds, lb, c, &prefs);
                with_preview += usize::from(ds.moves());
            }
            prof.merge(&ds.prof, updates);
        }
    }
    BudgetRow::of("drag via pair", &prof, with_preview)
}

/// One of the three tuning commands: pick the track at `pick`, ask for `extra_mm` more than it has (the pattern has
/// to grow as far as the corridor lets it), sweep the cursor along it.
fn tune(
    lb: &mut LoadedBoard,
    updates: usize,
    kind: TuneKind,
    name: &'static str,
    pick: Point,
    sweep: Coord,
    extra_mm: f64,
) -> BudgetRow {
    let mut prefs = TunePrefs::default();
    let mut slot: Option<TuneState> = None;
    let mut rng = Rng::new(45);
    let mut with_preview = 0;
    {
        let mut s = BoardSession::Tune(&mut slot, &mut prefs, kind);
        s.frame(DOC, lb, &click(pick));
    }
    if let Some(ts) = slot.as_mut() {
        ts.target_mm += extra_mm;
        ts.manual_set = true;
    }
    for k in 0..updates {
        // every second hundred with the other pattern, every third with arc corners
        prefs.pattern = TunePattern::ALL[(k / 100) % 2];
        prefs.arcs = (k / 100) % 3 == 2;
        let c = Point::new(
            pick.x + sweep * (k as Coord % 200) / 200,
            pick.y + rng.range(-MM, MM),
        );
        let mut s = BoardSession::Tune(&mut slot, &mut prefs, kind);
        s.frame(DOC, lb, &frame(c));
        with_preview += usize::from(slot.as_ref().is_some_and(|t| !t.preview.is_empty()));
    }
    let prof = slot.map(|s| s.prof).unwrap_or_default();
    BudgetRow::of(name, &prof, with_preview)
}

/// Run the measurement: `updates` preview updates per session kind (the spec's number is [`UPDATES`]).
pub fn run(updates: usize) -> Budget {
    let updates = updates.clamp(1, FrameProf::CAPACITY);
    let board = board();
    let t0 = std::time::Instant::now();
    let world = tr_route::model::import(&board);
    let import_ms = t0.elapsed().as_secs_f64() * 1e3;
    let items = world.iter().count();
    drop(world);
    let mut lb = loaded(board);
    let via_pair = route_via_pair(&mut lb);
    let p = pitch(lb.board());
    let mut rows = vec![route(&mut lb, updates), pair_route(&mut lb, updates)];
    rows.push(drag_segment(&lb, updates));
    rows.push(if via_pair {
        drag_via_pair(&lb, updates)
    } else {
        BudgetRow::of("drag via pair", &FrameProf::default(), 0)
    });
    rows.push(tune(
        &mut lb,
        updates,
        TuneKind::Net,
        "tune",
        Point::new(8 * MM, Y_TUNE),
        60 * MM,
        20.0,
    ));
    rows.push(tune(
        &mut lb,
        updates,
        TuneKind::Pair,
        "pair tune",
        Point::new(8 * MM, Y_PAIR + p / 2),
        44 * MM,
        10.0,
    ));
    rows.push(tune(
        &mut lb,
        updates,
        TuneKind::Skew,
        "skew",
        Point::new(8 * MM, Y_PAIR + p / 2),
        44 * MM,
        0.0,
    ));
    Budget {
        items,
        import_ms,
        rows,
    }
}
