//! Harness library (`.TrHlib`, Q-216 phase 1): model, canonical writer, strict reader. Synthetic parts only
//! (`SYN-…` MPNs, maker "Synthetic").

use tr_model::harness_lib::{
    awg_area_mm2, nearest_awg, normalize_mpn, BoardMpn, Contact, Family, Gender, HarnessLibrary,
    HlibError, Housing, Plating, Role,
};
use tr_model::harness_lib_file::Limits;
use tr_model::our_id::SeededIds;
use tr_model::units::mm;

const SAMPLE: &str = include_str!("../data/harness_lib_v1.TrHlib");
const SHUFFLED: &str = include_str!("../data/harness_lib_v1_shuffled.TrHlib");

/// The seeded synthetic library: 3 families, 4 housings, 5 contacts, 4 board MPNs.
fn sample() -> HarnessLibrary {
    let ids = &mut SeededIds::new(216);
    let mut lib = HarnessLibrary::new("Synthetic sample", ids);

    let mut f1 = Family::new(ids);
    f1.name = "SYN-2.54 crimp".into();
    f1.maker = "Synthetic".into();
    f1.pitch = mm(2.54);
    f1.rows = 1;
    f1.source = "synthetic datasheet SYN-254 rev A".into();
    let mut f2 = Family::new(ids);
    f2.name = "SYN-2.00 dual".into();
    f2.maker = "Synthetic".into();
    f2.pitch = mm(2.0);
    f2.rows = 2;
    f2.keying = vec!["A".into(), "B".into()];
    f2.source = "synthetic datasheet SYN-200 rev C".into();
    f2.note = "keyed \"A\" / \"B\"".into();
    let mut f3 = Family::new(ids);
    f3.name = "SYN-1.25 micro".into();
    f3.maker = "Synthetic".into();
    f3.pitch = mm(1.25);
    f3.rows = 1;
    f3.source = "measured".into();

    let mut c = Vec::new();
    for (i, (mpn, fams, gender, wmin, wmax, imin, imax, plating, ma)) in [
        (
            "SYN-C254-S",
            vec![f1.id],
            Gender::Socket,
            80_000,
            330_000,
            mm(0.9),
            mm(1.6),
            Plating::Sn,
            3000,
        ),
        (
            "SYN-C254-G",
            vec![f1.id],
            Gender::Socket,
            80_000,
            330_000,
            mm(0.9),
            mm(1.6),
            Plating::Au,
            3000,
        ),
        (
            "SYN-C200-S",
            vec![f2.id],
            Gender::Socket,
            130_000,
            520_000,
            mm(1.0),
            mm(1.9),
            Plating::Sn,
            5000,
        ),
        (
            "SYN-C200-P",
            vec![f2.id],
            Gender::Pin,
            130_000,
            520_000,
            mm(1.0),
            mm(1.9),
            Plating::Sn,
            5000,
        ),
        (
            "SYN-C125-S",
            vec![f3.id, f1.id],
            Gender::Socket,
            30_000,
            130_000,
            mm(0.6),
            mm(1.0),
            Plating::Ag,
            1000,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut ct = Contact::new(ids);
        ct.mpn = mpn.into();
        ct.maker = "Synthetic".into();
        ct.families = fams;
        ct.gender = Some(gender);
        ct.wire_min = wmin;
        ct.wire_max = wmax;
        ct.insulation_min = imin;
        ct.insulation_max = imax;
        ct.plating = Some(plating);
        ct.rating_ma = ma;
        ct.source = format!("synthetic datasheet contact {i}");
        c.push(ct);
    }

    let mut h = Vec::new();
    for (mpn, fam, role, pos, rows, key, contacts, mates) in [
        (
            "SYN-H254-04",
            f1.id,
            Role::Receptacle,
            4,
            1,
            "",
            vec![c[1].id, c[0].id],
            vec!["SYN-B254-04"],
        ),
        (
            "SYN-H254-06",
            f1.id,
            Role::Receptacle,
            6,
            1,
            "",
            vec![c[0].id],
            vec![],
        ),
        (
            "SYN-H200-10A",
            f2.id,
            Role::Plug,
            10,
            2,
            "A",
            vec![c[2].id],
            vec!["SYN-B200-10A", "SYN-H200-10P"],
        ),
        (
            "SYN-H125-03",
            f3.id,
            Role::Receptacle,
            3,
            1,
            "",
            vec![c[4].id],
            vec![],
        ),
    ] {
        let mut hs = Housing::new(ids);
        hs.mpn = mpn.into();
        hs.maker = "Synthetic".into();
        hs.family = Some(fam);
        hs.role = Some(role);
        hs.positions = pos;
        hs.rows = rows;
        hs.keying = key.into();
        hs.contacts = contacts;
        hs.mates = mates.into_iter().map(String::from).collect();
        hs.source = "synthetic datasheet housing".into();
        h.push(hs);
    }

    let mut b = Vec::new();
    for (mpn, maker, fam, role, pos, rows, key) in [
        ("SYN-B254-04", "Synthetic", f1.id, Role::Header, 4, 1, ""),
        ("SYN-B254-06", "", f1.id, Role::Header, 6, 1, ""),
        ("SYN-B200-10A", "Synthetic", f2.id, Role::Header, 10, 2, "A"),
        ("syn b125 03", "Synthetic", f3.id, Role::Header, 3, 1, ""),
    ] {
        let mut row = BoardMpn::new(ids);
        row.mpn = mpn.into();
        row.maker = maker.into();
        row.family = Some(fam);
        row.role = Some(role);
        row.positions = pos;
        row.rows = rows;
        row.keying = key.into();
        row.source = "synthetic board table".into();
        b.push(row);
    }

    lib.families = vec![f1, f2, f3];
    lib.contacts = c;
    lib.housings = h;
    lib.board_mpns = b;
    lib
}

fn read_err(text: &str) -> HlibError {
    match HarnessLibrary::from_text(text) {
        Ok(_) => panic!("the text was accepted"),
        Err(e) => e,
    }
}

/// Replaces exactly one occurrence of `from` in the sample.
fn edit(from: &str, to: &str) -> String {
    assert_eq!(SAMPLE.matches(from).count(), 1, "not unique: {from}");
    SAMPLE.replacen(from, to, 1)
}

fn nth_id(lib: &HarnessLibrary, list: &str, i: usize) -> String {
    match list {
        "families" => lib.families[i].id.to_string(),
        "housings" => lib.housings[i].id.to_string(),
        "contacts" => lib.contacts[i].id.to_string(),
        _ => lib.board_mpns[i].id.to_string(),
    }
}

#[test]
fn a_sample_round_trips_byte_identical() {
    let text = sample().to_text().unwrap();
    if std::env::var_os("TR_BLESS").is_some() {
        std::fs::write(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/data/harness_lib_v1.TrHlib"
            ),
            &text,
        )
        .unwrap();
    }
    assert_eq!(
        text, SAMPLE,
        "writer output differs from the committed sample"
    );
    let read = HarnessLibrary::from_text(&text).unwrap();
    assert_eq!(read.to_text().unwrap(), text);
    let mut expected = sample();
    expected.normalize();
    assert_eq!(read, expected);
    assert_eq!(read.families.len(), 3);
    assert_eq!(read.housings.len(), 4);
    assert_eq!(read.contacts.len(), 5);
    assert_eq!(read.board_mpns.len(), 4);
    assert!(read.incomplete().is_empty());
    assert!(text.ends_with("}\n") && !text.contains('\r'));
}

#[test]
fn shuffled_lists_and_keys_read_to_the_same_library_and_write_sorted() {
    assert_ne!(SHUFFLED, SAMPLE);
    let a = HarnessLibrary::from_text(SAMPLE).unwrap();
    let b = HarnessLibrary::from_text(SHUFFLED).unwrap();
    assert_eq!(a, b);
    assert_eq!(b.to_text().unwrap(), SAMPLE);
    let crlf = SAMPLE.replace('\n', "\r\n");
    assert_eq!(HarnessLibrary::from_text(&crlf).unwrap(), a);
}

#[test]
fn lists_are_written_in_id_order() {
    let lib = HarnessLibrary::from_text(SAMPLE).unwrap();
    assert!(lib.families.windows(2).all(|w| w[0].id < w[1].id));
    assert!(lib.housings.windows(2).all(|w| w[0].id < w[1].id));
    assert!(lib.contacts.windows(2).all(|w| w[0].id < w[1].id));
    assert!(lib.board_mpns.windows(2).all(|w| w[0].id < w[1].id));
    for h in &lib.housings {
        assert!(h.contacts.windows(2).all(|w| w[0] < w[1]));
    }
    for c in &lib.contacts {
        assert!(c.families.windows(2).all(|w| w[0] < w[1]));
    }
    // positions of IDs in the text follow the same order
    let mut last = 0;
    for f in &lib.families {
        let at = SAMPLE.find(&format!("\"id\": \"{}\"", f.id)).unwrap();
        assert!(at > last);
        last = at;
    }
}

#[test]
fn an_incomplete_row_reads_and_writes_back_unchanged() {
    let mut lib = sample();
    lib.housings[1].source.clear();
    let mut extra = Housing::new(&mut SeededIds::new(9));
    extra.mpn = "SYN-H-DRAFT".into();
    lib.housings.push(extra);
    let text = lib.to_text().unwrap();
    let read = HarnessLibrary::from_text(&text).unwrap();
    assert_eq!(read.to_text().unwrap(), text);
    let inc = read.incomplete();
    assert_eq!(inc.len(), 2, "{inc:?}");
    let draft = inc.iter().find(|i| i.missing.contains(&"family")).unwrap();
    assert_eq!(draft.missing, ["family", "role", "positions", "source"]);
    let src = inc.iter().find(|i| i.missing == ["source"]).unwrap();
    assert!(src.path.starts_with("housings["));
    // empty source in the text of the sample itself
    let text = edit(
        "\"source\": \"synthetic datasheet SYN-200 rev C\"",
        "\"source\": \"\"",
    );
    let read = HarnessLibrary::from_text(&text).unwrap();
    assert_eq!(read.to_text().unwrap(), text);
    assert_eq!(read.incomplete()[0].missing, ["source"]);
}

// ---- fatal cases of spec §4: each names the JSON path, none panics --------------------------------------------

#[test]
fn bad_id_form_and_kind_name_the_path() {
    let lib = sample();
    let mut sorted = lib.clone();
    sorted.normalize();
    let fam0 = nth_id(&sorted, "families", 0);
    let e = read_err(&edit(&format!("\"id\": \"{fam0}\""), "\"id\": \"fam_XYZ\""));
    assert_eq!(e.path, "families[0].id");
    assert!(e.message.contains("32 lowercase hex"), "{e}");
    assert!(e.line.is_some());

    let wrong = fam0.replacen("fam_", "hsg_", 1);
    let e = read_err(&edit(
        &format!("\"id\": \"{fam0}\""),
        &format!("\"id\": \"{wrong}\""),
    ));
    assert_eq!(e.path, "families[0].id");
    assert!(e.message.contains("'hsg' ID where a 'fam' ID"), "{e}");

    let e = read_err(&edit(
        &format!("\"id\": \"{}\"", sorted.id),
        "\"id\": \"zzz_00000000000000000000000000000000\"",
    ));
    assert_eq!(e.path, "id");
    assert!(e.message.contains("unknown kind"), "{e}");
}

#[test]
fn a_repeated_id_is_rejected() {
    let mut sorted = sample();
    sorted.normalize();
    let a = nth_id(&sorted, "contacts", 0);
    let b = nth_id(&sorted, "contacts", 1);
    // contacts[1] gets the ID of contacts[0]; references to b must go too, so edit only its "id" line
    let e = read_err(&edit(
        &format!("\"id\": \"{b}\""),
        &format!("\"id\": \"{a}\""),
    ));
    assert_eq!(e.path, "contacts[1].id");
    assert!(e.message.contains("already used by contacts[0]"), "{e}");
}

#[test]
fn references_to_unknown_objects_are_rejected() {
    let mut lib = sample();
    lib.housings[0].family = Some(Family::new(&mut SeededIds::new(77)).id);
    let e = lib.validate().unwrap_err();
    assert_eq!(e.path, "housings[0].family");
    assert!(e.message.contains("not in the library"));
    assert!(lib.to_text().is_err());

    let mut lib = sample();
    lib.housings[2]
        .contacts
        .push(Contact::new(&mut SeededIds::new(78)).id);
    let e = lib.validate().unwrap_err();
    assert_eq!(e.path, "housings[2].contacts[1]");

    let mut lib = sample();
    lib.contacts[3].families = vec![Family::new(&mut SeededIds::new(79)).id];
    assert_eq!(lib.validate().unwrap_err().path, "contacts[3].families[0]");

    let mut lib = sample();
    lib.board_mpns[1].family = Some(Family::new(&mut SeededIds::new(80)).id);
    assert_eq!(lib.validate().unwrap_err().path, "board_mpns[1].family");

    // and through the reader, with the line
    let mut sorted = sample();
    sorted.normalize();
    let ghost = Family::new(&mut SeededIds::new(81)).id;
    let h0 = &sorted.housings[0];
    let text = SAMPLE.replacen(
        &format!("\"family\": \"{}\"", h0.family.unwrap()),
        &format!("\"family\": \"{ghost}\""),
        1,
    );
    let e = read_err(&text);
    assert!(
        e.path.ends_with(".family") || e.path.contains(".families["),
        "{e}"
    );
    assert!(e.message.contains("not in the library"), "{e}");
}

#[test]
fn ranges_rows_and_positions_are_checked() {
    let mut lib = sample();
    lib.contacts[0].wire_min = 400_000;
    let e = lib.validate().unwrap_err();
    assert_eq!(e.path, "contacts[0].wire_min");
    assert!(e.message.contains("above wire_max"));

    let mut lib = sample();
    lib.contacts[2].insulation_min = mm(2.0);
    assert_eq!(
        lib.validate().unwrap_err().path,
        "contacts[2].insulation_min"
    );

    let mut lib = sample();
    lib.housings[2].positions = 9;
    let e = lib.validate().unwrap_err();
    assert_eq!(e.path, "housings[2].positions");
    assert!(e.message.contains("9 positions cannot be split into 2"));

    let mut lib = sample();
    lib.board_mpns[0].rows = 5;
    assert_eq!(lib.validate().unwrap_err().path, "board_mpns[0].rows");

    let mut lib = sample();
    lib.families[0].rows = 0;
    assert_eq!(lib.validate().unwrap_err().path, "families[0].rows");

    // through the text: wire_min above wire_max
    let text = SAMPLE.replacen("\"wire_min\": 30000", "\"wire_min\": 999000", 1);
    assert_ne!(text, SAMPLE);
    let e = read_err(&text);
    assert!(
        e.path.starts_with("contacts[") && e.path.ends_with(".wire_min"),
        "{e}"
    );
}

#[test]
fn keying_must_be_a_variant_of_the_family() {
    let mut lib = sample();
    lib.housings[2].keying = "C".into();
    let e = lib.validate().unwrap_err();
    assert_eq!(e.path, "housings[2].keying");
    assert!(e.message.contains("\"C\" is not a variant"));

    let mut lib = sample();
    lib.board_mpns[0].keying = "A".into(); // family 1 has no keying
    assert_eq!(lib.validate().unwrap_err().path, "board_mpns[0].keying");

    let mut lib = sample();
    lib.families[1].keying.push("A".into());
    assert_eq!(lib.validate().unwrap_err().path, "families[1].keying[2]");
}

#[test]
fn duplicate_maker_and_mpn_in_one_table_is_rejected() {
    let mut lib = sample();
    lib.housings[1].mpn = " syn-h254-04 ".into();
    let e = lib.validate().unwrap_err();
    assert_eq!(e.path, "housings[1].mpn");
    assert!(e.message.contains("already in housings[0]"));

    let mut lib = sample();
    lib.board_mpns[2].mpn = "SYNB125 03".into(); // = "syn b125 03" of row 3 after normalization, same maker
    assert_eq!(lib.validate().unwrap_err().path, "board_mpns[3].mpn");

    // other maker → allowed
    let mut lib = sample();
    lib.housings[1].mpn = "SYN-H254-04".into();
    lib.housings[1].maker = "Other synthetic".into();
    lib.validate().unwrap();

    // a family name used twice
    let mut lib = sample();
    lib.families[2].name = "syn-2.54 CRIMP".into();
    assert_eq!(lib.validate().unwrap_err().path, "families[2].name");
}

#[test]
fn version_format_keys_and_numbers_are_strict() {
    let e = read_err(&edit("\"version\": 1,", "\"version\": 2,"));
    assert_eq!(e.path, "version");
    assert!(e.message.contains("newer"), "{e}");
    let e = read_err(&edit("\"version\": 1,", "\"version\": 0,"));
    assert_eq!(e.path, "version");
    let e = read_err(&edit(
        "\"format\": \"tracetium-harness-library\"",
        "\"format\": \"tracetium-assembly\"",
    ));
    assert_eq!(e.path, "format");

    let e = read_err(&SAMPLE.replacen("\"rows\": 2,", "\"rows\": 2.0,", 1));
    assert!(e.path.ends_with(".rows"), "{e}");
    assert!(e.message.contains("2.0"), "{e}");
    let e = read_err(&SAMPLE.replacen("\"rating_ma\": 1000,", "\"rating_ma\": -1,", 1));
    assert!(e.path.ends_with(".rating_ma"), "{e}");
    let e = read_err(&SAMPLE.replacen("\"note\": \"\"", "\"note\": \"\", \"colour\": 1", 1));
    assert!(e.path.ends_with(".colour"), "{e}");
    assert!(e.message.contains("unknown key"));
    let e = read_err(&SAMPLE.replacen("\"note\": \"\"", "\"note\": \"\", \"note\": \"x\"", 1));
    assert!(e.message.contains("repeated"), "{e}");
    let e = read_err(&SAMPLE.replacen(",\n      \"note\": \"\"", "", 1));
    assert!(e.message.contains("\"note\" is missing"), "{e}");
    let e = read_err(&SAMPLE.replacen("\"role\": \"plug\"", "\"role\": \"socket\"", 1));
    assert!(e.path.ends_with(".role"), "{e}");
    let e = read_err(&SAMPLE.replacen("\"plating\": \"Au\"", "\"plating\": \"gold\"", 1));
    assert!(e.path.ends_with(".plating"), "{e}");
    let e = read_err("{\"format\": \"tracetium-harness-library\"");
    assert!(e.path.is_empty() && e.line.is_some(), "{e}");
    let e = HarnessLibrary::from_bytes(b"{\xff}").unwrap_err();
    assert!(e.message.contains("UTF-8"));
}

#[test]
fn a_list_over_the_limit_is_rejected() {
    let small = Limits {
        max_entries: 3,
        ..Limits::default()
    };
    let e = HarnessLibrary::from_text_with(SAMPLE, small).unwrap_err();
    assert!(e.message.contains("more than 3"), "{e}");
    assert_eq!(Limits::default().max_entries, 1_000_000);
}

#[test]
fn ten_thousand_random_mutations_never_panic() {
    let base = SAMPLE.as_bytes();
    let mut state: u64 = 0x5EED_0216;
    let mut next = move || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let tokens: [&[u8]; 12] = [
        b"\"", b",", b"{", b"}", b"[", b"]", b"null", b"-1", b"1.5", b"\\u", b"0", b"\"fam_",
    ];
    let mut accepted = 0;
    for _ in 0..10_000 {
        let mut m = base.to_vec();
        for _ in 0..1 + next() % 3 {
            let len = m.len().max(1);
            let at = (next() as usize) % len;
            match next() % 5 {
                0 => {
                    if at < m.len() {
                        m[at] = (next() & 0xFF) as u8;
                    }
                }
                1 => {
                    let n = (1 + next() % 16) as usize;
                    let end = (at + n).min(m.len());
                    m.drain(at..end);
                }
                2 => {
                    let t = tokens[(next() as usize) % tokens.len()];
                    let at = at.min(m.len());
                    m.splice(at..at, t.iter().copied());
                }
                3 => {
                    let n = (1 + next() % 64) as usize;
                    let end = (at + n).min(m.len());
                    let chunk = m[at..end].to_vec();
                    m.splice(at..at, chunk);
                }
                _ => {
                    if at < m.len() && m[at].is_ascii_digit() {
                        m[at] = b'0' + (next() % 10) as u8;
                    }
                }
            }
        }
        if let Ok(lib) = HarnessLibrary::from_bytes(&m) {
            accepted += 1;
            // whatever is accepted is a valid library and writes canonically
            let text = lib.to_text().unwrap();
            assert_eq!(HarnessLibrary::from_text(&text).unwrap(), lib);
        }
    }
    assert!(accepted < 10_000);
}

#[test]
fn awg_is_shown_from_the_gauge_definition() {
    for (gauge, mm2) in [(20, 0.518), (24, 0.205), (18, 0.823)] {
        let got = awg_area_mm2(gauge);
        assert!((got - mm2).abs() <= 0.001, "AWG {gauge}: {got}");
    }
    assert_eq!(nearest_awg(518_000), Some(20));
    assert_eq!(nearest_awg(500_000), Some(20));
    assert_eq!(nearest_awg(205_000), Some(24));
    assert_eq!(nearest_awg(0), None);
}

#[test]
fn mpn_normalization() {
    assert_eq!(normalize_mpn("syn-1234 ab"), normalize_mpn("SYN-1234AB"));
    assert_eq!(normalize_mpn("  SYN\t12 34\n"), "syn1234");
}
