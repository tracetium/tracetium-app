//! Q-390: Project Options › Options › Net Identifier Scope – read, chosen, written to the project file, and the nets
//! compile with it. Two synthetic sheets, each with a resistor whose pin 1 is on the net label LBL and pin 2 on the
//! port PRT.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::PathBuf;
use tr_io_refeda::sample::{write_sample_pcbdoc, write_schdoc_records};
use tr_ui::projopts::{
    net_scope_text, Settings, Tab, ENTRY_NAMES, HIGHER_FIRST, PORT_NAMES, POWER_FIRST, SINGLE_PIN,
    net_scope_text, Settings, Tab, ENTRY_NAMES, HIGHER_FIRST, PORT_NAMES, POWER_FIRST,
    SHEET_NUMBERS,
};
use tr_ui::TracetiumApp;

const TAIL: &str = "[Document1]\r\nDocumentPath=A.SchDoc\r\n[Document2]\r\nDocumentPath=B.SchDoc\r\n[Configuration1]\r\nName=\r\n";

fn open(tag: &str, design: &str) -> (Harness<'static, TracetiumApp>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-netscope-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, part) in [("A.SchDoc", "R1"), ("B.SchDoc", "R2")] {
        write_schdoc_records(
            &dir.join(file),
            &[
                &format!("|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=PART{part}"),
                "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=320|PinLength=20|PinConglomerate=33|Electrical=4|Designator=1|Name=1",
                "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=280|PinLength=20|PinConglomerate=35|Electrical=4|Designator=2|Name=2",
                &format!("|RECORD=34|OwnerIndex=1|Location.X=320|Location.Y=305|Text={part}|Name=Designator"),
                "|RECORD=27|LocationCount=2|X1=300|Y1=340|X2=300|Y2=400",
                "|RECORD=25|Location.X=300|Location.Y=400|Text=LBL",
                "|RECORD=27|LocationCount=2|X1=300|Y1=260|X2=300|Y2=200",
                "|RECORD=18|Location.X=300|Location.Y=200|Width=60|Height=10|Name=PRT|IOType=3",
            ],
        )
        .unwrap();
    }
    let prj = dir.join("Scope.PrjPcb");
    std::fs::write(&prj, format!("{design}{TAIL}")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_max_steps(64)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(3);
    (h, prj)
}

fn text(prj: &std::path::Path) -> String {
    std::fs::read_to_string(prj).unwrap()
}

/// (pins on the net of R1-1, pins on the net of R1-2), as Validate and every output compile them.
fn joined(h: &mut Harness<'static, TracetiumApp>) -> (usize, usize) {
    let (nl, errs) = h.state_mut().project.as_mut().unwrap().compiled_netlist();
    assert!(errs.is_empty(), "{errs:?}");
    let n = |pin: &str| nl.net_of("R1", pin).unwrap().pins.len();
    (n("1"), n("2"))
}

/// Opens the Options tab and chooses `pick` in the list, whose shown entry is `shown`.
fn choose(h: &mut Harness<'static, TracetiumApp>, shown: &str, pick: &str) {
    h.state_mut().open_project_options();
    h.state_mut().project_options.as_mut().unwrap().tab = Tab::Options;
    h.run_steps(3);
    h.get_by_value(shown).click();
    h.run_steps(3);
    h.get_by_label(pick).click();
    h.run_steps(3);
}

#[test]
fn the_chosen_scope_is_written_and_changes_the_nets() {
    let head = "[Design]\r\nVersion=1.0\r\nHierarchyMode=0\r\nOther=x\r\n";
    let (mut h, prj) = open("choose", head);
    let name = |s: tr_conn::Scope| net_scope_text(s).0;
    use tr_conn::Scope;
    assert_eq!(joined(&mut h), (1, 2), "automatic with ports: flat");
    let mut shown = name(Scope::Automatic);
    for (scope, stored, want) in [
        (Scope::Global, "3", (2, 2)),
        (Scope::Hierarchical, "2", (1, 1)),
        (Scope::StrictHierarchical, "4", (1, 1)),
        (Scope::Flat, "1", (1, 2)),
        (Scope::Automatic, "0", (1, 2)),
    ] {
        choose(&mut h, shown, name(scope));
        let before = text(&prj);
        h.get_by_label("1 option changed – OK writes the project file");
        h.get_by_label("OK").click();
        h.run_steps(3);
        assert_ne!(text(&prj), before, "OK writes");
        // only the value of the one key differs from the file as it was
        assert_eq!(
            text(&prj),
            format!(
                "{}{TAIL}",
                head.replace("HierarchyMode=0", &format!("HierarchyMode={stored}"))
            )
        );
        assert!(h.state().messages.last().unwrap().ends_with(&format!(
            "stored in Scope.PrjPcb – Net Identifier Scope {}",
            name(scope)
        )));
        assert_eq!(joined(&mut h), want, "{scope:?}");
        // Validate names the sheets of a net label that is a net of its own on each of them
        h.state_mut().validate();
        let same = "[Error] Duplicate nets: LBL: 2 separate nets have this name – A.SchDoc (R1-1), B.SchDoc (R2-1)";
        let said = h.state().messages.iter().any(|m| m.starts_with(same));
        assert_eq!(said, want.0 == 1, "{scope:?} {:?}", h.state().messages);
        shown = name(scope);
    }
    // Cancel writes nothing
    choose(&mut h, shown, name(Scope::Global));
    let before = text(&prj);
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert_eq!(text(&prj), before);
    let _ = std::fs::remove_dir_all(prj.parent().unwrap());
}

#[test]
fn an_unknown_stored_scope_is_named_and_kept_until_a_scope_is_chosen() {
    let head = "[Design]\r\nVersion=1.0\r\nHierarchyMode=5\r\n";
    let (mut h, prj) = open("unknown", head);
    assert_eq!(joined(&mut h), (1, 1), "compiled as hierarchical");
    // another option changes: the unknown value stays
    h.state_mut().open_project_options();
    let mut w = h.state_mut().project_options.take().unwrap();
    w.now.net_bus = !w.now.net_bus;
    assert_eq!(h.state_mut().project_options_apply(&w), 1);
    assert!(text(&prj).starts_with(head), "{}", text(&prj));
    choose(
        &mut h,
        "Not known (stored value 5)",
        net_scope_text(tr_conn::Scope::Automatic).0,
    );
    h.get_by_label("OK").click();
    h.run_steps(3);
    assert!(text(&prj).contains("HierarchyMode=0\r\n"));
    let _ = std::fs::remove_dir_all(prj.parent().unwrap());
}

/// No key is Automatic: nothing to change, nothing written; a chosen scope is added to `[Design]`.
#[test]
fn a_project_without_the_key_is_automatic() {
    let t = format!("[Design]\r\nVersion=1.0\r\n{TAIL}");
    let was = Settings::from_text(&t, &[]);
    let mut now = was.clone();
    assert!(now.changes(&was).is_empty());
    assert_eq!(now.write(&was, &t), t);
    now.set_tab_defaults(Tab::Options);
    assert!(now.changes(&was).is_empty());
    now.identifier_scope = "3".into();
    assert_eq!(
        now.write(&was, &t),
        format!("[Design]\r\nVersion=1.0\r\nHierarchyMode=3\r\n{TAIL}")
    );
}

/// The boxes below the scope: each is written as its own key, and ports then name the net.
#[test]
fn what_names_a_net_is_chosen_and_written() {
    let head = "[Design]\r\nVersion=1.0\r\n";
    let (mut h, prj) = open("names", head);
    let name = |h: &mut Harness<'static, TracetiumApp>| {
        let (nl, _) = h.state_mut().project.as_mut().unwrap().compiled_netlist();
        nl.net_of("R1", "2").unwrap().name.clone()
    };
    assert_eq!(name(&mut h), "NetR1_2");
    let mut want = head.to_string();
    // (the box, the line it writes, what Messages say); sheet entries name nets without the key
    for (label, line, now) in [
        (PORT_NAMES, "AllowPortNetNames=1", "on"),
        (ENTRY_NAMES, "AllowSheetEntryNetNames=0", "off"),
        (POWER_FIRST, "PowerPortNamesTakePriority=1", "on"),
        (HIGHER_FIRST, "NameNetsHierarchically=1", "on"),
        (SINGLE_PIN, "NetlistSinglePinNets=1", "on"),
        (SHEET_NUMBERS, "AppendSheetNumberToLocalNets=1", "on"),
    ] {
        h.state_mut().open_project_options();
        h.state_mut().project_options.as_mut().unwrap().tab = Tab::Options;
        h.run_steps(3);
        h.get_by_label(label).click();
        h.run_steps(3);
        h.get_by_label("1 option changed – OK writes the project file");
        h.get_by_label("OK").click();
        h.run_steps(3);
        want += &format!("{line}\r\n");
        assert_eq!(text(&prj), format!("{want}{TAIL}"));
        let last = h.state().messages.last().unwrap();
        let said = format!("stored in Scope.PrjPcb – {label} {now}");
        assert!(last.ends_with(&said), "{last}");
        assert_eq!(name(&mut h), "PRT", "{label}");
    }
    let mut d = Settings::from_text(&want, &[]);
    d.set_tab_defaults(Tab::Options);
    let boxes = [
        d.port_names,
        d.entry_names,
        d.power_names_first,
        d.higher_level_first,
        d.single_pin_nets,
        d.sheet_numbers,
    ];
    assert_eq!(
        boxes,
        [false, true, false, false, false],
        "as in a new project"
    );
    let _ = std::fs::remove_dir_all(prj.parent().unwrap());
}

/// Two sheets without a sheet symbol: in a hierarchical scope Validate, the netlist export and Update PCB say that the
/// reference tool leaves the parts of one out.
#[test]
fn several_top_sheets_are_said_wherever_the_netlist_is_used() {
    for (mode, times) in [(1, 0), (2, 1)] {
        let head = format!(
            "[Design]\r\nVersion=1.0\r\nHierarchyMode={mode}\r\n[Document3]\r\nDocumentPath=Board.PcbDoc\r\n"
        );
        let (mut h, prj) = open(&format!("tops{mode}"), &head);
        let said = |app: &TracetiumApp| {
            let what = "2 sheets have no sheet symbol (A.SchDoc, B.SchDoc)";
            let warning = |m: &&String| m.starts_with("[Warning]") && m.contains(what);
            app.messages.iter().filter(warning).count()
        };
        h.state_mut().validate();
        assert_eq!(said(h.state()), times, "Validate {:?}", h.state().messages);
        assert!(h.state_mut().export_netlist().is_some());
        assert_eq!(said(h.state()), times, "netlist {:?}", h.state().messages);
        h.state_mut().messages.clear();
        write_sample_pcbdoc(&prj.with_file_name("Board.PcbDoc")).unwrap();
        assert!(h.state_mut().open_eco("Board.PcbDoc").is_some());
        assert_eq!(said(h.state()), times, "board {:?}", h.state().messages);
        let _ = std::fs::remove_dir_all(prj.parent().unwrap());
    }
}
