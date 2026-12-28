//! The way of a cable by hand: points a cable of the assembly goes through, set in the 3D view and in Properties.
//!
//! * 3D view, with the harness selected: a double-click on its cable puts a point there, a drag moves a point in the
//!   plane of the screen, right-click › Remove Route Point takes it out. Each is one undo step.
//! * Properties lists the points with X, Y and Z in the assembly.
//! * Between two points the program still finds the way around boards, parts and other cables
//!   ([`crate::assembly_cables`]). A cable without points is laid by the program alone.

use tr_model::assembly_harness::Via;
use tr_model::assembly_tubes::RunId;
use tr_model::our_id::OurId;
use tr_model::units::{to_mm, Coord, UNITS_PER_MM};

use crate::assembly_cables::Tube;
use crate::assembly_doc::AssemblyDoc;
use crate::assembly_props::{field, length_text};
use crate::view3d::Camera;

/// A point is drawn this large and hit this many points around it.
const HANDLE: f32 = 5.0;
const REACH: f32 = 9.0;

/// A point that is being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    pub run: RunId,
    pub point: usize,
    /// Where it was taken and where it is now, mm.
    pub from: [f64; 3],
    pub at: [f64; 3],
}

fn coords(p: [f64; 3]) -> [Coord; 3] {
    // whole micrometres
    p.map(|v| ((v * 1000.0).round() as Coord).saturating_mul(UNITS_PER_MM / 1000))
}

/// The place on the line `tube` nearest to `p`: how far along it is and where.
fn on_line(tube: &[[f64; 3]], p: [f64; 3]) -> (f64, [f64; 3]) {
    let mut best = (f64::INFINITY, 0.0, p);
    let mut gone = 0.0;
    for w in tube.windows(2) {
        let d = [0, 1, 2].map(|k| w[1][k] - w[0][k]);
        let len2: f64 = d.iter().map(|v| v * v).sum();
        let t = if len2 > 0.0 {
            let along: f64 = (0..3).map(|k| (p[k] - w[0][k]) * d[k]).sum();
            (along / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let q = [0, 1, 2].map(|k| w[0][k] + d[k] * t);
        let off: f64 = (0..3).map(|k| (p[k] - q[k]).powi(2)).sum();
        if off < best.0 {
            best = (off, gone + t * len2.sqrt(), q);
        }
        gone += len2.sqrt();
    }
    (best.1, best.2)
}

/// The place `far` mm along the line `tube`.
fn along(tube: &[[f64; 3]], mut far: f64) -> Option<[f64; 3]> {
    for w in tube.windows(2) {
        let d = [0, 1, 2].map(|k| w[1][k] - w[0][k]);
        let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        if far <= len && len > 0.0 {
            return Some([0, 1, 2].map(|k| w[0][k] + d[k] * far / len));
        }
        far -= len;
    }
    None
}

/// A point is this far from the connectors, mm: before that the cable goes straight out of them.
const CLEAR_OF_ENDS: f64 = 5.0;

impl AssemblyDoc {
    /// The points cable `run` goes through, from its first connector to the second.
    pub fn route_points(&self, run: RunId) -> Via {
        let [a, b] = run.connectors;
        self.assembly()
            .harness(run.harness)
            .and_then(|h| h.route(a, b))
            .unwrap_or_default()
    }

    /// Gives cable `run` other points, one undo step. Without points the program lays it.
    pub fn set_route_points(&mut self, what: &str, run: RunId, via: Via) -> Result<(), String> {
        let name = self
            .assembly()
            .harness(run.harness)
            .map_or(String::new(), |h| h.designator.clone());
        let via = (!via.is_empty()).then_some(via);
        self.ed
            .set_routes(
                &format!("{what} of {name}"),
                vec![(run.harness, run.connectors, via)],
            )
            .map_err(|e| e.message)
    }

    /// Puts a point into the line of `tube` near `p` (mm); it comes between the points it lies between.
    pub fn add_route_point(&mut self, tube: &Tube, p: [f64; 3]) -> Result<(), String> {
        let (mut here, mut at) = on_line(&tube.points, p);
        let long: f64 = on_line(
            &tube.points,
            *tube.points.last().ok_or("the cable is not laid")?,
        )
        .0;
        let clear = here.clamp(
            CLEAR_OF_ENDS.min(long / 2.0),
            (long - CLEAR_OF_ENDS).max(long / 2.0),
        );
        if clear != here {
            (here, at) = (clear, along(&tube.points, clear).unwrap_or(at));
        }
        let mut via = self.route_points(tube.id);
        let before = via
            .iter()
            .take_while(|v| on_line(&tube.points, v.map(to_mm)).0 < here)
            .count();
        via.insert(before, coords(at));
        self.set_route_points("Add Route Point", tube.id, via)
    }

    pub fn move_route_point(
        &mut self,
        run: RunId,
        point: usize,
        to: [f64; 3],
    ) -> Result<(), String> {
        let mut via = self.route_points(run);
        match via.get_mut(point) {
            Some(p) => *p = coords(to),
            None => return Ok(()),
        }
        self.set_route_points("Move Route Point", run, via)
    }

    pub fn remove_route_point(&mut self, run: RunId, point: usize) -> Result<(), String> {
        let mut via = self.route_points(run);
        if point < via.len() {
            via.remove(point);
        }
        self.set_route_points("Remove Route Point", run, via)
    }
}

/// The point of the selected harness under `pos`.
pub fn grip_at(
    tubes: &[Tube],
    selected: Option<OurId>,
    cam: &Camera,
    rect: egui::Rect,
    pos: egui::Pos2,
) -> Option<Grip> {
    let mut best: Option<(f32, Grip)> = None;
    for t in tubes.iter().filter(|t| Some(t.id.harness) == selected) {
        for (point, at) in t.via.iter().enumerate() {
            let d = cam.project(at.map(|v| v as f32), rect).0.distance(pos);
            if d <= REACH && best.is_none_or(|(b, _)| d < b) {
                let grip = Grip {
                    run: t.id,
                    point,
                    from: *at,
                    at: *at,
                };
                best = Some((d, grip));
            }
        }
    }
    best.map(|(_, g)| g)
}

/// The step in the assembly (mm) of a move on the screen, in the plane of the screen.
pub fn screen_move(cam: &Camera, d: egui::Vec2) -> [f64; 3] {
    let ((sy, cy), (sp, cp)) = (cam.yaw.sin_cos(), cam.pitch.sin_cos());
    let right = [cy, sy, 0.0];
    let up = [-cp * sy, cp * cy, sp];
    [0, 1, 2].map(|k| f64::from((right[k] * d.x - up[k] * d.y) / cam.scale))
}

/// The place of the line of `tube` that is drawn nearest to `pos`.
pub fn under(tube: &Tube, cam: &Camera, rect: egui::Rect, pos: egui::Pos2) -> [f64; 3] {
    let mut best = (f32::INFINITY, tube.points[0]);
    for w in tube.points.windows(2) {
        let [a, b] = [w[0], w[1]].map(|p| cam.project(p.map(|v| v as f32), rect).0);
        let d = b - a;
        let t = if d.length_sq() > 0.0 {
            ((pos - a).dot(d) / d.length_sq()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let off = (a + d * t).distance(pos);
        if off < best.0 {
            let t = f64::from(t);
            best = (off, [0, 1, 2].map(|k| w[0][k] + (w[1][k] - w[0][k]) * t));
        }
    }
    best.1
}

/// The points of the selected harness over the view, the dragged one where it is now.
pub fn draw(
    painter: &egui::Painter,
    tubes: &[Tube],
    selected: Option<OurId>,
    grip: Option<Grip>,
    cam: &Camera,
    rect: egui::Rect,
) {
    let accent = tr_render::palette::ACCENT;
    let spot = |p: [f64; 3]| cam.project(p.map(|v| v as f32), rect).0;
    for t in tubes.iter().filter(|t| Some(t.id.harness) == selected) {
        let moved = grip.filter(|g| g.run == t.id);
        for (i, p) in t.via.iter().enumerate() {
            let here = moved.filter(|g| g.point == i).map_or(*p, |g| g.at);
            painter.circle(
                spot(here),
                HANDLE,
                tr_render::palette::VIEW3D_BG,
                egui::Stroke::new(2.0, accent),
            );
        }
        let Some(g) = moved else { continue };
        // where the cable will go through, until it is laid again
        let first = t.points[0];
        let last = t.points[t.points.len() - 1];
        let before = g.point.checked_sub(1).map_or(first, |i| t.via[i]);
        let after = t.via.get(g.point + 1).copied().unwrap_or(last);
        for p in [before, after] {
            painter.line_segment([spot(p), spot(g.at)], egui::Stroke::new(1.0, accent));
        }
    }
}

/// Properties of the selected harness: the points of its cables.
pub(crate) fn section(ui: &mut egui::Ui, doc: &mut AssemblyDoc, harness: OurId) {
    let Some(name) = doc
        .assembly()
        .harness(harness)
        .map(|h| h.designator.clone())
    else {
        return;
    };
    ui.strong(format!("Harness {name}"));
    crate::inspector_section(ui, "ROUTE");
    let tubes: Vec<Tube> = doc.view3d.tubes().to_vec();
    let tubes: Vec<&Tube> = tubes.iter().filter(|t| t.id.harness == harness).collect();
    if tubes.is_empty() {
        ui.weak(
            "The way of the cable is known once the 3D view has drawn it: both ends plugged in, both boards read.",
        );
        return;
    }
    let mut done = Ok(());
    for t in tubes {
        if t.name != name {
            ui.label(&t.name);
        }
        let points = doc.route_points(t.id);
        if points.is_empty() {
            ui.label("Laid by the program");
        }
        egui::Grid::new(("assembly_route", t.id.connectors))
            .num_columns(4)
            .show(ui, |ui| {
                for (i, p) in points.iter().enumerate() {
                    for (k, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
                        let label = format!("{} point {} {axis}", t.name, i + 1);
                        let id = egui::Id::new(("assembly_route_field", t.id.harness, &label));
                        let shown = length_text(p[k]);
                        if let Some(text) = field(ui, id, 76.0, &shown, &label, false) {
                            done = match crate::parse_length(&text, UNITS_PER_MM) {
                                Some(v) => {
                                    let mut to = *p;
                                    to[k] = v;
                                    doc.move_route_point(t.id, i, to.map(to_mm))
                                }
                                None => {
                                    Err("Not a length – type a number in mm, e.g. 20".to_string())
                                }
                            };
                        }
                    }
                    let r = ui
                        .small_button("Remove")
                        .on_hover_text("Take this point out");
                    let name = format!("Remove {} point {}", t.name, i + 1);
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                    });
                    if r.clicked() {
                        done = doc.remove_route_point(t.id, i);
                    }
                    ui.end_row();
                }
            });
        ui.horizontal(|ui| {
            let add = ui
                .button("Add Point")
                .on_hover_text("Put a point into the longest straight piece of the cable");
            if add.clicked() {
                let long =
                    |w: &[[f64; 3]]| (0..3).map(|k| (w[1][k] - w[0][k]).powi(2)).sum::<f64>();
                let piece = t
                    .points
                    .windows(2)
                    .max_by(|a, b| long(a).total_cmp(&long(b)));
                if let Some(w) = piece {
                    let mid = [0, 1, 2].map(|k| (w[0][k] + w[1][k]) / 2.0);
                    done = doc.add_route_point(t, mid);
                }
            }
            let auto = ui
                .add_enabled(!points.is_empty(), egui::Button::new("Remove All Points"))
                .on_hover_text("Let the program lay the whole cable")
                .on_disabled_hover_text("The program lays the whole cable");
            if auto.clicked() {
                done = doc.set_route_points("Remove Route Points", t.id, Via::new());
            }
        });
        if !t.free {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "No free way: a point is inside something or there is no room.",
            );
        }
        let long: f64 = t
            .points
            .windows(2)
            .map(|w| {
                (0..3)
                    .map(|k| (w[1][k] - w[0][k]).powi(2))
                    .sum::<f64>()
                    .sqrt()
            })
            .sum();
        ui.weak(format!("{long:.0} mm from connector to connector"));
    }
    if let Err(why) = done {
        doc.route_refused = Some((doc.ed.revision(), why));
    }
    if let Some((_, why)) = doc
        .route_refused
        .as_ref()
        .filter(|r| r.0 == doc.ed.revision())
    {
        ui.colored_label(ui.visuals().error_fg_color, why);
    }
    ui.add_space(4.0);
    ui.weak(
        "In the 3D view: a double-click on the cable puts a point there, a drag moves it. Between the points the \
         cable goes around boards, parts and other cables.",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_along_a_line() {
        let line = [[0.0; 3], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0]];
        assert_eq!(on_line(&line, [4.0, 1.0, 0.0]), (4.0, [4.0, 0.0, 0.0]));
        assert_eq!(on_line(&line, [12.0, 7.0, 1.0]), (17.0, [10.0, 7.0, 0.0]));
        assert_eq!(along(&line, 4.0), Some([4.0, 0.0, 0.0]));
        assert_eq!(along(&line, 17.0), Some([10.0, 7.0, 0.0]));
        assert_eq!(along(&line, 20.1), None);
        assert_eq!(coords([1e12, 0.0, -1e300]), [Coord::MAX, 0, Coord::MIN]);
    }

    /// A step on the screen moves the drawn place by just that step, however the view is turned.
    #[test]
    fn a_drag_follows_the_pointer() {
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        for (yaw, pitch) in [(0.0, 0.0), (0.7, 0.9), (-2.0, 2.5)] {
            let cam = Camera {
                yaw,
                pitch,
                target: [1.0, 2.0, 3.0],
                scale: 4.0,
            };
            let d = egui::vec2(30.0, -17.0);
            let m = screen_move(&cam, d);
            let to = cam.project(m.map(|v| v as f32), rect).0 - cam.project([0.0; 3], rect).0;
            assert!((to - d).length() < 1e-2, "{to:?}");
        }
    }
}
