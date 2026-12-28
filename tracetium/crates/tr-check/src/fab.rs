//! Manufacturability check of fabrication FILES (QUEUE Q-151): a folder of Gerber layer files, Excellon drill files
//! and an optional Gerber job file is read back ([`tr_io_gerber`]) into a board ([`read_fab`]) and that board goes
//! through the same check as a design ([`crate::dfm::run`]). What the maker receives is what is checked: the copper
//! as written (pour holes, plane clearances and thermal gaps cut by clear objects), the drilled holes, the mask
//! openings and the legend.
//!
//! How files become a board:
//! - layers by `%TF.FileFunction` (copper `L<n>`, solder mask, legend, profile; paste and the rest are not used),
//!   or by the Gerber job file or the file name when a file has none ([`crate::fab_view_data`]);
//! - nets from the X2 `.N` attributes; files without them get nets from touching copper (one net per connected
//!   piece of copper);
//! - a plated hole with flashes on its layers = a via (`ViaDrill` / `ViaPad`) or a through pad, a non-plated hole =
//!   a pad without plating, every other copper flash = a surface pad; pad names / designators from `.P`;
//! - draws with a round aperture = tracks and arcs; regions (with every clear object cut out, in file order) =
//!   copper regions of their net;
//! - the mask opening of a pad / via = the mask flash at its centre (its growth over the pad = the expansion);
//!   no opening = tented;
//! - the board outline and cut-outs = the closed loops of the profile file.
//!
//! Clean room: own design on the public format specifications.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::dfm::{CheckState, DfmCheck, DfmResult, Profile};
use crate::fab_view_data::{
    drop_far_objects, load_fab_dir, read_fab_set, FabContent, FabFile, FabFunction, FabSet,
    FunctionSource, NEGATIVE,
};
use tr_geom::boolean::{self, Shapes, IP};
use tr_io_gerber::{read_gerber, Aperture, DrillFile, DrillHit, GObj, GShape, Image, Template};
use tr_model::bounds::reachable;
use tr_model::{
    units, ArcEdge, Board, BoardBuilder, ComponentId, Contour, Coord, Expansion, Hole, HoleKind,
    Layer, NetId, PadShape, PadShapeKind, Point, RegionKind, Shape, Side, Vertex,
};

/// Chord tolerance of polygons built from apertures and arcs (1 µm).
const TOL: Coord = units::UNITS_PER_UM;

/// What a file of the folder was read as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FabFileUse {
    pub name: String,
    /// "Copper L1", "Solder mask top", "Drill plated L1–L4", "Gerber job", "not used: paste" …
    pub what: String,
}

/// A board read from fabrication files.
#[derive(Debug, Clone)]
pub struct FabBoard {
    pub board: Board,
    /// What the user must know about the reading (constructs not read, guesses made); shown as notes of the result.
    pub notes: Vec<String>,
    pub files: Vec<FabFileUse>,
    /// The copper layers carried no net attributes: nets come from touching copper.
    pub nets_from_copper: bool,
}

/// A drilled hole read from a drill file.
#[derive(Debug, Clone)]
struct HoleRec {
    at: Point,
    dia: Coord,
    plated: bool,
    /// copper indices, 0-based inclusive
    span: (u8, u8),
    via: Option<bool>,
    /// slot: length (end to end) and rotation in degrees
    slot: Option<(Coord, f64)>,
}

/// A copper flash waiting to become a pad or via.
#[derive(Debug, Clone)]
struct FlashRec {
    layer: u8,
    at: Point,
    ap: Aperture,
    net: Option<String>,
    pad: Option<(String, String)>,
    function: Option<String>,
    used: bool,
}

/// Read the fabrication files of `dir` (not recursive).
pub fn read_fab_dir(dir: &Path, default_thickness: Coord) -> Result<FabBoard, String> {
    read_fab(&load_fab_dir(dir)?, default_thickness)
}

/// Read fabrication files (name, bytes) into a board. `default_thickness` is used when no Gerber job file states
/// the board thickness. Fails when no copper layer is found.
pub fn read_fab(files: &[(String, Vec<u8>)], default_thickness: Coord) -> Result<FabBoard, String> {
    build_fab_board(&read_fab_set(files), default_thickness)
}

/// Build the board of a read set, with the functions its files have now. `default_thickness` and errors as
/// [`read_fab`].
pub fn build_fab_board(set: &FabSet, default_thickness: Coord) -> Result<FabBoard, String> {
    let n = set.copper_count();
    let mut notes: Vec<String> = Vec::new();
    let mut layers: Vec<(FabFunction, &Image)> = Vec::new();
    let mut drills: Vec<(&FabFile, &DrillFile)> = Vec::new();
    for f in &set.files {
        let unused = f.unused_reason();
        if unused.is_none() || unused == Some(NEGATIVE) {
            notes.extend(f.notes.iter().map(|l| format!("{}: {l}", f.name)));
        }
        if unused == Some(NEGATIVE) {
            notes.push(format!(
                "{}: a negative layer is not read (its copper is not checked)",
                f.name
            ));
        }
        match &f.content {
            FabContent::Gerber(img) if unused.is_none() => {
                let function = match f.function {
                    FabFunction::CopperBottom => FabFunction::Copper(n.saturating_sub(1)),
                    other => other,
                };
                layers.push((function, img));
            }
            FabContent::Drill(d) => drills.push((f, d)),
            _ => {}
        }
    }
    if !layers
        .iter()
        .any(|(r, _)| matches!(r, FabFunction::Copper(_)))
    {
        return Err("no copper layer among the files (Gerber files with a copper file function or the extensions .gtl / .gbl / .g<n>)".into());
    }
    let thick = match set.thickness {
        Some(t) if t > 0 => t,
        _ => {
            notes.push(format!(
                "No Gerber job file states the board thickness: {} assumed (hole aspect ratio)",
                crate::violation::mm_text(default_thickness)
            ));
            default_thickness
        }
    };
    let mut b = BoardBuilder::new(n, thick);
    b.name("fabrication files");

    // nets
    let mut nets: HashMap<String, NetId> = HashMap::new();
    let mut net_of = |b: &mut BoardBuilder, name: &Option<String>| -> Option<NetId> {
        let s = name.as_deref().filter(|s| !s.is_empty())?;
        Some(*nets.entry(s.to_string()).or_insert_with(|| b.net(s)))
    };
    let has_nets = layers
        .iter()
        .any(|(r, i)| matches!(r, FabFunction::Copper(_)) && i.has_nets);

    // board outline
    let profile: Vec<&Image> = layers
        .iter()
        .filter(|(r, _)| *r == FabFunction::Profile)
        .map(|(_, i)| *i)
        .collect();
    let mut loops = Vec::new();
    for img in &profile {
        loops.extend(outline_loops(img, &mut notes));
    }
    loops.sort_by(|a, c| c.signed_area().abs().total_cmp(&a.signed_area().abs()));
    let mut have_outline = false;
    if let Some(first) = loops.first() {
        b.outline(first.clone());
        for c in &loops[1..] {
            b.add_cutout(c.clone());
        }
        have_outline = true;
    } else {
        notes.push("No board outline among the files (a profile file with closed loops): copper to the board edge is not checked".into());
    }

    // holes
    let mut holes: Vec<HoleRec> = Vec::new();
    let mut unknown_holes = 0usize;
    for (f, d) in &drills {
        let FabFunction::Drill { plated, span } = f.function else {
            continue;
        };
        if f.source == FunctionSource::Name {
            notes.push(format!(
                "{}: no file function – read as {}",
                f.name,
                if plated { "plated" } else { "non-plated" }
            ));
        }
        let span = FabSet::drill_layers(span, n);
        let before = unknown_holes;
        for h in &d.hits {
            let Some((tool, dia)) = d.tools.get(&h.tool()).and_then(|t| Some((t, t.diameter?)))
            else {
                unknown_holes += 1;
                continue;
            };
            let via = tool.function.as_deref().map(|f| f.ends_with("ViaDrill"));
            match h {
                DrillHit::Drill { at, .. } => holes.push(HoleRec {
                    at: *at,
                    dia,
                    plated,
                    span,
                    via,
                    slot: None,
                }),
                DrillHit::Slot { a, b: e, .. } => {
                    let (dx, dy) = ((e.x - a.x) as f64, (e.y - a.y) as f64);
                    let len = (dx * dx + dy * dy).sqrt().round() as Coord + dia;
                    let rot = dy.atan2(dx).to_degrees();
                    let mid = Point::new((a.x + e.x) / 2, (a.y + e.y) / 2);
                    holes.push(HoleRec {
                        at: mid,
                        dia,
                        plated,
                        span,
                        via,
                        slot: Some((len, rot)),
                    });
                }
            }
        }
        if unknown_holes > before {
            notes.push(format!(
                "{}: {} hole(s) with unknown tool diameter skipped in DFM drill checks",
                f.name,
                unknown_holes - before
            ));
        }
    }
    if drills.is_empty() {
        notes.push("No drill file among the files: holes, annular rings and hole aspect ratio are not checked".into());
    }

    // copper layers: tracks, arcs, regions; flashes collected
    let mut flashes: Vec<FlashRec> = Vec::new();
    let mut odd_draws = 0usize;
    for (role, img) in &layers {
        let FabFunction::Copper(i) = *role else {
            continue;
        };
        let layer = Layer::Copper(i);
        let mut areas = Areas::default();
        for o in &img.objects {
            if !o.dark {
                areas.cut(&obj_polys(img, o, TOL));
                continue;
            }
            let net = net_of(&mut b, &o.net);
            match &o.shape {
                GShape::Flash { ap, at } => flashes.push(FlashRec {
                    layer: i,
                    at: *at,
                    ap: img.apertures[ap].clone(),
                    net: o.net.clone(),
                    pad: o.pad.clone(),
                    function: o.function.clone(),
                    used: false,
                }),
                GShape::Line { ap, a, b: e } => match img.apertures[ap].circle_d() {
                    Some(d) => {
                        b.add_track(layer, *a, *e, d, net);
                    }
                    None => {
                        odd_draws += 1;
                        areas.add(net, obj_polys(img, o, TOL));
                    }
                },
                GShape::Arc {
                    ap,
                    start,
                    end,
                    center,
                    ccw,
                } => match img.apertures[ap].circle_d() {
                    Some(d) => add_arc(&mut b, layer, *start, *end, *center, *ccw, d, net),
                    None => {
                        odd_draws += 1;
                        areas.add(net, obj_polys(img, o, TOL));
                    }
                },
                GShape::Region(_) => areas.add(net, obj_polys(img, o, TOL)),
            }
        }
        // copper areas of a net = poured copper as stored (the sliver and island checks look at pours)
        let mut by_net: BTreeMap<Option<NetId>, Vec<Shape>> = BTreeMap::new();
        for (net, sh) in areas.finish() {
            by_net.entry(net).or_default().push(sh);
        }
        for (net, shapes) in by_net {
            match net {
                None => {
                    for sh in shapes {
                        b.add_region(layer, sh, RegionKind::Copper, None);
                    }
                }
                Some(nid) => {
                    let name =
                        format!("{} L{}", b.board().net_name(Some(nid)).unwrap_or(""), i + 1);
                    let mut bb = tr_model::Rect::EMPTY;
                    for sh in &shapes {
                        bb = bb.union(sh.bbox());
                    }
                    let id = b.add_polygon(
                        &name,
                        layer,
                        Contour::rect(bb),
                        net,
                        tr_model::PourSettings::default(),
                    );
                    if let Some(pg) = b.polygon_mut(id) {
                        pg.fill = Some(shapes);
                    }
                }
            }
        }
    }
    if odd_draws > 0 {
        notes.push(format!("{odd_draws} copper draw(s) with a non-round aperture read as copper areas (track width not checked for them)"));
    }

    // components by designator (pads get their names from `.P`)
    let mut comps: HashMap<String, ComponentId> = HashMap::new();
    let mut comp_of = |b: &mut BoardBuilder,
                       pad: &Option<(String, String)>,
                       at: Point,
                       side: Side|
     -> (Option<ComponentId>, String) {
        match pad {
            Some((r, p)) if !r.is_empty() => {
                let c = *comps
                    .entry(r.clone())
                    .or_insert_with(|| b.add_component(r, "", at, 0.0, side));
                (Some(c), p.clone())
            }
            _ => (None, String::new()),
        }
    };

    // flashes by position, for the holes
    let mut at_pos: HashMap<(Coord, Coord), Vec<usize>> = HashMap::new();
    for (k, f) in flashes.iter().enumerate() {
        at_pos.entry((f.at.x, f.at.y)).or_default().push(k);
    }
    let mut vias_made = Vec::new();
    let mut pads_made = Vec::new();
    // half extent of the copper flash of a pad per layer (the mask opening is compared with it)
    let mut copper_ext: HashMap<tr_model::PadId, BTreeMap<u8, (Coord, Coord)>> = HashMap::new();
    for h in &holes {
        let idx: Vec<usize> = at_pos
            .get(&(h.at.x, h.at.y))
            .map(|v| {
                v.iter()
                    .copied()
                    .filter(|&k| {
                        !flashes[k].used
                            && flashes[k].layer >= h.span.0
                            && flashes[k].layer <= h.span.1
                    })
                    .collect()
            })
            .unwrap_or_default();
        let net_name = idx
            .iter()
            .find_map(|&k| flashes[k].net.clone().filter(|s| !s.is_empty()));
        let net = net_of(&mut b, &net_name);
        if !h.plated {
            // a hole without plating: the pad's copper (if any was flashed there) or the hole itself
            let shape = idx
                .first()
                .map(|&k| pad_shape(&flashes[k].ap))
                .unwrap_or((PadShape::round(h.dia), 0.0));
            let mut hole = Hole::round(h.dia, false);
            if let Some((len, rot)) = h.slot {
                hole.kind = HoleKind::Slot {
                    length: len,
                    rotation: rot - shape.1,
                };
            }
            let pad = idx.first().and_then(|&k| flashes[k].pad.clone());
            let (c, name) = comp_of(&mut b, &pad, h.at, Side::Top);
            let id = b.add_th_pad(c, &name, h.at, shape.0, hole, net);
            if let Some(p) = b.pad_mut(id) {
                p.rotation = shape.1;
            }
            for &k in &idx {
                flashes[k].used = true;
                copper_ext
                    .entry(id)
                    .or_default()
                    .insert(flashes[k].layer, flashes[k].ap.half_extent());
            }
            pads_made.push(id);
            continue;
        }
        let is_via = match h.via {
            Some(v) => v,
            None => {
                idx.is_empty()
                    || idx.iter().all(|&k| {
                        flashes[k]
                            .function
                            .as_deref()
                            .is_some_and(|f| f.starts_with("ViaPad"))
                    })
            }
        };
        if is_via && h.slot.is_none() {
            let dias: BTreeMap<u8, Coord> = idx
                .iter()
                .map(|&k| {
                    let (x, y) = flashes[k].ap.half_extent();
                    (flashes[k].layer, 2 * x.min(y))
                })
                .collect();
            let d = dias.values().copied().max().unwrap_or(h.dia);
            let id = b.add_via_span(h.at, d, h.dia, h.span.0, h.span.1, net);
            if let Some(v) = b.via_mut(id) {
                v.per_layer = (h.span.0..=h.span.1)
                    .filter_map(|l| {
                        let dl = dias.get(&l).copied().unwrap_or(0);
                        (dl != d).then_some((l, dl))
                    })
                    .collect();
            }
            for &k in &idx {
                flashes[k].used = true;
            }
            vias_made.push(id);
            continue;
        }
        // through pad: the shape of every layer
        let shapes: BTreeMap<u8, (PadShape, f64)> = idx
            .iter()
            .map(|&k| (flashes[k].layer, pad_shape(&flashes[k].ap)))
            .collect();
        let top = shapes
            .get(&h.span.0)
            .or_else(|| shapes.values().next())
            .cloned()
            .unwrap_or((PadShape::round(h.dia), 0.0));
        let rot = top.1;
        let mut hole = Hole::round(h.dia, true);
        if let Some((len, r)) = h.slot {
            hole.kind = HoleKind::Slot {
                length: len,
                rotation: r - rot,
            };
        }
        let pad = idx.iter().find_map(|&k| flashes[k].pad.clone());
        let (c, name) = comp_of(&mut b, &pad, h.at, Side::Top);
        let id = b.add_th_pad(c, &name, h.at, top.0.clone(), hole, net);
        if let Some(p) = b.pad_mut(id) {
            p.rotation = rot;
            if let tr_model::PadStack::Through {
                per_layer,
                bottom,
                mid,
                ..
            } = &mut p.stack
            {
                for l in h.span.0..=h.span.1 {
                    match shapes.get(&l) {
                        // a layer without a flash has no land (e.g. unused inner pads removed)
                        None => {
                            per_layer.insert(l, PadShape::round(0));
                        }
                        Some((s, _)) if *s != top.0 => {
                            per_layer.insert(l, s.clone());
                        }
                        _ => {}
                    }
                }
                *bottom = per_layer.get(&(n - 1)).cloned().unwrap_or(top.0.clone());
                if n > 2 {
                    *mid = per_layer.get(&1).cloned().unwrap_or(top.0.clone());
                }
            }
        }
        for &k in &idx {
            flashes[k].used = true;
            copper_ext
                .entry(id)
                .or_default()
                .insert(flashes[k].layer, flashes[k].ap.half_extent());
        }
        pads_made.push(id);
    }
    // surface pads: every copper flash no hole took
    for f in flashes.iter().filter(|f| !f.used) {
        let net = net_of(&mut b, &f.net);
        let side = if f.layer + 1 == n && n > 1 {
            Side::Bottom
        } else {
            Side::Top
        };
        let (c, name) = comp_of(&mut b, &f.pad, f.at, side);
        let (shape, rot) = pad_shape(&f.ap);
        let id = b.add_smd_pad(c, &name, f.at, Layer::Copper(f.layer), shape, net);
        if let Some(p) = b.pad_mut(id) {
            p.rotation = rot;
        }
        copper_ext
            .entry(id)
            .or_default()
            .insert(f.layer, f.ap.half_extent());
        pads_made.push(id);
    }

    // solder mask: openings at pads and vias
    let masks: Vec<(Side, &Image)> = layers
        .iter()
        .filter_map(|(r, i)| {
            if let FabFunction::Mask(s) = r {
                Some((*s, *i))
            } else {
                None
            }
        })
        .collect();
    // every dark object of a mask file is a piece of an opening (a custom pad's opening is its flash plus the
    // stroke of its outline); a pad / via owns the pieces whose middle lies on its copper
    let mut pieces: Vec<(Side, tr_model::Rect, bool)> = Vec::new();
    for (s, img) in &masks {
        for o in img.objects.iter().filter(|o| o.dark) {
            let r = match &o.shape {
                GShape::Flash { ap, at } => {
                    let (x, y) = img.apertures[ap].half_extent();
                    tr_model::Rect::new(
                        Point::new(at.x - x, at.y - y),
                        Point::new(at.x + x, at.y + y),
                    )
                }
                GShape::Line { ap, a, b: e } => {
                    let (x, y) = img.apertures[ap].half_extent();
                    tr_model::Rect::new(*a, *e).inflate(x.max(y))
                }
                GShape::Arc {
                    ap, center, start, ..
                } => {
                    let (x, y) = img.apertures[ap].half_extent();
                    let r = (((start.x - center.x) as f64).powi(2)
                        + ((start.y - center.y) as f64).powi(2))
                    .sqrt() as Coord;
                    tr_model::Rect::new(*center, *center).inflate(r + x.max(y))
                }
                GShape::Region(c) => Shape::new(c.clone()).bbox(),
            };
            pieces.push((*s, r, false));
        }
    }
    let cell = units::mm(1.0);
    let mut grid: HashMap<(Side, i64, i64), Vec<usize>> = HashMap::new();
    for (k, (s, r, _)) in pieces.iter().enumerate() {
        let c = r.center();
        grid.entry((*s, c.x.div_euclid(cell), c.y.div_euclid(cell)))
            .or_default()
            .push(k);
    }
    // the reach of the opening on side `s` over copper of half extent (hx, hy) at `at`: (rx, ry), or None
    let mut opening = |s: Side, at: Point, hx: Coord, hy: Coord| -> Option<(Coord, Coord)> {
        let cu = tr_model::Rect::new(
            Point::new(at.x - hx, at.y - hy),
            Point::new(at.x + hx, at.y + hy),
        )
        .inflate(TOL);
        let mut reach: Option<(Coord, Coord)> = None;
        for gx in cu.min.x.div_euclid(cell)..=cu.max.x.div_euclid(cell) {
            for gy in cu.min.y.div_euclid(cell)..=cu.max.y.div_euclid(cell) {
                for &k in grid.get(&(s, gx, gy)).map(Vec::as_slice).unwrap_or(&[]) {
                    let (_, r, used) = &mut pieces[k];
                    if !cu.contains(r.center()) {
                        continue;
                    }
                    *used = true;
                    let rx = (at.x - r.min.x).abs().max((r.max.x - at.x).abs());
                    let ry = (at.y - r.min.y).abs().max((r.max.y - at.y).abs());
                    reach = Some(reach.map_or((rx, ry), |(a, c)| (a.max(rx), c.max(ry))));
                }
            }
        }
        reach
    };
    if masks.is_empty() {
        notes.push("No solder mask file among the files: mask openings, mask bridges and legend over openings are not checked".into());
    } else {
        let board_now = b.board().clone();
        let sides_of = |l: u8, through: bool| -> Vec<Side> {
            if through {
                vec![Side::Top, Side::Bottom]
            } else if l == 0 {
                vec![Side::Top]
            } else if l + 1 == n {
                vec![Side::Bottom]
            } else {
                vec![]
            }
        };
        for &id in &pads_made {
            let Some(p) = board_now.pad(id) else { continue };
            let (layer, through) = match &p.stack {
                tr_model::PadStack::Smd {
                    layer: Layer::Copper(l),
                    ..
                } => (*l, false),
                tr_model::PadStack::Smd { .. } => continue,
                tr_model::PadStack::Through { .. } => (0, true),
            };
            let mut exp: Option<Coord> = None;
            for s in sides_of(layer, through) {
                let shape_l = match s {
                    Side::Top => 0,
                    Side::Bottom => n - 1,
                };
                let Some(ps) = p.shape_on(shape_l, n).or_else(|| p.shape_on(layer, n)) else {
                    continue;
                };
                let (hx, hy) = match copper_ext
                    .get(&id)
                    .and_then(|m| m.get(&shape_l).or_else(|| m.get(&layer)))
                {
                    Some(e) => *e,
                    None => {
                        let (hx, hy, _) = ps.half_extent();
                        rotated_extent(hx, hy, p.rotation)
                    }
                };
                if let Some((rx, ry)) = opening(s, p.position, hx, hy) {
                    let e = (rx - hx).min(ry - hy);
                    exp = Some(exp.map_or(e, |x: Coord| x.min(e)));
                }
            }
            if let Some(pm) = b.pad_mut(id) {
                pm.solder_mask = match exp {
                    Some(e) => Expansion::Manual(e),
                    None => Expansion::None,
                };
            }
        }
        for &id in &vias_made {
            let Some(v) = board_now.via(id) else { continue };
            let mut exp: Option<Coord> = None;
            let mut open = [false, false];
            for (k, s) in [Side::Top, Side::Bottom].into_iter().enumerate() {
                let r = v.diameter / 2;
                if let Some((rx, ry)) = opening(s, v.position, r, r) {
                    let e = rx.min(ry) - r;
                    exp = Some(exp.map_or(e, |x: Coord| x.min(e)));
                    open[k] = true;
                }
            }
            if let Some(vm) = b.via_mut(id) {
                vm.tented_top = !open[0];
                vm.tented_bottom = !open[1];
                vm.solder_mask = match exp {
                    Some(e) => Expansion::Manual(e),
                    None => Expansion::None,
                };
            }
        }
        let free = pieces.iter().filter(|p| !p.2).count();
        if free > 0 {
            notes.push(format!("{free} solder mask opening(s) belong to no pad or via (free openings are not checked)"));
        }
    }

    // legend
    for (role, img) in &layers {
        let FabFunction::Silk(s) = *role else {
            continue;
        };
        let layer = Layer::Overlay(s);
        let mut areas = Areas::default();
        for o in &img.objects {
            if !o.dark {
                areas.cut(&obj_polys(img, o, TOL));
                continue;
            }
            match &o.shape {
                GShape::Line { ap, a, b: e } => match img.apertures[ap].circle_d() {
                    Some(d) => {
                        b.add_track(layer, *a, *e, d, None);
                    }
                    None => areas.add(None, obj_polys(img, o, TOL)),
                },
                GShape::Arc {
                    ap,
                    start,
                    end,
                    center,
                    ccw,
                } => match img.apertures[ap].circle_d() {
                    Some(d) => add_arc(&mut b, layer, *start, *end, *center, *ccw, d, None),
                    None => areas.add(None, obj_polys(img, o, TOL)),
                },
                GShape::Region(_) => areas.add(None, obj_polys(img, o, TOL)),
                GShape::Flash { .. } => areas.add(None, obj_polys(img, o, TOL)),
            }
        }
        for (_, sh) in areas.finish() {
            b.add_region(layer, sh, RegionKind::Copper, None);
        }
    }

    if !have_outline {
        // an outline around everything, 5 mm away, so the checks have a board
        let bb = b.board().bbox();
        if !bb.is_empty() {
            b.outline(Contour::rect(bb.inflate(units::mm(5.0))));
        }
    }
    let mut board = b.build();
    let nets_from_copper = !has_nets;
    if nets_from_copper {
        board = nets_from_touching(board);
        notes.push("The copper files carry no net attributes: nets come from touching copper (copper that should be one net but is not connected is not found)".into());
        if unknown_holes > 0 {
            notes.push(
                "Copper joined only through holes of unknown diameter counts as separate nets"
                    .into(),
            );
        }
    }
    let mut uses: Vec<FabFileUse> = (0..set.files.len())
        .map(|i| FabFileUse {
            name: set.files[i].name.clone(),
            what: set.what(i),
        })
        .collect();
    uses.sort_by(|a, c| a.name.cmp(&c.name));
    Ok(FabBoard {
        board,
        notes,
        files: uses,
        nets_from_copper,
    })
}

/// Half extent of a `hx` × `hy` box turned by `deg` (axis-aligned bounding half extent).
fn rotated_extent(hx: Coord, hy: Coord, deg: f64) -> (Coord, Coord) {
    let r = deg.rem_euclid(360.0);
    if r.abs() < 1e-9 || (r - 180.0).abs() < 1e-9 {
        return (hx, hy);
    }
    if (r - 90.0).abs() < 1e-9 || (r - 270.0).abs() < 1e-9 {
        return (hy, hx);
    }
    let (s, c) = r.to_radians().sin_cos();
    let (hx, hy) = (hx as f64, hy as f64);
    (
        (hx * c.abs() + hy * s.abs()).round() as Coord,
        (hx * s.abs() + hy * c.abs()).round() as Coord,
    )
}

#[allow(clippy::too_many_arguments)]
fn add_arc(
    b: &mut BoardBuilder,
    layer: Layer,
    start: Point,
    end: Point,
    center: Point,
    ccw: bool,
    d: Coord,
    net: Option<NetId>,
) {
    let ang = |p: Point| {
        ((p.y - center.y) as f64)
            .atan2((p.x - center.x) as f64)
            .to_degrees()
            .rem_euclid(360.0)
    };
    let r = (((start.x - center.x) as f64).powi(2) + ((start.y - center.y) as f64).powi(2))
        .sqrt()
        .round() as Coord;
    let (a0, a1) = if start == end {
        (0.0, 0.0) // equal angles = full circle
    } else if ccw {
        (ang(start), ang(end))
    } else {
        (ang(end), ang(start))
    };
    b.add_arc(layer, center, r, a0, a1, d, net);
}

/// Pad shape and rotation of a flash aperture.
pub fn pad_shape(ap: &Aperture) -> (PadShape, f64) {
    let simple = |kind: PadShapeKind, x: Coord, y: Coord| PadShape::Simple {
        kind,
        size_x: x,
        size_y: y,
        offset: Point::ORIGIN,
    };
    let u = ap.unit;
    let mm = |v: f64| (v * u).round() as Coord;
    match &ap.template {
        Template::Circle { d, hole: 0 } => (PadShape::round(*d), 0.0),
        Template::Rect { w, h, hole: 0 } => (PadShape::rect(*w, *h), 0.0),
        Template::Obround { w, h, hole: 0 } => (simple(PadShapeKind::Round, *w, *h), 0.0),
        Template::Macro { name, params, .. } if name == "RoundRect" && params.len() >= 4 => {
            let (w, h, r) = (mm(params[0]), mm(params[1]), mm(params[2]));
            let half = w.min(h) / 2;
            let pct = if half > 0 {
                ((r as f64 / half as f64) * 100.0).round().clamp(0.0, 100.0) as u8
            } else {
                0
            };
            (
                simple(PadShapeKind::RoundedRect { radius_pct: pct }, w, h),
                params[3],
            )
        }
        Template::Macro { name, params, .. } if name == "RotRect" && params.len() >= 3 => {
            (PadShape::rect(mm(params[0]), mm(params[1])), params[2])
        }
        Template::Macro { name, params, .. } if name == "RotObround" && params.len() >= 3 => (
            simple(PadShapeKind::Round, mm(params[0]), mm(params[1])),
            params[2],
        ),
        _ => {
            // any other aperture: its polygons as a free shape
            let sh = polys_to_shapes(&ap.polygons(TOL as f64), Point::ORIGIN);
            match sh.into_iter().next() {
                Some(s) => (PadShape::Custom { shape: s }, 0.0),
                None => (PadShape::round(0), 0.0),
            }
        }
    }
}

/// Dark / clear polygons of an aperture placed at `at` → shapes (union of the dark minus the clear, in order).
pub(crate) fn polys_to_shapes(polys: &[tr_io_gerber::macros::Poly], at: Point) -> Vec<Shape> {
    let mut acc: Shapes = Vec::new();
    for (dark, pts) in polys {
        let ring: Vec<IP> = pts
            .iter()
            .map(|p| {
                boolean::ip(Point::new(
                    at.x + p.0.round() as Coord,
                    at.y + p.1.round() as Coord,
                ))
            })
            .collect();
        let s = ccw_shape(ring);
        acc = if *dark {
            boolean::union(&acc, &s)
        } else {
            boolean::difference(&acc, &s)
        };
    }
    shapes_to_model(&acc)
}

/// One ring as an overlay shape, wound counter-clockwise.
fn ccw_shape(mut ring: Vec<IP>) -> Shapes {
    let area: i128 = (0..ring.len())
        .map(|i| {
            let (a, c) = (ring[i], ring[(i + 1) % ring.len()]);
            a.x as i128 * c.y as i128 - c.x as i128 * a.y as i128
        })
        .sum();
    if area < 0 {
        ring.reverse();
    }
    if ring.len() < 3 {
        return Vec::new();
    }
    vec![vec![ring]]
}

pub(crate) fn shapes_to_model(s: &Shapes) -> Vec<Shape> {
    s.iter()
        .filter(|sh| !sh.is_empty())
        .map(|sh| {
            let c = |r: &Vec<IP>| Contour::from_points(r.iter().map(|p| boolean::pt(*p)));
            Shape {
                outer: c(&sh[0]),
                holes: sh[1..].iter().map(c).collect(),
            }
        })
        .collect()
}

/// The area of a graphical object (as overlay shapes).
pub(crate) fn obj_polys(img: &Image, o: &GObj, tol: Coord) -> Shapes {
    let tolf = tol as f64;
    match &o.shape {
        GShape::Flash { ap, at } => {
            let polys = img.apertures[ap].polygons(tolf);
            to_shapes(&polys_to_shapes(&polys, *at), tol)
        }
        GShape::Region(c) => {
            let pts = c.flatten(tol);
            ccw_shape(pts.into_iter().map(boolean::ip).collect())
        }
        GShape::Line { ap, a, b } => stroke(&img.apertures[ap], &[*a, *b], tol),
        GShape::Arc {
            ap,
            start,
            end,
            center,
            ccw,
        } => {
            let c = Contour {
                vertices: vec![
                    Vertex {
                        p: *start,
                        arc: Some(ArcEdge {
                            center: *center,
                            ccw: *ccw,
                        }),
                    },
                    Vertex::line(*end),
                ],
            };
            let mut pts = c.flatten(tol);
            if pts.last() != Some(end) {
                pts.push(*end);
            }
            stroke(&img.apertures[ap], &pts, tol)
        }
    }
}

fn to_shapes(v: &[Shape], tol: Coord) -> Shapes {
    v.iter()
        .map(|s| {
            let mut out = vec![s
                .outer
                .flatten(tol)
                .into_iter()
                .map(boolean::ip)
                .collect::<Vec<_>>()];
            out.extend(s.holes.iter().map(|h| {
                h.flatten(tol)
                    .into_iter()
                    .map(boolean::ip)
                    .collect::<Vec<_>>()
            }));
            out
        })
        .collect()
}

/// The area swept by an aperture along a polyline: the convex hull of the aperture at both ends of every segment
/// (exact for convex apertures).
pub(crate) fn stroke(ap: &Aperture, pts: &[Point], tol: Coord) -> Shapes {
    let polys = ap.polygons(tol as f64);
    let dark: Vec<(f64, f64)> = polys
        .iter()
        .filter(|p| p.0)
        .flat_map(|p| p.1.iter().copied())
        .collect();
    let mut acc: Shapes = Vec::new();
    for w in pts.windows(2) {
        let mut cloud: Vec<(i64, i64)> = Vec::with_capacity(dark.len() * 2);
        for e in w {
            cloud.extend(
                dark.iter()
                    .map(|q| (e.x + q.0.round() as i64, e.y + q.1.round() as i64)),
            );
        }
        let hull = convex_hull(cloud);
        let s = ccw_shape(
            hull.into_iter()
                .map(|(x, y)| boolean::ip(Point::new(x, y)))
                .collect(),
        );
        acc = boolean::union(&acc, &s);
    }
    acc
}

fn convex_hull(mut p: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    p.sort_unstable();
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: (i64, i64), a: (i64, i64), b: (i64, i64)| {
        (a.0 - o.0) as i128 * (b.1 - o.1) as i128 - (a.1 - o.1) as i128 * (b.0 - o.0) as i128
    };
    let mut lower: Vec<(i64, i64)> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<(i64, i64)> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0 {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Copper areas of one layer, per net, built in file order: dark areas are collected and merged when a clear
/// object comes (it cuts everything collected so far) or at the end.
#[derive(Default)]
struct Areas {
    pending: Vec<(Option<NetId>, Shapes)>,
    done: BTreeMap<Option<NetId>, Shapes>,
    /// Clear objects since the last dark one: cut together, one boolean pass over the layer.
    cuts: Vec<Shapes>,
}

impl Areas {
    fn add(&mut self, net: Option<NetId>, s: Shapes) {
        if !s.is_empty() {
            if !self.cuts.is_empty() {
                self.flush();
            }
            self.pending.push((net, s));
        }
    }
    fn flush(&mut self) {
        let mut by: BTreeMap<Option<NetId>, Vec<Shapes>> = BTreeMap::new();
        for (n, s) in self.pending.drain(..) {
            by.entry(n).or_default().push(s);
        }
        for (n, list) in by {
            let mut all: Shapes = self.done.remove(&n).unwrap_or_default();
            for s in list {
                all.extend(s);
            }
            self.done
                .insert(n, boolean::union_all(std::iter::once(&all)));
        }
        if !self.cuts.is_empty() {
            let cut = boolean::union_all(self.cuts.drain(..).collect::<Vec<_>>().iter());
            for v in self.done.values_mut() {
                *v = boolean::difference(v, &cut);
            }
        }
    }
    fn cut(&mut self, s: &Shapes) {
        if s.is_empty() || (self.pending.is_empty() && self.done.is_empty()) {
            return;
        }
        self.cuts.push(s.clone());
    }
    fn finish(mut self) -> Vec<(Option<NetId>, Shape)> {
        self.flush();
        let mut out = Vec::new();
        for (n, s) in &self.done {
            for sh in shapes_to_model(s) {
                out.push((*n, sh));
            }
        }
        out
    }
}

/// Closed loops of a profile image: draws and arcs chained end to end; regions as they are.
fn outline_loops(img: &Image, notes: &mut Vec<String>) -> Vec<Contour> {
    // edge: from, to, arc
    let mut edges: Vec<(Point, Point, Option<ArcEdge>)> = Vec::new();
    let mut out = Vec::new();
    for o in img.objects.iter().filter(|o| o.dark) {
        match &o.shape {
            GShape::Line { a, b, .. } if a != b => edges.push((*a, *b, None)),
            GShape::Arc {
                start,
                end,
                center,
                ccw,
                ..
            } => {
                if start == end {
                    let r = (((start.x - center.x) as f64).powi(2)
                        + ((start.y - center.y) as f64).powi(2))
                    .sqrt()
                    .round() as Coord;
                    out.push(Contour::circle(*center, r));
                } else {
                    edges.push((
                        *start,
                        *end,
                        Some(ArcEdge {
                            center: *center,
                            ccw: *ccw,
                        }),
                    ));
                }
            }
            GShape::Region(c) => out.push(c.clone()),
            _ => {}
        }
    }
    let near = |a: Point, b: Point| (a.x - b.x).abs() <= TOL && (a.y - b.y).abs() <= TOL;
    let mut used = vec![false; edges.len()];
    let mut open = 0usize;
    for s in 0..edges.len() {
        if used[s] {
            continue;
        }
        used[s] = true;
        let start = edges[s].0;
        let mut verts = vec![Vertex {
            p: edges[s].0,
            arc: edges[s].2,
        }];
        let mut end = edges[s].1;
        let mut closed = near(end, start);
        while !closed {
            let next = (0..edges.len())
                .find(|&k| !used[k] && (near(edges[k].0, end) || near(edges[k].1, end)));
            let Some(k) = next else { break };
            used[k] = true;
            let (a, c, arc) = edges[k];
            if near(a, end) {
                verts.push(Vertex { p: a, arc });
                end = c;
            } else {
                // walk the edge backwards (an arc turns the other way)
                verts.push(Vertex {
                    p: c,
                    arc: arc.map(|e| ArcEdge {
                        center: e.center,
                        ccw: !e.ccw,
                    }),
                });
                end = a;
            }
            closed = near(end, start);
        }
        if closed && verts.len() >= 2 {
            out.push(Contour { vertices: verts });
        } else {
            open += 1;
        }
    }
    if open > 0 {
        notes.push(format!(
            "{open} open line(s) of the board outline are not part of a closed loop (not used)"
        ));
    }
    out
}

/// Assign one net per connected piece of copper (files without net attributes). The nets are named `N1`, `N2` …
/// in board order.
fn nets_from_touching(board: Board) -> Board {
    let g = tr_geom::model::from_model(&board);
    let ids: Vec<u64> = g.iter().map(|o| o.id).collect();
    let pos: HashMap<u64, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut parent: Vec<usize> = (0..ids.len()).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for (i, id) in ids.iter().enumerate() {
        for t in tr_geom::conn::touching(&g, *id) {
            if let Some(&j) = pos.get(&t) {
                let (a, c) = (find(&mut parent, i), find(&mut parent, j));
                if a != c {
                    parent[a] = c;
                }
            }
        }
    }
    let mut b = BoardBuilder::from_board(board);
    let mut names: HashMap<usize, NetId> = HashMap::new();
    let mut next = 1;
    for (i, id) in ids.iter().enumerate() {
        let root = find(&mut parent, i);
        let net = *names.entry(root).or_insert_with(|| {
            let n = b.net(&format!("N{next}"));
            next += 1;
            n
        });
        let oid = tr_model::ObjectId(*id);
        match b.board().kind_of(oid) {
            Some(tr_model::ObjKind::Track) => {
                if let Some(t) = b.track_mut(tr_model::TrackId(*id)) {
                    t.net = Some(net);
                }
            }
            Some(tr_model::ObjKind::Arc) => {
                if let Some(t) = b.arc_mut(tr_model::ArcId(*id)) {
                    t.net = Some(net);
                }
            }
            Some(tr_model::ObjKind::Via) => {
                if let Some(t) = b.via_mut(tr_model::ViaId(*id)) {
                    t.net = Some(net);
                }
            }
            Some(tr_model::ObjKind::Pad) => {
                if let Some(t) = b.pad_mut(tr_model::PadId(*id)) {
                    if t.hole.is_none_or(|h| h.plated) {
                        t.net = Some(net);
                    }
                }
            }
            Some(tr_model::ObjKind::Region) => {
                if let Some(t) = b.region_mut(tr_model::RegionId(*id)) {
                    if matches!(t.layer, Layer::Copper(_)) {
                        t.net = Some(net);
                    }
                }
            }
            _ => {}
        }
    }
    b.build()
}

/// The picture of a layer image (dark objects merged, clear objects cut in file order).
fn image_polys(img: &Image, tol: Coord) -> Shapes {
    let mut areas = Areas::default();
    for o in &img.objects {
        let s = obj_polys(img, o, tol);
        if o.dark {
            areas.add(None, s);
        } else {
            areas.cut(&s);
        }
    }
    areas.flush();
    areas.done.remove(&None).unwrap_or_default()
}

/// The picture of a layer image as areas with holes: dark objects merged, clear objects cut in file order; `tol` =
/// chord tolerance of the round shapes.
pub fn image_shapes(img: &Image, tol: Coord) -> Vec<Shape> {
    shapes_to_model(&image_polys(img, tol))
}

/// Copper area of a layer image in board units² (dark objects merged, clear objects cut in file order); `tol` =
/// chord tolerance of the round shapes.
pub fn image_area(img: &Image, tol: Coord) -> f64 {
    boolean::area(&image_polys(img, tol)).abs()
}

/// Move an image by `d`.
fn move_image(img: &mut Image, d: Point) {
    for o in &mut img.objects {
        match &mut o.shape {
            GShape::Flash { at, .. } => *at = *at + d,
            GShape::Line { a, b, .. } => (*a, *b) = (*a + d, *b + d),
            GShape::Arc {
                start, end, center, ..
            } => (*start, *end, *center) = (*start + d, *end + d, *center + d),
            GShape::Region(c) => *c = c.translated(d),
        }
    }
}

/// Copper balance (R5 phase 3): the share of the board area every copper layer covers, in percent, from the layer
/// as the Gerber writer draws it (pours as stored, plane clearances cut). Empty without a board outline. An outline
/// far from the origin is computed near it; what the polygon engine cannot reach then, and what [`Board::bounded`]
/// leaves out, does not count and is said in `notes`.
pub fn copper_coverage(board: &Board, notes: &mut Vec<String>) -> Vec<(u8, f64)> {
    let tol = units::mm(0.01);
    let (board, damaged) = board.bounded();
    let board = &*board;
    notes.extend(damaged);
    let outline = board.outline();
    if outline.is_empty() {
        return Vec::new();
    }
    let mut area = tr_geom::outline_ops::area(outline, tol).abs();
    for (_, c) in board.board_cutouts() {
        area -= tr_geom::outline_ops::area(c, tol).abs();
    }
    if area <= 0.0 {
        return Vec::new();
    }
    let at = outline.bbox();
    let mid = at.center();
    let to_origin = |v: Coord| -boolean::snap_down(v);
    let d = if reachable(at) {
        Point::ORIGIN
    } else {
        Point::new(to_origin(mid.x), to_origin(mid.y))
    };
    (0..board.copper_count())
        .map(|i| {
            let mut img = tr_out::image::layer_image(board, tr_out::image::OutLayer::Copper(i));
            let bytes = tr_out::gerber::write_gerber(
                &mut img,
                board,
                &tr_out::gerber::GerberOptions::default(),
            );
            let mut read = read_gerber(&bytes, tol);
            move_image(&mut read, d);
            let gone = drop_far_objects(&mut read);
            if gone > 0 {
                notes.push(format!(
                    "Copper share of {}: {gone} object(s) not counted – too large or too far from the board",
                    board.stackup().layer_name(Layer::Copper(i))
                ));
            }
            (i, (image_area(&read, tol) / area * 100.0).clamp(0.0, 100.0))
        })
        .collect()
}

/// Checks a fabrication board cannot give: the legend text height (texts are strokes in a Gerber file).
pub const NOT_IN_FILES: [DfmCheck; 1] = [DfmCheck::SilkTextHeight];

/// Run the manufacturability check on a board read from fabrication files: [`crate::dfm::run`] plus the notes of
/// the reading; the checks the files cannot give are marked [`CheckState::NotInFiles`].
pub fn run_fab(
    fab: &FabBoard,
    profile: &Profile,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(crate::batch::Progress),
) -> DfmResult {
    let mut p = profile.clone();
    p.limits.silk_text_height = None;
    let mut res = crate::dfm::run(&fab.board, &p, cancel, progress);
    if res.cancelled {
        return res;
    }
    for s in res.summary.iter_mut() {
        if NOT_IN_FILES.contains(&s.check) && profile.limits.has(s.check) {
            s.state = CheckState::NotInFiles;
        }
    }
    group_silk_lines(&fab.board, &mut res);
    let mut notes = fab.notes.clone();
    notes.append(&mut res.notes);
    res.notes = notes;
    res
}

/// A text is a bunch of strokes in a file: the too-thin legend lines of one width that lie close together (within
/// 10 line widths) become ONE finding naming how many lines it covers, with all of them as its objects.
fn group_silk_lines(board: &Board, res: &mut DfmResult) {
    let mut idx: Vec<usize> = Vec::new();
    for (k, f) in res.findings.iter().enumerate() {
        if f.check == DfmCheck::SilkLineWidth && f.violation.objects.len() == 1 {
            idx.push(k);
        }
    }
    if idx.len() < 2 {
        return;
    }
    let bbox_of = |k: usize| -> Option<(Layer, Coord, tr_model::Rect)> {
        let id = res.findings[k].violation.objects[0];
        if let Some(t) = board
            .tracks()
            .iter()
            .find(|t| tr_model::ObjectId::from(t.id) == id)
        {
            return Some((t.layer, t.width, t.bbox()));
        }
        board
            .arcs()
            .iter()
            .find(|a| tr_model::ObjectId::from(a.id) == id)
            .map(|a| (a.layer, a.width, a.bbox()))
    };
    let info: Vec<Option<(Layer, Coord, tr_model::Rect)>> =
        idx.iter().map(|&k| bbox_of(k)).collect();
    let mut parent: Vec<usize> = (0..idx.len()).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    // grid buckets of the box centres
    let mut grid: HashMap<(Layer, Coord, i64, i64), Vec<usize>> = HashMap::new();
    let cell = |w: Coord| (20 * w).max(units::mm(1.0));
    for (i, inf) in info.iter().enumerate() {
        if let Some((l, w, r)) = inf {
            let c = r.center();
            grid.entry((*l, *w, c.x.div_euclid(cell(*w)), c.y.div_euclid(cell(*w))))
                .or_default()
                .push(i);
        }
    }
    for (i, inf) in info.iter().enumerate() {
        let Some((l, w, r)) = inf else { continue };
        let c = r.center();
        let (cx, cy) = (c.x.div_euclid(cell(*w)), c.y.div_euclid(cell(*w)));
        let near = r.inflate(10 * w);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &j in grid
                    .get(&(*l, *w, cx + dx, cy + dy))
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
                {
                    if j <= i {
                        continue;
                    }
                    if let Some((_, _, rj)) = &info[j] {
                        if near.intersects(rj) {
                            let (a, b2) = (find(&mut parent, i), find(&mut parent, j));
                            if a != b2 {
                                parent[a] = b2;
                            }
                        }
                    }
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..idx.len() {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    let mut drop: Vec<usize> = Vec::new();
    for members in groups.values().filter(|m| m.len() > 1) {
        let first = idx[members[0]];
        let mut bb = tr_model::Rect::EMPTY;
        let mut objs = Vec::new();
        for &m in members {
            if let Some((_, _, r)) = info[m] {
                bb = bb.union(r);
            }
            objs.extend(res.findings[idx[m]].violation.objects.iter().copied());
            if idx[m] != first {
                drop.push(idx[m]);
            }
        }
        let v = &mut res.findings[first].violation;
        v.objects = objs;
        v.at = bb.center();
        v.bbox = bb;
        if let Some((head, _)) = v.message.split_once(" at a silkscreen ") {
            let on = v
                .message
                .rsplit_once(" on ")
                .map(|(_, l)| format!(" on {l}"))
                .unwrap_or_default();
            v.message = format!(
                "{head} at {} silkscreen lines close together (a text or a drawing){on}",
                members.len()
            );
        }
    }
    drop.sort_unstable();
    for k in drop.into_iter().rev() {
        res.findings.remove(k);
    }
    // the summary counts follow
    for s in res
        .summary
        .iter_mut()
        .filter(|s| s.check == DfmCheck::SilkLineWidth)
    {
        let of = |sev| {
            res.findings
                .iter()
                .filter(|f| f.check == DfmCheck::SilkLineWidth && f.violation.severity == sev)
                .count()
        };
        s.errors = of(crate::violation::Severity::Error);
        s.warnings = of(crate::violation::Severity::Warning);
    }
}
