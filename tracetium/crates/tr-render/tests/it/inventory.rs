//! QUEUE Q-227 (render regression gate, phase 1): the sheet inventory. Every stored object of a sheet gets one verdict
//! – drawn, placeholder, container, hidden or silent – from the canvas painter itself; an object of a kind the painter
//! has no look for is drawn as the visible placeholder `unsupported: record <n>`, never dropped silently and never in
//! an invented shape. Synthetic sheets, no private data.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{
    kind_class, sheet_shapes, sheet_shapes_culled_by, unsupported_label, KindClass,
};
use tr_render::view::View;
use tr_render::{inventory, Inventory, Verdict};

/// Every variant of the model's object kinds, with two record numbers the model has no kind for. The match has no
/// `_` arm: a new variant does not compile until it is added to the list too.
fn all_kinds() -> Vec<SchKind> {
    use SchKind::*;
    let all = vec![
        Component,
        Pin,
        Label,
        Bezier,
        Polyline,
        Polygon,
        Ellipse,
        Piechart,
        RoundRect,
        EllipticalArc,
        Arc,
        Line,
        Rectangle,
        SheetSymbol,
        SheetEntry,
        PowerPort,
        Port,
        NoErc,
        NetLabel,
        Bus,
        Wire,
        TextFrame,
        Junction,
        Image,
        Sheet,
        SheetName,
        SheetFileName,
        Designator,
        BusEntry,
        Template,
        Parameter,
        ParameterSet,
        ImplementationList,
        Implementation,
        ImplMapList,
        ImplMap,
        ImplParamList,
        CompileMask,
        Other(215),
        Other(9999),
    ];
    for k in &all {
        match k {
            Component | Pin | Label | Bezier | Polyline | Polygon | Ellipse | Piechart
            | RoundRect | EllipticalArc | Arc | Line | Rectangle | SheetSymbol | SheetEntry
            | PowerPort | Port | NoErc | NetLabel | Bus | Wire | TextFrame | Junction | Image
            | Sheet | SheetName | SheetFileName | Designator | BusEntry | Template | Parameter
            | ParameterSet | ImplementationList | Implementation | ImplMapList | ImplMap
            | ImplParamList | CompileMask | Other(_) => {}
        }
    }
    all
}

/// One object of `kind` with the geometry and text its look needs, in its own cell of a grid.
fn object(id: u32, kind: SchKind) -> SchObject {
    let mut o = SchObject::new(SchId(id), kind);
    let (col, row) = ((id % 8) as f64, (id / 8) as f64);
    let at = Point::new(mil(500.0 + col * 1200.0), mil(500.0 + row * 1000.0));
    o.location = at;
    o.corner = Some(at + Point::new(mil(400.0), mil(300.0)));
    o.points = vec![
        at,
        at + Point::new(mil(200.0), 0),
        at + Point::new(mil(200.0), mil(200.0)),
        at + Point::new(mil(400.0), mil(200.0)),
    ];
    o.radius = mil(150.0);
    o.radius2 = mil(100.0);
    o.start_angle = 0.0;
    o.end_angle = 90.0;
    o.pin_length = mil(200.0);
    o.text = format!("T{id}");
    o.name = format!("N{id}");
    o.font_id = 1;
    o.show_name = true;
    o.show_designator = true;
    o
}

fn sheet(objects: Vec<SchObject>) -> Sheet {
    Sheet {
        file_name: "Zoo.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: vec![SchFont {
            name: "Arial".into(),
            size: 10,
            bold: false,
            italic: false,
            underline: false,
            rotation: 0,
        }],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

/// The zoo: object 0 is the sheet record, then one object per kind. The sheet entry is owned by the sheet symbol.
fn zoo() -> Sheet {
    let kinds = all_kinds();
    let mut objects = Vec::new();
    for (i, k) in kinds.iter().enumerate() {
        objects.push(object(i as u32, *k));
    }
    let symbol = objects
        .iter()
        .find(|o| o.kind == SchKind::SheetSymbol)
        .map(|o| o.id);
    for o in &mut objects {
        if o.kind == SchKind::SheetEntry {
            o.owner = symbol;
        }
    }
    sheet(objects)
}

fn with_painter<R>(f: impl Fn(&egui::Painter) -> R) -> R {
    let ctx = Context::default();
    let mut out = None;
    for _ in 0..2 {
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            out = Some(f(&painter));
        });
        full.textures_delta.clear();
    }
    out.unwrap()
}

fn whole_view(s: &Sheet) -> View {
    let mut v = View::new(Rect::from_min_max(
        Pos2::new(0.0, 0.0),
        Pos2::new(2200.0, 1700.0),
    ));
    v.fit(
        WRect::new(Point::ORIGIN, Point::new(s.width, s.height)),
        0.0,
    );
    v
}

fn texts(shapes: &[Shape]) -> Vec<String> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// The placeholder texts among `shapes` (the border's zone labels are texts too).
fn placeholders(shapes: &[Shape]) -> Vec<String> {
    texts(shapes)
        .into_iter()
        .filter(|t| t.starts_with("unsupported"))
        .collect()
}

fn inv(s: &Sheet) -> Inventory {
    with_painter(|p| inventory(p, s))
}

#[test]
fn a_sheet_with_one_object_of_every_kind_has_no_silent_object() {
    let s = zoo();
    let i = inv(&s);
    assert_eq!(i.objects(), s.objects.len());
    assert_eq!(i.silent(), 0, "silent objects: {:?}", i.silent_ids);
    assert!(i.silent_ids.is_empty());
    for o in &s.objects {
        let want = match kind_class(o.kind) {
            KindClass::Painted => Verdict::Drawn,
            KindClass::Container(_) => Verdict::Container,
            KindClass::Unsupported => Verdict::Placeholder,
        };
        assert_eq!(i.verdict(o.id), Some(want), "{:?}", o.kind);
    }
    // one row per record number, ascending, each object counted once
    assert!(i.rows.windows(2).all(|w| w[0].record < w[1].record));
    let counted: usize = i
        .rows
        .iter()
        .map(|r| r.drawn + r.placeholder + r.container + r.hidden + r.silent)
        .sum();
    assert_eq!(counted, s.objects.len());
    assert_eq!(i.placeholders(), 3, "pie chart + the two unknown records");
}

#[test]
fn every_kind_without_graphics_by_design_is_a_container_with_its_reason() {
    for k in all_kinds() {
        if k.is_non_graphical() {
            assert!(
                matches!(kind_class(k), KindClass::Container(why) if !why.is_empty()),
                "{k:?}"
            );
        }
    }
    assert!(matches!(
        kind_class(SchKind::Component),
        KindClass::Container(_)
    ));
    assert_eq!(kind_class(SchKind::Other(1)), KindClass::Unsupported);
}

#[test]
fn an_unsupported_object_is_drawn_as_a_placeholder_naming_its_record_number() {
    let mut a = object(1, SchKind::Other(215));
    a.points.clear();
    let b = object(2, SchKind::Other(9999));
    let s = sheet(vec![SchObject::new(SchId(0), SchKind::Sheet), a, b]);
    let (shapes, stats) = with_painter(|p| sheet_shapes(p, &whole_view(&s), &s));
    assert_eq!(stats.unsupported, 2);
    let t = texts(&shapes);
    assert_eq!(t.iter().filter(|x| x.starts_with("unsupported")).count(), 2);
    assert!(t.contains(&"unsupported: record 215".to_string()));
    assert!(t.contains(&"unsupported: record 9999".to_string()));
    assert_eq!(
        unsupported_label(SchKind::Piechart),
        "unsupported: record 9"
    );
    let i = inv(&s);
    assert_eq!(i.placeholders(), 2);
    assert_eq!(i.silent(), 0);
    // a sheet of supported kinds only draws no placeholder
    let plain = sheet(vec![
        SchObject::new(SchId(0), SchKind::Sheet),
        object(1, SchKind::Wire),
        object(2, SchKind::Label),
    ]);
    let (shapes, stats) = with_painter(|p| sheet_shapes(p, &whole_view(&plain), &plain));
    assert_eq!(stats.unsupported, 0);
    assert!(texts(&shapes).iter().all(|x| !x.starts_with("unsupported")));
}

#[test]
fn the_parts_of_an_unsupported_object_share_its_one_placeholder() {
    let owner = object(1, SchKind::Other(215));
    let mut part_a = object(2, SchKind::Other(216));
    part_a.owner = Some(SchId(1));
    let mut part_b = object(3, SchKind::Other(217));
    part_b.owner = Some(SchId(1));
    let s = sheet(vec![
        SchObject::new(SchId(0), SchKind::Sheet),
        owner,
        part_a,
        part_b,
    ]);
    let (shapes, stats) = with_painter(|p| sheet_shapes(p, &whole_view(&s), &s));
    assert_eq!(stats.unsupported, 1);
    assert_eq!(
        placeholders(&shapes),
        vec!["unsupported: record 215".to_string()]
    );
    let i = inv(&s);
    assert_eq!(
        i.placeholders(),
        3,
        "the owner and both parts are accounted for"
    );
    assert_eq!(i.silent(), 0);
}

#[test]
fn what_the_file_hides_is_hidden_and_what_is_merely_not_drawn_is_silent() {
    let mut hidden_pin = object(1, SchKind::Pin);
    hidden_pin.hidden = true;
    let mut hidden_param = object(2, SchKind::Parameter);
    hidden_param.hidden = true;
    let mut empty_label = object(3, SchKind::Label);
    empty_label.text.clear();
    let mut deleted = object(4, SchKind::Wire);
    deleted.deleted = true;
    // a component showing part 1 with a body line of part 2
    let mut comp = object(5, SchKind::Component);
    comp.current_part = 1;
    comp.part_count = 3;
    let mut other_part = object(6, SchKind::Line);
    other_part.owner = Some(SchId(5));
    other_part.owner_part = 2;
    // not drawn although nothing hides them: a line without its second point, a wire of one vertex, an entry
    // without a sheet symbol
    let mut no_corner = object(7, SchKind::Line);
    no_corner.corner = None;
    let mut one_vertex = object(8, SchKind::Wire);
    one_vertex.points.truncate(1);
    let orphan_entry = object(9, SchKind::SheetEntry);
    let s = sheet(vec![
        SchObject::new(SchId(0), SchKind::Sheet),
        hidden_pin,
        hidden_param,
        empty_label,
        deleted,
        comp,
        other_part,
        no_corner,
        one_vertex,
        orphan_entry,
    ]);
    let i = inv(&s);
    for id in [1, 2, 3, 4, 6] {
        assert_eq!(i.verdict(SchId(id)), Some(Verdict::Hidden), "object {id}");
    }
    assert_eq!(i.verdict(SchId(5)), Some(Verdict::Container));
    assert_eq!(i.silent_ids, vec![SchId(7), SchId(8), SchId(9)]);
    assert_eq!(i.silent(), 3);
    let row = |r: u32| *i.rows.iter().find(|x| x.record == r).unwrap();
    assert_eq!((row(13).hidden, row(13).silent), (1, 1));
    assert_eq!((row(27).hidden, row(27).silent), (1, 1));
    assert_eq!(row(16).silent, 1);
}

/// A title-block field `=Name` whose document parameter has no value shows nothing because the FILE says so: hidden,
/// not silent. A name nothing defines stays as written (drawn).
#[test]
fn a_special_string_with_an_empty_value_is_hidden_not_silent() {
    let param = |id: u32, name: &str, value: &str| {
        let mut p = object(id, SchKind::Parameter);
        p.name = name.into();
        p.text = value.into();
        p.hidden = true;
        p
    };
    let label = |id: u32, text: &str| {
        let mut l = object(id, SchKind::Label);
        l.text = text.into();
        l
    };
    let s = sheet(vec![
        SchObject::new(SchId(0), SchKind::Sheet),
        param(1, "DrawnBy", ""),
        param(2, "CheckedBy", ""),
        param(3, "Title", "Zoo"),
        label(4, "=DrawnBy"),
        label(5, "=checkedby"),
        label(6, "=Title"),
        label(7, "=NobodyDefinesThis"),
        label(8, "=DrawnBy+CheckedBy"),
        label(9, "=Title+DrawnBy"),
    ]);
    let i = inv(&s);
    for id in [4, 5, 8] {
        assert_eq!(i.verdict(SchId(id)), Some(Verdict::Hidden), "object {id}");
    }
    for id in [6, 7, 9] {
        assert_eq!(i.verdict(SchId(id)), Some(Verdict::Drawn), "object {id}");
    }
    assert_eq!(i.silent(), 0);
}

#[test]
fn a_placeholder_is_never_culled_while_its_text_reaches_into_the_view() {
    let a = object(1, SchKind::Other(215));
    let at = a.location;
    let s = sheet(vec![SchObject::new(SchId(0), SchKind::Sheet), a]);
    // a view that holds only the far end of the placeholder text, not its anchor
    let mut v = View::new(Rect::from_min_max(
        Pos2::new(0.0, 0.0),
        Pos2::new(800.0, 600.0),
    ));
    v.fit(
        WRect::new(
            at + Point::new(mil(300.0), mil(-200.0)),
            at + Point::new(mil(1100.0), mil(400.0)),
        ),
        0.0,
    );
    let (culled, stats) = with_painter(|p| sheet_shapes(p, &v, &s));
    let (all, _) = with_painter(|p| sheet_shapes_culled_by(p, &v, &s, None));
    assert_eq!(stats.unsupported, 1);
    assert_eq!(placeholders(&culled), placeholders(&all));
    assert_eq!(
        placeholders(&culled),
        vec!["unsupported: record 215".to_string()]
    );
}

/// Phase 2: the inventory made without a window (its own bare context) is the inventory of the canvas painter, and
/// its paint stats count the placeholders.
#[test]
fn the_headless_inventory_is_the_painters_inventory() {
    let s = zoo();
    let (headless, stats) = tr_render::inventory_headless(&s, None);
    assert_eq!(headless, inv(&s));
    assert_eq!(stats.unsupported, 3, "pie chart + the two unknown records");
    assert!(stats.objects > 0 && stats.shapes > 0);
    assert_eq!(
        headless.placeholder_records(),
        vec![(9, 1), (215, 1), (9999, 1)]
    );
    let first = headless.first_placeholder().unwrap();
    assert_eq!(s.get(first).unwrap().kind, SchKind::Piechart);
    assert!(tr_render::sheet::has_unsupported(&s));
}

/// Phase 2: the gate's own test hook – a record number judged as if nothing had been drawn for it is reported silent
/// (a painted kind and an unsupported one), everything else keeps its verdict.
#[test]
fn a_record_number_forced_undrawn_is_reported_silent() {
    let s = zoo();
    let plain = inv(&s);
    for record in [SchKind::Wire.record(), 215] {
        let (i, stats) = tr_render::inventory_headless(&s, Some(record));
        assert_eq!(i.silent(), 1, "record {record}");
        let id = i.silent_ids[0];
        assert_eq!(s.get(id).unwrap().kind.record(), record);
        for (o, v) in &plain.verdicts {
            if *o != id {
                assert_eq!(i.verdict(*o), Some(*v));
            }
        }
        // the picture itself is unchanged by the hook
        assert_eq!(stats.unsupported, 3);
    }
    // a container kind stays a container: it never had graphics to lose
    let (i, _) = tr_render::inventory_headless(&s, Some(SchKind::Component.record()));
    assert_eq!(i.silent(), 0);
}
