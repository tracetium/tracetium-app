//! Q-494: the variant sections of a project file edited as text. Every test compares whole texts, so a byte outside
//! the change that moved is a failure.
use tr_io_refeda::project::{parse_variants, project_text, rewrite_project_file};
use tr_io_refeda::project_variants::*;

const HEAD: &str = "\u{feff}[Design]\r\nVersion=1.0\r\n odd line \r\n\r\n[Document1]\r\nDocumentPath=A.SchDoc\r\n\r\n";
const LITE: &str = "[ProjectVariant1]\r\nUniqueId=AAAA\r\nDescription=Lite\r\nAllowFabrication=0\r\nKept=x|y\r\n\
ParameterCount=0\r\nVariationCount=4\r\nVariation1=Designator=R1|UniqueId=\\AB\\CD|Kind=1|AlternatePart=\r\n\
Variation2=Designator=C1|UniqueId=\\C|Kind=2|AlternatePart=C_0603\r\n\
Variation3=Designator=U1|UniqueId=\\U|Kind=1|AlternatePart=\r\n\
Variation4=Designator=R2|UniqueId=\\R2|Kind=0|AlternatePart=4k7\r\n\
ParamVariation1=ParameterName=Comment|VariantValue=4k7\r\nParamDesignator1=R2\r\n\
ParamVariation2=ParameterName=Value|VariantValue=1u\r\nParamDesignator2=C1\r\nParamVariationCount=2\r\n";
const TAIL: &str = "\r\n[Configuration1]\r\nName=\r\n";

fn text() -> String {
    format!("{HEAD}{LITE}{TAIL}")
}
fn part(d: &str, u: &str) -> VariantPart {
    VariantPart {
        designator: d.into(),
        uid_path: u.into(),
    }
}

#[test]
fn a_part_is_left_out_and_fitted_again() {
    let t = text();
    let off = set_fitted(&t, 0, &part("R7", "\\AB\\EF"), false).unwrap();
    let row = "Variation5=Designator=R7|UniqueId=\\AB\\EF|Kind=1|AlternatePart=\r\n";
    let want = t
        .replace("\r\nVariationCount=4", "\r\nVariationCount=5")
        .replace("ParamVariationCount", &format!("{row}ParamVariationCount"));
    assert_eq!(off, want);
    assert!(parse_variants(&off)[0].not_fitted.contains("R7"));
    // nothing to do: nothing changes
    assert_eq!(set_fitted(&off, 0, &part("R7", ""), false).unwrap(), off);
    assert_eq!(set_fitted(&t, 0, &part("R2", ""), true).unwrap(), t);
    // back again: the very same bytes
    assert_eq!(set_fitted(&off, 0, &part("R7", ""), true).unwrap(), t);
}

#[test]
fn the_rows_behind_a_removed_one_move_up() {
    let on = set_fitted(&text(), 0, &part("R1", ""), true).unwrap();
    let want = text()
        .replace(
            "Variation1=Designator=R1|UniqueId=\\AB\\CD|Kind=1|AlternatePart=\r\n",
            "",
        )
        .replace("Variation2=Des", "Variation1=Des")
        .replace("Variation3=Des", "Variation2=Des")
        .replace("Variation4=Des", "Variation3=Des")
        .replace("\r\nVariationCount=4", "\r\nVariationCount=3");
    assert_eq!(on, want);
    let v = &parse_variants(&on)[0];
    assert_eq!(v.not_fitted.iter().collect::<Vec<_>>(), ["U1"]);
    assert_eq!(v.alternate["C1"], "C_0603");
}

/// Only its Kind changes (measured), and fitted again it has its values back.
#[test]
fn a_part_with_values_is_left_out() {
    let r2 = part("R2", "\\R2");
    let off = set_fitted(&text(), 0, &r2, false).unwrap();
    let want = text().replace("|Kind=0|AlternatePart=4k7", "|Kind=1|AlternatePart=4k7");
    assert_eq!(off, want);
    for v in [Some("1"), None] {
        let e = set_parameter(&off, 0, &r2, "Comment", v).unwrap_err();
        assert!(e.contains("not fitted"), "{e}");
    }
    assert_eq!(set_fitted(&off, 0, &r2, true).unwrap(), text());
}

const PAIR: &str =
    "ParamVariation1=ParameterName=Comment|VariantValue=4k7\r\nParamDesignator1=R2\r\n";

#[test]
fn an_alternate_part_is_never_changed() {
    for fitted in [true, false] {
        let e = set_fitted(&text(), 0, &part("C1", ""), fitted).unwrap_err();
        assert!(e.contains("alternate part"), "{e}");
    }
}

/// A section as the reference tool wrote it (measured): two parts left out, one with a Comment and a value of its own.
/// The same commands in the same order make the same bytes.
#[test]
fn the_measured_section_comes_out_byte_for_byte() {
    let want = "[ProjectVariant1]\r\nUniqueId=ID\r\nDescription=Lite\r\nAllowFabrication=0\r\nParameterCount=0\r\n\
VariationCount=3\r\nVariation1=Designator=R1|UniqueId=\\RONEAAAA|Kind=1|AlternatePart=\r\n\
Variation2=Designator=U1|UniqueId=\\UPARTTWO|Kind=1|AlternatePart=\r\n\
Variation3=Designator=R2|UniqueId=\\RTWOBBBB|Kind=0|AlternatePart=RES2LITE\r\n\
ParamVariation1=ParameterName=Comment|VariantValue=RES2LITE\r\nParamDesignator1=R2\r\n\
ParamVariation2=ParameterName=Value|VariantValue=22k\r\nParamDesignator2=R2\r\nParamVariationCount=2\r\n\r\n";
    let r2 = part("R2", "\\RTWOBBBB");
    let t = add_variant(&format!("{HEAD}{}", &TAIL[2..]), "Lite", "ID").unwrap();
    let t = set_fitted(&t, 0, &part("R1", "\\RONEAAAA"), false).unwrap();
    let t = set_fitted(&t, 0, &part("U1", "\\UPARTTWO"), false).unwrap();
    let t = set_parameter(&t, 0, &r2, "Comment", Some("RES2LITE")).unwrap();
    let t = set_parameter(&t, 0, &r2, "Value", Some("22k")).unwrap();
    assert_eq!(t, format!("{HEAD}{want}{}", &TAIL[2..]));
    // a value of R1 stands behind the row of R1 and the numbers follow the order of the file (measured)
    let r1 = part("R1", "\\RONEAAAA");
    let t = set_fitted(&t, 0, &r1, true).unwrap();
    let t = set_fitted(&t, 0, &part("U1", ""), true).unwrap();
    let t = set_parameter(&t, 0, &part("R3", "\\RTHREECC"), "Value", Some("33k")).unwrap();
    let t = set_parameter(&t, 0, &part("R2", ""), "Tol", Some("1%")).unwrap();
    let rows = "VariationCount=2\r\nVariation1=Designator=R2|UniqueId=\\RTWOBBBB|Kind=0|AlternatePart=RES2LITE\r\n\
ParamVariation1=ParameterName=Comment|VariantValue=RES2LITE\r\nParamDesignator1=R2\r\n\
ParamVariation2=ParameterName=Value|VariantValue=22k\r\nParamDesignator2=R2\r\n\
ParamVariation3=ParameterName=Tol|VariantValue=1%\r\nParamDesignator3=R2\r\n\
Variation2=Designator=R3|UniqueId=\\RTHREECC|Kind=0|AlternatePart=\r\n\
ParamVariation4=ParameterName=Value|VariantValue=33k\r\nParamDesignator4=R3\r\nParamVariationCount=4\r\n";
    assert!(t.contains(rows), "{t}");
}

#[test]
fn a_parameter_value_is_set_changed_and_taken_back() {
    let t = text();
    let r7 = part("R7", "\\R7");
    let a = set_parameter(&t, 0, &r7, "Value", Some("22k Ω")).unwrap();
    let rows = "Variation5=Designator=R7|UniqueId=\\R7|Kind=0|AlternatePart=\r\n\
ParamVariation3=ParameterName=Value|VariantValue=22k Ω\r\nParamDesignator3=R7\r\n";
    let want = t
        .replace("\r\nVariationCount=4", "\r\nVariationCount=5")
        .replace(
            "ParamVariationCount=2",
            &format!("{rows}ParamVariationCount=3"),
        );
    assert_eq!(a, want);
    assert_eq!(parse_variants(&a)[0].params["R7"]["Value"], "22k Ω");
    let b = set_parameter(&a, 0, &r7, "Value", Some("")).unwrap();
    assert_eq!(b, a.replace("=22k Ω", "="));
    // the row names the Comment the part has in the variant
    let c = set_parameter(&a, 0, &r7, "Comment", Some("22k")).unwrap();
    assert!(c.contains("Variation5=Designator=R7|UniqueId=\\R7|Kind=0|AlternatePart=22k\r\n"));
    assert_eq!(set_parameter(&c, 0, &r7, "Comment", None).unwrap(), a);
    // the last value takes the row with it
    assert_eq!(set_parameter(&b, 0, &r7, "Value", None).unwrap(), t);
    assert_eq!(set_parameter(&t, 0, &r7, "Value", None).unwrap(), t);
    // the first pair goes, the second one moves up
    let c = set_parameter(&t, 0, &part("R2", ""), "Comment", None).unwrap();
    let want = t
        .replace(
            "Variation4=Designator=R2|UniqueId=\\R2|Kind=0|AlternatePart=4k7\r\n",
            "",
        )
        .replace("\r\nVariationCount=4", "\r\nVariationCount=3")
        .replace(PAIR, "")
        .replace("ParamVariation2=", "ParamVariation1=")
        .replace("ParamDesignator2=", "ParamDesignator1=")
        .replace("ParamVariationCount=2", "ParamVariationCount=1");
    assert_eq!(c, want);
}

#[test]
fn variants_are_added_copied_renamed_and_removed() {
    let t = text();
    let new = "\r\n[ProjectVariant2]\r\nUniqueId=B1\r\nDescription=Full\r\nAllowFabrication=0\r\nParameterCount=0\r\nVariationCount=0\r\nParamVariationCount=0\r\n";
    let a = add_variant(&t, " Full ", "B1").unwrap();
    assert_eq!(a, format!("{HEAD}{LITE}{new}{TAIL}"));
    // a copy: in front of its source, the same rows, its own name and id
    let b = copy_variant(&a, 0, "Lite 2", "C1").unwrap();
    let copy = LITE
        .replace("UniqueId=AAAA", "UniqueId=C1")
        .replace("Description=Lite", "Description=Lite 2");
    let lite = LITE.replace("[ProjectVariant1]", "[ProjectVariant2]");
    let full = new.replace("[ProjectVariant2]", "[ProjectVariant3]");
    assert_eq!(b, format!("{HEAD}{copy}\r\n{lite}{full}{TAIL}"));
    let v = parse_variants(&b);
    assert_eq!(
        (&v[0].not_fitted, &v[0].params),
        (&v[1].not_fitted, &v[1].params)
    );
    // the copy goes: the others close up, the first text again
    assert_eq!(remove_variant(&b, 0).unwrap(), a);
    let c = rename_variant(&b, 2, "Basic").unwrap();
    assert_eq!(c, b.replace("Description=Full", "Description=Basic"));
    assert_eq!(remove_variant(&a, 1).unwrap(), t);
}

/// `CurrentVariant` in `[Design]` goes with a removed variant (measured) and follows a renamed one.
#[test]
fn the_current_variant_of_the_file_follows() {
    let with = |c: &str| text().replace(" odd line \r\n", &format!(" odd line \r\n{c}"));
    let t = with("CurrentVariant=Lite\r\n");
    let r = rename_variant(&t, 0, "Small").unwrap();
    let want = with("CurrentVariant=Small\r\n").replace("Description=Lite", "Description=Small");
    assert_eq!(r, want);
    let gone = remove_variant(&t, 0).unwrap();
    assert_eq!(gone, format!("{HEAD}{}", &TAIL[2..]));
    let other = with("CurrentVariant=Other\r\n");
    assert!(remove_variant(&other, 0)
        .unwrap()
        .contains("CurrentVariant=Other"));
}

#[test]
fn the_first_variant_stands_behind_the_documents() {
    let t = "[Design]\nVersion=1.0\n[Document1]\nDocumentPath=A.SchDoc";
    let a = add_variant(t, "One", "X").unwrap();
    assert_eq!(a, format!("{t}\n[ProjectVariant1]\nUniqueId=X\nDescription=One\nAllowFabrication=0\nParameterCount=0\nVariationCount=0\nParamVariationCount=0\n"));
    assert!(add_variant("Version=1.0", "One", "X")
        .unwrap()
        .starts_with("Version=1.0\n[ProjectVariant1]\n"));
    assert_eq!(
        parse_variants(&add_variant("", "One", "X").unwrap()).len(),
        1
    );
}

#[test]
fn names_and_values_that_the_file_cannot_hold_are_refused() {
    let t = text();
    for name in ["", "  ", "lite", "a\nb", "[no variations]"] {
        assert!(add_variant(&t, name, "X").is_err(), "{name:?}");
        assert!(copy_variant(&t, 0, name, "X").is_err(), "{name:?}");
    }
    assert!(rename_variant(&t, 0, "LITE").is_ok());
    assert!(set_parameter(&t, 0, &part("R7", "x"), "Comment", Some("a|b")).is_err());
    assert!(set_parameter(&t, 0, &part("R7", "x"), "Comment", Some("a\r\n[X]")).is_err());
    assert!(set_parameter(&t, 0, &part("R7", "x"), "a=b", Some("1")).is_err());
    assert!(set_fitted(&t, 0, &part("", ""), false).is_err());
    assert!(set_fitted(&t, 0, &part("R|1", ""), false).is_err());
    assert!(set_fitted(&t, 5, &part("R1", ""), false).is_err());
    assert!(remove_variant(&t, 1).is_err());
}

#[test]
fn a_part_that_is_gone_loses_all_its_rows() {
    let t = forget_part(&text(), 0, "C1").unwrap();
    let v = &parse_variants(&t)[0];
    assert!(v.alternate.is_empty() && !v.params.contains_key("C1"));
    assert!(v.params.contains_key("R2") && v.not_fitted.len() == 2);
    assert_eq!(forget_part(&t, 0, "C1").unwrap(), t);
}

#[test]
fn damaged_sections_are_refused_or_kept_and_never_panic() {
    // two rows with one number: which one would change?
    let twice = text().replace("Variation3=", "Variation2=");
    for r in [
        set_fitted(&twice, 0, &part("R1", ""), true),
        forget_part(&twice, 0, "R1"),
        set_parameter(&twice, 0, &part("R1", "x"), "Comment", Some("1")),
    ] {
        assert!(r.unwrap_err().contains("two rows Variation2"));
    }
    // numbers at and beyond the limit
    let high = text().replace("Variation3=", "Variation4294967295=");
    assert!(set_fitted(&high, 0, &part("R9", ""), false).is_err());
    let beyond = text().replace("Variation3=", "Variation99999999999=");
    // the reader sees that row, the editor cannot number it: refused with the reason, never an Ok that changed nothing
    assert!(parse_variants(&beyond)[0].not_fitted.contains("U1"));
    let e = set_fitted(&beyond, 0, &part("U1", ""), true).unwrap_err();
    assert!(e.contains("Variation99999999999"), "{e}");
    assert!(forget_part(&beyond, 0, "U1").is_err());
    let section = text().replace("[ProjectVariant1]", "[ProjectVariant99999999999]");
    assert!(add_variant(&section, "Two", "X").is_err());
    assert!(!remove_variant(&section, 0).unwrap().contains("Lite"));
    // every cut of the text
    let t = text();
    for n in (0..t.len()).filter(|n| t.is_char_boundary(*n)) {
        let cut = &t[..n];
        let _ = add_variant(cut, "N", "X");
        let _ = copy_variant(cut, 0, "N", "X");
        let _ = remove_variant(cut, 0);
        let _ = set_fitted(cut, 0, &part("R1", "x"), true);
        let _ = set_fitted(cut, 0, &part("R9", "x"), false);
        for d in ["C1", "R2", "R7"] {
            let _ = set_parameter(cut, 0, &part(d, "x"), "Value", None);
            let _ = set_parameter(cut, 0, &part(d, "x"), "Comment", None);
            let _ = set_parameter(cut, 0, &part(d, "x"), "Value", Some("2"));
        }
        let _ = forget_part(cut, 0, "C1");
    }
}

#[test]
fn a_latin_1_file_keeps_its_bytes_and_refuses_what_it_cannot_hold() {
    let f = std::env::temp_dir().join(format!("tr_variants_{}.PrjPcb", std::process::id()));
    let bytes =
        b"[Design]\r\nOwner=M\xfcller\r\n[ProjectVariant1]\r\nDescription=Gr\xf6\xdfe\r\n[X]\r\n"
            .to_vec();
    std::fs::write(&f, &bytes).unwrap();
    assert_eq!(
        parse_variants(&project_text(bytes.clone()))[0].name,
        "Größe"
    );
    let e = rewrite_project_file(&f, |t| rename_variant(t, 0, "Ω")).unwrap_err();
    assert!(e.contains("Latin-1"), "{e}");
    assert_eq!(std::fs::read(&f).unwrap(), bytes);
    rewrite_project_file(&f, |t| rename_variant(t, 0, "Größer")).unwrap();
    let want =
        b"[Design]\r\nOwner=M\xfcller\r\n[ProjectVariant1]\r\nDescription=Gr\xf6\xdfer\r\n[X]\r\n";
    assert_eq!(std::fs::read(&f).unwrap(), want);
    std::fs::remove_file(&f).unwrap();
}

#[test]
fn an_edited_row_keeps_the_fields_this_program_does_not_know() {
    // tracetium-app#213-r1-1: only the asked-for field changes, unknown fields keep their place
    let t = text()
        .replace(
            "Kind=0|AlternatePart=4k7\r\n",
            "Kind=0|AlternatePart=4k7|Keep=opaque\r\n",
        )
        .replace("VariantValue=4k7\r\n", "VariantValue=4k7|Keep=param\r\n");
    let off = set_fitted(&t, 0, &part("R2", "\\R2"), false).unwrap();
    let want = t.replace(
        "Kind=0|AlternatePart=4k7|Keep",
        "Kind=1|AlternatePart=4k7|Keep",
    );
    assert_eq!(off, want);
    assert_eq!(set_fitted(&off, 0, &part("R2", "\\R2"), true).unwrap(), t);
    let v = set_parameter(&t, 0, &part("R2", "\\R2"), "Comment", Some("22k")).unwrap();
    let want = t
        .replace(
            "Kind=0|AlternatePart=4k7|Keep",
            "Kind=0|AlternatePart=22k|Keep",
        )
        .replace("VariantValue=4k7|Keep=param", "VariantValue=22k|Keep=param");
    assert_eq!(v, want);
    assert_eq!(parse_variants(&v)[0].params["R2"]["Comment"], "22k");
}

#[test]
fn a_kind_the_editor_does_not_know_is_refused_and_kept() {
    // tracetium-app#213-r1-2 B: a forward / unknown state never becomes Fitted silently
    for kind in ["Kind=9", "Kind=", "Kxnd=0"] {
        let t = text().replace("UniqueId=\\R2|Kind=0", &format!("UniqueId=\\R2|{kind}"));
        let e = set_parameter(&t, 0, &part("R2", "\\R2"), "Comment", Some("22k")).unwrap_err();
        assert!(
            e.contains("R2") && e.contains("cannot change"),
            "{kind}: {e}"
        );
        assert!(
            set_fitted(&t, 0, &part("R2", "\\R2"), false).is_err(),
            "{kind}"
        );
    }
    let e = set_fitted(&text(), 0, &part("C1", ""), false).unwrap_err();
    assert!(e.contains("alternate part"), "{e}");
}
