//! IPC-2581: keep-out regions, fills and tracks drawn on the top and bottom copper layers are not exported as
//! copper – no feature of any conductor layer lies at their place – while ordinary copper next to them is.

use tr_model::{mm, Board, Contour, Layer, Point, Rect, RegionKind, Shape};
use tr_out::assembly::Variant;
use tr_out::ipc2581::{ipc2581, Ipc2581Options};

/// Distinctive coordinates (mm) so the written document can be searched for them.
const KEEP_X0: f64 = 17.3171;
const KEEP_X1: f64 = 21.3173;
const CU_X0: f64 = 27.5371;

fn board() -> Board {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(40.0, 30.0)));
    let n = b.net("GND");
    for (i, layer) in [Layer::Copper(0), Layer::Copper(1)].into_iter().enumerate() {
        let y = 5.0 + 10.0 * i as f64;
        // keep-out region
        let r = b.add_region(
            layer,
            Shape::new(Contour::rect(Rect::new(
                Point::mm(KEEP_X0, y),
                Point::mm(KEEP_X1, y + 2.0),
            ))),
            RegionKind::Copper,
            None,
        );
        b.region_mut(r).unwrap().flags.keepout = true;
        // keep-out fill
        let f = b.add_fill(
            layer,
            Point::mm(KEEP_X0, y + 3.0),
            Point::mm(KEEP_X1, y + 4.0),
            0.0,
            None,
        );
        b.fill_mut(f).unwrap().flags.keepout = true;
        // keep-out track
        let t = b.add_track(
            layer,
            Point::mm(KEEP_X0, y + 5.0),
            Point::mm(KEEP_X1, y + 5.0),
            mm(0.3),
            None,
        );
        b.track_mut(t).unwrap().flags.keepout = true;
        // ordinary copper region (control)
        b.add_region(
            layer,
            Shape::new(Contour::rect(Rect::new(
                Point::mm(CU_X0, y),
                Point::mm(CU_X0 + 3.0, y + 2.0),
            ))),
            RegionKind::Copper,
            Some(n),
        );
    }
    b.build()
}

/// `(name, layerFunction)` of every `<Layer …>` element.
fn layers(xml: &str) -> Vec<(String, String)> {
    let attr = |el: &str, a: &str| -> Option<String> {
        let k = format!(" {a}=\"");
        let s = el.find(&k)? + k.len();
        Some(el[s..s + el[s..].find('"')?].to_string())
    };
    xml.match_indices("<Layer ")
        .filter_map(|(i, _)| {
            let el = &xml[i..i + xml[i..].find('>')?];
            Some((attr(el, "name")?, attr(el, "layerFunction")?))
        })
        .collect()
}

/// Body of the `<LayerFeature layerRef="name">` element.
fn feature<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<LayerFeature layerRef=\"{name}\"");
    let s = xml.find(&open)?;
    let e = xml[s..].find("</LayerFeature>")? + s;
    Some(&xml[s..e])
}

#[test]
fn keepouts_on_outer_copper_are_not_exported_as_copper() {
    let bd = board();
    let doc = ipc2581(&bd, &Variant::default(), &Ipc2581Options::default());
    let xml = String::from_utf8_lossy(&doc.bytes).into_owned();
    let copper: Vec<String> = layers(&xml)
        .into_iter()
        .filter(|(_, f)| matches!(f.as_str(), "SIGNAL" | "CONDUCTOR" | "PLANE" | "MIXED"))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(copper.len(), 2, "conductor layers: {:?}", layers(&xml));
    for name in &copper {
        let body = feature(&xml, name).unwrap_or_else(|| panic!("no LayerFeature for {name}"));
        assert!(
            body.contains(&format!("{CU_X0}")),
            "{name}: the ordinary copper region is missing (coordinates not found)"
        );
        for k in [KEEP_X0, KEEP_X1] {
            assert!(
                !body.contains(&format!("{k}")),
                "{name}: a keep-out object is exported as copper (coordinate {k} found)"
            );
        }
    }
}
