//! QUEUE Q-250: a length of a rule record that cannot be used is named; a sound record says nothing.

use tr_model::rule_lengths::unusable_lengths;
use tr_model::rule_record::{kind_of, parse_length, read_length};
use tr_model::units::{mil, mm, MAX_REFEDA};
use tr_model::RuleKind;

fn rec(text: &str) -> Vec<(String, String)> {
    text.split('|')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn only_a_number_that_a_file_can_hold_is_a_length() {
    for (text, want) in [
        ("0mil", 0),
        (" 12.5mil ", mil(12.5)),
        ("-2mil", mil(-2.0)),
        ("0.2mm", mm(0.2)),
        ("39370", 39_370 * 254),
        ("2147483647", MAX_REFEDA),
    ] {
        assert_eq!(read_length(text), Some(want), "{text}");
        assert_eq!(parse_length(text), want, "{text}");
    }
    for text in [
        "",
        "mil",
        "ten",
        "12,5mil",
        "NaN",
        "NaNmil",
        "infmm",
        "1e300",
        "1e300mil",
        "2147483648",
        "214748.3648mil",
        "-1e300mm",
    ] {
        assert_eq!(read_length(text), None, "{text}");
        assert_eq!(parse_length(text), 0, "{text}");
    }
}

#[test]
fn every_kind_of_length_key_is_named_with_its_text() {
    for (record, want) in [
        (
            "RULEKIND=Width|MINLIMIT=5mil|PREFEREDWIDTH=1e300mil|MAXLIMIT=NaN|TOPLAYER_MAXWIDTH=xmil",
            "PREFEREDWIDTH \"1e300mil\", MAXLIMIT \"NaN\", TOPLAYER_MAXWIDTH \"xmil\"",
        ),
        (
            "RULEKIND=DiffPairsRouting|MIDLAYER1_PREFGAP=9e99",
            "MIDLAYER1_PREFGAP \"9e99\"",
        ),
        (
            "RULEKIND=PolygonConnect|THPAD.AIRGAPWIDTH=2147483648|VIA.RELIEFENTRIES=x",
            "THPAD.AIRGAPWIDTH \"2147483648\"",
        ),
        (
            "RULEKIND=Clearance|GAP=10 mils|GENERICCLEARANCE=10mil",
            "GAP \"10 mils\"",
        ),
        (
            "RULEKIND=BoardOutlineClearance|GAP=1e9mm",
            "GAP \"1e9mm\"",
        ),
        // the first of two equal keys is the one that is read
        ("RULEKIND=SMDToCorner|DISTANCE=x|distance=y", "DISTANCE \"x\""),
    ] {
        let raw = rec(&format!("NAME=R|{record}"));
        let want = format!("rule R: not a usable length, read as 0: {want}");
        assert_eq!(unusable_lengths(&raw), [want], "{record}");
    }
    let raw = rec("RULEKIND=Clearance|NAME=C|GAP=1e300mil");
    assert_eq!(kind_of(&raw, &[]), RuleKind::Clearance { gap: 0 });
}

#[test]
fn a_pair_that_is_left_out_is_named() {
    let raw = rec(
        "RULEKIND=Clearance|NAME=C|GAP=8mil|OBJECTCLEARANCES=ClearanceObj_Track-ClearanceObj_Via:60000;\
         ClearanceObj_Arc-ClearanceObj_Via:9e99;broken;",
    );
    assert_eq!(
        unusable_lengths(&raw),
        ["rule C: not a usable object clearance, the general clearance is used: \"Arc-Via:9e99\", \"broken\""]
    );
}

#[test]
fn sound_values_and_other_keys_say_nothing() {
    for record in [
        "RULEKIND=Clearance|GAP=0mil|OBJECTCLEARANCES=",
        "RULEKIND=Clearance|GAP=0|OBJECTCLEARANCES=ClearanceObj_Arc-ClearanceObj_Via:0",
        "RULEKIND=Width|MINLIMIT=|PREFEREDWIDTH=5mil|MINIMP=x|NAME=Width_1|COMMENT=a_MINWIDTH",
        "RULEKIND=SolderMaskExpansion|EXPANSION=-4mil",
        "RULEKIND=FutureKind|GAP=1e300mil",
        "GAP=1e300mil",
        "",
    ] {
        assert_eq!(unusable_lengths(&rec(record)), [""; 0], "{record}");
    }
}

#[test]
fn a_long_list_and_a_long_text_are_cut() {
    let long = "9".repeat(5000);
    let keys: String = (1..=30)
        .map(|n| format!("|MIDLAYER{n}_MINWIDTH={long}"))
        .collect();
    let said = unusable_lengths(&rec(&format!("RULEKIND=Width|NAME=a\u{1}{long}{keys}")));
    assert_eq!(said.len(), 1);
    assert!(said[0].ends_with(" and 26 more"), "{said:?}");
    assert!(said[0].chars().count() < 400 && !said[0].contains('\u{1}'));
}
