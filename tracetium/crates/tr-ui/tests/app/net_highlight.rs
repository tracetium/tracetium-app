//! QUEUE Q-386: Alt + click on a net of a sheet shows the net on every sheet and dims the rest; it follows edits that
//! split, join or rename the net, and a sheet placed twice with different nets is refused. Synthetic projects, real
//! pointer clicks.
use super::cross_probe::{focus_tab, H};
use egui::{Key, Modifiers, PointerButton};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::{SchId, SchKind};
use tr_model::units::{mil, Point};
use tr_ui::net_highlight::NetClick;
use tr_ui::{Tool, TracetiumApp};

const TOP: &str = "Top.SchDoc";
const LEFT: &str = "Left.SchDoc";
const RIGHT: &str = "Right.SchDoc";

/// A sheet symbol at `x` for `file` with the entry `entry` on its right side at y 4500 (its top is at 5000).
fn symbol(index: usize, x: i32, name: &str, file: &str, entry: &str) -> Vec<String> {
    let own = format!("OwnerIndex={index}|Location.X={x}");
    vec![
        format!("|RECORD=15|Location.X={x}|Location.Y=500|XSize=200|YSize=100|Color=128|AreaColor=8454016|IsSolid=T|UniqueID=SYM{x}"),
        format!("|RECORD=32|{own}|Location.Y=510|Text={name}"),
        format!("|RECORD=33|{own}|Location.Y=390|Text={file}"),
        format!("|RECORD=16|OwnerIndex={index}|Side=1|DistanceFromTop=5|Name={entry}|IOType=3|Color=128|AreaColor=8454143|TextColor=128"),
    ]
}

/// A resistor at (3000, 3000), GND on pin 1, pin 2 on a wire to the port SIG at (5000, 2000).
fn channel(part: &str) -> Vec<String> {
    [
        "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=PART{}",
        "|RECORD=14|OwnerIndex=1|OwnerPartId=1|Location.X=290|Location.Y=280|Corner.X=310|Corner.Y=320|Color=128",
        "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=320|PinLength=20|PinConglomerate=33|Electrical=4|Designator=1|Name=1",
        "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=280|PinLength=20|PinConglomerate=35|Electrical=4|Designator=2|Name=2",
        "|RECORD=34|OwnerIndex=1|Location.X=320|Location.Y=305|Text={}|Name=Designator|Color=8388608",
        "|RECORD=27|LocationCount=2|X1=300|Y1=340|X2=300|Y2=400|Color=8388608",
        "|RECORD=17|Location.X=300|Location.Y=400|Orientation=1|Text=GND|Style=2|Color=128",
        "|RECORD=27|LocationCount=3|X1=300|Y1=260|X2=300|Y2=200|X3=500|Y3=200|Color=8388608",
        "|RECORD=18|Location.X=500|Location.Y=200|Width=60|Height=10|Name=SIG|IOType=3|Color=128|AreaColor=8454143",
    ]
    .iter()
    .map(|r| r.replace("{}", part))
    .collect()
}

fn wire(points: &[(i32, i32)]) -> String {
    let at = |(k, (x, y)): (usize, &(i32, i32))| format!("|X{0}={x}|Y{0}={y}", k + 1);
    let all: String = points.iter().enumerate().map(at).collect();
    format!(
        "|RECORD=27|LocationCount={}{all}|Color=8388608",
        points.len()
    )
}

fn open(name: &str, sheets: &[(&str, Vec<String>)]) -> H {
    let id = std::process::id();
    let dir = std::env::temp_dir().join(format!("tr-ui-nethighlight-{id}-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut project = String::from("[Design]\r\nVersion=1.0\r\n");
    for (k, (file, records)) in sheets.iter().enumerate() {
        let r: Vec<&str> = records.iter().map(String::as_str).collect();
        tr_io_refeda::sample::write_schdoc_records(&dir.join(file), &r).unwrap();
        project += &format!("[Document{}]\r\nDocumentPath={file}\r\n", k + 1);
    }
    let file = dir.join("Nets.PrjPcb");
    std::fs::write(&file, project).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&file).unwrap();
    for (d, _) in sheets.iter().rev() {
        app.open_document(d);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

/// The entries of the symbols of Left and Right joined by a wire on the top sheet, and a wire of another net.
fn three_sheets(name: &str) -> H {
    let mut top = symbol(1, 100, "L", LEFT, "SIG");
    top.extend(symbol(5, 500, "R", RIGHT, "SIG"));
    // from the entry at (3000, 4500) under the second symbol to its entry at (7000, 4500)
    top.push(wire(&[(300, 450), (400, 450), (400, 300)]));
    top.push(wire(&[(400, 300), (800, 300), (800, 450), (700, 450)]));
    top.push("|RECORD=25|Location.X=500|Location.Y=300|Text=LINK|Color=8388608".into());
    open(
        name,
        &[(TOP, top), (LEFT, channel("R1")), (RIGHT, channel("R2"))],
    )
}

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn click(h: &mut H, doc: &str, p: Point, modifiers: Modifiers, button: PointerButton) {
    let pos = h.state().project.as_ref().unwrap().views[doc].to_screen(p);
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event_modifiers(
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            },
            modifiers,
        );
    }
    h.run();
    h.run();
}

fn alt(h: &mut H, doc: &str, p: Point) {
    click(h, doc, p, Modifiers::ALT, PointerButton::Primary);
}

fn plain(h: &mut H, doc: &str, p: Point) {
    click(h, doc, p, Modifiers::NONE, PointerButton::Primary);
}

fn nets(h: &H) -> Vec<String> {
    let p = h.state().project.as_ref().unwrap();
    p.net_highlight.nets().to_vec()
}

/// Kinds of the highlighted objects of a sheet, in the order of the file.
fn kinds(h: &H, doc: &str) -> Vec<SchKind> {
    let p = h.state().project.as_ref().unwrap();
    let sheet = &p.sheets[doc].as_ref().unwrap().sheet;
    let on = p.net_highlight.objects(doc);
    on.iter().map(|id| sheet.get(*id).unwrap().kind).collect()
}

fn selected(h: &H, doc: &str) -> Vec<SchId> {
    let p = h.state().project.as_ref().unwrap();
    p.selection.get(doc).cloned().unwrap_or_default()
}

fn said(h: &H) -> String {
    h.state().messages.last().cloned().unwrap_or_default()
}

fn edit(h: &mut H, doc: &str, f: impl FnOnce(&mut tr_edit::SheetEditor)) {
    f(h.state_mut().project.as_mut().unwrap().editor(doc).unwrap());
    h.run();
    h.run();
}

const CHILD_NET: [SchKind; 3] = [SchKind::Pin, SchKind::Wire, SchKind::Port];

#[test]
fn alt_click_shows_the_net_on_three_sheets_and_free_paper_ends_it() {
    let mut h = three_sheets("three");
    alt(&mut h, TOP, at(3500.0, 4500.0));
    assert_eq!(nets(&h), ["LINK"], "{}", said(&h));
    assert_eq!(
        kinds(&h, TOP),
        [SchKind::Wire, SchKind::Wire, SchKind::NetLabel]
    );
    assert_eq!(kinds(&h, LEFT), CHILD_NET);
    assert_eq!(kinds(&h, RIGHT), CHILD_NET);
    assert!(said(&h).contains("Net LINK highlighted on 3 sheets"));
    assert!(selected(&h, TOP).is_empty(), "the selection stays");
    h.get_by_label("Highlight: LINK");
    // on another sheet: still there, a pin shows another net, a click on an object keeps it, free paper ends it
    focus_tab(&mut h, LEFT);
    alt(&mut h, LEFT, at(3000.0, 3300.0));
    assert_eq!(nets(&h), ["GND"]);
    assert!(kinds(&h, TOP).is_empty());
    assert_eq!(
        kinds(&h, RIGHT),
        [SchKind::Pin, SchKind::Wire, SchKind::PowerPort]
    );
    plain(&mut h, LEFT, at(4000.0, 2000.0));
    assert_eq!(selected(&h, LEFT).len(), 1);
    assert_eq!(nets(&h), ["GND"]);
    plain(&mut h, LEFT, at(8000.0, 6000.0));
    assert!(nets(&h).is_empty());
    // Shift+C, and Alt + click on free paper
    alt(&mut h, LEFT, at(4000.0, 2000.0));
    assert_eq!(nets(&h), ["LINK"]);
    h.key_press_modifiers(Modifiers::SHIFT, Key::C);
    h.run();
    assert!(nets(&h).is_empty());
    alt(&mut h, LEFT, at(4000.0, 2000.0));
    alt(&mut h, LEFT, at(8000.0, 6000.0));
    assert!(nets(&h).is_empty());
}

#[test]
fn the_highlight_follows_a_net_that_is_split_and_joined_again() {
    let mut h = three_sheets("split");
    alt(&mut h, TOP, at(3500.0, 4500.0));
    assert_eq!(kinds(&h, RIGHT), CHILD_NET);
    // the second wire deleted: the clicked wire goes on to the left sheet only, under another name
    let second = {
        let p = h.state().project.as_ref().unwrap();
        let sheet = &p.sheets[TOP].as_ref().unwrap().sheet;
        sheet.of_kind(SchKind::Wire).nth(1).unwrap().id
    };
    edit(&mut h, TOP, |e| {
        e.delete(&[second], "Delete");
    });
    let left = nets(&h);
    assert_eq!(left.len(), 1);
    assert_ne!(left, ["LINK"]);
    assert_eq!(kinds(&h, TOP), [SchKind::Wire]);
    assert_eq!(kinds(&h, LEFT), CHILD_NET);
    assert!(kinds(&h, RIGHT).is_empty());
    edit(&mut h, TOP, |e| assert!(e.undo()));
    assert_eq!(nets(&h), ["LINK"]);
    assert_eq!(kinds(&h, RIGHT), CHILD_NET);
    // the clicked object deleted: the highlight ends and says why
    let first = {
        let p = h.state().project.as_ref().unwrap();
        let sheet = &p.sheets[TOP].as_ref().unwrap().sheet;
        sheet.of_kind(SchKind::Wire).next().unwrap().id
    };
    edit(&mut h, TOP, |e| {
        e.delete(&[first], "Delete");
    });
    assert!(nets(&h).is_empty());
    assert!(said(&h).contains("the object it started from is gone"));
}

#[test]
fn a_sheet_placed_twice_with_different_nets_is_refused() {
    let mut top = symbol(1, 100, "A", LEFT, "SIG");
    top.extend(symbol(5, 500, "B", LEFT, "SIG"));
    top.push(wire(&[(300, 450), (400, 450)]));
    top.push("|RECORD=25|Location.X=350|Location.Y=450|Text=ONE|Color=8388608".into());
    top.push(wire(&[(700, 450), (800, 450)]));
    top.push("|RECORD=25|Location.X=750|Location.Y=450|Text=TWO|Color=8388608".into());
    let mut h = open("twice", &[(TOP, top), (LEFT, channel("R1"))]);
    focus_tab(&mut h, LEFT);
    alt(&mut h, LEFT, at(4000.0, 2000.0));
    assert!(nets(&h).is_empty());
    assert!(
        said(&h).contains("placed more than once") && said(&h).contains("(ONE, TWO)"),
        "{}",
        said(&h)
    );
    // GND is one net in both places
    alt(&mut h, LEFT, at(3000.0, 3700.0));
    assert_eq!(nets(&h), ["GND"]);
    // from the sheet above the net is known
    focus_tab(&mut h, TOP);
    alt(&mut h, TOP, at(3200.0, 4500.0));
    assert_eq!(nets(&h), ["ONE"]);
    assert_eq!(kinds(&h, LEFT), CHILD_NET);
}

#[test]
fn the_commands_of_the_menus() {
    let mut h = three_sheets("menus");
    let edit_menu = |h: &mut H| {
        h.get_by_label("Edit").click();
        h.run();
    };
    edit_menu(&mut h);
    h.get_by_label("Highlight Net  Alt+Click").click();
    h.run();
    assert_eq!(h.state().tool, Some(Tool::NetClick(NetClick::Highlight)));
    // free paper: a word, the command goes on; a net ends it
    plain(&mut h, TOP, at(9000.0, 1000.0));
    assert!(said(&h).contains("click a wire, a bus, a net label, a port or a pin"));
    assert!(h.state().tool.is_some());
    plain(&mut h, TOP, at(6000.0, 3000.0));
    assert_eq!(h.state().tool, None);
    assert_eq!(nets(&h), ["LINK"]);
    edit_menu(&mut h);
    h.get_by_label("Clear Net Highlight  Shift+C").click();
    h.run();
    assert!(nets(&h).is_empty());
    // Edit › Select › Connection: the objects on this sheet, Shift adds; the rest of this sheet is dimmed
    edit_menu(&mut h);
    h.get_by_label("Select ⏵").click();
    h.run();
    h.get_by_label("Connection").click();
    h.run();
    plain(&mut h, TOP, at(3500.0, 4500.0));
    assert_eq!(selected(&h, TOP).len(), 3);
    assert!(said(&h).contains("3 objects selected on this sheet"));
    assert!(said(&h).contains("the rest of the sheet is dimmed"));
    assert!(selected(&h, LEFT).is_empty());
    assert_eq!(nets(&h), ["LINK"]);
    assert_eq!(bright(&h, TOP), sorted(selected(&h, TOP)));
    assert!(dims(&h, TOP) && !dims(&h, LEFT) && !dims(&h, RIGHT));
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
    // the right-click menu acts on the object under the pointer
    let right = PointerButton::Secondary;
    click(&mut h, TOP, at(3500.0, 4500.0), Modifiers::NONE, right);
    h.get_by_label("Highlight Net  Alt+Click").click();
    h.run();
    assert_eq!(nets(&h), ["LINK"]);
    click(&mut h, TOP, at(3500.0, 4500.0), Modifiers::NONE, right);
    h.get_by_label("Clear Net Highlight  Shift+C").click();
    h.run();
    assert!(nets(&h).is_empty());
}

/// [`three_sheets`] with a net label X on the wire of pin 1 of each part instead of GND: two nets of one name.
fn two_local_nets(name: &str) -> H {
    let local = |part: &str| {
        let mut r = channel(part);
        r[6] = "|RECORD=25|Location.X=300|Location.Y=380|Text=X|Color=8388608".into();
        r
    };
    let mut top = symbol(1, 100, "L", LEFT, "SIG");
    top.extend(symbol(5, 500, "R", RIGHT, "SIG"));
    open(
        name,
        &[(TOP, top), (LEFT, local("R1")), (RIGHT, local("R2"))],
    )
}

const LOCAL_NET: [SchKind; 3] = [SchKind::Pin, SchKind::Wire, SchKind::NetLabel];

#[test]
fn separate_nets_of_one_name_are_highlighted_one_by_one() {
    let mut h = two_local_nets("samename");
    let p = h.state_mut().project.as_mut().unwrap();
    let design = p.compiled_design().unwrap().1;
    let x = design.nets.iter().filter(|n| n.name == "X").count();
    assert_eq!(x, 2, "the sheets keep them apart");
    for (doc, other) in [(LEFT, RIGHT), (RIGHT, LEFT)] {
        focus_tab(&mut h, doc);
        alt(&mut h, doc, at(3000.0, 3700.0));
        assert_eq!(nets(&h), ["X"]);
        assert_eq!(kinds(&h, doc), LOCAL_NET);
        assert!(kinds(&h, other).is_empty(), "{:?}", kinds(&h, other));
        let line = said(&h);
        assert!(
            line.contains("on 1 sheet ") && line.contains("another net has the same name"),
            "{line}"
        );
    }
    let label = h.state().project.as_ref().unwrap().sheets[LEFT]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(SchKind::NetLabel)
        .next()
        .unwrap()
        .id;
    let select = NetClick::Select;
    assert!(h.state_mut().net_click(LEFT, Some(label), select, false));
    let line = said(&h);
    assert!(!line.contains("the net is on"), "{line}");
}

/// The same project with View › Set Net Colors: each of the two nets has its own colour.
#[test]
fn separate_nets_of_one_name_are_coloured_one_by_one() {
    use egui::Color32;
    let (red, blue) = (Color32::RED, Color32::BLUE);
    let mut h = two_local_nets("samecolour");
    let label = |h: &H, doc: &str| {
        let sheet = &h.state().project.as_ref().unwrap().sheets[doc];
        let sheet = &sheet.as_ref().unwrap().sheet;
        sheet.of_kind(SchKind::NetLabel).next().unwrap().id
    };
    let on = |h: &H, doc: &str| -> Vec<Color32> {
        let p = h.state().project.as_ref().unwrap();
        let sheet = p.net_colours.sheet(doc);
        sheet.map_or_else(Vec::new, |s| s.values().copied().collect())
    };
    let (left, right) = (label(&h, LEFT), label(&h, RIGHT));
    assert!(h.state_mut().set_net_colour(LEFT, Some(left), Some(red)));
    assert_eq!(on(&h, LEFT), [red; 3]);
    assert!(on(&h, RIGHT).is_empty());
    // nothing to clear on the other one
    h.state_mut().set_net_colour(RIGHT, Some(right), None);
    assert!(said(&h).ends_with("Net X has no color"), "{}", said(&h));
    h.state_mut().set_net_colour(RIGHT, Some(right), Some(blue));
    assert_eq!((on(&h, LEFT), on(&h, RIGHT)), (vec![red; 3], vec![blue; 3]));
    // the object that was clicked is deleted: the wire with another such label keeps the colour of its own net
    edit(&mut h, LEFT, |ed| {
        let mut copy = ed.sheet.get(left).unwrap().clone();
        copy.location.y -= mil(100.0);
        ed.add(copy, "Label");
        ed.delete(&[left], "Delete");
    });
    assert_eq!((on(&h, LEFT), on(&h, RIGHT)), (vec![red; 3], vec![blue; 3]));
    // clearing one leaves the other and the name's colour
    h.state_mut().set_net_colour(RIGHT, Some(right), None);
    assert_eq!((on(&h, LEFT).len(), on(&h, RIGHT).len()), (3, 0));
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(p.net_colours.nets().get("X"), Some(&red));
}

/// OK in Project Options with another Net Identifier Scope: the highlight shows the net as it is now.
#[test]
fn the_highlight_follows_the_net_identifier_scope() {
    let mut h = two_local_nets("scope");
    focus_tab(&mut h, LEFT);
    alt(&mut h, LEFT, at(3000.0, 3700.0));
    assert!(kinds(&h, RIGHT).is_empty());
    let app = h.state_mut();
    app.open_project_options();
    let mut w = app.project_options.take().unwrap();
    // Global: net labels connect all sheets
    w.now.identifier_scope = "3".into();
    assert_eq!(app.project_options_apply(&w), 1);
    h.run();
    h.run();
    assert_eq!(nets(&h), ["X"]);
    assert_eq!(kinds(&h, RIGHT), LOCAL_NET);
}

fn dims(h: &H, doc: &str) -> bool {
    h.state().project.as_ref().unwrap().net_highlight.dims(doc)
}

fn bright(h: &H, doc: &str) -> Vec<SchId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .net_highlight
        .objects(doc)
}

fn sorted(mut ids: Vec<SchId>) -> Vec<SchId> {
    ids.sort_by_key(|id| id.0);
    ids
}

/// The first object of a kind on a sheet at the height `y` (mil): its location, or a point of its line.
fn object(h: &H, doc: &str, kind: SchKind, y: f64) -> SchId {
    let sheet = &h.state().project.as_ref().unwrap().sheets[doc];
    let sheet = &sheet.as_ref().unwrap().sheet;
    let there = |o: &&tr_model::sch::SchObject| {
        o.location.y == mil(y) || o.points.iter().any(|p| p.y == mil(y))
    };
    sheet.of_kind(kind).find(there).unwrap().id
}

/// Review tracetium-app#208 r1-1: two separate nets X, each with a colour. The objects of one are deleted: the other
/// keeps its own colour – whichever of the two was coloured last – and so does the name on a board.
#[test]
fn deleting_one_net_of_a_name_leaves_the_colour_of_the_other() {
    use egui::Color32;
    let (red, blue) = (Color32::RED, Color32::BLUE);
    let on = |h: &H, doc: &str| -> Vec<Color32> {
        let p = h.state().project.as_ref().unwrap();
        let sheet = p.net_colours.sheet(doc);
        sheet.map_or_else(Vec::new, |s| s.values().copied().collect())
    };
    for (tag, first) in [("gone-last", RIGHT), ("gone-first", LEFT)] {
        let mut h = two_local_nets(tag);
        let second = if first == LEFT { RIGHT } else { LEFT };
        for doc in [first, second] {
            let label = object(&h, doc, SchKind::NetLabel, 3800.0);
            let colour = if doc == LEFT { red } else { blue };
            assert!(h.state_mut().set_net_colour(doc, Some(label), Some(colour)));
        }
        assert_eq!((on(&h, LEFT), on(&h, RIGHT)), (vec![red; 3], vec![blue; 3]));
        // the wire and the label of the red net go; the pin stays with its part and touches nothing
        let gone = [
            object(&h, LEFT, SchKind::NetLabel, 3800.0),
            object(&h, LEFT, SchKind::Wire, 3400.0),
        ];
        edit(&mut h, LEFT, |ed| ed.delete(&gone, "Delete"));
        assert_eq!(
            (on(&h, LEFT), on(&h, RIGHT)),
            (vec![], vec![blue; 3]),
            "{tag}"
        );
        let p = h.state().project.as_ref().unwrap();
        assert_eq!(p.net_colours.nets().get("X"), Some(&blue), "{tag}");
        // the deleted net comes back with Undo, and its colour with it
        edit(&mut h, LEFT, |ed| {
            ed.undo();
        });
        assert_eq!(
            (on(&h, LEFT), on(&h, RIGHT)),
            (vec![red; 3], vec![blue; 3]),
            "{tag}"
        );
    }
}

/// Review tracetium-app#208 r1-3: two joined wires that reach no pin and have no name are a net to Alt + click and
/// to Select Connection.
#[test]
fn wires_without_a_net_name_are_highlighted_and_selected() {
    let mut records = channel("R1");
    records.push(wire(&[(800, 100), (900, 100)]));
    records.push(wire(&[(900, 100), (900, 200)]));
    let mut h = open("unnamed", &[(LEFT, records)]);
    alt(&mut h, LEFT, at(8500.0, 1000.0));
    assert!(nets(&h).is_empty());
    assert_eq!(kinds(&h, LEFT), [SchKind::Wire, SchKind::Wire]);
    let line = said(&h);
    assert!(
        line.contains("Wiring without a net name highlighted on 1 sheet"),
        "{line}"
    );
    assert!(dims(&h, LEFT));
    h.get_by_label("Highlight: wiring without a net name");
    // a net with a name is not part of it, nor the other way round
    alt(&mut h, LEFT, at(3000.0, 3700.0));
    assert_eq!(nets(&h), ["GND"]);
    assert_eq!(kinds(&h, LEFT).len(), 3);
    let one = object(&h, LEFT, SchKind::Wire, 1000.0);
    assert!(h
        .state_mut()
        .net_click(LEFT, Some(one), NetClick::Select, false));
    assert_eq!(selected(&h, LEFT).len(), 2);
    assert_eq!(bright(&h, LEFT), sorted(selected(&h, LEFT)));
    let line = said(&h);
    assert!(
        line.contains("Wiring without a net name: 2 objects selected on this sheet"),
        "{line}"
    );
}

/// Review tracetium-app#208 r1-4: Select Connection dims the rest of its sheet. The pins of the net stay bright
/// though they are not selected, a net that was highlighted before gives way, Shift adds, an edit keeps it and
/// Shift+C ends it.
#[test]
fn select_connection_dims_the_rest_of_its_sheet() {
    let mut h = three_sheets("selectdims");
    focus_tab(&mut h, LEFT);
    // another net is highlighted on every sheet
    alt(&mut h, LEFT, at(3000.0, 3700.0));
    assert_eq!(nets(&h), ["GND"]);
    assert!(dims(&h, LEFT) && dims(&h, TOP));
    let select = NetClick::Select;
    let sig = object(&h, LEFT, SchKind::Wire, 2000.0);
    assert!(h.state_mut().net_click(LEFT, Some(sig), select, false));
    h.run();
    assert_eq!(nets(&h), ["LINK"]);
    assert_eq!(kinds(&h, LEFT), CHILD_NET);
    assert!(dims(&h, LEFT) && !dims(&h, TOP) && !dims(&h, RIGHT));
    assert!(bright(&h, TOP).is_empty() && bright(&h, RIGHT).is_empty());
    // the pin is bright and not selected
    let chosen = sorted(selected(&h, LEFT));
    let lit = bright(&h, LEFT);
    assert_eq!(chosen.len(), 2);
    assert!(chosen.iter().all(|id| lit.contains(id)));
    assert_eq!(lit.len(), 3);
    // Shift adds GND: both stay bright
    let gnd = object(&h, LEFT, SchKind::Wire, 3400.0);
    assert!(h.state_mut().net_click(LEFT, Some(gnd), select, true));
    h.run();
    assert_eq!(nets(&h), ["LINK", "GND"]);
    assert_eq!(bright(&h, LEFT).len(), 6);
    assert_eq!(selected(&h, LEFT).len(), 4);
    // an edit elsewhere on the sheet keeps both
    edit(&mut h, LEFT, |ed| {
        let mut copy = ed.sheet.get(gnd).unwrap().clone();
        copy.points.iter_mut().for_each(|p| p.x += mil(4000.0));
        ed.add(copy, "Wire");
    });
    assert_eq!(nets(&h), ["LINK", "GND"]);
    assert_eq!(bright(&h, LEFT).len(), 6);
    assert!(dims(&h, LEFT) && !dims(&h, TOP));
    // without Shift the next connection is alone again
    assert!(h.state_mut().net_click(LEFT, Some(gnd), select, false));
    h.run();
    assert_eq!(nets(&h), ["GND"]);
    assert_eq!(bright(&h, LEFT).len(), 3);
    h.key_press_modifiers(Modifiers::SHIFT, Key::C);
    h.run();
    assert!(nets(&h).is_empty() && !dims(&h, LEFT));
}
