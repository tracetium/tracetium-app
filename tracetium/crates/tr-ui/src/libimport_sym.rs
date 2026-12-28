//! Q-301 step 7 (R14 phase 2): the symbols of a symbol library file of the other tool's format (`.kicad_sym`)
//! imported as new parts into a schematic library (.SchLib) of the open project. The file is read by
//! `tr_io_kicad::symbols` (read-only, size capped, newer format versions refused). Per symbol: unit 1 / body style 1
//! (what every unit shares included) → pins (number, name, electrical type, position, length) and body graphics
//! (rectangles, polylines, filled polygons, circles, arcs) in mil with Y up as the file; the designator prefix from
//! `Reference`, the `Value` as the part's comment, the description, the footprint model when a project footprint
//! library holds the `Footprint` name.
//! Pin connection points snap to the 10-mil file grid (1.27 mm / 50-mil pins stay exact); a shifted pin is named.
//! Everything not taken (other units, the alternate body style, texts, hidden pins shown, pin shapes) is a
//! warning, never dropped silently. Each part is written at once (temp file + read-back check + rename);
//! records a RefEDA opening is UNVERIFIED for (no oracle lane), as `create_symbol`'s.
use crate::project::{plain_text, push_model, OpenProject, SymbolError};
use std::path::Path;
use tr_io_kicad::symbols::{Graphic, LibPin, LibSymbol};
use tr_io_refeda::library_name::same_name;
use tr_io_refeda::schlib::{comment_object, LibEdit};
use tr_model::units::{mil, to_mil, Coord, Point};

/// At most this many symbols per request.
pub const MAX_IMPORT_SYMBOLS: usize = 50;

/// One part an import wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedPart {
    pub name: String,
    /// `<prefix>?`.
    pub designator: String,
    pub pins: usize,
    /// Body graphics written.
    pub graphics: usize,
    /// The footprint linked (its name as the footprint library spells it).
    pub footprint: Option<String>,
}

/// What a symbol import wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolImport {
    /// The library document as the project lists it.
    pub library: String,
    /// The library file was created by this call (and added to the project).
    pub created: bool,
    pub parts: Vec<ImportedPart>,
    /// Symbols not written, one sentence each (name taken, name not usable).
    pub skipped: Vec<String>,
    /// What was adapted or not taken, one sentence each.
    pub warnings: Vec<String>,
    /// The line for Messages / the tool's answer.
    pub message: String,
}

fn snap10(v: Coord) -> Coord {
    let g = mil(10.0);
    (v as f64 / g as f64).round() as Coord * g
}

fn fmt_mil(v: Coord) -> String {
    let m = to_mil(v);
    if (m - m.round()).abs() < 1e-6 {
        format!("{}", m.round() as i64)
    } else {
        format!("{m:.2}")
    }
}

/// The `Electrical` value of a pin type word of the file; None = no such type in the library format (→ Passive).
fn electrical(kind: &str) -> Option<u8> {
    Some(match kind {
        "input" => 0,
        "bidirectional" => 1,
        "output" => 2,
        "open_collector" => 3,
        "passive" => 4,
        "tri_state" => 5,
        "open_emitter" => 6,
        "power_in" | "power_out" => 7,
        _ => return None,
    })
}

fn edit(props: tr_model::sch::Props) -> LibEdit {
    LibEdit {
        props,
        record: None,
        untouched: false,
    }
}

/// A library object of the sheet constructors: a symbol body owned by part 1, line colour of the library lines.
fn lib_object(mut o: tr_model::sch::SchObject, solid: Option<bool>) -> LibEdit {
    tr_io_refeda::schdoc::sync_props(&mut o);
    o.props.set("OwnerPartId", "1");
    o.props.set("Color", "8388608");
    match solid {
        Some(true) => {
            o.props.set("AreaColor", "11599871");
            o.props.set("IsSolid", "T");
        }
        Some(false) => o.props.remove("IsSolid"),
        None => {}
    }
    tr_io_refeda::schdoc::new::symbol_body(&mut o.props);
    edit(o.props)
}

/// Centre, radius and the counter-clockwise start / end angle (degrees) of the arc through start, mid, end.
fn arc_through(s: Point, m: Point, e: Point) -> Option<(Point, Coord, f64, f64)> {
    let (ax, ay, bx, by, cx, cy) = (
        s.x as f64, s.y as f64, m.x as f64, m.y as f64, e.x as f64, e.y as f64,
    );
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-9 {
        return None;
    }
    let (a2, b2, c2) = (ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy);
    let ux = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d;
    let uy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d;
    let r = ((ax - ux).powi(2) + (ay - uy).powi(2)).sqrt();
    let ang = |x: f64, y: f64| (y - uy).atan2(x - ux).to_degrees().rem_euclid(360.0);
    let (sa, ma, ea) = (ang(ax, ay), ang(bx, by), ang(cx, cy));
    // counter-clockwise from the start, is the middle point met before the end?
    let ccw = (ma - sa).rem_euclid(360.0) < (ea - sa).rem_euclid(360.0);
    let (from, to) = if ccw { (sa, ea) } else { (ea, sa) };
    Some((
        Point::new(ux.round() as Coord, uy.round() as Coord),
        r.round() as Coord,
        from,
        to,
    ))
}

/// The objects of one part (component record first) and its pin count / graphics count / designator; sentences of
/// what was adapted go to `warnings`.
fn part_objects(
    s: &LibSymbol,
    comment: &str,
    warnings: &mut Vec<String>,
) -> (Vec<LibEdit>, usize, usize, String) {
    let text = |t: String| tr_io_refeda::records::parse_props(t.as_bytes());
    let name = &s.name;
    let mut objects = vec![edit(text(
        "|RECORD=1|PartCount=2|DisplayModeCount=1|OwnerPartId=-1|CurrentPartId=1|LibraryPath=*|AreaColor=11599871|Color=128".into(),
    ))];
    let units = s.unit_count();
    if units > 1 {
        warnings.push(format!(
            "symbol \"{name}\": units 2–{units} not imported (only unit 1)"
        ));
    }
    if s.has_alternate() {
        warnings.push(format!(
            "symbol \"{name}\": the alternate body style not imported"
        ));
    }
    let taken = s
        .parts
        .iter()
        .filter(|p| (p.unit == 0 || p.unit == 1) && (p.style == 0 || p.style == 1));
    let mut top = Coord::MIN;
    let (mut pins, mut graphics) = (0usize, 0usize);
    let mut pin_objects = Vec::new();
    let mut texts = 0usize;
    for part in taken {
        for p in &part.pins {
            pin_objects.push(pin_object(name, p, warnings));
            top = top.max(p.at.y.max(p.at.y + dir(p.angle).1 * p.length));
            pins += 1;
        }
        for g in &part.graphics {
            let o = match g {
                Graphic::Rect { a, b, filled, .. } => {
                    top = top.max(a.y.max(b.y));
                    lib_object(tr_io_refeda::schdoc::new::lib_rect(*a, *b), Some(*filled))
                }
                Graphic::Polyline { pts, filled, .. } => {
                    top = top.max(pts.iter().map(|p| p.y).max().unwrap_or(top));
                    if *filled && pts.len() >= 3 {
                        lib_object(tr_io_refeda::schdoc::new::polygon(pts), Some(true))
                    } else {
                        lib_object(tr_io_refeda::schdoc::new::polyline(pts), None)
                    }
                }
                Graphic::Circle {
                    center,
                    radius,
                    filled,
                    ..
                } => {
                    top = top.max(center.y + radius);
                    lib_object(
                        tr_io_refeda::schdoc::new::ellipse(*center, *radius, *radius),
                        Some(*filled),
                    )
                }
                Graphic::Arc {
                    start, mid, end, ..
                } => match arc_through(*start, *mid, *end) {
                    Some((c, r, a0, a1)) => {
                        top = top.max(start.y.max(mid.y).max(end.y));
                        lib_object(tr_io_refeda::schdoc::new::arc(c, r, a0, a1), None)
                    }
                    None => {
                        warnings.push(format!(
                            "symbol \"{name}\": an arc with its three points on one line not imported"
                        ));
                        continue;
                    }
                },
                Graphic::Text { .. } => {
                    texts += 1;
                    continue;
                }
            };
            objects.push(o);
            graphics += 1;
        }
    }
    if texts > 0 {
        warnings.push(format!(
            "symbol \"{name}\": {texts} body text{} not imported",
            if texts == 1 { "" } else { "s" }
        ));
    }
    // body graphics before the pins (Q-377): a sheet is painted in record order, so a filled body written after the
    // pins covers their names; the designator record below keeps the stream from ending with a pin
    let mut all = objects;
    all.extend(pin_objects);
    let raw = s.reference().trim().trim_end_matches('?');
    let prefix =
        if !raw.is_empty() && raw.len() <= 8 && raw.chars().all(|c| c.is_ascii_alphabetic()) {
            raw.to_string()
        } else {
            warnings.push(format!(
            "symbol \"{name}\": Reference {raw:?} is no designator prefix of 1–8 letters – U used"
        ));
            "U".to_string()
        };
    let designator = format!("{prefix}?");
    let y = if top == Coord::MIN {
        100
    } else {
        (to_mil(top) / 10.0).round() as i64 * 10 + 100
    };
    all.push(edit(text(format!(
        "|RECORD=34|OwnerPartId=-1|Location.X=0|Location.Y={}|Color=8388608|FontID=1|Text={designator}|Name=Designator",
        y / 10
    ))));
    all.push(comment_object(comment));
    (all, pins, graphics, designator)
}

/// Unit vector (in steps of the length) of a direction in degrees, a multiple of 90.
fn dir(angle: i32) -> (Coord, Coord) {
    match angle.rem_euclid(360) {
        90 => (0, 1),
        180 => (-1, 0),
        270 => (0, -1),
        _ => (1, 0),
    }
}

/// A pin record: the file's connection point (snapped to the 10-mil grid) is the pin's electrical end; the record's
/// location is its body end, its orientation points away from the body.
fn pin_object(sym: &str, p: &LibPin, warnings: &mut Vec<String>) -> LibEdit {
    let n = &p.number;
    let angle = ((p.angle as f64 / 90.0).round() as i32 * 90).rem_euclid(360);
    if angle != p.angle.rem_euclid(360) {
        warnings.push(format!(
            "symbol \"{sym}\" pin {n}: direction {}° turned to {angle}°",
            p.angle
        ));
    }
    let end = Point::new(snap10(p.at.x), snap10(p.at.y));
    let len = snap10(p.length).max(mil(10.0));
    if end != p.at || len != p.length {
        warnings.push(format!(
            "symbol \"{sym}\" pin {n}: moved onto the 10-mil grid (end {}, {} → {}, {} mil; length {} → {} mil)",
            fmt_mil(p.at.x),
            fmt_mil(p.at.y),
            fmt_mil(end.x),
            fmt_mil(end.y),
            fmt_mil(p.length),
            fmt_mil(len)
        ));
    }
    let (dx, dy) = dir(angle);
    let body = Point::new(end.x + dx * len, end.y + dy * len);
    let orientation = (((angle + 180) % 360) / 90) as u8;
    let mut o = tr_io_refeda::schdoc::new::pin(body, p.name.trim(), n.trim(), len, orientation);
    tr_io_refeda::schdoc::sync_props(&mut o);
    let code = electrical(&p.kind).unwrap_or_else(|| {
        warnings.push(format!(
            "symbol \"{sym}\" pin {n}: type {} written as passive",
            p.kind
        ));
        4
    });
    o.props.set("Electrical", code.to_string());
    if p.hidden {
        warnings.push(format!(
            "symbol \"{sym}\" pin {n}: hidden in the file, written visible"
        ));
    }
    if !p.shape.is_empty() && p.shape != "line" {
        warnings.push(format!(
            "symbol \"{sym}\" pin {n}: shape {} written as a plain line",
            p.shape
        ));
    }
    edit(o.props)
}

impl OpenProject {
    /// MCP `import_library_items` for a `.kicad_sym` file (Q-301 step 7): the symbols `wanted` (empty = all, at
    /// most [`MAX_IMPORT_SYMBOLS`]) → new parts in the schematic library `library` (as `create_symbol`: a project
    /// SchLib, or a new `.SchLib` in the project folder; None = the first project SchLib, else a new
    /// `<project>.SchLib`, added to the project). A name the library already has is skipped, never overwritten; a
    /// document of the library modified in the window refuses the import. Saved at once – no undo step.
    pub fn import_symbols(
        &mut self,
        path: &Path,
        library: Option<&str>,
        wanted: &[String],
    ) -> Result<SymbolImport, SymbolError> {
        use SymbolError::{Failed, Invalid};
        if self.is_kicad() {
            return Err(Invalid(
                "symbols are imported into a .SchLib of a .PrjPcb project – the symbol libraries of a .kicad_pro \
                 project are not written yet"
                    .into(),
            ));
        }
        let file = tr_io_kicad::symbols::read_symbol_lib_file(path)
            .map_err(|e| Failed(format!("{}: {e}", path.display())))?;
        let mut symbols: Vec<&LibSymbol> = Vec::new();
        if wanted.is_empty() {
            symbols.extend(file.symbols.iter());
        } else {
            for w in wanted {
                let Some(s) = file.symbol(w.trim()) else {
                    let names: Vec<&str> = file.symbols.iter().map(|s| s.name.as_str()).collect();
                    return Err(Invalid(format!(
                        "{} has no symbol {w:?} (it has: {})",
                        path.display(),
                        names.join(", ")
                    )));
                };
                if !symbols.iter().any(|x| std::ptr::eq(*x, s)) {
                    symbols.push(s);
                }
            }
        }
        if symbols.is_empty() {
            return Err(Invalid(format!("{} holds no symbol", path.display())));
        }
        if symbols.len() > MAX_IMPORT_SYMBOLS {
            return Err(Invalid(format!(
                "{} holds {} symbols – at most {MAX_IMPORT_SYMBOLS} per request; name them in symbols",
                path.display(),
                symbols.len()
            )));
        }
        let (mut doc, lib_path) = self.symbol_library(library)?;
        if let Some(d) = &doc {
            let prefix = format!("{}|", d.to_ascii_lowercase());
            let dirty = self.is_dirty(d)
                || self
                    .sheets
                    .keys()
                    .any(|k| k.to_ascii_lowercase().starts_with(&prefix) && self.is_dirty(k));
            if dirty {
                return Err(Invalid(format!(
                    "{d} is modified in the window – save or close it first (the import writes the library file at once)"
                )));
            }
        }
        let mut warnings = file.warnings.clone();
        let mut skipped = Vec::new();
        let mut parts = Vec::new();
        let mut created = false;
        for s in symbols {
            let name = s.name.trim();
            if name.is_empty()
                || name.len() > 31
                || name.contains(['/', '\\', ':', '!'])
                || plain_text("part name", name).is_err()
            {
                skipped.push(format!(
                    "symbol {name:?}: a part name has 1 to 31 characters without / \\ : ! |"
                ));
                continue;
            }
            if let Some(d) = &doc {
                let taken = match self.load_lib(d) {
                    Ok(l) => l.iter().any(|c| same_name(&c.name, name)),
                    Err(e) => return Err(Failed(e.clone())),
                };
                if taken {
                    skipped.push(format!(
                        "symbol \"{name}\": {d} already has a part {name} – not overwritten"
                    ));
                    continue;
                }
            }
            // `~` is an empty text in this format
            let mut comment = Some(s.value().trim()).filter(|v| *v != "~").unwrap_or("");
            if plain_text("comment", comment).is_err() {
                warnings.push(format!(
                    "symbol \"{name}\": Value holds a '|' or a control character – not stored as comment"
                ));
                comment = "";
            }
            let (mut objects, pins, graphics, designator) = part_objects(s, comment, &mut warnings);
            if pins == 0 {
                skipped.push(format!(
                    "symbol \"{name}\": no pin in unit 1 – not imported"
                ));
                continue;
            }
            let mut descr = s.description().trim().to_string();
            if plain_text("description", &descr).is_err() {
                warnings.push(format!(
                    "symbol \"{name}\": description holds a '|' or a control character – not stored"
                ));
                descr.clear();
            }
            let fp = s.footprint().trim();
            let fp = fp.rsplit(':').next().unwrap_or(fp).trim();
            let mut footprint = None;
            if !fp.is_empty() {
                match self.project_footprint(fp) {
                    Some(m) => {
                        footprint = Some(m.1.clone());
                        push_model(&mut objects, &m);
                    }
                    None => warnings.push(format!(
                        "symbol \"{name}\": no project footprint library holds {fp} – the part has no footprint model"
                    )),
                }
            }
            let (d, new) = self.write_lib_part(doc.clone(), &lib_path, name, &descr, &objects)?;
            created |= new;
            doc = Some(d);
            parts.push(ImportedPart {
                name: name.to_string(),
                designator,
                pins,
                graphics,
                footprint,
            });
        }
        let Some(library) = doc.filter(|_| !parts.is_empty()) else {
            return Err(Invalid(format!(
                "nothing imported – {}",
                skipped.join("; ")
            )));
        };
        let src = path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
        let mut message = format!(
            "Imported {} from {src} into {library}: {}",
            if parts.len() == 1 {
                "1 part".to_string()
            } else {
                format!("{} parts", parts.len())
            },
            names.join(", ")
        );
        if created {
            message.push_str(" – created the library and added it to the project");
        }
        if !skipped.is_empty() {
            message.push_str(&format!(" – {} skipped", skipped.len()));
        }
        message.push_str(" (saved at once; undo does not take it back)");
        Ok(SymbolImport {
            library,
            created,
            parts,
            skipped,
            warnings,
            message,
        })
    }
}
