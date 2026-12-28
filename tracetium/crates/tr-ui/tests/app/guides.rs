//! The light bulb, Help › Quick Guides… and the welcome tour: every way in opens them, every menu path a guide names is
//! a real, enabled menu item, and the tour points at the parts of the window.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_ui::guides::{self, Needs};
use tr_ui::{tour, TracetiumApp};

type H = Harness<'static, TracetiumApp>;

fn show(app: TracetiumApp) -> H {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn with_document(doc: &str) -> H {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-guides-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    show(app)
}

/// An assembly of two boards with two connectors, as it is when the guide comes to the menu item `path`: the two
/// connectors are selected for the commands that join them, a board for everything else.
fn with_assembly(path: &[String]) -> H {
    use super::assembly_connect::{board_project, temp, Fp};
    let dir = temp(&format!("guide{:?}", std::thread::current().id()));
    let j1 = |key| Fp {
        designator: "J1",
        key: Some(key),
        system: false,
        pins: &[("1", "VIN"), ("2", "GND")],
    };
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    for (name, key) in [("Main", "/a1"), ("Psu", "/b1")] {
        let project = board_project(&dir.join("boards"), name, &[j1(key)]);
        app.assembly_add_board(&k, &project, None).unwrap();
    }
    let d = app.assembly_docs.get_mut(&k).unwrap();
    let picks = d.import_dialog(&k).picks();
    assert_eq!(d.import_connectors(&picks).unwrap(), 2, "both are selected");
    let last = path.last().map(String::as_str);
    if !matches!(last, Some("Connect Direct" | "Connect with Harness")) {
        if last == Some("Put on Connected Board") {
            // the step before it in the guide joined the two connectors
            let ends: Vec<_> = d.assembly().connectors().map(|c| c.id()).collect();
            d.ed.connect_direct(ends[0], ends[1]).unwrap();
        }
        let board = d.board_by_designator("MB1").unwrap();
        d.select_board(board);
    }
    show(app)
}

fn shown(h: &H, text: &str) -> bool {
    h.query_by_label(text).is_some()
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.run();
    h.run();
}

/// Find and click the menu item that is called `item` (or begins with it); the error names what is wrong with it.
fn click_menu_item(h: &mut H, item: &str) -> Result<(), String> {
    {
        // a submenu carries an arrow; a button of the tab may begin with the same word
        let submenu = format!("{item} ⏵");
        let submenu = h.query_all_by_label(&submenu);
        let exact: Vec<_> = h.query_all_by_label(item).chain(submenu).collect();
        let nodes: Vec<_> = if exact.is_empty() {
            h.query_all_by_label_contains(item)
                .filter(|n| {
                    let label = n.accesskit_node().label().unwrap_or_default();
                    label.starts_with(item)
                })
                .collect()
        } else {
            exact
        };
        // a panel title or a tree row may have the same text: the menu is drawn last
        let node = nodes.last().ok_or_else(|| format!("no item {item:?}"))?;
        if node.accesskit_node().is_disabled() {
            return Err(format!("{item:?} is disabled"));
        }
        node.click();
    }
    // the last item runs its command, which may keep the window repainting (a check on a worker thread)
    h.run_steps(4);
    Ok(())
}

/// Walk the menu paths of every guide that needs `needs`; a fresh window each time, as the last item runs its command.
fn walk_paths(needs: Needs) {
    let mut wrong = Vec::new();
    let mut checked = 0;
    // TR_GUIDES_FILE: check another guides file, e.g. a changed one for the web site, in the menus of this version
    let set = match std::env::var_os("TR_GUIDES_FILE") {
        Some(file) => guides::parse(&std::fs::read_to_string(file).unwrap()).unwrap(),
        None => guides::parse(guides::BUILT_IN).unwrap(),
    };
    let all = set.groups.iter().flat_map(|g| &g.guides);
    for guide in all.filter(|g| g.needs == needs) {
        for step in guide.steps.iter().filter(|s| !s.menu.is_empty()) {
            let mut h = match needs {
                Needs::Nothing => show(TracetiumApp::new()),
                Needs::Project | Needs::Sheet => with_document("Top.SchDoc"),
                Needs::Board => with_document("Demo.PcbDoc"),
                Needs::Assembly => with_assembly(&step.menu),
            };
            for item in &step.menu {
                if let Err(e) = click_menu_item(&mut h, item) {
                    wrong.push(format!("{}: {} – {e}", guide.title, step.menu.join(" › ")));
                    break;
                }
            }
            checked += 1;
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(checked > 0);
}

#[test]
fn menu_paths_that_need_nothing_exist_and_are_enabled() {
    walk_paths(Needs::Nothing);
}

#[test]
fn menu_paths_that_need_a_project_exist_and_are_enabled() {
    walk_paths(Needs::Project);
}

#[test]
fn menu_paths_that_need_a_sheet_exist_and_are_enabled() {
    walk_paths(Needs::Sheet);
}

#[test]
fn menu_paths_that_need_a_board_exist_and_are_enabled() {
    walk_paths(Needs::Board);
}

#[test]
fn menu_paths_that_need_an_assembly_exist_and_are_enabled() {
    walk_paths(Needs::Assembly);
}

#[test]
fn the_bulb_the_help_menu_and_the_start_page_open_the_guides() {
    let mut h = show(TracetiumApp::new());
    assert!(!h.state().guides.open);
    click(&mut h, guides::BULB_LABEL);
    assert!(shown(&h, guides::TITLE) && shown(&h, "Make the production files"));
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(!shown(&h, guides::TITLE), "Esc closes the guides");
    click(&mut h, "Help");
    click(&mut h, guides::MENU_LABEL);
    assert!(shown(&h, guides::TITLE));
    click(&mut h, guides::BULB_LABEL);
    assert!(!shown(&h, guides::TITLE), "the bulb closes them again");
    click(&mut h, guides::START_LABEL);
    assert!(shown(&h, guides::TITLE));
}

const FROM_WEB: &str = r#"{"format": 1, "revision": 1000000, "groups": [{"title": "First steps", "guides": [
    {"title": "A guide from the web", "action": "new_project", "steps": [{"text": "New text.", "menu": ["File"]}]}]}]}"#;

/// The guides window of a program with this `fetcher` and config folder, opened and with the web's answer taken.
fn opened(fetcher: guides::Fetcher, config_dir: Option<&std::path::Path>) -> H {
    let mut app = TracetiumApp::new();
    app.guides.load_from_web(fetcher, config_dir);
    let mut h = show(app);
    click(&mut h, guides::BULB_LABEL);
    // the answer comes from another thread
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.run_steps(2);
    }
    h
}

#[test]
fn newer_guides_from_the_web_replace_the_built_in_ones() {
    let mut h = opened(|| Ok(FROM_WEB.into()), None);
    assert!(shown(&h, "A guide from the web"));
    assert!(!shown(&h, "Create a project"));
    click(&mut h, "A guide from the web");
    h.run_steps(60);
    click(&mut h, guides::GuideAction::NewProject.label());
    assert!(shown(&h, "Create Project"));
}

#[test]
fn without_usable_guides_from_the_web_the_built_in_ones_stay() {
    let h = opened(|| Err("no connection".into()), None);
    assert!(shown(&h, "Create a project") && shown(&h, guides::NOT_READ));
    let h = opened(|| Ok("<!DOCTYPE html>".into()), None);
    assert!(shown(&h, "Create a project") && shown(&h, guides::NOT_READ));
    // the web still has an older file than this program
    let h = opened(|| Ok(FROM_WEB.replace("1000000", "0")), None);
    assert!(shown(&h, "Create a project") && !shown(&h, guides::NOT_READ));
}

#[test]
fn after_a_failure_the_next_opening_asks_the_web_again() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ONLINE: AtomicBool = AtomicBool::new(false);
    let mut h = opened(
        || match ONLINE.load(Ordering::SeqCst) {
            true => Ok(FROM_WEB.into()),
            false => Err("no connection".into()),
        },
        None,
    );
    ONLINE.store(true, Ordering::SeqCst);
    h.run_steps(5);
    assert!(shown(&h, guides::NOT_READ), "one question per opening");
    click(&mut h, guides::BULB_LABEL);
    click(&mut h, guides::BULB_LABEL);
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.run_steps(2);
    }
    assert!(shown(&h, "A guide from the web") && !shown(&h, guides::NOT_READ));
}

#[test]
fn reading_from_the_web_can_be_switched_off_for_good() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    fn fetch() -> Result<String, String> {
        ASKED.fetch_add(1, Ordering::SeqCst);
        Ok(FROM_WEB.into())
    }
    let dir = std::env::temp_dir().join(format!("tr-ui-guides-web-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut h = opened(fetch, Some(&dir));
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    click(&mut h, guides::WEB_LABEL);
    assert!(
        shown(&h, "Create a project"),
        "the program's own guides are back"
    );
    let mut h = opened(fetch, Some(&dir));
    assert_eq!(
        ASKED.load(Ordering::SeqCst),
        1,
        "no connection when it is off"
    );
    assert!(shown(&h, "Create a project"));
    h.get_by_label(guides::WEB_LABEL).scroll_to_me();
    h.run();
    click(&mut h, guides::WEB_LABEL);
    drop(h);
    let h = opened(fetch, Some(&dir));
    assert!(shown(&h, "A guide from the web"), "on again");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_guide_unfolds_and_its_button_starts_the_command() {
    let mut h = show(TracetiumApp::new());
    click(&mut h, guides::BULB_LABEL);
    let label = guides::GuideAction::NewProject.label();
    assert!(!shown(&h, label), "folded at first");
    click(&mut h, "Create a project");
    h.run_steps(60);
    assert!(shown(&h, "File › New › Project…"));
    click(&mut h, label);
    assert!(
        shown(&h, "Create Project"),
        "the button opens the new project window"
    );
}

#[test]
fn the_search_shows_the_matching_guide_unfolded() {
    let mut h = show(TracetiumApp::new());
    click(&mut h, guides::BULB_LABEL);
    h.get_by_label("Search the guides").focus();
    h.run();
    h.get_by_label("Search the guides").type_text("gerber");
    h.run_steps(60);
    assert!(shown(&h, "Make the production files"));
    assert!(shown(
        &h,
        "File › Fabrication Outputs › Gerber Files + NC Drill"
    ));
    assert!(!shown(&h, "Create a project"));
    h.get_by_label("Search the guides").type_text("xyz");
    h.run();
    h.run();
    assert!(shown(&h, "No guide has these words."));
    click(&mut h, "Show All Guides");
    assert!(shown(&h, "Create a project"));
}

#[test]
fn the_tour_walks_through_the_window_and_ends_at_the_guides() {
    let mut h = show(TracetiumApp::new());
    assert!(!h.state().tour.is_open(), "only the program starts it");
    click(&mut h, "Help");
    click(&mut h, tour::MENU_LABEL);
    let n = tour::CARDS.len();
    for (i, card) in tour::CARDS.iter().enumerate() {
        assert!(shown(&h, card.text), "card {}: {}", i + 1, card.title);
        assert!(shown(&h, &format!("{} of {n}", i + 1)));
        if i == 1 {
            click(&mut h, "Back");
            assert!(shown(&h, tour::CARDS[0].text));
            click(&mut h, "Next");
        }
        if i + 1 < n {
            click(&mut h, "Next");
        }
    }
    click(&mut h, "Show the Guides");
    assert!(!h.state().tour.is_open());
    assert!(shown(&h, guides::TITLE));
}

#[test]
fn the_tour_can_be_skipped_by_button_and_by_esc() {
    let mut h = show(TracetiumApp::new());
    click(&mut h, tour::START_LABEL);
    click(&mut h, "Skip Tour");
    assert!(!h.state().tour.is_open());
    click(&mut h, tour::START_LABEL);
    assert!(h.state().tour.is_open());
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(!h.state().tour.is_open());
}

/// Every card is on the screen and beside what it points at, never over it.
#[test]
fn each_tour_card_stands_beside_its_part_of_the_window() {
    let mut h = show(TracetiumApp::new());
    let near = [
        None,
        Some("File"),
        Some("No project in the workspace"),
        Some("Nothing selected"),
        Some("No messages"),
        Some("Command palette"),
        Some(guides::BULB_LABEL),
    ];
    assert_eq!(near.len(), tour::CARDS.len());
    click(&mut h, tour::START_LABEL);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
    for (i, (card, label)) in tour::CARDS.iter().zip(near).enumerate() {
        let text = h.get_by_label(card.text).rect();
        assert!(screen.contains_rect(text), "card {}: {text:?}", i + 1);
        if let Some(label) = label {
            let part = h.get_by_label(label).rect();
            let gap = part.distance_to_pos(text.clamp(part.center()));
            assert!(gap > 0.0, "card {} covers {label}", i + 1);
            assert!(gap < 260.0, "card {} is {gap} away from {label}", i + 1);
        }
        if i + 1 < tour::CARDS.len() {
            click(&mut h, "Next");
        }
    }
}
