//! Schematic side (R1 v0): projects, sheets and schematic objects.
//!
//! Units are the same [`Coord`] (10 pm) as the PCB side; RefEDA schematic files use 10 mil units with a 1/100000 fraction
//! (1 file unit = 25 400 000 internal units, exact). Y up. Children (pins, parameters, graphics of a part) are stored with
//! absolute sheet coordinates and point to their owner via [`SchObject::owner`].
//!
//! Every object keeps its raw record properties ([`Props`], file order) so a writer can round-trip what the model does
//! not interpret yet; the typed fields are what viewers / editors use.

use crate::units::{Coord, Point};
use serde::{Deserialize, Serialize};

/// Object ID inside one sheet (= record index in file order, stable while the sheet is open; never reused for new
/// objects – new objects get IDs above the highest one read).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SchId(pub u32);

/// Ordered raw key/value properties of a record.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Props(pub Vec<(String, String)>);

impl Props {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(a, _)| a.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.as_str())
    }
    pub fn get_i64(&self, k: &str) -> Option<i64> {
        self.get(k).and_then(|v| v.trim().parse().ok())
    }
    /// Set a value in place (keeps the key's position) or append it.
    pub fn set(&mut self, k: &str, v: impl Into<String>) {
        let v = v.into();
        match self.0.iter_mut().find(|(a, _)| a.eq_ignore_ascii_case(k)) {
            Some(e) => e.1 = v,
            None => self.0.push((k.to_string(), v)),
        }
    }
    pub fn remove(&mut self, k: &str) {
        self.0.retain(|(a, _)| !a.eq_ignore_ascii_case(k));
    }
    /// Boolean value of a key: `T` / `TRUE` / `1` in any case (schematic records write `T`, PcbDoc records
    /// `TRUE`; before 0.14.1 upper-case `TRUE` read as false – every PcbDoc LOCKED / POUROVER / REMOVEDEAD …).
    pub fn flag(&self, k: &str) -> bool {
        self.get(k).is_some_and(|v| {
            let v = v.trim();
            v == "1" || v.eq_ignore_ascii_case("t") || v.eq_ignore_ascii_case("true")
        })
    }
}

/// Kind of a schematic object (record numbers of the reference format in brackets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SchKind {
    Component,          // 1
    Pin,                // 2
    Label,              // 4 (free text)
    Bezier,             // 5
    Polyline,           // 6
    Polygon,            // 7
    Ellipse,            // 8
    Piechart,           // 9
    RoundRect,          // 10
    EllipticalArc,      // 11
    Arc,                // 12
    Line,               // 13
    Rectangle,          // 14
    SheetSymbol,        // 15
    SheetEntry,         // 16
    PowerPort,          // 17 (also an Off Sheet Connector: `SchObject::is_off_sheet_connector`)
    Port,               // 18
    NoErc,              // 22
    NetLabel,           // 25
    Bus,                // 26
    Wire,               // 27
    TextFrame,          // 28
    Junction,           // 29
    Image,              // 30
    Sheet,              // 31
    SheetName,          // 32
    SheetFileName,      // 33
    Designator,         // 34
    BusEntry,           // 37
    Template,           // 39
    Parameter,          // 41
    ParameterSet,       // 43 (directive)
    ImplementationList, // 44
    Implementation,     // 45
    ImplMapList,        // 46
    ImplMap,            // 47
    ImplParamList,      // 48
    /// Compile Mask directive (record 211): an active one hides what it encloses from the compiler (Q-092).
    CompileMask, // 211
    Other(u32),
}

impl SchKind {
    pub fn from_record(r: u32) -> SchKind {
        use SchKind::*;
        match r {
            1 => Component,
            2 => Pin,
            4 => Label,
            5 => Bezier,
            6 => Polyline,
            7 => Polygon,
            8 => Ellipse,
            9 => Piechart,
            10 => RoundRect,
            11 => EllipticalArc,
            12 => Arc,
            13 => Line,
            14 => Rectangle,
            15 => SheetSymbol,
            16 => SheetEntry,
            17 => PowerPort,
            18 => Port,
            22 => NoErc,
            25 => NetLabel,
            26 => Bus,
            27 => Wire,
            28 => TextFrame,
            29 => Junction,
            30 => Image,
            31 => Sheet,
            32 => SheetName,
            33 => SheetFileName,
            34 => Designator,
            37 => BusEntry,
            39 => Template,
            41 => Parameter,
            43 => ParameterSet,
            44 => ImplementationList,
            45 => Implementation,
            46 => ImplMapList,
            47 => ImplMap,
            48 => ImplParamList,
            211 => CompileMask,
            n => Other(n),
        }
    }
    pub fn record(self) -> u32 {
        use SchKind::*;
        match self {
            Component => 1,
            Pin => 2,
            Label => 4,
            Bezier => 5,
            Polyline => 6,
            Polygon => 7,
            Ellipse => 8,
            Piechart => 9,
            RoundRect => 10,
            EllipticalArc => 11,
            Arc => 12,
            Line => 13,
            Rectangle => 14,
            SheetSymbol => 15,
            SheetEntry => 16,
            PowerPort => 17,
            Port => 18,
            NoErc => 22,
            NetLabel => 25,
            Bus => 26,
            Wire => 27,
            TextFrame => 28,
            Junction => 29,
            Image => 30,
            Sheet => 31,
            SheetName => 32,
            SheetFileName => 33,
            Designator => 34,
            BusEntry => 37,
            Template => 39,
            Parameter => 41,
            ParameterSet => 43,
            ImplementationList => 44,
            Implementation => 45,
            ImplMapList => 46,
            ImplMap => 47,
            ImplParamList => 48,
            CompileMask => 211,
            Other(n) => n,
        }
    }
    /// Objects that carry no graphics (model links, implementation lists).
    pub fn is_non_graphical(self) -> bool {
        use SchKind::*;
        matches!(
            self,
            ImplementationList
                | Implementation
                | ImplMapList
                | ImplMap
                | ImplParamList
                | Sheet
                | Template
        )
    }
}

/// Pin electrical type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PinElectrical {
    Input,
    Io,
    Output,
    OpenCollector,
    Passive,
    HiZ,
    OpenEmitter,
    Power,
}

impl PinElectrical {
    pub fn from_code(c: i64) -> PinElectrical {
        match c {
            0 => PinElectrical::Input,
            1 => PinElectrical::Io,
            2 => PinElectrical::Output,
            3 => PinElectrical::OpenCollector,
            5 => PinElectrical::HiZ,
            6 => PinElectrical::OpenEmitter,
            7 => PinElectrical::Power,
            _ => PinElectrical::Passive,
        }
    }
}

/// Line style of a sheet line / polyline (records 13 and 6; reference measurement 2026-11-21, QUEUE Q-228).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LineStyle {
    Solid,
    Dashed,
    Dotted,
    DashDot,
}

/// The part of a parameter that is read-only on its own (see [`SchObject::half_lock`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HalfLock {
    Name,
    Value,
}

/// One schematic object with the typed fields viewers need plus the raw record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SchObject {
    pub id: SchId,
    pub kind: SchKind,
    /// Owning object (component of a pin / parameter / body graphic, sheet symbol of an entry, …).
    pub owner: Option<SchId>,
    /// Part of a multi-part component this child belongs to (-1 / 0 = all parts).
    pub owner_part: i32,
    /// Display mode (alternate graphics) this child belongs to.
    pub owner_display_mode: i32,
    pub location: Point,
    /// Second corner (rectangles, lines, text frames, images, sheet symbols: location + size).
    pub corner: Option<Point>,
    /// Vertices (wires, buses, polylines, polygons, beziers).
    pub points: Vec<Point>,
    pub radius: Coord,
    pub radius2: Coord,
    /// Degrees, CCW.
    pub start_angle: f64,
    pub end_angle: f64,
    /// BGR colour as stored (0x00BBGGRR).
    pub color: u32,
    pub area_color: u32,
    pub solid: bool,
    /// Line width class: 0 smallest, 1 small, 2 medium, 3 large.
    pub line_width: u8,
    pub text: String,
    pub name: String,
    pub font_id: u16,
    /// Rotation in 90° steps (0..=3).
    pub orientation: u8,
    pub justification: u8,
    pub hidden: bool,
    pub mirrored: bool,
    /// Component: current part / part count / display mode.
    pub current_part: i32,
    pub part_count: i32,
    pub display_mode: i32,
    /// Pin: length, electrical type, show name / designator.
    pub pin_length: Coord,
    pub electrical: Option<PinElectrical>,
    pub show_name: bool,
    pub show_designator: bool,
    /// Lock of a parameter row (Properties › Parameters, QUEUE Q-340): its name and value are read-only until
    /// unlocked; the row itself can still be removed. Record key `ReadOnlyState=3`, absent when off (measured, Q-355);
    /// see `half_lock` for its other values.
    #[serde(default)]
    pub locked: bool,
    /// A parameter whose name alone or value alone is read-only while its lock is open (`ReadOnlyState=1` / `2`,
    /// measured). Locking the parameter ends it, and unlocking then frees both; an unlocked Comment keeps its name
    /// read-only (see [`SchObject::lock_closed`]).
    #[serde(default)]
    pub half_lock: Option<HalfLock>,
    /// "Show Parameter Name" of a parameter (record key `ShowName=T`, seen in original files): the sheet draws
    /// `<Name>: <Value>` instead of the value alone. Not the pin's `show_name`.
    #[serde(default)]
    pub param_name_shown: bool,
    /// Style code (power port style, port style, sheet entry side / IO type …) as stored.
    pub style: i32,
    pub props: Props,
    /// The record exactly as read (u32 header + payload) – a writer copies it unchanged while the object is untouched,
    /// so unedited objects round-trip byte for byte. Any edit must clear it ([`SchObject::touch`]). Since 0.3.0.
    #[serde(skip)]
    pub raw: Option<Vec<u8>>,
    /// The picture of an embedded image as the `Storage` stream holds it behind the name (u32 size + zlib data). It
    /// goes with every copy, so an image pasted to another sheet is saved there with its picture. `None`: not an
    /// embedded image, or its file has no picture for it.
    #[serde(skip)]
    pub picture: Option<std::sync::Arc<[u8]>>,
    /// Only in a copy on its way to a sheet and in a library part: the font table that the object's font numbers are
    /// rows of. The paste looks the fonts up in the table of the target sheet.
    #[serde(skip)]
    pub fonts: Option<std::sync::Arc<Vec<SchFont>>>,
    /// Deleted in the editor (tombstone – IDs stay record indices until the file is written; the writer drops it and
    /// renumbers `OwnerIndex`). Readers of the model skip deleted objects ([`Sheet::get`], `of_kind`, `children`).
    #[serde(default)]
    pub deleted: bool,
}

impl SchObject {
    pub fn new(id: SchId, kind: SchKind) -> SchObject {
        SchObject {
            id,
            kind,
            owner: None,
            owner_part: -1,
            owner_display_mode: 0,
            location: Point::ORIGIN,
            corner: None,
            points: Vec::new(),
            radius: 0,
            radius2: 0,
            start_angle: 0.0,
            end_angle: 0.0,
            color: 0,
            area_color: 0,
            solid: false,
            line_width: 0,
            text: String::new(),
            name: String::new(),
            font_id: 1,
            orientation: 0,
            justification: 0,
            hidden: false,
            mirrored: false,
            current_part: 1,
            part_count: 1,
            display_mode: 0,
            pin_length: 0,
            electrical: None,
            show_name: true,
            show_designator: true,
            locked: false,
            half_lock: None,
            param_name_shown: false,
            style: 0,
            props: Props::default(),
            raw: None,
            picture: None,
            fonts: None,
            deleted: false,
        }
    }
    /// The name of this parameter is read-only.
    pub fn name_locked(&self) -> bool {
        self.locked || self.half_lock == Some(HalfLock::Name)
    }
    /// The value of this parameter is read-only.
    pub fn value_locked(&self) -> bool {
        self.locked || self.half_lock == Some(HalfLock::Value)
    }
    /// The Comment of a part: a parameter of that name with an owner.
    pub fn is_comment(&self) -> bool {
        self.kind == SchKind::Parameter
            && self.owner.is_some()
            && self.name.eq_ignore_ascii_case("Comment")
    }
    /// The lock box of this parameter is closed: both its name and value are locked, or it is a Comment with a
    /// read-only value (measured: such a Comment shows a closed lock, any other parameter an open one).
    /// UNVERIFIED: a parameter named Comment of a directive or a sheet symbol, taken like the one of a part.
    pub fn lock_closed(&self) -> bool {
        self.locked || (self.is_comment() && self.half_lock == Some(HalfLock::Value))
    }
    /// Mark the object edited: the writer re-serialises it from `props` instead of copying the original record.
    pub fn touch(&mut self) {
        self.raw = None;
    }
    /// An Off Sheet Connector (QUEUE Q-400, measured): the file stores it as a power port record with
    /// `IsCrossSheetConnector=T`, so it has the kind [`SchKind::PowerPort`] but none of a power port's rules – it
    /// joins only connectors and ports of its name and says nothing about power.
    pub fn is_off_sheet_connector(&self) -> bool {
        self.kind == SchKind::PowerPort && self.props.flag("IsCrossSheetConnector")
    }
    /// Line style as stored: `LineStyleExt` when the record has it, else `LineStyle`, else solid. The reference
    /// writes Dashed (1) and Dotted (2) into both keys and Dash-dot ONLY as `LineStyleExt=3` (measured, QUEUE Q-228);
    /// a value outside 1..=3 is not known and reads as solid.
    pub fn line_style(&self) -> LineStyle {
        let v = self
            .props
            .get_i64("LineStyleExt")
            .or_else(|| self.props.get_i64("LineStyle"))
            .unwrap_or(0);
        match v {
            1 => LineStyle::Dashed,
            2 => LineStyle::Dotted,
            3 => LineStyle::DashDot,
            _ => LineStyle::Solid,
        }
    }
    /// Pin: the electrical (connection) end = location + length in the pin direction.
    /// A pin so long that its end lies outside the coordinate range ends at its body.
    pub fn pin_end(&self) -> Point {
        self.checked_pin_end().unwrap_or(self.location)
    }
    /// [`SchObject::pin_end`], `None` when a damaged length or place puts it outside the coordinate range.
    pub fn checked_pin_end(&self) -> Option<Point> {
        let (Point { x, y }, l) = (self.location, self.pin_length);
        Some(match self.orientation & 3 {
            0 => Point::new(x.checked_add(l)?, y),
            1 => Point::new(x, y.checked_add(l)?),
            2 => Point::new(x.checked_sub(l)?, y),
            _ => Point::new(x, y.checked_sub(l)?),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SchFont {
    pub name: String,
    /// Size in points (≈ text height in 10 mil units).
    pub size: u16,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub rotation: u16,
}

/// `logo.png` → `logo (2).png` for `n` = 2, at most the 255 characters that an image record holds: the name of an
/// embedded picture beside another one of the same name.
pub fn numbered_name(name: &str, n: usize) -> String {
    let cut = name.rfind(['\\', '/']).map_or(0, |i| i + 1);
    let dot = name[cut..].rfind('.').filter(|i| *i > 0);
    let (stem, end) = name.split_at(dot.map_or(name.len(), |i| cut + i));
    let tail = format!(" ({n}){end}");
    let room = 255usize.saturating_sub(tail.chars().count());
    stem.chars().take(room).chain(tail.chars()).collect()
}

/// Is `key` a record key that holds a font number (`FontID`, `TextFontID`, `Name_CustomFontID` …)?
pub fn is_font_key(key: &str) -> bool {
    let k = key.as_bytes();
    k.len() >= 6 && k[k.len() - 6..].eq_ignore_ascii_case(b"FontID")
}

impl SchFont {
    /// The sheet font table of a sheet record (`FontIdCount`, `FontName<n>`, `Size<n>`, `Bold<n>` …), 1-based ids.
    pub fn table_from(sp: &Props) -> Vec<SchFont> {
        let n = sp.get_i64("FontIdCount").unwrap_or(0).max(0);
        (1..=n)
            .map(|i| SchFont {
                name: sp
                    .get(&format!("FontName{i}"))
                    .unwrap_or("Arial")
                    .to_string(),
                size: sp.get_i64(&format!("Size{i}")).unwrap_or(0).max(1) as u16,
                bold: sp.flag(&format!("Bold{i}")),
                italic: sp.flag(&format!("Italic{i}")),
                underline: sp.flag(&format!("Underline{i}")),
                rotation: sp.get_i64(&format!("Rotation{i}")).unwrap_or(0) as u16,
            })
            .collect()
    }
    /// Append this font to a sheet record's font table; returns its new 1-based id.
    pub fn append_to(&self, sp: &mut Props) -> u16 {
        let n = sp.get_i64("FontIdCount").unwrap_or(0).max(0) + 1;
        sp.set("FontIdCount", n.to_string());
        sp.set(&format!("Size{n}"), self.size.to_string());
        if self.rotation != 0 {
            sp.set(&format!("Rotation{n}"), self.rotation.to_string());
        }
        for (k, v) in [
            ("Italic", self.italic),
            ("Bold", self.bold),
            ("Underline", self.underline),
        ] {
            if v {
                sp.set(&format!("{k}{n}"), "T");
            }
        }
        sp.set(&format!("FontName{n}"), self.name.clone());
        n as u16
    }
}

/// One schematic sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    /// File name without directory (e.g. "Power.SchDoc").
    pub file_name: String,
    /// Drawing area size.
    pub width: Coord,
    pub height: Coord,
    pub fonts: Vec<SchFont>,
    /// Snap / visible grid (internal units).
    pub snap_grid: Coord,
    pub visible_grid: Coord,
    pub area_color: u32,
    pub border: bool,
    /// Objects in file order (`objects[i].id == SchId(i)`); index 0 is the sheet header record.
    pub objects: Vec<SchObject>,
    /// Header properties (file header record) for round trips.
    pub header: Props,
    /// Header record exactly as read (see [`SchObject::raw`]). Since 0.3.0.
    #[serde(skip)]
    pub raw_header: Option<Vec<u8>>,
    /// Objects of the file's second record list (the stream `Additional` of a SchDoc: harness connectors, harness
    /// entries, connector types, signal harnesses – QUEUE Q-230). Drawn, never edited: a SchDoc save copies that
    /// stream from the original file unchanged. `additional[i].id == SchId(i)`; their `owner` indexes this list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional: Vec<SchObject>,
}

/// Reference zones of the standard sheet styles, measured in RefEDA 26.10.1 (lane L20261123T0343, QUEUE Q-030,
/// reports/refeda-session/README.md Item 6k): `(label, width, height, columns, rows, margin)`, sizes and margin in
/// 10 mil units (the SheetStyle ordinal = index). Rows are always A–D from the top, columns 1..n from the left.
pub const STANDARD_SHEET_ZONES: [(&str, i64, i64, i64, i64, i64); 18] = [
    ("A4", 1150, 760, 4, 4, 20),
    ("A3", 1550, 1110, 8, 4, 20),
    ("A2", 2230, 1570, 8, 4, 30),
    ("A1", 3150, 2230, 12, 4, 30),
    ("A0", 4460, 3150, 16, 4, 40),
    ("A", 950, 750, 4, 4, 20),
    ("B", 1500, 950, 6, 4, 20),
    ("C", 2000, 1500, 6, 4, 30),
    ("D", 3200, 2000, 8, 4, 30),
    ("E", 4200, 3200, 16, 4, 40),
    ("Letter", 1100, 850, 4, 4, 20),
    ("Legal", 1400, 850, 4, 4, 20),
    ("Tabloid", 1700, 1100, 6, 4, 20),
    ("OrCAD A", 990, 790, 4, 4, 20),
    ("OrCAD B", 1540, 990, 6, 4, 20),
    ("OrCAD C", 2060, 1560, 6, 4, 30),
    ("OrCAD D", 3260, 2060, 8, 4, 30),
    ("OrCAD E", 4280, 3280, 16, 4, 40),
];

/// Largest page size and zone margin taken from a sheet record, in 10 mil units (25 m, far above any real sheet): a
/// damaged number stays small enough for everything that is calculated from it (G12).
pub const MAX_PAGE_UNITS: i64 = 100_000;

/// Size of a standard sheet style (`SheetStyle`) in 10 mil units; an unknown style counts as A4.
pub fn standard_sheet_size(style: i64) -> (i64, i64) {
    let z = usize::try_from(style)
        .ok()
        .and_then(|i| STANDARD_SHEET_ZONES.get(i))
        .unwrap_or(&STANDARD_SHEET_ZONES[0]);
    (z.1, z.2)
}

impl Sheet {
    /// Width and height a sheet record gives: `CustomX` / `CustomY` with `UseCustomSheet`, else its `SheetStyle`.
    pub fn record_size(p: &Props) -> (Coord, Coord) {
        let (w, h) = if p.flag("UseCustomSheet") {
            let get = |k: &str| p.get_i64(k).unwrap_or(0);
            (get("CustomX"), get("CustomY"))
        } else {
            standard_sheet_size(p.get_i64("SheetStyle").unwrap_or(0))
        };
        let mils = |v: i64| crate::units::mil(10.0) * v.clamp(-MAX_PAGE_UNITS, MAX_PAGE_UNITS);
        (mils(w), mils(h))
    }

    /// Re-read the typed page fields (`width`, `height`, `border`) from the sheet record, after a Document Options edit
    /// and its undo / redo. Only a sheet read from a sheet file stores them (see [`Sheet::snap`]); others keep theirs.
    pub fn refresh_page(&mut self) {
        if self.header.get("HEADER").is_none() {
            return;
        }
        if let Some(o) = self.objects.first().filter(|o| o.kind == SchKind::Sheet) {
            (self.width, self.height) = Sheet::record_size(&o.props);
            self.border = o.props.flag("BorderOn");
        }
    }

    /// The real power ports of the sheet: live objects of kind [`SchKind::PowerPort`] without the Off Sheet
    /// Connectors, which share the record but not the rules.
    pub fn power_ports(&self) -> impl Iterator<Item = &SchObject> {
        self.of_kind(SchKind::PowerPort)
            .filter(|o| !o.is_off_sheet_connector())
    }

    /// Snap grid state of the sheet (QUEUE Q-348): whether the sheet record stores it (`stored`), snap on / off and the
    /// effective step. Only a sheet read from a sheet file (header record `HEADER` + sheet record first) stores the
    /// grid; other sheets (`.kicad_sch`, library symbols) report snap on with today's step. `step` falls back to
    /// 100 mil when the sheet has no positive `snap_grid`.
    pub fn snap(&self) -> SheetSnap {
        let stored = self.header.get("HEADER").is_some()
            && self
                .objects
                .first()
                .is_some_and(|o| o.kind == SchKind::Sheet);
        let on = !stored || self.objects[0].props.flag("SnapGridOn");
        let step = if self.snap_grid > 0 {
            self.snap_grid
        } else {
            crate::units::mil(100.0)
        };
        SheetSnap { on, step, stored }
    }

    /// Re-read the typed grid fields (`snap_grid`, `visible_grid`) from the sheet record – after a Document Options /
    /// snap grid edit and after every undo / redo. On a stored sheet the snap grid is taken as recorded, also when the
    /// size is absent (0 = the 100 mil default of [`Sheet::snap`], as a fresh read gives); on other sheets and for the
    /// visible grid only a positive recorded value replaces the typed one.
    pub fn refresh_grids(&mut self) {
        let stored = self.header.get("HEADER").is_some();
        if let Some(o) = self.objects.first() {
            if o.kind == SchKind::Sheet {
                let s = sheet_num(&o.props, "SnapGridSize");
                let v = sheet_num(&o.props, "VisibleGridSize");
                if s > 0 || stored {
                    self.snap_grid = s.max(0);
                }
                if v > 0 {
                    self.visible_grid = v;
                }
            }
        }
    }

    /// Reference zones of the sheet border (the reference tool's border with column numbers 1…n along top / bottom
    /// and row letters A…n along left / right): `(columns, rows, margin)`, or `None` without zones. A custom sheet
    /// (`UseCustomSheet`) takes `CustomXZones` / `CustomYZones` / `CustomMarginWidth` (10 mil units) from the sheet
    /// record; a standard style takes its zones and margin from [`STANDARD_SHEET_ZONES`] (measured in RefEDA for all
    /// 18 styles, QUEUE Q-030), matched by the sheet size. Any other size without `UseCustomSheet` (e.g. a portrait
    /// sheet) keeps the old estimate: 4 rows, one column per ~280 units of width, 200 mil margin (UNVERIFIED).
    ///
    /// `ReferenceZonesOn` of the sheet record means the opposite of its name (measured in RefEDA 26.10.1 on A4
    /// sheets, QUEUE Q-428): `T` switches the zones off – no inner frame, no labels, the title block moves into the
    /// sheet corner; `F` or no key at all shows them. Switching the border off takes away the frames only: ticks and
    /// labels stay (measured on an A3 sheet, Q-306). A sheet without a sheet record of its own (`.kicad_sch`, library
    /// symbol) shows zones only with its border.
    pub fn reference_zones(&self) -> Option<(u32, u32, Coord)> {
        if !self.border && self.header.get("HEADER").is_none() {
            return None;
        }
        let p = self.objects.first().map(|o| &o.props);
        // inverted in the file: T = zones hidden
        if p.is_some_and(|p| p.flag("ReferenceZonesOn")) {
            return None;
        }
        Some(self.zone_layout())
    }

    /// `(columns, rows, margin)` of the sheet as [`Sheet::reference_zones`] describes them, also while the border or
    /// the zones are switched off.
    pub fn zone_layout(&self) -> (u32, u32, Coord) {
        let p = self.objects.first().map(|o| &o.props);
        let get = |k: &str, d: i64| p.and_then(|p| p.get_i64(k)).unwrap_or(d);
        let custom = p.map(|p| p.flag("UseCustomSheet")).unwrap_or(false);
        let (x, y, m) = if custom {
            (
                get("CustomXZones", 6),
                get("CustomYZones", 4),
                get("CustomMarginWidth", 20),
            )
        } else {
            let w10 = (self.width / crate::units::mil(10.0)).max(1);
            let h10 = self.height / crate::units::mil(10.0);
            match STANDARD_SHEET_ZONES
                .iter()
                .find(|z| z.1 == w10 && z.2 == h10)
            {
                Some(z) => (z.3, z.4, z.5),
                None => (((w10 as f64) / 280.0).round() as i64, 4, 20),
            }
        };
        (
            x.clamp(1, 64) as u32,
            y.clamp(1, 26) as u32,
            crate::units::mil(10.0) * m.clamp(0, MAX_PAGE_UNITS),
        )
    }

    pub fn get(&self, id: SchId) -> Option<&SchObject> {
        self.objects
            .get(id.0 as usize)
            .filter(|o| o.id == id && !o.deleted)
    }
    pub fn of_kind(&self, k: SchKind) -> impl Iterator<Item = &SchObject> {
        self.objects
            .iter()
            .filter(move |o| o.kind == k && !o.deleted)
    }
    pub fn children(&self, owner: SchId) -> impl Iterator<Item = &SchObject> {
        self.objects
            .iter()
            .filter(move |o| o.owner == Some(owner) && !o.deleted)
    }
    /// Objects that are not deleted, in file order.
    pub fn live(&self) -> impl Iterator<Item = &SchObject> {
        self.objects.iter().filter(|o| !o.deleted)
    }
    /// Is a component child visible for the component's current part and display mode?
    pub fn child_visible(&self, child: &SchObject) -> bool {
        let Some(owner) = child.owner.and_then(|o| self.get(o)) else {
            return true;
        };
        if owner.kind != SchKind::Component {
            return true;
        }
        (child.owner_part <= 0 || child.owner_part == owner.current_part)
            && child.owner_display_mode == owner.display_mode
    }
    /// The designator text as drawn: a Designator of a component with more than one part gets the suffix of the
    /// component's current part in the user's [`PartSuffixStyle`] (`U3` part 2 → `U3B`, `U3.2` or `U3:2`; QUEUE Q-015,
    /// Q-032, P-schematic-0170). The file keeps `U3` and the part number (`CurrentPartId`); `PartCount` is stored as
    /// parts + 1.
    pub fn designator_shown<'a>(&self, o: &'a SchObject) -> std::borrow::Cow<'a, str> {
        if o.kind == SchKind::Parameter && o.param_name_shown && !o.text.is_empty() {
            // Show Parameter Name (Q-340): the name, a colon and one space before the value (measured on the screen
            // of the reference tool, Q-355). UNVERIFIED: a parameter with an empty value (drawn as nothing here)
            return std::borrow::Cow::Owned(format!("{}: {}", o.name, o.text));
        }
        if o.kind != SchKind::Designator {
            return std::borrow::Cow::Borrowed(&o.text);
        }
        match o.owner.and_then(|w| self.get(w)) {
            Some(c) if c.kind == SchKind::Component && c.part_count > 2 => {
                std::borrow::Cow::Owned(format!(
                    "{}{}",
                    o.text,
                    part_suffix_in(c.current_part, part_suffix_style())
                ))
            }
            _ => std::borrow::Cow::Borrowed(&o.text),
        }
    }
    /// Font by the 1-based id used in records.
    pub fn font(&self, id: u16) -> Option<&SchFont> {
        self.fonts.get((id as usize).wrapping_sub(1))
    }
}

/// Document kinds of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocKind {
    Schematic,
    Pcb,
    OutJob,
    Library,
    Harness,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDoc {
    /// Path as written in the project (relative, backslashes kept).
    pub path: String,
    pub kind: DocKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub documents: Vec<ProjectDoc>,
}

/// The alphabetic part suffix of part `n` (1-based) of a multi-part component: 1 → `A`, 26 → `Z`, 27 → `AA`
/// (QUEUE Q-015). Beyond `Z` the letters continue like spreadsheet columns (measured up to part 54 = `BB`, Q-305;
/// beyond `ZZ` UNVERIFIED).
pub fn part_suffix(n: i32) -> String {
    let mut n = n.max(1) as u32;
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(b'A' + (n % 26) as u8);
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// How the part of a multi-part component is appended to its designator on the sheet (RefEDA Preferences ›
/// Schematic › General › Alpha Numeric Suffix, measured 2026-11-21, reports/refeda-session/README.md Item 6b,
/// QUEUE Q-032): `U1A` / `U1.1` / `U1:1`, the number = `CurrentPartId` from 1, no padding. A per-user environment
/// preference – nothing of it is stored in a SchDoc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PartSuffixStyle {
    #[default]
    Alpha,
    Dot,
    Colon,
}

impl PartSuffixStyle {
    /// The options in the measured combo order.
    pub const ALL: [PartSuffixStyle; 3] = [Self::Alpha, Self::Dot, Self::Colon];
    /// The option text as RefEDA's combo shows it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Alpha => "Alpha",
            Self::Dot => "Numeric, separated by a dot '.'",
            Self::Colon => "Numeric, separated by a colon ':'",
        }
    }
    /// Position in [`Self::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }
}

/// The suffix of part `n` (1-based) in `style`: Alpha = [`part_suffix`], Dot = `.n`, Colon = `:n` (0 or less → 1).
/// Measured up to part 54, no padding (Q-305).
pub fn part_suffix_in(n: i32, style: PartSuffixStyle) -> String {
    let separator = match style {
        PartSuffixStyle::Alpha => "",
        PartSuffixStyle::Dot => ".",
        PartSuffixStyle::Colon => ":",
    };
    format!("{separator}{}", part_name_in(n, style))
}

/// Part `n` (1-based) named on its own, without designator and separator (Properties › Part, measured Q-305):
/// `AA` with Alpha, `27` with a numeric style.
pub fn part_name_in(n: i32, style: PartSuffixStyle) -> String {
    match style {
        PartSuffixStyle::Alpha => part_suffix(n),
        PartSuffixStyle::Dot | PartSuffixStyle::Colon => n.max(1).to_string(),
    }
}

thread_local! {
    static SUFFIX_STYLE: std::cell::Cell<PartSuffixStyle> = const { std::cell::Cell::new(PartSuffixStyle::Alpha) };
}

/// Use `style` for the designators drawn on this thread ([`Sheet::designator_shown`]); the app sets it from its
/// preferences on the UI thread (sheets, prints and PDF exports are painted there). Other threads keep Alpha.
pub fn set_part_suffix_style(style: PartSuffixStyle) {
    SUFFIX_STYLE.with(|s| s.set(style));
}

/// The style [`Sheet::designator_shown`] uses on this thread.
pub fn part_suffix_style() -> PartSuffixStyle {
    SUFFIX_STYLE.with(|s| s.get())
}

/// Snap grid state of a sheet, see [`Sheet::snap`] (QUEUE Q-348).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetSnap {
    /// Snap to the grid is on (`SnapGridOn=T`; always true when not stored).
    pub on: bool,
    /// Effective snap step (internal units), never 0.
    pub step: Coord,
    /// The sheet record stores the snap grid (a sheet file); false for `.kicad_sch` sheets and library symbols.
    pub stored: bool,
}

/// A sheet-file length: `key` in 10 mil units plus `key_Frac` in 1e-5 units (same as the sheet reader).
fn sheet_num(p: &Props, k: &str) -> Coord {
    let whole = p.get_i64(k).unwrap_or(0);
    let frac = p.get_i64(&format!("{k}_Frac")).unwrap_or(0);
    whole * 25_400_000 + frac * 254
}

#[cfg(test)]
mod part_suffix_tests {
    use super::{part_suffix_in, PartSuffixStyle as S};

    #[test]
    fn styles_follow_the_measured_forms() {
        assert_eq!(part_suffix_in(1, S::Alpha), "A");
        assert_eq!(part_suffix_in(2, S::Alpha), "B");
        assert_eq!(part_suffix_in(1, S::Dot), ".1");
        assert_eq!(part_suffix_in(2, S::Dot), ".2");
        assert_eq!(part_suffix_in(1, S::Colon), ":1");
        assert_eq!(part_suffix_in(3, S::Colon), ":3");
        assert_eq!(part_suffix_in(0, S::Dot), ".1");
        assert_eq!(S::ALL.map(|s| s.index()), [0, 1, 2]);
        assert_eq!(S::Dot.label(), "Numeric, separated by a dot '.'");
    }

    #[test]
    fn the_sheet_draws_the_suffix_of_the_threads_style() {
        use super::*;
        let mut sh = Sheet {
            file_name: String::new(),
            width: 0,
            height: 0,
            fonts: Vec::new(),
            snap_grid: 0,
            visible_grid: 0,
            area_color: 0,
            border: false,
            objects: Vec::new(),
            header: Default::default(),
            raw_header: None,
            additional: Vec::new(),
        };
        let mut c = SchObject::new(SchId(1), SchKind::Component);
        c.part_count = 4; // 3 parts
        c.current_part = 2;
        let mut d = SchObject::new(SchId(2), SchKind::Designator);
        d.owner = Some(SchId(1));
        d.text = "U1".into();
        sh.objects = vec![SchObject::new(SchId(0), SchKind::Sheet), c, d];
        let shown = |sh: &Sheet| sh.designator_shown(&sh.objects[2]).into_owned();
        assert_eq!(shown(&sh), "U1B");
        set_part_suffix_style(S::Dot);
        assert_eq!(shown(&sh), "U1.2");
        set_part_suffix_style(S::Colon);
        assert_eq!(shown(&sh), "U1:2");
        // another thread is not affected
        assert_eq!(
            std::thread::spawn(part_suffix_style).join().unwrap(),
            S::Alpha
        );
        set_part_suffix_style(S::Alpha);
        assert_eq!(shown(&sh), "U1B");
        assert_eq!(
            sh.objects[2].text, "U1",
            "the stored designator keeps no suffix"
        );
    }

    /// The measured table of a 60-part symbol (Q-305).
    #[test]
    fn suffixes_of_many_parts_are_the_measured_ones() {
        for (n, alpha) in [
            (1, "A"),
            (2, "B"),
            (9, "I"),
            (10, "J"),
            (11, "K"),
            (25, "Y"),
            (26, "Z"),
            (27, "AA"),
            (28, "AB"),
            (51, "AY"),
            (52, "AZ"),
            (53, "BA"),
            (54, "BB"),
        ] {
            assert_eq!(part_suffix_in(n, S::Alpha), alpha);
            assert_eq!(part_suffix_in(n, S::Dot), format!(".{n}"));
            assert_eq!(part_suffix_in(n, S::Colon), format!(":{n}"));
        }
        assert_eq!(super::part_name_in(27, S::Alpha), "AA");
        assert_eq!(super::part_name_in(27, S::Dot), "27");
        assert_eq!(super::part_name_in(27, S::Colon), "27");
    }

    #[test]
    fn letters_follow_the_part_number() {
        assert_eq!(super::part_suffix(1), "A");
        assert_eq!(super::part_suffix(2), "B");
        assert_eq!(super::part_suffix(26), "Z");
        assert_eq!(super::part_suffix(27), "AA");
        assert_eq!(super::part_suffix(0), "A");
    }
}

#[cfg(test)]
mod line_style_tests {
    use super::*;

    /// The stored keys as the reference writes them: Dashed / Dotted in both keys, Dash-dot only in `LineStyleExt`.
    #[test]
    fn line_style_reads_the_extended_key_first() {
        let with = |keys: &[(&str, &str)]| {
            let mut o = SchObject::new(SchId(1), SchKind::Line);
            for (k, v) in keys {
                o.props.set(k, *v);
            }
            o.line_style()
        };
        assert_eq!(with(&[]), LineStyle::Solid);
        assert_eq!(
            with(&[("LineStyle", "1"), ("LineStyleExt", "1")]),
            LineStyle::Dashed
        );
        assert_eq!(
            with(&[("LineStyle", "2"), ("LineStyleExt", "2")]),
            LineStyle::Dotted
        );
        assert_eq!(with(&[("LineStyleExt", "3")]), LineStyle::DashDot);
        // a file of an older version has only the old key
        assert_eq!(with(&[("LineStyle", "1")]), LineStyle::Dashed);
        assert_eq!(with(&[("LINESTYLE", "2")]), LineStyle::Dotted);
        // not a known style: solid
        assert_eq!(with(&[("LineStyleExt", "9")]), LineStyle::Solid);
    }
}
