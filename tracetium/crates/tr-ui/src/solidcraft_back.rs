//! What was changed in SolidCraft and can be taken over here (QUEUE Q-237): a board or part of the assembly that was
//! moved there, a board that was cut there. The Live Link window offers each change; nothing is written before the
//! user accepts it, and then it is one undo step of the open document that the user saves or not.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use tr_mcad::solidcraft_link::{same_outline, Row, Status};
use tr_model::assembly::{Transform, ROTATION_ONE};
use tr_model::our_id::OurId;
use tr_model::{Board, Contour, ObjectId};

use crate::{outline_edit, pour_edit, recent, TracetiumApp};

pub const ACCEPT: &str = "Accept";
pub const KEEP: &str = "Keep Mine";
pub const NOT_NOW: &str = "Not Now";
pub const SHOW: &str = "Show Board";
pub const HEADING: &str = "Changed in SolidCraft";

/// At most so many designators in one line.
const NAMED: usize = 8;

/// What the window keeps between two frames.
#[derive(Default)]
pub struct Back {
    /// The offers the user was told about while the window was closed.
    told: BTreeSet<(PathBuf, String)>,
    /// The outlines the user does not want.
    not_now: Vec<(PathBuf, Contour)>,
    /// The outlines the window offers, drawn over the boards: the document of the project and the outline.
    pub(crate) preview: Vec<(String, Contour)>,
}

/// One change of the design.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub id: Option<OurId>,
    pub name: String,
    pub file: PathBuf,
    pub what: What,
    /// What was done there.
    pub text: String,
    /// What the user should know before the answer, a line each.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Place(Transform),
    /// The new outline and the open board document it is for.
    Outline(Contour, Option<String>),
    /// Accepted, the document is not saved yet; or nothing that can be taken over.
    Said,
}

/// The answer to an offer.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Accept(Offer),
    Keep(Offer),
    Show(Offer),
}

/// Whether both are the same place to a tenth of a micrometre and a ten-thousandth of a degree.
fn same_place(a: &Transform, b: &Transform) -> bool {
    let near = |a: i64, b: i64, limit: i64| a.abs_diff(b) <= limit.unsigned_abs();
    (0..3).all(|i| {
        near(a.origin[i], b.origin[i], tr_model::units::mm(1e-4))
            && (0..3).all(|k| near(a.rotation[i][k], b.rotation[i][k], ROTATION_ONE / 500_000))
    })
}

/// `moved 10mm along X and -2.5mm along Z, turned 30°`.
fn moved_text(from: &Transform, to: &Transform) -> String {
    let mut said = Vec::new();
    let along: Vec<String> = [0, 1, 2]
        .into_iter()
        .filter_map(|i| {
            let d = to.origin[i].saturating_sub(from.origin[i]);
            let far = d.unsigned_abs() > tr_model::units::mm(1e-4).unsigned_abs();
            far.then(|| {
                format!(
                    "{} along {}",
                    crate::assembly_props::length_text(d),
                    ["X", "Y", "Z"][i]
                )
            })
        })
        .collect();
    if !along.is_empty() {
        said.push(format!("moved {}", along.join(" and ")));
    }
    // the angle of the turn from one to the other: its trace is that of the product of one and the other transposed
    let one = ROTATION_ONE as f64;
    let trace: f64 = (0..3)
        .flat_map(|i| (0..3).map(move |k| (i, k)))
        .map(|(i, k)| from.rotation[i][k] as f64 / one * (to.rotation[i][k] as f64 / one))
        .sum();
    let angle = ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees();
    if angle > 0.01 {
        said.push(format!(
            "turned {}",
            crate::assembly_props::angle_text((angle * 100.0).round() / 100.0)
        ));
    }
    match said.is_empty() {
        true => "moved a little".to_string(),
        false => said.join(", "),
    }
}

/// The parts, and how many other objects, that `new` leaves outside and the outline of the board does not.
fn left_outside(board: &Board, new: &Contour) -> Option<String> {
    let before: BTreeSet<ObjectId> = pour_edit::objects_outside(board, board.outline())
        .into_iter()
        .collect();
    let out = pour_edit::objects_outside(board, new);
    let new_out: BTreeSet<ObjectId> = out.into_iter().filter(|i| !before.contains(i)).collect();
    let parts: Vec<&str> = board
        .components()
        .iter()
        .filter(|c| new_out.contains(&ObjectId::from(c.id)))
        .map(|c| c.designator.as_str())
        .collect();
    let others = new_out.len() - parts.len();
    let mut said = Vec::new();
    if !parts.is_empty() {
        let mut names = parts[..parts.len().min(NAMED)].join(", ");
        if parts.len() > NAMED {
            names += &format!(" and {} more parts", parts.len() - NAMED);
        }
        said.push(names);
    }
    if others > 0 {
        said.push(format!(
            "{others} pad(s), via(s), track(s) or other objects"
        ));
    }
    (!said.is_empty()).then(|| {
        format!(
            "Outside the new outline: {}. They are not moved or deleted.",
            said.join(" and ")
        )
    })
}

impl TracetiumApp {
    /// The open board document of the project that is `file`.
    fn board_of_file(&self, file: &Path) -> Option<String> {
        let p = self.project.as_ref()?;
        let file = recent::canonical(file);
        let mut open = p.boards.iter().filter(|(_, b)| b.is_ok());
        open.find(|(k, _)| recent::canonical(&p.resolve(k)) == file)
            .map(|(k, _)| k.to_string())
    }

    /// What the design in SolidCraft has otherwise than the saved document `doc`.
    pub(crate) fn solidcraft_offers(&self, doc: &Path, status: &Status) -> Vec<Offer> {
        if !status.connected {
            return Vec::new();
        }
        let Some(Ok(state)) = status.docs.get(doc) else {
            return Vec::new();
        };
        let places = state.rows.iter().filter_map(|r| self.place_offer(doc, r));
        let outlines = state.rows.iter().filter_map(|r| self.outline_offer(r));
        places.chain(outlines).collect()
    }

    fn place_offer(&self, doc: &Path, r: &Row) -> Option<Offer> {
        let (id, at) = (r.id?, r.at?);
        let asm = self.assembly_docs.values().find(|d| d.path == doc)?;
        let now = asm.assembly().placed(id)?.1;
        let mut offer = Offer {
            id: r.id,
            name: r.name.clone(),
            file: r.file.clone(),
            what: What::Place(at),
            text: moved_text(&now, &at),
            notes: Vec::new(),
        };
        if same_place(&now, &at) {
            offer.what = What::Said;
            offer.text = "taken over, save the assembly to keep it".into();
        } else if !same_place(&now, &r.saved) {
            let note = "It was moved here too, and that is not saved yet.";
            offer.notes.push(note.into());
        }
        Some(offer)
    }

    fn outline_offer(&self, r: &Row) -> Option<Offer> {
        let o = r.outline.as_ref()?;
        let mut offer = Offer {
            id: r.id,
            name: r.name.clone(),
            file: r.file.clone(),
            what: What::Said,
            text: String::new(),
            notes: Vec::new(),
        };
        let new = match &o.new {
            Err(why) => {
                offer.text = format!("the board was changed; {why}");
                return Some(offer);
            }
            Ok(new) => new,
        };
        let known = self.solidcraft.back.not_now.iter();
        if known.clone().any(|(f, c)| *f == r.file && c == new) {
            return None;
        }
        offer.text = "the board has another outline".into();
        if o.holes {
            let note = "Holes and cutouts made there are not taken over yet, only the outline.";
            offer.notes.push(note.into());
        }
        let doc = self.board_of_file(&r.file);
        let board = doc.as_ref().and_then(|d| {
            let open = self.project.as_ref()?.boards.get(d)?;
            Some(open.as_ref().ok()?.board())
        });
        if let (Some(d), Some(board)) = (&doc, board) {
            if same_outline(board.outline(), new) {
                offer.text = "the outline is taken over, save the board to keep it".into();
                return Some(offer);
            }
            if let Some(why) = self.board_shape_refused(d) {
                offer.text = format!("the board has another outline. {why}");
                return Some(offer);
            }
            if !same_outline(board.outline(), &o.saved) {
                let note = "The outline was changed here too, and that is not saved yet.";
                offer.notes.push(note.into());
            }
            offer.notes.extend(left_outside(board, new));
        }
        offer.what = What::Outline(new.clone(), doc);
        Some(offer)
    }

    /// The first offers the user was not told about, for a toast.
    pub(crate) fn solidcraft_news(&mut self, status: &Status) -> Option<(PathBuf, String)> {
        let mut open = BTreeSet::new();
        let mut news: Vec<(PathBuf, String)> = Vec::new();
        for doc in status.docs.keys() {
            for o in self.solidcraft_offers(doc, status) {
                let kind = match o.what {
                    What::Place(_) => "place",
                    What::Outline(..) => "outline",
                    What::Said => continue,
                };
                let key = (doc.clone(), format!("{kind} {}", o.name));
                if !self.solidcraft.back.told.contains(&key) {
                    news.push((doc.clone(), format!("{} {}", o.name, o.text)));
                }
                open.insert(key);
            }
        }
        self.solidcraft.back.told = open;
        let (doc, text) = news.first().cloned()?;
        let text = match news.len() {
            1 => format!("SolidCraft: {text}"),
            n => format!("SolidCraft: {n} changes to look at"),
        };
        Some((doc, text))
    }

    /// Does what the user answered. `Some`: the name of what SolidCraft has to put back.
    pub(crate) fn solidcraft_answer(&mut self, doc: &Path, answer: Answer) -> Option<String> {
        match answer {
            Answer::Accept(Offer { id, name, what, .. }) => match what {
                What::Place(to) => self.accept_place(doc, id?, &name, to),
                What::Outline(new, Some(board)) => self.accept_outline(&board, &name, new),
                _ => {}
            },
            Answer::Keep(o) => match o.what {
                What::Place(_) => return Some(o.name),
                What::Outline(new, _) => self.solidcraft.back.not_now.push((o.file, new)),
                What::Said => {}
            },
            Answer::Show(o) => {
                let key = self.assembly_docs.iter().find(|(_, d)| d.path == doc);
                match (key.map(|(k, _)| k.clone()), o.id, o.what) {
                    (Some(key), Some(id), _) => self.assembly_open_board(&key, id),
                    (_, _, What::Outline(_, Some(board))) => self.open_document(&board),
                    _ => {}
                }
            }
        }
        None
    }

    fn accept_place(&mut self, doc: &Path, id: OurId, name: &str, to: Transform) {
        let Some(asm) = self.assembly_docs.values_mut().find(|d| d.path == doc) else {
            return;
        };
        self.messages
            .push(match asm.ed.place_as_in(id, "SolidCraft", to) {
                Ok(()) => {
                    format!("{name} is placed as in SolidCraft; save the assembly to keep it")
                }
                Err(e) => format!(
                    "[Error] {name} was not placed as in SolidCraft: {}",
                    e.message
                ),
            });
    }

    fn accept_outline(&mut self, doc: &str, name: &str, new: Contour) {
        let auto = !self.board_defaults.no_auto_repour;
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(doc)) else {
            return;
        };
        let cutouts = pour_edit::cutouts_outside(lb.board(), &outline_edit::on_file_grid(&new));
        if !cutouts.is_empty() {
            // the window asks what becomes of them
            self.redefine_shape_command(doc, new);
            return;
        }
        let outside = crate::place::board_shape(lb, new, auto);
        self.messages.push(format!(
            "{name} has the outline from SolidCraft; save the board to keep it"
        ));
        self.messages.extend(outside);
    }
}

/// The offers of the document with their buttons. `idle`: SolidCraft can be asked for something.
pub(crate) fn show(ui: &mut egui::Ui, offers: &[Offer], idle: bool) -> Option<Answer> {
    if offers.is_empty() {
        return None;
    }
    let mut answer = None;
    ui.add_space(6.0);
    ui.strong(HEADING);
    egui::ScrollArea::vertical()
        .id_salt("solidcraft_offers")
        .max_height(200.0)
        .show(ui, |ui| {
            for o in offers {
                ui.label(format!("{}: {}", o.name, o.text));
                for n in &o.notes {
                    ui.colored_label(ui.visuals().warn_fg_color, n);
                }
                if o.what == What::Said {
                    ui.add_space(4.0);
                    continue;
                }
                ui.horizontal(|ui| {
                    let accept = |ui: &mut egui::Ui, on: bool, hint: &str, why: &str| {
                        ui.add_enabled(on, egui::Button::new(ACCEPT))
                            .on_hover_text(hint)
                            .on_disabled_hover_text(why)
                            .clicked()
                    };
                    match &o.what {
                        What::Place(_) => {
                            if accept(ui, true, "Place it here as in SolidCraft; one undo step, saved when you save", "")
                            {
                                answer = Some(Answer::Accept(o.clone()));
                            }
                            let keep = ui
                                .add_enabled(idle, egui::Button::new(KEEP))
                                .on_hover_text("Put it back in SolidCraft to where the saved assembly has it")
                                .on_disabled_hover_text("Wait until the running command is done");
                            if keep.clicked() {
                                answer = Some(Answer::Keep(o.clone()));
                            }
                        }
                        What::Outline(_, board) => {
                            let show = "Bring the board to the front; the new outline is drawn over it";
                            if ui.button(SHOW).on_hover_text(show).clicked() {
                                answer = Some(Answer::Show(o.clone()));
                            }
                            if accept(
                                ui,
                                board.is_some(),
                                "Give the board this outline; one undo step, saved when you save",
                                "Look at the board first: Show Board opens it",
                            ) {
                                answer = Some(Answer::Accept(o.clone()));
                            }
                            let not_now = "Leave the board here as it is; the cut in SolidCraft stays. It is offered again after the next start";
                            if ui.button(NOT_NOW).on_hover_text(not_now).clicked() {
                                answer = Some(Answer::Keep(o.clone()));
                            }
                        }
                        What::Said => {}
                    }
                });
                ui.add_space(4.0);
            }
        });
    ui.add_space(6.0);
    answer
}

/// Draws the offered outlines over the board `doc`.
pub(crate) fn paint(
    painter: &egui::Painter,
    view: &tr_render::View,
    doc: &str,
    preview: &[(String, Contour)],
) {
    let pal = crate::theme::palette(painter.ctx());
    for (_, c) in preview.iter().filter(|(d, _)| d == doc) {
        // the edge under it keeps the line apart from copper of any colour
        pour_edit::paint_outline(painter, view, c, egui::Stroke::new(6.0, pal.bg0));
        pour_edit::paint_outline(painter, view, c, egui::Stroke::new(2.5, pal.wrn));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::mm;

    #[test]
    fn a_move_is_told_in_words() {
        let from = Transform::IDENTITY;
        let to = |origin, degrees| Transform {
            origin,
            rotation: Transform::rotation_of_angles(degrees).unwrap(),
        };
        let said = |t| moved_text(&from, &t);
        assert_eq!(
            said(to([mm(10.0), 0, mm(-2.5)], [0.0; 3])),
            "moved 10mm along X and -2.5mm along Z"
        );
        assert_eq!(said(to([0; 3], [0.0, 0.0, -30.0])), "turned 30°");
        assert_eq!(
            said(to([0, mm(1.0), 0], [180.0, 0.0, 0.0])),
            "moved 1mm along Y, turned 180°"
        );
        // from a turned board it is the turn between the two
        let turned = to([0; 3], [0.0, 0.0, 45.0]);
        assert_eq!(
            moved_text(&turned, &to([0; 3], [0.0, 0.0, 90.0])),
            "turned 45°"
        );
        assert!(same_place(&turned, &turned) && !same_place(&turned, &from));
        assert!(!same_place(&from, &to([mm(0.001), 0, 0], [0.0; 3])));
    }

    #[test]
    fn parts_left_outside_are_named() {
        let dir = std::env::temp_dir().join(format!("tr-solidcraft-back-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo.PcbDoc", &bytes).unwrap();
        assert_eq!(left_outside(&board, board.outline()), None);
        // the part furthest to the right is cut off
        let part = board
            .components()
            .iter()
            .max_by_key(|c| c.position.x)
            .unwrap();
        let mut new = board.outline().clone();
        let right = new.vertices.iter().map(|v| v.p.x).max().unwrap();
        for v in new.vertices.iter_mut().filter(|v| v.p.x == right) {
            v.p.x = part.position.x - 1;
        }
        let said = left_outside(&board, &new).unwrap();
        assert!(
            said.contains(&part.designator) && said.contains("not moved"),
            "{said}"
        );
    }

    /// One board that was moved and cut there: what the window offers, and what each answer changes.
    #[test]
    fn a_change_is_taken_over_only_when_it_is_accepted() {
        use tr_mcad::solidcraft_link::{DocStatus, Outline, Place};
        let dir = std::env::temp_dir().join(format!("tr-solidcraft-offer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let mut ids = tr_model::our_id::OsIds;
        let mut asm = tr_model::assembly::Assembly::new("Car", &mut ids).unwrap();
        asm.add_board(&mut ids, "Demo.PrjPcb", "Demo.PcbDoc")
            .unwrap();
        let id = asm.boards().next().unwrap().id();
        let doc = dir.join("Car.TrMbd");
        std::fs::write(&doc, asm.to_text().unwrap()).unwrap();
        let file = dir.join("Demo.PcbDoc");
        let before = (std::fs::read(&doc).unwrap(), std::fs::read(&file).unwrap());

        let mut app = TracetiumApp::new();
        app.open_assembly(&doc).unwrap();
        let doc = app.assembly_docs.values().next().unwrap().path.clone();
        let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo.PcbDoc", &before.1).unwrap();
        let old = board.outline().clone();
        let mut new = old.clone();
        let right = new.vertices.iter().map(|v| v.p.x).max().unwrap();
        for v in new.vertices.iter_mut().filter(|v| v.p.x == right) {
            v.p.x -= mm(1.0);
        }
        let to = Transform {
            origin: [mm(5.0), 0, 0],
            ..Transform::IDENTITY
        };
        let row = Row {
            id: Some(id),
            name: "MB1".into(),
            file: file.clone(),
            place: Place::Elsewhere,
            at: Some(to),
            saved: Transform::IDENTITY,
            outline: Some(Outline {
                new: Ok(new.clone()),
                holes: true,
                saved: old.clone(),
            }),
        };
        let mut status = Status {
            connected: true,
            ..Default::default()
        };
        let rows = vec![row];
        let left_out = Vec::new();
        status
            .docs
            .insert(doc.clone(), Ok(DocStatus { rows, left_out }));
        let texts = |app: &TracetiumApp| -> Vec<String> {
            let offers = app.solidcraft_offers(&doc, &status);
            offers.into_iter().map(|o| o.text).collect()
        };
        let outline = |app: &TracetiumApp| {
            let p = app.project.as_ref().unwrap();
            let board = p.boards["Demo.PcbDoc"].as_ref().unwrap();
            board.board().outline().clone()
        };
        let place = |app: &TracetiumApp| {
            let asm = app.assembly_docs.values().next().unwrap();
            asm.assembly().placed(id).unwrap().1
        };

        // told once; the board is not open, so its outline cannot be accepted blindly
        assert!(app
            .solidcraft_news(&status)
            .unwrap()
            .1
            .contains("2 changes"));
        assert_eq!(app.solidcraft_news(&status), None);
        let offers = app.solidcraft_offers(&doc, &status);
        assert_eq!(
            texts(&app),
            ["moved 5mm along X", "the board has another outline"]
        );
        assert_eq!(offers[1].what, What::Outline(new.clone(), None));
        assert!(offers[1].notes[0].contains("Holes"));
        app.solidcraft_answer(&doc, Answer::Accept(offers[1].clone()));

        // Keep Mine names what SolidCraft puts back and changes nothing here
        let back = app.solidcraft_answer(&doc, Answer::Keep(offers[0].clone()));
        assert_eq!(back.as_deref(), Some("MB1"));
        assert_eq!(place(&app), Transform::IDENTITY);
        assert_eq!(
            app.solidcraft_answer(&doc, Answer::Accept(offers[0].clone())),
            None
        );
        assert_eq!(place(&app), to);
        assert!(texts(&app)[0].contains("taken over"));
        app.assembly_docs.values_mut().next().unwrap().undo();
        assert_eq!(place(&app), Transform::IDENTITY);
        assert_eq!(texts(&app)[0], "moved 5mm along X");

        // with the board open the outline can be taken over, as one step
        app.open_project(&dir.join("Demo.PrjPcb")).unwrap();
        app.open_document("Demo.PcbDoc");
        let offers = app.solidcraft_offers(&doc, &status);
        assert_eq!(
            offers[1].what,
            What::Outline(new.clone(), Some("Demo.PcbDoc".into()))
        );
        app.solidcraft_answer(&doc, Answer::Accept(offers[1].clone()));
        assert!(same_outline(&outline(&app), &new));
        assert!(texts(&app)[1].contains("taken over"));
        let p = app.project.as_mut().unwrap();
        assert!(p
            .boards
            .get_mut("Demo.PcbDoc")
            .unwrap()
            .as_mut()
            .unwrap()
            .ed
            .undo());
        assert_eq!(outline(&app), old);

        // an outline changed here and not saved is named before Accept replaces it
        let note = |app: &TracetiumApp| {
            let notes = app.solidcraft_offers(&doc, &status)[1].notes.join(" ");
            notes.contains("changed here too")
        };
        assert!(!note(&app));
        let mut mine = old.clone();
        for v in mine.vertices.iter_mut().filter(|v| v.p.x == right) {
            v.p.x += mm(2.0);
        }
        app.accept_outline("Demo.PcbDoc", "MB1", mine);
        assert!(note(&app));
        let p = app.project.as_mut().unwrap();
        let open = p.boards.get_mut("Demo.PcbDoc").unwrap();
        assert!(open.as_mut().unwrap().ed.undo());
        assert!(!note(&app));

        // Not Now: this outline is not offered again, another one is
        app.solidcraft_answer(&doc, Answer::Keep(offers[1].clone()));
        assert_eq!(texts(&app), ["moved 5mm along X"]);
        let Some(Ok(d)) = status.docs.get_mut(&doc) else {
            unreachable!()
        };
        d.rows[0]
            .outline
            .as_mut()
            .unwrap()
            .new
            .as_mut()
            .unwrap()
            .vertices[0]
            .p
            .y += mm(1.0);
        assert_eq!(app.solidcraft_offers(&doc, &status).len(), 2);
        // no file was written by any of it
        let now = (std::fs::read(&doc).unwrap(), std::fs::read(&file).unwrap());
        assert!(now == before);

        // a rounded corner is the same line in the saved file, so it is not offered again
        let mut round = old.clone();
        let (a, b) = (round.vertices[0].p, round.vertices[1].p);
        let r = mm(4.0);
        let along = |from: tr_model::Point, to: tr_model::Point| {
            tr_model::Point::new(
                from.x + (to.x - from.x).signum() * r,
                from.y + (to.y - from.y).signum() * r,
            )
        };
        let last = round.vertices.last().unwrap().p;
        let (from, to) = (along(a, last), along(a, b));
        let center = tr_model::Point::new(from.x + to.x - a.x, from.y + to.y - a.y);
        round.vertices[0].p = to;
        let mut arc = round.vertices[0];
        arc.p = from;
        arc.arc = Some(tr_model::shape::ArcEdge {
            center,
            ccw: old.signed_area() > 0.0,
        });
        round.vertices.insert(0, arc);
        app.accept_outline("Demo.PcbDoc", "MB1", round.clone());
        let p = app.project.as_mut().unwrap();
        p.save_board("Demo.PcbDoc").unwrap();
        let bytes = std::fs::read(&file).unwrap();
        let (saved, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo.PcbDoc", &bytes).unwrap();
        assert!(saved.outline().has_arcs() && same_outline(saved.outline(), &round));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
