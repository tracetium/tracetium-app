//! QUEUE Q-146 (P-pcb-0040): View Configuration in the board renderer – one mesh per object kind on a layer, layer
//! colour overrides on screen only (outputs keep the defaults), hidden kinds are not picked.
use tr_model::layer::Layer;
use tr_model::units::{mil, Point};
use tr_render::viewcfg::{self, ObjClass, ObjLook, SysColor, ViewStyle};

fn board() -> tr_model::Board {
    // One folder per call: the tests of this file run on parallel threads of ONE process, so a folder named by the
    // process id alone was rewritten by one test while another was reading its board (Windows desktop run
    // 44498471126: "0 bytes is too small").
    static CALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tr-render-q146-{}-{n}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&path).unwrap();
    let pcb = prj.parent().unwrap().join("Demo.PcbDoc");
    tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).unwrap().0
}

#[test]
fn one_mesh_per_object_kind_and_layer() {
    let b = board();
    let scene = tr_render::board::build_scene(&b);
    let mut seen = std::collections::BTreeSet::new();
    for m in &scene.layers {
        let k = m.kind.expect("every layer mesh has its object kind");
        assert!(
            seen.insert((format!("{:?}", m.layer), k)),
            "one mesh per kind and layer"
        );
    }
    let kinds: std::collections::BTreeSet<ObjClass> = seen.iter().map(|x| x.1).collect();
    for k in [
        ObjClass::Tracks,
        ObjClass::Pads,
        ObjClass::Vias,
        ObjClass::Polygons,
    ] {
        assert!(
            kinds.contains(&k),
            "{k:?} mesh in the sample board: {kinds:?}"
        );
    }
}

#[test]
fn layer_and_system_colours_on_screen_only() {
    let def = tr_render::board::layer_color(Layer::Copper(1), 2);
    let mut s = ViewStyle::default();
    s.layer_colors.insert("Bottom Layer".into(), [0, 255, 0]);
    s.system_colors.insert(SysColor::Background, [1, 2, 3]);
    viewcfg::set_current(&s);
    assert_eq!(
        tr_render::board::layer_color(Layer::Copper(1), 2),
        egui::Color32::from_rgb(0, 255, 0)
    );
    // the bottom layer of a 4-layer board is the same role
    assert_eq!(
        tr_render::board::layer_color(Layer::Copper(3), 4),
        egui::Color32::from_rgb(0, 255, 0)
    );
    assert_ne!(
        tr_render::board::layer_color(Layer::Copper(1), 4),
        egui::Color32::from_rgb(0, 255, 0),
        "Mid-Layer 1 of 4 is not the bottom layer"
    );
    assert_eq!(
        tr_render::board::board_background(),
        egui::Color32::from_rgb(1, 2, 3)
    );
    // outputs never take the screen look
    tr_render::palette::with_document_colours(|| {
        assert_ne!(
            tr_render::board::layer_color(Layer::Copper(1), 2),
            egui::Color32::from_rgb(0, 255, 0)
        );
        assert_eq!(
            tr_render::board::board_background(),
            egui::Color32::from_rgb(0, 0, 0)
        );
    });
    viewcfg::set_current(&ViewStyle::default());
    assert_eq!(tr_render::board::layer_color(Layer::Copper(1), 2), def);
}

#[test]
fn hidden_kinds_are_not_picked() {
    let b = board();
    let t = b
        .tracks()
        .iter()
        .find(|t| t.component.is_none())
        .expect("a free track");
    let mid = Point::new((t.start.x + t.end.x) / 2, (t.start.y + t.end.y) / 2);
    let all = |_: Layer| true;
    viewcfg::set_current(&ViewStyle::default());
    assert_eq!(
        tr_render::board_pick::pick_board(&b, mid, mil(1.0), &all),
        Some(t.id.into())
    );
    let mut s = ViewStyle::default();
    s.set_look(
        ObjClass::Tracks,
        ObjLook {
            draft: false,
            hidden: true,
            transparency: 0,
        },
    );
    viewcfg::set_current(&s);
    assert_ne!(
        tr_render::board_pick::pick_board(&b, mid, mil(1.0), &all),
        Some(t.id.into()),
        "a hidden track is not picked"
    );
    // fully transparent = not shown either; 70 % stays pickable
    s.set_look(
        ObjClass::Tracks,
        ObjLook {
            draft: false,
            hidden: false,
            transparency: 100,
        },
    );
    viewcfg::set_current(&s);
    assert!(!viewcfg::shown(ObjClass::Tracks));
    s.set_look(
        ObjClass::Tracks,
        ObjLook {
            draft: false,
            hidden: false,
            transparency: 70,
        },
    );
    viewcfg::set_current(&s);
    assert_eq!(
        tr_render::board_pick::pick_board(&b, mid, mil(1.0), &all),
        Some(t.id.into())
    );
    assert!((s.opacity(ObjClass::Tracks) - 0.3).abs() < 1e-6);
    viewcfg::set_current(&ViewStyle::default());
}

#[test]
fn transparent_2d_fades_the_pours() {
    let s = ViewStyle::transparent_2d();
    assert_eq!(s.look(ObjClass::Polygons).transparency, 70);
    assert_eq!(s.objects.len(), 1);
    assert_eq!(viewcfg::layer_key(Layer::Copper(0), 2), "Top Layer");
    assert_eq!(viewcfg::layer_key(Layer::Copper(2), 4), "Mid-Layer 2");
}

/// QUEUE Q-234 (owner click-through 2026-11-21 §17): the layer list groups the layers like the reference panel and a
/// pair (overlay, solder, paste, a mechanical pair) shares one row, top first; a pair layer without its partner and an
/// unpaired mechanical layer keep a row of their own.
#[test]
fn layer_rows_group_the_layers_and_put_a_pair_in_one_row() {
    use tr_model::layer::Side::{Bottom, Top};
    use viewcfg::LayerGroup as G;
    let present = [
        Layer::Copper(0),
        Layer::Copper(1),
        Layer::Overlay(Top),
        Layer::Overlay(Bottom),
        Layer::Paste(Top),
        Layer::SolderMask(Top),
        Layer::SolderMask(Bottom),
        Layer::Mechanical(1),
        Layer::Mechanical(13),
        Layer::Mechanical(14),
        Layer::Mechanical(16),
        Layer::KeepOut,
        Layer::MultiLayer,
    ];
    // 14 is listed as the first number of its pair, 16's partner (15) is not on the board
    let rows = viewcfg::layer_rows(&present, &[(14, 13), (15, 16)]);
    let got: Vec<(G, Vec<Layer>)> = rows.into_iter().map(|r| (r.group, r.layers)).collect();
    assert_eq!(
        got,
        vec![
            (G::Signal, vec![Layer::Copper(0)]),
            (G::Signal, vec![Layer::Copper(1)]),
            (
                G::ComponentPairs,
                vec![Layer::Overlay(Top), Layer::Overlay(Bottom)]
            ),
            (G::ComponentPairs, vec![Layer::Paste(Top)]),
            (
                G::ComponentPairs,
                vec![Layer::SolderMask(Top), Layer::SolderMask(Bottom)]
            ),
            (
                G::ComponentPairs,
                vec![Layer::Mechanical(14), Layer::Mechanical(13)]
            ),
            (G::Mechanical, vec![Layer::Mechanical(1)]),
            (G::Mechanical, vec![Layer::Mechanical(16)]),
            (G::Other, vec![Layer::KeepOut]),
            (G::Other, vec![Layer::MultiLayer]),
        ]
    );
    // every present layer is in exactly one row
    let n: usize = viewcfg::layer_rows(&present, &[(14, 13), (15, 16)])
        .iter()
        .map(|r| r.layers.len())
        .sum();
    assert_eq!(n, present.len());
    assert_eq!(G::ComponentPairs.name(), "Component Layer Pairs");
}
