//! QUEUE Q-112: the design rule check report's location links (`tracetium://<board>?at=x,y`) are opened by the app –
//! a link handed over through the config folder (a second start of the program drops it into `links/`) is taken by
//! the running app twice a second: the board comes to the front, the view zooms onto the point with the focus marker;
//! a link to a board outside the open project says so; the running app keeps the instance file fresh.
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

#[test]
fn a_handed_over_link_jumps_to_the_board_place() {
    let dir = std::env::temp_dir().join(format!("tr-ui-links-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir.join("prj")).unwrap();
    let cfg = dir.join("cfg");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.link_inbox = Some(tr_ui::links::Inbox::new(&cfg));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.05)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(4);
    // the running app marked itself (pid + time)
    let inst = std::fs::read_to_string(cfg.join("instance")).unwrap();
    assert!(
        inst.starts_with(&format!("{} ", std::process::id())),
        "{inst}"
    );
    // a second start dropped a link (what Inbox::deliver writes)
    std::fs::create_dir_all(cfg.join("links")).unwrap();
    std::fs::write(
        cfg.join("links").join("1-1.link"),
        tr_check::report::location_link(DOC, 10.0, 5.0),
    )
    .unwrap();
    h.run_steps(30);
    let st = h.state();
    assert!(
        st.messages
            .iter()
            .any(|m| m == "Link: Demo.PcbDoc at (10, 5) mm"),
        "{:?}",
        st.messages
    );
    assert!(
        std::fs::read_dir(cfg.join("links"))
            .unwrap()
            .next()
            .is_none(),
        "the link file was taken"
    );
    assert_eq!(st.active_doc.as_deref(), Some(DOC), "the board is in front");
    // the view shows the point (board origin + 10 / 5 mm), zoomed in
    let p = st.project.as_ref().unwrap();
    let origin = p.boards[DOC].as_ref().unwrap().board().origin();
    let at = Point::new(origin.x + mm(10.0), origin.y + mm(5.0));
    let v = p.views[DOC];
    let s = v.to_screen(at);
    assert!(
        (100.0..1200.0).contains(&s.x) && (80.0..760.0).contains(&s.y),
        "point on screen: {s:?}"
    );
    // a link to a board that is not in the project
    assert!(!h
        .state_mut()
        .open_link("tracetium://Other.PcbDoc?at=1.000,1.000"));
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Link: Other.PcbDoc is not a board of the open project")));
    assert!(!h.state_mut().open_link("tracetium://Demo.PcbDoc"));
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Link not understood:")));
    let _ = std::fs::remove_dir_all(&dir);
}
