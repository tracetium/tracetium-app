//! Rule records → typed view and the record-level rule edits of `BoardBuilder` (0.23.0, Q-041 phase 2).
//! All records are synthetic: the KEY NAMES are the ones of the reference files, the values are made up.
use tr_model::rule_record::{bool_text, kind_of, length_text, parse_length, set_key, view};
use tr_model::rules::{NetScope, Range3, RuleKind, Scope};
use tr_model::units::{mil, mm};
use tr_model::{Board, ConnectStyle, RuleType, RULE_TYPES};

const HEAD: &str = "SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0";

/// A record as the files write it: primitive head, rule head, then the kind's own keys.
fn rec(kind: &str, name: &str, prio: u32, own: &str) -> Vec<(String, String)> {
    let text = format!(
        "{HEAD}|RULEKIND={kind}|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME={name}|ENABLED=TRUE|PRIORITY={prio}|COMMENT=|UNIQUEID=U{name}|DEFINEDBYLOGICALDOCUMENT=FALSE{}{own}",
        if own.is_empty() { "" } else { "|" }
    );
    text.split('|')
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap();
            (k.to_string(), v.to_string())
        })
        .collect()
}

fn kind(kind_name: &str, own: &str) -> RuleKind {
    kind_of(&rec(kind_name, "R", 1, own), &[])
}

fn r3(a: f64, b: f64, c: f64) -> Range3 {
    Range3 {
        min: mil(a),
        preferred: mil(b),
        max: mil(c),
    }
}

#[test]
fn every_file_kind_of_the_catalogue_has_a_typed_view() {
    // one record per kind with a file spelling; none may fall back to `Other`
    let own: &[(&str, &str)] = &[
        ("Clearance", "GAP=6mil|GENERICCLEARANCE=6mil|IGNOREPADTOPADCLEARANCEINFOOTPRINT=FALSE|OBJECTCLEARANCES="),
        ("Width", "MAXLIMIT=20mil|MINLIMIT=5mil|PREFEREDWIDTH=10mil"),
        ("PlaneConnect", "PAD.PLANECONNECTSTYLE=Relief|PAD.RELIEFEXPANSION=20mil|PAD.RELIEFENTRIES=4|PAD.RELIEFCONDUCTORWIDTH=10mil|PAD.RELIEFAIRGAP=10mil|VIA.PLANECONNECTSTYLE=Direct"),
        ("RoutingTopology", "TOPOLOGY=Shortest"),
        ("RoutingPriority", "ROUTINGPRIORITY=3"),
        ("RoutingLayers", "TOP LAYER_V5=TRUE|BOTTOM LAYER_V5=TRUE"),
        ("RoutingCorners", "CORNERSTYLE=45-Degree|MINSETBACK=100mil|MAXSETBACK=100mil"),
        ("RoutingVias", "HOLEWIDTH=12mil|WIDTH=24mil|VIASTYLE=Through Hole|MINHOLEWIDTH=8mil|MINWIDTH=16mil|MAXHOLEWIDTH=20mil|MAXWIDTH=40mil"),
        ("PlaneClearance", "CLEARANCE=20mil"),
        ("SolderMaskExpansion", "EXPANSION=2mil|ISTENTINGTOP=TRUE"),
        ("PasteMaskExpansion", "EXPANSION=0mil"),
        ("ShortCircuit", "ALLOWED=FALSE"),
        ("UnRoutedNet", "CHECKBADCONNECTIONS=TRUE"),
        ("ViasUnderSMD", "ALLOWED=TRUE"),
        ("MinimumAnnularRing", "MINIMUMRING=5mil"),
        ("PolygonConnect", "THPAD.CONNECTSTYLE=Relief|THPAD.RELIEFCONDUCTORWIDTH=10mil|THPAD.RELIEFENTRIES=4|THPAD.POLYGONRELIEFANGLE=90 Angle|THPAD.AIRGAPWIDTH=10mil"),
        ("SMDToCorner", "DISTANCE=39370"),
        ("ComponentClearance", "GAP=10mil|COLLISIONCHECKMODE=3|VERTICALGAP=10mil|SHOWDISTANCES=FALSE"),
        ("SupplyNets", "VOLTAGE=3.300"),
        ("HoleSize", "ABSOLUTEVALUES=TRUE|MAXLIMIT=100mil|MINLIMIT=8mil|MAXPERCENT=80.000|MINPERCENT=20.000"),
        ("FabricationTestpoint", "SIDE=3|TESTPOINTUNDERCOMPONENT=TRUE|MINSIZE=40mil|MAXSIZE=100mil|PREFEREDSIZE=60mil|MINHOLESIZE=0mil|MAXHOLESIZE=40mil|PREFEREDHOLESIZE=32mil|TESTPOINTGRID=1mil|ALLOWSIDETOP=TRUE|ALLOWSIDEBOTTOM=FALSE|USEGRID=TRUE|GRIDTOLERANCE=0.01mil"),
        ("FabricationTestPointUsage", "VALID=0|ALLOWMULTIPLE=TRUE"),
        ("UnConnectedPin", ""),
        ("SMDToPlane", "DISTANCE=0"),
        ("LayerPairs", "ENFORCE=TRUE"),
        ("FanoutControl", "BGADIR=Out|BGAVIAMODE=Centered|FANOUTSTYLE=Auto|FANOUTDIRECTION=Alternating|VIAGRID=1mil"),
        ("Height", "MINHEIGHT=0mil|MAXHEIGHT=1000mil|PREFHEIGHT=500mil"),
        ("DiffPairsRouting", "MAXLIMIT=10mil|MINLIMIT=6mil|MOSTFREQGAP=8mil|TOPLAYER_MINWIDTH=5mil|TOPLAYER_MAXWIDTH=7mil|TOPLAYER_PREFWIDTH=6mil|MAXUNCOUPLEDLENGTH=500mil"),
        ("HoleToHoleClearance", "GAP=10mil|ALLOWSTACKEDMICROVIAS=TRUE"),
        ("MinimumSolderMaskSliver", "MINSOLDERMASKWIDTH=4mil"),
        ("SilkToSolderMaskClearance", "MINSILKSCREENTOMASKGAP=4mil|CLEARANCETOEXPOSEDCOPPER=TRUE"),
        ("SilkToSilkClearance", "SILKTOSILKCLEARANCE=5mil"),
        ("NetAntennae", "NETANTENNAETOLERANCE=0mil"),
        ("AssemblyTestpoint", "TESTPOINTUNDERCOMPONENT=FALSE|MINSIZE=40mil|MAXSIZE=100mil|PREFEREDSIZE=60mil|MINHOLESIZE=0mil|MAXHOLESIZE=40mil|PREFEREDHOLESIZE=32mil|TESTPOINTGRID=1mil|USEGRID=FALSE|GRIDTOLERANCE=0.01mil|ALLOWSIDETOP=TRUE|ALLOWSIDEBOTTOM=TRUE"),
        ("AssemblyTestPointUsage", ""),
        ("SilkToBoardRegionClearance", ""),
        ("SMDEntry", "SIDE=TRUE|CORNER=FALSE|ANYANGLE=TRUE"),
        ("UnpouredPolygon", ""),
        ("BoardOutlineClearance", "GAP=10mil|GENERICCLEARANCE=10mil|IGNOREPADTOPADCLEARANCEINFOOTPRINT=FALSE|OBJECTCLEARANCES="),
        ("Creepage", "CHECKDISTANCE=40mil"),
        // measured in RefEDA (N-046, rules_zoo.PcbDoc DEF_3 / ML_TOL_123), no corpus sample
        ("Length", "MAXLIMIT=100000mil|MINLIMIT=0mil"),
        ("MatchedLengths", "TOLERANCE=123mil|CHECKNETSINDIFFPAIR=FALSE|CHECKDIFFPAIRVSDIFFPAIR=TRUE|CHECKXSIGNALS=TRUE|CHECKOTHERS=TRUE"),
        // factory records measured in RefEDA (Q-299, rule_factory DEF_1 / 5 / 18 / 21 / 47), no corpus sample
        ("ParallelSegment", "LIMIT=10000mil|GAP=10mil"),
        ("StubLength", "LIMIT=1000mil"),
        ("MaximumViaCount", "LIMIT=1000"),
        ("AcuteAngle", "MINIMUM= 6.00000000000000E+0001|CHECKTRACKSONLY=FALSE"),
        ("SMDNeckDown", "PERCENT=50.000"),
    ];
    // Q-299: kinds that are kept, edited and saved as records but have no typed view (no check reads them)
    let record_only = ["ParallelSegment", "StubLength", "MaximumViaCount"];
    let file_kinds: Vec<&str> = RULE_TYPES.iter().filter_map(|t| t.kind).collect();
    assert_eq!(own.len(), file_kinds.len());
    for k in &file_kinds {
        let (_, keys) = own
            .iter()
            .find(|(n, _)| n == k)
            .unwrap_or_else(|| panic!("no sample for {k}"));
        let got = kind(k, keys);
        if record_only.contains(k) {
            assert!(matches!(got, RuleKind::Other { .. }), "{k}: {got:?}");
            continue;
        }
        assert!(!matches!(got, RuleKind::Other { .. }), "{k} reads as Other");
        // the typed kind names its file kind (HoleSize and the two table views aside, nothing is renamed)
        assert_eq!(
            RuleType::from_kind(got.name()),
            RuleType::from_kind(k),
            "{k}"
        );
    }
}

#[test]
fn typed_values() {
    assert_eq!(
        kind("Width", "MAXLIMIT=20mil|MINLIMIT=5mil|PREFEREDWIDTH=10mil"),
        RuleKind::Width {
            width: r3(5.0, 10.0, 20.0)
        }
    );
    assert_eq!(
        kind("PlaneClearance", "CLEARANCE=0.5mm"),
        RuleKind::PlaneClearance { gap: mm(0.5) }
    );
    assert_eq!(
        kind("MinimumAnnularRing", "MINIMUMRING=5mil"),
        RuleKind::MinAnnularRing { ring: mil(5.0) }
    );
    assert_eq!(
        kind("SilkToSolderMaskClearance", "MINSILKSCREENTOMASKGAP=4mil"),
        RuleKind::SilkToSolderMask { gap: mil(4.0) }
    );
    assert_eq!(
        kind("ShortCircuit", "ALLOWED=TRUE"),
        RuleKind::ShortCircuit { allowed: true }
    );
    assert_eq!(
        kind("UnRoutedNet", "CHECKBADCONNECTIONS=FALSE"),
        RuleKind::UnRoutedNet {
            check_bad_connections: false
        }
    );
    // a bare number is 1/10000 mil
    assert_eq!(
        kind("SMDToCorner", "DISTANCE=39370"),
        RuleKind::SmdToCorner {
            distance: mil(3.937)
        }
    );
    assert_eq!(
        kind(
            "Height",
            "MINHEIGHT=0mil|MAXHEIGHT=1000mil|PREFHEIGHT=500mil"
        ),
        RuleKind::Height {
            height: r3(0.0, 500.0, 1000.0)
        }
    );
    assert_eq!(
        kind("SupplyNets", "VOLTAGE=3.300"),
        RuleKind::SupplyNets { voltage: 3.3 }
    );
    assert_eq!(
        kind(
            "ComponentClearance",
            "GAP=10mil|COLLISIONCHECKMODE=3|VERTICALGAP=12mil|SHOWDISTANCES=TRUE"
        ),
        RuleKind::ComponentClearance {
            gap: mil(10.0),
            vertical_gap: mil(12.0),
            mode: 3,
            show_distances: true
        }
    );
    assert_eq!(
        kind(
            "HoleSize",
            "ABSOLUTEVALUES=TRUE|MAXLIMIT=100mil|MINLIMIT=8mil|MAXPERCENT=80.000|MINPERCENT=20.000"
        ),
        RuleKind::HoleSize {
            min: mil(8.0),
            max: mil(100.0)
        }
    );
    assert_eq!(
        kind("HoleSize", "ABSOLUTEVALUES=FALSE|MAXLIMIT=100mil|MINLIMIT=8mil|MAXPERCENT=80.000|MINPERCENT=20.000"),
        RuleKind::HoleSizePercent { min: 20.0, max: 80.0 }
    );
    assert_eq!(
        kind("FabricationTestPointUsage", "VALID=0|ALLOWMULTIPLE=TRUE"),
        RuleKind::TestpointUsage {
            assembly: false,
            valid: Some(0),
            allow_multiple: true
        }
    );
    assert_eq!(
        kind("AssemblyTestPointUsage", ""),
        RuleKind::TestpointUsage {
            assembly: true,
            valid: None,
            allow_multiple: false
        }
    );
    match kind(
        "AssemblyTestpoint",
        "MINSIZE=40mil|MAXSIZE=100mil|PREFEREDSIZE=60mil|USEGRID=TRUE|ALLOWSIDETOP=TRUE",
    ) {
        RuleKind::TestpointStyle {
            assembly: true,
            size,
            use_grid: true,
            allow_top: true,
            allow_bottom: false,
            ..
        } => {
            assert_eq!(size, r3(40.0, 60.0, 100.0))
        }
        o => panic!("{o:?}"),
    }
    // a kind this version has no entry for keeps its keys
    match kind("FutureKind", "X=1") {
        RuleKind::Other { kind, params } => {
            assert_eq!(kind, "FutureKind");
            assert!(params.iter().any(|(k, v)| k == "X" && v == "1"));
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn routing_layers_through_the_board_table() {
    let keys = vec![
        ("TOP LAYER_V5".to_string(), 0u8),
        ("MID LAYER 1_V5".to_string(), 1),
        ("MID LAYER 2_V5".to_string(), 2),
        ("BOTTOM LAYER_V5".to_string(), 3),
    ];
    let all = rec("RoutingLayers", "R", 1, "TOP LAYER_V5=TRUE|MID LAYER 1_V5=TRUE|MID LAYER 2_V5=TRUE|MID LAYER 3_V5=FALSE|BOTTOM LAYER_V5=TRUE");
    // every layer of THIS board allowed (the record's 30 mid keys go beyond the stack) → empty = all
    assert_eq!(
        kind_of(&all, &keys),
        RuleKind::RoutingLayers { layers: vec![] }
    );
    let some = rec(
        "RoutingLayers",
        "R",
        1,
        "TOP LAYER_V5=TRUE|MID LAYER 1_V5=FALSE|MID LAYER 2_V5=FALSE|BOTTOM LAYER_V5=TRUE",
    );
    assert_eq!(
        kind_of(&some, &keys),
        RuleKind::RoutingLayers { layers: vec![0, 3] }
    );
    // no table: not guessed
    assert_eq!(
        kind_of(&some, &[]),
        RuleKind::RoutingLayers { layers: vec![] }
    );
}

#[test]
fn view_reads_the_rule_head_and_extras() {
    let mut r = rec(
        "SolderMaskExpansion",
        "Mask",
        2,
        "EXPANSION=2mil|ISTENTINGTOP=TRUE",
    );
    set_key(&mut r, "NETSCOPE", "DifferentNets");
    set_key(&mut r, "SCOPE1EXPRESSION", "InNet('GND')");
    set_key(&mut r, "SCOPE2EXPRESSION", "IsPad and OnLayer('Top Layer')");
    set_key(&mut r, "ENABLED", "FALSE");
    set_key(&mut r, "COMMENT", "note");
    let b = Board::builder(2, mm(1.6)).build();
    let v = view(&r, b.stackup(), &[]);
    assert_eq!((v.name.as_str(), v.priority, v.enabled), ("Mask", 2, false));
    assert_eq!(v.scope1, Scope::Net("GND".into()));
    assert_eq!(
        v.scope2,
        Scope::Query("IsPad and OnLayer('Top Layer')".into())
    );
    assert_eq!(v.net_scope, NetScope::DifferentNets);
    assert_eq!(
        (v.comment.as_str(), v.unique_id.as_str()),
        ("note", "UMask")
    );
    assert_eq!(
        v.tenting,
        Some((true, true)),
        "ISTENTINGTOP alone tents both sides"
    );
    assert!(v.extras.is_empty());

    let w = rec("Width", "W", 1, "MAXLIMIT=20mil|MINLIMIT=5mil|PREFEREDWIDTH=10mil|MIDLAYER3_MINWIDTH=4mil|MIDLAYER3_MAXWIDTH=8mil|MIDLAYER3_PREFWIDTH=6mil");
    let v = view(&w, b.stackup(), &[]);
    assert_eq!(
        v.extras,
        vec![RuleKind::WidthLayers {
            layers: vec![("MIDLAYER3".into(), r3(4.0, 6.0, 8.0))]
        }]
    );
    let d = rec("DiffPairsRouting", "D", 1, "MAXLIMIT=10mil|MINLIMIT=6mil|MOSTFREQGAP=8mil|TOPLAYER_MINGAP=6mil|TOPLAYER_MINWIDTH=5mil|TOPLAYER_MAXWIDTH=7mil|TOPLAYER_PREFWIDTH=6mil|BOTTOMLAYER_MINWIDTH=5mil");
    let v = view(&d, b.stackup(), &[]);
    assert_eq!(
        v.extras,
        vec![RuleKind::DiffPairLayers {
            layers: vec![
                (
                    "TOPLAYER".into(),
                    r3(5.0, 6.0, 7.0),
                    Range3 {
                        min: mil(6.0),
                        preferred: 0,
                        max: 0
                    }
                ),
                (
                    "BOTTOMLAYER".into(),
                    Range3 {
                        min: mil(5.0),
                        preferred: 0,
                        max: 0
                    },
                    Range3 {
                        min: 0,
                        preferred: 0,
                        max: 0
                    }
                ),
            ]
        }]
    );
    let c = rec(
        "Clearance",
        "C",
        1,
        "GAP=6mil|OBJECTCLEARANCES=ClearanceObj_Poly-ClearanceObj_Hole:98425",
    );
    assert_eq!(
        view(&c, b.stackup(), &[]).extras,
        vec![RuleKind::ClearanceObjects {
            pairs: vec![("Poly".into(), "Hole".into(), mil(9.8425))]
        }]
    );
    let p = rec(
        "PolygonConnect",
        "P",
        1,
        "CONNECTSTYLE=Direct|POLYGONRELIEFANGLE=45 Angle",
    );
    match &view(&p, b.stackup(), &[]).extras[..] {
        [RuleKind::PolygonConnectFull {
            th_pad: ConnectStyle::Direct,
            th_pad_angle,
            smd_pad_angle,
            via_angle,
            ..
        }] => {
            assert_eq!([*th_pad_angle, *smd_pad_angle, *via_angle], [45.0; 3])
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn length_texts_round_trip() {
    for (c, t) in [
        (mil(10.0), "10mil"),
        (mil(5.9055), "5.9055mil"),
        (mil(0.01), "0.01mil"),
        (0, "0mil"),
        (mil(-2.5), "-2.5mil"),
    ] {
        assert_eq!(length_text(c), t);
        assert_eq!(parse_length(t), c);
    }
    assert_eq!(parse_length("0.2mm"), mm(0.2));
    assert_eq!(parse_length("junk"), 0);
    assert_eq!((bool_text(true), bool_text(false)), ("TRUE", "FALSE"));
}

/// Board with three width rules (priorities 1…3), one clearance rule with an object table and one rule without a
/// record.
fn board() -> (tr_model::BoardBuilder, [tr_model::RuleId; 5]) {
    let mut b = Board::builder(2, mm(1.6));
    let w1 = b.add_rule_record(
        Some(2),
        rec(
            "Width",
            "Width_Power",
            1,
            "MAXLIMIT=40mil|MINLIMIT=20mil|PREFEREDWIDTH=30mil",
        ),
    );
    let w2 = b.add_rule_record(
        Some(2),
        rec(
            "Width",
            "Width_Signal",
            2,
            "MAXLIMIT=12mil|MINLIMIT=6mil|PREFEREDWIDTH=8mil",
        ),
    );
    let w3 = b.add_rule_record(
        Some(2),
        rec(
            "Width",
            "Width",
            3,
            "MAXLIMIT=100mil|MINLIMIT=5mil|PREFEREDWIDTH=10mil",
        ),
    );
    let c = b.add_rule_record(
        Some(0),
        rec(
            "Clearance",
            "Clearance",
            1,
            "GAP=6mil|OBJECTCLEARANCES=ClearanceObj_Poly-ClearanceObj_Hole:98425",
        ),
    );
    let plain = b.add_rule(
        "Plain",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: mil(8.0) },
    );
    (b, [w1, w2, w3, c, plain])
}

fn names(b: &Board, ty: &RuleType) -> Vec<(String, u32)> {
    b.rules_of_type(ty)
        .iter()
        .map(|r| (r.name.clone(), r.priority))
        .collect()
}

#[test]
fn records_become_rules_with_their_extra_views() {
    let (b, [w1, _, _, c, plain]) = board();
    let b = b.build();
    let r = b.rules().get(w1).unwrap();
    assert_eq!(r.rule_type(), RuleType::Width);
    assert_eq!(
        (r.ordinal, r.unique_id.as_str(), &r.net_scope),
        (Some(2), "UWidth_Power", &NetScope::AnyNet)
    );
    assert_eq!(r.param("minlimit"), Some("20mil"));
    assert_eq!(r.scope_text(1), Some("All"));
    // the clearance rule has its object table as an extra view rule right behind it
    let x: Vec<_> = b
        .rules()
        .iter()
        .filter(|r| r.derived_from == Some(c))
        .collect();
    assert_eq!(x.len(), 1);
    assert!(x[0].is_derived() && x[0].raw.is_empty() && x[0].name == "Clearance");
    assert!(matches!(x[0].kind, RuleKind::ClearanceObjects { .. }));
    // listing by type: extra views left out; a rule without a record is typed by its kind
    assert_eq!(b.rules_of_type(&RuleType::Clearance).len(), 2);
    let p = b.rules().get(plain).unwrap();
    assert_eq!(
        (p.rule_type(), p.scope_text(1), &p.net_scope),
        (RuleType::Clearance, None, &NetScope::Unspecified)
    );
    assert_eq!(
        names(&b, &RuleType::Width),
        [
            ("Width_Power".into(), 1),
            ("Width_Signal".into(), 2),
            ("Width".into(), 3)
        ]
    );
}

#[test]
fn set_param_updates_record_and_view() {
    let (mut b, [w1, _, _, c, plain]) = board();
    assert!(b.set_rule_param(w1, "MINLIMIT", &length_text(mil(25.0))));
    assert!(b.set_rule_param(w1, "SCOPE1EXPRESSION", "InNetClass('Power')"));
    assert!(b.set_rule_param(w1, "ENABLED", bool_text(false)));
    // dropping the object table removes the extra view rule; a new one appears with the new table
    assert!(b.set_rule_param(c, "OBJECTCLEARANCES", ""));
    assert!(
        !b.set_rule_param(plain, "GAP", "1mil"),
        "no record → not editable by key"
    );
    let bd = b.board();
    let r = bd.rules().get(w1).unwrap();
    assert_eq!(
        r.kind,
        RuleKind::Width {
            width: r3(25.0, 30.0, 40.0)
        }
    );
    assert_eq!(r.scope1, Scope::NetClass("Power".into()));
    assert!(!r.enabled);
    // key order untouched: MINLIMIT is still the second own key
    let keys: Vec<&str> = r.raw.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        &keys[keys.len() - 3..],
        ["MAXLIMIT", "MINLIMIT", "PREFEREDWIDTH"]
    );
    assert!(!bd.rules().iter().any(|r| r.derived_from == Some(c)));
    let x = bd
        .rules()
        .iter()
        .find(|r| r.derived_from == Some(c))
        .map(|r| r.id);
    assert_eq!(x, None);
    assert!(b.set_rule_param(
        c,
        "OBJECTCLEARANCES",
        "ClearanceObj_Track-ClearanceObj_Via:70000"
    ));
    let x: Vec<_> = b
        .board()
        .rules()
        .iter()
        .filter(|r| r.derived_from == Some(c))
        .cloned()
        .collect();
    assert_eq!(x.len(), 1);
    assert_eq!(
        x[0].kind,
        RuleKind::ClearanceObjects {
            pairs: vec![("Track".into(), "Via".into(), mil(7.0))]
        }
    );
    assert!(
        !b.set_rule_param(x[0].id, "GAP", "1mil"),
        "an extra view rule is not edited"
    );
}

#[test]
fn priorities_duplicate_new_and_remove() {
    let (mut b, [w1, w2, w3, c, _]) = board();
    b.set_rule_priorities(&[w3, w1, w2]);
    assert_eq!(
        names(b.board(), &RuleType::Width),
        [
            ("Width".into(), 1),
            ("Width_Power".into(), 2),
            ("Width_Signal".into(), 3)
        ]
    );
    assert_eq!(
        b.board().rules().get(w2).unwrap().param("PRIORITY"),
        Some("3")
    );
    // duplicate just below the original
    let d = b.duplicate_rule(w1, "Width_Power_1", 3).unwrap();
    assert_eq!(
        names(b.board(), &RuleType::Width),
        [
            ("Width".into(), 1),
            ("Width_Power".into(), 2),
            ("Width_Power_1".into(), 3),
            ("Width_Signal".into(), 4)
        ]
    );
    let dr = b.board().rules().get(d).unwrap().clone();
    assert_eq!(
        (dr.unique_id.as_str(), dr.param("UNIQUEID"), dr.ordinal),
        ("", Some(""), Some(2))
    );
    assert_eq!(
        dr.kind,
        RuleKind::Width {
            width: r3(20.0, 30.0, 40.0)
        }
    );
    // New Rule: copy of the lowest-priority rule, scopes All, free name, priority 1
    b.set_rule_param(w2, "SCOPE1EXPRESSION", "InNet('CLK')");
    let n = b.new_rule(&RuleType::Width).unwrap();
    let nr = b.board().rules().get(n).unwrap().clone();
    assert_eq!(
        (nr.name.as_str(), nr.priority, &nr.scope1),
        ("Width_1", 1, &Scope::All)
    );
    assert_eq!(
        nr.kind,
        RuleKind::Width {
            width: r3(6.0, 8.0, 12.0)
        }
    );
    assert_eq!(b.board().rules().get(w2).unwrap().priority, 5);
    assert!(
        b.new_rule(&RuleType::Height).is_none(),
        "no rule of the type to copy"
    );
    assert!(b.new_rule(&RuleType::Length).is_none());
    // remove closes the gap; removing a rule takes its extra view along
    assert!(b.remove_rule(w3));
    assert_eq!(
        names(b.board(), &RuleType::Width),
        [
            ("Width_1".into(), 1),
            ("Width_Power".into(), 2),
            ("Width_Power_1".into(), 3),
            ("Width_Signal".into(), 4)
        ]
    );
    assert!(b.remove_rule(c));
    assert!(!b
        .board()
        .rules()
        .iter()
        .any(|r| r.derived_from == Some(c) || r.id == c));
    assert!(!b.remove_rule(c));
}

#[test]
fn length_and_matched_lengths_read_the_keys_measured_in_refeda() {
    // Q-127 / N-046 (rules_zoo.PcbDoc): DEF_3 = the factory Length rule, ML_TOL_123 = Matched Lengths, 123 mil
    assert_eq!(
        kind("Length", "MAXLIMIT=100000mil|MINLIMIT=0mil"),
        RuleKind::Length {
            min: 0,
            max: mil(100000.0)
        }
    );
    assert_eq!(
        kind(
            "MatchedLengths",
            "TOLERANCE=123mil|CHECKNETSINDIFFPAIR=FALSE|CHECKDIFFPAIRVSDIFFPAIR=TRUE|CHECKXSIGNALS=TRUE|CHECKOTHERS=TRUE"
        ),
        RuleKind::MatchedLengths {
            tolerance: mil(123.0)
        }
    );
    assert!(RuleType::MatchedLengths.verified() && RuleType::Length.verified());
}

#[test]
fn acute_angle_and_smd_neck_down_read_their_measured_keys() {
    // Q-431: the spellings of the factory records DEF_21 / DEF_47
    let angle = |min_angle_deg, tracks_only| RuleKind::AcuteAngle {
        min_angle_deg,
        tracks_only,
    };
    assert_eq!(
        kind(
            "AcuteAngle",
            "MINIMUM= 6.00000000000000E+0001|CHECKTRACKSONLY=FALSE"
        ),
        angle(60.0, false)
    );
    assert_eq!(
        kind(
            "AcuteAngle",
            "MINIMUM= 9.00000000000000E+0001|CHECKTRACKSONLY=TRUE"
        ),
        angle(90.0, true)
    );
    assert_eq!(
        kind("SMDNeckDown", "PERCENT=50.000"),
        RuleKind::SmdNeckDown { percent: 50.0 }
    );
    // a missing or damaged limit is no limit: the rule is kept as a record
    for own in [
        "CHECKTRACKSONLY=FALSE",
        "MINIMUM=|CHECKTRACKSONLY=FALSE",
        "MINIMUM=NaN",
        "MINIMUM=inf",
        "MINIMUM=-60",
        "MINIMUM=0",
        "MINIMUM=1E+9999",
        "MINIMUM=180.1",
        "MINIMUM=sixty",
    ] {
        assert!(
            matches!(kind("AcuteAngle", own), RuleKind::Other { .. }),
            "{own}"
        );
    }
    for own in [
        "PERCENT=",
        "PERCENT=NaN",
        "PERCENT=inf",
        "PERCENT=-1",
        "PERCENT=0",
        "PERCENT=1E+9999",
    ] {
        assert!(
            matches!(kind("SMDNeckDown", own), RuleKind::Other { .. }),
            "{own}"
        );
    }
}

/// Q-438: Min Distance without Conductors Auto is not measured, so the pour does not follow it and says so once.
#[test]
fn a_min_distance_the_pour_ignores_is_reported() {
    let count = |ty: &str, body: &str| {
        let texts = tr_model::rule_record::ignored_connect_options(&rec(ty, "P", 1, body));
        assert!(texts.iter().all(|t| t.contains("Min Distance")));
        texts.len()
    };
    let lone = "THPAD.ENABLEMINDISTANCE=TRUE|SMDPAD.ENABLEMINDISTANCE=TRUE|MINDISTANCE=16mil";
    assert_eq!(count("PolygonConnect", lone), 1);
    let auto = "CONDUCTORBYPADEDGE=TRUE|ENABLEMINDISTANCE=TRUE|MINDISTANCE=16mil";
    assert_eq!(count("PolygonConnect", auto), 0);
    let one_kind = "SMDPAD.CONDUCTORBYPADEDGE=TRUE|ENABLEMINDISTANCE=TRUE|MINDISTANCE=16mil";
    assert_eq!(count("PolygonConnect", one_kind), 1);
    assert_eq!(count("PolygonConnect", "ENABLEMINDISTANCE=FALSE"), 0);
    assert_eq!(count("PlaneConnect", lone), 0);
}

/// Q-438: Conductors Auto and its Min Distance are read for each object kind.
#[test]
fn conductors_auto_is_read_per_object_kind() {
    let auto = |body: &str| {
        let extras = tr_model::rule_record::extras_of(&rec("PolygonConnect", "P", 1, body));
        let [RuleKind::PolygonConnectFull {
            th_pad_auto,
            smd_pad_auto,
            via_auto,
            ..
        }] = extras[..]
        else {
            panic!("{extras:?}");
        };
        [th_pad_auto, smd_pad_auto, via_auto]
    };
    assert_eq!(
        auto("CONDUCTORBYPADEDGE=FALSE|MINDISTANCE=16mil"),
        [None; 3]
    );
    let simple = "CONDUCTORBYPADEDGE=TRUE|MINDISTANCE=15mil|ENABLEMINDISTANCE=FALSE";
    assert_eq!(auto(simple), [Some(0); 3]);
    let kinds = "THPAD.CONDUCTORBYPADEDGE=TRUE|THPAD.ENABLEMINDISTANCE=TRUE|THPAD.MINDISTANCE=16mil|SMDPAD.CONDUCTORBYPADEDGE=TRUE";
    assert_eq!(auto(kinds), [Some(mil(16.0)), Some(0), None]);
}

/// Q-438: a polygon connect rule in JSON written before every kind had its own angle keeps that
/// angle for all kinds.
#[test]
fn a_connect_rule_with_one_angle_uses_it_for_every_kind() {
    let old = r#"{"PolygonConnectFull":{"th_pad":"Direct","smd_pad":"Direct","via":"Direct","relief_angle":45.0}}"#;
    let RuleKind::PolygonConnectFull {
        th_pad_angle,
        smd_pad_angle,
        via_angle,
        ..
    } = serde_json::from_str(old).unwrap()
    else {
        panic!("another kind");
    };
    assert_eq!([th_pad_angle, smd_pad_angle, via_angle], [45.0; 3]);
}

/// A damaged record: a length no file can hold (32 bits of 1/10000 mil) is unreadable = 0, it never overflows.
#[test]
fn a_length_outside_the_file_range_is_unreadable() {
    use tr_model::rule_record::parse_length;
    use tr_model::units::{mil, MAX_REFEDA};
    assert_eq!(parse_length("2147483647"), MAX_REFEDA);
    assert_eq!(parse_length("-2147483647"), -MAX_REFEDA);
    assert_eq!(parse_length("214748mil"), mil(214_748.0));
    let nines = "9".repeat(300);
    for v in ["2147483648", "1e308", "NaN", "inf", nines.as_str()] {
        assert_eq!(parse_length(v), 0, "{v}");
        assert_eq!(parse_length(&format!("{v}mil")), 0, "{v}mil");
        assert_eq!(parse_length(&format!("-{v}mm")), 0, "-{v}mm");
    }
    // the pair with the damaged gap is left out, the others stay
    let raw = [(
        "OBJECTCLEARANCES".to_string(),
        "ClearanceObj_Arc-ClearanceObj_Via:1e300;ClearanceObj_Arc-ClearanceObj_Arc:100000"
            .to_string(),
    )];
    let sound = vec![("Arc".to_string(), "Arc".to_string(), mil(10.0))];
    assert_eq!(tr_model::rule_fields::clearance_cells(&raw), sound);
    // the typed rule, which the checks and the router use, holds the same pairs
    let of = |gaps: &str| {
        let raw = [
            ("RULEKIND".to_string(), "Clearance".to_string()),
            ("OBJECTCLEARANCES".to_string(), gaps.to_string()),
        ];
        let mut extras = tr_model::rule_record::extras_of(&raw).into_iter();
        extras.find_map(|k| match k {
            tr_model::RuleKind::ClearanceObjects { pairs } => Some(pairs),
            _ => None,
        })
    };
    assert_eq!(of(&raw[0].1), Some(sound));
    for bad in ["1e300", "-1e300", "NaN", "inf", "2147483648"] {
        assert_eq!(
            of(&format!("ClearanceObj_Arc-ClearanceObj_Via:{bad}")),
            None,
            "{bad}"
        );
    }
}

/// Measured: RefEDA reads `GENERICCLEARANCE` of a clearance rule and never `GAP`; an older record has `GAP` alone.
#[test]
fn a_clearance_rule_takes_the_value_for_all_kinds_and_not_the_gap() {
    let gap = |keys: &str| {
        let text = format!("RULEKIND=Clearance|{keys}");
        let raw: Vec<(String, String)> = text
            .split('|')
            .filter_map(|e| e.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        match tr_model::rule_record::kind_of(&raw, &[]) {
            tr_model::RuleKind::Clearance { gap } => gap / tr_model::units::UNITS_PER_MIL,
            k => panic!("{k:?}"),
        }
    };
    assert_eq!(gap("GAP=11mil|GENERICCLEARANCE=13mil"), 13);
    assert_eq!(gap("GAP=11mil"), 11);
    assert_eq!(gap("GAP=11mil|GENERICCLEARANCE=x"), 11);
}
