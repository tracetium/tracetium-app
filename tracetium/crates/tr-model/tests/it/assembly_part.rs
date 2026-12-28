//! Mechanical parts in the assembly file: where they are written, what is refused.
use tr_model::assembly::{Assembly, Axis, ErrorKind, Transform};
use tr_model::assembly_part::{colour_of_text, colour_text, PartUse};
use tr_model::our_id::{OurId, SeededIds};

const PLAIN: &str = include_str!("../data/assembly_v1.TrMbd");
const GOLDEN: &str = include_str!("../data/assembly_v1_part.TrMbd");
const PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/assembly_v1_part.TrMbd"
);

/// The canonical sample with a turned, half transparent, red part and one that is as its file says.
fn built() -> (Assembly, OurId) {
    let ids = &mut SeededIds::new(0x3d);
    let mut asm = Assembly::from_text(PLAIN).unwrap();
    let mut p = PartUse::new(ids, "Diffuser", "mechanics/diffuser.step");
    p.transform = Transform {
        origin: [100_000_000, -5, 0],
        ..Transform::IDENTITY
    }
    .quarter_turned(Axis::X, 1);
    p.colour = Some([0xc8, 0x10, 0x0a]);
    p.opacity = 40;
    let id = p.id();
    asm.restore_part(p).unwrap();
    let name = asm.next_part_designator("Diffuser");
    asm.restore_part(PartUse::new(ids, &name, "mechanics/diffuser.step"))
        .unwrap();
    (asm, id)
}

#[test]
fn parts_are_the_last_list_and_a_file_without_them_keeps_its_bytes() {
    let (asm, id) = built();
    let text = asm.to_text().unwrap();
    if std::env::var_os("TR_BLESS").is_some() {
        std::fs::write(PATH, &text).unwrap();
    }
    assert_eq!(text, GOLDEN);
    assert_eq!(Assembly::from_text(GOLDEN).unwrap(), asm);
    let (head, _) = GOLDEN.split_once(",\n  \"parts\": [").unwrap();
    assert_eq!(format!("{head}\n}}\n"), PLAIN);
    assert_eq!(asm.part(id).unwrap().opacity, 40);
    assert_eq!(asm.next_part_designator("Diffuser"), "Diffuser 3");
    assert_eq!(asm.next_part_designator(" "), "Part");
    assert_eq!(asm.boards().count(), 3, "a part is no board");
}

#[test]
fn what_a_part_must_not_be_is_refused_with_its_place() {
    let cases = [
        ("\"opacity\": 40", "\"opacity\": 0", "opacity", "1 to 100"),
        ("\"opacity\": 40", "\"opacity\": 256", "opacity", "1 to 100"),
        ("\"opacity\": 40", "\"opacity\": -1", "opacity", "1 to 100"),
        ("#c8100a", "red", "colour", "#rrggbb"),
        ("#c8100a", "#c8100é", "colour", "#rrggbb"),
        ("\"Diffuser 2\"", "\"Diffuser\"", "designator", "used twice"),
        ("mechanics/diffuser.step", "/abs.step", "file", "relative"),
        ("[0, 0, -1000000000]", "[0, 0, 1000000000]", "rotation", ""),
    ];
    for (from, to, field, why) in cases {
        let (head, parts) = GOLDEN.split_once("\"parts\"").unwrap();
        let text = format!("{head}\"parts\"{}", parts.replacen(from, to, 1));
        assert_ne!(text, GOLDEN, "{from}");
        let e = Assembly::from_text(&text).unwrap_err();
        assert!(e.field.starts_with("parts["), "{to}: {e:?}");
        assert!(e.field.contains(field), "{to}: {e:?}");
        assert!(e.message.contains(why) && e.line.is_some(), "{to}: {e:?}");
    }
}

#[test]
fn a_refused_change_leaves_the_part_as_it_was() {
    let (mut asm, id) = built();
    let before = asm.clone();
    let mut p = asm.part(id).unwrap().clone();
    p.designator = "Diffuser 2".into();
    assert_eq!(asm.set_part(p).unwrap_err().kind, ErrorKind::Value);
    assert_eq!(asm, before);
    let gone = asm.remove_part(id).unwrap();
    assert_eq!(
        asm.remove_part(id).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    asm.restore_part(gone).unwrap();
    assert_eq!(asm, before);
}

#[test]
fn colours_as_text() {
    assert_eq!(colour_of_text("#0aFF80"), Some([10, 255, 128]));
    assert_eq!(colour_text([10, 255, 128]), "#0aff80");
    for bad in ["", "#", "0aff80", "#0aff8", "#0aff800", "#+aff80"] {
        assert_eq!(colour_of_text(bad), None, "{bad}");
    }
}
