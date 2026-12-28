//! Design › Make Schematic Library (Q-488): a new SchLib with every different component of the project's sheets once.
//!
//! OUR choices, UNVERIFIED against the reference tool: components are told apart by their library reference and the
//! look of the symbol (body graphics and pins of all parts and display modes, in the file's order because a later fill
//! covers an earlier one); parts that differ only in parameters, comment or footprints are one component, taken from
//! the first part that is neither turned nor mirrored, with a note when those differ; the same
//! name with another look gets `_2`, `_3` …; the library stands beside the project file under the project's name, is
//! written at once, joins the project and opens. The sheets are only read, unsaved edits included.
use std::collections::BTreeSet;
use std::path::Path;
use tr_edit::SheetEditor;
use tr_io_refeda::schlib::LibEdit;
use tr_io_refeda::schlib_build::{same_name, schlib_of_parts, storable_name, NewPart};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject};
use tr_model::units::Point;

pub const MENU: &str = "Make Schematic Library…";
const TITLE: &str = "Make Schematic Library";

/// State of the open window.
#[derive(Debug, Clone, Default)]
pub struct MakeSchLib {
    /// The library file; a relative path starts in the project folder.
    pub path: String,
    pub error: Option<String>,
}

/// One component of a sheet, moved to the origin, neither turned nor mirrored.
struct Taken {
    name: String,
    clip: Vec<SchObject>,
    /// Stood on the sheet neither turned nor mirrored: nothing had to be computed back.
    upright: bool,
    /// Mirrored and turned by a quarter: the file does not say which of the two was first, so this is the other way.
    other: Option<Vec<SchObject>>,
}

/// Components of one name that look the same.
struct Group {
    name: String,
    look: Vec<String>,
    /// The part the library gets, and its number in sheet order.
    part: Taken,
    first: usize,
    /// Another part of the group has other parameters, comment or footprints.
    values_differ: bool,
    /// Settings of any part of the group that the library cannot hold.
    lost: BTreeSet<String>,
}

/// The components of the sheets, ready for the library.
#[derive(Default)]
struct Collected {
    groups: Vec<Group>,
    fonts: Vec<SchFont>,
    parts: usize,
    /// Components whose place on the sheet is too far out to compute them back, by name.
    too_far: Vec<String>,
}

/// The farthest a coordinate of a component may be from 0 for [`upright`]: mirroring doubles the origin, turning adds
/// the distance to it, and both stay within the number range from here.
const FARTHEST: i64 = i64::MAX / 4;

/// Undo the mirroring and the turn of a component copied from a sheet and put its origin at 0, 0; `None` when a point
/// is too far out for that to be computed.
fn upright(clip: &[SchObject], turned_first: bool) -> Option<Vec<SchObject>> {
    let mut out = clip.to_vec();
    let Some((at, orientation, mirrored)) = clip
        .first()
        .map(|c| (c.location, c.orientation & 3, c.mirrored))
    else {
        return Some(out);
    };
    let back = if turned_first {
        (4 - orientation) % 4
    } else {
        orientation
    };
    // a model and what it owns have no place on the sheet
    let own = |o: &SchObject| o.owner.is_none() || (o.owner == Some(SchId(0)) && has_place(o));
    let near = |p: &Point| {
        p.x.checked_abs().is_some_and(|x| x <= FARTHEST)
            && p.y.checked_abs().is_some_and(|y| y <= FARTHEST)
    };
    let points = |o: &SchObject| {
        let mut v = vec![o.location];
        v.extend(o.corner);
        v.extend(o.points.iter().copied());
        v
    };
    if !out
        .iter()
        .filter(|o| own(o))
        .flat_map(points)
        .all(|p| near(&p))
    {
        return None;
    }
    for o in out.iter_mut().filter(|o| own(o)) {
        let full = (o.end_angle - o.start_angle).rem_euclid(360.0) == 0.0;
        if mirrored {
            tr_edit::mirror_object(o, at, true);
        }
        if back != 0 {
            tr_edit::rotate_object_quarters(o, at, back);
        }
        if full && (mirrored || back != 0) {
            // a full circle has no start: 0 to 360 again, not 90 to 90
            (o.start_angle, o.end_angle) = (0.0, 360.0);
        }
        tr_edit::translate(o, Point::ORIGIN - at);
        if !o.points.is_empty() {
            // drawn by its corners: a location of its own means nothing and would only tell equal parts apart
            o.location = Point::ORIGIN;
        }
    }
    if let Some(c) = out.first_mut() {
        c.orientation = 0;
        c.mirrored = false;
    }
    if mirrored || back != 0 {
        crate::libclip::settle_texts(&mut out);
    }
    Some(out)
}

/// What makes two components of one name look the same: every body object and pin of all parts and display modes, in
/// the file's order (a later fill covers an earlier one). The designator, parameters and models do not count.
fn look(clip: &[SchObject]) -> Vec<String> {
    clip.iter()
        .skip(1)
        .filter(|o| is_drawing(o))
        .map(|o| {
            let angles = matches!(
                o.kind,
                SchKind::Arc | SchKind::EllipticalArc | SchKind::Piechart
            )
            .then(|| {
                // the file keeps a thousandth of a degree
                let a =
                    |v: f64| format!("{:.3}", (v * 1000.0).round().rem_euclid(360_000.0) / 1000.0);
                (a(o.start_angle), a(o.end_angle))
            });
            let mut ends = vec![Some(o.location), o.corner];
            if o.kind == SchKind::Line {
                ends.sort_by_key(|p| p.map(|p| (p.x, p.y)));
            }
            let pin = (o.kind == SchKind::Pin).then(|| {
                let symbol = |k: &str| o.props.get_i64(k).unwrap_or(0);
                (
                    (o.orientation, o.pin_length, o.electrical),
                    (o.name.as_str(), o.show_name, o.show_designator),
                    (symbol("SymBol_InnerEdge"), symbol("SymBol_OuterEdge")),
                )
            });
            let place = (o.owner_part.max(0), o.owner_display_mode, ends, &o.points);
            let style = (o.color, o.area_color, o.solid, o.line_width, o.line_style());
            let size = (o.radius, o.radius2, angles);
            let text = pin
                .is_none()
                .then_some((o.orientation, o.justification, o.font_id));
            let rest = other_settings(o);
            format!(
                "{:?} {place:?} {style:?} {size:?} {:?} {} {} {pin:?} {text:?} {rest:?}",
                o.kind, o.text, o.hidden, o.mirrored
            )
        })
        .collect()
}

/// The settings of a body object that [`look`] does not read by name, known or not: one that differs makes another
/// component rather than getting lost. Of a pin only what the library stores.
fn other_settings(o: &SchObject) -> BTreeSet<(String, &str)> {
    let corner = |k: &str| {
        let n = k.strip_suffix("_FRAC").unwrap_or(k);
        let n = n.strip_prefix(['X', 'Y']).unwrap_or_default();
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
    };
    o.props
        .0
        .iter()
        .filter(|(_, v)| !matches!(v.trim(), "" | "0" | "F"))
        .map(|(k, v)| (k.to_ascii_uppercase(), v.trim()))
        .filter(|(k, _)| !READ_SETTINGS.contains(&k.trim_end_matches("_FRAC")) && !corner(k))
        .filter(|(k, _)| {
            o.kind != SchKind::Pin || PIN_KEYS.iter().any(|p| p.eq_ignore_ascii_case(k))
        })
        .collect()
}

/// The settings [`look`] compares by their meaning (the file's numbers change with the place and the turn), and those
/// that say whose an object is.
const READ_SETTINGS: [&str; 35] = [
    "RECORD",
    "OWNERINDEX",
    "OWNERPARTID",
    "OWNERPARTDISPLAYMODE",
    "INDEXINSHEET",
    "UNIQUEID",
    "LOCATION.X",
    "LOCATION.Y",
    "CORNER.X",
    "CORNER.Y",
    "LOCATIONCOUNT",
    "RADIUS",
    "SECONDARYRADIUS",
    "STARTANGLE",
    "ENDANGLE",
    "COLOR",
    "AREACOLOR",
    "ISSOLID",
    "LINEWIDTH",
    "LINESTYLE",
    "LINESTYLEEXT",
    "ORIENTATION",
    "JUSTIFICATION",
    "FONTID",
    "TEXT",
    "%UTF8%TEXT",
    "ISHIDDEN",
    "ISMIRRORED",
    "PINCONGLOMERATE",
    "PINLENGTH",
    "ELECTRICAL",
    "SYMBOL_INNEREDGE",
    "SYMBOL_OUTEREDGE",
    "NAME",
    "DESIGNATOR",
];

fn is_drawing(o: &SchObject) -> bool {
    has_place(o) && !matches!(o.kind, SchKind::Designator | SchKind::Parameter)
}

fn has_place(o: &SchObject) -> bool {
    !matches!(
        o.kind,
        SchKind::ImplementationList
            | SchKind::Implementation
            | SchKind::ImplMapList
            | SchKind::ImplMap
            | SchKind::ImplParamList
    )
}

/// The parameters, the comment and the models of a component; of a model every setting of it and of what it owns (the
/// same model name in another library can be another footprint), without the file's housekeeping.
fn values(clip: &[SchObject]) -> BTreeSet<(String, String)> {
    let model = |o: &SchObject| {
        let keep = |k: &str| {
            !["OwnerIndex", "IndexInSheet", "UniqueID"]
                .iter()
                .any(|h| h.eq_ignore_ascii_case(k))
        };
        let set: BTreeSet<(String, &str)> = (o.props.0.iter())
            .filter(|(k, _)| keep(k))
            .map(|(k, v)| (k.to_ascii_uppercase(), v.trim()))
            .collect();
        format!("{set:?}")
    };
    let mut models = Vec::new();
    let mut v: BTreeSet<(String, String)> = clip
        .iter()
        .filter_map(|o| match o.kind {
            SchKind::Parameter => Some((o.name.to_lowercase(), o.text.clone())),
            k if !has_place(o) => {
                models.push(format!("{k:?} {}", model(o)));
                None
            }
            _ => None,
        })
        .collect();
    v.insert(("|models".to_string(), models.join("\n")));
    v
}

impl Taken {
    /// `None` for no component, `Err` with its name for one too far out to compute it back.
    fn new(clip: &[SchObject]) -> Option<Result<Taken, String>> {
        let c = clip.first().filter(|c| c.kind == SchKind::Component)?;
        let named = |k: &str| c.props.get(k).map(str::trim).filter(|v| !v.is_empty());
        let name = named("LibReference").or_else(|| named("DesignItemId"));
        let name = name.unwrap_or("Component").to_string();
        let unclear = c.mirrored && c.orientation % 2 == 1;
        let (Some(straight), Some(other)) = (
            upright(clip, true),
            unclear
                .then(|| upright(clip, false))
                .map_or(Some(None), |o| o.map(Some)),
        ) else {
            return Some(Err(name));
        };
        Some(Ok(Taken {
            name,
            upright: !c.mirrored && c.orientation == 0,
            clip: straight,
            other,
        }))
    }
}

impl Collected {
    /// Sorts the parts, `(number in sheet order, part)`, into groups.
    fn new(mut parts: Vec<(usize, Taken)>, fonts: Vec<SchFont>) -> Collected {
        let mut c = Collected {
            parts: parts.len(),
            fonts,
            groups: Vec::new(),
            too_far: Vec::new(),
        };
        // the parts that say clearly how they stand come first, the others are compared with them
        parts.sort_by_key(|(k, p)| (p.other.is_some(), *k));
        for (k, p) in parts {
            c.add(k, p);
        }
        c.groups.sort_by_key(|g| g.first);
        c
    }

    fn add(&mut self, number: usize, mut part: Taken) {
        let find = |groups: &[Group], look: &[String]| {
            groups
                .iter()
                .position(|g| same_name(&g.name, &part.name) && g.look == look)
        };
        let look1 = look(&part.clip);
        let mut hit = find(&self.groups, &look1);
        if hit.is_none() {
            if let Some(other) = &part.other {
                hit = find(&self.groups, &look(other));
                if hit.is_some() {
                    part.clip = other.clone();
                }
            }
        }
        // every part's settings are looked at, not only those of the part the library gets
        let mut lost = BTreeSet::new();
        lib_objects(&part.clip, &mut lost);
        let Some(g) = hit.and_then(|i| self.groups.get_mut(i)) else {
            self.groups.push(Group {
                name: part.name.clone(),
                look: look1,
                part,
                first: number,
                values_differ: false,
                lost,
            });
            return;
        };
        g.lost.extend(lost);
        g.first = g.first.min(number);
        g.values_differ |= values(&g.part.clip) != values(&part.clip);
        if part.upright && !g.part.upright {
            g.part = part;
        }
    }
}

/// Copies every component of the sheets.
fn collect<'a>(sheets: impl Iterator<Item = &'a SheetEditor>) -> Collected {
    let mut fonts: Vec<SchFont> = Vec::new();
    let mut parts = Vec::new();
    let mut too_far = Vec::new();
    for ed in sheets {
        let own = &ed.sheet.fonts;
        if fonts.is_empty() {
            fonts.clone_from(own);
        }
        let comps: Vec<SchId> = ed.sheet.of_kind(SchKind::Component).map(|c| c.id).collect();
        for id in comps {
            let mut clip = ed.copy(&[id]);
            for o in &mut clip {
                map_font(o, own, &mut fonts);
            }
            match Taken::new(&clip) {
                Some(Ok(t)) => parts.push((parts.len() + too_far.len(), t)),
                Some(Err(name)) => too_far.push(name),
                None => {}
            }
        }
    }
    let mut c = Collected::new(parts, fonts);
    c.parts += too_far.len();
    c.too_far = too_far;
    c
}

/// The font of a text by its number in the library's table instead of its own sheet's.
fn map_font(o: &mut SchObject, own: &[SchFont], all: &mut Vec<SchFont>) {
    if o.props.get("FontID").is_none() {
        return;
    }
    let Some(font) = usize::from(o.font_id)
        .checked_sub(1)
        .and_then(|i| own.get(i))
    else {
        return;
    };
    let at = all.iter().position(|f| f == font).unwrap_or(all.len());
    let same = all.get(usize::from(o.font_id) - 1) == Some(font);
    let Ok(id) = u16::try_from(at + 1) else {
        return;
    };
    if at == all.len() {
        all.push(font.clone());
    }
    if !same {
        o.font_id = id;
        o.props.set("FontID", id.to_string());
    }
}

/// The settings of a pin on a sheet that a library's pin record holds.
const PIN_KEYS: [&str; 16] = [
    "RECORD",
    "OwnerIndex",
    "OwnerPartId",
    "OwnerPartDisplayMode",
    "SymBol_InnerEdge",
    "SymBol_OuterEdge",
    "Description",
    "FormalType",
    "Electrical",
    "PinConglomerate",
    "PinLength",
    "PinLength_Frac",
    "Location.X",
    "Location.X_Frac",
    "Location.Y",
    "Location.Y_Frac",
];

/// The properties of a sheet's pin for a library; `lost` gets the names of the settings that have no place there.
fn pin_props(p: &Props, lost: &mut BTreeSet<String>) -> Props {
    let mut out = Props::default();
    for k in PIN_KEYS {
        if let Some(v) = p.get(k) {
            out.set(k, v);
        }
    }
    for (k, unset) in [
        ("FormalType", "1"),
        ("PinConglomerate", "0"),
        ("PinLength", "0"),
    ] {
        if out.get(k).is_none() {
            out.set(k, unset);
        }
    }
    for k in ["Color", "Name", "Designator"] {
        out.set(k, p.get(k).unwrap_or(""));
    }
    for (k, v) in &p.0 {
        let known = out.get(k).is_some()
            || ["IndexInSheet", "UniqueID"]
                .iter()
                .any(|i| i.eq_ignore_ascii_case(k));
        if !known && !matches!(v.trim(), "" | "0" | "F" | "|&|") {
            lost.insert(k.clone());
        }
    }
    out
}

/// The records of a library component from its upright objects.
fn lib_objects(clip: &[SchObject], lost: &mut BTreeSet<String>) -> Vec<LibEdit> {
    let mut clip = clip.to_vec();
    crate::sch_clip::reset_designators(&mut clip);
    clip.into_iter()
        .map(|mut o| {
            tr_io_refeda::schdoc::sync_props(&mut o);
            let mut props = o.props.clone();
            match o.kind {
                SchKind::Pin => props = pin_props(&props, lost),
                SchKind::Component => {
                    // where it stood and where it came from
                    for k in [
                        "Location.X",
                        "Location.X_Frac",
                        "Location.Y",
                        "Location.Y_Frac",
                        "DisplayMode",
                        "DesignItemId",
                        "SourceLibraryName",
                        "TargetFileName",
                    ] {
                        props.remove(k);
                    }
                    props.set("CurrentPartId", "1");
                    props.set("LibraryPath", "*");
                }
                SchKind::Image if props.flag("EmbedImage") => {
                    lost.insert("embedded pictures".to_string());
                }
                _ => {}
            }
            props.remove("IndexInSheet");
            props.remove("UniqueID");
            if o.is_comment() && o.owner == Some(SchId(0)) {
                // as the Comment of a library part is stored (measured)
                props.set("IndexInSheet", "-1");
            }
            LibEdit {
                props,
                record: None,
                untouched: false,
            }
        })
        .collect()
}

/// A library made from the sheets, with what to tell the user about it.
struct Made {
    bytes: Vec<u8>,
    components: usize,
    parts: usize,
    notes: Vec<String>,
    /// Something of the sheets is missing in the library.
    incomplete: bool,
}

/// The library of the collected components.
fn build(c: &Collected) -> Result<Made, String> {
    let mut names: Vec<String> = Vec::new();
    let (mut other_look, mut renamed) = (Vec::new(), Vec::new());
    let mut lost = BTreeSet::new();
    let mut parts = Vec::new();
    // a name that can stay as it is keeps it, whatever is made of the others
    let plain: Vec<String> = c.groups.iter().map(|g| g.name.clone()).collect();
    for (i, g) in c.groups.iter().enumerate() {
        let second = c.groups.iter().take(i).any(|b| same_name(&b.name, &g.name));
        let stays = !second && storable_name(&g.name, &[]) == g.name;
        let name = if stays {
            g.name.clone()
        } else {
            let taken: Vec<String> = names.iter().chain(&plain).cloned().collect();
            storable_name(&g.name, &taken)
        };
        if second {
            other_look.push(name.clone());
        } else if !stays {
            renamed.push(format!("{} as {name}", g.name));
        }
        let descr = g
            .part
            .clip
            .first()
            .and_then(|o| o.props.get("ComponentDescription"));
        parts.push(NewPart {
            name: name.clone(),
            description: descr.unwrap_or("").to_string(),
            objects: lib_objects(&g.part.clip, &mut lost),
        });
        lost.extend(g.lost.iter().cloned());
        names.push(name);
    }
    let built = schlib_of_parts(&parts, &c.fonts).map_err(|e| e.to_string())?;
    let mut notes = Vec::new();
    let mut note = |what: &str, list: &[String]| {
        if !list.is_empty() {
            notes.push(format!("{what}: {}", short_list(list)));
        }
    };
    note("same name with another look, stored as", &other_look);
    note("names a library cannot hold, stored", &renamed);
    let differ: Vec<String> = (names.iter().zip(&c.groups))
        .filter(|(_, g)| g.values_differ)
        .map(|(n, _)| n.clone())
        .collect();
    note(
        "parameters or footprints differ on the sheets, one part's were taken",
        &differ,
    );
    let left_out: Vec<String> = built
        .left_out
        .iter()
        .filter_map(|(i, why)| names.get(*i).map(|n| format!("{n} ({why})")))
        .chain(
            c.too_far
                .iter()
                .map(|n| format!("{n} (placed too far out on the sheet)")),
        )
        .collect();
    note("left out", &left_out);
    let lost: Vec<String> = lost.into_iter().collect();
    note("not carried over", &lost);
    Ok(Made {
        bytes: built.bytes,
        components: parts.len() - built.left_out.len(),
        parts: c.parts,
        notes,
        incomplete: !(left_out.is_empty() && lost.is_empty()),
    })
}

/// The first names of a list and how many more there are.
fn short_list(list: &[String]) -> String {
    const SHOWN: usize = 10;
    let head = list
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    match list.len().saturating_sub(SHOWN) {
        0 => head,
        n => format!("{head} and {n} more"),
    }
}

/// "1 part", "2 parts".
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Why the command is not possible now.
fn refusal(app: &crate::TracetiumApp) -> Option<&'static str> {
    match &app.project {
        None => Some("Open a project with a schematic document first"),
        Some(p) if p.is_kicad() => {
            Some("This project keeps its symbols in libraries of another format")
        }
        Some(_) if app.schematic_docs().is_empty() => {
            Some("Open a project with a schematic document first")
        }
        Some(_) => None,
    }
}

/// The file the typed path means; the extension may be left out.
fn library_file(dir: &Path, typed: &str) -> Result<std::path::PathBuf, String> {
    let path = crate::adddoc::existing_input(dir, typed).ok_or("Type the name of the library")?;
    match path.extension().map(|e| e.to_ascii_lowercase()) {
        Some(e) if e == "schlib" => Ok(path),
        _ => {
            let mut name = path.file_name().unwrap_or_default().to_os_string();
            if name.is_empty() {
                return Err("Type the name of the library".to_string());
            }
            name.push(".SchLib");
            Ok(path.with_file_name(name))
        }
    }
}

impl crate::TracetiumApp {
    /// Design › Make Schematic Library…: the menu entry.
    pub(crate) fn make_schlib_menu_item(&mut self, ui: &mut egui::Ui) {
        let why = refusal(self);
        let r = ui
            .add_enabled(why.is_none(), egui::Button::new(MENU))
            .on_hover_text(
                "Writes a new schematic library with every different component of the project's sheets once",
            )
            .on_disabled_hover_text(why.unwrap_or_default());
        if r.clicked() {
            self.open_make_schlib();
            ui.close();
        }
    }

    /// Opens the window; the library is proposed beside the project file under its name.
    pub fn open_make_schlib(&mut self) {
        if let Some(why) = refusal(self) {
            self.messages.push(format!("{TITLE}: {why}"));
            return;
        }
        let stem = self.project.as_ref().and_then(|p| p.file.file_stem());
        let stem = stem.unwrap_or_default().to_string_lossy();
        self.make_schlib = Some(MakeSchLib {
            path: format!("{stem}.SchLib"),
            error: None,
        });
    }

    /// The window, while it is open.
    pub(crate) fn make_schlib_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.make_schlib.take() else {
            return;
        };
        let Some(dir) = self.project.as_ref().map(|p| p.dir.clone()) else {
            return;
        };
        let sheets = count(self.schematic_docs().len(), "sheet");
        let (mut open, mut cancel, mut make) = (true, false, None);
        let dlg = crate::dialog_window(ui.ctx(), TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label(format!(
                    "Every different component of {sheets} goes into the library once. The sheets do not change."
                ));
                let mut enter = false;
                ui.horizontal(|ui| {
                    ui.label("Library");
                    let field = egui::TextEdit::singleline(&mut w.path).desired_width(420.0);
                    let r = ui.add(field).on_hover_text(
                        "The new library file; a relative path starts in the project folder",
                    );
                    enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if r.changed() {
                        w.error = None;
                    }
                });
                let file = library_file(&dir, &w.path);
                let exists = file.as_ref().is_ok_and(|f| f.exists());
                if exists {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "This library already exists. Replace it with the components of the sheets?",
                    );
                }
                if let Some(e) = &w.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                ui.horizontal(|ui| {
                    let label = if exists { "Replace" } else { "Make Library" };
                    let b = ui
                        .add_enabled(file.is_ok(), egui::Button::new(label))
                        .on_disabled_hover_text("Type the name of the library");
                    // Enter makes a new library, an existing one is replaced only by the button that says so
                    if b.clicked() || (enter && file.is_ok() && !exists) {
                        make = Some(exists);
                    }
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || cancel {
            return;
        }
        if let Some(replace) = make {
            match self.make_schlib(&w.path, replace) {
                Ok(_) => return,
                Err(e) => w.error = Some(e),
            }
        }
        self.make_schlib = Some(w);
    }

    /// Makes the library `path` from the sheets of the project, adds it to the project and opens it. An existing file
    /// is only written over with `replace`. The result goes to Messages as one line and is returned.
    pub fn make_schlib(&mut self, path: &str, replace: bool) -> Result<String, String> {
        if let Some(why) = refusal(self) {
            return Err(why.to_string());
        }
        let docs = self.schematic_docs();
        let p = self.project.as_mut().ok_or("no project is open")?;
        let file = library_file(&p.dir, path)?;
        let listed = p.listed_library(&file);
        if let Some(doc) = &listed {
            let part = format!("{doc}|");
            if p.is_new(doc) || p.sheets.keys().any(|d| d.starts_with(&part)) {
                return Err(format!(
                    "{doc} is open for editing – save and close it first"
                ));
            }
        }
        let mut unread = Vec::new();
        for d in &docs {
            if let Err(e) = p.load(d) {
                unread.push(format!("{d} ({e})"));
            }
        }
        let eds = docs.iter().filter_map(|d| p.sheets.get(d)?.as_ref().ok());
        let found = collect(eds);
        if found.groups.is_empty() {
            return Err("The sheets of the project hold no component".to_string());
        }
        let mut made = build(&found).map_err(|e| format!("Not written – {e}"))?;
        if replace && file.exists() {
            tr_io_refeda::schlib_build::replace_library(&file, &made.bytes)
                .map_err(|e| format!("Not written – {}: {e}", file.display()))?;
        } else {
            crate::adddoc::create_new_file(&file, &made.bytes)?;
        }
        if !unread.is_empty() {
            made.incomplete = true;
            made.notes.push(format!(
                "sheets that cannot be read: {}",
                short_list(&unread)
            ));
        }
        let doc = match listed.map_or_else(|| p.add_existing(&file), Ok) {
            Ok(d) => {
                p.libs.remove(&d);
                p.lib_pick.remove(&d);
                Some(d)
            }
            Err(e) => {
                made.incomplete = true;
                made.notes.push(format!("not added to the project – {e}"));
                None
            }
        };
        let mut msg = format!(
            "{TITLE}: {} from {} on {} in {}",
            count(made.components, "component"),
            count(made.parts, "part"),
            count(docs.len() - unread.len(), "sheet"),
            file.display()
        );
        for n in &made.notes {
            msg += "; ";
            msg += n;
        }
        if made.incomplete {
            msg.insert_str(0, "[Warning] ");
        }
        self.messages.push(msg.clone());
        if Path::new(self.library_path.trim()) == file {
            self.load_library();
        }
        if let Some(d) = doc {
            self.open_document(&d);
        }
        Ok(msg)
    }
}

impl crate::project::OpenProject {
    /// The project document that is the library `file`.
    fn listed_library(&self, file: &Path) -> Option<String> {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let want = canon(file);
        let mut docs = self.project.documents.iter();
        docs.find(|d| canon(&self.resolve(&d.path)) == want)
            .map(|d| d.path.clone())
    }
}

#[cfg(test)]
#[path = "make_schlib_tests.rs"]
mod tests;
