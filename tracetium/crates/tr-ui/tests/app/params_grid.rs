//! Q-340: Properties › Parameters grid of a part – the Value ⏷ lists the values the same parameter has on parts of
//! the same library reference in every schematic of the project (also one not opened yet), picking one = one undo
//! step; the row menu … locks / unlocks a row (name and value read-only while locked, × removes it all the
//! same – Q-355) and turns Show Parameter Name on (one undo step each); ShowName=T and the lock are saved and read back.
use egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{by, NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";
const TOP: &str = "Top.SchDoc";

/// The sample project with Top.SchDoc replaced by a RES part (Tolerance 5%, a duplicate 1%, an empty value) and a
/// CAP part (Tolerance 9% – another library reference, never offered). Child.SchDoc is open, R1 (RES) selected and
/// has Tolerance = 1%.
fn harness() -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    harness_with(None)
}

/// `child` = the records of Child.SchDoc in place of the sample's; its first part is still the selection.
fn harness_with(child: Option<&[&str]>) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-paramgrid-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    tr_io_refeda::sample::write_schdoc_records(
        &dir.join(TOP),
        &[
            "|RECORD=1|Location.X=100|Location.Y=100|CurrentPartId=1|PartCount=1|LibReference=RES|UniqueID=TOPRES01",
            "|RECORD=41|OwnerIndex=1|Location.X=120|Location.Y=100|Text=5%|Name=Tolerance|Color=8388608",
            "|RECORD=1|Location.X=300|Location.Y=100|CurrentPartId=1|PartCount=1|LibReference=RES|UniqueID=TOPRES02",
            "|RECORD=41|OwnerIndex=3|Location.X=320|Location.Y=100|Text=1%|Name=TOLERANCE|Color=8388608",
            "|RECORD=1|Location.X=500|Location.Y=100|CurrentPartId=1|PartCount=1|LibReference=CAP|UniqueID=TOPCAP01",
            "|RECORD=41|OwnerIndex=5|Location.X=520|Location.Y=100|Text=9%|Name=Tolerance|Color=8388608",
        ],
    )
    .unwrap();
    if let Some(records) = child {
        tr_io_refeda::sample::write_schdoc_records(&dir.join(DOC), records).unwrap();
    }
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    {
        let p = app.project.as_mut().unwrap();
        let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
        let c = ed.sheet.of_kind(SchKind::Component).next().unwrap().id;
        tr_ui::place::add_parameter(ed, c, "Tolerance", "1%", false).unwrap();
        p.selection.insert(DOC.into(), vec![c]);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn tol(h: &Harness<'static, TracetiumApp>) -> SchObject {
    let sh = &h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet;
    let c = sh.of_kind(SchKind::Component).next().unwrap().id;
    sh.children(c)
        .find(|o| o.kind == SchKind::Parameter && o.name == "Tolerance")
        .cloned()
        .expect("Tolerance on R1")
}

fn depth(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .undo_depth()
}

fn button(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.query_all(by().role(Role::Button).label(label))
        .next()
        .unwrap_or_else(|| panic!("button {label:?}"))
        .click();
    h.run_steps(4);
}

fn has_label(h: &Harness<'static, TracetiumApp>, label: &str) -> bool {
    h.query_all_by_label(label).next().is_some()
}

#[test]
fn value_dropdown_lists_same_lib_reference_values_and_picks_one() {
    let (mut h, _dir) = harness();
    assert!(
        !h.state().open_document_tabs().iter().any(|d| d == TOP),
        "Top.SchDoc is not open in a tab"
    );
    let d0 = depth(&h);
    button(&mut h, "Values Tolerance");
    // values of RES parts in Child.SchDoc (1%) and the unopened Top.SchDoc (5%, 1% again): deduplicated, CAP's 9% not
    let n = |h: &Harness<'static, TracetiumApp>, l: &str| h.query_all_by_label(l).count();
    assert_eq!(
        (n(&h, "1%"), n(&h, "5%")),
        (1, 1),
        "menu entries, deduplicated"
    );
    assert!(
        !has_label(&h, "9%"),
        "another library reference is never offered"
    );
    h.get_by_label("5%").click();
    h.run_steps(4);
    assert_eq!(tol(&h).text, "5%");
    assert_eq!(depth(&h), d0 + 1, "picking a value = one undo step");
}

#[test]
fn lock_and_show_name_from_the_row_menu() {
    let (mut h, dir) = harness();
    let d0 = depth(&h);
    let value_field = |h: &Harness<'static, TracetiumApp>| {
        h.query_all(by().role(Role::TextInput))
            .any(|n| n.value().as_deref() == Some("1%"))
    };
    assert!(value_field(&h));
    // the row's buttons are inside the window at the default layout (they were cut off right of the panel)
    for l in ["Row menu Tolerance", "Values Tolerance", "Remove Tolerance"] {
        let r = h.get_by_label(l).rect();
        assert!(r.max.x <= 1280.0, "{l} on screen: {r:?}");
    }
    button(&mut h, "Row menu Tolerance");
    button(&mut h, "Lock");
    assert!(tol(&h).locked);
    assert_eq!(depth(&h), d0 + 1, "Lock = one undo step");
    // locked: the value is a read-only label, ⏷ gone; × works (Q-355)
    assert!(!value_field(&h), "no value field on a locked row");
    let x = h
        .query_all(by().role(Role::Button).label("Remove Tolerance"))
        .next()
        .expect("the remove button");
    assert!(!x.accesskit_node().is_disabled(), "× works while locked");
    assert!(
        h.query_all(by().role(Role::Button).label("Values Tolerance"))
            .next()
            .is_none(),
        "no value ⏷ on a locked row"
    );
    // unlock from the row's right-click menu (on its Visible box) restores the field
    let y = h.get_by_label("Row menu Tolerance").rect().center().y;
    h.query_all(by().role(Role::CheckBox))
        .find(|n| (n.rect().center().y - y).abs() < 4.0)
        .expect("the row's Visible box")
        .click_secondary();
    h.run_steps(4);
    button(&mut h, "Unlock");
    assert!(!tol(&h).locked);
    assert!(value_field(&h));
    assert_eq!(depth(&h), d0 + 2);
    // Show Parameter Name: one undo step, saved as ShowName=T and read back
    button(&mut h, "Row menu Tolerance");
    h.query_all(by().role(Role::CheckBox).label("Show Parameter Name"))
        .next()
        .expect("Show Parameter Name")
        .click();
    h.run_steps(4);
    assert!(tol(&h).param_name_shown);
    assert_eq!(depth(&h), d0 + 3);
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let p = back
        .of_kind(SchKind::Parameter)
        .find(|o| o.name == "Tolerance")
        .expect("Tolerance saved");
    assert!(p.param_name_shown, "ShowName=T read back");
    assert_eq!(p.text, "1%");
    assert!(!p.locked && p.props.get("ReadOnlyState").is_none());
}

/// Q-355: the lock is saved (`ReadOnlyState=3`) and read back; a locked row is removed by × and by … › Remove as one
/// undo step each, Undo brings it back locked.
#[test]
fn lock_is_saved_and_a_locked_row_can_be_removed() {
    let (mut h, dir) = harness();
    button(&mut h, "Row menu Tolerance");
    button(&mut h, "Lock");
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let p = back
        .of_kind(SchKind::Parameter)
        .find(|o| o.name == "Tolerance")
        .expect("Tolerance saved");
    assert_eq!(p.props.get("ReadOnlyState"), Some("3"));
    assert!(p.locked, "read back locked");
    let gone = |h: &Harness<'static, TracetiumApp>| {
        let sh = &h.state().project.as_ref().unwrap().sheets[DOC]
            .as_ref()
            .unwrap()
            .sheet;
        !sh.live()
            .any(|o| o.kind == SchKind::Parameter && o.name == "Tolerance")
    };
    for path in [
        &["Remove Tolerance"][..],
        &["Row menu Tolerance", "Remove"][..],
    ] {
        let d = depth(&h);
        for b in path {
            button(&mut h, b);
        }
        assert!(gone(&h), "{path:?}");
        assert_eq!(depth(&h), d + 1, "{path:?}: one undo step");
        let p = h.state_mut().project.as_mut().unwrap();
        p.sheets.get_mut(DOC).unwrap().as_mut().unwrap().undo();
        h.run_steps(4);
        assert!(!gone(&h) && tol(&h).locked, "{path:?}: back and locked");
    }
}

/// Measured: `ReadOnlyState=1` makes the name alone read-only and 2 the value alone, both with the lock box open;
/// locking and unlocking frees both and removes the key.
#[test]
fn a_file_can_lock_the_name_or_the_value_alone() {
    let (mut h, dir) = harness_with(Some(&[
        "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=1|LibReference=RES|UniqueID=HALFRES1",
        "|RECORD=34|OwnerIndex=1|Location.X=320|Location.Y=305|Text=R1|Name=Designator|Color=8388608",
        "|RECORD=41|OwnerIndex=1|Location.X=320|Location.Y=290|Text=10k|Name=Power|Color=8388608|ReadOnlyState=1",
        "|RECORD=41|OwnerIndex=1|Location.X=320|Location.Y=280|Text=50V|Name=Voltage|Color=8388608|ReadOnlyState=2",
    ]));
    let sheet = |h: &Harness<'static, TracetiumApp>| {
        let p = h.state().project.as_ref().unwrap();
        p.sheets[DOC].as_ref().unwrap().sheet.clone()
    };
    let fields = |h: &Harness<'static, TracetiumApp>| {
        ["Power", "10k", "Voltage", "50V"].map(|v| {
            h.query_all(by().role(Role::TextInput))
                .any(|n| n.value().as_deref() == Some(v))
        })
    };
    let offered = |h: &Harness<'static, TracetiumApp>| {
        ["Values Power", "Values Voltage"].map(|l| h.query_by_label(l).is_some())
    };
    assert!(sheet(&h).of_kind(SchKind::Parameter).all(|o| !o.locked));
    assert_eq!(fields(&h), [false, true, true, false]);
    assert_eq!(offered(&h), [true, false]);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
        let id = |n: &str| {
            let mut all = ed.sheet.of_kind(SchKind::Parameter);
            all.find(|o| o.name == n).unwrap().id
        };
        let (power, voltage) = (id("Power"), id("Voltage"));
        assert_eq!(tr_ui::place::rename_parameter(ed, power, "P"), None);
        assert_eq!(tr_ui::place::edit_text(ed, voltage, "16V"), None);
        let set = tr_ui::place::change_parameter(ed, voltage, Some("16V"), None);
        assert_eq!(set, None);
        assert!(tr_ui::place::change_parameter(ed, power, Some("1k"), None).is_some());
        ed.undo();
    }
    for name in ["Power", "Voltage"] {
        button(&mut h, &format!("Row menu {name}"));
        button(&mut h, "Lock");
        button(&mut h, &format!("Row menu {name}"));
        button(&mut h, "Unlock");
    }
    assert_eq!(fields(&h), [true; 4]);
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    assert!(back
        .of_kind(SchKind::Parameter)
        .all(|o| o.props.get("ReadOnlyState").is_none()));
}

/// Q-355: a lock that comes from the file on a parameter without a grid row – the Comment of a part, a parameter of
/// the sheet itself – is kept by Properties and can be unlocked there, one undo step; then the value is editable.
#[test]
fn a_lock_from_the_file_without_a_grid_row_can_be_unlocked() {
    let (mut h, _dir) = harness_with(Some(&[
        "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=1|LibReference=RES|UniqueID=LOCKRES1",
        "|RECORD=34|OwnerIndex=1|Location.X=320|Location.Y=305|Text=R1|Name=Designator|Color=8388608",
        "|RECORD=41|OwnerIndex=1|Location.X=320|Location.Y=290|Text=10k|Name=Comment|Color=8388608|ReadOnlyState=3",
        "|RECORD=41|OwnerPartId=-1|Location.X=500|Location.Y=500|Text=sheet value|Name=Note|Color=8388608|ReadOnlyState=3",
    ]));
    let find = |h: &Harness<'static, TracetiumApp>, name: &str| -> SchObject {
        let sh = &h.state().project.as_ref().unwrap().sheets[DOC]
            .as_ref()
            .unwrap()
            .sheet;
        let mut all = sh.of_kind(SchKind::Parameter);
        all.find(|o| o.name == name).cloned().unwrap()
    };
    let field = |h: &Harness<'static, TracetiumApp>, v: &str| {
        h.query_all(by().role(Role::TextInput))
            .any(|n| n.value().as_deref() == Some(v))
    };
    // (parameter, its value, selected itself): the Comment through its part and as a text, then the sheet's own
    for (name, value, itself) in [
        ("Comment", "10k", false),
        ("Comment", "10k", true),
        ("Note", "sheet value", true),
    ] {
        let id = find(&h, name).id;
        if itself {
            let p = h.state_mut().project.as_mut().unwrap();
            p.selection.insert(DOC.into(), vec![id]);
            h.run_steps(4);
        }
        assert!(find(&h, name).locked, "{name}: lock read from the file");
        assert!(!field(&h, value), "{name}: read-only while locked");
        let d = depth(&h);
        let l = format!("Lock {name}");
        let b = h.get_by(|n| n.role() == Role::CheckBox && n.label().as_deref() == Some(&l));
        assert!(b.rect().max.x <= 1280.0, "{l} on screen: {:?}", b.rect());
        b.click();
        h.run_steps(4);
        assert!(!find(&h, name).locked, "{name}: unlocked");
        assert_eq!(depth(&h), d + 1, "{name}: one undo step");
        assert!(field(&h, value), "{name}: editable again");
        let p = h.state_mut().project.as_mut().unwrap();
        p.sheets.get_mut(DOC).unwrap().as_mut().unwrap().undo();
        h.run_steps(4);
    }
}

/// Measured: a Comment with `ReadOnlyState=2` shows a closed lock. One click opens it; an unlocked Comment is saved
/// with `ReadOnlyState=1`, a locked one with 3. One that is not touched keeps its record.
#[test]
fn the_comment_of_a_part_has_a_closed_lock_when_its_value_is_read_only() {
    for (stored, closed) in [("1", false), ("2", true), ("3", true)] {
        let comment = format!("|RECORD=41|OwnerIndex=1|Location.X=320|Location.Y=290|Text=10k|Name=Comment|Color=8388608|ReadOnlyState={stored}");
        let (mut h, dir) = harness_with(Some(&[
            "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=1|LibReference=RES|UniqueID=COMMRES1",
            "|RECORD=34|OwnerIndex=1|Location.X=320|Location.Y=305|Text=R1|Name=Designator|Color=8388608",
            &comment,
        ]));
        let comment = |h: &Harness<'static, TracetiumApp>| -> SchObject {
            let p = h.state().project.as_ref().unwrap();
            let sheet = &p.sheets[DOC].as_ref().unwrap().sheet;
            let mut all = sheet.of_kind(SchKind::Parameter);
            all.find(|o| o.name == "Comment").cloned().unwrap()
        };
        let shown = |h: &Harness<'static, TracetiumApp>| {
            let lock = h.get_by(|n| {
                n.role() == Role::CheckBox && n.label().as_deref() == Some("Lock Comment")
            });
            let field = h
                .query_all(by().role(Role::TextInput))
                .any(|n| n.value().as_deref() == Some("10k"));
            (
                lock.accesskit_node().toggled() == Some(Toggled::True),
                field,
            )
        };
        let saved = |h: &mut Harness<'static, TracetiumApp>| {
            h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
            let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
            let mut all = back.of_kind(SchKind::Parameter);
            let o = all.find(|o| o.name == "Comment").unwrap();
            o.props.get("ReadOnlyState").map(str::to_string)
        };
        let click = |h: &mut Harness<'static, TracetiumApp>| {
            h.get_by(|n| {
                n.role() == Role::CheckBox && n.label().as_deref() == Some("Lock Comment")
            })
            .click();
            h.run_steps(4);
        };
        assert_eq!(shown(&h), (closed, !closed), "{stored}");
        assert_eq!(saved(&mut h).as_deref(), Some(stored));
        let (before, d) = (comment(&h), depth(&h));
        for turn in 0..2 {
            let now_closed = closed == (turn == 1);
            click(&mut h);
            assert_eq!(depth(&h), d + turn + 1, "{stored}: one undo step");
            assert_eq!(shown(&h), (now_closed, !now_closed), "{stored}");
            let want = if now_closed { "3" } else { "1" };
            assert_eq!(saved(&mut h).as_deref(), Some(want), "{stored}");
        }
        for _ in 0..2 {
            let p = h.state_mut().project.as_mut().unwrap();
            p.sheets.get_mut(DOC).unwrap().as_mut().unwrap().undo();
        }
        let back = comment(&h);
        assert_eq!(
            (back.locked, back.half_lock),
            (before.locked, before.half_lock)
        );
        assert_eq!(saved(&mut h).as_deref(), Some(stored), "{stored}: undone");
    }
}

/// A parameter named Comment of a directive is an ordinary one: locking and unlocking frees its name too.
#[test]
fn a_comment_of_a_directive_is_free_after_unlocking() {
    let (mut h, _dir) = harness_with(Some(&[
        "|RECORD=43|Location.X=300|Location.Y=300|Name=PCB Rule|UniqueID=DIRCOMM1",
        "|RECORD=41|OwnerIndex=1|Location.X=320|Location.Y=290|Text=10k|Name=Comment|Color=8388608|ReadOnlyState=1",
        "|RECORD=1|Location.X=500|Location.Y=300|CurrentPartId=1|PartCount=1|LibReference=RES|UniqueID=DIRRES01",
    ]));
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
    let id = ed.sheet.of_kind(SchKind::Parameter).next().unwrap().id;
    for locked in [true, false] {
        tr_ui::place::set_parameter_locked(ed, id, locked).unwrap();
    }
    assert!(!ed.sheet.get(id).unwrap().name_locked());
    assert!(tr_ui::place::rename_parameter(ed, id, "Note").is_some());
}
