//! Owner click-test #3 (2026-10-31): zoomed in, sheet entries and texts vanished because the painter culled objects
//! by their anchor point (a sheet entry's own location is not even used – it is drawn on its owner sheet symbol).
//! Here every view from 0.25× to 16× of the fit zoom, at many positions, must draw every shape that the unculled
//! painter draws inside the viewport – on a synthetic sheet.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use std::collections::HashSet;
use tr_model::sch::Sheet;
use tr_model::units::Rect as WRect;
use tr_render::sheet::{sheet_shapes, sheet_shapes_culled_by};
use tr_render::view::View;

fn key(s: &Shape) -> String {
    let r = s.visual_bounding_rect();
    let k = |v: f32| (v * 4.0).round() as i64;
    let t = match s {
        Shape::Text(t) => t.galley.text().to_string(),
        other => format!("{:?}", other).chars().take(14).collect(),
    };
    format!(
        "{t}|{}|{}|{}|{}",
        k(r.min.x),
        k(r.min.y),
        k(r.max.x),
        k(r.max.y)
    )
}

fn flat(shapes: Vec<Shape>, out: &mut Vec<Shape>) {
    for s in shapes {
        match s {
            Shape::Vec(v) => flat(v, out),
            s => out.push(s),
        }
    }
}

/// Returns (views checked, texts seen in view, missing descriptions).
fn check_sheet(sheet: &Sheet, steps: usize) -> (usize, usize, Vec<String>) {
    let ctx = Context::default();
    let mut res = (0, 0, Vec::new());
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 1000.0));
        let mut fit = View::new(screen);
        fit.fit(
            WRect::new(
                tr_model::units::Point::ORIGIN,
                tr_model::units::Point::new(sheet.width, sheet.height),
            ),
            0.02,
        );
        for zoom in [0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 8.0, 16.0] {
            for i in 0..steps {
                for j in 0..steps {
                    let mut v = fit;
                    v.scale = fit.scale * zoom;
                    let fx = (i as f64 + 0.5) / steps as f64;
                    let fy = (j as f64 + 0.5) / steps as f64;
                    v.center = (sheet.width as f64 * fx, sheet.height as f64 * fy);
                    let mut culled = Vec::new();
                    flat(sheet_shapes(&painter, &v, sheet).0, &mut culled);
                    let mut all = Vec::new();
                    flat(
                        sheet_shapes_culled_by(&painter, &v, sheet, None).0,
                        &mut all,
                    );
                    let have: HashSet<String> = culled.iter().map(key).collect();
                    res.0 += 1;
                    for s in &all {
                        if !s.visual_bounding_rect().intersects(screen) {
                            continue;
                        }
                        if matches!(s, Shape::Text(_)) {
                            res.1 += 1;
                        }
                        let k = key(s);
                        if !have.contains(&k) && res.2.len() < 20 {
                            res.2.push(format!(
                                "{} zoom {zoom} at ({fx:.2},{fy:.2}): {k}",
                                sheet.file_name
                            ));
                        }
                    }
                }
            }
        }
    });
    full.textures_delta.clear();
    res
}

fn synthetic() -> Sheet {
    let dir = std::env::temp_dir().join(format!("tr_render_cull_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Cull.SchDoc");
    // file coordinates are 10 mil units; sheet symbol 1000 × 2000 mil at (4000, 3800) mil, far from the origin, with entries on both sides, long net labels and a long port name
    let mut recs = vec![
        "|RECORD=15|Location.X=400|Location.Y=380|XSize=100|YSize=200|Color=128|AreaColor=8454016|IsSolid=T".to_string(),
        "|RECORD=32|OwnerIndex=1|Location.X=400|Location.Y=390|Text=Child_with_a_long_name".to_string(),
        "|RECORD=33|OwnerIndex=1|Location.X=400|Location.Y=170|Text=Child.SchDoc".to_string(),
    ];
    for (k, name) in [
        "SCL",
        "IN_POS",
        "ERROR",
        "LIN_TX",
        "STEP",
        "A_VERY_LONG_ENTRY_NAME",
    ]
    .iter()
    .enumerate()
    {
        let side = k % 2;
        recs.push(format!(
            "|RECORD=16|OwnerIndex=1|Side={side}|DistanceFromTop={}|Name={name}|Color=128|AreaColor=8454143|TextColor=0",
            2 + k * 2
        ));
    }
    recs.push("|RECORD=27|LocationCount=2|X1=20|Y1=30|X2=560|Y2=30|Color=8388608".into());
    recs.push(
        "|RECORD=25|Location.X=20|Location.Y=30|Text=RAW_IN_A_LONG_NET_LABEL_NAME|Color=8388608"
            .into(),
    );
    recs.push("|RECORD=25|Location.X=550|Location.Y=100|Orientation=1|Text=LIN_BUS_VERTICAL_LABEL|Color=8388608".into());
    recs.push("|RECORD=18|Location.X=20|Location.Y=80|Width=150|Height=10|Name=PORT_WITH_A_NAME|IOType=3|Color=128|AreaColor=8454143".into());
    // a gate symbol (XOR, 696 mil) far longer than its 200 mil pin
    recs.push("|RECORD=2|Location.X=100|Location.Y=300|PinLength=20|PinConglomerate=0|Electrical=4|Symbol_Inner=29".into());
    let refs: Vec<&str> = recs.iter().map(|s| s.as_str()).collect();
    tr_io_refeda::sample::write_schdoc_records(&path, &refs).unwrap();
    let mut sh = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    // small drawing area so the zoomed views cover it densely
    sh.width = tr_model::units::mil(6000.0);
    sh.height = tr_model::units::mil(4000.0);
    sh
}

#[test]
fn zooming_in_never_drops_sheet_entries_or_texts() {
    let sh = synthetic();
    let entries = sh
        .objects
        .iter()
        .filter(|o| o.kind == tr_model::sch::SchKind::SheetEntry)
        .count();
    assert_eq!(entries, 6);
    let (views, texts, missing) = check_sheet(&sh, 9);
    assert!(
        views == 8 * 81 && texts > 150,
        "views {views} texts {texts}"
    );
    assert!(
        missing.is_empty(),
        "culled although visible:\n{}",
        missing.join("\n")
    );
}

/// A directive without a name was culled by a box of 100 mil around its location, but its circle or zig-zags reach up
/// to 220 mil: it vanished at the window's edge. Every look in every orientation is drawn as long as only its far end
/// is in view.
#[test]
fn a_directive_without_a_name_stays_while_its_far_end_is_in_view() {
    use tr_model::sch::{SchId, SchKind, SchObject};
    use tr_model::units::{mil, Point};
    let mut sheet = synthetic();
    sheet.objects.truncate(1);
    let mut set = SchObject::new(SchId(1), SchKind::ParameterSet);
    set.location = Point::mil(3000.0, 2000.0);
    let mut pair = SchObject::new(SchId(2), SchKind::Parameter);
    pair.owner = Some(SchId(1));
    pair.name = "DifferentialPair".into();
    pair.hidden = true;
    sheet.objects.extend([set, pair]);
    // Style, differential pair, mils from the location to the far end
    for (style, is_pair, far) in [(0, "False", 180.0), (1, "False", 60.0), (0, "True", 210.0)] {
        for orientation in 0..4u8 {
            sheet.objects[1].style = style;
            sheet.objects[1].orientation = orientation;
            sheet.objects[2].text = is_pair.into();
            // a window of 400 x 400 mil that begins 10 mil before the far end
            let away = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)][orientation as usize];
            let c = far - 10.0 + 200.0;
            let centre = sheet.objects[1].location + Point::mil(away.0 * c, away.1 * c);
            let half = Point::new(mil(200.0), mil(200.0));
            let ctx = Context::default();
            let mut drawn = 0;
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                let painter = ui.ctx().layer_painter(LayerId::background());
                let mut v = View::new(Rect::from_min_max(Pos2::ZERO, Pos2::new(1000.0, 1000.0)));
                v.fit(WRect::new(centre - half, centre + half), 0.0);
                let (_, stats) = sheet_shapes(&painter, &v, &sheet);
                drawn = stats.directive_styles.iter().sum();
            });
            full.textures_delta.clear();
            assert_eq!(
                drawn, 1,
                "style {style} pair {is_pair} turned {orientation}"
            );
        }
    }
}
