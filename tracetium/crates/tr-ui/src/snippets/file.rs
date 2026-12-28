//! A snippet's file: the selection written as an ordinary sheet or board of its own, and the objects of such a file put
//! on the clipboard.
//!
//! The file is a blank document ([`tr_io_refeda::blank`]) with the clipboard pasted into it, so it holds what the
//! clipboard holds and nothing else. The blank document gets what the objects refer to: the font table and the embedded
//! images of the sheet, the copper layers and the names of the mechanical layers of the board.
//!
//! OUR choices (UNVERIFIED against the reference tool): the objects move to the lower left corner of the page or board;
//! a board with another number of copper layers takes the snippet counted from the nearer outer layer, as a via of a
//! library footprint ([`tr_model::Via::refit`]), and refuses it when it has too few layers or a plane where the snippet
//! has a signal layer.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use tr_edit::{BoardClip, BoardEditor, PasteOptions, SheetEditor};
use tr_io_refeda::storage::EmbeddedImage;
use tr_model::sch::{SchFont, SchId, SchKind, SchObject, Sheet, STANDARD_SHEET_ZONES};
use tr_model::units::{mil, to_mil};
use tr_model::{Board, CopperKind, Layer, ObjectId, PadStack, Point, Rect, StackEntry, Stackup};

/// Larger files are neither shown nor inserted: a snippet is a piece of a design, and the panel reads what it finds.
pub const MAX_FILE: u64 = 64 << 20;

/// What a snippet is a piece of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Sheet,
    Board,
}

impl Kind {
    /// The kind of a file by its extension.
    pub fn of(path: &Path) -> Option<Kind> {
        let ext = path.extension()?.to_str()?;
        [Kind::Sheet, Kind::Board]
            .into_iter()
            .find(|k| ext.eq_ignore_ascii_case(k.extension()))
    }

    pub fn extension(self) -> &'static str {
        match self {
            Kind::Sheet => "SchDoc",
            Kind::Board => "PcbDoc",
        }
    }

    /// What it is inserted into.
    pub fn target(self) -> &'static str {
        match self {
            Kind::Sheet => "schematic sheet",
            Kind::Board => "board",
        }
    }
}

/// A snippet read from its file.
#[derive(Clone, Debug)]
pub enum Snippet {
    Sheet(Box<Sheet>, Vec<EmbeddedImage>),
    /// The board, the bytes it was read from (what a component needs to be stored on another board) and what the reader
    /// could not take from the file, one sentence each ([`read_notes`]).
    Board(Box<Board>, Vec<u8>, Vec<String>),
}

/// Read a snippet file; the error is a sentence without the path.
pub fn read(path: &Path) -> Result<Snippet, String> {
    let kind = Kind::of(path).ok_or("not a sheet or board file")?;
    let io = |e: std::io::Error| crate::open_input::strip_os_error(&e.to_string());
    if std::fs::metadata(path).map_err(io)?.len() > MAX_FILE {
        return Err(format!("larger than {} MB", MAX_FILE >> 20));
    }
    let bytes = std::fs::read(path).map_err(io)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match kind {
        Kind::Sheet => {
            let sheet = tr_io_refeda::schdoc::read_schdoc_bytes(&name, &bytes)
                .map_err(|e| e.to_string())?;
            let images = tr_io_refeda::storage::read_images(&bytes);
            Ok(Snippet::Sheet(Box::new(sheet), images))
        }
        Kind::Board => {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let (board, stats) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(&stem, &bytes)
                .map_err(|e| e.to_string())?;
            Ok(Snippet::Board(Box::new(board), bytes, read_notes(&stats)))
        }
    }
}

/// What the board reader skipped or could not use, one sentence each, for the panel and Messages: a snippet read in
/// part is never shown or inserted as though it were whole (review PR 229 r1-3).
pub fn read_notes(stats: &tr_io_refeda::pcbdoc::PcbReadStats) -> Vec<String> {
    let skipped = stats
        .skipped
        .iter()
        .map(|s| format!("not read from the file: {s}"));
    skipped.chain(stats.notes.iter().cloned()).collect()
}

// ---- sheets

/// The objects of a sheet a snippet consists of: everything but the page itself and its template.
fn drawn(sheet: &Sheet) -> Vec<SchId> {
    sheet
        .live()
        .filter(|o| o.owner.is_none() && !matches!(o.kind, SchKind::Sheet | SchKind::Template))
        .map(|o| o.id)
        .collect()
}

/// The file names of the embedded images among `objs`.
fn embedded(objs: &[SchObject]) -> BTreeSet<String> {
    objs.iter()
        .filter(|o| o.kind == SchKind::Image && o.props.flag("EmbedImage"))
        .filter_map(|o| o.props.get("FileName"))
        .map(str::to_string)
        .collect()
}

/// The box of the objects `ids` with their texts.
fn sheet_box(sheet: &Sheet, ids: &[SchId]) -> Rect {
    let mut r = Rect::EMPTY;
    for id in ids {
        r = r.union(tr_render::pick::object_box(sheet, *id));
        let own = sheet.get(*id).into_iter().chain(sheet.children(*id));
        for o in own.filter(|o| !o.hidden) {
            if let Some(b) = tr_render::pick::extent_box(sheet, o) {
                r = r.union(b);
            }
        }
    }
    r
}

/// The box around everything drawn on a snippet's sheet, for its picture.
pub fn picture_box(sheet: &Sheet) -> Rect {
    sheet_box(sheet, &drawn(sheet)).inflate(mil(50.0))
}

/// Make the page of `sheet` large enough for `need` (10 mil units): the first of A4 … A0 that is, else a custom size.
/// Without a title block, which would lie over the objects.
fn fit_page(sheet: &mut Sheet, need: (i64, i64)) {
    let Some(page) = sheet.objects.first_mut() else {
        return;
    };
    page.props.remove("TitleBlockOn");
    let style = STANDARD_SHEET_ZONES[..5]
        .iter()
        .position(|z| z.1 >= need.0 && z.2 >= need.1);
    match style {
        Some(k) => page.props.set("SheetStyle", k.to_string()),
        None => {
            page.props.set("UseCustomSheet", "T");
            page.props.set("CustomX", need.0.to_string());
            page.props.set("CustomY", need.1.to_string());
        }
    }
    page.touch();
    sheet.refresh_page();
}

/// Write the top-level objects `top` of the sheet in `ed` as the sheet file `to`. `images` are the images embedded in
/// the source sheet. Returns what the file does not hold.
pub fn write_sheet(
    ed: &SheetEditor,
    top: &[SchId],
    images: &[EmbeddedImage],
    to: &Path,
) -> Result<Vec<String>, String> {
    let objs = ed.copy(top);
    if objs.is_empty() {
        return Err("nothing selected".into());
    }
    let wanted = embedded(&objs);
    let mut kept: Vec<EmbeddedImage> = Vec::new();
    for im in images {
        let known = kept.iter().any(|k| k.file_name == im.file_name);
        if wanted.contains(&im.file_name) && !known {
            kept.push(im.clone());
        }
    }
    let notes = wanted
        .iter()
        .filter(|w| !kept.iter().any(|k| k.file_name == **w))
        .map(|w| format!("the embedded image {w} could not be read and is not in the snippet"))
        .collect();

    let blank = tr_io_refeda::blank::blank_schdoc_bytes_with(&kept).map_err(|e| e.to_string())?;
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let mut sheet =
        tr_io_refeda::schdoc::read_schdoc_bytes(&name, &blank).map_err(|e| e.to_string())?;
    // the font table of the source, so that every font number stays right
    if let (Some(page), false) = (sheet.objects.first_mut(), ed.sheet.fonts.is_empty()) {
        for k in ["Size1", "FontName1"] {
            page.props.remove(k);
        }
        page.props.set("FontIdCount", "0");
        for f in &ed.sheet.fonts {
            f.append_to(&mut page.props);
        }
        page.touch();
        sheet.fonts = SchFont::table_from(&sheet.objects[0].props);
    }
    let r = sheet_box(&ed.sheet, top);
    let r = if r.is_empty() {
        Rect::new(Point::ORIGIN, Point::ORIGIN)
    } else {
        r
    };
    // whole steps of 100 mil: what was on the grid stays on it
    let (step, margin) = (mil(100.0), 5);
    let to_corner = |v: i64| (margin - v.div_euclid(step)) * step;
    let ten = |v: i64| v / mil(10.0) + 2 * margin * 10 + 10;
    fit_page(&mut sheet, (ten(r.width()), ten(r.height())));
    let mut out = SheetEditor::new(sheet);
    out.paste(
        &objs,
        Point::new(to_corner(r.min.x), to_corner(r.min.y)),
        "Snippet",
    );
    tr_io_refeda::schdoc::write_schdoc(&out.sheet, Some(&blank), to).map_err(|e| e.to_string())?;
    Ok(notes)
}

/// Objects for the clipboard, the font table they use, and what does not come along.
pub type SheetClip = (Vec<SchObject>, Vec<SchFont>, Vec<String>);

/// The objects of a snippet's sheet for the clipboard, their fonts and what does not come along. `there` are the names
/// of the images embedded in the target sheet.
pub fn sheet_clip(
    sheet: Sheet,
    images: &[EmbeddedImage],
    there: &BTreeSet<String>,
) -> Result<SheetClip, String> {
    let mut notes = Vec::new();
    if !sheet.additional.is_empty() {
        notes.push(format!(
            "{} harness object(s) are not inserted",
            sheet.additional.len()
        ));
    }
    let top = drawn(&sheet);
    let fonts = sheet.fonts.clone();
    let objs = SheetEditor::new(sheet).copy(&top);
    if objs.is_empty() {
        return Err("the file has no objects to insert".into());
    }
    for name in embedded(&objs) {
        if images.iter().any(|i| i.file_name == name) && !there.contains(&name) {
            notes.push(format!(
                "the embedded image {name} does not come along: place it on the sheet again"
            ));
        }
    }
    Ok((objs, fonts, notes))
}

// ---- boards

/// The kinds of the copper layers, top to bottom.
fn copper(stack: &Stackup) -> Vec<CopperKind> {
    stack
        .entries
        .iter()
        .filter_map(|e| match e {
            StackEntry::Copper { kind, .. } => Some(*kind),
            _ => None,
        })
        .collect()
}

/// Every single layer an object of the clipboard lies on (vias and through pads have none).
fn layers_mut(clip: &mut BoardClip) -> Vec<&mut Layer> {
    let mut v: Vec<&mut Layer> = Vec::new();
    v.extend(clip.tracks.iter_mut().map(|t| &mut t.0));
    v.extend(clip.arcs.iter_mut().map(|a| &mut a.0.layer));
    v.extend(clip.fills.iter_mut().map(|f| &mut f.0.layer));
    v.extend(clip.texts.iter_mut().map(|t| &mut t.layer));
    v.extend(clip.regions.iter_mut().map(|r| &mut r.0.layer));
    v.extend(clip.polygons.iter_mut().map(|p| &mut p.0.layer));
    let mut pads: Vec<&mut tr_model::Pad> = clip.pads.iter_mut().map(|p| &mut p.0).collect();
    for c in &mut clip.components {
        let p = &mut c.parts;
        v.extend(p.tracks.iter_mut().map(|t| &mut t.layer));
        v.extend(p.arcs.iter_mut().map(|a| &mut a.layer));
        v.extend(p.fills.iter_mut().map(|f| &mut f.layer));
        v.extend(p.texts.iter_mut().map(|t| &mut t.layer));
        v.extend(p.regions.iter_mut().map(|r| &mut r.layer));
        v.extend(p.bodies.iter_mut().map(|b| &mut b.layer));
        pads.extend(p.pads.iter_mut());
    }
    for p in pads {
        if let PadStack::Smd { layer, .. } = &mut p.stack {
            v.push(layer);
        }
    }
    v
}

fn vias_mut(clip: &mut BoardClip) -> impl Iterator<Item = &mut tr_model::Via> {
    let free = clip.vias.iter_mut().map(|v| &mut v.0);
    free.chain(clip.components.iter_mut().flat_map(|c| &mut c.parts.vias))
}

/// Whether component `c` has drawn copper or its own pad shapes on another layer than the outer one of its side (of
/// `last` + 1 copper layers).
fn off_its_side(c: &tr_edit::ClipComponent, last: u8) -> bool {
    let side = match c.comp.side {
        tr_model::Side::Top => 0,
        tr_model::Side::Bottom => last,
    };
    let other = |l: &Layer| matches!(l, Layer::Copper(k) if *k != side);
    let p = &c.parts;
    p.tracks.iter().any(|x| other(&x.layer))
        || p.arcs.iter().any(|x| other(&x.layer))
        || p.fills.iter().any(|x| other(&x.layer))
        || p.regions.iter().any(|x| other(&x.layer))
        || p.pads.iter().any(|x| match &x.stack {
            PadStack::Through { per_layer, .. } => per_layer.keys().any(|k| *k != 0),
            PadStack::Smd { layer, .. } => other(layer),
        })
}

/// `ids` without the free keep-out objects: the clipboard does not know what a keep-out is and would make copper of it.
fn without_keepouts(b: &Board, ids: &[ObjectId]) -> Vec<ObjectId> {
    let keepout = |id: &ObjectId| {
        let n = id.0;
        b.track(tr_model::TrackId(n))
            .is_some_and(|x| x.flags.keepout)
            || b.arc(tr_model::ArcId(n)).is_some_and(|x| x.flags.keepout)
            || b.fill(tr_model::FillId(n)).is_some_and(|x| x.flags.keepout)
            || b.region(tr_model::RegionId(n))
                .is_some_and(|x| x.flags.keepout)
            || b.via(tr_model::ViaId(n)).is_some_and(|x| x.flags.keepout)
            || b.pad(tr_model::PadId(n)).is_some_and(|x| x.flags.keepout)
    };
    ids.iter().filter(|id| !keepout(id)).copied().collect()
}

fn keepouts_note(n: usize) -> String {
    format!("{n} keep-out object(s) are left out")
}

/// Give the components of `clip`, copied from `board`, the records another board's file needs. `file` = the bytes the
/// board was read from.
fn take_components(clip: &mut BoardClip, board: &Board, file: &[u8]) -> Result<(), String> {
    let ids: Vec<_> = clip.components.iter().map(|c| c.comp.id).collect();
    let taken = tr_io_refeda::board_footprint::take_components(board, file, &ids)
        .map_err(|e| e.to_string())?;
    for (c, t) in clip.components.iter_mut().zip(taken) {
        (c.parts, c.records) = (t.parts, Some(t.records));
    }
    Ok(())
}

/// Count the copper layers of `clip` on the stack `to` instead of `from`; the error says why they do not fit.
pub fn fit_layers(clip: &mut BoardClip, from: &Stackup, to: &Stackup) -> Result<(), String> {
    let (from, to) = (copper(from), copper(to));
    if from == to || from.is_empty() || to.is_empty() {
        return Ok(());
    }
    let last = |v: &[CopperKind]| (v.len() - 1) as u8;
    let (old, new) = (last(&from), last(&to));
    let map = |k: u8| {
        if k <= old / 2 && k < old {
            k
        } else {
            new.saturating_sub(old.saturating_sub(k))
        }
    };
    let mut used: BTreeSet<u8> = BTreeSet::new();
    for l in layers_mut(clip) {
        if let Layer::Copper(k) = l {
            used.insert(*k);
        }
    }
    for v in vias_mut(clip) {
        used.extend([v.from, v.to]);
    }
    let few = |n: usize| {
        format!(
            "it uses copper layer {} of {}, this board has {}",
            n + 1,
            from.len(),
            to.len()
        )
    };
    for k in &used {
        let inner = *k > 0 && *k < old;
        if (inner && new < old) || (*k > 0 && new == 0) {
            return Err(few(usize::from(*k)));
        }
        let kinds = (from.get(usize::from(*k)), to.get(usize::from(map(*k))));
        if inner && kinds.0 != kinds.1 {
            return Err(format!(
                "copper layer {} is a signal layer on one board and a plane on the other",
                map(*k) + 1
            ));
        }
    }
    // the writer places a footprint with its own layer numbers: only the outer layer of its side is the same everywhere
    if let Some(c) = (clip.components.iter()).find(|c| old != new && off_its_side(c, old)) {
        return Err(format!(
            "{} has copper on other layers than its own side, and the boards have {} and {} copper layers",
            c.comp.designator,
            from.len(),
            to.len()
        ));
    }
    // the record of a dimension names its layer too
    if (clip.dimensions.iter())
        .any(|(d, _)| matches!(d.layer, Layer::Copper(k) if k > 0 && k < old))
    {
        return Err("it has a dimension on an inner copper layer and the boards differ".into());
    }
    for (d, _) in &mut clip.dimensions {
        if let Layer::Copper(k) = &mut d.layer {
            *k = map(*k);
        }
    }
    for l in layers_mut(clip) {
        if let Layer::Copper(k) = l {
            *k = map(*k);
        }
    }
    let (n_old, n_new) = (from.len() as u8, to.len() as u8);
    for v in vias_mut(clip) {
        v.refit(n_old, n_new);
    }
    // counted on the new stack now
    for c in &mut clip.components {
        c.parts.copper = 0;
    }
    let own = clip.pads.iter_mut().map(|p| &mut p.0);
    for p in own.chain(clip.components.iter_mut().flat_map(|c| &mut c.parts.pads)) {
        if let PadStack::Through { per_layer, .. } = &mut p.stack {
            *per_layer = std::mem::take(per_layer)
                .into_iter()
                .map(|(k, s)| (map(k), s))
                .collect();
        }
    }
    Ok(())
}

/// The box around the objects of the clipboard.
fn board_box(clip: &BoardClip) -> Rect {
    let mut r = Rect::EMPTY;
    for t in &clip.tracks {
        r = r.union(Rect::new(t.1, t.2).inflate(t.3 / 2));
    }
    for (a, _) in &clip.arcs {
        r = r.union(a.bbox());
    }
    for (v, _) in &clip.vias {
        r = r.union(v.bbox());
    }
    for (p, _) in &clip.pads {
        r = r.union(p.bbox());
    }
    for (f, _) in &clip.fills {
        r = r.union(f.contour().bbox());
    }
    for (x, _) in &clip.regions {
        r = r.union(x.shape.bbox());
    }
    for (p, _) in &clip.polygons {
        r = r.union(p.outline.bbox());
    }
    let text = |t: &tr_model::Text| Rect::new(t.position, t.position).inflate(t.height);
    for t in &clip.texts {
        r = r.union(text(t));
    }
    for (d, _) in &clip.dimensions {
        for l in &d.lines {
            r = r.union(Rect::new(l.start, l.end));
        }
    }
    for c in &clip.components {
        let p = &c.parts;
        r.include(c.comp.position);
        let boxes = (p.pads.iter().map(|x| x.bbox()))
            .chain(p.tracks.iter().map(|x| x.bbox()))
            .chain(p.arcs.iter().map(|x| x.bbox()))
            .chain(p.vias.iter().map(|x| x.bbox()))
            .chain(p.fills.iter().map(|x| x.contour().bbox()))
            .chain(p.regions.iter().map(|x| x.shape.bbox()))
            .chain(p.texts.iter().filter(|t| !t.hidden).map(text));
        for b in boxes {
            r = r.union(b);
        }
    }
    r
}

/// The layer ids of the inner copper layers, for a blank board with the same ones.
fn inner_ids(kinds: &[CopperKind]) -> Result<Vec<u8>, String> {
    let (mut signal, mut plane) = (2u8..=31, 39u8..=54);
    let inner = kinds.get(1..kinds.len().saturating_sub(1)).unwrap_or(&[]);
    inner
        .iter()
        .map(|k| match k {
            CopperKind::Signal => signal.next(),
            CopperKind::Plane => plane.next(),
        })
        .collect::<Option<_>>()
        .ok_or_else(|| "the board has more copper layers than the file can hold".into())
}

/// Write the objects `ids` and the dimensions `dims` of the board in `ed` as the board file `to`. Returns what the file
/// does not hold.
pub fn write_board(
    ed: &BoardEditor,
    file: impl FnOnce() -> Result<Vec<u8>, String>,
    ids: &[ObjectId],
    dims: &[usize],
    to: &Path,
) -> Result<Vec<String>, String> {
    let kept = without_keepouts(&ed.board, ids);
    let (mut clip, dims_left) = ed.copy_with_dimensions(&kept, dims);
    if clip.is_empty() {
        return Err("nothing selected that can be copied".into());
    }
    if !clip.components.is_empty() {
        take_components(&mut clip, &ed.board, &file()?)?;
    }
    let mut notes = Vec::new();
    if kept.len() < ids.len() {
        notes.push(keepouts_note(ids.len() - kept.len()));
    }
    let left = kept.len().saturating_sub(clip.len());
    if left > 0 {
        notes.push(format!("{left} selected object(s) cannot be copied"));
    }
    if dims_left > 0 {
        notes.push(format!(
            "{dims_left} dimension(s) that follow other objects are left out"
        ));
    }
    let stack = ed.board.stackup();
    let mut mechanical: BTreeMap<u16, String> = BTreeMap::new();
    for l in layers_mut(&mut clip) {
        if let Layer::Mechanical(n) = l {
            let on = stack.mechanical.iter().find(|m| m.0 == *n).map(|m| &m.1);
            let name = on.or_else(|| stack.mechanical_names.get(n));
            mechanical.insert(*n, name.cloned().unwrap_or_default());
        }
    }
    let r = board_box(&clip);
    let margin = 100.0;
    let size = |v: i64| (to_mil(v) + 2.0 * margin).ceil();
    let blank = tr_io_refeda::blank::blank_pcbdoc_bytes_of(
        (size(r.width()), size(r.height())),
        &inner_ids(&copper(stack))?,
        &mechanical.into_iter().collect::<Vec<_>>(),
    )
    .map_err(|e| e.to_string())?;
    let stem = to.file_stem().unwrap_or_default().to_string_lossy();
    let (board, _) =
        tr_io_refeda::pcbdoc::read_pcbdoc_bytes(&stem, &blank).map_err(|e| e.to_string())?;
    let mut out = BoardEditor::new(board);
    // whole mils: what was on a grid of the file stays on it
    let to_corner = |v: i64| mil(margin - to_mil(v).floor());
    out.paste_special(
        &clip,
        Point::new(to_corner(r.min.x), to_corner(r.min.y)),
        "Snippet",
        PasteOptions {
            duplicate_designator: true,
            create_nets: true,
            ..PasteOptions::default()
        },
        tr_io_refeda::pcbwrite::shift_dimension_record,
    );
    let board = match crate::polyops::file_form(&out.board)? {
        Some(b) => b,
        None => out.board,
    };
    tr_io_refeda::pcbwrite::write_pcbdoc(&board, &blank, to).map_err(|e| e.to_string())?;
    Ok(notes)
}

/// The objects of a snippet's board for the clipboard, on the copper layers of the board `to`, and what does not come
/// along.
pub fn board_clip(
    board: Board,
    file: &[u8],
    to: &Stackup,
) -> Result<(BoardClip, Vec<String>), String> {
    let dims: Vec<usize> = (0..board.dimensions().len()).collect();
    let from = board.stackup().clone();
    let ed = BoardEditor::new(board);
    let ids = snippet_objects(&ed);
    let kept = without_keepouts(&ed.board, &ids);
    let (mut clip, dims_left) = ed.copy_with_dimensions(&kept, &dims);
    if clip.is_empty() {
        return Err("the file has no objects to insert".into());
    }
    take_components(&mut clip, &ed.board, file)?;
    fit_layers(&mut clip, &from, to)?;
    let mut notes = Vec::new();
    let own = ed.board.keepouts().iter().filter(|k| k.component.is_none());
    let keepouts = ids.len() - kept.len() + own.count();
    if keepouts > 0 {
        notes.push(keepouts_note(keepouts));
    }
    let left = kept.len().saturating_sub(clip.len());
    if left > 0 {
        notes.push(format!("{left} object(s) of the file cannot be inserted"));
    }
    if dims_left > 0 {
        notes.push(format!("{dims_left} dimension(s) are not inserted"));
    }
    Ok((clip, notes))
}

/// Every object of a snippet's board the clipboard takes: components with their parts, polygon pours and the free
/// objects, hidden ones too. From the board itself, not the canvas picker, which leaves out pours and what the View
/// Configuration hides – the file is the snippet, not what the view shows (review PR 229 r1-2).
fn snippet_objects(ed: &BoardEditor) -> Vec<ObjectId> {
    let b = &ed.board;
    let free: Vec<ObjectId> = (b.tracks().iter().map(|x| ObjectId::from(x.id)))
        .chain(b.arcs().iter().map(|x| x.id.into()))
        .chain(b.vias().iter().map(|x| x.id.into()))
        .chain(b.pads().iter().map(|x| x.id.into()))
        .chain(b.fills().iter().map(|x| x.id.into()))
        .chain(b.regions().iter().map(|x| x.id.into()))
        .chain(b.texts().iter().map(|x| x.id.into()))
        .chain(b.polygons().iter().map(|x| x.id.into()))
        .collect();
    // pours and the free ones; the parts of components and the copper of pours go with their owner
    let mut ids = ed.deletable(&free);
    ids.extend(b.components().iter().map(|c| ObjectId::from(c.id)));
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tr_model::{mm, ObjKind};

    fn folder(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tr-snip-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sheet_of(s: Snippet) -> (Sheet, Vec<EmbeddedImage>) {
        match s {
            Snippet::Sheet(s, i) => (*s, i),
            Snippet::Board(..) => panic!("a board"),
        }
    }

    fn board_of(s: Snippet) -> Board {
        match s {
            Snippet::Board(b, ..) => *b,
            Snippet::Sheet(..) => panic!("a sheet"),
        }
    }

    fn none() -> Result<Vec<u8>, String> {
        Err("no components here".into())
    }

    type Bare = (SchKind, Option<SchId>, Vec<(String, String)>);

    /// What must be the same in the file: every property but the places, which move together.
    fn without_place(objs: &[SchObject]) -> Vec<Bare> {
        let place = |k: &str| {
            let k = k.to_ascii_lowercase();
            k.starts_with("location.")
                || k.starts_with("corner.")
                || k == "ownerindex"
                || k == "indexinsheet"
                || matches!(k.as_bytes(), [b'x' | b'y', n, ..] if n.is_ascii_digit())
        };
        objs.iter()
            .map(|o| {
                let mut p = o.props.0.clone();
                p.retain(|(k, _)| !place(k));
                (o.kind, o.owner, p)
            })
            .collect()
    }

    #[test]
    fn a_sheet_snippet_comes_back_as_it_was() {
        let d = folder("sheet");
        tr_io_refeda::sample::write_sample_project(&d).unwrap();
        for name in ["Child.SchDoc", "Top.SchDoc"] {
            let (sheet, images) = sheet_of(read(&d.join(name)).unwrap());
            let ed = SheetEditor::new(sheet);
            let top = drawn(&ed.sheet);
            let before = ed.copy(&top);
            let to = d.join(format!("copy of {name}"));
            assert_eq!(write_sheet(&ed, &top, &images, &to), Ok(vec![]), "{name}");

            let (back, kept) = sheet_of(read(&to).unwrap());
            assert_eq!(kept.len(), embedded(&before).len());
            assert!(kept.iter().all(|k| images.contains(k)));
            let area = picture_box(&back);
            assert!(area.min.x >= 0 && area.max.x <= back.width, "{area:?}");
            assert!(area.min.y >= 0 && area.max.y <= back.height, "{area:?}");
            let (after, fonts, notes) = sheet_clip(back, &kept, &BTreeSet::new()).unwrap();
            assert_eq!(fonts, ed.sheet.fonts);
            assert_eq!(without_place(&after), without_place(&before), "{name}");
            // all moved by one whole number of grid steps
            let moved: BTreeSet<(i64, i64)> = before
                .iter()
                .zip(&after)
                .filter(|(o, _)| o.owner.is_none() && o.points.is_empty())
                .map(|(a, b)| b.location - a.location)
                .map(|p: Point| (p.x, p.y))
                .collect();
            assert_eq!(moved.len(), 1, "{moved:?}");
            assert!(moved
                .iter()
                .all(|m| m.0 % mil(100.0) == 0 && m.1 % mil(100.0) == 0));
            assert_eq!(notes.len(), kept.len(), "{notes:?}");
            let there = embedded(&after);
            let (again, _) = sheet_of(read(&to).unwrap());
            assert!(sheet_clip(again, &kept, &there).unwrap().2.is_empty());
        }
    }

    #[test]
    fn a_page_grows_with_the_snippet() {
        let blank = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
        let page = |need| {
            let mut s = tr_io_refeda::schdoc::read_schdoc_bytes("a.SchDoc", &blank).unwrap();
            fit_page(&mut s, need);
            (
                to_mil(s.width).round() as i64,
                to_mil(s.height).round() as i64,
            )
        };
        assert_eq!(page((100, 100)), (11500, 7600));
        assert_eq!(page((1151, 100)), (15500, 11100));
        assert_eq!(page((5000, 100)), (50000, 1000));
    }

    /// Four layers: signal, signal, plane, signal.
    fn four_layers() -> BoardEditor {
        let b =
            tr_io_refeda::blank::blank_pcbdoc_bytes_of((3000.0, 2000.0), &[2, 39], &[]).unwrap();
        let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("four", &b).unwrap();
        let mut ed = BoardEditor::new(b);
        ed.edit_with("fill", |b| {
            let net = b.net("VCC");
            let (p, q) = (Point::mil(1500.0, 1200.0), Point::mil(1900.0, 1200.0));
            b.add_track(Layer::Copper(1), p, q, mil(10.0), Some(net));
            b.add_track(Layer::Copper(3), p, q, mil(12.0), None);
            b.add_track(Layer::Mechanical(5), p, q, mil(5.0), None);
            b.add_via_span(p, mil(24.0), mil(12.0), 0, 1, Some(net));
            b.add_via_span(q, mil(24.0), mil(12.0), 0, 3, Some(net));
        });
        ed
    }

    fn all(b: &Board) -> Vec<ObjectId> {
        let big = Point::new(1 << 50, 1 << 50);
        let area = Rect::new(Point::new(-big.x, -big.y), big);
        tr_render::board_pick::in_area(b, area, true, &|_| true)
    }

    /// Layer (or span) and width of everything, places relative to the first track.
    fn summary(b: &Board) -> Vec<String> {
        let o = b.tracks().iter().next().unwrap().start;
        let net = |n| b.net_name(n).unwrap_or("-").to_string();
        let tracks = b.tracks().iter().map(|t| {
            let (s, e) = (t.start - o, t.end - o);
            format!("{:?} {s:?} {e:?} {} {}", t.layer, t.width, net(t.net))
        });
        let vias = b.vias().iter().map(|v| {
            let p = v.position - o;
            format!("{}-{} {p:?} {} {}", v.from, v.to, v.hole, net(v.net))
        });
        let mut v: Vec<String> = tracks.chain(vias).collect();
        v.sort();
        v
    }

    #[test]
    fn a_board_snippet_keeps_its_layers_and_nets() {
        let d = folder("board");
        let ed = four_layers();
        let to = d.join("four.PcbDoc");
        assert_eq!(
            write_board(&ed, none, &all(&ed.board), &[], &to),
            Ok(vec![])
        );
        let back = board_of(read(&to).unwrap());
        assert_eq!(copper(back.stackup()), copper(ed.board.stackup()));
        assert_eq!(summary(&back), summary(&ed.board));
        assert_eq!(back.stackup().mechanical.len(), 1);
        let (page, inside) = (back.bbox(), Rect::new(Point::ORIGIN, Point::ORIGIN));
        let area = (back.tracks().iter()).fold(inside, |r, t| r.union(t.bbox()));
        assert!(page.contains(area.max), "{page:?} {area:?}");
    }

    #[test]
    fn the_layers_are_counted_from_the_nearer_side() {
        let ed = four_layers();
        let clip = ed.copy(&all(&ed.board));
        let stack = |inner: &[u8]| {
            let b = tr_io_refeda::blank::blank_pcbdoc_bytes_of((100.0, 100.0), inner, &[]).unwrap();
            let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("x", &b).unwrap();
            b.stackup().clone()
        };
        let fit = |inner: &[u8]| {
            let mut c = clip.clone();
            fit_layers(&mut c, ed.board.stackup(), &stack(inner)).map(|()| {
                let t: Vec<Layer> = c.tracks.iter().map(|t| t.0).collect();
                let v: Vec<(u8, u8)> = c.vias.iter().map(|v| (v.0.from, v.0.to)).collect();
                (t, v)
            })
        };
        let layers = |bottom| {
            vec![
                Layer::Copper(1),
                Layer::Copper(bottom),
                Layer::Mechanical(5),
            ]
        };
        assert_eq!(fit(&[2, 39]), Ok((layers(3), vec![(0, 1), (0, 3)])));
        assert_eq!(fit(&[2, 39, 3, 4]), Ok((layers(5), vec![(0, 1), (0, 5)])));
        let few = fit(&[]).unwrap_err();
        assert!(
            few.contains("copper layer 2 of 4, this board has 2"),
            "{few}"
        );
        let plane = fit(&[39, 2]).unwrap_err();
        assert!(plane.contains("plane"), "{plane}");
        // without inner layers it fits a board with two
        let outer: Vec<ObjectId> = all(&ed.board)
            .into_iter()
            .filter(|id| match ed.board.kind_of(*id) {
                Some(ObjKind::Track) => ed
                    .board
                    .track(tr_model::TrackId(id.0))
                    .is_some_and(|t| t.layer != Layer::Copper(1)),
                _ => ed
                    .board
                    .via(tr_model::ViaId(id.0))
                    .is_some_and(|v| v.to == 3),
            })
            .collect();
        let mut c = ed.copy(&outer);
        fit_layers(&mut c, ed.board.stackup(), &stack(&[])).unwrap();
        assert_eq!(c.tracks[0].0, Layer::Copper(1));
        assert_eq!((c.vias[0].0.from, c.vias[0].0.to), (0, 1));
    }

    #[test]
    fn a_part_of_a_board_comes_back_whole() {
        let d = folder("part");
        tr_io_refeda::sample::write_sample_project(&d).unwrap();
        let ed = BoardEditor::new(board_of(read(&d.join("Demo.PcbDoc")).unwrap()));
        let to = d.join("part.PcbDoc");
        let ids = all(&ed.board);
        write_board(
            &ed,
            || Ok(std::fs::read(d.join("Demo.PcbDoc")).unwrap()),
            &ids,
            &[],
            &to,
        )
        .unwrap();
        let back = board_of(read(&to).unwrap());
        let parts = |b: &Board| {
            let mut v: Vec<_> = b
                .components()
                .iter()
                .map(|c| {
                    let p = b.component_parts(c.id);
                    let pads: Vec<_> = p
                        .pads
                        .iter()
                        .map(|x| (x.name.clone(), x.position - c.position, x.stack.clone()))
                        .collect();
                    let nets: Vec<_> = p
                        .pads
                        .iter()
                        .map(|x| b.net_name(x.net).map(str::to_string))
                        .collect();
                    (c.designator.clone(), c.footprint.clone(), pads, nets)
                })
                .collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            v
        };
        assert!(!parts(&back).is_empty());
        assert_eq!(parts(&back), parts(&ed.board));
        let counts = |b: &Board| {
            let c = BoardEditor::new(b.clone()).copy(&all(b));
            (
                c.len(),
                c.tracks.len(),
                c.vias.len(),
                c.pads.len(),
                c.texts.len(),
            )
        };
        assert_eq!(counts(&back), counts(&ed.board));
    }

    /// The parts of a component around its reference point, on a coarse grid (nets by name).
    fn part(b: &Board, designator: &str) -> Vec<String> {
        let c = (b.components().iter()).find(|c| c.designator == designator);
        let c = c.unwrap();
        let near = |p: Point| {
            let q = p - c.position;
            let r = |v: i64| (v as f64 / 1000.0).round() as i64;
            (r(q.x), r(q.y))
        };
        let p = b.component_parts(c.id);
        let mut v = vec![format!("{:?} {:.3} {}", c.side, c.rotation, c.footprint)];
        for x in &p.pads {
            let net = x.net.and_then(|n| b.net_name(Some(n)));
            v.push(format!(
                "pad {} {:?} {:?} {:?} {net:?}",
                x.name,
                near(x.position),
                x.stack,
                x.hole
            ));
        }
        for x in &p.tracks {
            v.push(format!(
                "{:?} {:?} {:?}",
                x.layer,
                near(x.start),
                near(x.end)
            ));
        }
        for x in &p.bodies {
            v.push(format!(
                "body {:?} {:?} {:?}",
                x.layer,
                near(x.position),
                x.model
            ));
        }
        for x in &p.texts {
            v.push(format!("{:?} {:?} {}", x.role, near(x.position), x.text));
        }
        v
    }

    /// Poured copper as read from a file starts anywhere and runs either way round, and may have arcs.
    #[test]
    fn a_poured_polygon_is_stored_with_its_copper() {
        let d = folder("pour");
        tr_io_refeda::sample::write_sample_project(&d).unwrap();
        let mut ed = BoardEditor::new(board_of(read(&d.join("Demo.PcbDoc")).unwrap()));
        let id = (ed.board.polygons().iter())
            .find(|p| p.fill.as_ref().is_some_and(|f| !f.is_empty()))
            .unwrap()
            .id;
        let area = |b: &Board| -> f64 {
            let p = b.polygons().iter().next().unwrap();
            let ring = |c: &tr_model::Contour| c.signed_area().abs();
            let shape =
                |s: &tr_model::Shape| ring(&s.outer) - s.holes.iter().map(ring).sum::<f64>();
            p.fill.iter().flatten().map(shape).sum()
        };
        let mut n = 0;
        let mut stored = |ed: &BoardEditor| {
            n += 1;
            let to = d.join(format!("pour{n}.PcbDoc"));
            assert_eq!(write_board(ed, none, &[id.into()], &[], &to), Ok(vec![]));
            let b = board_of(read(&to).unwrap());
            assert_eq!(b.polygons().iter().count(), 1);
            b
        };
        let first = stored(&ed);
        let whole = area(&first);
        assert!(whole > 0.0);
        // the other way round
        ed.edit_with("turn", |b| {
            for s in b.polygon_mut(id).unwrap().fill.iter_mut().flatten() {
                s.outer = s.outer.reversed();
                s.outer.vertices.rotate_left(1);
                s.holes.iter_mut().for_each(|h| *h = h.reversed());
            }
        });
        assert_eq!(area(&stored(&ed)), whole);
        // a corner cut by a quarter of a circle, and a polygon without a name
        ed.edit_with("round", |b| {
            let p = b.polygon_mut(id).unwrap();
            p.name.clear();
            p.auto_name = false;
            let at = |x: f64, y: f64| tr_model::shape::Vertex::line(Point::mil(x, y));
            let mut v = vec![
                at(0.0, 0.0),
                at(100.0, 0.0),
                at(100.0, 90.0),
                at(90.0, 100.0),
            ];
            v.push(at(0.0, 100.0));
            v[2].arc = Some(tr_model::shape::ArcEdge {
                center: Point::mil(90.0, 90.0),
                ccw: true,
            });
            p.fill = Some(vec![tr_model::Shape {
                outer: tr_model::Contour { vertices: v },
                holes: vec![],
            }]);
        });
        let round = stored(&ed);
        let want = (100.0 * 100.0 - 100.0 * (1.0 - std::f64::consts::FRAC_PI_4))
            * (mil(1.0) as f64).powi(2);
        assert!((area(&round) / want - 1.0).abs() < 1e-3);
        assert!(!round.polygons().iter().next().unwrap().name.is_empty());
    }

    /// The record of a component placed by hand names no part of a schematic.
    #[test]
    fn a_part_without_a_source_is_stored() {
        let d = folder("source");
        let lib = d.join("Body.PcbLib");
        tr_io_refeda::sample::write_sample_body_pcblib(&lib).unwrap();
        let lib = tr_io_refeda::pcblib::read_pcblib(&lib).unwrap();
        let part = lib.iter().find(|f| f.name == "C0603M").unwrap();
        let part = part.placed("Body");
        let mut b = tr_model::BoardBuilder::from_board(four_layers().board);
        let mut c = part.component.clone();
        // read from a file: without a string of its own the comment is the description
        (c.designator, c.comment, c.source) = ("C1".into(), "Capacitor".into(), None);
        c.parameters
            .insert("Description".into(), "Capacitor".into());
        c.parameters.insert("LibReference".into(), "CAP".into());
        let id = b.add_component_copy(&c, &part.parts);
        b.set_footprint_records(id, part.records.clone());
        let to = d.join("part.PcbDoc");
        let ed = BoardEditor::new(b.build());
        let file = || Ok(vec![]);
        assert_eq!(write_board(&ed, file, &[id.into()], &[], &to), Ok(vec![]));
        let back = board_of(read(&to).unwrap());
        let c = back.components().iter().next().unwrap();
        assert_eq!((&*c.designator, &*c.library), ("C1", "Body"));
    }

    #[test]
    fn a_turned_and_a_flipped_part_are_stored_on_other_boards() {
        let d = folder("turned");
        tr_io_refeda::sample::write_sample_project(&d).unwrap();
        let from = d.join("Demo.PcbDoc");
        // two parts with a 3D model beside the board's own ones
        let lib = d.join("Body.PcbLib");
        tr_io_refeda::sample::write_sample_body_pcblib(&lib).unwrap();
        let lib = tr_io_refeda::pcblib::read_pcblib(&lib).unwrap();
        let placed = (lib.iter().find(|f| f.name == "C0603M").unwrap()).placed("Body");
        let mut b = tr_model::BoardBuilder::from_board(board_of(read(&from).unwrap()));
        for k in 0..2 {
            let mut c = placed.component.clone();
            c.designator = format!("C{}", 70 + k);
            c.source = Some(tr_model::SourceLink {
                footprint_library: "Body".into(),
                ..Default::default()
            });
            let id = b.add_component_copy(&c, &placed.parts);
            b.set_footprint_records(id, placed.records.clone());
            b.translate(id, Point::new(mil(300.0), mil(300.0 + 200.0 * k as f64)));
        }
        let template = std::fs::read(&from).unwrap();
        tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &from).unwrap();
        let mut ed = BoardEditor::new(board_of(read(&from).unwrap()));
        let ids: Vec<ObjectId> = (ed.board.components().iter().rev())
            .map(|c| c.id.into())
            .collect();
        assert!(ids.len() >= 3 && ed.board.embedded_models().len() == 1);
        ed.rotate_by(&ids[..1], 37.5, "r");
        ed.edit_with("grid", |b| {
            let c = tr_model::ComponentId(ids[0].0);
            tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, c);
        });
        ed.flip_by(&ids[1..2], "f");
        ed.rotate_by(&ids[1..2], 90.0, "r");
        let names: Vec<String> = (ed.board.components().iter())
            .map(|c| c.designator.clone())
            .collect();
        let to = d.join("parts.PcbDoc");
        let bytes = || Ok(std::fs::read(&from).unwrap());
        write_board(&ed, bytes, &ids, &[], &to).unwrap();
        let back = board_of(read(&to).unwrap());
        for n in &names {
            assert_eq!(part(&back, n), part(&ed.board, n), "{n} in the snippet");
        }
        for inner in [&[][..], &[2, 3][..]] {
            let blank =
                tr_io_refeda::blank::blank_pcbdoc_bytes_of((4000.0, 4000.0), inner, &[]).unwrap();
            let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("x", &blank).unwrap();
            let Snippet::Board(s, bytes, _) = read(&to).unwrap() else {
                panic!("a sheet")
            };
            let (clip, _) = board_clip(*s, &bytes, b.stackup()).unwrap();
            let mut other = BoardEditor::new(b);
            for k in 0..2 {
                let o = PasteOptions {
                    create_nets: true,
                    ..PasteOptions::default()
                };
                let shift = tr_io_refeda::pcbwrite::shift_dimension_record;
                other.paste_special(&clip, Point::new(mil(700.0 * k as f64), 0), "x", o, shift);
            }
            let file = d.join(format!("other{}.PcbDoc", inner.len()));
            tr_io_refeda::pcbwrite::write_pcbdoc(&other.board, &blank, &file).unwrap();
            let saved = board_of(read(&file).unwrap());
            assert_eq!(saved.components().iter().count(), 2 * names.len());
            // the 3D model of the two parts, once
            let model = |b: &Board| {
                let m = b.embedded_models().iter();
                m.map(|m| (m.id.clone(), m.name.clone(), m.stream.is_some()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(model(&saved), model(&ed.board));
            for c in other.board.components().iter() {
                let n = &c.designator;
                assert_eq!(
                    part(&saved, n),
                    part(&other.board, n),
                    "{n} on another board"
                );
            }
        }
    }

    #[test]
    fn a_layer_the_file_cannot_name_is_refused_or_kept() {
        let d = folder("mech");
        let mut ed = four_layers();
        ed.edit_with("far", |b| {
            b.add_track(
                Layer::Mechanical(20),
                Point::ORIGIN,
                Point::new(mm(1.0), 0),
                mil(5.0),
                None,
            );
        });
        let to = d.join("mech.PcbDoc");
        let r = write_board(&ed, none, &all(&ed.board), &[], &to);
        match r {
            Ok(_) => assert_eq!(summary(&board_of(read(&to).unwrap())), summary(&ed.board)),
            Err(_) => assert!(!to.exists()),
        }
    }

    #[test]
    fn a_keepout_does_not_become_copper() {
        let d = folder("keepout");
        let mut ed = four_layers();
        let id = ed.board.tracks().iter().next().unwrap().id;
        ed.edit_with("keep-out", |b| {
            b.track_mut(id).unwrap().flags.keepout = true;
        });
        let n = ed.board.tracks().iter().count();
        let to = d.join("k.PcbDoc");
        let notes = write_board(&ed, none, &all(&ed.board), &[], &to).unwrap();
        assert_eq!(notes, ["1 keep-out object(s) are left out"]);
        assert_eq!(board_of(read(&to).unwrap()).tracks().iter().count(), n - 1);
        // the same for a board file somebody put into the folder
        let stack = ed.board.stackup().clone();
        let (clip, notes) = board_clip(ed.board, &[], &stack).unwrap();
        assert_eq!(clip.tracks.len(), n - 1);
        assert_eq!(notes, ["1 keep-out object(s) are left out"]);
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let d = folder("bad");
        tr_io_refeda::sample::write_sample_project(&d).unwrap();
        for name in ["Child.SchDoc", "Demo.PcbDoc"] {
            let good = std::fs::read(d.join(name)).unwrap();
            let bad = d.join(format!("bad {name}"));
            for bytes in [&b""[..], b"no compound file", &good[..good.len() / 3]] {
                std::fs::write(&bad, bytes).unwrap();
                assert!(read(&bad).is_err(), "{name}, {} bytes", bytes.len());
            }
        }
        assert!(read(&d.join("missing.SchDoc")).is_err());
        assert!(read(&d.join("Demo.PrjPcb")).is_err());
    }
}
