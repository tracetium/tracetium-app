//! Q-418: the bookmarks of File › Smart PDF…, read from the file it writes for the sample project.
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

/// The number and the text of the outline object with this title.
fn item<'a>(pdf: &'a str, title: &str) -> (&'a str, &'a str) {
    let at = pdf.find(&format!("<< /Title ({title}) /Parent ")).unwrap();
    let head = pdf[..at].trim_end().strip_suffix(" 0 obj").unwrap();
    let number = head.rsplit('\n').next().unwrap();
    (number, &pdf[at..at + pdf[at..].find(" >>").unwrap()])
}

#[test]
fn the_pages_are_in_the_bookmarks_below_their_sheet_and_board() {
    let dir = std::env::temp_dir().join(format!("tr-ui-smartpdf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder().build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let path = h.state_mut().smart_pdf_now().unwrap();
    let pdf = String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned();

    let (top, text) = item(&pdf, "Top.SchDoc");
    assert!(text.contains(" /Count 1 "), "Child.SchDoc is below: {text}");
    let (_, child) = item(&pdf, "Child.SchDoc");
    assert!(child.contains(&format!("/Parent {top} 0 R")), "{child}");
    let (board, text) = item(&pdf, "Demo.PcbDoc");
    let pages = pdf.matches("/Type /Page ").count();
    assert!(
        text.contains(&format!("/Count {} ", pages - 2)),
        "a bookmark for every page of the board: {text}"
    );
    let (_, first) = item(&pdf, "Top Layer");
    assert!(first.contains(&format!("/Parent {board} 0 R")), "{first}");
    // two sheets are the pages 0 and 1; page n is object 5 + 2n
    assert!(first.ends_with("/Dest [9 0 R /Fit]"), "{first}");
    assert!(text.ends_with("/Dest [9 0 R /Fit]"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}
