//! A "|" ends a field of a text record: a text holding one was cut there on saving, without a word. The writers of
//! sheets and symbol libraries refuse it, name the object and leave the file as it was.
use tr_io_refeda::schdoc::{read_schdoc, write_schdoc};
use tr_io_refeda::schlib::{
    add_schlib_component, read_schlib_bytes, write_schlib_component, LibEdit,
};
use tr_model::sch::SchKind;

fn project(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-io-bar-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    dir
}

#[test]
fn a_sheet_text_with_a_bar_is_refused_and_the_file_stays() {
    let path = project("sheet").join("Child.SchDoc");
    let before = std::fs::read(&path).unwrap();
    for bad in ["A|B", "A\0B"] {
        let mut sheet = read_schdoc(&path).unwrap();
        let o = sheet
            .objects
            .iter_mut()
            .find(|o| o.kind == SchKind::Designator)
            .unwrap();
        o.text = bad.into();
        o.touch();
        let id = o.id.0;
        let e = write_schdoc(&sheet, Some(&before), &path)
            .unwrap_err()
            .to_string();
        assert!(e.contains(&format!("Designator {id}: Text")), "{e}");
        assert!(e.contains("cannot store"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn a_symbol_text_with_a_bar_is_refused_and_a_pin_keeps_it() {
    let path = project("lib").join("Sample.SchLib");
    let before = std::fs::read(&path).unwrap();
    let lib = read_schlib_bytes(&before).unwrap();
    let c = &lib[0];
    let edits = |record: &str, key: &str| -> Vec<LibEdit> {
        let mut done = false;
        let edits = c.objects.iter().enumerate().map(|(i, o)| {
            let mut props = o.props.clone();
            let hit = !done && props.get("RECORD") == Some(record);
            if hit {
                props.set(key, "A|B");
                done = true;
            }
            LibEdit {
                props,
                record: Some(i),
                untouched: !hit,
            }
        });
        edits.collect()
    };
    let e = write_schlib_component(&before, c, &edits("1", "ComponentDescription"), &path)
        .unwrap_err()
        .to_string();
    let named = e.to_ascii_lowercase();
    assert!(named.contains("componentdescription \"a|b\""), "{e}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // the record of a library pin is binary: its texts carry their length
    write_schlib_component(&before, c, &edits("2", "Name"), &path).unwrap();
    let back = read_schlib_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let mut pins = back[0].objects.iter().filter(|o| o.kind == SchKind::Pin);
    assert!(pins.any(|p| p.name == "A|B"));
}

#[test]
fn a_new_component_name_with_a_bar_or_nul_is_refused_and_the_file_stays() {
    let path = project("newcomp").join("Sample.SchLib");
    let before = std::fs::read(&path).unwrap();
    for bad in ["A|B", "A\0B"] {
        let e = add_schlib_component(&before, bad, &path)
            .unwrap_err()
            .to_string();
        assert!(e.contains(&format!("component name {bad:?}")), "{e}");
        assert!(e.contains("| or control characters"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    // a plain name still goes in and reads back whole
    add_schlib_component(&before, "A_B", &path).unwrap();
    let back = read_schlib_bytes(&std::fs::read(&path).unwrap()).unwrap();
    assert!(back.iter().any(|c| c.name == "A_B"));
}
