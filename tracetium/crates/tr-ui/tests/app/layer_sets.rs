//! Brand item 4 (BRAND.md §5): PCB layer-set picker in the layer bar – RefEDA's built-in sets All / Signal / Plane /
//! NonSignal / Mechanical Layers. Synthetic sample board.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::Layer;
use tr_ui::project::LayerSet;
use tr_ui::TracetiumApp;

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-lsets-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

fn layers(h: &Harness<'static, TracetiumApp>) -> tr_ui::project::LayerState {
    h.state().project.as_ref().unwrap().layers["Demo.PcbDoc"].clone()
}

fn pick(h: &mut Harness<'static, TracetiumApp>, current: &str, set: &str) {
    h.get_by_label(current).click();
    h.run();
    h.get_by_label(set).click();
    h.run();
    h.run();
}

#[test]
fn picker_shows_only_the_layers_of_the_set() {
    let mut h = harness();
    assert_eq!(layers(&h).set, None);
    pick(&mut h, "Layer Sets", "Signal Layers");
    let st = layers(&h);
    assert_eq!(st.set, Some(LayerSet::Signal));
    assert!(!st.hidden.contains(&Layer::Copper(0)), "top copper shown");
    assert!(!st.hidden.contains(&Layer::MultiLayer));
    assert!(st.hidden.iter().all(|l| !matches!(l, Layer::Copper(_))));
    assert!(
        st.hidden.iter().any(|l| matches!(l, Layer::Overlay(_))),
        "silk hidden"
    );
    // the layer tabs follow: a hidden layer has no tab
    assert!(h
        .query_all(egui_kittest::kittest::By::new().label("Top Overlay"))
        .next()
        .is_none());
    pick(&mut h, "Set: Signal Layers", "NonSignal Layers");
    let st = layers(&h);
    assert!(st.hidden.contains(&Layer::Copper(0)));
    assert!(!st.hidden.iter().any(|l| matches!(l, Layer::Overlay(_))));
    assert!(
        st.current.is_some_and(|c| !st.hidden.contains(&c)),
        "active layer is a shown one"
    );
    pick(&mut h, "Set: NonSignal Layers", "All Layers");
    assert!(layers(&h).hidden.is_empty());
    h.get_by_label("Set: All Layers");
}

#[test]
fn plane_set_uses_the_stackup_kind() {
    let st = tr_model::Stackup::simple(2, tr_model::units::mm(1.6));
    // a default stack-up has no plane layers: the plane set holds only Multi-Layer
    let present = [
        Layer::Copper(0),
        Layer::Copper(1),
        Layer::MultiLayer,
        Layer::Mechanical(1),
    ];
    let mut ls = tr_ui::project::LayerState::for_layers(&present);
    ls.apply_set(LayerSet::Plane, &present, &st);
    assert_eq!(ls.hidden.len(), 3);
    assert_eq!(ls.current, Some(Layer::MultiLayer));
    ls.apply_set(LayerSet::Mechanical, &present, &st);
    assert_eq!(ls.current, Some(Layer::Mechanical(1)));
}
