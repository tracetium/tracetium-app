//! The ODB++ command with a project variant that changes the comment of a part: the part name is the variant's comment
//! (measured in RefEDA 26). It wrote the comment of the board, so the job named a part nobody fits. The layers stay
//! those of the board, also where the comment is shown on the overlay.
use tr_model::{Board, BoardBuilder};
use tr_ui::{OutputKind, TracetiumApp};

/// The synthetic project with the comment of R1 shown on the board.
fn project_with_a_shown_comment() -> std::path::PathBuf {
    let prj = crate::ui::synthetic_project();
    let pcb = prj.with_file_name("Demo.PcbDoc");
    let mut bytes = std::fs::read(&pcb).unwrap();
    let hidden = b"CHILDSHT\\ABCDEFGH|HEIGHT=20mil|NAMEON=TRUE|COMMENTON=FALSE|";
    let shown = b"CHILDSHT\\ABCDEFGH|HEIGHT=20mil|NAMEON=TRUE|COMMENTON=TRUE |";
    let at = bytes.windows(hidden.len()).position(|w| w == hidden);
    let at = at.expect("the record of R1");
    bytes[at..at + shown.len()].copy_from_slice(shown);
    std::fs::write(&pcb, bytes).unwrap();
    prj
}

fn odb_files(b: &Board) -> Vec<(String, String)> {
    let job = tr_out::odbpp::odbpp(b, &Default::default());
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
    job.files.into_iter().map(|(p, b)| (p, text(b))).collect()
}

/// The layer images of an IPC-2581 file.
fn ipc_layers(b: &Board) -> Vec<String> {
    let bytes = tr_out::ipc2581::ipc2581(b, &Default::default(), &Default::default()).bytes;
    let text = String::from_utf8(bytes).unwrap();
    let layers = text.split("<LayerFeature ").skip(1);
    layers
        .map(|l| l.split("</LayerFeature>").next().unwrap().to_string())
        .collect()
}

#[test]
fn a_variant_changes_the_part_name_and_no_layer() {
    let prj = project_with_a_shown_comment();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut job = |variant: Option<&str>| {
        app.variant = variant.map(String::from);
        let files = app.generate_outputs("Demo.PcbDoc", OutputKind::Odb);
        std::fs::read(&files[0]).unwrap()
    };
    let (base, changed) = (job(None), job(Some("R1 22k")));

    let project = app.project.as_mut().unwrap();
    let parameters = project.parameters();
    let variants = project.variants();
    let variant = variants.iter().find(|v| v.name == "R1 22k").unwrap();
    let loaded = project.load_board("Demo.PcbDoc").as_ref().unwrap();
    let strings = tr_out::font::with_special_strings(loaded.board(), &parameters);
    let board = strings.unwrap_or_else(|| loaded.board().clone());
    let of_variant = tr_ui::variant_board(&board, variant);

    // the command packs exactly these two boards
    let packed = |b| tr_out::odbpp::odbpp_tgz(b, &Default::default()).bytes;
    assert!(base == packed(&board), "without a variant");
    assert!(changed == packed(&of_variant), "with the variant");

    let (old, new) = (odb_files(&board), odb_files(&of_variant));
    assert_eq!(old.len(), new.len());
    let mut names = 0;
    for ((path, old), (new_path, new)) in old.iter().zip(&new) {
        assert_eq!(path, new_path);
        if path.ends_with("comp_+_top/components") {
            names += old.matches(" R1 10k;").count();
            assert_eq!(*new, old.replace(" R1 10k;", " R1 22k;"));
        } else {
            assert!(old == new, "{path} changed with the variant");
        }
    }
    assert_eq!(names, 1);
    assert_eq!(ipc_layers(&board), ipc_layers(&of_variant));

    // the comment is really shown: typed on the board itself it changes the overlay
    let r1 = board.components().iter().find(|c| c.designator == "R1");
    let mut typed = BoardBuilder::from_board(board.clone());
    typed.component_mut(r1.unwrap().id).unwrap().comment = "22k".into();
    let typed = odb_files(&typed.build());
    let overlay = |files: &[(String, String)]| {
        let f = files
            .iter()
            .find(|(p, _)| p.ends_with("top_overlay/features"));
        f.unwrap().1.clone()
    };
    assert!(overlay(&typed) != overlay(&old));
}
