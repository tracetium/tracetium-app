//! Q-041 phase 6 (spec §4.1): the PCB Rules and Constraints Editor – tree, summary grid, rule form (scope drop-downs,
//! custom query checked while typed, Test Queries, typed values, clearance matrix), New Rule / Duplicate / Delete /
//! Priorities as pending edits, Apply = ONE undo step, Cancel asks. Synthetic sample project (7 rules).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::{DrcList, RuleType};
use tr_ui::rules_editor::{Confirm, Node, RuleState, RulesEditor};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-rulesed-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    (h, prj)
}

fn open_window(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Rules…").click();
    h.run_steps(6);
    assert!(h.state().rules_editor.is_some());
}

fn click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    // a row below the visible part of its scroll area cannot be clicked
    h.get_by_label(label).scroll_to_me();
    h.run_steps(3);
    h.get_by_label(label).click();
    h.run_steps(6);
}

/// Click the entry of an open drop-down (drawn last; the same text may be elsewhere on the screen).
fn click_last(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_all_by_label(label).last().expect("the entry").click();
    h.run_steps(6);
}

fn ed<'a>(h: &'a Harness<'static, TracetiumApp>) -> &'a RulesEditor {
    h.state().rules_editor.as_ref().expect("the editor is open")
}

fn ed_mut<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut RulesEditor {
    h.state_mut()
        .rules_editor
        .as_mut()
        .expect("the editor is open")
}

fn key(h: &Harness<'static, TracetiumApp>, name: &str) -> u32 {
    ed(h)
        .key_of(name)
        .unwrap_or_else(|| panic!("no rule {name}"))
}

/// `(name, priority, scope 1)` of the board's rules of a type, in priority order.
fn board_rules(h: &Harness<'static, TracetiumApp>, ty: &RuleType) -> Vec<(String, u32, String)> {
    let p = h.state().project.as_ref().unwrap();
    let b = p.boards.get(DOC).unwrap().as_ref().unwrap().board();
    b.rules_of_type(ty)
        .iter()
        .map(|r| {
            (
                r.name.clone(),
                r.priority,
                r.scope_text(1).unwrap_or("").to_string(),
            )
        })
        .collect()
}

fn param(h: &Harness<'static, TracetiumApp>, rule: &str, k: &str) -> Option<String> {
    let p = h.state().project.as_ref().unwrap();
    let b = p.boards.get(DOC).unwrap().as_ref().unwrap().board();
    b.rules()
        .iter()
        .find(|r| r.name == rule && !r.is_derived())
        .and_then(|r| r.param(k).map(str::to_string))
}

fn undo_depth(h: &Harness<'static, TracetiumApp>) -> usize {
    let p = h.state().project.as_ref().unwrap();
    p.boards.get(DOC).unwrap().as_ref().unwrap().ed.undo_depth()
}

fn dirty(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().project.as_ref().unwrap().is_dirty(DOC)
}

/// Replace the text of the field with accessible label `label` and leave it with Enter.
fn type_into(h: &mut Harness<'static, TracetiumApp>, label: &str, text: &str) {
    h.get_by_label(label).focus();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    h.get_by_label(label).type_text(text);
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
}

#[test]
fn tree_summary_grid_and_rule_form() {
    let (mut h, _prj) = harness("a");
    open_window(&mut h);
    assert!(h
        .query_by_label("PCB Rules and Constraints Editor [mm] – Demo.PcbDoc")
        .is_some());
    let w = ed(&h);
    assert_eq!(w.rules.len(), tr_io_refeda::sample::SAMPLE_RULES);
    assert!(!w.pending());
    assert_eq!(w.selected, Node::Root);
    // the root lists every rule; the categories and every catalogue type are in the tree
    for name in [
        "Row Clearance",
        "Row Width_GND",
        "Row Width",
        "Row RoutingVias",
        "Row HoleSize",
        "Row ShortCircuit",
        "Row UnRoutedNet",
    ] {
        h.get_by_label(name);
    }
    for cat in [
        "Electrical category",
        "Routing category",
        "Manufacturing category",
    ] {
        h.get_by_label(cat);
    }
    h.get_by_label("Rule Width_GND");
    h.get_by_label("Polygon Connect Style rules");
    // a type: its rules in priority order
    click(&mut h, "Width rules");
    assert_eq!(ed(&h).selected, Node::Type(RuleType::Width));
    assert!(h.query_all_by_label("Row Clearance").next().is_none());
    let rows: Vec<String> = ed(&h)
        .of_type(&RuleType::Width)
        .iter()
        .map(|r| format!("{} {}", r.priority(), r.name()))
        .collect();
    assert_eq!(rows, ["1 Width_GND", "2 Width"]);
    h.get_by_label("InNet('GND')");
    // a type without a rule: New Rule is offered from the measured factory template (Q-130, N-046 DEF_20)
    ed_mut(&mut h).selected = Node::Type(RuleType::PolygonConnect);
    h.run_steps(4);
    assert!(ed(&h).new_rule_blocked(&RuleType::PolygonConnect).is_none());
    assert_eq!(
        h.query_all_by_label_contains("New Rule is not available")
            .count(),
        0
    );
    h.get_by_label_contains(
        "No rule of this type yet – New Rule above adds one with the factory defaults.",
    );
    // a type without known file keys
    assert_eq!(
        ed(&h).new_rule_blocked(&RuleType::LayerStack),
        Some("the file keys of this rule type are not known in this version")
    );
    // a rule: the form
    click(&mut h, "Rule Width_GND");
    let k = key(&h, "Width_GND");
    assert_eq!(ed(&h).selected, Node::Rule(k));
    h.get_by_label("Where The Object Matches");
    h.get_by_label("Rule name");
    h.get_by_label("Min Width field");
    h.get_by_label("Preferred Width field");
    h.get_by_label("Max Width field");
    h.get_by_label("SAMPLEWG");
    assert!(h
        .query_by_label("Where The Second Object Matches")
        .is_none());
    // Test Queries: the GND objects; the catch-all below takes the rest
    let (line_gnd, line_all, objects) = {
        let app = h.state_mut();
        let p = app.project.as_ref().unwrap();
        let b = p.boards.get(DOC).unwrap().as_ref().unwrap().board();
        let w = app.rules_editor.as_mut().unwrap();
        let ka = w.key_of("Width").unwrap();
        (
            w.test_queries(b, k),
            w.test_queries(b, ka),
            w.analysis(b).objects,
        )
    };
    let n: usize = line_gnd
        .strip_prefix("scope 1: ")
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("{line_gnd}"));
    assert!(n > 0 && n < objects, "{line_gnd}");
    assert_eq!(
        line_gnd,
        format!("scope 1: {n} objects · rule wins for {n} objects")
    );
    assert_eq!(
        line_all,
        format!(
            "scope 1: all ({objects} objects) · rule wins for {} objects",
            objects - n
        )
    );
    h.get_by_label(line_gnd.as_str());
    // a binary rule has two scopes
    click(&mut h, "Rule Clearance");
    h.get_by_label("Where The First Object Matches");
    h.get_by_label("Where The Second Object Matches");
    h.get_by_label("Minimum Clearance field");
    // nothing was edited
    assert!(!ed(&h).pending());
    assert!(!dirty(&h));
    click(&mut h, "Cancel");
    assert!(h.state().rules_editor.is_none());
}

#[test]
fn new_duplicate_delete_are_pending_and_apply_is_one_undo_step() {
    let (mut h, _prj) = harness("b");
    let before = board_rules(&h, &RuleType::Width);
    assert_eq!(
        before,
        [
            ("Width_GND".to_string(), 1, "InNet('GND')".to_string()),
            ("Width".to_string(), 2, "All".to_string())
        ]
    );
    let depth = undo_depth(&h);
    open_window(&mut h);
    click(&mut h, "Width rules");
    click(&mut h, "New Rule");
    // the new rule: a free name, priority 1, both scopes All; it is selected; the others moved down
    let kn = key(&h, "Width_1");
    assert_eq!(ed(&h).selected, Node::Rule(kn));
    {
        let w = ed(&h);
        let r = w.rule(kn).unwrap();
        assert_eq!(r.state(), RuleState::New);
        assert_eq!((r.priority(), r.scope(1).as_str()), (1, "All"));
        assert_eq!(w.rule(key(&h, "Width_GND")).unwrap().priority(), 2);
        assert_eq!(w.rule(key(&h, "Width")).unwrap().priority(), 3);
        assert_eq!(
            w.rule(key(&h, "Width_GND")).unwrap().state(),
            RuleState::Modified
        );
        assert!(w.pending());
    }
    h.get_by_label_contains("Pending: 1 new, 2 changed, 0 deleted");
    h.get_by_label("assigned when the board is saved");
    // duplicate Width_GND: the copy sits just below it
    click(&mut h, "Width rules");
    click(&mut h, "Row Width_GND");
    click(&mut h, "Duplicate Rule");
    let kd = key(&h, "Width_GND_1");
    {
        let w = ed(&h);
        let order: Vec<&str> = w
            .of_type(&RuleType::Width)
            .iter()
            .map(|r| r.name())
            .collect();
        assert_eq!(order, ["Width_1", "Width_GND", "Width_GND_1", "Width"]);
        assert_eq!(w.rule(kd).unwrap().scope(1), "InNet('GND')");
        assert_eq!(w.rule(kd).unwrap().state(), RuleState::New);
    }
    // delete the catch-all (Delete key on the grid selection): struck through until Apply
    click(&mut h, "Row Width");
    h.key_press(egui::Key::Delete);
    h.run_steps(4);
    {
        let w = ed(&h);
        let all = w.rules.iter().find(|r| r.name() == "Width").unwrap();
        assert_eq!(all.state(), RuleState::Deleted);
        assert!(w.key_of("Width").is_none(), "a deleted rule is not live");
    }
    // the board is untouched so far
    assert_eq!(board_rules(&h, &RuleType::Width), before);
    assert_eq!(undo_depth(&h), depth);
    assert!(!dirty(&h));
    // Apply: one undo step, the window re-reads the board and nothing is pending
    click(&mut h, "Apply");
    assert!(ed(&h).confirm.is_none(), "{:?}", ed(&h).confirm);
    assert!(!ed(&h).pending());
    assert_eq!(
        board_rules(&h, &RuleType::Width),
        [
            ("Width_1".to_string(), 1, "All".to_string()),
            ("Width_GND".to_string(), 2, "InNet('GND')".to_string()),
            ("Width_GND_1".to_string(), 3, "InNet('GND')".to_string()),
        ]
    );
    assert_eq!(undo_depth(&h), depth + 1);
    assert!(dirty(&h));
    h.get_by_label_contains(
        "Applied as one undo step (Edit Design Rules): 2 new, 1 changed, 1 deleted",
    );
    // the copies are their own records: no unique id until the file is written, never the original's
    assert_eq!(param(&h, "Width_GND_1", "UNIQUEID").as_deref(), Some(""));
    assert_eq!(
        param(&h, "Width_GND", "UNIQUEID").as_deref(),
        Some("SAMPLEWG")
    );
    // undo takes everything back in one step; the open window follows the board
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
        assert_eq!(lb.ed.undo_label(), Some("Edit Design Rules"));
        assert!(lb.ed.undo());
    }
    assert_eq!(board_rules(&h, &RuleType::Width), before);
    h.run_steps(4);
    let names: Vec<&str> = ed(&h)
        .of_type(&RuleType::Width)
        .iter()
        .map(|r| r.name())
        .collect();
    assert_eq!(names, ["Width_GND", "Width"]);
    assert!(!ed(&h).pending());
}

#[test]
fn scope_drop_downs_custom_query_errors_and_the_apply_warning() {
    let (mut h, _prj) = harness("c");
    open_window(&mut h);
    click(&mut h, "Rule Width");
    let k = key(&h, "Width");
    assert_eq!(ed(&h).nets, ["DP_N", "DP_P", "GND", "SIG"]);
    // kind drop-down: Net → the first net; then the net drop-down
    click(&mut h, "Scope 1 kind");
    click(&mut h, "Net");
    assert_eq!(ed(&h).rule(k).unwrap().scope(1), "InNet('DP_N')");
    h.get_by_label("InNet('DP_N')");
    click(&mut h, "Scope 1 net");
    click(&mut h, "SIG");
    assert_eq!(ed(&h).rule(k).unwrap().scope(1), "InNet('SIG')");
    // Net and Layer keeps the net
    click(&mut h, "Scope 1 kind");
    click(&mut h, "Net and Layer");
    assert_eq!(
        ed(&h).rule(k).unwrap().scope(1),
        "InNet('SIG') And OnLayer('Top Layer')"
    );
    click(&mut h, "Scope 1 layer");
    click_last(&mut h, "Bottom Layer");
    assert_eq!(
        ed(&h).rule(k).unwrap().scope(1),
        "InNet('SIG') And OnLayer('Bottom Layer')"
    );
    // a board without net classes says so in the drop-down
    assert!(ed(&h).net_classes.is_empty());
    // Custom Query: the text is edited directly and checked while it is typed
    click(&mut h, "Scope 1 kind");
    click(&mut h, "Custom Query");
    assert_eq!(
        ed(&h).rule(k).unwrap().scope(1),
        "InNet('SIG') And OnLayer('Bottom Layer')",
        "switching to Custom Query keeps the text"
    );
    h.get_by_label("Scope 1 query").focus();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    // typed key by key: the error text that appears on the way must not take the keyboard focus from the field
    for ch in "InNet('SIG".chars() {
        h.event(egui::Event::Text(ch.to_string()));
        h.run_steps(2);
    }
    assert_eq!(ed(&h).rule(k).unwrap().scope(1), "InNet('SIG");
    let errors = ed(&h).errors(k);
    assert_eq!(
        errors,
        ["Rule \"Width\", scope 1, column 7: missing closing quote"],
        "KB-0298: the error names the rule and the column"
    );
    h.get_by_label("Scope 1, column 7: missing closing quote");
    // red up to the root
    let w = ed(&h);
    assert!(w.invalid(&Node::Rule(k)));
    assert!(w.invalid(&Node::Type(RuleType::Width)));
    assert!(w.invalid(&Node::Category(tr_model::RuleCategory::Routing)));
    assert!(w.invalid(&Node::Root));
    assert!(!w.invalid(&Node::Category(tr_model::RuleCategory::Electrical)));
    // Apply asks first and lists the rule by name; Go back changes nothing
    let depth = undo_depth(&h);
    click(&mut h, "Apply");
    match &ed(&h).confirm {
        Some(Confirm::Apply { close: false, lines }) => assert_eq!(
            lines,
            &["Width \"Width\" is invalid: Rule \"Width\", scope 1, column 7: missing closing quote"]
        ),
        other => panic!("{other:?}"),
    }
    assert_eq!(undo_depth(&h), depth);
    click(&mut h, "Go back");
    assert!(ed(&h).confirm.is_none());
    assert!(ed(&h).pending());
    assert_eq!(undo_depth(&h), depth);
    // an unknown name is a note with a hint, not an error (KB-0295)
    type_into(&mut h, "Scope 1 query", "InNetClas('Power')");
    assert!(ed(&h).errors(k).is_empty());
    let notes = {
        let app = h.state_mut();
        let p = app.project.as_ref().unwrap();
        let b = p.boards.get(DOC).unwrap().as_ref().unwrap().board();
        let w = app.rules_editor.as_mut().unwrap();
        w.analysis(b).rules[&k].notes.clone()
    };
    assert!(
        notes.iter().any(|n| n
            == "Rule \"Width\", scope 1, column 1: unknown name \"InNetClas\" – did you mean \"innetclass\"?"),
        "{notes:#?}"
    );
    // a comparison compared with a condition: the brackets hint
    type_into(
        &mut h,
        "Scope 1 query",
        "Net = 'SIG' And Layer = 'Top Layer'",
    );
    h.get_by_label_contains("add brackets around the comparisons");
    // a good query applies without a question
    type_into(&mut h, "Scope 1 query", "InNet('SIG') Or InNet('GND')");
    click(&mut h, "Apply");
    assert!(ed(&h).confirm.is_none());
    assert_eq!(
        param(&h, "Width", "SCOPE1EXPRESSION").as_deref(),
        Some("InNet('SIG') Or InNet('GND')")
    );
    assert_eq!(undo_depth(&h), depth + 1);
    // after the re-read the scope is still shown as a custom query
    h.get_by_label("Scope 1 query");
}

#[test]
fn priorities_window_reorders_and_a_shadowed_rule_says_so() {
    let (mut h, prj) = harness("d");
    open_window(&mut h);
    click(&mut h, "Width rules");
    click(&mut h, "Priorities…");
    assert!(ed(&h).priorities.is_some());
    assert!(h
        .query_all_by_label("Edit Rule Priorities – Width")
        .next()
        .is_some());
    click(&mut h, "Priority row Width");
    click(&mut h, "Increase Priority");
    let order = |h: &Harness<'static, TracetiumApp>| -> Vec<String> {
        ed(h)
            .of_type(&RuleType::Width)
            .iter()
            .map(|r| format!("{} {}", r.priority(), r.name()))
            .collect()
    };
    assert_eq!(order(&h), ["1 Width", "2 Width_GND"]);
    // Alt+Down moves it back, Alt+Up again
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowDown);
    h.run_steps(4);
    assert_eq!(order(&h), ["1 Width_GND", "2 Width"]);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowUp);
    h.run_steps(4);
    assert_eq!(order(&h), ["1 Width", "2 Width_GND"]);
    click(&mut h, "Close");
    assert!(ed(&h).priorities.is_none());
    // the broad rule above the narrow one: the narrow one is never applied (KB-0253)
    click(&mut h, "Rule Width_GND");
    let k = key(&h, "Width_GND");
    let shadow = {
        let app = h.state_mut();
        let p = app.project.as_ref().unwrap();
        let b = p.boards.get(DOC).unwrap().as_ref().unwrap().board();
        let w = app.rules_editor.as_mut().unwrap();
        w.analysis(b).rules[&k].clone()
    };
    assert_eq!(shadow.shadowed_by.as_deref(), Some("Width"));
    assert_eq!(shadow.wins, Some(0));
    h.get_by_label_contains("never applied: shadowed by Width");
    // OK applies and closes; File › Save → the file holds the new order
    click(&mut h, "OK");
    assert!(h.state().rules_editor.is_none());
    assert_eq!(
        board_rules(&h, &RuleType::Width),
        [
            ("Width".to_string(), 1, "All".to_string()),
            ("Width_GND".to_string(), 2, "InNet('GND')".to_string())
        ]
    );
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .save(DOC)
        .expect("the board saves");
    let file = prj.parent().unwrap().join(DOC);
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    let saved: Vec<(String, u32)> = b
        .rules_of_type(&RuleType::Width)
        .iter()
        .map(|r| (r.name.clone(), r.priority))
        .collect();
    assert_eq!(
        saved,
        [("Width".to_string(), 1), ("Width_GND".to_string(), 2)]
    );
}

#[test]
fn values_units_clearance_matrix_and_invalid_ranges() {
    let (mut h, prj) = harness("e");
    open_window(&mut h);
    click(&mut h, "Rule Width_GND");
    let k = key(&h, "Width_GND");
    // typed in the window's units; the record keeps its own form (mils)
    type_into(&mut h, "Max Width field", "0.5");
    assert_eq!(
        ed(&h)
            .rule(k)
            .unwrap()
            .raw
            .iter()
            .find(|(x, _)| x == "MAXLIMIT")
            .unwrap()
            .1,
        "19.685mil"
    );
    // a unit can be typed
    type_into(&mut h, "Max Width field", "30mil");
    assert_eq!(
        ed(&h)
            .rule(k)
            .unwrap()
            .raw
            .iter()
            .find(|(x, _)| x == "MAXLIMIT")
            .unwrap()
            .1,
        "30mil"
    );
    // what is not a length is not taken
    type_into(&mut h, "Max Width field", "wide");
    assert_eq!(
        ed(&h)
            .rule(k)
            .unwrap()
            .raw
            .iter()
            .find(|(x, _)| x == "MAXLIMIT")
            .unwrap()
            .1,
        "30mil"
    );
    // longer than a file can hold (about 5.4 m): it would read back as 0, so it is not taken either
    type_into(&mut h, "Max Width field", "6000mm");
    let max = ed(&h)
        .rule(k)
        .unwrap()
        .raw
        .iter()
        .find(|(x, _)| x == "MAXLIMIT");
    assert_eq!(max.unwrap().1, "30mil");
    // Ctrl+Q: the window's units
    assert!(!ed(&h).mil);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Q);
    h.run_steps(4);
    assert!(ed(&h).mil);
    assert!(h
        .query_by_label("PCB Rules and Constraints Editor [mil] – Demo.PcbDoc")
        .is_some());
    type_into(&mut h, "Min Width field", "40");
    assert_eq!(
        ed(&h)
            .rule(k)
            .unwrap()
            .raw
            .iter()
            .find(|(x, _)| x == "MINLIMIT")
            .unwrap()
            .1,
        "40mil"
    );
    // min above max: the rule is invalid
    assert_eq!(ed(&h).errors(k), ["Min Width is above Max Width"]);
    h.get_by_label("Min Width is above Max Width");
    type_into(&mut h, "Min Width field", "8");
    assert!(ed(&h).errors(k).is_empty(), "8 ≤ 10 ≤ 30");
    // the enabled tick
    click(&mut h, "Rule enabled");
    assert!(!ed(&h).rule(k).unwrap().enabled());
    // clearance: minimum clearance and the object-kind matrix
    click(&mut h, "Rule Clearance");
    let kc = key(&h, "Clearance");
    type_into(&mut h, "Minimum Clearance field", "8");
    let raw = |h: &Harness<'static, TracetiumApp>, key: &str| -> String {
        ed(h)
            .rule(kc)
            .unwrap()
            .raw
            .iter()
            .find(|(x, _)| x == key)
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(raw(&h, "GAP"), "8mil");
    assert_eq!(raw(&h, "GENERICCLEARANCE"), "8mil");
    click(&mut h, "Advanced");
    assert!(ed(&h).advanced);
    click(&mut h, "Cell Via Track");
    assert_eq!(ed(&h).cells.len(), 1);
    h.get_by_label("Cell Hole Via").scroll_to_me();
    h.run_steps(3);
    h.get_by_label("Cell Hole Via")
        .click_modifiers(egui::Modifiers::COMMAND);
    h.run_steps(4);
    assert_eq!(ed(&h).cells.len(), 2);
    h.get_by_label("Clearance for the selected cells").focus();
    h.run_steps(2);
    h.get_by_label("Clearance for the selected cells")
        .type_text("12");
    h.run_steps(2);
    click(&mut h, "Set");
    assert_eq!(
        raw(&h, "OBJECTCLEARANCES"),
        "ClearanceObj_Track-ClearanceObj_Via:120000;ClearanceObj_Via-ClearanceObj_Hole:120000"
    );
    // a header selects every pair with that kind
    click(&mut h, "Row Hole");
    assert_eq!(ed(&h).cells.len(), 10);
    // back to the minimum clearance: the pair's own value is gone
    click(&mut h, "Cell Via Track");
    h.get_by_label("Clearance for the selected cells").focus();
    h.run_steps(2);
    h.get_by_label("Clearance for the selected cells")
        .type_text("8");
    h.run_steps(2);
    click(&mut h, "Set");
    assert_eq!(
        raw(&h, "OBJECTCLEARANCES"),
        "ClearanceObj_Via-ClearanceObj_Hole:120000"
    );
    // the pairs differ: Minimum Clearance has no single value, one typed there is every pair's – also the value the
    // rule already has (measured in RefEDA)
    let value =
        |h: &Harness<'static, TracetiumApp>| h.get_by_label("Minimum Clearance field").value();
    assert_eq!(value(&h).as_deref(), Some("N/A"));
    type_into(&mut h, "Minimum Clearance field", "8");
    assert_eq!(raw(&h, "OBJECTCLEARANCES"), " ");
    assert_eq!(raw(&h, "GENERICCLEARANCE"), "8mil");
    assert_eq!(value(&h).as_deref(), Some("8 mil"));
    click(&mut h, "Cell Hole Via");
    let cells = "Clearance for the selected cells";
    h.get_by_label(cells).focus();
    h.run_steps(2);
    h.get_by_label(cells).type_text("12");
    h.run_steps(2);
    click(&mut h, "Set");
    // OK: one undo step for everything; save → reopen shows the edits
    let depth = undo_depth(&h);
    click(&mut h, "OK");
    assert!(h.state().rules_editor.is_none());
    assert_eq!(undo_depth(&h), depth + 1);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .save(DOC)
        .expect("the board saves");
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&prj.parent().unwrap().join(DOC)).unwrap();
    let rule = |name: &str| {
        b.rules()
            .iter()
            .find(|r| r.name == name && !r.is_derived())
            .unwrap()
    };
    assert_eq!(rule("Width_GND").param("MINLIMIT"), Some("8mil"));
    assert_eq!(rule("Width_GND").param("MAXLIMIT"), Some("30mil"));
    assert!(!rule("Width_GND").enabled);
    assert_eq!(rule("Clearance").param("GAP"), Some("8mil"));
    assert_eq!(
        rule("Clearance").param("OBJECTCLEARANCES"),
        Some("ClearanceObj_Via-ClearanceObj_Hole:120000")
    );
    assert_eq!(
        rule("Clearance").kind,
        tr_model::RuleKind::Clearance {
            gap: tr_model::mil(8.0)
        }
    );
    // untouched rules are the records of the file
    assert_eq!(rule("HoleSize").param("MAXPERCENT"), Some("80.0"));
}

#[test]
fn cancel_asks_when_edits_are_pending_and_notes_follow_the_board() {
    let (mut h, _prj) = harness("f");
    // KB-0106: the rule type is not ticked for the batch check
    {
        let app = h.state_mut();
        let p = app.project.as_ref().unwrap();
        let mut o = p
            .boards
            .get(DOC)
            .unwrap()
            .as_ref()
            .unwrap()
            .board()
            .drc_options()
            .clone();
        assert!(o.set_ticked(DrcList::Batch, &RuleType::Width, false));
        assert!(app.set_drc_options(DOC, o));
    }
    open_window(&mut h);
    assert!(ed(&h).batch_off.contains(&RuleType::Width));
    click(&mut h, "Rule Width");
    h.get_by_label_contains("enabled, but not checked by batch DRC");
    // deleting the only rule of a type: Apply warns (KB-0253)
    click(&mut h, "Rule Clearance");
    h.key_press(egui::Key::Delete);
    h.run_steps(4);
    assert!(ed(&h).pending());
    h.get_by_label("Undo Deletion");
    click(&mut h, "Apply");
    match &ed(&h).confirm {
        Some(Confirm::Apply { lines, .. }) => {
            assert_eq!(lines.len(), 1);
            assert!(
                lines[0].starts_with("no Clearance rule will cover the board's "),
                "{}",
                lines[0]
            );
        }
        other => panic!("{other:?}"),
    }
    click(&mut h, "Go back");
    // KB-0339: the container word in a clearance scope gets the hint
    {
        let k = ed(&h)
            .rules
            .iter()
            .find(|r| r.name() == "Clearance")
            .unwrap()
            .key;
        assert!(ed_mut(&mut h).undelete(k));
        ed_mut(&mut h).set_param(k, "SCOPE1EXPRESSION", "IsPolygon");
        h.run_steps(4);
        h.get_by_label_contains("in a Clearance rule use InPolygon (InPoly)");
        ed_mut(&mut h).set_param(k, "SCOPE1EXPRESSION", "All");
        ed_mut(&mut h).delete(&[k]);
        h.run_steps(4);
    }
    // Esc with pending edits asks; Keep editing stays; Discard closes and nothing reached the board
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
    assert_eq!(ed(&h).confirm, Some(Confirm::Discard));
    click(&mut h, "Keep editing");
    assert!(ed(&h).confirm.is_none());
    click(&mut h, "Undo Deletion");
    assert!(
        !ed(&h).pending(),
        "the deletion is taken back: nothing pending"
    );
    let kc = key(&h, "Clearance");
    assert_eq!(ed(&h).rule(kc).unwrap().state(), RuleState::Clean);
    ed_mut(&mut h).set_param(kc, "COMMENT", "x");
    h.run_steps(2);
    click(&mut h, "Cancel");
    assert_eq!(ed(&h).confirm, Some(Confirm::Discard));
    click(&mut h, "Discard the edits");
    assert!(h.state().rules_editor.is_none());
    assert_eq!(param(&h, "Clearance", "COMMENT").as_deref(), Some(""));
    // the search field narrows the tree and the grid (words are alternatives)
    open_window(&mut h);
    ed_mut(&mut h).search = "gnd holesize".into();
    h.run_steps(4);
    h.get_by_label("Row Width_GND");
    h.get_by_label("Row HoleSize");
    assert!(h.query_all_by_label("Row Clearance").next().is_none());
    assert!(h.query_all_by_label("Rule Clearance").next().is_none());
    assert!(h
        .query_all_by_label("Polygon Connect Style rules")
        .next()
        .is_none());
}

#[test]
fn keys_insert_alt_arrows_enter_and_the_stale_notice() {
    let (mut h, _prj) = harness("g");
    open_window(&mut h);
    click(&mut h, "Width rules");
    // Insert = New Rule of the selected type
    h.key_press(egui::Key::Insert);
    h.run_steps(4);
    let k = key(&h, "Width_1");
    assert_eq!(ed(&h).selected, Node::Rule(k));
    // Alt+Down / Alt+Up move the open rule in its type's priority order
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowDown);
    h.run_steps(4);
    assert_eq!(ed(&h).rule(k).unwrap().priority(), 2);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowDown);
    h.run_steps(4);
    assert_eq!(ed(&h).rule(k).unwrap().priority(), 3);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowDown);
    h.run_steps(4);
    assert_eq!(ed(&h).rule(k).unwrap().priority(), 3, "already the last");
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowUp);
    h.run_steps(4);
    assert_eq!(ed(&h).rule(k).unwrap().priority(), 2);
    // keys follow the pointer: with the pointer outside the window a key is not the window's
    h.hover_at(egui::pos2(1400.0, 860.0));
    h.run_steps(2);
    h.key_press(egui::Key::Delete);
    h.run_steps(4);
    assert!(
        ed(&h).key_of("Width_1").is_some(),
        "the pointer is not over the window"
    );
    h.get_by_label("Rule name").hover();
    h.run_steps(2);
    // the Enter that ends a field's edit does not close the window
    type_into(&mut h, "Max Width field", "0.4");
    assert!(h.state().rules_editor.is_some());
    assert_eq!(
        ed(&h)
            .rule(k)
            .unwrap()
            .raw
            .iter()
            .find(|(x, _)| x == "MAXLIMIT")
            .unwrap()
            .1,
        "15.748mil"
    );
    // the board's rules change under the window while edits are pending: the window says so and keeps the edits
    {
        let app = h.state_mut();
        let p = app.project.as_mut().unwrap();
        let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
        let id = lb
            .board()
            .rules()
            .iter()
            .find(|r| r.name == "HoleSize")
            .unwrap()
            .id;
        lb.ed.edit_with("test", |b| {
            b.set_rule_param(id, "MAXLIMIT", "90mil");
        });
    }
    h.run_steps(4);
    assert!(ed(&h).pending());
    h.get_by_label_contains("The board's rules changed while this window has pending edits");
    click(&mut h, "Re-read the rules (drop the pending edits)");
    assert!(!ed(&h).pending());
    assert!(ed(&h).key_of("Width_1").is_none());
    assert!(h
        .query_by_label_contains("The board's rules changed while this window")
        .is_none());
    // Enter with no field in use = OK (nothing pending: the window just closes)
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert!(h.state().rules_editor.is_none());
}

#[test]
fn builtin_templates_for_a_type_without_a_rule() {
    let (mut h, _prj) = harness("tpl");
    open_window(&mut h);
    // Q-112: the only Clearance rule deleted through the window; New Rule of Clearance then comes from the built-in
    // template (Q-130: the factory record of every type with known keys, N-046)
    click(&mut h, "Clearance rules");
    click(&mut h, "Row Clearance");
    h.get_by_label("Delete Rule").click();
    h.run_steps(6);
    h.get_by_label_contains("Pending: 0 new, 0 changed, 1 deleted");
    assert!(ed(&h).new_rule_blocked(&RuleType::Clearance).is_none());
    h.get_by_label("New Rule").click();
    h.run_steps(6);
    h.get_by_label_contains("Pending: 1 new, 0 changed, 1 deleted");
    let nk = ed(&h)
        .of_type(&RuleType::Clearance)
        .iter()
        .find(|r| !r.deleted)
        .map(|r| r.key)
        .expect("the new rule");
    let nr = ed(&h).rule(nk).unwrap();
    let get = |k: &str| nr.raw.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    assert_eq!(get("RULEKIND").as_deref(), Some("Clearance"));
    assert_eq!(get("GAP").as_deref(), Some("10mil"));
    assert_eq!(get("SCOPE1EXPRESSION").as_deref(), Some("All"));
    assert_eq!(get("NAME").as_deref(), Some("Clearance"));
    assert_eq!(nr.ordinal, Some(0));
    assert!(tr_ui::rules_editor::builtin_template(&RuleType::HoleSize).is_some());
    // Q-130: every type with known file keys has the factory template RefEDA measured (N-046 DEF_<n>); a type
    // without known keys has none
    let width = tr_ui::rules_editor::builtin_template(&RuleType::Width).expect("Width DEF_2");
    assert!(width.iter().any(|(k, v)| k == "RULEKIND" && v == "Width"));
    assert!(tr_ui::rules_editor::builtin_template(&RuleType::LayerStack).is_none());
    // OK: the board holds the template rule (10 mil) instead of the sample's own
    h.get_by_label("OK").click();
    h.run_steps(6);
    assert!(h.state().rules_editor.is_none());
    assert_eq!(
        board_rules(&h, &RuleType::Clearance),
        vec![("Clearance".to_string(), 1, "All".to_string())]
    );
    let p = h.state().project.as_ref().unwrap();
    let b = p.boards.get(DOC).unwrap().as_ref().unwrap().board();
    let r = &b.rules_of_type(&RuleType::Clearance)[0];
    assert!(
        r.raw.iter().any(|(k, v)| k == "GAP" && v == "10mil") && r.unique_id != "SAMPLECL",
        "{:?}",
        r.raw
    );
}

#[test]
fn a_matched_lengths_rule_from_the_measured_template_fills_the_matched_lengths_window() {
    // Q-127: the Length / Matched Lengths keys are measured in RefEDA (N-046, rules_zoo.PcbDoc): New Rule of Matched
    // Lengths on a board without one takes the factory record (Tolerance 1000 mil), the scope becomes SIG or GND, the
    // tolerance 123 mil (typed in mm); OK; Tools › Matched Lengths… lists the group; save → the file holds the record
    // with the measured keys and the reader gives the rule back
    let (mut h, prj) = harness("q127");
    open_window(&mut h);
    click(&mut h, "Matched Lengths rules");
    assert!(ed(&h).new_rule_blocked(&RuleType::MatchedLengths).is_none());
    assert!(ed(&h).new_rule_blocked(&RuleType::Length).is_none());
    h.get_by_label("New Rule").click();
    h.run_steps(6);
    h.get_by_label_contains("Pending: 1 new, 0 changed, 0 deleted");
    let k = key(&h, "MatchedLengths");
    let get = |h: &Harness<'static, TracetiumApp>, x: &str| {
        ed(h)
            .rule(k)
            .unwrap()
            .raw
            .iter()
            .find(|(a, _)| a == x)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(get(&h, "TOLERANCE").as_deref(), Some("1000mil"));
    assert_eq!(get(&h, "NETSCOPE").as_deref(), Some("DifferentNets"));
    assert_eq!(get(&h, "CHECKDIFFPAIRVSDIFFPAIR").as_deref(), Some("TRUE"));
    assert_eq!(ed(&h).rule(k).unwrap().ordinal, Some(4));
    click(&mut h, "Rule MatchedLengths");
    click(&mut h, "Scope 1 kind");
    click(&mut h, "Custom Query");
    type_into(&mut h, "Scope 1 query", "InNet('SIG') Or InNet('GND')");
    type_into(&mut h, "Tolerance field", "3.1242");
    assert_eq!(get(&h, "TOLERANCE").as_deref(), Some("123mil"));
    assert!(ed(&h).errors(k).is_empty());
    click(&mut h, "OK");
    assert!(h.state().rules_editor.is_none());
    // the window shows the group: SIG is the longest (9.398 mm), GND has no copper and is short
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Matched Lengths…").click();
    h.run_steps(4);
    h.get_by_label_contains("MatchedLengths · tolerance 3.124 mm · longest 9.398 mm");
    h.get_by_label_contains("SIG (longest)");
    h.get_by_label("Tune GND");
    assert_eq!(
        h.query_all_by_label_contains("This board has no readable length rules")
            .count(),
        0
    );
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .save(DOC)
        .expect("the board saves");
    let file = prj.parent().unwrap().join(DOC);
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    let r = b
        .rules()
        .iter()
        .find(|r| r.name == "MatchedLengths" && !r.is_derived())
        .expect("the saved rule");
    assert_eq!(
        r.kind,
        tr_model::rules::RuleKind::MatchedLengths {
            tolerance: tr_model::units::mil(123.0)
        }
    );
    assert_eq!(r.param("CHECKXSIGNALS"), Some("TRUE"));
    assert_eq!(r.scope_text(1), Some("InNet('SIG') Or InNet('GND')"));
    // the record in the file: u16 type 4 (the kind's ordinal, as RefEDA writes it), the measured keys in RefEDA's order
    assert_eq!(r.ordinal, Some(4));
    let keys: Vec<&str> = r.raw.iter().map(|(k, _)| k.as_str()).collect();
    let at = keys.iter().position(|k| *k == "TOLERANCE").unwrap();
    assert_eq!(
        &keys[at..at + 5],
        [
            "TOLERANCE",
            "CHECKNETSINDIFFPAIR",
            "CHECKDIFFPAIRVSDIFFPAIR",
            "CHECKXSIGNALS",
            "CHECKOTHERS"
        ]
    );
}

#[test]
fn new_rule_of_every_type_without_a_rule_takes_the_measured_factory_template() {
    // Q-130: on a board without a rule of a type, New Rule of that type takes RefEDA's factory record (N-046,
    // rules_zoo.PcbDoc DEF_<n>) for every type whose file keys are known – values pass the window's own checks, OK
    // puts them on the board, save → reopen gives every rule back with its kind ordinal and the factory values
    let (mut h, prj) = harness("q130");
    open_window(&mut h);
    let mut made = Vec::new();
    for t in tr_model::rule_types::RULE_TYPES {
        if !t.ty.verified() {
            assert!(ed(&h).new_rule_blocked(&t.ty).is_some(), "{:?}", t.ty);
            continue;
        }
        if ed(&h).of_type(&t.ty).iter().any(|r| !r.deleted) {
            continue;
        }
        assert!(ed(&h).new_rule_blocked(&t.ty).is_none(), "{:?}", t.ty);
        let k = ed_mut(&mut h).new_rule(&t.ty).expect("New Rule");
        let r = ed(&h).rule(k).unwrap();
        assert_eq!(r.ordinal, Some(u16::from(t.ordinal)), "{:?}", t.ty);
        assert!(
            ed(&h).errors(k).is_empty(),
            "{:?}: {:?}",
            t.ty,
            ed(&h).errors(k)
        );
        let tpl = tr_ui::rules_editor::builtin_template(&t.ty).unwrap();
        let fixed = ["NAME", "PRIORITY", "UNIQUEID"];
        let strip = |raw: &[(String, String)]| -> Vec<(String, String)> {
            raw.iter()
                .filter(|(k, _)| !fixed.contains(&k.as_str()))
                .cloned()
                .collect()
        };
        assert_eq!(strip(&r.raw), strip(&tpl), "{:?}", t.ty);
        made.push((t.ty.clone(), t.kind.unwrap(), t.ordinal));
    }
    assert!(
        made.len() >= 10,
        "the sample board lacks many types: {}",
        made.len()
    );
    // Silk To Solder Mask keeps the factory's first scope (IsPad), it is not reset to All
    if made
        .iter()
        .any(|(ty, _, _)| *ty == RuleType::SilkToSolderMaskClearance)
    {
        let k = key(&h, "SilkToSolderMaskClearance");
        let r = ed(&h).rule(k).unwrap();
        assert!(r
            .raw
            .iter()
            .any(|(a, v)| a == "SCOPE1EXPRESSION" && v == "IsPad"));
    }
    h.get_by_label("OK").click();
    h.run_steps(6);
    assert!(h.state().rules_editor.is_none());
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .save(DOC)
        .expect("the board saves");
    let file = prj.parent().unwrap().join(DOC);
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    for (ty, kind, ordinal) in &made {
        let r = b
            .rules()
            .iter()
            .find(|r| r.name == *kind && !r.is_derived())
            .unwrap_or_else(|| panic!("saved rule {kind}"));
        assert_eq!(&r.rule_type(), ty, "{kind}");
        assert_eq!(r.ordinal, Some(u16::from(*ordinal)), "{kind}");
        let rec = tr_model::rule_factory::factory_record(*ordinal).unwrap();
        let tail = rec.split("|DEFINEDBYLOGICALDOCUMENT=FALSE").nth(1).unwrap();
        for kv in tail.split('|').filter(|kv| !kv.is_empty()) {
            let (k, v) = kv.split_once('=').unwrap();
            assert_eq!(r.param(k), Some(v), "{kind} {k}");
        }
    }
}

/// QUEUE Q-135 (RefEDA measured, reports/refeda-session Item 6f): Component Clearance – Vertical Clearance Mode
/// Infinite writes VERTICALGAP=100000mil and hides the vertical value; the two boxes write their key only while
/// ticked; COLLISIONCHECKMODE is never touched; the saved board keeps all of it.
#[test]
fn component_clearance_vertical_mode_and_key_only_boxes() {
    const MV: &str = "MoreViolations.PcbDoc";
    let dir = std::env::temp_dir().join(format!("tr-ui-rulesed-{}-q135", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_more_violations_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(MV);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    open_window(&mut h);
    click(&mut h, "Rule ComponentClearance");
    let k = key(&h, "ComponentClearance");
    // the key is looked up again each time (Apply / Save may renumber the working rules)
    let raw = |h: &Harness<'static, TracetiumApp>, f: &str| {
        let k = key(h, "ComponentClearance");
        ed(h).rule(k).and_then(|r| {
            r.raw
                .iter()
                .find(|(x, _)| x == f)
                .map(|(_, v)| v.to_string())
        })
    };
    assert_eq!(ed(&h).vertical_infinite(k), Some(false));
    assert!(h
        .query_all_by_label("Minimum Vertical Clearance")
        .next()
        .is_some());
    let boxes = [
        (
            "Do not check components without 3D body",
            "DONOTCHECKWITHOUT3DBODY",
        ),
        (
            "Check clearance by component boundary",
            "CHECKCOMPONENTBOUNDARY",
        ),
    ];
    for (label, f) in boxes {
        assert!(
            h.query_all_by_label(label).next().is_some(),
            "{label} is shown unticked"
        );
        assert_eq!(raw(&h, f), None);
    }
    click(&mut h, "Vertical Clearance Mode drop-down");
    click_last(&mut h, "Infinite");
    assert_eq!(raw(&h, "VERTICALGAP").as_deref(), Some("100000mil"));
    assert!(
        h.query_all_by_label("Minimum Vertical Clearance")
            .next()
            .is_none(),
        "the vertical value is shown only in Specified"
    );
    for (label, f) in boxes {
        click(&mut h, label);
        assert_eq!(raw(&h, f).as_deref(), Some("TRUE"), "{label} ticked");
    }
    click(&mut h, boxes[0].0);
    assert_eq!(raw(&h, boxes[0].1), None, "unticking drops the key");
    click(&mut h, boxes[0].0);
    assert_eq!(raw(&h, "COLLISIONCHECKMODE").as_deref(), Some("1"));
    click(&mut h, "Apply");
    assert_eq!(h.state_mut().save_all().len(), 1);
    let bytes = std::fs::read(prj.with_file_name(MV)).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    for want in [
        "|VERTICALGAP=100000mil|",
        "DONOTCHECKWITHOUT3DBODY=TRUE",
        "CHECKCOMPONENTBOUNDARY=TRUE",
        "|COLLISIONCHECKMODE=1|",
    ] {
        assert!(text.contains(want), "the saved board holds {want}");
    }
    // Specified again: the measured factory value, the vertical field comes back
    click(&mut h, "Vertical Clearance Mode drop-down");
    click_last(&mut h, "Specified");
    assert_eq!(raw(&h, "VERTICALGAP").as_deref(), Some("10mil"));
    assert!(h
        .query_all_by_label("Minimum Vertical Clearance")
        .next()
        .is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Measured in RefEDA: a Board Outline Clearance rule has a value per object kind and edge; Minimum Clearance is "N/A"
/// while they differ, and a value typed over it is that of all 45, also of those that were 0.
#[test]
fn a_board_edge_rule_shows_and_edits_a_value_per_kind_and_edge() {
    let (mut h, _) = harness("edge-cells");
    open_window(&mut h);
    let k = ed_mut(&mut h)
        .new_rule(&RuleType::BoardOutlineClearance)
        .unwrap();
    ed_mut(&mut h).mil = true;
    ed_mut(&mut h).selected = Node::Rule(k);
    h.run_steps(6);
    let raw = |h: &Harness<'static, TracetiumApp>, key: &str| -> String {
        let raw = &ed(h).rule(k).unwrap().raw;
        raw.iter().find(|(x, _)| x == key).unwrap().1.clone()
    };
    let min = |h: &Harness<'static, TracetiumApp>| {
        h.get_by_label("Minimum Clearance field").value().unwrap()
    };
    let set = |h: &mut Harness<'static, TracetiumApp>, value: &str| {
        type_into(h, "Clearance for the selected cells", value);
    };
    // a new rule: Split Continuation is not checked
    assert_eq!(min(&h), "N/A");
    type_into(&mut h, "Minimum Clearance field", "15");
    assert_eq!(min(&h), "15 mil");
    assert_eq!(raw(&h, "GAP"), "15mil");
    assert_eq!(raw(&h, "GENERICCLEARANCE"), "15mil");
    assert_eq!(raw(&h, "OBJECTCLEARANCES"), " ");
    // one cell: just that pair, the minimum stays
    click(&mut h, "Cell Track Outline Edge");
    set(&mut h, "0");
    assert_eq!(min(&h), "N/A");
    assert_eq!(raw(&h, "GENERICCLEARANCE"), "15mil");
    let pair = "ClearanceObj_Track-ClearanceObj_OutlineEdge:0";
    assert_eq!(raw(&h, "OBJECTCLEARANCES"), pair);
    // a row and a column
    click(&mut h, "Row Via");
    assert_eq!(ed(&h).cells.len(), 5);
    click(&mut h, "Column Cutout Edge");
    assert_eq!(ed(&h).cells.len(), 9);
    // all cells at once are the minimum clearance
    let all = (0..9).flat_map(|r| (0..5).map(move |c| (r, c))).collect();
    ed_mut(&mut h).cells = all;
    h.run_steps(3);
    set(&mut h, "0");
    assert_eq!(min(&h), "0 mil");
    assert_eq!(raw(&h, "GAP"), "0mil");
    assert_eq!(raw(&h, "GENERICCLEARANCE"), "0mil");
    assert_eq!(raw(&h, "OBJECTCLEARANCES"), " ");
}

/// When every pair has the same value of its own, Minimum Clearance shows it: nothing differs.
#[test]
fn pairs_that_all_have_one_value_show_it() {
    let (mut h, _) = harness("same-cells");
    open_window(&mut h);
    let k = key(&h, "Clearance");
    ed_mut(&mut h).mil = true;
    ed_mut(&mut h).selected = Node::Rule(k);
    let kinds = tr_model::rule_fields::CLEARANCE_KINDS;
    let pair = |(a, b): (&str, &str)| format!("ClearanceObj_{a}-ClearanceObj_{b}:90000");
    let pairs = (0..10).flat_map(|i| (i..10).map(move |j| (kinds[i], kinds[j])));
    let pairs: Vec<String> = pairs.map(pair).collect();
    ed_mut(&mut h).set_param(k, "OBJECTCLEARANCES", &pairs.join(";"));
    h.run_steps(6);
    let value = h.get_by_label("Minimum Clearance field").value();
    assert_eq!(value.as_deref(), Some("9 mil"));
    ed_mut(&mut h).set_param(k, "OBJECTCLEARANCES", &pairs[1..].join(";"));
    h.run_steps(6);
    let value = h.get_by_label("Minimum Clearance field").value();
    assert_eq!(value.as_deref(), Some("N/A"));
}

/// Cells picked in the matrix of one rule are not carried to a rule made after it: the matrix of the new rule may
/// have another shape (the row Hole does not exist at the board edge).
#[test]
fn picked_cells_do_not_pass_to_a_new_or_duplicated_rule() {
    let (mut h, _) = harness("cellsnew");
    open_window(&mut h);
    for (pick, count) in [("Row Hole", 10), ("Cell Track Arc", 1)] {
        click(&mut h, "Rule Clearance");
        if h.query_by_label(pick).is_none() {
            click(&mut h, "Advanced");
        }
        click(&mut h, pick);
        assert_eq!(ed(&h).cells.len(), count);
        ed_mut(&mut h).cell_text = "7".into();
        click(&mut h, "Board Outline Clearance rules");
        click(&mut h, "New Rule");
        h.run_steps(6);
        assert!(matches!(ed(&h).selected, Node::Rule(_)));
        assert!(ed(&h).cells.is_empty());
        assert!(ed(&h).cell_text.is_empty());
    }
    click(&mut h, "Rule Clearance");
    click(&mut h, "Row Hole");
    h.get_by_label("Rule Clearance").click_secondary();
    h.run_steps(6);
    click(&mut h, "Duplicate Rule");
    assert_eq!(ed(&h).selected, Node::Rule(key(&h, "Clearance_1")));
    assert!(ed(&h).cells.is_empty());
}
