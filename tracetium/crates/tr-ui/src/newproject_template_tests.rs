//! Q-353 step 2 unit tests of the template model (reviews/Q-353.plan.md step 2). Synthetic files only.
use super::*;
use crate::newproject::{create, create_with_note, NewProject, ProjectType};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr_q353_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A template folder `name` holding `<stem>.PrjPcb`, a sheet, a sub-folder file and generated folders.
fn make_template(root: &Path, name: &str, stem: &str) -> Template {
    let f = root.join(name);
    for d in [
        "Sub",
        "History",
        "__Previews",
        &format!("Project Outputs for {stem}"),
        &format!("Project Logs for {stem}"),
    ] {
        std::fs::create_dir_all(f.join(d)).unwrap();
    }
    let prj = format!(
        "[Design]\r\nVersion=1.0\r\nOutputPath=Project Outputs for {stem}\r\nLogFolderPath=Project Logs for {stem}\r\n[Document1]\r\nDocumentPath=Main.SchDoc\r\n"
    );
    std::fs::write(f.join(format!("{stem}.PrjPcb")), prj).unwrap();
    std::fs::write(f.join("Main.SchDoc"), b"sheet bytes").unwrap();
    std::fs::write(f.join("Sub").join("Notes.txt"), b"notes").unwrap();
    std::fs::write(f.join("History").join("old.zip"), b"h").unwrap();
    std::fs::write(f.join("__Previews").join("p.bin"), b"p").unwrap();
    std::fs::write(
        f.join(format!("Project Outputs for {stem}")).join("o.pdf"),
        b"o",
    )
    .unwrap();
    let (list, _) = list_templates(root);
    list.into_iter().find(|t| t.name == name).unwrap()
}

fn np_from(t: &Template, loc: &Path, name: &str) -> NewProject {
    let mut np = NewProject::new(Some(loc.to_path_buf()));
    np.name = name.into();
    np.template = Some(t.clone());
    np
}

#[test]
fn templates_listed_sorted_and_bad_folders_skipped() {
    let root = tmp("list");
    make_template(&root, "beta", "Beta");
    make_template(&root, "Alpha", "Alpha");
    std::fs::create_dir_all(root.join("empty")).unwrap();
    std::fs::create_dir_all(root.join("two")).unwrap();
    std::fs::write(root.join("two").join("a.PrjPcb"), "[Design]\r\n").unwrap();
    std::fs::write(root.join("two").join("b.prjpcb"), "[Design]\r\n").unwrap();
    std::fs::create_dir_all(root.join(".hidden")).unwrap();
    std::fs::write(root.join("loose.PrjPcb"), "[Design]\r\n").unwrap();
    let (list, skipped) = list_templates(&root);
    let names: Vec<&str> = list.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Alpha", "beta"]);
    assert_eq!(skipped, 2, "no .PrjPcb + two .PrjPcb");
    assert_eq!(list[1].stem, "Beta");
    assert_eq!(list_templates(&root.join("missing")), (Vec::new(), 0));
    assert_eq!(
        templates_dir_in(Path::new("/home/u/Documents")),
        PathBuf::from("/home/u/Documents/Tracetium/Templates")
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn create_from_template_copies_renames_and_skips_generated() {
    let root = tmp("copy");
    let t = make_template(&root.join("T"), "Board", "Board");
    let out = root.join("P");
    let (f, note) = create_with_note(&np_from(&t, &out, "Gamma")).unwrap();
    let g = out.join("Gamma");
    assert_eq!(f, g.join("Gamma.PrjPcb"));
    assert_eq!(
        note.as_deref(),
        Some("Created Gamma from template Board: 3 files")
    );
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(text.contains("OutputPath=Project Outputs for Gamma\r\n"));
    assert!(text.contains("LogFolderPath=Project Logs for Gamma\r\n"));
    // the template ends with its document section, the new project does not
    assert!(
        text.ends_with("[Document1]\r\nDocumentPath=Main.SchDoc\r\n[Configuration1]\r\nName=\r\n"),
        "{text}"
    );
    assert_eq!(
        std::fs::read(g.join("Main.SchDoc")).unwrap(),
        b"sheet bytes"
    );
    assert_eq!(
        std::fs::read(g.join("Sub").join("Notes.txt")).unwrap(),
        b"notes"
    );
    for gen in [
        "History",
        "__Previews",
        "Project Outputs for Board",
        "Board.PrjPcb",
    ] {
        assert!(!g.join(gen).exists(), "{gen} not copied");
    }
    let p = tr_io_refeda::project::read_prjpcb(&f).unwrap();
    assert_eq!(p.name, "Gamma");
    assert_eq!(p.documents.len(), 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn template_stem_differs_from_folder_name() {
    let root = tmp("stem");
    let t = make_template(&root.join("T"), "My Template", "OldName");
    assert_eq!(t.stem, "OldName");
    let f = create(&np_from(&t, &root.join("P"), "Delta")).unwrap();
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(
        text.contains("OutputPath=Project Outputs for Delta\r\n"),
        "{text}"
    );
    assert!(!text.contains("OldName") && !text.contains("My Template"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn template_create_never_overwrites() {
    let root = tmp("nover");
    let t = make_template(&root.join("T"), "Board", "Board");
    let g = root.join("P").join("Gamma");
    std::fs::create_dir_all(g.join("Sub")).unwrap();
    std::fs::write(g.join("Sub").join("Notes.txt"), b"mine").unwrap();
    let err = create(&np_from(&t, &root.join("P"), "Gamma")).unwrap_err();
    assert!(err.ends_with("already exists"), "{err}");
    assert_eq!(
        std::fs::read(g.join("Sub").join("Notes.txt")).unwrap(),
        b"mine"
    );
    assert!(
        !g.join("Gamma.PrjPcb").exists() && !g.join("Main.SchDoc").exists(),
        "nothing written"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn template_copy_skips_symlinks() {
    let root = tmp("links");
    let t = make_template(&root.join("T"), "Board", "Board");
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), b"s").unwrap();
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&outside, t.folder.join("link")).is_ok();
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_dir(&outside, t.folder.join("link")).is_ok();
    if !made {
        eprintln!("template_copy_skips_symlinks: this system refused to create a link – skipped");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }
    let (f, note) = create_with_note(&np_from(&t, &root.join("P"), "Gamma")).unwrap();
    assert_eq!(
        note.as_deref(),
        Some("Created Gamma from template Board: 3 files, 1 links skipped")
    );
    let g = f.parent().unwrap();
    assert!(
        std::fs::symlink_metadata(g.join("link")).is_err(),
        "link not copied"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn target_inside_template_refused() {
    let root = tmp("inside");
    let t = make_template(&root.join("T"), "Board", "Board");
    // fresh nested folder inside the template: refused before anything is written (Q-353-p2-1)
    let np = np_from(&t, &t.folder.join("new").join("deeper"), "Gamma");
    let why = np.problem().unwrap();
    assert!(why.contains("inside the template Board"), "{why}");
    assert!(create(&np).is_err());
    assert!(
        !t.folder.join("new").exists(),
        "no folder created in pre-flight"
    );
    // the template folder itself (no project folder)
    let mut np = np_from(&t, &t.folder, "Gamma");
    np.make_folder = false;
    assert!(np.problem().unwrap().contains("inside the template"));
    // a fresh sibling of the template folder is fine
    let np = np_from(&t, &root.join("T").join("Board2"), "Gamma");
    assert_eq!(np.problem(), None);
    assert!(create(&np).is_ok());
    // `..` in the not-yet-existing remainder is refused
    assert!(resolve_fresh(&root.join("nope").join("..").join("x")).is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn template_limits_refused() {
    let root = tmp("limits");
    let t = make_template(&root.join("T"), "Board", "Board");
    let out = root.join("P");
    let e = create_with_limits(&t, &out, "Gamma", 2, MAX_DEPTH).unwrap_err();
    assert!(
        e.contains("too large") && e.contains("more than 2 files"),
        "{e}"
    );
    std::fs::create_dir_all(t.folder.join("a").join("b")).unwrap();
    let e = create_with_limits(&t, &out, "Gamma", MAX_FILES, 1).unwrap_err();
    assert!(e.contains("too deep"), "{e}");
    assert!(!out.exists(), "nothing written");
    assert!(create_with_limits(&t, &out, "Gamma", MAX_FILES, 2).is_ok());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn description_rules() {
    assert_eq!(description_problem(""), None);
    assert_eq!(description_problem("first board"), None);
    assert_eq!(description_problem(&"x".repeat(255)), None);
    assert!(description_problem(&"x".repeat(256))
        .unwrap()
        .contains("at most 255"));
    for bad in ["a\nb", "a\rb", "a\tb", "a\u{7}b"] {
        assert!(
            description_problem(bad).unwrap().contains("one line"),
            "{bad:?}"
        );
    }
    let root = tmp("desc");
    let mut np = NewProject::new(Some(root.clone()));
    np.description = "two\nlines".into();
    assert!(np.problem().unwrap().contains("one line"));
    // Multi-board ignores template and description (D4)
    let t = make_template(&root.join("T"), "Board", "Board");
    np.kind = ProjectType::MultiBoard;
    np.template = Some(t);
    np.name = "Sys".into();
    assert_eq!(np.problem(), None);
    let f = create(&np).unwrap();
    assert_eq!(f.extension().unwrap(), tr_model::assembly_file::EXTENSION);
    assert!(
        !root.join("Sys").join("Main.SchDoc").exists(),
        "no template copy for an assembly"
    );
    let _ = std::fs::remove_dir_all(&root);
}
