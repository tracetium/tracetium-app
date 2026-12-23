//! Update PCB of directive rules and sheet rooms (QUEUE Q-173), against the records RefEDA wrote in the N-056
//! measurement (reports/refeda-session Item 5b): a Width rule of a directive on net SIG and the room of Sheet1.
use tr_conn::classes::{ClassOrigin, DesignClass, DirectiveRule};
use tr_conn::compare::{compare, order, Decision, Differences};
use tr_conn::sync::*;
use tr_conn::{CompiledComponent, Netlist};
use tr_model::sch::SchId;
use tr_model::{
    mm, Board, BoardBuilder, ComponentKind, Layer, PadShape, PadShapeKind, Point, Side,
};

pub(super) fn dcomp(des: &str, pins: &[(&str, Option<&str>)]) -> CompiledComponent {
    CompiledComponent {
        designator: des.into(),
        source_designator: des.into(),
        uid_path: format!("\\U{des}"),
        uid_paths: vec![format!("\\U{des}")],
        hierarchy: vec![],
        comment: format!("c{des}"),
        footprint: "R0805".into(),
        footprint_library: "Lib.PcbLib".into(),
        lib_reference: "PART".into(),
        description: String::new(),
        kind: ComponentKind::Standard,
        doc: "Sheet1.SchDoc".into(),
        objects: vec![],
        pins: pins
            .iter()
            .map(|(p, n)| (p.to_string(), n.map(String::from)))
            .collect(),
        back: Default::default(),
        parameters: Vec::new(),
    }
}

pub(super) struct Lib;
impl FootprintSource for Lib {
    fn find(&self, name: &str, _library: &str) -> Result<Footprint, String> {
        let mut b = Board::builder(2, mm(1.6));
        let id = b.add_component("", name, Point::ORIGIN, 0.0, Side::Top);
        for (i, p) in ["1", "2"].iter().enumerate() {
            b.add_smd_pad(
                Some(id),
                p,
                Point::new(mm(2.0) * i as i64, 0),
                Layer::Copper(0),
                PadShape::Simple {
                    kind: PadShapeKind::Rect,
                    size_x: mm(1.0),
                    size_y: mm(1.0),
                    offset: Point::ORIGIN,
                },
                None,
            );
        }
        Footprint::from_board(&b.build(), id).ok_or_else(|| "bad footprint".into())
    }
}

pub(super) fn pairs(text: &str) -> Vec<(String, String)> {
    text.split('|')
        .filter(|kv| !kv.is_empty())
        .filter_map(|kv| kv.split_once('=').map(|(k, v)| (k.into(), v.into())))
        .collect()
}

/// The measured design: R1 / R2 on Sheet1, net SIG, a Width directive on SIG, Generate Rooms on.
pub(super) fn design() -> Netlist {
    let mut d = Netlist {
        components: vec![
            dcomp("R1", &[("1", None), ("2", Some("SIG"))]),
            dcomp("R2", &[("1", Some("SIG")), ("2", None)]),
        ],
        ..Default::default()
    };
    d.classes.component_classes = vec![DesignClass {
        name: "Sheet1".into(),
        members: vec!["R1".into(), "R2".into()],
        origin: ClassOrigin::Sheet,
        sources: Vec::new(),
    }];
    d.rules = vec![DirectiveRule {
        doc: "Sheet1.SchDoc".into(),
        directive: SchId(28),
        param: SchId(30),
        unique_id: "DUEYGSLA".into(),
        net: "SIG".into(),
        net_class: None,
        keys: pairs("UNIONINDEX=0|RULEKIND=Width|NETSCOPE=AnyNet|LAYERKIND=SameLayer|NAME=Schematic Width Constraint|MAXLIMIT=25mil|MINLIMIT=8mil|PREFEREDWIDTH=15mil|UNIT=Imperial"),
    }];
    d.rooms = vec!["Sheet1".into()];
    d.rules_read = true;
    d
}

/// A new board with its default Width rule (the factory record, named Width) at priority 1.
pub(super) fn board() -> BoardBuilder {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(tr_model::Rect::new(
        Point::ORIGIN,
        Point::new(mm(50.0), mm(40.0)),
    ));
    let mut rec = pairs(tr_model::rule_factory::factory_record(2).unwrap());
    tr_model::rule_record::set_key(&mut rec, "NAME", "Width");
    tr_model::rule_record::set_key(&mut rec, "UNIQUEID", "DEFWIDTH");
    b.add_rule_record(Some(2), rec);
    b
}

fn text_from(raw: &[(String, String)], first: &str) -> String {
    let i = raw.iter().position(|(k, _)| k == first).unwrap();
    raw[i..]
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("|")
}

#[test]
fn update_pcb_writes_the_measured_directive_rule_and_room_and_then_holds() {
    let d = design();
    let mut b = board();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    let rows: Vec<String> = l
        .changes
        .iter()
        .map(|c| format!("{}: {}", c.kind.group().title(), c.kind.object()))
        .collect();
    assert!(
        rows.ends_with(&[
            "Add Rooms: Room Sheet1 (Scope=InComponentClass('Sheet1'))".to_string(),
            "Add Rules: Schematic Width Constraint (Scope=InNet('SIG'))".to_string(),
        ]),
        "{rows:#?}"
    );
    // the room needs the class row, the rule the net row
    let id_of =
        |l: &ChangeList, g: Group| l.changes.iter().find(|c| c.kind.group() == g).unwrap().id;
    let room = l.get(id_of(&l, Group::AddRooms)).unwrap();
    assert!(room
        .depends_on
        .contains(&id_of(&l, Group::AddComponentClasses)));
    let rule = l.get(id_of(&l, Group::AddRules)).unwrap();
    assert!(rule.depends_on.contains(&id_of(&l, Group::AddNets)));
    assert_eq!(
        rule.probe,
        Some(Probe::Sheet("Sheet1.SchDoc".into(), vec![SchId(28)]))
    );

    let n = execute(&mut l, &d, &mut b, &Lib, &Placement::default());
    assert!(
        l.changes.iter().all(|c| c.done == Some(Ok(()))),
        "{:#?}",
        l.changes
    );
    assert_eq!(n, l.changes.len());
    let board = b.board();
    let get = |name: &str| {
        board
            .rules()
            .iter()
            .find(|r| !r.is_derived() && r.name == name)
            .unwrap()
    };
    // N-056 Item 5b, Rules6 of the board after Update PCB (WORKS in RefEDA)
    let w = get("Schematic Width Constraint");
    assert_eq!(
        text_from(&w.raw, "RULEKIND"),
        "RULEKIND=Width|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=InNet('SIG')|SCOPE2EXPRESSION=All|NAME=Schematic Width Constraint|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=DUEYGSLA|DEFINEDBYLOGICALDOCUMENT=TRUE|MAXLIMIT=25mil|MINLIMIT=8mil|PREFEREDWIDTH=15mil"
    );
    assert_eq!(w.ordinal, Some(2));
    assert_eq!(w.priority, 1);
    // "the default board Width rule moved to PRIORITY=2"
    let def = get("Width");
    assert_eq!((def.priority, def.param("PRIORITY")), (2, Some("2")));
    let r = get("Sheet1");
    let uid = r.unique_id.clone();
    assert!(
        uid.len() == 8 && uid.chars().all(|c| c.is_ascii_uppercase()),
        "{uid}"
    );
    assert_eq!(
        text_from(&r.raw, "LAYER"),
        format!(
            "LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND=RoomDefinition|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=InComponentClass('Sheet1')|SCOPE2EXPRESSION=All|NAME=Sheet1|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID={uid}|DEFINEDBYLOGICALDOCUMENT=FALSE|KIND0=0|VX0=0mil|VY0=0mil|CX0=0mil|CY0=0mil|SA0= 0.00000000000000E+0000|EA0= 0.00000000000000E+0000|R0=0mil|KIND1=0|VX1=2000mil|VY1=0mil|CX1=0mil|CY1=0mil|SA1= 0.00000000000000E+0000|EA1= 0.00000000000000E+0000|R1=0mil|KIND2=0|VX2=2000mil|VY2=1000mil|CX2=0mil|CY2=0mil|SA2= 0.00000000000000E+0000|EA2= 0.00000000000000E+0000|R2=0mil|KIND3=0|VX3=0mil|VY3=1000mil|CX3=0mil|CY3=0mil|SA3= 0.00000000000000E+0000|EA3= 0.00000000000000E+0000|R3=0mil|KIND4=0|VX4=0mil|VY4=0mil|CX4=0mil|CY4=0mil|SA4= 0.00000000000000E+0000|EA4= 0.00000000000000E+0000|R4=0mil|CONFINEMENTSTYLE=ConfineIn|FORMATCOPY=TRUE|LOCKCOMPONENTS=FALSE"
        )
    );
    // in line now: a second Update PCB proposes nothing
    let again = diff(&d, b.board(), &SyncOptions::default());
    assert!(again.is_empty(), "{:#?}", again.changes);
}

#[test]
fn a_directive_key_the_board_record_does_not_have_fails_validate_and_writes_nothing() {
    let mut d = design();
    d.rooms.clear();
    d.rules[0].keys.push(("INVENTEDKEY".into(), "1".into()));
    let mut b = board();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    execute(&mut l, &d, &mut b, &Lib, &Placement::default());
    let rule = l
        .changes
        .iter()
        .find(|c| c.kind.group() == Group::AddRules)
        .unwrap();
    let why = rule.check.clone().unwrap().unwrap_err();
    assert!(why.contains("INVENTEDKEY"), "{why}");
    assert!(b
        .board()
        .rules()
        .iter()
        .all(|r| r.name != "Schematic Width Constraint"));
}

/// Update PCB with every row on; every row is done.
pub(super) fn update(d: &Netlist, b: &mut BoardBuilder) {
    let mut l = diff(d, b.board(), &SyncOptions::default());
    execute(&mut l, d, b, &Lib, &Placement::default());
    assert!(
        l.changes.iter().all(|c| c.done == Some(Ok(()))),
        "{:#?}",
        l.changes
    );
}

pub(super) fn differences(d: &Netlist, b: &BoardBuilder) -> Differences {
    compare(d, b.board(), &SyncOptions::default())
}

/// The rule and room differences: `group: schematic side | board side`.
pub(super) fn listed(x: &Differences) -> Vec<String> {
    x.items
        .iter()
        .filter(|i| i.ty.title().contains("Rule") || i.ty.title().contains("Room"))
        .map(|i| {
            format!(
                "{}: {} | {}",
                i.ty.title(),
                i.design.as_deref().unwrap_or("-"),
                i.board.as_deref().unwrap_or("-")
            )
        })
        .collect()
}

pub(super) fn rule<'a>(b: &'a BoardBuilder, name: &str) -> &'a tr_model::Rule {
    b.board()
        .rules()
        .iter()
        .find(|r| !r.is_derived() && r.name == name)
        .unwrap_or_else(|| panic!("no rule {name}"))
}

const ROOM: &str = "Room Sheet1 (Scope=InComponentClass('Sheet1'))";
const RULE: &str = "Schematic Width Constraint (Scope=InNet('SIG'))";

#[test]
fn a_rule_and_a_room_the_board_does_not_have_fill_the_schematic_side_and_go_to_the_board() {
    let d = design();
    let mut b = board();
    let mut x = differences(&d, &b);
    assert_eq!(
        listed(&x),
        [
            format!("Extra Rules: {RULE} | -"),
            format!("Extra Room Definitions: {ROOM} | -"),
        ]
    );
    let ids: Vec<u32> = x.items.iter().map(|i| i.id).collect();
    assert_eq!(x.set_many(&ids, Decision::UpdateBoard), 0);
    let mut o = order(&x);
    execute(&mut o.board, &d, &mut b, &Lib, &Placement::default());
    assert!(o.board.changes.iter().all(|c| c.done == Some(Ok(()))));
    assert!(differences(&d, &b).is_empty());
}

#[test]
fn a_rule_changed_in_its_directive_fills_both_sides_and_makes_no_change_order() {
    let mut d = design();
    let mut b = board();
    update(&d, &mut b);
    for (k, v) in &mut d.rules[0].keys {
        if k == "MAXLIMIT" {
            *v = "30mil".into();
        }
    }
    let x = differences(&d, &b);
    assert_eq!(
        listed(&x),
        ["Changed Rule: Schematic Width Constraint: MAXLIMIT=30mil | Schematic Width Constraint: MAXLIMIT=25mil"]
    );
    let i = &x.items[0];
    assert_eq!(
        i.probe_design,
        Some(Probe::Sheet("Sheet1.SchDoc".into(), vec![SchId(28)]))
    );
    assert!(x.can(i.id, Decision::UpdateBoard).is_err());
    assert!(x.can(i.id, Decision::UpdateDesign).is_err());
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn a_directive_moved_to_another_net_is_a_changed_rule() {
    let mut d = design();
    let mut b = board();
    update(&d, &mut b);
    d.rules[0].net = "OTHER".into();
    assert_eq!(
        listed(&differences(&d, &b)),
        ["Changed Rule: Schematic Width Constraint: SCOPE1EXPRESSION=InNet('OTHER') | Schematic Width Constraint: SCOPE1EXPRESSION=InNet('SIG')"]
    );
}

#[test]
fn a_removed_directive_and_a_room_switched_off_fill_the_board_side() {
    let mut d = design();
    let mut b = board();
    update(&d, &mut b);
    d.rules.clear();
    d.rooms.clear();
    let x = differences(&d, &b);
    assert_eq!(
        listed(&x),
        [
            format!("Extra Rules: - | {RULE}"),
            format!("Extra Room Definitions: - | {ROOM}"),
        ]
    );
    for i in &x.items {
        assert!(x.can(i.id, Decision::UpdateBoard).is_err());
    }
    // the board's own Width rule is never listed; Update PCB still removes nothing
    assert!(diff(&d, b.board(), &SyncOptions::default()).is_empty());
}

#[test]
fn a_board_rule_is_not_called_extra_while_its_directive_may_be_on_a_sheet() {
    let mut d = design();
    let mut b = board();
    update(&d, &mut b);
    d.rules.clear();
    d.rules_left_out = vec!["DUEYGSLA".into()];
    assert!(differences(&d, &b).is_empty());
    d.rules_left_out.clear();
    d.rules_read = false;
    assert!(differences(&d, &b).is_empty());
}

/// Two rules of one name on SIG.
fn twins() -> Netlist {
    let mut d = design();
    d.rules[0].keys = pairs("RULEKIND=Width|NAME=TwinWidth|MAXLIMIT=20mil");
    let mut second = d.rules[0].clone();
    second.param = SchId(31);
    second.unique_id = "TWINBBBB".into();
    second.keys = pairs("RULEKIND=Width|NAME=TwinWidth|MAXLIMIT=40mil");
    d.rules.push(second);
    d
}

#[test]
fn the_second_of_two_equally_named_rules_gets_a_suffix_and_the_last_added_is_first() {
    let d = twins();
    let mut b = board();
    update(&d, &mut b);
    let of = |name: &str| {
        let r = rule(&b, name);
        (
            r.priority,
            r.unique_id.clone(),
            r.param("MAXLIMIT").unwrap_or("").to_string(),
            r.param("SCOPE1EXPRESSION").unwrap_or("").to_string(),
        )
    };
    let sig = "InNet('SIG')".to_string();
    assert_eq!(
        of("TwinWidth_1"),
        (1, "TWINBBBB".into(), "40mil".into(), sig.clone())
    );
    assert_eq!(of("TwinWidth"), (2, "DUEYGSLA".into(), "20mil".into(), sig));
    assert_eq!(rule(&b, "Width").priority, 3);
    // the suffix is no difference afterwards
    assert!(differences(&d, &b).is_empty());
}

#[test]
fn a_rule_named_like_a_rule_of_the_board_itself_is_refused() {
    let mut d = design();
    d.rules[0].keys = pairs("RULEKIND=Width|NAME=Width|MAXLIMIT=20mil");
    let mut b = board();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    execute(&mut l, &d, &mut b, &Lib, &Placement::default());
    let row = l
        .changes
        .iter()
        .find(|c| c.kind.group() == Group::AddRules)
        .unwrap();
    assert_eq!(
        row.check,
        Some(Err("a rule named Width exists already".into()))
    );
}

#[test]
fn a_rule_of_a_bus_is_scoped_to_the_net_class_the_same_order_adds() {
    let mut d = design();
    d.classes.net_classes = vec![DesignClass {
        name: "D[0..1]".into(),
        members: vec!["SIG".into()],
        origin: ClassOrigin::Bus,
        sources: Vec::new(),
    }];
    d.rules[0].net.clear();
    d.rules[0].net_class = Some("D[0..1]".into());
    let mut b = board();
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    let id_of = |g: Group| l.changes.iter().find(|c| c.kind.group() == g).unwrap().id;
    let (class, add) = (id_of(Group::AddNetClasses), id_of(Group::AddRules));
    assert_eq!(l.get(add).unwrap().depends_on, [class]);
    assert_eq!(
        l.get(add).unwrap().kind.object(),
        "Schematic Width Constraint (Scope=InNetClass('D[0..1]'))"
    );
    execute(&mut l, &d, &mut b, &Lib, &Placement::default());
    let r = rule(&b, "Schematic Width Constraint");
    assert_eq!(
        (r.param("SCOPE1EXPRESSION"), r.unique_id.as_str()),
        (Some("InNetClass('D[0..1]')"), "DUEYGSLA")
    );
    assert!(differences(&d, &b).is_empty());
}

#[test]
fn a_second_room_goes_first_and_width_rules_keep_their_own_numbers() {
    let mut d = design();
    let mut b = board();
    update(&d, &mut b);
    d.components.push(dcomp("R3", &[("1", None), ("2", None)]));
    d.classes.component_classes.push(DesignClass {
        name: "Second".into(),
        members: vec!["R3".into()],
        origin: ClassOrigin::Sheet,
        sources: Vec::new(),
    });
    d.rooms.push("Second".into());
    update(&d, &mut b);
    let p = |name: &str| rule(&b, name).priority;
    assert_eq!((p("Second"), p("Sheet1")), (1, 2));
    assert_eq!((p("Schematic Width Constraint"), p("Width")), (1, 2));
}

#[test]
fn a_new_rule_gets_a_suffix_when_its_name_is_held_by_a_rule_whose_directive_is_gone() {
    let mut d = design();
    let mut b = board();
    update(&d, &mut b);
    // the directive was deleted and placed again: another UniqueID, the same default name
    d.rules[0].unique_id = "NEWDIREC".into();
    update(&d, &mut b);
    let r = rule(&b, "Schematic Width Constraint_1");
    assert_eq!((r.priority, r.unique_id.as_str()), (1, "NEWDIREC"));
    assert_eq!(
        listed(&differences(&d, &b)),
        [format!("Extra Rules: - | {RULE}")]
    );
}

#[test]
fn keys_update_pcb_sets_itself_are_no_difference_when_the_directive_carries_them() {
    let mut d = design();
    d.rules[0].keys.extend(pairs(
        "PRIORITY=7|SCOPE1EXPRESSION=All|UNIQUEID=ELSEWHERE|DEFINEDBYLOGICALDOCUMENT=FALSE",
    ));
    let mut b = board();
    update(&d, &mut b);
    assert!(differences(&d, &b).is_empty());
}
