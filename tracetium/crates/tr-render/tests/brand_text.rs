//! Sheet entry names and port names use the record's own `TextColor` (View › Theme › Document Colours, default since
//! the owner's 2026-11-07 rule, and in outputs); with Document Colours off the brand text colour. Synthetic sheet, no private data.
use egui::{Color32, Context, LayerId, Pos2, Rect};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::palette::{with_document_colours, SCH_TXT};
use tr_render::sheet::sheet_shapes;
use tr_render::view::View;

const RED: u32 = 0x0000ff; // RefEDA colours are BGR: 255 = red

fn sheet() -> Sheet {
    let mut sym = SchObject::new(SchId(1), SchKind::SheetSymbol);
    sym.location = Point::new(mil(1000.0), mil(2000.0));
    sym.corner = Some(Point::new(mil(2000.0), mil(1000.0)));
    let mut e = SchObject::new(SchId(2), SchKind::SheetEntry);
    e.owner = Some(SchId(1));
    e.name = "ENTRY_A".into();
    e.radius = mil(300.0);
    e.props.set("TextColor", RED.to_string());
    let mut port = SchObject::new(SchId(3), SchKind::Port);
    port.location = Point::new(mil(2500.0), mil(1500.0));
    port.name = "PORT_B".into();
    port.props.set("TextColor", RED.to_string());
    Sheet {
        file_name: "B.SchDoc".into(),
        width: mil(4000.0),
        height: mil(3000.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects: vec![SchObject::new(SchId(0), SchKind::Sheet), sym, e, port],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

/// Colour of the text shape that shows `name`.
fn text_colours(sh: &Sheet) -> Vec<(String, Color32)> {
    let ctx = Context::default();
    let mut out = vec![];
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 1000.0));
        let mut v = View::new(screen);
        v.fit(
            WRect::new(Point::ORIGIN, Point::new(sh.width, sh.height)),
            0.02,
        );
        let (shapes, _) = sheet_shapes(&painter, &v, sh);
        for s in shapes {
            if let egui::Shape::Text(t) = s {
                let c = t.galley.job.sections.first().map(|x| x.format.color);
                out.push((t.galley.job.text.clone(), c.unwrap_or(t.fallback_color)));
            }
        }
    });
    full.textures_delta.clear();
    out
}

fn colour_of(v: &[(String, Color32)], name: &str) -> Color32 {
    v.iter()
        .find(|(t, _)| t == name)
        .unwrap_or_else(|| panic!("{name} not drawn: {v:?}"))
        .1
}

#[test]
fn entry_and_port_names_take_the_brand_text_colour() {
    let sh = sheet();
    // owner 2026-11-07: documents in their own colours by default – the record's TextColor
    let def = text_colours(&sh);
    assert_eq!(colour_of(&def, "ENTRY_A"), Color32::from_rgb(255, 0, 0));
    assert_eq!(colour_of(&def, "PORT_B"), Color32::from_rgb(255, 0, 0));
    // View › Theme › Document Colours off: the brand text colour
    tr_render::palette::set_document_colours(false);
    let brand = text_colours(&sh);
    tr_render::palette::set_document_colours(true);
    assert_eq!(colour_of(&brand, "ENTRY_A"), SCH_TXT);
    assert_eq!(colour_of(&brand, "PORT_B"), SCH_TXT);
    let doc = with_document_colours(|| text_colours(&sh));
    assert_eq!(colour_of(&doc, "ENTRY_A"), Color32::from_rgb(255, 0, 0));
    assert_eq!(colour_of(&doc, "PORT_B"), Color32::from_rgb(255, 0, 0));
}
