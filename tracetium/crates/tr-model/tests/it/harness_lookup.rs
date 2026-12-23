//! Harness library lookups (Q-216 phase 3, spec §5.4–§5.6): board connector → family, compatibility, contact
//! filter. Synthetic parts only (`SYN-…` MPNs, maker "Synthetic"); the library is the phase-1 sample file.

use tr_model::harness_lib::{normalize_mpn, HarnessLibrary, Plating, Role};
use tr_model::harness_lookup::{
    board_lookup, compat_reason, compatibility, contact_options, find_housing, mating_parts,
    mm2_text, roles_mate, Compat, ConnectorFacts, LibRef, Mismatch, Wire, DEFAULT_MPN_PARAMS,
};
use tr_model::units::mm;

const SAMPLE: &str = include_str!("../data/harness_lib_v1.TrHlib");

fn lib() -> HarnessLibrary {
    HarnessLibrary::from_text(SAMPLE).expect("the sample library reads")
}

fn names() -> Vec<String> {
    DEFAULT_MPN_PARAMS.iter().map(|s| s.to_string()).collect()
}

fn housing(l: &HarnessLibrary, mpn: &str) -> ConnectorFacts {
    let h = l.housings.iter().find(|h| h.mpn == mpn).expect(mpn);
    ConnectorFacts::of_housing(l, h)
}

fn board(l: &HarnessLibrary, mpn: &str) -> ConnectorFacts {
    let b = l.board_mpns.iter().find(|b| b.mpn == mpn).expect(mpn);
    ConnectorFacts::of_board_mpn(l, b)
}

#[test]
fn a_board_connector_gets_its_family_from_the_mpn_parameter() {
    let l = lib();
    let libs = [LibRef {
        name: "Syn.TrHlib",
        lib: &l,
    }];
    let r = board_lookup(
        &libs,
        [("MPN", "SYN-B254-04"), ("Manufacturer", "Synthetic")],
        &names(),
        Some(4),
    );
    let m = r.found.as_ref().expect("found");
    assert_eq!(m.facts.family_name, "SYN-2.54 crimp");
    assert_eq!(m.facts.role, Some(Role::Header));
    assert_eq!((m.facts.positions, m.facts.rows), (4, 1));
    assert_eq!(m.library_name, "Syn.TrHlib");
    assert_eq!(r.mpn_param, "MPN");
    assert!(r.warnings.is_empty() && r.reason.is_empty(), "{r:?}");
}

#[test]
fn the_parameter_names_are_searched_in_order_and_compare_case_insensitively() {
    let l = lib();
    let libs = [LibRef { name: "a", lib: &l }];
    // MPN empty → Manufacturer Part Number empty → Part Number
    let r = board_lookup(
        &libs,
        [
            ("mpn", "  "),
            ("Manufacturer Part Number", ""),
            ("part number", "syn-b254-06"),
        ],
        &names(),
        None,
    );
    assert_eq!(r.mpn_param, "Part Number");
    assert_eq!(r.found.unwrap().facts.positions, 6);
    // a preference list of its own
    let r = board_lookup(
        &libs,
        [("Order Code", "SYN-B254-06")],
        &["Order Code".into()],
        None,
    );
    assert!(r.found.is_some());
}

#[test]
fn mpn_normalization_ignores_case_and_white_space() {
    assert_eq!(normalize_mpn("syn-1234 ab"), normalize_mpn("SYN-1234AB"));
    assert_eq!(normalize_mpn(" SYN - 12\t34 "), "syn-1234");
    let l = lib();
    let libs = [LibRef { name: "a", lib: &l }];
    // stored as "syn b125 03"
    let r = board_lookup(&libs, [("MPN", "SYN-B125-03")], &names(), None);
    assert!(r.found.is_none(), "the dash is part of the MPN");
    let r = board_lookup(&libs, [("MPN", "SYNB12503")], &names(), None);
    assert_eq!(r.found.unwrap().facts.family_name, "SYN-1.25 micro");
}

#[test]
fn unknown_family_says_why() {
    let l = lib();
    let libs = [LibRef {
        name: "Syn.TrHlib",
        lib: &l,
    }];
    let r = board_lookup(&libs, [("Value", "IN")], &names(), None);
    assert!(r.found.is_none());
    assert_eq!(
        r.reason,
        "the component has no MPN: parameter \"MPN\", parameter \"Manufacturer Part Number\", parameter \"Part Number\" empty or missing"
    );
    let r = board_lookup(&libs, [("MPN", "SYN-NOPE")], &names(), None);
    assert_eq!(
        r.reason,
        "the MPN \"SYN-NOPE\" (parameter \"MPN\") is not in the board MPN table of Syn.TrHlib"
    );
    let r = board_lookup(&[], [("MPN", "SYN-B254-04")], &names(), None);
    assert_eq!(r.reason, "no harness library is in use");
}

#[test]
fn the_maker_must_not_contradict_the_row() {
    let l = lib();
    let libs = [LibRef { name: "a", lib: &l }];
    // SYN-B254-04 is a row of the maker "Synthetic"
    let r = board_lookup(
        &libs,
        [("MPN", "SYN-B254-04"), ("Manufacturer", "Other")],
        &names(),
        None,
    );
    assert!(r.found.is_none(), "{r:?}");
    // no maker on the component: no contradiction
    assert!(
        board_lookup(&libs, [("MPN", "SYN-B254-04")], &names(), None)
            .found
            .is_some()
    );
    // SYN-B254-06 has no maker: any maker
    let r = board_lookup(
        &libs,
        [("MPN", "SYN-B254-06"), ("Manufacturer", "Other")],
        &names(),
        None,
    );
    assert!(r.found.is_some());
    // a row of the component's maker comes before an any-maker row of the same MPN
    let mut l2 = lib();
    let mut any = l2
        .board_mpns
        .iter()
        .find(|b| b.mpn == "SYN-B254-04")
        .unwrap()
        .clone();
    any.id = l2
        .board_mpns
        .iter()
        .find(|b| b.mpn == "SYN-B254-06")
        .unwrap()
        .id;
    l2.board_mpns.retain(|b| b.mpn != "SYN-B254-06");
    any.maker = String::new();
    any.positions = 2;
    l2.board_mpns.insert(0, any);
    let libs = [LibRef {
        name: "a",
        lib: &l2,
    }];
    let r = board_lookup(
        &libs,
        [("MPN", "SYN-B254-04"), ("Manufacturer", "synthetic")],
        &names(),
        None,
    );
    assert_eq!(r.found.unwrap().facts.positions, 4);
}

#[test]
fn positions_from_the_pads_that_differ_from_the_table_are_a_warning() {
    let l = lib();
    let libs = [LibRef {
        name: "Syn.TrHlib",
        lib: &l,
    }];
    let r = board_lookup(&libs, [("MPN", "SYN-B254-04")], &names(), Some(3));
    assert!(r.found.is_some(), "the row is still the answer");
    assert_eq!(
        r.warnings,
        vec![
            "the footprint has 3 pads, the harness library says 4 positions – check the row of \"SYN-B254-04\" in Syn.TrHlib"
                .to_string()
        ]
    );
}

#[test]
fn the_first_library_wins_and_the_second_is_named() {
    let (a, mut b) = (lib(), lib());
    b.board_mpns.iter_mut().for_each(|r| r.positions = r.rows);
    let libs = [
        LibRef {
            name: "First.TrHlib",
            lib: &a,
        },
        LibRef {
            name: "Second.TrHlib",
            lib: &b,
        },
    ];
    let r = board_lookup(&libs, [("MPN", "SYN-B254-04")], &names(), None);
    let m = r.found.unwrap();
    assert_eq!((m.library, m.facts.positions), (0, 4));
    assert_eq!(
        r.notes,
        vec![
            "\"SYN-B254-04\" is also in Second.TrHlib; First.TrHlib is listed first and wins"
                .to_string()
        ]
    );
}

#[test]
fn an_incomplete_row_is_skipped_with_a_note() {
    let mut l = lib();
    l.board_mpns
        .iter_mut()
        .find(|b| b.mpn == "SYN-B254-04")
        .unwrap()
        .source
        .clear();
    let libs = [LibRef { name: "a", lib: &l }];
    let r = board_lookup(&libs, [("MPN", "SYN-B254-04")], &names(), None);
    assert!(r.found.is_none());
    assert_eq!(r.notes.len(), 1);
    assert!(
        r.notes[0].contains("is incomplete – skipped"),
        "{:?}",
        r.notes
    );
}

#[test]
fn verified_when_one_side_lists_the_other_as_a_mate() {
    let l = lib();
    let (h, b) = (housing(&l, "SYN-H254-04"), board(&l, "SYN-B254-04"));
    assert_eq!(compatibility(&h, &b), Compat::Verified);
    assert_eq!(compatibility(&b, &h), Compat::Verified);
    assert_eq!(
        compat_reason(Compat::Verified, &b, &h),
        "SYN-H254-04 lists SYN-B254-04 as a mate"
    );
}

#[test]
fn suggestion_by_the_family_rule() {
    let l = lib();
    let (h, b) = (housing(&l, "SYN-H254-06"), board(&l, "SYN-B254-06"));
    let c = compatibility(&h, &b);
    assert_eq!(c, Compat::Suggestion);
    assert!(c.offered());
    assert_eq!(
        compat_reason(c, &h, &b),
        "same family \"SYN-2.54 crimp\", receptacle↔header, 6 positions in 1 row(s), keying (none)"
    );
}

#[test]
fn every_incompatibility_reason_is_the_first_failing_condition() {
    let l = lib();
    let b = board(&l, "SYN-B254-04");
    // family first (also positions differ)
    let h = housing(&l, "SYN-H125-03");
    assert_eq!(
        compatibility(&h, &b),
        Compat::Incompatible(Mismatch::Family)
    );
    assert_eq!(
        compat_reason(compatibility(&h, &b), &h, &b),
        "family: \"SYN-1.25 micro\" ≠ \"SYN-2.54 crimp\""
    );
    // role
    let mut h = housing(&l, "SYN-H254-06");
    h.mates.clear();
    h.role = Some(Role::Header);
    h.positions = 4;
    assert_eq!(compatibility(&h, &b), Compat::Incompatible(Mismatch::Role));
    // positions
    let h = housing(&l, "SYN-H254-06");
    assert_eq!(
        compatibility(&h, &b),
        Compat::Incompatible(Mismatch::Positions)
    );
    assert_eq!(
        compat_reason(compatibility(&h, &b), &h, &b),
        "positions: 6 ≠ 4"
    );
    // rows
    let mut h = housing(&l, "SYN-H254-06");
    h.positions = 4;
    h.rows = 2;
    assert_eq!(compatibility(&h, &b), Compat::Incompatible(Mismatch::Rows));
    // keying
    let b10 = board(&l, "SYN-B200-10A");
    let mut h10 = housing(&l, "SYN-H200-10A");
    h10.mates.clear();
    assert_eq!(compatibility(&h10, &b10), Compat::Suggestion);
    h10.keying = "B".into();
    assert_eq!(
        compatibility(&h10, &b10),
        Compat::Incompatible(Mismatch::Keying)
    );
    assert_eq!(
        compat_reason(compatibility(&h10, &b10), &h10, &b10),
        "keying: B ≠ A"
    );
    // no family at all
    let mut h = housing(&l, "SYN-H254-06");
    h.family = None;
    h.family_name.clear();
    assert_eq!(
        compatibility(&h, &b),
        Compat::Incompatible(Mismatch::Family)
    );
}

#[test]
fn header_to_header_and_plug_to_plug_are_never_offered() {
    let l = lib();
    let b = board(&l, "SYN-B254-04");
    let mut other = b.clone();
    other.mpn = "SYN-B254-04X".into();
    assert_eq!(
        compatibility(&b, &other),
        Compat::Incompatible(Mismatch::Role)
    );
    assert!(!roles_mate(Role::Header, Role::Header));
    assert!(!roles_mate(Role::Plug, Role::Plug));
    assert!(!roles_mate(Role::Receptacle, Role::Receptacle));
    assert!(!roles_mate(Role::B2b, Role::Header));
    for (a, c) in [
        (Role::Plug, Role::Header),
        (Role::Plug, Role::Receptacle),
        (Role::Receptacle, Role::Header),
        (Role::B2b, Role::B2b),
    ] {
        assert!(roles_mate(a, c) && roles_mate(c, a), "{a:?} {c:?}");
    }
    let (mut x, mut y) = (b.clone(), other);
    x.role = Some(Role::B2b);
    y.role = Some(Role::B2b);
    assert_eq!(compatibility(&x, &y), Compat::Suggestion);
}

#[test]
fn a_family_of_another_library_is_the_same_family_by_name() {
    let (a, mut b) = (lib(), lib());
    for f in &mut b.families {
        f.id = tr_model::our_id::mint(
            tr_model::our_id::IdKind::Family,
            &mut tr_model::our_id::SeededIds::new(9),
        );
    }
    let mut h = housing(&a, "SYN-H254-06");
    h.family = b
        .families
        .iter()
        .find(|f| f.name == "SYN-2.54 crimp")
        .map(|f| f.id);
    assert_eq!(
        compatibility(&h, &board(&a, "SYN-B254-06")),
        Compat::Suggestion
    );
}

#[test]
fn mating_parts_lists_verified_then_suggestions_then_the_rest() {
    let l = lib();
    let libs = [LibRef { name: "a", lib: &l }];
    let b = board(&l, "SYN-B254-06");
    let all = mating_parts(&libs, &b);
    assert_eq!(all.len(), 4);
    let offered: Vec<_> = all
        .iter()
        .filter(|m| m.compat.offered())
        .map(|m| (m.mpn.as_str(), m.compat))
        .collect();
    assert_eq!(offered, vec![("SYN-H254-06", Compat::Suggestion)]);
    let b = board(&l, "SYN-B254-04");
    let all = mating_parts(&libs, &b);
    assert_eq!(all[0].mpn, "SYN-H254-04");
    assert_eq!(all[0].compat, Compat::Verified);
    assert!(all[1..].iter().all(|m| !m.compat.offered()));
    // a housing of a later library with the same MPN is left out
    let libs = [LibRef { name: "a", lib: &l }, LibRef { name: "b", lib: &l }];
    assert_eq!(mating_parts(&libs, &b).len(), 4);
    assert_eq!(
        find_housing(&libs, "syn-h254-04").map(|(i, h)| (i, h.positions)),
        Some((0, 4))
    );
}

fn wire(area_um2: u64, ins_mm: f64) -> Wire {
    Wire {
        area_um2,
        insulation: mm(ins_mm),
    }
}

#[test]
fn contact_filter_holds_both_bounds_of_both_ranges() {
    let l = lib();
    // SYN-H254-04: SYN-C254-S (Sn) and SYN-C254-G (Au), 0.08–0.33 mm², insulation 0.9–1.6 mm
    let h = l.housings.iter().find(|h| h.mpn == "SYN-H254-04").unwrap();
    for (w, fits) in [
        (wire(80_000, 0.9), 2),
        (wire(330_000, 1.6), 2),
        (wire(79_999, 1.2), 0),
        (wire(330_001, 1.2), 0),
        (wire(200_000, 0.899), 0),
        (wire(200_000, 1.601), 0),
    ] {
        let r = contact_options(&l, h, w, None);
        assert_eq!(r.fits.len(), fits, "{w:?}: {r:?}");
        assert_eq!(r.rejected.len(), 2 - fits);
        assert_eq!(r.reason.is_empty(), fits > 0);
    }
    let r = contact_options(&l, h, wire(79_999, 1.2), None);
    assert_eq!(
        r.rejected[0].reason,
        "wire 0.08 mm² is below the contact's minimum 0.08 mm²"
    );
    assert_eq!(
        r.reason,
        "none of the 2 contacts of SYN-H254-04 takes a 0.08 mm² wire with 1.2 mm insulation"
    );
    let r = contact_options(&l, h, wire(200_000, 1.601), None);
    assert_eq!(
        r.rejected[0].reason,
        "insulation 1.601 mm is above the contact's maximum 1.6 mm"
    );
}

#[test]
fn contacts_of_the_mates_plating_come_first_and_mixed_plating_warns() {
    let l = lib();
    let h = l.housings.iter().find(|h| h.mpn == "SYN-H254-04").unwrap();
    let r = contact_options(&l, h, wire(200_000, 1.2), Some(Plating::Au));
    let got: Vec<_> = r
        .fits
        .iter()
        .map(|f| (f.mpn.as_str(), f.warning.is_some()))
        .collect();
    assert_eq!(got, vec![("SYN-C254-G", false), ("SYN-C254-S", true)]);
    assert_eq!(
        r.fits[1].warning.as_deref(),
        Some("mixed plating: Sn contact against a Au mate")
    );
    let r = contact_options(&l, h, wire(200_000, 1.2), Some(Plating::Sn));
    assert_eq!(r.fits[0].mpn, "SYN-C254-S");
    // no mate plating: by rating (equal), then MPN, no warning
    let r = contact_options(&l, h, wire(200_000, 1.2), None);
    assert_eq!(r.fits[0].mpn, "SYN-C254-G");
    assert!(r.fits.iter().all(|f| f.warning.is_none()));
}

#[test]
fn an_incomplete_contact_is_rejected_with_the_reason() {
    let mut l = lib();
    l.contacts
        .iter_mut()
        .find(|c| c.mpn == "SYN-C254-G")
        .unwrap()
        .source
        .clear();
    let h = l
        .housings
        .iter()
        .find(|h| h.mpn == "SYN-H254-04")
        .unwrap()
        .clone();
    let r = contact_options(&l, &h, wire(200_000, 1.2), None);
    assert_eq!(r.fits.len(), 1);
    assert_eq!(r.rejected[0].reason, "the contact row is incomplete");
}

#[test]
fn square_millimetres_for_messages() {
    assert_eq!(mm2_text(500_000), "0.5 mm²");
    assert_eq!(mm2_text(80_000), "0.08 mm²");
    assert_eq!(mm2_text(1_000_000), "1 mm²");
    assert_eq!(mm2_text(205_000), "0.205 mm²");
}
