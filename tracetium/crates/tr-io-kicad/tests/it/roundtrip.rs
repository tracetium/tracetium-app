//! Every committed fixture is written back byte for byte, in both dialects.

use std::path::Path;
use tr_io_kicad::sexpr::Doc;

fn fixture(rel: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn fixtures_round_trip_exactly() {
    for f in [
        "demo7/demo.kicad_sch",
        "demo7/load.kicad_sch",
        "demo10/demo.kicad_sch",
        "demo10/load.kicad_sch",
    ] {
        let text = fixture(f);
        let d = Doc::parse(text.clone()).unwrap_or_else(|e| panic!("{f}: {e}"));
        assert_eq!(d.write(), text, "{f}");
        let s = d.src();
        let root = d.root().expect("root list");
        assert_eq!(root.head(s), Some("kicad_sch"), "{f}");
        assert_eq!(
            root.children(s, "symbol").count(),
            if f.contains("demo.") { 4 } else { 2 },
            "{f}"
        );
    }
    let text = fixture("rules.kicad_dru");
    assert_eq!(Doc::parse_rules(text.clone()).unwrap().write(), text);
}

#[test]
fn both_dialects_hold_the_same_design() {
    let (a, b) = (
        Doc::parse(fixture("demo7/demo.kicad_sch")).unwrap(),
        Doc::parse(fixture("demo10/demo.kicad_sch")).unwrap(),
    );
    let (ra, rb) = (a.root().unwrap(), b.root().unwrap());
    assert_eq!(ra.prop(a.src(), "version").as_deref(), Some("20230121"));
    assert_eq!(rb.prop(b.src(), "version").as_deref(), Some("20260306"));
    // bare in the old dialect, quoted in the new one – the value is the same
    assert_eq!(ra.prop(a.src(), "uuid"), rb.prop(b.src(), "uuid"));
    for kind in [
        "wire",
        "label",
        "global_label",
        "junction",
        "no_connect",
        "sheet",
        "symbol",
        "text",
    ] {
        assert_eq!(
            ra.children(a.src(), kind).count(),
            rb.children(b.src(), kind).count(),
            "{kind}"
        );
    }
    let title = |d: &Doc| {
        d.root()
            .unwrap()
            .child(d.src(), "title_block")
            .unwrap()
            .child(d.src(), "comment")
            .unwrap()
            .arg(d.src(), 1)
            .map(|c| c.into_owned())
    };
    assert_eq!(
        title(&a).as_deref(),
        Some("written by hand; \"quotes\", back\\slash and µ in one string")
    );
    assert_eq!(title(&a), title(&b));
}
