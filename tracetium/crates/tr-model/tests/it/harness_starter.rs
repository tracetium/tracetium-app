//! The starter harness library shipped with the release (QUEUE Q-264, rules in `docs/formats/harness-library.md`
//! section "Starter library"): every `.TrHlib` in `assets/harness-starter/` reads, is in the writer's canonical
//! form, has no incomplete row, names a dated public source on every row, holds no placeholder maker or MPN, and
//! every part can be used: mates resolve, every housing has a contact, every board MPN has a mating housing by the
//! existing lookup rule. The checker itself is pinned on mutations of the synthetic phase-1 sample.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use tr_model::harness_lib::{normalize_mpn, HarnessLibrary};
use tr_model::harness_lookup::{compatibility, ConnectorFacts};

const SAMPLE: &str = include_str!("../data/harness_lib_v1.TrHlib");

fn starter_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/harness-starter")
}

/// `(file name, text)` of every starter library, sorted by name.
fn starter_files() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(starter_dir()).expect("assets/harness-starter exists") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) == Some("TrHlib") {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            out.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
    out.sort();
    out
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn today_days() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    i64::try_from(secs / 86_400).unwrap()
}

/// `YYYY-MM-DD`, a real calendar day from 2000 up to today.
fn date_problem(date: &str, today: i64) -> Option<String> {
    let b = date.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return Some(format!("\"{date}\" is not YYYY-MM-DD"));
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let s = &date[r];
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse().ok())
            .flatten()
    };
    let (Some(y), Some(m), Some(d)) = (num(0..4), num(5..7), num(8..10)) else {
        return Some(format!("\"{date}\" is not YYYY-MM-DD"));
    };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let month_days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Some(format!("\"{date}\" has no month {m}")),
    };
    if d < 1 || d > month_days {
        return Some(format!("\"{date}\" is not a day of the calendar"));
    }
    if y < 2000 {
        return Some(format!("\"{date}\" is before 2000"));
    }
    if days_from_civil(y, m, d) > today {
        return Some(format!("\"{date}\" lies in the future"));
    }
    None
}

/// The rule: `<document title and revision>, <https URL>, retrieved YYYY-MM-DD`.
fn source_problem(source: &str, today: i64) -> Option<String> {
    let Some((rest, date)) = source.rsplit_once(", retrieved ") else {
        return Some("does not end with \", retrieved YYYY-MM-DD\"".to_string());
    };
    if let Some(p) = date_problem(date, today) {
        return Some(p);
    }
    let Some((title, url)) = rest.rsplit_once(", ") else {
        return Some("has no \"<title and revision>, <URL>\" part".to_string());
    };
    if title.trim().is_empty() || title.trim() != title {
        return Some("has no document title".to_string());
    }
    let Some(host) = url.strip_prefix("https://") else {
        return Some(format!("the URL \"{url}\" does not start with https://"));
    };
    let host = host.split('/').next().unwrap_or("");
    if url.chars().any(char::is_whitespace) || !host.contains('.') || host.starts_with('.') {
        return Some(format!("\"{url}\" is not a URL"));
    }
    None
}

/// A maker or MPN that stands for "not known yet".
fn placeholder(value: &str) -> bool {
    let v = value.trim().to_lowercase();
    const WORDS: [&str; 8] = [
        "tbd",
        "todo",
        "xxx",
        "placeholder",
        "example",
        "unknown",
        "synthetic",
        "...",
    ];
    v.is_empty()
        || v == "n/a"
        || v.starts_with("syn-")
        || v.contains(['?', '*'])
        || WORDS.iter().any(|w| v.contains(w))
}

/// Every rule of the starter library over a set of libraries shipped together; one line per problem.
fn problems(libs: &[(&str, &HarnessLibrary)], today: i64) -> Vec<String> {
    let mut out = Vec::new();
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    let mut id_seen = |out: &mut Vec<String>, id: String, at: String| {
        if let Some(first) = ids.insert(id.clone(), at.clone()) {
            out.push(format!("{at}: the ID {id} is also used by {first}"));
        }
    };
    let mut mpns: BTreeSet<String> = BTreeSet::new();
    for (_, lib) in libs {
        mpns.extend(lib.housings.iter().map(|h| normalize_mpn(&h.mpn)));
        mpns.extend(lib.board_mpns.iter().map(|b| normalize_mpn(&b.mpn)));
    }

    for (file, lib) in libs {
        id_seen(&mut out, lib.id.to_string(), format!("{file}: id"));
        for inc in lib.incomplete() {
            out.push(format!(
                "{file}: {} is incomplete, missing {}",
                inc.path,
                inc.missing.join(", ")
            ));
        }
        let row = |out: &mut Vec<String>, at: String, maker: &str, mpn: Option<&str>, src| {
            if placeholder(maker) {
                out.push(format!("{at}.maker \"{maker}\" is empty or a placeholder"));
            }
            if let Some(mpn) = mpn.filter(|m| placeholder(m)) {
                out.push(format!("{at}.mpn \"{mpn}\" is empty or a placeholder"));
            }
            if let Some(p) = source_problem(src, today) {
                out.push(format!("{at}.source {p}"));
            }
        };
        for (i, f) in lib.families.iter().enumerate() {
            let at = format!("{file}: families[{i}]");
            id_seen(&mut out, f.id.to_string(), at.clone());
            row(&mut out, at, &f.maker, None, &f.source);
        }
        for (i, h) in lib.housings.iter().enumerate() {
            let at = format!("{file}: housings[{i}]");
            id_seen(&mut out, h.id.to_string(), at.clone());
            row(&mut out, at.clone(), &h.maker, Some(&h.mpn), &h.source);
            if h.contacts.is_empty() {
                out.push(format!("{at} \"{}\" has no crimp contact", h.mpn));
            }
            for c in &h.contacts {
                let fits = lib
                    .contacts
                    .iter()
                    .find(|x| x.id == *c)
                    .is_some_and(|x| h.family.is_some_and(|f| x.families.contains(&f)));
                if !fits {
                    out.push(format!(
                        "{at} \"{}\": the contact {c} does not list the housing's family",
                        h.mpn
                    ));
                }
            }
            for m in &h.mates {
                if !mpns.contains(&normalize_mpn(m)) {
                    out.push(format!(
                        "{at} \"{}\": the mate \"{m}\" is not a housing or board MPN of the starter library",
                        h.mpn
                    ));
                }
            }
        }
        for (i, c) in lib.contacts.iter().enumerate() {
            let at = format!("{file}: contacts[{i}]");
            id_seen(&mut out, c.id.to_string(), at.clone());
            row(&mut out, at, &c.maker, Some(&c.mpn), &c.source);
        }
        for (i, b) in lib.board_mpns.iter().enumerate() {
            let at = format!("{file}: board_mpns[{i}]");
            id_seen(&mut out, b.id.to_string(), at.clone());
            row(&mut out, at.clone(), &b.maker, Some(&b.mpn), &b.source);
            let board = ConnectorFacts::of_board_mpn(lib, b);
            let mated = libs.iter().any(|(_, l)| {
                l.housings
                    .iter()
                    .any(|h| compatibility(&board, &ConnectorFacts::of_housing(l, h)).offered())
            });
            if !mated {
                out.push(format!(
                    "{at} \"{}\" has no mating housing (verified or suggestion)",
                    b.mpn
                ));
            }
        }
    }
    out
}

#[test]
fn every_starter_library_reads_and_is_in_the_writers_canonical_form() {
    let files = starter_files();
    assert!(
        files.iter().any(|(n, _)| n == "Starter.TrHlib"),
        "assets/harness-starter/Starter.TrHlib is missing: {files:?}"
    );
    for (name, text) in &files {
        let lib = HarnessLibrary::from_text(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let written = lib.to_text().unwrap();
        assert_eq!(
            &written, text,
            "{name}: the writer's output differs from the file (write it canonical)"
        );
    }
}

#[test]
fn every_starter_library_keeps_the_starter_rules() {
    let files = starter_files();
    let libs: Vec<(String, HarnessLibrary)> = files
        .iter()
        .map(|(n, t)| (n.clone(), HarnessLibrary::from_text(t).unwrap()))
        .collect();
    let refs: Vec<(&str, &HarnessLibrary)> = libs.iter().map(|(n, l)| (n.as_str(), l)).collect();
    let found = problems(&refs, today_days());
    assert!(found.is_empty(), "{}", found.join("\n"));
}

// --- the checker itself --------------------------------------------------------------------------------------

const TODAY: &str = "2026-12-07";

fn today() -> i64 {
    days_from_civil(2026, 12, 7)
}

const GOOD_SOURCE: &str =
    "Sample sheet rev 3, https://parts.invalid/sheet.pdf, retrieved 2026-11-30";

/// The synthetic phase-1 sample with every row made to follow the starter rules.
fn clean_sample() -> HarnessLibrary {
    let mut lib = HarnessLibrary::from_text(SAMPLE).unwrap();
    let rename = |mpn: &str| mpn.replace("SYN-", "PN-").replace("syn ", "pn ");
    for f in &mut lib.families {
        f.maker = "Maker A".into();
        f.source = GOOD_SOURCE.into();
    }
    for h in &mut lib.housings {
        h.maker = "Maker A".into();
        h.mpn = rename(&h.mpn);
        h.mates = h
            .mates
            .iter()
            .filter(|m| *m != "SYN-H200-10P")
            .map(|m| rename(m))
            .collect();
        h.source = GOOD_SOURCE.into();
    }
    for c in &mut lib.contacts {
        c.maker = "Maker A".into();
        c.mpn = rename(&c.mpn);
        c.source = GOOD_SOURCE.into();
    }
    for b in &mut lib.board_mpns {
        b.maker = "Maker A".into();
        b.mpn = rename(&b.mpn);
        b.source = GOOD_SOURCE.into();
    }
    lib
}

fn check(lib: &HarnessLibrary) -> Vec<String> {
    problems(&[("t.TrHlib", lib)], today())
}

fn has(found: &[String], part: &str) -> bool {
    found.iter().any(|p| p.contains(part))
}

#[test]
fn the_cleaned_sample_passes_and_the_raw_sample_does_not() {
    let clean = clean_sample();
    assert!(check(&clean).is_empty(), "{:?}", check(&clean));
    let raw = HarnessLibrary::from_text(SAMPLE).unwrap();
    let found = check(&raw);
    assert!(has(&found, "maker \"Synthetic\""), "{found:?}");
    assert!(has(&found, "mpn \"SYN-H254-04\""), "{found:?}");
    assert!(has(&found, "board_mpns[3].maker \"\""), "{found:?}");
    assert!(has(&found, "the mate \"SYN-H200-10P\""), "{found:?}");
    assert!(has(&found, "source does not end with"), "{found:?}");
}

#[test]
fn a_source_needs_title_https_url_and_a_real_past_date() {
    let t = today();
    assert_eq!(source_problem(GOOD_SOURCE, t), None);
    assert_eq!(
        source_problem(
            &format!("Sheet rev A, https://a.invalid/x, retrieved {TODAY}"),
            t
        ),
        None
    );
    for (bad, why) in [
        ("Sheet rev A, https://a.invalid/x", "does not end"),
        ("measured", "does not end"),
        ("https://a.invalid/x, retrieved 2026-01-02", "no \"<title"),
        (
            ", https://a.invalid/x, retrieved 2026-01-02",
            "no document title",
        ),
        (
            "Sheet, http://a.invalid/x, retrieved 2026-01-02",
            "https://",
        ),
        (
            "Sheet, https://localhost/x, retrieved 2026-01-02",
            "not a URL",
        ),
        (
            "Sheet, https://a.invalid/x y, retrieved 2026-01-02",
            "not a URL",
        ),
        (
            "Sheet, https://a.invalid/x, retrieved 2026-1-02",
            "YYYY-MM-DD",
        ),
        (
            "Sheet, https://a.invalid/x, retrieved 2026-13-02",
            "no month",
        ),
        (
            "Sheet, https://a.invalid/x, retrieved 2026-02-29",
            "not a day",
        ),
        (
            "Sheet, https://a.invalid/x, retrieved 1999-12-31",
            "before 2000",
        ),
        ("Sheet, https://a.invalid/x, retrieved 2026-12-08", "future"),
    ] {
        let p = source_problem(bad, t).unwrap_or_else(|| panic!("accepted: {bad}"));
        assert!(p.contains(why), "{bad}: {p}");
    }
    assert_eq!(
        source_problem("Sheet, https://a.invalid/x, retrieved 2024-02-29", t),
        None
    );
}

#[test]
fn placeholders_are_caught_and_real_part_numbers_are_not() {
    for bad in [
        "", " ", "TBD", "todo", "B4B-XXX", "?", "PN-*", "n/a", "Unknown", "SYN-1", "...",
    ] {
        assert!(placeholder(bad), "{bad:?}");
    }
    for ok in [
        "Maker A",
        "PN-H254-04",
        "B4B-XH-A",
        "43025-0400",
        "pn b125 03",
    ] {
        assert!(!placeholder(ok), "{ok:?}");
    }
}

#[test]
fn unusable_parts_are_caught() {
    let mut lib = clean_sample();
    lib.housings[2].contacts.clear();
    assert!(has(&check(&lib), "has no crimp contact"));

    let mut lib = clean_sample();
    lib.housings[0].mates.push("PN-NOWHERE".into());
    assert!(has(&check(&lib), "the mate \"PN-NOWHERE\""));

    let mut lib = clean_sample();
    let other = lib.families[1].id;
    let c = lib.housings[0].contacts[0];
    let contact = lib.contacts.iter_mut().find(|x| x.id == c).unwrap();
    contact.families = vec![other];
    assert!(has(&check(&lib), "does not list the housing's family"));

    // the 6-way header loses its housing when its positions change
    let mut lib = clean_sample();
    let b = lib
        .board_mpns
        .iter_mut()
        .find(|b| b.mpn == "PN-B254-06")
        .unwrap();
    b.positions = 8;
    assert!(has(&check(&lib), "\"PN-B254-06\" has no mating housing"));

    let mut lib = clean_sample();
    lib.contacts[0].source.clear();
    let found = check(&lib);
    assert!(
        has(&found, "contacts[0] is incomplete, missing source"),
        "{found:?}"
    );
}

#[test]
fn an_id_shared_by_two_shipped_files_is_caught() {
    let a = clean_sample();
    let found = problems(&[("a.TrHlib", &a), ("b.TrHlib", &a)], today());
    assert!(has(&found, "b.TrHlib: id: the ID hlb_"), "{found:?}");
}

#[test]
fn an_empty_library_passes() {
    let text = "{\n  \"format\": \"tracetium-harness-library\",\n  \"version\": 1,\n  \"id\": \"hlb_00000000000000000000000000000001\",\n  \"name\": \"Empty\",\n  \"families\": [],\n  \"housings\": [],\n  \"contacts\": [],\n  \"board_mpns\": []\n}\n";
    let lib = HarnessLibrary::from_text(text).unwrap();
    assert_eq!(lib.to_text().unwrap(), text);
    assert!(check(&lib).is_empty());
}
