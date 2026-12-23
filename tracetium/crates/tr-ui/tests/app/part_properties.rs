//! Properties of a placed part (Q-349): the annotation locks beside Designator and Part, and the Part drop-down –
//! one undo step each, saved in the component record and read back; a locked part cannot be picked.
use egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{by, NodeT, Queryable};
use egui_kittest::Harness;
use tr_edit::annotate;
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

/// U1 with three parts, of which part 3 has nothing but the texts all parts share; next to it U2.
const RECORDS: &[&str] = &[
    "|RECORD=1|Location.X=300|Location.Y=300|OwnerPartId=-1|CurrentPartId=1|PartCount=4|LibReference=TRI|UniqueID=TRIPART1|AreaColor=11599871|Color=128|DesignItemId=TRI",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=300|PinLength=20|PinConglomerate=58|Electrical=4|Designator=1|Name=A",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=2|Location.X=300|Location.Y=300|PinLength=20|PinConglomerate=58|Electrical=4|Designator=2|Name=B",
    "|RECORD=34|OwnerIndex=1|OwnerPartId=-1|Location.X=320|Location.Y=305|Text=U1|Name=Designator|Color=8388608",
    "|RECORD=41|OwnerIndex=1|OwnerPartId=-1|Location.X=320|Location.Y=290|Text=TRI|Name=Comment|Color=8388608",
    "|RECORD=1|Location.X=600|Location.Y=300|OwnerPartId=-1|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=SINGLE01|Color=128",
    "|RECORD=34|OwnerIndex=6|OwnerPartId=-1|Location.X=620|Location.Y=305|Text=U2|Name=Designator|Color=8388608",
];

fn harness() -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-partprops-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    tr_io_refeda::sample::write_schdoc_records(&dir.join(DOC), RECORDS).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    select(&mut h, 0);
    (h, dir)
}

fn editor<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::SheetEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    p.sheets.get_mut(DOC).unwrap().as_mut().unwrap()
}

fn sheet(h: &Harness<'static, TracetiumApp>) -> Sheet {
    let p = h.state().project.as_ref().unwrap();
    p.sheets[DOC].as_ref().unwrap().sheet.clone()
}

fn comp(s: &Sheet, n: usize) -> SchObject {
    s.of_kind(SchKind::Component).nth(n).unwrap().clone()
}

/// Select the `n`-th component.
fn select(h: &mut Harness<'static, TracetiumApp>, n: usize) {
    let id = comp(&sheet(h), n).id;
    let p = h.state_mut().project.as_mut().unwrap();
    p.selection.insert(DOC.into(), vec![id]);
    h.run_steps(4);
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    editor(h).undo_depth()
}

/// (designator, sub-part) locks of the first component.
fn locks(h: &Harness<'static, TracetiumApp>) -> (bool, bool) {
    let c = comp(&sheet(h), 0);
    (
        annotate::PartLock::Designator.is_on(&c),
        annotate::PartLock::Part.is_on(&c),
    )
}

/// Is the Lock box `name` ticked? It must lie on the screen at the default panel width.
fn ticked(h: &Harness<'static, TracetiumApp>, name: &str) -> bool {
    let b = h.get_by(|n| n.role() == Role::CheckBox && n.label().as_deref() == Some(name));
    assert!(b.rect().max.x <= 1280.0, "{name} on screen: {:?}", b.rect());
    b.accesskit_node().toggled() == Some(Toggled::True)
}

fn click_box(h: &mut Harness<'static, TracetiumApp>, name: &str) {
    h.get_by(|n| n.role() == Role::CheckBox && n.label().as_deref() == Some(name))
        .click();
    h.run_steps(4);
}

fn open_part_list(h: &mut Harness<'static, TracetiumApp>, shown: &str) {
    h.get_by(|n| n.role() == Role::ComboBox && n.value().as_deref() == Some(shown))
        .click();
    h.run_steps(4);
}

fn pick_part(h: &mut Harness<'static, TracetiumApp>, shown: &str, to: &str) {
    open_part_list(h, shown);
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(to))
        .click();
    h.run_steps(4);
}

/// The component records of a saved sheet as written.
fn saved_components(dir: &std::path::Path) -> Vec<String> {
    let bytes = std::fs::read(dir.join(DOC)).unwrap();
    let text: String = bytes.iter().map(|b| char::from(*b)).collect();
    text.split('\0')
        .filter_map(|r| r.find("|RECORD=1|").map(|i| r[i..].to_string()))
        .collect()
}

#[test]
fn locks_are_one_undo_step_each_and_are_saved_in_the_component_record() {
    let (mut h, dir) = harness();
    let before = saved_components(&dir);
    assert!(!ticked(&h, "Lock Designator") && !ticked(&h, "Lock Part"));
    let d = depth(&mut h);
    click_box(&mut h, "Lock Part");
    assert_eq!((locks(&h), depth(&mut h)), ((false, true), d + 1));
    click_box(&mut h, "Lock Designator");
    assert_eq!((locks(&h), depth(&mut h)), ((true, true), d + 2));
    assert!(ticked(&h, "Lock Designator") && ticked(&h, "Lock Part"));
    editor(&mut h).undo();
    h.run_steps(4);
    assert!(!ticked(&h, "Lock Designator") && ticked(&h, "Lock Part"));
    editor(&mut h).redo();
    h.run_steps(4);
    assert_eq!(locks(&h), (true, true));

    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let after = saved_components(&dir);
    assert_eq!(
        after[0],
        before[0].replace(
            "|DesignItemId=",
            "|DesignatorLocked=T|PartIDLocked=T|DesignItemId="
        ),
        "nothing else in the record changes"
    );
    assert_eq!(after[1], before[1], "the other part stays as it was");
    let back = comp(
        &tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap(),
        0,
    );
    assert!(annotate::PartLock::Designator.is_on(&back) && annotate::PartLock::Part.is_on(&back));

    // unlocked again: the sub-part keeps its key as F, the one of the designator goes
    click_box(&mut h, "Lock Designator");
    click_box(&mut h, "Lock Part");
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let off = before[0].replace("|DesignItemId=", "|PartIDLocked=F|DesignItemId=");
    assert_eq!(saved_components(&dir), [off, before[1].clone()]);
}

#[test]
fn annotate_reads_the_locks_and_a_locked_part_cannot_be_picked_until_unlocked() {
    let (mut h, dir) = harness();
    click_box(&mut h, "Lock Designator");
    click_box(&mut h, "Lock Part");
    let parts = annotate::collect(&sheet(&h), 0, annotate::LocationOf::Designator, &[]);
    assert!(parts[0].designator_locked && parts[0].part_locked);
    assert!(!parts[1].designator_locked && !parts[1].part_locked);

    // the list of a locked part stays closed (measured in the reference tool), unlocking opens it
    let list_off = |h: &Harness<'static, TracetiumApp>| {
        h.get_by(|n| n.role() == Role::ComboBox && n.value().as_deref() == Some("A (1 of 3)"))
            .accesskit_node()
            .is_disabled()
    };
    assert!(list_off(&h));
    h.get_by(|n| n.role() == Role::ComboBox && n.value().as_deref() == Some("A (1 of 3)"))
        .click();
    h.run_steps(4);
    assert!(h.query_by_label("B (2 of 3)").is_none());
    click_box(&mut h, "Lock Part");
    assert!(!list_off(&h));
    let d = depth(&mut h);
    pick_part(&mut h, "A (1 of 3)", "B (2 of 3)");
    assert_eq!(comp(&sheet(&h), 0).current_part, 2);
    assert_eq!(depth(&mut h), d + 1);
    let field = |h: &Harness<'static, TracetiumApp>, v: &str| {
        h.query_all(by().role(Role::TextInput))
            .any(|n| n.value().as_deref() == Some(v))
    };
    assert!(!field(&h, "U1"), "the locked designator is read-only");
    assert_eq!(locks(&h), (true, false));

    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    assert_eq!(comp(&back, 0).current_part, 2);
    let shown = |s: &Sheet| {
        let d = s.of_kind(SchKind::Designator).next().unwrap();
        s.designator_shown(d).into_owned()
    };
    assert_eq!(shown(&back), "U1B");
    editor(&mut h).undo();
    assert_eq!(shown(&sheet(&h)), "U1A");
}

/// The text of a locked designator is refused on the sheet (F2) as in Properties; unlocked, both take it.
#[test]
fn a_locked_designator_is_not_edited_until_unlocked() {
    let (mut h, _dir) = harness();
    click_box(&mut h, "Lock Designator");
    let s = sheet(&h);
    let des = s.of_kind(SchKind::Designator).next().unwrap().id;
    let d = depth(&mut h);
    assert_eq!(tr_ui::place::edit_text(editor(&mut h), des, "U9"), None);
    assert_eq!(depth(&mut h), d);
    assert_eq!(
        tr_ui::place::text_locked_reason(&s, des).as_deref(),
        Some("designator U1 is locked – unlock it to edit")
    );
    let other = s.of_kind(SchKind::Designator).nth(1).unwrap().id;
    assert_eq!(tr_ui::place::text_locked_reason(&s, other), None);
    click_box(&mut h, "Lock Designator");
    assert_eq!(
        tr_ui::place::edit_text(editor(&mut h), des, "U9"),
        Some("Edit Text")
    );
}

#[test]
fn a_part_with_nothing_to_draw_is_listed_but_cannot_be_picked() {
    let (mut h, _dir) = harness();
    let before = sheet(&h).objects;
    let d = depth(&mut h);
    open_part_list(&mut h, "A (1 of 3)");
    let entry = |h: &Harness<'static, TracetiumApp>, l: &str| {
        h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(l))
            .accesskit_node()
            .is_disabled()
    };
    assert!(!entry(&h, "A (1 of 3)") && !entry(&h, "B (2 of 3)"));
    assert!(entry(&h, "C (3 of 3)"), "part 3 has no pins or graphics");
    h.get_by(|n| n.label().as_deref() == Some("C (3 of 3)"))
        .click();
    h.run_steps(4);
    assert_eq!(sheet(&h).objects, before);
    assert_eq!(depth(&mut h), d);
}

#[test]
fn a_component_with_one_part_has_only_the_lock_of_its_designator() {
    let (mut h, _dir) = harness();
    select(&mut h, 1);
    assert!(!ticked(&h, "Lock Designator"));
    assert!(h.query_by_label("Lock Part").is_none());
    assert!(h.query_by_label("Part").is_none());
}
