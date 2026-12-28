//! Page options of a sheet record (Q-347, Q-306): every option written, saved and read back, with the keys RefEDA
//! writes.
use tr_io_refeda::schdoc::{read_schdoc, write_schdoc};
use tr_io_refeda::sheetpage::*;
use tr_model::sch::{Sheet, STANDARD_SHEET_ZONES};
use tr_model::units::mil;

const PAGE_KEYS: [&str; 12] = [
    "SheetStyle",
    "UseCustomSheet",
    "CustomX",
    "CustomY",
    "CustomXZones",
    "CustomYZones",
    "CustomMarginWidth",
    "BorderOn",
    "ReferenceZonesOn",
    "TitleBlockOn",
    "DocumentBorderStyle",
    "TemplateFileName",
];

/// The sheet after `change`, a save on top of the original bytes and a fresh read; with its page keys.
fn saved(name: &str, change: impl FnOnce(&mut Sheet)) -> (Sheet, Vec<(&'static str, String)>) {
    let dir = std::env::temp_dir().join(format!("tr-sheet-page-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("s.SchDoc");
    let bytes = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let mut s = read_schdoc(&path).unwrap();
    change(&mut s);
    s.objects[0].touch();
    write_schdoc(&s, Some(&bytes), &path).unwrap();
    let back = read_schdoc(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let p = &back.objects[0].props;
    let keys = PAGE_KEYS
        .iter()
        .filter_map(|k| Some((*k, p.get(k)?.to_string())))
        .collect();
    (back, keys)
}

fn get<'a>(keys: &'a [(&str, String)], k: &str) -> Option<&'a str> {
    keys.iter().find(|x| x.0 == k).map(|x| x.1.as_str())
}

#[test]
fn every_standard_size_is_saved_by_its_number() {
    for (i, z) in STANDARD_SHEET_ZONES.iter().enumerate() {
        let (s, keys) = saved(&format!("std{i}"), |s| {
            set_standard_size(&mut s.objects[0], i)
        });
        let want = (i > 0).then(|| i.to_string());
        assert_eq!(get(&keys, "SheetStyle"), want.as_deref(), "{}", z.0);
        assert_eq!(get(&keys, "UseCustomSheet"), None);
        assert_eq!(s.width, mil(z.1 as f64 * 10.0), "{}", z.0);
        assert_eq!(s.height, mil(z.2 as f64 * 10.0), "{}", z.0);
        let p = sheet_page(&s).unwrap();
        assert_eq!(p.style, Some(i));
        assert_eq!((p.page.x_zones, p.page.y_zones), (z.3 as u32, z.4 as u32));
        assert_eq!(p.page.margin, mil(z.5 as f64 * 10.0));
    }
}

#[test]
fn a_custom_page_is_saved_in_ten_mil_units_and_a_standard_size_ends_it() {
    let page = CustomPage {
        width: mil(12344.0), // the file has steps of 10 mil
        height: mil(8000.0),
        x_zones: 5,
        y_zones: 3,
        margin: mil(250.0),
    };
    let (s, keys) = saved("custom", |s| {
        set_standard_size(&mut s.objects[0], 2);
        set_custom_size(&mut s.objects[0], page).unwrap();
    });
    let want = [
        ("UseCustomSheet", "T"),
        ("CustomX", "1234"),
        ("CustomY", "800"),
        ("CustomXZones", "5"),
        ("CustomYZones", "3"),
        ("CustomMarginWidth", "25"),
    ];
    for (k, v) in want {
        assert_eq!(get(&keys, k), Some(v), "{k}");
    }
    assert_eq!(get(&keys, "SheetStyle"), None);
    let p = sheet_page(&s).unwrap();
    let width = mil(12340.0);
    assert_eq!((p.style, p.page), (None, CustomPage { width, ..page }));
    assert_eq!(s.reference_zones(), Some((5, 3, mil(250.0))));

    let (s, keys) = saved("custom-off", |s| {
        set_custom_size(&mut s.objects[0], page).unwrap();
        set_standard_size(&mut s.objects[0], 1);
    });
    assert_eq!(get(&keys, "UseCustomSheet"), None);
    assert_eq!((s.width, s.height), (mil(15500.0), mil(11100.0)));
}

#[test]
fn an_impossible_custom_page_is_refused_and_changes_nothing() {
    let ok = CustomPage {
        width: mil(5000.0),
        height: mil(4000.0),
        x_zones: 4,
        y_zones: 4,
        margin: mil(200.0),
    };
    assert_eq!(ok.checked(), Ok(ok));
    let bad = [
        CustomPage { width: 0, ..ok },
        CustomPage {
            height: -mil(100.0),
            ..ok
        },
        CustomPage {
            width: mil(1_000_010.0),
            ..ok
        },
        CustomPage {
            margin: -mil(1.0),
            ..ok
        },
        CustomPage {
            margin: -mil(10.0),
            ..ok
        },
        CustomPage {
            margin: mil(2000.0),
            ..ok
        },
        CustomPage { x_zones: 0, ..ok },
        CustomPage { x_zones: 65, ..ok },
        CustomPage { y_zones: 27, ..ok },
        CustomPage {
            width: i64::MIN,
            ..ok
        },
    ];
    let bytes = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
    let path =
        std::env::temp_dir().join(format!("tr-sheet-page-bad-{}.SchDoc", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let s = read_schdoc(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    for b in bad {
        let mut o = s.objects[0].clone();
        assert!(set_custom_size(&mut o, b).is_err(), "{b:?}");
        assert_eq!(o, s.objects[0], "{b:?}");
    }
}

#[test]
fn border_zones_and_title_block_are_saved_with_the_measured_keys() {
    let (s, keys) = saved("off", |s| {
        let o = &mut s.objects[0];
        set_border(o, false);
        set_zones(o, false);
        set_title_block(o, false);
        set_block_style(o, BlockStyle::Ansi);
    });
    assert_eq!(get(&keys, "BorderOn"), None);
    assert_eq!(get(&keys, "ReferenceZonesOn"), Some("T"), "T hides them");
    assert_eq!(get(&keys, "TitleBlockOn"), None);
    assert_eq!(get(&keys, "DocumentBorderStyle"), Some("1"));
    let p = sheet_page(&s).unwrap();
    assert!(!s.border && !p.border && !p.zones && !p.title_block);
    assert_eq!(p.block_style, BlockStyle::Ansi);

    let (s, keys) = saved("on", |s| {
        let o = &mut s.objects[0];
        set_border(o, false);
        set_zones(o, false);
        set_title_block(o, false);
        set_block_style(o, BlockStyle::Ansi);
        set_border(o, true);
        set_zones(o, true);
        set_title_block(o, true);
        set_block_style(o, BlockStyle::Standard);
    });
    assert_eq!(get(&keys, "BorderOn"), Some("T"));
    assert_eq!(get(&keys, "ReferenceZonesOn"), None);
    assert_eq!(get(&keys, "TitleBlockOn"), Some("T"));
    assert_eq!(get(&keys, "DocumentBorderStyle"), None);
    assert!(s.reference_zones().is_some());
}

#[test]
fn a_sheet_of_another_format_has_no_page_options() {
    let mut s = saved("plain", |_| {}).0;
    let size = (s.width, s.height);
    s.header.remove("HEADER");
    assert_eq!(sheet_page(&s), None);
    set_standard_size(&mut s.objects[0], 2);
    s.refresh_page();
    assert_eq!((s.width, s.height), size, "its size is not in the record");
}

#[test]
fn damaged_page_values_do_not_panic() {
    let (s, _) = saved("damaged", |s| {
        let p = &mut s.objects[0].props;
        p.set("UseCustomSheet", "T");
        p.set("CustomX", i64::MAX.to_string());
        p.set("CustomY", "-5");
        p.set("CustomMarginWidth", i64::MAX.to_string());
    });
    assert_eq!(s.width, mil(1_000_000.0), "bounded");
    assert_eq!(s.zone_layout().2, mil(1_000_000.0), "bounded");
    assert_eq!(sheet_page(&s).unwrap().page.margin, mil(1_000_000.0));
    let (s, _) = saved("damaged-margin", |s| {
        let p = &mut s.objects[0].props;
        p.set("UseCustomSheet", "T");
        p.set("CustomMarginWidth", i64::MIN.to_string());
    });
    assert_eq!(s.zone_layout().2, 0);
    let (s, _) = saved("style", |s| s.objects[0].props.set("SheetStyle", "99"));
    assert_eq!(sheet_page(&s).unwrap().style, Some(0));
    assert_eq!(s.width, mil(11500.0));
}
