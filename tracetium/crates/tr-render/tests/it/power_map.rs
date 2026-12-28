//! Power map (`docs/pdn-ui.md` M2-M6, A1, A2) at the level of the scene. Synthetic fields with known values.
use egui::{Align2, Color32, Context, LayerId, Pos2, Rect, Shape};
use std::collections::BTreeSet;
use tr_model::layer::Layer;
use tr_model::units::{mm, Point as WPoint, Rect as WRect};
use tr_model::BoardBuilder;
use tr_pdn::{
    Barrel, BarrelResult, CopperLayer, DcProblem, DcResult, Device, DeviceId, DeviceKind,
    DeviceTerminal, LayerField, LayerIndex, Limits, Location, Material, MeshSettings, NetCopper,
    NetKey, PinRef, PinResult, Point, RailReference, RailResult, RailRole,
};
use tr_render::board::{build_scene, mask_grey};
use tr_render::palette::PDN_SCALE;
use tr_render::power_map::{
    paint_board_with_map, paint_map, paint_scale, MapKind, MapLayers, MapOptions, MapPaintStats,
    MapRange, PowerMapError, PowerScene, ViaFlow, ARROW_CELL,
};
use tr_render::view::View;

const TOP: LayerIndex = LayerIndex(0);
const BOTTOM: LayerIndex = LayerIndex(1);

fn key(n: &str) -> NetKey {
    NetKey(n.into())
}

/// A 40 mm x 2 mm strip of `n` x 2 triangles with its left end at `(x0, y0)` mm. `volts` gives the voltage at a
/// distance along the strip (0..=1), the current runs to the right with `density` A/m².
fn strip(
    net: &str,
    layer: LayerIndex,
    (x0, y0): (f64, f64),
    n: u32,
    volts: impl Fn(f64) -> f64,
    density: f64,
) -> LayerField {
    let (mut nodes, mut voltage, mut triangles) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..=n {
        let t = f64::from(i) / f64::from(n);
        for y in [y0, y0 + 2.0] {
            nodes.push(Point::new((x0 + 40.0 * t) * 1e-3, y * 1e-3));
            voltage.push(volts(t));
        }
        if i < n {
            let a = 2 * i;
            triangles.push([a, a + 2, a + 3]);
            triangles.push([a, a + 3, a + 1]);
        }
    }
    LayerField {
        net: key(net),
        layer,
        nodes,
        current_density: vec![[density, 0.0]; triangles.len()],
        triangles,
        voltage,
    }
}

fn terminal(net: &str, component: &str, pin: &str) -> DeviceTerminal {
    DeviceTerminal {
        net: key(net),
        pins: vec![PinRef::new(component, pin)],
    }
}

fn pin(net: &str, component: &str, pin: &str, voltage: f64, current: f64) -> PinResult {
    PinResult {
        pin: PinRef::new(component, pin),
        net: key(net),
        voltage,
        current,
    }
}

fn copper(net: &str, vias: &[&str]) -> NetCopper {
    let barrels = vias.iter().enumerate().map(|(i, id)| Barrel {
        id: (*id).into(),
        at: Point::new(5e-3 + 10e-3 * i as f64, 6e-3),
        drill_m: 0.3e-3,
        plating_m: 25e-6,
        from: TOP,
        to: BOTTOM,
    });
    NetCopper {
        net: key(net),
        areas: Vec::new(),
        barrels: barrels.collect(),
        terminals: Vec::new(),
    }
}

fn barrel(id: &str, current: f64, voltage_drop: f64) -> BarrelResult {
    BarrelResult {
        id: id.into(),
        net: key("P3V3"),
        current,
        voltage_drop,
    }
}

/// A rail of the 3.3 V source J1, whose return pin is at 0 V; `nominal` 0 = its return net.
fn rail(net: &str, nominal: f64, drop: f64, layer: LayerIndex, (x, y): (f64, f64)) -> RailResult {
    let from = RailReference {
        device: DeviceId("J1".into()),
        terminal: terminal("GND", "J1", "2"),
        voltage: 0.0,
        target: nominal,
        role: match nominal == 0.0 {
            true => RailRole::Return,
            false => RailRole::Output,
        },
    };
    RailResult {
        net: key(net),
        nominal,
        worst_drop: drop,
        worst_at: Location {
            net: key(net),
            layer,
            at: Point::new(x, y),
        },
        copper_power: 0.0,
        limit_basis: 3.3,
        measured_from: vec![from],
    }
}

/// 3.3 V from J1 to U1: P3V3 on the top (3.3 → 3.2 V, 20 A/mm²) and a second piece on the bottom (3.2 → 3.1 V),
/// GND on the bottom (0.05 → 0 V towards J1). Limits: 5 % = 165 mV, 30 A/mm², 0.8 A.
fn case() -> (DcProblem, DcResult) {
    let layer = |index, z_m| CopperLayer {
        index,
        thickness_m: 35e-6,
        z_m,
    };
    let problem = DcProblem {
        layers: vec![layer(TOP, 1.5e-3), layer(BOTTOM, 0.0)],
        nets: vec![copper("P3V3", &["V1", "V2", "V3"]), copper("GND", &[])],
        devices: vec![
            Device {
                id: DeviceId("J1".into()),
                kind: DeviceKind::VoltageSource {
                    v: 3.3,
                    r_out: 0.0,
                    pos: terminal("P3V3", "J1", "1"),
                    neg: terminal("GND", "J1", "2"),
                },
            },
            Device {
                id: DeviceId("U1".into()),
                kind: DeviceKind::CurrentSink {
                    i: 1.4,
                    pos: terminal("P3V3", "U1", "1"),
                    neg: terminal("GND", "U1", "2"),
                },
            },
        ],
        material: Material::annealed_copper(20.0),
        mesh: MeshSettings {
            max_edge_m: 1e-3,
            min_edge_m: 1e-4,
        },
        limits: Limits {
            max_drop_fraction: Some(0.05),
            max_current_density: Some(30e6),
            max_barrel_current: Some(0.8),
        },
    };
    let result = DcResult {
        fields: vec![
            strip("P3V3", TOP, (0.0, 0.0), 40, |t| 3.3 - 0.1 * t, 20e6),
            strip("P3V3", BOTTOM, (0.0, 0.0), 39, |t| 3.2 - 0.1 * t, 20e6),
            strip("GND", BOTTOM, (0.0, 10.0), 40, |t| 0.05 * t, 5e6),
        ],
        pins: vec![
            pin("P3V3", "J1", "1", 3.3, -1.4),
            pin("GND", "J1", "2", 0.0, 1.4),
            pin("P3V3", "U1", "1", 3.1, 1.4),
            pin("GND", "U1", "2", 0.05, -1.4),
        ],
        barrels: vec![
            barrel("V1", 0.35, 0.4e-3),
            barrel("V2", 1.2, -1.5e-3),
            barrel("V3", 0.0, 0.0),
        ],
        rails: vec![
            rail("P3V3", 3.3, 0.2, BOTTOM, (40e-3, 0.0)),
            rail("GND", 0.0, 0.05, BOTTOM, (40e-3, 10e-3)),
        ],
        violations: Vec::new(),
        assumptions: Vec::new(),
        residual: 0.0,
    };
    (problem, result)
}

fn scene(kind: MapKind, layers: MapLayers) -> PowerScene {
    let (p, r) = case();
    PowerScene::build(&p, &r, &MapOptions::new(kind, layers)).unwrap()
}

/// The strips fitted into a window of 900 x 500 points, zoomed by `zoom`.
fn view(zoom: f64) -> View {
    let mut v = View::new(Rect::from_min_size(
        Pos2::new(30.0, 20.0),
        egui::vec2(900.0, 500.0),
    ));
    v.fit(
        WRect::new(WPoint::mm(0.0, 0.0), WPoint::mm(40.0, 12.0)),
        0.02,
    );
    v.scale *= zoom;
    v
}

/// The shapes `f` paints.
fn painted<R>(mut f: impl FnMut(&egui::Painter) -> R) -> (Vec<Shape>, R) {
    let ctx = Context::default();
    let mut out = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        out = Some(f(&ui.ctx().layer_painter(LayerId::background())));
    });
    full.textures_delta.clear();
    let shapes = full.shapes.into_iter().map(|s| s.shape).collect();
    (shapes, out.unwrap())
}

fn luminance(c: Color32) -> f64 {
    0.2126 * f64::from(c.r()) + 0.7152 * f64::from(c.g()) + 0.0722 * f64::from(c.b())
}

// ---- M2: layers and dimming

#[test]
fn a_map_of_one_layer_holds_only_the_copper_of_that_layer() {
    let top = scene(MapKind::Voltage, MapLayers::One(TOP));
    assert_eq!(top.meshes.len(), 1);
    assert_eq!(
        (&top.meshes[0].net, top.meshes[0].layer),
        (&key("P3V3"), TOP)
    );
    let bottom = scene(MapKind::Voltage, MapLayers::One(BOTTOM));
    assert_eq!(bottom.meshes.len(), 2);
    assert!(bottom.meshes.iter().all(|m| m.layer == BOTTOM));
    assert!(scene(MapKind::Voltage, MapLayers::One(LayerIndex(7)))
        .meshes
        .is_empty());
}

#[test]
fn a_map_of_all_layers_draws_the_top_copper_last() {
    let all = scene(MapKind::Drop, MapLayers::All);
    let order: Vec<u32> = all.meshes.iter().map(|m| m.layer.0).collect();
    assert_eq!(order, [1, 1, 0]);
}

#[test]
fn map_copper_lies_where_the_board_copper_lies() {
    let top = scene(MapKind::Voltage, MapLayers::One(TOP));
    let last = top.meshes[0].pos.last().unwrap();
    assert!((last[0] - mm(40.0) as f64).abs() < 1.0 && (last[1] - mm(2.0) as f64).abs() < 1.0);
}

#[test]
fn the_board_under_the_map_is_one_grey() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline_rect(WRect::new(WPoint::mm(0.0, 0.0), WPoint::mm(40.0, 12.0)));
    for (i, y) in [(0, 5.0), (1, 8.0)] {
        let (from, to) = (WPoint::mm(1.0, y), WPoint::mm(30.0, y));
        b.add_track(Layer::Copper(i), from, to, mm(0.5), None);
    }
    let board = build_scene(&b.build());
    let map = scene(MapKind::Voltage, MapLayers::One(TOP));
    let (shapes, _) = painted(|p| {
        let current = Some(Layer::Copper(0));
        paint_board_with_map(p, &view(1.0), &board, &|_| true, current, &map, false)
    });
    let meshes: Vec<_> = shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Mesh(m) => Some(m),
            _ => None,
        })
        .collect();
    let (map_mesh, under) = meshes.split_last().unwrap();
    assert_eq!(map_mesh.indices.len(), 80 * 3, "the map is on top");
    assert_eq!(under.len(), 2, "one mesh per track layer");
    let grey = mask_grey(0.8);
    assert!(under
        .iter()
        .all(|m| m.vertices.iter().all(|v| v.color == grey)));
}

#[test]
fn chosen_nets_leave_the_others_out_of_map_and_scale() {
    let (p, r) = case();
    let mut o = MapOptions::new(MapKind::Voltage, MapLayers::All);
    o.nets = Some(BTreeSet::from([key("P3V3")]));
    let s = PowerScene::build(&p, &r, &o).unwrap();
    assert!(s.meshes.iter().all(|m| m.net == key("P3V3")));
    assert!((s.scale.low - 3.1).abs() < 1e-9 && (s.scale.high - 3.3).abs() < 1e-9);
}

// ---- M3: scale

#[test]
fn the_five_labels_span_the_range_with_its_unit() {
    let s = scene(MapKind::CurrentDensity, MapLayers::One(TOP)).scale;
    assert_eq!((s.title, s.unit), ("Current density", "A/mm²"));
    assert_eq!(s.labels(), ["0.00", "5.00", "10.00", "15.00", "20.00"]);
    let s = scene(MapKind::Drop, MapLayers::One(TOP)).scale;
    assert_eq!((s.title, s.unit), ("Voltage drop", "mV"));
    assert_eq!(s.labels(), ["0.0", "50.0", "100.0", "150.0", "200.0"]);
    let s = scene(MapKind::Voltage, MapLayers::One(TOP)).scale;
    assert_eq!((s.title, s.unit), ("Voltage", "V"));
    assert_eq!(s.labels(), ["0.000", "0.825", "1.650", "2.475", "3.300"]);
}

#[test]
fn the_automatic_range_is_the_same_on_every_layer() {
    for kind in [MapKind::Voltage, MapKind::Drop, MapKind::CurrentDensity] {
        let of = |l| scene(kind, l).scale;
        assert_eq!(of(MapLayers::One(TOP)), of(MapLayers::One(BOTTOM)));
        assert_eq!(of(MapLayers::One(TOP)), of(MapLayers::All));
    }
}

#[test]
fn a_fixed_range_survives_a_new_result() {
    let (p, mut r) = case();
    let mut o = MapOptions::new(MapKind::CurrentDensity, MapLayers::One(TOP));
    o.range = MapRange::fixed(0.0, 40e6).unwrap();
    let before = PowerScene::build(&p, &r, &o).unwrap();
    for j in &mut r.fields[0].current_density {
        j[0] *= 3.0;
    }
    let after = PowerScene::build(&p, &r, &o).unwrap();
    assert_eq!(before.scale, after.scale);
    assert_eq!(
        after.scale.labels(),
        ["0.0", "10.0", "20.0", "30.0", "40.0"]
    );
    assert_eq!(after.meshes[0].colors[0], PDN_SCALE[4], "above the range");
}

#[test]
fn an_impossible_fixed_range_is_refused() {
    for (low, high) in [
        (1.0, 1.0),
        (2.0, 1.0),
        (f64::NAN, 1.0),
        (0.0, f64::INFINITY),
    ] {
        assert_eq!(MapRange::fixed(low, high), None);
    }
}

#[test]
fn a_result_without_differences_still_has_a_readable_scale() {
    let (p, mut r) = case();
    r.fields = vec![strip("P3V3", TOP, (0.0, 0.0), 4, |_| 3.3, 0.0)];
    for kind in [MapKind::Voltage, MapKind::Drop, MapKind::CurrentDensity] {
        let o = MapOptions::new(kind, MapLayers::All);
        let s = PowerScene::build(&p, &r, &o).unwrap().scale;
        let labels: BTreeSet<String> = s.labels().into();
        assert_eq!(labels.len(), 5, "{kind:?}: {labels:?}");
    }
}

#[test]
fn the_scale_is_painted_inside_the_window_with_labels_and_limit() {
    let (p, r) = case();
    let mut o = MapOptions::new(MapKind::CurrentDensity, MapLayers::One(TOP));
    o.limit_is_estimate = true;
    let map = PowerScene::build(&p, &r, &o).unwrap();
    let window = view(1.0).screen;
    for corner in [Align2::LEFT_BOTTOM, Align2::RIGHT_TOP] {
        let (shapes, frame) = painted(|p| paint_scale(p, window, corner, &map));
        assert!(window.contains_rect(frame));
        let texts: Vec<String> = shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Text(t) => {
                    assert!(frame.contains_rect(t.galley.rect.translate(t.pos.to_vec2())));
                    Some(t.galley.text().to_string())
                }
                _ => None,
            })
            .collect();
        assert_eq!(texts[0], "Current density (A/mm²)");
        assert_eq!(texts[1..6], map.scale.labels());
        assert_eq!(texts[6..], ["Over 30 A/mm² (estimate)"]);
    }
}

// ---- M4: order of the colours, hatch above the limit

#[test]
fn colours_get_lighter_with_the_value() {
    let s = scene(MapKind::Voltage, MapLayers::All).scale;
    let steps = s.steps();
    for (v, c) in steps.iter().zip(PDN_SCALE) {
        assert_eq!(s.color(*v), c);
    }
    let l: Vec<f64> = (0..=100)
        .map(|i| luminance(s.color(s.low + (s.high - s.low) * f64::from(i) / 100.0)))
        .collect();
    assert!(l.windows(2).all(|w| w[1] >= w[0] - 1.0), "{l:?}");
    assert!(steps
        .windows(2)
        .all(|w| luminance(s.color(w[1])) > luminance(s.color(w[0])) + 10.0));
}

#[test]
fn exactly_the_triangles_above_the_density_limit_are_hatched() {
    let (p, mut r) = case();
    r.fields[0].current_density[10] = [0.0, -31e6];
    r.fields[0].current_density[11] = [30e6, 0.0]; // at the limit is allowed
    r.fields[0].current_density[50] = [25e6, 25e6]; // each part below, the amount above
    let o = MapOptions::new(MapKind::CurrentDensity, MapLayers::One(TOP));
    let map = PowerScene::build(&p, &r, &o).unwrap();
    let marked: Vec<usize> = (0..80).filter(|i| map.meshes[0].above_limit[*i]).collect();
    assert_eq!(marked, [10, 50]);
    assert_eq!(
        map.meshes[0].limit_border.len(),
        6,
        "two separate triangles"
    );
    let (_, st) = painted(|p| paint_map(p, &view(1.0), &map, false));
    assert_eq!((st.triangles, st.hatched), (80, 2));
}

#[test]
fn hatch_lines_stay_inside_the_copper_above_the_limit() {
    let (p, mut r) = case();
    for j in &mut r.fields[0].current_density[20..40] {
        j[0] = 40e6; // from 10 mm to 20 mm
    }
    let o = MapOptions::new(MapKind::CurrentDensity, MapLayers::One(TOP));
    let map = PowerScene::build(&p, &r, &o).unwrap();
    for zoom in [0.05, 1.0, 3.0] {
        let mut v = view(zoom);
        v.center = (mm(15.0) as f64, mm(1.0) as f64);
        let (shapes, _) = painted(|p| paint_map(p, &v, &map, false));
        let meshes: Vec<_> = shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Mesh(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(meshes.len(), 2, "copper and its hatch at zoom {zoom}");
        let area = Rect::from_two_pos(
            v.to_screen(WPoint::mm(10.0, 0.0)),
            v.to_screen(WPoint::mm(20.0, 2.0)),
        )
        .expand(1.5);
        assert!(meshes[1].vertices.iter().all(|x| area.contains(x.pos)));
    }
}

#[test]
fn without_a_limit_nothing_is_hatched_and_the_scale_names_none() {
    let (mut p, r) = case();
    p.limits = Limits::default();
    for kind in [MapKind::Voltage, MapKind::Drop, MapKind::CurrentDensity] {
        let map = PowerScene::build(&p, &r, &MapOptions::new(kind, MapLayers::All)).unwrap();
        assert!(map.meshes.iter().all(|m| !m.above_limit.contains(&true)));
        assert_eq!(map.scale.limit_text, None);
        assert!(map.vias.iter().all(|v| v.over.is_none()));
    }
}

#[test]
fn copper_beyond_the_allowed_drop_is_hatched_in_both_voltage_maps() {
    // 5 % of 3.3 V = 165 mV: reached on the bottom at 65 % of the length
    for kind in [MapKind::Voltage, MapKind::Drop] {
        let map = scene(kind, MapLayers::All);
        assert_eq!(map.scale.limit_text.as_deref(), Some("Drop over 5 %"));
        for m in &map.meshes {
            let first = m.above_limit.iter().position(|a| *a);
            if m.net == key("P3V3") && m.layer == BOTTOM {
                assert_eq!(
                    first,
                    Some(50),
                    "the piece from 25/39 to 26/39 of the length"
                );
                assert!(m.above_limit[50..].iter().all(|a| *a));
            } else {
                assert_eq!(first, None, "{:?} {:?}", m.net, m.layer);
            }
        }
    }
}

// ---- M5: interpolation

#[test]
fn voltage_has_one_colour_per_node_and_density_one_per_triangle() {
    let (p, mut r) = case();
    for (i, j) in r.fields[0].current_density.iter_mut().enumerate() {
        j[0] = 1e5 * i as f64;
    }
    let build = |kind| {
        let o = MapOptions::new(kind, MapLayers::One(TOP));
        PowerScene::build(&p, &r, &o).unwrap()
    };
    let v = build(MapKind::Voltage);
    let m = &v.meshes[0];
    assert_eq!(m.values, r.fields[0].voltage);
    assert_eq!(m.triangles, r.fields[0].triangles);
    for (value, color) in m.values.iter().zip(&m.colors) {
        assert_eq!(*color, v.scale.color(*value));
    }
    let d = build(MapKind::CurrentDensity);
    let m = &d.meshes[0];
    for (i, t) in m.triangles.iter().enumerate() {
        let want = d.scale.color(1e5 * i as f64);
        assert_eq!(t.map(|k| m.colors[k as usize]), [want; 3]);
        // the corners stay in place although neighbours of one colour share them
        let nodes = r.fields[0].triangles[i].map(|k| r.fields[0].nodes[k as usize]);
        for (k, node) in t.iter().zip(nodes) {
            let at = m.pos[*k as usize];
            assert!((at[0] - node.x * 1e11).abs() < 1.0 && (at[1] - node.y * 1e11).abs() < 1.0);
        }
    }
}

// ---- drop reference

#[test]
fn the_drop_counts_from_the_source_and_on_the_return_net_from_its_pin() {
    let map = scene(MapKind::Drop, MapLayers::All);
    let range = |net: &str, layer| {
        let m = map
            .meshes
            .iter()
            .find(|m| m.net == key(net) && m.layer == layer)
            .unwrap();
        (m.values[0], *m.values.last().unwrap())
    };
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9;
    assert!(near(range("P3V3", TOP), (0.0, 0.1)));
    assert!(near(range("P3V3", BOTTOM), (0.1, 0.2)));
    assert!(near(range("GND", BOTTOM), (0.0, 0.05)));
}

#[test]
fn a_shift_of_all_voltages_does_not_change_the_drop() {
    let (p, mut r) = case();
    let o = MapOptions::new(MapKind::Drop, MapLayers::All);
    let before = PowerScene::build(&p, &r, &o).unwrap();
    for v in r.fields.iter_mut().flat_map(|f| &mut f.voltage) {
        *v -= 3.3;
    }
    for x in &mut r.pins {
        x.voltage -= 3.3;
    }
    for x in r.rails.iter_mut().flat_map(|r| &mut r.measured_from) {
        x.voltage -= 3.3;
    }
    let after = PowerScene::build(&p, &r, &o).unwrap();
    for (a, b) in before.meshes.iter().zip(&after.meshes) {
        assert_eq!(a.above_limit, b.above_limit);
        assert!(a
            .values
            .iter()
            .zip(&b.values)
            .all(|(x, y)| (x - y).abs() < 1e-9));
    }
}

#[test]
fn the_largest_drop_of_the_map_is_the_worst_drop_of_the_rail() {
    let (p, r) = case();
    for (i, net) in ["P3V3", "GND"].into_iter().enumerate() {
        let mut o = MapOptions::new(MapKind::Drop, MapLayers::All);
        o.nets = Some(BTreeSet::from([key(net)]));
        let peak = PowerScene::build(&p, &r, &o).unwrap().peak.unwrap();
        assert!((peak - r.rails[i].worst_drop).abs() < 1e-9, "{net}: {peak}");
    }
}

#[test]
fn a_negative_rail_loses_voltage_towards_zero() {
    let (mut p, mut r) = case();
    if let DeviceKind::VoltageSource { v, .. } = &mut p.devices[0].kind {
        *v = -3.3;
    }
    for v in &mut r.fields.iter_mut().flat_map(|f| &mut f.voltage) {
        *v = -*v;
    }
    for x in &mut r.pins {
        x.voltage = -x.voltage;
    }
    r.rails[0].nominal = -3.3;
    r.rails[0].measured_from[0].target = -3.3;
    let negative = PowerScene::build(&p, &r, &MapOptions::new(MapKind::Drop, MapLayers::All));
    let positive = scene(MapKind::Drop, MapLayers::All);
    for (a, b) in negative.unwrap().meshes.iter().zip(&positive.meshes) {
        assert_eq!(a.above_limit, b.above_limit);
        assert!(a
            .values
            .iter()
            .zip(&b.values)
            .all(|(x, y)| (x - y).abs() < 1e-9));
    }
}

#[test]
fn the_return_net_has_the_limit_of_its_source() {
    let (mut p, r) = case();
    p.limits.max_drop_fraction = Some(0.01); // 33 mV of the 50 mV on GND: reached at 66 % of the length
    let o = MapOptions::new(MapKind::Drop, MapLayers::All);
    let map = PowerScene::build(&p, &r, &o).unwrap();
    let ground = map.meshes.iter().find(|m| m.net == key("GND")).unwrap();
    let first = ground.above_limit.iter().position(|a| *a);
    assert_eq!(
        first,
        Some(52),
        "the piece from 26/40 to 27/40 of the length"
    );
}

#[test]
fn a_net_that_is_no_rail_counts_from_where_the_current_enters_and_has_no_limit() {
    let (p, mut r) = case();
    r.fields = vec![strip("AVDD", TOP, (0.0, 0.0), 4, |t| 3.2 - 0.2 * t, 1e6)];
    let o = MapOptions::new(MapKind::Drop, MapLayers::All);
    let none = PowerScene::build(&p, &r, &o).unwrap();
    assert!(none.meshes.is_empty());
    assert_eq!(none.without_reference, [key("AVDD")], "left out, but named");
    r.pins.push(pin("AVDD", "R1", "2", 3.2, -0.1));
    r.pins.push(pin("AVDD", "U2", "1", 3.0, 0.1));
    let map = PowerScene::build(&p, &r, &o).unwrap();
    assert!(map.without_reference.is_empty());
    assert!((map.scale.high - 0.2).abs() < 1e-9);
    assert!(!map.meshes[0].above_limit.contains(&true));
    // behind a series part it is a rail: the loss before the net counts as well
    r.rails.push(rail("AVDD", 3.3, 0.3, TOP, (40e-3, 0.0)));
    let map = PowerScene::build(&p, &r, &o).unwrap();
    assert!((map.meshes[0].values[0] - 0.1).abs() < 1e-9);
    assert!((map.scale.high - 0.3).abs() < 1e-9);
    assert!(map.meshes[0].above_limit.contains(&true));
}

// ---- M6: peaks

#[test]
fn one_extreme_triangle_does_not_change_the_scale() {
    let (p, mut r) = case();
    let o = MapOptions::new(MapKind::CurrentDensity, MapLayers::One(TOP));
    let before = PowerScene::build(&p, &r, &o).unwrap();
    r.fields[0].current_density[7] = [900e6, 0.0];
    let after = PowerScene::build(&p, &r, &o).unwrap();
    assert_eq!(before.scale, after.scale);
    assert_eq!(after.peak, Some(900e6), "the true maximum stays available");
    assert_eq!(
        after.meshes[0].colors[after.meshes[0].triangles[7][0] as usize],
        PDN_SCALE[4]
    );
}

#[test]
fn a_finer_mesh_around_a_corner_does_not_change_the_scale() {
    // one coarse triangle or many small ones on the same spot: the share of the copper area is the same
    let (p, mut r) = case();
    let o = MapOptions::new(MapKind::CurrentDensity, MapLayers::One(TOP));
    let before = PowerScene::build(&p, &r, &o).unwrap();
    let f = &mut r.fields[0];
    let first = f.nodes.len() as u32;
    for i in 0..500u32 {
        let x = f64::from(i) * 1e-6;
        f.nodes.extend([
            Point::new(x, 0.0),
            Point::new(x + 1e-6, 0.0),
            Point::new(x, 1e-6),
        ]);
        f.voltage.extend([3.3; 3]);
        let a = first + 3 * i;
        f.triangles.push([a, a + 1, a + 2]);
        f.current_density.push([200e6, 0.0]);
    }
    assert_eq!(PowerScene::build(&p, &r, &o).unwrap().scale, before.scale);
}

// ---- A1: arrows

#[test]
fn arrows_never_outnumber_the_screen_cells_and_point_along_a_strip() {
    let map = scene(MapKind::Voltage, MapLayers::One(TOP));
    let w = view(1.0).screen;
    let cells = ((w.width() / ARROW_CELL).floor() * (w.height() / ARROW_CELL).floor()) as usize;
    for zoom in [0.02, 0.2, 1.0, 5.0, 40.0, 1000.0] {
        let mut v = view(zoom);
        v.center = (mm(20.0) as f64, mm(1.0) as f64);
        let arrows = map.arrows(&v);
        assert!(!arrows.is_empty(), "zoom {zoom}");
        assert!(arrows.len() <= cells, "zoom {zoom}: {}", arrows.len());
        for a in &arrows {
            assert!(a.to.x - a.from.x > 5.0 && (a.to.y - a.from.y).abs() < 1e-3);
        }
    }
}

#[test]
fn an_arrow_is_longer_for_a_higher_density_and_points_up_for_positive_y() {
    let (p, mut r) = case();
    for (i, j) in r.fields[0].current_density.iter_mut().enumerate() {
        *j = if i < 40 { [0.0, 10e6] } else { [0.0, 20e6] };
    }
    let o = MapOptions::new(MapKind::CurrentDensity, MapLayers::One(TOP));
    let arrows = PowerScene::build(&p, &r, &o).unwrap().arrows(&view(1.0));
    let middle = view(1.0).screen.center().x;
    let len = |left: bool| {
        let mut l = arrows
            .iter()
            .filter(|a| (a.to.x < middle) == left)
            .map(|a| a.from.y - a.to.y);
        l.next().unwrap()
    };
    assert!(len(true) > 0.0 && len(false) > len(true) * 1.3);
}

#[test]
fn copper_without_current_has_no_arrows() {
    let (p, mut r) = case();
    for j in r.fields.iter_mut().flat_map(|f| &mut f.current_density) {
        *j = [0.0, 0.0];
    }
    let o = MapOptions::new(MapKind::Voltage, MapLayers::All);
    assert!(PowerScene::build(&p, &r, &o)
        .unwrap()
        .arrows(&view(1.0))
        .is_empty());
}

// ---- A2: vias

#[test]
fn via_marks_follow_the_solved_direction_and_name_the_current() {
    let map = scene(MapKind::Drop, MapLayers::One(TOP));
    let of = |id: &str| map.vias.iter().find(|v| v.id == id).unwrap();
    assert_eq!(
        of("V1").flow,
        Some(ViaFlow::Down),
        "upper end at the higher voltage"
    );
    assert_eq!(of("V1").label(), "350 mA");
    assert_eq!(of("V2").flow, Some(ViaFlow::Up));
    assert_eq!(of("V2").over, Some(0.8));
    assert_eq!(of("V2").label(), "1.20 A > 0.80 A");
    assert_eq!(of("V3").flow, None);
    let (shapes, st) = painted(|p| paint_map(p, &view(1.0), &map, false));
    assert_eq!(st.vias, 3);
    // the only filled paths without arrows are the direction signs: tip first
    let tips: Vec<bool> = shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) => Some(p.points[0].y > p.points[1].y),
            _ => None,
        })
        .collect();
    assert_eq!(
        tips,
        [false, true],
        "V2 (above the limit) first: up, then V1: down"
    );
}

#[test]
fn vias_that_do_not_reach_the_layer_are_left_out() {
    let (mut p, r) = case();
    p.nets[0].barrels[0].from = BOTTOM;
    p.nets[0].barrels[0].to = LayerIndex(2);
    let ids = |layers| {
        let o = MapOptions::new(MapKind::Voltage, layers);
        let s = PowerScene::build(&p, &r, &o).unwrap();
        s.vias.into_iter().map(|v| v.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(MapLayers::One(TOP)), ["V2", "V3"]);
    assert_eq!(ids(MapLayers::All), ["V1", "V2", "V3"]);
}

#[test]
fn crowded_via_marks_make_room_for_the_one_above_the_limit() {
    let map = scene(MapKind::Voltage, MapLayers::One(TOP));
    let (shapes, st) = painted(|p| paint_map(p, &view(0.02), &map, false));
    assert_eq!(st.vias, 1);
    let texts: Vec<_> = shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["1.20 A > 0.80 A"]);
}

// ---- broken or empty results

#[test]
fn a_result_that_does_not_fit_together_is_an_error() {
    let (p, good) = case();
    let build = |change: &dyn Fn(&mut DcResult)| {
        let mut r = good.clone();
        change(&mut r);
        PowerScene::build(&p, &r, &MapOptions::new(MapKind::Voltage, MapLayers::All)).map(|_| ())
    };
    assert_eq!(build(&|_| {}), Ok(()));
    let broken: [&dyn Fn(&mut DcResult); 5] = [
        &|r| r.fields[0].triangles[3][1] = 9999,
        &|r| r.fields[0].voltage[2] = f64::NAN,
        &|r| r.fields[1].current_density[2][1] = f64::INFINITY,
        &|r| r.fields[2].voltage.truncate(5),
        &|r| r.fields[2].current_density.truncate(5),
    ];
    for b in broken {
        assert!(matches!(build(b), Err(PowerMapError::BadField { .. })));
    }
    let unknown = PowerMapError::UnknownBarrel {
        net: key("P3V3"),
        id: "V9".into(),
    };
    assert_eq!(build(&|r| r.barrels[0].id = "V9".into()), Err(unknown));
}

#[test]
fn a_close_view_gets_all_the_copper_in_the_window_and_little_else() {
    let (p, mut r) = case();
    let n = 20_000;
    r.fields[0] = strip("P3V3", TOP, (0.0, 0.0), n, |t| 3.3 - 0.1 * t, 20e6);
    for (i, j) in r.fields[0].current_density.iter_mut().enumerate() {
        j[0] = 1e6 * (i % 7) as f64;
    }
    // the window shows 10 mm of the 40 mm strip
    let mut near = view(4.0);
    near.center = (mm(20.0) as f64, mm(1.0) as f64);
    for kind in [MapKind::Voltage, MapKind::CurrentDensity] {
        let o = MapOptions::new(kind, MapLayers::One(TOP));
        let map = PowerScene::build(&p, &r, &o).unwrap();
        let (shapes, st) = painted(|p| paint_map(p, &near, &map, false));
        assert!((10_000..15_000).contains(&st.triangles), "{}", st.triangles);
        let Some(Shape::Mesh(mesh)) = shapes.first() else {
            panic!("no copper");
        };
        assert_eq!(mesh.indices.len(), 3 * st.triangles);
        // no gap and no overlap in the window: the areas add up to the strip
        let area: f64 = mesh
            .indices
            .chunks_exact(3)
            .map(|t| {
                let q = [0, 1, 2].map(|k| mesh.vertices[t[k] as usize].pos);
                let q = q.map(|q| [q.x.clamp(near.screen.left(), near.screen.right()), q.y]);
                let q = q.map(|q| q.map(f64::from));
                ((q[1][0] - q[0][0]) * (q[2][1] - q[0][1])
                    - (q[2][0] - q[0][0]) * (q[1][1] - q[0][1]))
                    .abs()
                    / 2.0
            })
            .sum();
        let want = f64::from(near.screen.width() * near.len(mm(2.0)));
        assert!((area / want - 1.0).abs() < 1e-3, "{area} {want}");
        near.center.1 = mm(500.0) as f64;
        let (shapes, st) = painted(|p| paint_map(p, &near, &map, false));
        assert!(shapes.is_empty() && st.triangles == 0, "strip outside");
        near.center.1 = mm(1.0) as f64;
    }
}

#[test]
fn an_empty_result_draws_nothing() {
    let (p, mut r) = case();
    r.fields.clear();
    r.barrels.clear();
    for kind in [MapKind::Voltage, MapKind::Drop, MapKind::CurrentDensity] {
        let map = PowerScene::build(&p, &r, &MapOptions::new(kind, MapLayers::All)).unwrap();
        assert_eq!(map.peak, None);
        let (shapes, st) = painted(|p| paint_map(p, &view(1.0), &map, true));
        assert!(shapes.is_empty());
        assert_eq!(st, MapPaintStats::default());
    }
}

/// P1: the values under the pointer are the solved ones of that place.
#[test]
fn the_probe_gives_the_solved_values_of_a_place() {
    let (p, r) = case();
    for kind in [MapKind::Voltage, MapKind::Drop, MapKind::CurrentDensity] {
        let o = MapOptions::new(kind, MapLayers::One(TOP));
        let map = PowerScene::build(&p, &r, &o).unwrap();
        // the strip starts at x = 0 and is 40 mm long: 3.3 V to 3.2 V
        let at = |mm: f64, y: f64| {
            map.probe(
                &r,
                [
                    mm * tr_model::units::UNITS_PER_MM as f64,
                    y * tr_model::units::UNITS_PER_MM as f64,
                ],
            )
        };
        let y = r.fields[0].nodes.iter().map(|n| n.y).fold(0.0, f64::max) * 500.0;
        for (mm, volts) in [(0.4, 3.299), (10.0, 3.275), (33.0, 3.2175)] {
            let v = at(mm, y).unwrap();
            assert_eq!((v.net, v.layer), (key("P3V3"), TOP));
            assert!(
                (v.voltage - volts).abs() < 1e-9,
                "{kind:?} {mm}: {}",
                v.voltage
            );
            assert!((v.drop.unwrap() - (3.3 - volts)).abs() < 1e-9);
            assert!((v.density - 20e6).abs() < 1.0);
        }
        assert_eq!(at(60.0, y), None, "outside the copper");
    }
}
