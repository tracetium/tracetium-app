//! Query language (QUEUE Q-041 phase 1): grammar, three-valued evaluation, errors with columns, KB edge cases.
use tr_model::query::{is_known_name, parse, suggest, wildcard, ErrorKind, Expr, Facts};
use tr_model::Layer;

fn track<'a>() -> Facts<'a> {
    Facts {
        net: Some("GND"),
        net_classes: &["PWR", "Power Nets"],
        component: None,
        diff_pair: None,
        kind: Some("Track"),
        layer: Some(Layer::Copper(0)),
        copper_count: Some(4),
        width: Some(tr_model::mm(0.25)),
        polygon: Some(None),
        keepout: Some(false),
        ..Default::default()
    }
}

fn th_pad<'a>() -> Facts<'a> {
    Facts {
        net: Some("USB_DP"),
        net_classes: &[],
        component: Some("J3"),
        diff_pair: Some("USB_D"),
        kind: Some("Pad"),
        layer: Some(Layer::MultiLayer),
        copper_count: Some(4),
        footprint: Some("USB-C-16P"),
        component_classes: Some(&["Connectors"]),
        pad_name: Some("J3-A6"),
        pad_classes: Some(&["Shield"]),
        diff_pair_classes: Some(&["USB"]),
        hole: Some(tr_model::mm(0.6)),
        comp_pin_count: Some(16),
        ..Default::default()
    }
}

fn m(q: &str, f: &Facts) -> Option<bool> {
    parse(q).unwrap_or_else(|e| panic!("{q}: {e}")).matches(f)
}

#[test]
fn table_of_expressions() {
    let (t, p) = (track(), th_pad());
    let rows: &[(&str, &Facts, Option<bool>)] = &[
        ("All", &t, Some(true)),
        ("all", &t, Some(true)),
        ("Not All", &t, Some(false)),
        ("True", &t, Some(true)),
        ("IsTrack", &t, Some(true)),
        ("IsTrack = True", &t, Some(true)),
        ("IsTrack = 'True'", &t, Some(true)),
        ("IsTrack = False", &t, Some(false)),
        ("IsTrack <> True", &t, Some(false)),
        ("IsPad", &t, Some(false)),
        ("IsPad", &p, Some(true)),
        ("IsThruPin", &p, Some(true)),
        ("IsSMTPin", &p, Some(false)),
        ("IsSMDPad or IsVia", &p, Some(false)),
        ("IsElectrical or IsPoly", &t, Some(true)),
        ("InNet('GND')", &t, Some(true)),
        ("InNet('gnd')", &t, Some(false)),
        ("InNet('G*')", &t, Some(true)),
        ("InNet('G?D')", &t, Some(true)),
        ("InNet('+5V','GND')", &t, Some(true)),
        ("InNet('+5V','+3V3')", &t, Some(false)),
        ("InNetClass('PWR')", &t, Some(true)),
        ("InNetClass('Power Nets')", &t, Some(true)),
        ("InNetClass('Data')", &t, Some(false)),
        ("InAnyNet", &t, Some(true)),
        ("InAnyComponent", &t, Some(false)),
        ("IsFree", &t, Some(true)),
        ("InComponent('J3')", &p, Some(true)),
        ("InComponent('J*')", &p, Some(true)),
        ("InComponent('U1','U2')", &p, Some(false)),
        ("InComponentClass('Connectors')", &p, Some(true)),
        ("InComponentClass('Connectors')", &t, Some(false)),
        ("HasFootprint('USB*')", &p, Some(true)),
        ("HasFootprint('0603')", &p, Some(false)),
        ("HasFootprint('0603')", &t, Some(false)),
        ("HasPad('J3-A6')", &p, Some(true)),
        ("HasPad('*-A?')", &p, Some(true)),
        ("InPadClass('Shield')", &p, Some(true)),
        ("(IsPad) AND (InPadClass('Shield'))", &p, Some(true)),
        ("InDifferentialPair('USB_D')", &p, Some(true)),
        ("InAnyDifferentialPair", &p, Some(true)),
        ("InAnyDifferentialPair", &t, Some(false)),
        ("InDifferentialPairClass('USB')", &p, Some(true)),
        ("InDifferentialPairClass('USB')", &t, Some(false)),
        ("InPolygon", &t, Some(false)),
        ("InPoly", &t, Some(false)),
        ("InPolygon", &p, None),
        ("IsKeepOut", &t, Some(false)),
        ("IsKeepOut", &p, None),
        // precedence: And binds tighter than Or, Not tighter than And
        ("IsPad Or IsTrack And InNet('X')", &t, Some(false)),
        ("(IsPad Or IsTrack) And InNet('GND')", &t, Some(true)),
        ("Not IsPad And IsTrack", &t, Some(true)),
        ("Not (IsPad Or IsTrack)", &t, Some(false)),
        ("IsPad Xor IsTrack", &t, Some(true)),
        ("IsTrack && InNet('GND')", &t, Some(true)),
        ("IsPad || IsTrack", &t, Some(true)),
        // comparisons need brackets, exactly as in the reference
        ("(Net = 'GND') And (IsTrack)", &t, Some(true)),
        ("Net = 'GND'", &t, Some(true)),
        ("Net <> 'GND'", &t, Some(false)),
        ("N = 'GND'", &t, Some(true)),
        ("Net Like 'g*'", &t, Some(true)),
        ("Net Like 'G?'", &t, Some(false)),
        ("Component = 'Free'", &t, Some(true)),
        ("Component = 'J3'", &p, Some(true)),
        ("CompPinCount < 5", &p, Some(false)),
        ("CompPinCount >= 16", &p, Some(true)),
        ("CompPinCount Between 10 And 20", &p, Some(true)),
        ("CompPinCount Between 1 And 4", &p, Some(false)),
        ("(CompPinCount Between 10 And 20) And IsPad", &p, Some(true)),
        ("CompPinCount Div 5 = 3", &p, Some(true)),
        ("CompPinCount Mod 5 = 1", &p, Some(true)),
        ("CompPinCount * 2 + 1 = 33", &p, Some(true)),
        ("-CompPinCount < 0", &p, Some(true)),
        ("CompPinCount = '16'", &p, Some(true)),
        ("2 ^ 3 = 8", &p, Some(true)),
        ("1.5e1 = 15", &p, Some(true)),
        // lengths: only with an explicit unit
        ("AsMM(Width) = 0.25", &t, Some(true)),
        ("AsMM(Width) < 0.2", &t, Some(false)),
        ("AsMils(Width) Between 9 And 10", &t, Some(true)),
        ("Width < 10", &t, None),
        ("AsMM(HoleSize) > 0.5", &p, Some(true)),
        ("AsMM(Hole) > 0.5", &p, Some(true)),
        // three-valued logic
        ("IsKeepOut Or IsPad", &p, Some(true)),
        ("IsKeepOut And IsVia", &p, Some(false)),
        ("IsKeepOut And IsPad", &p, None),
        ("Not IsKeepOut", &p, None),
        ("WithinRoom('Neck Down')", &t, None),
        ("TouchesRoom('A','B')", &t, None),
        ("IsBGA", &p, None),
        ("NoSuchKeyword", &p, None),
        ("NoSuchFunction('x') Or IsPad", &p, Some(true)),
        // quotes doubled inside a string
        ("InNet('Paul''s LCD_Light')", &t, Some(false)),
    ];
    for (q, f, want) in rows {
        assert_eq!(m(q, f), *want, "{q}");
    }
    assert!(rows.len() >= 80, "table has {} rows", rows.len());
}

/// KB-0203: a through-hole pad / via lives on Multi-Layer – `OnLayer('Top Layer')` does not match it,
/// `ExistsOnLayer('Top Layer')` does.
#[test]
fn kb_0203_on_layer_versus_exists_on_layer() {
    let (t, mut p) = (track(), th_pad());
    assert_eq!(m("OnLayer('Top Layer')", &t), Some(true));
    assert_eq!(m("OnLayer('TopLayer')", &t), Some(true));
    assert_eq!(m("OnLayer('top layer')", &t), Some(true));
    assert_eq!(m("OnLayer('Bottom Layer')", &t), Some(false));
    assert_eq!(m("ExistsOnLayer('Top Layer')", &t), Some(true));
    assert_eq!(m("ExistsOnLayer('Bottom Layer')", &t), Some(false));
    assert_eq!(m("OnTopLayer", &t), Some(true));
    assert_eq!(m("OnBottomLayer", &t), Some(false));
    assert_eq!(m("OnOutside", &t), Some(true));
    assert_eq!(m("OnCopper", &t), Some(true));

    assert_eq!(
        m("OnLayer('Top Layer')", &p),
        Some(false),
        "multi-layer pad"
    );
    assert_eq!(m("OnLayer('Multi-Layer')", &p), Some(true));
    assert_eq!(m("OnLayer('MultiLayer')", &p), Some(true));
    assert_eq!(m("OnMultiLayer", &p), Some(true));
    assert_eq!(
        m("OnOutside", &p),
        Some(false),
        "documented: not multi-layer"
    );
    assert_eq!(
        m("ExistsOnLayer('Top Layer')", &p),
        None,
        "not decided without the list of layers the pad has a shape on"
    );
    let all = ["Top Layer", "GND Plane", "Signal 2", "Bottom Layer"];
    p.exists_on = Some(&all);
    assert_eq!(m("ExistsOnLayer('Top Layer')", &p), Some(true));
    assert_eq!(m("ExistsOnLayer('Signal 2')", &p), Some(true));
    assert_eq!(m("ExistsOnLayer('Top Overlay')", &p), Some(false));

    // a custom layer name cannot be judged from the default names
    assert_eq!(m("OnLayer('GND Plane')", &t), None);
    let mut inner = track();
    inner.layer = Some(Layer::Copper(1));
    inner.layer_name = Some("GND Plane");
    assert_eq!(m("OnLayer('GND Plane')", &inner), Some(true));
    assert_eq!(m("OnLayer('Top Layer')", &inner), Some(false));
    assert_eq!(m("Layer = 'GND Plane'", &inner), Some(true));
}

/// KB-0298 / KB-0295 / KB-0179 / KB-0293: every syntax error has a kind and the column of the problem.
#[test]
fn errors_name_the_column() {
    let rows: &[(&str, ErrorKind, usize)] = &[
        ("InNet('LCD_Light)", ErrorKind::UnterminatedString, 7),
        (
            "InNet('Paul's LCD_Light')",
            ErrorKind::UnterminatedString,
            24,
        ),
        ("InNet(''LCD_Light'')", ErrorKind::MissingCloseParen, 9),
        ("(IsPad And IsVia", ErrorKind::MissingCloseParen, 17),
        ("IsPad IsVia", ErrorKind::UnexpectedToken, 7),
        ("IsPad And", ErrorKind::UnexpectedEnd, 10),
        ("IsPad And )", ErrorKind::UnexpectedToken, 11),
        ("InNet('A';'B')", ErrorKind::UnexpectedChar, 10),
        ("", ErrorKind::Empty, 1),
        ("   ", ErrorKind::Empty, 1),
        ("And IsPad", ErrorKind::UnexpectedToken, 1),
        ("CompPinCount Between 1 4", ErrorKind::UnexpectedToken, 24),
        ("IsPad = ", ErrorKind::UnexpectedEnd, 9),
    ];
    for (q, kind, column) in rows {
        let e = parse(q).expect_err(q);
        assert_eq!((e.kind, e.column), (*kind, *column), "{q}: {e}");
    }
    let e = parse("InNet('LCD_Light)").unwrap_err();
    assert_eq!(e.to_string(), "column 7: missing closing quote");
    let e = parse("IsPad IsVia").unwrap_err();
    assert_eq!(e.to_string(), "column 7: unexpected \"IsVia\"");
}

/// KB-0295: a misspelled keyword parses (the grammar cannot know every name) but is reported with a suggestion.
#[test]
fn unknown_names_get_a_suggestion() {
    let e = parse("InNetClas('PWR') And IsPad").unwrap();
    assert_eq!(e.unknown_names(), vec![("innetclas", 1)]);
    assert_eq!(suggest("InNetClas"), Some("innetclass"));
    assert_eq!(suggest("IsPolygn"), Some("ispolygon"));
    assert_eq!(suggest("Zzzzzzzzzz"), None);
    assert!(is_known_name("InNetClass") && is_known_name("isrule_clearance"));
    assert!(is_known_name("WithinRoom") && !is_known_name("WithinRom"));
    let ok = parse("(InNet('A') Or WithinRoom('R')) And Not IsRule_Clearance").unwrap();
    assert!(ok.unknown_names().is_empty());
    assert_eq!(ok.names().len(), 3);
}

#[test]
fn precedence_tree_shape() {
    // `a = b And c` parses as `a = (b And c)` – the documented Pascal order, so brackets are required
    let e = parse("Net = 'GND' And IsTrack").unwrap();
    match e {
        Expr::Bin(tr_model::query::BinOp::Eq, _, rhs) => {
            assert!(matches!(*rhs, Expr::Bin(tr_model::query::BinOp::And, _, _)))
        }
        other => panic!("{other:?}"),
    }
    // `&&` is the lowest level, so the same text with `&&` means what the user expects
    assert_eq!(m("Net = 'GND' && IsTrack", &track()), Some(true));
}

#[test]
fn wildcards() {
    assert!(wildcard("ADDR?*", "ADDR12", false));
    assert!(!wildcard("ADDR?*", "ADDR", false));
    assert!(wildcard("*", "", false));
    assert!(wildcard("*2*", "U12-3", false));
    assert!(wildcard("u*", "U12", true) && !wildcard("u*", "U12", false));
    assert!(!wildcard("SIP?0", "SIP100", false));
}

#[test]
fn system_functions_q124() {
    // the documentation's global functions (Q-124) – any object, no facts needed
    let f = Facts::default();
    let t = |q: &str| parse(q).unwrap().matches(&f);
    assert_eq!(t("Round(5.5) = 6"), Some(true));
    assert_eq!(t("Round(-5.5) = -6"), Some(true));
    assert_eq!(t("Frac(-2.5) = -0.5"), Some(true));
    assert_eq!(t("Int(-2.7) = -2"), Some(true));
    assert_eq!(t("Sign(-3) = -1"), Some(true));
    assert_eq!(t("(Zero(0) = 0) And (Zero(7) = 1)"), Some(true));
    assert_eq!(
        t("(Power(2, 10) = 1024) And (Sqr(3) = 9) And (Sqrt(16) = 4)"),
        Some(true)
    );
    assert_eq!(
        t("(Max(1, 7, 3) = 7) And (Min(4, 2) = 2) And (Avg(2, 4) = 3)"),
        Some(true)
    );
    assert_eq!(t("(Sum(1, 2, 3) = 6) And (Prod(2, 3, 4) = 24)"), Some(true));
    assert_eq!(
        t("(Lg(1000) = 3) And (Log(8) = 3) And (Ln(1) = 0)"),
        Some(true)
    );
    assert_eq!(t("Length('ADDR12') Between 4 And 7"), Some(true));
    assert_eq!(
        t("(Pos('D', 'ADDR') = 2) And (Pos('x', 'ADDR') = 0)"),
        Some(true)
    );
    assert_eq!(
        t("Pos('d', 'ADDR') = 0"),
        Some(true),
        "Pos is case-sensitive"
    );
    assert_eq!(t("Copy('ABCDEF', 2, 3) = 'BCD'"), Some(true));
    assert_eq!(t("Copy('ABC', 9, 2) = ''"), Some(true));
    assert_eq!(t("Copy('ABC', 2, 99) = 'BC'"), Some(true));
    assert_eq!(t("(Pred(5) = 4) And (Succ(5) = 6)"), Some(true));
    assert_eq!(t("IIf(1 > 2, False, True)"), Some(true));
    assert_eq!(
        t("Abs('-3') = 3"),
        Some(true),
        "numeric strings are numbers"
    );
    assert_eq!(t("Random(10) < 10"), None, "Random is not evaluated");
    assert_eq!(t("Sqrt(-1) = 0"), None, "no number");
    // lengths written with units compare by length
    assert_eq!(t("'0.254mm' = '10mil'"), Some(true));
    assert_eq!(t("AsMM('10mil') = 0.254"), Some(true));
    assert_eq!(
        tr_model::query::length_text("1.5 mm"),
        Some(tr_model::mm(1.5))
    );
    assert_eq!(tr_model::query::length_text("GND"), None);
}
