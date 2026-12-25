//! The ODB++ command with a project variant that changes the comment of a part: the part name is the variant's comment
//! (measured in RefEDA 26). It wrote the comment of the board, so the job named a part nobody fits.
use tr_model::BoardBuilder;
use tr_out::odbpp::odbpp;
use tr_ui::{OutputKind, TracetiumApp};

#[test]
fn the_part_name_is_the_comment_of_the_variant() {
    let prj = crate::ui::synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut job = |variant: Option<&str>| {
        app.variant = variant.map(String::from);
        let files = app.generate_outputs("Demo.PcbDoc", OutputKind::Odb);
        std::fs::read(&files[0]).unwrap()
    };
    let (base, changed) = (job(None), job(Some("R1 22k")));

    // the same board with the comment typed by hand, packed the same way
    let project = app.project.as_mut().unwrap();
    let parameters = project.parameters();
    let loaded = project.load_board("Demo.PcbDoc").as_ref().unwrap();
    let strings = tr_out::font::with_special_strings(loaded.board(), &parameters);
    let board = strings.unwrap_or_else(|| loaded.board().clone());
    let r1 = |b: &tr_model::Board| {
        let c = b.components().iter().find(|c| c.designator == "R1");
        c.unwrap().id
    };
    let mut typed = BoardBuilder::from_board(board.clone());
    typed.component_mut(r1(&board)).unwrap().comment = "22k".into();
    let typed = typed.build();
    let packed = |b| tr_out::odbpp::odbpp_tgz(b, &Default::default()).bytes;
    assert!(base == packed(&board), "without a variant");
    assert!(changed == packed(&typed), "with the variant");

    let names = |b| {
        let mut lines = Vec::new();
        for (path, bytes) in odbpp(b, &Default::default()).files {
            if path.ends_with("/components") {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                lines.extend(
                    text.lines()
                        .filter(|l| l.contains(" R1 "))
                        .map(String::from),
                );
            }
        }
        lines
    };
    let (old, new) = (names(&board), names(&typed));
    assert!(old.len() == 1 && old[0].contains(" R1 10k;"), "{old:?}");
    assert!(new.len() == 1 && new[0].contains(" R1 22k;"), "{new:?}");
}
