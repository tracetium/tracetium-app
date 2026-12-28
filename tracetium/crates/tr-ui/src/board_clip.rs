//! Copy / Cut With Reference on a board (Q-479): the commands of Edit and of the right-click menu, and the turns of a
//! floating paste about its reference point (Space, Shift+Space, L).
//!
//! The plain Copy / Cut of a board already ask for a reference point (Q-144) and move the copy by whole grid steps.
//! The named commands put the picked point exactly on the snapped cursor ([`BoardClip::picked`]), as on a sheet
//! ([`crate::sch_clip`]). Both share the pick itself (`bref_pick` in the board canvas) and the clipboard.

use crate::pour_edit::Turn;
use crate::region_segments::region_shape;
use crate::{dim_edit, BoardRefPick, BoardStamp};
use tr_edit::{BoardClip, BoardEditor};
use tr_model::units::Point;
use tr_model::{
    Board, BoardBuilder, Component, ComponentParts, Contour, Layer, ObjKind, ObjectId, PrimFlags,
    Side, Track, TrackId,
};

impl BoardRefPick {
    /// The command as the user started it.
    pub(crate) fn name(self) -> &'static str {
        match (self.cut, self.with_ref) {
            (true, true) => "Cut With Reference",
            (false, true) => "Copy With Reference",
            (true, false) => "Cut",
            (false, false) => "Copy",
        }
    }
}

fn pick_id(doc: &str) -> egui::Id {
    egui::Id::new(("bref_pick", doc))
}

/// Which of the two commands the selection allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Can {
    pub copy: bool,
    pub cut: bool,
}

impl Can {
    /// Free objects and free dimensions can be copied and cut, components only copied (as with plain Copy / Cut).
    pub(crate) fn of(ed: &BoardEditor, sel: &[ObjectId], dims: &[usize]) -> Can {
        let b = &ed.board;
        let cut = !ed.cuttable(sel).is_empty()
            || dims.iter().any(|&k| {
                !b.dimension_is_associative(k)
                    && (b.dimension_record(k).is_some() || b.dimension_file_record(k).is_some())
            });
        let part = |id: &ObjectId| b.kind_of(*id) == Some(ObjKind::Component);
        Can {
            copy: cut || sel.iter().any(part),
            cut,
        }
    }
}

/// The two menu items; `Some(cut)` when one was clicked.
pub(crate) fn menu_items(ui: &mut egui::Ui, can: Can) -> Option<bool> {
    let mut picked = None;
    let no_cut = if can.copy {
        "Components are copied, not cut – use Copy With Reference"
    } else {
        "Select objects on the board first"
    };
    for (label, cut, on, why, hover) in [
        (
            "Cut With Reference",
            true,
            can.cut,
            no_cut,
            "Click the point that sits exactly on the cursor when you paste; the objects are removed after the click",
        ),
        (
            "Copy With Reference",
            false,
            can.copy,
            "Select objects on the board first",
            "Click the point that sits exactly on the cursor when you paste",
        ),
    ] {
        let b = ui
            .add_enabled(on, egui::Button::new(label))
            .on_hover_text(hover)
            .on_disabled_hover_text(why);
        if b.clicked() {
            picked = Some(cut);
        }
    }
    picked
}

/// Start the command on board `doc`; the board canvas takes the click. Returns the Messages line.
pub(crate) fn start(ctx: &egui::Context, doc: &str, cut: bool) -> String {
    let pk = BoardRefPick {
        cut,
        with_ref: true,
    };
    ctx.memory_mut(|m| m.data.insert_temp(pick_id(doc), pk));
    format!("{}: click the reference point – Esc cancels", pk.name())
}

/// Status bar text while board `doc` waits for the reference point or a copy floats on the cursor.
pub(crate) fn status(ctx: &egui::Context, doc: &str) -> Option<String> {
    let (pick, stamp) = ctx.memory(|m| {
        (
            m.data.get_temp::<BoardRefPick>(pick_id(doc)),
            m.data
                .get_temp::<BoardStamp>(egui::Id::new(("bstamp", doc))),
        )
    });
    if let Some(pk) = pick {
        return Some(format!(
            "{} · click the reference point · Esc cancel",
            pk.name()
        ));
    }
    let what = if stamp?.once { "Paste" } else { "Duplicate" };
    Some(format!(
        "{what} · click places the copy · Space / Shift+Space turn · L other side · Esc cancel"
    ))
}

/// A Cut that would orphan associative dimensions asks before it removes anything (as the Delete key).
pub(crate) fn cut_question(
    ed: &BoardEditor,
    doc: &str,
    pk: BoardRefPick,
    sel: &[ObjectId],
    dims: &[usize],
    at: Option<Point>,
) -> Option<dim_edit::DeleteAsk> {
    if !pk.cut {
        return None;
    }
    let referencing = dim_edit::referencing_unselected(ed, sel, dims);
    (!referencing.is_empty()).then(|| dim_edit::DeleteAsk {
        doc: doc.to_string(),
        objects: sel.to_vec(),
        dims: dims.to_vec(),
        referencing,
        cut: true,
        anchor: at,
    })
}

/// The move of a floating copy that puts its picked reference point on `to`; `None` = whole grid steps as ever.
pub(crate) fn exact_move(st: &BoardStamp, to: Point) -> Option<Point> {
    st.clip.picked.then(|| to - st.at)
}

/// [`exact_move`] of the copy that floats over board `doc`, if one does.
pub(crate) fn floating_move(ctx: &egui::Context, doc: &str, to: Point) -> Option<Point> {
    let id = egui::Id::new(("bstamp", doc));
    let st = ctx.memory(|m| m.data.get_temp::<BoardStamp>(id))?;
    exact_move(&st, to)
}

/// The turn asked for by a key while a copy floats. The key is taken, so that the handlers of a normal drag do not
/// turn the copy a second time.
pub(crate) fn turn_key(ui: &egui::Ui, hovered: bool) -> Option<Turn> {
    use egui::{Key, Modifiers};
    if !hovered || crate::focused_text_field(ui.ctx()).is_some() {
        return None;
    }
    ui.input_mut(|i| {
        if i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt {
            return None;
        }
        if i.modifiers.shift {
            return i
                .consume_key(Modifiers::SHIFT, Key::Space)
                .then_some(Turn::Cw);
        }
        [
            (Key::Space, Turn::Ccw),
            (Key::L, Turn::Flip),
            (Key::X, Turn::MirrorX),
            (Key::Y, Turn::MirrorY),
        ]
        .into_iter()
        .find_map(|(k, t)| i.consume_key(Modifiers::NONE, k).then_some(t))
    })
}

/// The paste layer (Paste on current layer) after the turn `t` of the floating copy: L takes it to the other side.
pub(crate) fn turned_layer(layer: Option<Layer>, board: &Board, t: Option<Turn>) -> Option<Layer> {
    match t {
        Some(Turn::Flip) => layer.map(|l| l.flipped(board.copper_count())),
        _ => layer,
    }
}

/// The clipboard turned about its reference point, as one rigid group: Space / Shift+Space by 90°, L to the other
/// board side (mirrored left ↔ right). `board` gives the layer stack. `Err` = why it cannot be turned.
pub(crate) fn turned(clip: &BoardClip, board: &Board, t: Turn) -> Result<BoardClip, String> {
    if matches!(t, Turn::MirrorX | Turn::MirrorY) {
        return Err(
            "Paste: X / Y do not mirror a floating copy – Space turns it, L flips it to the other side"
                .into(),
        );
    }
    if !clip.dimensions.is_empty() {
        return Err(
            "Paste: a copy with dimensions cannot be turned – place it, or copy without the dimensions"
                .into(),
        );
    }
    let c = clip.anchor.unwrap_or(Point::ORIGIN);
    let mut out = clip.clone();
    for cc in &mut out.components {
        let (comp, parts) = turn_part(&cc.comp, &cc.parts, board, c, t);
        // the copy still names its original: that is where the library records come from
        cc.comp = Component {
            id: cc.comp.id,
            source: cc.comp.source.clone(),
            ..comp
        };
        cc.parts = parts;
    }
    turn_free(&mut out, board, c, t);
    for (p, _) in &mut out.polygons {
        p.outline = crate::outline_edit::on_file_grid(&turn_contour(&p.outline, c, t));
        if t == Turn::Flip {
            p.layer = p.layer.flipped(board.copper_count());
        }
        p.fill = None;
    }
    Ok(out)
}

fn turn_contour(o: &Contour, c: Point, t: Turn) -> Contour {
    match t {
        Turn::Cw => o.rotated(c, -90.0),
        Turn::Flip => o.mirrored_x(c.x),
        _ => o.rotated(c, 90.0),
    }
}

/// `comp` with its `parts` turned about `c` on a scratch board with the layer stack of `board`.
fn turn_part(
    comp: &Component,
    parts: &ComponentParts,
    board: &Board,
    c: Point,
    t: Turn,
) -> (Component, ComponentParts) {
    let mut b = BoardBuilder::new(board.copper_count(), 0);
    b.stackup(board.stackup().clone());
    let id = b.add_component_copy(comp, parts);
    match t {
        Turn::Cw => b.rotate_component(id, c, -90.0),
        Turn::Flip => b.flip_component(id, c.x),
        _ => b.rotate_component(id, c, 90.0),
    };
    let b = b.build();
    let comp = b.component(id).cloned().unwrap_or_else(|| comp.clone());
    (comp, b.component_parts(id))
}

/// The free primitives turn like the primitives of ONE part: same geometry, layers, pad stacks and via spans.
fn turn_free(clip: &mut BoardClip, board: &Board, c: Point, t: Turn) {
    let parts = ComponentParts {
        pads: clip.pads.iter().map(|x| x.0.clone()).collect(),
        tracks: clip
            .tracks
            .iter()
            .map(|&(layer, start, end, width, _)| free_track(layer, start, end, width))
            .collect(),
        arcs: clip.arcs.iter().map(|x| x.0.clone()).collect(),
        fills: clip.fills.iter().map(|x| x.0.clone()).collect(),
        regions: clip.regions.iter().map(|x| x.0.clone()).collect(),
        texts: clip.texts.clone(),
        vias: clip.vias.iter().map(|x| x.0.clone()).collect(),
        ..ComponentParts::default()
    };
    if parts.is_empty() {
        return;
    }
    let mut b = BoardBuilder::new(1, 0);
    let holder = b.add_component("", "", c, 0.0, Side::Top);
    let Some(holder) = b.build().component(holder).cloned() else {
        return;
    };
    let new = turn_part(&holder, &parts, board, c, t).1;
    for (x, n) in clip.tracks.iter_mut().zip(new.tracks) {
        (x.0, x.1, x.2) = (n.layer, n.start, n.end);
    }
    for (x, mut n) in clip.arcs.iter_mut().zip(new.arcs) {
        n.component = None;
        x.0 = n;
    }
    for (x, mut n) in clip.vias.iter_mut().zip(new.vias) {
        n.component = None;
        x.0 = n;
    }
    for (x, mut n) in clip.pads.iter_mut().zip(new.pads) {
        n.component = None;
        x.0 = n;
    }
    for (x, mut n) in clip.fills.iter_mut().zip(new.fills) {
        // a fill turns about its middle, which may lie between two steps of the file grid: move both corners alike
        let g = tr_model::units::file_len;
        let d = n.corner1 - x.0.corner1;
        let d = Point::new(g(d.x), g(d.y));
        (n.corner1, n.corner2) = (x.0.corner1 + d, x.0.corner2 + d);
        n.component = None;
        x.0 = n;
    }
    for (x, mut n) in clip.texts.iter_mut().zip(new.texts) {
        n.component = None;
        *x = n;
    }
    for (x, mut n) in clip.regions.iter_mut().zip(new.regions) {
        n.shape = region_shape(&n.shape.outer, &n.shape.holes).0;
        n.component = None;
        x.0 = n;
    }
}

fn free_track(layer: Layer, start: Point, end: Point, width: i64) -> Track {
    Track {
        id: TrackId(0),
        layer,
        start,
        end,
        width,
        net: None,
        component: None,
        flags: PrimFlags::default(),
        union_index: 0,
        pour: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::Shape;
    use tr_model::units::mil;
    use tr_model::{PourSettings, RegionKind};

    /// One free object of every kind the clipboard takes, on a four-layer board.
    fn board_with_everything() -> (BoardEditor, Vec<ObjectId>) {
        let mut b = BoardBuilder::new(4, mil(62.0));
        let p = Point::mil;
        let ring = |x: f64, y: f64| {
            Contour::from_points([
                p(x, y),
                p(x, y + 100.0),
                p(x + 300.0, y + 100.0),
                p(x + 300.0, y),
            ])
        };
        let top = Layer::Copper(0);
        let gnd = Some(b.net("GND"));
        let ids: Vec<ObjectId> = vec![
            b.add_track(top, p(100.0, 0.0), p(300.0, 50.0), mil(10.0), gnd)
                .into(),
            b.add_arc(top, p(0.0, 200.0), mil(50.0), 0.0, 90.0, mil(8.0), gnd)
                .into(),
            b.add_via_span(p(-100.0, 40.0), mil(24.0), mil(12.0), 0, 1, gnd)
                .into(),
            b.add_fill(top, p(0.0, 0.0), p(80.0, 40.0), 0.0, gnd).into(),
            b.add_text(Layer::Overlay(Side::Top), p(20.0, 30.0), mil(40.0), "TXT")
                .into(),
            b.add_region(
                top,
                Shape {
                    outer: ring(400.0, 0.0),
                    holes: Vec::new(),
                },
                RegionKind::Copper,
                gnd,
            )
            .into(),
            b.add_polygon("P", top, ring(0.0, 400.0), gnd, PourSettings::default())
                .into(),
        ];
        (BoardEditor::new(b.build()), ids)
    }

    fn clip() -> (BoardEditor, BoardClip) {
        let (ed, ids) = board_with_everything();
        let mut c = ed.copy(&ids);
        c.anchor = Some(Point::mil(10.0, 20.0));
        (ed, c)
    }

    fn all(c: &BoardClip, b: &Board, t: &[Turn]) -> BoardClip {
        t.iter().fold(c.clone(), |c, t| turned(&c, b, *t).unwrap())
    }

    /// The corners of a ring from its lowest-left one on, so that two starts of the same ring compare equal.
    fn corners(c: &Contour) -> Vec<Point> {
        let mut v: Vec<Point> = c.vertices.iter().map(|v| v.p).collect();
        v.sort();
        v
    }

    fn assert_same(a: &BoardClip, b: &BoardClip) {
        assert_eq!(a.tracks, b.tracks);
        let fill = |c: &BoardClip| {
            let f = &c.fills[0].0;
            (f.corner1, f.corner2, f.rotation, f.layer)
        };
        assert_eq!(fill(a), fill(b));
        assert_eq!(a.texts.len(), 1);
        let text = |c: &BoardClip| {
            let t = &c.texts[0];
            (t.position, t.rotation, t.mirrored, t.layer)
        };
        assert_eq!(text(a), text(b));
        let arc = |c: &BoardClip| {
            let x = &c.arcs[0].0;
            (x.center, x.start_angle, x.end_angle, x.layer)
        };
        assert_eq!(arc(a), arc(b));
        let via = |c: &BoardClip| {
            let v = &c.vias[0].0;
            (v.position, v.from, v.to)
        };
        assert_eq!(via(a), via(b));
        let ring = |c: &BoardClip| {
            let (r, p) = (&c.regions[0].0, &c.polygons[0].0);
            (
                corners(&r.shape.outer),
                r.layer,
                corners(&p.outline),
                p.layer,
            )
        };
        assert_eq!(ring(a), ring(b));
    }

    #[test]
    fn four_quarters_and_two_flips_give_the_copy_back() {
        let (ed, c) = clip();
        assert_eq!(c.regions.len() + c.polygons.len(), 2);
        assert_same(&all(&c, &ed.board, &[Turn::Ccw; 4]), &c);
        assert_same(&all(&c, &ed.board, &[Turn::Ccw, Turn::Cw]), &c);
        assert_same(&all(&c, &ed.board, &[Turn::Flip; 2]), &c);
    }

    /// Hand-calculated places about the reference point (10, 20) mil: (x, y) → (30 − y, 10 + x).
    #[test]
    fn a_quarter_turns_every_kind_about_the_reference_point() {
        let (ed, c) = clip();
        let t = turned(&c, &ed.board, Turn::Ccw).unwrap();
        let p = Point::mil;
        assert_eq!(t.anchor, c.anchor);
        assert_eq!(
            (t.tracks[0].1, t.tracks[0].2),
            (p(30.0, 110.0), p(-20.0, 310.0))
        );
        assert_eq!(t.tracks[0].4.as_deref(), Some("GND"), "the net name stays");
        assert_eq!(t.arcs[0].0.center, p(-170.0, 10.0));
        assert_eq!(
            (t.arcs[0].0.start_angle, t.arcs[0].0.end_angle),
            (90.0, 180.0)
        );
        assert_eq!(t.vias[0].0.position, p(-10.0, -90.0));
        assert_eq!(
            (t.texts[0].position, t.texts[0].rotation),
            (p(0.0, 30.0), 90.0)
        );
        // the fill keeps its size and turns about its middle (40, 20) → (10, 50)
        let f = &t.fills[0].0;
        assert_eq!(
            (f.corner1, f.corner2, f.rotation),
            (p(-30.0, 30.0), p(50.0, 70.0), 90.0)
        );
        assert_eq!(
            corners(&t.regions[0].0.shape.outer),
            [
                p(-70.0, 410.0),
                p(-70.0, 710.0),
                p(30.0, 410.0),
                p(30.0, 710.0)
            ]
        );
        assert_eq!(
            corners(&t.polygons[0].0.outline),
            [
                p(-470.0, 10.0),
                p(-470.0, 310.0),
                p(-370.0, 10.0),
                p(-370.0, 310.0)
            ]
        );
    }

    /// L: (x, y) → (20 − x, y), layers and the via span counted from the other side.
    #[test]
    fn a_flip_mirrors_every_kind_to_the_other_side() {
        let (ed, c) = clip();
        let t = turned(&c, &ed.board, Turn::Flip).unwrap();
        let (p, bottom) = (Point::mil, Layer::Copper(3));
        assert_eq!(t.tracks[0].0, bottom);
        assert_eq!(
            (t.tracks[0].1, t.tracks[0].2),
            (p(-80.0, 0.0), p(-280.0, 50.0))
        );
        assert_eq!(
            (t.arcs[0].0.layer, t.arcs[0].0.center),
            (bottom, p(20.0, 200.0))
        );
        assert_eq!(
            (t.arcs[0].0.start_angle, t.arcs[0].0.end_angle),
            (90.0, 180.0)
        );
        let v = &t.vias[0].0;
        assert_eq!((v.position, v.from, v.to), (p(120.0, 40.0), 2, 3));
        let x = &t.texts[0];
        assert_eq!(
            (x.layer, x.position, x.mirrored),
            (Layer::Overlay(Side::Bottom), p(0.0, 30.0), true)
        );
        assert_eq!((t.fills[0].0.layer, t.regions[0].0.layer), (bottom, bottom));
        assert_eq!(t.polygons[0].0.layer, bottom);
        assert!(t.polygons[0].0.fill.is_none(), "poured again at its place");
    }

    #[test]
    fn what_cannot_be_turned_says_why() {
        let (ed, mut c) = clip();
        for t in [Turn::MirrorX, Turn::MirrorY] {
            assert!(turned(&c, &ed.board, t)
                .unwrap_err()
                .contains("Space turns"));
        }
        let d = tr_model::Dimension {
            layer: Layer::Mechanical(1),
            kind: 1,
            lines: Vec::new(),
            text: None,
            arcs: Vec::new(),
            more_texts: Vec::new(),
            measured: Vec::new(),
        };
        c.dimensions.push((d, Vec::new()));
        assert!(turned(&c, &ed.board, Turn::Ccw)
            .unwrap_err()
            .contains("dimensions"));
    }

    /// The clipboard goes from one board to another: a copy from the bottom of a four-layer board flips on a
    /// two-layer one to its top side and back to its bottom.
    #[test]
    fn a_copy_from_a_board_with_more_layers_flips() {
        let mut b = BoardBuilder::new(4, mil(62.0));
        let (p, bottom) = (Point::mil, Layer::Copper(3));
        let ids: Vec<ObjectId> = vec![
            b.add_track(bottom, p(0.0, 0.0), p(100.0, 0.0), mil(10.0), None)
                .into(),
            b.add_fill(bottom, p(0.0, 0.0), p(80.0, 40.0), 0.0, None)
                .into(),
            b.add_via_span(p(50.0, 0.0), mil(24.0), mil(12.0), 2, 3, None)
                .into(),
        ];
        let clip = BoardEditor::new(b.build()).copy(&ids);
        let two = BoardBuilder::new(2, mil(62.0)).build();
        let once = all(&clip, &two, &[Turn::Flip]);
        let layers = |c: &BoardClip| (c.tracks[0].0, c.fills[0].0.layer);
        assert_eq!(layers(&once), (Layer::Copper(0), Layer::Copper(0)));
        let twice = all(&clip, &two, &[Turn::Flip, Turn::Flip]);
        assert_eq!(layers(&twice), (Layer::Copper(1), Layer::Copper(1)));
    }
}
