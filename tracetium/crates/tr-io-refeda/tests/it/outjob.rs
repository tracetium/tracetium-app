//! OutJob reader: synthetic sample always; every corpus OutJob (local only) parses with types / names.
use tr_io_refeda::outjob::{parse_outjob, read_outjob};

#[test]
fn sample_outjob_parses() {
    let dir = std::env::temp_dir().join(format!("tr_outjob_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Demo.OutJob");
    tr_io_refeda::sample::write_sample_outjob(&p).unwrap();
    let j = read_outjob(&p).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(j.name, "Demo.OutJob");
    assert_eq!(j.outputs.len(), 6);
    assert_eq!(j.outputs[0].kind, "Gerber X2");
    assert!(j.outputs[0].enabled && !j.outputs[3].enabled);
    assert_eq!(j.outputs[4].document, "[Project Physical Documents]");
    assert!(parse_outjob("").outputs.is_empty());
    // R20261103T0608: output settings + media
    let pnp = j.outputs[1].pnp_settings().expect("PickPlaceView record");
    assert!(pnp.metric && pnp.csv && !pnp.text && pnp.show_units && !pnp.include_standard_no_bom);
    let cols: Vec<&str> = pnp
        .visible_columns()
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(
        cols,
        [
            "Designator",
            "Comment",
            "Footprint",
            "Center-X",
            "Center-Y",
            "Layer",
            "Rotation"
        ]
    );
    assert!(j.outputs[0].pnp_settings().is_none());
    assert_eq!(j.media.len(), 1);
    assert_eq!(
        (j.media[0].name.as_str(), j.media[0].kind.as_str()),
        ("Folder Structure", "GeneratedFiles")
    );
    assert_eq!(j.outputs[1].media, vec![(1, 2)]);
    assert!(j.outputs[4].media.is_empty());
}

#[test]
fn outjob_settings_records() {
    let t = "[OutputGroup1]\r\nName=X\r\nOutputMedium1=PDF\r\nOutputMedium1_Type=Publish\r\nOutputMedium2=Folder Structure\r\nOutputMedium2_Type=GeneratedFiles\r\n\
OutputType1=Pick Place\r\nOutputName1=P\r\nOutputEnabled1=1\r\nOutputEnabled1_OutputMedium1=0\r\nOutputEnabled1_OutputMedium2=4\r\n\
Configuration1_Name1=OutputConfigurationParameter1\r\nConfiguration1_Item1=Record=PickPlaceView|Units=Imperial|GenerateTextFormat=True|ShowUnits=False|Separator=,|IncludeStandardNoBOM=True|\
Column#1=Name:Designator,Fixed:True,Metric:False,Visible:True,Sort:None,Position:3|Column#2=Name:Height,Fixed:True,Metric:True,Visible:True,Sort:None,Position:1|\
Column#3=Name:Supply Voltage,Fixed:False,Metric:False,Visible:True,Sort:None,Position:230,Type:0\r\n\
OutputType2=BOM_PartType\r\nOutputName2=B\r\nOutputEnabled2=0\r\nConfiguration2_Name1=ColumnNameFormat\r\nConfiguration2_Item1=CaptionAsName\r\nConfiguration2_Name2=VisibleOrder\r\nConfiguration2_Item2=Comment=100|Designator=100|Quantity=66\r\n";
    let j = parse_outjob(t);
    assert_eq!(j.media.len(), 2);
    assert_eq!(j.outputs[0].media, vec![(2, 4)]);
    let p = j.outputs[0].pnp_settings().unwrap();
    assert!(!p.metric && p.csv && p.text && !p.show_units && p.include_standard_no_bom);
    assert_eq!(p.separator, ",");
    let v: Vec<(&str, bool)> = p
        .visible_columns()
        .iter()
        .map(|c| (c.name.as_str(), c.fixed))
        .collect();
    assert_eq!(
        v,
        [
            ("Height", true),
            ("Designator", true),
            ("Supply Voltage", false)
        ]
    );
    assert_eq!(j.outputs[1].item("ColumnNameFormat"), Some("CaptionAsName"));
    assert_eq!(
        j.outputs[1].item("VisibleOrder"),
        Some("Comment=100|Designator=100|Quantity=66")
    );
    assert!(j.outputs[1].pnp_settings().is_none());
}

#[test]
fn project_variants_parse() {
    let t = "[Design]\r\n[ProjectVariant1]\r\nDescription=PCB\r\nVariationCount=2\r\nVariation1=Designator=R1|UniqueId=\\\\A|Kind=1|AlternatePart=\r\nVariation2=Designator=C2|UniqueId=\\\\B|Kind=2|AlternatePart=C0805\r\nParamVariation1=ParameterName=Comment|VariantValue=10n\r\nParamDesignator1=C2\r\nParamVariation2=ParameterName=Tolerance|VariantValue=5%\r\nParamDesignator2=C2\r\nParamVariationCount=2\r\n[ProjectVariant2]\r\nDescription=ASM\r\nVariationCount=0\r\n";
    let v = tr_io_refeda::project::parse_variants(t);
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].name, "PCB");
    assert!(v[0].not_fitted.contains("R1"));
    assert_eq!(v[0].alternate.get("C2").map(String::as_str), Some("C0805"));
    assert!(v[1].not_fitted.is_empty());
    let c2 = &v[0].params["C2"];
    assert_eq!(c2.get("Comment").map(String::as_str), Some("10n"));
    assert_eq!(c2.get("Tolerance").map(String::as_str), Some("5%"));
    assert!(v[1].params.is_empty());
}

#[test]
fn outjob_naming_expressions_and_variant_scope() {
    use tr_io_refeda::outjob::{eval_name, output_type_label};
    let look = |n: &str| match n {
        "ProjectName" => Some("Board".to_string()),
        "Rev" => Some("B".to_string()),
        "OutingNo" => Some("07".to_string()),
        _ => None,
    };
    assert_eq!(
        eval_name("='OUTING_'+ProjectName+'_Rev_'+Rev+'_OM'+OutingNo", &look),
        "OUTING_Board_Rev_B_OM07"
    );
    assert_eq!(
        eval_name("OUTING_Documentation", &look),
        "OUTING_Documentation"
    );
    assert_eq!(eval_name("=Unknown+'x'+'it''s'", &look), "xit's");
    assert_eq!(output_type_label("BOM_PartType"), "BOM");
    assert_eq!(output_type_label("Gerber X2"), "GerberX2");
    assert_eq!(output_type_label("Pick Place"), "Pick Place");
    let t = "[OutputGroup1]\r\nName=X\r\nVariantName=V1\r\nVariantScope=1\r\nOutputMedium1=PDF\r\nOutputMedium1_Type=Publish\r\nOutputMedium2=Folder Structure\r\nOutputMedium2_Type=GeneratedFiles\r\n\
OutputType1=Pick Place\r\nOutputName1=P\r\nOutputVariantName1=Other\r\nOutputEnabled1=1\r\nOutputEnabled1_OutputMedium2=1\r\n\
OutputType2=ExportSTEP\r\nOutputName2=S\r\nOutputEnabled2=1\r\nOutputEnabled2_OutputMedium1=1\r\n\
[PublishSettings]\r\nOutputPathMedia2='M_'+ProjectName\r\nOutputPathMediaValue2=x\r\nOutputPathOutputer2=[Output Custom]\r\nOutputPathOutputerPrefix2=3f\r\nOutputPathOutputerValue2==OutputType+'_'+Rev\r\nOutputFileNameMulti2==ProjectName+'_'+OutputName\r\nUseOutputNameForMulti2=0\r\n[GeneratedFilesSettings]\r\nRelativeOutputPath2=C:\\x\r\n";
    let j = parse_outjob(t);
    assert_eq!((j.variant.as_str(), j.variant_scope), ("V1", 1));
    assert_eq!(j.variant_of(&j.outputs[0]).as_deref(), Some("V1"));
    let p = j
        .folder_publish(&j.outputs[0])
        .expect("folder medium naming");
    assert_eq!(p.medium, 2);
    assert_eq!(p.outputer, "[Output Custom]");
    assert_eq!(p.outputer_value, "=OutputType+'_'+Rev");
    assert_eq!(p.file_name_multi, "=ProjectName+'_'+OutputName");
    assert!(!p.use_output_name_for_multi);
    assert!(
        j.folder_publish(&j.outputs[1]).is_none(),
        "only in the PDF medium"
    );
    let mut k = j.clone();
    k.variant_scope = 0;
    assert_eq!(k.variant_of(&k.outputs[0]).as_deref(), Some("Other"));
    k.outputs[0].variant = "[No Variations]".into();
    assert_eq!(k.variant_of(&k.outputs[0]), None);
}

/// Q-494: the variant of a Latin-1 output job has the name the project file gives it.
#[test]
fn a_latin_1_job_names_the_variant_of_its_latin_1_project() {
    let f = std::env::temp_dir().join(format!("tr_outjob_{}.OutJob", std::process::id()));
    let job = b"[OutputGroup1]\r\nOutputType1=BOM\r\nOutputVariantName1=Gr\xf6\xdfe\r\n";
    std::fs::write(&f, job).unwrap();
    let project = b"[ProjectVariant1]\r\nDescription=Gr\xf6\xdfe\r\n".to_vec();
    let project = tr_io_refeda::project::project_text(project);
    let variants = tr_io_refeda::project::parse_variants(&project);
    assert_eq!(read_outjob(&f).unwrap().outputs[0].variant, "Größe");
    assert_eq!(variants[0].name, "Größe");
    std::fs::remove_file(&f).unwrap();
}
