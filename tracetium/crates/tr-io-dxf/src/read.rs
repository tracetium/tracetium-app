//! The sections of the file and its objects.
use crate::groups::{int, letters, number, CodePage, Group, Groups};
use crate::text::{paragraph, plain};
use crate::{
    Across, Corner, Drawing, DxfError, DxfLayer, Entity, Shape, TextItem, Unit, Up, MAX_FILE,
    MAX_LAYERS, MAX_TEXT,
};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

/// Read the drawing in file `path`.
pub fn read_file(path: &Path) -> Result<Drawing, DxfError> {
    let io = |e: std::io::Error| DxfError::Io(e.to_string());
    let file = std::fs::File::open(path).map_err(io)?;
    let len = file.metadata().map_err(io)?.len();
    if len > MAX_FILE {
        return Err(DxfError::TooLarge(len));
    }
    let mut data = Vec::new();
    // a file that grows, or a device without a length, still ends at the limit
    file.take(MAX_FILE + 1).read_to_end(&mut data).map_err(io)?;
    read(&data)
}

/// Read a drawing from the bytes of its file.
pub fn read(data: &[u8]) -> Result<Drawing, DxfError> {
    if data.len() as u64 > MAX_FILE {
        return Err(DxfError::TooLarge(data.len() as u64));
    }
    if data.starts_with(b"AutoCAD Binary DXF") {
        return Err(DxfError::Binary);
    }
    if data.starts_with(b"AC10") {
        return Err(DxfError::Dwg);
    }
    let mut r = Reader::default();
    r.file(data)?;
    r.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Section {
    #[default]
    None,
    /// `SECTION` was read, its name comes next.
    Named,
    Header,
    Tables,
    Entities,
    Other,
}

/// Why an object is not taken over.
enum Skip {
    /// Counted under this name.
    Kind(String),
    /// A needed value is missing or no number.
    Damaged,
    TooManyLayers,
}

type Taken = Result<Shape, Skip>;

const DAMAGED: &str = "damaged objects";

fn kind(k: &str) -> Skip {
    Skip::Kind(k.to_string())
}

#[derive(Default)]
struct Reader {
    out: Drawing,
    section: Section,
    sections: usize,
    /// The header variable whose value comes next.
    variable: Vec<u8>,
    page: CodePage,
    metric: Option<bool>,
    layer_of: HashMap<Vec<u8>, usize>,
    /// Layer names of the layer table that are off or frozen.
    hidden: HashSet<Vec<u8>>,
    /// The polyline whose corners are being read.
    poly: Option<Poly>,
    raised: usize,
    tapered: usize,
    wrapped: usize,
    shortened: usize,
    lost_letters: usize,
    /// Texts fitted between two points, placed from the first one.
    fitted: usize,
}

struct Poly {
    /// The layer and the corners, or why the polyline is not taken over.
    head: Result<usize, Skip>,
    flip: bool,
    closed: bool,
    width: (f64, f64),
    corners: Vec<Corner>,
    /// The polyline or one of its corners does not lie at height 0.
    raised: bool,
}

/// The values of one object.
struct Values<'g, 'a>(&'g [Group<'a>]);

impl<'a> Values<'_, 'a> {
    fn raw(&self, code: i32) -> Option<&'a [u8]> {
        self.0.iter().find(|g| g.0 == code).map(|g| g.1)
    }
    /// A number the object cannot do without.
    fn need(&self, code: i32) -> Result<f64, Skip> {
        self.raw(code).and_then(number).ok_or(Skip::Damaged)
    }
    /// A number with a default; a value that is there and no number is damage.
    fn or(&self, code: i32, default: f64) -> Result<f64, Skip> {
        match self.raw(code) {
            None => Ok(default),
            Some(v) => number(v).ok_or(Skip::Damaged),
        }
    }
    fn whole(&self, code: i32) -> Result<i64, Skip> {
        match self.raw(code) {
            None => Ok(0),
            Some(v) => int(v).ok_or(Skip::Damaged),
        }
    }
    /// Is the object seen from below (its own plane has the Z axis down)? An object in any other plane than the sheet
    /// is not flat.
    fn seen_from_below(&self) -> Result<bool, Skip> {
        let (x, y, z) = (self.or(210, 0.0)?, self.or(220, 0.0)?, self.or(230, 1.0)?);
        let len = (x * x + y * y + z * z).sqrt();
        if len <= 0.0 {
            return Err(Skip::Damaged);
        }
        if x.abs() > 1e-6 * len || y.abs() > 1e-6 * len {
            return Err(kind("objects in a tilted plane"));
        }
        Ok(z < 0.0)
    }
}

/// The names of what is not read, in the words of a user of a CAD program.
fn plural(kind: &str) -> String {
    let known = match kind {
        "INSERT" => "blocks",
        "SPLINE" => "splines",
        "ELLIPSE" => "ellipses",
        "HATCH" | "MPOLYGON" => "hatches",
        "SOLID" | "TRACE" => "filled shapes",
        "3DFACE" | "3DSOLID" | "BODY" | "REGION" | "SURFACE" | "MESH" => "3D objects",
        "DIMENSION" | "ARC_DIMENSION" | "LARGE_RADIAL_DIMENSION" => "dimensions",
        "LEADER" | "MLEADER" | "MULTILEADER" => "leaders",
        "POINT" => "points",
        "MLINE" => "multilines",
        "RAY" | "XLINE" => "endless lines",
        "IMAGE" | "WIPEOUT" => "images",
        "ATTRIB" | "ATTDEF" => "block attributes",
        "ACAD_TABLE" => "tables",
        "TOLERANCE" => "tolerance frames",
        "OLE2FRAME" | "OLEFRAME" => "embedded objects",
        // the frame of the sheet in paper space, no object of the drawing
        "VIEWPORT" => "viewports",
        k => {
            // a name from the file: only what can be a name, and short
            let name: String = k
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(32)
                .collect();
            return format!(
                "{} objects",
                if name.is_empty() { "nameless" } else { &name }
            );
        }
    };
    known.to_string()
}

impl Reader {
    fn file(&mut self, data: &[u8]) -> Result<(), DxfError> {
        let mut g = Groups::new(data);
        // the object being read; `None` before the first and after the end of a section
        let mut object: Option<&[u8]> = None;
        let mut values: Vec<Group> = Vec::new();
        // the rest of an object after code 101 belongs to an embedded object with codes of its own
        let mut embedded = false;
        while let Some(pair) = g.next() {
            let (code, value) = match pair {
                Ok(p) => p,
                Err(bad) if self.sections == 0 => {
                    return Err(DxfError::NotDxf(format!(
                        "line {} should be a group code",
                        bad.line
                    )))
                }
                Err(bad) => {
                    self.out.notes.push(format!(
                        "The file is damaged at line {}: the objects before it are read, the rest is not.",
                        bad.line
                    ));
                    if object.is_some() && self.section == Section::Entities {
                        self.skip(DAMAGED);
                    }
                    return Ok(());
                }
            };
            if code != 0 {
                match self.section {
                    Section::Named if code == 2 => {
                        self.section = match value.trim_ascii() {
                            b"HEADER" => Section::Header,
                            b"TABLES" => Section::Tables,
                            b"ENTITIES" => Section::Entities,
                            _ => Section::Other,
                        }
                    }
                    Section::Header => self.header(code, value),
                    Section::Tables | Section::Entities if object.is_some() => {
                        embedded |= code == 101;
                        if !embedded && code < 1000 {
                            values.push((code, value));
                        }
                    }
                    _ => {}
                }
                continue;
            }
            // code 0: the object before it is complete
            if let Some(name) = object.take() {
                match self.section {
                    Section::Tables => self.table_row(name, &values),
                    Section::Entities => self.entity(name, &values)?,
                    _ => {}
                }
            }
            values.clear();
            embedded = false;
            match value.trim_ascii() {
                b"SECTION" => {
                    self.end_polyline()?;
                    self.section = Section::Named;
                    self.sections += 1;
                }
                b"ENDSEC" => {
                    self.end_polyline()?;
                    self.section = Section::None;
                }
                b"EOF" => {
                    self.end_polyline()?;
                    if self.sections == 0 {
                        return Err(DxfError::NotDxf("it has no sections".into()));
                    }
                    return Ok(());
                }
                name => object = Some(name),
            }
        }
        if self.sections == 0 {
            return Err(DxfError::NotDxf("it has no sections".into()));
        }
        if object.is_some() && self.section == Section::Entities {
            self.skip(DAMAGED);
        }
        self.out.notes.push(
            "The file ends too early: the objects before the end are read, more may be missing."
                .into(),
        );
        Ok(())
    }

    fn header(&mut self, code: i32, value: &[u8]) {
        if code == 9 {
            self.variable = value.trim_ascii().to_vec();
            return;
        }
        match self.variable.as_slice() {
            b"$INSUNITS" => self.out.unit = int(value).and_then(Unit::of_insunits),
            b"$MEASUREMENT" => self.metric = int(value).map(|m| m != 0),
            b"$DWGCODEPAGE" if value.trim_ascii().ends_with(b"1250") => {
                self.page = CodePage::CentralEuropean;
            }
            _ => {}
        }
        self.variable.clear();
    }

    fn table_row(&mut self, name: &[u8], values: &[Group]) {
        let v = Values(values);
        if name != b"LAYER" {
            return;
        }
        if let Some(layer) = v.raw(2) {
            let off = v.raw(62).and_then(int).is_some_and(|c| c < 0);
            let frozen = v.raw(70).and_then(int).is_some_and(|f| f & 1 != 0);
            if off || frozen {
                self.hidden.insert(layer.trim_ascii().to_vec());
            }
        }
    }

    fn skip(&mut self, what: &str) {
        *self.out.left_out.entry(what.to_string()).or_default() += 1;
    }

    fn left_out(&mut self, why: Skip) -> Result<(), DxfError> {
        match why {
            Skip::Kind(k) => self.skip(&k),
            Skip::Damaged => self.skip(DAMAGED),
            Skip::TooManyLayers => return Err(DxfError::TooManyLayers),
        }
        Ok(())
    }

    /// The index of the object's layer. Only a layer with an object that is taken over gets one.
    fn layer(&mut self, v: &Values) -> Result<usize, Skip> {
        let name = v.raw(8).map_or(&b"0"[..], |n| n.trim_ascii());
        if let Some(i) = self.layer_of.get(name) {
            return Ok(*i);
        }
        if self.out.layers.len() >= MAX_LAYERS {
            return Err(Skip::TooManyLayers);
        }
        let i = self.out.layers.len();
        self.layer_of.insert(name.to_vec(), i);
        // the longest name the format knows has 255 letters
        let shown: String = plain(&letters(name, self.page))
            .chars()
            .filter(|c| !c.is_control())
            .take(255)
            .collect();
        self.out.layers.push(DxfLayer {
            name: shown,
            hidden: self.hidden.contains(name),
            ..Default::default()
        });
        Ok(i)
    }

    fn add(&mut self, layer: usize, shape: Shape) {
        if let Some(l) = self.out.layers.get_mut(layer) {
            match shape {
                Shape::Text(_) => l.texts += 1,
                _ => l.lines += 1,
            }
        }
        self.out.entities.push(Entity { layer, shape });
    }

    fn entity(&mut self, name: &[u8], values: &[Group]) -> Result<(), DxfError> {
        let v = Values(values);
        if self.poly.is_some() {
            match name {
                b"VERTEX" => {
                    self.vertex(&v);
                    return Ok(());
                }
                b"SEQEND" => return self.end_polyline(),
                // the end of the polyline is missing
                _ => self.end_polyline()?,
            }
        }
        if name == b"POLYLINE" {
            self.begin_polyline(&v);
            return Ok(());
        }
        // the corners of a polyline that is not there, the end of a block's attributes
        if name == b"SEQEND" {
            return Ok(());
        }
        let taken = on_the_sheet(&v).and_then(|()| {
            let shape = self.shape(name, &v)?;
            Ok((self.layer(&v)?, shape))
        });
        match taken {
            Ok((layer, shape)) => {
                self.add(layer, shape);
                Ok(())
            }
            Err(why) => self.left_out(why),
        }
    }

    fn shape(&mut self, name: &[u8], v: &Values) -> Taken {
        match name {
            b"LINE" => {
                let (a, b) = (
                    corner(v.need(10)?, v.need(20)?),
                    corner(v.need(11)?, v.need(21)?),
                );
                self.height(v, &[30, 31])?;
                Ok(Shape::Path {
                    corners: vec![a, b],
                    closed: false,
                })
            }
            b"CIRCLE" | b"ARC" => {
                let flip = v.seen_from_below()?;
                let (x, y, radius) = (v.need(10)?, v.need(20)?, v.need(40)?);
                if radius <= 0.0 {
                    return Err(Skip::Damaged);
                }
                self.height(v, &[30])?;
                let x = if flip { -x } else { x };
                if name == b"CIRCLE" {
                    return Ok(Shape::Circle { x, y, radius });
                }
                let (start, end) = (v.need(50)?, v.need(51)?);
                let (start, end) = if flip {
                    (180.0 - end, 180.0 - start)
                } else {
                    (start, end)
                };
                Ok(Shape::Arc {
                    x,
                    y,
                    radius,
                    start,
                    end,
                })
            }
            b"LWPOLYLINE" => self.light_polyline(v),
            b"TEXT" => self.text(v),
            b"MTEXT" => self.paragraph_text(v),
            _ => Err(Skip::Kind(plural(&letters(name, CodePage::Western)))),
        }
    }

    /// Notes an object that does not lie at height 0.
    fn height(&mut self, v: &Values, codes: &[i32]) -> Result<(), Skip> {
        self.raised += usize::from(off_the_sheet(v, codes)?);
        Ok(())
    }

    /// The width of an edge from its two ends.
    fn width(&mut self, start: f64, end: f64) -> f64 {
        if (start - end).abs() > 1e-9 {
            self.tapered += 1;
        }
        start.max(end).max(0.0)
    }

    fn light_polyline(&mut self, v: &Values) -> Taken {
        let flip = v.seen_from_below()?;
        let closed = v.whole(70)? & 1 != 0;
        let all = v.or(43, 0.0)?;
        self.height(v, &[38])?;
        let mut corners: Vec<Corner> = Vec::new();
        // width at the start and the end of the current corner's edge
        let mut width = (0.0, 0.0);
        let mut y_given = true;
        for (code, value) in v.0 {
            match code {
                10 => {
                    if !y_given {
                        return Err(Skip::Damaged);
                    }
                    if let Some(c) = corners.last_mut() {
                        c.width = self.width(width.0, width.1);
                    }
                    width = (all, all);
                    let x = number(value).ok_or(Skip::Damaged)?;
                    corners.push(corner(x, 0.0));
                    y_given = false;
                }
                20 | 40 | 41 | 42 => {
                    let n = number(value).ok_or(Skip::Damaged)?;
                    let Some(c) = corners.last_mut() else {
                        continue;
                    };
                    match code {
                        20 => {
                            c.y = n;
                            y_given = true;
                        }
                        40 => width.0 = n,
                        41 => width.1 = n,
                        _ => c.bulge = n,
                    }
                }
                _ => {}
            }
        }
        if let Some(c) = corners.last_mut() {
            c.width = self.width(width.0, width.1);
        }
        if !y_given || corners.len() < 2 {
            return Err(Skip::Damaged);
        }
        if flip {
            mirror(&mut corners);
        }
        Ok(Shape::Path { corners, closed })
    }

    fn begin_polyline(&mut self, v: &Values) {
        let mut p = Poly {
            head: Err(Skip::Damaged),
            flip: false,
            closed: false,
            width: (0.0, 0.0),
            corners: Vec::new(),
            raised: false,
        };
        p.head = (|| {
            on_the_sheet(v)?;
            let flags = v.whole(70)?;
            if flags & (16 | 64) != 0 {
                return Err(kind("3D objects"));
            }
            p.closed = flags & 1 != 0;
            p.flip = v.seen_from_below()?;
            p.width = (v.or(40, 0.0)?, v.or(41, 0.0)?);
            p.raised = off_the_sheet(v, &[30])?;
            self.layer(v)
        })();
        self.poly = Some(p);
    }

    fn vertex(&mut self, v: &Values) {
        let Some(mut p) = self.poly.take() else {
            return;
        };
        if p.head.is_ok() {
            // 16 = a control point of a smoothed polyline, not a corner of the drawn one; the corners of a 3D
            // polyline (flag 8) have their own Z, which is projected onto the sheet and noted like any other height
            let corner = v.whole(70).and_then(|f| {
                if f & 16 != 0 {
                    return Ok(None);
                }
                p.raised |= off_the_sheet(v, &[30])?;
                let width = self.width(v.or(40, p.width.0)?, v.or(41, p.width.1)?);
                Ok(Some(Corner {
                    x: v.need(10)?,
                    y: v.need(20)?,
                    bulge: v.or(42, 0.0)?,
                    width,
                }))
            });
            match corner {
                Ok(c) => p.corners.extend(c),
                Err(why) => p.head = Err(why),
            }
        }
        self.poly = Some(p);
    }

    fn end_polyline(&mut self) -> Result<(), DxfError> {
        let Some(mut p) = self.poly.take() else {
            return Ok(());
        };
        match p.head {
            Ok(_) if p.corners.len() < 2 => self.skip(DAMAGED),
            Ok(layer) => {
                if p.flip {
                    mirror(&mut p.corners);
                }
                self.raised += usize::from(p.raised);
                let (corners, closed) = (p.corners, p.closed);
                self.add(layer, Shape::Path { corners, closed });
            }
            Err(why) => self.left_out(why)?,
        }
        Ok(())
    }

    /// The letters of a value, at most [`MAX_TEXT`]; notes what is lost.
    fn letters(&mut self, value: &[u8]) -> String {
        // a control sequence is longer than the letter it stands for
        let value = value.get(..MAX_TEXT * 16).unwrap_or(value);
        let s = letters(value, self.page);
        self.lost_letters += usize::from(s.contains(char::REPLACEMENT_CHARACTER));
        s
    }

    fn shorten(&mut self, line: String) -> String {
        if line.chars().count() <= MAX_TEXT {
            return line;
        }
        self.shortened += 1;
        line.chars().take(MAX_TEXT).collect()
    }

    fn text(&mut self, v: &Values) -> Taken {
        let flip = v.seen_from_below()?;
        let words = self.letters(v.raw(1).unwrap_or_default());
        let words = self.shorten(plain(&words));
        if words.trim().is_empty() {
            return Err(kind("empty texts"));
        }
        let height = v.need(40)?;
        if height <= 0.0 {
            return Err(Skip::Damaged);
        }
        let (mut x, mut y) = (v.need(10)?, v.need(20)?);
        let mut rotation = v.or(50, 0.0)?;
        let drawn = v.whole(71)?;
        let (mut across, mut up) = (Across::Left, Up::Baseline);
        // with any alignment but left on the base line the second point is the one the text is aligned to; the
        // first one is the left end of the base line as the writer's font measured it, which need not be ours (some
        // writers leave it at 0 / 0). Aligned (3) and fit (5) stretch the text from the first point to the second.
        let (h, w) = (v.whole(72)?, v.whole(73)?);
        let fitted = h == 3 || h == 5;
        let second = (v.raw(11).and_then(number), v.raw(21).and_then(number));
        if let (false, (Some(ax), Some(ay))) = (fitted, second) {
            if h != 0 || w != 0 {
                (x, y) = (ax, ay);
                across = match h {
                    1 | 4 => Across::Centre,
                    2 => Across::Right,
                    _ => Across::Left,
                };
                up = match (h, w) {
                    (4, _) | (_, 2) => Up::Middle,
                    (_, 1) => Up::Bottom,
                    (_, 3) => Up::Top,
                    _ => Up::Baseline,
                };
            }
        }
        self.height(v, &[30])?;
        self.fitted += usize::from(fitted);
        // 2 = backwards, 4 = upside down (backwards and turned by half a turn)
        let mut mirrored = drawn & 2 != 0;
        if drawn & 4 != 0 {
            mirrored = !mirrored;
            rotation += 180.0;
        }
        if flip {
            x = -x;
            rotation = -rotation;
            mirrored = !mirrored;
        }
        Ok(Shape::Text(TextItem {
            x,
            y,
            height,
            rotation,
            mirrored,
            across,
            up,
            lines: vec![words],
            line_step: height,
        }))
    }

    fn paragraph_text(&mut self, v: &Values) -> Taken {
        if v.seen_from_below()? {
            return Err(kind("paragraph texts seen from below"));
        }
        let (x, y, height) = (v.need(10)?, v.need(20)?, v.need(40)?);
        if height <= 0.0 {
            return Err(Skip::Damaged);
        }
        // a long text is cut into pieces of 250 bytes, the last one has code 1
        let mut bytes = Vec::new();
        for (_, piece) in v.0.iter().filter(|g| g.0 == 3 || g.0 == 1) {
            if bytes.len() > MAX_TEXT * 16 {
                self.shortened += 1;
                break;
            }
            bytes.extend_from_slice(piece);
        }
        let words = self.letters(&bytes);
        let mut lines: Vec<String> = paragraph(&words)
            .into_iter()
            .map(|l| self.shorten(l.trim_end().to_string()))
            .collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        if lines.iter().all(|l| l.trim().is_empty()) {
            return Err(kind("empty texts"));
        }
        // the direction is an angle or the X axis of the text, whichever comes last
        let last = |code: i32| v.0.iter().rposition(|g| g.0 == code);
        let rotation = if last(11) > last(50) {
            let (dx, dy) = (v.need(11)?, v.or(21, 0.0)?);
            if dx == 0.0 && dy == 0.0 {
                return Err(Skip::Damaged);
            }
            dy.atan2(dx).to_degrees()
        } else {
            v.or(50, 0.0)?
        };
        let at = match v.whole(71)? {
            n @ 1..=9 => n - 1,
            _ => 0,
        };
        let across = match at % 3 {
            0 => Across::Left,
            1 => Across::Centre,
            _ => Across::Right,
        };
        let up = match at / 3 {
            0 => Up::Top,
            1 => Up::Middle,
            _ => Up::Bottom,
        };
        let factor = v.or(44, 1.0)?;
        let factor = if (0.25..=4.0).contains(&factor) {
            factor
        } else {
            1.0
        };
        // the box the program breaks its lines at: a line that hardly fits was broken there
        let frame = v.or(41, 0.0)?;
        let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
        if frame > 0.0 && longest as f64 * height * 0.9 > frame {
            self.wrapped += 1;
        }
        self.height(v, &[30])?;
        Ok(Shape::Text(TextItem {
            x,
            y,
            height,
            rotation,
            mirrored: false,
            across,
            up,
            lines,
            line_step: height * factor * 5.0 / 3.0,
        }))
    }

    fn finish(mut self) -> Result<Drawing, DxfError> {
        self.out.unit_named = self.out.unit.is_some();
        self.out.unit = self.out.unit.or(match self.metric {
            Some(true) => Some(Unit::Millimetre),
            Some(false) => Some(Unit::Inch),
            None => None,
        });
        let notes = &mut self.out.notes;
        let mut note = |n: usize, one: &str, many: &str| {
            if n > 0 {
                notes.push(format!("{n} {}", if n == 1 { one } else { many }));
            }
        };
        note(
            self.raised,
            "object lies above or below the sheet (Z is not 0) and is read as if it lay on it.",
            "objects lie above or below the sheet (Z is not 0) and are read as if they lay on it.",
        );
        note(
            self.tapered,
            "polyline edge changes its width along the way and gets the larger one.",
            "polyline edges change their width along the way and get the larger one.",
        );
        note(
            self.wrapped,
            "paragraph text may have line breaks of its frame, which are not read.",
            "paragraph texts may have line breaks of their frame, which are not read.",
        );
        note(
            self.shortened,
            &format!("text is longer than {MAX_TEXT} letters and is cut."),
            &format!("texts are longer than {MAX_TEXT} letters and are cut."),
        );
        note(
            self.lost_letters,
            "text has letters the code page of the file does not define.",
            "texts have letters the code page of the file does not define.",
        );
        note(
            self.fitted,
            "text is fitted between two points; it is placed from the first one with its own height and letters.",
            "texts are fitted between two points; they are placed from the first one with their own height and letters.",
        );
        Ok(self.out)
    }
}

/// Whether one of the heights `codes` is not 0; a height that is no number makes the object damaged.
fn off_the_sheet(v: &Values, codes: &[i32]) -> Result<bool, Skip> {
    let mut up = false;
    for c in codes {
        up |= v.or(*c, 0.0)?.abs() > 1e-9;
    }
    Ok(up)
}

/// Objects of the paper sheet and invisible ones are not part of the drawing.
fn on_the_sheet(v: &Values) -> Result<(), Skip> {
    if v.whole(67)? != 0 {
        return Err(kind("objects in paper space"));
    }
    if v.whole(60)? != 0 {
        return Err(kind("invisible objects"));
    }
    Ok(())
}

fn corner(x: f64, y: f64) -> Corner {
    Corner {
        x,
        y,
        bulge: 0.0,
        width: 0.0,
    }
}

/// Seen from below: X the other way, arcs turn the other way.
fn mirror(corners: &mut [Corner]) {
    for c in corners {
        c.x = -c.x;
        c.bulge = -c.bulge;
    }
}
