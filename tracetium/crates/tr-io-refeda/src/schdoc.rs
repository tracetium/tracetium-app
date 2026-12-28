//! SchDoc reader: OLE compound file, stream `FileHeader` = record stream (see [`crate::records`]).
//! Record 0 is the file header; then the sheet record (31) and all objects in drawing order. `OwnerIndex` refers to the
//! object index counted from the sheet record (= [`SchId`]). Coordinates: 10 mil units + `_Frac` (1/100000 unit).

use crate::records;
use std::io::Read;
use tr_model::sch::*;
use tr_model::units::{Coord, Point};

/// One schematic file unit (10 mil) in internal units.
pub const UNIT: Coord = 25_400_000;
/// One `_Frac` step (1e-5 unit) in internal units.
pub const FRAC: Coord = 254;

/// A length of a record. One beyond the range is 0; the readers refuse a file that holds one (`sheet_range::check`).
fn num(p: &Props, k: &str) -> Coord {
    crate::sheet_range::length(p, k).unwrap_or(0)
}

fn pt(p: &Props, kx: &str, ky: &str) -> Point {
    Point::new(num(p, kx), num(p, ky))
}

fn float(p: &Props, k: &str) -> f64 {
    p.get(k)
        .and_then(|v| v.trim().replace(',', ".").parse().ok())
        .unwrap_or(0.0)
}

fn int(p: &Props, k: &str) -> i64 {
    p.get_i64(k).unwrap_or(0)
}

/// Standard sheet sizes (style index → width, height in 10 mil units).
pub fn sheet_style_size(style: i64) -> (i64, i64) {
    tr_model::sch::standard_sheet_size(style)
}

/// A count key of a text record (`LocationCount`, `FontIdCount`) checked against the record body (QUEUE Q-250): every
/// counted point / font needs keys of at least one byte, so a count above the body length is a damaged record.
/// A negative or unreadable count is 0, as the reader has always taken it. `i` = record index (for the message).
pub(crate) fn count_key(i: usize, p: &Props, key: &str, body_len: usize) -> crate::Result<usize> {
    let n = p.get_i64(key).unwrap_or(0).max(0) as u64;
    if n > body_len as u64 {
        return Err(crate::Error::Format(format!(
            "record {i}: {key} {n} exceeds the record ({body_len} bytes)"
        )));
    }
    Ok(n as usize)
}

/// The place of a sheet entry on its edge (measured, Q-274): `DistanceFromTop` counts 100 mil steps,
/// `DistanceFromTop_Frac1` 1/10000 mil. Each key is left out when its part is zero. Values of a damaged file are
/// bounded, so that adding the distance to a place on the sheet cannot leave the coordinate range.
fn distance_from_top(p: &Props) -> Coord {
    let part = |k: &str| int(p, k).clamp(i32::MIN.into(), i32::MAX.into());
    part("DistanceFromTop") * 10 * UNIT + part("DistanceFromTop_Frac1") * FRAC
}

/// Write [`distance_from_top`]: both keys side by side where the record had one of them, else in the measured place
/// (after `Side`, before `Color`).
fn set_distance_from_top(p: &mut Props, distance: Coord) {
    let pos = |p: &Props, k: &str| p.0.iter().position(|(a, _)| a.eq_ignore_ascii_case(k));
    let old = [pos(p, "DistanceFromTop"), pos(p, "DistanceFromTop_Frac1")];
    let at = old.into_iter().flatten().min();
    p.remove("DistanceFromTop");
    p.remove("DistanceFromTop_Frac1");
    let mut at = at.or_else(|| pos(p, "Color")).unwrap_or(p.0.len());
    let whole = distance / (10 * UNIT);
    let frac = (distance - whole * 10 * UNIT) / FRAC;
    for (k, v) in [("DistanceFromTop", whole), ("DistanceFromTop_Frac1", frac)] {
        if v != 0 {
            p.0.insert(at, (k.into(), v.to_string()));
            at += 1;
        }
    }
}

/// The key of a parameter's Lock (measured): 1 = the name is read-only, 2 = the value, 3 = both, which is the closed
/// lock (Q-355); absent when unlocked. Any other value locks nothing and stays as read.
const READ_ONLY_STATE: &str = "ReadOnlyState";

/// The value of [`READ_ONLY_STATE`] for a parameter's `locked` and `half_lock`.
fn read_only_state(locked: bool, half: Option<HalfLock>) -> Option<&'static str> {
    match (locked, half) {
        (true, _) => Some("3"),
        (false, Some(HalfLock::Value)) => Some("2"),
        (false, Some(HalfLock::Name)) => Some("1"),
        (false, None) => None,
    }
}

fn object(id: u32, p: Props) -> SchObject {
    let rec = p.get_i64("RECORD").unwrap_or(-1);
    let kind = SchKind::from_record(rec.max(0) as u32);
    let mut o = SchObject::new(SchId(id), kind);
    o.owner = p.get_i64("OwnerIndex").map(|v| SchId(v as u32));
    o.owner_part = p.get_i64("OwnerPartId").unwrap_or(-1) as i32;
    o.owner_display_mode = int(&p, "OwnerPartDisplayMode") as i32;
    o.location = pt(&p, "Location.X", "Location.Y");
    if p.get("Corner.X").is_some() || p.get("Corner.Y").is_some() {
        o.corner = Some(pt(&p, "Corner.X", "Corner.Y"));
    }
    // capped by the record's own text size (QUEUE Q-250): an untrusted count never sizes an allocation
    let text: usize = p.0.iter().map(|(k, v)| k.len() + v.len() + 2).sum();
    let n = (int(&p, "LocationCount").max(0) as u64).min(text as u64) as usize;
    o.points = (1..=n)
        .map(|i| pt(&p, &format!("X{i}"), &format!("Y{i}")))
        .collect();
    o.radius = num(&p, "Radius");
    o.radius2 = num(&p, "SecondaryRadius");
    o.start_angle = float(&p, "StartAngle");
    o.end_angle = if p.get("EndAngle").is_some() {
        float(&p, "EndAngle")
    } else {
        360.0
    };
    o.color = int(&p, "Color") as u32;
    o.area_color = int(&p, "AreaColor") as u32;
    o.solid = p.flag("IsSolid");
    o.line_width = int(&p, "LineWidth").clamp(0, 3) as u8;
    o.text = p.get("Text").unwrap_or("").to_string();
    o.name = p.get("Name").unwrap_or("").to_string();
    o.font_id = int(&p, "FontID").max(1) as u16;
    o.orientation = (int(&p, "Orientation") & 3) as u8;
    o.justification = int(&p, "Justification") as u8;
    o.hidden = p.flag("IsHidden");
    o.mirrored = p.flag("IsMirrored");
    o.param_name_shown = kind == SchKind::Parameter && p.flag("ShowName");
    if kind == SchKind::Parameter {
        match p.get(READ_ONLY_STATE) {
            Some("1") => o.half_lock = Some(HalfLock::Name),
            Some("2") => o.half_lock = Some(HalfLock::Value),
            Some("3") => o.locked = true,
            _ => {}
        }
    }
    o.style = int(&p, "Style") as i32;
    match kind {
        SchKind::Component => {
            o.current_part = p.get_i64("CurrentPartId").unwrap_or(1) as i32;
            o.part_count = p.get_i64("PartCount").unwrap_or(1) as i32;
            o.display_mode = int(&p, "DisplayMode") as i32;
            o.name = p.get("LibReference").unwrap_or("").to_string();
        }
        SchKind::Pin => {
            let c = int(&p, "PinConglomerate");
            o.orientation = (c & 3) as u8;
            o.hidden = c & 0x04 != 0;
            o.show_name = c & 0x08 != 0;
            o.show_designator = c & 0x10 != 0;
            o.pin_length = num(&p, "PinLength");
            o.electrical = Some(PinElectrical::from_code(int(&p, "Electrical")));
            o.text = p.get("Designator").unwrap_or("").to_string();
        }
        SchKind::SheetSymbol => {
            let (w, h) = (num(&p, "XSize"), num(&p, "YSize"));
            o.corner = Some(Point::new(
                o.location.x.saturating_add(w),
                o.location.y.saturating_sub(h),
            ));
        }
        SchKind::SheetEntry => {
            o.style = int(&p, "Side") as i32;
            o.radius = distance_from_top(&p);
        }
        SchKind::Port => {
            o.radius = num(&p, "Width");
            o.radius2 = num(&p, "Height");
            o.style = int(&p, "Style") as i32;
            o.justification = int(&p, "Alignment") as u8;
        }
        _ => {}
    }
    o.props = p;
    o
}

fn sheet_from(file_name: &str, header: Props, rest: Vec<Props>) -> Sheet {
    let sp = rest.first().cloned().unwrap_or_default();
    let (width, height) = Sheet::record_size(&sp);
    let fonts = SchFont::table_from(&sp);
    let objects: Vec<SchObject> = rest
        .into_iter()
        .enumerate()
        .map(|(i, p)| object(i as u32, p))
        .collect();
    Sheet {
        file_name: file_name.to_string(),
        width,
        height,
        fonts,
        snap_grid: num(&sp, "SnapGridSize"),
        visible_grid: num(&sp, "VisibleGridSize"),
        area_color: int(&sp, "AreaColor") as u32,
        border: sp.flag("BorderOn"),
        objects,
        header,
        raw_header: None,
        additional: Vec::new(),
    }
}

/// Parse the `FileHeader` stream bytes. Every object keeps its original record bytes (`SchObject::raw`).
pub fn parse_file_header(file_name: &str, data: &[u8]) -> crate::Result<Sheet> {
    let raw = records::split_raw(data)?;
    let mut it = raw.into_iter();
    let (header, raw_header) = match it.next() {
        Some((0, bytes)) => {
            let p = records::parse_props(&bytes[4..]);
            if p.get("HEADER").is_none() {
                return Err(crate::Error::Format(
                    "missing schematic file header record".into(),
                ));
            }
            (p, bytes.to_vec())
        }
        _ => {
            return Err(crate::Error::Format(
                "missing schematic file header record".into(),
            ))
        }
    };
    let mut rest: Vec<Props> = Vec::new();
    let mut raws: Vec<Vec<u8>> = Vec::new();
    for (i, (kind, bytes)) in it.enumerate() {
        rest.push(if kind == 0 {
            let body = &bytes[4..];
            let p = records::parse_props(body);
            count_key(i, &p, "LocationCount", body.len())?;
            crate::sheet_range::check(i, &p)?;
            if i == 0 {
                // the sheet record: its font table (`SchFont::table_from`)
                count_key(i, &p, "FontIdCount", body.len())?;
            }
            p
        } else {
            Props(vec![
                ("RECORD".into(), format!("-{kind}")),
                ("BinaryLength".into(), (bytes.len() - 4).to_string()),
            ])
        });
        raws.push(bytes.to_vec());
    }
    let mut sheet = sheet_from(file_name, header, rest);
    sheet.raw_header = Some(raw_header);
    for (o, r) in sheet.objects.iter_mut().zip(raws) {
        o.raw = Some(r);
    }
    Ok(sheet)
}

/// Parse the `Additional` stream bytes (QUEUE Q-230; measured in RefEDA, reports/refeda-session Kind 4): the harness
/// objects of a sheet – connectors (record 215), their entries (216) and type labels (217), signal harnesses (218) –
/// live there, after a header record of their own. Object `i` = record `i` after that header; a child's `OwnerIndex`
/// counts in this list and is OMITTED when it is 0 (`OwnerIndexAdditionalList=T` marks every child). Binary records
/// are kept as `RECORD=-<kind>` like in `FileHeader`. A stream without its header record yields nothing. An object with a
/// place beyond the coordinate range is marked deleted ([`crate::sheet_range::left_out`]).
pub fn parse_additional(data: &[u8]) -> crate::Result<Vec<SchObject>> {
    let raw = records::split_raw_lenient(data)?;
    let mut it = raw.into_iter();
    if !it.next().is_some_and(|r| is_additional_header(&r)) {
        return Ok(Vec::new());
    }
    let mut list = it
        .enumerate()
        .map(|(i, (kind, bytes))| {
            let p = if kind == 0 {
                let body = &bytes[4..];
                let p = records::parse_props(body);
                count_key(i, &p, "LocationCount", body.len())?;
                p
            } else {
                Props(vec![
                    ("RECORD".into(), format!("-{kind}")),
                    ("BinaryLength".into(), (bytes.len() - 4).to_string()),
                ])
            };
            let child = p.flag("OwnerIndexAdditionalList");
            let mut o = object(i as u32, p);
            if child && o.owner.is_none() {
                o.owner = Some(SchId(0));
            }
            o.raw = Some(bytes.to_vec());
            Ok(o)
        })
        .collect::<crate::Result<Vec<_>>>()?;
    crate::sheet_range::leave_out(&mut list);
    Ok(list)
}

/// Serialise the `FileHeader` stream: untouched objects (with `raw`) are copied byte for byte, edited ones are written
/// from their properties. Object order = file order (IDs are record indices; `OwnerIndex` refers to them).
///
/// A text no record can hold is cut; [`write_schdoc`] refuses it.
pub fn write_file_header(sheet: &Sheet) -> Vec<u8> {
    file_header(sheet).0
}

/// The stream and whether every text written anew fits its record.
fn file_header(sheet: &Sheet) -> (Vec<u8>, crate::Result<()>) {
    let mut fits = Ok(());
    // deleted objects are dropped; owner references are renumbered (new index of every kept object)
    let mut map: Vec<Option<usize>> = Vec::with_capacity(sheet.objects.len());
    let mut n = 0usize;
    for o in &sheet.objects {
        map.push((!o.deleted).then(|| {
            n += 1;
            n - 1
        }));
    }
    let weight = n.to_string();
    let mut out = match &sheet.raw_header {
        Some(r) if sheet.header.get("Weight") == Some(weight.as_str()) => r.clone(),
        _ => {
            let mut h = sheet.header.clone();
            h.set("Weight", weight);
            records::write_text_record(&h)
        }
    };
    for o in sheet.objects.iter().filter(|o| !o.deleted) {
        let new_owner = o
            .owner
            .and_then(|w| map.get(w.0 as usize).copied().flatten());
        let renumber = o.owner.is_some() && new_owner != o.owner.map(|w| w.0 as usize);
        match (&o.raw, renumber) {
            (Some(r), false) => out.extend(r),
            _ => {
                let mut o = o.clone();
                if o.kind == SchKind::SheetEntry {
                    if let Some(symbol) = o.owner.and_then(|w| sheet.get(w)) {
                        o.radius = stored_distance(symbol, &o);
                    }
                }
                sync_props(&mut o);
                if renumber {
                    match new_owner {
                        Some(k) => o.props.set("OwnerIndex", k.to_string()),
                        None => o.props.remove("OwnerIndex"),
                    }
                }
                if fits.is_ok() {
                    let what = format!("{:?} {}", o.kind, o.id.0);
                    fits = records::check_text_record(&o.props, &what);
                }
                out.extend(records::write_text_record(&o.props));
            }
        }
    }
    (out, fits)
}

/// The nearest coordinate the file can hold (a multiple of [`FRAC`], halves up). The rule is the same on both sides of
/// zero, so a point and its neighbour a whole number of steps away stay exactly that far apart – unlike cutting
/// towards zero, which opened a pin whose end is at a negative coordinate (QUEUE Q-282). Every coordinate of a sheet
/// goes through here; a length whose far end is a connection point goes through [`stored_span`].
fn stored(c: Coord) -> Coord {
    let rest = c.rem_euclid(FRAC);
    let up = if rest * 2 >= FRAC { FRAC } else { 0 };
    (c - rest).saturating_add(up)
}

/// The length to store between two coordinates of which `from` is stored too: `to` comes back exactly where a wire
/// drawn to it is stored. Rounding the length on its own can put it one step beside (QUEUE Q-282).
fn stored_span(from: Coord, to: Coord) -> Coord {
    stored(to).saturating_sub(stored(from))
}

/// The length to store for a pin, see [`stored_span`].
fn stored_pin_length(o: &SchObject) -> Coord {
    let (a, Some(b)) = (o.location, o.checked_pin_end()) else {
        return o.pin_length;
    };
    match o.orientation & 3 {
        0 => stored_span(a.x, b.x),
        1 => stored_span(a.y, b.y),
        2 => stored_span(b.x, a.x),
        _ => stored_span(b.y, a.y),
    }
}

/// The distance to store for a sheet entry of `symbol`, see [`stored_span`].
fn stored_distance(symbol: &SchObject, entry: &SchObject) -> Coord {
    let Point { x, y } = symbol.location;
    let ends = match entry.style {
        2 | 3 => x.checked_add(entry.radius).map(|e| (x, e)),
        _ => y.checked_sub(entry.radius).map(|e| (e, y)),
    };
    ends.map_or(entry.radius, |(from, to)| stored_span(from, to))
}

fn set_num(p: &mut Props, k: &str, c: Coord) {
    let c = stored(c);
    let (whole, frac) = (c / UNIT, (c % UNIT) / FRAC);
    if whole != 0 || p.get(k).is_some() {
        p.set(k, whole.to_string());
    }
    let kf = format!("{k}_Frac");
    if frac != 0 {
        p.set(&kf, frac.to_string());
    } else {
        p.remove(&kf);
    }
}

fn set_flag(p: &mut Props, k: &str, v: bool) {
    if v {
        p.set(k, "T");
    } else {
        p.remove(k);
    }
}

/// A parameter of the sheet itself (no owner – `SheetNumber`, `DocumentNumber`, `SheetTotal` …): `(id, value)`.
pub fn sheet_parameter(sheet: &Sheet, name: &str) -> Option<(tr_model::sch::SchId, String)> {
    sheet
        .objects
        .iter()
        .find(|o| {
            !o.deleted
                && o.kind == tr_model::sch::SchKind::Parameter
                && o.owner.is_none()
                && o.name.eq_ignore_ascii_case(name)
        })
        .map(|o| (o.id, o.text.clone()))
}

/// Factory electrical grid range (40 mil): the value of a blank sheet (`HotSpotGridSize=4`), used when the electrical
/// grid is switched on in a sheet that stores no range (QUEUE Q-016).
pub const DEFAULT_HOTSPOT_GRID: Coord = 4 * UNIT;

/// The sheet's electrical grid (Document Options › Snap to Electrical Object Hotspots, sheet record `HotSpotGridOn` /
/// `HotSpotGridSize`): `(on, range)`. A missing `HotSpotGridOn` means off (the file stores only true flags).
pub fn hotspot_grid(sheet: &Sheet) -> (bool, Coord) {
    match sheet.objects.first() {
        Some(o) => (
            o.props.flag("HotSpotGridOn"),
            num(&o.props, "HotSpotGridSize"),
        ),
        None => (false, 0),
    }
}

/// Set the electrical grid of a sheet record (Document Options). Switching it on with no range stored takes
/// [`DEFAULT_HOTSPOT_GRID`].
pub fn set_hotspot_grid(sheet_record: &mut SchObject, on: bool, range: Coord) {
    let range = if on && range <= 0 {
        DEFAULT_HOTSPOT_GRID
    } else {
        range.max(0)
    };
    let p = &mut sheet_record.props;
    set_flag(p, "HotSpotGridOn", on);
    if range != num(p, "HotSpotGridSize") {
        p.set("HotSpotGridSize", (range / UNIT).to_string());
        set_num(p, "HotSpotGridSize", range);
    }
}

/// Set the snap grid size of a sheet record (Document Options › Snap Grid, `SnapGridSize`).
pub fn set_snap_grid(sheet_record: &mut SchObject, size: Coord) {
    let p = &mut sheet_record.props;
    if size > 0 && size != num(p, "SnapGridSize") {
        p.set("SnapGridSize", (size / UNIT).to_string());
        set_num(p, "SnapGridSize", size);
    }
}

/// Re-read the typed grid fields of a sheet (`snap_grid`, `visible_grid`) from its sheet record – after a Document
/// Options edit or its undo / redo (now [`Sheet::refresh_grids`], which undo / redo call themselves).
pub fn refresh_grids(sheet: &mut Sheet) {
    sheet.refresh_grids();
}

/// Snap to the sheet grid on / off (sheet record `SnapGridOn`; off = key removed, the file stores only true flags –
/// QUEUE Q-348).
pub fn set_snap_on(sheet_record: &mut SchObject, on: bool) {
    set_flag(&mut sheet_record.props, "SnapGridOn", on);
}

/// Bring an edited object's properties in line with its typed fields (only fields an editor changes: location, corner,
/// vertices, orientation, mirror, text, hidden). Keys whose decoded value already matches are left untouched, so an
/// object that was not really changed serialises exactly as read.
/// `Electrical` code of a pin type (inverse of [`PinElectrical::from_code`]; passive = 4).
pub fn electrical_code(e: PinElectrical) -> i64 {
    match e {
        PinElectrical::Input => 0,
        PinElectrical::Io => 1,
        PinElectrical::Output => 2,
        PinElectrical::OpenCollector => 3,
        PinElectrical::Passive => 4,
        PinElectrical::HiZ => 5,
        PinElectrical::OpenEmitter => 6,
        PinElectrical::Power => 7,
    }
}

pub fn sync_props(o: &mut SchObject) {
    let now = object(o.id.0, o.props.clone());
    let pin_length = stored_pin_length(o);
    let p = &mut o.props;
    if now.owner != o.owner {
        match o.owner {
            Some(w) => p.set("OwnerIndex", w.0.to_string()),
            None => p.remove("OwnerIndex"),
        }
    }
    if now.location.x != o.location.x {
        set_num(p, "Location.X", o.location.x);
    }
    if now.location.y != o.location.y {
        set_num(p, "Location.Y", o.location.y);
    }
    match o.kind {
        SchKind::SheetSymbol => {
            if let (Some(c), Some(c0)) = (o.corner, now.corner) {
                if c - o.location != c0 - now.location {
                    set_num(p, "XSize", stored_span(o.location.x, c.x));
                    set_num(p, "YSize", stored_span(c.y, o.location.y));
                }
            }
        }
        _ => {
            if let Some(c) = o.corner {
                if now.corner != Some(c) {
                    set_num(p, "Corner.X", c.x);
                    set_num(p, "Corner.Y", c.y);
                }
            }
        }
    }
    if now.points != o.points {
        p.set("LocationCount", o.points.len().to_string());
        for (i, q) in o.points.iter().enumerate() {
            set_num(p, &format!("X{}", i + 1), q.x);
            set_num(p, &format!("Y{}", i + 1), q.y);
        }
    }
    if o.kind == SchKind::SheetEntry {
        if now.style != o.style {
            if o.style == 0 {
                p.remove("Side");
            } else {
                p.set("Side", o.style.to_string());
            }
        }
        if now.radius != o.radius {
            set_distance_from_top(p, o.radius);
        }
    }
    if o.kind == SchKind::Pin {
        if now.orientation != o.orientation {
            let c = p.get_i64("PinConglomerate").unwrap_or(0);
            p.set(
                "PinConglomerate",
                ((c & !3) | (o.orientation as i64 & 3)).to_string(),
            );
        }
        if now.text != o.text {
            p.set("Designator", o.text.clone());
        }
        // pin Properties (owner click-test #4 item 2, library editor): name, length, electrical type, show flags
        if now.name != o.name {
            p.set("Name", o.name.clone());
        }
        if now.pin_length != o.pin_length {
            set_num(p, "PinLength", pin_length);
        }
        if now.electrical != o.electrical {
            if let Some(e) = o.electrical {
                p.set("Electrical", electrical_code(e).to_string());
            }
        }
        if (now.hidden, now.show_name, now.show_designator)
            != (o.hidden, o.show_name, o.show_designator)
        {
            let mut c = p.get_i64("PinConglomerate").unwrap_or(0) & !(0x04 | 0x08 | 0x10);
            if o.hidden {
                c |= 0x04;
            }
            if o.show_name {
                c |= 0x08;
            }
            if o.show_designator {
                c |= 0x10;
            }
            p.set("PinConglomerate", c.to_string());
        }
    } else {
        if now.orientation != o.orientation {
            if o.orientation == 0 {
                p.remove("Orientation");
            } else {
                p.set("Orientation", o.orientation.to_string());
            }
        }
        if matches!(o.kind, SchKind::Designator | SchKind::Parameter)
            && now.justification != o.justification
        {
            // a turned part's string kept readable (Q-364) turns its justification: `Justification` as read from
            // original files (0..8), absent when 0 (bottom left)
            if o.justification == 0 {
                p.remove("Justification");
            } else {
                p.set("Justification", o.justification.to_string());
            }
        }
        if now.text != o.text {
            p.set("Text", o.text.clone());
        }
        if now.hidden != o.hidden {
            set_flag(p, "IsHidden", o.hidden);
        }
        if o.kind == SchKind::Parameter && now.param_name_shown != o.param_name_shown {
            // Show Parameter Name (Q-340): `ShowName=T`, absent when off – as in original files
            set_flag(p, "ShowName", o.param_name_shown);
        }
        let state = read_only_state(o.locked, o.half_lock);
        if o.kind == SchKind::Parameter && read_only_state(now.locked, now.half_lock) != state {
            // only a changed lock touches the key; one that was 1 or 2 is gone after locking and unlocking (measured)
            match state {
                Some(v) => p.set(READ_ONLY_STATE, v),
                None => p.remove(READ_ONLY_STATE),
            }
        }
    }
    if o.kind == SchKind::Component && now.current_part != o.current_part {
        // the part of a multi-part component placed by Place › Part (QUEUE Q-015)
        p.set("CurrentPartId", o.current_part.to_string());
    }
    if now.mirrored != o.mirrored {
        set_flag(p, "IsMirrored", o.mirrored);
    }
    if now.color != o.color {
        p.set("Color", o.color.to_string());
    }
    if now.line_width != o.line_width {
        if o.line_width == 0 {
            p.remove("LineWidth");
        } else {
            p.set("LineWidth", o.line_width.to_string());
        }
    }
    if matches!(o.kind, SchKind::Ellipse | SchKind::EllipticalArc)
        && (now.radius, now.radius2) != (o.radius, o.radius2)
    {
        // turned by 90 degrees: the two radii change places
        coord_props(p, "Radius", o.radius);
        coord_props(p, "SecondaryRadius", o.radius2);
    }
    if now.start_angle != o.start_angle {
        p.set("StartAngle", format!("{:.3}", o.start_angle));
    }
    // only a curve has an end angle: a new object of another kind holds 0, where the reader takes 360 for a missing key
    let curve = matches!(
        o.kind,
        SchKind::Arc | SchKind::EllipticalArc | SchKind::Piechart
    );
    if curve && now.end_angle != o.end_angle {
        p.set("EndAngle", format!("{:.3}", o.end_angle));
    }
}

/// Write a SchDoc. `template` = the original file's bytes: every other stream (`Storage` images, `Additional`) is copied
/// from it unchanged; only `FileHeader` is rebuilt. Without a template only `FileHeader` is written (new sheets: R2).
pub fn write_schdoc(
    sheet: &Sheet,
    template: Option<&[u8]>,
    path: &std::path::Path,
) -> crate::Result<()> {
    let (header, fits) = file_header(sheet);
    fits?;
    let mut streams: Vec<(String, Vec<u8>)> = Vec::new();
    if let Some(t) = template {
        let mut comp = cfb::CompoundFile::open(std::io::Cursor::new(t))
            .map_err(|e| crate::Error::Format(format!("template is not a compound file: {e}")))?;
        let names: Vec<String> = comp
            .walk()
            .filter(|e| e.is_stream())
            .map(|e| e.path().to_string_lossy().replace('\\', "/"))
            .collect();
        for n in names {
            if n.eq_ignore_ascii_case("/FileHeader") {
                continue;
            }
            let mut data = Vec::new();
            comp.open_stream(&n)?.read_to_end(&mut data)?;
            streams.push((n, data));
        }
    }
    streams.push(("/FileHeader".into(), header));
    let tmp = crate::temp::Temp::beside(path, "SchDoc")?;
    crate::records::write_compound_like(tmp.path(), template, &streams)?;
    tmp.replace(path)?;
    Ok(())
}

/// Read a SchDoc from bytes of the compound file.
pub fn read_schdoc_bytes(file_name: &str, bytes: &[u8]) -> crate::Result<Sheet> {
    read_schdoc_bytes_reported(file_name, bytes).map(|(sheet, _)| sheet)
}

/// [`read_schdoc_bytes`] with one message for each harness object that was left out, or one for all of them.
pub fn read_schdoc_bytes_reported(
    file_name: &str,
    bytes: &[u8],
) -> crate::Result<(Sheet, Vec<String>)> {
    let mut comp = cfb::CompoundFile::open(std::io::Cursor::new(bytes))
        .map_err(|e| crate::Error::Format(format!("not a compound file: {e}")))?;
    let mut s = comp
        .open_stream("/FileHeader")
        .map_err(|e| crate::Error::Format(format!("no FileHeader stream: {e}")))?;
    let mut data = Vec::new();
    s.read_to_end(&mut data)?;
    drop(s);
    let mut sheet = parse_file_header(file_name, &data)?;
    // the harness objects (QUEUE Q-230); a damaged `Additional` stream must not cost the rest of the sheet
    let mut notes = Vec::new();
    if comp.is_stream("/Additional") {
        let mut extra = Vec::new();
        let read = (comp.open_stream("/Additional")).and_then(|mut a| a.read_to_end(&mut extra));
        let list = read
            .map_err(crate::Error::from)
            .and_then(|_| parse_additional(&extra));
        match list {
            Ok(list) => {
                sheet.additional = list;
                notes = crate::sheet_range::left_out(&sheet);
                notes.extend(additional_note(&extra, &sheet.additional));
            }
            Err(e) => notes.push(format!("harness objects not loaded: {e}")),
        }
    }
    Ok((sheet, notes))
}

/// What is wrong with an `Additional` stream that could be read: `list` holds what was found in it.
fn additional_note(data: &[u8], list: &[SchObject]) -> Option<String> {
    let records = match records::split_raw(data) {
        Err(e) if list.is_empty() => return Some(format!("harness objects not loaded: {e}")),
        Err(e) => return Some(format!("not all harness objects may be loaded: {e}")),
        Ok(records) => records,
    };
    // without its header record nothing of the stream is read
    let lost = list.is_empty() && !records.is_empty() && !is_additional_header(&records[0]);
    lost.then(|| "harness objects not loaded: missing header record".into())
}

fn is_additional_header((kind, bytes): &(u8, &[u8])) -> bool {
    *kind == 0 && records::parse_props(&bytes[4..]).get("HEADER").is_some()
}

pub fn read_schdoc(path: &std::path::Path) -> crate::Result<Sheet> {
    read_schdoc_reported(path).map(|(sheet, _)| sheet)
}

/// [`read_schdoc`] with the messages of [`read_schdoc_bytes_reported`].
pub fn read_schdoc_reported(path: &std::path::Path) -> crate::Result<(Sheet, Vec<String>)> {
    let bytes = std::fs::read(path)?;
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    read_schdoc_bytes_reported(&name, &bytes)
}

/// Give pasted / placed objects fresh `UniqueID`s (a copy must not share the identity of its original). A
/// component gets one even when it has none: a part placed from a library carries no id of its own, and the id is
/// what links its footprint on a board to it (QUEUE Q-044 – without it every such part had the same empty link).
pub fn fresh_unique_ids(objs: &mut [SchObject]) {
    for o in objs {
        if o.props.get("UniqueID").is_some() || o.kind == tr_model::sch::SchKind::Component {
            o.props.set("UniqueID", unique_id(fresh_seed()));
            o.touch();
        }
    }
}

/// Build an object from record properties (typed fields decoded exactly like the reader does).
pub fn object_from_props(id: u32, p: Props) -> SchObject {
    object(id, p)
}

/// A fresh `UniqueID` (8 upper-case letters, the form of the corpus records).
pub(crate) fn fresh_unique_id() -> String {
    unique_id(fresh_seed())
}

fn unique_id(seed: u64) -> String {
    // 8 upper-case letters like the records in the corpus; xorshift on a seed (time + counter)
    let mut x = seed ^ 0x9E37_79B9_7F4A_7C15;
    (0..8)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (b'A' + (x % 26) as u8) as char
        })
        .collect()
}

fn fresh_seed() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    t.wrapping_add(N.fetch_add(0x1234_5677, Ordering::Relaxed))
}

fn coord_props(p: &mut Props, k: &str, c: Coord) {
    set_num(p, k, c);
    if p.get(k).is_none() {
        p.set(k, "0");
    }
}

/// New objects as an editor places them – key order and default values as observed in the corpus records
/// (wire 27, net label 25, power port 17, port 18, junction 29). ID 0: `SheetEditor::add` assigns the real one.
pub mod new {
    use super::*;

    fn base(record: u32) -> Props {
        Props(vec![
            ("RECORD".into(), record.to_string()),
            ("OwnerPartId".into(), "-1".into()),
        ])
    }
    fn at(p: &mut Props, a: Point) {
        coord_props(p, "Location.X", a.x);
        coord_props(p, "Location.Y", a.y);
    }

    pub fn wire(points: &[Point]) -> SchObject {
        let mut p = base(27);
        p.set("LineWidth", "1");
        p.set("Color", "8388608");
        p.set("UniqueID", unique_id(fresh_seed()));
        p.set("LocationCount", points.len().to_string());
        for (i, q) in points.iter().enumerate() {
            coord_props(&mut p, &format!("X{}", i + 1), q.x);
            coord_props(&mut p, &format!("Y{}", i + 1), q.y);
        }
        object(0, p)
    }
    /// Bus (record 26): the key set of the wire record, line width 1 (small) like a new bus of the reference tool
    /// (measured in 26.10.1).
    pub fn bus(points: &[Point]) -> SchObject {
        let mut p = base(26);
        p.set("LineWidth", "1");
        p.set("Color", "8388608");
        p.set("UniqueID", unique_id(fresh_seed()));
        p.set("LocationCount", points.len().to_string());
        for (i, q) in points.iter().enumerate() {
            coord_props(&mut p, &format!("X{}", i + 1), q.x);
            coord_props(&mut p, &format!("Y{}", i + 1), q.y);
        }
        object(0, p)
    }
    /// Bus entry (record 37): a segment from `a` (Location) to `b` (Corner).
    pub fn bus_entry(a: Point, b: Point) -> SchObject {
        let mut p = base(37);
        at(&mut p, a);
        coord_props(&mut p, "Corner.X", b.x);
        coord_props(&mut p, "Corner.Y", b.y);
        p.set("LineWidth", "1");
        p.set("Color", "8388608");
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// Free text string (record 4, Place › Text String, P, T): keys and defaults of the free texts in the corpus
    /// (no owner, colour 8388608 = the most common free-text colour, font 1).
    pub fn text(a: Point, text: &str) -> SchObject {
        let mut p = base(4);
        at(&mut p, a);
        p.set("Color", "8388608");
        p.set("FontID", "1");
        p.set("Text", text);
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// Default text of a new text frame (the reference tool's factory default, probe A20261109T0822).
    pub const DEFAULT_TEXT_FRAME_TEXT: &str = "Type @ to refer to a designator";

    /// Text frame (record 28, Place › Text Frame, P, F) between two opposite corners: Location = lower-left,
    /// Corner = upper-right. Values = the reference tool's factory defaults for a new frame (read-only probe, oracle
    /// lane A20261109T0822): WordWrap T, ClipToRect T, no border, IsSolid T with white AreaColor, colours 0 (keys omitted), FontID 1,
    /// LineWidth 0 (smallest – key omitted like every zero value), TextMargin 5, Alignment 1 = left (the enum is
    /// absent / 0 = centre, 1 = left, 2 = right – oracle probe A20261109T1123). The default text is the caller's
    /// (`DEFAULT_TEXT_FRAME_TEXT`).
    pub fn text_frame(a: Point, b: Point, text: &str) -> SchObject {
        let mut p = base(28);
        at(&mut p, Point::new(a.x.min(b.x), a.y.min(b.y)));
        coord_props(&mut p, "Corner.X", a.x.max(b.x));
        coord_props(&mut p, "Corner.Y", a.y.max(b.y));
        // Color 0 and TextColor 0 are left out like every zero value: no RefEDA file holds `Color=0` /
        // `TextColor=0` on a text frame (Q-213 G3: 164 frames, 79 / 126 without the key) – absent reads as 0
        p.set("AreaColor", "16777215");
        p.set("IsSolid", "T");
        p.set("FontID", "1");
        p.set("WordWrap", "T");
        p.set("ClipToRect", "T");
        p.set("TextMargin_Frac", "5");
        p.set("Alignment", "1");
        p.set("Text", text);
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// Compile Mask directive (record 211, Place › Directives › Compile Mask, P, V, C – QUEUE Q-092): the key set
    /// of the corpus' one compile mask (`Location` = lower-left, `Corner` = upper-right, Color 128, AreaColor
    /// 16448250); placed active (no collapsed key).
    pub fn compile_mask(a: Point, b: Point) -> SchObject {
        let mut p = base(211);
        p.set("UniqueID", unique_id(fresh_seed()));
        at(&mut p, Point::new(a.x.min(b.x), a.y.min(b.y)));
        coord_props(&mut p, "Corner.X", a.x.max(b.x));
        coord_props(&mut p, "Corner.Y", a.y.max(b.y));
        p.set("Color", "128");
        p.set("AreaColor", "16448250");
        object(0, p)
    }
    /// Sheet line (record 6 polyline, Place › Drawing Tools › Line, P, D, L): corpus key set of the 95 free
    /// polylines – OwnerPartId -1, LineWidth 1 (92 of 95), no Color key (63 of 95, i.e. black).
    pub fn polyline(points: &[Point]) -> SchObject {
        let mut p = base(6);
        p.set("LineWidth", "1");
        p.set("UniqueID", unique_id(fresh_seed()));
        p.set("LocationCount", points.len().to_string());
        for (i, q) in points.iter().enumerate() {
            coord_props(&mut p, &format!("X{}", i + 1), q.x);
            coord_props(&mut p, &format!("Y{}", i + 1), q.y);
        }
        object(0, p)
    }
    /// Sheet polygon (record 7, Place › Drawing Tools › Polygon, P, D, Y): the reference tool's factory defaults
    /// (probe A20261109T0822): Color 16711680, AreaColor 12632256, IsSolid T, LineWidth 3 (large).
    pub fn polygon(points: &[Point]) -> SchObject {
        let mut p = base(7);
        p.set("LineWidth", "3");
        p.set("Color", "16711680");
        p.set("AreaColor", "12632256");
        p.set("IsSolid", "T");
        p.set("UniqueID", unique_id(fresh_seed()));
        p.set("LocationCount", points.len().to_string());
        for (i, q) in points.iter().enumerate() {
            coord_props(&mut p, &format!("X{}", i + 1), q.x);
            coord_props(&mut p, &format!("Y{}", i + 1), q.y);
        }
        object(0, p)
    }
    /// Sheet rectangle (record 14, Place › Drawing Tools › Rectangle, P, D, R): the reference tool's factory
    /// defaults (probe A20261109T0822): Color 128, AreaColor 11599871, IsSolid T, LineWidth 0 (smallest, key omitted).
    pub fn rect(a: Point, b: Point) -> SchObject {
        let mut p = base(14);
        at(&mut p, Point::new(a.x.min(b.x), a.y.min(b.y)));
        coord_props(&mut p, "Corner.X", a.x.max(b.x));
        coord_props(&mut p, "Corner.Y", a.y.max(b.y));
        p.set("Color", "128");
        p.set("AreaColor", "11599871");
        p.set("IsSolid", "T");
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// Sheet ellipse (record 8, Place › Drawing Tools › Ellipse, P, D, E): centre, X radius, Y radius; the reference
    /// tool's factory defaults (probe A20261109T0822): Color 16711680, AreaColor 12632256, IsSolid T, LineWidth 0.
    pub fn ellipse(c: Point, rx: Coord, ry: Coord) -> SchObject {
        let mut p = base(8);
        at(&mut p, c);
        coord_props(&mut p, "Radius", rx);
        coord_props(&mut p, "SecondaryRadius", ry);
        p.set("Color", "16711680");
        p.set("AreaColor", "12632256");
        p.set("IsSolid", "T");
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// Sheet arc (record 12, Place › Drawing Tools › Arc, P, D, A): centre, radius, start / end angle in degrees
    /// (counter-clockwise); key set of the one free corpus arc (LineWidth 1, Color 16711680, angles with 3 decimals).
    pub fn arc(c: Point, r: Coord, start: f64, end: f64) -> SchObject {
        let mut p = base(12);
        at(&mut p, c);
        coord_props(&mut p, "Radius", r);
        p.set("LineWidth", "1");
        p.set("StartAngle", format!("{start:.3}"));
        p.set("EndAngle", format!("{end:.3}"));
        p.set("Color", "16711680");
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// Generic No ERC marker (record 22, Place › Directives › Generic No ERC, P, V, N): corpus key set – red,
    /// symbol "Checkbox" (45 of the 67 corpus markers), active, suppressing all violations at its point.
    pub fn no_erc(a: Point) -> SchObject {
        let mut p = base(22);
        at(&mut p, a);
        p.set("Color", "255");
        p.set("Symbol", "Checkbox");
        p.set("IsActive", "T");
        p.set("SuppressAll", "T");
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// Sheet symbol (Place › Sheet Symbol, P, S) as clipboard objects: [0] = the symbol (record 15, `top_left` =
    /// its Location, size in internal units, corpus colours), [1] = sheet name (record 32) 100 mil above the top edge,
    /// [2] = file name (record 33) 100 mil below the bottom edge – owners clipboard-relative (OwnerIndex 0), the
    /// positions of the most common corpus instances.
    pub fn sheet_symbol(
        top_left: Point,
        x_size: Coord,
        y_size: Coord,
        name: &str,
        file: &str,
    ) -> Vec<SchObject> {
        let mut p = base(15);
        at(&mut p, top_left);
        coord_props(&mut p, "XSize", x_size);
        coord_props(&mut p, "YSize", y_size);
        p.set("Color", "128");
        p.set("AreaColor", "8454016");
        p.set("IsSolid", "T");
        p.set("UniqueID", unique_id(fresh_seed()));
        p.set("SymbolType", "Normal");
        // measured: the file name stands on the upper left corner, the designator one text height (font 10) above it
        let off = tr_model::units::mil(100.0);
        let child = |record: u32, a: Point, text: &str| {
            let mut c = Props(vec![
                ("RECORD".into(), record.to_string()),
                ("OwnerIndex".into(), "0".into()),
                ("OwnerPartId".into(), "-1".into()),
            ]);
            at(&mut c, a);
            c.set("Color", "8388608");
            c.set("FontID", "1");
            c.set("Text", text);
            c.set("UniqueID", unique_id(fresh_seed()));
            object(0, c)
        };
        vec![
            object(0, p),
            child(32, Point::new(top_left.x, top_left.y + off), name),
            child(33, top_left, file),
        ]
    }
    /// Parameter Set directive (record 43, Place › Directives › Parameter Set / Differential Pair – QUEUE Q-054) as
    /// clipboard objects: [0] = the directive with its hot spot at `a` (corpus key set: Location, Color, Name = the
    /// label, UniqueID; Orientation only when not 0), then one hidden parameter (record 41, OwnerIndex 0) per (name, value) – what
    /// makes the directive a net class (`ClassName`), half of a differential pair (`DifferentialPair` = `True`) or
    /// a pair class (`DifferentialPairClassName`).
    pub fn parameter_set(a: Point, label: &str, params: &[(&str, &str)]) -> Vec<SchObject> {
        let mut p = base(43);
        at(&mut p, a);
        p.set("Color", "255");
        p.set("Name", label);
        // Orientation 0 is left out: no RefEDA file holds `Orientation=0` on a parameter set (Q-213 G3: 68 sets,
        // 35 without the key) – absent reads as 0
        p.set("UniqueID", unique_id(fresh_seed()));
        let mut out = vec![object(0, p)];
        for (name, value) in params {
            let mut c = Props(vec![
                ("RECORD".into(), "41".into()),
                ("OwnerIndex".into(), "0".into()),
                ("OwnerPartId".into(), "-1".into()),
            ]);
            at(&mut c, a);
            c.set("Color", "8388608");
            c.set("FontID", "1");
            c.set("IsHidden", "T");
            c.set("Text", *value);
            c.set("Name", *name);
            c.set("UniqueID", unique_id(fresh_seed()));
            out.push(object(0, c));
        }
        out
    }
    /// A component parameter (record 41) owned by the part at record index `owner` – Properties › Parameters › Add.
    /// New parameters are hidden, like the reference tool's Add.
    pub fn parameter(owner: tr_model::sch::SchId, a: Point, name: &str, value: &str) -> SchObject {
        let mut p = Props(vec![
            ("RECORD".into(), "41".into()),
            ("OwnerIndex".into(), owner.0.to_string()),
            ("OwnerPartId".into(), "-1".into()),
        ]);
        at(&mut p, a);
        p.set("Color", "8388608");
        p.set("FontID", "1");
        p.set("IsHidden", "T");
        p.set("Text", value);
        p.set("Name", name);
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// The visible Comment a library part without one gets when it is placed: keys and order as measured.
    pub fn comment(owner: tr_model::sch::SchId, a: Point, text: &str) -> SchObject {
        let mut p = Props(vec![
            ("RECORD".into(), "41".into()),
            ("OwnerIndex".into(), owner.0.to_string()),
            ("IndexInSheet".into(), "-1".into()),
            ("OwnerPartId".into(), "-1".into()),
        ]);
        at(&mut p, a);
        p.set("Color", "8388608");
        p.set("FontID", "1");
        p.set("Text", text);
        p.set("Name", "Comment");
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// A sheet's own parameter (Tools › Annotation › Number Schematic Sheets, Q-073): no owner, hidden – the keys
    /// the corpus stores for `SheetNumber` / `DocumentNumber` / `SheetTotal` (`OwnerPartId=-1`, `ReadOnlyState=1`);
    /// `IndexInSheet` is left out (a fresh record has none – UNVERIFIED whether RefEDA wants it).
    pub fn sheet_parameter(name: &str, value: &str) -> SchObject {
        let p = Props(vec![
            ("RECORD".into(), "41".into()),
            ("OwnerPartId".into(), "-1".into()),
            ("Color".into(), "8388608".into()),
            ("FontID".into(), "1".into()),
            ("IsHidden".into(), "T".into()),
            ("Text".into(), value.into()),
            ("Name".into(), name.into()),
            ("ReadOnlyState".into(), "1".into()),
            ("UniqueID".into(), unique_id(fresh_seed())),
        ]);
        object(0, p)
    }
    /// A sheet entry (record 16, Place › Sheet Entry) owned by the sheet symbol at record index `owner`: `side`
    /// 0 left / 1 right (2 top / 3 bottom are read but no corpus file holds them), `distance` from the symbol's top
    /// edge (left / right) in internal units, `io_type` 0 unspecified, 1 output, 2 input, 3 bidirectional. Key set,
    /// key order and the constant values are those of every corpus entry: `Side` and `IOType` are written only
    /// when not 0, `IndexInSheet` is left out (a part of the corpus entries has none).
    pub fn sheet_entry(
        owner: tr_model::sch::SchId,
        side: i32,
        distance: Coord,
        name: &str,
        io_type: u8,
    ) -> SchObject {
        let mut p = Props(vec![
            ("RECORD".into(), "16".into()),
            ("OwnerIndex".into(), owner.0.to_string()),
            ("OwnerPartId".into(), "-1".into()),
        ]);
        if side != 0 {
            p.set("Side", side.to_string());
        }
        set_distance_from_top(&mut p, distance);
        p.set("Color", "128");
        p.set("AreaColor", "8454143");
        p.set("TextColor", "128");
        p.set("TextFontID", "1");
        p.set("TextStyle", "Full");
        p.set("Name", name);
        p.set("UniqueID", unique_id(fresh_seed()));
        if io_type != 0 {
            p.set("IOType", io_type.min(3).to_string());
        }
        p.set("ArrowKind", "Block & Triangle");
        object(0, p)
    }
    pub fn net_label(a: Point, text: &str) -> SchObject {
        let mut p = base(25);
        at(&mut p, a);
        p.set("Color", "128");
        p.set("FontID", "1");
        p.set("Text", text);
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// `style` as stored (2 = bar / arrow-less power symbol seen on the corpus), `orientation` 0..3 (90° steps).
    pub fn power_port(a: Point, text: &str, style: i32, orientation: u8) -> SchObject {
        let mut p = base(17);
        p.set("Style", style.to_string());
        p.set("ShowNetName", "T");
        at(&mut p, a);
        if orientation != 0 {
            p.set("Orientation", orientation.to_string());
        }
        p.set("Color", "128");
        p.set("FontID", "1");
        p.set("Text", text);
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// An Off Sheet Connector: the power port record with `IsCrossSheetConnector=T`. `style` 0 = Left, 1 = Right;
    /// keys, order and values (colour 255) are those of the measured record, where a style and an orientation of 0
    /// have no key (QUEUE Q-400).
    pub fn off_sheet_connector(a: Point, text: &str, style: i32, orientation: u8) -> SchObject {
        let mut p = base(17);
        if style != 0 {
            p.set("Style", style.to_string());
        }
        p.set("ShowNetName", "T");
        at(&mut p, a);
        if orientation != 0 {
            p.set("Orientation", orientation.to_string());
        }
        p.set("Color", "255");
        p.set("FontID", "1");
        p.set("Text", text);
        p.set("IsCrossSheetConnector", "T");
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    pub fn port(a: Point, name: &str) -> SchObject {
        port_typed(a, name, 0, None)
    }
    /// A port with I/O type `io_type` (0 unspecified, 1 output, 2 input, 3 bidirectional – the values of the
    /// corpus ports) and, when given, a fixed `width`: the stored `Width` (10 mil units + `Width_Frac`) without
    /// `AutoSize`, as on the corpus ports that carry no `AutoSize` key (QUEUE Q-405).
    pub fn port_typed(a: Point, name: &str, io_type: u8, width: Option<Coord>) -> SchObject {
        let mut p = base(18);
        // IOType 0 (unspecified) is left out: no RefEDA file holds `IOType=0` on a port (Q-213 G3: 222 ports,
        // 58 without the key) – absent reads as 0; a set one comes first, as in the corpus records
        if io_type != 0 {
            p.set("IOType", io_type.min(3).to_string());
        }
        p.set("Alignment", "1");
        p.set("Width", "80");
        if let Some(w) = width {
            set_num(&mut p, "Width", w);
        }
        at(&mut p, a);
        p.set("Color", "128");
        p.set("FontID", "1");
        p.set("AreaColor", "8454143");
        p.set("TextColor", "128");
        p.set("Name", name);
        p.set("UniqueID", unique_id(fresh_seed()));
        p.set("Height", "10");
        if width.is_none() {
            p.set("AutoSize", "T");
        }
        object(0, p)
    }
    /// A library pin (R5 library editor): passive, name + designator shown (PinConglomerate 0x38 | orientation, the
    /// value most corpus library pins carry – Q-377: 0x18 without the 0x20 bit occurs there too, both show the name), current part 1, `length` in internal units.
    pub fn pin(
        a: Point,
        name: &str,
        designator: &str,
        length: Coord,
        orientation: u8,
    ) -> SchObject {
        let mut p = Props(vec![
            ("RECORD".into(), "2".into()),
            ("OwnerPartId".into(), "1".into()),
        ]);
        p.set("FormalType", "1");
        p.set("Electrical", "4");
        p.set(
            "PinConglomerate",
            (0x38 | (orientation as i64 & 3)).to_string(),
        );
        coord_props(&mut p, "PinLength", length);
        at(&mut p, a);
        p.set("Name", name);
        p.set("Designator", designator);
        object(0, p)
    }
    /// Marks a graphic as the body of a symbol: `IsNotAccesible=T` (the spelling of the format).
    /// With it a click on the body selects the whole part in the reference tool, without it only the graphic
    /// (measured on a rectangle of a placed part, Q-452). Original sheets have it right after `OwnerIndex`; a record
    /// without an owner index gets it after `RECORD`, and it stays there when the placement appends `OwnerIndex` at the
    /// end. UNVERIFIED: that the order does not matter.
    pub fn symbol_body(p: &mut Props) {
        const KEY: &str = "IsNotAccesible";
        p.remove(KEY);
        let after = |k: &str| p.0.iter().position(|(a, _)| a.eq_ignore_ascii_case(k));
        let at = after("OwnerIndex")
            .or_else(|| after("RECORD"))
            .map_or(0, |i| i + 1);
        p.0.insert(at, (KEY.into(), "T".into()));
    }
    /// A drawing of Place › Drawing Tools as a part of the symbol that is open in the library editor: the keys of a
    /// symbol body and its line colour; a filled shape is filled with the line colour (an arrow head, a diode).
    pub fn in_symbol(mut o: SchObject) -> SchObject {
        let mut p = std::mem::take(&mut o.props);
        p.set("OwnerPartId", "1");
        symbol_body(&mut p);
        if p.get("RECORD") != Some("14") {
            p.set("Color", "8388608");
            if p.get("AreaColor").is_some() {
                p.set("AreaColor", "8388608");
            }
        }
        object(0, p)
    }
    /// Library graphics (R5 library editor): a line (record 13) from `a` to `b`, keys as in the corpus library lines.
    pub fn lib_line(a: Point, b: Point) -> SchObject {
        let mut p = Props(vec![
            ("RECORD".into(), "13".into()),
            ("OwnerPartId".into(), "1".into()),
        ]);
        symbol_body(&mut p);
        at(&mut p, a);
        coord_props(&mut p, "Corner.X", b.x);
        coord_props(&mut p, "Corner.Y", b.y);
        p.set("LineWidth", "1");
        p.set("Color", "8388608");
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    /// Library graphics: a solid rectangle (record 14) with corners `a` / `b` (colours of the default symbol body).
    pub fn lib_rect(a: Point, b: Point) -> SchObject {
        let (lo, hi) = (
            Point::new(a.x.min(b.x), a.y.min(b.y)),
            Point::new(a.x.max(b.x), a.y.max(b.y)),
        );
        let mut p = Props(vec![
            ("RECORD".into(), "14".into()),
            ("OwnerPartId".into(), "1".into()),
        ]);
        symbol_body(&mut p);
        at(&mut p, lo);
        coord_props(&mut p, "Corner.X", hi.x);
        coord_props(&mut p, "Corner.Y", hi.y);
        p.set("LineWidth", "1");
        p.set("Color", "128");
        p.set("AreaColor", "11599871");
        p.set("IsSolid", "T");
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
    pub fn junction(a: Point) -> SchObject {
        let mut p = base(29);
        at(&mut p, a);
        p.set("Color", "128");
        // placed by the user = manual: Locked=T (corpus: all 73 manual junctions; auto-junctions have no Locked key and
        // no UniqueID – Q-018)
        p.set("Locked", "T");
        p.set("UniqueID", unique_id(fresh_seed()));
        object(0, p)
    }
}

#[cfg(test)]
mod tests {
    use super::{stored, FRAC};

    #[test]
    fn a_coordinate_goes_to_the_nearest_file_step_alike_on_both_sides_of_zero() {
        for (c, want) in [
            (0, 0),
            (126, 0),
            (127, 254),
            (254, 254),
            (-127, 0),
            (-128, -254),
            (-254, -254),
            (-381, -254),
        ] {
            assert_eq!(stored(c), want, "{c}");
        }
        for c in -600..600 {
            assert_eq!(stored(c + 7 * FRAC), stored(c) + 7 * FRAC, "{c}");
            assert!((stored(c) - c).abs() <= FRAC / 2, "{c}");
        }
        // a damaged value stays in range
        assert!(stored(i64::MAX) > 0 && stored(i64::MIN + FRAC) < 0);
    }
}
