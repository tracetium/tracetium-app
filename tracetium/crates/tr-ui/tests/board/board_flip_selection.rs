//! Edit › Move › Flip Selection: the line everything selected is mirrored about, what goes to which side, the question
//! about locked objects, and the file after it.

use crate::board_flip::{assert_near, part, x_of};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::pcb::{PourSettings, RegionKind};
use tr_model::shape::{Contour, Shape};
use tr_model::PadStack;
use tr_model::{mil, Board, BoardBuilder, Hole, Layer, ObjectId, PadShape, Point, Side, TextRole};
use tr_ui::flip_selection::{flippable, selection_axis};
use tr_ui::palette::{PaletteCmd, PaletteItem};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
const TOP: Layer = Layer::Copper(0);

#[test]
fn the_line_is_the_middle_of_the_real_edges_of_everything_selected() {
    let mut b = BoardBuilder::new(2, 0);
    let r1 = part(&mut b, "R1", 1000.0, 0.0);
    let r2 = part(&mut b, "R2", 2000.0, 0.0);
    let axis = |b: &BoardBuilder, ids: &[ObjectId]| selection_axis(b.board(), ids).unwrap();
    // a part reaches from -30 to 510
    assert_near(axis(&b, &[r1.into()]), 1240.0);
    assert_near(axis(&b, &[r1.into(), r2.into()]), 1740.0);
    // a free track with half its width: 970 to 3010
    let t = b.add_track(
        TOP,
        Point::mil(2900.0, 0.0),
        Point::mil(3000.0, 0.0),
        mil(20.0),
        None,
    );
    assert_near(axis(&b, &[r1.into(), t.into()]), 1990.0);
    // turned by 30 degrees: a corner of the first pad, -30 (cos + sin), and the round end of the track,
    // 500 cos - 100 sin + 10
    let turned = part(&mut b, "R3", 0.0, 30.0);
    assert_near(
        axis(&b, &[turned.into()]),
        (-40.980_762 + 393.012_702) / 2.0,
    );
    // unlike a layer change in Properties, a designator and a comment count when they are shown
    for role in [TextRole::Designator, TextRole::Comment] {
        let i = b.add_text(
            Layer::Overlay(Side::Top),
            Point::mil(3000.0, 1000.0),
            mil(50.0),
            "R1",
        );
        let x = b.text_mut(i).unwrap();
        (x.component, x.role, x.hidden) = (Some(r1), role, true);
        assert_near(axis(&b, &[r1.into()]), 1240.0);
        b.text_mut(i).unwrap().hidden = false;
        assert!(axis(&b, &[r1.into()]) > mil(1900.0));
        b.text_mut(i).unwrap().hidden = true;
    }
}

#[test]
fn a_pad_with_lands_of_its_own_on_some_layers_is_not_flipped() {
    let mut b = BoardBuilder::new(4, 0);
    let ids = free_objects(&mut b);
    let all = flippable(b.board(), &ids).len();
    let pads: Vec<_> = b.board().pads().iter().map(|p| p.id).collect();
    for i in pads {
        if let PadStack::Through { per_layer, .. } = &mut b.pad_mut(i).unwrap().stack {
            per_layer.insert(1, PadShape::rect(mil(40.0), mil(40.0)));
        }
    }
    assert_eq!(flippable(b.board(), &ids).len(), all - 1);
}

/// One free object of every kind on `b`, some of them on the inner side of the board.
fn free_objects(b: &mut BoardBuilder) -> Vec<ObjectId> {
    let p = |x: f64, y: f64| Point::mil(3000.0 + x, 3000.0 + y);
    let ring = |x: f64, y: f64, s: f64| {
        let corners = [p(x, y), p(x, y + s), p(x + 2.0 * s, y + s), p(x + s, y)];
        Contour::from_points(corners)
    };
    let shape = |x, y, s| Shape {
        outer: ring(x, y, s),
        holes: Vec::new(),
    };
    let bottom = Layer::Copper(b.board().copper_count() - 1);
    vec![
        b.add_track(TOP, p(0.0, 0.0), p(100.0, 40.0), mil(10.0), None)
            .into(),
        b.add_arc(
            Layer::Overlay(Side::Top),
            p(300.0, 0.0),
            mil(50.0),
            20.0,
            100.0,
            mil(8.0),
            None,
        )
        .into(),
        // a full circle stays one
        b.add_arc(bottom, p(500.0, 0.0), mil(50.0), 0.0, 360.0, mil(8.0), None)
            .into(),
        b.add_via(p(700.0, 0.0), mil(40.0), mil(20.0), None).into(),
        b.add_fill(TOP, p(0.0, 200.0), p(100.0, 240.0), 30.0, None)
            .into(),
        b.add_region(TOP, shape(300.0, 200.0, 50.0), RegionKind::Copper, None)
            .into(),
        b.add_text(Layer::Overlay(Side::Top), p(500.0, 200.0), mil(50.0), "TOP")
            .into(),
        b.add_smd_pad(
            None,
            "1",
            p(700.0, 200.0),
            TOP,
            PadShape::rect(mil(60.0), mil(30.0)),
            None,
        )
        .into(),
        b.add_th_pad(
            None,
            "2",
            p(900.0, 200.0),
            PadShape::rect(mil(60.0), mil(80.0)),
            Hole::round(mil(30.0), true),
            None,
        )
        .into(),
    ]
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let id = std::thread::current().id();
    let name = format!("tr-ui-flipsel-{tag}-{}-{id:?}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn editor<'h>(h: &'h mut Harness<'static, TracetiumApp>) -> &'h mut tr_edit::BoardEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(DOC).unwrap()
}

fn select(h: &mut Harness<'static, TracetiumApp>, ids: &[ObjectId]) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), ids.to_vec());
    h.run();
}

fn command(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label_contains("Move").click();
    h.run();
    h.get_by_label("Flip Selection").click();
    h.run();
}

/// Everything about the objects of a board that a flip may change, in file order.
fn picture(b: &Board) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let near = |p: Point| (p.x / 1000, p.y / 1000);
    for x in b.components().iter() {
        let at = near(x.position);
        out.push(format!(
            "{} {at:?} {:.3} {:?}",
            x.designator, x.rotation, x.side
        ));
    }
    for x in b.tracks().iter() {
        let mut ends = [near(x.start), near(x.end)];
        ends.sort_unstable();
        out.push(format!("track {:?} {ends:?}", x.layer));
    }
    for x in b.arcs().iter() {
        let turn = (x.end_angle - x.start_angle).rem_euclid(360.0);
        let from = if turn == 0.0 { 0.0 } else { x.start_angle };
        let at = near(x.center);
        out.push(format!("arc {:?} {at:?} {from:.3} {turn:.3}", x.layer));
    }
    for x in b.vias().iter() {
        out.push(format!("via {:?} {} {}", near(x.position), x.from, x.to));
    }
    for x in b.fills().iter() {
        let r = x.contour().bbox();
        out.push(format!(
            "fill {:?} {:?} {:?}",
            x.layer,
            near(r.min),
            near(r.max)
        ));
    }
    for x in b.regions().iter() {
        let r = x.shape.bbox();
        out.push(format!(
            "region {:?} {:?} {:?}",
            x.layer,
            near(r.min),
            near(r.max)
        ));
    }
    for x in b.texts().iter() {
        let at = near(x.position);
        out.push(format!(
            "text {} {:?} {at:?} {} {}",
            x.text, x.layer, x.rotation, x.mirrored
        ));
    }
    for x in b.pads().iter() {
        let at = near(x.position);
        out.push(format!(
            "pad {} {at:?} {:.3} {:?}",
            x.name, x.rotation, x.stack
        ));
    }
    out
}

#[test]
fn every_free_object_and_part_changes_the_side_and_is_saved_there() {
    let (mut h, dir) = harness("kinds");
    let ed = editor(&mut h);
    ed.edit_with("Place", free_objects);
    let saved = h.state_mut().project.as_mut().unwrap().save_board(DOC);
    saved.unwrap();
    let before = editor(&mut h).board.clone();
    let last = Layer::Copper(before.copper_count() - 1);
    let free = |c: Option<tr_model::ComponentId>| c.is_none();
    let mut ids: Vec<ObjectId> = Vec::new();
    ids.extend(before.components().iter().map(|x| ObjectId::from(x.id)));
    ids.extend(
        before
            .tracks()
            .iter()
            .filter(|x| free(x.component))
            .map(|x| ObjectId::from(x.id)),
    );
    ids.extend(
        before
            .arcs()
            .iter()
            .filter(|x| free(x.component))
            .map(|x| ObjectId::from(x.id)),
    );
    ids.extend(
        before
            .vias()
            .iter()
            .filter(|x| free(x.component))
            .map(|x| ObjectId::from(x.id)),
    );
    ids.extend(
        before
            .fills()
            .iter()
            .filter(|x| free(x.component))
            .map(|x| ObjectId::from(x.id)),
    );
    ids.extend(
        before
            .regions()
            .iter()
            .filter(|x| free(x.component))
            .map(|x| ObjectId::from(x.id)),
    );
    ids.extend(
        before
            .texts()
            .iter()
            .filter(|x| free(x.component))
            .map(|x| ObjectId::from(x.id)),
    );
    ids.extend(
        before
            .pads()
            .iter()
            .filter(|x| free(x.component))
            .map(|x| ObjectId::from(x.id)),
    );
    assert_eq!(flippable(&before, &ids).len(), ids.len());
    select(&mut h, &ids);
    command(&mut h);
    let said = format!("Flip Selection: {} objects flipped", ids.len());
    assert_eq!(h.state().messages.last(), Some(&said));
    let after = editor(&mut h).board.clone();
    for (a, b) in before.components().iter().zip(after.components().iter()) {
        assert_eq!(b.side, a.side.flip(), "{}", a.designator);
    }
    let layer = |l: Layer| if l == TOP { last } else { l };
    for (a, b) in before.fills().iter().zip(after.fills().iter()) {
        assert_eq!(b.layer, layer(a.layer));
    }
    let app = h.state_mut();
    app.project.as_mut().unwrap().save_board(DOC).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(picture(&back), picture(&after));
    // the second flip about the same middle is the way back
    let ids: Vec<ObjectId> = ids.clone();
    select(&mut h, &ids);
    command(&mut h);
    assert_eq!(picture(&editor(&mut h).board), picture(&before));
}

#[test]
fn objects_flipped_before_their_first_save_and_changed_after_the_flip_are_saved() {
    let (mut h, dir) = harness("new");
    let app = |h: &mut Harness<'static, TracetiumApp>| {
        let p = h.state_mut().project.as_mut().unwrap();
        p.save_board(DOC).unwrap();
    };
    let ids = editor(&mut h).edit_with("Place", free_objects);
    select(&mut h, &ids);
    command(&mut h);
    let want = picture(&editor(&mut h).board);
    app(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(picture(&back), want);
    // a saved track: flipped, then moved, made wider and given to a net
    let free = back.tracks().iter().rfind(|t| t.component.is_none());
    let (track, net) = (free.unwrap().id, back.nets().iter().next().unwrap().id);
    select(&mut h, &[track.into()]);
    command(&mut h);
    let ed = editor(&mut h);
    ed.move_by(&[track.into()], Point::mil(50.0, 20.0), "Move");
    ed.edit_with("Change", |b| {
        let t = b.track_mut(track).unwrap();
        (t.width, t.net) = (mil(17.0), Some(net));
    });
    let want = ed.board.track(track).unwrap().clone();
    app(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(back.track(track), Some(&want));
}

#[test]
fn a_pour_goes_to_the_other_copper_and_undo_brings_all_back_in_one_step() {
    let (mut h, _dir) = harness("pour");
    let ed = editor(&mut h);
    let id = ed.edit_with("Place", |b| {
        let corners = [
            (5000.0, 0.0),
            (5000.0, 500.0),
            (5300.0, 500.0),
            (5300.0, 0.0),
        ];
        let ring = Contour::from_points(corners.map(|(x, y)| Point::mil(x, y)));
        b.add_polygon("P1", TOP, ring, None, PourSettings::default())
    });
    let before = ed.board.clone();
    let r1 = before.component_by_designator("R1").unwrap().id;
    let depth = ed.undo_depth();
    select(&mut h, &[id.into(), r1.into()]);
    let axis = selection_axis(&before, &[id.into(), r1.into()]).unwrap();
    command(&mut h);
    let ed = editor(&mut h);
    let p = ed.board.polygon(id).unwrap();
    assert_eq!(p.layer, Layer::Copper(before.copper_count() - 1));
    let (was, is) = (before.polygon(id).unwrap().outline.bbox(), p.outline.bbox());
    assert_eq!(
        (is.min.x, is.max.x),
        (2 * axis - was.max.x, 2 * axis - was.min.x)
    );
    assert_eq!(ed.undo_depth(), depth + 1);
    assert_eq!(ed.undo_label(), Some("Flip Selection"));
    assert!(ed.undo());
    assert_eq!(ed.board.polygons(), before.polygons());
    assert_eq!(ed.board.components(), before.components());
}

#[test]
fn a_locked_part_is_asked_about_and_no_flips_nothing() {
    let (mut h, _dir) = harness("locked");
    let ed = editor(&mut h);
    let (r1, other) = {
        let mut all = ed.board.components().iter();
        let r1 = ed.board.component_by_designator("R1").unwrap().id;
        (r1, all.find(|c| c.id != r1).unwrap().id)
    };
    ed.set_component_locked(r1, true);
    let before = ed.board.clone();
    select(&mut h, &[r1.into(), other.into()]);
    const ASK: &str = "Selection includes locked items. Continue?";
    for close in ["No", "Escape"] {
        command(&mut h);
        h.get_by_label(ASK);
        if close == "No" {
            h.get_by_label("No").click();
        } else {
            h.key_press(egui::Key::Escape);
        }
        h.run();
        assert!(h.query_by_label(ASK).is_none(), "{close}");
        assert_eq!(editor(&mut h).board.components(), before.components());
    }
    command(&mut h);
    h.key_press(egui::Key::Enter);
    h.run();
    let after = &editor(&mut h).board;
    for id in [r1, other] {
        let (a, b) = (before.component(id).unwrap(), after.component(id).unwrap());
        assert_eq!((b.side, b.locked), (a.side.flip(), a.locked));
    }
}

#[test]
fn the_command_says_why_it_cannot_run() {
    let (mut h, _dir) = harness("empty");
    let depth = editor(&mut h).undo_depth();
    let ctx = h.ctx.clone();
    let item = PaletteItem::Command(PaletteCmd::FlipSelection);
    h.state_mut().run_palette(&ctx, item);
    h.run();
    let last = h.state().messages.last().cloned();
    assert_eq!(
        last.as_deref(),
        Some("Flip Selection: Select the objects first.")
    );
    assert_eq!(editor(&mut h).undo_depth(), depth);
    // a pad of a part does not leave it
    let b = editor(&mut h).board.clone();
    let pad = b.pads().iter().find(|p| p.component.is_some()).unwrap().id;
    assert!(flippable(&b, &[pad.into()]).is_empty());
    assert_eq!(
        x_of(&b, b.component_by_designator("R1").unwrap().id),
        mil(600.0)
    );
}
