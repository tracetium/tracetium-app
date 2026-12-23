//! Special strings that join text and numbers: text + a number stays text (no arithmetic), brackets inside quoted
//! text or in a parameter value are kept, and a value with a dash or leading zeros is shown exactly as stored.
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::mil;
use tr_render::sheet::{special_string_state, Special};

fn sheet(params: &[(&str, &str)]) -> Sheet {
    let mut objects = vec![SchObject::new(SchId(0), SchKind::Sheet)];
    for (i, (name, value)) in params.iter().enumerate() {
        let mut p = SchObject::new(SchId(i as u32 + 1), SchKind::Parameter);
        p.name = name.to_string();
        p.text = value.to_string();
        objects.push(p);
    }
    Sheet {
        file_name: "s.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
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

fn shown(s: &Sheet, text: &str) -> (String, Special) {
    let (v, st) = special_string_state(s, text);
    (v.into_owned(), st)
}

#[test]
fn text_joined_with_a_number_stays_text() {
    let s = sheet(&[("Prefix", "REV"), ("Count", "3"), ("Board", "MB")]);
    for (text, want) in [
        ("='Rev'+3", "Rev3"),
        ("=Prefix+Count", "REV3"),
        ("=Prefix+12", "REV12"),
        ("=Board+'-'+Count+'-'+Prefix", "MB-3-REV"),
        ("=Count+'x'", "3x"),
    ] {
        assert_eq!(
            shown(&s, text),
            (want.to_string(), Special::Resolved),
            "{text}"
        );
    }
}

#[test]
fn brackets_in_text_are_kept() {
    let s = sheet(&[("Bus", "DATA[0..7]"), ("N", "5")]);
    for (text, want) in [
        ("=Bus", "DATA[0..7]"),
        ("='D['+N+']'", "D[5]"),
        ("=Bus+' ['+'spare'+']'", "DATA[0..7] [spare]"),
    ] {
        assert_eq!(
            shown(&s, text),
            (want.to_string(), Special::Resolved),
            "{text}"
        );
    }
}

#[test]
fn dashes_and_leading_zeros_are_kept() {
    let s = sheet(&[
        ("PartNo", "0042"),
        ("Rev", "007"),
        ("Range", "10-20"),
        ("Code", "-05"),
    ]);
    for (text, want) in [
        ("=Range", "10-20"),
        ("=PartNo", "0042"),
        ("=PartNo+'-'+Rev", "0042-007"),
        ("=Code", "-05"),
        ("='A-'+Rev", "A-007"),
    ] {
        assert_eq!(
            shown(&s, text),
            (want.to_string(), Special::Resolved),
            "{text}"
        );
    }
}
