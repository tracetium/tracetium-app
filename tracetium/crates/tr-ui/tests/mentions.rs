//! Tester issue #3: object mentions in text frames (`@{"Id":"<sheet>\<object>","ObjectType":n}`) show the wire's net
//! name / the component's designator like RefEDA's print – the project side (tr_ui::project::OpenProject::mention_names)
//! on the synthetic sample project; the token replacement itself is tr-render's mention_text (unit test there).
use tr_model::sch::SchKind;

#[test]
fn mention_names_resolve_wires_to_nets_and_parts_to_designators() {
    let dir = std::env::temp_dir().join(format!("tr-ui-mentions-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut p = tr_ui::project::OpenProject::open(&prj).unwrap();
    let docs: Vec<String> = p
        .project
        .documents
        .iter()
        .filter(|d| d.kind == tr_model::sch::DocKind::Schematic)
        .map(|d| d.path.clone())
        .collect();
    // give one wire and one part of the first sheet with both a UniqueID (the sample sheets carry none)
    let mut want_des = None;
    for d in &docs {
        p.load(d).unwrap();
        let ed = p.sheets.get_mut(d).unwrap().as_mut().unwrap();
        let s = &mut ed.sheet;
        let w = s
            .objects
            .iter()
            .position(|o| o.kind == SchKind::Wire && !o.deleted);
        let c = s
            .objects
            .iter()
            .position(|o| o.kind == SchKind::Component && !o.deleted);
        if let (Some(w), Some(c)) = (w, c) {
            s.objects[w].props.set("UniqueID", "WIREMENT");
            s.objects[c].props.set("UniqueID", "PARTMENT");
            let cid = s.objects[c].id;
            want_des = s
                .children(cid)
                .find(|o| o.kind == SchKind::Designator)
                .map(|o| o.text.clone());
            break;
        }
    }
    let want_des = want_des.expect("a sample sheet with a wire and a part");
    let m = p.mention_names();
    assert_eq!(m.get("PARTMENT"), Some(&want_des));
    let net = m.get("WIREMENT").expect("the wire's net");
    assert!(!net.is_empty());
    // the painter shows these names in place of the tokens
    tr_render::sheet::set_mentions(m.clone());
    assert_eq!(
        tr_render::sheet::mention_text(
            "@{\"Id\":\"SHEETID1\\WIREMENT\",\"ObjectType\":1} and @{\"Id\":\"SHEETID1\\PARTMENT\",\"ObjectType\":2}"
        ),
        format!("{net} and {want_des}")
    );
}
