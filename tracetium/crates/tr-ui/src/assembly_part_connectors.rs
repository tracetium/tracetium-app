//! Connectors of a mechanical part in the assembly tab: the lead of a battery, the tags of a motor, the plug of a
//! camera – where a cable ends that goes to no board.
//!
//! * Properties of the part › Add Connector, then a click on the part in the 3D view: the cable ends there and leaves
//!   straight away from the surface. The STEP file is only read; the place belongs to the part and moves with it.
//! * Name, pins, place and direction are typed in Properties too. Every change is one undo step.
//! * A connector of a part is listed among the connectors of the boards: Connect with Harness and the column Plugged
//!   into take it as they take one of a board. It has no nets, and nothing is joined to it directly.

use egui::{Ui, WidgetInfo, WidgetType};
use tr_model::assembly::{Transform, ROTATION_ONE};
use tr_model::assembly_part_connector::PartConnector;
use tr_model::our_id::OurId;
use tr_model::units::{to_mm, Coord, UNITS_PER_MM};

use crate::assembly_canvas::ViewMode;
use crate::assembly_doc::AssemblyDoc;
use crate::assembly_props::{field, length_text};
use crate::view3d::Camera;

/// A clicked place is stored to a hundredth of a millimetre.
const STEP: f64 = 100.0;
/// A surface this near to an axis of the file (cosine) counts as at right angles to it.
const STRAIGHT: f64 = 0.9999;
/// How far the mark of a connector shows the direction of its cable, points.
const MARK: f32 = 22.0;

/// The next click in the 3D view says where a connector of `part` is: a new one, or `connector`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    pub part: OurId,
    pub connector: Option<OurId>,
}

/// A place on the surface of a part in the assembly, mm, and the direction away from the surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub at: [f64; 3],
    pub out: [f64; 3],
}

/// A field of a connector in Properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Pins,
    /// X, Y or Z in the coordinates of the STEP file.
    At(usize),
}

impl Field {
    const ALL: [Field; 5] = [
        Field::Name,
        Field::Pins,
        Field::At(0),
        Field::At(1),
        Field::At(2),
    ];

    fn label(self) -> &'static str {
        match self {
            Field::Name => "name",
            Field::Pins => "pins",
            Field::At(0) => "X",
            Field::At(1) => "Y",
            Field::At(_) => "Z",
        }
    }

    fn text(self, c: &PartConnector) -> String {
        match self {
            Field::Name => c.designator.clone(),
            Field::Pins => c.pins().join(", "),
            Field::At(k) => length_text(c.at[k.min(2)]),
        }
    }
}

/// A change of a connector that was not taken. A typed text stays red in its field with the reason under it until
/// the assembly changes, as in the fields of the placement and of the part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    /// The connector, field and text typed; `None` for a click (direction, Remove).
    typed: Option<(OurId, Field, String)>,
    why: String,
    revision: u64,
}

/// The six directions along the axes of the STEP file.
const WAYS: [(&str, [i64; 3]); 6] = [
    ("+X", [1, 0, 0]),
    ("−X", [-1, 0, 0]),
    ("+Y", [0, 1, 0]),
    ("−Y", [0, -1, 0]),
    ("+Z", [0, 0, 1]),
    ("−Z", [0, 0, -1]),
];

fn way_text(out: [i64; 3]) -> &'static str {
    let is = |w: &&(&str, [i64; 3])| w.1.map(|v| v * ROTATION_ONE) == out;
    WAYS.iter().find(is).map_or("slanting", |w| w.0)
}

/// The place and direction of `spot` in the coordinates of the file of a part placed by `t`.
fn in_file(t: &Transform, spot: Spot) -> ([Coord; 3], [f64; 3]) {
    let unit = |v: i64| v as f64 / ROTATION_ONE as f64;
    let back =
        |v: [f64; 3]| [0, 1, 2].map(|k| (0..3).map(|i| unit(t.rotation[i][k]) * v[i]).sum::<f64>());
    let at = back([0, 1, 2].map(|k| spot.at[k] - to_mm(t.origin[k])));
    let mut out = back(spot.out);
    if let Some(k) = (0..3).find(|k| out[*k].abs() > STRAIGHT) {
        out = [0, 1, 2].map(|i| if i == k { out[k].signum() } else { 0.0 });
    }
    let snap = |mm: f64| ((mm * STEP).round() / STEP * UNITS_PER_MM as f64).round() as Coord;
    (at.map(snap), out)
}

impl AssemblyDoc {
    /// The connectors of the mechanical parts, by part and name.
    pub fn part_connector_rows(&self) -> Vec<OurId> {
        let parts = self.part_rows().into_iter();
        parts
            .filter_map(|p| self.assembly().part(p))
            .flat_map(|p| {
                let mut v: Vec<_> = p.connectors.iter().collect();
                v.sort_by(|a, b| tr_out::assembly::natural_cmp(&a.designator, &b.designator));
                v.into_iter().map(PartConnector::id)
            })
            .collect()
    }

    /// Everything an end of a harness can be plugged into: the connectors of the boards, then of the parts.
    pub fn plug_rows(&self) -> Vec<OurId> {
        let mut rows = self.connector_rows();
        rows.extend(self.part_connector_rows());
        rows
    }

    /// The next click on `part` in the 3D view, which is shown, says where the connector is. Escape, another selection
    /// and another view end it.
    pub fn pick_connector_place(&mut self, part: OurId, connector: Option<OurId>) {
        if !(self.view_mode == ViewMode::Both && self.view3d.last) {
            self.set_view_mode(ViewMode::View3d);
        }
        self.parts.pick = Some(Pick { part, connector });
    }

    /// What the next click in the 3D view is for.
    pub fn connector_pick(&self) -> Option<Pick> {
        let there = |p: &Pick| {
            let part = self.assembly().part(p.part);
            part.is_some_and(|part| p.connector.is_none_or(|c| part.connector(c).is_some()))
        };
        self.parts.pick.filter(there)
    }

    pub(crate) fn stop_connector_pick(&mut self) {
        self.parts.pick = None;
    }

    /// The click asked for by [`Self::pick_connector_place`]; `None` = beside the part.
    pub fn connector_picked(&mut self, spot: Option<Spot>) -> Result<(), String> {
        let Some(pick) = self.connector_pick() else {
            return Ok(());
        };
        let part = self.assembly().part(pick.part);
        let part = part.ok_or("the part is gone")?;
        let spot = spot.ok_or_else(|| {
            format!(
                "That is beside {} – click on the part itself, or press Escape",
                part.designator
            )
        })?;
        let (at, out) = in_file(&part.transform, spot);
        match pick.connector {
            None => self.ed.add_part_connector(pick.part, at, out).map(|_| ()),
            Some(id) => self.ed.edit_part_connector(id, "Move Connector", |c| {
                c.at = at;
                c.point_along(out);
            }),
        }
        .map_err(|e| e.message)?;
        self.parts.pick = None;
        self.refresh(false);
        self.select_part(pick.part);
        Ok(())
    }

    /// The text typed into `field` of connector `id` of a part: one undo step, or the reason it is not taken (the
    /// text then stays in the field with the reason, see [`Self::connector_refusal`]).
    pub fn set_connector_text(
        &mut self,
        id: OurId,
        field: Field,
        text: &str,
    ) -> Result<(), String> {
        let done = self.take_connector_text(id, field, text);
        self.parts.connector_refused = done.as_ref().err().map(|why| Refused {
            typed: Some((id, field, text.to_string())),
            why: why.clone(),
            revision: self.ed.revision(),
        });
        done
    }

    /// The refused text of `field` of connector `id` that its field still shows, and why it was refused.
    pub fn connector_refusal(&self, id: OurId, field: Field) -> Option<(&str, &str)> {
        let r = self.connector_refused()?;
        match &r.typed {
            Some((c, f, text)) if *c == id && *f == field => Some((text.as_str(), r.why.as_str())),
            _ => None,
        }
    }

    /// The refusal of the last change of a connector, while the assembly has not changed since.
    fn connector_refused(&self) -> Option<&Refused> {
        let r = self.parts.connector_refused.as_ref();
        r.filter(|r| r.revision == self.ed.revision())
    }

    fn take_connector_text(&mut self, id: OurId, field: Field, text: &str) -> Result<(), String> {
        let text = text.trim();
        let done = match field {
            Field::Name => self
                .ed
                .edit_part_connector(id, "Rename Connector", |c| c.designator = text.to_string()),
            Field::Pins => {
                let pins: Vec<String> = text
                    .split([',', ' ', ';'])
                    .filter(|p| !p.is_empty())
                    .map(str::to_string)
                    .collect();
                self.ed
                    .edit_part_connector(id, "Change Pins of", |c| c.set_pins(pins))
            }
            Field::At(k) => {
                let v = crate::parse_length(text, UNITS_PER_MM)
                    .ok_or("Not a length – type a number in mm, e.g. 20")?;
                self.ed
                    .edit_part_connector(id, "Move Connector", |c| c.at[k.min(2)] = v)
            }
        };
        done.map_err(|e| e.message)?;
        self.refresh(false);
        Ok(())
    }
}

fn field_id(doc: &AssemblyDoc, connector: OurId, f: Field) -> egui::Id {
    let id = connector.to_string();
    egui::Id::new(("assembly_part_connector", &doc.path, id, f.label()))
}

/// Before a save: the texts typed into the fields of the connectors of `part` and not entered yet are taken.
pub(crate) fn take_typed(
    ctx: &egui::Context,
    doc: &mut AssemblyDoc,
    part: OurId,
) -> Result<(), String> {
    let list = doc.assembly().part(part).map(|p| p.connectors.clone());
    for c in list.unwrap_or_default() {
        for f in Field::ALL {
            let fid = field_id(doc, c.id(), f);
            let typed = ctx.data_mut(|d| d.remove_temp::<String>(fid));
            if let Some(t) = typed.filter(|t| *t != f.text(&c)) {
                doc.set_connector_text(c.id(), f, &t)?;
            }
        }
    }
    Ok(())
}

/// Keeps why a click on a connector was refused; Properties shows it until the next change of the assembly.
fn said(doc: &mut AssemblyDoc, done: &Result<(), String>) {
    let revision = doc.ed.revision();
    doc.parts.connector_refused = done.as_ref().err().map(|why| Refused {
        typed: None,
        why: why.clone(),
        revision,
    });
}

/// Properties of a mechanical part: its connectors.
pub(crate) fn section(ui: &mut Ui, doc: &mut AssemblyDoc, part: OurId) {
    let Some(p) = doc.assembly().part(part).cloned() else {
        return;
    };
    crate::inspector_section(ui, "CONNECTORS");
    if p.connectors.is_empty() {
        ui.weak("Where a cable ends at this part. Add one, then use Connect with Harness.");
    }
    let mut done = None;
    let picking = doc.connector_pick();
    for c in &p.connectors {
        let id = c.id();
        let named = |what: &str| format!("Connector {} {what}", c.designator);
        ui.horizontal(|ui| {
            for (f, width) in [(Field::Name, 70.0), (Field::Pins, 110.0)] {
                ui.label(if f == Field::Name { "Name" } else { "Pins" });
                let (fid, name) = (field_id(doc, id, f), named(f.label()));
                let (value, bad) = shown(doc, c, f);
                if let Some(t) = field(ui, fid, width, &value, &name, bad) {
                    let _ = doc.set_connector_text(id, f, &t);
                }
            }
        });
        ui.horizontal(|ui| {
            for k in 0..3 {
                let f = Field::At(k);
                ui.label(f.label())
                    .on_hover_text("Where the cable ends, in the coordinates of the STEP file");
                let (fid, name) = (field_id(doc, id, f), named(f.label()));
                let (value, bad) = shown(doc, c, f);
                if let Some(t) = field(ui, fid, 58.0, &value, &name, bad) {
                    let _ = doc.set_connector_text(id, f, &t);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Cable leaves to");
            let shown = way_text(c.out());
            let combo = egui::ComboBox::from_id_salt(("assembly_part_connector_way", id))
                .selected_text(shown)
                .width(70.0)
                .show_ui(ui, |ui| {
                    for (name, way) in WAYS {
                        if ui.selectable_label(name == shown, name).clicked() {
                            let way = way.map(|v| v as f64);
                            let turned = doc.ed.edit_part_connector(id, "Turn Connector", |c| {
                                c.point_along(way);
                            });
                            done = Some(turned.map_err(|e| e.message));
                        }
                    }
                });
            combo.response.widget_info(|| {
                let mut info = WidgetInfo::labeled(WidgetType::ComboBox, true, named("direction"));
                info.current_text_value = Some(shown.to_string());
                info
            });
        });
        ui.horizontal(|ui| {
            let place = ui
                .button("Place in 3D View")
                .on_hover_text("Then click the place on the part where the cable goes");
            place.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, named("place")));
            if place.clicked() {
                doc.pick_connector_place(part, Some(id));
            }
            let remove = ui
                .button("Remove")
                .on_hover_text("Take the connector off the part; a cable in it is pulled out");
            remove.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, named("remove")));
            if remove.clicked() {
                let gone = doc.ed.remove_part_connector(id).map_err(|e| e.message);
                doc.refresh(false);
                done = Some(gone);
            }
        });
        ui.add_space(4.0);
    }
    ui.horizontal(|ui| {
        let add = ui
            .button("Add Connector")
            .on_hover_text("Then click the place on the part in the 3D view where a cable ends");
        if add.clicked() {
            doc.pick_connector_place(part, None);
        }
        if picking.is_some_and(|x| x.part == part) && ui.button("Stop").clicked() {
            doc.stop_connector_pick();
        }
    });
    if picking.is_some_and(|x| x.part == part) {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("Click the place on {} in the 3D view", p.designator),
        );
    }
    if let Some(done) = done {
        said(doc, &done);
    }
    if let Some(r) = doc.connector_refused() {
        ui.colored_label(ui.visuals().error_fg_color, &r.why);
    }
}

/// The text field `f` of connector `c` shows, and whether it is a refused text (drawn red).
fn shown(doc: &AssemblyDoc, c: &PartConnector, f: Field) -> (String, bool) {
    match doc.connector_refusal(c.id(), f) {
        Some((text, _)) => (text.to_string(), true),
        None => (f.text(c), false),
    }
}

/// The connectors of the selected part over the 3D view: a dot, the direction of the cable, the name.
pub(crate) fn draw(painter: &egui::Painter, doc: &AssemblyDoc, cam: &Camera, rect: egui::Rect) {
    let of = doc.connector_pick().map(|p| p.part).or(doc.selected_part());
    let Some(part) = of.and_then(|id| doc.assembly().part(id)) else {
        return;
    };
    let accent = tr_render::palette::ACCENT;
    let spot = |p: [f64; 3]| {
        let p = part.transform.apply_mm(p).map(|v| v as f32);
        cam.project(p, rect).0
    };
    for c in &part.connectors {
        let at = c.at.map(to_mm);
        let far = f64::from(MARK / cam.scale.max(1e-3));
        let out = c.out().map(|v| v as f64 / ROTATION_ONE as f64);
        let (from, to) = (spot(at), spot([0, 1, 2].map(|k| at[k] + out[k] * far)));
        painter.arrow(from, to - from, egui::Stroke::new(2.0, accent));
        painter.circle(
            from,
            4.0,
            tr_render::palette::VIEW3D_BG,
            egui::Stroke::new(2.0, accent),
        );
        painter.text(
            from + egui::vec2(8.0, 8.0),
            egui::Align2::LEFT_TOP,
            &c.designator,
            egui::FontId::proportional(12.0),
            accent,
        );
    }
}
