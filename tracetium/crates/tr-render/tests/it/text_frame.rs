//! Tester issue #3 (text overflowed its box): a text frame with ClipToRect keeps its text inside – lines that do not
//! fit are cut by the frame rectangle (QUEUE Q-229: geometrically, as measured in RefEDA Kind 7; before Q-229 whole
//! rows were left out, a look the reference never shows); without ClipToRect nothing is cut. Synthetic frame, no
//! private data.
use egui::{Context, LayerId, Pos2, Rect};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::sheet_shapes;
use tr_render::view::View;

fn sheet(clip: bool) -> Sheet {
    let mut f = SchObject::new(SchId(1), SchKind::TextFrame);
    f.location = Point::new(mil(1000.0), mil(1000.0));
    f.corner = Some(Point::new(mil(2000.0), mil(1300.0)));
    f.text = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen \
              seventeen eighteen nineteen twenty"
        .into();
    f.props.set("WordWrap", "T");
    if clip {
        f.props.set("ClipToRect", "T");
    }
    Sheet {
        file_name: "F.SchDoc".into(),
        width: mil(4000.0),
        height: mil(3000.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects: vec![SchObject::new(SchId(0), SchKind::Sheet), f],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

fn clipped(sh: &Sheet) -> (usize, f32, f32) {
    let ctx = Context::default();
    let mut out = (0, 0.0, 0.0);
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 1000.0));
        let mut v = View::new(screen);
        v.fit(
            WRect::new(Point::ORIGIN, Point::new(sh.width, sh.height)),
            0.02,
        );
        let (shapes, st) = sheet_shapes(&painter, &v, sh);
        // lowest text pixel vs the frame's bottom edge on screen
        let bottom = v.to_screen(Point::new(mil(1000.0), mil(1000.0))).y;
        let text_bottom = shapes
            .iter()
            .filter_map(|s| match s {
                // the frame's rows (the border's reference-zone labels are single characters)
                egui::Shape::Text(t) if t.galley.job.text.chars().count() > 2 => {
                    Some(t.visual_bounding_rect().max.y)
                }
                // a line cut by the frame: its clipped glyph mesh (font atlas texture)
                egui::Shape::Mesh(m) if m.texture_id == egui::TextureId::default() => {
                    m.vertices.iter().map(|v| v.pos.y).reduce(f32::max)
                }
                _ => None,
            })
            .fold(0.0f32, f32::max);
        out = (st.clipped_rows, text_bottom, bottom);
    });
    // the frame's font atlas upload is not applied here (no renderer) – drop it on purpose (epaint debug assert)
    full.textures_delta.clear();
    out
}

#[test]
fn clip_to_rect_keeps_the_text_inside_the_frame() {
    let (n, text_bottom, frame_bottom) = clipped(&sheet(true));
    assert!(n > 0, "some lines do not fit and are cut by the frame");
    assert!(
        text_bottom <= frame_bottom + 1.0,
        "text ends at {text_bottom}, frame at {frame_bottom}"
    );
    let (n, text_bottom, frame_bottom) = clipped(&sheet(false));
    assert_eq!(n, 0, "without ClipToRect nothing is cut");
    assert!(
        text_bottom > frame_bottom,
        "the long text runs out of the frame"
    );
}
