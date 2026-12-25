//! QUEUE Q-495: after an edit the scene takes the copper areas that stayed as they were from the scene before it. It
//! must be the scene built from nothing, whatever the step was.
use tr_model::units::{mil, Point, Rect};
use tr_model::{BoardBuilder, Contour, Layer, PolygonId, Shape, Side};
use tr_render::board::{build_scene_ghosted, BoardScene, LayerMesh};
use tr_ui::pour_edit::repour_in;
use tr_ui::project::LoadedBoard;
use tr_ui::TracetiumApp;

const PCB: &str = "Demo.PcbDoc";

/// Everything of a scene that is drawn, in the drawing order.
fn drawn(scene: &BoardScene, ghosts: &[LayerMesh]) -> Vec<String> {
    let mesh = |m: &LayerMesh| {
        format!(
            "{:?} {:?} {:?} {:?} {:?}",
            m.layer, m.kind, m.color, m.pos, m.idx
        )
    };
    let all = scene.layers.iter().chain([&scene.holes]).chain(ghosts);
    let rest = format!(
        "{:?} {:?} {:?} {:?} {} {}",
        scene.placeholders,
        scene.bodies,
        scene.outline,
        scene.texts,
        scene.primitives,
        scene.copper_count
    );
    all.map(mesh).chain([rest]).collect()
}

fn check(lb: &mut LoadedBoard, step: &str) {
    lb.refresh();
    let (scene, ghosts) = build_scene_ghosted(lb.board(), &lb.ghost);
    let same = drawn(&lb.scene, &lb.ghost_meshes) == drawn(&scene, &ghosts);
    assert!(
        same,
        "{step}: another scene than the one built from nothing"
    );
}

/// Two pours over each other with a hole in each, on both sides of the board; the second one of the top is small.
fn add_pours(b: &mut BoardBuilder) -> Vec<PolygonId> {
    let area = |x0: f64, y0: f64, x1: f64, y1: f64| {
        let p = |x, y| Point::new(mil(x), mil(y));
        Contour::rect(Rect::new(p(x0, y0), p(x1, y1)))
    };
    let mut ids = Vec::new();
    for (layer, d) in [(0, 0.0), (1, 0.0), (0, 500.0)] {
        let outline = area(3000.0 + d, 0.0, 3400.0 + d, 400.0);
        let id = b.add_polygon(
            "Test",
            Layer::Copper(layer),
            outline.clone(),
            None,
            Default::default(),
        );
        let mut copper = Shape::new(outline);
        copper.holes = vec![area(3100.0 + d, 100.0, 3200.0 + d, 200.0)];
        b.polygon_mut(id).unwrap().fill = Some(vec![copper]);
        ids.push(id);
    }
    ids
}

#[test]
fn the_scene_after_any_step_is_the_one_built_from_nothing() {
    let dir = std::env::temp_dir().join(format!("tr-ui-scenerebuild-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(PCB);
    let boards = &mut app.project.as_mut().unwrap().boards;
    let lb = boards.get_mut(PCB).unwrap().as_mut().unwrap();
    check(lb, "opened");
    let own = lb.board().polygons().iter().next().unwrap().id;
    let ids = lb.ed.edit_with("add", add_pours);
    check(lb, "pours added");

    let part = lb.board().components().iter().next().unwrap().id;
    let by = Point::new(mil(40.0), mil(25.0));
    type Step = (&'static str, Box<dyn Fn(&mut BoardBuilder)>);
    let (a, b, c) = (ids[0], ids[1], ids[2]);
    let hole = move |b: &mut BoardBuilder| {
        let fill = b.polygon_mut(a).unwrap().fill.as_mut().unwrap();
        let first = &mut fill[0].holes[0];
        *first = Contour::circle(first.bbox().center(), mil(30.0));
    };
    let steps: Vec<Step> = vec![
        (
            "part moved",
            Box::new(move |e| {
                let _ = e.translate(part, by);
            }),
        ),
        ("another hole", Box::new(hole)),
        (
            "poured again",
            Box::new(move |e| {
                let _ = repour_in(e, &[own]);
            }),
        ),
        (
            "to the other side",
            Box::new(move |e| e.polygon_mut(a).unwrap().layer = Layer::Copper(1)),
        ),
        (
            "to a layer without copper",
            Box::new(move |e| e.polygon_mut(c).unwrap().layer = Layer::Overlay(Side::Top)),
        ),
        (
            "without its copper",
            Box::new(move |e| e.polygon_mut(b).unwrap().fill = None),
        ),
        (
            "all poured",
            Box::new(move |e| {
                let _ = repour_in(e, &[own, a, b, c]);
            }),
        ),
        (
            "pour moved",
            Box::new(move |e| {
                let _ = e.translate(c, by);
            }),
        ),
        (
            "pour deleted",
            Box::new(move |e| {
                let _ = e.remove(a);
            }),
        ),
    ];
    for (name, f) in &steps {
        lb.ed.edit_with(name, |e| f(e));
        check(lb, name);
        assert!(lb.ed.undo());
        check(lb, &format!("{name}, undone"));
        assert!(lb.ed.redo());
        check(lb, &format!("{name}, redone"));
    }
    let mut back = 0;
    while lb.ed.undo() {
        check(lb, "undone one by one");
        back += 1;
    }
    assert_eq!(back, steps.len() + 1);
    while lb.ed.redo() {
        check(lb, "redone one by one");
    }

    // a pour drawn faded, an edit meanwhile, and back
    while lb.ed.undo_depth() > 1 {
        lb.ed.undo();
    }
    lb.set_ghost(vec![a, b]);
    check(lb, "two pours faded");
    assert_eq!(lb.ghost_meshes.len(), 2);
    lb.ed.edit_with("moved", |e| e.translate(part, by));
    check(lb, "an edit while they are faded");
    lb.set_ghost(vec![b]);
    check(lb, "one of them back");
    lb.set_ghost(Vec::new());
    check(lb, "both back");
    let _ = std::fs::remove_dir_all(&dir);
}
