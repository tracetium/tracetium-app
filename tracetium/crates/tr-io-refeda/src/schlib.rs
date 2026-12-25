//! SchLib reader (R2 part placement): one storage per library component with a `Data` record stream; component
//! record first, then its children (implicitly owned by it). Pins are BINARY records here (text in SchDocs) – decoded
//! into the SchDoc text keys so a placed part is written like any sheet object. Keys are upper case in libraries; they
//! are mapped to the casing observed in SchDocs ([`SCHDOC_KEYS`]). Clean room: layout derived from library files.

use crate::records;
use std::io::Read;
use tr_model::sch::{is_font_key, Props, SchFont, SchId, SchObject};

/// Property keys as they are spelled in SchDoc records (observed on the corpus).
pub const SCHDOC_KEYS: &[&str] = &[
    "Alignment",
    "AllPinCount",
    "AreaColor",
    "ArrowKind",
    "Author",
    "AutoSize",
    "Bold10",
    "Bold11",
    "Bold12",
    "Bold14",
    "Bold15",
    "Bold2",
    "Bold3",
    "Bold5",
    "Bold6",
    "Bold7",
    "Bold8",
    "Bold9",
    "BorderOn",
    "ClipToRect",
    "Color",
    "ComponentDescription",
    "ComponentKind",
    "ComponentKindVersion2",
    "ConnectionPairsToSuppress",
    "Corner.X",
    "Corner.X_Frac",
    "Corner.Y",
    "Corner.Y_Frac",
    "CornerXRadius",
    "CornerYRadius",
    "CurrentPartId",
    "CustomDisplayModeName1",
    "CustomDisplayModeName2",
    "CustomDisplayModeName3",
    "CustomDisplayModeName4",
    "CustomDisplayModeName5",
    "CustomMarginWidth",
    "CustomX",
    "CustomXZones",
    "CustomY",
    "CustomYZones",
    "DatabaseDatalinksLocked",
    "DatafileCount",
    "DatalinksLocked",
    "DesImp0",
    "DesImp1",
    "DesImp2",
    "DesImp3",
    "DesImp4",
    "DesImp5",
    "DesImp6",
    "DesImp7",
    "DesImp8",
    "DesImpCount",
    "DesIntf",
    "Description",
    "DesignItemId",
    "Designator",
    "DesignatorLocked",
    "Designator_CustomFontID",
    "Designator_CustomPosition_Margin",
    "Designator_CustomPosition_Margin_Frac",
    "DisplayMode",
    "DisplayModeCount",
    "Display_Unit",
    "DistanceFromTop",
    "Electrical",
    "EmbedImage",
    "EndAngle",
    "ErrorKindSetToSuppress",
    "FileName",
    "FileVersionInfo",
    "FontID",
    "FontIdCount",
    "FontName1",
    "FontName10",
    "FontName11",
    "FontName12",
    "FontName13",
    "FontName14",
    "FontName15",
    "FontName2",
    "FontName3",
    "FontName4",
    "FontName5",
    "FontName6",
    "FontName7",
    "FontName8",
    "FontName9",
    "FormalType",
    "HEADER",
    "Height",
    "HidePinNameAsFunction",
    "HotSpotGridOn",
    "HotSpotGridSize",
    "IOType",
    "IndexInSheet",
    "IsActive",
    "IsBOC",
    "IsCurrent",
    "IsHidden",
    "IsMirrored",
    "IsNotAccesible",
    "IsSolid",
    "ItemGUID",
    "Justification",
    "KeepAspect",
    "LibReference",
    "LibraryPath",
    "LineStyle",
    "LineStyleExt",
    "LineWidth",
    "Location.X",
    "Location.X_Frac",
    "Location.Y",
    "Location.Y_Frac",
    "LocationCount",
    "Locked",
    "MinorVersion",
    "ModelDatafileEntity0",
    "ModelDatafileKind0",
    "ModelItemGUID",
    "ModelName",
    "ModelRevisionGUID",
    "ModelType",
    "ModelVaultGUID",
    "Name",
    "Name_CustomFontID",
    "Name_CustomPosition_Margin",
    "NotAutoPosition",
    "NotUseDBTableName",
    "Orientation",
    "OverrideNotAutoPosition",
    "OwnerIndex",
    "OwnerPartDisplayMode",
    "OwnerPartId",
    "PartCount",
    "PartIDLocked",
    "PinConglomerate",
    "PinDefinedFunction1",
    "PinDefinedFunction2",
    "PinDefinedFunction3",
    "PinDefinedFunctionsCount",
    "PinDesignator_PositionConglomerate",
    "PinLength",
    "PinName_PositionConglomerate",
    "PinPropagationDelay",
    "PinSelectedFunction1",
    "PinSelectedFunctionsCount",
    "RECORD",
    "Radius",
    "Radius_Frac",
    "ReadOnlyState",
    "RevisionGUID",
    "Rotation10",
    "Rotation2",
    "SecondaryRadius",
    "SecondaryRadius_Frac",
    "SelectionMemory",
    "SheetNumberSpaceSize",
    "SheetStyle",
    "ShowBorder",
    "ShowName",
    "ShowNetName",
    "ShowTemplateGraphics",
    "Side",
    "Size1",
    "Size10",
    "Size11",
    "Size12",
    "Size13",
    "Size14",
    "Size15",
    "Size2",
    "Size3",
    "Size4",
    "Size5",
    "Size6",
    "Size7",
    "Size8",
    "Size9",
    "SnapGridOn",
    "SnapGridSize",
    "SourceLibraryName",
    "StartAngle",
    "Style",
    "SuppressAll",
    "SwapIDPart",
    "SwapIdPin",
    "SymBol_Inner",
    "SymBol_InnerEdge",
    "SymBol_OuterEdge",
    "Symbol",
    "SymbolItemGUID",
    "SymbolRevisionGUID",
    "SymbolType",
    "SymbolVaultGUID",
    "SystemFont",
    "TargetFileName",
    "TemplateFileName",
    "TemplateItemGUID",
    "TemplateRevisionGUID",
    "TemplateRevisionHRID",
    "TemplateVaultGUID",
    "TemplateVaultHRID",
    "Text",
    "TextColor",
    "TextFontID",
    "TextMargin",
    "TextMargin_Frac",
    "TextStyle",
    "Transparent",
    "URL",
    "Underline12",
    "Underline14",
    "Underline2",
    "Underline3",
    "Underline4",
    "Underline5",
    "Underline6",
    "Underline7",
    "Underline8",
    "UnionIndex",
    "UniqueID",
    "UseComponentLibrary",
    "UseMBCS",
    "VaultGUID",
    "VisibleGridOn",
    "VisibleGridSize",
    "Weight",
    "Width",
    "Width_Frac",
    "WordWrap",
    "X1",
    "X10",
    "X11",
    "X12",
    "X13",
    "X14",
    "X15",
    "X16",
    "X17",
    "X18",
    "X19",
    "X1_Frac",
    "X2",
    "X20",
    "X21",
    "X22",
    "X23",
    "X2_Frac",
    "X3",
    "X3_Frac",
    "X4",
    "X4_Frac",
    "X5",
    "X5_Frac",
    "X6",
    "X7",
    "X8",
    "X9",
    "XSize",
    "Y1",
    "Y10",
    "Y11",
    "Y12",
    "Y13",
    "Y14",
    "Y15",
    "Y16",
    "Y17",
    "Y18",
    "Y19",
    "Y1_Frac",
    "Y2",
    "Y20",
    "Y21",
    "Y22",
    "Y23",
    "Y2_Frac",
    "Y3",
    "Y4",
    "Y5",
    "Y6",
    "Y7",
    "Y8",
    "Y9",
    "YSize",
];

/// One library component, ready to paste: `objects[0]` is the component; every other object names its owner by
/// its index in `objects` (the clipboard convention of `tr_edit::SheetEditor::paste`) – the component (`SchId(0)`)
/// for pins, graphics, texts and the implementation list, the implementation list for a model, the model for its
/// map list and parameters (since Q-044; before, every object was read as a child of the component and a placed
/// part's footprint model was not under its list any more). Library coordinates.
#[derive(Debug, Clone)]
pub struct LibComponent {
    pub name: String,
    pub description: String,
    pub objects: Vec<SchObject>,
    /// Storage of the component in the library file (e.g. `/RES`) – where [`write_schlib_component`] puts it back.
    pub storage: String,
    /// The records exactly as read, parallel to `objects` (the writer keeps unknown bytes of edited records).
    pub records: Vec<Vec<u8>>,
    /// Records of this component that could not be decoded (a component with any is not written back).
    pub undecoded: usize,
}

fn canonical(k: &str) -> String {
    SCHDOC_KEYS
        .iter()
        .find(|c| c.eq_ignore_ascii_case(k))
        .map(|c| c.to_string())
        .unwrap_or_else(|| k.to_string())
}

fn pascal(b: &[u8], o: &mut usize) -> String {
    let Some(&n) = b.get(*o) else {
        return String::new();
    };
    let s: String = b
        .get(*o + 1..*o + 1 + n as usize)
        .unwrap_or(&[])
        .iter()
        .map(|&c| c as char)
        .collect();
    *o += 1 + n as usize;
    s
}

/// Binary pin record → SchDoc pin properties. Layout (checked on every pin of the library files in the corpus):
/// u32 record (2), u8, u16 owner part, u8 display mode, 4 × u8 symbols (inner edge, outer edge, inside, outside),
/// pascal description, u8 formal type, u8 electrical, u8 conglomerate, i16 length, i16 x, i16 y (10 mil units),
/// u32 colour, pascal name, pascal designator, …
pub fn pin_props(b: &[u8]) -> Option<Props> {
    if b.len() < 13 || u32::from_le_bytes([b[0], b[1], b[2], b[3]]) != 2 {
        return None;
    }
    let part = i16::from_le_bytes([b[5], b[6]]);
    let mode = b[7];
    let mut o = 12;
    let desc = pascal(b, &mut o);
    let f = b.get(o..o + 13)?;
    let (formal, elec, congl) = (f[0], f[1], f[2]);
    let i16at = |k: usize| i16::from_le_bytes([f[k], f[k + 1]]) as i64;
    let (len, x, y) = (i16at(3), i16at(5), i16at(7));
    let color = u32::from_le_bytes([f[9], f[10], f[11], f[12]]);
    o += 13;
    let name = pascal(b, &mut o);
    let des = pascal(b, &mut o);
    if o > b.len() {
        return None;
    }
    let mut p = Props(vec![
        ("RECORD".into(), "2".into()),
        ("OwnerIndex".into(), "0".into()),
        ("OwnerPartId".into(), part.to_string()),
    ]);
    if mode != 0 {
        p.set("OwnerPartDisplayMode", mode.to_string());
    }
    for (k, v) in PIN_EDGE_SYMBOLS.into_iter().zip(&b[8..10]) {
        if *v != 0 {
            p.set(k, v.to_string());
        }
    }
    if !desc.is_empty() {
        p.set("Description", desc);
    }
    p.set("FormalType", formal.to_string());
    if elec != 0 {
        p.set("Electrical", elec.to_string());
    }
    p.set("PinConglomerate", congl.to_string());
    p.set("PinLength", len.to_string());
    if x != 0 {
        p.set("Location.X", x.to_string());
    }
    if y != 0 {
        p.set("Location.Y", y.to_string());
    }
    if color != 0 {
        p.set("Color", color.to_string());
    }
    p.set("Name", name);
    p.set("Designator", des);
    Some(p)
}

/// Read every component of a SchLib.
pub fn read_schlib(path: &std::path::Path) -> crate::Result<Vec<LibComponent>> {
    read_schlib_bytes(&std::fs::read(path)?)
}

/// Schematic components of every SchLib packed in an IntLib (`SchLib/*` streams: marker byte 2 + zlib, as the
/// footprint side – see [`crate::pcblib::read_intlib_footprints`]) (R5).
pub fn read_intlib_components(path: &std::path::Path) -> crate::Result<Vec<LibComponent>> {
    read_intlib_components_reported(path).map(|(parts, _)| parts)
}

/// [`read_intlib_components`] with the messages of [`read_schlib_reported`] for every library in the file.
pub fn read_intlib_components_reported(
    path: &std::path::Path,
) -> crate::Result<(Vec<LibComponent>, Vec<String>)> {
    let (mut out, mut notes) = (Vec::new(), Vec::new());
    for raw in crate::pcblib::intlib_streams(path, "/schlib/")? {
        let (parts, more) = read_schlib_reported(&raw)?;
        out.extend(parts);
        notes.extend(more);
    }
    out.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    Ok((out, notes))
}

/// Read every component of a SchLib (compound-file bytes).
pub fn read_schlib_bytes(bytes: &[u8]) -> crate::Result<Vec<LibComponent>> {
    read_schlib_reported(bytes).map(|(parts, _)| parts)
}

/// [`read_schlib_bytes`] with one message for every storage that holds records but no component (it is left out), for
/// every component with records that do not decode, and for every name in the library's list without a component.
pub fn read_schlib_reported(bytes: &[u8]) -> crate::Result<(Vec<LibComponent>, Vec<String>)> {
    let mut comp = cfb::CompoundFile::open(std::io::Cursor::new(bytes))
        .map_err(|e| crate::Error::Format(format!("not a compound file: {e}")))?;
    let datas: Vec<String> = comp
        .walk()
        .filter(|e| e.is_stream() && e.name() == "Data")
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let mut out = Vec::new();
    let mut notes = Vec::new();
    // a stream that cannot be read is reported below or by the images' own reader
    let mut stream = |name: &str| {
        let mut d = Vec::new();
        let read = comp.open_stream(name).ok();
        read.and_then(|mut s| s.read_to_end(&mut d).ok());
        d
    };
    let pictures = stream("/Storage");
    let head = stream("/FileHeader");
    let head = records::parse_props(head.get(4..).unwrap_or(&[]));
    let fonts = font_table(&head).unwrap_or_else(|e| {
        notes.push(format!("/FileHeader: the font table is left out: {e}"));
        Vec::new()
    });
    let fonts = std::sync::Arc::new(fonts);
    for s in datas {
        let storage = s.trim_end_matches("/Data");
        let mut data = Vec::new();
        comp.open_stream(&s)?.read_to_end(&mut data)?;
        let mut objs: Vec<SchObject> = Vec::new();
        let mut recs: Vec<Vec<u8>> = Vec::new();
        let mut undecoded = 0;
        // file record index → object index (records that do not decode are left out of `objs`)
        let mut at: Vec<Option<u32>> = Vec::new();
        for (i, (kind, rec)) in records::split_raw(&data)?.into_iter().enumerate() {
            let Some(props) = normalized_props(kind, rec) else {
                undecoded += 1;
                at.push(None);
                continue;
            };
            // QUEUE Q-250: a point count above the record's length is a damaged record, not an allocation
            crate::schdoc::count_key(i, &props, "LocationCount", rec.len().saturating_sub(4))?;
            recs.push(rec.to_vec());
            let k = objs.len() as u32;
            at.push(Some(k));
            let mut props = props;
            // the owner: a record without the key is a child of the component (record 0); a record with it names
            // its owner by the record's index in this stream – a model under its implementation list, a map entry
            // under its map list (local library files, counts only: 624 of 624 models name an implementation list,
            // 198 of 198 map entries a map list). An index that names no earlier decoded record falls back to the
            // component.
            let owner = props
                .get_i64("OwnerIndex")
                .and_then(|v| usize::try_from(v).ok())
                .and_then(|v| at.get(v).copied().flatten())
                .filter(|v| *v < k)
                .unwrap_or(0);
            if k > 0 {
                props.set("OwnerIndex", owner.to_string());
            }
            let mut o = crate::schdoc::object_from_props(k, props);
            if k > 0 {
                o.owner = Some(SchId(owner));
            }
            objs.push(o);
        }
        if objs
            .first()
            .is_none_or(|c| c.kind != tr_model::sch::SchKind::Component)
        {
            // the file version storage is no component (as in a PcbLib)
            if storage != "/FileVersionInfo" {
                notes.push(format!(
                    "{storage}: left out, its first record is not a component"
                ));
            }
            continue;
        }
        if undecoded > 0 {
            notes.push(format!(
                "{storage}: {undecoded} record(s) could not be read"
            ));
        }
        crate::storage::attach_pictures(&mut objs, &pictures);
        for o in &mut objs {
            o.fonts = Some(fonts.clone());
        }
        out.push(LibComponent {
            storage: storage.to_string(),
            records: recs,
            undecoded,
            name: objs[0].props.get("LibReference").unwrap_or("").to_string(),
            description: objs[0]
                .props
                .get("ComponentDescription")
                .unwrap_or("")
                .to_string(),
            objects: objs,
        });
    }
    out.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    // the list is only compared: a library whose list cannot be read still opens
    let mut data = Vec::new();
    match comp.open_stream("/FileHeader") {
        Ok(mut header) => {
            if let Err(e) = header.read_to_end(&mut data) {
                notes.push(format!("/FileHeader: the library's list: {e}"));
                data.clear();
            }
        }
        Err(e) => notes.push(format!("/FileHeader: the library's list: {e}")),
    }
    let h = records::parse_props(data.get(4..).unwrap_or(&[]));
    for (_, name) in h.0.iter().filter(|(k, _)| is_list_key(k)) {
        // the list may spell a character outside ASCII in another way than the component (`?` or a code page)
        let comparable = name.is_ascii() && !name.contains('?');
        if comparable
            && !out
                .iter()
                .any(|c: &LibComponent| c.name.eq_ignore_ascii_case(name))
        {
            notes.push(format!(
                "{name}: in the library's list, but the file has no such component"
            ));
        }
    }
    Ok((out, notes))
}

/// The properties the reader gives a record (text: SchDoc key casing, without `IndexInSheet`; pin: decoded binary) –
/// without the `OwnerIndex` the reader adds.
fn normalized_props(kind: u8, rec: &[u8]) -> Option<Props> {
    let body = rec.get(4..)?;
    if kind == 0 {
        let p = records::parse_props(body);
        let mut q = Props(p.0.into_iter().map(|(k, v)| (canonical(&k), v)).collect());
        // IndexInSheet / library-only keys are not sheet properties
        q.remove("IndexInSheet");
        Some(q)
    } else {
        pin_props(body)
    }
}

/// The symbols on a pin's inner and outer edge (clock, dot …) as a sheet names them: the first two of the four symbol
/// bytes of a library's pin.
const PIN_EDGE_SYMBOLS: [&str; 2] = ["SymBol_InnerEdge", "SymBol_OuterEdge"];

fn put_pascal(out: &mut Vec<u8>, s: &str) -> crate::Result<()> {
    let b: Vec<u8> = s
        .chars()
        .map(|c| u8::try_from(u32::from(c)))
        .collect::<Result<_, _>>()
        .map_err(|_| {
            crate::Error::Format(format!(
                "pin text {s:?} has a character that the library's pin record cannot hold"
            ))
        })?;
    if b.len() > 255 {
        return Err(crate::Error::Format(format!("pin text too long: {s}")));
    }
    out.push(b.len() as u8);
    out.extend(b);
    Ok(())
}

/// Binary pin record (u32 header with kind 1 in the top byte + payload) from SchDoc pin properties; the bytes the
/// properties do not describe (pin symbols at 8..12, everything after the designator) come from `template` (the
/// pin's original record) or are zero for a new pin.
fn pin_record(p: &Props, template: Option<&[u8]>) -> crate::Result<Vec<u8>> {
    let int = |k: &str| p.get_i64(k).unwrap_or(0);
    let i16v = |k: &str| -> crate::Result<[u8; 2]> {
        let v = int(k);
        if p.get(&format!("{k}_Frac")).is_some_and(|f| f.trim() != "0") {
            return Err(crate::Error::Format(format!(
                "pin {k} is off the 10-mil grid"
            )));
        }
        i16::try_from(v)
            .map(|x| x.to_le_bytes())
            .map_err(|_| crate::Error::Format(format!("pin {k} out of range")))
    };
    let (mut symbols, tail) = match template.and_then(|t| t.get(4..)) {
        Some(b) if b.len() >= 13 => {
            let mut o = 12;
            let _ = pascal(b, &mut o);
            o += 13;
            let _ = pascal(b, &mut o);
            let _ = pascal(b, &mut o);
            (b[8..12].to_vec(), b.get(o..).unwrap_or(&[0, 0, 0]).to_vec())
        }
        _ => (vec![0; 4], vec![0, 0, 0]),
    };
    for (b, k) in symbols.iter_mut().zip(PIN_EDGE_SYMBOLS) {
        if let Some(v) = p.get_i64(k) {
            *b = u8::try_from(v)
                .map_err(|_| crate::Error::Format(format!("pin {k} out of range: {v}")))?;
        }
    }
    let mut b = 2u32.to_le_bytes().to_vec();
    b.push(0);
    b.extend((int("OwnerPartId") as i16).to_le_bytes());
    b.push(int("OwnerPartDisplayMode") as u8);
    b.extend(&symbols);
    put_pascal(&mut b, p.get("Description").unwrap_or(""))?;
    b.push(int("FormalType") as u8);
    b.push(int("Electrical") as u8);
    b.push(int("PinConglomerate") as u8);
    b.extend(i16v("PinLength")?);
    b.extend(i16v("Location.X")?);
    b.extend(i16v("Location.Y")?);
    b.extend((int("Color") as u32).to_le_bytes());
    put_pascal(&mut b, p.get("Name").unwrap_or(""))?;
    put_pascal(&mut b, p.get("Designator").unwrap_or(""))?;
    b.extend(tail);
    let mut out = ((b.len() as u32) | (1 << 24)).to_le_bytes().to_vec();
    out.extend(b);
    Ok(out)
}

/// One object of an edited library component for [`write_schlib_component`]: its current properties (fields synced
/// into `props`) and the index of the record it was read from (`None` = new object).
#[derive(Debug, Clone)]
pub struct LibEdit {
    pub props: Props,
    pub record: Option<usize>,
    /// Unchanged since reading: the record is copied byte for byte.
    pub untouched: bool,
}

/// The Comment parameter (record 41) of a new library part – keys, key order and values as measured (Q-329):
/// `IndexInSheet=-1`, no `OwnerIndex`, standing after the designator record and before the models; a part whose
/// comment is not set has the record too, with the text `*` (shown, as measured for a part made without a comment; the
/// part shows its name instead once it is placed).
/// The text is stored as given (`=Value` stays `=Value`). The location is the same for every part: placing the part
/// computes the comment's place anew. A text outside ASCII is UNVERIFIED.
pub fn comment_object(comment: &str) -> LibEdit {
    let comment = comment.trim();
    let set = !comment.is_empty() && comment != UNSET_COMMENT;
    let mut props = Props(vec![
        ("RECORD".into(), "41".into()),
        ("IndexInSheet".into(), NO_SHEET_INDEX.into()),
        ("OwnerPartId".into(), "-1".into()),
        ("Location.X".into(), "-5".into()),
        ("Location.Y".into(), "-15".into()),
        ("Color".into(), "8388608".into()),
        ("FontID".into(), "1".into()),
    ]);
    props.set("Text", if set { comment } else { UNSET_COMMENT });
    props.set("Name", "Comment");
    props.set("UniqueID", crate::schdoc::fresh_unique_id());
    LibEdit {
        props,
        record: None,
        untouched: false,
    }
}

/// The text of a library part's Comment that is not set.
const UNSET_COMMENT: &str = "*";
/// `IndexInSheet` of a library part's Comment record.
const NO_SHEET_INDEX: &str = "-1";

/// SchLib writer v0 (R5): write `objects` (component first) as the `Data` stream of `comp`'s storage into a copy of
/// `template` (the library file as on disk); every other stream is copied byte for byte. Unchanged objects keep their
/// record bytes; a changed text record keeps its own keys / spelling / order and gets only the changed values (keys the
/// reader drops – `IndexInSheet`, the real `OwnerIndex` – stay as they were); a changed pin keeps its symbol bytes and
/// trailing bytes. New objects: text records from their properties (no `OwnerIndex`: children of the component), pins
/// encoded. A raw `OwnerIndex` follows its owner when records were removed or pins moved ([`encode_component`]).
/// `FileHeader` `Weight` follows the record count when it equals the library's total (or total + 1 – the corpus library counts the header too). Only the component's
/// content may change (no rename / new / removed components). Self-check: the written library reads back with the
/// edited properties, else nothing is replaced.
pub fn write_schlib_component(
    template: &[u8],
    comp: &LibComponent,
    objects: &[LibEdit],
    path: &std::path::Path,
) -> crate::Result<()> {
    write_schlib_component_with(template, comp, objects, &LibExtras::default(), path)
}

/// What the edited objects of a component need outside of their records.
#[derive(Debug, Clone, Copy, Default)]
pub struct LibExtras<'a> {
    /// The font table that the font numbers of the edited objects belong to: that of the library as it was read and
    /// the fonts added since. Empty = the library's own.
    pub fonts: &'a [SchFont],
    /// Objects whose pictures ([`SchObject::picture`]) the library must hold.
    pub pictures: &'a [SchObject],
}

/// [`write_schlib_component`] with the fonts and pictures the editor added: they go into the font table (`/FileHeader`)
/// and the image stream (`/Storage`) of the library, which all its components share.
pub fn write_schlib_component_with(
    template: &[u8],
    comp: &LibComponent,
    objects: &[LibEdit],
    extras: &LibExtras<'_>,
    path: &std::path::Path,
) -> crate::Result<()> {
    if comp.undecoded > 0 {
        return Err(crate::Error::Format(format!(
            "{}: {} records of this component are not decoded – not saved",
            comp.name, comp.undecoded
        )));
    }
    if objects.first().and_then(|o| o.props.get("RECORD")) != Some("1") {
        return Err(crate::Error::Format(
            "the component record must come first".into(),
        ));
    }
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(template))
        .map_err(|e| crate::Error::Format(format!("not a compound file: {e}")))?;
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let target = format!("{}/Data", comp.storage);
    if !names.iter().any(|n| n == &target) {
        return Err(crate::Error::Format(format!(
            "{target} not in the library file"
        )));
    }
    let mut streams: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total_before = 0usize;
    for n in &names {
        let mut d = Vec::new();
        c.open_stream(n)?.read_to_end(&mut d)?;
        if n.ends_with("/Data") && n.matches('/').count() == 2 {
            total_before += records::split_raw(&d).map(|v| v.len()).unwrap_or(0);
        }
        streams.push((n.clone(), d));
    }
    let mut objects = objects.to_vec();
    if let Some((_, d)) = streams.iter_mut().find(|(n, _)| n == "/FileHeader") {
        let mut h = records::parse_props(d.get(4..).unwrap_or(&[]));
        if put_fonts(&mut h, extras.fonts, &mut objects)? {
            *d = records::write_text_record(&h);
        }
    }
    let pictures = name_pictures(&streams, &target, extras.pictures, &mut objects)?;
    crate::schdoc::put_pictures(&mut streams, pictures.iter())?;
    let Encoded {
        objects,
        data,
        owners,
    } = encode_component(&comp.records, &objects, false)?;
    let objects = objects.as_slice();
    let old_n = streams
        .iter()
        .find(|(n, _)| n == &target)
        .map(|(_, d)| records::split_raw(d).map(|v| v.len()).unwrap_or(0))
        .unwrap_or(0);
    let new_n = records::split_raw(&data)?.len();
    for (n, d) in streams.iter_mut() {
        if n == &target {
            *d = data.clone();
        } else if n == "/FileHeader" && new_n != old_n {
            let mut h = records::parse_props(d.get(4..).unwrap_or(&[]));
            // Weight = the record count of the library (the corpus library counts one more – the header itself)
            if let Some(w) = h.get_i64("Weight") {
                let t = total_before as i64;
                if w == t || w == t + 1 {
                    h.set("Weight", (w + new_n as i64 - old_n as i64).to_string());
                    *d = records::write_text_record(&h);
                }
            }
        }
    }
    let tmp = crate::temp::Temp::beside(path, "SchLib")?;
    records::write_compound_like(tmp.path(), Some(template), &streams)?;
    std::fs::read(tmp.path())
        .map_err(crate::Error::from)
        .and_then(|f| check_written(&f, &comp.storage, &comp.name, objects, &owners))?;
    tmp.replace(path)?;
    Ok(())
}

/// The `pictures` of the symbol in the stream `target`, renamed (in its records `objects` too) where another symbol of
/// the library shows a different picture under that name: all symbols share one image stream.
fn name_pictures(
    streams: &[(String, Vec<u8>)],
    target: &str,
    pictures: &[SchObject],
    objects: &mut [LibEdit],
) -> crate::Result<Vec<SchObject>> {
    let mut pictures: Vec<SchObject> = (pictures.iter())
        .filter(|o| o.picture.is_some())
        .cloned()
        .collect();
    if pictures.is_empty() {
        return Ok(pictures);
    }
    let storage = streams.iter();
    let mut storage = storage.filter(|(n, _)| n.eq_ignore_ascii_case("/Storage"));
    let storage = storage.next().map_or(&[][..], |(_, d)| d);
    let mut others = std::collections::BTreeSet::new();
    for (n, d) in streams {
        if n != target && n.ends_with("/Data") && n.matches('/').count() == 2 {
            let Ok(list) = records::split_raw(d) else {
                // a damaged symbol may show any of the pictures
                others.extend(crate::storage::picture_keys(storage));
                continue;
            };
            for (_, r) in list.iter().filter(|(kind, _)| *kind == 0) {
                others.extend(crate::storage::picture_key(&records::parse_props(&r[4..])));
            }
        }
    }
    let new = crate::storage::names_beside(storage, &others, &pictures);
    if new.is_empty() {
        return Ok(pictures);
    }
    let rename = |p: &mut Props| {
        let name = crate::storage::picture_key(p).and_then(|k| new.get(&k));
        name.map(|n| p.set("FileName", n.clone())).is_some()
    };
    for o in &mut pictures {
        rename(&mut o.props);
    }
    for o in objects {
        if rename(&mut o.props) {
            o.untouched = false;
        }
    }
    Ok(pictures)
}

/// Give the edited `objects` the rows of the library's font table (in its file header `h`) for their font numbers,
/// which count in `fonts`. A font the library lacks is added behind its last one; `true` when there was one.
fn put_fonts(h: &mut Props, fonts: &[SchFont], objects: &mut [LibEdit]) -> crate::Result<bool> {
    if fonts.is_empty() {
        return Ok(false);
    }
    let mut table = font_table(h)?;
    let old = table.len();
    for o in objects.iter_mut().filter(|o| !o.untouched) {
        for (_, v) in o.props.0.iter_mut().filter(|(k, _)| is_font_key(k)) {
            let id = v
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1));
            let Some((id, font)) = id.and_then(|i| Some((i, fonts.get(i)?))) else {
                continue;
            };
            if table.get(id) == Some(font) {
                continue;
            }
            let row = table.iter().position(|f| f == font).unwrap_or_else(|| {
                table.push(font.clone());
                table.len() - 1
            });
            *v = (row + 1).to_string();
        }
    }
    if table.len() == old {
        return Ok(false);
    }
    let mut keys = Props::default();
    keys.set("FontIdCount", old.to_string());
    for f in &table[old..] {
        f.append_to(&mut keys);
    }
    let rows = keys.0.split_off(1);
    // the keys of a font stand behind those of the font before it (measured)
    let last = old.to_string();
    let of_last = |k: &str| {
        k.strip_suffix(&last)
            .is_some_and(|k| FONT_KEYS.contains(&k))
    };
    let at =
        h.0.iter()
            .rposition(|(k, _)| k == "FontIdCount" || of_last(k));
    let at = at.map_or(h.0.len(), |i| i + 1);
    h.0.splice(at..at, rows);
    h.set("FontIdCount", table.len().to_string());
    Ok(true)
}

/// The font table in a library's file header `h`. Every font has keys of its own: a count above the number of keys is
/// damaged.
fn font_table(h: &Props) -> crate::Result<Vec<SchFont>> {
    crate::schdoc::count_key(0, h, "FontIdCount", h.0.len())?;
    Ok(SchFont::table_from(h))
}

/// The keys of a font table, each followed by the number of its font.
const FONT_KEYS: [&str; 6] = [
    "Size",
    "Rotation",
    "Italic",
    "Bold",
    "Underline",
    "FontName",
];

/// The `Data` stream of one component (the record loop of [`write_schlib_component`] and
/// [`add_schlib_component_with_objects`]): `objects` in the order of [`pins_not_last`], the stream, and per written
/// object the owner index the reader must give it back (`None` = not checked: a raw owner that names a removed
/// record). Raw `OwnerIndex` values of read records count in the record list as read; when records were removed or
/// pins moved, they are renumbered to where their owner now stands (before, a model kept a stale index and ended up
/// under another record). New text records: with `keep_new_owner` their `OwnerIndex` names an earlier object by its
/// index in `objects` as given and is written as its final record index (0 = left out: a child of the component);
/// without it they carry none (the editor's new objects are children of the component).
fn encode_component(
    records_in: &[Vec<u8>],
    objects: &[LibEdit],
    keep_new_owner: bool,
) -> crate::Result<Encoded> {
    let order = pins_not_last_order(objects);
    let mut pos_of_input = vec![0usize; objects.len()];
    let mut pos_of_record = std::collections::HashMap::new();
    for (p, &i) in order.iter().enumerate() {
        pos_of_input[i] = p;
        if let Some(j) = objects[i].record {
            pos_of_record.insert(j, p);
        }
    }
    let mut data: Vec<u8> = Vec::new();
    let mut owners = Vec::with_capacity(order.len());
    for (p, &i) in order.iter().enumerate() {
        let o = &objects[i];
        let orig = o.record.and_then(|k| records_in.get(k));
        if o.props.get("RECORD") == Some("2") {
            match orig {
                Some(r) if o.untouched => data.extend(r),
                _ => data.extend(pin_record(&o.props, orig.map(|r| r.as_slice()))?),
            }
            owners.push(Some(0));
            continue;
        }
        let (mut props, owner) = match orig {
            Some(r) => {
                // the record's own key list (with the changed values when edited)
                let mut raw = records::parse_props(r.get(4..).unwrap_or(&[]));
                if !o.untouched {
                    let before = normalized_props(0, r).unwrap_or_default();
                    for (k, v) in &o.props.0 {
                        if k == "OwnerIndex" {
                            continue;
                        }
                        if before.get(k) != Some(v.as_str()) {
                            raw.set(k, v.clone());
                        }
                    }
                    for (k, _) in &before.0 {
                        if o.props.get(k).is_none() {
                            raw.remove(k);
                        }
                    }
                }
                let owner = match raw
                    .get("OwnerIndex")
                    .map(|v| v.trim().parse::<usize>().ok())
                {
                    None => Some(0),
                    Some(Some(j)) => match pos_of_record.get(&j) {
                        Some(&q) => {
                            if q != j {
                                raw.set("OwnerIndex", q.to_string());
                            }
                            Some(if q < p { q } else { 0 })
                        }
                        None => None,
                    },
                    Some(None) => None,
                };
                let same = raw.get("OwnerIndex")
                    == records::parse_props(r.get(4..).unwrap_or(&[])).get("OwnerIndex");
                if o.untouched && same {
                    data.extend(r);
                    owners.push(owner);
                    continue;
                }
                (raw, owner)
            }
            None => {
                let mut props = o.props.clone();
                let named = props
                    .get("OwnerIndex")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .filter(|&k| keep_new_owner && k > 0);
                props.remove("OwnerIndex");
                let mut owner = 0;
                if let Some(k) = named {
                    let Some(q) = pos_of_input.get(k).copied().filter(|&q| q < p) else {
                        let e = format!("object {i}: owner {k} is not an earlier object");
                        return Err(crate::Error::Format(e));
                    };
                    props.set("OwnerIndex", q.to_string());
                    owner = q;
                }
                (props, Some(owner))
            }
        };
        if props.get("RECORD").is_none() {
            props.set("RECORD", o.props.get("RECORD").unwrap_or("0"));
        }
        records::check_text_record(&props, &format!("symbol object {i}"))?;
        data.extend(records::write_text_record(&props));
        owners.push(owner);
    }
    let objects = order.iter().map(|&i| objects[i].clone()).collect();
    Ok(Encoded {
        objects,
        data,
        owners,
    })
}

/// Result of [`encode_component`]: the objects in written order, the `Data` stream, the expected reader owners.
struct Encoded {
    objects: Vec<LibEdit>,
    data: Vec<u8>,
    owners: Vec<Option<usize>>,
}

/// Self-check of a written library: the component in `storage` reads back with the properties of `objects` and the
/// owners of `owners` (`None` = not checked).
fn check_written(
    file: &[u8],
    storage: &str,
    name: &str,
    objects: &[LibEdit],
    owners: &[Option<usize>],
) -> crate::Result<()> {
    let back = read_schlib_bytes(file)?;
    let Some(bc) = back.iter().find(|x| x.storage == storage) else {
        return Err(crate::Error::Format(
            "self-check: component missing after writing".into(),
        ));
    };
    let want: Vec<Props> = objects
        .iter()
        .map(|o| {
            let mut p = o.props.clone();
            p.remove("OwnerIndex");
            if p.get("RECORD") == Some("2") {
                // the binary pin has no "absent" – the reader leaves zero / empty values out
                for k in [
                    "OwnerPartDisplayMode",
                    "Description",
                    "Electrical",
                    "Location.X",
                    "Location.Y",
                    "Color",
                    PIN_EDGE_SYMBOLS[0],
                    PIN_EDGE_SYMBOLS[1],
                ] {
                    if matches!(p.get(k), Some("0") | Some("")) {
                        p.remove(k);
                    }
                }
            }
            p
        })
        .collect();
    let got: Vec<Props> = bc
        .objects
        .iter()
        .zip(&bc.records)
        .zip(&want)
        .map(|((o, raw), w)| {
            let mut p = o.props.clone();
            p.remove("OwnerIndex");
            // the reader drops `IndexInSheet`: the one value a new record may carry (the Comment of a part) is
            // compared with the record itself
            if w.get("IndexInSheet") == Some(NO_SHEET_INDEX)
                && records::parse_props(raw.get(4..).unwrap_or(&[])).get("IndexInSheet")
                    == Some(NO_SHEET_INDEX)
            {
                p.set("IndexInSheet", NO_SHEET_INDEX);
            }
            p
        })
        .collect();
    let same = want.len() == bc.objects.len()
        && want.iter().zip(&got).all(|(a, b)| {
            a.0.len() == b.0.len() && a.0.iter().all(|(k, v)| b.get(k) == Some(v.as_str()))
        });
    let first = if same {
        // owners: object index of the owner as the reader gives it (the component for its children)
        let got_owner = |k: usize| bc.objects[k].owner.map(|o| o.0 as usize).unwrap_or(0);
        match (0..got.len()).find(|&k| {
            owners
                .get(k)
                .copied()
                .flatten()
                .is_some_and(|w| w != got_owner(k))
        }) {
            Some(k) => format!(
                "object {k}: owner {} vs {}",
                owners[k].unwrap_or(0),
                got_owner(k)
            ),
            None => return Ok(()),
        }
    } else {
        want.iter()
            .zip(&got)
            .position(|(a, b)| a != b)
            .map(|k| format!("object {k}: {:?} vs {:?}", want[k], got[k]))
            .unwrap_or_else(|| format!("{} vs {} objects", want.len(), bc.objects.len()))
    };
    Err(crate::Error::Format(format!(
        "self-check failed for {name} – library not replaced ({})",
        first.chars().take(400).collect::<String>()
    )))
}

/// RefEDA cannot read a component whose `Data` stream ENDS with a binary pin record ("Load file error: Error
/// Reading/Writing" – oracle R20261102T2207: the same pins load when any text record follows them; no corpus
/// component ends with a pin). Trailing pins (e.g. a pin just placed) move to the end of the last pin run before them,
/// or right after the component record when there is none. Corpus order (Q-377): mostly component, graphics, pins,
/// parameters; pins before the graphics and mixed runs occur too – the record order is the paint order.
pub fn pins_not_last(objects: &[LibEdit]) -> Vec<LibEdit> {
    pins_not_last_order(objects)
        .into_iter()
        .map(|i| objects[i].clone())
        .collect()
}

/// The order of [`pins_not_last`] as indices into `objects`.
fn pins_not_last_order(objects: &[LibEdit]) -> Vec<usize> {
    let is_pin = |o: &LibEdit| o.props.get("RECORD") == Some("2");
    let all: Vec<usize> = (0..objects.len()).collect();
    let Some(last_text) = objects.iter().rposition(|o| !is_pin(o)) else {
        return all;
    };
    if last_text + 1 == objects.len() {
        return all;
    }
    let (head, tail) = all.split_at(last_text + 1);
    // end of the last pin run inside `head` (pins followed by a non-pin), else after the component record
    let at = objects[..=last_text]
        .iter()
        .rposition(is_pin)
        .map(|k| k + 1)
        .unwrap_or(1.min(head.len()));
    let mut out = head[..at].to_vec();
    out.extend_from_slice(tail);
    out.extend_from_slice(&head[at..]);
    out
}

pub(crate) fn lib_streams(template: &[u8]) -> crate::Result<Vec<(String, Vec<u8>)>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(template))
        .map_err(|e| crate::Error::Format(format!("not a compound file: {e}")))?;
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let mut out = Vec::new();
    for n in names {
        let mut d = Vec::new();
        c.open_stream(&n)?.read_to_end(&mut d)?;
        out.push((n, d));
    }
    Ok(out)
}

pub(crate) fn header_props(streams: &[(String, Vec<u8>)]) -> crate::Result<Props> {
    streams
        .iter()
        .find(|(n, _)| n == "/FileHeader")
        .map(|(_, d)| records::parse_props(d.get(4..).unwrap_or(&[])))
        .ok_or_else(|| crate::Error::Format("library without FileHeader".into()))
}

/// How many components the `FileHeader` lists (its `LibRef<i>` entries). `CompCount` says the same in a sound file; a
/// damaged count must not drive a loop (QUEUE Q-250), overflow or overwrite an entry.
fn listed(h: &Props) -> usize {
    h.0.iter().filter(|(k, _)| is_list_key(k)).count()
}

/// `LibRef<i>`: the name of component `i` in the `FileHeader` list.
fn is_list_key(k: &str) -> bool {
    k.split_at_checked(6).is_some_and(|(p, i)| {
        p.eq_ignore_ascii_case("LibRef") && !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit())
    })
}

/// List index of a component added to a library that holds `parts` components: the first free one after as many as the
/// list has (a damaged list may have gaps, no entry is overwritten).
fn next_listed(h: &Props, parts: usize) -> usize {
    let mut n = match listed(h) {
        0 => parts,
        n => n,
    };
    while h.get(&format!("LibRef{n}")).is_some() {
        n += 1;
    }
    n
}

fn finish(
    template: &[u8],
    streams: &[(String, Vec<u8>)],
    path: &std::path::Path,
) -> crate::Result<()> {
    let tmp = crate::temp::Temp::beside(path, "SchLib")?;
    records::write_compound_like(tmp.path(), Some(template), streams)?;
    read_schlib_bytes(&std::fs::read(tmp.path())?)?;
    tmp.replace(path)?;
    Ok(())
}

/// A storage name for a new component: the reference names each component's storage by its library reference (all 42
/// corpus components); compound-file names are at most 31 characters and cannot hold `/ \ : !`.
fn storage_name(name: &str) -> crate::Result<String> {
    if name.is_empty() || name.encode_utf16().count() > 31 || name.contains(['/', '\\', ':', '!']) {
        return Err(crate::Error::Format(format!(
            "component name {name:?}: 1–31 characters without / \\ : !"
        )));
    }
    Ok(format!("/{name}"))
}

/// Tools › New Component (R5): a new component `name` in the library file – its storage with one component record (a
/// copy of the library's first component record with the new library reference, empty description, one part), the
/// `FileHeader` component list (`CompCount`, `LibRef<n>`, `CompDescr<n>`, `PartCount<n>`) and `Weight` + 1. Written at
/// once (temp file + rename, read back first).
pub fn add_schlib_component(
    template: &[u8],
    name: &str,
    path: &std::path::Path,
) -> crate::Result<()> {
    let lib = read_schlib_bytes(template)?;
    if lib.iter().any(|c| c.name.eq_ignore_ascii_case(name)) {
        return Err(crate::Error::Format(format!(
            "the library already has {name}"
        )));
    }
    let storage = storage_name(name)?;
    let mut streams = lib_streams(template)?;
    if streams
        .iter()
        .any(|(n, _)| n.starts_with(&format!("{storage}/")))
    {
        return Err(crate::Error::Format(format!("storage {storage} exists")));
    }
    let mut rec = match lib.first().and_then(|c| c.records.first()) {
        Some(r) => records::parse_props(&r[4..]),
        None => Props(vec![("RECORD".into(), "1".into())]),
    };
    rec.set("LibReference", name);
    rec.set("ComponentDescription", "");
    rec.set("PartCount", "2");
    rec.set("CurrentPartId", "1");
    for k in [
        "UniqueID",
        "DesignItemId",
        "LibraryPath",
        "SourceLibraryName",
        "TargetFileName",
    ] {
        rec.remove(k);
    }
    streams.push((format!("{storage}/Data"), records::write_text_record(&rec)));
    let mut h = header_props(&streams)?;
    let n = next_listed(&h, lib.len());
    h.set("CompCount", (n + 1).to_string());
    h.set(&format!("LibRef{n}"), name);
    h.set(&format!("CompDescr{n}"), "");
    h.set(&format!("PartCount{n}"), "2");
    if let Some(w) = h.get_i64("Weight") {
        h.set("Weight", w.saturating_add(1).to_string());
    }
    for (s, d) in streams.iter_mut() {
        if s == "/FileHeader" {
            *d = records::write_text_record(&h);
        }
    }
    finish(template, &streams, path)
}

/// A new component WITH its content in one write (R14: a part built over MCP – rectangle, pins, designator, footprint
/// model). `template` = an existing library to append to (read from disk, the result written to `path`); `None` = a
/// new library file at `path` in the layout of the oracle-checked sample library ([`crate::sample`]: `FileHeader`
/// with its font / sheet keys and a fresh `UniqueID`, root `Storage` stream) holding this one component – a library
/// is never written empty, and an existing file is never overwritten. `objects` are all new (`record: None`),
/// component record first; a child names its owner by its index in `objects` in `OwnerIndex` (a model under its
/// implementation list), written as the owner's final record index. Text keys are written upper case like the
/// library files. Trailing pins move in front of the graphics ([`pins_not_last`]). `FileHeader`: `CompCount` + 1,
/// `LibRef<n>` / `CompDescr<n>` / `PartCount<n>`, `Weight` + the record count (a new library: the record count, as
/// the sample). Self-check: the component reads back with these properties and owners and every other component of
/// the library still reads, else nothing is written.
pub fn add_schlib_component_with_objects(
    template: Option<&std::path::Path>,
    path: &std::path::Path,
    name: &str,
    descr: &str,
    objects: &[LibEdit],
) -> crate::Result<()> {
    let template = match template {
        Some(t) => Some(std::fs::read(t)?),
        None if path.exists() => {
            return Err(crate::Error::Format(format!(
                "{} exists – a new library never overwrites a file",
                path.display()
            )))
        }
        None => None,
    };
    let bytes = component_with_objects_bytes(template.as_deref(), name, descr, objects)?;
    let tmp = crate::temp::Temp::beside(path, "SchLib")?;
    std::fs::write(tmp.path(), &bytes)?;
    tmp.replace(path)?;
    Ok(())
}

/// The component record of a component added without content (Q-354 Add New › Schematic Library): the keys of the
/// sample / corpus component record, no designator, pins or graphics.
pub const NEW_COMPONENT_RECORD: &str =
    "|RECORD=1|PartCount=2|DisplayModeCount=1|OwnerPartId=-1|CurrentPartId=1|LibraryPath=*|AreaColor=11599871|Color=128";

/// Add New to Project › Schematic Library (Q-354 D1): a new library in memory holding ONE component `name` with only
/// its [`NEW_COMPONENT_RECORD`] (a library is never empty) – the same writer code as
/// [`add_schlib_component_with_objects`] with no template, self-checked the same way.
pub fn new_schlib_bytes(name: &str) -> crate::Result<Vec<u8>> {
    let comp = LibEdit {
        props: records::parse_props(NEW_COMPONENT_RECORD.as_bytes()),
        record: None,
        untouched: false,
    };
    component_with_objects_bytes(None, name, "", &[comp])
}

/// [`add_schlib_component_with_objects`] in memory: `template` = the library bytes to append to, `None` = a new
/// library in the sample layout. Returns the checked file bytes.
pub(crate) fn component_with_objects_bytes(
    template: Option<&[u8]>,
    name: &str,
    descr: &str,
    objects: &[LibEdit],
) -> crate::Result<Vec<u8>> {
    let storage = storage_name(name)?;
    if objects.first().and_then(|o| o.props.get("RECORD")) != Some("1") {
        return Err(crate::Error::Format(
            "the component record must come first".into(),
        ));
    }
    if objects.iter().any(|o| o.record.is_some()) {
        return Err(crate::Error::Format(
            "a new component holds new objects only".into(),
        ));
    }
    let mut objects: Vec<LibEdit> = objects
        .iter()
        .map(|o| LibEdit {
            props: Props(
                o.props
                    .0
                    .iter()
                    .map(|(k, v)| (k.to_ascii_uppercase(), v.clone()))
                    .collect(),
            ),
            record: None,
            untouched: false,
        })
        .collect();
    objects[0].props.set("LIBREFERENCE", name);
    objects[0].props.set("COMPONENTDESCRIPTION", descr);
    if objects[0].props.get("PARTCOUNT").is_none() {
        objects[0].props.set("PARTCOUNT", "2");
    }
    let parts = objects[0].props.get("PARTCOUNT").unwrap_or("2").to_string();
    let (template_bytes, mut streams, others) = match template {
        Some(bytes) => {
            let lib = read_schlib_bytes(bytes)?;
            if lib.iter().any(|c| c.name.eq_ignore_ascii_case(name)) {
                return Err(crate::Error::Format(format!(
                    "the library already has {name}"
                )));
            }
            let streams = lib_streams(bytes)?;
            let taken = format!("{storage}/").to_ascii_lowercase();
            if streams
                .iter()
                .any(|(n, _)| n.to_ascii_lowercase().starts_with(&taken))
            {
                return Err(crate::Error::Format(format!("storage {storage} exists")));
            }
            (bytes.to_vec(), streams, lib.len())
        }
        None => {
            let bytes = crate::sample::sample_schlib_bytes()?;
            // the sample's header and Storage stream; its component storage is not copied
            let streams: Vec<(String, Vec<u8>)> = lib_streams(&bytes)?
                .into_iter()
                .filter(|(n, _)| n == "/FileHeader" || n == "/Storage")
                .collect();
            (bytes, streams, 0)
        }
    };
    let Encoded {
        objects,
        data,
        owners,
    } = encode_component(&[], &objects, true)?;
    let count = records::split_raw(&data)?.len() as i64;
    let mut h = header_props(&streams)?;
    if template.is_none() {
        h.set("UniqueID", crate::schdoc::fresh_unique_id());
        h.set("Weight", count.to_string());
        h.set("CompCount", "0");
    } else if let Some(w) = h.get_i64("Weight") {
        h.set("Weight", w.saturating_add(count).to_string());
    }
    // a new library replaces the sample's own entry 0
    let n = match template {
        Some(_) => next_listed(&h, others),
        None => 0,
    };
    h.set("CompCount", (n + 1).to_string());
    h.set(&format!("LibRef{n}"), name);
    h.set(&format!("CompDescr{n}"), descr);
    h.set(&format!("PartCount{n}"), parts);
    for (s, d) in streams.iter_mut() {
        if s == "/FileHeader" {
            *d = records::write_text_record(&h);
        }
    }
    streams.push((format!("{storage}/Data"), data));
    let out = records::compound_like_bytes(Some(&template_bytes), &streams)?;
    check_written(&out, &storage, name, &objects, &owners)?;
    let back = read_schlib_bytes(&out)?;
    if back.len() != others + 1 {
        return Err(crate::Error::Format(format!(
            "self-check failed for {name} – {} components read back, {} expected",
            back.len(),
            others + 1
        )));
    }
    Ok(out)
}

/// Tools › Remove Component (R5): drop the component's storage (every stream under it), remove its `FileHeader` entry
/// (later entries move down one index), `CompCount` − 1, `Weight` − its record count.
pub fn remove_schlib_component(
    template: &[u8],
    name: &str,
    path: &std::path::Path,
) -> crate::Result<()> {
    let lib = read_schlib_bytes(template)?;
    let comp = lib
        .iter()
        .find(|c| c.name == name)
        .ok_or_else(|| crate::Error::Format(format!("no component {name}")))?;
    let prefix = format!("{}/", comp.storage);
    let mut streams: Vec<(String, Vec<u8>)> = lib_streams(template)?
        .into_iter()
        .filter(|(n, _)| !n.starts_with(&prefix))
        .collect();
    let mut h = header_props(&streams)?;
    let n = (h.get_i64("CompCount").unwrap_or(0).max(0) as u64).min(listed(&h) as u64) as usize;
    let k = (0..n)
        .find(|i| h.get(&format!("LibRef{i}")) == Some(name))
        .ok_or_else(|| crate::Error::Format(format!("{name} not in the FileHeader list")))?;
    for i in k..n {
        for key in ["LibRef", "CompDescr", "PartCount"] {
            let next = h.get(&format!("{key}{}", i + 1)).map(String::from);
            match next {
                Some(v) if i + 1 < n => h.set(&format!("{key}{i}"), v),
                _ => h.remove(&format!("{key}{i}")),
            }
        }
    }
    h.set("CompCount", (n - 1).to_string());
    if let Some(w) = h.get_i64("Weight") {
        h.set(
            "Weight",
            w.saturating_sub(comp.records.len() as i64)
                .max(0)
                .to_string(),
        );
    }
    for (s, d) in streams.iter_mut() {
        if s == "/FileHeader" {
            *d = records::write_text_record(&h);
        }
    }
    finish(template, &streams, path)
}
