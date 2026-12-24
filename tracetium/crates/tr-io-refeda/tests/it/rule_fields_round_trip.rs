//! Every editable field of every rule kind survives save → reopen of a PcbDoc. One rule record per rule kind the file
//! format names (the record bodies are the key sets seen in files of that kind), every typed field the rules editor
//! offers is set – lengths to new values, switches both ways, every listed choice in turn, the polygon-connect
//! rotation 0 / 45 / 90 / 135 – then the board is written, read back and compared rule by rule: the stored record,
//! the typed view and the extra views (full polygon / plane connect) must be identical.
//!
//! The "45 Angle" / "90 Angle" rotation spellings are from files; 0 and 135 follow the same pattern (UNVERIFIED).
use std::collections::BTreeMap;
use std::path::PathBuf;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_io_refeda::sample::write_probe_p1_rules;
use tr_model::rule_fields::{fields, float_like, length_like, prefixes, FieldKind};
use tr_model::rule_types::RULE_TYPES;
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, RuleKind};

/// The parameter keys of one record per rule kind, as files of that kind carry them.
const BODIES: &[(&str, &str)] = &[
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

/// The polygon-connect rotations of the rules editor.
const ROTATIONS: [&str; 4] = ["0 Angle", "45 Angle", "90 Angle", "135 Angle"];
/// Relief conductor counts.
const ENTRIES: [&str; 2] = ["2", "4"];

/// A probe board with one rule of every file kind (plus the simple, unprefixed polygon-connect form); returns
/// (directory, file bytes).
fn board_with_every_rule_kind(tag: &str) -> (PathBuf, Vec<u8>) {
    let dir = std::env::temp_dir().join(format!("tr_rule_fields_rt_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let head = |kind: &str, name: &str, uid: &str, priority: u32| {
        format!(
            "|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND={kind}|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME={name}|ENABLED=TRUE|PRIORITY={priority}|COMMENT=|UNIQUEID={uid}|DEFINEDBYLOGICALDOCUMENT=FALSE"
        )
    };
    let file_kinds: Vec<_> = RULE_TYPES.iter().filter(|t| t.kind.is_some()).collect();
    assert_eq!(BODIES.len(), file_kinds.len(), "one record per file kind");
    let mut recs: Vec<(u16, String)> = Vec::new();
    for (i, t) in file_kinds.iter().enumerate() {
        let kind = t.kind.unwrap();
        let (_, body) = BODIES
            .iter()
            .find(|(k, _)| *k == kind)
            .unwrap_or_else(|| panic!("no record body for {kind}"));
        let mut text = head(kind, kind, &format!("RT{i:06}"), 1);
        if !body.is_empty() {
            text.push('|');
            text.push_str(body);
        }
        recs.push((t.ordinal as u16, text));
    }
    recs.push((
        20,
        head("PolygonConnect", "PolygonConnect_simple", "RTSIMPLE", 2)
            + "|CONNECTSTYLE=Relief|RELIEFCONDUCTORWIDTH=10mil|RELIEFENTRIES=4|POLYGONRELIEFANGLE=90 Angle|AIRGAPWIDTH=10mil",
    ));
    let f = dir.join("rules.PcbDoc");
    write_probe_p1_rules(&f, false, true, &recs).unwrap();
    let bytes = std::fs::read(&f).unwrap();
    (dir, bytes)
}

/// Round `k` of the sweep: the value field `key` (kind `kind`, current text `old`, `n`-th field of its rule) gets.
fn value_for(kind: FieldKind, key: &str, old: &str, k: usize, n: usize) -> Option<String> {
    let bare = key.rsplit('.').next().unwrap_or(key);
    Some(match kind {
        FieldKind::Length => length_like(old, mil(3.0 + 1.25 * k as f64 + 0.5 * n as f64)),
        FieldKind::Bool => if (k + n).is_multiple_of(2) {
            "TRUE"
        } else {
            "FALSE"
        }
        .to_string(),
        FieldKind::Int if bare == "RELIEFENTRIES" => ENTRIES[k % ENTRIES.len()].to_string(),
        FieldKind::Int => (k + 1).to_string(),
        FieldKind::Float => float_like(old, 10.0 + 2.5 * k as f64),
        FieldKind::Choice(list) => list[k % list.len()].to_string(),
        FieldKind::Text if bare == "POLYGONRELIEFANGLE" => {
            ROTATIONS[k % ROTATIONS.len()].to_string()
        }
        // shown as stored, not editable; key-only boxes (absent = off) have their own test (rule_fields Q-135)
        FieldKind::Text | FieldKind::Flag => return None,
    })
}

/// Set every editable field of every file rule of `b` for round `k`; returns the number of values set.
fn edit_every_field(b: &mut BoardBuilder, k: usize) -> usize {
    let rules: Vec<_> = b
        .board()
        .rules()
        .iter()
        .filter(|r| !r.is_derived() && !r.raw.is_empty())
        .map(|r| (r.id, r.rule_type(), r.raw.clone()))
        .collect();
    let mut set = 0;
    for (id, ty, raw) in rules {
        let mut keys: Vec<(String, FieldKind)> = Vec::new();
        for f in fields(&ty) {
            keys.push((f.key.to_string(), f.kind));
            for (p, _) in prefixes(&ty) {
                keys.push((format!("{p}.{}", f.key), f.kind));
            }
        }
        for (n, (key, kind)) in keys.iter().enumerate() {
            let Some((_, old)) = raw.iter().find(|(rk, _)| rk == key) else {
                continue;
            };
            let Some(v) = value_for(*kind, key, old, k, n) else {
                continue;
            };
            assert!(b.set_rule_param(id, key, &v), "rule {id:?} {key}");
            let now = b.board().rules().get(id).unwrap().raw.clone();
            assert!(
                now.iter().any(|(rk, rv)| rk == key && *rv == v),
                "{ty:?} {key} = {v} not taken by the editor"
            );
            set += 1;
        }
    }
    set
}

/// Every file rule by unique id: (record, typed view, extra views).
type RuleView = (Vec<(String, String)>, RuleKind, Vec<RuleKind>);

fn rule_views(b: &Board) -> BTreeMap<String, RuleView> {
    b.rules()
        .iter()
        .filter(|r| !r.is_derived())
        .map(|r| {
            let extras = b
                .rules()
                .iter()
                .filter(|x| x.derived_from == Some(r.id))
                .map(|x| x.kind.clone())
                .collect();
            (r.unique_id.clone(), (r.raw.clone(), r.kind.clone(), extras))
        })
        .collect()
}

/// Q-299: a count is written as a bare number, and the one measured spelling of the Acute Angle minimum (a scientific
/// float with a leading space, shown but not editable) is saved byte for byte.
#[test]
fn via_count_writes_a_bare_number_and_the_acute_angle_minimum_keeps_its_bytes() {
    let (dir, bytes) = board_with_every_rule_kind("q299");
    let (orig, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let id_of = |b: &Board, kind: &str| {
        b.rules()
            .iter()
            .find(|r| !r.is_derived() && r.param("RULEKIND") == Some(kind))
            .unwrap_or_else(|| panic!("{kind}"))
            .id
    };
    let mut b = BoardBuilder::from_board(orig.clone());
    assert!(b.set_rule_param(id_of(&orig, "MaximumViaCount"), "LIMIT", "500"));
    let edited = b.build();
    let out = dir.join("q299.PcbDoc");
    write_pcbdoc(&edited, &bytes, &out).unwrap();
    let saved = std::fs::read(&out).unwrap();
    let has = |s: &str| saved.windows(s.len()).any(|w| w == s.as_bytes());
    assert!(has("|RULEKIND=MaximumViaCount|"));
    assert!(has("|LIMIT=500"), "the edited count");
    assert!(has(
        "|MINIMUM= 6.00000000000000E+0001|CHECKTRACKSONLY=FALSE"
    ));
    assert!(has("|RULEKIND=StubLength|") && has("|PERCENT=50.000"));
    let (back, _) = read_pcbdoc_bytes("t", &saved).unwrap();
    let acute = back.rules().get(id_of(&back, "AcuteAngle")).unwrap();
    assert_eq!(acute.param("MINIMUM"), Some(" 6.00000000000000E+0001"));
    assert_eq!(acute.rule_type(), tr_model::RuleType::AcuteAngle);
    assert_eq!(
        acute.kind,
        RuleKind::AcuteAngle {
            min_angle_deg: 60.0,
            tracks_only: false
        }
    );
    let count = back.rules().get(id_of(&back, "MaximumViaCount")).unwrap();
    assert_eq!(count.param("LIMIT"), Some("500"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_editable_rule_field_of_every_kind_survives_save_and_reopen() {
    let (dir, bytes) = board_with_every_rule_kind("all");
    let (orig, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    assert_eq!(rule_views(&orig).len(), BODIES.len() + 1);
    // enough rounds that every choice list and every rotation takes each of its values once
    let rounds = ROTATIONS.len();
    for k in 0..rounds {
        let mut b = BoardBuilder::from_board(orig.clone());
        let set = edit_every_field(&mut b, k);
        assert!(set >= 80, "round {k}: only {set} fields set");
        let edited = b.build();
        let out = dir.join(format!("out{k}.PcbDoc"));
        write_pcbdoc(&edited, &bytes, &out).unwrap_or_else(|e| panic!("round {k}: save: {e}"));
        let (back, _) = read_pcbdoc_bytes("t", &std::fs::read(&out).unwrap()).unwrap();
        let (want, got) = (rule_views(&edited), rule_views(&back));
        assert_eq!(
            want.keys().collect::<Vec<_>>(),
            got.keys().collect::<Vec<_>>(),
            "round {k}: rules lost or added"
        );
        for (uid, w) in &want {
            assert_eq!(&got[uid], w, "round {k}: rule {uid} after save -> reopen");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
