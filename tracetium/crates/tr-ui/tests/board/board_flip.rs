//! The line a component is flipped about: the middle of its outline in Properties › Layer, the cursor when `L` is
//! pressed while dragging. The numbers in mil were measured in the reference tool.

use tr_edit::BoardEditor;
use tr_model::units::{file_len, set_file_unit, FILE_UNIT_KICAD, FILE_UNIT_REFEDA};
use tr_model::{mil, Board, BoardBuilder, ComponentId, Layer, PadShape, Point, Side, TextRole};
use tr_model::{Expansion, RuleKind, Scope};
use tr_ui::flip::{flip_component, flip_dragged, middle_axis};
use tr_ui::flip_selection::selection_axis;

/// Pads of 60 by 60 at 0 and 200 and a track of 20 from (300, 0) to (500, 100), turned by `deg`.
pub fn part(b: &mut BoardBuilder, name: &str, x: f64, deg: f64) -> ComponentId {
    let at = |dx: f64, dy: f64| Point::mil(x + dx, 1000.0 + dy);
    let c = b.add_component(name, "TEST", at(0.0, 0.0), 0.0, Side::Top);
    for (n, dx) in [("1", 0.0), ("2", 200.0)] {
        let shape = PadShape::rect(mil(60.0), mil(60.0));
        let pad = b.add_smd_pad(Some(c), n, at(dx, 0.0), Layer::Copper(0), shape, None);
        // the part was measured on a board whose rule grows no opening
        b.pad_mut(pad).unwrap().solder_mask = Expansion::Manual(0);
    }
    let t = b.add_track(
        Layer::Overlay(Side::Top),
        at(300.0, 0.0),
        at(500.0, 100.0),
        mil(20.0),
        None,
    );
    b.track_mut(t).unwrap().component = Some(c);
    b.rotate_component(c, at(0.0, 0.0), deg);
    c
}

pub fn x_of(b: &Board, c: ComponentId) -> i64 {
    b.component(c).unwrap().position.x
}

/// Within a thousandth of a mil.
#[track_caller]
pub fn assert_near(x: i64, want: f64) {
    assert!(
        (x - mil(want)).abs() <= mil(0.001),
        "{} is not {want}",
        x as f64 / mil(1.0) as f64
    );
}

#[test]
fn a_layer_change_mirrors_a_part_about_the_middle_of_its_outline() {
    for (x, deg, axis, after, turned) in [
        (1500.0, 0.0, 1740.0, 1980.0, 180.0),
        (4500.0, 30.0, 4687.846, 4875.692, 150.0),
    ] {
        let mut b = BoardBuilder::new(2, 0);
        let c = part(&mut b, "R1", x, deg);
        let mut ed = BoardEditor::new(b.build());
        assert_near(middle_axis(&ed.board, c).unwrap(), axis);
        let before = ed.board.clone();
        assert!(flip_component(&mut ed, c, "Flip Component"));
        let part = ed.board.component(c).unwrap();
        assert_near(part.position.x, after);
        assert_eq!((part.position.y, part.side), (mil(1000.0), Side::Bottom));
        assert!((part.rotation - turned).abs() < 1e-9);
        assert_eq!(
            part.position.x,
            file_len(part.position.x),
            "on the grid of the file"
        );
        // the outline stays where it was, so the way back leads to the same place
        let there = ed.board.clone();
        assert!(flip_component(&mut ed, c, "Flip Component"));
        assert_eq!(x_of(&ed.board, c), mil(x));
        ed.undo();
        assert_eq!(ed.board.component(c), there.component(c));
        ed.undo();
        assert_eq!(ed.board.component(c), before.component(c));
        assert_eq!(ed.board.tracks(), before.tracks());
        ed.redo();
        assert_eq!(ed.board.component(c), there.component(c));
    }
}

/// Measured: the opening of the solder mask counts where it is larger than the land, wherever its size comes from.
#[test]
fn the_solder_mask_opening_counts_in_the_middle() {
    let mut b = BoardBuilder::new(2, 0);
    let c = part(&mut b, "R1", 1000.0, 0.0);
    let pads: Vec<_> = b.board().pads().iter().map(|p| p.id).collect();
    let check = |b: &mut BoardBuilder, mask: Expansion, want: f64| {
        for i in &pads {
            b.pad_mut(*i).unwrap().solder_mask = mask;
        }
        assert_near(middle_axis(b.board(), c).unwrap(), want);
        assert_near(selection_axis(b.board(), &[c.into()]).unwrap(), want);
    };
    // the left edge is a pad, the right one a line: half of the opening shows
    check(&mut b, Expansion::Manual(mil(10.0)), 1235.0);
    check(&mut b, Expansion::Manual(0), 1240.0);
    check(&mut b, Expansion::Manual(mil(-10.0)), 1240.0);
    check(&mut b, Expansion::None, 1240.0);
    // 4 mil on a board without a rule
    check(&mut b, Expansion::FromRules, 1238.0);
    let expansion = mil(6.0);
    let kind = RuleKind::SolderMaskExpansion { expansion };
    b.add_rule("Mask", 1, Scope::All, Scope::All, kind);
    check(&mut b, Expansion::FromRules, 1237.0);
}

#[test]
fn l_while_dragging_mirrors_all_parts_about_the_cursor() {
    let mut b = BoardBuilder::new(2, 0);
    let (r1, r2) = (
        part(&mut b, "R1", 3000.0, 0.0),
        part(&mut b, "R2", 4000.0, 0.0),
    );
    let grid = tr_model::grid::BoardGrid {
        step_x: mil(5.0),
        step_y: mil(5.0),
        ..tr_model::grid::BoardGrid::default_global()
    };
    b.set_grids(vec![grid]);
    let mut ed = BoardEditor::new(b.build());
    let depth = ed.undo_depth();
    ed.drag_begin(&[r1.into(), r2.into()], "Move");
    // the parts are at 3500 and 4500 when the key is pressed, the cursor is at 3700 on the grid
    ed.drag_to(Point::mil(500.0, 0.0));
    assert!(flip_dragged(&mut ed, Some(Point::mil(3701.0, 1002.0))));
    ed.drag_end();
    assert_eq!(x_of(&ed.board, r1), mil(3900.0));
    assert_eq!(x_of(&ed.board, r2), mil(2900.0));
    assert_eq!(ed.board.component(r2).unwrap().side, Side::Bottom);
    while ed.undo_depth() > depth {
        ed.undo();
    }
    assert_eq!(
        (x_of(&ed.board, r1), x_of(&ed.board, r2)),
        (mil(3000.0), mil(4000.0))
    );
}

#[test]
fn the_outline_holds_everything_but_the_designator_and_the_comment() {
    let mut b = BoardBuilder::new(2, 0);
    let c = part(&mut b, "R1", 1000.0, 0.0);
    let mech = Layer::Mechanical(13);
    let place = |b: &mut BoardBuilder, role: TextRole| {
        let t = b.add_text(
            Layer::Overlay(Side::Top),
            Point::mil(3000.0, 1000.0),
            mil(50.0),
            "R1",
        );
        let t = b.text_mut(t).unwrap();
        (t.component, t.role) = (Some(c), role);
    };
    place(&mut b, TextRole::Designator);
    place(&mut b, TextRole::Comment);
    assert_near(middle_axis(b.board(), c).unwrap(), 1240.0);
    // only the drawn quarter of an arc counts: from the middle to the right, 40 half wide
    let a = b.add_arc(
        mech,
        Point::mil(1600.0, 1000.0),
        mil(100.0),
        0.0,
        90.0,
        mil(40.0),
        None,
    );
    b.arc_mut(a).unwrap().component = Some(c);
    // -30 to 720
    assert_near(middle_axis(b.board(), c).unwrap(), 1345.0);
    let a = b.arc_mut(a).unwrap();
    (a.start_angle, a.end_angle) = (90.0, 180.0);
    // -30 to 620
    assert_near(middle_axis(b.board(), c).unwrap(), 1295.0);
    place(&mut b, TextRole::Free);
    assert!(middle_axis(b.board(), c).unwrap() > mil(2000.0));
}

#[test]
fn a_part_with_nothing_in_it_turns_about_its_reference_point() {
    let mut b = BoardBuilder::new(2, 0);
    let c = b.add_component("R1", "TEST", Point::mil(700.0, 0.0), 0.0, Side::Top);
    assert_eq!(middle_axis(b.board(), c), Some(mil(700.0)));
    assert_eq!(middle_axis(b.board(), ComponentId(99)), None);
    let mut ed = BoardEditor::new(b.build());
    assert!(!flip_component(&mut ed, ComponentId(99), "Flip Component"));
    assert!(!flip_dragged(&mut ed, None), "nothing is dragged");
}

#[test]
fn a_flipped_part_stays_on_the_grid_of_a_kicad_file() {
    set_file_unit(FILE_UNIT_KICAD);
    let mut b = BoardBuilder::new(2, 0);
    let c = part(&mut b, "R1", 1000.0, 30.0);
    let mut ed = BoardEditor::new(b.build());
    flip_component(&mut ed, c, "Flip Component");
    set_file_unit(FILE_UNIT_REFEDA);
    assert_eq!(x_of(&ed.board, c) % FILE_UNIT_KICAD, 0);
}
