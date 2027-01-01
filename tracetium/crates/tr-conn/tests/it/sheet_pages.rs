//! The pages of a schematic print (Q-418): the channels of a repeated sheet and the names on every page. The
//! expected texts are the ones measured in the reference tool on a project of the same shape.
use tr_conn::sheet_pages::{pages, PageOptions, SheetPage, SheetPages};
use tr_conn::{Options, SheetIn};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

const DRAWN: PageOptions = PageOptions {
    physical: false,
    net_names: false,
};
const CHANNELS: PageOptions = PageOptions {
    physical: true,
    net_names: false,
};
const CHANNELS_AND_NETS: PageOptions = PageOptions {
    physical: true,
    net_names: true,
};

#[derive(Default)]
struct Draw(Vec<SchObject>);

impl Draw {
    fn add(&mut self, kind: SchKind, owner: Option<SchId>, x: f64, y: f64, text: &str) -> SchId {
        let id = SchId(self.0.len() as u32);
        let mut o = SchObject::new(id, kind);
        o.location = Point::mil(x, y);
        o.owner = owner;
        match kind {
            SchKind::Port | SchKind::SheetEntry => o.name = text.into(),
            _ => o.text = text.into(),
        }
        self.0.push(o);
        id
    }
    /// A part whose pin 1 connects at (x, y).
    fn part(&mut self, designator: &str, x: f64, y: f64) -> SchId {
        let part = self.add(SchKind::Component, None, x, y, "");
        self.0[part.0 as usize]
            .props
            .set("UniqueID", format!("U{designator}"));
        self.add(SchKind::Designator, Some(part), x, y + 100.0, designator);
        self.add(SchKind::Pin, Some(part), x, y, "1");
        part
    }
    fn wire(&mut self, points: &[(f64, f64)]) {
        let w = self.add(SchKind::Wire, None, 0.0, 0.0, "");
        self.0[w.0 as usize].points = points.iter().map(|(x, y)| Point::mil(*x, *y)).collect();
    }
    /// Part, wire and the port at the wire's other end, 1000 mil to the left; `label` lies on the wire.
    fn port_to_part(&mut self, port: &str, designator: &str, y: f64, label: Option<&str>) {
        self.part(designator, 3000.0, y);
        self.wire(&[(2000.0, y), (3000.0, y)]);
        self.add(SchKind::Port, None, 2000.0, y, port);
        self.0.last_mut().unwrap().props.set("SinglePoint", "T");
        if let Some(l) = label {
            self.add(SchKind::NetLabel, None, 2500.0, y, l);
        }
    }
    /// A sheet symbol with its left edge at x = 5000; its entries lie 100 mil apart below `y`. From each goes a
    /// wire 500 mil to the left.
    fn symbol(&mut self, name: &str, file: &str, y: f64, entries: &[&str]) {
        let s = self.add(SchKind::SheetSymbol, None, 5000.0, y, "");
        let o = &mut self.0[s.0 as usize];
        o.corner = Some(Point::mil(6000.0, y - 1000.0));
        o.props.set("UniqueID", format!("S{name}"));
        self.add(SchKind::SheetName, Some(s), 5000.0, y, name);
        self.add(SchKind::SheetFileName, Some(s), 5000.0, y, file);
        for (i, e) in entries.iter().enumerate() {
            let down = 100.0 * (i + 1) as f64;
            self.add(SchKind::SheetEntry, Some(s), 0.0, 0.0, e);
            self.0.last_mut().unwrap().radius = mil(down);
            self.wire(&[(4500.0, y - down), (5000.0, y - down)]);
        }
    }
    fn label(&mut self, x: f64, y: f64, text: &str) {
        self.add(SchKind::NetLabel, None, x, y, text);
    }
    fn sheet(self, name: &str) -> (String, Sheet) {
        let sheet = Sheet {
            file_name: name.into(),
            width: mil(11000.0),
            height: mil(8500.0),
            fonts: Vec::new(),
            snap_grid: mil(100.0),
            visible_grid: mil(100.0),
            area_color: 0,
            border: true,
            objects: self.0,
            header: Props::default(),
            raw_header: None,
            additional: Vec::new(),
        };
        (name.into(), sheet)
    }
}

/// Three channels IN1 to IN3 of CHAN, one bus on the top sheet, a local label, a net without a name, a power net.
fn project() -> Vec<(String, Sheet)> {
    let mut top = Draw::default();
    // drawn in another order than their names
    for (n, y) in [(2, 8000.0), (3, 6500.0), (1, 5000.0)] {
        top.symbol(&format!("IN{n}"), "CHAN.SchDoc", y, &["SIG", "SIG2", "COM"]);
        // the wire of SIG leaves the bus STACK[1..3]
        top.label(4600.0, y - 100.0, &format!("STACK{n}"));
        top.label(4600.0, y - 200.0, &format!("SENSE{n}"));
        top.label(4600.0, y - 300.0, "BUS_COM");
    }
    let bus = top.add(SchKind::Bus, None, 0.0, 0.0, "");
    top.0[bus.0 as usize].points = vec![Point::mil(4000.0, 8000.0), Point::mil(4000.0, 4000.0)];
    top.label(4000.0, 4500.0, "STACK[1..3]");
    top.symbol("ONE", "SINGLE.SchDoc", 3000.0, &["PIN_A", "PIN_B"]);
    top.label(4600.0, 2900.0, "I2C_SCL");
    top.part("J6", 4500.0, 2800.0);

    let mut chan = Draw::default();
    chan.port_to_part("SIG", "R1", 5000.0, None);
    chan.port_to_part("SIG2", "R11", 4500.0, Some("LOC2"));
    chan.port_to_part("COM", "R3", 4000.0, None);
    chan.part("R5", 3000.0, 3500.0);
    chan.wire(&[(2000.0, 3500.0), (3000.0, 3500.0)]);
    chan.label(2500.0, 3500.0, "ID_SENS");
    chan.part("R7", 3000.0, 3000.0);
    chan.add(SchKind::PowerPort, None, 3000.0, 3000.0, "GND");

    let mut single = Draw::default();
    single.port_to_part("PIN_A", "Q1", 5000.0, None);
    single.port_to_part("PIN_B", "Q2", 4500.0, None);
    vec![
        top.sheet("TOP.SchDoc"),
        chan.sheet("CHAN.SchDoc"),
        single.sheet("SINGLE.SchDoc"),
    ]
}

fn run(project: &[(String, Sheet)], show: PageOptions) -> SheetPages {
    run_with(project, show, &Options::default())
}

fn run_with(project: &[(String, Sheet)], show: PageOptions, opts: &Options) -> SheetPages {
    let sheets: Vec<SheetIn> = project
        .iter()
        .map(|(doc, sheet)| SheetIn { doc, sheet })
        .collect();
    pages(&sheets, opts, show)
}

fn titles(p: &SheetPages) -> Vec<&str> {
    p.pages.iter().map(|p| p.title.as_str()).collect()
}

/// What the page shows for the object drawn as `drawn`.
fn shown<'a>(project: &[(String, Sheet)], page: &'a SheetPage, drawn: &str) -> &'a str {
    let sheet = &project[page.sheet].1;
    let of = |k: SchKind, text: fn(&SchObject) -> &str| {
        sheet
            .of_kind(k)
            .find(|o| text(o) == drawn)
            .map(|o| page.texts[&o.id].as_str())
    };
    of(SchKind::Designator, |o| &o.text)
        .or_else(|| of(SchKind::NetLabel, |o| &o.text))
        .or_else(|| of(SchKind::Port, |o| &o.name))
        .unwrap_or_else(|| panic!("nothing is drawn as {drawn}"))
}

/// Measurement-faithful Project E shape: `Repeat(IN,1,3)` of CHAN, `Repeat(SIG)` / `Repeat(SIG2)` wired via bus
/// entries into `STACK[1..3]` and `SENSE[1..3]`, shared `COM` / `BUS_COM`, and single sheet `ONE`.
fn measured_project() -> Vec<(String, Sheet)> {
    let mut top = Draw::default();
    top.symbol(
        "Repeat(IN,1,3)",
        "CHAN.SchDoc",
        7000.0,
        &["Repeat(SIG)", "Repeat(SIG2)", "COM"],
    );
    let bus_wire =
        |top: &mut Draw, y: f64, bus_y: (f64, f64), entry_y: f64, wire_lbl: &str, bus_lbl: &str| {
            top.label(4500.0, y, wire_lbl);
            top.wire(&[(4100.0, y), (4500.0, y)]);
            let entry = top.add(SchKind::BusEntry, None, 4000.0, entry_y, "");
            top.0[entry.0 as usize].corner = Some(Point::mil(4100.0, y));
            let bus = top.add(SchKind::Bus, None, 0.0, 0.0, "");
            top.0[bus.0 as usize].points =
                vec![Point::mil(4000.0, bus_y.0), Point::mil(4000.0, bus_y.1)];
            top.label(4000.0, (bus_y.0 + bus_y.1) / 2.0, bus_lbl);
        };
    bus_wire(
        &mut top,
        6900.0,
        (7000.0, 7500.0),
        7000.0,
        "STACK",
        "STACK[1..3]",
    );
    bus_wire(
        &mut top,
        6800.0,
        (6700.0, 6200.0),
        6700.0,
        "SENSE",
        "SENSE[1..3]",
    );
    top.label(4600.0, 6700.0, "BUS_COM");
    top.symbol("ONE", "SINGLE.SchDoc", 3000.0, &["PIN_A", "PIN_B"]);
    top.label(4600.0, 2900.0, "I2C_SCL");
    top.part("J6", 4500.0, 2800.0);

    let mut chan = Draw::default();
    chan.port_to_part("SIG", "R1", 5000.0, None);
    chan.port_to_part("SIG2", "R11", 4500.0, Some("LOC2"));
    chan.port_to_part("COM", "R3", 4000.0, None);
    chan.part("R5", 3000.0, 3500.0);
    chan.wire(&[(2000.0, 3500.0), (3000.0, 3500.0)]);
    chan.label(2500.0, 3500.0, "ID_SENS");
    chan.part("R7", 3000.0, 3000.0);
    chan.add(SchKind::PowerPort, None, 3000.0, 3000.0, "GND");

    let mut single = Draw::default();
    single.port_to_part("PIN_A", "Q1", 5000.0, None);
    single.port_to_part("PIN_B", "Q2", 4500.0, None);
    vec![
        top.sheet("TOP.SchDoc"),
        chan.sheet("CHAN.SchDoc"),
        single.sheet("SINGLE.SchDoc"),
    ]
}

/// The cells of the measured table, for all three channels.
#[test]
fn names_on_the_pages_follow_the_two_options() {
    let p = measured_project();
    let chan = ["R1", "ID_SENS", "LOC2", "SIG", "SIG2", "COM"];
    let single = ["PIN_A", "PIN_B"];
    let texts = |page: &SheetPage, drawn: &[&str]| -> Vec<String> {
        let of = |d: &&str| shown(&p, page, d).to_string();
        drawn.iter().map(of).collect()
    };

    let off = run(&p, DRAWN);
    assert_eq!(
        titles(&off),
        ["TOP.SchDoc", "CHAN.SchDoc", "SINGLE.SchDoc"],
        "one page per sheet"
    );
    assert_eq!(texts(&off.pages[1], &chan), chan);
    assert_eq!(texts(&off.pages[2], &single), single);

    let on = run(&p, CHANNELS);
    assert_eq!(
        titles(&on),
        [
            "TOP.SchDoc(TOP)",
            "CHAN.SchDoc(IN1)",
            "CHAN.SchDoc(IN2)",
            "CHAN.SchDoc(IN3)",
            "SINGLE.SchDoc(ONE)",
        ]
    );
    for n in 1..=3 {
        let page = &on.pages[n];
        assert_eq!(page.channel.as_deref(), Some(format!("IN{n}").as_str()));
        assert_eq!(shown(&p, page, "R1"), format!("R1_IN{n}"));
        assert_eq!(texts(page, &chan[1..]), chan[1..]);
    }
    assert_eq!(texts(&on.pages[4], &single), single);

    let nets = run(&p, CHANNELS_AND_NETS);
    assert_eq!(titles(&nets), titles(&on));
    for n in 1..=3 {
        let want = [
            format!("R1_IN{n}"),
            format!("ID_SENS_IN{n}"),
            format!("SENSE{n}"),
            format!("STACK{n}"),
            format!("SENSE{n}"),
            "BUS_COM".to_string(),
        ];
        assert_eq!(texts(&nets.pages[n], &chan), want);
    }
    // the project does not let ports name nets (measured)
    assert_eq!(texts(&nets.pages[4], &single), ["I2C_SCL", "NetJ6_1"]);
    let sheets: Vec<SheetIn> = p
        .iter()
        .map(|(doc, sheet)| SheetIn { doc, sheet })
        .collect();
    let nl = tr_conn::compile(&sheets, &Options::default());
    assert_eq!(nl.net_of("J6", "1").unwrap().name, "NetJ6_1");
    // the labels of the buses themselves stay as drawn
    assert_eq!(shown(&p, &nets.pages[0], "STACK[1..3]"), "STACK[1..3]");
    assert_eq!(shown(&p, &nets.pages[0], "SENSE[1..3]"), "SENSE[1..3]");
    assert_eq!(nets.notes, Vec::<String>::new());
}

/// Plain labels outside a channel (not bus elements of `Repeat(...)`) still compete alphabetically.
#[test]
fn plain_labels_without_a_bus_still_follow_the_alphabet() {
    let p = project();
    let nets = run(&p, CHANNELS_AND_NETS);
    for n in 1..=3 {
        let want = format!("LOC2_IN{n}");
        assert_eq!(shown(&p, &nets.pages[n], "LOC2"), want);
        assert_eq!(shown(&p, &nets.pages[n], "SIG2"), want);
    }
}

/// Bookmarks are for the last channel only, by its name and not by its place on the sheet.
#[test]
fn only_the_last_channel_has_bookmarks() {
    let marked = |p: &SheetPages| -> Vec<String> {
        let marked = p.pages.iter().filter(|p| p.bookmarked);
        marked.map(|p| p.title.clone()).collect()
    };
    assert_eq!(
        marked(&run(&project(), CHANNELS)),
        ["TOP.SchDoc(TOP)", "CHAN.SchDoc(IN3)", "SINGLE.SchDoc(ONE)"]
    );
    assert_eq!(run(&project(), DRAWN).pages.len(), 3);
    assert!(run(&project(), DRAWN).pages.iter().all(|p| p.bookmarked));
    // names in the order they are drawn → the last one, both measured
    let ks: Vec<String> = (1..=11).map(|n| format!("K{n}")).collect();
    let ks: Vec<&str> = ks.iter().map(String::as_str).collect();
    for (names, last) in [(vec!["ZED", "ABC", "MID"], "ZED"), (ks, "K11")] {
        let mut top = Draw::default();
        for (i, n) in names.iter().enumerate() {
            top.symbol(n, "C.SchDoc", 7000.0 - 1500.0 * i as f64, &["P"]);
        }
        let mut c = Draw::default();
        c.port_to_part("P", "R1", 5000.0, None);
        let p = vec![top.sheet("T.SchDoc"), c.sheet("C.SchDoc")];
        let on = run(&p, CHANNELS);
        assert_eq!(on.pages.len(), names.len() + 1);
        assert_eq!(
            marked(&on),
            ["T.SchDoc(T)".to_string(), format!("C.SchDoc({last})")]
        );
    }
}

/// Every page knows the page with its sheet symbol, also when the parent sheet comes later in the project.
#[test]
fn a_page_names_the_page_above_it() {
    let mut p = project();
    p.reverse();
    let parents =
        |s: &SheetPages| -> Vec<Option<usize>> { s.pages.iter().map(|p| p.parent).collect() };
    // SINGLE, CHAN, TOP
    assert_eq!(parents(&run(&p, DRAWN)), [Some(2), Some(2), None]);
    // SINGLE, IN1, IN2, IN3, TOP
    assert_eq!(
        parents(&run(&p, CHANNELS)),
        [Some(4), Some(4), Some(4), Some(4), None]
    );
}

/// Not measured for this shape: two channels, each with two channels of its own. Every placement is a page below its own
/// parent, with the names the compiler counts through the design.
#[test]
fn channels_inside_channels_are_pages() {
    let mut top = Draw::default();
    top.symbol("OU1", "OU.SchDoc", 7000.0, &["P"]);
    top.symbol("OU2", "OU.SchDoc", 5000.0, &["P"]);
    let mut ou = Draw::default();
    ou.symbol("INN1", "INN.SchDoc", 7000.0, &["P"]);
    ou.symbol("INN2", "INN.SchDoc", 5000.0, &["P"]);
    ou.add(SchKind::Port, None, 4500.0, 6900.0, "P");
    let mut inn = Draw::default();
    inn.port_to_part("P", "Q1", 5000.0, None);
    let p = vec![
        top.sheet("T.SchDoc"),
        ou.sheet("OU.SchDoc"),
        inn.sheet("INN.SchDoc"),
    ];
    let on = run(&p, CHANNELS_AND_NETS);
    let got: Vec<_> = on
        .pages
        .iter()
        .map(|p| {
            (
                p.title.as_str(),
                p.channel.as_deref(),
                p.parent,
                p.bookmarked,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("T.SchDoc(T)", None, None, true),
            ("OU.SchDoc(OU1)", Some("OU1"), Some(0), false),
            ("OU.SchDoc(OU2)", Some("OU2"), Some(0), true),
            ("INN.SchDoc(INN1)", Some("INN11"), Some(1), false),
            ("INN.SchDoc(INN2)", Some("INN21"), Some(1), false),
            ("INN.SchDoc(INN1)", Some("INN12"), Some(2), false),
            ("INN.SchDoc(INN2)", Some("INN22"), Some(2), true),
        ]
    );
    let q1: Vec<&str> = on.pages[3..].iter().map(|x| shown(&p, x, "Q1")).collect();
    assert_eq!(q1, ["Q1_INN11", "Q1_INN21", "Q1_INN12", "Q1_INN22"]);
    assert_eq!(on.notes, Vec::<String>::new());
}

/// Measured in Q-418 addendum and R22: nested bookmark titles use the symbol's local name in its parent while
/// designators, local labels and `channel` use the globally numbered room.
#[test]
fn nested_repeat_bookmark_uses_local_name_and_global_room() {
    let nested = |inner_sym: &str| {
        let mut top = Draw::default();
        top.symbol("Repeat(OU,1,2)", "OUT.SchDoc", 7000.0, &["P"]);
        let mut outer = Draw::default();
        outer.symbol(inner_sym, "LC.SchDoc", 7000.0, &["P"]);
        outer.add(SchKind::Port, None, 4500.0, 6900.0, "P");
        let mut inner = Draw::default();
        inner.port_to_part("P", "Q1", 5000.0, None);
        inner.part("R5", 3000.0, 3500.0);
        inner.wire(&[(2000.0, 3500.0), (3000.0, 3500.0)]);
        inner.label(2500.0, 3500.0, "LOC");
        vec![
            top.sheet("TOP.SchDoc"),
            outer.sheet("OUT.SchDoc"),
            inner.sheet("LC.SchDoc"),
        ]
    };

    // Case 1 (Q-418 addendum): Repeat(OU,1,2) -> Repeat(INN,1,2)
    let p = nested("Repeat(INN,1,2)");
    let on = run(&p, CHANNELS_AND_NETS);
    let lc: Vec<_> = on.pages.iter().filter(|x| x.sheet == 2).collect();
    assert_eq!(lc.len(), 4);
    let summary: Vec<_> = lc
        .iter()
        .map(|x| {
            (
                x.title.as_str(),
                x.channel.as_deref(),
                x.parent,
                x.bookmarked,
                shown(&p, x, "Q1"),
                shown(&p, x, "LOC"),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "LC.SchDoc(INN1)",
                Some("INN1"),
                Some(1),
                false,
                "Q1_INN1",
                "LOC_INN1"
            ),
            (
                "LC.SchDoc(INN2)",
                Some("INN2"),
                Some(1),
                false,
                "Q1_INN2",
                "LOC_INN2"
            ),
            (
                "LC.SchDoc(INN1)",
                Some("INN3"),
                Some(2),
                false,
                "Q1_INN3",
                "LOC_INN3"
            ),
            (
                "LC.SchDoc(INN2)",
                Some("INN4"),
                Some(2),
                true,
                "Q1_INN4",
                "LOC_INN4"
            ),
        ]
    );

    // Case 2 (R22): Repeat(OU,1,2) -> plain INN
    let p2 = nested("INN");
    let on2 = run(&p2, CHANNELS_AND_NETS);
    let last2 = on2
        .pages
        .iter()
        .find(|x| x.sheet == 2 && x.bookmarked)
        .unwrap();
    assert_eq!(last2.title, "LC.SchDoc(INN)");
    assert_eq!(last2.channel.as_deref(), Some("INN2"));
    assert_eq!(shown(&p2, last2, "Q1"), "Q1_INN2");
    assert_eq!(shown(&p2, last2, "LOC"), "LOC_INN2");
}

/// `Repeat(IN,1,3)` is a page per channel. What the pages cannot show is said and no sheet is lost.
#[test]
fn every_sheet_has_a_page_and_what_is_missing_is_reported() {
    let mut top = Draw::default();
    top.symbol("Repeat(IN,1,3)", "C.SchDoc", 7000.0, &["P"]);
    top.symbol("Repeat(X,3)", "D.SchDoc", 3000.0, &["P"]);
    top.symbol("BOTH", "A.SchDoc;B.SchDoc", 5000.0, &["P"]);
    let part = |port: &str, designator: &str| {
        let mut d = Draw::default();
        d.port_to_part(port, designator, 5000.0, None);
        d
    };
    let mut own = part("P", "R4");
    own.symbol("AGAIN", "LOOP.SchDoc", 7000.0, &["P"]);
    let p = vec![
        top.sheet("T.SchDoc"),
        part("P", "R1").sheet("C.SchDoc"),
        part("P", "R2").sheet("A.SchDoc"),
        part("P", "R3").sheet("B.SchDoc"),
        own.sheet("LOOP.SchDoc"),
        part("P", "R5").sheet("D.SchDoc"),
    ];
    let on = run(&p, CHANNELS);
    let of: Vec<usize> = on.pages.iter().map(|p| p.sheet).collect();
    assert_eq!(of, [0, 1, 1, 1, 2, 3, 4, 5]);
    let r1: Vec<&str> = on.pages[1..4].iter().map(|x| shown(&p, x, "R1")).collect();
    assert_eq!(r1, ["R1_IN1", "R1_IN2", "R1_IN3"]);
    assert_eq!(shown(&p, &on.pages[6], "R4"), "R4");
    let said = |text: &str| on.notes.iter().any(|n| n.contains(text));
    assert!(said("Repeat(X,3)"), "{:?}", on.notes);
    assert!(said("several files"), "{:?}", on.notes);
    assert!(said("LOOP.SchDoc"), "{:?}", on.notes);
    assert_eq!(on.notes.len(), 3, "{:?}", on.notes);
}

/// The designators given on the board (the annotation file) are the ones on the pages.
#[test]
fn a_designator_changed_on_the_board_is_on_its_page() {
    let p = project();
    let mut opts = Options::default();
    opts.board_designators
        .insert("\\SIN2\\UR1".into(), "R100".into());
    let on = run_with(&p, CHANNELS, &opts);
    let r1: Vec<&str> = on.pages[1..4].iter().map(|x| shown(&p, x, "R1")).collect();
    assert_eq!(r1, ["R1_IN1", "R100", "R1_IN3"]);
}
